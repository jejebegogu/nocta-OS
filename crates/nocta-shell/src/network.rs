//! Netzwerke: WLAN-Liste, Verbinden mit Passwort, Trennen, kabelgebundene Verbindung (D-051).
//!
//! Alles über NetworkManager (`nmcli`). Das Passwort geht über die Standardeingabe an
//! `nmcli --ask`, nie als Argument (sonst stünde es in der Prozessliste).
//!
//! Versteckte Netze und WPA-Enterprise (Schule, Uni, Firma) legt [`join`] direkt über D-Bus an
//! (D-148): `nmcli dev wifi connect` kann kein 802.1X, und `nmcli connection add` nähme das
//! Passwort nur als Argument. Netze mit Anmeldeseite im Browser erkennt NetworkManager über seine
//! Verbindungsprüfung ([`portal`], [`watch_portal`]).

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedObjectPath, Value as Var};

#[derive(Debug, Clone, PartialEq)]
pub struct WifiNet {
    pub ssid: String,
    pub signal: u8,
    /// Leer = offen, sonst z. B. „WPA2“, „WPA3“
    pub security: String,
    pub active: bool,
    /// Für dieses Netz gibt es schon ein gespeichertes Profil (kein Passwort nötig)
    pub known: bool,
}

/// Eine `nmcli -t`-Zeile in Felder teilen (`\\:` ist ein Doppelpunkt im Feld, `\\\\` ein Backslash).
pub fn split_terse(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut esc = false;
    for c in line.chars() {
        if esc {
            out.last_mut().unwrap().push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == ':' {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out
}

/// `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list` zerlegen. Versteckte Netze (leere
/// SSID) fallen weg, doppelte SSIDs (mehrere Zugangspunkte) werden zum stärksten zusammengefasst.
/// `known`: Namen gespeicherter WLAN-Profile. Sortierung: verbunden, dann nach Signal.
pub fn parse_wifi_list(text: &str, known: &[String]) -> Vec<WifiNet> {
    let mut nets: Vec<WifiNet> = Vec::new();
    for line in text.lines() {
        let f = split_terse(line);
        if f.len() < 4 || f[1].is_empty() {
            continue;
        }
        let n = WifiNet {
            active: f[0].trim() == "*",
            ssid: f[1].clone(),
            signal: f[2].trim().parse().unwrap_or(0),
            security: f[3].trim().replace("--", ""),
            known: known.iter().any(|k| k == &f[1]),
        };
        match nets.iter_mut().find(|x| x.ssid == n.ssid) {
            Some(x) => {
                x.active |= n.active;
                if n.signal > x.signal {
                    x.signal = n.signal;
                    x.security = n.security;
                }
            }
            None => nets.push(n),
        }
    }
    nets.sort_by(|a, b| b.active.cmp(&a.active).then(b.signal.cmp(&a.signal)));
    nets
}

/// `nmcli -t -f NAME,TYPE connection show` → Namen der WLAN-Profile
pub fn parse_known(text: &str) -> Vec<String> {
    text.lines().map(split_terse).filter(|f| f.len() >= 2 && f[1] == "802-11-wireless").map(|f| f[0].clone()).collect()
}

/// `nmcli` mit englischen Meldungen (Zustände und Fehler werden ausgewertet), aber UTF-8 für Netznamen.
pub(crate) fn nmcli() -> std::process::Command {
    let mut cmd = std::process::Command::new("nmcli");
    cmd.env("LC_ALL", "C.UTF-8").env_remove("LANGUAGE");
    cmd
}

/// `nmcli -t -f TYPE,STATE device` → Zustand der WLAN-Karte: „missing“ (keine erkannt),
/// „unavailable“ (da, kann aber nicht suchen: Funk aus, wpa_supplicant oder Firmware fehlt), „ready“.
pub fn wifi_device(text: &str) -> &'static str {
    let states: Vec<String> = text.lines().map(split_terse).filter(|f| f.len() >= 2 && f[0] == "wifi").map(|f| f[1].clone()).collect();
    if states.is_empty() {
        "missing"
    } else if states.iter().all(|s| s == "unavailable" || s == "unmanaged") {
        "unavailable"
    } else {
        "ready"
    }
}

fn run(args: &[&str]) -> Option<String> {
    let out = nmcli().args(args).stderr(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Seite für die Anmeldung im Browser: unverschlüsselt, damit der Router umleiten kann. Dieselbe
/// Adresse nutzt die Verbindungsprüfung (usr/lib/NetworkManager/conf.d/20-nocta-anmeldeseite.conf).
pub const PORTAL_URL: &str = "http://network-test.debian.org/nm";

/// Verlangt das aktuelle Netz eine Anmeldung im Browser? `check` fragt frisch nach (dauert kurz).
pub fn portal(check: bool) -> bool {
    let mut args = vec!["-t", "-w", "8", "networking", "connectivity"];
    if check {
        args.push("check");
    }
    run(&args).is_some_and(|t| t.trim() == "portal")
}

/// Warum NetworkManager nicht antwortet, für die Einstellungen. `out` ist ein fehlgeschlagener Aufruf.
fn failure(out: std::io::Result<std::process::Output>) -> String {
    match out {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => tr("NetworkManager (nmcli) nicht gefunden").into(),
        Err(e) => tf!("NetworkManager antwortet nicht: {e}", "NetworkManager isn't responding: {e}"),
        // 8 = „NetworkManager is not running“ (nmcli(1), EXIT STATUS)
        Ok(o) if o.status.code() == Some(8) => tr("NetworkManager läuft nicht").into(),
        Ok(o) => {
            let text = String::from_utf8_lossy(&o.stderr);
            let e = text.lines().next().unwrap_or_default().trim_start_matches("Error: ").to_string();
            tf!("NetworkManager antwortet nicht: {e}", "NetworkManager isn't responding: {e}")
        }
    }
}

/// Wie die Netzliste entsteht (`--rescan` von nmcli)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scan {
    /// Nur Bekanntes, antwortet sofort
    No,
    /// Neu suchen, wenn die letzte Suche älter als 30 Sekunden ist
    Auto,
    /// Immer neu suchen; dauert auf echten Karten bis zu 15 Sekunden
    Yes,
}

/// Liste und Zustand als JSON (`nocta-ctl wifi`). Antwortet NetworkManager nicht: `{ok: false, error}`.
pub fn state_json(scan: Scan) -> Value {
    let radio = match nmcli().args(["-t", "-f", "WIFI", "radio"]).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        out => return json!({"ok": false, "error": failure(out)}),
    };
    let rescan = match scan {
        Scan::No => "no",
        Scan::Auto => "auto",
        Scan::Yes => "yes",
    };
    let known = run(&["-t", "-f", "NAME,TYPE", "connection", "show"]).map(|t| parse_known(&t)).unwrap_or_default();
    let list = run(&["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", rescan])
        .map(|t| parse_wifi_list(&t, &known))
        .unwrap_or_default();
    // Kabel: Geräte vom Typ ethernet mit Zustand
    let wired = run(&["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"])
        .map(|t| {
            t.lines()
                .map(split_terse)
                .filter(|f| f.len() >= 4 && f[1] == "ethernet")
                .map(|f| json!({"device": f[0], "connected": f[2].starts_with("connected") || f[2].starts_with("verbunden"), "connection": f[3]}))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    json!({
        "enabled": radio.trim() == "enabled",
        "device": wifi_device(&run(&["-t", "-f", "TYPE,STATE", "device"]).unwrap_or_default()),
        "networks": list.iter().map(|n| json!({"ssid": n.ssid, "signal": n.signal, "security": n.security, "active": n.active, "known": n.known, "enterprise": enterprise(&n.security)})).collect::<Vec<_>>(),
        "wired": wired,
        "portal": portal(false),
        "prefer": crate::wifi::prefer().id(),
        "link": crate::wifi::link().id(),
        "primary": primary(),
    })
}

/// Worüber das Internet gerade läuft: „wired“, „wifi“ oder leer (keins, VPN, anderes)
fn primary() -> &'static str {
    let bus = zbus::blocking::connection::Builder::system().and_then(|b| b.method_timeout(Duration::from_secs(2)).build());
    let kind: Option<String> = bus.ok().and_then(|c| property(&c, NM_PATH, NM, "PrimaryConnectionType"));
    match kind.as_deref() {
        Some("802-3-ethernet") => "wired",
        Some("802-11-wireless") => "wifi",
        _ => "",
    }
}

/// Anmeldung mit Benutzername (802.1X) statt mit einem gemeinsamen Passwort?
pub fn enterprise(security: &str) -> bool {
    security.contains("802.1X")
}

/// Bei NetworkManager gespeichertes Netz einschalten (auch versteckte und WPA-Enterprise)
fn activate_known(ssid: &str) -> (bool, String) {
    match nmcli().args(["-w", "45", "connection", "up", "id", ssid]).output() {
        Ok(o) if o.status.success() => (true, tf!("Verbunden mit {ssid}", "Connected to {ssid}")),
        Ok(o) => (false, explain(&String::from_utf8_lossy(&o.stderr))),
        Err(_) => (false, tr("nmcli nicht gefunden").into()),
    }
}

/// Mit einem WLAN verbinden. Ohne Passwort: offenes oder gespeichertes Netz. Ergebnis: (ok, Meldung).
pub fn connect(ssid: &str, password: Option<&str>) -> (bool, String) {
    use std::io::Write;
    if password.is_none() {
        let known = run(&["-t", "-f", "NAME,TYPE", "connection", "show"]).map(|t| parse_known(&t)).unwrap_or_default();
        if known.iter().any(|k| k == ssid) {
            return activate_known(ssid);
        }
    }
    let mut cmd = nmcli();
    if password.is_some() {
        cmd.arg("--ask");
    }
    cmd.args(["dev", "wifi", "connect", ssid])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let Ok(mut child) = cmd.spawn() else { return (false, tr("nmcli nicht gefunden").into()) };
    if let (Some(pw), Some(mut stdin)) = (password, child.stdin.take()) {
        let _ = writeln!(stdin, "{pw}");
    }
    let Ok(out) = child.wait_with_output() else { return (false, tr("nmcli antwortet nicht").into()) };
    let err = String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    if out.status.success() {
        return (true, tf!("Verbunden mit {ssid}", "Connected to {ssid}"));
    }
    (false, explain(&err))
}

/// Verschlüsselung eines von Hand eingegebenen Netzes
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Security {
    Open,
    /// Gemeinsames Passwort (WPA2 oder WPA3, NetworkManager nimmt das Beste)
    Personal,
    /// Benutzername und Passwort (802.1X)
    Enterprise,
}

/// Angaben für [`join`], von der Einstellungsseite als eine JSON-Zeile auf der Standardeingabe
#[derive(Debug, Clone, PartialEq)]
pub struct Join {
    pub ssid: String,
    pub hidden: bool,
    pub security: Security,
    pub password: String,
    pub user: String,
    /// Äußere, unverschlüsselt gesendete Kennung (z. B. „anonymous@uni.de“), leer = Benutzername
    pub anonymous: String,
    /// Name des Anmeldeservers. Gesetzt: Sein Zertifikat muss gültig sein und zum Namen passen.
    pub domain: String,
    /// Eigenes Stammzertifikat der Schule (Dateipfad), leer = Zertifikate des Systems
    pub ca_file: String,
    /// TTLS mit PAP statt PEAP mit MSCHAPv2
    pub ttls: bool,
}

impl Join {
    /// Angaben prüfen; Fehler als fertiger Satz für die Oberfläche
    pub fn from_json(v: &Value) -> Result<Join, String> {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let trimmed = |k: &str| text(k).trim().to_string();
        let j = Join {
            ssid: text("ssid"),
            hidden: v["hidden"].as_bool().unwrap_or(false),
            security: match v["security"].as_str() {
                Some("open") => Security::Open,
                Some("personal") => Security::Personal,
                Some("enterprise") => Security::Enterprise,
                _ => return Err(tr("Unbekannte Sicherheit.").into()),
            },
            password: text("password"),
            user: trimmed("user"),
            anonymous: trimmed("anonymous"),
            domain: trimmed("domain"),
            ca_file: trimmed("ca_file"),
            ttls: v["method"].as_str() == Some("ttls"),
        };
        if j.ssid.is_empty() {
            return Err(tr("Der Netzwerkname (SSID) fehlt.").into());
        }
        if j.ssid.len() > 32 {
            return Err(tr("Der Netzwerkname ist zu lang (höchstens 32 Byte).").into());
        }
        match j.security {
            // 64 Zeichen sind der fertige Schlüssel in Hexadezimalziffern
            Security::Personal if !(8..=64).contains(&j.password.len()) => {
                return Err(tr("Das Passwort hat bei WLAN mindestens 8 Zeichen.").into());
            }
            Security::Enterprise if j.user.is_empty() || j.password.is_empty() => {
                return Err(tr("Benutzername und Passwort fehlen.").into());
            }
            _ => {}
        }
        if !j.ca_file.is_empty() && !std::path::Path::new(&j.ca_file).is_file() {
            return Err(tr("Die Zertifikatsdatei gibt es nicht.").into());
        }
        Ok(j)
    }

    /// Verbindungsprofil für NetworkManager (`a{sa{sv}}`)
    fn settings(&self) -> HashMap<&'static str, HashMap<&'static str, Var<'_>>> {
        let mut out = HashMap::from([
            ("connection", HashMap::from([("id", Var::from(self.ssid.as_str())), ("type", Var::from("802-11-wireless"))])),
            (
                "802-11-wireless",
                HashMap::from([
                    ("ssid", Var::from(self.ssid.as_bytes().to_vec())),
                    ("mode", Var::from("infrastructure")),
                    ("hidden", Var::from(self.hidden)),
                ]),
            ),
        ]);
        match self.security {
            Security::Open => {}
            Security::Personal => {
                out.insert(
                    "802-11-wireless-security",
                    HashMap::from([("key-mgmt", Var::from("wpa-psk")), ("psk", Var::from(self.password.as_str()))]),
                );
            }
            Security::Enterprise => {
                out.insert("802-11-wireless-security", HashMap::from([("key-mgmt", Var::from("wpa-eap"))]));
                let mut x = HashMap::from([
                    ("eap", Var::from(vec![if self.ttls { "ttls" } else { "peap" }])),
                    ("phase2-auth", Var::from(if self.ttls { "pap" } else { "mschapv2" })),
                    ("identity", Var::from(self.user.as_str())),
                    ("password", Var::from(self.password.as_str())),
                ]);
                if !self.anonymous.is_empty() {
                    x.insert("anonymous-identity", Var::from(self.anonymous.as_str()));
                }
                if !self.domain.is_empty() {
                    x.insert("domain-suffix-match", Var::from(self.domain.as_str()));
                }
                if !self.ca_file.is_empty() {
                    x.insert("ca-cert", Var::from(format!("file://{}\0", self.ca_file).into_bytes()));
                } else if !self.domain.is_empty() {
                    x.insert("system-ca-certs", Var::from(true));
                }
                out.insert("802-1x", x);
            }
        }
        out
    }
}

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const NM_ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
/// Länger als NetworkManager auf eine Adresse wartet (45 s)
const JOIN_TIMEOUT: Duration = Duration::from_secs(65);

fn property<T: TryFrom<zbus::zvariant::OwnedValue>>(c: &zbus::blocking::Connection, path: &str, iface: &str, name: &str) -> Option<T> {
    let m = c.call_method(Some(NM), path, Some("org.freedesktop.DBus.Properties"), "Get", &(iface, name)).ok()?;
    let v: zbus::zvariant::OwnedValue = m.body().deserialize().ok()?;
    T::try_from(v).ok()
}

const NOT_FOUND_OR_REFUSED: &str = "Netz nicht gefunden oder Passwort falsch. Beim Namen zählt auch Groß- und Kleinschreibung.";

/// Warum die Verbindung nicht zustande kam (NMDeviceStateReason)
fn reason_text(reason: u32, security: Security) -> String {
    match reason {
        53 if security == Security::Open => tr("Kein Netz mit diesem Namen in Reichweite. Groß- und Kleinschreibung zählt.").into(),
        // Auch ein falsches Passwort endet bei NetworkManager so (im Boot-Test gesehen)
        53 => tr(NOT_FOUND_OR_REFUSED).into(),
        7..=11 if security == Security::Enterprise => {
            tr("Anmeldung abgelehnt. Stimmen Benutzername, Passwort, Anmeldeart und Server?").into()
        }
        7 if security == Security::Open => tr("Dieses Netz verlangt ein Passwort.").into(),
        7..=11 => tr("Anmeldung abgelehnt. Stimmen Passwort und Sicherheit?").into(),
        5 | 15..=17 => tr("Verbunden, aber das Netz vergibt keine Adresse (DHCP).").into(),
        _ => tf!("Verbindung fehlgeschlagen (NetworkManager, Grund {reason}).", "Connection failed (NetworkManager, reason {reason})."),
    }
}

/// Netz von Hand: versteckt, mit Passwort oder mit Benutzername (802.1X). Klappt es nicht, bleibt
/// kein halbes Profil zurück; klappt es, ersetzt das neue ältere Profile desselben Netzes.
pub fn join(j: &Join) -> (bool, String) {
    match try_join(j) {
        Ok(()) => (true, tf!("Verbunden mit {}", "Connected to {}", j.ssid)),
        Err(e) => (false, e),
    }
}

fn try_join(j: &Join) -> Result<(), String> {
    let call = |e: zbus::Error| match &e {
        zbus::Error::MethodError(name, text, _) => {
            let text = text.clone().unwrap_or_default();
            if name.contains("PermissionDenied") || text.contains("privileges") {
                tr("Keine Berechtigung, das Netzwerk zu ändern.").to_string()
            } else {
                tf!("NetworkManager lehnt das Netz ab: {text}", "NetworkManager rejects the network: {text}")
            }
        }
        _ => tr("NetworkManager antwortet nicht.").to_string(),
    };
    let bus = zbus::blocking::connection::Builder::system()
        .and_then(|b| b.method_timeout(JOIN_TIMEOUT).build())
        .map_err(|_| tr("Systembus nicht erreichbar.").to_string())?;
    let devices: Vec<OwnedObjectPath> =
        bus.call_method(Some(NM), NM_PATH, Some(NM), "GetDevices", &()).and_then(|m| m.body().deserialize()).map_err(call)?;
    // Am liebsten eine Karte, die suchen kann; eine, die selbst Zugangspunkt ist (Hotspot), bleibt in Ruhe
    let number = |d: &OwnedObjectPath, iface: &str, name: &str| property::<u32>(&bus, d.as_str(), iface, name);
    let dev = devices
        .iter()
        .filter(|d| number(d, NM_DEVICE, "DeviceType") == Some(2))
        .filter(|d| number(d, "org.freedesktop.NetworkManager.Device.Wireless", "Mode") != Some(3))
        .max_by_key(|d| number(d, NM_DEVICE, "State").unwrap_or(0) >= 30)
        .ok_or(tr("Keine WLAN-Karte erkannt."))?;

    // Zustandswechsel der Karte mithören, bevor es losgeht: Der Grund eines Fehlschlags steht nur dort
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(NM_DEVICE)
        .and_then(|b| b.member("StateChanged"))
        .and_then(|b| b.path(dev.as_ref()))
        .map(|b| b.build())
        .map_err(call)?;
    let signals = zbus::blocking::MessageIterator::for_match_rule(rule, &bus, Some(64)).map_err(call)?;
    let (tx, states) = std::sync::mpsc::channel::<(u32, u32, u32)>();
    std::thread::spawn(move || {
        for m in signals.flatten() {
            if m.body().deserialize().is_ok_and(|s| tx.send(s).is_err()) {
                return;
            }
        }
    });

    let root = zbus::zvariant::ObjectPath::try_from("/").unwrap();
    let (profile, active): (OwnedObjectPath, OwnedObjectPath) = bus
        .call_method(Some(NM), NM_PATH, Some(NM), "AddAndActivateConnection", &(j.settings(), dev, root))
        .and_then(|m| m.body().deserialize())
        .map_err(call)?;
    let uuid: Option<String> = property(&bus, active.as_str(), NM_ACTIVE, "Uuid");
    let result = wait_connected(&states, || property::<u32>(&bus, active.as_str(), NM_ACTIVE, "State") == Some(2));
    if let Err(reason) = result {
        let _ = bus.call_method(Some(NM), &profile, Some("org.freedesktop.NetworkManager.Settings.Connection"), "Delete", &());
        return Err(reason.map_or(tr("Zeitüberschreitung beim Verbinden.").into(), |r| reason_text(r, j.security)));
    }
    if let Some(uuid) = uuid {
        let list = run(&["-t", "-f", "UUID,NAME,TYPE", "connection", "show"]).unwrap_or_default();
        for old in outdated(&list, &j.ssid, &uuid) {
            run(&["connection", "delete", "uuid", &old]);
        }
    }
    Ok(())
}

/// Profile desselben Netzes außer dem gerade angelegten (UUIDs)
fn outdated(list: &str, ssid: &str, keep: &str) -> Vec<String> {
    list.lines()
        .map(split_terse)
        .filter(|f| f.len() >= 3 && f[2] == "802-11-wireless" && f[1] == ssid && f[0] != keep)
        .map(|f| f[0].clone())
        .collect()
}

/// Wartet auf „verbunden“ (100). Fehler: Grund aus „fehlgeschlagen“ (120), `None` bei Zeitablauf.
/// Trennen der vorigen Verbindung (110, 30) zählt nicht als Fehlschlag.
fn wait_connected(states: &std::sync::mpsc::Receiver<(u32, u32, u32)>, connected: impl Fn() -> bool) -> Result<(), Option<u32>> {
    let end = Instant::now() + JOIN_TIMEOUT;
    let mut started = false;
    while Instant::now() < end {
        match states.recv_timeout(Duration::from_millis(500)) {
            Ok((100, _, _)) if started => return Ok(()),
            Ok((120, _, reason)) => return Err(Some(reason)),
            Ok((30, old, reason)) if started && old != 110 => return Err(Some(reason)),
            Ok((40..=90, _, _)) => started = true,
            Ok(_) => {}
            Err(_) if connected() => return Ok(()),
            Err(_) => {}
        }
    }
    Err(None)
}

/// Meldet sich, sobald ein Netz eine Anmeldung im Browser verlangt (Schule, Hotel, Bahn); Klick auf
/// die Mitteilung öffnet die Seite. Läuft in einem eigenen Faden und hört nur auf Signale.
pub fn watch_portal() {
    std::thread::spawn(|| {
        let Ok(bus) = zbus::blocking::Connection::system() else { return };
        let Ok(rule) = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.DBus.Properties")
            .and_then(|b| b.member("PropertiesChanged"))
            .and_then(|b| b.path(NM_PATH))
            .map(|b| b.build())
        else {
            return;
        };
        let Ok(changes) = zbus::blocking::MessageIterator::for_match_rule(rule, &bus, Some(64)) else { return };
        let mut portal = property::<u32>(&bus, NM_PATH, NM, "Connectivity") == Some(2);
        if portal {
            notify_portal();
        }
        for m in changes.flatten() {
            type Changed = (String, HashMap<String, zbus::zvariant::OwnedValue>, Vec<String>);
            let Ok((_, changed, _)) = m.body().deserialize::<Changed>() else { continue };
            let Some(now) = changed.get("Connectivity").and_then(|v| u32::try_from(v).ok()).map(|c| c == 2) else { continue };
            if now && !portal {
                notify_portal();
            }
            portal = now;
        }
    });
}

fn notify_portal() {
    std::thread::spawn(|| {
        let out = std::process::Command::new("notify-send")
            .args(["-a", tr("WLAN"), "-i", "network-wireless", "-A", tr("default=Anmelden")])
            .args([tr("Anmeldung nötig"), tr("Dieses Netz verlangt eine Anmeldung im Browser. Klicken öffnet die Anmeldeseite.")])
            .output();
        if out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "default") {
            open_portal();
        }
    });
}

/// Anmeldeseite im Standardbrowser öffnen
pub fn open_portal() -> bool {
    std::process::Command::new("xdg-open").arg(PORTAL_URL).status().is_ok_and(|s| s.success())
}

/// nmcli-Fehler in einen verständlichen Satz übersetzen.
pub fn explain(err: &str) -> String {
    let e = err.to_lowercase();
    if e.contains("secrets were required") || e.contains("802-1x") || e.contains("password") && e.contains("invalid") {
        tr("Das Passwort stimmt nicht.").into()
    } else if e.contains("no network with ssid") {
        tr("Das Netz ist nicht mehr in Reichweite.").into()
    } else if e.contains("network could not be found") {
        NOT_FOUND_OR_REFUSED.into()
    } else if e.contains("not authorized") {
        tr("Keine Berechtigung, das Netzwerk zu ändern.").into()
    } else if e.contains("timeout") || e.contains("timed out") {
        tr("Zeitüberschreitung beim Verbinden.").into()
    } else {
        let line = err.lines().find(|l| !l.trim().is_empty()).unwrap_or(tr("Verbindung fehlgeschlagen")).trim();
        line.strip_prefix("Error: ").unwrap_or(line).to_string()
    }
}

/// WLAN trennen (das aktive Profil bleibt gespeichert).
pub fn disconnect() -> bool {
    let dev = run(&["-t", "-f", "DEVICE,TYPE,STATE", "device"]).and_then(|t| {
        t.lines().map(split_terse).find(|f| f.len() >= 3 && f[1] == "wifi" && f[2].starts_with("connected")).map(|f| f[0].clone())
    });
    dev.is_some_and(|d| run(&["device", "disconnect", &d]).is_some())
}

/// Gespeichertes Netz vergessen.
pub fn forget(ssid: &str) -> bool {
    run(&["connection", "delete", "id", ssid]).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_escaped_colons() {
        assert_eq!(split_terse(r"*:Haus\:5G:80:WPA2"), ["*", "Haus:5G", "80", "WPA2"]);
        assert_eq!(split_terse(r" :a\\b:1:"), [" ", r"a\b", "1", ""]);
    }

    #[test]
    fn merges_access_points_and_sorts() {
        let t = " :Nachbar:40:WPA2\n*:Zuhause:62:WPA2 WPA3\n :Zuhause:75:WPA2\n ::90:WPA2\n :Café:55:--\n";
        let n = parse_wifi_list(t, &["Café".into()]);
        let names: Vec<_> = n.iter().map(|x| x.ssid.as_str()).collect();
        assert_eq!(names, ["Zuhause", "Café", "Nachbar"], "verbunden zuerst, dann Signal; versteckte weg");
        assert!(n[0].active);
        assert_eq!(n[0].signal, 75, "stärkster Zugangspunkt");
        assert_eq!(n[1].security, "", "offenes Netz");
        assert!(n[1].known);
    }

    #[test]
    fn known_profiles_only_wifi() {
        let t = "Zuhause:802-11-wireless\nKabelgebunden 1:802-3-ethernet\nlo:loopback\n";
        assert_eq!(parse_known(t), ["Zuhause"]);
    }

    #[test]
    fn wifi_device_state() {
        assert_eq!(wifi_device("ethernet:connected\nloopback:connected (externally)\n"), "missing");
        assert_eq!(wifi_device("wifi:unavailable\nwifi-p2p:disconnected\nethernet:connected\n"), "unavailable");
        assert_eq!(wifi_device("wifi:disconnected\n"), "ready");
        assert_eq!(wifi_device("wifi:unavailable\nwifi:connected\n"), "ready", "eine von zwei Karten reicht");
    }

    #[test]
    fn join_checks_input_and_builds_profiles() {
        let bad = |v: Value| Join::from_json(&v).unwrap_err();
        assert!(bad(json!({"security": "open"})).contains("SSID"));
        assert!(bad(json!({"ssid": "x".repeat(33), "security": "open"})).contains("zu lang"));
        assert!(bad(json!({"ssid": "Heim", "security": "personal", "password": "kurz"})).contains("8 Zeichen"));
        assert!(bad(json!({"ssid": "Schule", "security": "enterprise", "password": "geheim"})).contains("Benutzername"));
        assert!(bad(json!({"ssid": "Schule", "security": "enterprise", "user": "a", "password": "b", "ca_file": "/gibt/es/nicht"}))
            .contains("Zertifikat"));

        let open = Join::from_json(&json!({"ssid": "Café", "security": "open", "hidden": true})).unwrap();
        let p = open.settings();
        assert!(!p.contains_key("802-11-wireless-security"));
        assert_eq!(p["802-11-wireless"]["hidden"], Var::from(true));
        assert_eq!(p["802-11-wireless"]["ssid"], Var::from("Café".as_bytes().to_vec()));

        let school = json!({"ssid": "Schulnetz", "security": "enterprise", "user": " max ", "password": " mit Leerzeichen "});
        let j = Join::from_json(&school).unwrap();
        let p = j.settings();
        assert_eq!(p["802-11-wireless-security"]["key-mgmt"], Var::from("wpa-eap"));
        let x = &p["802-1x"];
        assert_eq!((&x["identity"], &x["password"]), (&Var::from("max"), &Var::from(" mit Leerzeichen ")));
        assert_eq!((&x["eap"], &x["phase2-auth"]), (&Var::from(vec!["peap"]), &Var::from("mschapv2")));
        assert!(!x.contains_key("system-ca-certs") && !x.contains_key("domain-suffix-match"));

        let j = Join { domain: "radius.schule.de".into(), ttls: true, ..j };
        let p = j.settings();
        assert_eq!(p["802-1x"]["system-ca-certs"], Var::from(true), "mit Servername wird das Zertifikat geprüft");
        assert_eq!(p["802-1x"]["phase2-auth"], Var::from("pap"));
    }

    #[test]
    fn join_waits_for_the_new_connection() {
        let run = |states: &[(u32, u32, u32)]| {
            let (tx, rx) = std::sync::mpsc::channel();
            states.iter().for_each(|s| tx.send(*s).unwrap());
            wait_connected(&rx, || false)
        };
        assert_eq!(run(&[(110, 100, 60), (30, 110, 60), (40, 30, 0), (50, 40, 0), (100, 90, 0)]), Ok(()), "altes Netz zuerst getrennt");
        assert_eq!(run(&[(40, 30, 0), (60, 50, 0), (120, 60, 7)]), Err(Some(7)));
        assert!(reason_text(7, Security::Enterprise).contains("Benutzername"));
        assert!(reason_text(53, Security::Open).contains("Reichweite"));
        assert!(reason_text(53, Security::Personal).contains("Passwort"), "falsches Passwort meldet auch 53");
        assert_eq!(explain("Error: Connection activation failed: The Wi-Fi network could not be found"), NOT_FOUND_OR_REFUSED);
    }

    #[test]
    fn join_replaces_only_profiles_of_the_same_network() {
        let list = "neu:Schulnetz:802-11-wireless\nalt:Schulnetz:802-11-wireless\nk:Schulnetz:802-3-ethernet\nz:Zuhause:802-11-wireless\n";
        assert_eq!(outdated(list, "Schulnetz", "neu"), ["alt"]);
    }

    #[test]
    fn explains_errors() {
        assert_eq!(explain("Error: Connection activation failed: Secrets were required, but not provided."), "Das Passwort stimmt nicht.");
        assert_eq!(explain("Error: No network with SSID 'X' found."), "Das Netz ist nicht mehr in Reichweite.");
        assert_eq!(explain("Error: irgendwas anderes"), "irgendwas anderes");
    }
}
