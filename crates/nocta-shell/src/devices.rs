//! Akkus verbundener Geräte (Maus, Tastatur, Kopfhörer, Controller …) über UPower. UPower kennt
//! auch Bluetooth-Geräte (BlueZ) und Logitech-Empfänger (Kernel-Treiber hid-logitech-hidpp);
//! nur Geräte am Logi-Bolt-Empfänger fehlen dort, die holt `bolt.rs`.

use nocta_i18n::tr;
use std::collections::HashMap;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Mouse,
    Keyboard,
    Headphones,
    Gamepad,
    Phone,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub kind: Kind,
    pub percent: u32,
    pub charging: bool,
}

/// Gerätearten von UPower (UpDeviceKind); Netzteil (1), Laptop-Akku (2) und Bildschirm (4) zählen nicht
fn kind(t: u32) -> Option<Kind> {
    Some(match t {
        5 => Kind::Mouse,
        6 => Kind::Keyboard,
        8 => Kind::Phone,
        12 => Kind::Gamepad,
        // Headset, Lautsprecher, Kopfhörer
        17..=19 => Kind::Headphones,
        3 | 7 | 9 | 10 | 11 | 13..=16 | 20..=28 => Kind::Other,
        _ => return None,
    })
}

/// Grobe Stufen (UpDeviceLevel), wenn ein Gerät keine Prozente meldet
fn level_percent(level: u32) -> Option<u32> {
    match level {
        3 => Some(20),
        4 => Some(5),
        6 => Some(60),
        7 => Some(80),
        8 => Some(100),
        _ => None,
    }
}

pub fn from_props(p: &HashMap<String, OwnedValue>) -> Option<Device> {
    let num = |k: &str| p.get(k).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
    let k = kind(num("Type"))?;
    if p.get("IsPresent").and_then(|v| bool::try_from(v).ok()) == Some(false) {
        return None;
    }
    let level = num("BatteryLevel");
    let percent = match level_percent(level) {
        Some(l) => l,
        None => p.get("Percentage").and_then(|v| f64::try_from(v).ok())?.round() as u32,
    };
    // Frisch verbundene Geräte melden kurz „0 %, Zustand unbekannt“
    let state = num("State");
    if percent == 0 && state == 0 {
        return None;
    }
    let name = p.get("Model").and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok()).unwrap_or_default();
    let name = if name.is_empty() { default_name(k).to_string() } else { name };
    // 1 = lädt, 4 = voll
    Some(Device { name, kind: k, percent: percent.min(100), charging: matches!(state, 1 | 4) })
}

fn default_name(k: Kind) -> &'static str {
    match k {
        Kind::Mouse => tr("Maus"),
        Kind::Keyboard => tr("Tastatur"),
        Kind::Headphones => tr("Kopfhörer"),
        Kind::Gamepad => tr("Controller"),
        Kind::Phone => tr("Handy"),
        Kind::Other => tr("Gerät"),
    }
}

/// Systembus mit kurzer Wartezeit
pub fn connect() -> Option<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::system().ok()?.method_timeout(std::time::Duration::from_secs(2)).build().ok()
}

/// Alle Geräte mit Akku; ohne UPower eine leere Liste
pub fn read(c: &zbus::blocking::Connection) -> Vec<Device> {
    let up = "org.freedesktop.UPower";
    let paths: Vec<OwnedObjectPath> = c
        .call_method(Some(up), "/org/freedesktop/UPower", Some(up), "EnumerateDevices", &())
        .ok()
        .and_then(|m| m.body().deserialize().ok())
        .unwrap_or_default();
    let mut v: Vec<Device> = paths
        .iter()
        .filter_map(|p| {
            let m =
                c.call_method(Some(up), p, Some("org.freedesktop.DBus.Properties"), "GetAll", &("org.freedesktop.UPower.Device",)).ok()?;
            from_props(&m.body().deserialize().ok()?)
        })
        .collect();
    v.sort_by(|a, b| (a.kind as u8, &a.name).cmp(&(b.kind as u8, &b.name)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    fn props(t: u32, pct: f64, state: u32, level: u32, model: &str) -> HashMap<String, OwnedValue> {
        let v = |v: Value| v.try_to_owned().unwrap();
        HashMap::from([
            ("Type".into(), v(t.into())),
            ("Percentage".into(), v(pct.into())),
            ("State".into(), v(state.into())),
            ("BatteryLevel".into(), v(level.into())),
            ("Model".into(), v(model.into())),
        ])
    }

    #[test]
    fn reads_devices_but_not_the_laptop() {
        let d = from_props(&props(5, 71.6, 2, 1, "MX Master 3S")).unwrap();
        assert_eq!(d, Device { name: "MX Master 3S".into(), kind: Kind::Mouse, percent: 72, charging: false });
        assert!(from_props(&props(2, 50.0, 2, 1, "Akku")).is_none(), "Laptop-Akku ist ein eigener Baustein");
        assert!(from_props(&props(1, 0.0, 0, 1, "Netzteil")).is_none());
        assert_eq!(from_props(&props(6, 55.0, 2, 4, "")).unwrap().percent, 5, "nur Stufe „kritisch“");
        assert_eq!(from_props(&props(6, 55.0, 2, 1, "")).unwrap().name, "Tastatur");
        assert!(from_props(&props(17, 0.0, 0, 1, "Frisch verbunden")).is_none());
        assert!(from_props(&props(17, 100.0, 4, 1, "Kopfhörer")).unwrap().charging);
    }
}
