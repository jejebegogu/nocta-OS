//! WLAN im Einzelnen (D-183): Angaben zu einem Netz (Adressen, Lease, Sicherheit), Passwort und
//! QR-Code, NAT-Typ auf Knopfdruck und das automatische Verbinden („zuletzt benutzt“ oder „bestes“).

use crate::network::{nmcli, profile_of, split_terse, Profile};
use nocta_i18n::{pick, tf, tr};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

fn run(args: &[&str]) -> Option<String> {
    let out = nmcli().args(args).stderr(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

// ---------------------------------------------------------------- Angaben zu einem Netz

/// Ein Zugangspunkt aus `nmcli -t -f IN-USE,SSID,BSSID,CHAN,FREQ,RATE,SIGNAL,SECURITY,DEVICE dev wifi list`
#[derive(Debug, Clone, PartialEq, Default)]
struct Ap {
    active: bool,
    ssid: String,
    bssid: String,
    channel: String,
    mhz: u32,
    rate: String,
    signal: u8,
    security: String,
    device: String,
}

fn parse_aps(text: &str) -> Vec<Ap> {
    text.lines()
        .map(split_terse)
        .filter(|f| f.len() >= 9)
        .map(|f| Ap {
            active: f[0].trim() == "*",
            ssid: f[1].clone(),
            bssid: f[2].clone(),
            channel: f[3].clone(),
            mhz: f[4].split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0),
            rate: f[5].clone(),
            signal: f[6].parse().unwrap_or(0),
            security: f[7].replace("--", ""),
            device: f[8].clone(),
        })
        .collect()
}

fn band(mhz: u32) -> &'static str {
    match mhz {
        2400..=2500 => "2,4 GHz",
        4900..=5924 => "5 GHz",
        5925..=7125 => "6 GHz",
        _ => "",
    }
}

fn signal_word(signal: u8) -> &'static str {
    match signal {
        75.. => tr("sehr gut"),
        50..=74 => tr("gut"),
        25..=49 => tr("mäßig"),
        _ => tr("schwach"),
    }
}

/// `nmcli -t -e no -f … device show`: „IP4.ADDRESS[1]:192.168.1.5/24“ → (Feld ohne Nummer, Wert)
fn parse_device(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.split('[').next().unwrap_or(k).to_string(), v.trim().to_string()))
        .filter(|(_, v)| !v.is_empty() && v != "--")
        .collect()
}

/// Was für eine IPv6-Adresse ist das? Für die Beschriftung der Zeile
fn ipv6_kind(a: &Ipv6Addr) -> &'static str {
    match a.segments()[0] {
        s if s & 0xffc0 == 0xfe80 => tr("Link-Local-Adresse (IPv6)"),
        s if s & 0xfe00 == 0xfc00 => tr("Unique-Local-Adresse (IPv6)"),
        _ => tr("Globale Adresse (IPv6)"),
    }
}

/// „1 Tag“, „12 Std.“, „30 Min.“; angebrochene Einheiten mit der nächstkleineren
fn duration_text(secs: i64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    let unit = |n: i64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let days = unit(d, tr("Tag"), tr("Tage"));
    let hours = format!("{h} {}", tr("Std."));
    let minutes = format!("{m} {}", tr("Min."));
    match (d, h, m) {
        (0, 0, _) => minutes,
        (0, _, 0) => hours,
        (0, _, _) => format!("{hours} {minutes}"),
        (_, 0, _) => days,
        _ => format!("{days} {hours}"),
    }
}

/// Adressen, Gateway, DNS und Lease einer verbundenen Karte als Zeilen (Titel, Wert)
fn address_rows(fields: &[(String, String)], now: i64) -> Vec<(String, String)> {
    let all = |key: &str| fields.iter().filter(|(k, _)| k == key).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
    let option =
        |key: &str| all("DHCP4.OPTION").iter().filter_map(|o| o.split_once(" = ")).find(|(k, _)| *k == key).map(|(_, v)| v.to_string());
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut add = |title: &str, value: String| {
        if !value.is_empty() {
            rows.push((title.to_string(), value));
        }
    };
    add(tr("IPv4-Adresse"), all("IP4.ADDRESS").join(", "));
    add(tr("Router (Gateway)"), all("IP4.GATEWAY").join(", "));
    for title in [tr("Link-Local-Adresse (IPv6)"), tr("Unique-Local-Adresse (IPv6)"), tr("Globale Adresse (IPv6)")] {
        let hits: Vec<&str> = all("IP6.ADDRESS")
            .into_iter()
            .filter(|a| a.split('/').next().and_then(|a| a.parse().ok()).is_some_and(|a: Ipv6Addr| ipv6_kind(&a) == title))
            .collect();
        add(title, hits.join("\n"));
    }
    add(tr("DNS-Server"), [all("IP4.DNS"), all("IP6.DNS")].concat().join(", "));
    if let Some(total) = option("dhcp_lease_time").and_then(|t| t.parse::<i64>().ok()) {
        let left = option("expiry").and_then(|t| t.parse::<i64>().ok()).map(|e| e - now).filter(|l| *l > 0);
        let total = duration_text(total);
        add(
            tr("IP-Lease"),
            left.map_or(total.clone(), |l| {
                let l = duration_text(l);
                tf!("{total}, noch {l}", "{total}, {l} left")
            }),
        );
    }
    add(tr("MAC-Adresse dieses Geräts"), all("GENERAL.HWADDR").join(", "));
    rows
}

/// Gespeichertes Profil: Feld → Wert (`connection show`, ohne Geheimnisse)
fn profile(p: &Profile) -> Option<HashMap<String, String>> {
    let fields = "connection.autoconnect,802-11-wireless.hidden,802-11-wireless-security.key-mgmt";
    let t = run(&["-t", "-e", "no", "-f", fields, "connection", "show", p.select.0, &p.select.1])?;
    Some(parse_device(&t).into_iter().collect())
}

/// Lässt sich das Netz mit einem QR-Code weitergeben? Nur offen oder mit gemeinsamem Passwort
fn shareable(key_mgmt: &str) -> bool {
    matches!(key_mgmt, "" | "wpa-psk" | "sae" | "owe")
}

/// `nocta-ctl wifi info SSID`: alles, was sich ohne Suche und ohne Internet sagen lässt
pub fn info(ssid: &str) -> Value {
    let list = run(&["-t", "-f", "IN-USE,SSID,BSSID,CHAN,FREQ,RATE,SIGNAL,SECURITY,DEVICE", "dev", "wifi", "list", "--rescan", "no"]);
    let mut aps: Vec<Ap> = parse_aps(&list.unwrap_or_default()).into_iter().filter(|a| a.ssid == ssid).collect();
    aps.sort_by_key(|a| (std::cmp::Reverse(a.active), std::cmp::Reverse(a.signal)));
    let saved = profile_of(ssid).and_then(|p| profile(&p));
    let mut rows: Vec<(String, String)> = Vec::new();
    if let Some(a) = aps.first() {
        rows.push((tr("Signalstärke").into(), format!("{} % ({})", a.signal, signal_word(a.signal))));
        let security = if a.security.is_empty() { tr("Offen, ohne Verschlüsselung").to_string() } else { a.security.clone() };
        rows.push((tr("Sicherheit").into(), security));
        let channel = tf!("{}, Kanal {}", "{}, channel {}", band(a.mhz).replace(',', pick(",", ".")), a.channel);
        rows.push((tr("Funkband").into(), channel));
        rows.push((tr("Geschwindigkeit (höchstens)").into(), a.rate.clone()));
        if a.active {
            let t = run(&["-t", "-e", "no", "-f", "GENERAL.HWADDR,IP4,DHCP4,IP6", "device", "show", &a.device]).unwrap_or_default();
            rows.extend(address_rows(&parse_device(&t), chrono::Utc::now().timestamp()));
        }
        rows.push((tr("Zugangspunkt (BSSID)").into(), a.bssid.clone()));
        if aps.len() > 1 {
            rows.push((tr("Zugangspunkte in Reichweite").into(), aps.len().to_string()));
        }
    }
    let field = |k: &str| saved.as_ref().and_then(|p| p.get(k)).map(String::as_str).unwrap_or_default();
    json!({
        "ok": true,
        "ssid": ssid,
        "active": aps.first().is_some_and(|a| a.active),
        "known": saved.is_some(),
        "autoconnect": field("connection.autoconnect") == "yes",
        "secret": !field("802-11-wireless-security.key-mgmt").is_empty(),
        "shareable": saved.is_some() && shareable(field("802-11-wireless-security.key-mgmt")),
        "rows": rows.iter().map(|(t, v)| json!({"title": t, "value": v})).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------- Passwort und QR-Code

/// Inhalt des QR-Codes, den Handys als WLAN verstehen
fn qr_text(ssid: &str, password: &str, hidden: bool) -> String {
    let esc = |s: &str| {
        s.chars().fold(String::new(), |mut o, c| {
            if matches!(c, '\\' | ';' | ',' | ':' | '"') {
                o.push('\\');
            }
            o.push(c);
            o
        })
    };
    let hidden = if hidden { "H:true;" } else { "" };
    if password.is_empty() {
        format!("WIFI:T:nopass;S:{};{hidden};", esc(ssid))
    } else {
        // „WPA“ steht auch für WPA2 und WPA3
        format!("WIFI:T:WPA;S:{};P:{};{hidden};", esc(ssid), esc(password))
    }
}

/// QR-Code als Zeilen aus 0 und 1
fn qr_rows(text: &str) -> Vec<String> {
    let Ok(q) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) else { return Vec::new() };
    (0..q.size()).map(|y| (0..q.size()).map(|x| if q.get_module(x, y) { '1' } else { '0' }).collect()).collect()
}

/// `nocta-ctl wifi secret SSID`: Passwort eines gespeicherten Netzes und QR-Code zum Weitergeben
pub fn secret(ssid: &str) -> Value {
    let Some((which, p)) = profile_of(ssid).and_then(|w| profile(&w).map(|p| (w, p))) else {
        return json!({"ok": false, "error": tr("Dieses Netz ist nicht gespeichert.")});
    };
    let field = |k: &str| p.get(k).map(String::as_str).unwrap_or_default();
    let key_mgmt = field("802-11-wireless-security.key-mgmt");
    let key = if key_mgmt == "wpa-eap" { "802-1x.password" } else { "802-11-wireless-security.psk" };
    let out = run(&["-s", "-t", "-e", "no", "-g", key, "connection", "show", which.select.0, &which.select.1]);
    let password = out.as_deref().map(|t| t.strip_suffix('\n').unwrap_or(t).to_string()).unwrap_or_default();
    if password.is_empty() && !matches!(key_mgmt, "" | "owe") {
        return json!({"ok": false, "error": tr("Das Passwort ist nicht lesbar.")});
    }
    let qr = if shareable(key_mgmt) { qr_rows(&qr_text(ssid, &password, field("802-11-wireless.hidden") == "yes")) } else { Vec::new() };
    json!({"ok": true, "password": password, "qr": qr})
}

// ---------------------------------------------------------------- NAT-Typ (STUN, RFC 5389)

/// Zwei verschiedene Betreiber: Vergibt der Router je Ziel einen anderen Port, ist das NAT streng
const STUN: [&str; 2] = ["stun.l.google.com:19302", "stun.cloudflare.com:3478"];

#[derive(Debug, PartialEq, Clone, Copy)]
enum Nat {
    Open,
    Moderate,
    Strict,
    /// Nur ein Server hat geantwortet
    Unsure,
    Blocked,
}

fn nat_kind(local: Option<Ipv4Addr>, seen: [Option<SocketAddrV4>; 2]) -> Nat {
    match seen {
        [None, None] => Nat::Blocked,
        [Some(a), _] | [_, Some(a)] if Some(*a.ip()) == local => Nat::Open,
        [Some(a), Some(b)] => {
            if a == b {
                Nat::Moderate
            } else {
                Nat::Strict
            }
        }
        _ => Nat::Unsure,
    }
}

const COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];

/// Antwort lesen: Unter welcher Adresse sieht uns der Server?
fn stun_answer(b: &[u8], id: &[u8; 12]) -> Option<SocketAddrV4> {
    if b.len() < 20 || b[..2] != [1, 1] || b[4..8] != COOKIE || b[8..20] != id[..] {
        return None;
    }
    let mut rest = &b[20..];
    let mut plain = None;
    while rest.len() >= 4 {
        let kind = u16::from_be_bytes([rest[0], rest[1]]);
        let len = u16::from_be_bytes([rest[2], rest[3]]) as usize;
        let v = rest.get(4..4 + len)?;
        if len >= 8 && v[1] == 1 {
            let (mut port, mut ip) = ([v[2], v[3]], [v[4], v[5], v[6], v[7]]);
            if kind == 0x0020 {
                port.iter_mut().zip(COOKIE).for_each(|(p, c)| *p ^= c);
                ip.iter_mut().zip(COOKIE).for_each(|(p, c)| *p ^= c);
            }
            let a = SocketAddrV4::new(ip.into(), u16::from_be_bytes(port));
            match kind {
                0x0020 => return Some(a),
                0x0001 => plain = Some(a),
                _ => {}
            }
        }
        rest = rest.get(4 + len.div_ceil(4) * 4..).unwrap_or_default();
    }
    plain
}

fn ask_stun(socket: &UdpSocket, server: SocketAddr) -> Option<SocketAddrV4> {
    let mut id = [0u8; 12];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").ok()?, &mut id).ok()?;
    let mut request = vec![0, 1, 0, 0];
    request.extend(COOKIE);
    request.extend(id);
    for wait in [400, 800, 1600] {
        socket.send_to(&request, server).ok()?;
        let end = Instant::now() + Duration::from_millis(wait);
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
            socket.set_read_timeout(Some(left)).ok()?;
            let mut b = [0u8; 600];
            match socket.recv_from(&mut b) {
                Ok((n, from)) if from == server => {
                    if let Some(a) = stun_answer(&b[..n], &id) {
                        return Some(a);
                    }
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    None
}

fn nat_with(servers: [Option<SocketAddr>; 2]) -> (Nat, Option<SocketAddrV4>) {
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else { return (Nat::Blocked, None) };
    // Eigene Adresse auf dem Weg ins Internet; connect verschickt bei UDP nichts
    let local = servers.iter().flatten().next().and_then(|s| {
        let probe = UdpSocket::bind("0.0.0.0:0").ok()?;
        probe.connect(s).ok()?;
        match probe.local_addr().ok()? {
            SocketAddr::V4(a) => Some(*a.ip()),
            SocketAddr::V6(_) => None,
        }
    });
    let seen = servers.map(|s| s.and_then(|s| ask_stun(&socket, s)));
    (nat_kind(local, seen), seen[0].or(seen[1]))
}

/// `nocta-ctl wifi nat`: fragt zwei öffentliche Server, unter welcher Adresse sie uns sehen
pub fn nat() -> Value {
    let v4 = |s: &str| s.to_socket_addrs().ok().and_then(|mut a| a.find(SocketAddr::is_ipv4));
    let (kind, seen) = nat_with(STUN.map(v4));
    let text = match kind {
        Nat::Open => tr("Offen (Typ 1): direkt am Internet, ohne NAT"),
        Nat::Moderate => tr("Moderat (Typ 2): normal für Router, Spiele und Anrufe klappen meist"),
        Nat::Strict => tr("Strikt (Typ 3): direkte Verbindungen zu Mitspielern klappen oft nicht"),
        Nat::Unsure => tr("Nicht eindeutig, nur einer von zwei Servern hat geantwortet"),
        Nat::Blocked => tr("Keine Antwort. Kein Internet, oder das Netz sperrt UDP."),
    };
    json!({"ok": seen.is_some(), "text": text, "address": seen.map(|a| a.ip().to_string())})
}

// ---------------------------------------------------------------- Automatisch verbinden

/// Welches gespeicherte Netz beim automatischen Verbinden gewinnt
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Prefer {
    /// Zuletzt benutztes; so hält es NetworkManager von selbst
    #[default]
    Last,
    /// Stärkstes Signal
    Best,
}

impl Prefer {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "last" => Some(Self::Last),
            "best" => Some(Self::Best),
            _ => None,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Last => "last",
            Self::Best => "best",
        }
    }
}

fn prefer_path() -> Option<std::path::PathBuf> {
    crate::config_dir().map(|d| d.join("wifi"))
}

pub fn prefer() -> Prefer {
    prefer_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| Prefer::parse(t.trim())).unwrap_or_default()
}

pub fn set_prefer(p: Prefer) -> Result<(), String> {
    let path = prefer_path().ok_or("HOME?")?;
    std::fs::create_dir_all(path.parent().unwrap())
        .and_then(|_| std::fs::write(&path, p.id()))
        .map_err(|e| tf!("nicht gespeichert: {e}", "not saved: {e}"))?;
    // Vorrang, den „bestes“ vergeben hat, zurücknehmen: Bei gleichem Vorrang gilt „zuletzt benutzt“
    for s in saved() {
        let wanted = if p == Prefer::Last && OUR_PRIORITIES.contains(&s.priority) { 0 } else { continue };
        set_priority(&s.name, wanted);
    }
    if p == Prefer::Best {
        rank();
    }
    Ok(())
}

/// Von selbst mit diesem Netz verbinden?
pub fn set_autoconnect(ssid: &str, on: bool) -> bool {
    profile_of(ssid).is_some_and(|p| {
        run(&["connection", "modify", p.select.0, &p.select.1, "connection.autoconnect", if on { "yes" } else { "no" }]).is_some()
    })
}

#[derive(Debug, Clone, PartialEq)]
struct Saved {
    name: String,
    auto: bool,
    priority: i32,
    used: u64,
    /// Gerade auf einer Karte aktiv (bei zwei Karten nicht wegnehmen)
    active: bool,
}

fn parse_saved(text: &str) -> Vec<Saved> {
    text.lines()
        .map(|l| l.splitn(6, ':').collect::<Vec<_>>())
        .filter(|f| f.len() == 6 && f[0] == "802-11-wireless")
        .map(|f| Saved {
            auto: f[1] == "yes",
            priority: f[2].parse().unwrap_or(0),
            used: f[3].parse().unwrap_or(0),
            active: f[4] == "yes",
            name: f[5].into(),
        })
        .collect()
}

fn saved() -> Vec<Saved> {
    let t = run(&["-t", "-e", "no", "-f", "TYPE,AUTOCONNECT,AUTOCONNECT-PRIORITY,TIMESTAMP,ACTIVE,NAME", "connection", "show"]);
    parse_saved(&t.unwrap_or_default())
}

/// Sichtbare Netze mit ihrem stärksten Signal, ohne Suche
fn visible() -> HashMap<String, u8> {
    let t = run(&["-t", "-e", "no", "-f", "SIGNAL,SSID", "dev", "wifi", "list", "--rescan", "no"]).unwrap_or_default();
    let mut v = HashMap::new();
    for (signal, ssid) in t.lines().filter_map(|l| l.split_once(':')).filter(|(_, s)| !s.is_empty()) {
        let s: &mut u8 = v.entry(ssid.to_string()).or_default();
        *s = signal.parse().unwrap_or(0).max(*s);
    }
    v
}

/// Vorrang, den Nocta für „bestes“ vergibt; andere Werte hat jemand von Hand gesetzt
const OUR_PRIORITIES: std::ops::RangeInclusive<i32> = 1..=11;
/// So viel stärker muss ein Netz sein, damit sich die Reihenfolge ändert (sonst pendelt sie)
const CLEARLY: i32 = 15;

fn set_priority(name: &str, priority: i32) {
    run(&["connection", "modify", "id", name, "connection.autoconnect-priority", &priority.to_string()]);
}

/// Neue Vorränge, falls ein deutlich stärkeres Netz bisher nicht vorn steht. NetworkManager wählt beim
/// Verbinden selbst nach diesem Vorrang, Nocta muss also nicht nachträglich umschalten
fn ranking(saved: &[Saved], visible: &HashMap<String, u8>) -> Vec<(String, i32)> {
    let here: Vec<(&Saved, i32)> = saved
        .iter()
        .filter(|s| s.auto && (s.priority == 0 || OUR_PRIORITIES.contains(&s.priority)))
        .filter_map(|s| visible.get(&s.name).map(|v| (s, *v as i32)))
        .collect();
    let wrong = here.iter().any(|(a, x)| here.iter().any(|(b, y)| x - y >= CLEARLY && a.priority <= b.priority));
    if !wrong {
        return Vec::new();
    }
    here.iter()
        .map(|(s, v)| (s.name.clone(), 1 + v.min(&100) / 10))
        .filter(|(n, p)| here.iter().any(|(s, _)| s.name == *n && s.priority != *p))
        .collect()
}

fn rank() {
    for (name, p) in ranking(&saved(), &visible()) {
        set_priority(&name, p);
    }
}

/// Welches Netz als Nächstes versuchen? Schon gescheiterte kommen später dran
fn choose(prefer: Prefer, saved: &[Saved], visible: &HashMap<String, u8>, failed: &HashMap<String, u32>) -> Option<String> {
    saved
        .iter()
        .filter(|s| s.auto && !s.active)
        .filter_map(|s| visible.get(&s.name).map(|v| (s, *v)))
        .max_by_key(|(s, signal)| {
            let tries = failed.get(&s.name).copied().unwrap_or(0);
            let by_hand = if OUR_PRIORITIES.contains(&s.priority) { 0 } else { s.priority };
            (std::cmp::Reverse(tries), by_hand, if prefer == Prefer::Best { *signal as u64 } else { s.used })
        })
        .map(|(s, _)| s.name.clone())
}

/// So lange hat NetworkManager selbst Zeit, bevor Nocta nachhilft
const PATIENCE: Duration = Duration::from_secs(20);

/// Name der WLAN-Karte, die ohne Verbindung dasteht (nicht aus, nicht gerade beim Verbinden)
fn idle_card(devices: &str) -> Option<String> {
    let wifi: Vec<Vec<String>> = devices.lines().map(split_terse).filter(|f| f.len() >= 3 && f[1] == "wifi").collect();
    // „connecting (…)“: Ein Versuch läuft schon
    if wifi.iter().any(|f| f[2].starts_with("connecting")) {
        return None;
    }
    wifi.iter().find(|f| f[2] == "disconnected").map(|f| f[0].clone())
}

/// Hält das WLAN verbunden: NetworkManager gibt nach vier Fehlversuchen für Minuten auf und nach einer
/// abgelehnten Anmeldung ganz, auch wenn nur der Empfang schlecht war. Nocta versucht es dann weiter,
/// mit wachsenden Abständen. Wer selbst auf „Trennen“ geht, bleibt getrennt. Eigener Faden.
pub fn keep_connected() {
    std::thread::spawn(|| {
        let mut idle_since: Option<Instant> = None;
        let mut next = Instant::now();
        let mut failed: HashMap<String, u32> = HashMap::new();
        let mut ranked = Instant::now();
        let mut linked = Vec::new();
        let mut guard = Ipv4Guard::default();
        loop {
            std::thread::sleep(Duration::from_secs(5));
            // Neue Netze kennen „WLAN bevorzugen“ noch nicht
            let devices = run(&["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"]).unwrap_or_default();
            let now = connected_wifi(&devices);
            if now != linked {
                if link() == Link::Wifi && !now.is_empty() {
                    apply_link(Link::Wifi);
                }
                linked = now;
            }
            guard.look(&devices);
            if prefer() == Prefer::Best && ranked.elapsed() > Duration::from_secs(60) {
                rank();
                ranked = Instant::now();
            }
            let Some(card) = idle_card(&devices) else {
                idle_since = None;
                failed.clear();
                continue;
            };
            let since = *idle_since.get_or_insert_with(|| {
                next = Instant::now() + PATIENCE;
                Instant::now()
            });
            if since.elapsed() < PATIENCE || Instant::now() < next {
                continue;
            }
            // Nach „Trennen“ steht hier „no“
            if run(&["-g", "GENERAL.AUTOCONNECT", "device", "show", &card]).is_none_or(|t| t.trim() != "yes") {
                continue;
            }
            match choose(prefer(), &saved(), &visible(), &failed) {
                Some(name) => {
                    eprintln!("nocta-panel: WLAN steht seit {} s, verbinde neu", since.elapsed().as_secs());
                    if run(&["-w", "45", "connection", "up", "id", &name, "ifname", &card]).is_none() {
                        *failed.entry(name).or_default() += 1;
                    }
                }
                // Nichts Bekanntes zu sehen: suchen lassen, das Ergebnis zählt beim nächsten Mal
                None => {
                    run(&["device", "wifi", "rescan", "ifname", &card]);
                }
            }
            let tries: u32 = failed.values().sum();
            next = Instant::now() + Duration::from_secs((15u64 << tries.min(5)).min(300));
        }
    });
}

// ---------------------------------------------------------------- Verbunden, aber ohne IPv4 (D-252)

/// Karten mit IPv4, aus `/proc/net/route`: Jede Adresse bringt mindestens den Weg ins eigene Netz mit
fn cards_with_ipv4(routes: &str) -> Vec<&str> {
    routes.lines().skip(1).filter_map(|l| l.split_whitespace().next()).collect()
}

/// Stehende Verbindungen (Kabel und WLAN) ohne IPv4: (Karte, Profilname)
fn without_ipv4(devices: &str, routes: &str) -> Vec<(String, String)> {
    let have = cards_with_ipv4(routes);
    let fields = devices.lines().map(split_terse).filter(|f| f.len() >= 4 && matches!(f[1].as_str(), "wifi" | "ethernet"));
    fields.filter(|f| f[2] == "connected" && !have.contains(&f[0].as_str())).map(|f| (f[0].clone(), f[3].clone())).collect()
}

/// UUIDs der Netze, die schon einmal IPv4 vergeben haben. Reine IPv6-Netze lässt Nocta so in Ruhe
fn ipv4_path() -> Option<std::path::PathBuf> {
    crate::config_dir().map(|d| d.join("ipv4-networks"))
}

fn uuid_on(card: &str) -> Option<String> {
    run(&["-g", "GENERAL.CON-UUID", "device", "show", card]).map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

fn had_ipv4(uuid: &str) -> bool {
    ipv4_path().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| t.lines().any(|l| l == uuid))
}

fn remember_ipv4(uuid: &str) {
    let Some(path) = ipv4_path().filter(|_| !had_ipv4(uuid)) else { return };
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    // Die letzten 200 Netze reichen
    let lines: Vec<&str> = old.lines().chain([uuid]).collect();
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let _ = std::fs::write(&path, lines[lines.len().saturating_sub(200)..].join("\n") + "\n");
}

/// Karten, denen gerade die gewohnte IPv4-Adresse fehlt
fn lost_ipv4(devices: &str) -> Vec<String> {
    let routes = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let missing = without_ipv4(devices, &routes).into_iter().map(|(card, _)| card);
    missing.filter(|card| uuid_on(card).is_some_and(|u| had_ipv4(&u))).collect()
}

/// Fehlt einer stehenden Verbindung die gewohnte IPv4-Adresse? Für `nocta-ctl wifi`
pub(crate) fn ipv4_missing(devices: &str) -> bool {
    !lost_ipv4(devices).is_empty()
}

/// Adresse sofort neu anfragen. Die Verbindung bleibt dabei stehen. NetworkManager startet DHCP nur neu,
/// wenn sich an den IPv4-Einstellungen etwas ändert (ein bloßes `reapply` tut nichts), deshalb jedes Mal
/// eine andere, lange Wartezeit. Sie gilt nur für die laufende Verbindung, das Profil bleibt unberührt
fn ask_again(card: &str) -> bool {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    run(&["device", "modify", card, "ipv4.dhcp-timeout", &(100_000 + now % 100_000).to_string()]).is_some()
}

/// Ganz neu verbinden. Manche Repeater beantworten nach einem Wechsel der Funkstelle keine Adressanfrage mehr,
/// bis sich die Karte neu anmeldet (D-256)
fn reconnect(card: &str, uuid: &str) -> bool {
    run(&["-w", "45", "connection", "up", "uuid", uuid, "ifname", card]).is_some()
}

/// `nocta-ctl wifi renew`
pub fn renew() -> Result<(), String> {
    let devices = run(&["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"]).unwrap_or_default();
    if lost_ipv4(&devices).iter().all(|card| uuid_on(card).is_some_and(|u| reconnect(card, &u))) {
        Ok(())
    } else {
        Err(tr("Verbindung fehlgeschlagen").into())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Remedy {
    /// Nur die Adresse neu anfragen
    Ask,
    Reconnect,
}

/// Was nach wie vielen Sekunden ohne IPv4 dran ist. Danach versucht es nur noch NetworkManager selbst
const REMEDIES: [(u64, Remedy); 6] = [
    (30, Remedy::Ask),
    (60, Remedy::Reconnect),
    (120, Remedy::Ask),
    (180, Remedy::Reconnect),
    (300, Remedy::Ask),
    (600, Remedy::Reconnect),
];

/// Was jetzt dran ist, und der nächste Eintrag in `REMEDIES`. Ging die Adresse mitten in der Verbindung verloren
/// (`lost`), hat der Router schon rund 15 s geschwiegen: gleich neu verbinden. Direkt nach dem Verbinden
/// kommt IPv4 dagegen oft später als IPv6, da hilft Warten
fn remedy(step: usize, passed: u64, lost: bool) -> Option<(Remedy, usize)> {
    if lost {
        return Some((Remedy::Reconnect, step));
    }
    REMEDIES.get(step).filter(|(after, _)| passed >= *after).map(|(_, r)| (*r, step + 1))
}

/// Karte und Profil, denen IPv4 fehlt oder gerade noch fehlte
struct Gap {
    since: Instant,
    /// Nächster Eintrag in `REMEDIES`
    step: usize,
    /// Seit wann die Adresse wieder da oder die Karte weg ist
    gone: Option<Instant>,
}

/// So lange muss die Adresse halten, bis die Zählung von vorn beginnt: Nach jeder neuen Anfrage zeigt
/// NetworkManager die alte Adresse noch rund 15 s, auch wenn der Router schweigt
const SETTLED: u64 = 40;

/// Wechselt die Karte zu einer anderen Funkstelle desselben Netzes, fragt NetworkManager die Adresse neu an.
/// Schweigt der Router, wirft NetworkManager die IPv4-Adresse weg, bleibt
/// mit IPv6 „verbunden“ und fragt immer seltener, zuletzt etwa jede Minute. Seiten ohne IPv6 wie github.com
/// sind so lange nicht zu finden
#[derive(Default)]
struct Ipv4Guard {
    /// Verbindungen mit IPv4, schon vermerkt
    seen: Vec<(String, String)>,
    missing: HashMap<(String, String), Gap>,
}

impl Ipv4Guard {
    fn look(&mut self, devices: &str) {
        let Ok(routes) = std::fs::read_to_string("/proc/net/route") else { return };
        let mut missing = without_ipv4(devices, &routes);
        if missing.iter().any(|c| self.seen.contains(c)) {
            // Nur ein kurzer Adresswechsel? Nach 2 s noch einmal hinsehen
            std::thread::sleep(Duration::from_secs(2));
            let routes = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
            missing = without_ipv4(devices, &routes);
        }
        let up = without_ipv4(devices, "");
        self.seen.retain(|c| up.contains(c));
        for c in up.iter().filter(|c| !missing.contains(c)) {
            if !self.seen.contains(c) {
                if let Some(uuid) = uuid_on(&c.0) {
                    remember_ipv4(&uuid);
                }
                self.seen.push(c.clone());
            }
        }
        self.missing.retain(|c, gap| {
            if missing.contains(c) {
                gap.gone = None;
                return true;
            }
            gap.gone.get_or_insert_with(Instant::now).elapsed().as_secs() < SETTLED
        });
        for c in missing {
            let gap = self.missing.entry(c.clone()).or_insert_with(|| Gap { since: Instant::now(), step: 0, gone: None });
            let passed = gap.since.elapsed().as_secs();
            // Je Verlust nur einmal sofort; erst mit neuer Adresse zählt die Verbindung wieder als gesehen
            let lost = self.seen.iter().position(|s| *s == c).map(|i| self.seen.remove(i)).is_some();
            let Some((remedy, next)) = remedy(gap.step, passed, lost) else { continue };
            gap.step = next;
            let Some(uuid) = uuid_on(&c.0).filter(|u| had_ipv4(u)) else { continue };
            eprintln!("nocta-panel: {} seit {passed} s ohne IPv4 (dhcp4), {remedy:?}", c.0);
            match remedy {
                Remedy::Ask => ask_again(&c.0),
                Remedy::Reconnect => reconnect(&c.0, &uuid),
            };
        }
    }
}

// ---------------------------------------------------------------- Kabel oder WLAN (D-212)

/// Worüber das Internet läuft, wenn Kabel und WLAN zugleich verbunden sind
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Link {
    #[default]
    Wired,
    Wifi,
}

impl Link {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "wired" => Some(Self::Wired),
            "wifi" => Some(Self::Wifi),
            _ => None,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Wired => "wired",
            Self::Wifi => "wifi",
        }
    }
    /// Metrik der WLAN-Profile, kleiner gewinnt. NetworkManager gibt Kabel 100 und WLAN 600 (-1 = so lassen)
    fn metric(self) -> &'static str {
        match self {
            Self::Wired => "-1",
            Self::Wifi => "50",
        }
    }
}

fn link_path() -> Option<std::path::PathBuf> {
    crate::config_dir().map(|d| d.join("network-link"))
}

pub fn link() -> Link {
    link_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| Link::parse(t.trim())).unwrap_or_default()
}

/// Metrik eines WLAN-Profils setzen. `Some(true)`, wenn sich etwas geändert hat
fn set_metric(name: &str, metric: &str) -> Option<bool> {
    let now = run(&["-t", "-e", "no", "-f", "ipv4.route-metric,ipv6.route-metric", "connection", "show", "id", name])?;
    if parse_device(&now).iter().all(|(_, v)| v == metric) {
        return Some(false);
    }
    run(&["connection", "modify", "id", name, "ipv4.route-metric", metric, "ipv6.route-metric", metric]).map(|_| true)
}

/// Karten und Profile der stehenden WLAN-Verbindungen aus `nmcli -t -f DEVICE,TYPE,STATE,CONNECTION device`
fn connected_wifi(devices: &str) -> Vec<(String, String)> {
    let fields = devices.lines().map(split_terse).filter(|f| f.len() >= 4 && f[1] == "wifi" && f[2] == "connected");
    fields.map(|f| (f[0].clone(), f[3].clone())).collect()
}

/// Vorrang auf die stehenden WLAN-Verbindungen anwenden, ohne sie zu trennen
fn apply_link(l: Link) -> bool {
    let devices = run(&["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"]).unwrap_or_default();
    connected_wifi(&devices).iter().all(|(card, name)| match set_metric(name, l.metric()) {
        Some(true) => run(&["device", "reapply", card]).is_some(),
        Some(false) => true,
        None => false,
    })
}

/// `nocta-ctl wifi link wired|wifi`
pub fn set_link(l: Link) -> Result<(), String> {
    let denied = || tr("Keine Berechtigung, das Netzwerk zu ändern.").to_string();
    // Alle gespeicherten Netze, damit es auch beim nächsten Verbinden gleich stimmt. Die stehenden kommen
    // danach dran: Nur für sie muss die Karte die Änderung übernehmen
    let all = saved();
    if !all.iter().filter(|s| !s.active).all(|s| set_metric(&s.name, l.metric()).is_some()) || !apply_link(l) {
        return Err(denied());
    }
    let path = link_path().ok_or("HOME?")?;
    std::fs::create_dir_all(path.parent().unwrap())
        .and_then(|_| std::fs::write(&path, l.id()))
        .map_err(|e| tf!("nicht gespeichert: {e}", "not saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_access_points_and_addresses() {
        let a = parse_aps("*:Heim:AA\\:BB\\:CC\\:DD\\:EE\\:FF:36:5180 MHz:540 Mbit/s:82:WPA2 WPA3:wlan0\n");
        assert_eq!((a[0].bssid.as_str(), a[0].mhz, a[0].signal, a[0].device.as_str()), ("AA:BB:CC:DD:EE:FF", 5180, 82, "wlan0"));
        assert_eq!((band(2437), band(5180), band(6055)), ("2,4 GHz", "5 GHz", "6 GHz"));
        let t = "GENERAL.HWADDR:00:11:22:33:44:55\nIP4.ADDRESS[1]:192.168.178.23/24\nIP4.GATEWAY:192.168.178.1\nIP4.DNS[1]:192.168.178.1\n\
                 DHCP4.OPTION[3]:dhcp_lease_time = 864000\nDHCP4.OPTION[5]:expiry = 1090000\nIP6.ADDRESS[1]:fd00::5/64\n\
                 IP6.ADDRESS[2]:2001:db8::5/64\nIP6.ADDRESS[3]:fe80::1/64\nIP6.GATEWAY:--\n";
        let rows = address_rows(&parse_device(t), 1_000_000);
        let get = |k: &str| rows.iter().find(|(t, _)| t == k).unwrap_or_else(|| panic!("{k}: {rows:?}")).1.as_str();
        assert_eq!(get("IPv4-Adresse"), "192.168.178.23/24");
        assert_eq!(get("Link-Local-Adresse (IPv6)"), "fe80::1/64");
        assert_eq!(get("Unique-Local-Adresse (IPv6)"), "fd00::5/64");
        assert_eq!(get("Globale Adresse (IPv6)"), "2001:db8::5/64");
        assert_eq!(get("IP-Lease"), "10 Tage, noch 1 Tag 1 Std.");
        assert_eq!(get("MAC-Adresse dieses Geräts"), "00:11:22:33:44:55");
    }

    #[test]
    fn notices_a_connection_without_ipv4() {
        let devices = "wlan0:wifi:connected:Heim\neth0:ethernet:connected:Kabel\nwlan1:wifi:connecting (getting IP configuration):Oma\nlo:loopback:connected (externally):lo\n";
        let head = "Iface\tDestination\tGateway\n";
        let eth = format!("{head}eth0\t00000000\t0101A8C0\n");
        assert_eq!(without_ipv4(devices, &eth), [("wlan0".to_string(), "Heim".to_string())]);
        assert_eq!(without_ipv4(devices, &format!("{eth}wlan0\t0001A8C0\t00000000\n")), []);
        assert!(REMEDIES.windows(2).all(|w| w[0].0 < w[1].0), "der Reihe nach");
        // Mitten in der Verbindung verloren: sofort. Frisch verbunden: warten
        assert_eq!(remedy(0, 0, true), Some((Remedy::Reconnect, 0)));
        assert_eq!(remedy(0, 20, false), None);
        assert_eq!(remedy(0, 30, false), Some((Remedy::Ask, 1)));
        assert_eq!(remedy(REMEDIES.len(), 9999, false), None);
    }

    #[test]
    fn qr_code_escapes_and_has_finder_patterns() {
        assert_eq!(qr_text("Ca;fé", "a:b\\c", false), r"WIFI:T:WPA;S:Ca\;fé;P:a\:b\\c;;");
        assert_eq!(qr_text("Offen", "", true), "WIFI:T:nopass;S:Offen;H:true;;");
        let q = qr_rows("WIFI:T:nopass;S:Offen;;");
        assert!(q.len() >= 21 && q.iter().all(|r| r.len() == q.len()));
        assert!(q[0].starts_with("11111110") && q[0].ends_with("01111111"));
    }

    fn net(name: &str, priority: i32, used: u64) -> Saved {
        Saved { name: name.into(), auto: true, priority, used, active: false }
    }

    #[test]
    fn picks_last_or_best_and_moves_on_after_failures() {
        let s = parse_saved("802-11-wireless:yes:0:100:no:Heim\n802-11-wireless:yes:0:200:no:Heim: 5G\n802-11-wireless:no:0:999:no:Café\n802-3-ethernet:yes:0:1:yes:Kabel\n");
        assert_eq!(s.len(), 3);
        let v = HashMap::from([("Heim".to_string(), 80), ("Heim: 5G".to_string(), 40), ("Café".to_string(), 99)]);
        let mut failed = HashMap::new();
        assert_eq!(choose(Prefer::Last, &s, &v, &failed).as_deref(), Some("Heim: 5G"));
        assert_eq!(choose(Prefer::Best, &s, &v, &failed).as_deref(), Some("Heim"));
        failed.insert("Heim".to_string(), 1);
        assert_eq!(choose(Prefer::Best, &s, &v, &failed).as_deref(), Some("Heim: 5G"));
        assert_eq!(choose(Prefer::Best, &s, &HashMap::new(), &failed), None);
    }

    #[test]
    fn ranks_only_when_clearly_stronger() {
        let v = HashMap::from([("A".to_string(), 80), ("B".to_string(), 50), ("C".to_string(), 90)]);
        let s = [net("A", 0, 1), net("B", 0, 2), net("C", 50, 3)];
        assert_eq!(ranking(&s, &v), [("A".to_string(), 9), ("B".to_string(), 6)], "von Hand gesetzter Vorrang bleibt");
        assert_eq!(ranking(&[net("A", 9, 1), net("B", 6, 2)], &v), []);
        let close = HashMap::from([("A".to_string(), 55), ("B".to_string(), 60)]);
        assert_eq!(ranking(&[net("A", 9, 1), net("B", 6, 2)], &close), [], "kein Pendeln bei ähnlichem Signal");
    }

    #[test]
    fn helps_only_an_idle_card() {
        assert_eq!(idle_card("wlan0:wifi:disconnected\np2p-dev-wlan0:wifi-p2p:disconnected\n").as_deref(), Some("wlan0"));
        for busy in [
            "wlan0:wifi:disconnected\nwlan1:wifi:connecting (configuring)",
            "wlan0:wifi:connected",
            "wlan0:wifi:unavailable",
            "eth0:ethernet:disconnected",
        ] {
            assert_eq!(idle_card(busy), None, "{busy}");
        }
    }

    #[test]
    fn finds_connected_wifi_cards() {
        let t = "wlan0:wifi:connected:Heim\\: 5G\nenp5s0:ethernet:connected:Kabel\nwlan1:wifi:connecting (prepare):Heim\n";
        assert_eq!(connected_wifi(t), [("wlan0".to_string(), "Heim: 5G".to_string())]);
        assert_eq!(Link::parse("wifi"), Some(Link::Wifi));
        assert_eq!(Link::default(), Link::Wired);
    }

    /// Server, der jedem Frager dessen Port plus `shift` nennt
    fn stun_server(shift: u16) -> SocketAddr {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = s.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut b = [0u8; 100];
            while let Ok((_, SocketAddr::V4(from))) = s.recv_from(&mut b) {
                let mut r = vec![1, 1, 0, 12];
                r.extend(&b[4..20]);
                r.extend([0, 0x20, 0, 8, 0, 1]);
                r.extend((from.port() + shift).to_be_bytes().iter().zip(COOKIE).map(|(a, c)| a ^ c));
                r.extend([203, 0, 113, 7].iter().zip(COOKIE).map(|(a, c)| a ^ c));
                let _ = s.send_to(&r, from);
            }
        });
        addr
    }

    #[test]
    fn nat_type_from_two_servers() {
        let (kind, seen) = nat_with([Some(stun_server(0)), Some(stun_server(0))]);
        assert_eq!((kind, *seen.unwrap().ip()), (Nat::Moderate, Ipv4Addr::new(203, 0, 113, 7)));
        assert_eq!(nat_with([Some(stun_server(0)), Some(stun_server(1))]).0, Nat::Strict);
        assert_eq!(nat_with([None, None]), (Nat::Blocked, None));
        let a = |ip: [u8; 4]| Some(SocketAddrV4::new(ip.into(), 5000));
        assert_eq!(nat_kind(Some([203, 0, 113, 7].into()), [a([203, 0, 113, 7]), None]), Nat::Open);
        assert_eq!(nat_kind(Some([10, 0, 0, 2].into()), [None, a([203, 0, 113, 7])]), Nat::Unsure);
    }
}
