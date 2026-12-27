//! „Reagiert nicht“ (D-192) mit echten Programmen: eines über Wayland, eines über X11. Beide sind
//! diese Testdatei selbst, noch einmal gestartet; `SIGSTOP` lässt sie hängen.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_buffer, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{delegate_noop, Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

struct Comp {
    child: Child,
    dir: PathBuf,
}

impl Drop for Comp {
    fn drop(&mut self) {
        for pid in pids(&self.dir) {
            signal(pid, "KILL");
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start(name: &str, xwayland: bool) -> Comp {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("nocta-haengt-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", "1280x720", "--socket", "wl", "--ipc"])
        .arg(dir.join("ipc.sock"))
        .env("XDG_RUNTIME_DIR", &dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("NOCTA_XWAYLAND", if xwayland { "1" } else { "0" })
        // Still: 4 s, beschäftigt: 12 s
        .env("NOCTA_HANG", "4,12")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    out.read_line(&mut line).unwrap();
    // Weiterlesen: Neu gestartete Programme erben die Ausgabe
    std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
    Comp { child, dir }
}

fn ipc(c: &Comp, req: serde_json::Value) -> serde_json::Value {
    let mut s = std::os::unix::net::UnixStream::connect(c.dir.join("ipc.sock")).expect("IPC");
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

fn wait<T>(what: &str, secs: u64, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "{what}: nicht innerhalb von {secs} s");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn card(c: &Comp) -> Option<serde_json::Value> {
    Some(ipc(c, serde_json::json!({"cmd": "hang"}))["card"].clone()).filter(|v| !v.is_null())
}

/// Mit der Maus auf einen Knopf der Karte klicken
fn click(c: &Comp, answer: &str) {
    let v = card(c).unwrap();
    let b = v["buttons"].as_array().unwrap().iter().find(|b| b["answer"] == answer).unwrap().clone();
    ipc(c, serde_json::json!({"cmd": "pointer", "x": b["x"], "y": b["y"]}));
    for s in ["press", "release"] {
        ipc(c, serde_json::json!({"cmd": "pointer", "button": s}));
    }
}

/// Bild der Karte ablegen, wenn `NOCTA_HANG_SHOT` einen Ordner nennt
fn shot(c: &Comp, name: &str) {
    if let Some(p) = std::env::var_os("NOCTA_HANG_SHOT") {
        std::thread::sleep(Duration::from_millis(600));
        ipc(c, serde_json::json!({"cmd": "screenshot", "path": Path::new(&p).join(name).to_str().unwrap()}));
    }
}

/// Alle bisher gestarteten Programme (jedes trägt sich beim Start ein)
fn pids(dir: &Path) -> Vec<u32> {
    std::fs::read_to_string(dir.join("pids")).unwrap_or_default().lines().filter_map(|l| l.parse().ok()).collect()
}

fn signal(pid: u32, sig: &str) {
    let _ = Command::new("kill").args([&format!("-{sig}"), &pid.to_string()]).stderr(Stdio::null()).status();
}

fn gone(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |s| s.rsplit(") ").next().unwrap().starts_with('Z'))
}

/// Diese Datei als Programm starten
fn program(c: &Comp, kind: &str, title: &str) -> u32 {
    let before = pids(&c.dir).len();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", kind, "--ignored", "--nocapture"])
        .env("XDG_RUNTIME_DIR", &c.dir)
        .env("WAYLAND_DISPLAY", "wl")
        .env("HAENGT_DIR", &c.dir)
        .env("HAENGT_TITEL", title)
        .envs(ipc(c, serde_json::json!({"cmd": "version"}))["xdisplay"].as_u64().map(|d| ("DISPLAY", format!(":{d}"))))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::spawn(move || child.wait());
    wait("Programm startet", 20, || {
        let shown = ipc(c, serde_json::json!({"cmd": "windows"}))["windows"].as_array()?.iter().any(|w| w["title"] == title);
        pids(&c.dir).get(before).copied().filter(|_| shown)
    })
}

fn register(dir: &str) {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(Path::new(dir).join("pids")).unwrap();
    writeln!(f, "{}", std::process::id()).unwrap();
}

#[test]
fn hung_program_can_wait_recover_restart_and_close() {
    let c = start("wayland", false);
    let a = program(&c, "wayland_program", "Testspiel");
    // Ein gesundes Programm wird nie gemeldet, auch wenn es still dasteht
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(card(&c), None);

    signal(a, "STOP");
    let v = wait("Karte erscheint", 15, || card(&c));
    assert_eq!((v["name"].as_str(), v["pid"].as_u64(), v["showing"].as_bool()), (Some("Testspiel"), Some(a as u64), Some(true)));
    assert_eq!(v["selected"], "wait");
    assert_eq!(v["buttons"].as_array().unwrap().len(), 3);
    shot(&c, "fenster.png");
    // Meldet es sich von selbst wieder, geht die Karte weg
    signal(a, "CONT");
    wait("Karte verschwindet", 10, || card(&c).is_none().then_some(()));

    // Neu starten: der alte Prozess endet, dasselbe Programm kommt wieder
    signal(a, "STOP");
    wait("Karte erscheint wieder", 15, || card(&c));
    click(&c, "restart");
    let b = wait("Neustart", 20, || pids(&c.dir).get(1).copied());
    assert!(gone(a));
    wait("neues Fenster", 10, || {
        (ipc(&c, serde_json::json!({"cmd": "windows"}))["windows"].as_array()?.iter().filter(|w| w["title"] == "Testspiel").count() == 1)
            .then_some(())
    });

    // Warten: Karte weg, das Programm bleibt, und es wird nicht gleich wieder gefragt
    signal(b, "STOP");
    wait("Karte zum zweiten Programm", 15, || card(&c));
    click(&c, "wait");
    assert_eq!(card(&c), None);
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(card(&c), None);
    assert!(!gone(b));
    signal(b, "KILL");
    wait("Programm weg", 5, || gone(b).then_some(()));

    // Schließen
    let d = program(&c, "wayland_program", "Zweites");
    signal(d, "STOP");
    wait("Karte zum dritten Programm", 15, || card(&c));
    ipc(&c, serde_json::json!({"cmd": "hang", "answer": "close"}));
    wait("beendet", 10, || gone(d).then_some(()));
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(pids(&c.dir).len(), 3, "Schließen startet nichts neu");
}

/// Ein Programm, das rechnet statt zu antworten, bekommt mehr Zeit.
#[test]
fn busy_program_is_reported_later() {
    let c = start("laedt", false);
    program(&c, "wayland_program", "Lädt");
    std::fs::write(c.dir.join("rechnen"), "").unwrap();
    let t = Instant::now();
    wait("Karte erscheint", 30, || card(&c));
    assert!(t.elapsed() > Duration::from_secs(9), "schon nach {:?}", t.elapsed());
}

#[test]
fn hung_x11_game_is_reported_over_fullscreen() {
    let have = Command::new("sh").args(["-c", "command -v Xwayland"]).output().is_ok_and(|o| o.status.success());
    if std::env::var_os("CI").is_none() && !have {
        eprintln!("übersprungen: Xwayland fehlt");
        return;
    }
    let c = start("x11", true);
    wait("Xwayland", 15, || (ipc(&c, serde_json::json!({"cmd": "version"}))["xwm"] == true).then_some(()));
    let a = program(&c, "x11_program", "X-Spiel");
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(card(&c), None);
    signal(a, "STOP");
    let v = wait("Karte erscheint", 15, || card(&c));
    assert_eq!((v["name"].as_str(), v["pid"].as_u64()), (Some("X-Spiel"), Some(a as u64)));
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "stats"}))["fullscreen_on"].as_array().unwrap().len(), 1, "Vollbild");
    shot(&c, "vollbild.png");
    signal(a, "CONT");
    wait("Karte verschwindet", 10, || card(&c).is_none().then_some(()));
    signal(a, "STOP");
    wait("Karte erscheint wieder", 15, || card(&c));
    // Zweimal Pfeil rechts, Eingabe
    for code in [106, 106, 28] {
        ipc(&c, serde_json::json!({"cmd": "key", "code": code}));
    }
    wait("beendet", 10, || gone(a).then_some(()));
}

// ---- Die Programme ----------------------------------------------------------------------------

#[derive(Default)]
struct App {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    configured: bool,
}

impl Dispatch<wl_registry::WlRegistry, ()> for App {
    fn event(st: &mut Self, r: &wl_registry::WlRegistry, ev: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = ev {
            match interface.as_str() {
                "wl_compositor" => st.compositor = Some(r.bind(name, 4, qh, ())),
                "wl_shm" => st.shm = Some(r.bind(name, 1, qh, ())),
                "xdg_wm_base" => st.wm = Some(r.bind(name, 2, qh, ())),
                _ => {}
            }
        }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for App {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, ev: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = ev {
            wm.pong(serial);
        }
    }
}
impl Dispatch<xdg_surface::XdgSurface, ()> for App {
    fn event(st: &mut Self, s: &xdg_surface::XdgSurface, ev: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = ev {
            s.ack_configure(serial);
            st.configured = true;
        }
    }
}
delegate_noop!(App: ignore xdg_toplevel::XdgToplevel);
delegate_noop!(App: ignore wl_compositor::WlCompositor);
delegate_noop!(App: ignore wl_surface::WlSurface);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore wl_shm_pool::WlShmPool);
delegate_noop!(App: ignore wl_buffer::WlBuffer);

/// Kein Test: Wayland-Fenster, das nur Fragen beantwortet
#[test]
#[ignore = "wird von den Tests als Programm gestartet"]
fn wayland_program() {
    let Ok(dir) = std::env::var("HAENGT_DIR") else { return };
    register(&dir);
    let conn = Connection::connect_to_env().unwrap();
    let mut q = conn.new_event_queue::<App>();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = App::default();
    q.roundtrip(&mut st).unwrap();
    let surface = st.compositor.as_ref().unwrap().create_surface(&qh, ());
    let xdg = st.wm.as_ref().unwrap().get_xdg_surface(&surface, &qh, ());
    let top = xdg.get_toplevel(&qh, ());
    top.set_title(std::env::var("HAENGT_TITEL").unwrap());
    surface.commit();
    while !st.configured {
        q.blocking_dispatch(&mut st).unwrap();
    }
    let (w, h) = (900, 500);
    let path = Path::new(&dir).join(format!("bild-{}", std::process::id()));
    std::fs::write(&path, vec![0x60u8; w * h * 4]).unwrap();
    let file = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
    let pool = st.shm.as_ref().unwrap().create_pool(file.as_fd(), (w * h * 4) as i32, &qh, ());
    let buf = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Xrgb8888, &qh, ());
    surface.attach(Some(&buf), 0, 0);
    surface.damage(0, 0, w as i32, h as i32);
    surface.commit();
    // Endet mit der Verbindung zum Compositor
    while q.blocking_dispatch(&mut st).is_ok() {
        while Path::new(&dir).join("rechnen").exists() {
            std::hint::spin_loop();
        }
    }
}

/// Kein Test: X11-Fenster, das `_NET_WM_PING` beantwortet
#[test]
#[ignore = "wird von den Tests als Programm gestartet"]
fn x11_program() {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::*;
    use x11rb::protocol::Event;
    use x11rb::wrapper::ConnectionExt as _;
    let Ok(dir) = std::env::var("HAENGT_DIR") else { return };
    register(&dir);
    let (conn, screen) = x11rb::connect(None).unwrap();
    let root = conn.setup().roots[screen].root;
    let atom = |n: &str| conn.intern_atom(false, n.as_bytes()).unwrap().reply().unwrap().atom;
    let (protocols, ping) = (atom("WM_PROTOCOLS"), atom("_NET_WM_PING"));
    let id = conn.generate_id().unwrap();
    let aux = CreateWindowAux::new().background_pixel(0x406080);
    conn.create_window(0, id, root, 0, 0, 1280, 720, 0, WindowClass::INPUT_OUTPUT, 0, &aux).unwrap();
    // Randlos in Bildschirmgröße wie ein Spiel
    let motif = atom("_MOTIF_WM_HINTS");
    conn.change_property32(PropMode::REPLACE, id, motif, motif, &[2, 0, 0, 0, 0]).unwrap();
    let title = std::env::var("HAENGT_TITEL").unwrap();
    conn.change_property8(PropMode::REPLACE, id, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes()).unwrap();
    conn.change_property32(PropMode::REPLACE, id, protocols, AtomEnum::ATOM, &[ping]).unwrap();
    // Falsche Nummer wie aus einem Container: Nocta darf sich nicht darauf verlassen
    conn.change_property32(PropMode::REPLACE, id, atom("_NET_WM_PID"), AtomEnum::CARDINAL, &[2]).unwrap();
    conn.map_window(id).unwrap();
    conn.flush().unwrap();
    while let Ok(ev) = conn.wait_for_event() {
        if let Event::ClientMessage(mut m) = ev {
            if m.type_ == protocols && m.data.as_data32()[0] == ping {
                m.window = root;
                conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, m).unwrap();
                conn.flush().unwrap();
            }
        }
    }
}
