//! Spiele-Zeiger: pointer-constraints-v1 (festhalten, einsperren) und relative-pointer-v1 gegen
//! den headless-Compositor mit echtem Wayland-Client. Bewegung kommt per IPC als relative
//! Mausbewegung, wie libinput sie liefert.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_buffer, wl_callback, wl_compositor, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::wp::pointer_constraints::zv1::client::{zwp_confined_pointer_v1, zwp_locked_pointer_v1, zwp_pointer_constraints_v1};
use wayland_protocols::wp::relative_pointer::zv1::client::{zwp_relative_pointer_manager_v1, zwp_relative_pointer_v1};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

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
    start_sized(name, "800x600")
}

fn start_sized(name: &str, size: &str) -> Compositor {
    let runtime = std::env::temp_dir().join(format!("nocta-test-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let ipc = runtime.join("ipc.sock");
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", size, "--socket", "wl", "--ipc"])
        .arg(&ipc)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_CONFIG_HOME", &runtime)
        .env("RUST_LOG", "warn")
        .env("NOCTA_XWAYLAND", "0")
        .env("NOCTA_HEADLESS_CURSOR", "1")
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
    constraints: Option<zwp_pointer_constraints_v1::ZwpPointerConstraintsV1>,
    relative: Option<zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1>,
    configured: bool,
    frame_done: bool,
    entered: bool,
    enter_serial: u32,
    locked: bool,
    confined: bool,
    /// Summe der rohen Bewegung
    rel: (f64, f64),
}

impl Dispatch<wl_registry::WlRegistry, ()> for St {
    fn event(st: &mut Self, reg: &wl_registry::WlRegistry, ev: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = ev {
            match interface.as_str() {
                "wl_compositor" => st.compositor = Some(reg.bind(name, 4, qh, ())),
                "wl_shm" => st.shm = Some(reg.bind(name, 1, qh, ())),
                "xdg_wm_base" => st.wm = Some(reg.bind(name, 2, qh, ())),
                "wl_seat" => st.seat = Some(reg.bind(name, 5, qh, ())),
                "zwp_pointer_constraints_v1" => st.constraints = Some(reg.bind(name, 1, qh, ())),
                "zwp_relative_pointer_manager_v1" => st.relative = Some(reg.bind(name, 1, qh, ())),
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
impl Dispatch<wl_callback::WlCallback, ()> for St {
    fn event(st: &mut Self, _: &wl_callback::WlCallback, ev: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = ev {
            st.frame_done = true;
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for St {
    fn event(st: &mut Self, _: &wl_pointer::WlPointer, ev: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_pointer::Event::Enter { serial, .. } => {
                st.entered = true;
                st.enter_serial = serial;
            }
            wl_pointer::Event::Leave { .. } => st.entered = false,
            _ => {}
        }
    }
}
impl Dispatch<zwp_relative_pointer_v1::ZwpRelativePointerV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &zwp_relative_pointer_v1::ZwpRelativePointerV1,
        ev: zwp_relative_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = ev {
            st.rel.0 += dx;
            st.rel.1 += dy;
        }
    }
}
impl Dispatch<zwp_locked_pointer_v1::ZwpLockedPointerV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &zwp_locked_pointer_v1::ZwpLockedPointerV1,
        ev: zwp_locked_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            zwp_locked_pointer_v1::Event::Locked => st.locked = true,
            zwp_locked_pointer_v1::Event::Unlocked => st.locked = false,
            _ => {}
        }
    }
}
impl Dispatch<zwp_confined_pointer_v1::ZwpConfinedPointerV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &zwp_confined_pointer_v1::ZwpConfinedPointerV1,
        ev: zwp_confined_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            zwp_confined_pointer_v1::Event::Confined => st.confined = true,
            zwp_confined_pointer_v1::Event::Unconfined => st.confined = false,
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
    xdg_toplevel::XdgToplevel,
    zwp_pointer_constraints_v1::ZwpPointerConstraintsV1,
    zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1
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

const W: i32 = 300;
const H: i32 = 200;

struct Game {
    conn: Connection,
    q: EventQueue<St>,
    st: St,
    surface: wl_surface::WlSurface,
    pointer: wl_pointer::WlPointer,
    /// Fenstermitte (global)
    center: (f64, f64),
}

/// Öffnet ein „Spielfenster“, holt Zeiger und relative Bewegung und stellt den Zeiger in die Mitte.
fn open_game(c: &Compositor) -> Game {
    let conn = Connection::from_socket(UnixStream::connect(c.runtime.join("wl")).unwrap()).unwrap();
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = St::default();
    q.roundtrip(&mut st).unwrap();
    assert!(st.constraints.is_some(), "zwp_pointer_constraints_v1 fehlt");
    assert!(st.relative.is_some(), "zwp_relative_pointer_manager_v1 fehlt");
    let surface = st.compositor.clone().unwrap().create_surface(&qh, ());
    let xdg = st.wm.clone().unwrap().get_xdg_surface(&surface, &qh, ());
    let top = xdg.get_toplevel(&qh, ());
    top.set_title("spiel".into());
    surface.commit();
    until(&conn, &mut q, &mut st, |s| s.configured);

    let path = c.runtime.join("shm-spiel");
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    (&file).write_all(&vec![0xffu8; (W * H * 4) as usize]).unwrap();
    let pool = st.shm.clone().unwrap().create_pool(file.as_fd(), W * H * 4, &qh, ());
    let buf = pool.create_buffer(0, W, H, W * 4, wl_shm::Format::Argb8888, &qh, ());
    surface.attach(Some(&buf), 0, 0);
    surface.damage_buffer(0, 0, W, H);
    surface.frame(&qh, ());
    surface.commit();
    until(&conn, &mut q, &mut st, |s| s.frame_done);
    std::mem::forget(file);

    let pointer = st.seat.clone().unwrap().get_pointer(&qh, ());
    st.relative.clone().unwrap().get_relative_pointer(&pointer, &qh, ());
    q.roundtrip(&mut st).unwrap();

    let list = ipc(c, serde_json::json!({"cmd": "windows"}));
    let w = list["windows"].as_array().unwrap().iter().find(|w| w["focused"] == true).expect("Spielfenster hat den Fokus");
    let center = (w["x"].as_f64().unwrap() + W as f64 / 2.0, w["y"].as_f64().unwrap() + H as f64 / 2.0);
    ipc(c, serde_json::json!({"cmd": "pointer", "x": center.0, "y": center.1}));
    until(&conn, &mut q, &mut st, |s| s.entered);
    Game { conn, q, st, surface, pointer, center }
}

fn nudge(c: &Compositor, dx: f64, dy: f64) -> (f64, f64) {
    let r = ipc(c, serde_json::json!({"cmd": "pointer", "dx": dx, "dy": dy}));
    (r["x"].as_f64().unwrap(), r["y"].as_f64().unwrap())
}

#[test]
fn locked_pointer_stays_and_game_gets_raw_motion() {
    let c = start("lock");
    let mut g = open_game(&c);
    let qh = g.q.handle();
    let lock = g.st.constraints.clone().unwrap().lock_pointer(
        &g.surface,
        &g.pointer,
        None,
        zwp_pointer_constraints_v1::Lifetime::Persistent,
        &qh,
        (),
    );
    g.surface.commit();
    until(&g.conn, &mut g.q, &mut g.st, |s| s.locked);

    // Festgehalten: Zeiger bleibt, Spiel bekommt jede Bewegung
    for _ in 0..5 {
        assert_eq!(nudge(&c, 40.0, -15.0), g.center);
    }
    until(&g.conn, &mut g.q, &mut g.st, |s| s.rel == (200.0, -75.0));

    // Loslassen: Zeiger bewegt sich wieder
    lock.destroy();
    g.conn.flush().unwrap();
    g.q.roundtrip(&mut g.st).unwrap();
    assert_eq!(nudge(&c, 10.0, 0.0), (g.center.0 + 10.0, g.center.1));
}

#[test]
fn confined_pointer_cannot_leave_window() {
    let c = start("confine");
    let mut g = open_game(&c);
    let qh = g.q.handle();
    g.st.constraints.clone().unwrap().confine_pointer(
        &g.surface,
        &g.pointer,
        None,
        zwp_pointer_constraints_v1::Lifetime::Persistent,
        &qh,
        (),
    );
    g.surface.commit();
    until(&g.conn, &mut g.q, &mut g.st, |s| s.confined);

    // Innerhalb frei, über den Rand hinaus nicht
    assert_eq!(nudge(&c, 50.0, 0.0), (g.center.0 + 50.0, g.center.1));
    let (x, _) = nudge(&c, 500.0, 0.0);
    assert_eq!(x, g.center.0 + 50.0, "Zeiger hat das Fenster verlassen");
    until(&g.conn, &mut g.q, &mut g.st, |s| s.rel.0 == 550.0);
}

/// Super im Spiel: Startmenü und Dock sind mit der Maus erreichbar, danach hat das Spiel sie wieder
#[test]
fn start_menu_frees_the_pointer_from_a_game() {
    let launcher = PathBuf::from(env!("CARGO_BIN_EXE_nocta-compositor")).with_file_name("nocta-launcher");
    if !launcher.exists() {
        assert!(std::env::var_os("CI").is_none(), "nocta-launcher fehlt");
        eprintln!("übersprungen: erst `cargo build -p nocta-shell` ausführen");
        return;
    }
    // Groß genug, dass das Menü unten nicht schon unter dem Zeiger liegt
    let c = start_sized("lock-super", "1600x1400");
    let mut g = open_game(&c);
    let qh = g.q.handle();
    let life = zwp_pointer_constraints_v1::Lifetime::Persistent;
    g.st.constraints.clone().unwrap().lock_pointer(&g.surface, &g.pointer, None, life, &qh, ());
    g.surface.commit();
    until(&g.conn, &mut g.q, &mut g.st, |s| s.locked);
    assert_eq!(nudge(&c, 40.0, 0.0), g.center);

    let tap = || ipc(&c, serde_json::json!({"cmd": "key", "code": 125}));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        while !ok() {
            assert!(std::time::Instant::now() < end, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    tap();
    wait("Zeiger frei", &|| nudge(&c, 1.0, 0.0) != g.center);
    let at = nudge(&c, 0.0, 0.0);
    assert_eq!(nudge(&c, 30.0, 20.0), (at.0 + 30.0, at.1 + 20.0), "bleibt frei, solange das Menü offen ist");
    tap();
    wait("Spiel hält ihn wieder", &|| nudge(&c, 1.0, 0.0) == nudge(&c, 1.0, 0.0));
}

/// Alt+Tab aus dem Spiel zu einem Fenster auf dem anderen Bildschirm: Die Maus ist frei, obwohl sie
/// noch über dem Spiel steht, und das gewählte Fenster hat den Fokus. Zurück im Spiel fängt es sie
/// dort wieder, wo sie war.
#[test]
fn alt_tab_frees_the_pointer_and_coming_back_catches_it_again() {
    const ALT: u32 = 56;
    const TAB: u32 = 15;
    const ESC: u32 = 1;
    let c = start_sized("lock-alttab", "800x600,800x600");
    let key = |code: u32, state: &str| {
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "key", "code": code, "state": state}))["ok"], true);
    };
    let alt_tab = || {
        key(ALT, "press");
        key(TAB, "press");
        key(TAB, "release");
        key(ALT, "release");
    };
    let focused = || {
        let v = ipc(&c, serde_json::json!({"cmd": "windows"}));
        v["windows"].as_array().unwrap().iter().find(|w| w["focused"] == true).map(|w| (w["id"].clone(), w["x"].as_f64().unwrap()))
    };
    // Ist rund um den Punkt etwas anderes als das Weiß des Spiels zu sehen?
    let shot = c.runtime.join("shot.png");
    let cursor_seen = |(x, y): (f64, f64)| {
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot.to_str().unwrap()}))["ok"], true);
        let img = tiny_skia::Pixmap::load_png(&shot).unwrap();
        (0..12).any(|i| img.pixel(x as u32 + i / 3, y as u32 + i).is_some_and(|p| p.red() < 200))
    };
    for lock in [true, false] {
        // Das andere Fenster auf Bildschirm 2, das Spiel auf Bildschirm 1
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": 1200.0, "y": 300.0}));
        let other = open_game(&c);
        let (other_id, other_x) = focused().unwrap();
        assert!(other_x >= 800.0, "{other_x}");
        ipc(&c, serde_json::json!({"cmd": "pointer", "x": 400.0, "y": 300.0}));
        let mut g = open_game(&c);
        let (game_id, game_x) = focused().unwrap();
        assert!(game_x < 800.0, "{game_x}");
        let qh = g.q.handle();
        let (constraints, life) = (g.st.constraints.clone().unwrap(), zwp_pointer_constraints_v1::Lifetime::Persistent);
        if lock {
            constraints.lock_pointer(&g.surface, &g.pointer, None, life, &qh, ());
        } else {
            constraints.confine_pointer(&g.surface, &g.pointer, None, life, &qh, ());
        }
        g.surface.commit();
        // Das Spiel blendet den Zeiger aus
        g.pointer.set_cursor(g.st.enter_serial, None, 0, 0);
        let held = move |s: &St| if lock { s.locked } else { s.confined };
        until(&g.conn, &mut g.q, &mut g.st, held);
        g.st.rel = (0.0, 0.0);
        assert!(!cursor_seen(g.center), "im Spiel ausgeblendet");

        alt_tab();
        assert_eq!(focused().unwrap().0, other_id, "gewähltes Fenster hat den Fokus");
        until(&g.conn, &mut g.q, &mut g.st, |s| !held(s));
        // Erst noch über dem Spiel, dann bis auf den anderen Bildschirm
        let mut seen = false;
        for i in 1..=16 {
            assert_eq!(nudge(&c, 50.0, 0.0), (g.center.0 + 50.0 * i as f64, g.center.1), "frei, Schritt {i}");
            seen |= i == 1 && cursor_seen((g.center.0 + 50.0, g.center.1));
        }
        assert!(seen, "Pfeil über dem verlassenen Spiel");
        g.q.roundtrip(&mut g.st).unwrap();
        assert!(!held(&g.st) && !g.st.entered);
        assert_eq!(g.st.rel, (0.0, 0.0), "das verlassene Spiel dreht nicht mit");
        assert_eq!(focused().unwrap().0, other_id);

        alt_tab();
        assert_eq!(focused().unwrap().0, game_id);
        until(&g.conn, &mut g.q, &mut g.st, held);
        assert_eq!(nudge(&c, 0.0, 0.0), g.center, "Maus ist zurück im Spiel");
        assert_eq!(nudge(&c, 5000.0, 0.0), g.center, "und wieder gefangen");

        // Abgebrochen: im offenen Umschalter frei, danach wieder gefangen
        key(ALT, "press");
        key(TAB, "press");
        key(TAB, "release");
        until(&g.conn, &mut g.q, &mut g.st, |s| !held(s));
        key(ESC, "press");
        key(ESC, "release");
        key(ALT, "release");
        assert_eq!(focused().unwrap().0, game_id);
        until(&g.conn, &mut g.q, &mut g.st, held);
        drop((g, other));
        let end = Instant::now() + Duration::from_secs(5);
        while !ipc(&c, serde_json::json!({"cmd": "windows"}))["windows"].as_array().unwrap().is_empty() {
            assert!(Instant::now() < end, "Fenster gehen zu");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
