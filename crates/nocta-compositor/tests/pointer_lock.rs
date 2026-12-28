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
            wl_pointer::Event::Enter { .. } => st.entered = true,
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
    let w = &list["windows"][0];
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
