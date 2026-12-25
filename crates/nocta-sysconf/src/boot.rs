//! Einstellungen des Startmenüs (nocta-boot, D-110). Sie stehen in EFI-Variablen, weil das Menü
//! läuft, bevor irgendeine Nocta-Partition lesbar ist, und weil sie so auch gelten, wenn die ESP
//! Windows gehört. Lesen geht ohne Rechte, Schreiben braucht root.
use crate::{path, test_mode};
use nocta_boot::config::{
    hideable, parse_hidden, valid_id, Config, Mode, DEFAULT_ID, LAST_ID, LOADER_VENDOR, VAR_CONFIG, VAR_ENTRIES, VAR_TRY, VENDOR,
    WINDOWS_ID,
};
use nocta_i18n::{tf, tr};
use std::io::{ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Mode,
    Timeout,
    Default,
    Next,
    Animations,
    Graphical,
    Hidden,
}

const EFIVARS: &str = "/sys/firmware/efi/efivars";
/// Einmal-Start von systemd-boot, den auch unser Menü beachtet
const ONESHOT: &str = "LoaderEntryOneShot";
/// „wie eingestellt“ bei `Field::Next`
const NONE: &str = "none";

fn var_path(name: &str, vendor: &str) -> PathBuf {
    path(&format!("{EFIVARS}/{name}-{vendor}"))
}

/// Inhalt ohne die vier Attribut-Bytes, die efivarfs voranstellt
fn read_var(name: &str, vendor: &str) -> Option<Vec<u8>> {
    std::fs::read(var_path(name, vendor)).ok().filter(|d| d.len() > 4).map(|d| d[4..].to_vec())
}

extern "C" {
    fn ioctl(fd: std::ffi::c_int, request: std::ffi::c_ulong, ...) -> std::ffi::c_int;
}

/// efivarfs schützt vorhandene Variablen mit dem Attribut „unveränderlich“ (wie `chattr -i`).
/// Klappt das nicht, meldet das folgende Schreiben oder Löschen den Fehler.
fn unlock(p: &Path) {
    const FS_IOC_GETFLAGS: std::ffi::c_ulong = 0x8008_6601;
    const FS_IOC_SETFLAGS: std::ffi::c_ulong = 0x4008_6602;
    const FS_IMMUTABLE_FL: std::ffi::c_long = 0x10;
    if test_mode() {
        return;
    }
    let Ok(f) = std::fs::File::open(p) else { return };
    let mut flags: std::ffi::c_long = 0;
    // SAFETY: gültiger Dateideskriptor; der Kernel liest und schreibt höchstens ein long
    unsafe {
        if ioctl(f.as_raw_fd(), FS_IOC_GETFLAGS, &mut flags) == 0 && flags & FS_IMMUTABLE_FL != 0 {
            flags &= !FS_IMMUTABLE_FL;
            ioctl(f.as_raw_fd(), FS_IOC_SETFLAGS, &flags);
        }
    }
}

fn write_var(name: &str, vendor: &str, data: &[u8]) -> Result<(), String> {
    if !path(EFIVARS).is_dir() {
        return Err(tr("Dieses System wurde nicht über UEFI gestartet, der Boot-Manager lässt sich hier nicht einstellen").into());
    }
    let p = var_path(name, vendor);
    unlock(&p);
    // Attribute NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS, alles in einem einzigen write()
    let buf = [&[7, 0, 0, 0], data].concat();
    let fail = |e: std::io::Error| tf!("EFI-Variable {name} nicht schreibbar: {e}", "EFI variable {name} not writable: {e}");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(test_mode()).open(&p).map_err(fail)?;
    f.write_all(&buf).map_err(fail)
}

fn delete_var(name: &str, vendor: &str) -> Result<(), String> {
    let p = var_path(name, vendor);
    unlock(&p);
    match std::fs::remove_file(&p) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(tf!("EFI-Variable {name} nicht löschbar: {e}", "EFI variable {name} not deletable: {e}"))
        }
        _ => Ok(()),
    }
}

fn utf16(d: &[u8]) -> String {
    let u: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u)
}

fn config() -> Config {
    read_var(VAR_CONFIG, VENDOR).map(|d| Config::parse(&String::from_utf8_lossy(&d))).unwrap_or_default()
}

/// Systeme, die das Startmenü beim letzten Start gefunden hat: (Kennung, Name). Lief das neue Menü
/// noch nie, aus der Liste von systemd-boot.
fn systems() -> Vec<(String, String)> {
    let ours: Vec<(String, String)> = read_var(VAR_ENTRIES, VENDOR)
        .map(|d| {
            String::from_utf8_lossy(&d)
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .filter(|(id, _)| valid_id(id))
                .map(|(id, title)| (id.into(), tr(title).into()))
                .collect()
        })
        .unwrap_or_default();
    if !ours.is_empty() {
        return ours;
    }
    let mut out = vec![(DEFAULT_ID.to_string(), "Nocta".to_string())];
    let list = read_var("LoaderEntries", LOADER_VENDOR).map(|d| utf16(&d)).unwrap_or_default();
    for id in list.split('\0') {
        match id {
            WINDOWS_ID => out.push((id.into(), "Windows".into())),
            "nocta-safe.conf" => out.push((id.into(), tr("Sicherer Modus").into())),
            _ => {}
        }
    }
    out
}

fn next() -> Option<String> {
    let id = utf16(&read_var(ONESHOT, LOADER_VENDOR)?);
    Some(id.trim_end_matches('\0').to_string()).filter(|i| valid_id(i))
}

pub fn get(f: Field) -> String {
    let c = config();
    match f {
        Field::Mode => c.mode.name().into(),
        Field::Timeout => c.timeout.to_string(),
        Field::Default => c.default,
        Field::Next => next().unwrap_or_else(|| NONE.into()),
        Field::Animations => c.animations.to_string(),
        Field::Graphical => c.graphical.to_string(),
        Field::Hidden => c.hidden.join(","),
    }
}

fn choices(f: Field) -> Vec<(String, String)> {
    let hidden = config().hidden;
    let mut out = systems();
    out.retain(|(id, _)| !hidden.contains(id));
    if f == Field::Next {
        out.insert(0, (NONE.into(), tr("Wie eingestellt").into()));
    } else {
        out.push((LAST_ID.into(), tr("Zuletzt gestartetes System").into()));
    }
    let cur = get(f);
    if !out.iter().any(|(id, _)| *id == cur) {
        out.push((cur.clone(), tf!("{cur} (gerade nicht gefunden)", "{cur} (not found right now)")));
    }
    out
}

/// Kennungen (Standard-System, nächster Start): nur, was das Menü kennt
pub fn validate(f: Field, value: &str) -> Result<String, String> {
    if f == Field::Hidden {
        return match value.split(',').map(str::trim).find(|i| !i.is_empty() && !hideable(i)) {
            Some(i) => Err(tf!("„{i}“ lässt sich nicht ausblenden", "“{i}” can't be hidden")),
            None => Ok(parse_hidden(value).join(",")),
        };
    }
    let c = choices(f);
    if c.iter().any(|(id, _)| id == value) {
        return Ok(value.into());
    }
    let known: Vec<&str> = c.iter().map(|(id, _)| id.as_str()).collect();
    Err(tf!("Unbekanntes System „{value}“ (bekannt: {})", "Unknown system “{value}” (known: {})", known.join(", ")))
}

pub fn set(f: Field, value: &str) -> Result<(), String> {
    let mut c = config();
    match f {
        Field::Next if value == NONE => return delete_var(ONESHOT, LOADER_VENDOR),
        Field::Next => {
            let d: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            return write_var(ONESHOT, LOADER_VENDOR, &d);
        }
        Field::Mode => {
            c.mode = match value {
                "wait" => Mode::Wait,
                "direct" => Mode::Direct,
                _ => Mode::Timer,
            }
        }
        Field::Timeout => c.timeout = value.parse().map_err(|_| tr("Countdown ist keine Zahl"))?,
        Field::Default => c.default = value.into(),
        Field::Hidden => {
            c.hidden = parse_hidden(value);
            // Was nicht im Menü steht, kann auch nicht von selbst starten
            if c.hidden.contains(&c.default) {
                c.default = DEFAULT_ID.into();
            }
        }
        Field::Animations => c.animations = value == "true",
        Field::Graphical => {
            c.graphical = value == "true";
            // Nach einem gescheiterten Start gibt erneutes Einschalten dem Menü eine neue Chance
            if c.graphical {
                delete_var(VAR_TRY, VENDOR)?;
            }
        }
    }
    c.english = !nocta_i18n::is_german(&crate::system_locale());
    write_var(VAR_CONFIG, VENDOR, c.format().as_bytes())
}

/// Das Menü in der Systemsprache zeigen: nach dem Umstellen der Sprache und bei jedem Start. Schreibt
/// nur bei einer Änderung, EFI-Speicher ist langsam und nutzt sich ab.
pub fn sync_language() -> Result<(), String> {
    let mut c = config();
    let english = !nocta_i18n::is_german(&crate::system_locale());
    if c.english == english || !path(EFIVARS).is_dir() {
        return Ok(());
    }
    c.english = english;
    write_var(VAR_CONFIG, VENDOR, c.format().as_bytes())
}

/// Zusätzliche Angaben für die Einstellungen-App
pub fn describe(f: Field, o: &mut serde_json::Value) {
    o["supported"] = path(EFIVARS).is_dir().into();
    if matches!(f, Field::Default | Field::Next) {
        o["type"] = "choice".into();
        o["choices"] = choices(f).iter().map(|(v, l)| serde_json::json!({"value": v, "label": l})).collect();
    }
    if f == Field::Hidden {
        let list = systems().into_iter().filter(|(id, _)| hideable(id));
        o["systems"] = list.map(|(v, l)| serde_json::json!({"value": v, "label": l})).collect();
    }
    if f == Field::Graphical {
        // Die Variable steht nur noch da, wenn das Menü beim letzten Start nicht hochkam
        o["failed"] = var_path(VAR_TRY, VENDOR).exists().into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::with_root;
    use crate::{apply, describe_all, find};

    /// Variable so ablegen, wie die Firmware sie hinterlässt (flüchtig, lesbar)
    fn firmware(name: &str, vendor: &str, data: &[u8]) {
        std::fs::create_dir_all(path(EFIVARS)).unwrap();
        std::fs::write(var_path(name, vendor), [&[6, 0, 0, 0], data].concat()).unwrap();
    }

    fn put(key: &str, value: &str) -> Result<(), String> {
        apply(find(key).unwrap(), value).map(|_| ())
    }

    #[test]
    fn boot_menu() {
        with_root(|_| {
            // Start im BIOS-Modus: klarer Fehler statt wirkungsloser Datei
            assert!(put("boot.mode", "wait").unwrap_err().contains("UEFI"));
            // Vor dem ersten Start des neuen Menüs zählt die Liste von systemd-boot
            let ids: Vec<u8> = "nocta.conf\0auto-windows\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
            firmware("LoaderEntries", LOADER_VENDOR, &ids);
            put("boot.default", WINDOWS_ID).unwrap();
            put("boot.mode", "wait").unwrap();
            put("boot.timeout", "30").unwrap();
            put("boot.animations", "false").unwrap();
            // Genau das liest das UEFI-Programm
            let raw = std::fs::read(var_path(VAR_CONFIG, VENDOR)).unwrap();
            assert_eq!(raw[..4], [7, 0, 0, 0]);
            let c = Config::parse(std::str::from_utf8(&raw[4..]).unwrap());
            let want = Config { mode: Mode::Wait, timeout: 30, default: WINDOWS_ID.into(), animations: false, ..Config::default() };
            assert_eq!(c, want);
            assert!(put("boot.timeout", "0").is_err());
            assert!(put("boot.default", "efi-fedora").is_err());
            firmware(VAR_ENTRIES, VENDOR, "nocta.conf\tNocta\nefi-fedora\tFedora\n".as_bytes());
            put("boot.default", "efi-fedora").unwrap();
        });
    }

    #[test]
    fn hide_systems() {
        with_root(|_| {
            firmware(VAR_ENTRIES, VENDOR, "nocta.conf\tNocta\nauto-windows\tWindows\nefi-garuda\tGaruda\n".as_bytes());
            put("boot.default", "efi-garuda").unwrap();
            put("boot.hidden", "efi-garuda").unwrap();
            assert_eq!(get(Field::Hidden), "efi-garuda");
            assert_eq!(get(Field::Default), DEFAULT_ID, "Ausgeblendetes ist nie Standard");
            assert!(put("boot.default", "efi-garuda").is_err());
            // Zum Wiedereinblenden bleibt es bekannt, Nocta und Windows sind nicht dabei
            let all = describe_all();
            let s = all["settings"].as_array().unwrap().iter().find(|s| s["key"] == "boot.hidden").unwrap().clone();
            assert_eq!(s["systems"], serde_json::json!([{"value": "efi-garuda", "label": "Garuda"}]));
            assert!(put("boot.hidden", "auto-windows").is_err());
            assert!(put("boot.hidden", "nocta.conf").is_err());
            put("boot.hidden", "").unwrap();
            put("boot.default", "efi-garuda").unwrap();
        });
    }

    #[test]
    fn next_boot_and_retry() {
        with_root(|_| {
            firmware(VAR_ENTRIES, VENDOR, "nocta.conf\tNocta\nauto-windows\tWindows\n".as_bytes());
            assert_eq!(get(Field::Next), NONE);
            put("boot.next", WINDOWS_ID).unwrap();
            assert_eq!(get(Field::Next), WINDOWS_ID);
            put("boot.next", NONE).unwrap();
            assert_eq!(get(Field::Next), NONE);
            // Gescheitertes Menü: erneutes Einschalten räumt den Merker weg
            let failed = || {
                let all = describe_all();
                all["settings"].as_array().unwrap().iter().find(|s| s["key"] == "boot.graphical").unwrap()["failed"] == true
            };
            firmware(VAR_TRY, VENDOR, b"x");
            assert!(failed());
            put("boot.graphical", "true").unwrap();
            assert!(!failed());
        });
    }
    /// Das Menü spricht dieselbe Sprache wie das System, auch ohne dass jemand dort etwas einstellt
    #[test]
    fn boot_menu_language() {
        with_root(|root| {
            firmware("LoaderEntries", LOADER_VENDOR, &[0, 0]);
            sync_language().unwrap();
            assert!(!var_path(VAR_CONFIG, VENDOR).exists(), "Deutsch ist ab Werk, nichts zu schreiben");
            std::fs::create_dir_all(root.join("etc/default")).unwrap();
            std::fs::write(root.join("etc/default/locale"), "LANG=en_US.UTF-8\n").unwrap();
            sync_language().unwrap();
            assert!(config().english);
            put("boot.timeout", "30").unwrap();
            assert!(config().english && config().timeout == 30);
        });
    }
}
