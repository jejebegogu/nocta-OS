//! Logitech-Mäuse und -Tastaturen über Solaar (D-059). Logi Options+ gibt es nicht für Linux;
//! Solaar (Debian-Paket, udev-Regeln für den Benutzer) spricht HID++ mit Unifying/Bolt-Empfängern
//! und Bluetooth-Geräten. Nocta liest `solaar show` (Geräte, Akku) und `solaar config GERÄT`
//! (Einstellungen mit möglichen Werten) und setzt Werte mit `solaar config GERÄT NAME WERT`.
//! Tastenbelegung, Gesten und Regeln je App bleiben in Solaars eigenem Fenster (Regel-Editor).

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::process::Command;

fn solaar() -> Command {
    Command::new(std::env::var("NOCTA_SOLAAR_BIN").unwrap_or_else(|_| "solaar".into()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub name: String,
    pub kind: String,
    pub serial: String,
    pub online: bool,
    /// Akkustand in Prozent, falls bekannt
    pub battery: Option<u8>,
    pub charging: bool,
}

/// Geräte aus `solaar show`. Kopfzeile eines Geräts: `  N: Name` (am Empfänger) oder ein Name
/// ohne Einrückung, dem fünffach eingerückte Zeilen folgen (direkt per USB/Bluetooth).
pub fn parse_show(out: &str) -> Vec<Device> {
    let lines: Vec<&str> = out.lines().collect();
    let mut list: Vec<Device> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let next_is_device = lines.get(i + 1).is_some_and(|n| n.starts_with("     ") && !n.starts_with("      "));
        let header = if let Some(rest) = l.strip_prefix("  ").filter(|r| !r.starts_with(' ')) {
            rest.split_once(": ").filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty()).map(|(_, name)| name)
        } else if !l.is_empty() && !l.starts_with(' ') && next_is_device {
            Some(*l)
        } else {
            None
        };
        if let Some(name) = header {
            if name == "Device not found" {
                continue;
            }
            list.push(Device {
                name: name.trim().into(),
                kind: String::new(),
                serial: String::new(),
                online: true,
                battery: None,
                charging: false,
            });
            continue;
        }
        let Some(d) = list.last_mut() else { continue };
        let t = l.trim();
        if t == "Device is offline." {
            d.online = false;
        } else if let Some(v) = t.strip_prefix("Kind") {
            d.kind = v.trim_start_matches([' ', ':']).trim().into();
        } else if let Some(v) = t.strip_prefix("Serial number:") {
            d.serial = v.trim().into();
        } else if let Some(v) = t.strip_prefix("Battery:") {
            // „80%, discharging.“ oder „90% 3900mV , recharging, next level 50%.“
            d.battery = v.trim().split(['%', ' ', ',']).next().and_then(|p| p.parse().ok());
            let low = v.to_lowercase();
            d.charging = low.contains("recharging") || low.contains("charging") && !low.contains("discharging") || low.contains("full");
        }
    }
    list
}

/// Eine Einstellung aus `solaar config GERÄT`.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub name: String,
    pub label: String,
    pub description: String,
    /// toggle, choice oder other
    pub kind: &'static str,
    pub choices: Vec<String>,
    pub value: Option<String>,
}

/// Blöcke aus `# Bezeichnung`, `# Beschreibung`, `#   possible values: …` und `name = wert`.
pub fn parse_config(out: &str) -> Vec<Setting> {
    let mut list = Vec::new();
    let mut comments: Vec<String> = Vec::new();
    for l in out.lines() {
        if let Some(c) = l.strip_prefix('#') {
            comments.push(c.trim().to_string());
            continue;
        }
        let Some((name, value)) = l.split_once(" = ").or_else(|| l.split_once(" =")) else {
            comments.clear();
            continue;
        };
        let name = name.trim();
        if name.is_empty() || name.contains(' ') {
            comments.clear();
            continue;
        }
        let possible = comments.iter().find_map(|c| c.strip_prefix("possible values:").map(str::trim));
        let (kind, choices) = match possible {
            Some(p) if p.starts_with("on/") => ("toggle", Vec::new()),
            Some(p) if p.starts_with("one of [") => {
                let inner = p.trim_start_matches("one of [").split(']').next().unwrap_or("");
                ("choice", inner.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect())
            }
            _ => ("other", Vec::new()),
        };
        let texts: Vec<&String> = comments.iter().filter(|c| !c.starts_with("possible values:")).collect();
        let value = value.trim();
        list.push(Setting {
            name: name.into(),
            label: texts.first().map(|s| s.to_string()).unwrap_or_else(|| name.into()),
            description: texts.get(1).map(|s| s.to_string()).unwrap_or_default(),
            kind,
            choices,
            value: (!value.starts_with('?')).then(|| value.to_string()),
        });
        comments.clear();
    }
    list
}

fn run(args: &[&str]) -> Result<String, String> {
    let out = solaar().args(args).output().map_err(|e| tf!("Solaar fehlt ({e})", "Solaar is missing ({e})"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.lines().last().unwrap_or(tr("Solaar meldet einen Fehler")).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Geräte als JSON, Einstellungen je erreichbarem Gerät dabei.
pub fn state_json() -> Value {
    let show = match run(&["show"]) {
        Ok(s) => s,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    let devices: Vec<Value> = parse_show(&show)
        .into_iter()
        .map(|d| {
            let settings = if d.online && !d.serial.is_empty() {
                run(&["config", &d.serial]).map(|s| parse_config(&s)).unwrap_or_default()
            } else {
                Vec::new()
            };
            json!({
                "name": d.name, "kind": d.kind, "serial": d.serial, "online": d.online,
                "battery": d.battery, "charging": d.charging,
                "settings": settings.iter().map(|s| json!({
                    "name": s.name, "label": s.label, "description": s.description,
                    "kind": s.kind, "choices": s.choices, "value": s.value,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({"ok": true, "devices": devices})
}

/// Wert setzen (Gerät über Seriennummer).
pub fn set(serial: &str, name: &str, value: &str) -> Result<(), String> {
    run(&["config", serial, name, value]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOW: &str = "Bolt Receiver
  Device path  : /dev/hidraw1
  USB id       : 046d:c548
  Serial       : ABCD1234
  Has 2 paired device(s) out of a maximum of 6.
  1: MX Master 3S
     Device path  : /dev/hidraw2
     WPID         : B034
     Codename     : MX Master 3S
     Kind         : mouse
     Protocol     : HID++ 4.5
     Serial number: 1F2E3D4C
     Supports 34 HID++ 2.0 features:
         0: ROOT                   {0000} V0
     Battery: 85%, discharging.
  2: MX Keys
     Device is offline.
G502 X
     Device path  : /dev/hidraw5
     Kind         : mouse
     Serial number: 99887766
     Battery: 90% 3900mV , recharging.
";

    #[test]
    fn show_lists_receiver_devices_and_direct_ones() {
        let d = parse_show(SHOW);
        assert_eq!(d.len(), 3, "{d:?}");
        assert_eq!((d[0].name.as_str(), d[0].kind.as_str(), d[0].serial.as_str()), ("MX Master 3S", "mouse", "1F2E3D4C"));
        assert_eq!((d[0].battery, d[0].charging, d[0].online), (Some(85), false, true));
        assert_eq!((d[1].name.as_str(), d[1].online), ("MX Keys", false));
        assert_eq!((d[2].name.as_str(), d[2].battery, d[2].charging), ("G502 X", Some(90), true));
    }

    #[test]
    fn config_blocks_become_settings() {
        let out = "MX Master 3S (MX Master 3S) [B034:1F2E3D4C]

# Scroll Wheel Resolution
# High-sensitivity mode for vertical scroll with the wheel.
#   possible values: on/true/t/yes/y/1 or off/false/f/no/n/0 or Toggle/~
hires-smooth-resolution = False

# Sensitivity (DPI)
# Mouse movement sensitivity
#   possible values: one of [ 200, 400, 800, 1000, 1600 ], or higher/lower/highest/max/lowest/min
dpi = 1000

# Divert G and M Keys
divert-gkeys = ? (failed to read from device)
";
        let s = parse_config(out);
        assert_eq!(s.len(), 3);
        assert_eq!((s[0].name.as_str(), s[0].kind, s[0].value.as_deref()), ("hires-smooth-resolution", "toggle", Some("False")));
        assert_eq!(s[0].label, "Scroll Wheel Resolution");
        assert_eq!((s[1].kind, s[1].choices.len(), s[1].value.as_deref()), ("choice", 5, Some("1000")));
        assert_eq!(s[1].choices[0], "200");
        assert_eq!((s[2].kind, s[2].value.as_deref()), ("other", None));
    }
}
