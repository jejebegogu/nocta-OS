//! Ende-zu-Ende-Test für ext-session-lock-v1: Sperren zeigt nur die Lock-Surface, ein toter
//! Sperr-Client lässt die Sitzung gesperrt (Schwarz), ein neuer Client kann entsperren.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_buffer, wl_compositor, wl_output, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::ext::session_lock::v1::client::{ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1};

struct Comp {
    child: Child,
    dir: std::path::PathBuf,
}
impl Drop for Comp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if std::env::var("KEEP").is_err() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn ipc(c: &Comp, req: serde_json::Value) -> serde_json::Value {
    let mut s = UnixStream::connect(c.dir.join("ipc.sock")).unwrap();
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[derive(Default)]
struct St {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    output: Option<wl_output::WlOutput>,
    manager: Option<ext_session_lock_manager_v1::ExtSessionLockManagerV1>,
    configured: Option<(u32, u32)>,
    locked: bool,
    finished: bool,
}

impl Dispatch<wl_registry::WlRegistry, ()> for St {
    fn event(st: &mut Self, r: &wl_registry::WlRegistry, ev: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = ev {
            match interface.as_str() {
                "wl_compositor" => st.compositor = Some(r.bind(name, 4, qh, ())),
                "wl_shm" => st.shm = Some(r.bind(name, 1, qh, ())),
                "wl_output" => st.output = Some(r.bind(name, 1, qh, ())),
                "ext_session_lock_manager_v1" => st.manager = Some(r.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}
impl Dispatch<ext_session_lock_v1::ExtSessionLockV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &ext_session_lock_v1::ExtSessionLockV1,
        ev: ext_session_lock_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            ext_session_lock_v1::Event::Locked => st.locked = true,
            ext_session_lock_v1::Event::Finished => st.finished = true,
            _ => {}
        }
    }
}
impl Dispatch<ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, ()> for St {
    fn event(
        st: &mut Self,
        s: &ext_session_lock_surface_v1::ExtSessionLockSurfaceV1,
        ev: ext_session_lock_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure { serial, width, height } = ev {
            s.ack_configure(serial);
            st.configured = Some((width, height));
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
    wl_output::WlOutput,
    ext_session_lock_manager_v1::ExtSessionLockManagerV1
);

struct LockClient {
    conn: Connection,
    q: EventQueue<St>,
    st: St,
    lock: ext_session_lock_v1::ExtSessionLockV1,
}

fn wait(cl: &mut LockClient, what: &str, cond: impl Fn(&St) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cond(&cl.st) {
        assert!(Instant::now() < deadline, "Zeitüberschreitung: {what}");
        cl.q.roundtrip(&mut cl.st).unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Verbindet, sperrt und zeigt eine einfarbige Lock-Surface (ARGB).
fn lock_with_color(dir: &std::path::Path, argb: u32) -> LockClient {
    let conn = Connection::from_socket(UnixStream::connect(dir.join("wl-lock")).unwrap()).unwrap();
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = St::default();
    q.roundtrip(&mut st).unwrap();
    let manager = st.manager.clone().expect("ext_session_lock_manager_v1 angeboten");
    let lock = manager.lock(&qh, ());
    let surface = st.compositor.clone().unwrap().create_surface(&qh, ());
    let _ls = lock.get_lock_surface(&surface, st.output.as_ref().unwrap(), &qh, ());
    let mut cl = LockClient { conn, q, st, lock };
    wait(&mut cl, "configure", |s| s.configured.is_some());
    let (w, h) = cl.st.configured.unwrap();
    assert_eq!((w, h), (800, 600), "Lock-Surface muss den ganzen Ausgang bekommen");
    let path = dir.join(format!("lock-shm-{argb:x}"));
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let px: Vec<u8> = (0..w * h).flat_map(|_| argb.to_le_bytes()).collect();
    (&file).write_all(&px).unwrap();
    let qh = cl.q.handle();
    let pool = cl.st.shm.clone().unwrap().create_pool(file.as_fd(), (w * h * 4) as i32, &qh, ());
    let buf = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, &qh, ());
    surface.attach(Some(&buf), 0, 0);
    surface.damage_buffer(0, 0, w as i32, h as i32);
    surface.commit();
    // Sync: Commit ist verarbeitet (`locked` darf schon vor dem ersten Buffer kommen – Schwarzbild)
    cl.q.roundtrip(&mut cl.st).unwrap();
    wait(&mut cl, "locked", |s| s.locked);
    cl
}

fn shot(c: &Comp, name: &str) -> Vec<u8> {
    let p = c.dir.join(name);
    assert_eq!(ipc(c, serde_json::json!({"cmd": "screenshot", "path": p}))["ok"], true);
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&p).unwrap()));
    let mut r = dec.read_info().unwrap();
    let mut img = vec![0; r.output_buffer_size()];
    r.next_frame(&mut img).unwrap();
    img
}
fn at(img: &[u8], x: usize, y: usize) -> [u8; 4] {
    img[(y * 800 + x) * 4..(y * 800 + x) * 4 + 4].try_into().unwrap()
}

#[test]
fn lock_shows_only_lock_surface_survives_client_death_and_unlocks() {
    let dir = std::env::temp_dir().join(format!("nocta-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", "800x600", "--socket", "wl-lock", "--ipc"])
        .arg(dir.join("ipc.sock"))
        .env("XDG_RUNTIME_DIR", &dir)
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let c = Comp { child, dir: dir.clone() };

    let before = shot(&c, "vorher.png");
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "lock_state"}))["locked"], false);

    // 1. Sperren: überall nur die rote Lock-Surface
    let a = lock_with_color(&dir, 0xFFC00000);
    let st = ipc(&c, serde_json::json!({"cmd": "lock_state"}));
    assert_eq!((st["locked"].as_bool(), st["confirmed"].as_bool(), st["surfaces"].as_u64()), (Some(true), Some(true), Some(1)), "{st}");
    let img = shot(&c, "gesperrt.png");
    for (x, y) in [(5, 5), (400, 300), (795, 595)] {
        assert_eq!(at(&img, x, y), [0xC0, 0, 0, 255], "nur Lock-Surface bei {x},{y}");
    }
    // Shell-Kürzel/IPC-Wiederherstellen wirken nicht
    assert_eq!(ipc(&c, serde_json::json!({"cmd": "restore"}))["ok"], false);

    // 2. Sperr-Client stirbt: bleibt gesperrt, Schwarz
    drop(a);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let st = ipc(&c, serde_json::json!({"cmd": "lock_state"}));
        if st["surfaces"] == 0 {
            assert_eq!(st["locked"], true, "nach Absturz muss gesperrt bleiben");
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let img = shot(&c, "tot.png");
    assert_eq!(at(&img, 400, 300), [0, 0, 0, 255], "ohne Lock-Client: schwarz, nichts vom Desktop");

    // 3. Neuer Sperr-Client übernimmt und entsperrt
    let mut b = lock_with_color(&dir, 0xFF0000C0);
    assert_eq!(at(&shot(&c, "neu.png"), 400, 300), [0, 0, 0xC0, 255]);
    b.lock.unlock_and_destroy();
    b.conn.flush().unwrap();
    b.q.roundtrip(&mut b.st).unwrap();
    assert!(!b.st.finished);
    let deadline = Instant::now() + Duration::from_secs(5);
    while ipc(&c, serde_json::json!({"cmd": "lock_state"}))["locked"] == true {
        assert!(Instant::now() < deadline, "Entsperren wirkt nicht");
        std::thread::sleep(Duration::from_millis(20));
    }
    let img = shot(&c, "danach.png");
    assert_eq!(at(&img, 400, 300), at(&before, 400, 300), "Desktop wieder sichtbar");
}
