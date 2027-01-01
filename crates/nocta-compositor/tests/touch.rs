//! Touch, Drehung, Stift und Bildschirmtastatur (D-101) gegen den headless-Compositor. Finger,
//! Stift, Umklapp-Schalter und Lage kommen über die Test-IPC, die Gegenseite ist ein echter
//! Wayland-Client, der aufschreibt, was bei ihm ankommt.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface, wl_touch,
};
use wayland_client::{event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::session_lock::v1::client::{ext_session_lock_manager_v1, ext_session_lock_surface_v1, ext_session_lock_v1};
use wayland_protocols::wp::tablet::zv2::client::{
    zwp_tablet_manager_v2, zwp_tablet_pad_v2, zwp_tablet_seat_v2, zwp_tablet_tool_v2, zwp_tablet_v2,
};
use wayland_protocols::wp::text_input::zv3::client::{zwp_text_input_manager_v3, zwp_text_input_v3};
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
    start_env(name, &[])
}

fn start_env(name: &str, envs: &[(&str, &Path)]) -> Compositor {
    start_sized(name, "1200x800", envs)
}

fn start_sized(name: &str, size: &str, envs: &[(&str, &Path)]) -> Compositor {
    let runtime = std::env::temp_dir().join(format!("nocta-touch-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let ipc = runtime.join("ipc.sock");
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", size, "--socket", "wl", "--ipc"])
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

fn ipc(c: &Compositor, req: Value) -> Value {
    let mut s = UnixStream::connect(&c.ipc).expect("IPC-Verbindung");
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).unwrap();
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["ok"], true, "{req} -> {v}");
    v
}

fn finger(c: &Compositor, id: u32, action: &str, x: f64, y: f64) -> Value {
    ipc(c, json!({"cmd": "touch", "id": id, "action": action, "x": x, "y": y}))
}
fn tap(c: &Compositor, x: f64, y: f64) {
    finger(c, 0, "down", x, y);
    finger(c, 0, "up", x, y);
}

/// Was ein Client anfordert
#[derive(Default, Clone, Copy)]
struct Wants {
    touch: bool,
    pen: bool,
    text: bool,
    /// Beim ersten Antippen per Touch um das Verschieben bitten (eigene Titelleiste)
    move_on_touch: bool,
}

#[derive(Default)]
struct St {
    wants: Wants,
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    output: Option<wl_output::WlOutput>,
    lock: Option<ext_session_lock_manager_v1::ExtSessionLockManagerV1>,
    tablet: Option<zwp_tablet_manager_v2::ZwpTabletManagerV2>,
    text_manager: Option<zwp_text_input_manager_v3::ZwpTextInputManagerV3>,
    text: Option<zwp_text_input_v3::ZwpTextInputV3>,
    toplevel: Option<xdg_toplevel::XdgToplevel>,
    has_touch: bool,
    has_pointer: bool,
    has_keyboard: bool,
    configured: bool,
    size: (i32, i32),
    globals: Vec<String>,
    text_entered: bool,
    log: Vec<String>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for St {
    fn event(st: &mut Self, r: &wl_registry::WlRegistry, ev: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = ev {
            match interface.as_str() {
                "wl_compositor" => st.compositor = Some(r.bind(name, 4, qh, ())),
                "wl_shm" => st.shm = Some(r.bind(name, 1, qh, ())),
                "xdg_wm_base" => st.wm = Some(r.bind(name, 2, qh, ())),
                "wl_seat" => st.seat = Some(r.bind(name, 5, qh, ())),
                "wl_output" => st.output = Some(r.bind(name, 1, qh, ())),
                "ext_session_lock_manager_v1" => st.lock = Some(r.bind(name, 1, qh, ())),
                "zwp_tablet_manager_v2" if st.wants.pen => st.tablet = Some(r.bind(name, 1, qh, ())),
                "zwp_text_input_manager_v3" if st.wants.text => st.text_manager = Some(r.bind(name, 1, qh, ())),
                _ => {}
            }
            st.globals.push(interface);
        }
    }
}
impl Dispatch<wl_seat::WlSeat, ()> for St {
    fn event(st: &mut Self, s: &wl_seat::WlSeat, ev: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = ev {
            if c.contains(wl_seat::Capability::Pointer) && !std::mem::replace(&mut st.has_pointer, true) {
                s.get_pointer(qh, ());
            }
            if c.contains(wl_seat::Capability::Keyboard) && !std::mem::replace(&mut st.has_keyboard, true) {
                s.get_keyboard(qh, ());
            }
            if c.contains(wl_seat::Capability::Touch) && !std::mem::replace(&mut st.has_touch, true) && st.wants.touch {
                s.get_touch(qh, ());
            }
        }
    }
}
impl Dispatch<wl_pointer::WlPointer, ()> for St {
    fn event(st: &mut Self, _: &wl_pointer::WlPointer, ev: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_pointer::Event::Enter { surface_x, surface_y, .. } => st.log.push(format!("enter {surface_x:.0},{surface_y:.0}")),
            wl_pointer::Event::Leave { .. } => st.log.push("leave".into()),
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => st.log.push(format!("motion {surface_x:.0},{surface_y:.0}")),
            wl_pointer::Event::Button { button, state: WEnum::Value(s), .. } => st.log.push(format!("button {button:#x} {s:?}")),
            wl_pointer::Event::Axis { value, .. } => st.log.push(format!("axis {value:.0}")),
            wl_pointer::Event::AxisStop { .. } => st.log.push("axisstop".into()),
            _ => {}
        }
    }
}
impl Dispatch<wl_keyboard::WlKeyboard, ()> for St {
    fn event(st: &mut Self, _: &wl_keyboard::WlKeyboard, ev: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_keyboard::Event::Key { key, state: WEnum::Value(s), .. } => st.log.push(format!("key {key} {s:?}")),
            wl_keyboard::Event::Modifiers { mods_depressed, .. } => st.log.push(format!("mods {mods_depressed}")),
            _ => {}
        }
    }
}
impl Dispatch<wl_touch::WlTouch, ()> for St {
    fn event(st: &mut Self, _: &wl_touch::WlTouch, ev: wl_touch::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match ev {
            wl_touch::Event::Down { serial, id, x, y, .. } => {
                st.log.push(format!("down{id} {x:.0},{y:.0}"));
                if st.wants.move_on_touch {
                    st.toplevel.as_ref().unwrap()._move(st.seat.as_ref().unwrap(), serial);
                }
            }
            wl_touch::Event::Motion { id, x, y, .. } => st.log.push(format!("move{id} {x:.0},{y:.0}")),
            wl_touch::Event::Up { id, .. } => st.log.push(format!("up{id}")),
            wl_touch::Event::Cancel => st.log.push("cancel".into()),
            _ => {}
        }
    }
}
impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for St {
    fn event(
        st: &mut Self,
        _: &zwp_text_input_v3::ZwpTextInputV3,
        ev: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            zwp_text_input_v3::Event::Enter { .. } => st.text_entered = true,
            zwp_text_input_v3::Event::Leave { .. } => st.text_entered = false,
            _ => {}
        }
    }
}
impl Dispatch<zwp_tablet_seat_v2::ZwpTabletSeatV2, ()> for St {
    fn event(
        _: &mut Self,
        _: &zwp_tablet_seat_v2::ZwpTabletSeatV2,
        _: zwp_tablet_seat_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
    event_created_child!(St, zwp_tablet_seat_v2::ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (zwp_tablet_v2::ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (zwp_tablet_tool_v2::ZwpTabletToolV2, ()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (zwp_tablet_pad_v2::ZwpTabletPadV2, ()),
    ]);
}
impl Dispatch<zwp_tablet_tool_v2::ZwpTabletToolV2, ()> for St {
    fn event(
        st: &mut Self,
        tool: &zwp_tablet_tool_v2::ZwpTabletToolV2,
        ev: zwp_tablet_tool_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_tablet_tool_v2::Event as E;
        match ev {
            E::ProximityIn { serial, .. } => {
                st.log.push("pen-in".into());
                // Wie Penumbra: zeigt selbst, wo der Stift ist
                tool.set_cursor(serial, None, 0, 0);
            }
            E::ProximityOut => st.log.push("pen-out".into()),
            E::Down { .. } => st.log.push("pen-down".into()),
            E::Up => st.log.push("pen-up".into()),
            E::Motion { x, y } => st.log.push(format!("pen {x:.0},{y:.0}")),
            E::Pressure { pressure } => st.log.push(format!("pressure {pressure}")),
            _ => {}
        }
    }
}
impl Dispatch<xdg_wm_base::XdgWmBase, ()> for St {
    fn event(_: &mut Self, w: &xdg_wm_base::XdgWmBase, ev: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = ev {
            w.pong(serial);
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
        match ev {
            xdg_toplevel::Event::Configure { width, height, .. } => st.size = (width, height),
            xdg_toplevel::Event::Close => st.log.push("close".into()),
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
            st.size = (width as i32, height as i32);
            st.configured = true;
        }
    }
}
macro_rules! ignore {
    ($($t:ty),* $(,)?) => {$(
        impl Dispatch<$t, ()> for St {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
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
    ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    ext_session_lock_v1::ExtSessionLockV1,
    zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    zwp_tablet_manager_v2::ZwpTabletManagerV2,
    zwp_tablet_v2::ZwpTabletV2,
    zwp_tablet_pad_v2::ZwpTabletPadV2,
);

struct App {
    conn: Connection,
    q: EventQueue<St>,
    st: St,
    surface: wl_surface::WlSurface,
    runtime: PathBuf,
}

impl App {
    fn connect(c: &Compositor, wants: Wants) -> App {
        let conn = Connection::from_socket(UnixStream::connect(c.runtime.join("wl")).unwrap()).unwrap();
        let mut q = conn.new_event_queue();
        let qh = q.handle();
        conn.display().get_registry(&qh, ());
        let mut st = St { wants, ..Default::default() };
        q.roundtrip(&mut st).unwrap();
        q.roundtrip(&mut st).unwrap(); // Fähigkeiten des Seats
        let surface = st.compositor.clone().unwrap().create_surface(&qh, ());
        if let (Some(m), Some(s)) = (&st.text_manager, &st.seat) {
            st.text = Some(m.get_text_input(s, &qh, ()));
        }
        if let (Some(m), Some(s)) = (&st.tablet, &st.seat) {
            m.get_tablet_seat(s, &qh, ());
        }
        App { conn, q, st, surface, runtime: c.runtime.clone() }
    }

    fn open(c: &Compositor, title: &str, app_id: &str, size: (i32, i32), wants: Wants) -> App {
        let mut a = App::connect(c, wants);
        let qh = a.q.handle();
        let t = a.st.wm.clone().unwrap().get_xdg_surface(&a.surface, &qh, ()).get_toplevel(&qh, ());
        t.set_title(title.into());
        t.set_app_id(app_id.into());
        a.st.toplevel = Some(t);
        a.surface.commit();
        a.until("configure", |s| s.configured);
        a.draw(size);
        // Öffnen-Animation: Fenster steht sofort an seinem Platz, nur das Bild blendet ein
        a.st.log.clear();
        a
    }

    /// Sitzung sperren, Sperrfläche zeigen
    fn lock(c: &Compositor) -> App {
        let mut a = App::connect(c, Wants::default());
        let qh = a.q.handle();
        let l = a.st.lock.clone().unwrap().lock(&qh, ());
        l.get_lock_surface(&a.surface, a.st.output.as_ref().unwrap(), &qh, ());
        a.until("configure", |s| s.configured);
        let size = a.st.size;
        a.draw(size);
        a.st.log.clear();
        a
    }

    fn draw(&mut self, (w, h): (i32, i32)) {
        let path = self.runtime.join(format!("shm-{}", self.surface.id().protocol_id()));
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        (&file).write_all(&[0xFF, 0x40, 0x20, 0xFF].repeat((w * h) as usize)).unwrap();
        let qh = self.q.handle();
        let pool = self.st.shm.clone().unwrap().create_pool(file.as_fd(), w * h * 4, &qh, ());
        let buf = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, &qh, ());
        self.surface.attach(Some(&buf), 0, 0);
        self.surface.damage_buffer(0, 0, w, h);
        self.surface.commit();
        self.sync();
    }

    fn sync(&mut self) {
        self.q.roundtrip(&mut self.st).unwrap();
        self.conn.flush().unwrap();
    }

    fn until(&mut self, what: &str, cond: impl Fn(&St) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !cond(&self.st) {
            assert!(Instant::now() < deadline, "Zeitüberschreitung: {what}; Größe {:?}, Protokoll {:?}", self.st.size, self.st.log);
            self.sync();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Bisherige Ereignisse abholen
    fn take(&mut self) -> Vec<String> {
        self.sync();
        std::mem::take(&mut self.st.log)
    }

    fn text_field(&mut self, on: bool, cursor: (i32, i32)) {
        let t = self.st.text.clone().expect("text-input angeboten");
        if on {
            t.enable();
            t.set_cursor_rectangle(cursor.0, cursor.1, 2, 20);
        } else {
            t.disable();
        }
        t.commit();
        self.sync();
    }
}

fn window(c: &Compositor, title: &str) -> (f64, f64) {
    let w = ipc(c, json!({"cmd": "windows"}));
    let w = w["windows"].as_array().unwrap().iter().find(|w| w["title"] == title).unwrap_or_else(|| panic!("{title} fehlt: {w}"));
    (w["x"].as_f64().unwrap(), w["y"].as_f64().unwrap())
}

fn wait_ipc(c: &Compositor, req: Value, what: &str, cond: impl Fn(&Value) -> bool) -> Value {
    wait_ipc_for(c, 5, req, what, cond)
}

fn wait_ipc_for(c: &Compositor, secs: u64, req: Value, what: &str, cond: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let v = ipc(c, req.clone());
        if cond(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "Zeitüberschreitung: {what}: {v}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn wait_osk(c: &Compositor, visible: bool) -> Value {
    wait_ipc(c, json!({"cmd": "osk"}), &format!("Tastatur sichtbar={visible}"), |v| v["visible"] == visible)
}

fn press_key(c: &Compositor, code: u64) {
    let o = ipc(c, json!({"cmd": "osk"}));
    let k = o["keys"].as_array().unwrap().iter().find(|k| k["code"] == code).unwrap_or_else(|| panic!("Taste {code}: {o}")).clone();
    tap(c, k["x"].as_f64().unwrap(), k["y"].as_f64().unwrap());
}

fn press_finger_two(c: &Compositor, code: u64) {
    let o = ipc(c, json!({"cmd": "osk"}));
    let k = o["keys"].as_array().unwrap().iter().find(|k| k["code"] == code).unwrap().clone();
    finger(c, 1, "down", k["x"].as_f64().unwrap(), k["y"].as_f64().unwrap());
    finger(c, 1, "up", 0.0, 0.0);
}

const PLAIN: Wants = Wants { touch: false, pen: false, text: false, move_on_touch: false };
const LEFT_CLICK: [&str; 2] = ["button 0x110 Pressed", "button 0x110 Released"];

fn buttons(log: &[String]) -> Vec<&str> {
    log.iter().filter(|l| l.starts_with("button")).map(String::as_str).collect()
}

/// Rechner ohne Touchscreen: Apps bekommen weder Touch noch Texteingabe noch Stift angeboten
#[test]
fn without_touchscreen_nothing_changes_for_apps() {
    let c = start("none");
    let a = App::open(&c, "A", "test", (300, 200), PLAIN);
    assert!(!a.st.has_touch);
    for g in ["zwp_text_input_manager_v3", "zwp_tablet_manager_v2"] {
        assert!(!a.st.globals.iter().any(|x| x == g), "{g}");
    }
    let o = ipc(&c, json!({"cmd": "osk"}));
    assert_eq!((o["visible"].as_bool(), o["button"].is_null()), (Some(false), true), "{o}");
}

#[test]
fn app_without_touch_gets_mouse_events() {
    // Sehr lange Haltezeit (40 s): Auf einem ausgelasteten Rechner liegen zwischen Aufsetzen und
    // Bewegen auch einmal zwei Sekunden, und aus dem Ziehen wird zu Recht ein Rechtsklick
    let c = start_env("mouse", &[("NOCTA_ANIM_SLOW", Path::new("100"))]);
    let mut a = App::open(&c, "A", "test", (300, 200), PLAIN);
    let (x, y) = window(&c, "A");
    // Tippen = Klick an der Stelle, danach schwebt nichts mehr über dem Fenster
    tap(&c, x + 50.0, y + 60.0);
    let log = a.take();
    assert_eq!(log[0], "enter 50,60", "{log:?}");
    assert_eq!(buttons(&log), LEFT_CLICK, "{log:?}");
    assert_eq!(log.last().unwrap(), "leave", "{log:?}");
    // Ziehen: gedrückt an der Startstelle, dann Bewegung
    finger(&c, 0, "down", x + 50.0, y + 60.0);
    finger(&c, 0, "move", x + 53.0, y + 60.0); // Zittern zählt noch nicht
    let log = a.take();
    assert!(buttons(&log).is_empty(), "{log:?}");
    finger(&c, 0, "move", x + 90.0, y + 100.0);
    finger(&c, 0, "up", x + 90.0, y + 100.0);
    let log = a.take();
    let press = log.iter().position(|l| l == LEFT_CLICK[0]).unwrap();
    assert_eq!(log[press + 1], "motion 90,100", "{log:?}");
    assert_eq!(buttons(&log), LEFT_CLICK);
    // Zweiter Finger stört den ersten nicht
    finger(&c, 0, "down", x + 50.0, y + 60.0);
    finger(&c, 1, "down", x + 150.0, y + 60.0);
    finger(&c, 1, "up", x + 150.0, y + 60.0);
    assert!(buttons(&a.take()).is_empty());
    finger(&c, 0, "up", x + 50.0, y + 60.0);
    assert_eq!(buttons(&a.take()), LEFT_CLICK);
}

#[test]
fn long_press_is_a_right_click() {
    let c = start("hold");
    let mut a = App::open(&c, "A", "test", (300, 200), PLAIN);
    let (x, y) = window(&c, "A");
    // Lange drücken = Rechtsklick, das Loslassen klickt nicht noch einmal links
    finger(&c, 0, "down", x + 50.0, y + 60.0);
    a.until("Rechtsklick", |s| s.log.iter().any(|l| l == "button 0x111 Released"));
    finger(&c, 0, "up", x + 50.0, y + 60.0);
    assert_eq!(buttons(&a.take()), ["button 0x111 Pressed", "button 0x111 Released"]);
}

#[test]
fn swipe_scrolls_the_terminal() {
    let c = start("scroll");
    let mut a = App::open(&c, "T", "nocta-terminal", (400, 300), PLAIN);
    let (x, y) = window(&c, "T");
    finger(&c, 0, "down", x + 100.0, y + 200.0);
    finger(&c, 0, "move", x + 100.0, y + 170.0);
    finger(&c, 0, "move", x + 100.0, y + 150.0);
    finger(&c, 0, "up", x + 100.0, y + 150.0);
    let log = a.take();
    // Finger nach oben = Inhalt folgt nach oben = Bildlauf nach unten
    assert!(log.contains(&"axis 30".into()) && log.contains(&"axis 20".into()) && log.contains(&"axisstop".into()), "{log:?}");
    assert!(buttons(&log).is_empty(), "{log:?}");
}

#[test]
fn touch_app_gets_real_multitouch() {
    let c = start("native");
    let mut a = App::open(&c, "A", "test", (300, 200), Wants { touch: true, ..PLAIN });
    // Der Touchscreen taucht erst nach dem Start der App auf
    let (x, y) = window(&c, "A");
    tap(&c, 5.0, 700.0);
    a.until("Touch-Fähigkeit", |s| s.has_touch);
    a.take();
    finger(&c, 0, "down", x + 10.0, y + 20.0);
    finger(&c, 1, "down", x + 200.0, y + 100.0);
    finger(&c, 1, "move", x + 220.0, y + 110.0);
    // Außerhalb des Fensters gehört der Finger weiter der App
    finger(&c, 0, "move", x - 30.0, y + 20.0);
    finger(&c, 0, "up", 0.0, 0.0);
    finger(&c, 1, "up", 0.0, 0.0);
    let log = a.take();
    let touch: Vec<_> = log.iter().filter(|l| !l.starts_with("mods")).collect();
    assert_eq!(touch, ["down0 10,20", "down1 200,100", "move1 220,110", "move0 -30,20", "up0", "up1"], "{log:?}");
}

#[test]
fn window_moves_by_titlebar_and_by_touch_app() {
    let c = start("drag");
    let _a = App::open(&c, "A", "test", (300, 200), PLAIN);
    let (x, y) = window(&c, "A");
    finger(&c, 0, "down", x + 100.0, y - 15.0);
    finger(&c, 0, "move", x + 130.0, y + 5.0);
    finger(&c, 0, "move", x + 160.0, y + 25.0);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(window(&c, "A"), (x + 60.0, y + 40.0), "Titelleiste ziehen");

    // App mit eigener Titelleiste bittet nach dem Aufsetzen um das Verschieben
    let mut b = App::open(&c, "B", "test", (300, 200), Wants { touch: true, move_on_touch: true, ..PLAIN });
    let (x, y) = window(&c, "B");
    finger(&c, 0, "down", x + 100.0, y + 15.0);
    b.sync(); // verarbeitet `down`, schickt `move`
    b.sync();
    finger(&c, 0, "move", x + 120.0, y + 35.0);
    finger(&c, 0, "move", x + 150.0, y + 65.0);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(window(&c, "B"), (x + 50.0, y + 50.0), "App-Titelleiste ziehen");
    let log = b.take();
    assert!(log.contains(&"cancel".into()) && buttons(&log).is_empty(), "{log:?}");
    // Danach ist nichts hängen geblieben
    finger(&c, 0, "move", 10.0, 10.0);
    assert_eq!(window(&c, "B"), (x + 50.0, y + 50.0));
}

fn output(c: &Compositor) -> Value {
    ipc(c, json!({"cmd": "outputs"}))["outputs"][0].clone()
}

#[test]
fn folding_rotates_and_unfolding_restores() {
    let c = start("rotate");
    let mut a = App::open(&c, "Breit", "test", (1000, 500), PLAIN);
    let at = window(&c, "Breit");
    // Im Laptop-Modus dreht sich nichts
    ipc(&c, json!({"cmd": "tablet", "folded": false}));
    ipc(&c, json!({"cmd": "tablet", "orientation": "left-up"}));
    assert_eq!(output(&c)["transform"], "normal");
    for (dir, transform) in [("left-up", "90"), ("bottom-up", "180"), ("right-up", "270"), ("normal", "normal"), ("left-up", "90")] {
        ipc(&c, json!({"cmd": "tablet", "folded": true, "orientation": dir}));
        assert_eq!(output(&c)["transform"], transform, "{dir}");
    }
    // Hochkant ist das Fenster zu breit: es wird schmaler, zurückgedreht ist alles wie vorher
    a.until("schmaler", |s| s.size.0 == 800);
    a.draw((800, 500));
    // Der Touchscreen meldet weiter ungedrehte Panelkoordinaten: linke Kante liegt oben
    let p = ipc(&c, json!({"cmd": "touch", "action": "down", "panel": true, "x": 0.0, "y": 0.25}));
    ipc(&c, json!({"cmd": "touch", "action": "cancel"}));
    assert_eq!(p["y"].as_f64().unwrap(), 0.0, "{p}");
    assert_eq!(p["x"].as_f64().unwrap(), 600.0, "{p}");
    // Gespeichert wird die eingestellte, nicht die automatische Drehung
    ipc(&c, json!({"cmd": "confirm_outputs"}));
    let saved = std::fs::read_to_string(c.runtime.join("nocta/display")).expect("gespeicherte Bildschirme");
    assert!(saved.contains("normal") && !saved.contains("90"), "{saved}");
    ipc(&c, json!({"cmd": "tablet", "folded": false}));
    assert_eq!(output(&c)["transform"], "normal");
    a.until("alte Größe", |s| s.size == (1000, 500));
    assert_eq!(window(&c, "Breit"), at);
    // Abgeschaltet: bleibt stehen
    ipc(&c, json!({"cmd": "tablet", "rotate": false}));
    ipc(&c, json!({"cmd": "tablet", "folded": true, "orientation": "right-up"}));
    assert_eq!(output(&c)["transform"], "normal");
    let conf = std::fs::read_to_string(c.runtime.join("nocta/touch")).unwrap();
    assert!(conf.contains("rotate=off"), "{conf}");
}

/// Lage kommt vom (nachgestellten) monitor-sensor, und der läuft nur umgeklappt
#[test]
fn sensor_runs_only_while_folded() {
    let dir = std::env::temp_dir().join(format!("nocta-sensor-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (cmd, mark) = (dir.join("sensor.sh"), dir.join("laeuft"));
    let script = format!(
        "#!/bin/sh\necho $$ > {}\necho '=== Has accelerometer (orientation: normal, tilt: vertical)'\nsleep 0.2\necho '    Accelerometer orientation changed: right-up'\nexec sleep 60\n",
        mark.display()
    );
    std::fs::write(&cmd, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&cmd, std::fs::Permissions::from_mode(0o755)).unwrap();
    let c = start_env("sensor", &[("NOCTA_SENSOR_CMD", &cmd)]);
    ipc(&c, json!({"cmd": "tablet", "folded": false}));
    assert!(!mark.exists());
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    wait_ipc(&c, json!({"cmd": "outputs"}), "Drehung", |v| v["outputs"][0]["transform"] == "270");
    let pid = std::fs::read_to_string(&mark).unwrap();
    assert!(Path::new("/proc").join(pid.trim()).exists());
    ipc(&c, json!({"cmd": "tablet", "folded": false}));
    assert_eq!(output(&c)["transform"], "normal");
    assert!(!Path::new("/proc").join(pid.trim()).exists(), "Sensor läuft weiter");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keyboard_appears_for_text_fields_and_types() {
    let c = start("osk");
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    tap(&c, 5.0, 700.0);
    let mut a = App::open(&c, "A", "test", (300, 200), Wants { text: true, ..PLAIN });
    let (x, y) = window(&c, "A");
    tap(&c, x + 50.0, y + 50.0);
    a.until("text-enter", |s| s.text_entered);
    assert_eq!(ipc(&c, json!({"cmd": "osk"}))["visible"], false);
    a.text_field(true, (50, 45));
    wait_osk(&c, true);
    a.take();
    // Taste A (evdev 30), danach mit Umschalt
    press_key(&c, 30);
    let log = a.take();
    assert!(log.contains(&"key 30 Pressed".into()) && log.contains(&"key 30 Released".into()), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("key 42")), "{log:?}");
    press_key(&c, 42);
    let o = ipc(&c, json!({"cmd": "osk"}));
    assert!(o["keys"].as_array().unwrap().iter().any(|k| k["label"] == "A"), "{o}");
    press_key(&c, 30);
    let log = a.take();
    let at = |s: &str| log.iter().position(|l| l == s).unwrap_or_else(|| panic!("{s}: {log:?}"));
    assert!(at("mods 1") < at("key 30 Pressed") && log.last().unwrap() == "mods 0", "{log:?}");
    // Umschalt gilt nur einmal
    press_key(&c, 30);
    assert!(!a.take().iter().any(|l| l == "mods 1"));
    // Tippen auf die Tastatur ist kein Klick ins Fenster darunter und behält den Fokus
    assert_eq!(ipc(&c, json!({"cmd": "windows"}))["windows"][0]["focused"], true);
    // Zuklappen bleibt zu, bis man wieder ins Feld tippt
    press_key(&c, 0);
    wait_osk(&c, false);
    a.text_field(true, (50, 45));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(ipc(&c, json!({"cmd": "osk"}))["visible"], false);
    tap(&c, x + 60.0, y + 55.0);
    wait_osk(&c, true);
    // Textfeld verlassen: geht von selbst weg
    a.text_field(false, (0, 0));
    wait_osk(&c, false);
    // Aufgeklappt: echte Tastatur ist da, also keine auf dem Schirm
    ipc(&c, json!({"cmd": "tablet", "folded": false}));
    a.text_field(true, (50, 45));
    tap(&c, x + 60.0, y + 55.0);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(ipc(&c, json!({"cmd": "osk"}))["visible"], false);
    // … außer „immer“
    ipc(&c, json!({"cmd": "tablet", "osk": "always"}));
    tap(&c, x + 60.0, y + 55.0);
    wait_osk(&c, true);
    ipc(&c, json!({"cmd": "tablet", "osk": "off"}));
    wait_osk(&c, false);
    assert!(ipc(&c, json!({"cmd": "osk"}))["button"].is_null());
}

#[test]
fn keyboard_button_and_mouse_take_turns() {
    let c = start("button");
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    tap(&c, 5.0, 700.0);
    let b = ipc(&c, json!({"cmd": "osk"}))["button"].clone();
    let mid = |i: usize| b[i].as_f64().unwrap() + b[i + 2].as_f64().unwrap() / 2.0;
    tap(&c, mid(0), mid(1));
    wait_osk(&c, true);
    press_key(&c, 0);
    wait_osk(&c, false);
    // Maus bewegt: Knopf verschwindet
    ipc(&c, json!({"cmd": "pointer", "x": 300, "y": 300}));
    assert!(ipc(&c, json!({"cmd": "osk"}))["button"].is_null());
}

#[test]
fn windows_make_room_for_the_keyboard() {
    let c = start("room");
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    tap(&c, 5.0, 100.0);
    let mut a = App::open(&c, "A", "test", (300, 200), Wants { text: true, ..PLAIN });
    let (x, y) = window(&c, "A");
    // Fenster nach ganz unten ziehen
    finger(&c, 0, "down", x + 100.0, y - 15.0);
    finger(&c, 0, "move", x + 100.0, y + 100.0);
    finger(&c, 0, "move", x + 100.0, y + 235.0);
    finger(&c, 0, "up", 0.0, 0.0);
    let (_, low) = window(&c, "A");
    tap(&c, x + 50.0, low + 50.0);
    a.until("text-enter", |s| s.text_entered);
    a.text_field(true, (50, 150));
    let o = wait_osk(&c, true);
    let top = o["rect"][1].as_f64().unwrap();
    let (_, up) = window(&c, "A");
    assert!(up + 200.0 <= top, "Fenster endet bei {} über der Tastatur bei {top}", up + 200.0);
    a.text_field(false, (0, 0));
    wait_osk(&c, false);
    assert_eq!(window(&c, "A").1, low, "zurück an die alte Stelle");
    // Maximiert: füllt genau den Platz über der Tastatur
    a.st.toplevel.clone().unwrap().set_maximized();
    a.until("maximiert", |s| s.size.0 > 1000);
    let full = a.st.size;
    a.draw(full);
    ipc(&c, json!({"cmd": "osk", "show": true}));
    a.until("kleiner", |s| s.size.1 < full.1);
    assert!(window(&c, "A").1 + a.st.size.1 as f64 <= top);
    ipc(&c, json!({"cmd": "osk", "show": false}));
    a.until("wieder groß", |s| s.size == full);
}

#[test]
fn keyboard_works_on_the_lock_screen() {
    let c = start("lock");
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    tap(&c, 5.0, 700.0);
    let mut l = App::lock(&c);
    tap(&c, 600.0, 200.0);
    wait_osk(&c, true);
    l.take();
    press_key(&c, 30);
    let log = l.take();
    assert!(log.contains(&"key 30 Pressed".into()), "{log:?}");
}

#[test]
fn pen_goes_to_drawing_apps_and_acts_as_mouse_elsewhere() {
    let c = start("pen");
    let pen = |v: Value| {
        let mut r = json!({"cmd": "pen"});
        r.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
        ipc(&c, r);
    };
    pen(json!({"x": 5, "y": 700}));
    pen(json!({"near": false}));
    let mut a = App::open(&c, "Zeichnen", "test", (300, 200), Wants { pen: true, ..PLAIN });
    let (x, y) = window(&c, "Zeichnen");
    pen(json!({"x": x + 10.0, "y": y + 20.0}));
    pen(json!({"tip": true}));
    pen(json!({"x": x + 40.0, "y": y + 50.0, "pressure": 0.5}));
    // Handballen liegt auf: zählt nicht
    tap(&c, x + 100.0, y + 100.0);
    pen(json!({"tip": false}));
    pen(json!({"near": false}));
    let log = a.take();
    for want in ["pen-in", "pen 10,20", "pen-down", "pen 40,50", "pen-up", "pen-out"] {
        assert!(log.iter().any(|l| l == want), "{want}: {log:?}");
    }
    assert!(log.iter().any(|l| l.starts_with("pressure 32")), "{log:?}");
    assert!(buttons(&log).is_empty(), "{log:?}");

    let mut b = App::open(&c, "Normal", "test", (300, 200), PLAIN);
    let (x, y) = window(&c, "Normal");
    pen(json!({"x": x + 10.0, "y": y + 20.0}));
    pen(json!({"tip": true}));
    pen(json!({"x": x + 40.0, "y": y + 50.0}));
    pen(json!({"tip": false}));
    pen(json!({"near": false}));
    let log = b.take();
    assert_eq!(buttons(&log), LEFT_CLICK, "{log:?}");
    assert!(log.contains(&"motion 40,50".into()), "{log:?}");
}

fn dots(c: &Compositor) -> u64 {
    ipc(c, json!({"cmd": "tablet"}))["dots_visible"].as_u64().unwrap()
}

/// Bildpunkt (r, g, b) aus einem frischen Bild
fn pixel(c: &Compositor, name: &str, x: u32, y: u32) -> [i32; 3] {
    let path = c.runtime.join(name);
    ipc(c, json!({"cmd": "screenshot", "path": path}));
    let pm = tiny_skia::Pixmap::load_png(&path).unwrap();
    let p = pm.pixel(x, y).unwrap();
    [p.red() as i32, p.green() as i32, p.blue() as i32]
}

#[test]
fn hiding_the_pen_ring_keeps_the_mouse_pointer() {
    let c = start_env("pen-pointer", &[("NOCTA_HEADLESS_CURSOR", Path::new("1"))]);
    ipc(&c, json!({"cmd": "pen", "x": 5, "y": 700})); // erst mit einem Stift gibt es das Protokoll
    ipc(&c, json!({"cmd": "pen", "near": false}));
    let mut a = App::open(&c, "Zeichnen", "test", (300, 200), Wants { pen: true, ..PLAIN });
    std::thread::sleep(Duration::from_millis(600));
    let (x, y) = window(&c, "Zeichnen");
    let (x, y) = (x + 100.0, y + 100.0);
    let below = (x as u32 + 2, y as u32 + 8); // im Körper des Pfeils
    let empty = pixel(&c, "leer.png", below.0, below.1);
    let mouse = |name: &str| {
        ipc(&c, json!({"cmd": "pointer", "x": x, "y": y}));
        pixel(&c, name, below.0, below.1)
    };
    assert_ne!(mouse("vorher.png"), empty, "Mauszeiger vor dem Stift");
    ipc(&c, json!({"cmd": "pen", "x": x, "y": y}));
    a.take(); // Stift kommt an
    a.take(); // Wunsch nach „kein Bild“ ist beim Compositor
    assert_eq!(pixel(&c, "stift.png", below.0, below.1), empty, "Ring trotz eigener Anzeige");
    // Der Stift liegt noch da, die Hand ist schon an der Maus
    assert_ne!(mouse("liegt.png"), empty, "Mauszeiger neben dem liegenden Stift");
    ipc(&c, json!({"cmd": "pen", "x": x, "y": y}));
    ipc(&c, json!({"cmd": "pen", "near": false}));
    a.take();
    assert_ne!(mouse("nachher.png"), empty, "Mauszeiger nach dem Stift");
}

#[test]
fn every_finger_shows_a_dot_that_fades() {
    let c = start("dots");
    finger(&c, 0, "down", 500.0, 300.0);
    finger(&c, 0, "up", 500.0, 300.0);
    wait_ipc(&c, json!({"cmd": "tablet"}), "Kreis verblasst", |v| v["dots_visible"] == 0);
    let empty = pixel(&c, "leer.png", 529, 300);
    // Zwei Finger, zwei Kreise; der erste wandert mit, auch über einer App
    let _a = App::open(&c, "A", "test", (300, 200), Wants { touch: true, ..PLAIN });
    let (x, y) = window(&c, "A");
    finger(&c, 0, "down", x + 50.0, y + 50.0);
    finger(&c, 1, "down", x + 90.0, y + 50.0);
    finger(&c, 0, "move", 500.0, 300.0);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(dots(&c), 2, "ruhende Finger behalten ihren Kreis");
    let ring = pixel(&c, "kreis.png", 529, 300);
    assert!(ring.iter().zip(empty).any(|(a, b)| (a - b).abs() > 40), "kein Kreis zu sehen: {ring:?} statt {empty:?}");
    finger(&c, 0, "up", 0.0, 0.0);
    finger(&c, 1, "up", 0.0, 0.0);
    wait_ipc(&c, json!({"cmd": "tablet"}), "beide verblasst", |v| v["dots_visible"] == 0);
    // Die Bildschirmtastatur hebt ihre Tasten selbst hervor
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    let o = ipc(&c, json!({"cmd": "osk", "show": true}));
    let r: Vec<f64> = o["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    finger(&c, 0, "down", r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    assert_eq!(dots(&c), 0);
    finger(&c, 0, "up", 0.0, 0.0);
    ipc(&c, json!({"cmd": "osk", "show": false}));
    // Abschaltbar, und das bleibt gespeichert
    ipc(&c, json!({"cmd": "tablet", "dots": false}));
    finger(&c, 0, "down", 500.0, 300.0);
    assert_eq!(dots(&c), 0);
    assert!(std::fs::read_to_string(c.runtime.join("nocta/touch")).unwrap().contains("dots=off"));
}

#[test]
fn screenshot_waits_with_rotation_and_hides_the_keyboard_button() {
    let c = start("foto");
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    tap(&c, 5.0, 700.0);
    assert!(!ipc(&c, json!({"cmd": "osk"}))["button"].is_null());
    let mut helper = Command::new("sleep").arg("30").spawn().unwrap();
    ipc(&c, json!({"cmd": "freeze", "area": true, "pid": helper.id()}));
    assert!(ipc(&c, json!({"cmd": "osk"}))["button"].is_null(), "Knopf liegt über der Auswahl");
    ipc(&c, json!({"cmd": "tablet", "orientation": "left-up"}));
    assert_eq!(output(&c)["transform"], "normal", "Bild dreht sich mitten in der Auswahl");
    helper.kill().unwrap();
    helper.wait().unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while output(&c)["transform"] != "90" && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(output(&c)["transform"], "90", "Drehung nach dem Foto nicht nachgeholt");
    assert!(!ipc(&c, json!({"cmd": "osk"}))["button"].is_null());
}

#[test]
fn keyboard_button_moves_and_ignores_the_palm() {
    let c = start("knopf");
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    tap(&c, 5.0, 700.0);
    let osk = || ipc(&c, json!({"cmd": "osk"}));
    let mid = || {
        let b = osk()["button"].clone();
        let v = |i: usize| b[i].as_f64().unwrap() + b[i + 2].as_f64().unwrap() / 2.0;
        (v(0), v(1))
    };
    let first = mid();
    // Stift kommt dazu, während die Hand schon aufliegt und rutscht: Knopf bleibt, wo er war
    finger(&c, 0, "down", first.0, first.1);
    finger(&c, 0, "move", first.0 - 100.0, first.1);
    assert_ne!(mid(), first);
    ipc(&c, json!({"cmd": "pen", "x": 500, "y": 300}));
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(mid(), first);
    // Stift kurz abgehoben, Hand legt sich neu auf
    ipc(&c, json!({"cmd": "pen", "near": false}));
    tap(&c, first.0, first.1);
    assert_eq!(osk()["visible"], false, "Handballen öffnet die Tastatur");
    // Der Stift selbst darf: ziehen, dann antippen
    ipc(&c, json!({"cmd": "pen", "x": first.0, "y": first.1}));
    ipc(&c, json!({"cmd": "pen", "tip": true}));
    ipc(&c, json!({"cmd": "pen", "x": 200, "y": 300}));
    ipc(&c, json!({"cmd": "pen", "tip": false}));
    assert_eq!(osk()["visible"], false);
    assert_eq!(mid(), (200.0, 300.0));
    ipc(&c, json!({"cmd": "pen", "tip": true}));
    ipc(&c, json!({"cmd": "pen", "tip": false}));
    wait_osk(&c, true);
    ipc(&c, json!({"cmd": "osk", "show": false}));
    ipc(&c, json!({"cmd": "pen", "near": false}));
    let saved = std::fs::read_to_string(c.runtime.join("nocta/touch")).unwrap();
    assert!(saved.contains("button=0.14"), "{saved}");
    // Nach der Schreibpause zählen Finger wieder; liegen bleiben öffnet nichts
    std::thread::sleep(Duration::from_millis(4100));
    finger(&c, 0, "down", 200.0, 300.0);
    std::thread::sleep(Duration::from_millis(900));
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(osk()["visible"], false);
    // Zweite Berührung daneben: ebenfalls die Hand
    finger(&c, 0, "down", 200.0, 300.0);
    finger(&c, 1, "down", 260.0, 360.0);
    finger(&c, 1, "up", 0.0, 0.0);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(osk()["visible"], false);
    // Über den Rand hinaus gezogen bleibt er im Bild, auch nach dem Drehen
    finger(&c, 0, "down", 200.0, 300.0);
    finger(&c, 0, "move", 1199.0, 0.0);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(mid(), (1164.0, 36.0));
    ipc(&c, json!({"cmd": "tablet", "orientation": "left-up"}));
    assert_eq!(mid(), (764.0, 36.0));
    tap(&c, 764.0, 36.0);
    wait_osk(&c, true);
}

#[test]
fn keyboard_can_be_resized_and_reset() {
    let c = start("groesse");
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    tap(&c, 5.0, 100.0);
    let mut a = App::open(&c, "A", "test", (300, 200), PLAIN);
    a.st.toplevel.clone().unwrap().set_maximized();
    a.until("maximiert", |s| s.size.0 > 1000);
    a.draw(a.st.size);
    let rect = || -> [f64; 4] { serde_json::from_value(ipc(&c, json!({"cmd": "osk"}))["rect"].clone()).unwrap() };
    let saved = || std::fs::read_to_string(c.runtime.join("nocta/touch")).unwrap_or_default();
    let drag = |from: (f64, f64), d: (f64, f64)| {
        finger(&c, 0, "down", from.0, from.1);
        finger(&c, 0, "move", from.0 + d.0, from.1 + d.1);
        finger(&c, 0, "up", 0.0, 0.0);
    };
    ipc(&c, json!({"cmd": "osk", "show": true}));
    let first = rect();
    a.until("über der Tastatur", |s| (s.size.1 as f64) < first[1]);
    a.draw(a.st.size);
    let before = a.st.size;
    // Rechte obere Ecke nach innen und oben: schmaler und höher, links und unten bleibt stehen
    // Schon während des Ziehens reicht das (gestreckte) Bild bis an den unteren Rand
    let space = |c: &Compositor| pixel(c, "ziehen.png", 600, 770);
    std::thread::sleep(Duration::from_millis(600)); // Einblenden abwarten
    space(&c);
    let want = space(&c);
    let corner = (first[0] + first[2] - 20.0, first[1] + 12.0);
    finger(&c, 0, "down", corner.0, corner.1);
    finger(&c, 0, "move", corner.0, corner.1 - 150.0);
    let got = space(&c);
    assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 25), "{got:?} statt {want:?}");
    finger(&c, 0, "move", corner.0, corner.1);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(rect(), first);
    drag((first[0] + first[2] - 20.0, first[1] + 12.0), (-300.0, -60.0));
    let r = rect();
    assert_eq!(r, [first[0], first[1] - 60.0, first[2] - 300.0, first[3] + 60.0]);
    a.until("Fenster macht Platz", |s| s.size.1 == before.1 - 60);
    // Die Tasten sitzen noch richtig und tippen
    a.take();
    press_key(&c, 30);
    assert!(a.take().contains(&"key 30 Pressed".into()));
    // Griff zur Seite schiebt, Griff nach unten macht flacher; zweiter Finger tippt dabei nichts
    drag((r[0] + r[2] / 2.0, r[1] + 12.0), (100.0, 5.0));
    assert_eq!(rect(), [r[0] + 100.0, r[1], r[2], r[3]]);
    a.take();
    finger(&c, 0, "down", r[0] + r[2] / 2.0, r[1] + 12.0);
    finger(&c, 0, "move", r[0] + r[2] / 2.0, r[1] + 42.0);
    press_finger_two(&c, 30);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(rect(), [r[0] + 100.0, r[1] + 30.0, r[2], r[3] - 30.0]);
    assert!(!a.take().iter().any(|l| l.starts_with("key 30")));
    assert!(saved().contains("osk_wide="), "{}", saved());
    // Nach dem Zuklappen gilt sie weiter, hochkant hat ihre eigene Größe
    let last = rect();
    ipc(&c, json!({"cmd": "osk", "show": false}));
    ipc(&c, json!({"cmd": "osk", "show": true}));
    assert_eq!(rect(), last);
    ipc(&c, json!({"cmd": "tablet", "orientation": "left-up"}));
    ipc(&c, json!({"cmd": "osk", "show": true}));
    assert_eq!(rect()[2], 784.0);
    ipc(&c, json!({"cmd": "tablet", "orientation": "normal"}));
    ipc(&c, json!({"cmd": "osk", "show": true}));
    assert_eq!(rect(), last);
    // Mit der Maus geht es auch
    ipc(&c, json!({"cmd": "pointer", "x": last[0] + 20.0, "y": last[1] + 12.0}));
    ipc(&c, json!({"cmd": "pointer", "button": "press"}));
    ipc(&c, json!({"cmd": "pointer", "x": last[0] - 30.0, "y": last[1] + 12.0}));
    ipc(&c, json!({"cmd": "pointer", "button": "release"}));
    assert_eq!(rect(), [last[0] - 50.0, last[1], last[2] + 50.0, last[3]]);
    // Einmal antippen ändert nichts, zweimal stellt zurück
    let r = rect();
    let tap_at = |time: u32| {
        for action in ["down", "up"] {
            ipc(&c, json!({"cmd": "touch", "id": 0, "action": action, "x": r[0] + r[2] / 2.0, "y": r[1] + 12.0, "time": time}));
        }
    };
    tap_at(10_000);
    assert_eq!(rect(), r);
    // Zu langsam für doppelt
    tap_at(10_500);
    assert_eq!(rect(), r);
    // Es zählt die Zeit der Berührung, nicht wann der Compositor dazu kommt
    std::thread::sleep(Duration::from_millis(500));
    tap_at(10_700);
    assert_eq!(rect(), first);
    assert!(!saved().contains("osk_wide="), "{}", saved());
}

#[test]
fn keyboard_lock_closes_by_tap_and_opens_by_holding() {
    let c = start("schloss");
    ipc(&c, json!({"cmd": "tablet", "folded": true}));
    tap(&c, 5.0, 700.0);
    let mut a = App::open(&c, "A", "test", (300, 200), Wants { text: true, ..PLAIN });
    let (x, y) = window(&c, "A");
    let osk = || ipc(&c, json!({"cmd": "osk"}));
    let mid = |what: &str| {
        let b = osk()[what].clone();
        let v = |i: usize| b[i].as_f64().unwrap() + b[i + 2].as_f64().unwrap() / 2.0;
        (v(0), v(1))
    };
    let (button, switch) = (mid("button"), mid("switch"));
    tap(&c, switch.0, switch.1);
    assert_eq!(osk()["locked"], true);
    // Weder Textfeld noch Knopf klappen sie auf
    tap(&c, x + 50.0, y + 50.0);
    a.until("text-enter", |s| s.text_entered);
    a.text_field(true, (50, 45));
    tap(&c, x + 60.0, y + 55.0);
    tap(&c, button.0, button.1);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(osk()["visible"], false);
    // Kurz halten reicht nicht
    finger(&c, 0, "down", switch.0, switch.1);
    std::thread::sleep(Duration::from_millis(100));
    assert!(osk()["unlocking"].as_f64().unwrap() > 0.05);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(osk()["locked"], true);
    assert!(std::fs::read_to_string(c.runtime.join("nocta/touch")).unwrap().contains("lock=on"));
    // Lange halten öffnet, noch bevor der Finger weg ist; Loslassen sperrt nicht gleich wieder
    finger(&c, 0, "down", switch.0, switch.1);
    wait_ipc(&c, json!({"cmd": "osk"}), "Schloss offen", |v| v["locked"] == false);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(osk()["locked"], false);
    tap(&c, x + 60.0, y + 55.0);
    wait_osk(&c, true);
    ipc(&c, json!({"cmd": "osk", "show": false}));
    // Ziehen am Schloss verschiebt beide
    finger(&c, 0, "down", switch.0, switch.1);
    finger(&c, 0, "move", switch.0 - 900.0, switch.1 - 300.0);
    finger(&c, 0, "up", 0.0, 0.0);
    assert_eq!(osk()["locked"], false);
    assert_eq!(mid("button"), (button.0 - 900.0, button.1 - 300.0));
    assert!(mid("switch").0 > mid("button").0, "links am Rand liegt das Schloss rechts");
    // Gesperrter Bildschirm: das Schloss gilt nicht, sonst käme man nicht mehr rein
    ipc(&c, json!({"cmd": "osk", "lock": true}));
    let _l = App::lock(&c);
    tap(&c, 600.0, 200.0);
    wait_osk(&c, true);
}

fn carousel(c: &Compositor, what: &str, cond: impl Fn(&Value) -> bool) -> Value {
    // Ohne Optimierung und Grafikkarte dauert ein einzelnes Bild unter Last mehrere Sekunden
    wait_ipc_for(c, 40, json!({"cmd": "carousel"}), what, cond)
}
fn slide<'a>(v: &'a Value, title: &str) -> &'a Value {
    v["slides"].as_array().unwrap().iter().find(|s| s["title"] == title).unwrap_or_else(|| panic!("{title} fehlt: {v}"))
}
fn front(v: &Value) -> String {
    let s = v["slides"].as_array().unwrap().iter().find(|s| s["front"] == true);
    s.map(|s| s["title"].as_str().unwrap().to_string()).unwrap_or_default()
}
fn focused(c: &Compositor, title: &str) {
    wait_ipc(c, json!({"cmd": "windows"}), &format!("{title} hat den Fokus"), |v| {
        v["windows"].as_array().unwrap().iter().any(|w| w["title"] == title && w["focused"] == true)
    });
}
/// Vom unteren Rand hochwischen, halten, loslassen
fn swipe_and_hold(c: &Compositor) -> Value {
    finger(c, 0, "down", 600.0, 795.0);
    for i in 1..=8 {
        finger(c, 0, "move", 600.0, 795.0 - i as f64 * 25.0);
    }
    carousel(c, "geöffnet", |v| v["open"] == true);
    finger(c, 0, "up", 600.0, 595.0);
    carousel(c, "steht", |v| v["moving"] == false)
}

/// Hochwischen und halten zeigt die Fenster als Dias (D-231): seitlich drehen, antippen öffnet
#[test]
fn swipe_up_and_hold_opens_the_carousel() {
    let c = start("carousel");
    let _a = App::open(&c, "A", "test", (500, 400), PLAIN);
    let mut b = App::open(&c, "B", "test", (500, 400), Wants { touch: true, ..PLAIN });
    let _d = App::open(&c, "D", "test", (500, 400), PLAIN);
    focused(&c, "D");
    b.take();
    let v = swipe_and_hold(&c);
    assert_eq!(front(&v), "D", "{v}");
    assert_eq!((slide(&v, "B")["slot"].as_f64(), slide(&v, "A")["slot"].as_f64()), (Some(1.0), Some(-1.0)), "{v}");
    assert!(v["slots"].as_u64().unwrap() > 20, "Teller ist voll: {v}");
    // Nach links ziehen holt das rechte Dia nach vorn
    finger(&c, 0, "down", 600.0, 700.0);
    for i in 1..=6 {
        finger(&c, 0, "move", 600.0 - i as f64 * 20.0, 700.0);
    }
    std::thread::sleep(Duration::from_millis(120));
    finger(&c, 0, "up", 480.0, 700.0);
    let v = carousel(&c, "gedreht", |v| v["moving"] == false);
    assert_eq!(front(&v), "B", "{v}");
    // Das vordere antippen öffnet es
    tap(&c, 600.0, 300.0);
    carousel(&c, "zu", |v| v["active"] == false);
    focused(&c, "B");
    assert!(b.take().iter().all(|l| !l.starts_with("down")), "Bedienung des Karussells erreicht keine App");
    // Ein Dia an der Seite öffnet sich genauso
    let v = swipe_and_hold(&c);
    let s = slide(&v, "D");
    let at = |i: usize| s["bounds"][i].as_f64().unwrap();
    let x = if s["slot"].as_f64().unwrap() > 0.0 { at(2) - 12.0 } else { at(0) + 12.0 };
    tap(&c, x, at(3) - 60.0);
    carousel(&c, "zu", |v| v["active"] == false);
    focused(&c, "D");
    // Daneben tippen: alles bleibt, wie es war
    swipe_and_hold(&c);
    tap(&c, 30.0, 60.0);
    carousel(&c, "zu", |v| v["active"] == false);
    focused(&c, "D");
}

/// Dia hochschieben schließt das Fenster; fragt es erst nach, kommt das Dia zurück
#[test]
fn pushing_a_slide_up_closes_its_window() {
    let c = start("carousel-close");
    let _a = App::open(&c, "A", "test", (500, 400), PLAIN);
    let mut b = App::open(&c, "B", "test", (500, 400), PLAIN);
    let push = |way: f64| {
        finger(&c, 0, "down", 600.0, 350.0);
        for i in 1..=5 {
            finger(&c, 0, "move", 600.0, 350.0 - way * i as f64 / 5.0);
        }
        std::thread::sleep(Duration::from_millis(120));
        finger(&c, 0, "up", 600.0, 350.0 - way);
    };
    assert_eq!(front(&swipe_and_hold(&c)), "B");
    // Nur ein Stück: nichts passiert
    push(40.0);
    carousel(&c, "zurück", |v| v["moving"] == false);
    assert!(!b.take().contains(&"close".to_string()));
    // Weit: Das Fenster wird gebeten, reagiert aber nicht
    push(250.0);
    b.until("close", |s| s.log.contains(&"close".to_string()));
    let v = carousel(&c, "Dia wieder da", |v| v["moving"] == false);
    assert_eq!(front(&v), "B", "{v}");
    // Jetzt geht es wirklich zu: Das andere rückt nach
    push(250.0);
    drop(b);
    let v = carousel(&c, "B weg", |v| v["moving"] == false && v["slides"].as_array().unwrap().len() == 1);
    assert_eq!((front(&v).as_str(), v["turn"].as_f64()), ("A", Some(0.0)), "{v}");
}

/// Der untere Rand gehört weiter den Apps, solange niemand hochwischt und hält
#[test]
fn bottom_edge_still_belongs_to_apps() {
    let c = start_env("carousel-edge", &[("NOCTA_ANIM_SLOW", Path::new("5"))]);
    let mut a = App::open(&c, "A", "test", (1000, 700), Wants { touch: true, ..PLAIN });
    a.st.toplevel.as_ref().unwrap().set_fullscreen(None);
    a.until("Vollbild", |s| s.size == (1200, 800));
    a.draw((1200, 800));
    // Touch bietet der Seat erst nach der ersten Berührung an
    tap(&c, 300.0, 300.0);
    a.until("Touch", |s| s.has_touch);
    a.take();
    // Antippen kommt an derselben Stelle an
    tap(&c, 300.0, 790.0);
    let log = a.take();
    assert!(log.contains(&"down0 300,790".to_string()) && log.contains(&"up0".to_string()), "{log:?}");
    // Seitlich wischen auch, von Anfang an
    finger(&c, 0, "down", 300.0, 790.0);
    finger(&c, 0, "move", 340.0, 788.0);
    finger(&c, 0, "up", 340.0, 788.0);
    let log = a.take();
    assert!(log.contains(&"down0 300,790".to_string()) && log.contains(&"move0 340,788".to_string()), "{log:?}");
    // Liegen lassen: nach kurzem Warten ein gewöhnlicher Finger
    finger(&c, 0, "down", 300.0, 790.0);
    a.until("down", |s| s.log.iter().any(|l| l == "down0 300,790"));
    finger(&c, 0, "up", 300.0, 790.0);
    a.take();
    // Hochwischen von weiter oben ist Sache der App
    finger(&c, 0, "down", 300.0, 700.0);
    finger(&c, 0, "move", 300.0, 400.0);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(ipc(&c, json!({"cmd": "carousel"}))["active"], false);
    finger(&c, 0, "up", 300.0, 400.0);
}

/// Wie am Framework Laptop 12: hochkant, der Finger setzt am Dock auf, zittert und steht nie ganz
/// still. Loslassen lässt das Karussell trotzdem offen
#[test]
fn shaky_finger_opens_the_carousel() {
    let mm = Path::new("HEADLESS-1:164x262");
    let c = start_sized("carousel-shaky", "1200x1920", &[("NOCTA_HEADLESS_MM", mm)]);
    let _a = App::open(&c, "A", "test", (500, 400), PLAIN);
    // Ohne Pause losgelassen
    finger(&c, 0, "down", 600.0, 1885.0);
    for i in 1..=10 {
        finger(&c, 0, "move", 600.0 + i as f64 * 3.0, 1885.0 - i as f64 * 30.0);
    }
    finger(&c, 0, "up", 630.0, 1585.0);
    let v = carousel(&c, "steht", |v| v["moving"] == false);
    assert_eq!((v["open"].as_bool(), v["leaving"].as_bool()), (Some(true), Some(false)), "{v}");
    tap(&c, 20.0, 60.0);
    carousel(&c, "zu", |v| v["active"] == false);
    // Zitternd gehalten: geht schon vor dem Loslassen auf
    finger(&c, 0, "down", 600.0, 1885.0);
    for i in 1..=10 {
        finger(&c, 0, "move", 600.0, 1885.0 - i as f64 * 20.0);
    }
    let left = std::cell::Cell::new(false);
    carousel(&c, "zitternd geöffnet", |v| {
        left.set(!left.get());
        finger(&c, 0, "move", if left.get() { 593.0 } else { 607.0 }, 1685.0);
        v["open"] == true
    });
    finger(&c, 0, "up", 600.0, 1685.0);
    assert_eq!(carousel(&c, "steht", |v| v["moving"] == false)["leaving"], false);
}

/// Nur ein kurzes Stück hochgewischt: Es geht wieder zu
#[test]
fn quick_swipe_does_not_open_the_carousel() {
    let c = start("carousel-quick");
    let _a = App::open(&c, "A", "test", (500, 400), PLAIN);
    finger(&c, 0, "down", 600.0, 795.0);
    finger(&c, 0, "move", 600.0, 745.0);
    let v = ipc(&c, json!({"cmd": "carousel"}));
    assert_eq!((v["active"].as_bool(), v["open"].as_bool()), (Some(true), Some(false)), "folgt dem Finger: {v}");
    // Unterhalb der Mindesthöhe zählt auch Halten nicht
    std::thread::sleep(Duration::from_millis(400));
    finger(&c, 0, "up", 600.0, 745.0);
    let v = carousel(&c, "zu", |v| v["active"] == false || v["open"] == true);
    assert_eq!(v["active"], false);
    focused(&c, "A");
}
