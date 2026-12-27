//! Standbild fürs Bildschirmfoto (D-103).
//!
//! Beim Drücken des Kürzels nimmt der Compositor sofort alle Bildschirme auf, noch bevor
//! `nocta-screenshot` startet. Bis die Auswahl vorbei ist, zeigen die Bildschirme genau diese
//! Aufnahme (darüber nur die Auswahl von nocta-shot und der Zeiger), und grim bekommt über
//! wlr-screencopy (screencopy.rs) dieselben Pixel. Die Apps laufen dahinter normal weiter.
//!
//! Mit aufgenommen werden Lage und Reihenfolge der Fenster, damit „Fenster“ in der Auswahl zum
//! Standbild passt, auch wenn sich dahinter etwas bewegt.
//!
//! Ende der Anzeige: Auswahl geschlossen (Bereich) bzw. nach [`FULL_HOLD`] (ganzer Bildschirm).
//! Ende der Aufnahme: das Programm, das sie braucht, ist beendet.

use crate::render::{self, NoctaElement, SceneCapture};
use crate::state::{Backend, Nocta};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::{AsRenderElements, Kind};
use smithay::desktop::{layer_map_for_output, LayerSurface};
use smithay::output::Output;
use smithay::utils::{Buffer, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::shell::wlr_layer::Layer;
use std::time::{Duration, Instant};

/// So lange steht das Bild beim Foto des ganzen Bildschirms
const FULL_HOLD: Duration = Duration::from_millis(300);
/// Kommt so lange keine Auswahl (slurp hängt oder fehlt), läuft der Bildschirm weiter
const SELECTION_TIMEOUT: Duration = Duration::from_secs(5);
/// Layer-Namensraum der Auswahl (nocta-shot, ersatzweise slurp)
const SELECTION: &str = "selection";
/// Layer-Namensraum der GIF-Aufnahme (Rahmen und Restzeit, `nocta-shot --gif`): zu sehen, aber auf
/// keiner Aufnahme des Bildschirms
const RECORDER: &str = "recorder";

/// Aufnahme eines Bildschirms
struct Shot {
    output: Output,
    /// Aufrecht, in Gerätepixeln
    size: (i32, i32),
    view: MemoryRenderBuffer,
    /// B, G, R, A in Ausrichtung des Modus (so erwartet es wlr-screencopy)
    pixels: Vec<u8>,
    mode: (u32, u32),
}

pub struct Freeze {
    shots: Vec<Shot>,
    /// Sichtbare Fenster beim Tastendruck, oberstes zuerst
    windows: Vec<serde_json::Value>,
    since: Instant,
    area: bool,
    /// Auswahl war schon zu sehen
    selecting: bool,
    /// Bildschirme zeigen das Standbild
    shown: bool,
    /// Programm, das die Aufnahme braucht
    pid: Option<u32>,
}

pub fn is_recorder(l: &LayerSurface) -> bool {
    l.namespace() == RECORDER
}

pub fn is_selection(l: &LayerSurface) -> bool {
    l.layer() == Layer::Overlay && l.namespace() == SELECTION
}

/// Aufrechtes Bild in die Ausrichtung des Modus drehen (gedrehte Bildschirme).
pub fn to_mode_orientation(px: Vec<u8>, size: (i32, i32), transform: Transform) -> (i32, i32, Vec<u8>) {
    if transform == Transform::Normal {
        return (size.0, size.1, px);
    }
    // Smithay zeichnet die Szene mit der umgekehrten Drehung in den Bildspeicher
    let transform = transform.invert();
    let area = Size::<i32, Buffer>::from(size);
    let out = transform.transform_size(area);
    let mut turned = vec![0u8; px.len()];
    for y in 0..size.1 {
        for x in 0..size.0 {
            let r = transform.transform_rect_in(Rectangle::<i32, Buffer>::new((x, y).into(), (1, 1).into()), &area);
            let (s, d) = (((y * size.0 + x) * 4) as usize, ((r.loc.y * out.w + r.loc.x) * 4) as usize);
            turned[d..d + 4].copy_from_slice(&px[s..s + 4]);
        }
    }
    (out.w, out.h, turned)
}

/// Szene eines Bildschirms (ohne Zeiger) aufrecht in Gerätepixeln
pub fn capture_upright<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Option<((i32, i32), Vec<u8>)>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let size = output.current_transform().transform_size(output.current_mode()?.size);
    let elements = render::output_elements(renderer, state, output);
    let px = renderer.capture_scene(&elements, (size.w, size.h), output.current_scale().fractional_scale())?;
    Some(((size.w, size.h), px))
}

impl Nocta {
    /// Alle Bildschirme jetzt aufnehmen und anhalten. `false`: gerade läuft schon eine Auswahl,
    /// die Sitzung ist gesperrt oder die Aufnahme ging nicht.
    pub fn freeze_screens(&mut self, area: bool, pid: Option<u32>) -> bool {
        if self.is_locked() || self.is_frozen() {
            return false;
        }
        // Eine schon weiterlaufende alte Aufnahme darf nicht in die neue geraten
        self.freeze = None;
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        let mut backend = std::mem::replace(&mut self.backend, Backend::None);
        let _w = crate::watchdog::enter(crate::watchdog::Stage::Capture);
        let mut shots = Vec::new();
        self.freezing = true;
        for output in outputs {
            let shot = match &mut backend {
                Backend::Drm(b) => capture_upright(&mut b.renderer, self, &output),
                Backend::Headless(b) => capture_upright(&mut b.renderer, self, &output),
                Backend::HeadlessGles(b) => capture_upright(&mut b.renderer, self, &output),
                _ => None,
            };
            let Some((size, px)) = shot else {
                tracing::warn!("Standbild von {} nicht möglich", output.name());
                continue;
            };
            let view = MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, size, 1, Transform::Normal, None);
            let (w, h, pixels) = to_mode_orientation(px, size, output.current_transform());
            shots.push(Shot { output, size, view, pixels, mode: (w as u32, h as u32) });
        }
        self.backend = backend;
        self.freezing = false;
        if shots.is_empty() {
            return false;
        }
        let windows = self.visible_windows();
        self.end_popup_grab();
        self.freeze = Some(Freeze { shots, windows, since: Instant::now(), area, selecting: false, shown: true, pid });
        self.needs_redraw = true;
        true
    }

    /// Sichtbare Fenster mit Titelleiste, oberstes zuerst (globale logische Koordinaten)
    fn visible_windows(&self) -> Vec<serde_json::Value> {
        let elements = self.space.elements().rev().filter(|w| crate::decorations::WindowData::get(w).placed.get());
        elements
            .filter(|w| w.x11_surface().is_none_or(|x| !x.is_override_redirect()))
            .filter_map(|w| {
                let r = crate::decorations::visual_rect(w, self.space.element_location(w)?);
                Some(serde_json::json!({"x": r.loc.x, "y": r.loc.y, "width": r.size.w, "height": r.size.h}))
            })
            .collect()
    }

    /// Fenster des Standbilds (IPC `freeze_windows`); ohne Standbild die jetzigen
    pub fn frozen_windows(&self) -> Vec<serde_json::Value> {
        self.freeze.as_ref().map_or_else(|| self.visible_windows(), |f| f.windows.clone())
    }

    /// Offenes Menü einer App schließen (auf dem Standbild bleibt es): Sein Griff ließe sonst
    /// weder Zeiger noch Tastatur zur Auswahl.
    fn end_popup_grab(&mut self) {
        let Some((mut grab, serial)) = self.popup_grab.take() else { return };
        if grab.has_ended() {
            return;
        }
        grab.ungrab(smithay::desktop::PopupUngrabStrategy::All);
        let time = self.start_time.elapsed().as_millis() as u32;
        let next = smithay::utils::SERIAL_COUNTER.next_serial();
        let pointer = self.seat.get_pointer().unwrap();
        if pointer.has_grab(serial) {
            pointer.unset_grab(self, next, time);
        }
        let keyboard = self.seat.get_keyboard().unwrap();
        if keyboard.has_grab(serial) {
            keyboard.unset_grab(self);
        }
    }

    /// Zeigerfokus nachführen, ohne dass sich die Maus bewegt: Die Auswahl kam oder ging.
    fn refresh_pointer(&mut self) {
        let pointer = self.seat.get_pointer().unwrap();
        let under = self.surface_under(self.pointer_location).map(|(s, _)| s);
        if !pointer.is_grabbed() && pointer.current_focus() != under {
            self.pointer_moved(self.pointer_location, self.start_time.elapsed().as_millis() as u32);
        }
    }

    /// Zeigen die Bildschirme gerade ein Standbild?
    pub fn is_frozen(&self) -> bool {
        self.freeze.as_ref().is_some_and(|f| f.shown)
    }

    /// Kürzel gedrückt: erst aufnehmen, dann `nocta-screenshot` starten.
    pub fn take_screenshot(&mut self, area: bool) {
        if self.is_frozen() {
            return; // Auswahl läuft schon
        }
        let frozen = self.freeze_screens(area, None);
        // nocta-screenshot (System): grim/slurp, Datei in ~/Bilder/Bildschirmfotos, Zwischenablage
        let mut cmd = std::process::Command::new("nocta-screenshot");
        if area {
            cmd.arg("--bereich");
        }
        if frozen {
            cmd.env("NOCTA_FROZEN", "1");
        }
        // Bildschirm unter dem Zeiger, auch wenn der Zeiger gleich weiterwandert
        if let Some(o) = self.space.output_under(self.pointer_location).next() {
            cmd.env("NOCTA_SHOT_OUTPUT", o.name());
        }
        match cmd.spawn() {
            Ok(mut child) => {
                if let Some(f) = self.freeze.as_mut() {
                    f.pid = Some(child.id());
                }
                std::thread::spawn(move || child.wait());
            }
            Err(e) => {
                tracing::warn!("nocta-screenshot nicht startbar: {e}");
                self.end_freeze();
            }
        }
    }

    pub fn end_freeze(&mut self) {
        if let Some(f) = self.freeze.take() {
            self.needs_redraw = true;
            if f.shown && !self.is_locked() {
                self.refresh_pointer();
            }
            // Inzwischen gedreht? Das Drehen hat auf das Foto gewartet
            self.apply_rotation();
        }
    }

    /// Steht gerade die Anzeige einer GIF-Aufnahme auf einem Bildschirm?
    pub fn recorder_shown(&self) -> bool {
        self.space.outputs().any(|o| layer_map_for_output(o).layers().any(is_recorder))
    }

    /// Alle 16 ms (Uhr in screencopy.rs): Ist die Auswahl vorbei, das Programm fertig?
    pub fn tick_freeze(&mut self) {
        let Some(f) = self.freeze.as_mut() else { return };
        // Das Programm wird von einem Thread abgewartet, ein beendetes steht also nicht mehr in /proc
        if f.pid.is_some_and(|p| !std::path::Path::new(&format!("/proc/{p}")).exists()) {
            return self.end_freeze();
        }
        if !f.shown {
            return;
        }
        let selection = self.space.outputs().any(|o| layer_map_for_output(o).layers().any(is_selection));
        f.selecting |= selection;
        let over = match (f.area, f.selecting) {
            (true, true) => !selection,
            (true, false) => f.since.elapsed() > SELECTION_TIMEOUT,
            (false, _) => f.since.elapsed() > FULL_HOLD,
        };
        if over {
            f.shown = false;
            self.needs_redraw = true;
        }
        if over || selection {
            self.refresh_pointer();
        }
    }

    /// Aufgenommene Pixel eines Bildschirms (B, G, R, A in Modus-Ausrichtung), solange es sie gibt
    pub fn frozen_pixels(&self, output: &Output) -> Option<(u32, u32, Vec<u8>)> {
        let mode = output.current_mode()?.size;
        let s = self.freeze.as_ref()?.shots.iter().find(|s| &s.output == output)?;
        (s.mode == (mode.w as u32, mode.h as u32)).then(|| (s.mode.0, s.mode.1, s.pixels.clone()))
    }
}

/// Was ein angehaltener Bildschirm zeigt: Auswahl über dem Standbild. None = läuft normal.
pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Option<Vec<NoctaElement<R>>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let f = state.freeze.as_ref().filter(|f| f.shown)?;
    let s = f.shots.iter().find(|s| &s.output == output)?;
    let geo = state.space.output_geometry(output)?;
    let scale = output.current_scale().fractional_scale();
    // 1:1 in Gerätepixeln: genau so viel vom Bild, wie die (gerundete) logische Größe ergibt
    let phys = geo.size.to_f64().to_physical(scale).to_i32_round::<i32>();
    let src = Size::from((phys.w.min(s.size.0) as f64, phys.h.min(s.size.1) as f64));
    let still = MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        Point::from((0.0, 0.0)),
        &s.view,
        None,
        Some(Rectangle::from_size(src)),
        Some(geo.size),
        Kind::Unspecified,
    )
    .ok()?;
    let mut out = Vec::new();
    let map = layer_map_for_output(output);
    for l in map.layers().rev().filter(|l| is_selection(l)) {
        let Some(g) = map.layer_geometry(l) else { continue };
        let loc = g.loc.to_physical_precise_round(scale);
        out.extend(
            l.render_elements::<WaylandSurfaceRenderElement<R>>(renderer, loc, Scale::from(scale), 1.0)
                .into_iter()
                .map(NoctaElement::Surface),
        );
    }
    out.push(NoctaElement::Memory(still));
    Some(out)
}
