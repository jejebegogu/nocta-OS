//! Alltags-Protokolle gegen den headless-Compositor mit echtem Wayland-Client:
//! Leerlauf (Bildschirm aus, idle-inhibit), xdg-activation, keyboard-shortcuts-inhibit.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::protocol::{wl_output, wl_pointer};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::wp::idle_inhibit::zv1::client::{zwp_idle_inhibit_manager_v1, zwp_idle_inhibitor_v1};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1, zwp_keyboard_shortcuts_inhibitor_v1,
};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};
use wayland_protocols_wlr::screencopy::v1::client::{zwlr_screencopy_frame_v1, zwlr_screencopy_manager_v1};

struct Compositor {
    child: Child,
    ipc: PathBuf,
    runtime: PathBuf,
}
impl Drop for Compositor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

fn start(name: &str) -> Compositor {
    start_env(name, &[])
}

fn start_env(name: &str, envs: &[(&str, &std::path::Path)]) -> Compositor {
    let runtime = std::env::temp_dir().join(format!("nocta-test-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let ipc = runtime.join("ipc.sock");
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", "800x600", "--socket", "wl", "--ipc"])
        .arg(&ipc)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_CONFIG_HOME", &runtime)
        .env("RUST_LOG", "warn")
        .env("NOCTA_XWAYLAND", "0")
        .envs(envs.iter().copied())
        .stdout(Stdio::piped())
        .spawn()
        .expect("Compositor startet");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert!(line.starts_with("WAYLAND_DISPLAY="), "unerwartete Ausgabe: {line}");
    Compositor { child, ipc, runtime }
}

fn ipc(c: &Compositor, req: serde_json::Value) -> serde_json::Value {
    let mut s = UnixStream::connect(&c.ipc).expect("IPC-Verbindung");
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[derive(Default)]
struct St {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    idle: Option<zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1>,
    activation: Option<xdg_activation_v1::XdgActivationV1>,
    shortcuts: Option<zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1>,
    screencopy: Option<zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1>,
    output: Option<wl_output::WlOutput>,
    /// screencopy: angebotener Puffer (Breite, Höhe, Zeilenlänge), fertig, fehlgeschlagen
    sc_buffer: Option<(u32, u32, u32)>,
    sc_ready: bool,
    sc_failed: bool,
    configured: bool,
    frame_done: bool,
    closed: bool,
    /// Seriennummer des letzten keyboard.enter (für Aktivierungs-Token)
    enter_serial: Option<u32>,
    token: Option<String>,
    shortcuts_active: bool,
    /// Tasten, die beim Client ankamen (evdev-Code)
    keys: Vec<u32>,
    layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
    /// Fläche unter dem Zeiger
    pointer_on: Option<wl_surface::WlSurface>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for St {
    fn event(st: &mut Self, reg: &wl_registry::WlRegistry, ev: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = ev {
            match interface.as_str() {
                "wl_compositor" => st.compositor = Some(reg.bind(name, 4, qh, ())),
                "wl_shm" => st.shm = Some(reg.bind(name, 1, qh, ())),
                "xdg_wm_base" => st.wm = Some(reg.bind(name, 2, qh, ())),
                "wl_seat" => st.seat = Some(reg.bind(name, 5, qh, ())),
                "zwp_idle_inhibit_manager_v1" => st.idle = Some(reg.bind(name, 1, qh, ())),
                "xdg_activation_v1" => st.activation = Some(reg.bind(name, 1, qh, ())),
                "zwp_keyboard_shortcuts_inhibit_manager_v1" => st.shortcuts = Some(reg.bind(name, 1, qh, ())),
                "zwlr_layer_shell_v1" => st.layer_shell = Some(reg.bind(name, 1, qh, ())),
                "zwlr_screencopy_manager_v1" => st.screencopy = Some(reg.bind(name, 3, qh, ())),
                "wl_output" if st.output.is_none() => st.output = Some(reg.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for St {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, ev: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = ev {
            wm.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for St {
    fn event(st: &mut Self, s: &xdg_surface::XdgSurface, ev: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = ev {
            s.ack_configure(serial);
            st.configured = true;
        }
    }
}
impl Dispatch<xdg_toplevel::XdgToplevel, ()> for St {
    fn event(st: &mut Self, _: &xdg_toplevel::XdgToplevel, ev: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_toplevel::Event::Close = ev {
            st.closed = true;
        }
    }
}
impl Dispatch<wl_callback::WlCallback, ()> for St {
    fn event(st: &mut Self, _: &wl_callback::WlCallback, ev: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = ev {
            st.frame_done = true;
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for St {
    fn event(st: &mut Self, _: &wl_keyboard::WlKeyboard, ev: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_keyboard::Event::Enter { serial, .. } => st.enter_serial = Some(serial),
            wl_keyboard::Event::Leave { .. } => st.enter_serial = None,
            wl_keyboard::Event::Key { key, state: wayland_client::WEnum::Value(wl_keyboard::KeyState::Pressed), .. } => st.keys.push(key),
            _ => {}
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for St {
    fn event(st: &mut Self, _: &wl_pointer::WlPointer, ev: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_pointer::Event::Enter { surface, .. } => st.pointer_on = Some(surface),
            wl_pointer::Event::Leave { .. } => st.pointer_on = None,
            _ => {}
        }
    }
}
impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ()> for St {
    fn event(
        st: &mut Self,
        s: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        ev: zwlr_layer_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, .. } = ev {
            s.ack_configure(serial);
            st.configured = true;
        }
    }
}
impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &xdg_activation_token_v1::XdgActivationTokenV1,
        ev: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = ev {
            st.token = Some(token);
        }
    }
}
impl Dispatch<zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1,
        ev: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Active => st.shortcuts_active = true,
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Inactive => st.shortcuts_active = false,
            _ => {}
        }
    }
}
impl Dispatch<zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1,
        ev: zwlr_screencopy_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            zwlr_screencopy_frame_v1::Event::Buffer { width, height, stride, .. } => st.sc_buffer = Some((width, height, stride)),
            zwlr_screencopy_frame_v1::Event::Ready { .. } => st.sc_ready = true,
            zwlr_screencopy_frame_v1::Event::Failed => st.sc_failed = true,
            _ => {}
        }
    }
}
macro_rules! ignore {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for St {
            fn event(_: &mut Self, _: &$t, _: <$t as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(
    wl_compositor::WlCompositor,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    wl_surface::WlSurface,
    wl_seat::WlSeat,
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1,
    zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
    xdg_activation_v1::XdgActivationV1,
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
    zwlr_layer_shell_v1::ZwlrLayerShellV1,
    wl_output::WlOutput
);

fn until(conn: &Connection, q: &mut EventQueue<St>, st: &mut St, cond: impl Fn(&St) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cond(st) {
        assert!(Instant::now() < deadline, "Zeitüberschreitung beim Warten auf den Compositor");
        conn.flush().unwrap();
        q.roundtrip(st).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct App {
    conn: Connection,
    q: EventQueue<St>,
    st: St,
    surface: wl_surface::WlSurface,
}

impl App {
    fn sync(&mut self) {
        self.conn.flush().unwrap();
        self.q.roundtrip(&mut self.st).unwrap();
    }
}

/// Öffnet ein Fenster mit Tastatur und wartet, bis es den Tastaturfokus hat.
fn open_app(c: &Compositor, title: &str) -> App {
    let conn = Connection::from_socket(UnixStream::connect(c.runtime.join("wl")).unwrap()).unwrap();
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = St::default();
    q.roundtrip(&mut st).unwrap();
    st.seat.clone().expect("wl_seat").get_keyboard(&qh, ());
    let surface = st.compositor.clone().unwrap().create_surface(&qh, ());
    let xdg = st.wm.clone().unwrap().get_xdg_surface(&surface, &qh, ());
    let top = xdg.get_toplevel(&qh, ());
    top.set_title(title.into());
    surface.commit();
    until(&conn, &mut q, &mut st, |s| s.configured);
    let (w, h) = (200, 150);
    let path = c.runtime.join(format!("shm-{title}"));
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    (&file).write_all(&vec![0xffu8; (w * h * 4) as usize]).unwrap();
    let pool = st.shm.clone().unwrap().create_pool(file.as_fd(), w * h * 4, &qh, ());
    let buf = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &qh, ());
    surface.attach(Some(&buf), 0, 0);
    surface.damage_buffer(0, 0, w, h);
    surface.frame(&qh, ());
    surface.commit();
    until(&conn, &mut q, &mut st, |s| s.frame_done && s.enter_serial.is_some());
    std::mem::forget(file);
    App { conn, q, st, surface }
}

fn focused_title(c: &Compositor) -> String {
    let list = ipc(c, serde_json::json!({"cmd": "windows"}));
    list["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["focused"] == true)
        .map(|w| w["title"].as_str().unwrap().to_string())
        .unwrap_or_default()
}

fn wait_idle(c: &Compositor, cond: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let v = ipc(c, serde_json::json!({"cmd": "idle"}));
        if cond(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "Leerlauf-Zustand nicht erreicht: {v}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn screen_goes_off_when_idle_unless_an_app_inhibits() {
    let c = start("idle");
    let mut a = open_app(&c, "video");
    // Bildschirm nach 1 s aus; Eingabe schaltet ihn wieder ein
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "idle", "screen_off": 1, "save": false}))["ok"], true);
    wait_idle(&c, |v| v["screen_is_off"] == true);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 10.0, "y": 10.0}));
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "idle"}))["screen_is_off"], false);

    // Video läuft (idle-inhibit): Bildschirm bleibt an
    let qh = a.q.handle();
    let inhibitor = a.st.idle.clone().expect("zwp_idle_inhibit_manager_v1").create_inhibitor(&a.surface, &qh, ());
    a.sync();
    wait_idle(&c, |v| v["inhibited"] == true);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "idle"}))["screen_is_off"], false);

    // Video vorbei: Leerlauf zählt wieder
    inhibitor.destroy();
    a.sync();
    wait_idle(&c, |v| v["screen_is_off"] == true);
}

#[test]
fn activation_token_raises_window_only_from_focused_app() {
    let c = start("activate");
    let mut a = open_app(&c, "firefox");
    let mut b = open_app(&c, "discord");
    a.sync();
    assert_eq!(focused_title(&c), "discord");

    // Hintergrund-App ohne Fokus will sich vordrängen: abgelehnt
    let qh = a.q.handle();
    let t = a.st.activation.clone().expect("xdg_activation_v1").get_activation_token(&qh, ());
    t.set_surface(&a.surface);
    t.commit();
    until(&a.conn, &mut a.q, &mut a.st, |s| s.token.is_some());
    a.st.activation.clone().unwrap().activate(a.st.token.take().unwrap(), &a.surface);
    a.sync();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(focused_title(&c), "discord");

    // Discord (fokussiert) öffnet einen Link: Token mit seiner Eingabe, Firefox kommt nach vorne
    let qh = b.q.handle();
    let serial = b.st.enter_serial.unwrap();
    let t = b.st.activation.clone().unwrap().get_activation_token(&qh, ());
    t.set_serial(serial, b.st.seat.as_ref().unwrap());
    t.set_surface(&b.surface);
    t.commit();
    until(&b.conn, &mut b.q, &mut b.st, |s| s.token.is_some());
    let token = b.st.token.take().unwrap();
    a.st.activation.clone().unwrap().activate(token, &a.surface);
    a.sync();
    let deadline = Instant::now() + Duration::from_secs(3);
    while focused_title(&c) != "firefox" {
        assert!(Instant::now() < deadline, "Firefox kam nicht nach vorne");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn game_can_take_super_shortcuts() {
    const KEY_LEFTMETA: u64 = 125;
    const KEY_Q: u64 = 16;
    let c = start("shortcuts");
    let mut g = open_app(&c, "vm");
    let super_q = |c: &Compositor| {
        ipc(c, serde_json::json!({"cmd": "key", "code": KEY_LEFTMETA, "state": "press"}));
        ipc(c, serde_json::json!({"cmd": "key", "code": KEY_Q}));
        ipc(c, serde_json::json!({"cmd": "key", "code": KEY_LEFTMETA, "state": "release"}));
    };
    let qh = g.q.handle();
    g.st.shortcuts.clone().expect("zwp_keyboard_shortcuts_inhibit_manager_v1").inhibit_shortcuts(
        &g.surface,
        g.st.seat.as_ref().unwrap(),
        &qh,
        (),
    );
    until(&g.conn, &mut g.q, &mut g.st, |s| s.shortcuts_active);
    // Super+Q geht an die App statt das Fenster zu schließen
    super_q(&c);
    until(&g.conn, &mut g.q, &mut g.st, |s| s.keys.contains(&(KEY_Q as u32)));
    assert!(!g.st.closed, "Nocta hat Super+Q selbst ausgewertet");
}

/// Bildschirmfreigabe/Screenshot (wlr-screencopy): Ausschnitt mit dem Fensterinhalt kommt an,
/// `copy_with_damage` liefert auch bei stehendem Bild (spätestens nach 1 s).
#[test]
fn screencopy_delivers_window_pixels() {
    let c = start("screencopy");
    let mut a = open_app(&c, "inhalt");
    let list = ipc(&c, serde_json::json!({"cmd": "windows"}));
    let w = &list["windows"][0];
    let (wx, wy) = (w["x"].as_i64().unwrap() as i32, w["y"].as_i64().unwrap() as i32);
    let qh = a.q.handle();
    let mgr = a.st.screencopy.clone().expect("zwlr_screencopy_manager_v1");
    let out = a.st.output.clone().expect("wl_output");
    for damage in [false, true] {
        a.st.sc_buffer = None;
        a.st.sc_ready = false;
        let f = mgr.capture_output_region(0, &out, wx + 20, wy + 20, 40, 30, &qh, ());
        until(&a.conn, &mut a.q, &mut a.st, |s| s.sc_buffer.is_some() || s.sc_failed);
        let (bw, bh, stride) = a.st.sc_buffer.expect("Puffer angeboten");
        assert_eq!((bw, bh), (40, 30));
        let path = c.runtime.join(format!("sc-{damage}"));
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
        file.set_len((stride * bh) as u64).unwrap();
        let pool = a.st.shm.clone().unwrap().create_pool(file.as_fd(), (stride * bh) as i32, &qh, ());
        let buf = pool.create_buffer(0, bw as i32, bh as i32, stride as i32, wl_shm::Format::Xrgb8888, &qh, ());
        let t = Instant::now();
        if damage {
            f.copy_with_damage(&buf);
        } else {
            f.copy(&buf);
        }
        until(&a.conn, &mut a.q, &mut a.st, |s| s.sc_ready || s.sc_failed);
        assert!(!a.st.sc_failed, "Aufnahme fehlgeschlagen");
        assert!(t.elapsed() < Duration::from_millis(1800));
        // Fensterinhalt ist weiß (0xffffffff)
        let px = std::fs::read(&path).unwrap();
        assert_eq!(&px[0..3], &[0xff, 0xff, 0xff], "Pixel: {:?}", &px[0..4]);
        assert_eq!(&px[px.len() - 4..px.len() - 1], &[0xff, 0xff, 0xff]);
    }
}

/// Taste mit gehaltener Super-Taste (evdev-Codes)
fn super_key(c: &Compositor, code: u32) {
    for (code, state) in [(125, "press"), (code, "press"), (code, "release"), (125, "release")] {
        assert_eq!(ipc(c, serde_json::json!({"cmd": "key", "code": code, "state": state}))["ok"], true);
    }
}

#[test]
fn window_actions_play_their_sound_once() {
    use std::os::unix::fs::PermissionsExt;
    // Ersatz für nocta-ctl: schreibt auf, was gespielt werden soll
    let dir = std::env::temp_dir().join(format!("nocta-klang-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (cmd, log) = (dir.join("ctl"), dir.join("log"));
    std::fs::write(&cmd, format!("#!/bin/sh\necho \"$@\" >> '{}'\n", log.display())).unwrap();
    std::fs::set_permissions(&cmd, std::fs::Permissions::from_mode(0o755)).unwrap();
    let c = start_env("klang", &[("NOCTA_SOUND_CMD", &cmd)]);
    let played = |want: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let got = std::fs::read_to_string(&log).unwrap_or_default().replace("sound play ", "");
            let got = got.split_whitespace().collect::<Vec<_>>().join(" ");
            if got == want {
                // Es darf auch nichts mehr nachkommen
                std::thread::sleep(Duration::from_millis(250));
                assert_eq!(std::fs::read_to_string(&log).unwrap_or_default().lines().count(), want.split(' ').count());
                std::fs::remove_file(&log).unwrap();
                return;
            }
            assert!(Instant::now() < deadline, "gespielt: {got:?}, erwartet: {want:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let a = open_app(&c, "eins");
    played("window-open");
    let _b = open_app(&c, "zwei");
    played("window-open");
    let (up, down, left, d) = (103, 108, 105, 32);
    super_key(&c, up);
    played("maximize");
    super_key(&c, down);
    played("unmaximize");
    super_key(&c, up);
    played("maximize");
    super_key(&c, left); // aus dem Vollbild eingerastet: nur das Einrasten klingt
    played("snap");
    super_key(&c, d); // zwei Fenster, ein Klang
    played("minimize");
    super_key(&c, d);
    played("restore");
    a.conn.flush().unwrap();
    drop(a);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Bildschirm als PNG-Datei über IPC (was gerade zu sehen ist)
fn screen(c: &Compositor) -> Vec<u8> {
    let p = c.runtime.join("bild.png");
    assert_eq!(ipc(c, serde_json::json!({"cmd": "screenshot", "path": p}))["ok"], true);
    std::fs::read(p).unwrap()
}

/// Wartet, bis alle Animationen durch sind (Bild 300 ms lang gleich)
fn settled(c: &Compositor) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = screen(c);
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_millis(300) {
        assert!(Instant::now() < deadline, "Bild kommt nicht zur Ruhe");
        std::thread::sleep(Duration::from_millis(30));
        let now = screen(c);
        if now != last {
            last = now;
            since = Instant::now();
        }
    }
    last
}

/// Ganzen Bildschirm über wlr-screencopy aufnehmen (wie grim)
fn copy_output(c: &Compositor, a: &mut App) -> (u32, u32, Vec<u8>) {
    let qh = a.q.handle();
    let (mgr, out) = (a.st.screencopy.clone().unwrap(), a.st.output.clone().unwrap());
    (a.st.sc_buffer, a.st.sc_ready, a.st.sc_failed) = (None, false, false);
    let f = mgr.capture_output(0, &out, &qh, ());
    until(&a.conn, &mut a.q, &mut a.st, |s| s.sc_buffer.is_some());
    let (w, h, stride) = a.st.sc_buffer.unwrap();
    let path = c.runtime.join("sc-ganz");
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    file.set_len((stride * h) as u64).unwrap();
    let pool = a.st.shm.clone().unwrap().create_pool(file.as_fd(), (stride * h) as i32, &qh, ());
    let buf = pool.create_buffer(0, w as i32, h as i32, stride as i32, wl_shm::Format::Xrgb8888, &qh, ());
    f.copy(&buf);
    until(&a.conn, &mut a.q, &mut a.st, |s| s.sc_ready || s.sc_failed);
    assert!(!a.st.sc_failed);
    (w, h, std::fs::read(&path).unwrap())
}

/// Fensterinhalt (200×150) einfarbig neu zeichnen
fn repaint(c: &Compositor, a: &mut App, value: u8) {
    let qh = a.q.handle();
    let path = c.runtime.join("neu");
    std::fs::write(&path, vec![value; 200 * 150 * 4]).unwrap();
    let file = std::fs::File::options().read(true).write(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let pool = a.st.shm.clone().unwrap().create_pool(file.as_fd(), 200 * 150 * 4, &qh, ());
    let buf = pool.create_buffer(0, 200, 150, 800, wl_shm::Format::Xrgb8888, &qh, ());
    a.surface.attach(Some(&buf), 0, 0);
    a.surface.damage_buffer(0, 0, 200, 150);
    a.surface.commit();
    a.sync();
}

/// Bildschirmfoto (D-103): Ab dem Tastendruck steht das Bild, auch wenn die App weitermalt, und
/// die Aufnahme liefert genau diese Pixel. Danach läuft alles weiter.
#[test]
fn screenshot_shortcut_freezes_the_screen_at_the_key_press() {
    use std::os::unix::fs::PermissionsExt;
    // Ersatz für nocta-screenshot: läuft, bis die Datei „fertig“ da ist
    let dir = std::env::temp_dir().join(format!("nocta-foto-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let tool = dir.join("nocta-screenshot");
    let script = "#!/bin/sh\necho \"$1 $NOCTA_FROZEN $NOCTA_SHOT_OUTPUT\" > \"$XDG_RUNTIME_DIR/aufruf\"\nwhile [ ! -e \"$XDG_RUNTIME_DIR/fertig\" ]; do sleep 0.02; done\n";
    std::fs::write(&tool, script).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let c = start_env("foto", &[("PATH", std::path::Path::new(&path))]);
    let mut a = open_app(&c, "video");
    let before = settled(&c);
    let copy_before = copy_output(&c, &mut a);

    let keys = |list: &[(u32, &str)]| {
        for (code, state) in list {
            assert_eq!(ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": state}))["ok"], true);
        }
    };
    // Super+Umschalt+S
    keys(&[(125, "press"), (42, "press"), (31, "press")]);
    repaint(&c, &mut a, 0);
    keys(&[(31, "release"), (42, "release"), (125, "release")]);
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(50));
        assert!(screen(&c) == before, "Bildschirm muss stehen");
    }
    assert!(copy_output(&c, &mut a) == copy_before, "Aufnahme muss die Pixel vom Tastendruck liefern");
    assert_eq!(std::fs::read_to_string(c.runtime.join("aufruf")).unwrap().trim(), "--bereich 1 HEADLESS-1");

    // Dahinter löst nichts aus: Super+Q und ein Klick auf Schließen lassen das Fenster offen
    super_key(&c, 16);
    let w = ipc(&c, serde_json::json!({"cmd": "windows"}))["windows"][0].clone();
    let n = |k: &str| w[k].as_i64().unwrap();
    for x in 0..60 {
        let pos = serde_json::json!({"cmd": "pointer", "x": n("x") + n("width") - x, "y": n("y") - 15, "button": "press"});
        ipc(&c, pos);
        ipc(&c, serde_json::json!({"cmd": "pointer", "button": "release"}));
    }
    a.sync();
    assert!(!a.st.closed, "Klick darf nicht bei verdeckten Fenstern landen");
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": 0, "y": 0}));

    std::fs::write(c.runtime.join("fertig"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while screen(&c) == before {
        assert!(Instant::now() < deadline, "Bildschirm muss danach weiterlaufen");
        std::thread::sleep(Duration::from_millis(20));
    }
    let live = copy_output(&c, &mut a);
    let i = (((n("y") + 75) * 800 + n("x") + 100) * 4) as usize;
    assert_eq!((&copy_before.2[i..i + 3], &live.2[i..i + 3]), (&[255u8; 3][..], &[0u8; 3][..]));
    let _ = std::fs::remove_dir_all(dir);
}

/// GIF-Aufnahme (D-203): Die Anzeige mit Restzeit steht auf dem Bildschirm, aber nicht in der
/// Aufnahme, und mit `unfreeze` läuft der Bildschirm weiter, obwohl das Werkzeug noch arbeitet.
#[test]
fn recorder_pill_is_not_recorded_and_unfreeze_resumes() {
    let c = start("aufnahme");
    let mut a = open_app(&c, "video");
    let before = settled(&c);
    let copy_before = copy_output(&c, &mut a);

    let qh = a.q.handle();
    let pill = a.st.compositor.clone().unwrap().create_surface(&qh, ());
    let shell = a.st.layer_shell.clone().expect("layer-shell");
    let layer = shell.get_layer_surface(&pill, None, zwlr_layer_shell_v1::Layer::Overlay, "recorder".into(), &qh, ());
    layer.set_size(100, 40);
    pill.commit();
    a.sync();
    let path = c.runtime.join("pille");
    std::fs::write(&path, vec![200u8; 100 * 40 * 4]).unwrap();
    let file = std::fs::File::options().read(true).write(true).open(&path).unwrap();
    let pool = a.st.shm.clone().unwrap().create_pool(file.as_fd(), 100 * 40 * 4, &qh, ());
    let buf = pool.create_buffer(0, 100, 40, 400, wl_shm::Format::Xrgb8888, &qh, ());
    pill.attach(Some(&buf), 0, 0);
    pill.commit();
    a.sync();
    assert!(settled(&c) != before, "Anzeige muss zu sehen sein");
    assert!(copy_output(&c, &mut a) == copy_before, "Anzeige darf nicht in die Aufnahme");

    let mut owner = Command::new("sleep").arg("30").spawn().unwrap();
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "freeze", "area": true, "pid": owner.id()}))["ok"], true);
    repaint(&c, &mut a, 0);
    assert!(copy_output(&c, &mut a) == copy_before, "Standbild");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "unfreeze"}))["ok"], true);
    settled(&c);
    assert!(copy_output(&c, &mut a) != copy_before, "Bildschirm muss weiterlaufen");
    owner.kill().unwrap();
    owner.wait().unwrap();
}

/// Gedrehte Bildschirme: Das Standbild liefert dieselbe Ausrichtung wie die laufende Aufnahme.
#[test]
fn frozen_pixels_match_live_capture_on_rotated_screens() {
    let c = start("foto-gedreht");
    let mut a = open_app(&c, "inhalt");
    for t in ["90", "180", "270"] {
        let conf = serde_json::json!({"cmd": "apply_outputs", "trial": false,
            "outputs": [{"name": "HEADLESS-1", "x": 0, "y": 0, "transform": t, "primary": true}]});
        let r = ipc(&c, conf);
        assert_eq!(r["ok"], true, "{r}");
        settled(&c);
        let live = copy_output(&c, &mut a);
        let mut owner = Command::new("sleep").arg("30").spawn().unwrap();
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "freeze", "area": true, "pid": owner.id()}))["ok"], true);
        let frozen = copy_output(&c, &mut a);
        assert_eq!((live.0, live.1), (frozen.0, frozen.1));
        let diff = live.2.chunks(4).zip(frozen.2.chunks(4)).filter(|(l, f)| l[..3].iter().zip(&f[..3]).any(|(a, b)| a.abs_diff(*b) > 2));
        assert_eq!(diff.count(), 0, "Drehung {t}");
        owner.kill().unwrap();
        owner.wait().unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Auswahl beim Bildschirmfoto (D-111): Die Fensterliste ist die vom Tastendruck, und die Auswahl
/// hat den Zeiger sofort, ohne dass sich die Maus bewegt. Danach bekommt ihn die App zurück.
#[test]
fn shot_selection_gets_frozen_windows_and_the_pointer_without_motion() {
    let c = start("foto-auswahl");
    let mut a = open_app(&c, "app");
    let qh = a.q.handle();
    a.st.seat.clone().unwrap().get_pointer(&qh, ());
    a.sync();
    settled(&c);
    let w = ipc(&c, serde_json::json!({"cmd": "windows"}))["windows"][0].clone();
    let n = |k: &str| w[k].as_f64().unwrap();
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": n("x") + 50.0, "y": n("y") + 50.0}));
    let app = a.surface.clone();
    until(&a.conn, &mut a.q, &mut a.st, |s| s.pointer_on.as_ref() == Some(&app));

    let frozen = |c: &Compositor| ipc(c, serde_json::json!({"cmd": "freeze_windows"}))["windows"].clone();
    let mut owner = Command::new("sleep").arg("30").spawn().unwrap();
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "freeze", "area": true, "pid": owner.id()}))["ok"], true);
    let list = frozen(&c);
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    let f = |k: &str| list[0][k].as_f64().unwrap();
    assert!(f("x") <= n("x") && f("y") <= n("y") && f("width") >= 200.0 && f("height") >= 150.0, "{list} {w}");

    // Ein Fenster, das erst danach aufgeht, gehört nicht zum Standbild
    let conn = Connection::from_socket(UnixStream::connect(c.runtime.join("wl")).unwrap()).unwrap();
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = St::default();
    q.roundtrip(&mut st).unwrap();
    st.seat.clone().unwrap().get_pointer(&qh, ());
    let late = st.compositor.clone().unwrap().create_surface(&qh, ());
    let late_xdg = st.wm.clone().unwrap().get_xdg_surface(&late, &qh, ());
    let late_top = late_xdg.get_toplevel(&qh, ());
    late.commit();
    until(&conn, &mut q, &mut st, |s| s.configured);
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(c.runtime.join("shm-auswahl")).unwrap();
    file.set_len(800 * 600 * 4).unwrap();
    let pool = st.shm.clone().unwrap().create_pool(file.as_fd(), 800 * 600 * 4, &qh, ());
    let small = pool.create_buffer(0, 100, 100, 400, wl_shm::Format::Argb8888, &qh, ());
    late.attach(Some(&small), 0, 0);
    late.commit();
    q.roundtrip(&mut st).unwrap();
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "windows"}))["windows"].as_array().unwrap().len(), 2);
    assert_eq!(frozen(&c), list);

    // Auswahl über den ganzen Bildschirm
    let sel = st.compositor.clone().unwrap().create_surface(&qh, ());
    let shell = st.layer_shell.clone().expect("layer-shell");
    let layer = shell.get_layer_surface(&sel, None, zwlr_layer_shell_v1::Layer::Overlay, "selection".into(), &qh, ());
    layer.set_size(800, 600);
    layer.set_exclusive_zone(-1);
    st.configured = false;
    sel.commit();
    until(&conn, &mut q, &mut st, |s| s.configured);
    let full = pool.create_buffer(0, 800, 600, 3200, wl_shm::Format::Argb8888, &qh, ());
    sel.attach(Some(&full), 0, 0);
    sel.commit();
    until(&conn, &mut q, &mut st, |s| s.pointer_on.as_ref() == Some(&sel));

    // Im Standbild bewegt sich sonst nichts: Jede Zeigerbewegung muss selbst ein Bild auslösen,
    // sonst ruckelt der Zeiger beim Auswählen (am echten PC waren es 0,5 Bilder je Sekunde)
    std::thread::sleep(Duration::from_millis(200));
    let frames = || ipc(&c, serde_json::json!({"cmd": "stats"}))["frames"].as_u64().unwrap();
    let before = frames();
    for i in 0..10 {
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": 100 + i * 20, "y": 500}));
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(frames() >= before + 8, "nur {} Bilder bei 10 Bewegungen", frames() - before);
    ipc(&c, serde_json::json!({"cmd": "pointer", "x": n("x") + 50.0, "y": n("y") + 50.0}));

    late_top.destroy();
    late_xdg.destroy();
    late.destroy();
    layer.destroy();
    sel.destroy();
    owner.kill().unwrap();
    owner.wait().unwrap();
    until(&a.conn, &mut a.q, &mut a.st, |s| s.pointer_on.as_ref() == Some(&app));
}
