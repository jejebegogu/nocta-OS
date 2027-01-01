//! Ende-zu-Ende-Test: Compositor im headless-Backend starten, mit einem echten
//! Wayland-Client (wl_shm + xdg_shell) ein rotes Fenster öffnen und per IPC prüfen,
//! dass es platziert, fokussiert, dekoriert und tatsächlich gerendert wurde.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_subcompositor, wl_subsurface, wl_surface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::wp::fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1};
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_pinch_v1, zwp_pointer_gesture_swipe_v1, zwp_pointer_gestures_v1,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const W: i32 = 320;
const H: i32 = 200;

struct Compositor {
    child: Child,
    ipc: PathBuf,
    runtime: PathBuf,
    socket: String,
}

impl Drop for Compositor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

fn start(name: &str) -> Compositor {
    start_with_size(name, "800x600")
}

fn start_with_size(name: &str, size: &str) -> Compositor {
    start_backend(name, "headless", size)
}

fn start_backend(name: &str, backend: &str, size: &str) -> Compositor {
    start_backend_env(name, backend, size, &[])
}

fn start_backend_env(name: &str, backend: &str, size: &str, envs: &[(&str, &str)]) -> Compositor {
    let runtime = std::env::temp_dir().join(format!("nocta-test-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let ipc = runtime.join("ipc.sock");
    let socket = format!("nocta-{name}");
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", backend, "--size", size, "--socket", &socket, "--ipc"])
        .arg(&ipc)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_DATA_HOME", &runtime)
        .env("XDG_CONFIG_HOME", &runtime) // set_scale speichert, nie in die echte Konfiguration
        .env("RUST_LOG", "warn")
        .env("NOCTA_XWAYLAND", "0") // nur der X11-Test braucht Xwayland
        .envs(envs.iter().copied())
        .stdout(Stdio::piped())
        .spawn()
        .expect("Compositor startet");
    // Bereit, sobald die WAYLAND_DISPLAY-Zeile kommt.
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert!(line.starts_with("WAYLAND_DISPLAY="), "unerwartete Ausgabe: {line}");
    Compositor { child, ipc, runtime, socket }
}

fn ipc(c: &Compositor, req: serde_json::Value) -> serde_json::Value {
    let mut s = UnixStream::connect(&c.ipc).expect("IPC-Verbindung");
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

// ---- minimaler Wayland-Client -------------------------------------------------------------

#[derive(Default)]
struct Client {
    compositor: Option<wl_compositor::WlCompositor>,
    subcompositor: Option<wl_subcompositor::WlSubcompositor>,
    shm: Option<wl_shm::WlShm>,
    wm_base: Option<xdg_wm_base::XdgWmBase>,
    fractional: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    seat: Option<wl_seat::WlSeat>,
    gestures: Option<zwp_pointer_gestures_v1::ZwpPointerGesturesV1>,
    /// Empfangene Touchpad-Gesten
    gesture_log: Vec<String>,
    /// Gedrückte Tasten: xkb-Modifikatoren und evdev-Code
    keys: Vec<(u32, u32)>,
    modifiers: u32,
    /// Zuletzt gewünschte Skalierung in 1/120
    preferred: u32,
    configured: bool,
    frame_done: bool,
    closed: bool,
    /// Größe aus dem letzten xdg_toplevel.configure (0 = Client wählt).
    configured_size: (i32, i32),
    /// Gemeldete Wechsel zwischen aktiv und inaktiv, der Reihe nach
    activations: Vec<bool>,
    /// Angebotene Globals (Schnittstellennamen)
    globals: Vec<String>,
    /// Ausgänge mit der Nummer ihres Globals
    outputs: Vec<(u32, wl_output::WlOutput)>,
    /// Ausgänge, die ihre Werte schon gemeldet haben
    described: Vec<wl_output::WlOutput>,
    /// Meldungen, an denen Qt 6.4 abstürzt: alles zu einem Ausgang, der schon zurückgezogen ist
    too_late: Vec<String>,
}

impl Client {
    fn check(&mut self, o: &wl_output::WlOutput, what: &str) {
        if !self.outputs.iter().any(|(_, k)| k == o) {
            self.too_late.push(what.into());
        }
    }
}
impl Dispatch<wl_output::WlOutput, ()> for Client {
    fn event(st: &mut Self, o: &wl_output::WlOutput, ev: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        st.check(o, &format!("{ev:?}"));
        if let wl_output::Event::Done = ev {
            st.described.push(o.clone());
        }
    }
}
impl Dispatch<wl_surface::WlSurface, ()> for Client {
    fn event(st: &mut Self, _: &wl_surface::WlSurface, ev: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_surface::Event::Enter { output } => st.check(&output, "enter"),
            wl_surface::Event::Leave { output } => st.check(&output, "leave"),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for Client {
    fn event(st: &mut Self, reg: &wl_registry::WlRegistry, ev: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::GlobalRemove { name } = ev {
            if let Some(i) = st.outputs.iter().position(|(n, _)| *n == name) {
                let (_, o) = st.outputs.remove(i);
                if !st.described.contains(&o) {
                    st.too_late.push("zurückgezogen, bevor die Werte da waren".into());
                }
            }
        }
        if let wl_registry::Event::Global { name, interface, .. } = ev {
            match interface.as_str() {
                "wl_output" => st.outputs.push((name, reg.bind(name, 2, qh, ()))),
                "wl_compositor" => st.compositor = Some(reg.bind(name, 4, qh, ())),
                "wl_subcompositor" => st.subcompositor = Some(reg.bind(name, 1, qh, ())),
                "wl_seat" => st.seat = Some(reg.bind(name, 5, qh, ())),
                "zwp_pointer_gestures_v1" => st.gestures = Some(reg.bind(name, 1, qh, ())),
                "wl_shm" => st.shm = Some(reg.bind(name, 1, qh, ())),
                "wp_fractional_scale_manager_v1" => st.fractional = Some(reg.bind(name, 1, qh, ())),
                "xdg_wm_base" => st.wm_base = Some(reg.bind(name, 2, qh, ())),
                _ => {}
            }
            st.globals.push(interface.clone());
        }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Client {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, ev: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = ev {
            wm.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for Client {
    fn event(st: &mut Self, s: &xdg_surface::XdgSurface, ev: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = ev {
            s.ack_configure(serial);
            st.configured = true;
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Client {
    fn event(st: &mut Self, _: &xdg_toplevel::XdgToplevel, ev: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            xdg_toplevel::Event::Close => st.closed = true,
            xdg_toplevel::Event::Configure { width, height, states } => {
                st.configured_size = (width, height);
                let on = xdg_toplevel::State::Activated as u32;
                let active = states.chunks_exact(4).any(|b| u32::from_ne_bytes(b.try_into().unwrap()) == on);
                if st.activations.last() != Some(&active) {
                    st.activations.push(active);
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_callback::WlCallback, ()> for Client {
    fn event(st: &mut Self, _: &wl_callback::WlCallback, ev: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = ev {
            st.frame_done = true;
        }
    }
}
impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ()> for Client {
    fn event(
        st: &mut Self,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        ev: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = ev {
            st.preferred = scale;
        }
    }
}
impl Dispatch<zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1, ()> for Client {
    fn event(
        st: &mut Self,
        _: &zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1,
        ev: zwp_pointer_gesture_pinch_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_pointer_gesture_pinch_v1::Event;
        st.gesture_log.push(match ev {
            Event::Begin { fingers, .. } => format!("pinch {fingers}"),
            Event::Update { scale, .. } => format!("scale {scale}"),
            Event::End { cancelled, .. } => format!("end {cancelled}"),
            _ => return,
        });
    }
}
impl Dispatch<zwp_pointer_gesture_swipe_v1::ZwpPointerGestureSwipeV1, ()> for Client {
    fn event(
        st: &mut Self,
        _: &zwp_pointer_gesture_swipe_v1::ZwpPointerGestureSwipeV1,
        ev: zwp_pointer_gesture_swipe_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_pointer_gesture_swipe_v1::Event::Begin { fingers, .. } = ev {
            st.gesture_log.push(format!("swipe {fingers}"));
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for Client {
    fn event(st: &mut Self, _: &wl_keyboard::WlKeyboard, ev: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => st.modifiers = mods_depressed,
            wl_keyboard::Event::Key { key, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => st.keys.push((st.modifiers, key)),
            _ => {}
        }
    }
}
macro_rules! ignore {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for Client {
            fn event(_: &mut Self, _: &$t, _: <$t as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(
    wl_region::WlRegion,
    wl_compositor::WlCompositor,
    wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface,
    wl_seat::WlSeat,
    wl_pointer::WlPointer,
    zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1
);

fn roundtrip_until(conn: &Connection, q: &mut wayland_client::EventQueue<Client>, st: &mut Client, cond: impl Fn(&Client) -> bool) {
    // Ein einzelnes Bild mit CPU-Glas dauert im Debug-Build bei 125 % bis 5 s. Seit der Compositor
    // sofort ausliefert (D-137), kennt der Client die neue Größe schon vor diesem Bild und wartet
    // hier auf zwei davon; früher steckte das erste unbemerkt im vorigen roundtrip.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !cond(st) {
        assert!(Instant::now() < deadline, "Zeitüberschreitung beim Warten auf den Compositor");
        conn.flush().unwrap();
        q.roundtrip(st).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Öffnet ein einfarbiges Fenster; gibt Verbindung + Zustand zurück (Fenster bleibt offen).
fn open_window(
    runtime: &Path,
    socket: &str,
    title: &str,
    argb: u32,
) -> (Connection, wayland_client::EventQueue<Client>, Client, xdg_toplevel::XdgToplevel) {
    open_app_window(runtime, socket, title, "nocta.test", argb)
}

fn open_app_window(
    runtime: &Path,
    socket: &str,
    title: &str,
    app_id: &str,
    argb: u32,
) -> (Connection, wayland_client::EventQueue<Client>, Client, xdg_toplevel::XdgToplevel) {
    let stream = UnixStream::connect(runtime.join(socket)).unwrap();
    let conn = Connection::from_socket(stream).unwrap();
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = Client::default();
    q.roundtrip(&mut st).unwrap();
    let compositor = st.compositor.clone().expect("wl_compositor");
    let shm = st.shm.clone().expect("wl_shm");
    let wm = st.wm_base.clone().expect("xdg_wm_base");

    let surface = compositor.create_surface(&qh, ());
    let xdg = wm.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title(title.into());
    toplevel.set_app_id(app_id.into());
    surface.commit();
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured);

    let win = TestWindow { surface, shm, qh: qh.clone(), runtime: runtime.to_path_buf(), argb, toplevel: toplevel.clone() };
    win.draw(&conn, &mut q, &mut st, W, H);
    std::mem::forget(win);
    (conn, q, st, toplevel)
}

struct TestWindow {
    surface: wl_surface::WlSurface,
    shm: wl_shm::WlShm,
    qh: QueueHandle<Client>,
    runtime: PathBuf,
    argb: u32,
    #[allow(dead_code)]
    toplevel: xdg_toplevel::XdgToplevel,
}

impl TestWindow {
    /// Füllt einen neuen Shared-Memory-Puffer der Größe w×h und wartet auf den Frame-Callback
    /// (Beweis: der Compositor hat einen Frame mit diesem Inhalt gerendert).
    fn draw(&self, conn: &Connection, q: &mut wayland_client::EventQueue<Client>, st: &mut Client, w: i32, h: i32) {
        self.paint(conn, q, st, (w, h), |_, _| self.argb);
    }

    /// Wie `draw`, jedes Pixel (x, y) mit eigener Farbe
    fn paint(
        &self,
        conn: &Connection,
        q: &mut wayland_client::EventQueue<Client>,
        st: &mut Client,
        (w, h): (i32, i32),
        color: impl Fn(i32, i32) -> u32,
    ) {
        let path = self.runtime.join(format!("shm-{}-{w}x{h}-{}", self.argb, std::process::id()));
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let px: Vec<u8> = (0..w * h).flat_map(|i| color(i % w, i / w).to_le_bytes()).collect();
        (&file).write_all(&px).unwrap();
        let pool = self.shm.create_pool(file.as_fd(), w * h * 4, &self.qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &self.qh, ());
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.frame(&self.qh, ());
        st.frame_done = false;
        self.surface.commit();
        roundtrip_until(conn, q, st, |s| s.frame_done);
        std::mem::forget(file);
    }
}

/// Wie open_window, gibt aber das TestWindow zum Neuzeichnen zurück.
fn open_resizable(
    runtime: &Path,
    socket: &str,
    title: &str,
    argb: u32,
) -> (Connection, wayland_client::EventQueue<Client>, Client, TestWindow) {
    let stream = UnixStream::connect(runtime.join(socket)).unwrap();
    let conn = Connection::from_socket(stream).unwrap();
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = Client::default();
    q.roundtrip(&mut st).unwrap();
    let surface = st.compositor.clone().unwrap().create_surface(&qh, ());
    let xdg = st.wm_base.clone().unwrap().get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title(title.into());
    toplevel.set_app_id("nocta.video".into());
    surface.commit();
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured);
    let win = TestWindow { surface, shm: st.shm.clone().unwrap(), qh, runtime: runtime.to_path_buf(), argb, toplevel };
    win.draw(&conn, &mut q, &mut st, W, H);
    (conn, q, st, win)
}

fn pixel(png_path: &str, x: u32, y: u32) -> [u8; 4] {
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(png_path).unwrap()));
    let mut reader = dec.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let i = ((y * info.width + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

fn hex_rgb(token: &str) -> [u8; 3] {
    let t = nocta_design::tokens();
    let c = t.color(token).over(t.color("background"));
    [c.r, c.g, c.b]
}

#[test]
fn window_is_placed_decorated_and_rendered() {
    let c = start("render");
    let (_conn, _q, _st, _tl) = open_window(&c.runtime, &c.socket, "Rot", 0xFFFF0000);

    let w = ipc(&c, serde_json::json!({"cmd": "windows"}));
    let list = w["windows"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{w}");
    let win = &list[0];
    assert_eq!(win["title"], "Rot");
    assert_eq!(win["focused"], true);
    assert_eq!((win["width"].as_i64().unwrap(), win["height"].as_i64().unwrap()), (W as i64, H as i64));
    let (x, y) = (win["x"].as_i64().unwrap() as u32, win["y"].as_i64().unwrap() as u32);
    // zentriert (800x600, Titelleiste berücksichtigt)
    let tb = nocta_design::tokens().window.titlebar_height;
    assert_eq!(x, (800 - W as u32) / 2);
    assert_eq!(y, (600 - H as u32 - tb) / 2 + tb);

    // Öffnen-Animation (Einblenden) abwarten, sonst ist das Rot noch leicht durchsichtig
    std::thread::sleep(std::time::Duration::from_millis(nocta_design::tokens().motion.open as u64 + 250));
    let shot = c.runtime.join("shot.png");
    let r = ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
    assert_eq!(r["ok"], true, "{r}");
    let shot = shot.to_str().unwrap();
    // Fensterinhalt ist rot (deckender Client bleibt deckend)
    assert_eq!(pixel(shot, x + 10, y + 10), [255, 0, 0, 255]);
    assert_eq!(pixel(shot, x + W as u32 - 3, y + H as u32 / 2), [255, 0, 0, 255]); // ganz außen liegt die Lichtkante
                                                                                   // Untere Ecke ist abgerundet: der äußerste Eckpixel zeigt die Szene, nicht den Client
    let corner = pixel(shot, x + W as u32 - 1, y + H as u32 - 1);
    assert_ne!(corner, [255, 0, 0, 255], "untere rechte Ecke muss gerundet sein");
    // Titelleiste: deckendes Glas, nicht rot
    let p = pixel(shot, x + W as u32 / 2, y - tb / 2);
    assert!(p[3] == 255 && p[0] < 200, "Titelleiste {p:?}");
    // Desktop: Glasshaus-Hintergrund mit Leuchtflecken – nicht einfarbig
    let dark = pixel(shot, 2, 597);
    let glow = pixel(shot, 60, 10);
    let lum = |p: [u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32;
    assert!(dark[3] == 255 && lum(glow) > lum(dark) + 30, "{glow:?} vs {dark:?}");
}

/// Echtes Glas: Ein Fenster mit transparentem Inhalt zeigt das Fenster dahinter –
/// weichgezeichnet (keine harte Kante) und getönt (nicht die Originalfarbe).
#[test]
fn glass_shows_window_behind_blurred() {
    let c = start("glass");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Grün", 0xFF00FF00);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Glas", 0x00000000);
    let w = ipc(&c, serde_json::json!({"cmd": "windows"}));
    let list = w["windows"].as_array().unwrap();
    let gruen = list.iter().find(|w| w["title"] == "Grün").unwrap();
    let glas = list.iter().find(|w| w["title"] == "Glas").unwrap();
    let (gx, gy) = xy(gruen);
    let (sx, sy) = xy(glas);
    let shot = c.runtime.join("glass.png");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
    let shot = shot.to_str().unwrap();
    // Mitte des Glasfensters liegt über dem grünen Fenster
    let (cx, cy) = ((sx + W as i64 / 2) as u32, (sy + H as i64 / 2) as u32);
    assert!(cx as i64 > gx && (cx as i64) < gx + W as i64 && cy as i64 > gy && (cy as i64) < gy + H as i64);
    let p = pixel(shot, cx, cy);
    assert!(p[1] > 90 && p[1] as i32 > p[0] as i32 + 40 && p[1] as i32 > p[2] as i32 + 30, "Grün muss durchscheinen: {p:?}");
    assert!(p[1] < 250, "Glas muss tönen, nicht 1:1 durchreichen: {p:?}");
    // Direkt daneben (sichtbarer Teil von „Grün“, nur vom Schatten des Glasfensters überlagert)
    let side = pixel(shot, (gx + 5) as u32, (gy + H as i64 / 2) as u32);
    assert!(side[1] > 200 && side[0] < 30 && side[2] < 30, "{side:?}");
}

#[test]
fn glass_reuses_backdrop_while_nothing_below_changes() {
    let c = start("glassidle");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Unten", 0xFF0000FF);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Oben", 0x00000000);
    let shot = c.runtime.join("idle.png");
    let captures = || ipc(&c, serde_json::json!({"cmd": "stats"}))["glass_captures"].as_u64().unwrap();
    // Öffnen-Animationen abwarten: bis zwei Bilder hintereinander nichts mehr aufnehmen
    let mut before = u64::MAX;
    for _ in 0..60 {
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
        let now = captures();
        if now == before {
            break;
        }
        before = now;
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(before > 0 && before != u64::MAX, "Glas muss die Szene mindestens einmal aufnehmen");
    for _ in 0..5 {
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
    }
    assert_eq!(captures(), before, "unveränderte Szene darf nicht neu aufgenommen werden");
}

#[test]
fn fullscreen_covers_output_without_frame_and_restores() {
    let c = start("fullscreen");
    let (conn, mut q, mut st, win) = open_resizable(&c.runtime, &c.socket, "Voll", 0xFF2040C0);
    let before = xy(&window_by_title(&c, "Voll"));
    win.toplevel.set_fullscreen(None);
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == (800, 600));
    win.draw(&conn, &mut q, &mut st, 800, 600);
    assert_eq!(xy(&window_by_title(&c, "Voll")), (0, 0), "Vollbild deckt den ganzen Bildschirm");
    let shot = c.runtime.join("voll.png");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
    // Ecke und oberer Rand gehören dem Inhalt: keine Titelleiste, keine runde Ecke
    for (x, y) in [(0, 0), (400, 2), (799, 599)] {
        let p = pixel(shot.to_str().unwrap(), x, y);
        assert!(p[2] > 180 && p[0] < 50, "Inhalt erwartet bei {x},{y}: {p:?}");
    }
    win.toplevel.unset_fullscreen();
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == (W, H));
    win.draw(&conn, &mut q, &mut st, W, H);
    assert_eq!(xy(&window_by_title(&c, "Voll")), before, "zurück an die alte Stelle");
}

type Playing<'a> = (&'a TestWindow, &'a Connection, &'a mut wayland_client::EventQueue<Client>, &'a mut Client);

/// Jedes Fenster zeichnet, sobald es darf. Ergebnis: Bilder je Fenster in 2,5 s
fn play(windows: &mut [Playing]) -> Vec<u32> {
    let mut frames = vec![0; windows.len()];
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2500) {
        for ((w, conn, q, st), n) in windows.iter_mut().zip(&mut frames) {
            if std::mem::take(&mut st.frame_done) {
                *n += 1;
                w.surface.frame(&w.qh, ());
                w.surface.damage_buffer(0, 0, 1, 1);
                w.surface.commit();
            }
            conn.flush().unwrap();
            q.roundtrip(st).unwrap();
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    frames
}

/// Unter einem undurchsichtigen Vollbild wird nichts gezeichnet, und die Apps dort bekommen nur noch
/// etwa einmal je Sekunde einen Frame-Callback. Schließen lassen sie sich trotzdem, und nach dem
/// Vollbild sind sie sofort wieder da.
#[test]
fn fullscreen_pauses_covered_windows_and_brings_them_back() {
    let c = start("verdeckt");
    let (conn_a, mut qa, mut a, below) = open_resizable(&c.runtime, &c.socket, "Unten", 0xFFC02020);
    let (conn_b, mut qb, mut b, game) = open_resizable(&c.runtime, &c.socket, "Spiel", 0xFF2040C0);
    let n = play(&mut [(&below, &conn_a, &mut qa, &mut a), (&game, &conn_b, &mut qb, &mut b)]);
    assert!(n[0] > 30 && n[1] > 30, "nebeneinander laufen beide: {n:?}");

    game.toplevel.set_fullscreen(None);
    roundtrip_until(&conn_b, &mut qb, &mut b, |s| s.configured_size == (800, 600));
    let region = b.compositor.clone().unwrap().create_region(&game.qh, ());
    region.add(0, 0, 800, 600);
    game.surface.set_opaque_region(Some(&region));
    game.draw(&conn_b, &mut qb, &mut b, 800, 600);
    let n = play(&mut [(&below, &conn_a, &mut qa, &mut a), (&game, &conn_b, &mut qb, &mut b)]);
    assert!((1..=5).contains(&n[0]), "verdeckt rund eines je Sekunde, das Spiel weiter: {n:?}");
    assert!(n[1] > 30, "das Spiel läuft weiter: {n:?}");

    // Ohne die Zusage „undurchsichtig“ scheint das Fenster darunter womöglich durch
    game.surface.set_opaque_region(None);
    game.draw(&conn_b, &mut qb, &mut b, 800, 600);
    let n = play(&mut [(&below, &conn_a, &mut qa, &mut a), (&game, &conn_b, &mut qb, &mut b)]);
    assert!(n[0] > 30, "durchscheinendes Vollbild verdeckt nichts: {n:?}");

    // Verdeckt schließen (Dock, Umschalter): Die App wird gefragt, obwohl sie nicht gezeichnet wird
    game.surface.set_opaque_region(Some(&region));
    game.draw(&conn_b, &mut qb, &mut b, 800, 600);
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "close_app", "app_id": "nocta.video"}))["closed"], 2);
    roundtrip_until(&conn_a, &mut qa, &mut a, |s| s.closed);
}

#[test]
fn offers_xdg_and_kde_server_decorations() {
    // GTK 3 (z. B. Firefox) verzichtet nur mit KDEs server-decoration auf eigene Titelleisten
    let c = start("decoglobals");
    let (_conn, _q, st, _t) = open_window(&c.runtime, &c.socket, "Deko", 0xFF101010);
    for g in ["zxdg_decoration_manager_v1", "org_kde_kwin_server_decoration_manager"] {
        assert!(st.globals.iter().any(|x| x == g), "{g} fehlt: {:?}", st.globals);
    }
}

#[test]
fn second_window_takes_focus_and_is_cascaded() {
    let c = start("focus");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Eins", 0xFF00FF00);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Zwei", 0xFF0000FF);
    let w = ipc(&c, serde_json::json!({"cmd": "windows"}));
    let list = w["windows"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let eins = list.iter().find(|w| w["title"] == "Eins").unwrap();
    let zwei = list.iter().find(|w| w["title"] == "Zwei").unwrap();
    assert_eq!(eins["focused"], false);
    assert_eq!(zwei["focused"], true);
    assert_ne!(eins["x"], zwei["x"], "Kaskadierung erwartet");
}

#[test]
fn closing_client_removes_window() {
    let c = start("close");
    {
        let (conn, _q, _s, tl) = open_window(&c.runtime, &c.socket, "Kurz", 0xFF808080);
        tl.destroy();
        conn.flush().unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let w = ipc(&c, serde_json::json!({"cmd": "windows"}));
        if w["windows"].as_array().unwrap().is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "Fenster wurde nicht entfernt: {w}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn ipc_reports_outputs_and_errors() {
    let c = start("ipc");
    let o = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    assert_eq!(o["outputs"][0]["name"], "HEADLESS-1");
    assert_eq!(o["outputs"][0]["width"], 800);
    let e = ipc(&c, serde_json::json!({"cmd": "gibtsnicht"}));
    assert_eq!(e["ok"], false);
}

fn window_by_title(c: &Compositor, title: &str) -> serde_json::Value {
    let w = ipc(c, serde_json::json!({"cmd": "windows"}));
    w["windows"].as_array().unwrap().iter().find(|w| w["title"] == title).cloned().unwrap_or_else(|| panic!("Fenster {title} fehlt: {w}"))
}

fn xy(v: &serde_json::Value) -> (i64, i64) {
    (v["x"].as_i64().unwrap(), v["y"].as_i64().unwrap())
}

#[test]
fn titlebar_drag_moves_window() {
    let c = start("move");
    let (_c, _q, _s, _t) = open_window(&c.runtime, &c.socket, "Zieh", 0xFF00AA00);
    let before = window_by_title(&c, "Zieh");
    let (x, y) = xy(&before);
    let tb = nocta_design::tokens().window.titlebar_height as i64;
    let (gx, gy) = (x + 40, y - tb / 2);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx, "y": gy, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx - 100, "y": gy + 50}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx - 100, "y": gy + 50, "button": "release"}));
    let after = window_by_title(&c, "Zieh");
    assert_eq!(xy(&after), (x - 100, y + 50), "{after}");
}

/// Angeheftetes Fenster bleibt vorn, auch während dahinter gezogen wird. Vorher hob jede
/// Mausbewegung das gezogene Fenster für ein Bild davor, danach sprang es zurück (Flackern).
#[test]
fn pinned_window_stays_on_top_during_drag() {
    let c = start("pin");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Zieh", 0xFF00AA00);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Pin", 0xFFAA0000);
    let pin = window_by_title(&c, "Pin");
    let cw = nocta_design::tokens().window.control_width as f64;
    let (bx, by) = button_pos(&pin, 0);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx - cw, "y": by, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx - cw, "y": by, "button": "release"}));
    assert_eq!(window_by_title(&c, "Pin")["pinned"], true);
    let top = |c: &Compositor| {
        let w = ipc(c, serde_json::json!({"cmd": "windows"}));
        w["windows"].as_array().unwrap().last().unwrap()["title"].as_str().unwrap().to_string()
    };
    let (x, y) = xy(&window_by_title(&c, "Zieh"));
    let tb = nocta_design::tokens().window.titlebar_height as i64;
    let (gx, gy) = (x + 20, y - tb / 2);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx, "y": gy, "button": "press"}));
    for i in 1..=10 {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx + i * 3, "y": gy + i * 3}));
        assert_eq!(top(&c), "Pin", "Bewegung {i}");
    }
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx + 30, "y": gy + 30, "button": "release"}));
    assert_eq!(xy(&window_by_title(&c, "Zieh")), (x + 30, y + 30));
}

/// Die Passwortabfrage bleibt über allem, auch wenn man das wartende Fenster anklickt oder ein
/// neues aufgeht. Vorher verschwand sie dahinter und das Programm schien zu hängen.
#[test]
fn password_dialog_stays_on_top() {
    let c = start("passwort");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Dateien", 0xFF00AA00);
    let (_c2, _q2, _s2, _t2) = open_app_window(&c.runtime, &c.socket, "Passwort", "nocta-polkit-agent", 0xFFAA0000);
    let last = |c: &Compositor| {
        let w = ipc(c, serde_json::json!({"cmd": "windows"}));
        w["windows"].as_array().unwrap().last().unwrap().clone()
    };
    assert_eq!(last(&c)["title"], "Passwort");
    assert_eq!(last(&c)["focused"], true);
    // Dateimanager an der Titelleiste anklicken: bekommt den Fokus, bleibt aber darunter
    let (x, y) = xy(&window_by_title(&c, "Dateien"));
    let gy = y - nocta_design::tokens().window.titlebar_height as i64 / 2;
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 10, "y": gy, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 10, "y": gy, "button": "release"}));
    assert_eq!(last(&c)["title"], "Passwort");
    let (_c3, _q3, _s3, _t3) = open_window(&c.runtime, &c.socket, "Neu", 0xFF0000AA);
    assert_eq!(last(&c)["title"], "Passwort");
}

#[test]
fn edge_drag_resizes_window() {
    let c = start("resize");
    let (conn, mut q, mut st, win) = open_resizable(&c.runtime, &c.socket, "Groß", 0xFF0000AA);
    let before = window_by_title(&c, "Groß");
    let (x, y) = xy(&before);
    // rechte untere Ecke knapp außerhalb des Inhalts greifen
    let (gx, gy) = (x + W as i64 + 3, y + H as i64 + 3);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx, "y": gy, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx + 80, "y": gy + 40}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx + 80, "y": gy + 40, "button": "release"}));
    // Client erhält die neue Größe per configure und zeichnet neu
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == (W + 80, H + 40));
    win.draw(&conn, &mut q, &mut st, W + 80, H + 40);
    let after = window_by_title(&c, "Groß");
    assert_eq!((after["width"].as_i64().unwrap(), after["height"].as_i64().unwrap()), (W as i64 + 80, H as i64 + 40));
    assert_eq!(xy(&after), (x, y), "Position darf sich bei rechts/unten nicht ändern");
}

#[test]
fn left_edge_resize_keeps_right_edge_fixed() {
    let c = start("resize-left");
    let (conn, mut q, mut st, win) = open_resizable(&c.runtime, &c.socket, "Links", 0xFFAA00AA);
    let (x, y) = xy(&window_by_title(&c, "Links"));
    let (gx, gy) = (x - 3, y + 50);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx, "y": gy, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx - 60, "y": gy}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx - 60, "y": gy, "button": "release"}));
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size.0 == W + 60);
    win.draw(&conn, &mut q, &mut st, W + 60, H);
    let after = window_by_title(&c, "Links");
    assert_eq!(xy(&after), (x - 60, y), "{after}");
    assert_eq!(after["width"].as_i64().unwrap(), W as i64 + 60);
}

/// Mittelpunkt eines Titelleisten-Knopfs (Index 0 = Maximieren, 1 = Schließen) in Space-Koordinaten.
fn button_pos(win: &serde_json::Value, idx: usize) -> (f64, f64) {
    // Steuerkapsel rechts: [Minimieren | Maximieren | Schließen], je control-width breit
    let t = nocta_design::tokens();
    let (x, y) = xy(win);
    let w = win["width"].as_f64().unwrap();
    let cw = t.window.control_width as f64;
    let right = w - t.spacing("sm") as f64;
    let cx = right - (3 - idx) as f64 * cw + cw / 2.0;
    let h = t.window.titlebar_height as f64;
    (x as f64 + cx, y as f64 - h + h / 2.0)
}

#[test]
fn close_button_asks_client_to_close() {
    let c = start("closebtn");
    let (conn, mut q, mut st, _t) = open_window(&c.runtime, &c.socket, "Schließ", 0xFF222222);
    let (bx, by) = button_pos(&window_by_title(&c, "Schließ"), 2);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "release"}));
    roundtrip_until(&conn, &mut q, &mut st, |s| s.closed);
}

#[test]
fn maximize_button_toggles_maximized() {
    let c = start("maxbtn");
    let (conn, mut q, mut st, win) = open_resizable(&c.runtime, &c.socket, "Max", 0xFF333333);
    let (bx, by) = button_pos(&window_by_title(&c, "Max"), 1);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "release"}));
    let tb = nocta_design::tokens().window.titlebar_height as i32;
    // Maximiert bleibt ein gleichmäßiger Rand (spacing.sm), das Fenster bleibt rund
    let g = nocta_design::tokens().spacing("sm") as i32;
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == (800 - 2 * g, 600 - tb - 2 * g));
    win.draw(&conn, &mut q, &mut st, 800 - 2 * g, 600 - tb - 2 * g);
    let m = window_by_title(&c, "Max");
    assert_eq!(m["maximized"], true);
    assert_eq!(xy(&m), (g as i64, (tb + g) as i64));
    // Nochmal klicken: Wiederherstellen auf Ursprungsgröße
    let (bx, by) = button_pos(&m, 1);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "release"}));
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == (W, H));
    win.draw(&conn, &mut q, &mut st, W, H);
    assert_eq!(window_by_title(&c, "Max")["maximized"], false);
}

#[test]
fn minimize_button_hides_window_and_restore_brings_it_back() {
    let c = start("minbtn");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Unten", 0xFF00FF00);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Weg", 0xFF0000FF);
    let before = window_by_title(&c, "Weg");
    let (bx, by) = button_pos(&before, 0);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "release"}));
    let gone = window_by_title(&c, "Weg");
    assert_eq!(gone["minimized"], true);
    assert_eq!(window_by_title(&c, "Unten")["focused"], true, "Fokus geht an das nächste Fenster");
    // Nicht mehr sichtbar: an der Fenstermitte ist kein Blau. Die Minimier-Animation
    // (Flug ins Dock, ~280 ms) darf noch kurz laufen, danach muss das Fenster weg sein.
    let shot = c.runtime.join("min.png");
    let (x, y) = xy(&before);
    let mut p = [0, 0, 255, 255];
    for _ in 0..40 {
        ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
        p = pixel(shot.to_str().unwrap(), (x + W as i64 / 2) as u32, (y + H as i64 / 2) as u32);
        if p != [0, 0, 255, 255] {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_ne!(p, [0, 0, 255, 255]);
    // Zurückholen: gleiche Stelle, fokussiert
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "restore"}))["ok"], true);
    let back = window_by_title(&c, "Weg");
    assert_eq!(back["minimized"], false);
    assert_eq!(back["focused"], true);
    assert_eq!(xy(&back), xy(&before));
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "restore"}))["ok"], false, "nichts mehr minimiert");
}

/// Chromium und Electron (Discord) halten sich nach dem Minimieren für unsichtbar, bis ein neues
/// „aktiv“ kommt, und nehmen bis dahin keine Klicks an. Also muss der Wechsel jedes Mal ankommen (D-229).
#[test]
fn minimizing_and_restoring_tells_the_app() {
    let c = start("minaktiv");
    let (conn, mut q, mut st, _w) = open_window(&c.runtime, &c.socket, "App", 0xFF00FF00);
    roundtrip_until(&conn, &mut q, &mut st, |s| s.activations.last() == Some(&true));
    for back in ["restore", "activate_app", "activate_window"] {
        st.activations.clear();
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "activate_app", "app_id": "nocta.test"}))["action"], "minimized");
        roundtrip_until(&conn, &mut q, &mut st, |s| s.activations == [false]);
        let id = window_by_title(&c, "App")["id"].clone();
        assert_eq!(ipc(&c, serde_json::json!({"cmd": back, "app_id": "nocta.test", "id": id}))["ok"], true, "{back}");
        roundtrip_until(&conn, &mut q, &mut st, |s| s.activations == [false, true]);
    }
}

#[test]
fn dock_click_toggles_app_window() {
    let c = start("dockapp");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "App", 0xFF00FF00);
    let act = |c: &Compositor, id: &str| ipc(c, serde_json::json!({"cmd": "activate_app", "app_id": id}));
    assert_eq!(window_by_title(&c, "App")["focused"], true);
    assert_eq!(act(&c, "nocta.test")["action"], "minimized", "Klick auf aktive App minimiert");
    assert_eq!(window_by_title(&c, "App")["minimized"], true);
    assert_eq!(act(&c, "nocta.test")["action"], "restored", "nächster Klick holt sie zurück");
    let w = window_by_title(&c, "App");
    assert_eq!((w["minimized"].as_bool(), w["focused"].as_bool()), (Some(false), Some(true)));
    assert_eq!(act(&c, "gibts.nicht")["ok"], false, "ohne Fenster startet das Dock die App");
}

#[test]
fn two_outputs_window_opens_under_pointer_and_moves_over() {
    let c = start_with_size("multi", "800x600,640x480");
    let o = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    let outs = o["outputs"].as_array().unwrap();
    assert_eq!(outs.len(), 2);
    assert_eq!((outs[1]["x"].as_i64(), outs[1]["width"].as_i64()), (Some(800), Some(640)), "zweiter Ausgang rechts daneben");
    // Zeiger auf den zweiten Bildschirm → neues Fenster öffnet dort
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1000.0, "y": 200.0}));
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Rechts", 0xFF00FF00);
    let (x, _) = xy(&window_by_title(&c, "Rechts"));
    assert!(x >= 800, "Fenster auf dem zweiten Bildschirm erwartet, x = {x}");
    // Super+Umschalt+← schiebt es auf den ersten
    for (code, state) in [(125, "press"), (42, "press"), (105, "press"), (105, "release"), (42, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": state}));
    }
    let (x, _) = xy(&window_by_title(&c, "Rechts"));
    assert!((0..800).contains(&x), "Fenster auf dem ersten Bildschirm erwartet, x = {x}");
}

/// GLES-Pfad (wie DRM, aber ohne Bildschirm): Fenster öffnen, App beendet sich selbst, der
/// Compositor muss danach weiter antworten. Ohne Software-EGL-Gerät übersprungen.
#[test]
fn gles_survives_client_exit() {
    let probe = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless-gles", "--socket", "nocta-gles-probe", "-c", "true", "--exit-with-command"])
        .env("XDG_RUNTIME_DIR", std::env::temp_dir())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    if !probe.success() {
        eprintln!("ÜBERSPRUNGEN: headless-gles nicht verfügbar");
        return;
    }
    let c = start_backend("gles", "headless-gles", "800x600");
    {
        let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Weg", 0xFF00FF00);
        std::thread::sleep(std::time::Duration::from_millis(1500)); // Vorrats-Standbild entsteht
    } // Verbindung zu: Client beendet
    std::thread::sleep(std::time::Duration::from_millis(800));
    let o = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    assert_eq!(o["ok"], true);
    let s = ipc(&c, serde_json::json!({"cmd": "screenshot", "path": c.runtime.join("g.png").to_str().unwrap()}));
    assert_eq!(s["ok"], true, "{s}");
}

/// GPU-Glas (gpu_glass.rs) im GLES-Pfad: das grüne Fenster scheint durch das Glasfenster,
/// getönt; in Ruhe wird die Szene nicht neu gezeichnet. Mit NOCTA_GLASS=cpu derselbe Aufbau als
/// Vergleich (Bildschirmfotos gpu.png/cpu.png im Laufzeitordner). Ohne EGL übersprungen.
#[test]
fn gles_gpu_glass_shows_window_behind() {
    let probe = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless-gles", "--socket", "nocta-gles-probe2", "-c", "true", "--exit-with-command"])
        .env("XDG_RUNTIME_DIR", std::env::temp_dir())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    if !probe.success() {
        eprintln!("ÜBERSPRUNGEN: headless-gles nicht verfügbar");
        return;
    }
    for mode in ["gpu", "cpu"] {
        let c = start_backend_env(&format!("gg{mode}"), "headless-gles", "800x600", &[("NOCTA_GLASS", mode)]);
        let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Grün", 0xFF00FF00);
        let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Glas", 0x00000000);
        let shot = c.runtime.join(format!("{mode}.png"));
        let captures = || ipc(&c, serde_json::json!({"cmd": "stats"}))["glass_captures"].as_u64().unwrap();
        let mut before = u64::MAX;
        for _ in 0..60 {
            assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
            let now = captures();
            if now == before {
                break;
            }
            before = now;
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if let Ok(dir) = std::env::var("NOCTA_TEST_SHOTS") {
            let _ = std::fs::copy(&shot, std::path::Path::new(&dir).join(format!("glass-{mode}.png")));
        }
        let gruen = window_by_title(&c, "Grün");
        let glas = window_by_title(&c, "Glas");
        let (gx, gy) = xy(&gruen);
        let (sx, sy) = xy(&glas);
        let (cx, cy) = ((sx + W as i64 / 2) as u32, (sy + H as i64 / 2) as u32);
        assert!(cx as i64 > gx && (cx as i64) < gx + W as i64 && cy as i64 > gy && (cy as i64) < gy + H as i64);
        let p = pixel(shot.to_str().unwrap(), cx, cy);
        assert!(p[1] > 90 && p[1] as i32 > p[0] as i32 + 40 && p[1] as i32 > p[2] as i32 + 30, "{mode}: Grün muss durchscheinen: {p:?}");
        assert!(p[1] < 250, "{mode}: Glas muss tönen: {p:?}");
        for _ in 0..5 {
            assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
        }
        assert_eq!(captures(), before, "{mode}: unveränderte Szene darf nicht neu gezeichnet werden");
    }
}

/// Bewegt sich hinter einem Fenster etwas, wird dessen Glas höchstens zehnmal je Sekunde neu gerechnet
/// statt bei jedem Bild (D-234). Der letzte Stand kommt trotzdem an, und ein ganz verdecktes Fenster
/// zeichnet nur noch in diesem Takt weiter. Ohne EGL übersprungen.
#[test]
fn gles_motion_behind_glass_is_cheap_and_still_arrives() {
    let probe = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless-gles", "--socket", "nocta-gles-probe5", "-c", "true", "--exit-with-command"])
        .env("XDG_RUNTIME_DIR", std::env::temp_dir())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    if !probe.success() {
        eprintln!("ÜBERSPRUNGEN: headless-gles nicht verfügbar");
        return;
    }
    let c = start_backend("hold", "headless-gles", "800x600");
    let (cn, mut q, mut s, back) = open_resizable(&c.runtime, &c.socket, "Hinten", 0xFFFF0000);
    let (fcn, mut fq, mut fs, front) = open_resizable(&c.runtime, &c.socket, "Vorn", 0x00000000);
    let count = |k: &str| ipc(&c, serde_json::json!({"cmd": "stats"}))[k].as_u64().unwrap();
    let settle = || std::thread::sleep(Duration::from_millis(1200)); // Öffnen-Animation, letzte Aufnahme

    // Halb verdeckt: Das hintere Fenster läuft im vollen Takt, das Glas davor nicht
    settle();
    let (glass, begun) = (count("glass_captures"), Instant::now());
    for i in 0..40 {
        back.paint(&cn, &mut q, &mut s, (W, H), |_, _| if i % 2 == 0 { 0xFF0000FF } else { 0xFFFF0000 });
    }
    back.paint(&cn, &mut q, &mut s, (W, H), |_, _| 0xFF00FF00);
    let allowed = begun.elapsed().as_millis() as u64 / 100 + 2;
    let used = count("glass_captures") - glass;
    assert!(used >= 2 && used <= allowed, "Glas {used}-mal neu, erlaubt {allowed}");
    std::thread::sleep(Duration::from_millis(300));
    let shot = c.runtime.join("hold.png");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
    let (x, y) = xy(&window_by_title(&c, "Vorn"));
    let p = pixel(shot.to_str().unwrap(), x as u32 + 120, y as u32 + 80);
    assert!(p[1] > p[0].saturating_add(40) && p[1] > p[2].saturating_add(30), "zuletzt gezeichnetes Grün fehlt im Glas: {p:?}");

    // Ganz verdeckt: höchstens zehn Bilder je Sekunde
    front.toplevel.set_maximized();
    fcn.flush().unwrap();
    roundtrip_until(&fcn, &mut fq, &mut fs, |s| s.configured_size.0 > 700);
    let (w, h) = fs.configured_size;
    front.draw(&fcn, &mut fq, &mut fs, w, h);
    settle();
    let begun = Instant::now();
    for _ in 0..8 {
        back.draw(&cn, &mut q, &mut s, W, H);
    }
    assert!(begun.elapsed() > Duration::from_millis(600), "verdecktes Fenster läuft zu schnell: {:?}", begun.elapsed());
}

/// Glas-Tabs von Umbra (D-145): Die Rahmenfarbe des Browserthemas wird oben im Fenster zu Glas, die
/// Seite darunter bleibt unverändert. Ein anderes Thema und andere Apps bleiben ganz deckend.
#[test]
fn browser_frame_becomes_glass() {
    let probe = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless-gles", "--socket", "nocta-gles-probe3", "-c", "true", "--exit-with-command"])
        .env("XDG_RUNTIME_DIR", std::env::temp_dir())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    if !probe.success() {
        eprintln!("ÜBERSPRUNGEN: headless-gles nicht verfügbar");
        return;
    }
    let bg = nocta_design::tokens().color("background");
    let theme = 0xFF00_0000 | (bg.r as u32) << 16 | (bg.g as u32) << 8 | bg.b as u32;
    for (name, app, argb, glass) in
        [("umbra", "umbra", theme, true), ("fremd", "umbra", 0xFF40_4040, false), ("andere", "nocta.test", theme, false)]
    {
        let c = start_backend(&format!("br{name}"), "headless-gles", "800x600");
        let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Grün", 0xFF00FF00);
        let (_c2, _q2, _s2, _t2) = open_app_window(&c.runtime, &c.socket, "Browser", app, argb);
        std::thread::sleep(std::time::Duration::from_millis(700));
        let shot = c.runtime.join("browser.png");
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
        let (x, y) = xy(&window_by_title(&c, "Browser"));
        let at = |dy: i64| pixel(shot.to_str().unwrap(), (x + W as i64 / 2) as u32, (y + dy) as u32);
        let own = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8];
        let same = |p: [u8; 3]| p.iter().zip(own).all(|(a, b)| a.abs_diff(b) <= 2);
        let rgb = |p: &[u8]| [p[0], p[1], p[2]];
        assert_eq!(!same(rgb(&at(60))), glass, "{name}: oben {:?}", at(60));
        if glass {
            assert!(at(60)[1] > own[1] + 25, "{name}: Grün muss durch die Tabs scheinen: {:?}", at(60));
        }
        assert!(same(rgb(&at(110))), "{name}: Seite unverändert: {:?}", at(110));
    }
}

/// Adressfeld von Umbra (D-152): Glas wie die Suche der Startseite. Klappt Chromium die Vorschläge
/// auf, bleibt die Liste deckend, sonst wäre sie nicht zu lesen.
#[test]
fn browser_address_field_is_solid_with_gradient() {
    let probe = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless-gles", "--socket", "nocta-gles-probe4", "-c", "true", "--exit-with-command"])
        .env("XDG_RUNTIME_DIR", std::env::temp_dir())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    if !probe.success() {
        eprintln!("ÜBERSPRUNGEN: headless-gles nicht verfügbar");
        return;
    }
    let argb = |[r, g, b]: [u8; 3]| 0xFF00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32;
    let t = nocta_design::tokens();
    let (key, up, sunken) = (t.color("background"), t.color("surface-raised"), t.color("surface-sunken"));
    // Leiste wie in design/chromium/generate.py: surface-raised deckend über background
    let over = |a: u8, b: u8| (a as f32 * up.a as f32 / 255.0 + b as f32 * (1.0 - up.a as f32 / 255.0)).round() as u8;
    let (frame, bar, field) =
        ([key.r, key.g, key.b], [over(up.r, key.r), over(up.g, key.g), over(up.b, key.b)], [sunken.r, sunken.g, sunken.b]);

    let hover = [96u8, 104, 110];
    let c = start_backend("brfield", "headless-gles", "800x600");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Grün", 0xFF00FF00);
    let (conn, mut q, mut st, win) = open_resizable(&c.runtime, &c.socket, "Browser", argb(frame));
    win.toplevel.set_app_id("umbra".into());
    for (open, focus) in [(false, false), (false, true), (true, false)] {
        win.paint(&conn, &mut q, &mut st, (W, H), |x, y| {
            // Pille von x 100 bis 220, y 46 bis 80
            let dx = (x as f32 + 0.5 - 160.0).abs() - 43.0;
            let out = dx.max(0.0).hypot(y as f32 + 0.5 - 63.0);
            let inside = out < 17.0;
            // Chromiums eigener Rand beim Tippen: Er steht einen Punkt über
            if focus && (15.0..18.0).contains(&out) {
                return argb([168, 199, 250]);
            }
            // Aktiver Tab von x 39 bis 150, links Tabsuche und rechts „+“ mit Grund unter dem Zeiger
            let round = |cx: f32| (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - 20.0) < 14.0;
            argb(match y {
                _ if inside => field,
                6..40 if (39..150).contains(&x) => bar,
                6..34 if (6..34).contains(&x) || round(171.0) => hover,
                0..40 => frame,
                40..86 => bar,
                _ => [255; 3],
            })
        });
        if open {
            // Vorschlagsliste wie Chromium: eigene Unterfläche ab (73, 25), Liste x 90 bis 230, y 41 bis 160
            let qh = q.handle();
            let surface = st.compositor.clone().unwrap().create_surface(&qh, ());
            let sub = st.subcompositor.clone().unwrap().get_subsurface(&surface, &win.surface, &qh, ());
            sub.set_position(73, 25);
            sub.set_desync();
            win.surface.commit();
            let list =
                TestWindow { surface, qh, shm: win.shm.clone(), runtime: win.runtime.clone(), argb: 0, toplevel: win.toplevel.clone() };
            list.paint(&conn, &mut q, &mut st, (174, 164), |x, y| {
                let (dx, dy) = ((x as f32 + 0.5 - 87.0).abs() - 54.0, (y as f32 + 0.5 - 75.5).abs() - 43.5);
                if dx.max(0.0).hypot(dy.max(0.0)) < 16.0 {
                    argb(field)
                } else {
                    0
                }
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(700));
        let shot = c.runtime.join(format!("field{open}{focus}.png"));
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
        let (x, y) = xy(&window_by_title(&c, "Browser"));
        let at = |dx: i64, dy: i64| pixel(shot.to_str().unwrap(), (x + dx) as u32, (y + dy) as u32);
        let (left, middle, right) = (at(108, 63), at(160, 63), at(212, 63));
        assert!(middle.iter().zip(field).all(|(a, b)| a.abs_diff(b) <= 4), "Feld deckend: {middle:?}");
        assert!(left[1] > field[1] + 15 && left[1] > left[0] + 15, "Links türkis: {left:?}");
        assert!(right[0] > field[0] + 15 && right[2] > right[1] + 15, "Rechts violett: {right:?}");
        // Knöpfe neben dem Tab bleiben ganz und rund, der Rand des Tabs endet violett
        let (plus, search, empty) = ([at(159, 20), at(183, 20)], [at(8, 20), at(8, 8)], at(200, 20));
        assert!(plus.iter().all(|p| p[0] > empty[0] + 25), "„+“ abgeschnitten: {plus:?}, daneben {empty:?}");
        assert!(search[0][0] > search[1][0] + 25, "Tabsuche nicht rund: {search:?}");
        let edge: Vec<_> = (150..159).map(|x| at(x, 20)).collect();
        assert!(edge.iter().any(|p| p[2] > 180 && p[2] > p[1] + 25), "Tabrand rechts violett: {edge:?}");
        if focus {
            // Von Chromiums Rand darf innen nichts übrig bleiben, auch nicht am äußersten Punkt der Rundung
            // (sein helles Blau hat mehr Rot als unser Türkis)
            let rest: Vec<_> = (96..108).map(|x| at(x, 63)).collect();
            assert!(rest.iter().all(|p| p[0] < 130), "Rest von Chromiums Rand: {rest:?}");
        }
        if open {
            // Der Rand geht auch unter der Leiste ganz um die Liste
            let page = [at(90, 130), at(229, 130), at(160, 159)];
            assert!(page.iter().all(|p| p[2] > field[2] + 25), "Rand um die Liste: {page:?}");
            assert_eq!(at(160, 163)[..3], [255; 3], "Unter der Liste beginnt die Seite");
        }
        assert_eq!(at(20, 110)[..3], [255; 3], "Seite unverändert");
    }
}

/// set_scale 2 macht den Bildschirm logisch halb so groß: ein Fenster, das dann nicht mehr
/// passt, darf den Compositor nicht abstürzen lassen (VM-Lauf zu 7202b7c) und wird verkleinert.
#[test]
fn scale_up_with_large_window_does_not_panic() {
    let c = start_with_size("scalebig", "800x600");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Groß", 0xFF00FF00);
    let r = ipc(&c, serde_json::json!({"cmd": "set_scale", "scale": 3.0}));
    assert_eq!(r["ok"], true, "{r}");
    let o = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    assert_eq!(o["ok"], true, "Compositor antwortet nach set_scale");
    let w = window_by_title(&c, "Groß");
    let area = &o["outputs"][0]["usable"];
    let (y, h) = (w["y"].as_i64().unwrap(), w["height"].as_i64().unwrap());
    assert!(y >= area["y"].as_i64().unwrap(), "Fenster beginnt im nutzbaren Bereich: {w}");
    assert!(w["x"].as_i64().unwrap() >= 0, "{w}");
    assert!(h <= area["height"].as_i64().unwrap() + 40, "Höhe {h} passt (mit Titelleiste) in den Bereich: {w}");
}

/// Zoom je Bildschirm (D-132): Apps bekommen den Wert des Bildschirms, auf dem ihr Fenster liegt,
/// auch nach dem Umziehen; ein maximiertes Fenster bleibt beim Umstellen auf seinem Bildschirm.
#[test]
fn window_gets_the_zoom_of_its_screen_and_stays_there() {
    let c = start_with_size("zoomwin", "640x480,800x450");
    // Ohne Bewegung: Jedes Zwischenbild rechnet hier Glas auf der CPU
    std::fs::create_dir_all(c.runtime.join("nocta")).unwrap();
    std::fs::write(c.runtime.join("nocta/motion"), "all=off\n").unwrap();
    let set = |name: &str, scale: f64| {
        let r = ipc(&c, serde_json::json!({"cmd": "set_scale", "scale": scale, "output": name}));
        assert_eq!(r["ok"], true, "{r}");
    };
    set("HEADLESS-2", 1.25);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 100, "y": 400}));
    let (conn, mut q, mut st, win) = open_resizable(&c.runtime, &c.socket, "Zoom", 0xFF333333);
    let manager = st.fractional.clone().expect("wp_fractional_scale_manager_v1");
    manager.get_fractional_scale(&win.surface, &q.handle(), ());
    roundtrip_until(&conn, &mut q, &mut st, |s| s.preferred == 120);
    // An der Titelleiste auf den zweiten Bildschirm ziehen
    let w = window_by_title(&c, "Zoom");
    let (x, y) = (xy(&w).0 + 60, xy(&w).1 - 10);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 300, "y": y}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1100, "y": 200}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1100, "y": 200, "button": "release"}));
    roundtrip_until(&conn, &mut q, &mut st, |s| s.preferred == 150);
    // Dort maximieren (640×360 logisch), dann auf 100 % (800×450): Der erste Bildschirm ist
    // unverändert, das Fenster bleibt auf dem zweiten und füllt ihn
    let (bx, by) = button_pos(&window_by_title(&c, "Zoom"), 1);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": "release"}));
    let tb = nocta_design::tokens().window.titlebar_height as i32;
    let g = nocta_design::tokens().spacing("sm") as i32;
    let full = |w: i32, h: i32| (w - 2 * g, h - tb - 2 * g);
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == full(640, 360));
    win.draw(&conn, &mut q, &mut st, full(640, 360).0, full(640, 360).1);
    set("HEADLESS-2", 1.0);
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == full(800, 450) && s.preferred == 120);
    win.draw(&conn, &mut q, &mut st, full(800, 450).0, full(800, 450).1);
    // Der erste wird schmaler: Der Nachbar rückt nach und nimmt das Fenster mit
    set("HEADLESS-1", 1.25);
    let w = window_by_title(&c, "Zoom");
    assert_eq!((w["maximized"].as_bool(), xy(&w)), (Some(true), ((512 + g) as i64, (tb + g) as i64)));
    assert_eq!(st.preferred, 120);
    // Unter 100 % zeichnen Apps doppelt so fein (75 % → 150 %), das Bild wird genau halbiert (D-233)
    set("HEADLESS-2", 0.75);
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == full(1067, 600) && s.preferred == 180);
}

#[test]
fn pointer_fx_ctrl_tap_drops_ripple_and_settings_persist() {
    let c = start("pointerfx");
    let r = ipc(&c, serde_json::json!({"cmd": "pointer_fx"}));
    assert_eq!((r["shake"].as_bool(), r["ripple"].as_bool()), (Some(true), Some(true)), "{r}");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 400, "y": 300}));
    // Strg allein kurz tippen: ein Tropfen; Strg+C: keiner
    ipc(&c, serde_json::json!({"cmd": "key", "code": 29})); // Tippen: Drücken + Loslassen
                                                            // Gezählt wird über "drops" (gesamt): ein laufender Tropfen kann auf langsamen Rechnern
                                                            // schon abgelaufen sein, bevor die nächste Abfrage kommt
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "pointer_fx"}))["drops"], 1);
    ipc(&c, serde_json::json!({"cmd": "key", "code": 29, "state": "press"}));
    ipc(&c, serde_json::json!({"cmd": "key", "code": 46}));
    ipc(&c, serde_json::json!({"cmd": "key", "code": 29, "state": "release"}));
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "pointer_fx"}))["drops"], 1);
    // Für das Bild mit laufender Welle einen frischen Tropfen auslösen
    ipc(&c, serde_json::json!({"cmd": "key", "code": 29})); // Tippen: Drücken + Loslassen
                                                            // Ein Bild mit laufender Welle lässt sich zeichnen (Sichtprüfung: GIF im Thread)
    std::thread::sleep(std::time::Duration::from_millis(nocta_design::tokens().pointer.ripple_duration as u64 / 2));
    let shot = c.runtime.join("fx.png");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
    // Abschalten wird gespeichert und wirkt sofort
    let r = ipc(&c, serde_json::json!({"cmd": "pointer_fx", "ripple": false}));
    assert_eq!(r["ok"], true, "{r}");
    let saved = std::fs::read_to_string(c.runtime.join("nocta/pointer")).unwrap();
    assert!(saved.contains("ripple=off") && saved.contains("shake=on"), "{saved}");
    ipc(&c, serde_json::json!({"cmd": "key", "code": 29})); // Tippen: Drücken + Loslassen
    let r = ipc(&c, serde_json::json!({"cmd": "pointer_fx"}));
    assert_eq!((r["ripples"].as_u64(), r["drops"].as_u64()), (Some(0), Some(2)), "abgeschaltet: alle Tropfen weg, kein neuer: {r}");
}

/// Jede Rolle nimmt jede Datei; auch das Theme für Apps mit eigenen Zeigerbildern folgt
#[test]
fn every_pointer_role_takes_any_file() {
    let c = start("roles");
    let icons = c.runtime.join("icons");
    std::fs::create_dir_all(icons.join("Paket/cursors")).unwrap();
    // Kleinste gültige XCursor-Datei: ein Bild 1 × 1, rot
    let mut x = b"Xcur".to_vec();
    for v in [16u32, 0x1_0000, 1, 0xfffd_0002, 24, 28, 36, 0xfffd_0002, 24, 1, 1, 1, 0, 0, 0, 0xffff_0000] {
        x.extend(v.to_le_bytes());
    }
    std::fs::write(icons.join("Paket/cursors/xterm"), &x).unwrap();
    let set = |role: &str, source: &str| ipc(&c, serde_json::json!({"cmd": "pointer_fx", "role": role, "source": source}));
    for (role, source) in [("pointer", "Paket/fehlt"), ("quatsch", "Paket/xterm"), ("pointer", "Paket/../../ipc.sock")] {
        assert_eq!(set(role, source)["ok"], false, "{role} {source}");
    }
    // Der Textstrich aus dem Paket als Hand, Noctas Fadenkreuz als Pfeil
    set("pointer", "Paket/xterm");
    let r = set("default", "nocta-zeiger/crosshair");
    assert_eq!(r["roles"], serde_json::json!({"default": "nocta-zeiger/crosshair", "pointer": "Paket/xterm"}), "{r}");
    let saved = std::fs::read_to_string(c.runtime.join("nocta/pointer")).unwrap();
    assert!(saved.contains("role.pointer=Paket/xterm\n"), "{saved}");
    let read = |n: &str| std::fs::read(icons.join("nocta-zeiger/cursors").join(n)).unwrap_or_default();
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let t0 = std::time::Instant::now();
        while !done() {
            assert!(t0.elapsed().as_secs() < 60, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    wait("Theme für Apps", &|| read("hand2") == x && !read("left_ptr").is_empty() && read("left_ptr") == read("crosshair"));
    // Paket gelöscht: Seine Zeiger sind abgewählt, der andere bleibt
    let r = ipc(&c, serde_json::json!({"cmd": "pointer_fx", "forget": "Paket"}));
    assert_eq!(r["roles"], serde_json::json!({"default": "nocta-zeiger/crosshair"}), "{r}");
    assert_eq!(set("all", "")["roles"], serde_json::json!({}));
}

#[test]
fn touchpad_scroll_direction_is_saved() {
    let c = start("touchpad");
    let r = ipc(&c, serde_json::json!({"cmd": "touchpad"}));
    assert_eq!((r["present"].as_bool(), r["natural_scroll"].as_bool()), (Some(false), Some(false)), "{r}");
    let r = ipc(&c, serde_json::json!({"cmd": "touchpad", "natural_scroll": true}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "touchpad"}))["natural_scroll"], true);
    let saved = std::fs::read_to_string(c.runtime.join("nocta/touchpad")).unwrap();
    assert_eq!(saved, "natural_scroll=on\nspeed=1\ngestures=off\ntap=on\n");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "touchpad"}))["tap"], true);
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "touchpad", "tap": false}))["tap"], false);
    assert!(std::fs::read_to_string(c.runtime.join("nocta/touchpad")).unwrap().contains("tap=off"));
    let r = ipc(&c, serde_json::json!({"cmd": "touchpad", "speed": 0.5}));
    assert_eq!((r["natural_scroll"].as_bool(), r["speed"].as_f64()), (Some(true), Some(0.5)), "{r}");
}

#[test]
fn outputs_arrange_rotate_change_mode_and_revert_unconfirmed() {
    let c = start_backend_env("outputs", "headless", "1600x900,1280x800", &[("NOCTA_OUTPUT_TRIAL_SECS", "2")]);
    let outs = |c: &Compositor| ipc(c, serde_json::json!({"cmd": "outputs"}));
    let r = outs(&c);
    let o = &r["outputs"];
    assert_eq!(
        (o[0]["name"].as_str(), o[0]["primary"].as_bool(), o[0]["number"].as_i64()),
        (Some("HEADLESS-1"), Some(true), Some(1)),
        "{r}"
    );
    assert!(o[1]["modes"].as_array().unwrap().len() >= 2, "{r}");
    // Überlappung und Lücke werden abgelehnt
    let bad = ipc(&c, serde_json::json!({"cmd": "apply_outputs", "outputs": [{"name": "HEADLESS-2", "x": 1500, "y": 0}]}));
    assert!(bad["error"].as_str().unwrap().contains("überlappen"), "{bad}");
    let gap = ipc(&c, serde_json::json!({"cmd": "apply_outputs", "outputs": [{"name": "HEADLESS-2", "x": 1700, "y": 0}]}));
    assert!(gap["error"].as_str().unwrap().contains("berührt"), "{gap}");
    // Probe: Bildschirm 2 gedreht unter Bildschirm 1, Hauptbildschirm, Bildschirm 1 mit 1280×720
    let req = serde_json::json!({"cmd": "apply_outputs", "outputs": [
        {"name": "HEADLESS-1", "mode": {"width": 1280, "height": 720, "refresh": 60000}, "x": 0, "y": 0},
        {"name": "HEADLESS-2", "x": 200, "y": 720, "transform": "90", "primary": true}]});
    assert_eq!(ipc(&c, req.clone())["ok"], true);
    let r = outs(&c);
    let o = &r["outputs"];
    assert!(r["trial"].as_f64().unwrap() > 0.0, "{r}");
    assert_eq!(o[0]["name"], "HEADLESS-2", "Hauptbildschirm zuerst: {r}");
    assert_eq!(
        (o[0]["x"].as_i64(), o[0]["y"].as_i64(), o[0]["width"].as_i64(), o[0]["height"].as_i64()),
        (Some(200), Some(720), Some(800), Some(1280)),
        "{r}"
    );
    assert_eq!((o[1]["width"].as_i64(), o[1]["height"].as_i64()), (Some(1280), Some(720)), "{r}");
    // Kennzeichnung lässt sich zeichnen
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "identify_outputs", "on": true}))["ok"], true);
    let shot = c.runtime.join("ident.png");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
    // Ohne Bestätigung nach Ablauf zurück
    std::thread::sleep(std::time::Duration::from_millis(2600));
    let r = outs(&c);
    assert!(r["trial"].is_null(), "{r}");
    assert_eq!((r["outputs"][0]["name"].as_str(), r["outputs"][0]["width"].as_i64()), (Some("HEADLESS-1"), Some(1600)), "{r}");
    assert!(!c.runtime.join("nocta/display").exists(), "Probe darf nichts speichern");
    // Bestätigt: bleibt und wird gespeichert
    assert_eq!(ipc(&c, req)["ok"], true);
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "confirm_outputs"}))["ok"], true);
    std::thread::sleep(std::time::Duration::from_millis(2600));
    assert_eq!(outs(&c)["outputs"][0]["name"], "HEADLESS-2");
    let saved = std::fs::read_to_string(c.runtime.join("nocta/display")).unwrap();
    assert!(saved.contains("output HEADLESS-2 mode=1280x800@60000 pos=200,720 transform=90 scale=1 primary"), "{saved}");
    assert!(saved.contains("output HEADLESS-1 mode=1280x720@60000 pos=0,0 transform=normal scale=1"), "{saved}");
}

#[test]
fn night_light_settings_persist_and_report_support() {
    let c = start("night");
    let r = ipc(&c, serde_json::json!({"cmd": "night_light"}));
    assert_eq!((r["on"].as_bool(), r["supported"].as_bool()), (Some(false), Some(false)), "headless hat keine Gamma-Tabelle: {r}");
    let r = ipc(&c, serde_json::json!({"cmd": "night_light", "on": true, "temperature": 3400, "from": "20:00", "to": "07:00"}));
    assert_eq!((r["ok"].as_bool(), r["temperature"].as_u64(), r["from"].as_str()), (Some(true), Some(3400), Some("20:00")), "{r}");
    let saved = std::fs::read_to_string(c.runtime.join("nocta/display")).unwrap();
    assert!(saved.contains("night on temperature=3400 from=20:00 to=07:00"), "{saved}");
    let r = ipc(&c, serde_json::json!({"cmd": "night_light", "schedule": null, "temperature": 99999}));
    assert_eq!((r["from"].is_null(), r["temperature"].as_u64()), (true, Some(6500)), "{r}");
}

#[test]
fn window_snaps_to_edges_layout_chooser_and_super_arrows() {
    let c = start("snap");
    let (_c, _q, _s, _t) = open_window(&c.runtime, &c.socket, "Rast", 0xFF0055AA);
    let tb = nocta_design::tokens().window.titlebar_height as i64;
    let g = *nocta_design::tokens().spacing.get("sm").unwrap() as i64;
    let usable = ipc(&c, serde_json::json!({"cmd": "outputs"}))["outputs"][0]["usable"].clone();
    let (ux, uy) = (usable["x"].as_i64().unwrap(), usable["y"].as_i64().unwrap());
    let drag = |from: (i64, i64), to: (i64, i64)| {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": from.0, "y": from.1, "button": "press"}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": (from.0 + to.0) / 2, "y": (from.1 + to.1) / 2}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": to.0, "y": to.1}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": to.0, "y": to.1, "button": "release"}));
    };
    // An den linken Rand ziehen: linke Hälfte mit Abstand
    let (x, y) = xy(&window_by_title(&c, "Rast"));
    drag((x + 40, y - tb / 2), (1, 300));
    assert_eq!(xy(&window_by_title(&c, "Rast")), (ux + g, uy + g + tb));
    // Super+→: rechte Hälfte (800 px breit: (800 - g) / 2 + g)
    ipc(&c, serde_json::json!({"cmd": "key", "code": 125, "state": "press"}));
    ipc(&c, serde_json::json!({"cmd": "key", "code": 106}));
    ipc(&c, serde_json::json!({"cmd": "key", "code": 125, "state": "release"}));
    assert_eq!(xy(&window_by_title(&c, "Rast")).0, ux + g + (800 - g) / 2);
    // Herausziehen gibt die alte Größe zurück, dann über die Layout-Auswahl ins rechte Drittel
    let (x, y) = xy(&window_by_title(&c, "Rast"));
    drag((x + 40, y - tb / 2), (400, 300));
    let n = 6i64;
    let (cell_w, cell_h, gap_c, pad) = (84i64, 54i64, 10i64, 12i64);
    let cw = 2 * pad + n * cell_w + (n - 1) * gap_c;
    let cx = ux + (800 - cw) / 2;
    let cy = uy + 14;
    // Layout 2 (Drittel), Zone 2: rechtes Drittel der Kachel
    let zx = cx + pad + 2 * (cell_w + gap_c) + cell_w * 5 / 6;
    let zy = cy + pad + cell_h / 2;
    // Nur dorthin ziehen reicht nicht mehr: die Auswahl kommt erst nach kurzem Halten oben am Rand
    let (x, y) = xy(&window_by_title(&c, "Rast"));
    drag((x + 40, y - tb / 2), (zx, zy));
    assert_ne!(xy(&window_by_title(&c, "Rast")).0, ux + g + ((2.0 / 3.0) * (800 - g) as f64).round() as i64, "Auswahl ohne Halten");
    let (x, y) = xy(&window_by_title(&c, "Rast"));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 40, "y": y - tb / 2, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": zx, "y": 1}));
    std::thread::sleep(std::time::Duration::from_millis(nocta_design::tokens().motion.snap_hold as u64 + 250));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": zx, "y": zy + 20}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": zx, "y": zy}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": zx, "y": zy, "button": "release"}));
    let third_x = ux + g + ((2.0 / 3.0) * (800 - g) as f64).round() as i64;
    assert_eq!(xy(&window_by_title(&c, "Rast")), (third_x, uy + g + tb));
    // Oben gegen den Rand ziehen und halten, loslassen: maximiert (auch mit offener Auswahl)
    let (x, y) = xy(&window_by_title(&c, "Rast"));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 40, "y": y - tb / 2, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 200, "y": 1}));
    std::thread::sleep(std::time::Duration::from_millis(nocta_design::tokens().motion.snap_hold as u64 + 250));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 200, "y": 1, "button": "release"}));
    assert_eq!(window_by_title(&c, "Rast")["maximized"], true);
}

/// Auf dem Breitbild (21:9) schaltet mehrfaches Super+← Hälfte → Drittel → zwei Drittel, und
/// Super+→ aus dem linken Drittel führt ins mittlere Drittel.
#[test]
fn super_arrows_snap_to_thirds_on_ultrawide() {
    let c = start_with_size("drittel", "3440x1440");
    let (_c, _q, _s, _t) = open_window(&c.runtime, &c.socket, "Drittel", 0xFF0055AA);
    let g = *nocta_design::tokens().spacing.get("sm").unwrap() as i64;
    let usable = ipc(&c, serde_json::json!({"cmd": "outputs"}))["outputs"][0]["usable"].clone();
    let (ux, uw) = (usable["x"].as_i64().unwrap(), usable["width"].as_i64().unwrap());
    let super_key = |code: u32| {
        ipc(&c, serde_json::json!({"cmd": "key", "code": 125, "state": "press"}));
        ipc(&c, serde_json::json!({"cmd": "key", "code": code}));
        ipc(&c, serde_json::json!({"cmd": "key", "code": 125, "state": "release"}));
    };
    let at = |f: f64| ux + g + (f * (uw - g) as f64).round() as i64;
    let x = || xy(&window_by_title(&c, "Drittel")).0;
    // Rechts: Hälfte → Drittel → zwei Drittel → Hälfte (Testfenster ändert seine Puffergröße
    // nicht, deshalb wird die Lage geprüft)
    super_key(106);
    assert_eq!(x(), at(0.5));
    super_key(106);
    assert_eq!(x(), at(2.0 / 3.0));
    super_key(106);
    assert_eq!(x(), at(1.0 / 3.0));
    super_key(106);
    assert_eq!(x(), at(0.5));
    // Aus dem rechten Drittel zur Mitte hin: mittleres Drittel
    super_key(106);
    super_key(105);
    assert_eq!(x(), at(1.0 / 3.0));
}

// ---- Xwayland ------------------------------------------------------------------------------

/// Wartet, bis `cond` auf die IPC-Fensterliste zutrifft (höchstens 10 s).
fn wait_windows(c: &Compositor, cond: impl Fn(&[serde_json::Value]) -> bool) -> Vec<serde_json::Value> {
    for _ in 0..100 {
        let list = ipc(c, serde_json::json!({"cmd": "windows"}))["windows"].as_array().cloned().unwrap_or_default();
        if cond(&list) {
            return list;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("Bedingung nicht erreicht: {:?}", ipc(c, serde_json::json!({"cmd": "windows"})));
}

/// Beendet ein im Test gestartetes Programm sicher.
struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// X11-Programme (Steam, ältere Spiele) laufen über Xwayland: Fenster erscheinen, bekommen
/// Fokus, Vollbild deckt die Ausgabe, und die Zwischenablage geht in beide Richtungen.
/// Braucht Xwayland, xterm, xclip und wl-clipboard (CI installiert sie).
#[test]
fn x11_window_focus_fullscreen_and_clipboard() {
    // Ohne Xwayland und xterm/xclip (z. B. in schlanken Entwicklungscontainern) gibt es nichts zu
    // prüfen; die CI installiert beides, dort läuft der Test immer.
    let have =
        |p: &str| std::process::Command::new("sh").args(["-c", &format!("command -v {p}")]).output().is_ok_and(|o| o.status.success());
    if std::env::var_os("CI").is_none() && !["Xwayland", "xterm", "xclip"].iter().all(|p| have(p)) {
        eprintln!("übersprungen: Xwayland, xterm oder xclip fehlt");
        return;
    }
    let c = start_backend_env("x11", "headless", "1024x768", &[("NOCTA_XWAYLAND", "1")]);
    let mut xdisplay = None;
    for _ in 0..100 {
        let v = ipc(&c, serde_json::json!({"cmd": "version"}));
        if v["xwm"] == true {
            xdisplay = v["xdisplay"].as_u64();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let display = format!(":{}", xdisplay.expect("Xwayland startet (ist das Paket xwayland installiert?)"));
    let run = |prog: &str, args: &[&str]| {
        Command::new(prog)
            .args(args)
            .env("DISPLAY", &display)
            .env("XDG_RUNTIME_DIR", &c.runtime)
            .env("WAYLAND_DISPLAY", &c.socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{prog} fehlt: {e}"))
    };

    // Fenster erscheint als X11-Fenster, mittig und fokussiert
    let _term = Kill(run("xterm", &["-T", "x11-test", "-geometry", "40x10", "-e", "sleep 60"]));
    let list = wait_windows(&c, |l| l.iter().any(|w| w["title"] == "x11-test" && w["focused"] == true));
    let w = list.iter().find(|w| w["title"] == "x11-test").unwrap();
    assert_eq!(w["x11"], true);
    assert_eq!(w["app_id"], "XTerm");

    // Vollbild deckt die ganze Ausgabe
    let _full = Kill(run("xterm", &["-T", "x11-voll", "-fullscreen", "-e", "sleep 60"]));
    let list = wait_windows(&c, |l| l.iter().any(|w| w["title"] == "x11-voll" && w["fullscreen"] == true));
    let w = list.iter().find(|w| w["title"] == "x11-voll").unwrap();
    assert_eq!((w["x"].as_i64(), w["y"].as_i64(), w["width"].as_i64(), w["height"].as_i64()), (Some(0), Some(0), Some(1024), Some(768)));

    // Will das Vollbild kleiner sein (Spiel in 4:3 bzw. 16:9 auf breiterem Bildschirm), sitzt es
    // mittig, daneben schwarze Ränder (D-049)
    if have("xdotool") {
        let out = run("xdotool", &["search", "--name", "x11-voll"]).wait_with_output().unwrap();
        let id = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or_default().to_string();
        run("xdotool", &["windowsize", &id, "640", "480"]).wait().unwrap();
        let list = wait_windows(&c, |l| l.iter().any(|w| w["title"] == "x11-voll" && w["width"] == 640));
        let w = list.iter().find(|w| w["title"] == "x11-voll").unwrap();
        assert_eq!((w["x"].as_i64(), w["y"].as_i64(), w["height"].as_i64()), (Some(192), Some(144), Some(480)));
        assert_eq!(w["fullscreen"], true);
        let shot = c.runtime.join("x11-letterbox.png");
        ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
        assert_eq!(pixel(shot.to_str().unwrap(), 50, 384)[..3], [0, 0, 0], "schwarzer Rand links");
    } else {
        eprintln!("Letterbox-Teil übersprungen: xdotool fehlt");
    }

    // Zwischenablage X11 -> Wayland
    let mut xclip = Kill(run("xclip", &["-selection", "clipboard", "-loops", "1"]));
    {
        let mut stdin = xclip.0.stdin.take().unwrap();
        stdin.write_all(b"aus-x11").unwrap();
    }
    let mut got = String::new();
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let out = run("wl-paste", &["-n"]).wait_with_output().unwrap();
        got = String::from_utf8_lossy(&out.stdout).into_owned();
        if got == "aus-x11" {
            break;
        }
    }
    assert_eq!(got, "aus-x11");

    // Zwischenablage Wayland -> X11 (wl-copy bleibt im Hintergrund, bis jemand anderes kopiert)
    let _copy = Kill(run("wl-copy", &["--foreground", "aus-wayland"]));
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let out = run("xclip", &["-o", "-selection", "clipboard", "-t", "UTF8_STRING"]).wait_with_output().unwrap();
        got = String::from_utf8_lossy(&out.stdout).into_owned();
        if got == "aus-wayland" {
            break;
        }
    }
    assert_eq!(got, "aus-wayland");
}

/// Bildschirm abstecken: Fenster wandert auf den verbleibenden und bleibt maximiert; Zeiger folgt.
/// Wieder anstecken: neuer Ausgang rechts daneben.
#[test]
fn unplugging_output_moves_windows_to_primary() {
    let c = start_with_size("hotplug", "800x600,1024x768");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1200.0, "y": 300.0}));
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Weg", 0xFF00FF00);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Gross", 0xFF0000FF);
    assert!(xy(&window_by_title(&c, "Weg")).0 >= 800);
    // „Gross“ maximieren (Super+↑)
    for (code, state) in [(125, "press"), (103, "press"), (103, "release"), (125, "release")] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": state}));
    }
    assert_eq!(window_by_title(&c, "Gross")["maximized"], true);

    assert_eq!(ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "remove", "name": "HEADLESS-2"}))["ok"], true);
    let outs = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    assert_eq!(outs["outputs"].as_array().unwrap().len(), 1);
    let w = window_by_title(&c, "Weg");
    let (x, y) = xy(&w);
    assert!((0..800).contains(&x) && (0..600).contains(&y), "Fenster nicht auf dem ersten Bildschirm: {w}");
    let g = window_by_title(&c, "Gross");
    assert_eq!(g["maximized"], true);
    assert!(g["width"].as_i64().unwrap() <= 800, "maximiert auf dem kleinen Bildschirm: {g}");
    let p = ipc(&c, serde_json::json!({"cmd": "pointer"}));
    assert!(p["x"].as_f64().unwrap() < 800.0);

    assert_eq!(
        ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "add", "name": "HEADLESS-3", "width": 640, "height": 480}))["ok"],
        true
    );
    let outs = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    let list = outs["outputs"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1]["x"].as_i64(), Some(800));
    // Letzter Bildschirm bleibt
    ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "remove", "name": "HEADLESS-3"}));
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "remove", "name": "HEADLESS-1"}))["ok"], false);
}

// ---- Alt+Tab ---------------------------------------------------------------------------------

fn key(c: &Compositor, code: u32, state: &str) {
    ipc(c, serde_json::json!({"cmd": "key", "code": code, "state": state}));
}

fn focused_title(c: &Compositor) -> String {
    let w = ipc(c, serde_json::json!({"cmd": "windows"}));
    w["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["focused"] == true)
        .map(|w| w["title"].as_str().unwrap().to_string())
        .unwrap_or_default()
}

#[test]
fn alt_tab_switches_windows_shows_list_and_escape_cancels() {
    const ALT: u32 = 56;
    const TAB: u32 = 15;
    const SHIFT: u32 = 42;
    const ESC: u32 = 1;
    let c = start_with_size("alttab", "1280x800");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Erstes", 0xFF00FF00);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Zweites", 0xFF0000FF);
    let (_c3, _q3, _s3, _t3) = open_window(&c.runtime, &c.socket, "Drittes", 0xFFFF0000);
    assert_eq!(focused_title(&c), "Drittes");
    // Alt halten, zweimal Tab: Liste zuletzt benutzt zuerst, Auswahl auf dem dritten Eintrag
    key(&c, ALT, "press");
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    let sw = ipc(&c, serde_json::json!({"cmd": "switcher"}));
    assert_eq!(sw["active"], true);
    let titles: Vec<&str> = sw["windows"].as_array().unwrap().iter().map(|w| w["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Drittes", "Zweites", "Erstes"]);
    assert_eq!(sw["selected"], 1);
    // Das Raster ist zu sehen, mittig im nutzbaren Bereich: drei Zellen nebeneinander, in jeder
    // die Live-Miniatur des Fensters in seiner Farbe (Zelle 252×198, Abstand 8, Rand 14,
    // Vorschaufläche 232×144 mit 10 Innenabstand)
    let usable = ipc(&c, serde_json::json!({"cmd": "outputs"}))["outputs"][0]["usable"].clone();
    let (ux, uy, uw, uh) = ["x", "y", "width", "height"].map(|k| usable[k].as_i64().unwrap()).into();
    let (gw, gh) = (3 * 252 + 2 * 8 + 28, 198 + 28);
    let (ox, oy) = (ux + (uw - gw) / 2, uy + (uh - gh) / 2);
    let thumb_center = |i: i64| ((ox + 14 + i * 260 + 10 + 116) as u32, (oy + 14 + 10 + 72) as u32);
    let shot = c.runtime.join("alttab.png");
    ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
    for (i, rgb) in [(0, [255u8, 0, 0]), (1, [0, 0, 255]), (2, [0, 255, 0])] {
        let (x, y) = thumb_center(i);
        assert_eq!(pixel(shot.to_str().unwrap(), x, y)[..3], rgb, "Miniatur {i}");
    }
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "switcher"}))["selected"], 2);
    // Umschalt+Tab geht zurück
    key(&c, SHIFT, "press");
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    key(&c, SHIFT, "release");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "switcher"}))["selected"], 1);
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    // Alt loslassen übernimmt
    key(&c, ALT, "release");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "switcher"}))["active"], false);
    assert_eq!(focused_title(&c), "Erstes");
    // Einmal Alt+Tab springt zum zuvor benutzten Fenster zurück (Durchblättern ändert die
    // Reihenfolge nicht, also ist das „Drittes“)
    key(&c, ALT, "press");
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    key(&c, ALT, "release");
    assert_eq!(focused_title(&c), "Drittes");
    // Escape bricht ab
    key(&c, ALT, "press");
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    key(&c, ESC, "press");
    key(&c, ESC, "release");
    key(&c, ALT, "release");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "switcher"}))["active"], false);
    assert_eq!(focused_title(&c), "Drittes");
    // Minimierte Fenster stehen am Ende und kommen beim Wählen zurück
    key(&c, 125, "press");
    key(&c, 50, "press");
    key(&c, 50, "release");
    key(&c, 125, "release");
    assert_eq!(window_by_title(&c, "Drittes")["minimized"], true);
    key(&c, ALT, "press");
    key(&c, SHIFT, "press");
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    key(&c, SHIFT, "release");
    let sw = ipc(&c, serde_json::json!({"cmd": "switcher"}));
    let last = sw["windows"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((last["title"].as_str(), last["minimized"].as_bool()), (Some("Drittes"), Some(true)));
    key(&c, ALT, "release");
    assert_eq!(window_by_title(&c, "Drittes")["minimized"], false);
    assert_eq!(focused_title(&c), "Drittes");
    // Mit der Maus: Alt+Tab öffnen, auf die dritte Zelle klicken übernimmt sofort
    key(&c, ALT, "press");
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    let order: Vec<String> = ipc(&c, serde_json::json!({"cmd": "switcher"}))["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["title"].as_str().unwrap().to_string())
        .collect();
    let (x, y) = thumb_center(2);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x, "y": y}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": "release"}));
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "switcher"}))["active"], false);
    assert_eq!(focused_title(&c), order[2]);
    key(&c, ALT, "release");
    assert_eq!(focused_title(&c), order[2], "Alt loslassen danach ändert nichts mehr");
}

/// Touchpad-Gesten (D-157): ab Werk aus; an wechseln drei Finger das Fenster und öffnen die
/// Übersicht, Zoomen und vier Finger bekommt die App.
#[test]
fn touchpad_gestures_are_opt_in() {
    let c = start_with_size("gesten", "1280x800");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Erstes", 0xFF00FF00);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Zweites", 0xFF0000FF);
    let (conn, mut q, mut st, _t3) = open_window(&c.runtime, &c.socket, "Drittes", 0xFFFF0000);
    let pointer = st.seat.as_ref().unwrap().get_pointer(&q.handle(), ());
    let gestures = st.gestures.clone().expect("zwp_pointer_gestures_v1");
    let _pinch = gestures.get_pinch_gesture(&pointer, &q.handle(), ());
    let _swipe = gestures.get_swipe_gesture(&pointer, &q.handle(), ());
    q.roundtrip(&mut st).unwrap();
    let w = window_by_title(&c, "Drittes");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": w["x"].as_i64().unwrap() + 100, "y": w["y"].as_i64().unwrap() + 100}));
    let _ = conn.flush();

    let gesture = |kind: &str, mut v: serde_json::Value| {
        v["cmd"] = "gesture".into();
        v["kind"] = kind.into();
        assert_eq!(ipc(&c, v)["ok"], true);
    };
    let swipe = |fingers: u32, dx: f64, dy: f64| gesture("swipe", serde_json::json!({"begin": fingers, "dx": dx, "dy": dy}));
    let lift = |cancelled: bool| gesture("swipe", serde_json::json!({"end": cancelled}));
    let zoom = || {
        gesture("pinch", serde_json::json!({"begin": 2, "scale": 1.5}));
        gesture("pinch", serde_json::json!({"end": false}));
    };
    let switcher = || ipc(&c, serde_json::json!({"cmd": "switcher"}));
    let open = || switcher()["active"] == true;

    // Ab Werk aus: nichts passiert, die App merkt nichts
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "touchpad"}))["gestures"], false);
    swipe(3, 200.0, 0.0);
    assert!(!open());
    lift(false);
    swipe(3, 0.0, -200.0);
    assert!(!open());
    lift(false);
    swipe(4, 200.0, 0.0);
    lift(false);
    zoom();
    q.roundtrip(&mut st).unwrap();
    assert_eq!(st.gesture_log, Vec::<String>::new());
    assert_eq!(focused_title(&c), "Drittes");

    let r = ipc(&c, serde_json::json!({"cmd": "touchpad", "gestures": true}));
    assert_eq!((r["ok"].as_bool(), r["gestures"].as_bool()), (Some(true), Some(true)), "{r}");
    assert!(std::fs::read_to_string(c.runtime.join("nocta/touchpad")).unwrap().contains("gestures=on"));

    // Zoomen und vier Finger bekommt die App unter dem Zeiger
    zoom();
    swipe(4, 200.0, 0.0);
    lift(false);
    q.roundtrip(&mut st).unwrap();
    assert_eq!(st.gesture_log, ["pinch 2", "scale 1.5", "end 0", "swipe 4"]);

    // Zur Seite: Auswahl läuft mit, Abheben übernimmt, Abbruch nicht
    swipe(3, 60.0, 0.0);
    assert_eq!(switcher()["selected"], 1);
    gesture("swipe", serde_json::json!({"dx": 120.0}));
    assert_eq!(switcher()["selected"], 2);
    lift(false);
    assert!(!open());
    assert_eq!(focused_title(&c), "Erstes");
    swipe(3, 60.0, 0.0);
    lift(true);
    assert!(!open());
    assert_eq!(focused_title(&c), "Erstes");

    // Hoch: Übersicht bleibt nach dem Abheben offen; runter, Escape und Weitertippen schließen
    let overview = || {
        swipe(3, 0.0, -100.0);
        lift(false);
        assert!(open());
    };
    overview();
    assert_eq!(switcher()["selected"], 0);
    swipe(3, 0.0, 100.0);
    lift(false);
    assert!(!open());
    for code in [1, 30] {
        overview();
        key(&c, code, "press");
        key(&c, code, "release");
        assert!(!open(), "Taste {code}");
        assert_eq!(focused_title(&c), "Erstes");
    }
    // Pfeil und Eingabe wählen
    overview();
    for code in [106, 28] {
        key(&c, code, "press");
        key(&c, code, "release");
    }
    assert!(!open());
    assert_eq!(focused_title(&c), "Drittes");
}

/// Drei nebeneinander eingerastete Fenster sind eine Gruppe (D-144): eine Kachel in Alt+Tab,
/// zusammen aufrufen und minimieren; mit Umschalt oder einzeln gewählt nur eines.
#[test]
fn snapped_windows_switch_and_minimize_as_a_group() {
    const ALT: u32 = 56;
    const TAB: u32 = 15;
    const SHIFT: u32 = 42;
    const SUPER: u32 = 125;
    let (left, right, m) = (105, 106, 50);
    let c = start_with_size("gruppe", "3440x1440");
    let combo = |hold: &[u32], k: u32| {
        hold.iter().for_each(|h| key(&c, *h, "press"));
        key(&c, k, "press");
        key(&c, k, "release");
        hold.iter().rev().for_each(|h| key(&c, *h, "release"));
    };
    let list = || -> Vec<(String, usize, bool)> {
        key(&c, ALT, "press");
        combo(&[], TAB);
        let sw = ipc(&c, serde_json::json!({"cmd": "switcher"}));
        key(&c, 1, "press");
        key(&c, 1, "release");
        key(&c, ALT, "release");
        let entry = |w: &serde_json::Value| {
            (w["title"].as_str().unwrap().to_string(), w["group"].as_array().map_or(1, |g| g.len()), w["minimized"] == true)
        };
        sw["windows"].as_array().unwrap().iter().map(entry).collect()
    };
    let minimized = || ["Links", "Mitte", "Rechts"].map(|t| window_by_title(&c, t)["minimized"] == true);
    let _other = open_window(&c.runtime, &c.socket, "Browser", 0xFFFFFFFF);
    let (lconn, mut lq, mut lst, _l) = open_window(&c.runtime, &c.socket, "Links", 0xFFFF0000);
    combo(&[SUPER], left);
    combo(&[SUPER], left);
    let _m = open_window(&c.runtime, &c.socket, "Mitte", 0xFF00FF00);
    combo(&[SUPER], left);
    combo(&[SUPER], left);
    combo(&[SUPER], right);
    let _r = open_window(&c.runtime, &c.socket, "Rechts", 0xFF0000FF);
    combo(&[SUPER], right);
    combo(&[SUPER], right);
    let at = ["Links", "Mitte", "Rechts"].map(|t| xy(&window_by_title(&c, t)));
    // Eine Kachel für alle drei, die Einzelnen am Ende
    let l = list();
    assert_eq!(l[0], ("Rechts".into(), 3, false), "{l:?}");
    assert_eq!(l[1], ("Browser".into(), 1, false));
    assert_eq!(l.len(), 5);
    // Alt+Tab springt zum Browser und zurück zur ganzen Gruppe
    combo(&[ALT], TAB);
    assert_eq!(focused_title(&c), "Browser");
    combo(&[ALT], TAB);
    assert_eq!(focused_title(&c), "Rechts");
    assert_eq!(list().iter().position(|e| e.0 == "Browser"), Some(1), "Browser liegt hinter allen dreien");
    // Super+M minimiert alle drei, Alt+Tab holt sie an dieselben Stellen zurück
    combo(&[SUPER], m);
    assert_eq!(minimized(), [true; 3]);
    assert_eq!(focused_title(&c), "Browser");
    assert_eq!(list()[1], ("Rechts".into(), 3, true));
    roundtrip_until(&lconn, &mut lq, &mut lst, |s| s.activations.last() == Some(&false));
    lst.activations.clear();
    combo(&[ALT], TAB);
    // Auch der Nachbar ohne Fokus erfährt, dass er wieder zu sehen ist (D-229)
    roundtrip_until(&lconn, &mut lq, &mut lst, |s| s.activations == [true, false]);
    assert_eq!(minimized(), [false; 3]);
    assert_eq!(["Links", "Mitte", "Rechts"].map(|t| xy(&window_by_title(&c, t))), at);
    assert_eq!(focused_title(&c), "Rechts");
    // Super+Umschalt+M holt ebenfalls alle zurück
    combo(&[SUPER], m);
    combo(&[SUPER, SHIFT], m);
    assert_eq!(minimized(), [false; 3]);
    // Maximieren und zurück: wieder an den Platz in der Gruppe
    let tb = nocta_design::tokens().window.titlebar_height as i64;
    // Über den Knopf statt per Doppelklick: Der hängt an der Uhr, und auf langsamen Rechnern dauert
    // ein Bild in 3440×1440 länger als die Doppelklickzeit
    let toggle_max = || {
        let (x, y) = button_pos(&window_by_title(&c, "Rechts"), 1);
        for button in ["press", "release"] {
            ipc(&c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": button}));
        }
        window_by_title(&c, "Rechts")["maximized"] == true
    };
    assert!(toggle_max());
    assert!(!toggle_max());
    assert_eq!(xy(&window_by_title(&c, "Rechts")), at[2]);
    assert_eq!(list()[0].1, 3);
    // Einzeln gewählt (letzter Eintrag ist das zuletzt benutzte) kommt nur dieses zurück
    combo(&[SUPER], m);
    combo(&[ALT, SHIFT], TAB);
    assert_eq!(minimized(), [true, true, false]);
    // Herausziehen löst es aus der Gruppe
    combo(&[ALT, SHIFT], TAB);
    let (x, y) = xy(&window_by_title(&c, "Rechts"));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 40, "y": y - tb / 2, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x - 200, "y": 500}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x - 200, "y": 500, "button": "release"}));
    assert!(list().iter().all(|e| e.1 < 3), "{:?}", list());
}

/// Durchblättern mit Alt+Tab ändert die Stapelreihenfolge nicht; nach dem Loslassen kommt nur das
/// gewählte Fenster nach vorn, und Verschieben danach lässt die übrigen, wo sie waren.
#[test]
fn alt_tab_keeps_stacking_order_of_skipped_windows() {
    const ALT: u32 = 56;
    const TAB: u32 = 15;
    let c = start_with_size("alttabstack", "1280x800");
    let _w: Vec<_> = ["A", "B", "C", "D"].iter().map(|t| open_window(&c.runtime, &c.socket, t, 0xFF336699)).collect();
    let stack = |c: &Compositor| -> Vec<String> {
        ipc(c, serde_json::json!({"cmd": "windows"}))["windows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w["minimized"] == false)
            .map(|w| w["title"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(stack(&c), ["A", "B", "C", "D"]);
    key(&c, ALT, "press");
    for _ in 0..3 {
        key(&c, TAB, "press");
        key(&c, TAB, "release");
        assert_eq!(stack(&c), ["A", "B", "C", "D"], "Durchblättern verschiebt nichts");
    }
    key(&c, ALT, "release");
    assert_eq!(focused_title(&c), "A");
    assert_eq!(stack(&c), ["B", "C", "D", "A"]);
    // Gewähltes Fenster an der Titelleiste verschieben
    let tb = nocta_design::tokens().window.titlebar_height as i64;
    let (x, y) = xy(&window_by_title(&c, "A"));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 60, "y": y - tb / 2, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 160, "y": y + 80 - tb / 2}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 260, "y": y + 120 - tb / 2}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 260, "y": y + 120 - tb / 2, "button": "release"}));
    assert_eq!(stack(&c), ["B", "C", "D", "A"], "Verschieben ändert die übrigen nicht");
    // Abbrechen mit Escape: alles bleibt
    key(&c, ALT, "press");
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    key(&c, TAB, "press");
    key(&c, TAB, "release");
    key(&c, 1, "press");
    key(&c, 1, "release");
    key(&c, ALT, "release");
    assert_eq!(stack(&c), ["B", "C", "D", "A"]);
    assert_eq!(focused_title(&c), "A");
}

/// Alt+Tab als Ganzes: Antippen, langes Blättern, minimierte und maximierte Fenster, ein Fenster
/// schließt sich während des Wechsels, zweiter Bildschirm, schnelles Tippen.
#[test]
fn alt_tab_full_sequence() {
    const ALT: u32 = 56;
    const TAB: u32 = 15;
    const SHIFT: u32 = 42;
    const SUPER: u32 = 125;
    let c = start_with_size("alttabfull", "1280x800");
    let tab = |c: &Compositor| {
        key(c, TAB, "press");
        key(c, TAB, "release");
    };
    let combo = |c: &Compositor, k: u32| {
        key(c, SUPER, "press");
        key(c, k, "press");
        key(c, k, "release");
        key(c, SUPER, "release");
    };
    let sw = |c: &Compositor| ipc(c, serde_json::json!({"cmd": "switcher"}));
    let mut wins: Vec<Option<_>> = ["A", "B", "C"].iter().map(|t| Some(open_window(&c.runtime, &c.socket, t, 0xFF224466))).collect();
    // C minimieren (Super+M), D öffnen und maximieren (Super+↑)
    combo(&c, 50);
    assert_eq!(window_by_title(&c, "C")["minimized"], true);
    wins.push(Some(open_window(&c.runtime, &c.socket, "D", 0xFF664422)));
    combo(&c, 103);
    assert_eq!(window_by_title(&c, "D")["maximized"], true);
    assert_eq!(focused_title(&c), "D");
    // Antippen: zum zuvor benutzten Fenster und zurück
    key(&c, ALT, "press");
    tab(&c);
    key(&c, ALT, "release");
    let prev = focused_title(&c);
    assert_ne!(prev, "D");
    key(&c, ALT, "press");
    tab(&c);
    key(&c, ALT, "release");
    assert_eq!(focused_title(&c), "D", "zweimal Antippen führt zurück");
    assert_eq!(window_by_title(&c, "D")["maximized"], true, "maximiert bleibt maximiert");
    // Langes Blättern vor und zurück, dann das minimierte (letzter Eintrag) per Umschalt+Tab
    key(&c, ALT, "press");
    for _ in 0..7 {
        tab(&c);
    }
    let list = sw(&c);
    let n = list["windows"].as_array().unwrap().len();
    assert_eq!(n, 4);
    assert_eq!(list["selected"], 7 % 4);
    let last = list["windows"][3].clone();
    assert_eq!((last["title"].as_str(), last["minimized"].as_bool()), (Some("C"), Some(true)));
    while sw(&c)["selected"] != 0 {
        tab(&c);
    }
    key(&c, SHIFT, "press");
    tab(&c);
    key(&c, SHIFT, "release");
    assert_eq!(sw(&c)["selected"], 3);
    key(&c, ALT, "release");
    assert_eq!(focused_title(&c), "C");
    assert_eq!(window_by_title(&c, "C")["minimized"], false);
    // Ein Fenster schließt sich, während es ausgewählt ist
    key(&c, ALT, "press");
    tab(&c);
    let gone = sw(&c)["windows"][1]["title"].as_str().unwrap().to_string();
    let i = ["A", "B", "C", "D"].iter().position(|t| *t == gone).unwrap();
    drop(wins[i].take());
    std::thread::sleep(std::time::Duration::from_millis(300));
    let shot = c.runtime.join("alttab-close.png");
    ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
    tab(&c);
    key(&c, ALT, "release");
    assert_eq!(sw(&c)["active"], false);
    let f = focused_title(&c);
    assert!(!f.is_empty() && f != gone, "Fokus auf einem lebenden Fenster: {f}");
    // Zweiter Bildschirm: Wechsel geht weiter
    ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "add", "name": "HEADLESS-2", "width": 1280, "height": 800}));
    let before = focused_title(&c);
    key(&c, ALT, "press");
    tab(&c);
    key(&c, ALT, "release");
    assert_ne!(focused_title(&c), before);
    // Schnelles Tippen: 10× Tab bei 3 Fenstern landet auf Eintrag 10 % 3
    key(&c, ALT, "press");
    tab(&c);
    let order: Vec<String> = sw(&c)["windows"].as_array().unwrap().iter().map(|w| w["title"].as_str().unwrap().to_string()).collect();
    for _ in 0..9 {
        tab(&c);
    }
    key(&c, ALT, "release");
    assert_eq!(focused_title(&c), order[10 % order.len()]);
}

/// Viele Fenster, Klick in die Alt+Tab-Ansicht mit getrenntem Drücken und Loslassen, Alt vor,
/// während oder nach dem Klick losgelassen: nichts minimiert, keine Taste bleibt hängen.
#[test]
fn alt_tab_click_with_many_windows() {
    const ALT: u32 = 56;
    const TAB: u32 = 15;
    let c = start_with_size("alttabmany", "1280x800");
    let _w: Vec<_> = (0..20).map(|i| open_window(&c.runtime, &c.socket, &format!("Fenster {i}"), 0xFF203040 + i)).collect();
    let usable = ipc(&c, serde_json::json!({"cmd": "outputs"}))["outputs"][0]["usable"].clone();
    let (ux, uy, uw, uh) = ["x", "y", "width", "height"].map(|k| usable[k].as_i64().unwrap()).into();
    let (cw, ch, gap, pad) = (252i64, 198i64, 8i64, 14i64);
    let fit = |avail: i64, cell: i64| ((avail - 2 * pad + gap) / (cell + gap)).max(1);
    let cols = fit(uw * 92 / 100, cw).min(6);
    let rows = (20 + cols - 1) / cols;
    let rows = rows.min(fit(uh * 85 / 100, ch));
    let (gw, gh) = (cols * cw + (cols - 1) * gap + 2 * pad, rows * ch + (rows - 1) * gap + 2 * pad);
    let (ox, oy) = (ux + (uw - gw) / 2, uy + (uh - gh) / 2);
    let cell = |i: i64| (ox + pad + (i % cols) * (cw + gap) + cw / 2, oy + pad + (i / cols) * (ch + gap) + ch / 2);
    let positions = |c: &Compositor| -> Vec<(i64, i64)> {
        ipc(c, serde_json::json!({"cmd": "windows"}))["windows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| (w["x"].as_i64().unwrap(), w["y"].as_i64().unwrap()))
            .collect()
    };
    for (round, alt_at) in ["vorher", "dazwischen", "danach"].iter().enumerate() {
        key(&c, ALT, "press");
        key(&c, TAB, "press");
        key(&c, TAB, "release");
        let order: Vec<String> = ipc(&c, serde_json::json!({"cmd": "switcher"}))["windows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["title"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(order.len(), 20);
        let target = 5 + round as i64;
        let (x, y) = cell(target);
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": x, "y": y}));
        if *alt_at == "vorher" {
            // Alt loslassen übernimmt die Tastatur-Auswahl; der Klick trifft danach normale Fenster
            key(&c, ALT, "release");
        }
        ipc(&c, serde_json::json!({"cmd": "pointer", "button": "press"}));
        if *alt_at == "dazwischen" {
            key(&c, ALT, "release");
        }
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 3, "y": y + 2}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "button": "release"}));
        if *alt_at == "danach" {
            key(&c, ALT, "release");
        }
        let w = ipc(&c, serde_json::json!({"cmd": "windows"}));
        let minimized: Vec<&str> =
            w["windows"].as_array().unwrap().iter().filter(|w| w["minimized"] == true).map(|w| w["title"].as_str().unwrap()).collect();
        assert!(minimized.is_empty(), "Alt {alt_at}: minimiert {minimized:?}");
        if *alt_at != "vorher" {
            assert_eq!(focused_title(&c), order[target as usize], "Alt {alt_at}");
        }
        // Keine hängende Taste: Zeiger bewegen verschiebt kein Fenster
        let before = positions(&c);
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 150, "y": y + 90}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": x + 200, "y": y + 120}));
        assert_eq!(positions(&c), before, "Alt {alt_at}: Fenster folgt der Maus ohne gedrückte Taste");
    }
}

/// Ein einfacher Klick auf die Titelleiste ändert nichts (auch nicht bei maximierten oder
/// eingerasteten Fenstern); Doppelklick maximiert und stellt wieder her.
#[test]
fn titlebar_click_keeps_window_double_click_maximizes() {
    let c = start("titleclick");
    let (_c, _q, _s, _t) = open_window(&c.runtime, &c.socket, "Kopf", 0xFF446688);
    let tb = nocta_design::tokens().window.titlebar_height as i64;
    let click = |c: &Compositor, x: i64, y: i64| {
        ipc(c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": "press"}));
        ipc(c, serde_json::json!({"cmd": "pointer", "x": x + 1, "y": y}));
        ipc(c, serde_json::json!({"cmd": "pointer", "x": x + 1, "y": y, "button": "release"}));
    };
    let w0 = window_by_title(&c, "Kopf");
    let (x, y) = xy(&w0);
    click(&c, x + 60, y - tb / 2);
    let w1 = window_by_title(&c, "Kopf");
    assert_eq!((xy(&w1), w1["minimized"].clone(), w1["maximized"].clone()), ((x, y), false.into(), false.into()));
    // Doppelklick maximiert
    std::thread::sleep(std::time::Duration::from_millis(nocta_design::tokens().motion.double_click as u64 + 100));
    click(&c, x + 60, y - tb / 2);
    click(&c, x + 60, y - tb / 2);
    assert_eq!(window_by_title(&c, "Kopf")["maximized"], true);
    // Einfacher Klick auf die Titelleiste des maximierten Fensters: bleibt maximiert
    std::thread::sleep(std::time::Duration::from_millis(nocta_design::tokens().motion.double_click as u64 + 100));
    let (mx, my) = xy(&window_by_title(&c, "Kopf"));
    click(&c, mx + 200, my - tb / 2);
    let w2 = window_by_title(&c, "Kopf");
    assert_eq!((w2["maximized"].clone(), w2["minimized"].clone()), (true.into(), false.into()));
    // Doppelklick stellt wieder her
    std::thread::sleep(std::time::Duration::from_millis(nocta_design::tokens().motion.double_click as u64 + 100));
    click(&c, mx + 200, my - tb / 2);
    click(&c, mx + 200, my - tb / 2);
    assert_eq!(window_by_title(&c, "Kopf")["maximized"], false);
}

// ---- Medientasten und Einblendung ------------------------------------------------------------

#[test]
fn media_keys_run_nocta_ctl_and_osd_shows_overdrive() {
    // Ersatz-nocta-ctl schreibt seine Argumente auf, damit nichts am echten Ton dreht
    let bin = std::env::temp_dir().join(format!("nocta-test-mediabin-{}", std::process::id()));
    std::fs::create_dir_all(&bin).unwrap();
    let log = bin.join("args");
    let script = bin.join("nocta-ctl");
    std::fs::write(&script, format!("#!/bin/sh\necho \"$@\" >> {}\n", log.display())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let c = start_backend_env("media", "headless", "1280x800", &[("PATH", &path)]);
    // Lauter (evdev 115), Stumm (113), Play/Pause (164). Jede Taste startet einen eigenen Prozess,
    // deren Reihenfolge untereinander ist offen: erst weiter, wenn der vorige geschrieben hat
    let mut got = String::new();
    for (i, code) in [115, 113, 164].into_iter().enumerate() {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": "press"}));
        ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": "release"}));
        for _ in 0..100 {
            got = std::fs::read_to_string(&log).unwrap_or_default();
            if got.lines().count() > i {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    assert_eq!(got.lines().collect::<Vec<_>>(), ["media volume-up", "media mute", "media play-pause"]);
    // Einblendung mit 130 %: Balken bis 100 % in Akzent, darüber Warnfarbe (Füllung mit Lichtkante
    // oben, daher nahe der Unterkante mit etwas Toleranz gemessen)
    let show = || ipc(&c, serde_json::json!({"cmd": "osd", "kind": "volume", "level": 1.3, "muted": false, "max": 1.5}));
    let usable = ipc(&c, serde_json::json!({"cmd": "outputs"}))["outputs"][0]["usable"].clone();
    let [ux, uy, uw, uh] = ["x", "y", "width", "height"].map(|k| usable[k].as_i64().unwrap());
    let (w, h) = (320i64, 76i64);
    let (x0, y0) = (ux + (uw - w) / 2, uy + uh - h - 32);
    let (bx, track) = (70, w - 92);
    let bar_y = (y0 + 44 + 6) as u32;
    let shot = c.runtime.join("osd.png");
    let p = |x: i64| pixel(shot.to_str().unwrap(), x as u32, bar_y)[..3].to_vec();
    let near = |a: Vec<u8>, b: Vec<u8>| a.iter().zip(&b).all(|(x, y)| (*x as i32 - *y as i32).abs() <= 24);
    // Auf langsamen Rechnern dauert ein Bildschirmfoto länger als die Haltezeit (1,2 s), die
    // Einblendung wäre dann schon weg: vor jedem Foto einblenden lassen und die Haltezeit erneuern
    for _ in 0..12 {
        show();
        std::thread::sleep(std::time::Duration::from_millis(300));
        show();
        ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
        let full = near(p(x0 + bx + track / 3), hex_rgb("accent").to_vec());
        if full && near(p(x0 + bx + track * 4 / 5), hex_rgb("warning").to_vec()) {
            break;
        }
    }
    assert!(near(p(x0 + bx + track / 3), hex_rgb("accent").to_vec()), "{:?}", p(x0 + bx + track / 3));
    assert!(near(p(x0 + bx + track * 4 / 5), hex_rgb("warning").to_vec()), "{:?}", p(x0 + bx + track * 4 / 5));
    // Nach Haltezeit und Ausblenden ist sie weg
    std::thread::sleep(std::time::Duration::from_millis(1800));
    ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
    assert!(!near(p(x0 + bx + track / 3), hex_rgb("accent").to_vec()));
    let _ = std::fs::remove_dir_all(&bin);
}

#[test]
fn widescreen_fullscreen_16_9_is_centered_with_black_bars() {
    // 21:9-Bildschirm (3440×1440), App bleibt im Vollbild bei 1920×1080 (wie ein 16:9-Video/Spiel)
    let c = start_with_size("ultrawide", "3440x1440");
    let outs = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    assert_eq!((outs["outputs"][0]["width"].as_i64(), outs["outputs"][0]["height"].as_i64()), (Some(3440), Some(1440)));
    let (conn, mut q, mut st, win) = open_resizable(&c.runtime, &c.socket, "Film", 0xFF2040C0);
    win.toplevel.set_fullscreen(None);
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == (3440, 1440));
    win.draw(&conn, &mut q, &mut st, 1920, 1080);
    let w = wait_windows(&c, |l| l.iter().any(|w| w["title"] == "Film" && w["width"] == 1920));
    let film = w.iter().find(|w| w["title"] == "Film").unwrap();
    assert_eq!(xy(film), ((3440 - 1920) / 2, (1440 - 1080) / 2), "mittig, nicht gestreckt");
    let shot = c.runtime.join("uw.png");
    ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
    let px = |x, y| pixel(shot.to_str().unwrap(), x, y);
    assert_eq!(px(100, 720)[..3], [0, 0, 0], "linker Rand schwarz");
    assert_eq!(px(3340, 720)[..3], [0, 0, 0], "rechter Rand schwarz");
    assert_eq!(px(1720, 100)[..3], [0, 0, 0], "oberer Rand schwarz");
    let mid = px(1720, 720);
    assert!(mid[2] > 180 && mid[0] < 50, "Inhalt in der Mitte: {mid:?}");
}

/// Vollbild (YouTube) auf dem kleineren zweiten Bildschirm: Wird es angeklickt, darf der erste
/// nicht schwarz werden. Vorher lagen die schwarzen Balken des Vollbilds auf jedem Bildschirm.
#[test]
fn fullscreen_on_second_output_leaves_first_visible() {
    let c = start_with_size("fs2", "1280x800,640x480");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1500, "y": 200}));
    let (conn, mut q, mut st, win) = open_resizable(&c.runtime, &c.socket, "Video", 0xFF2040C0);
    win.toplevel.set_fullscreen(None);
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == (640, 480));
    win.draw(&conn, &mut q, &mut st, 640, 480);
    wait_windows(&c, |l| l.iter().any(|w| w["title"] == "Video" && w["width"] == 640));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 400, "y": 400}));
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Arbeit", 0xFF00FF00);
    let work = window_by_title(&c, "Arbeit");
    let (x, y) = xy(&work);
    assert!(x < 1280, "Fenster auf dem ersten Bildschirm: {work}");
    // In das Vollbild klicken
    for state in ["press", "release"] {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1500, "y": 200, "button": state}));
    }
    assert_eq!(window_by_title(&c, "Video")["focused"], true);
    settled_frames(&c);
    let shot = c.runtime.join("fs2.png");
    let r = ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}));
    assert_eq!(r["width"], 1920, "Aufnahme zeigt beide Bildschirme nebeneinander");
    let p = pixel(shot.to_str().unwrap(), x as u32 + 40, y as u32 + 40);
    assert_eq!(p[..3], [0, 255, 0], "Fenster auf dem ersten Bildschirm bleibt sichtbar");
    assert_ne!(pixel(shot.to_str().unwrap(), 200, 700)[..3], [0, 0, 0], "Hintergrund bleibt sichtbar");
}

/// Zwei Bildschirme: Mausbewegung über freier Fläche darf kein Glas neu rechnen. Vorher teilten
/// sich beide einen Zwischenspeicher und verdrängten ihn gegenseitig, bei jedem Bild.
#[test]
fn second_output_keeps_window_glass_cached() {
    let c = start_with_size("glass2", "1280x800,640x480");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 20, "y": 700}));
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Links", 0x00000000);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1300, "y": 460}));
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Rechts", 0x00000000);
    settled_frames(&c);
    let (captures, frames) = (stat(&c, "glass_captures"), stat(&c, "frames"));
    assert!(captures > 0);
    for i in 0..10 {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": 20 + i * 5, "y": 780}));
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(stat(&c, "frames") > frames + 5, "Bewegung zeichnet Bilder");
    assert_eq!(stat(&c, "glass_captures"), captures, "Glas bleibt im Zwischenspeicher");
}

#[test]
fn super_d_shows_desktop_and_brings_windows_back_super_e_opens_files() {
    let bin = std::env::temp_dir().join(format!("nocta-test-filesbin-{}", std::process::id()));
    std::fs::create_dir_all(&bin).unwrap();
    let marker = bin.join("gestartet");
    let script = bin.join("nocta-files");
    std::fs::write(&script, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let c = start_backend_env("superd", "headless", "1024x768", &[("PATH", &path)]);
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Eins", 0xFF00FF00);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Zwei", 0xFF0000FF);
    let combo = |code: u32| {
        key(&c, 125, "press");
        key(&c, code, "press");
        key(&c, code, "release");
        key(&c, 125, "release");
    };
    combo(32); // D
    assert_eq!(window_by_title(&c, "Eins")["minimized"], true);
    assert_eq!(window_by_title(&c, "Zwei")["minimized"], true);
    combo(32);
    assert_eq!(window_by_title(&c, "Eins")["minimized"], false);
    assert_eq!(window_by_title(&c, "Zwei")["minimized"], false);
    assert_eq!(focused_title(&c), "Zwei", "oberstes Fenster wieder vorn");
    combo(18); // E
    for _ in 0..40 {
        if marker.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(marker.exists(), "Super+E startet nocta-files");
    let _ = std::fs::remove_dir_all(&bin);
}

// ---- Bild-in-Bild ----------------------------------------------------------------------------

/// Das Video-Fenster eines Browsers (D-155) öffnet unten rechts, bleibt oben und nimmt nie den Fokus
#[test]
fn browser_video_window_floats_on_top_without_focus() {
    let c = start("videowin");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Seite", 0xFF00FF00);
    let (_c2, _q2, _s2, _t2) = open_app_window(&c.runtime, &c.socket, "Bild im Bild", "", 0xFFFF0000);
    let v = window_by_title(&c, "Bild im Bild");
    assert_eq!((&v["pinned"], &v["focused"]), (&true.into(), &false.into()), "{v}");
    let area = ipc(&c, serde_json::json!({"cmd": "outputs"}))["outputs"][0]["usable"].clone();
    for (at, size) in [("x", "width"), ("y", "height")] {
        let n = |j: &serde_json::Value, k: &str| j[k].as_i64().unwrap();
        let gap = n(&area, at) + n(&area, size) - n(&v, at) - n(&v, size);
        assert!((0..24).contains(&gap), "unten rechts: {v} in {area}");
    }
    assert_eq!(window_by_title(&c, "Seite")["focused"], true);
    // Schließt ein anderes Fenster, geht der Fokus zurück an die Seite, nicht an das Video obenauf
    let third = open_window(&c.runtime, &c.socket, "Dritte", 0xFF0000FF);
    assert_eq!(window_by_title(&c, "Dritte")["focused"], true);
    drop(third);
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(window_by_title(&c, "Seite")["focused"], true);
}

/// Verlässt man Umbra, bekommt es die Tastenfolge für sein Video, beim Zurückkommen die andere (D-198). Das
/// Programm davor behält den Fokus und merkt nichts davon.
#[test]
fn umbra_learns_when_it_is_left_and_when_it_is_back() {
    const LEAVE: (u32, u32) = (9, 110);
    const RETURN: (u32, u32) = (9, 111);
    let c = start("verlassen");
    let (_c1, mut q1, mut umbra, _t1) = open_app_window(&c.runtime, &c.socket, "Seite", "umbra", 0xFF00FF00);
    let _k1 = umbra.seat.as_ref().unwrap().get_keyboard(&q1.handle(), ());
    let mut expect = |what: &str, keys: &[(u32, u32)]| {
        std::thread::sleep(Duration::from_millis(400));
        q1.roundtrip(&mut umbra).unwrap();
        assert_eq!(umbra.keys.iter().filter(|(_, k)| *k >= 110 && *k <= 111).copied().collect::<Vec<_>>(), keys, "{what}");
        umbra.keys.clear();
    };
    expect("sichtbar", &[]);
    key(&c, 125, "press");
    key(&c, 50, "press");
    key(&c, 50, "release");
    key(&c, 125, "release");
    assert_eq!(window_by_title(&c, "Seite")["minimized"], true);
    expect("minimiert", &[LEAVE]);
    ipc(&c, serde_json::json!({"cmd": "restore"}));
    expect("zurück", &[RETURN]);
    let (_c2, mut q2, mut other, _t2) = open_app_window(&c.runtime, &c.socket, "Davor", "nocta.test", 0xFF0000FF);
    let _k2 = other.seat.as_ref().unwrap().get_keyboard(&q2.handle(), ());
    expect("verdeckt", &[LEAVE]);
    q2.roundtrip(&mut other).unwrap();
    assert_eq!((focused_title(&c).as_str(), other.keys.iter().any(|(_, k)| *k == LEAVE.1)), ("Davor", false));
}

/// Meldet die Erweiterung Qualitätsstufen, liegt ein Zahnrad auf dem schwebenden Video; die Wahl geht zurück (D-198)
#[test]
fn quality_gear_on_floating_video_reports_the_choice() {
    let c = start("quali");
    let (_c1, _q1, _s1, _t1) = open_app_window(&c.runtime, &c.socket, "Bild im Bild", "", 0xFFFF0000);
    let v = window_by_title(&c, "Bild im Bild");
    let n = |k: &str| v[k].as_f64().unwrap();
    let gear = (n("x") + n("width") - 94.0, n("y") + n("height") - 19.0);
    let click = |(x, y): (f64, f64)| {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": x, "y": y}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "button": "press"}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "button": "release"}));
    };
    let reply = c.runtime.join("wahl.sock");
    let choices = std::os::unix::net::UnixDatagram::bind(&reply).unwrap();
    choices.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let levels = serde_json::json!([{"id": "hd1080", "label": "1080p"}, {"id": "large", "label": "480p"}, {"id": "auto", "label": ""}]);
    ipc(&c, serde_json::json!({"cmd": "video_quality", "levels": levels, "current": "hd1080", "reply": reply}));
    click(gear);
    // Drei Zeilen zu 28 stehen 8 über dem Zahnrad (Durchmesser 26), darunter 8 Rand: die mittlere
    click((gear.0, gear.1 - 13.0 - 8.0 - 8.0 - 42.0));
    let mut buf = [0; 32];
    let len = choices.recv(&mut buf).unwrap();
    assert_eq!(&buf[..len], b"large");
    // Ohne Stufen ist es weg, und der Klick geht an den Browser
    ipc(&c, serde_json::json!({"cmd": "video_quality", "levels": []}));
    choices.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    click(gear);
    click((gear.0, gear.1 - 71.0));
    assert!(choices.recv(&mut buf).is_err());
}

/// Zoomt eine App, stehen oben im Fenster Prozentzahl und „Zurücksetzen“; ein Klick darauf drückt Strg+0 (D-211)
#[test]
fn zoom_pill_resets_the_app_and_goes_away() {
    let c = start("zoompille");
    let (_c1, mut q, mut umbra, _t1) = open_app_window(&c.runtime, &c.socket, "Seite", "umbra", 0xFF00FF00);
    let _k = umbra.seat.as_ref().unwrap().get_keyboard(&q.handle(), ());
    q.roundtrip(&mut umbra).unwrap();
    let v = window_by_title(&c, "Seite");
    let n = |k: &str| v[k].as_f64().unwrap();
    // Unter den Leisten (120) mit 12 Abstand, 40 hoch; „Zurücksetzen“ steht rechts neben der Zahl (96 + 8 breit)
    let reset = (n("x") + n("width") / 2.0 + 52.0, n("y") + 120.0 + 12.0 + 20.0);
    let mut click = || {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": reset.0, "y": reset.1}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "button": "press"}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "button": "release"}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1.0, "y": 1.0}));
        q.roundtrip(&mut umbra).unwrap();
        std::mem::take(&mut umbra.keys).iter().any(|(_, k)| *k == 11)
    };
    assert!(!click(), "ohne Zoom ist nichts da");
    ipc(&c, serde_json::json!({"cmd": "zoom", "app": "andere", "percent": 125}));
    assert!(!click(), "eine andere App");
    ipc(&c, serde_json::json!({"cmd": "zoom", "app": "umbra", "percent": 125}));
    assert!(click(), "Strg+0 kommt an");
    std::thread::sleep(Duration::from_millis(3000));
    assert!(!click(), "nach einer Weile weg");
}

/// Eigene Tastenkürzel (D-085): lange Folge mit wiederholter Taste startet einen Befehl,
/// das umbelegte Terminal-Kürzel (Strg+Y) startet das Terminal, die abgeschaltete Vorgabe
/// (Super+Eingabe) nicht mehr.
#[test]
fn custom_shortcuts_sequences_and_rebound_builtins() {
    let mark = std::env::temp_dir().join(format!("nocta-kuerzel-{}", std::process::id()));
    std::fs::create_dir_all(&mark).unwrap();
    let term = format!("touch {}/terminal", mark.display());
    let c = start_backend_env("kuerzel", "headless", "800x600", &[("NOCTA_TERMINAL", &term)]);
    std::fs::create_dir_all(c.runtime.join("nocta")).unwrap();
    let cfg = serde_json::json!({
        "custom": [{"keys": ["ctrl+g", "ctrl+h", "ctrl+g", "ctrl+d"], "action": "command", "arg": format!("touch {}/folge", mark.display())}],
        "builtin": {"terminal": ["Strg+Y"]}
    });
    std::fs::write(c.runtime.join("nocta/shortcuts.json"), cfg.to_string()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(700));
    let tap = |code: u32| {
        key(&c, code, "press");
        key(&c, code, "release");
    };
    let wait = |f: &str| {
        (0..30).any(|_| {
            mark.join(f).exists() || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                false
            }
        })
    };
    // Super+Eingabe (Vorgabe) ist durch Strg+Y ersetzt: kein Terminal
    key(&c, 125, "press");
    tap(28);
    key(&c, 125, "release");
    assert!(!wait("terminal"), "Vorgabe Super+Eingabe hätte abgeschaltet sein müssen");
    // Strg halten, g h g d: Folge mit doppeltem g
    key(&c, 29, "press");
    for k in [34, 35, 34] {
        tap(k);
    }
    assert!(!mark.join("folge").exists(), "zu früh ausgelöst");
    tap(32);
    key(&c, 29, "release");
    assert!(wait("folge"), "Folge Strg+G H G D nicht erkannt");
    key(&c, 29, "press");
    tap(21);
    key(&c, 29, "release");
    assert!(wait("terminal"), "Strg+Y hat das Terminal nicht gestartet");
    let _ = std::fs::remove_dir_all(&mark);
}

fn stat(c: &Compositor, key: &str) -> u64 {
    ipc(c, serde_json::json!({"cmd": "stats"}))[key].as_u64().unwrap()
}

/// Bilder zählen, bis der Compositor zur Ruhe kommt (Öffnen-Animation, Klänge)
fn settled_frames(c: &Compositor) -> u64 {
    let mut last = stat(c, "frames");
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(200));
        let now = stat(c, "frames");
        if now == last {
            return now;
        }
        last = now;
    }
    panic!("Compositor zeichnet ohne Anlass weiter");
}

/// Der Zeiger gehört zum Bild: Bewegung über einem Fenster, das selbst nicht zeichnet, muss ein
/// neues Bild auslösen. Vorher blieb der Zeiger stehen, bis zufällig etwas anderes zeichnete.
#[test]
fn pointer_motion_alone_draws_new_frames() {
    let c = start("motion");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Still", 0xFF00FF00);
    let (x, y) = xy(&window_by_title(&c, "Still"));
    let at = |i: i64| serde_json::json!({"cmd": "pointer", "x": x + 100 + i, "y": y + 100});
    ipc(&c, at(0)); // Betreten des Fensters (Zeigerform) zählt nicht
    let before = settled_frames(&c);
    for i in 1..=5 {
        ipc(&c, at(i));
        std::thread::sleep(Duration::from_millis(60));
    }
    let drawn = stat(&c, "frames") - before;
    assert!(drawn >= 5, "5 Bewegungen, aber nur {drawn} neue Bilder");
    // Gleiche Stelle: nichts zu tun
    let before = settled_frames(&c);
    ipc(&c, at(5));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(stat(&c, "frames"), before);
}

/// Das vorgehaltene Bild fürs Selbst-Schließen bleibt auf der GPU. Vorher wurde je Fenster und
/// Sekunde der ganze Bildschirm zurückgelesen, solange sich etwas bewegte (Zeiger hakte).
#[test]
fn gles_moving_pointer_reads_nothing_back_until_window_closes() {
    let probe = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless-gles", "--socket", "nocta-gles-probe3", "-c", "true", "--exit-with-command"])
        .env("XDG_RUNTIME_DIR", std::env::temp_dir())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    if !probe.success() {
        eprintln!("ÜBERSPRUNGEN: headless-gles nicht verfügbar");
        return;
    }
    let c = start_backend("kept", "headless-gles", "800x600");
    {
        let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Weg", 0xFF00FF00);
        let start = Instant::now();
        let mut i = 0;
        while start.elapsed() < Duration::from_millis(2500) {
            i += 1;
            ipc(&c, serde_json::json!({"cmd": "pointer", "x": 300 + i % 100, "y": 300}));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(stat(&c, "snapshot_reads"), 0, "Bewegung darf nichts zurücklesen");
    } // App beendet sich selbst: jetzt genau einmal für die Schließen-Animation
    let deadline = Instant::now() + Duration::from_secs(5);
    while stat(&c, "snapshot_reads") == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(stat(&c, "snapshot_reads"), 1);
}

// ---- Stapelreihenfolge bei großem Fenster dahinter -------------------------------------------

/// Reihenfolge der Fenster von unten nach oben (nur Titel)
fn stack(c: &Compositor) -> Vec<String> {
    let l = ipc(c, serde_json::json!({"cmd": "windows"}));
    l["windows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["minimized"] != true)
        .map(|w| w["title"].as_str().unwrap_or("").to_string())
        .collect()
}

/// Großes (maximiertes) Fenster, zwei kleine davor: ein Klick holt nur das angeklickte nach vorn,
/// das andere bleibt vor dem großen. Früher schob jedes Neu-Setzen der Lage (`map_element`) das
/// große Fenster wieder nach oben (D-099).
#[test]
fn click_raises_only_clicked_window_over_maximized() {
    let c = start("stackmax");
    let (_c0, _q0, _s0, _t0) = open_window(&c.runtime, &c.socket, "Gross", 0xFF202020);
    key(&c, 125, "press");
    key(&c, 103, "press");
    key(&c, 103, "release");
    key(&c, 125, "release");
    assert_eq!(window_by_title(&c, "Gross")["maximized"], true);
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Eins", 0xFF884422);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Zwei", 0xFF228844);
    assert_eq!(stack(&c), ["Gross", "Eins", "Zwei"]);
    // Eins oben links anklicken, Zwei unten rechts: dort liegt jeweils kein anderes Fenster
    let click = |c: &Compositor, title: &str| {
        let w = window_by_title(c, title);
        let (x, y) = xy(&w);
        let (x, y) =
            if title == "Eins" { (x + 5, y + 5) } else { (x + w["width"].as_i64().unwrap() - 5, y + w["height"].as_i64().unwrap() - 5) };
        ipc(c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": "press"}));
        ipc(c, serde_json::json!({"cmd": "pointer", "x": x, "y": y, "button": "release"}));
    };
    let (e, z) = (xy(&window_by_title(&c, "Eins")), xy(&window_by_title(&c, "Zwei")));
    assert_ne!(e, z, "Fenster liegen versetzt");
    click(&c, "Eins");
    assert_eq!(stack(&c), ["Gross", "Zwei", "Eins"]);
    click(&c, "Zwei");
    assert_eq!(stack(&c), ["Gross", "Eins", "Zwei"]);
}

/// Dasselbe mit einem X11-Fenster dahinter (Claude, Electron): meldet es eine neue Größe oder Lage,
/// darf es nicht über die anderen springen.
#[test]
fn x11_reconfigure_keeps_stacking_order() {
    let have =
        |p: &str| std::process::Command::new("sh").args(["-c", &format!("command -v {p}")]).output().is_ok_and(|o| o.status.success());
    if std::env::var_os("CI").is_none() && !["Xwayland", "xterm", "xdotool"].iter().all(|p| have(p)) {
        eprintln!("übersprungen: Xwayland, xterm oder xdotool fehlt");
        return;
    }
    let c = start_backend_env("x11stack", "headless", "1280x800", &[("NOCTA_XWAYLAND", "1")]);
    let mut xdisplay = None;
    for _ in 0..100 {
        let v = ipc(&c, serde_json::json!({"cmd": "version"}));
        if v["xwm"] == true {
            xdisplay = v["xdisplay"].as_u64();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let display = format!(":{}", xdisplay.expect("Xwayland startet"));
    let run = |prog: &str, args: &[&str]| {
        Command::new(prog)
            .args(args)
            .env("DISPLAY", &display)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{prog} fehlt: {e}"))
    };
    let _term = Kill(run("xterm", &["-T", "x11-gross", "-geometry", "120x40", "-e", "sleep 60"]));
    wait_windows(&c, |l| l.iter().any(|w| w["title"] == "x11-gross" && w["focused"] == true));
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Eins", 0xFF884422);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Zwei", 0xFF228844);
    assert_eq!(stack(&c), ["x11-gross", "Eins", "Zwei"]);
    let out = run("xdotool", &["search", "--name", "x11-gross"]).wait_with_output().unwrap();
    let id = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or_default().to_string();
    run("xdotool", &["windowsize", &id, "700", "500"]).wait().unwrap();
    run("xdotool", &["windowmove", &id, "40", "80"]).wait().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(stack(&c), ["x11-gross", "Eins", "Zwei"], "X11-Fenster bleibt hinten");
}

/// Ein Klick auf eine Stelle, an der hinter dem vorderen Fenster die Titelleiste eines anderen
/// liegt, trifft nur das vordere: das hintere kommt nicht nach vorn, wird nicht gezogen und sein
/// Knopf leuchtet nicht auf (D-099).
#[test]
fn click_never_hits_covered_titlebar() {
    let c = start("covered");
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Hinten", 0xFF884422);
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Vorne", 0xFF228844);
    let tb = nocta_design::tokens().window.titlebar_height as i64;
    let (hx, hy) = xy(&window_by_title(&c, "Hinten"));
    // Vorne mit Super+Ziehen so legen, dass sein Inhalt die Titelleiste von Hinten verdeckt
    let (vx, vy) = xy(&window_by_title(&c, "Vorne"));
    let (gx, gy) = (vx + 40, vy + 40);
    key(&c, 125, "press");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx, "y": gy, "button": "press"}));
    for i in 1..=10 {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx + (hx - vx) * i / 10, "y": gy + (hy - tb * 2 - vy) * i / 10}));
    }
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": gx + hx - vx, "y": gy + hy - tb * 2 - vy, "button": "release"}));
    key(&c, 125, "release");
    let (vx, vy) = xy(&window_by_title(&c, "Vorne"));
    assert!(vy < hy - tb && vx <= hx + 60, "Vorne verdeckt die Titelleiste von Hinten: {vx},{vy} / {hx},{hy}");
    assert_eq!(stack(&c), ["Hinten", "Vorne"]);
    // Auf die verdeckte Titelleiste klicken, gedrückt halten, loslassen
    let (px, py) = (hx + 60, hy - tb / 2);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": px, "y": py, "button": "press"}));
    assert_eq!(stack(&c), ["Hinten", "Vorne"], "beim Drücken bleibt Vorne vorn");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": px + 30, "y": py + 20}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": px + 30, "y": py + 20, "button": "release"}));
    assert_eq!(stack(&c), ["Hinten", "Vorne"]);
    assert_eq!(xy(&window_by_title(&c, "Hinten")), (hx, hy), "Hinten wurde nicht gezogen");
    assert_eq!(focused_title(&c), "Vorne");
    // Und die freie Titelleiste von Hinten (rechts neben Vorne) holt es nach vorn
    let w = window_by_title(&c, "Hinten");
    let right = hx + w["width"].as_i64().unwrap() - 150;
    let vw = window_by_title(&c, "Vorne");
    if right > vx + vw["width"].as_i64().unwrap() {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": right, "y": py, "button": "press"}));
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": right, "y": py, "button": "release"}));
        assert_eq!(stack(&c), ["Vorne", "Hinten"]);
    }
}

// ---- Bildschirme umschalten (Super+P, D-112) --------------------------------------------------

const KEY_SUPER: u32 = 125;
const KEY_P: u32 = 25;

fn tap(c: &Compositor, code: u32) {
    key(c, code, "press");
    key(c, code, "release");
}

fn projection(c: &Compositor) -> serde_json::Value {
    ipc(c, serde_json::json!({"cmd": "projection"}))
}

fn project(c: &Compositor, mode: &str) -> serde_json::Value {
    ipc(c, serde_json::json!({"cmd": "projection", "mode": mode}))
}

/// Eingeschaltete Bildschirme als (Name, x)
fn screens(c: &Compositor) -> Vec<(String, i64)> {
    let r = ipc(c, serde_json::json!({"cmd": "outputs"}));
    let mut v: Vec<_> =
        r["outputs"].as_array().unwrap().iter().map(|o| (o["name"].as_str().unwrap().to_string(), o["x"].as_i64().unwrap())).collect();
    v.sort();
    v
}

fn wait_mode(c: &Compositor, mode: &str) {
    let end = Instant::now() + Duration::from_secs(8);
    while projection(c)["mode"] != mode {
        assert!(Instant::now() < end, "erwartet {mode}: {}", projection(c));
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn super_p_cycles_while_held_and_release_applies() {
    let c = start_with_size("proj-keys", "800x600,640x480");
    let extended = screens(&c);
    // Einmal drücken und loslassen: Karte bleibt offen, nichts ändert sich
    key(&c, KEY_SUPER, "press");
    tap(&c, KEY_P);
    key(&c, KEY_SUPER, "release");
    let p = projection(&c);
    assert_eq!((p["mode"].as_str(), p["picker"].as_str()), (Some("extend"), Some("extend")), "{p}");
    // Esc schließt ohne Wirkung
    tap(&c, 1);
    assert!(projection(&c)["picker"].is_null());
    // Halten und dreimal P: extend → external → internal, Loslassen übernimmt
    key(&c, KEY_SUPER, "press");
    tap(&c, KEY_P);
    tap(&c, KEY_P);
    tap(&c, KEY_P);
    assert_eq!(projection(&c)["picker"], "internal");
    key(&c, KEY_SUPER, "release");
    let p = projection(&c);
    assert_eq!((p["mode"].as_str(), p["picker"].is_null()), (Some("internal"), true), "{p}");
    assert_eq!(screens(&c), [("HEADLESS-1".to_string(), 0)]);
    // Karte offen, Pfeil nach rechts, Eingabe: duplizieren
    key(&c, KEY_SUPER, "press");
    tap(&c, KEY_P);
    key(&c, KEY_SUPER, "release");
    tap(&c, 106);
    tap(&c, 28);
    let p = projection(&c);
    assert_eq!((p["mode"].as_str(), p["mirrors"].as_i64()), (Some("mirror"), Some(1)), "{p}");
    // Klick auf „Erweitern“ (drittes Feld), alte Anordnung ist wieder da
    key(&c, KEY_SUPER, "press");
    tap(&c, KEY_P);
    key(&c, KEY_SUPER, "release");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 400 + 86, "y": 300, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "button": "release"}));
    assert_eq!(projection(&c)["mode"], "extend");
    assert_eq!(screens(&c), extended);
}

#[test]
fn super_p_can_be_rebound() {
    let c = start_with_size("proj-bind", "800x600,640x480");
    std::fs::create_dir_all(c.runtime.join("nocta")).unwrap();
    std::fs::write(c.runtime.join("nocta/shortcuts.json"), r#"{"builtin":{"project":["ctrl+f8"]}}"#).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    key(&c, KEY_SUPER, "press");
    tap(&c, KEY_P);
    key(&c, KEY_SUPER, "release");
    assert!(projection(&c)["picker"].is_null(), "Vorgabe hätte abgeschaltet sein müssen");
    key(&c, 29, "press");
    tap(&c, 66);
    key(&c, 29, "release");
    assert_eq!(projection(&c)["picker"], "extend");
}

#[test]
fn mirror_shows_the_same_picture_letterboxed() {
    let c = start_with_size("proj-mirror", "800x600,800x400");
    let (_c, _q, _s, _t) = open_window(&c.runtime, &c.socket, "Spiegel", 0xFFFF0000);
    let (x, y) = xy(&window_by_title(&c, "Spiegel"));
    assert_eq!(project(&c, "mirror")["mirrors"], 1);
    let shot = c.runtime.join("mirror.png");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
    let px = |x: i64, y: i64| {
        let p = pixel(shot.to_str().unwrap(), x as u32, y as u32);
        (p[0], p[1], p[2])
    };
    let (wx, wy) = (x + W as i64 / 2, y + H as i64 / 2);
    assert_eq!(px(wx, wy), (255, 0, 0));
    // 800×600 in 800×400: Faktor 2/3, 533 px breit, 133 px Rand links
    assert_eq!(px(800 + 133 + wx * 2 / 3, wy * 2 / 3), (255, 0, 0), "Fenster auch auf dem zweiten Bildschirm");
    assert_eq!(px(800 + 60, 200), (0, 0, 0), "Rand schwarz");
    // Für Apps und den Zeiger gibt es nur einen Bildschirm
    assert_eq!(screens(&c).len(), 1);
}

#[test]
fn external_only_moves_windows_over_and_back() {
    let c = start_with_size("proj-ext", "800x600,1024x768");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 300.0, "y": 300.0}));
    let (_c1, _q1, _s1, _t1) = open_window(&c.runtime, &c.socket, "Links", 0xFF00FF00);
    let before = xy(&window_by_title(&c, "Links"));
    assert_eq!(project(&c, "external")["mode"], "external");
    assert_eq!(screens(&c), [("HEADLESS-2".to_string(), 0)], "verbleibender Bildschirm beginnt bei 0");
    let (x, _) = xy(&window_by_title(&c, "Links"));
    assert!((0..1024).contains(&x));
    // Unbekannter Bildschirm: Nachfrage, Eingabe bestätigt und wird gemerkt
    assert_eq!(projection(&c)["asking"], true);
    tap(&c, 28);
    assert_eq!(projection(&c)["asking"], false);
    let saved = std::fs::read_to_string(c.runtime.join("nocta/display")).unwrap();
    assert!(saved.contains("projection-seen HEADLESS-2") && !saved.contains("projection external"), "{saved}");
    // Ein Fenster, das erst jetzt aufgeht, gehört dem zweiten Bildschirm und wandert mit ihm
    let (_c2, _q2, _s2, _t2) = open_window(&c.runtime, &c.socket, "Rechts", 0xFF0000FF);
    let (rx, ry) = xy(&window_by_title(&c, "Rechts"));
    // Zurück: Anordnung und Fensterplatz wie vorher
    assert_eq!(project(&c, "extend")["mode"], "extend");
    assert_eq!(screens(&c), [("HEADLESS-1".to_string(), 0), ("HEADLESS-2".to_string(), 800)]);
    assert_eq!(xy(&window_by_title(&c, "Links")), before);
    assert_eq!(xy(&window_by_title(&c, "Rechts")), (rx + 800, ry));
    // Beim zweiten Mal keine Nachfrage mehr
    assert_eq!(project(&c, "external")["asking"], false);
}

/// Meldung vom Laptop: „das funktioniert nicht“ zur Nachfrage „Siehst du dieses Bild?“
#[test]
fn a_click_anywhere_keeps_the_picture_and_a_screenshot_stops_the_countdown() {
    let c = start_backend_env("proj-ask", "headless", "800x600,1024x768", &[("NOCTA_OUTPUT_TRIAL_SECS", "2")]);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 300.0, "y": 300.0}));
    assert_eq!(project(&c, "external")["asking"], true);
    // Der Zeiger ist mit auf den zweiten Bildschirm gezogen
    let r = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    assert_eq!(r["outputs"][0]["pointer"], true, "{r}");
    // Während eines Bildschirmfotos läuft die Zeit nicht ab
    let mut owner = Command::new("sleep").arg("20").spawn().unwrap();
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "freeze", "area": true, "pid": owner.id()}))["ok"], true);
    std::thread::sleep(Duration::from_millis(3000));
    assert_eq!(projection(&c)["asking"], true, "Bildschirmfoto hält die Zeit an: {}", projection(&c));
    ipc(&c, serde_json::json!({"cmd": "unfreeze"}));
    owner.kill().unwrap();
    owner.wait().unwrap();
    // Klick neben die Karte
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 60.0, "y": 700.0, "button": "press"}));
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 60.0, "y": 700.0, "button": "release"}));
    assert_eq!(projection(&c)["asking"], false);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(projection(&c)["mode"], "external", "nach der Antwort bleibt es dabei");
}

/// Abgeschaltete Monitore melden sich oft kurz ab und wieder an. Das darf nichts zurückdrehen.
#[test]
fn a_sleeping_main_screen_that_reconnects_stays_off() {
    let c = start_with_size("proj-hpd", "800x600,1024x768");
    project(&c, "external");
    tap(&c, 28);
    for action in ["remove", "add"] {
        let r = ipc(&c, serde_json::json!({"cmd": "hotplug", "action": action, "name": "HEADLESS-1", "width": 800, "height": 600}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!((projection(&c)["mode"].as_str(), screens(&c)), (Some("external"), vec![("HEADLESS-2".to_string(), 0)]));
    }
    assert_eq!(project(&c, "extend")["mode"], "extend");
    assert_eq!(screens(&c), [("HEADLESS-1".to_string(), 0), ("HEADLESS-2".to_string(), 800)]);
}

/// Qt 6.4 stürzt ab, wenn zu einem zurückgezogenen wl_output noch etwas ankommt oder wenn er
/// verschwindet, bevor seine Werte da waren. Beides passierte beim Umschalten.
#[test]
fn switching_screens_never_talks_about_removed_outputs() {
    let c = start_with_size("proj-late", "800x600,1024x768");
    let (_c1, mut q, mut st, _t1) = open_window(&c.runtime, &c.socket, "App", 0xFF00FF00);
    for mode in ["mirror", "extend", "external", "internal", "external", "mirror", "extend"] {
        assert_eq!(project(&c, mode)["mode"], mode);
        // Zweimal: erst binden, dann die Werte des neuen Ausgangs lesen
        q.roundtrip(&mut st).unwrap();
        q.roundtrip(&mut st).unwrap();
    }
    std::thread::sleep(Duration::from_millis(1300));
    q.roundtrip(&mut st).unwrap();
    q.roundtrip(&mut st).unwrap();
    assert_eq!(st.too_late, Vec::<String>::new());
    assert_eq!(st.outputs.len(), 2, "alte Ausgänge sind zurückgezogen");
}

#[test]
fn dark_or_unanswered_second_screen_switches_back() {
    let c = start_backend_env("proj-dark", "headless", "800x600", &[("NOCTA_OUTPUT_TRIAL_SECS", "2")]);
    assert_eq!(project(&c, "external")["ok"], false, "ohne zweiten Bildschirm geht nichts");
    // Ein Bildschirm, der nie ein Bild zeigt
    ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "add", "name": "TOT", "width": 640, "height": 480, "dead": true}));
    assert_eq!(project(&c, "external")["mode"], "external");
    tap(&c, 28); // selbst eine blinde Bestätigung hält den schwarzen Bildschirm nicht fest
    wait_mode(&c, "extend");
    assert!(projection(&c)["notice"].as_str().unwrap().contains("kein Bild"));
    ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "remove", "name": "TOT"}));
    // Bild kommt an, aber niemand antwortet
    ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "add", "name": "TV", "width": 640, "height": 480}));
    project(&c, "external");
    wait_mode(&c, "extend");
    assert!(projection(&c)["notice"].as_str().unwrap().contains("geantwortet"));
}

#[test]
fn unplugging_never_leaves_everything_dark() {
    let c = start_with_size("proj-unplug", "800x600,640x480");
    let hotplug = |action: &str, name: &str| {
        let r = ipc(&c, serde_json::json!({"cmd": "hotplug", "action": action, "name": name, "width": 640, "height": 480}));
        assert_eq!(r["ok"], true, "{r}");
    };
    // Einziger eingeschalteter Bildschirm wird abgezogen: Hauptbildschirm geht an
    project(&c, "external");
    hotplug("remove", "HEADLESS-2");
    assert_eq!(screens(&c), [("HEADLESS-1".to_string(), 0)]);
    // Wieder da: „nur zweiter“ kommt nicht von selbst zurück
    hotplug("add", "HEADLESS-2");
    assert_eq!((projection(&c)["mode"].as_str(), screens(&c).len()), (Some("extend"), 2));
    // Dupliziert, Hauptbildschirm abgezogen: der andere wird ein eigener Bildschirm
    project(&c, "mirror");
    hotplug("remove", "HEADLESS-1");
    let p = projection(&c);
    assert_eq!((p["mirrors"].as_i64(), screens(&c).len()), (Some(0), 1), "{p}");
    // Kommt er zurück, wird wieder dupliziert; ein fremder dazu schaltet auf erweitern
    hotplug("add", "HEADLESS-1");
    assert_eq!((projection(&c)["mode"].as_str(), screens(&c)), (Some("mirror"), vec![("HEADLESS-1".to_string(), 0)]));
    hotplug("add", "NEU");
    assert_eq!((projection(&c)["mode"].as_str(), screens(&c).len()), (Some("extend"), 3));
}

#[test]
fn projection_survives_a_restart_without_breaking_the_layout() {
    let c = start_with_size("proj-save", "800x600,640x480");
    project(&c, "internal");
    // Speichern der Bildschirm-Einstellungen im Einzelbetrieb behält die Lage des anderen
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "confirm_outputs"}))["ok"], true);
    let saved = std::fs::read_to_string(c.runtime.join("nocta/display")).unwrap();
    assert!(saved.contains("projection internal main=HEADLESS-1 known=HEADLESS-1,HEADLESS-2"), "{saved}");
    assert!(saved.contains("output HEADLESS-2 mode=640x480@60000 pos=800,0"), "{saved}");
    let conf = c.runtime.join("conf");
    std::fs::create_dir_all(conf.join("nocta")).unwrap();
    std::fs::copy(c.runtime.join("nocta/display"), conf.join("nocta/display")).unwrap();
    let d = start_backend_env("proj-load", "headless", "800x600,640x480", &[("XDG_CONFIG_HOME", conf.to_str().unwrap())]);
    assert_eq!((projection(&d)["mode"].as_str(), screens(&d).len()), (Some("internal"), 1));
    project(&d, "extend");
    assert_eq!(screens(&d), [("HEADLESS-1".to_string(), 0), ("HEADLESS-2".to_string(), 800)]);
}

// ---- Laptopdeckel (lid.rs, D-159) ----

fn lid(c: &Compositor, closed: bool) -> serde_json::Value {
    ipc(c, serde_json::json!({"cmd": "lid", "closed": closed}))
}

fn screen_is_off(c: &Compositor) -> bool {
    ipc(c, serde_json::json!({"cmd": "idle"}))["screen_is_off"] == true
}

#[test]
fn closing_the_lid_turns_the_screen_off_until_it_opens() {
    let c = start_backend_env("lid-one", "headless", "800x600", &[("NOCTA_HEADLESS_NAMES", "eDP-1")]);
    assert!(!screen_is_off(&c));
    assert_eq!(lid(&c, true)["dark"], true);
    assert!(screen_is_off(&c));
    // Maus und Touchpad unter dem Deckel wecken nichts auf
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 50.0, "y": 60.0}));
    assert!(screen_is_off(&c), "Maus schaltet bei geschlossenem Deckel ein");
    assert_eq!(lid(&c, false)["dark"], false);
    assert!(!screen_is_off(&c), "nach dem Aufklappen dunkel");
    // Hängt der Schalter, holt eine Taste das Bild zurück
    lid(&c, true);
    tap(&c, KEY_P);
    assert!(!screen_is_off(&c), "Taste schaltet nicht ein");
    // Berührung: nur umgeklappt holt sie das Bild zurück, sonst ist es der Deckel selbst
    let touch = |action: &str| ipc(&c, serde_json::json!({"cmd": "touch", "action": action, "x": 50.0, "y": 60.0}));
    lid(&c, true);
    touch("down");
    touch("up");
    assert!(screen_is_off(&c), "Berührung schaltet bei geschlossenem Deckel ein");
    ipc(&c, serde_json::json!({"cmd": "tablet", "folded": true}));
    assert!(screen_is_off(&c), "hängender Tablet-Schalter hält den Bildschirm an");
    touch("down");
    touch("up");
    assert!(!screen_is_off(&c), "Tablet bleibt dunkel");
}

fn wait_screen(c: &Compositor, off: bool, what: &str) {
    let end = Instant::now() + Duration::from_secs(6);
    while screen_is_off(c) != off {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Zu, ein Stück auf, wieder zu: Meldungen gehen verloren oder stimmen nicht, ACPI entscheidet (D-185)
#[test]
fn the_real_lid_state_wins_over_lost_and_wrong_reports() {
    let file = std::env::temp_dir().join(format!("nocta-lid-{}", std::process::id()));
    let acpi = |s: &str| std::fs::write(&file, format!("state:      {s}\n")).unwrap();
    acpi("open");
    let envs = [("NOCTA_HEADLESS_NAMES", "eDP-1"), ("NOCTA_LID_STATE", file.to_str().unwrap())];
    let c = start_backend_env("lid-acpi", "headless", "800x600", &envs);
    // Schnell zu, auf, zu mit allen Meldungen
    for s in [true, false, true] {
        acpi(if s { "closed" } else { "open" });
        lid(&c, s);
        assert_eq!(screen_is_off(&c), s);
    }
    // Falsches „auf“ (libinput nach einem Tastendruck) und eine einzelne gedrückte Taste
    lid(&c, false);
    tap(&c, KEY_P);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(screen_is_off(&c), "falsche Meldung schaltet ein");
    // Meldung „auf“ verloren, danach Meldung „zu“ verloren
    acpi("open");
    wait_screen(&c, false, "bleibt nach dem Aufklappen dunkel");
    acpi("closed");
    wait_screen(&c, true, "bleibt nach dem Zuklappen an");
    // Hängt auch der Sensor, holen drei Tasten das Bild zurück, und es bleibt da
    for _ in 0..3 {
        tap(&c, KEY_P);
    }
    assert!(!screen_is_off(&c));
    std::thread::sleep(Duration::from_millis(1800));
    assert!(!screen_is_off(&c), "ACPI schaltet gegen den Nutzer wieder aus");
    let _ = std::fs::remove_file(&file);
}

/// Nachgestelltes System für die Bereitschaft (D-235): Akku, Netzteil und die Programme, die Nocta fragt
struct FakeLaptop {
    dir: std::path::PathBuf,
    envs: Vec<(&'static str, String)>,
}

impl FakeLaptop {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nocta-laptop-{name}-{}", std::process::id()));
        let l = FakeLaptop {
            envs: vec![
                ("PATH", format!("{}:{}", dir.join("bin").display(), std::env::var("PATH").unwrap())),
                ("NOCTA_POWER_SUPPLY", dir.join("power").display().to_string()),
                ("NOCTA_LID_STATE", dir.join("lid").display().to_string()),
                ("NOCTA_LID_AWAKE_SECS", "1".into()),
                ("NOCTA_HEADLESS_NAMES", "eDP-1".into()),
            ],
            dir,
        };
        l.put("power/BAT1/type", "Battery");
        l.put("power/ACAD/type", "Mains");
        l.put("power/ACAD/online", "0");
        l.put("lid", "state: open");
        l.logind("suspend", "");
        l.sound("idle");
        l.script("systemctl", &format!("echo \"$@\" >> {}", l.dir.join("log").display()));
        l
    }
    fn put(&self, f: &str, text: &str) {
        let p = self.dir.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, format!("{text}\n")).unwrap();
    }
    fn script(&self, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        self.put(&format!("bin/{name}"), &format!("#!/bin/sh\n{body}"));
        std::fs::set_permissions(self.dir.join("bin").join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn logind(&self, lid: &str, blocked: &str) {
        self.script("busctl", &format!("printf 's \"{lid}\"\\ns \"\"\\ns \"{blocked}\"\\n'"));
    }
    fn sound(&self, state: &str) {
        let node = format!(r#"[{{"info":{{"state":"{state}","props":{{"node.name":"spotify","media.class":"Stream/Output/Audio"}}}}}}]"#);
        self.script("pw-dump", &format!("echo '{node}'"));
    }
    fn start(&self, name: &str) -> Compositor {
        let envs: Vec<_> = self.envs.iter().map(|(k, v)| (*k, v.as_str())).collect();
        start_backend_env(name, "headless", "800x600", &envs)
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }
    /// Bis zu 8 s warten, bis sich der Rechner schlafen legen will
    fn suspends(&self) -> bool {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end && self.log().is_empty() {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.log().starts_with("suspend --check-inhibitors=yes")
    }
}

impl Drop for FakeLaptop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn an_unused_laptop_goes_to_sleep_on_battery() {
    let l = FakeLaptop::new("idle");
    let c = l.start("sleep-idle");
    let r = ipc(&c, serde_json::json!({"cmd": "idle", "suspend": 0, "battery_screen_off": 1, "battery_suspend": 2, "save": false}));
    assert_eq!(r["on_battery"], true, "{r}");
    wait_screen(&c, true, "im Akkubetrieb gilt die eigene Zeit");
    assert!(l.suspends(), "{}", l.log());
}

#[test]
fn an_unused_laptop_stays_awake_with_charger_or_sound() {
    for (name, online, sound, blocked) in [("mains", "1", "idle", ""), ("sound", "0", "running", ""), ("block", "0", "idle", "sleep")] {
        let l = FakeLaptop::new(name);
        l.put("power/ACAD/online", online);
        l.sound(sound);
        l.logind("suspend", blocked);
        let c = l.start(&format!("sleep-{name}"));
        ipc(&c, serde_json::json!({"cmd": "idle", "battery_suspend": 1, "save": false}));
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!(l.log(), "", "{name}");
    }
}

/// logind hat das Zuklappen verpasst: Nocta holt die Bereitschaft nach, wenn sie eingestellt ist (KI-POWER-001)
#[test]
fn a_closed_laptop_goes_to_sleep_even_if_logind_missed_it() {
    let l = FakeLaptop::new("lid");
    let c = l.start("sleep-lid");
    l.put("lid", "state: closed");
    wait_screen(&c, true, "Deckel zu");
    assert!(l.suspends(), "{}", l.log());

    let l = FakeLaptop::new("lid-ignore");
    l.logind("ignore", "");
    let c = l.start("sleep-lid-ignore");
    l.put("lid", "state: closed");
    wait_screen(&c, true, "Deckel zu");
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(l.log(), "", "„Nichts tun“ bleibt");
}

#[test]
fn closing_the_lid_moves_everything_to_the_external_screen() {
    let c = start_backend_env("lid-two", "headless", "800x600,640x480", &[("NOCTA_HEADLESS_NAMES", "eDP-1,HDMI-A-1")]);
    let before = screens(&c);
    assert_eq!(before.len(), 2);
    lid(&c, true);
    let closed = screens(&c);
    assert_eq!(closed.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["HDMI-A-1"]);
    assert!(!screen_is_off(&c), "der externe Bildschirm bleibt an");
    lid(&c, false);
    assert_eq!(screens(&c), before);
    // Externen bei geschlossenem Deckel abziehen: nichts leuchtet unter dem Deckel
    lid(&c, true);
    let r = ipc(&c, serde_json::json!({"cmd": "hotplug", "action": "remove", "name": "HDMI-A-1"}));
    assert_eq!(r["ok"], true, "{r}");
    assert!(screen_is_off(&c));
    lid(&c, false);
    assert!(!screen_is_off(&c));
    assert_eq!(screens(&c).len(), 1);
}

#[test]
fn lid_does_nothing_without_a_builtin_screen() {
    let c = start("lid-none");
    assert_eq!(lid(&c, true)["dark"], false);
    assert!(!screen_is_off(&c));
}

/// Auch X11-Programme öffnen wieder maximiert, und danach zurück in ihrer alten Größe
#[test]
fn x11_apps_open_the_way_they_were_left() {
    let have = |p: &str| Command::new("sh").args(["-c", &format!("command -v {p}")]).output().is_ok_and(|o| o.status.success());
    if std::env::var_os("CI").is_none() && !["Xwayland", "xterm"].iter().all(|p| have(p)) {
        eprintln!("übersprungen: Xwayland oder xterm fehlt");
        return;
    }
    let c = start_backend_env("winmem-x11", "headless", "1280x800", &[("NOCTA_XWAYLAND", "1")]);
    let deadline = Instant::now() + Duration::from_secs(10);
    let display = loop {
        let v = ipc(&c, serde_json::json!({"cmd": "version"}));
        if v["xwm"] == true {
            break format!(":{}", v["xdisplay"]);
        }
        assert!(Instant::now() < deadline, "Xwayland startet nicht");
        std::thread::sleep(Duration::from_millis(100));
    };
    let open = || {
        let term = Command::new("xterm")
            .args(["-T", "x-winmem", "-geometry", "60x15", "-e", "sleep 60"])
            .env("DISPLAY", &display)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait_windows(&c, |l| l.iter().any(|w| w["title"] == "x-winmem" && w["focused"] == true));
        std::thread::sleep(Duration::from_millis(500)); // erster Inhalt
        Kill(term)
    };
    let first = open();
    let small = stand(&c, "x-winmem");
    assert!(!small.4);
    // Maximieren-Knopf
    let toggle = || {
        let (bx, by) = button_pos(&window_by_title(&c, "x-winmem"), 1);
        for b in ["press", "release"] {
            ipc(&c, serde_json::json!({"cmd": "pointer", "x": bx, "y": by, "button": b}));
        }
    };
    toggle();
    wait_windows(&c, |l| l.iter().any(|w| w["maximized"] == true));
    std::thread::sleep(Duration::from_millis(500));
    let big = stand(&c, "x-winmem");
    drop(first);
    wait_windows(&c, |l| l.is_empty());
    let _second = open();
    assert_eq!(stand(&c, "x-winmem"), big);
    toggle();
    wait_windows(&c, |l| l.iter().any(|w| w["maximized"] == false && w["width"].as_i64() == Some(small.2)));
    assert_eq!(stand(&c, "x-winmem"), small);
}

/// Fenster `title` der App `app`; die App zeichnet wie eine echte in der Größe, die sie mitgeteilt bekommt
fn open_following(c: &Compositor, title: &str, app: &str) -> (Connection, wayland_client::EventQueue<Client>, Client, TestWindow) {
    let conn = Connection::from_socket(UnixStream::connect(c.runtime.join(&c.socket)).unwrap()).unwrap();
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = Client::default();
    q.roundtrip(&mut st).unwrap();
    let surface = st.compositor.clone().unwrap().create_surface(&qh, ());
    let xdg = st.wm_base.clone().unwrap().get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title(title.into());
    toplevel.set_app_id(app.into());
    surface.commit();
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured);
    let win = TestWindow { surface, shm: st.shm.clone().unwrap(), qh, runtime: c.runtime.clone(), argb: 0xFF3366CC, toplevel };
    let (w, h) = st.configured_size;
    win.draw(&conn, &mut q, &mut st, if w > 0 { w } else { W }, if h > 0 { h } else { H });
    (conn, q, st, win)
}

/// Lage, Größe, maximiert, eingerastet?
fn stand(c: &Compositor, title: &str) -> (i64, i64, i64, i64, bool) {
    let w = window_by_title(c, title);
    let n = |k: &str| w[k].as_i64().unwrap();
    (n("x"), n("y"), n("width"), n("height"), w["maximized"] == true)
}

fn close_and_wait(c: &Compositor, app: (Connection, wayland_client::EventQueue<Client>, Client, TestWindow)) {
    drop(app);
    wait_windows(c, |l| l.is_empty());
}

/// Eine App öffnet wieder so, wie ihr Fenster zuletzt war, auch nach einem Neustart
#[test]
fn apps_open_the_way_they_were_left() {
    let mut c = start_with_size("winmem", "1280x800");
    let super_key = |c: &Compositor, code: u32| {
        key(c, 125, "press");
        tap(c, code);
        key(c, 125, "release");
    };
    let first = open_following(&c, "Notiz", "nocta.notiz");
    let fresh = stand(&c, "Notiz");
    assert_eq!((fresh.2, fresh.3, fresh.4), (W as i64, H as i64, false));
    close_and_wait(&c, first);

    // Nichts geändert: öffnet wie eine neue App, also mittig
    let (conn, mut q, mut st, win) = open_following(&c, "Notiz", "nocta.notiz");
    assert_eq!((stand(&c, "Notiz").2, stand(&c, "Notiz").4), (W as i64, false));
    super_key(&c, 103); // Super+↑: maximieren
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size.0 > 1000);
    let full = st.configured_size;
    win.draw(&conn, &mut q, &mut st, full.0, full.1);
    let maximized = stand(&c, "Notiz");
    assert!(maximized.4);
    close_and_wait(&c, (conn, q, st, win));

    // Maximiert geschlossen: schon die erste Größenmeldung ist die volle
    let app = open_following(&c, "Notiz", "nocta.notiz");
    assert_eq!(app.2.configured_size, full, "die App zeichnet nicht erst klein");
    assert_eq!(stand(&c, "Notiz"), maximized);

    // Zweites Fenster derselben App und andere Apps bleiben, wie sie waren
    let second = open_following(&c, "Zweites", "nocta.notiz");
    let other = open_following(&c, "Andere", "nocta.andere");
    for t in ["Zweites", "Andere"] {
        assert_eq!((stand(&c, t).2, stand(&c, t).4), (W as i64, false), "{t}");
    }
    drop((second, other));
    wait_windows(&c, |l| l.len() == 1);

    // Nach einem Neustart des Compositors gilt es weiter. Zurückgeholt hat es die alte Größe
    std::thread::sleep(Duration::from_millis(1500));
    close_and_wait(&c, app);
    let _ = c.child.kill();
    let _ = c.child.wait();
    let config = c.runtime.join("nocta/windows.json");
    let saved = std::fs::read_to_string(&config).expect("Datei geschrieben");
    let other_home = std::env::temp_dir().join(format!("nocta-test-winmem-home-{}", std::process::id()));
    std::fs::create_dir_all(other_home.join("nocta")).unwrap();
    std::fs::write(other_home.join("nocta/windows.json"), &saved).unwrap();
    let c = start_backend_env("winmem3", "headless", "1280x800", &[("XDG_CONFIG_HOME", other_home.to_str().unwrap())]);
    let (conn, mut q, mut st, win) = open_following(&c, "Notiz", "nocta.notiz");
    assert_eq!(stand(&c, "Notiz"), maximized);
    super_key(&c, 108); // Super+↓: zurück auf die Größe davor
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size == (W, H));
    win.draw(&conn, &mut q, &mut st, W, H);

    // Verschoben und eingerastet wird ebenso gemerkt
    let (x, y, ..) = stand(&c, "Notiz");
    let at = |px: i64, py: i64, button: Option<&str>| {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": px as f64, "y": py as f64, "button": button}))
    };
    at(x + 60, y - 12, Some("press"));
    for i in 1..=5 {
        at(x + 60 - 30 * i, y - 12 + 10 * i, None);
    }
    at(x - 90, y + 38, Some("release"));
    let moved = stand(&c, "Notiz");
    assert_eq!((moved.0, moved.1), (x - 150, y + 50));
    close_and_wait(&c, (conn, q, st, win));
    let (conn, mut q, mut st, win) = open_following(&c, "Notiz", "nocta.notiz");
    assert_eq!(stand(&c, "Notiz"), moved);
    super_key(&c, 105); // Super+←: linke Hälfte
    roundtrip_until(&conn, &mut q, &mut st, |s| s.configured_size.0 > W);
    let half = st.configured_size;
    win.draw(&conn, &mut q, &mut st, half.0, half.1);
    let left = stand(&c, "Notiz");
    close_and_wait(&c, (conn, q, st, win));
    let _app = open_following(&c, "Notiz", "nocta.notiz");
    assert_eq!(stand(&c, "Notiz"), left);
    let _ = std::fs::remove_dir_all(other_home);
}
