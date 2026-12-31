//! Bildschirme und einzelne Fenster aufnehmen (D-134): ext-image-copy-capture-v1 mit
//! ext-image-capture-source-v1 und ext-foreign-toplevel-list-v1. Damit teilt nocta-portal in
//! Discord, OBS, Browsern und Teams einen Bildschirm oder ein Fenster. Puffer: Shared Memory.
//!
//! Eine Sitzung nimmt eine Quelle auf. Das erste Bild kommt sofort, jedes weitere erst, wenn sich
//! an der Quelle etwas geändert hat. Fenster werden für sich gezeichnet: ohne Nocta-Rahmen, ohne
//! das, was darüber liegt, und auch dann, wenn sie verdeckt oder minimiert sind. Solange die
//! Sitzung gesperrt ist, ruht die Aufnahme einzelner Fenster.

use crate::render::{self, NoctaElement, SceneCapture, WinElement};
use crate::state::{Backend, Nocta};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement, RescaleRenderElement};
use smithay::backend::renderer::element::AsRenderElements;
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::foreign_toplevel_list::v1::server::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1;
use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::{
    ext_foreign_toplevel_image_capture_source_manager_v1::{self as toplevel_manager, ExtForeignToplevelImageCaptureSourceManagerV1},
    ext_image_capture_source_v1::{self as source, ExtImageCaptureSourceV1},
    ext_output_image_capture_source_manager_v1::{self as output_manager, ExtOutputImageCaptureSourceManagerV1},
};
use smithay::reexports::wayland_protocols::ext::image_copy_capture::v1::server::{
    ext_image_copy_capture_cursor_session_v1::{self as cursor_session, ExtImageCopyCaptureCursorSessionV1},
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{self as manager, ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_output, wl_shm};
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum};
use smithay::utils::{IsAlive, Physical, Point, Scale};
use smithay::wayland::foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// So oft wird die Fensterliste mit Titeln abgeglichen
const LIST_EVERY: Duration = Duration::from_millis(200);

/// Was aufgenommen wird
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Output(Output),
    Window(Window),
    /// Bildschirm oder Fenster gab es beim Anlegen schon nicht mehr
    Gone,
}

struct Session {
    resource: ExtImageCopyCaptureSessionV1,
    target: Target,
    cursor: bool,
    /// Zuletzt gemeldete Größe
    size: (i32, i32),
    /// Stand der Quelle beim zuletzt gelieferten Bild
    seen: Option<u64>,
    stopped: bool,
}

/// Bild einer Sitzung
#[derive(Default)]
pub struct FrameState {
    buffer: Option<WlBuffer>,
    captured: bool,
}

pub struct FrameData {
    session: ExtImageCopyCaptureSessionV1,
    state: Mutex<FrameState>,
}

pub struct CaptureState {
    pub toplevels: ForeignToplevelListState,
    handles: Vec<(Window, ForeignToplevelHandle)>,
    listed_at: Instant,
    sessions: Vec<Session>,
    /// Angeforderte, noch nicht gelieferte Bilder
    waiting: Vec<ExtImageCopyCaptureFrameV1>,
}

impl CaptureState {
    pub fn new(dh: &DisplayHandle) -> Self {
        dh.create_global::<Nocta, ExtOutputImageCaptureSourceManagerV1, ()>(1, ());
        dh.create_global::<Nocta, ExtForeignToplevelImageCaptureSourceManagerV1, ()>(1, ());
        dh.create_global::<Nocta, ExtImageCopyCaptureManagerV1, ()>(1, ());
        CaptureState {
            toplevels: ForeignToplevelListState::new::<Nocta>(dh),
            handles: Vec::new(),
            listed_at: Instant::now(),
            sessions: Vec::new(),
            waiting: Vec::new(),
        }
    }

    pub fn windows(&self) -> impl Iterator<Item = &Window> {
        self.sessions.iter().filter(|s| !s.stopped).filter_map(|s| match &s.target {
            Target::Window(w) => Some(w),
            _ => None,
        })
    }
}

impl ForeignToplevelListHandler for Nocta {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.capture.toplevels
    }
}
smithay::delegate_foreign_toplevel_list!(Nocta);

impl Nocta {
    /// Alle 16 ms (Uhr in screencopy.rs): Fensterliste abgleichen, fällige Bilder liefern
    pub fn tick_capture(&mut self) {
        if self.capture.listed_at.elapsed() >= LIST_EVERY {
            self.capture.listed_at = Instant::now();
            self.sync_toplevels();
        }
        if !self.capture.sessions.is_empty() {
            self.check_sources();
            self.deliver_captures();
        }
    }

    /// Teilbare Fenster: sichtbare von oben nach unten, dann minimierte
    fn sync_toplevels(&mut self) {
        let now: Vec<Window> = self.switch_candidates().into_iter().map(|(w, _)| w).filter(|w| w.alive()).collect();
        let (keep, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.capture.handles).into_iter().partition(|(w, _)| now.contains(w));
        for (_, h) in gone {
            self.capture.toplevels.remove_toplevel(&h);
        }
        self.capture.handles = keep;
        for w in now {
            let (title, app) = (crate::decorations::window_title(&w), Nocta::app_id_of(&w));
            if let Some((_, h)) = self.capture.handles.iter().find(|(o, _)| *o == w) {
                if h.title() != title || h.app_id() != app {
                    h.send_title(&title);
                    h.send_app_id(&app);
                    h.send_done();
                }
            } else {
                let h = self.capture.toplevels.new_toplevel::<Nocta>(title, app);
                self.capture.handles.push((w, h));
            }
        }
    }

    /// Größe der Quelle in Gerätepixeln; None = es gibt sie nicht mehr
    fn capture_size(&self, target: &Target) -> Option<(i32, i32)> {
        match target {
            Target::Output(o) => {
                self.space.outputs().find(|x| *x == o)?;
                o.current_mode().map(|m| (m.size.w, m.size.h))
            }
            Target::Window(w) => {
                let known = self.space.elements().any(|e| e == w) || self.minimized.iter().any(|(m, _)| m == w);
                if !w.alive() || !known {
                    return None;
                }
                let s = w.geometry().size.to_f64().to_physical(self.window_scale(w)).to_i32_round::<i32>();
                Some((s.w.max(1), s.h.max(1)))
            }
            Target::Gone => None,
        }
    }

    fn window_scale(&self, w: &Window) -> f64 {
        self.output_of_window(w).map_or(1.0, |o| o.current_scale().fractional_scale())
    }

    /// Größenwechsel und Ende der Quellen an die Sitzungen melden
    fn check_sources(&mut self) {
        for i in 0..self.capture.sessions.len() {
            let s = &self.capture.sessions[i];
            if s.stopped {
                continue;
            }
            let size = self.capture_size(&s.target);
            let s = &mut self.capture.sessions[i];
            match size {
                None => {
                    s.stopped = true;
                    s.resource.stopped();
                }
                Some(size) if size != s.size => {
                    s.size = size;
                    s.seen = None;
                    announce(&s.resource, size);
                }
                Some(_) => {}
            }
        }
    }

    /// Wartende Bilder liefern, deren Quelle sich geändert hat
    fn deliver_captures(&mut self) {
        for f in std::mem::take(&mut self.capture.waiting) {
            if !f.is_alive() {
                continue;
            }
            let Some(d) = f.data::<FrameData>() else { continue };
            let Some(i) = self.capture.sessions.iter().position(|s| s.resource == d.session) else {
                f.failed(FailureReason::Stopped);
                continue;
            };
            let s = &self.capture.sessions[i];
            if s.stopped {
                f.failed(FailureReason::Stopped);
                continue;
            }
            let (target, cursor, size, seen) = (s.target.clone(), s.cursor, s.size, s.seen);
            let is_window = matches!(target, Target::Window(_));
            if is_window && self.is_locked() {
                self.capture.waiting.push(f);
                continue;
            }
            // Fenster vergleicht capture_window selbst, weil es dafür die Elemente braucht
            let now = match &target {
                Target::Output(o) => self.screencopy.renders(o) + 1,
                _ => 0,
            };
            if !is_window && seen == Some(now) {
                self.capture.waiting.push(f);
                continue;
            }
            let Some(buffer) = d.state.lock().unwrap().buffer.clone() else {
                f.failed(FailureReason::Unknown);
                continue;
            };
            if !fits(&buffer, size) {
                f.failed(FailureReason::BufferConstraints);
                continue;
            }
            let shot = match &target {
                Target::Output(o) => self.capture_screen(o, cursor).map(|px| Some((now, px))),
                Target::Window(w) => self.capture_window(w, size, cursor, seen),
                Target::Gone => Err("Quelle fehlt".into()),
            };
            match shot {
                // Fenster unverändert
                Ok(None) => self.capture.waiting.push(f),
                Ok(Some((key, px))) if write(&buffer, size, &px) => {
                    self.capture.sessions[i].seen = Some(key);
                    let t: Duration = smithay::utils::Clock::<smithay::utils::Monotonic>::new().now().into();
                    f.transform(wl_output::Transform::Normal);
                    f.damage(0, 0, size.0, size.1);
                    f.presentation_time((t.as_secs() >> 32) as u32, t.as_secs() as u32, t.subsec_nanos());
                    f.ready();
                    self.screencopy.delivered += 1;
                }
                Ok(Some(_)) => f.failed(FailureReason::BufferConstraints),
                Err(e) => {
                    tracing::warn!("Aufnahme fehlgeschlagen: {e}");
                    f.failed(FailureReason::Unknown);
                }
            }
        }
    }

    fn capture_screen(&mut self, output: &Output, cursor: bool) -> Result<Vec<u8>, String> {
        if let Some((_, _, px)) = self.frozen_pixels(output) {
            return Ok(px);
        }
        let _w = crate::watchdog::enter(crate::watchdog::Stage::Capture);
        let mut backend = std::mem::replace(&mut self.backend, Backend::None);
        let shot = match &mut backend {
            Backend::Drm(b) => screen_pixels(&mut b.renderer, self, output, cursor),
            Backend::Headless(b) => screen_pixels(&mut b.renderer, self, output, cursor),
            Backend::HeadlessGles(b) => screen_pixels(&mut b.renderer, self, output, cursor),
            _ => None,
        };
        self.backend = backend;
        shot.ok_or_else(|| "Bildschirm nicht auslesbar".into())
    }

    fn capture_window(&mut self, w: &Window, size: (i32, i32), cursor: bool, seen: Option<u64>) -> Result<Option<(u64, Vec<u8>)>, String> {
        let _w = crate::watchdog::enter(crate::watchdog::Stage::Capture);
        let mut backend = std::mem::replace(&mut self.backend, Backend::None);
        let shot = match &mut backend {
            Backend::Drm(b) => window_pixels(&mut b.renderer, self, w, size, cursor, seen),
            Backend::Headless(b) => window_pixels(&mut b.renderer, self, w, size, cursor, seen),
            Backend::HeadlessGles(b) => window_pixels(&mut b.renderer, self, w, size, cursor, seen),
            _ => Err("Aufnahme in diesem Backend nicht möglich".into()),
        };
        self.backend = backend;
        shot
    }

    /// Aufgenommene minimierte Fenster bekommen Frame-Callbacks, sonst stünde das geteilte Bild
    pub fn capture_send_frames(&self, output: &Output, time: Duration) {
        for w in self.capture.windows().filter(|w| !self.space.elements().any(|e| e == *w)) {
            w.send_frame(output, time, Some(Duration::ZERO), |_, _| Some(output.clone()));
        }
    }

    fn add_session(&mut self, resource: ExtImageCopyCaptureSessionV1, target: Target, cursor: bool) {
        let size = self.capture_size(&target);
        match size {
            Some(s) => announce(&resource, s),
            None => resource.stopped(),
        }
        self.capture.sessions.push(Session {
            resource,
            target,
            cursor,
            size: size.unwrap_or_default(),
            seen: None,
            stopped: size.is_none(),
        });
    }
}

fn announce(s: &ExtImageCopyCaptureSessionV1, (w, h): (i32, i32)) {
    s.buffer_size(w as u32, h as u32);
    s.shm_format(wl_shm::Format::Xrgb8888);
    s.shm_format(wl_shm::Format::Argb8888);
    s.done();
}

/// Bildschirm samt Zeiger, B, G, R, A in Ausrichtung des Modus
fn screen_pixels<R>(renderer: &mut R, state: &Nocta, output: &Output, cursor: bool) -> Option<Vec<u8>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let size = output.current_transform().transform_size(output.current_mode()?.size);
    let elements = crate::mirror::source_elements(renderer, state, output, cursor);
    let px = renderer.capture_scene(&elements, (size.w, size.h), output.current_scale().fractional_scale())?;
    Some(crate::freeze::to_mode_orientation(px, (size.w, size.h), output.current_transform()).2)
}

/// Fensterinhalt mit seinen Menüs, B, G, R, A. `Ok(None)`: seit `seen` unverändert.
fn window_pixels<R>(
    renderer: &mut R,
    state: &Nocta,
    w: &Window,
    size: (i32, i32),
    cursor: bool,
    seen: Option<u64>,
) -> Result<Option<(u64, Vec<u8>)>, String>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let scale = state.window_scale(w);
    let origin = w.geometry().loc.to_f64().to_physical(scale).to_i32_round::<i32>();
    let mut elements: Vec<NoctaElement<R>> = Vec::new();
    if cursor {
        elements.extend(cursor_over(renderer, state, w, scale));
    }
    let content: Vec<WaylandSurfaceRenderElement<R>> =
        w.render_elements(renderer, Point::from((-origin.x, -origin.y)), Scale::from(scale), 1.0);
    elements.extend(content.into_iter().map(NoctaElement::Surface));
    let key = render::scene_key(&elements, size, scale);
    if seen == Some(key) {
        return Ok(None);
    }
    renderer.capture_scene(&elements, size, scale).map(|px| Some((key, px))).ok_or_else(|| "Fenster nicht auslesbar".into())
}

/// Der Zeiger, wenn er über diesem (obersten) Fenster steht, auf dessen Ecke bezogen
fn cursor_over<R>(renderer: &mut R, state: &Nocta, w: &Window, scale: f64) -> Vec<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let (Some(output), Some(loc)) = (state.output_of_window(w), state.space.element_location(w)) else { return Vec::new() };
    let under = state.space.elements().rev().find(|e| {
        let at = state.space.element_location(e).unwrap_or_default();
        smithay::utils::Rectangle::new(at, e.geometry().size).to_f64().contains(state.pointer_location)
    });
    let Some(geo) = state.space.output_geometry(&output).filter(|_| under == Some(w)) else { return Vec::new() };
    let off: Point<i32, Physical> = (geo.loc - loc).to_f64().to_physical(scale).to_i32_round();
    crate::pointer_fx::elements(renderer, state, &output, true, None)
        .into_iter()
        .filter_map(|e| {
            let moved = |e: WinElement<R>| {
                let r = RescaleRenderElement::from_element(e, (0, 0).into(), Scale::from(1.0));
                NoctaElement::Anim(RelocateRenderElement::from_element(r, off, Relocate::Relative))
            };
            match e {
                NoctaElement::Memory(m) => Some(moved(WinElement::Memory(m))),
                NoctaElement::Surface(s) => Some(moved(WinElement::Surface(s))),
                _ => None,
            }
        })
        .collect()
}

/// Shared-Memory-Puffer in passender Größe und Farbreihenfolge?
fn fits(buffer: &WlBuffer, (w, h): (i32, i32)) -> bool {
    smithay::wayland::shm::with_buffer_contents(buffer, |_, _, d| {
        d.width == w && d.height == h && d.stride >= w * 4 && matches!(d.format, wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888)
    })
    .unwrap_or(false)
}

fn write(buffer: &WlBuffer, (w, h): (i32, i32), px: &[u8]) -> bool {
    let row = w as usize * 4;
    if px.len() < row * h as usize {
        return false;
    }
    smithay::wayland::shm::with_buffer_contents_mut(buffer, |ptr, len, d| {
        let (off, stride) = (d.offset as usize, d.stride as usize);
        if stride < row || off + stride * (h as usize - 1) + row > len {
            return false;
        }
        for (y, line) in px.chunks_exact(row).take(h as usize).enumerate() {
            // SAFETY: ptr zeigt auf den gemappten Pool mit `len` Bytes; die letzte Zeile endet davor (geprüft).
            unsafe { std::ptr::copy_nonoverlapping(line.as_ptr(), ptr.add(off + y * stride), row) };
        }
        true
    })
    .unwrap_or(false)
}

macro_rules! global {
    ($t:ty) => {
        impl GlobalDispatch<$t, ()> for Nocta {
            fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, r: New<$t>, _: &(), init: &mut DataInit<'_, Self>) {
                init.init(r, ());
            }
        }
    };
}
global!(ExtOutputImageCaptureSourceManagerV1);
global!(ExtForeignToplevelImageCaptureSourceManagerV1);
global!(ExtImageCopyCaptureManagerV1);

impl Dispatch<ExtOutputImageCaptureSourceManagerV1, ()> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ExtOutputImageCaptureSourceManagerV1,
        req: output_manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let output_manager::Request::CreateSource { source, output } = req {
            let target = state.space.outputs().find(|o| o.owns(&output)).cloned().map_or(Target::Gone, Target::Output);
            init.init(source, target);
        }
    }
}

impl Dispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ExtForeignToplevelImageCaptureSourceManagerV1,
        req: toplevel_manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let toplevel_manager::Request::CreateSource { source, toplevel_handle } = req {
            let target = state.window_of_handle(&toplevel_handle).map_or(Target::Gone, Target::Window);
            init.init(source, target);
        }
    }
}

impl Nocta {
    fn window_of_handle(&self, h: &ExtForeignToplevelHandleV1) -> Option<Window> {
        let id = ForeignToplevelHandle::from_resource(h)?.identifier();
        self.capture.handles.iter().find(|(_, h)| h.identifier() == id).map(|(w, _)| w.clone())
    }
}

impl Dispatch<ExtImageCaptureSourceV1, Target> for Nocta {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ExtImageCaptureSourceV1,
        _: source::Request,
        _: &Target,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<ExtImageCopyCaptureManagerV1, ()> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        m: &ExtImageCopyCaptureManagerV1,
        req: manager::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match req {
            manager::Request::CreateSession { session, source, options } => {
                let session = init.init(session, ());
                let WEnum::Value(options) = options else {
                    m.post_error(manager::Error::InvalidOption, "unbekannte Option");
                    return;
                };
                let target = source.data::<Target>().cloned().unwrap_or(Target::Gone);
                state.add_session(session, target, options.contains(Options::PaintCursors));
            }
            // Zeiger als eigenes Bild gibt es nicht: Die Sitzung meldet sofort „beendet“
            manager::Request::CreatePointerCursorSession { session, .. } => {
                init.init(session, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ExtImageCopyCaptureCursorSessionV1,
        req: cursor_session::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let cursor_session::Request::GetCaptureSession { session } = req {
            let session = init.init(session, ());
            state.add_session(session, Target::Gone, false);
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Nocta {
    fn request(
        _: &mut Self,
        _: &Client,
        s: &ExtImageCopyCaptureSessionV1,
        req: session::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let session::Request::CreateFrame { frame } = req {
            init.init(frame, FrameData { session: s.clone(), state: Default::default() });
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, s: &ExtImageCopyCaptureSessionV1, _: &()) {
        state.capture.sessions.retain(|x| x.resource != *s);
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, FrameData> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        f: &ExtImageCopyCaptureFrameV1,
        req: frame::Request,
        d: &FrameData,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let mut st = d.state.lock().unwrap();
        match req {
            frame::Request::Destroy => {}
            _ if st.captured => f.post_error(frame::Error::AlreadyCaptured, "Aufnahme läuft schon"),
            frame::Request::AttachBuffer { buffer } => st.buffer = Some(buffer),
            frame::Request::DamageBuffer { x, y, width, height } if x < 0 || y < 0 || width <= 0 || height <= 0 => {
                f.post_error(frame::Error::InvalidBufferDamage, "ungültiger Bereich");
            }
            // Es wird immer das ganze Bild geschrieben
            frame::Request::DamageBuffer { .. } => {}
            frame::Request::Capture => {
                if st.buffer.is_none() {
                    f.post_error(frame::Error::NoBuffer, "kein Puffer");
                    return;
                }
                st.captured = true;
                state.capture.waiting.push(f.clone());
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, f: &ExtImageCopyCaptureFrameV1, _: &FrameData) {
        state.capture.waiting.retain(|x| x != f);
    }
}
