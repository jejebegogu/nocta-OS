//! Bluetooth (D-148): an/aus, suchen, koppeln, verbinden, entfernen. Alles über BlueZ auf dem
//! Systembus, ohne `bluetoothctl` (dessen Ausgabe ist für Menschen gedacht und fragt beim Koppeln
//! interaktiv nach).
//!
//! Aus heißt: Adapter aus und Funk gesperrt (`/dev/rfkill`). Die Sperre merkt sich systemd-rfkill
//! über den Neustart, sonst schaltete BlueZ den Adapter beim Hochfahren wieder ein.

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value as Var};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const AGENT_PATH: &str = "/org/nocta/bluetooth/agent";
/// So lange darf der Mensch zum Vergleichen des Codes brauchen (BlueZ bricht nach 60 s ab)
const ANSWER_TIMEOUT: Duration = Duration::from_secs(55);

type Props = HashMap<String, OwnedValue>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub address: String,
    pub name: String,
    /// Symbolname von BlueZ, z. B. „audio-headphones“, leer = unbekannt
    pub icon: String,
    pub paired: bool,
    pub connected: bool,
    pub battery: Option<u8>,
    /// Empfangsstärke in dBm, nur während und kurz nach der Suche
    pub rssi: Option<i16>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub path: String,
    pub powered: bool,
    pub discovering: bool,
}

/// Kurzfassung für das Kontrollzentrum
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub enabled: bool,
    /// Namen verbundener Geräte
    pub connected: Vec<String>,
}

fn string(p: &Props, k: &str) -> String {
    p.get(k).and_then(|v| <&str>::try_from(v).ok()).unwrap_or_default().to_string()
}

fn flag(p: &Props, k: &str) -> bool {
    p.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

/// Erster Adapter und seine Geräte. Fremde Geräte ohne Namen fallen weg (davon funken in jedem Haus
/// Dutzende); Sortierung: verbunden, gekoppelt, dann nach Empfang.
fn parse(objects: &Objects) -> Option<(Adapter, Vec<Device>)> {
    let mut adapters: Vec<_> = objects.iter().filter_map(|(path, i)| Some((path.as_str(), i.get(ADAPTER)?))).collect();
    adapters.sort_by_key(|a| a.0);
    let (path, p) = adapters.first()?;
    let adapter = Adapter { path: path.to_string(), powered: flag(p, "Powered"), discovering: flag(p, "Discovering") };
    let inside = format!("{path}/");
    let mut devices: Vec<Device> = objects
        .iter()
        .filter(|(path, _)| path.as_str().starts_with(&inside))
        .filter_map(|(_, i)| {
            let d = i.get(DEVICE)?;
            let paired = flag(d, "Paired");
            // „Alias“ ist der Name oder, wenn keiner bekannt ist, die Adresse mit Strichen
            let name = if d.contains_key("Name") || paired { string(d, "Alias") } else { String::new() };
            let name = if name.is_empty() { string(d, "Name") } else { name };
            (!name.is_empty()).then(|| Device {
                address: string(d, "Address"),
                name,
                icon: string(d, "Icon"),
                paired,
                connected: flag(d, "Connected"),
                battery: i.get(BATTERY).and_then(|b| b.get("Percentage")).and_then(|v| u8::try_from(v).ok()),
                rssi: d.get("RSSI").and_then(|v| i16::try_from(v).ok()),
            })
        })
        .collect();
    devices.sort_by(|a, b| {
        (b.connected, b.paired, b.rssi.unwrap_or(i16::MIN))
            .cmp(&(a.connected, a.paired, a.rssi.unwrap_or(i16::MIN)))
            .then(a.name.cmp(&b.name))
    });
    Some((adapter, devices))
}

/// Steckt Bluetooth im Rechner? Auch ein gesperrter Funk zählt: Manche Laptops nehmen den Adapter
/// dann ganz vom Bus.
fn hardware(root: &Path) -> bool {
    let list = |d: &str| std::fs::read_dir(root.join(d)).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    !list("sys/class/bluetooth").is_empty()
        || list("sys/class/rfkill").iter().any(|p| std::fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "bluetooth"))
}

fn bus(timeout: Duration) -> Result<Connection, String> {
    zbus::blocking::connection::Builder::system()
        .and_then(|b| b.method_timeout(timeout).build())
        .map_err(|_| tr("Systembus nicht erreichbar.").to_string())
}

/// Läuft der Bluetooth-Dienst? Fragt nur den Bus, startet ihn also nicht.
fn running(c: &Connection) -> bool {
    c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(BLUEZ,))
        .and_then(|m| m.body().deserialize::<bool>())
        .unwrap_or(false)
}

fn read(c: &Connection) -> Option<(Adapter, Vec<Device>)> {
    if !running(c) {
        return None;
    }
    let m = c.call_method(Some(BLUEZ), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).ok()?;
    parse(&m.body().deserialize().ok()?)
}

/// Zustand fürs Kontrollzentrum; `None` ohne Bluetooth im Rechner
pub fn status() -> Option<Status> {
    match bus(Duration::from_secs(2)).ok().as_ref().and_then(read) {
        Some((a, devices)) => {
            let connected = if a.powered { devices.into_iter().filter(|d| d.connected).map(|d| d.name).collect() } else { Vec::new() };
            Some(Status { enabled: a.powered, connected })
        }
        None => hardware(Path::new("/")).then(|| Status { enabled: false, connected: Vec::new() }),
    }
}

/// Zustand für die Einstellungen (`nocta-ctl bluetooth`)
pub fn state_json() -> Value {
    let found = bus(Duration::from_secs(3)).ok().as_ref().and_then(read);
    let present = found.is_some() || hardware(Path::new("/"));
    let (enabled, discovering, devices) = found.map_or((false, false, Vec::new()), |(a, d)| (a.powered, a.discovering, d));
    json!({
        "present": present,
        "enabled": enabled,
        "discovering": discovering,
        "devices": devices.iter().filter(|_| enabled).map(|d| json!({
            "address": d.address, "name": d.name, "icon": d.icon, "paired": d.paired,
            "connected": d.connected, "battery": d.battery,
        })).collect::<Vec<_>>(),
    })
}

/// Funksperre für alle Bluetooth-Adapter setzen oder lösen (struct rfkill_event: idx, type = 2
/// Bluetooth, op = 3 alle ändern, soft, hard). Ohne Gerätedatei oder Rechte passiert nichts; dann
/// zählt allein der Adapterzustand.
fn rfkill(block: bool) {
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("/dev/rfkill") {
        let _ = f.write_all(&[0, 0, 0, 0, 2, 3, block as u8, 0]);
    }
}

fn set_property(c: &Connection, path: &str, iface: &str, name: &str, v: Var<'_>) -> Result<(), String> {
    c.call_method(Some(BLUEZ), path, Some("org.freedesktop.DBus.Properties"), "Set", &(iface, name, v)).map(|_| ()).map_err(|e| explain(&e))
}

pub fn set_power(on: bool) -> Result<(), String> {
    let c = bus(Duration::from_secs(8))?;
    if !on {
        let r = match read(&c) {
            Some((a, _)) if a.powered => set_property(&c, &a.path, ADAPTER, "Powered", false.into()),
            _ => Ok(()),
        };
        rfkill(true);
        return r;
    }
    rfkill(false);
    if !running(&c) {
        // Dienst abgeschaltet: einschalten braucht Verwaltungsrechte, polkit fragt nach
        let ok = std::process::Command::new("nocta-sysconf")
            .args(["set", "hardware.bluetooth", "true"])
            .stdout(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return Err(tr("Der Bluetooth-Dienst ließ sich nicht starten.").into());
        }
    }
    // Nach Dienststart und Entsperren meldet sich der Adapter erst nach einem Moment
    let end = Instant::now() + Duration::from_secs(8);
    let mut last = tr("Kein Bluetooth-Adapter gefunden.").to_string();
    while Instant::now() < end {
        if let Some((a, _)) = read(&c) {
            if a.powered {
                return Ok(());
            }
            match set_property(&c, &a.path, ADAPTER, "Powered", true.into()) {
                Ok(()) => return Ok(()),
                Err(e) => last = e,
            }
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err(last)
}

/// Eingeschalteter Adapter oder ein Satz, warum nicht
fn adapter(c: &Connection) -> Result<(Adapter, Vec<Device>), String> {
    let (a, d) = read(c).ok_or(tr("Bluetooth ist nicht verfügbar."))?;
    if a.powered {
        Ok((a, d))
    } else {
        Err(tr("Bluetooth ist ausgeschaltet.").into())
    }
}

/// Nach Geräten suchen. BlueZ sucht nur, solange der Auftraggeber am Bus hängt, deshalb wartet der
/// Aufruf; gefundene Geräte stehen sofort in [`state_json`].
pub fn scan(time: Duration) -> Result<(), String> {
    let c = bus(Duration::from_secs(8))?;
    let (a, _) = adapter(&c)?;
    c.call_method(Some(BLUEZ), a.path.as_str(), Some(ADAPTER), "StartDiscovery", &()).map_err(|e| explain(&e))?;
    std::thread::sleep(time);
    let _ = c.call_method(Some(BLUEZ), a.path.as_str(), Some(ADAPTER), "StopDiscovery", &());
    Ok(())
}

fn device_path(adapter: &Adapter, address: &str) -> Result<String, String> {
    let ok = address.len() == 17 && address.split(':').all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()));
    if !ok {
        return Err(tr("Ungültige Bluetooth-Adresse.").into());
    }
    Ok(format!("{}/dev_{}", adapter.path, address.to_uppercase().replace(':', "_")))
}

/// Fragen von BlueZ beim Koppeln (org.bluez.Agent1): schreibt sie als JSON-Zeile auf stdout und
/// holt die Antwort von stdin.
struct Agent {
    answers: Mutex<mpsc::Receiver<bool>>,
}

fn event(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}").and_then(|_| out.flush());
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}

    fn cancel(&self) {}

    /// Zahl auf beiden Geräten vergleichen (Handys)
    fn request_confirmation(&self, _device: OwnedObjectPath, passkey: u32) -> zbus::fdo::Result<()> {
        let answers = self.answers.lock().unwrap();
        event(json!({"event": "confirm", "code": format!("{passkey:06}")}));
        match answers.recv_timeout(ANSWER_TIMEOUT) {
            Ok(true) => Ok(()),
            _ => Err(zbus::fdo::Error::AccessDenied("abgelehnt".into())),
        }
    }

    /// Zahl auf dem anderen Gerät eintippen (Tastaturen); kommt nach jeder Taste erneut
    fn display_passkey(&self, _device: OwnedObjectPath, passkey: u32, entered: u16) {
        event(json!({"event": "type", "code": format!("{passkey:06}"), "entered": entered}));
    }

    fn display_pin_code(&self, _device: OwnedObjectPath, pincode: String) {
        event(json!({"event": "type", "code": pincode, "entered": 0}));
    }

    /// Alte Geräte ohne Anzeige haben fast immer 0000
    fn request_pin_code(&self, _device: OwnedObjectPath) -> String {
        "0000".into()
    }

    fn request_passkey(&self, _device: OwnedObjectPath) -> u32 {
        0
    }

    // Der Mensch hat „Koppeln“ gerade selbst geklickt
    fn request_authorization(&self, _device: OwnedObjectPath) {}

    fn authorize_service(&self, _device: OwnedObjectPath, _uuid: String) {}
}

/// Koppeln, als vertraut merken (verbindet sich künftig von selbst) und verbinden.
pub fn pair(address: &str) -> Result<String, String> {
    let c = bus(Duration::from_secs(70))?;
    let (a, _) = adapter(&c)?;
    let path = device_path(&a, address)?;
    let known = |c: &Connection| read(c).is_some_and(|(_, d)| d.iter().any(|d| d.address.eq_ignore_ascii_case(address)));
    if !known(&c) {
        // Gefundene Geräte vergisst BlueZ kurz nach der Suche wieder: noch einmal suchen
        c.call_method(Some(BLUEZ), a.path.as_str(), Some(ADAPTER), "StartDiscovery", &()).map_err(|e| explain(&e))?;
        let end = Instant::now() + Duration::from_secs(15);
        while !known(&c) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(400));
        }
        let _ = c.call_method(Some(BLUEZ), a.path.as_str(), Some(ADAPTER), "StopDiscovery", &());
        if !known(&c) {
            return Err(tr("Gerät nicht gefunden. Ist es im Kopplungsmodus?").into());
        }
    }
    let (tx, answers) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let answer = match line.trim() {
                "yes" => true,
                "no" => false,
                _ => continue,
            };
            if tx.send(answer).is_err() {
                return;
            }
        }
    });
    let agent = zbus::zvariant::ObjectPath::try_from(AGENT_PATH).unwrap();
    c.object_server().at(&agent, Agent { answers: Mutex::new(answers) }).map_err(|e| e.to_string())?;
    c.call_method(Some(BLUEZ), "/org/bluez", Some("org.bluez.AgentManager1"), "RegisterAgent", &(&agent, "KeyboardDisplay"))
        .map_err(|e| explain(&e))?;
    let paired = match c.call_method(Some(BLUEZ), path.as_str(), Some(DEVICE), "Pair", &()) {
        Ok(_) => Ok(()),
        Err(zbus::Error::MethodError(name, ..)) if name.ends_with("AlreadyExists") => Ok(()),
        Err(e) => Err(explain(&e)),
    };
    let result = paired.and_then(|_| {
        let _ = set_property(&c, &path, DEVICE, "Trusted", true.into());
        match c.call_method(Some(BLUEZ), path.as_str(), Some(DEVICE), "Connect", &()) {
            Ok(_) => Ok(tr("Gekoppelt und verbunden").to_string()),
            Err(e) => Err(tf!("Gekoppelt, aber nicht verbunden. {}", "Paired, but not connected. {}", explain(&e))),
        }
    });
    let _ = c.call_method(Some(BLUEZ), "/org/bluez", Some("org.bluez.AgentManager1"), "UnregisterAgent", &(&agent,));
    result
}

fn device_call(address: &str, method: &str) -> Result<(), String> {
    let c = bus(Duration::from_secs(45))?;
    let (a, _) = adapter(&c)?;
    let path = device_path(&a, address)?;
    c.call_method(Some(BLUEZ), path.as_str(), Some(DEVICE), method, &()).map(|_| ()).map_err(|e| explain(&e))
}

pub fn connect(address: &str) -> Result<String, String> {
    device_call(address, "Connect").map(|_| tr("Verbunden").into())
}

pub fn disconnect(address: &str) -> Result<String, String> {
    device_call(address, "Disconnect").map(|_| tr("Getrennt").into())
}

/// Kopplung löschen
pub fn forget(address: &str) -> Result<String, String> {
    let c = bus(Duration::from_secs(8))?;
    let (a, _) = adapter(&c)?;
    let path = device_path(&a, address)?;
    let device = zbus::zvariant::ObjectPath::try_from(path.as_str()).map_err(|e| e.to_string())?;
    c.call_method(Some(BLUEZ), a.path.as_str(), Some(ADAPTER), "RemoveDevice", &(device,))
        .map(|_| tr("Entfernt").into())
        .map_err(|e| explain(&e))
}

/// BlueZ-Fehler in einen verständlichen Satz übersetzen
fn explain(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, text, _) => explain_error(name.as_str(), text.as_deref().unwrap_or("")),
        zbus::Error::InputOutput(_) => tr("Das Gerät antwortet nicht.").into(),
        e => tf!("Bluetooth-Fehler: {e}", "Bluetooth error: {e}"),
    }
}

fn explain_error(name: &str, text: &str) -> String {
    let kind = name.rsplit('.').next().unwrap_or("");
    match kind {
        "AuthenticationFailed" => tr("Kopplung fehlgeschlagen: Code falsch oder vom Gerät abgelehnt.").into(),
        "AuthenticationCanceled" | "AuthenticationRejected" => tr("Kopplung abgebrochen.").into(),
        "AuthenticationTimeout" | "NoReply" => tr("Keine Antwort vom Gerät.").into(),
        "ConnectionAttemptFailed" => tr("Gerät nicht erreichbar. Ist es an, in der Nähe und im Kopplungsmodus?").into(),
        "InProgress" => tr("Es läuft schon ein Vorgang mit diesem Gerät.").into(),
        "Blocked" => tr("Der Funk ist gesperrt (Flugmodus oder Schalter am Gerät).").into(),
        "DoesNotExist" | "UnknownObject" | "UnknownMethod" => tr("Das Gerät ist nicht mehr da. Bitte neu suchen.").into(),
        _ if text.contains("page-timeout") || text.contains("abort-by-remote") || text.contains("Host is down") => {
            tr("Gerät nicht erreichbar. Ist es an und in der Nähe?").into()
        }
        _ if text.contains("profile-unavailable") => tr("Nocta kann mit dieser Art Gerät keine Verbindung halten.").into(),
        _ if text.is_empty() => tf!("Bluetooth-Fehler ({kind}).", "Bluetooth error ({kind})."),
        _ => tf!("Bluetooth-Fehler: {text}", "Bluetooth error: {text}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(list: &[(&str, Var<'_>)]) -> Props {
        list.iter().map(|(k, v)| (k.to_string(), v.try_to_owned().unwrap())).collect()
    }

    #[test]
    fn sorts_devices_and_hides_nameless_strangers() {
        let dev = |n: u8, p: Props, battery: Option<u8>| {
            let mut i = HashMap::from([(DEVICE.to_string(), p)]);
            if let Some(b) = battery {
                i.insert(BATTERY.into(), props(&[("Percentage", b.into())]));
            }
            (OwnedObjectPath::try_from(format!("/org/bluez/hci0/dev_{n}")).unwrap(), i)
        };
        let mut o: Objects = HashMap::from([
            dev(1, props(&[("Alias", "Fern".into()), ("Name", "Fern".into()), ("RSSI", (-90i16).into())]), None),
            dev(2, props(&[("Alias", "Nah".into()), ("Name", "Nah".into()), ("RSSI", (-40i16).into())]), None),
            dev(3, props(&[("Alias", "11-22-33-44-55-66".into()), ("RSSI", (-20i16).into())]), None),
            dev(4, props(&[("Alias", "Maus".into()), ("Name", "MX".into()), ("Paired", true.into())]), None),
            dev(
                5,
                props(&[("Alias", "Ohren".into()), ("Name", "x".into()), ("Paired", true.into()), ("Connected", true.into())]),
                Some(70),
            ),
        ]);
        assert!(parse(&o).is_none(), "ohne Adapter kein Bluetooth");
        o.insert(
            OwnedObjectPath::try_from("/org/bluez/hci0").unwrap(),
            HashMap::from([(ADAPTER.to_string(), props(&[("Powered", true.into())]))]),
        );
        let (a, d) = parse(&o).unwrap();
        assert!(a.powered && !a.discovering);
        assert_eq!(d.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Ohren", "Maus", "Nah", "Fern"]);
        assert_eq!(d[0].battery, Some(70));
    }

    #[test]
    fn device_paths_only_for_real_addresses() {
        let a = Adapter { path: "/org/bluez/hci0".into(), powered: true, discovering: false };
        assert_eq!(device_path(&a, "aa:bb:cc:dd:ee:01").unwrap(), "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01");
        for bad in ["", "../../x", "aa:bb:cc:dd:ee", "aa:bb:cc:dd:ee:zz"] {
            assert!(device_path(&a, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hardware_counts_blocked_radio() {
        let root = std::env::temp_dir().join(format!("nocta-bt-{}", std::process::id()));
        assert!(!hardware(&root));
        std::fs::create_dir_all(root.join("sys/class/rfkill/rfkill0")).unwrap();
        std::fs::write(root.join("sys/class/rfkill/rfkill0/type"), "wlan\n").unwrap();
        assert!(!hardware(&root));
        std::fs::write(root.join("sys/class/rfkill/rfkill0/type"), "bluetooth\n").unwrap();
        assert!(hardware(&root));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn explains_errors() {
        assert!(explain_error("org.bluez.Error.AuthenticationCanceled", "").contains("abgebrochen"));
        assert!(explain_error("org.bluez.Error.Failed", "br-connection-page-timeout").contains("nicht erreichbar"));
        assert!(explain_error("org.bluez.Error.Failed", "seltsam").contains("seltsam"));
    }
}
