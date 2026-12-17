//! Ende-zu-Ende-Test für wlr-layer-shell: eine Systemleiste (oben, exklusive Zone) wird
//! eingeordnet, gerendert und beim Maximieren von Fenstern berücksichtigt.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_buffer, wl_callback, wl_compositor, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};

const PANEL_H: u32 = 30;

struct Comp {
    child: Child,
    dir: std::path::PathBuf,
}
impl Drop for Comp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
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
    layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
    configured: Option<(u32, u32)>,
    frame: bool,
}

impl Dispatch<wl_registry::WlRegistry, ()> for St {
    fn event(st: &mut Self, r: &wl_registry::WlRegistry, ev: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = ev {
            match interface.as_str() {
                "wl_compositor" => st.compositor = Some(r.bind(name, 4, qh, ())),
                "wl_shm" => st.shm = Some(r.bind(name, 1, qh, ())),
                "zwlr_layer_shell_v1" => st.layer_shell = Some(r.bind(name, 4, qh, ())),
                _ => {}
            }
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
        if let zwlr_layer_surface_v1::Event::Configure { serial, width, height } = ev {
            s.ack_configure(serial);
            st.configured = Some((width, height));
        }
    }
}
impl Dispatch<wl_callback::WlCallback, ()> for St {
    fn event(st: &mut Self, _: &wl_callback::WlCallback, _: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        st.frame = true;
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
    zwlr_layer_shell_v1::ZwlrLayerShellV1
);

#[test]
fn panel_reserves_exclusive_zone_and_is_rendered() {
    let dir = std::env::temp_dir().join(format!("nocta-layer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", "800x600", "--socket", "wl-layer", "--ipc"])
        .arg(dir.join("ipc.sock"))
        .env("XDG_RUNTIME_DIR", &dir)
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let c = Comp { child, dir: dir.clone() };

    let conn = Connection::from_socket(UnixStream::connect(dir.join("wl-layer")).unwrap()).unwrap();
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    conn.display().get_registry(&qh, ());
    let mut st = St::default();
    q.roundtrip(&mut st).unwrap();
    let shell = st.layer_shell.clone().expect("zwlr_layer_shell_v1 angeboten");
    let surface = st.compositor.clone().unwrap().create_surface(&qh, ());
    let layer = shell.get_layer_surface(&surface, None, zwlr_layer_shell_v1::Layer::Top, "nocta-panel".into(), &qh, ());
    use zwlr_layer_surface_v1::Anchor;
    layer.set_anchor(Anchor::Top | Anchor::Left | Anchor::Right);
    layer.set_size(0, PANEL_H);
    layer.set_exclusive_zone(PANEL_H as i32);
    surface.commit();
    let deadline = Instant::now() + Duration::from_secs(5);
    while st.configured.is_none() {
        assert!(Instant::now() < deadline);
        q.roundtrip(&mut st).unwrap();
    }
    let (w, h) = st.configured.unwrap();
    assert_eq!((w, h), (800, PANEL_H), "Leiste muss volle Breite erhalten");

    // Grüne Leiste zeichnen
    let path = dir.join("panel-shm");
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let px: Vec<u8> = (0..w * h).flat_map(|_| 0xFF00C000u32.to_le_bytes()).collect();
    (&file).write_all(&px).unwrap();
    let pool = st.shm.clone().unwrap().create_pool(file.as_fd(), (w * h * 4) as i32, &qh, ());
    let buf = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, &qh, ());
    surface.attach(Some(&buf), 0, 0);
    surface.damage_buffer(0, 0, w as i32, h as i32);
    surface.frame(&qh, ());
    surface.commit();
    while !st.frame {
        assert!(Instant::now() < deadline, "kein Frame für die Leiste");
        q.roundtrip(&mut st).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }

    let layers = ipc(&c, serde_json::json!({"cmd": "layers"}));
    let l = &layers["layers"][0];
    assert_eq!(l["namespace"], "nocta-panel");
    assert_eq!((l["y"].as_i64(), l["height"].as_i64()), (Some(0), Some(PANEL_H as i64)));

    let outs = ipc(&c, serde_json::json!({"cmd": "outputs"}));
    let u = &outs["outputs"][0]["usable"];
    assert_eq!((u["y"].as_i64(), u["height"].as_i64()), (Some(PANEL_H as i64), Some(600 - PANEL_H as i64)), "{outs}");

    // Shell-Flächen blenden beim ersten Erscheinen ~300 ms ein; danach muss die Leiste
    // deckend dastehen.
    let shot = dir.join("s.png");
    let grab = || {
        assert_eq!(ipc(&c, serde_json::json!({"cmd": "screenshot", "path": shot}))["ok"], true);
        let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&shot).unwrap()));
        let mut r = dec.read_info().unwrap();
        let mut img = vec![0; r.output_buffer_size()];
        r.next_frame(&mut img).unwrap();
        img
    };
    let mut img = grab();
    for _ in 0..40 {
        if img[(10 * 800 + 400) * 4..(10 * 800 + 400) * 4 + 4] == [0, 0xC0, 0, 255] {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        img = grab();
    }
    let at = |x: usize, y: usize| &img[(y * 800 + x) * 4..(y * 800 + x) * 4 + 4];
    assert_eq!(at(400, 10), &[0, 0xC0, 0, 255], "Leiste sichtbar");
    assert_ne!(at(400, 40), &[0, 0xC0, 0, 255], "unterhalb der Leiste Desktop");
}
