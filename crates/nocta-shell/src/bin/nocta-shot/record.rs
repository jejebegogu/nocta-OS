//! `nocta-shot --record DATEI SEKUNDEN WAHL…` (D-203): nimmt die Wahl aus der Leiste als GIF oder WebP auf,
//! je nach Endung der Datei.
//!
//! Der Bildschirm läuft dabei normal weiter. Um den Bereich liegt ein Rahmen, daneben eine Pille mit
//! Restzeit und Stopp. Beides steht im Namensraum `recorder`: Der Compositor lässt ihn auf Aufnahmen
//! weg, die Anzeige darf deshalb auch über dem Bereich liegen. Die Bilder holt grim wie beim Foto.
//!
//! Früher aufhören: Stopp anklicken oder die Datei `nocta-record.stop` im Laufzeitordner anlegen (das
//! macht nocta-screenshot, wenn das Kürzel noch einmal kommt).

use super::{premul, LINE};
use nocta_design::tokens;
use nocta_i18n::{pick, tr};
use nocta_shell::canvas::{fade, Canvas, Rect};
use nocta_shell::shot::{self, Point};
use nocta_shell::shotfile::{fit, Format, Movie};
use nocta_shell::text::Weight;
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface, wl_touch};
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, Proxy, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm,
    delegate_subcompositor, delegate_touch,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        touch::TouchHandler,
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
    subcompositor::SubcompositorState,
};
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// Abstand der Bilder: 12,5 je Sekunde
const STEP: Duration = Duration::from_millis(80);
const PILL: (f32, f32) = (196.0, 44.0);
/// Abstand der Pille vom Bereich und vom Bildschirmrand
const GAP: f32 = 12.0;

/// Was aufgenommen wird, wie es die Leiste ausgibt
struct Job {
    grim: Vec<String>,
    /// Ausschnitt in Gerätepixeln
    crop: Option<Rect>,
    /// Freie Form: Breite in Punktmaßen (`None`: Gerätepixel) und Punkte
    form: Option<(Option<f32>, Vec<Point>)>,
    /// Bildschirm und Bereich darauf, in logischen Pixeln über alle Bildschirme hinweg
    output: Option<String>,
    area: Option<Rect>,
}

impl Job {
    fn parse(a: &[String]) -> Option<Job> {
        let to = |v: &str| v.parse::<f32>().ok();
        let job =
            |grim: &[&str]| Job { grim: grim.iter().map(|s| s.to_string()).collect(), crop: None, form: None, output: None, area: None };
        let points = |i: usize| a.get(i).map(|p| shot::points_from_text(p));
        match a.first()?.as_str() {
            "teil" => {
                let mut j = job(&["-o", a.get(1)?]);
                j.crop = Some(Rect::new(to(a.get(2)?)?, to(a.get(3)?)?, to(a.get(4)?)?, to(a.get(5)?)?));
                if let Some(p) = points(6) {
                    j.form = Some((None, p?));
                }
                j.output = Some(a[1].clone());
                Some(j)
            }
            "bereich" | "form" => {
                let (x, y) = a.get(1)?.split_once(',')?;
                let (w, h) = a.get(2)?.split_once('x')?;
                let r = Rect::new(to(x)?, to(y)?, to(w)?, to(h)?);
                let mut j = job(&["-g", &shot::geometry(r)]);
                j.area = Some(r);
                if let Some(p) = points(3) {
                    j.form = Some((Some(r.w), p?));
                }
                Some(j)
            }
            "bildschirm" => {
                let mut j = job(&["-o", a.get(1)?]);
                j.output = Some(a[1].clone());
                Some(j)
            }
            "alles" => Some(job(&[])),
            _ => None,
        }
    }

    fn grab(&self) -> Result<Pixmap, String> {
        let out = std::process::Command::new("grim").args(["-t", "ppm"]).args(&self.grim).arg("-").output();
        let out = out.map_err(|e| format!("grim: {e}"))?;
        if !out.status.success() {
            return Err(format!("grim: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        let all = Rect::new(0.0, 0.0, f32::MAX, f32::MAX);
        let mut img = shot::crop_ppm(&out.stdout, self.crop.unwrap_or(all)).ok_or("Aufnahme nicht lesbar")?;
        if let Some((w, pts)) = &self.form {
            let w = w.unwrap_or(img.width() as f32);
            if !shot::cut_out(&mut img, w, pts) {
                return Err("Form ist leer".into());
            }
        }
        Ok(fit(img))
    }
}

/// Aufnehmen, bis die Zeit um ist oder `stop` kommt; schreibt neben die Datei und benennt dann um
fn capture(job: &Job, file: &str, seconds: f32, stop: &AtomicBool, began: &OnceLock<Instant>) -> Result<(), String> {
    let first = job.grab()?;
    let start = *began.get_or_init(Instant::now);
    let (w, h) = (first.width(), first.height());
    let part = PathBuf::from(format!("{file}.part"));
    let out = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let format = file.rsplit('.').next().and_then(Format::from_key).unwrap_or(Format::Gif);
    // Eigener Thread fürs Packen: Kommt er nicht nach, gibt es weniger Bilder, das Tempo stimmt trotzdem
    let (tx, rx) = mpsc::sync_channel::<(Option<Pixmap>, f32)>(3);
    let writer = std::thread::spawn(move || {
        let mut g = Movie::new(format, BufWriter::new(out), w, h)?;
        let mut end = 0.0;
        for (img, at) in rx {
            end = at;
            if let Some(img) = img {
                let rgba: Vec<u8> =
                    img.pixels().iter().map(|p| p.demultiply()).flat_map(|c| [c.red(), c.green(), c.blue(), c.alpha()]).collect();
                g.frame(&rgba, at)?;
            }
        }
        let mut f = g.finish(end)?;
        std::io::Write::flush(&mut f).map_err(|e| e.to_string())
    });
    let mut img = Some(first);
    let mut at = 0.0;
    let mut next = start;
    // Ein Fehler beim Schreiben zeigt sich hier als geschlossener Kanal
    while tx.send((img.take(), at)).is_ok() {
        next += STEP;
        // Im Rückstand nicht aufholen, sondern ab jetzt weiterzählen
        next = next.max(Instant::now());
        while Instant::now() < next && !stop.load(Ordering::Relaxed) {
            std::thread::sleep((next - Instant::now()).min(Duration::from_millis(20)));
        }
        at = start.elapsed().as_secs_f32();
        if at >= seconds || stop.load(Ordering::Relaxed) {
            let _ = tx.send((None, at.min(seconds)));
            break;
        }
        // Bildschirm abgezogen oder umgestellt: behalten, was bis hier da ist
        match job.grab() {
            Ok(i) if (i.width(), i.height()) == (w, h) => img = Some(i),
            _ => {
                let _ = tx.send((None, at));
                break;
            }
        }
    }
    drop(tx);
    let done = writer.join().unwrap_or_else(|_| Err("Schreiber abgestürzt".into()));
    let done = done.and_then(|_| std::fs::rename(&part, file).map_err(|e| e.to_string()));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    pointer: Option<wl_pointer::WlPointer>,
    touch: Option<wl_touch::WlTouch>,
    configured: bool,
    hover: bool,
    /// Klick auf Stopp, Fläche geschlossen
    stop: Arc<AtomicBool>,
}

/// Knopf „Stopp“ in der Pille
fn stop_rect() -> Rect {
    Rect::new(PILL.0 - 104.0, 5.0, 99.0, PILL.1 - 10.0)
}

fn pill(left: Option<u32>, hover: bool, k: f32) -> Canvas {
    let t = tokens();
    let size = t.typography.size_body as f32;
    let (w, h) = PILL;
    let mut c = Canvas::new(w, h, k);
    let all = Rect::new(0.0, 0.0, w, h);
    c.rrect(all, h / 2.0, fade(t.color("surface-sunken"), 0.96));
    c.outline(all, h / 2.0, 1.0, t.color("border-strong"));
    let Some(left) = left else {
        c.center(tr("Wird gespeichert …"), size, Weight::Medium, w / 2.0, h / 2.0, t.color("text-primary"));
        return c;
    };
    c.circle(21.0, h / 2.0, 5.0, t.color("danger"));
    c.text(&format!("{left} s"), size, Weight::Medium, 34.0, h / 2.0, t.color("text-primary"));
    let r = stop_rect();
    c.rrect(r, r.h / 2.0, fade(t.color("danger"), if hover { 1.0 } else { 0.85 }));
    let col = t.color("text-on-danger");
    c.rrect(Rect::new(r.x + 18.0, r.cy() - 5.0, 10.0, 10.0), 2.0, col);
    c.text(pick("Stopp", "Stop"), size, Weight::Medium, r.x + 37.0, r.cy(), col);
    c
}

/// Platz der Pille: unter dem Bereich, sonst darüber, sonst unten hinein
fn pill_at(area: Rect, screen: Rect) -> Point {
    let (w, h) = PILL;
    let below = area.y + area.h + GAP;
    let above = area.y - GAP - h;
    let y = if below + h + GAP <= screen.y + screen.h {
        below
    } else if above >= screen.y + GAP {
        above
    } else {
        (area.y + area.h).min(screen.y + screen.h) - h - 2.0 * GAP
    };
    let x = (area.cx() - w / 2.0).clamp(screen.x + GAP, (screen.x + screen.w - w - GAP).max(screen.x + GAP));
    (x.round(), y.round())
}

fn runtime(name: &str) -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(name)
}

pub fn run(args: &[String]) -> Res<()> {
    let (Some(file), Some(seconds), Some(job)) =
        (args.first(), args.get(1).and_then(|s| s.parse::<f32>().ok()), args.get(2..).and_then(Job::parse))
    else {
        return Err("Aufruf: nocta-shot --record DATEI SEKUNDEN WAHL…".into());
    };
    let (pid_file, stop_file) = (runtime("nocta-record.pid"), runtime("nocta-record.stop"));
    let _ = std::fs::remove_file(&stop_file);
    std::fs::write(&pid_file, std::process::id().to_string())?;
    // Das Standbild ist nur für Fotos: Ab jetzt zeigen Bildschirm und Aufnahme, was geschieht
    let _ = nocta_shell::ipc(&serde_json::json!({"cmd": "unfreeze"}));
    let stop = Arc::new(AtomicBool::new(false));
    let began = Arc::new(OnceLock::new());
    let (tx, rx) = mpsc::channel();
    let place = (job.output.clone(), job.crop, job.area);
    let (s, b, f) = (stop.clone(), began.clone(), file.clone());
    std::thread::spawn(move || {
        let _ = tx.send(capture(&job, &f, seconds, &s, &b));
    });
    // Ohne Anzeige (kein layer-shell) läuft die Aufnahme trotzdem bis zum Ende der Zeit
    let shown = show(place, seconds, &stop, &stop_file, &began, &rx);
    let done = match shown {
        Ok(d) => d,
        Err(e) => {
            eprintln!("nocta-shot: keine Anzeige zur Aufnahme: {e}");
            rx.recv()?
        }
    };
    let _ = std::fs::remove_file(&pid_file);
    let _ = std::fs::remove_file(&stop_file);
    Ok(done?)
}

type Place = (Option<String>, Option<Rect>, Option<Rect>);

fn show(
    (output, crop, area): Place,
    seconds: f32,
    stop: &Arc<AtomicBool>,
    stop_file: &std::path::Path,
    began: &OnceLock<Instant>,
    rx: &mpsc::Receiver<Result<(), String>>,
) -> Res<Result<(), String>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<App> = queue.handle();
    let shm = Shm::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh)?;
    let compositor = CompositorState::bind(&globals, &qh)?;
    let subs = SubcompositorState::bind(compositor.wl_compositor().clone(), &globals, &qh)?;
    let viewporter: WpViewporter = globals.bind(&qh, 1..=1, ())?;
    let mut pool = SlotPool::new(256 * 1024, &shm)?;
    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        shm,
        pointer: None,
        touch: None,
        configured: false,
        hover: false,
        stop: stop.clone(),
    };
    queue.roundtrip(&mut app)?;
    queue.roundtrip(&mut app)?;

    let known = nocta_shell::ipc(&serde_json::json!({"cmd": "outputs"})).unwrap_or_default();
    let screens = app.output_state.outputs().filter_map(|o| {
        let i = app.output_state.info(&o)?;
        let ((x, y), (w, h)) = (i.logical_position?, i.logical_size?);
        let name = i.name?;
        let scale = known["outputs"].as_array()?.iter().find(|k| k["name"] == name.as_str())?["scale"].as_f64()? as f32;
        Some((o, name, Rect::new(x as f32, y as f32, w as f32, h as f32), scale))
    });
    let screens: Vec<_> = screens.collect();
    // Bildschirm der Wahl; über mehrere hinweg der, auf dem der Bereich beginnt
    let start = std::env::var("NOCTA_SHOT_OUTPUT").ok();
    let on = screens
        .iter()
        .find(|s| match (&output, area) {
            (Some(n), _) => &s.1 == n,
            (None, Some(a)) => s.2.has(a.x, a.y),
            _ => start.as_ref() == Some(&s.1),
        })
        .or(screens.first())
        .ok_or("kein Bildschirm gefunden")?;
    let (out, _, screen, scale) = on;
    let area = area.or(crop.map(|c| {
        let (x0, y0) = ((c.x / scale).floor(), (c.y / scale).floor());
        let (x1, y1) = (((c.x + c.w) / scale).ceil(), ((c.y + c.h) / scale).ceil());
        Rect::new(screen.x + x0, screen.y + y0, x1 - x0, y1 - y0)
    }));
    let (px, py) = pill_at(area.unwrap_or(*screen), *screen);

    let layer: LayerSurface =
        layer_shell.create_layer_surface(&qh, compositor.create_surface(&qh), Layer::Overlay, Some("recorder"), Some(out));
    layer.set_anchor(Anchor::TOP | Anchor::LEFT);
    layer.set_margin((py - screen.y) as i32, 0, 0, (px - screen.x) as i32);
    layer.set_size(PILL.0 as u32, PILL.1 as u32);
    layer.set_exclusive_zone(-1);
    // Rahmen um den Bereich: gestreckte 1×1-Flächen wie die Abdunkelung der Auswahl
    let (dot, canvas) = pool.create_buffer(1, 1, 4, wl_shm::Format::Argb8888)?;
    canvas[..4].copy_from_slice(&premul(tokens().color("danger")));
    let no_input = Region::new(&compositor)?;
    let mut frame = Vec::new();
    if let Some(r) = area {
        let edges = shot::around(shot::intersect(r.grow(LINE), *screen).unwrap_or(r), Some(r));
        for e in edges.into_iter().flatten() {
            let (sub, surface) = subs.create_subsurface(layer.wl_surface().clone(), &qh);
            sub.place_below(layer.wl_surface());
            sub.set_position((e.x - px) as i32, (e.y - py) as i32);
            surface.set_input_region(Some(no_input.wl_region()));
            let viewport = viewporter.get_viewport(&surface, &qh, ());
            viewport.set_destination(e.w as i32, e.h as i32);
            surface.attach(Some(dot.wl_buffer()), 0, 0);
            surface.damage_buffer(0, 0, 1, 1);
            surface.commit();
            frame.push((sub, surface, viewport));
        }
    }
    layer.commit();

    let k = scale.ceil().clamp(1.0, 2.0);
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(conn, queue).insert(event_loop.handle()).map_err(|e| e.to_string())?;
    let mut drawn = None;
    loop {
        event_loop.dispatch(Duration::from_millis(50), &mut app)?;
        if let Ok(done) = rx.try_recv() {
            return Ok(done);
        }
        if stop_file.exists() {
            stop.store(true, Ordering::Relaxed);
        }
        let left = seconds - began.get().map_or(0.0, |b| b.elapsed().as_secs_f32());
        let left = (left > 0.0 && !stop.load(Ordering::Relaxed)).then(|| left.ceil() as u32);
        let want = Some((left, app.hover));
        if !app.configured || drawn == want {
            continue;
        }
        let c = pill(left, app.hover, k);
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let (buffer, canvas) = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)?;
        canvas.copy_from_slice(&c.into_argb());
        let surface = layer.wl_surface();
        surface.set_buffer_scale(k as i32);
        surface.damage_buffer(0, 0, w, h);
        buffer.attach_to(surface)?;
        layer.commit();
        drawn = want;
    }
}

impl LayerShellHandler for App {
    // Bildschirm weg: was bis hier aufgenommen ist, bleibt
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.stop.store(true, Ordering::Relaxed);
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        self.configured = true;
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let over = stop_rect().has(ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Leave { .. } => self.hover = false,
                PointerEventKind::Press { button: super::BTN_LEFT, .. } if over => self.stop.store(true, Ordering::Relaxed),
                _ => self.hover = over,
            }
        }
    }
}

impl TouchHandler for App {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        _: wl_surface::WlSurface,
        _: i32,
        at: (f64, f64),
    ) {
        if stop_rect().has(at.0 as f32, at.1 as f32) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }
    fn up(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: u32, _: u32, _: i32) {}
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: u32, _: i32, _: (f64, f64)) {}
    fn shape(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: i32, _: f64, _: f64) {}
    fn orientation(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: i32, _: f64) {}
    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch) {}
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
        if cap == Capability::Touch && self.touch.is_none() {
            self.touch = self.seat_state.get_touch(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

impl Dispatch<WpViewporter, ()> for App {
    fn event(_: &mut Self, _: &WpViewporter, _: <WpViewporter as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WpViewport, ()> for App {
    fn event(_: &mut Self, _: &WpViewport, _: <WpViewport as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_compositor!(App);
delegate_subcompositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_touch!(App);
delegate_layer!(App);
delegate_registry!(App);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_from_the_bar_are_understood() {
        let job = |s: &str| Job::parse(&s.split(' ').map(String::from).collect::<Vec<_>>());
        let j = job("teil DP-1 10 20 300 200 0.0,0.0;9.0,0.0;0.0,9.0").unwrap();
        assert_eq!((j.grim, j.crop), (vec!["-o".into(), "DP-1".into()], Some(Rect::new(10.0, 20.0, 300.0, 200.0))));
        assert_eq!(j.form.unwrap().1.len(), 3);
        assert_eq!(job("bereich -5,0 10x20").unwrap().grim, ["-g", "-5,0 10x20"]);
        assert_eq!(job("form 0,0 10x20 1,1;2,2;3,1").unwrap().form.unwrap().0, Some(10.0));
        assert!(job("alles").unwrap().grim.is_empty() && job("bildschirm X").unwrap().output.is_some());
        assert!(job("bereich quatsch").is_none() && job("teil DP-1 1 2").is_none() && job("teil DP-1 1 2 3 4 x").is_none());
    }

    #[test]
    fn pill_stays_on_the_screen() {
        let s = Rect::new(1000.0, 0.0, 1920.0, 1080.0);
        for a in [Rect::new(1100.0, 100.0, 300.0, 200.0), Rect::new(1000.0, 900.0, 20.0, 180.0), s, Rect::new(2900.0, 0.0, 20.0, 1080.0)] {
            let (x, y) = pill_at(a, s);
            assert!(x >= s.x && y >= s.y && x + PILL.0 <= s.x + s.w && y + PILL.1 <= s.y + s.h, "{a:?} {x} {y}");
        }
        assert_eq!(pill_at(Rect::new(1100.0, 100.0, 300.0, 200.0), s).1, 312.0);
    }
}
