//! Netzwerke: WLAN-Liste, Verbinden mit Passwort, Trennen, kabelgebundene Verbindung (D-051).
//!
//! Alles über NetworkManager, zum Lesen und für gespeicherte Netze über `nmcli`.
//!
//! Neue Netze mit Passwort oder Benutzername legt Nocta direkt über D-Bus an (D-148, D-246), nie mit
//! dem Passwort als Argument (sonst stünde es in der Prozessliste). `nmcli --ask` taugt dafür nicht:
//! Es lässt bei einem falschen Passwort das Profil stehen und schreibt bei der nächsten Eingabe das alte
//! Passwort vor das neue. Netze mit Anmeldeseite im Browser erkennt NetworkManager über seine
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
    let list = run(&["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", rescan]).unwrap_or_default();
    // Erst nach der Liste: Eine Suche dauert Sekunden, in denen jemand ein Netz vergessen kann
    let known: Vec<String> = profiles().into_iter().map(|p| p.ssid).collect();
    let list = parse_wifi_list(&list, &known);
    // Kabel: Geräte vom Typ ethernet mit Zustand
    let devices = run(&["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"]).unwrap_or_default();
    let wired: Vec<Value> = devices
        .lines()
        .map(split_terse)
        .filter(|f| f.len() >= 4 && f[1] == "ethernet")
        .map(|f| json!({"device": f[0], "connected": f[2].starts_with("connected") || f[2].starts_with("verbunden"), "connection": f[3]}))
        .collect();
    json!({
        "enabled": radio.trim() == "enabled",
        "device": wifi_device(&run(&["-t", "-f", "TYPE,STATE", "device"]).unwrap_or_default()),
        "networks": list.iter().map(|n| json!({"ssid": n.ssid, "signal": n.signal, "security": n.security, "active": n.active, "known": n.known, "enterprise": enterprise(&n.security)})).collect::<Vec<_>>(),
        "wired": wired,
        "portal": portal(false),
        "no_ipv4": crate::wifi::ipv4_missing(&devices),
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

/// Gespeichertes WLAN. Was zu einem Netz gehört, entscheidet die SSID und nicht der Name des Profils:
/// NetworkManager nennt ein zweites Profil desselben Netzes „Heim 1“
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Profile {
    /// Auswahl für `nmcli connection …`: „uuid“ oder „id“ und der Wert dazu
    pub select: (&'static str, String),
    pub ssid: String,
    /// Zuletzt verbunden (Unixzeit), 0 = noch nie
    used: u64,
    path: Option<OwnedObjectPath>,
}

type Settings = HashMap<String, HashMap<String, zbus::zvariant::OwnedValue>>;

/// Profil aus `GetSettings`; `None`, wenn es kein WLAN ist oder ein eigener Zugangspunkt (Hotspot)
fn profile_from(s: &Settings, path: OwnedObjectPath) -> Option<Profile> {
    let get = |group: &str, key: &str| s.get(group)?.get(key)?.try_clone().ok();
    let text = |group: &str, key: &str| get(group, key).and_then(|v| String::try_from(v).ok());
    if text("connection", "type")? != "802-11-wireless" || text("802-11-wireless", "mode").as_deref() == Some("ap") {
        return None;
    }
    let ssid = Vec::<u8>::try_from(get("802-11-wireless", "ssid")?).ok()?;
    Some(Profile {
        select: ("uuid", text("connection", "uuid")?),
        ssid: String::from_utf8_lossy(&ssid).into_owned(),
        used: get("connection", "timestamp").and_then(|v| u64::try_from(v).ok()).unwrap_or(0),
        path: Some(path),
    })
}

fn bus_profiles(bus: &zbus::blocking::Connection) -> Option<Vec<Profile>> {
    let m = bus.call_method(Some(NM), "/org/freedesktop/NetworkManager/Settings", Some(NM_SETTINGS), "ListConnections", &()).ok()?;
    let paths: Vec<OwnedObjectPath> = m.body().deserialize().ok()?;
    let read = |p: OwnedObjectPath| {
        let m = bus.call_method(Some(NM), &p, Some(NM_PROFILE), "GetSettings", &()).ok()?;
        profile_from(&m.body().deserialize().ok()?, p)
    };
    Some(paths.into_iter().filter_map(read).collect())
}

/// Alle gespeicherten WLANs. Ohne D-Bus gilt der Name des Profils als SSID
fn profiles() -> Vec<Profile> {
    let bus = zbus::blocking::connection::Builder::system().and_then(|b| b.method_timeout(Duration::from_secs(5)).build());
    bus.ok().and_then(|b| bus_profiles(&b)).unwrap_or_else(|| {
        let names = run(&["-t", "-f", "NAME,TYPE", "connection", "show"]).map(|t| parse_known(&t)).unwrap_or_default();
        names.into_iter().map(|n| Profile { select: ("id", n.clone()), ssid: n, used: 0, path: None }).collect()
    })
}

/// Das gespeicherte Profil zu einem Netz, bei mehreren das zuletzt benutzte
pub(crate) fn profile_of(ssid: &str) -> Option<Profile> {
    profiles().into_iter().filter(|p| p.ssid == ssid).max_by_key(|p| p.used)
}

/// Ergebnis von [`connect`] und [`join`]
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    pub message: String,
    /// Wahrscheinlich liegt es am Passwort: Die Oberfläche fragt noch einmal danach
    pub password: bool,
}

impl Outcome {
    fn failed(message: impl Into<String>) -> Self {
        Self { ok: false, message: message.into(), password: false }
    }
}

/// Gespeichertes Netz einschalten (auch versteckte und WPA-Enterprise)
fn activate_known(ssid: &str, p: &Profile) -> Outcome {
    let (ok, message) = match nmcli().args(["-w", "45", "connection", "up", p.select.0, &p.select.1]).output() {
        Ok(o) if o.status.success() => (true, tf!("Verbunden mit {ssid}", "Connected to {ssid}")),
        Ok(o) => (false, explain(&String::from_utf8_lossy(&o.stderr))),
        Err(_) => (false, tr("nmcli nicht gefunden").into()),
    };
    // Das Netz steht in der Liste, am Namen liegt es also nicht
    let message = if message == tr(NOT_FOUND_OR_REFUSED) { tr(WRONG_OR_WEAK).to_string() } else { message };
    let password = !ok && (message == tr(WRONG_PASSWORD) || message == tr(WRONG_OR_WEAK));
    Outcome { ok, message, password }
}

/// Mit einem WLAN aus der Liste verbinden. Ohne Passwort: offenes oder gespeichertes Netz.
pub fn connect(ssid: &str, password: Option<&str>) -> Outcome {
    if password.is_none() {
        if let Some(p) = profile_of(ssid) {
            return activate_known(ssid, &p);
        }
    }
    join_with(
        &Join {
            ssid: ssid.into(),
            hidden: false,
            security: if password.is_some() { Security::Personal } else { Security::Open },
            password: password.unwrap_or_default().into(),
            user: String::new(),
            anonymous: String::new(),
            domain: String::new(),
            ca_file: String::new(),
            ttls: false,
        },
        true,
    )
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
            Security::Personal => check_length(&j.password)?,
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

/// WPA2 erlaubt 8 bis 63 Zeichen; 64 sind der fertige Schlüssel in Hexadezimalziffern
fn check_length(password: &str) -> Result<(), String> {
    match password.len() {
        0..=7 => Err(tr("Das Passwort hat bei WLAN mindestens 8 Zeichen.").into()),
        8..=63 => Ok(()),
        64 if password.bytes().all(|b| b.is_ascii_hexdigit()) => Ok(()),
        _ => Err(tr("Das Passwort ist zu lang (höchstens 63 Zeichen).").into()),
    }
}

/// Zugangspunkt in Reichweite
#[derive(Debug, Clone)]
struct Ap {
    path: OwnedObjectPath,
    strength: u8,
    /// NM80211ApFlags, 1 = verschlüsselt
    flags: u32,
    /// WPA- und RSN-Merkmale zusammen (NM80211ApSecurityFlags)
    security: u32,
}

const SEC_PSK: u32 = 0x100;
const SEC_SAE: u32 = 0x400;

impl Ap {
    fn wep(&self) -> bool {
        self.flags & 1 != 0 && self.security == 0
    }
    /// Nur WPA3: Dort darf das Passwort beliebig lang sein
    fn only_sae(&self) -> bool {
        self.security & SEC_SAE != 0 && self.security & SEC_PSK == 0
    }
}

/// Stärkster Zugangspunkt eines Netzes, den die Karte gerade kennt
fn find_ap(bus: &zbus::blocking::Connection, dev: &OwnedObjectPath, ssid: &str) -> Option<Ap> {
    const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
    let m = bus.call_method(Some(NM), dev, Some("org.freedesktop.NetworkManager.Device.Wireless"), "GetAllAccessPoints", &()).ok()?;
    let paths: Vec<OwnedObjectPath> = m.body().deserialize().ok()?;
    let read = |path: OwnedObjectPath| {
        let number = |name: &str| property::<u32>(bus, path.as_str(), AP, name).unwrap_or(0);
        if property::<Vec<u8>>(bus, path.as_str(), AP, "Ssid")? != ssid.as_bytes() {
            return None;
        }
        let strength = property::<u8>(bus, path.as_str(), AP, "Strength").unwrap_or(0);
        let (flags, security) = (number("Flags"), number("WpaFlags") | number("RsnFlags"));
        Some(Ap { path, strength, flags, security })
    };
    paths.into_iter().filter_map(read).max_by_key(|a| a.strength)
}

const NM_SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const NM_PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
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

const WRONG_PASSWORD: &str = "Das Passwort stimmt nicht. Groß- und Kleinschreibung zählt.";
const LIKELY_WRONG: &str = "Das Passwort stimmt wahrscheinlich nicht. Groß- und Kleinschreibung zählt.";
const WRONG_OR_WEAK: &str = "Keine Verbindung. Das Passwort stimmt nicht, oder der Empfang ist zu schwach.";
/// Ab dieser Signalstärke (Prozent) liegt ein Fehlschlag kaum am Empfang
const GOOD_SIGNAL: u8 = 40;
/// So lange darf die Anmeldung bei gutem Empfang dauern, sonst stimmt das Passwort nicht. Mit WPA3 sagt
/// NetworkManager das nicht selbst, es wartet 25 s und meldet dann „Netz nicht gefunden“ (Boot-Test)
const SIGN_IN_LIMIT: Duration = Duration::from_secs(15);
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
        7..=11 => tr(WRONG_PASSWORD).into(),
        5 | 15..=17 => tr("Verbunden, aber das Netz vergibt keine Adresse (DHCP).").into(),
        _ => tf!("Verbindung fehlgeschlagen (NetworkManager, Grund {reason}).", "Connection failed (NetworkManager, reason {reason})."),
    }
}

/// Netz von Hand: versteckt, mit Passwort oder mit Benutzername (802.1X)
pub fn join(j: &Join) -> Outcome {
    join_with(j, false)
}

/// Klappt es nicht, bleibt kein halbes Profil zurück; klappt es, ersetzt das neue ältere Profile
/// desselben Netzes. `listed`: aus der Netzliste gewählt, die Verschlüsselung verrät der Zugangspunkt
fn join_with(j: &Join, listed: bool) -> Outcome {
    match try_join(j, listed) {
        Ok(()) => Outcome { ok: true, message: tf!("Verbunden mit {}", "Connected to {}", j.ssid), password: false },
        Err(o) => o,
    }
}

fn rejected(e: zbus::Error) -> String {
    match &e {
        zbus::Error::MethodError(name, text, _) => {
            let text = text.clone().unwrap_or_default();
            if name.contains("PermissionDenied") || text.contains("privileges") {
                tr("Keine Berechtigung, das Netzwerk zu ändern.").to_string()
            } else {
                tf!("NetworkManager lehnt das Netz ab: {text}", "NetworkManager rejects the network: {text}")
            }
        }
        _ => tr("NetworkManager antwortet nicht.").to_string(),
    }
}

fn try_join(j: &Join, listed: bool) -> Result<(), Outcome> {
    let call = |e: zbus::Error| Outcome::failed(rejected(e));
    let bus = zbus::blocking::connection::Builder::system()
        .and_then(|b| b.method_timeout(JOIN_TIMEOUT).build())
        .map_err(|_| Outcome::failed(tr("Systembus nicht erreichbar.")))?;
    let devices: Vec<OwnedObjectPath> =
        bus.call_method(Some(NM), NM_PATH, Some(NM), "GetDevices", &()).and_then(|m| m.body().deserialize()).map_err(call)?;
    // Am liebsten eine Karte, die suchen kann; eine, die selbst Zugangspunkt ist (Hotspot), bleibt in Ruhe
    let number = |d: &OwnedObjectPath, iface: &str, name: &str| property::<u32>(&bus, d.as_str(), iface, name);
    let dev = devices
        .iter()
        .filter(|d| number(d, NM_DEVICE, "DeviceType") == Some(2))
        .filter(|d| number(d, "org.freedesktop.NetworkManager.Device.Wireless", "Mode") != Some(3))
        .max_by_key(|d| number(d, NM_DEVICE, "State").unwrap_or(0) >= 30)
        .ok_or_else(|| Outcome::failed(tr("Keine WLAN-Karte erkannt.")))?;

    let ap = if listed { find_ap(&bus, dev, &j.ssid) } else { None };
    let mut settings = j.settings();
    if listed {
        let ap = ap.as_ref().ok_or_else(|| Outcome::failed(tr("Das Netz ist nicht mehr in Reichweite.")))?;
        if j.security == Security::Personal {
            let key = if ap.wep() {
                "wep-key0"
            } else {
                if !ap.only_sae() {
                    check_length(&j.password).map_err(|message| Outcome { ok: false, message, password: true })?;
                }
                "psk"
            };
            // Ohne „key-mgmt“ ergänzt NetworkManager das Passende zum Zugangspunkt (WEP, WPA2, WPA3)
            settings.insert("802-11-wireless-security", HashMap::from([(key, Var::from(j.password.as_str()))]));
        }
    }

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

    let strength = ap.as_ref().map(|a| a.strength);
    let limit = strength.filter(|s| *s >= GOOD_SIGNAL && j.security == Security::Personal).map(|_| SIGN_IN_LIMIT);
    let target = ap.map_or_else(|| OwnedObjectPath::try_from("/").unwrap(), |a| a.path);
    let (profile, active): (OwnedObjectPath, OwnedObjectPath) = bus
        .call_method(Some(NM), NM_PATH, Some(NM), "AddAndActivateConnection", &(settings, dev, target))
        .and_then(|m| m.body().deserialize())
        .map_err(call)?;
    let uuid: Option<String> = property(&bus, active.as_str(), NM_ACTIVE, "Uuid");
    let result = wait_connected(&states, limit, || property::<u32>(&bus, active.as_str(), NM_ACTIVE, "State") == Some(2));
    if let Err(reason) = result {
        let _ = bus.call_method(Some(NM), &profile, Some(NM_PROFILE), "Delete", &());
        return Err(match reason {
            Some(r) => Outcome {
                ok: false,
                message: match (r, strength) {
                    (11 | 53, Some(s)) if j.security == Security::Personal => {
                        tr(if s >= GOOD_SIGNAL { LIKELY_WRONG } else { WRONG_OR_WEAK }).into()
                    }
                    _ => reason_text(r, j.security),
                },
                password: j.security != Security::Open && matches!(r, 7..=11 | 53),
            },
            None => Outcome::failed(tr("Zeitüberschreitung beim Verbinden.")),
        });
    }
    if let Some(uuid) = uuid {
        for old in outdated(bus_profiles(&bus).unwrap_or_default(), &j.ssid, &uuid) {
            let _ = bus.call_method(Some(NM), &old, Some(NM_PROFILE), "Delete", &());
        }
    }
    Ok(())
}

/// Profile desselben Netzes außer dem gerade angelegten
fn outdated(all: Vec<Profile>, ssid: &str, keep: &str) -> Vec<OwnedObjectPath> {
    all.into_iter().filter(|p| p.ssid == ssid && p.select.1 != keep).filter_map(|p| p.path).collect()
}

/// Wartet auf „verbunden“ (100). Fehler: Grund aus „fehlgeschlagen“ (120), `None` bei Zeitablauf.
/// Trennen der vorigen Verbindung (110, 30) zählt nicht als Fehlschlag. `limit`: So lange darf die Anmeldung
/// am Funknetz dauern (alles vor 70, „Adresse holen“), danach gilt sie als gescheitert (Grund 53).
fn wait_connected(
    states: &std::sync::mpsc::Receiver<(u32, u32, u32)>,
    limit: Option<Duration>,
    connected: impl Fn() -> bool,
) -> Result<(), Option<u32>> {
    let end = Instant::now() + JOIN_TIMEOUT;
    let mut started = false;
    let mut signing_in: Option<Instant> = None;
    while Instant::now() < end {
        if limit.zip(signing_in).is_some_and(|(l, since)| since.elapsed() >= l) {
            return Err(Some(53));
        }
        match states.recv_timeout(Duration::from_millis(500)) {
            Ok((100, _, _)) if started => return Ok(()),
            Ok((120, _, reason)) => return Err(Some(reason)),
            Ok((30, old, reason)) if started && old != 110 => return Err(Some(reason)),
            Ok((state @ 40..=90, _, _)) => {
                started = true;
                signing_in = if state < 70 { signing_in.or(Some(Instant::now())) } else { None };
            }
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
        tr(WRONG_PASSWORD).into()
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

/// Gespeichertes Netz vergessen, mit allen Profilen dazu. Eine stehende Verbindung endet damit.
pub fn forget(ssid: &str) -> Result<(), String> {
    let bus = zbus::blocking::connection::Builder::system().and_then(|b| b.method_timeout(Duration::from_secs(10)).build());
    let found = bus.as_ref().ok().and_then(bus_profiles);
    let (Ok(bus), Some(all)) = (bus, found) else {
        return Err(tr("NetworkManager antwortet nicht.").into());
    };
    for path in all.into_iter().filter(|p| p.ssid == ssid).filter_map(|p| p.path) {
        bus.call_method(Some(NM), &path, Some(NM_PROFILE), "Delete", &()).map_err(rejected)?;
    }
    Ok(())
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
            wait_connected(&rx, Some(Duration::ZERO), || false)
        };
        assert_eq!(run(&[(110, 100, 60), (30, 110, 60), (70, 60, 0), (100, 90, 0)]), Ok(()), "altes Netz zuerst getrennt");
        let (tx, rx) = std::sync::mpsc::channel();
        [(40, 30, 0), (60, 50, 0), (120, 60, 7)].iter().for_each(|s| tx.send(*s).unwrap());
        assert_eq!(wait_connected(&rx, Some(SIGN_IN_LIMIT), || false), Err(Some(7)));
        assert_eq!(run(&[(40, 30, 0), (50, 40, 0), (70, 50, 0), (100, 90, 0)]), Err(Some(53)), "Anmeldung dauert zu lange");
        assert!(reason_text(7, Security::Enterprise).contains("Benutzername"));
        assert!(reason_text(53, Security::Open).contains("Reichweite"));
        assert!(reason_text(53, Security::Personal).contains("Passwort"), "falsches Passwort meldet auch 53");
        assert_eq!(explain("Error: Connection activation failed: The Wi-Fi network could not be found"), NOT_FOUND_OR_REFUSED);
    }

    #[test]
    fn join_replaces_only_profiles_of_the_same_network() {
        let path = |p: &str| OwnedObjectPath::try_from(format!("/{p}")).unwrap();
        let net = |uuid: &str, ssid: &str| Profile { select: ("uuid", uuid.into()), ssid: ssid.into(), used: 0, path: Some(path(uuid)) };
        let all = vec![net("neu", "Schulnetz"), net("alt", "Schulnetz"), net("z", "Zuhause")];
        assert_eq!(outdated(all, "Schulnetz", "neu"), [path("alt")]);
    }

    #[test]
    fn explains_errors() {
        assert_eq!(explain("Error: Connection activation failed: Secrets were required, but not provided."), WRONG_PASSWORD);
        assert_eq!(explain("Error: No network with SSID 'X' found."), "Das Netz ist nicht mehr in Reichweite.");
        assert_eq!(explain("Error: irgendwas anderes"), "irgendwas anderes");
    }
}
