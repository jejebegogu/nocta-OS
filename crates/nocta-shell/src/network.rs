//! Netzwerke: WLAN-Liste, Verbinden mit Passwort, Trennen, kabelgebundene Verbindung (D-051).
//!
//! Alles über NetworkManager (`nmcli`). Das Passwort geht über die Standardeingabe an
//! `nmcli --ask`, nie als Argument (sonst stünde es in der Prozessliste).

use serde_json::{json, Value};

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
fn nmcli() -> std::process::Command {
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

/// Liste und Zustand als JSON (`nocta-ctl wifi`); `rescan` fragt neu ab (dauert ein paar Sekunden).
pub fn state_json(rescan: bool) -> Value {
    let Some(radio) = run(&["-t", "-f", "WIFI", "radio"]) else { return Value::Null };
    let known = run(&["-t", "-f", "NAME,TYPE", "connection", "show"]).map(|t| parse_known(&t)).unwrap_or_default();
    let list = run(&["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "dev", "wifi", "list", "--rescan", if rescan { "yes" } else { "auto" }])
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
        "networks": list.iter().map(|n| json!({"ssid": n.ssid, "signal": n.signal, "security": n.security, "active": n.active, "known": n.known})).collect::<Vec<_>>(),
        "wired": wired,
    })
}

/// Mit einem WLAN verbinden. Ohne Passwort: offenes oder gespeichertes Netz. Ergebnis: (ok, Meldung).
pub fn connect(ssid: &str, password: Option<&str>) -> (bool, String) {
    use std::io::Write;
    let mut cmd = nmcli();
    if password.is_some() {
        cmd.arg("--ask");
    }
    cmd.args(["dev", "wifi", "connect", ssid])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let Ok(mut child) = cmd.spawn() else { return (false, "nmcli nicht gefunden".into()) };
    if let (Some(pw), Some(mut stdin)) = (password, child.stdin.take()) {
        let _ = writeln!(stdin, "{pw}");
    }
    let Ok(out) = child.wait_with_output() else { return (false, "nmcli antwortet nicht".into()) };
    let err = String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    if out.status.success() {
        return (true, format!("Verbunden mit {ssid}"));
    }
    (false, explain(&err))
}

/// nmcli-Fehler in einen verständlichen Satz übersetzen.
pub fn explain(err: &str) -> String {
    let e = err.to_lowercase();
    if e.contains("secrets were required") || e.contains("802-1x") || e.contains("password") && e.contains("invalid") {
        "Das Passwort stimmt nicht.".into()
    } else if e.contains("no network with ssid") {
        "Das Netz ist nicht mehr in Reichweite.".into()
    } else if e.contains("not authorized") {
        "Keine Berechtigung, das Netzwerk zu ändern.".into()
    } else if e.contains("timeout") || e.contains("timed out") {
        "Zeitüberschreitung beim Verbinden.".into()
    } else {
        let line = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("Verbindung fehlgeschlagen").trim();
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
    fn explains_errors() {
        assert_eq!(explain("Error: Connection activation failed: Secrets were required, but not provided."), "Das Passwort stimmt nicht.");
        assert_eq!(explain("Error: No network with SSID 'X' found."), "Das Netz ist nicht mehr in Reichweite.");
        assert_eq!(explain("Error: irgendwas anderes"), "irgendwas anderes");
    }
}
