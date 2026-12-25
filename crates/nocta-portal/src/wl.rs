//! Aufnahme über den Compositor: Liste der Bildschirme und Fenster, Sitzung und Einzelbilder
//! (ext-image-copy-capture-v1, im Compositor capture.rs).

use nocta_i18n::tr;
use serde::{Deserialize, Serialize};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self as handle, ExtForeignToplevelHandleV1},
    ext_foreign_toplevel_list_v1::{self as list, ExtForeignToplevelListV1},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1, ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
};

/// Arten von Quellen, wie im Portal nummeriert
pub const SCREEN: u32 = 1;
pub const WINDOW: u32 = 2;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Was geteilt wird
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// Name des Ausgangs
    Screen(String),
    /// Kennung aus ext-foreign-toplevel-list (gilt in allen Programmen)
    Window(String),
}

pub struct Screen {
    pub output: wl_output::WlOutput,
    pub name: String,
    pub model: String,
    pub size: (i32, i32),
}

pub struct Win {
    handle: ExtForeignToplevelHandleV1,
    pub id: String,
    pub title: String,
    pub app_id: String,
}

/// Wie das zuletzt angeforderte Bild ausging
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    Ready,
    /// Quelle hat inzwischen eine andere Größe
    Resized,
    Failed,
}

#[derive(Default)]
pub struct State {
    pub screens: Vec<Screen>,
    pub windows: Vec<Win>,
    pending_size: (u32, u32),
    /// Größe der Quelle, sobald bekannt
    pub size: Option<(u32, u32)>,
    pub stopped: bool,
    pub outcome: Option<Outcome>,
}

/// Bildspeicher, den der Compositor füllt
pub struct Shot {
    pub size: (u32, u32),
    map: memmap2::MmapMut,
    buffer: wl_buffer::WlBuffer,
}

impl Shot {
    /// B, G, R, X, Zeilen ohne Lücke
    pub fn pixels(&self) -> &[u8] {
        &self.map
    }
}

impl Drop for Shot {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

pub struct Capture {
    pub conn: Connection,
    pub queue: EventQueue<State>,
    pub state: State,
    shm: wl_shm::WlShm,
    manager: ExtImageCopyCaptureManagerV1,
    outputs: ExtOutputImageCaptureSourceManagerV1,
    toplevels: ExtForeignToplevelImageCaptureSourceManagerV1,
    session: Option<ExtImageCopyCaptureSessionV1>,
    frame: Option<ExtImageCopyCaptureFrameV1>,
}

impl Capture {
    pub fn connect() -> Res<Self> {
        let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let missing = |_| tr("Der Compositor kann keine Aufnahmen (ext-image-copy-capture fehlt)");
        let shm = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let manager = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let outputs = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let toplevels = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let _list: ExtForeignToplevelListV1 = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
        let mut state = State::default();
        for g in globals.contents().clone_list().iter().filter(|g| g.interface == "wl_output" && g.version >= 4) {
            let output = globals.registry().bind(g.name, 4, &qh, ());
            state.screens.push(Screen { output, name: String::new(), model: String::new(), size: (0, 0) });
        }
        queue.roundtrip(&mut state)?;
        queue.roundtrip(&mut state)?;
        Ok(Capture { conn, queue, state, shm, manager, outputs, toplevels, session: None, frame: None })
    }

    /// Gibt es diese Quelle (noch)?
    pub fn has(&self, pick: &Pick) -> bool {
        match pick {
            Pick::Screen(n) => self.state.screens.iter().any(|s| s.name == *n),
            Pick::Window(id) => self.state.windows.iter().any(|w| w.id == *id),
        }
    }

    /// Aufnahme einer Quelle beginnen und auf ihre Größe warten. Eine frühere Sitzung endet.
    pub fn start(&mut self, pick: &Pick, cursor: bool) -> Res<(u32, u32)> {
        self.stop();
        let qh = self.queue.handle();
        let source = match pick {
            Pick::Screen(n) => {
                let s = self.state.screens.iter().find(|s| s.name == *n).ok_or(tr("Bildschirm gibt es nicht mehr"))?;
                self.outputs.create_source(&s.output, &qh, ())
            }
            Pick::Window(id) => {
                let w = self.state.windows.iter().find(|w| w.id == *id).ok_or(tr("Fenster gibt es nicht mehr"))?;
                self.toplevels.create_source(&w.handle, &qh, ())
            }
        };
        let options = if cursor { Options::PaintCursors } else { Options::empty() };
        self.session = Some(self.manager.create_session(&source, options, &qh, ()));
        source.destroy();
        self.queue.roundtrip(&mut self.state)?;
        match self.state.size {
            Some(s) if !self.state.stopped => Ok(s),
            _ => Err(tr("Quelle lässt sich nicht aufnehmen").into()),
        }
    }

    pub fn stop(&mut self) {
        if let Some(f) = self.frame.take() {
            f.destroy();
        }
        if let Some(s) = self.session.take() {
            s.destroy();
        }
        (self.state.size, self.state.stopped, self.state.outcome) = (None, false, None);
    }

    pub fn alloc(&self, size: (u32, u32)) -> Res<Shot> {
        let len = size.0 as usize * size.1 as usize * 4;
        // SAFETY: gültiger, nullterminierter Name; der Rückgabewert wird geprüft.
        let fd = unsafe { libc::memfd_create(c"nocta-portal".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: fd kam eben aus memfd_create und gehört niemandem sonst.
        let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        file.set_len(len as u64)?;
        // SAFETY: Den Speicher ändert sonst nur der Compositor, und nur zwischen capture und ready.
        let map = unsafe { memmap2::MmapMut::map_mut(&file)? };
        let qh = self.queue.handle();
        let pool = self.shm.create_pool(file.as_fd(), i32::try_from(len)?, &qh, ());
        let buffer = pool.create_buffer(0, size.0 as i32, size.1 as i32, size.0 as i32 * 4, wl_shm::Format::Xrgb8888, &qh, ());
        pool.destroy();
        Ok(Shot { size, map, buffer })
    }

    /// Nächstes Bild anfordern; der Compositor liefert es, sobald sich etwas geändert hat.
    pub fn request(&mut self, into: &Shot) {
        let Some(s) = &self.session else { return };
        if let Some(f) = self.frame.take() {
            f.destroy();
        }
        self.state.outcome = None;
        let f = s.create_frame(&self.queue.handle(), ());
        f.attach_buffer(&into.buffer);
        f.damage_buffer(0, 0, into.size.0 as i32, into.size.1 as i32);
        f.capture();
        self.frame = Some(f);
    }

    /// Angefordertes Bild zurückziehen. Danach schreibt der Compositor nicht mehr hinein.
    pub fn cancel(&mut self) -> Res<()> {
        if let Some(f) = self.frame.take() {
            f.destroy();
            self.queue.roundtrip(&mut self.state)?;
        }
        self.state.outcome = None;
        Ok(())
    }

    /// Ein einzelnes Bild (Vorschau)
    pub fn grab(&mut self, pick: &Pick) -> Res<Shot> {
        let size = self.start(pick, false)?;
        let shot = self.alloc(size)?;
        self.request(&shot);
        while self.state.outcome.is_none() && !self.state.stopped {
            self.queue.blocking_dispatch(&mut self.state)?;
        }
        let ok = self.state.outcome == Some(Outcome::Ready);
        self.stop();
        ok.then_some(shot).ok_or_else(|| tr("keine Vorschau").into())
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(st: &mut Self, o: &wl_output::WlOutput, ev: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(s) = st.screens.iter_mut().find(|s| s.output == *o) else { return };
        match ev {
            wl_output::Event::Name { name } => s.name = name,
            wl_output::Event::Geometry { make, model, .. } => s.model = format!("{make} {model}").trim().to_string(),
            wl_output::Event::Mode { flags: WEnum::Value(f), width, height, .. } if f.contains(wl_output::Mode::Current) => {
                s.size = (width, height);
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for State {
    fn event(st: &mut Self, _: &ExtForeignToplevelListV1, ev: list::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let list::Event::Toplevel { toplevel } = ev {
            st.windows.push(Win { handle: toplevel, id: String::new(), title: String::new(), app_id: String::new() });
        }
    }
    event_created_child!(State, ExtForeignToplevelListV1, [list::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ())]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for State {
    fn event(st: &mut Self, h: &ExtForeignToplevelHandleV1, ev: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let handle::Event::Closed = ev {
            st.windows.retain(|w| w.handle != *h);
            h.destroy();
            return;
        }
        let Some(w) = st.windows.iter_mut().find(|w| w.handle == *h) else { return };
        match ev {
            handle::Event::Title { title } => w.title = title,
            handle::Event::AppId { app_id } => w.app_id = app_id,
            handle::Event::Identifier { identifier } => w.id = identifier,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for State {
    fn event(st: &mut Self, s: &ExtImageCopyCaptureSessionV1, ev: session::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // Nachzügler einer schon beendeten Sitzung
        if !s.is_alive() {
            return;
        }
        match ev {
            session::Event::BufferSize { width, height } => st.pending_size = (width, height),
            session::Event::Done => st.size = Some(st.pending_size),
            session::Event::Stopped => st.stopped = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for State {
    fn event(st: &mut Self, f: &ExtImageCopyCaptureFrameV1, ev: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if !f.is_alive() {
            return;
        }
        match ev {
            frame::Event::Ready => st.outcome = Some(Outcome::Ready),
            frame::Event::Failed { reason: WEnum::Value(FailureReason::BufferConstraints) } => st.outcome = Some(Outcome::Resized),
            frame::Event::Failed { .. } => st.outcome = Some(Outcome::Failed),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ExtImageCaptureSourceV1);
delegate_noop!(State: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(State: ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(State: ExtImageCopyCaptureManagerV1);
