//! Laufende Freigabe: Bilder vom Compositor holen und als PipeWire-Strom anbieten.
//!
//! Der Strom gibt den Takt vor (DRIVER): Ein Bild geht hinaus, wenn sich die Quelle geändert hat,
//! höchstens so oft, wie die App es will. Steht das Bild still, kommt das letzte einmal je Sekunde
//! noch einmal, damit spät zugeschaltete Empfänger nicht vor Schwarz sitzen. Ändert ein Fenster
//! seine Größe, wird das Format neu ausgehandelt.

use crate::wl::{Capture, Outcome, Pick, Shot};
use nocta_i18n::tr;
use pipewire as pw;
use pw::spa::param::format::{FormatProperties, MediaSubtype, MediaType};
use pw::spa::param::video::{VideoFormat, VideoInfoRaw};
use pw::spa::param::ParamType;
use pw::spa::pod::{self, Pod, Value};
use pw::spa::utils::{Direction, Fraction, Rectangle, SpaTypes};
use pw::stream::{StreamFlags, StreamState};
use std::cell::RefCell;
use std::os::fd::{AsFd, AsRawFd};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Mehr Bilder je Sekunde gibt es nicht
const MAX_FPS: u32 = 60;
/// Stillstehendes Bild wiederholen
const REPEAT: Duration = Duration::from_secs(1);

// spa/param/buffers.h
const BUFFERS_BUFFERS: u32 = 1;
const BUFFERS_BLOCKS: u32 = 2;
const BUFFERS_SIZE: u32 = 3;
const BUFFERS_STRIDE: u32 = 4;
const BUFFERS_DATA_TYPE: u32 = 6;
// spa/buffer/buffer.h: SPA_DATA_MemFd als Bit
const MEM_FD: i32 = 1 << 2;

/// Gestartete Freigabe
#[derive(Debug, Clone, Copy)]
pub struct Started {
    pub node: u32,
    pub size: (u32, u32),
}

struct Shared {
    /// Ausgehandelte Größe
    size: Option<(u32, u32)>,
    interval: Duration,
    streaming: bool,
    error: Option<String>,
}

fn bytes(v: &Value) -> Vec<u8> {
    pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), v).expect("Pod im Speicher").0.into_inner()
}

/// Angebotenes Format: feste Größe, Bildrate nach Bedarf
fn format((width, height): (u32, u32)) -> Vec<u8> {
    let fps = |num| Fraction { num, denom: 1 };
    bytes(&Value::Object(pod::object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        pod::property!(FormatProperties::VideoFormat, Choice, Enum, Id, VideoFormat::BGRx, VideoFormat::BGRx, VideoFormat::BGRA),
        pod::property!(FormatProperties::VideoSize, Rectangle, Rectangle { width, height }),
        pod::property!(FormatProperties::VideoFramerate, Fraction, fps(0)),
        pod::property!(FormatProperties::VideoMaxFramerate, Choice, Range, Fraction, fps(MAX_FPS), fps(1), fps(MAX_FPS)),
    )))
}

fn buffers((w, h): (u32, u32)) -> Vec<u8> {
    let int = |key, v| pod::Property::new(key, Value::Int(v));
    bytes(&Value::Object(pod::Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            pod::Property::new(
                BUFFERS_BUFFERS,
                Value::Choice(pod::ChoiceValue::Int(pw::spa::utils::Choice(
                    pw::spa::utils::ChoiceFlags::empty(),
                    pw::spa::utils::ChoiceEnum::Range { default: 4, min: 2, max: 8 },
                ))),
            ),
            int(BUFFERS_BLOCKS, 1),
            int(BUFFERS_SIZE, (w * h * 4) as i32),
            int(BUFFERS_STRIDE, (w * 4) as i32),
            pod::Property::new(
                BUFFERS_DATA_TYPE,
                Value::Choice(pod::ChoiceValue::Int(pw::spa::utils::Choice(
                    pw::spa::utils::ChoiceFlags::empty(),
                    pw::spa::utils::ChoiceEnum::Flags { default: MEM_FD, flags: vec![] },
                ))),
            ),
        ],
    }))
}

/// Memfd für einen PipeWire-Puffer anlegen. Das macht der Dienst selbst, weil PipeWire sonst
/// Speicher der Art MemPtr verteilt, und den verwirft Chromium (also auch Discord) stillschweigend.
fn add_buffer(buf: *mut pw::sys::pw_buffer, size: Option<(u32, u32)>) -> Res<()> {
    let (w, h) = size.ok_or("Puffer ohne Format")?;
    let len = (w * h * 4) as usize;
    // SAFETY: PipeWire übergibt einen gültigen Puffer mit einem Datenblock (BUFFERS_BLOCKS = 1),
    // der bis remove_buffer lebt. Deskriptor und Abbildung gehören ihm danach allein.
    unsafe {
        let b = &*(*buf).buffer;
        if b.n_datas == 0 {
            return Err("Puffer ohne Datenblock".into());
        }
        let d = &mut *b.datas;
        let fd = libc::memfd_create(c"nocta-portal-strom".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let map = match libc::ftruncate(fd, len as i64) {
            0 => libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0),
            _ => libc::MAP_FAILED,
        };
        if map == libc::MAP_FAILED {
            let e = std::io::Error::last_os_error();
            libc::close(fd);
            return Err(e.into());
        }
        d.type_ = pw::spa::sys::SPA_DATA_MemFd;
        d.flags = pw::spa::sys::SPA_DATA_FLAG_READWRITE;
        d.fd = fd.into();
        d.mapoffset = 0;
        d.maxsize = len as u32;
        d.data = map;
    }
    Ok(())
}

fn remove_buffer(buf: *mut pw::sys::pw_buffer) {
    // SAFETY: Gegenstück zu add_buffer; `data` ist nur gesetzt, wenn dort alles geklappt hat.
    unsafe {
        let b = &*(*buf).buffer;
        if b.n_datas == 0 || (*b.datas).data.is_null() {
            return;
        }
        let d = &mut *b.datas;
        libc::munmap(d.data, d.maxsize as usize);
        libc::close(d.fd as i32);
        (d.data, d.fd) = (std::ptr::null_mut(), -1);
    }
}

/// Abstand zwischen zwei Bildern bei der gewünschten Höchstrate
fn interval(max: Fraction) -> Duration {
    let fps = if max.denom == 0 || max.num == 0 { MAX_FPS as f64 } else { max.num as f64 / max.denom as f64 };
    Duration::from_secs_f64(1.0 / fps.clamp(1.0, MAX_FPS as f64))
}

/// Teilt `pick`, bis `stop` gesetzt wird, die Quelle verschwindet oder PipeWire wegfällt.
/// `started` erfährt einmal, unter welcher Nummer der Strom läuft.
pub fn run(pick: &Pick, cursor: bool, stop: &Arc<AtomicBool>, started: impl FnOnce(Started)) -> Res<()> {
    let mut cap = Capture::connect()?;
    let mut size = cap.start(pick, cursor)?;
    let mut shot = cap.alloc(size)?;

    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main, None)?;
    let core = context.connect_rc(None).map_err(|e| format!("PipeWire nicht erreichbar: {e}"))?;
    let shared =
        Rc::new(RefCell::new(Shared { size: None, interval: interval(Fraction { num: 0, denom: 1 }), streaming: false, error: None }));
    let failed = shared.clone();
    let _core = core
        .add_listener_local()
        .error(move |id, _, res, msg| {
            if id == pw::core::PW_ID_CORE {
                failed.borrow_mut().error = Some(format!("PipeWire: {msg} ({res})"));
            }
        })
        .register();
    let props = pw::properties::properties! {
        *pw::keys::MEDIA_CLASS => "Video/Source",
        *pw::keys::MEDIA_ROLE => "Screen",
        *pw::keys::NODE_NAME => "nocta-portal",
        *pw::keys::NODE_DESCRIPTION => tr("Bildschirmfreigabe"),
    };
    let stream = pw::stream::StreamRc::new(core, "nocta-portal", props)?;
    let (a, b, c) = (shared.clone(), shared.clone(), shared.clone());
    let _listener = stream
        .add_local_listener::<()>()
        .state_changed(move |_, _, _, new| {
            let mut s = a.borrow_mut();
            s.streaming = matches!(new, StreamState::Streaming);
            if let StreamState::Error(e) = new {
                s.error = Some(format!("PipeWire-Strom: {e}"));
            }
        })
        .param_changed(move |stream, _, id, param| {
            let Some(param) = param.filter(|_| id == ParamType::Format.as_raw()) else { return };
            let mut info = VideoInfoRaw::new();
            if info.parse(param).is_err() {
                return;
            }
            let size = (info.size().width, info.size().height);
            {
                let mut s = b.borrow_mut();
                s.size = Some(size);
                s.interval = interval(info.max_framerate());
            }
            let v = buffers(size);
            if let Err(e) = stream.update_params(&mut [Pod::from_bytes(&v).expect("Pod")]) {
                b.borrow_mut().error = Some(format!("PipeWire-Puffer: {e}"));
            }
        })
        .add_buffer(move |_, _, buf| {
            let size = c.borrow().size;
            if let Err(e) = add_buffer(buf, size) {
                c.borrow_mut().error = Some(format!("PipeWire-Puffer: {e}"));
            }
        })
        .remove_buffer(|_, _, buf| remove_buffer(buf))
        .register()?;
    let f = format(size);
    stream.connect(Direction::Output, None, StreamFlags::DRIVER | StreamFlags::ALLOC_BUFFERS, &mut [Pod::from_bytes(&f).expect("Pod")])?;

    let mut started = Some(started);
    let mut in_flight = false;
    let mut have = false; // `shot` enthält ein vollständiges Bild
    let mut asked = Instant::now() - REPEAT;
    let mut pushed: Option<Instant> = None;
    let mut wait = Duration::ZERO;
    while !stop.load(Ordering::Relaxed) {
        wait_readable(&mut cap, &main, wait)?;
        main.loop_().iterate(pw::loop_::Timeout::Finite(Duration::ZERO));
        if let Some(e) = shared.borrow_mut().error.take() {
            return Err(e.into());
        }
        if cap.state.stopped {
            return Ok(()); // Fenster geschlossen, Bildschirm abgesteckt
        }
        if started.is_some() && stream.node_id() != u32::MAX && matches!(stream.state(), StreamState::Paused | StreamState::Streaming) {
            started.take().unwrap()(Started { node: stream.node_id(), size });
        }

        // Neue Größe: anderes Format anbieten, laufendes Bild verfällt
        if let Some(new) = cap.state.size.filter(|s| *s != size) {
            size = new;
            shot = cap.alloc(size)?;
            (in_flight, have) = (false, false);
            cap.state.outcome = None;
            let f = format(size);
            stream.update_params(&mut [Pod::from_bytes(&f).expect("Pod")])?;
        }
        let mut fresh = false;
        if in_flight {
            match cap.state.outcome.take() {
                Some(Outcome::Ready) => (in_flight, have, fresh) = (false, true, true),
                Some(_) => in_flight = false,
                None => {}
            }
        }
        let (streaming, negotiated, interval) = {
            let s = shared.borrow();
            (s.streaming, s.size, s.interval)
        };
        if !streaming {
            // Bis jemand zusieht, nichts aufnehmen; danach sofort ein Bild
            pushed = None;
            wait = Duration::from_millis(100);
            continue;
        }
        if negotiated == Some(size) && have {
            let repeat = pushed.is_none_or(|t| t.elapsed() >= REPEAT);
            if repeat && in_flight {
                // Das wartende Bild könnte mitten im Kopieren in `shot` geschrieben werden
                cap.cancel()?;
                in_flight = false;
            }
            if (fresh || repeat) && push(&stream, &shot) {
                pushed = Some(Instant::now());
            }
        }
        let due = interval.saturating_sub(asked.elapsed());
        if !in_flight && due.is_zero() {
            cap.request(&shot);
            (in_flight, asked) = (true, Instant::now());
        }
        wait = if in_flight { Duration::from_millis(100) } else { interval.saturating_sub(asked.elapsed()) };
    }
    Ok(())
}

/// Bild in einen freien PipeWire-Puffer kopieren und abschicken
fn push(stream: &pw::stream::Stream, shot: &Shot) -> bool {
    let Some(mut buf) = stream.dequeue_buffer() else { return false };
    let Some(d) = buf.datas_mut().first_mut() else { return false };
    let px = shot.pixels();
    let ok = match d.data() {
        Some(to) if to.len() >= px.len() => {
            to[..px.len()].copy_from_slice(px);
            true
        }
        _ => false, // Puffer noch in alter Größe
    };
    let c = d.chunk_mut();
    *c.offset_mut() = 0;
    *c.stride_mut() = shot.size.0 as i32 * 4;
    *c.size_mut() = if ok { px.len() as u32 } else { 0 };
    ok
}

/// Auf Nachrichten von Compositor oder PipeWire warten, höchstens `max`
fn wait_readable(cap: &mut Capture, main: &pw::main_loop::MainLoopRc, max: Duration) -> Res<()> {
    cap.queue.dispatch_pending(&mut cap.state)?;
    cap.conn.flush()?;
    let Some(guard) = cap.queue.prepare_read() else {
        cap.queue.dispatch_pending(&mut cap.state)?;
        return Ok(());
    };
    let fd = |fd: i32| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    let mut fds = [fd(guard.connection_fd().as_raw_fd()), fd(main.loop_().fd().as_fd().as_raw_fd())];
    // Aufrunden, sonst dreht die Schleife bei Bruchteilen einer Millisekunde leer
    let ms = max.as_micros().div_ceil(1000) as i32;
    // SAFETY: gültiges Feld mit zwei Einträgen, beide Deskriptoren sind offen.
    unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
    if fds[0].revents != 0 {
        match guard.read() {
            // Nichts Vollständiges da (PipeWire hatte uns geweckt)
            Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            r => drop(r?),
        }
        cap.queue.dispatch_pending(&mut cap.state)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_follows_the_app_within_limits() {
        let ms = |num, denom| interval(Fraction { num, denom }).as_millis();
        assert_eq!(ms(30, 1), 33);
        assert_eq!(ms(0, 1), 16, "ohne Wunsch: 60 Bilder");
        assert_eq!(ms(240, 1), 16, "nie mehr als 60");
        assert_eq!(ms(1, 4), 1000, "nie weniger als eins");
        assert_eq!(ms(30, 0), 16);
    }

    #[test]
    fn params_are_valid_pods() {
        assert!(Pod::from_bytes(&format((3440, 1440))).is_some());
        assert!(Pod::from_bytes(&buffers((3440, 1440))).is_some());
    }
}
