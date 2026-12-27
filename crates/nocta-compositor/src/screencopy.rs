//! Bildschirm aufnehmen und teilen (wlr-screencopy-unstable-v1, D-043). Grundlage für
//! Bildschirmfreigabe in Discord, OBS, Firefox und Teams über xdg-desktop-portal-wlr (PipeWire)
//! sowie für Screenshots mit grim. Puffer: Shared Memory (XRGB8888/ARGB8888), kein dmabuf.
//!
//! `copy` liefert sofort. `copy_with_damage` (Bildschirmfreigabe) wartet auf das nächste
//! gezeichnete Bild dieses Bildschirms, höchstens 1 s, damit ein stehendes Bild nicht ständig
//! neu ausgelesen wird.

use crate::state::{Backend, Nocta};
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1 as frame, zwlr_screencopy_manager_v1 as manager,
};
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_output::WlOutput, wl_shm};
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};
use smithay::utils::{Physical, Rectangle};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const VERSION: u32 = 3;

/// Ausgelesenes Bild: Breite, Höhe, Pixel (B, G, R, A)
type Shot = Result<(u32, u32, Vec<u8>), String>;

/// Daten eines Aufnahme-Auftrags
pub struct FrameData {
    output: Option<Output>,
    /// Ausschnitt in Gerätepixeln des Bildschirms
    region: Rectangle<i32, Physical>,
    used: std::sync::atomic::AtomicBool,
}

struct Pending {
    frame: frame::ZwlrScreencopyFrameV1,
    buffer: WlBuffer,
    damage: bool,
    since: Instant,
    /// Zählerstand der gezeichneten Bilder beim Auftrag
    renders_at: u64,
}

#[derive(Default)]
pub struct ScreencopyState {
    pending: Vec<Pending>,
    /// Gezeichnete Bilder je Bildschirm (Name), hochgezählt in render::send_frames
    renders: RefCell<HashMap<String, u64>>,
    /// Ausgelieferte Aufnahmen (für Tests und Statistik)
    pub delivered: u64,
}

impl ScreencopyState {
    pub fn rendered(&self, output: &Output) {
        *self.renders.borrow_mut().entry(output.name()).or_default() += 1;
    }
    /// Gezeichnete Bilder aller Bildschirme (IPC `stats`)
    pub fn total_renders(&self) -> u64 {
        self.renders.borrow().values().sum()
    }
    pub fn renders(&self, output: &Output) -> u64 {
        self.renders.borrow().get(&output.name()).copied().unwrap_or(0)
    }
}

pub fn init(dh: &DisplayHandle, event_loop: &mut EventLoop<'static, Nocta>) {
    dh.create_global::<Nocta, manager::ZwlrScreencopyManagerV1, ()>(VERSION, ());
    let r = event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(16)), |_, _, state: &mut Nocta| {
        state.tick_freeze();
        if !state.screencopy.pending.is_empty() {
            state.process_screencopy();
        }
        state.tick_capture();
        TimeoutAction::ToDuration(Duration::from_millis(16))
    });
    if let Err(e) = r {
        tracing::warn!("Bildschirmaufnahme-Uhr nicht gestartet: {e}");
    }
}

/// Ausgang zum wl_output eines Clients
fn output_of(state: &Nocta, wl: &WlOutput) -> Option<Output> {
    state.space.outputs().find(|o| o.owns(wl)).cloned()
}

/// Pixelgröße des Bildschirms (aktueller Modus)
fn physical_size(o: &Output) -> Option<(i32, i32)> {
    o.current_mode().map(|m| (m.size.w, m.size.h))
}

impl GlobalDispatch<manager::ZwlrScreencopyManagerV1, ()> for Nocta {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, r: New<manager::ZwlrScreencopyManagerV1>, _: &(), init: &mut DataInit<'_, Self>) {
        init.init(r, ());
    }
}

impl Dispatch<manager::ZwlrScreencopyManagerV1, ()> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &manager::ZwlrScreencopyManagerV1,
        req: manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        let (id, wl_output, region) = match req {
            manager::Request::CaptureOutput { frame, output, .. } => (frame, output, None),
            manager::Request::CaptureOutputRegion { frame, output, x, y, width, height, .. } => {
                (frame, output, Some((x, y, width, height)))
            }
            manager::Request::Destroy => return,
            _ => return,
        };
        let Some(output) = output_of(state, &wl_output) else {
            let f = init.init(id, FrameData { output: None, region: Rectangle::default(), used: true.into() });
            f.failed();
            return;
        };
        let Some((pw, ph)) = physical_size(&output) else {
            let f = init.init(id, FrameData { output: Some(output), region: Rectangle::default(), used: true.into() });
            f.failed();
            return;
        };
        let full = Rectangle::<i32, Physical>::from_size((pw, ph).into());
        let rect = match region {
            None => full,
            Some((x, y, w, h)) => {
                // Logische Koordinaten des Bildschirms -> Gerätepixel
                let s = output.current_scale().fractional_scale();
                let r = Rectangle::<i32, Physical>::new(
                    ((x as f64 * s).round() as i32, (y as f64 * s).round() as i32).into(),
                    ((w as f64 * s).round() as i32, (h as f64 * s).round() as i32).into(),
                );
                r.intersection(full).unwrap_or_default()
            }
        };
        let f = init.init(id, FrameData { output: Some(output), region: rect, used: false.into() });
        if rect.size.w <= 0 || rect.size.h <= 0 {
            f.failed();
            return;
        }
        let (w, h) = (rect.size.w as u32, rect.size.h as u32);
        f.buffer(wl_shm::Format::Xrgb8888, w, h, w * 4);
        if f.version() >= 3 {
            f.buffer_done();
        }
    }
}

impl Dispatch<frame::ZwlrScreencopyFrameV1, FrameData> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        f: &frame::ZwlrScreencopyFrameV1,
        req: frame::Request,
        data: &FrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let (buffer, damage) = match req {
            frame::Request::Copy { buffer } => (buffer, false),
            frame::Request::CopyWithDamage { buffer } => (buffer, true),
            frame::Request::Destroy => {
                state.screencopy.pending.retain(|p| &p.frame != f);
                return;
            }
            _ => return,
        };
        if data.used.swap(true, std::sync::atomic::Ordering::SeqCst) {
            f.post_error(frame::Error::AlreadyUsed, "Aufnahme wurde schon kopiert");
            return;
        }
        // Puffer prüfen: Shared Memory, passende Größe und Format
        let ok = smithay::wayland::shm::with_buffer_contents(&buffer, |_, _, d| {
            d.width == data.region.size.w
                && d.height == data.region.size.h
                && d.stride >= d.width * 4
                && matches!(d.format, wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888)
        });
        match ok {
            Ok(true) => {}
            Ok(false) => {
                f.post_error(frame::Error::InvalidBuffer, "Puffer passt nicht (Größe/Format)");
                return;
            }
            Err(_) => {
                f.post_error(frame::Error::InvalidBuffer, "nur Shared-Memory-Puffer");
                return;
            }
        }
        let Some(output) = data.output.as_ref() else { return };
        let renders_at = state.screencopy.renders(output);
        state.screencopy.pending.push(Pending { frame: f.clone(), buffer, damage, since: Instant::now(), renders_at });
        if !damage {
            state.process_screencopy();
        }
    }
}

impl Nocta {
    /// Fällige Aufnahmen ausliefern: je Bildschirm einmal auslesen, an alle Wartenden kopieren.
    pub fn process_screencopy(&mut self) {
        let due: Vec<Pending> = {
            let sc = &mut self.screencopy;
            let mut due = Vec::new();
            let mut keep = Vec::new();
            for p in sc.pending.drain(..) {
                let Some(o) = p.frame.data::<FrameData>().and_then(|d| d.output.as_ref()) else { continue };
                if !p.frame.is_alive() {
                    continue;
                }
                let fresh = sc.renders.borrow().get(&o.name()).copied().unwrap_or(0) > p.renders_at;
                if !p.damage || fresh || p.since.elapsed() >= Duration::from_secs(1) {
                    due.push(p);
                } else {
                    keep.push(p);
                }
            }
            sc.pending = keep;
            due
        };
        if due.is_empty() {
            return;
        }
        let mut shots: HashMap<String, Shot> = HashMap::new();
        for p in due {
            let d = p.frame.data::<FrameData>().unwrap();
            let output = d.output.clone().unwrap();
            let shot = shots.entry(output.name()).or_insert_with(|| capture_output(self, &output));
            let Ok((w, _h, px)) = shot else {
                tracing::warn!("Bildschirmaufnahme fehlgeschlagen: {:?}", shot.as_ref().err());
                p.frame.failed();
                continue;
            };
            let r = d.region;
            let copied = smithay::wayland::shm::with_buffer_contents_mut(&p.buffer, |ptr, len, bd| {
                let stride = bd.stride as usize;
                let off = bd.offset as usize;
                for row in 0..r.size.h as usize {
                    let src = (((r.loc.y as usize + row) * *w as usize) + r.loc.x as usize) * 4;
                    let dst = off + row * stride;
                    let n = r.size.w as usize * 4;
                    if dst + n > len || src + n > px.len() {
                        return false;
                    }
                    // SAFETY: ptr zeigt auf den gemappten Pool mit `len` Bytes; dst+n ≤ len geprüft.
                    unsafe { std::ptr::copy_nonoverlapping(px[src..src + n].as_ptr(), ptr.add(dst), n) };
                }
                true
            });
            if !matches!(copied, Ok(true)) {
                p.frame.failed();
                continue;
            }
            p.frame.flags(frame::Flags::empty());
            if p.damage {
                p.frame.damage(0, 0, r.size.w as u32, r.size.h as u32);
            }
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let secs = now.as_secs();
            p.frame.ready((secs >> 32) as u32, secs as u32, now.subsec_nanos());
            self.screencopy.delivered += 1;
        }
    }
}

/// Bildschirm in Gerätepixeln als B, G, R, A auslesen, je nach Backend.
fn capture_output(state: &mut Nocta, output: &Output) -> Result<(u32, u32, Vec<u8>), String> {
    // Bildschirmfoto: die Pixel vom Tastendruck, nicht die von jetzt (freeze.rs)
    if let Some(shot) = state.frozen_pixels(output) {
        return Ok(shot);
    }
    state.capturing = true;
    let shot = match &state.backend {
        Backend::Drm(_) => crate::drm::capture_output(state, Some(output)),
        Backend::Headless(_) => crate::headless::capture_output(state, output),
        Backend::HeadlessGles(_) => {
            let (w, h, rgba) = crate::headless_gles::capture(state)?;
            Ok((w, h, rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()))
        }
        _ => Err("Aufnahme in diesem Backend nicht möglich".into()),
    };
    state.capturing = false;
    // headless zeichnet die Aufnahme in das gezeigte Bild: Danach gehört die Anzeige wieder hinein
    state.needs_redraw |= matches!(state.backend, Backend::Headless(_)) && state.recorder_shown();
    shot
}
