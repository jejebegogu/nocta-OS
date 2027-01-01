//! `nocta-ctl bluetooth` und `nocta-ctl wifi join` (D-148) gegen nachgestelltes BlueZ und
//! NetworkManager auf einem eigenen D-Bus: Koppeln mit Codevergleich, WLAN mit Benutzername.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue};

const DEV: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01";
const NM: &str = "/org/freedesktop/NetworkManager";

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Adapter(bool);

#[zbus::interface(name = "org.bluez.Adapter1")]
impl Adapter {
    #[zbus(property)]
    fn powered(&self) -> bool {
        self.0
    }
    #[zbus(property)]
    fn set_powered(&mut self, on: bool) {
        self.0 = on;
    }
}

/// Wer den Agenten angemeldet hat: Name am Bus und Pfad
type AgentOwner = Arc<Mutex<Option<(String, OwnedObjectPath)>>>;

struct AgentManager(AgentOwner);

#[zbus::interface(name = "org.bluez.AgentManager1")]
impl AgentManager {
    fn register_agent(&self, #[zbus(header)] h: zbus::message::Header<'_>, path: OwnedObjectPath, capability: String) {
        assert_eq!(capability, "KeyboardDisplay");
        *self.0.lock().unwrap() = Some((h.sender().unwrap().to_string(), path));
    }
    fn unregister_agent(&self, _path: OwnedObjectPath) {
        *self.0.lock().unwrap() = None;
    }
}

#[derive(Default)]
struct Phone {
    agent: AgentOwner,
    paired: bool,
    trusted: bool,
    connected: bool,
}

#[zbus::interface(name = "org.bluez.Device1")]
impl Phone {
    async fn pair(&mut self, #[zbus(connection)] c: &zbus::Connection) -> zbus::fdo::Result<()> {
        let (owner, path) = self.agent.lock().unwrap().clone().expect("ohne Agent kein Koppeln");
        let device = ObjectPath::try_from(DEV).unwrap();
        let r = c.call_method(Some(owner.as_str()), &path, Some("org.bluez.Agent1"), "RequestConfirmation", &(device, 4711u32)).await;
        self.paired = r.is_ok();
        r.map(|_| ()).map_err(|_| zbus::fdo::Error::AuthFailed("abgelehnt".into()))
    }
    fn connect(&mut self) {
        self.connected = true;
    }
    fn disconnect(&mut self) {
        self.connected = false;
    }
    #[zbus(property)]
    fn address(&self) -> &str {
        "AA:BB:CC:DD:EE:01"
    }
    #[zbus(property)]
    fn name(&self) -> &str {
        "Handy"
    }
    #[zbus(property)]
    fn alias(&self) -> &str {
        "Handy"
    }
    #[zbus(property)]
    fn paired(&self) -> bool {
        self.paired
    }
    #[zbus(property)]
    fn connected(&self) -> bool {
        self.connected
    }
    #[zbus(property)]
    fn trusted(&self) -> bool {
        self.trusted
    }
    #[zbus(property)]
    fn set_trusted(&mut self, on: bool) {
        self.trusted = on;
    }
}

struct Wlan;

#[zbus::interface(name = "org.freedesktop.NetworkManager.Device")]
impl Wlan {
    #[zbus(property)]
    fn device_type(&self) -> u32 {
        2
    }
    #[zbus(signal)]
    async fn state_changed(e: &SignalEmitter<'_>, new: u32, old: u32, reason: u32) -> zbus::Result<()>;
}

type Settings = HashMap<String, HashMap<String, OwnedValue>>;

/// Nimmt Netze an wie NetworkManager; falsches Passwort endet mit „fehlgeschlagen, Grund 7“
struct Manager(Arc<Mutex<Vec<Settings>>>);

#[zbus::interface(name = "org.freedesktop.NetworkManager")]
impl Manager {
    fn get_devices(&self) -> Vec<OwnedObjectPath> {
        vec![OwnedObjectPath::try_from(format!("{NM}/Devices/1")).unwrap()]
    }
    async fn add_and_activate_connection(
        &self,
        #[zbus(connection)] c: &zbus::Connection,
        settings: Settings,
        device: OwnedObjectPath,
        _ap: OwnedObjectPath,
    ) -> (OwnedObjectPath, OwnedObjectPath) {
        let secret = settings.get("802-1x").map_or_else(|| &settings["802-11-wireless-security"]["psk"], |x| &x["password"]);
        let password = String::try_from(secret.try_clone().unwrap()).unwrap();
        self.0.lock().unwrap().push(settings);
        let e = SignalEmitter::new(c, device).unwrap();
        let end = if password.starts_with("richtig") { (100, 90, 0) } else { (120, 60, 7) };
        for (new, old, reason) in [(30, 110, 60), (40, 30, 0), (50, 40, 0), end] {
            Wlan::state_changed(&e, new, old, reason).await.unwrap();
        }
        let path = |p: &str| OwnedObjectPath::try_from(format!("{NM}/{p}/1")).unwrap();
        (path("Settings"), path("ActiveConnection"))
    }
}

/// WLAN-Karte mit einem Zugangspunkt
struct Radio;

#[zbus::interface(name = "org.freedesktop.NetworkManager.Device.Wireless")]
impl Radio {
    fn get_all_access_points(&self) -> Vec<OwnedObjectPath> {
        vec![OwnedObjectPath::try_from(format!("{NM}/AccessPoint/1")).unwrap()]
    }
}

/// „Heim“ mit WPA2
struct AccessPoint;

#[zbus::interface(name = "org.freedesktop.NetworkManager.AccessPoint")]
impl AccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> Vec<u8> {
        b"Heim".to_vec()
    }
    #[zbus(property)]
    fn strength(&self) -> u8 {
        80
    }
    #[zbus(property)]
    fn flags(&self) -> u32 {
        1
    }
    #[zbus(property)]
    fn wpa_flags(&self) -> u32 {
        0
    }
    #[zbus(property)]
    fn rsn_flags(&self) -> u32 {
        0x188
    }
}

/// Gespeicherte Netze: Nummer → (Name, SSID, Betriebsart)
type Store = Arc<Mutex<std::collections::BTreeMap<u32, (&'static str, &'static str, &'static str)>>>;

struct SavedList(Store);

#[zbus::interface(name = "org.freedesktop.NetworkManager.Settings")]
impl SavedList {
    fn list_connections(&self) -> Vec<OwnedObjectPath> {
        self.0.lock().unwrap().keys().map(|n| OwnedObjectPath::try_from(format!("{NM}/Settings/{n}")).unwrap()).collect()
    }
}

struct Saved(Store, u32);

#[zbus::interface(name = "org.freedesktop.NetworkManager.Settings.Connection")]
impl Saved {
    fn get_settings(&self) -> HashMap<String, HashMap<String, zbus::zvariant::Value<'static>>> {
        let (id, ssid, mode) = self.0.lock().unwrap()[&self.1];
        let group = |v: Vec<(&str, zbus::zvariant::Value<'static>)>| v.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        HashMap::from([
            (
                "connection".into(),
                group(vec![("id", id.into()), ("uuid", format!("u{}", self.1).into()), ("type", "802-11-wireless".into())]),
            ),
            ("802-11-wireless".into(), group(vec![("ssid", ssid.as_bytes().to_vec().into()), ("mode", mode.into())])),
        ])
    }
    fn delete(&self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

struct Profile(Arc<Mutex<u32>>);

#[zbus::interface(name = "org.freedesktop.NetworkManager.Settings.Connection")]
impl Profile {
    fn delete(&self) {
        *self.0.lock().unwrap() += 1;
    }
}

struct Setup {
    _bus: Kill,
    addr: String,
    conn: zbus::blocking::Connection,
    dir: std::path::PathBuf,
}

/// Eigener Bus; `None` ohne dbus-daemon
fn setup(
    name: &str,
    serve: impl Fn(zbus::blocking::connection::Builder<'static>) -> zbus::blocking::connection::Builder<'static>,
) -> Option<Setup> {
    let mut bus = match Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn() {
        Ok(b) => Kill(b),
        Err(e) => {
            eprintln!("übersprungen, kein dbus-daemon: {e}");
            return None;
        }
    };
    let mut addr = String::new();
    BufReader::new(bus.0.stdout.take().unwrap()).read_line(&mut addr).unwrap();
    let addr = addr.trim().to_string();
    let conn = serve(zbus::blocking::connection::Builder::address(addr.as_str()).unwrap()).build().unwrap();
    // Kein echtes nmcli: Es soll nichts am Netz des Testrechners ändern
    let dir = std::env::temp_dir().join(format!("nocta-funk-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("nmcli"), "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(dir.join("nmcli"), std::fs::Permissions::from_mode(0o755)).unwrap();
    Some(Setup { _bus: bus, addr, conn, dir })
}

impl Setup {
    /// Ersatz-nmcli mit eigenem Verhalten
    fn nmcli(&self, script: &str) {
        std::fs::write(self.dir.join("nmcli"), format!("#!/bin/sh\n{script}\n")).unwrap();
    }

    fn ctl(&self, args: &[&str]) -> Kill {
        let child = Command::new(env!("CARGO_BIN_EXE_nocta-ctl"))
            .args(args)
            .env("DBUS_SYSTEM_BUS_ADDRESS", &self.addr)
            .env("PATH", &self.dir)
            .env("XDG_CONFIG_HOME", &self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Kill(child)
    }

    /// Eine Zeile hinein, letzte Zeile heraus
    fn ask(&self, args: &[&str], input: &str) -> Value {
        let mut p = self.ctl(args);
        writeln!(p.0.stdin.take().unwrap(), "{input}").unwrap();
        let last = BufReader::new(p.0.stdout.take().unwrap()).lines().map_while(Result::ok).last().unwrap();
        serde_json::from_str(&last).unwrap()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn pairs_a_phone_after_comparing_the_code() {
    let agent = AgentOwner::default();
    let Some(s) = setup("bt", |b| {
        b.serve_at("/", zbus::fdo::ObjectManager)
            .and_then(|b| b.serve_at("/org/bluez", AgentManager(agent.clone())))
            .and_then(|b| b.serve_at("/org/bluez/hci0", Adapter(false)))
            .and_then(|b| b.serve_at(DEV, Phone { agent: agent.clone(), ..Default::default() }))
            .and_then(|b| b.name("org.bluez"))
            .unwrap()
    }) else {
        return;
    };
    let off = s.ask(&["bluetooth"], "");
    assert_eq!((&off["present"], &off["enabled"], &off["devices"]), (&json!(true), &json!(false), &json!([])));
    let refused = s.ask(&["bluetooth", "pair", "AA:BB:CC:DD:EE:01"], "");
    assert!(refused["message"].as_str().unwrap().contains("ausgeschaltet"), "{refused}");
    s.conn.object_server().interface::<_, Adapter>("/org/bluez/hci0").unwrap().get_mut().0 = true;
    assert_eq!(s.ask(&["bluetooth"], "")["devices"][0]["paired"], false);

    for (answer, ok) in [("no", false), ("yes", true)] {
        let mut p = s.ctl(&["bluetooth", "pair", "aa:bb:cc:dd:ee:01"]);
        let mut lines = BufReader::new(p.0.stdout.take().unwrap()).lines();
        let asked: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(asked, json!({"event": "confirm", "code": "004711"}), "Code mit führenden Nullen");
        writeln!(p.0.stdin.as_mut().unwrap(), "{answer}").unwrap();
        let done: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(done["ok"], ok, "{done}");
        let phone = s.conn.object_server().interface::<_, Phone>(DEV).unwrap();
        let phone = phone.get();
        assert_eq!((phone.paired, phone.trusted, phone.connected), (ok, ok, ok), "Antwort {answer}");
        assert!(agent.lock().unwrap().is_none(), "Agent wieder abgemeldet");
    }
    assert_eq!(s.ask(&["bluetooth"], "")["devices"][0]["connected"], true);
    assert_eq!(s.ask(&["bluetooth", "disconnect", "AA:BB:CC:DD:EE:01"], "")["ok"], true);
    assert_eq!(s.ask(&["bluetooth"], "")["devices"][0]["connected"], false);
}

#[test]
fn joins_a_school_network_with_a_user_name() {
    let (asked, deleted) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(0)));
    let Some(s) = setup("nm", |b| {
        b.serve_at(NM, Manager(asked.clone()))
            .and_then(|b| b.serve_at(format!("{NM}/Devices/1"), Wlan))
            .and_then(|b| b.serve_at(format!("{NM}/Settings/1"), Profile(deleted.clone())))
            .and_then(|b| b.name("org.freedesktop.NetworkManager"))
            .unwrap()
    }) else {
        return;
    };
    let school = |pw: &str| json!({"ssid": "Schulnetz", "security": "enterprise", "user": "max", "password": pw}).to_string();
    let wrong = s.ask(&["wifi", "join"], &school("falsch"));
    assert_eq!(wrong["ok"], false);
    assert!(wrong["message"].as_str().unwrap().contains("Benutzername"), "{wrong}");
    assert_eq!(*deleted.lock().unwrap(), 1, "kein kaputtes Profil bleibt zurück");
    assert_eq!(s.ask(&["wifi", "join"], &school("richtig")), json!({"ok": true, "message": "Verbunden mit Schulnetz", "password": false}));
    assert_eq!(*deleted.lock().unwrap(), 1);
    let sent = asked.lock().unwrap();
    assert_eq!(<&str>::try_from(&sent[1]["802-11-wireless-security"]["key-mgmt"]).unwrap(), "wpa-eap");
    assert_eq!(<&str>::try_from(&sent[1]["802-1x"]["identity"]).unwrap(), "max");
    drop(sent);
    assert!(s.ask(&["wifi", "join"], "kein json")["message"].as_str().unwrap().contains("Sicherheit"));
}

#[test]
fn wifi_state_comes_without_a_scan_and_names_the_real_problem() {
    let Some(s) = setup("zustand", |b| b) else { return };
    // Nur „--rescan no“ liefert ein Netz: `wifi now` darf nicht auf eine Suche warten
    s.nmcli(r#"case "$*" in *"WIFI radio"*) echo enabled;; *"--rescan no") echo "*:Zuhause:88:WPA2";; esac"#);
    let now = s.ask(&["wifi", "now"], "");
    assert_eq!((&now["enabled"], &now["networks"][0]["ssid"]), (&json!(true), &json!("Zuhause")), "{now}");
    assert_eq!(s.ask(&["wifi", "rescan"], "")["networks"], json!([]));

    s.nmcli("echo 'Error: NetworkManager is not running.' >&2; exit 8");
    assert_eq!(s.ask(&["wifi"], ""), json!({"ok": false, "error": "NetworkManager läuft nicht"}));
    s.nmcli("echo 'Error: Zeit abgelaufen' >&2; exit 1");
    assert_eq!(s.ask(&["wifi"], "")["error"], "NetworkManager antwortet nicht: Zeit abgelaufen");
    std::fs::remove_file(s.dir.join("nmcli")).unwrap();
    assert_eq!(s.ask(&["wifi"], "")["error"], "NetworkManager (nmcli) nicht gefunden");
}

#[test]
fn reading_the_state_never_scans() {
    let Some(s) = setup("leiste", |b| b) else { return };
    // Wie das echte nmcli: Ohne „--rescan no“ wartet die Netzliste auf eine Suche
    s.nmcli(
        r#"case "$*" in *"WIFI,CONNECTIVITY general"*) echo enabled:full;; *"dev wifi list --rescan no") echo yes:Zuhause;;
        *"dev wifi"*) /bin/sleep 20;; esac"#,
    );
    let start = std::time::Instant::now();
    assert_eq!(s.ask(&["state"], "")["wifi"], json!({"enabled": true, "ssid": "Zuhause"}));
    assert!(start.elapsed().as_secs() < 15, "nocta-ctl state wartet auf eine WLAN-Suche");
}

#[test]
fn wifi_can_go_before_the_cable() {
    let Some(s) = setup("vorrang", |b| b) else { return };
    let log = s.dir.join("log");
    s.nmcli(&format!(
        r#"case "$*" in *"AUTOCONNECT-PRIORITY"*) echo 802-11-wireless:yes:0:5:yes:Heim; echo 802-11-wireless:yes:0:4:no:Oma;;
        *"STATE,CONNECTION device") echo wlan0:wifi:connected:Heim; echo eth0:ethernet:connected:Kabel;;
        *"route-metric connection show"*) echo ipv4.route-metric:-1; echo ipv6.route-metric:-1;;
        *"WIFI radio") echo enabled;; *modify*|*reapply*) echo "$*" >> {};; esac"#,
        log.display()
    ));
    assert_eq!(s.ask(&["wifi", "now"], "")["link"], "wired", "Kabel hat zuerst Vorrang");
    assert_eq!(s.ask(&["wifi", "link", "wifi"], ""), json!({"ok": true}));
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "connection modify id Oma ipv4.route-metric 50 ipv6.route-metric 50",
            "connection modify id Heim ipv4.route-metric 50 ipv6.route-metric 50",
            "device reapply wlan0",
        ]
    );
    assert_eq!(s.ask(&["wifi", "now"], "")["link"], "wifi");
}

#[test]
fn a_wrong_password_leaves_nothing_behind_and_forgetting_removes_every_profile() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    // 1: von NetworkManager angelegt wie ein neues Profil; 2 und 3: alte Reste, das zweite heißt anders als das Netz
    let store: Store = Arc::new(Mutex::new(
        [
            (2, ("Heim", "Heim", "infrastructure")),
            (3, ("Heim 1", "Heim", "infrastructure")),
            (4, ("Heim", "Heim", "ap")),
            (5, ("Oma", "Oma", "infrastructure")),
        ]
        .into(),
    ));
    let deleted = Arc::new(Mutex::new(0));
    let Some(s) = setup("passwort", |b| {
        let mut b = b
            .serve_at(NM, Manager(asked.clone()))
            .and_then(|b| b.serve_at(format!("{NM}/Devices/1"), Wlan))
            .and_then(|b| b.serve_at(format!("{NM}/Devices/1"), Radio))
            .and_then(|b| b.serve_at(format!("{NM}/AccessPoint/1"), AccessPoint))
            .and_then(|b| b.serve_at(format!("{NM}/Settings"), SavedList(store.clone())))
            .and_then(|b| b.serve_at(format!("{NM}/Settings/1"), Profile(deleted.clone())))
            .unwrap();
        for n in 2..=5 {
            b = b.serve_at(format!("{NM}/Settings/{n}"), Saved(store.clone(), n)).unwrap();
        }
        b.name("org.freedesktop.NetworkManager").unwrap()
    }) else {
        return;
    };
    // Zu kurz: Antwort ohne Verbindungsversuch
    let short = s.ask(&["wifi", "connect", "Heim"], "kurz");
    assert!(short["message"].as_str().unwrap().contains("8 Zeichen") && short["password"] == true, "{short}");
    assert!(asked.lock().unwrap().is_empty());

    let wrong = s.ask(&["wifi", "connect", "Heim"], "falsch-zügig");
    assert_eq!(wrong, json!({"ok": false, "message": "Das Passwort stimmt nicht. Groß- und Kleinschreibung zählt.", "password": true}));
    assert_eq!(*deleted.lock().unwrap(), 1, "kein Profil mit falschem Passwort bleibt zurück");
    assert_eq!(s.ask(&["wifi", "connect", "Heim"], "richtig-Zügig")["ok"], true);
    {
        let sent = asked.lock().unwrap();
        let psk = |i: usize| <&str>::try_from(&sent[i]["802-11-wireless-security"]["psk"]).unwrap().to_string();
        assert_eq!((psk(0), psk(1)), ("falsch-zügig".into(), "richtig-Zügig".into()), "jede Eingabe zählt für sich");
    }
    assert_eq!(s.ask(&["wifi", "connect", "Fort"], "richtig-richtig")["message"], "Das Netz ist nicht mehr in Reichweite.");

    assert_eq!(s.ask(&["wifi", "forget", "Heim"], ""), json!({"ok": true}));
    assert_eq!(store.lock().unwrap().keys().copied().collect::<Vec<_>>(), [4, 5], "Hotspot und andere Netze bleiben");
}
