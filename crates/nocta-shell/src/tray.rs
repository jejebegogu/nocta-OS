//! Statussymbole fremder Apps (StatusNotifierItem, D-Bus-Sitzungsbus) für die Leiste.
//!
//! Nocta ist selbst der Watcher (`org.kde.StatusNotifierWatcher`), weil keine andere
//! Desktop-Umgebung läuft; ist der Name schon vergeben, liest der Host die Liste des fremden
//! Watchers. Gelesen werden Titel, Status und Symbol (IconPixmap oder IconName); Klick ruft
//! `Activate`, Rechtsklick zeigt das DBusMenu der App in Noctas eigenem Menü (eine Ebene,
//! Untermenüs werden eingerückt aufgeführt) oder ruft `ContextMenu`, wenn die App keins hat.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tiny_skia::Pixmap;
use zbus::blocking::connection::Builder;
use zbus::zvariant::{OwnedValue, Value};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_IFACES: [&str; 2] = ["org.kde.StatusNotifierItem", "org.freedesktop.StatusNotifierItem"];
const MENU_IFACE: &str = "com.canonical.dbusmenu";

/// Ein Statussymbol
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Busname der App
    pub service: String,
    /// Objektpfad des Items
    pub path: String,
    /// Feste Kennung der App (z. B. „indicator-solaar“), sonst der Titel
    pub id: String,
    pub title: String,
    /// Symbol als RGBA (vormultipliziert, `size`×`size`), falls lesbar
    pub icon: Option<Vec<u8>>,
    /// Objektpfad des DBusMenu, falls vorhanden
    pub menu: Option<String>,
}

/// Ausgeblendete Symbole: eine Kennung je Zeile in `~/.config/nocta/tray-hidden`. Die Apps laufen weiter.
pub fn hidden() -> Vec<String> {
    let text = hidden_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

pub fn set_hidden(id: &str, hide: bool) -> std::io::Result<()> {
    let Some(p) = hidden_path() else { return Ok(()) };
    let mut v = hidden();
    v.retain(|x| x != id);
    if hide {
        v.push(id.trim().to_string());
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, v.iter().map(|x| format!("{x}\n")).collect::<String>())
}

fn hidden_path() -> Option<std::path::PathBuf> {
    crate::bar::Config::path().map(|p| p.with_file_name("tray-hidden"))
}

/// Menüeintrag aus dem DBusMenu einer App
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    Item { id: i32, label: String, enabled: bool, depth: usize },
    Separator,
}

/// Watcher-Objekt (wird bedient, wenn Nocta den Namen bekommt)
struct Watcher {
    items: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    /// `service` ist ein Busname oder (Ayatana/libappindicator) ein Objektpfad des Absenders
    fn register_status_notifier_item(&self, service: &str, #[zbus(header)] hdr: zbus::message::Header<'_>) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        let full = normalize(service, &sender);
        let mut l = self.items.lock().unwrap();
        if !l.contains(&full) {
            l.push(full);
        }
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().unwrap().clone()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

/// „Busname/Pfad“ aus der Anmeldung bilden
pub fn normalize(service: &str, sender: &str) -> String {
    if service.starts_with('/') {
        format!("{sender}{service}")
    } else if service.contains('/') {
        service.to_string()
    } else {
        format!("{service}/StatusNotifierItem")
    }
}

/// „Busname/Pfad“ zerlegen
pub fn split(full: &str) -> (String, String) {
    match full.find('/') {
        Some(i) => (full[..i].to_string(), full[i..].to_string()),
        None => (full.to_string(), "/StatusNotifierItem".to_string()),
    }
}

/// Tray-Host auf einer Busverbindung
pub struct Host {
    conn: zbus::blocking::Connection,
    /// Eigene Liste, wenn Nocta der Watcher ist; sonst None (fremder Watcher)
    own: Option<Arc<Mutex<Vec<String>>>>,
}

/// Kam gar keine Antwort (statt einer Fehlermeldung)?
fn timed_out(e: &zbus::Error) -> bool {
    match e {
        zbus::Error::InputOutput(e) => e.kind() == std::io::ErrorKind::TimedOut,
        zbus::Error::FDO(e) => match e.as_ref() {
            zbus::fdo::Error::ZBus(e) => timed_out(e),
            _ => false,
        },
        _ => false,
    }
}

/// Antwort einer App auf die Frage nach ihrem Symbol
enum Answer {
    Props(HashMap<String, OwnedValue>),
    /// App hängt oder ist überlastet
    Silent,
    /// App ist weg oder hat kein Symbol
    Gone,
}

impl Host {
    /// Host auf dem Sitzungsbus. Eine hängende App darf die Leiste höchstens eine Sekunde aufhalten.
    pub fn session() -> zbus::Result<Host> {
        Host::start(Builder::session()?.method_timeout(std::time::Duration::from_secs(1)))
    }

    /// Watcher übernehmen oder einen vorhandenen nutzen. Der Watcher wird schon beim Verbinden
    /// angemeldet: Bei `object_server().at()` danach verwirft zbus Aufrufe, die eintreffen,
    /// bevor der Objektserver zuhört, und der Anrufer wartet ewig.
    pub fn start(builder: Builder<'_>) -> zbus::Result<Host> {
        let items = Arc::new(Mutex::new(Vec::new()));
        let conn = builder.serve_at(WATCHER_PATH, Watcher { items: items.clone() })?.build()?;
        let own = conn.request_name(WATCHER).is_ok();
        if !own {
            let _ = conn.object_server().remove::<Watcher, _>(WATCHER_PATH);
            if let Ok(p) = zbus::blocking::Proxy::new(&conn, WATCHER, WATCHER_PATH, WATCHER) {
                let name = conn.unique_name().map(|n| n.to_string()).unwrap_or_default();
                let _ = p.call_method("RegisterStatusNotifierHost", &(name,));
            }
        }
        Ok(Host { conn, own: own.then_some(items) })
    }

    pub fn is_watcher(&self) -> bool {
        self.own.is_some()
    }

    fn services(&self) -> Vec<String> {
        match &self.own {
            Some(l) => l.lock().unwrap().clone(),
            None => crate::mpris::uncached(&self.conn, WATCHER, WATCHER_PATH, WATCHER)
                .ok()
                .and_then(|p| p.get_property::<Vec<String>>("RegisteredStatusNotifierItems").ok())
                .unwrap_or_default(),
        }
    }

    fn item_props(&self, service: &str, path: &str) -> Answer {
        for iface in ITEM_IFACES {
            // Alle Eigenschaften auf einmal (umgeht den Eigenschafts-Cache)
            let reply = zbus::blocking::fdo::PropertiesProxy::builder(&self.conn)
                .destination(service.to_string())
                .and_then(|b| b.path(path.to_string()))
                .and_then(|b| b.build())
                .and_then(|p| Ok(p.get_all(zbus::names::InterfaceName::try_from(iface)?)?));
            match reply {
                Ok(props) if !props.is_empty() => return Answer::Props(props),
                Err(e) if timed_out(&e) => return Answer::Silent,
                _ => {}
            }
        }
        Answer::Gone
    }

    /// Sichtbare Items lesen (Status „Passive“ wird ausgeblendet); verschwundene Apps fallen
    /// aus der eigenen Liste, hängende bleiben angemeldet und kommen zurück, sobald sie antworten.
    pub fn read(&self, size: u32) -> Vec<Item> {
        let mut out = Vec::new();
        let mut gone = Vec::new();
        for full in self.services() {
            let (service, path) = split(&full);
            let props = match self.item_props(&service, &path) {
                Answer::Props(props) => props,
                Answer::Silent => continue,
                Answer::Gone => {
                    gone.push(full);
                    continue;
                }
            };
            let s = |k: &str| props.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok()).unwrap_or_default();
            if s("Status") == "Passive" {
                continue;
            }
            let id = Some(s("Id")).filter(|i| !i.is_empty()).unwrap_or_else(|| s("Title"));
            let title = Some(s("Title")).filter(|t| !t.is_empty()).unwrap_or_else(|| s("Id"));
            let pixmaps = props
                .get("IconPixmap")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| Vec::<(i32, i32, Vec<u8>)>::try_from(v).ok())
                .unwrap_or_default();
            let icon = from_pixmaps(&pixmaps, size).or_else(|| from_name(&s("IconName"), &s("IconThemePath"), size));
            let menu = props
                .get("Menu")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| zbus::zvariant::OwnedObjectPath::try_from(v).ok())
                .map(|p| p.to_string())
                .filter(|p| p != "/");
            out.push(Item { service, path, id, title, icon, menu });
        }
        if let Some(l) = &self.own {
            l.lock().unwrap().retain(|x| !gone.contains(x));
        }
        out
    }

    fn call_item(&self, it: &Item, method: &str, x: i32, y: i32) -> bool {
        ITEM_IFACES.iter().any(|iface| {
            zbus::blocking::Proxy::new(&self.conn, it.service.clone(), it.path.clone(), *iface)
                .and_then(|p| p.call_method(method, &(x, y)))
                // Ohne Antwort ist der Klick trotzdem angekommen: nicht noch einmal klicken
                .map_or_else(|e| timed_out(&e), |_| true)
        })
    }

    /// Linksklick
    pub fn activate(&self, it: &Item, x: i32, y: i32) -> bool {
        self.call_item(it, "Activate", x, y)
    }

    /// Rechtsklick ohne DBusMenu: die App zeigt ihr eigenes Menü
    pub fn context_menu(&self, it: &Item, x: i32, y: i32) -> bool {
        self.call_item(it, "ContextMenu", x, y)
    }

    /// DBusMenu der App lesen (sichtbare Einträge, Untermenüs eingerückt)
    pub fn menu(&self, it: &Item) -> Vec<MenuEntry> {
        let Some(path) = &it.menu else { return Vec::new() };
        let Ok(p) = zbus::blocking::Proxy::new(&self.conn, it.service.clone(), path.clone(), MENU_IFACE) else { return Vec::new() };
        let _ = p.call_method("AboutToShow", &(0i32,));
        let props: Vec<&str> = Vec::new();
        let Ok(reply) = p.call_method("GetLayout", &(0i32, -1i32, props)) else { return Vec::new() };
        let Ok((_rev, root)) = reply.body().deserialize::<(u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>))>() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        walk(&root.2, 0, &mut out);
        // Doppelte und randständige Trennlinien entfernen
        out.dedup_by(|a, b| *a == MenuEntry::Separator && *b == MenuEntry::Separator);
        while out.first() == Some(&MenuEntry::Separator) {
            out.remove(0);
        }
        while out.last() == Some(&MenuEntry::Separator) {
            out.pop();
        }
        out
    }

    /// Menüeintrag auslösen
    pub fn menu_click(&self, it: &Item, id: i32) -> bool {
        let Some(path) = &it.menu else { return false };
        let Ok(p) = zbus::blocking::Proxy::new(&self.conn, it.service.clone(), path.clone(), MENU_IFACE) else { return false };
        let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0);
        p.call_method("Event", &(id, "clicked", Value::from(0i32), ts)).is_ok()
    }
}

type Node = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn node_of(v: &OwnedValue) -> Option<Node> {
    let v = v.try_clone().ok()?;
    // Kinder kommen als Variant (av); je nach Weg schon ausgepackt oder noch verpackt
    let inner: Value = match Value::from(v) {
        Value::Value(b) => *b,
        x => x,
    };
    Node::try_from(OwnedValue::try_from(inner).ok()?).ok()
}

fn walk(children: &[OwnedValue], depth: usize, out: &mut Vec<MenuEntry>) {
    for c in children {
        let Some((id, props, kids)) = node_of(c) else { continue };
        let get_s = |k: &str| props.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok());
        let get_b = |k: &str| props.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| bool::try_from(v).ok());
        if get_b("visible") == Some(false) {
            continue;
        }
        if get_s("type").as_deref() == Some("separator") {
            out.push(MenuEntry::Separator);
            continue;
        }
        let label = strip_mnemonic(&get_s("label").unwrap_or_default());
        let submenu = get_s("children-display").as_deref() == Some("submenu") || !kids.is_empty();
        if !label.is_empty() {
            out.push(MenuEntry::Item { id, label, enabled: get_b("enabled").unwrap_or(true) && !submenu, depth });
        }
        if submenu {
            walk(&kids, depth + 1, out);
        }
    }
}

/// „_Öffnen“ → „Öffnen“, „__“ bleibt ein Unterstrich
pub fn strip_mnemonic(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '_' {
            if it.peek() == Some(&'_') {
                out.push('_');
                it.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// IconPixmap (ARGB32, Netzwerk-Bytefolge) → vormultipliziertes RGBA in `size`×`size`
pub fn from_pixmaps(list: &[(i32, i32, Vec<u8>)], size: u32) -> Option<Vec<u8>> {
    // Kleinstes Bild, das mindestens `size` groß ist, sonst das größte
    let valid = list.iter().filter(|(w, h, d)| *w > 0 && *h > 0 && d.len() >= (*w * *h * 4) as usize);
    let best =
        valid.clone().filter(|(w, _, _)| *w as u32 >= size).min_by_key(|(w, _, _)| *w).or_else(|| valid.max_by_key(|(w, _, _)| *w))?;
    let (w, h, d) = best;
    let mut src = Pixmap::new(*w as u32, *h as u32)?;
    for (dst, px) in src.pixels_mut().iter_mut().zip(d.chunks_exact(4)) {
        let (a, r, g, b) = (px[0], px[1], px[2], px[3]);
        *dst = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Some(scale(&src, size).data().to_vec())
}

fn from_name(name: &str, theme_path: &str, size: u32) -> Option<Vec<u8>> {
    if name.is_empty() {
        return None;
    }
    let local = (!theme_path.is_empty())
        .then(|| ["png", "svg"].iter().map(|e| std::path::Path::new(theme_path).join(format!("{name}.{e}"))).find(|p| p.exists()))
        .flatten();
    let path = if std::path::Path::new(name).is_absolute() {
        Some(std::path::PathBuf::from(name))
    } else {
        local.or_else(|| crate::icons::lookup(name))
    }?;
    let pm = crate::icons::load(&path, size)?;
    Some(scale(&pm, size).data().to_vec())
}

fn scale(src: &Pixmap, size: u32) -> Pixmap {
    let mut out = Pixmap::new(size, size).unwrap();
    let k = size as f32 / src.width().max(src.height()) as f32;
    let (dx, dy) = ((size as f32 - src.width() as f32 * k) / 2.0, (size as f32 - src.height() as f32 * k) / 2.0);
    out.draw_pixmap(
        0,
        0,
        src.as_ref(),
        &tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() },
        tiny_skia::Transform::from_row(k, 0.0, 0.0, k, dx, dy),
        None,
    );
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    /// Eigener Bus für einen Test
    pub(crate) struct TestBus {
        daemon: std::process::Child,
        addr: String,
    }

    impl TestBus {
        pub(crate) fn start() -> Option<TestBus> {
            use std::io::BufRead;
            let Ok(mut daemon) = std::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
            else {
                eprintln!("ÜBERSPRUNGEN: kein dbus-daemon");
                return None;
            };
            let mut addr = String::new();
            std::io::BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut addr).unwrap();
            Some(TestBus { daemon, addr: addr.trim().to_string() })
        }

        /// Mit Frist, damit ein Fehler den Test scheitern statt hängen lässt
        pub(crate) fn builder(&self) -> Builder<'_> {
            Builder::address(self.addr.as_str()).unwrap().method_timeout(Duration::from_secs(20))
        }
    }

    impl Drop for TestBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    #[test]
    fn names_and_mnemonics() {
        assert_eq!(normalize("/org/ayatana/NotificationItem/x", ":1.5"), ":1.5/org/ayatana/NotificationItem/x");
        assert_eq!(normalize("org.app.Tray", ":1.5"), "org.app.Tray/StatusNotifierItem");
        assert_eq!(split(":1.5/org/x"), (":1.5".into(), "/org/x".into()));
        assert_eq!(strip_mnemonic("_Öffnen"), "Öffnen");
        assert_eq!(strip_mnemonic("a__b"), "a_b");
    }

    #[test]
    fn pixmap_is_unpremultiplied_argb_in_network_order() {
        // 2×2 rot, halbtransparent
        let d: Vec<u8> = [128u8, 255, 0, 0].repeat(4);
        let rgba = from_pixmaps(&[(2, 2, d)], 4).unwrap();
        assert_eq!(rgba.len(), 4 * 4 * 4);
        let c = &rgba[(1 * 4 + 1) * 4..(1 * 4 + 1) * 4 + 4];
        assert!(c[0] > 100 && c[1] < 10 && c[2] < 10 && (100..=140).contains(&c[3]), "{c:?}");
    }

    /// Ende-zu-Ende auf einem eigenen Sitzungsbus: App meldet ein Item mit Symbol und Menü an,
    /// der Host sieht es, Klick und Menüeintrag kommen bei der App an.
    #[test]
    fn host_sees_item_activates_and_reads_menu() {
        let Some(bus) = TestBus::start() else { return };
        let host = Host::start(bus.builder()).unwrap();
        assert!(host.is_watcher());

        // App-Seite
        let clicks = Arc::new(Mutex::new(Vec::<String>::new()));
        struct TestItem(Arc<Mutex<Vec<String>>>);
        #[zbus::interface(name = "org.kde.StatusNotifierItem")]
        impl TestItem {
            fn activate(&self, _x: i32, _y: i32) {
                self.0.lock().unwrap().push("activate".into());
            }
            #[zbus(property)]
            fn title(&self) -> String {
                "Testsymbol".into()
            }
            #[zbus(property)]
            fn status(&self) -> String {
                "Active".into()
            }
            #[zbus(property)]
            fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
                vec![(1, 1, vec![255, 230, 0, 180])]
            }
            #[zbus(property)]
            fn menu(&self) -> zbus::zvariant::OwnedObjectPath {
                zbus::zvariant::OwnedObjectPath::try_from("/Menu").unwrap()
            }
        }
        struct TestMenu(Arc<Mutex<Vec<String>>>);
        #[zbus::interface(name = "com.canonical.dbusmenu")]
        impl TestMenu {
            fn about_to_show(&self, _id: i32) -> bool {
                false
            }
            fn get_layout(
                &self,
                _parent: i32,
                _depth: i32,
                _props: Vec<String>,
            ) -> (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>)) {
                let item = |id: i32, label: &str| -> OwnedValue {
                    let mut p: HashMap<String, OwnedValue> = HashMap::new();
                    p.insert("label".into(), OwnedValue::try_from(Value::from(label)).unwrap());
                    let n: (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>) = (id, p, Vec::new());
                    OwnedValue::try_from(Value::new(Value::from(
                        zbus::zvariant::StructureBuilder::new().add_field(n.0).add_field(n.1).add_field(n.2).build().unwrap(),
                    )))
                    .unwrap()
                };
                (1, (0, HashMap::new(), vec![item(1, "_Öffnen"), item(2, "Beenden")]))
            }
            fn event(&self, id: i32, kind: &str, _data: Value<'_>, _ts: u32) {
                self.0.lock().unwrap().push(format!("{kind}:{id}"));
            }
        }
        let app = bus
            .builder()
            .serve_at("/StatusNotifierItem", TestItem(clicks.clone()))
            .and_then(|b| b.serve_at("/Menu", TestMenu(clicks.clone())))
            .and_then(|b| b.build())
            .unwrap();
        let w = zbus::blocking::Proxy::new(&app, WATCHER, WATCHER_PATH, WATCHER).unwrap();
        w.call_method("RegisterStatusNotifierItem", &("/StatusNotifierItem",)).unwrap();

        let items = host.read(16);
        assert_eq!(items.len(), 1, "{items:?}");
        let it = &items[0];
        assert_eq!(it.title, "Testsymbol");
        let icon = it.icon.as_ref().expect("Symbol aus IconPixmap");
        assert!(icon[0] > 200 && icon[2] > 150 && icon[3] == 255, "Farbe aus ARGB: {:?}", &icon[..4]);
        assert!(host.activate(it, 1, 1));
        let menu = host.menu(it);
        assert_eq!(
            menu,
            vec![
                MenuEntry::Item { id: 1, label: "Öffnen".into(), enabled: true, depth: 0 },
                MenuEntry::Item { id: 2, label: "Beenden".into(), enabled: true, depth: 0 }
            ]
        );
        assert!(host.menu_click(it, 2));
        assert_eq!(*clicks.lock().unwrap(), vec!["activate".to_string(), "clicked:2".to_string()]);
        // App beendet: Item verschwindet
        app.close().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(host.read(16).is_empty());
    }

    /// Eine App, die nicht antwortet, hält den Host nicht auf und bleibt angemeldet.
    #[test]
    fn silent_app_neither_blocks_nor_disappears() {
        let Some(bus) = TestBus::start() else { return };
        let host = Host::start(bus.builder().method_timeout(Duration::from_millis(300))).unwrap();
        struct Hanging(Arc<AtomicBool>);
        #[zbus::interface(name = "org.kde.StatusNotifierItem")]
        impl Hanging {
            #[zbus(property)]
            async fn title(&self) -> String {
                if self.0.load(Ordering::SeqCst) {
                    std::future::pending::<()>().await;
                }
                "Wieder da".into()
            }
        }
        let hangs = Arc::new(AtomicBool::new(true));
        let app = bus.builder().serve_at("/StatusNotifierItem", Hanging(hangs.clone())).and_then(|b| b.build()).unwrap();
        let w = zbus::blocking::Proxy::new(&app, WATCHER, WATCHER_PATH, WATCHER).unwrap();
        w.call_method("RegisterStatusNotifierItem", &("/StatusNotifierItem",)).unwrap();

        assert!(host.read(16).is_empty());
        hangs.store(false, Ordering::SeqCst);
        // Unter Last darf auch die gesunde App die kurze Frist mal reißen
        let found = (0..20).any(|_| host.read(16).iter().any(|i| i.title == "Wieder da"));
        assert!(found, "App ist nach dem Hänger verschwunden");
    }
}
