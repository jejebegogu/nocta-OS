//! System-Snapshots auf Btrfs (D-009, D-024).
//!
//! Das Root-Dateisystem hat die Subvolumes `@` (System, Standard-Subvolume), `@home` und
//! `@snapshots` (eingehängt unter `/.snapshots`). Snapshots legt snapper an (Konfiguration
//! `root`; das Debian-Paket erzeugt zusätzlich vor/nach jedem APT-Vorgang ein Paar).
//!
//! - `list`: liest `/.snapshots/<N>/info.xml` (snapper-Format) direkt
//! - `create`: `snapper -c root create --print-number`
//! - `restore`: eigener Ablauf, unabhängig vom Layout, das `snapper rollback` erwartet:
//!   Sicherungs-Snapshot vom jetzigen Stand, oberste Ebene (subvolid=5) einhängen, beschreibbaren
//!   Snapshot des gewählten Stands als neues `@` anlegen, das alte `@` in `@alt-<Zeit>` umbenennen,
//!   neues `@` als Standard-Subvolume setzen. Wirksam nach dem Neustart; `/home` bleibt unberührt.
//!
//! Im Testmodus (`NOCTA_SYSCONF_ROOT`) liegt `.snapshots` im Testverzeichnis, Systembefehle werden
//! nur in `commands.log` protokolliert.

use crate::{root, test_mode};
use nocta_i18n::{tf, tr};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub id: u32,
    /// single, pre oder post
    pub kind: String,
    /// UTC, „JJJJ-MM-TT hh:mm:ss“ wie in snapper
    pub date: String,
    pub description: String,
    pub pre: Option<u32>,
    pub cleanup: String,
}

impl Snapshot {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "kind": self.kind,
            "date": self.date,
            "description": self.description,
            "pre": self.pre,
            "cleanup": self.cleanup,
        })
    }
}

fn snapshots_dir() -> PathBuf {
    root().join(".snapshots")
}

/// Liest einen Wert `<tag>…</tag>` aus snappers info.xml (flache Struktur, keine Attribute)
fn tag(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let a = xml.find(&open)? + open.len();
    let b = a + xml[a..].find(&close)?;
    Some(unescape(&xml[a..b]))
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn parse_info(xml: &str) -> Option<Snapshot> {
    Some(Snapshot {
        id: tag(xml, "num")?.trim().parse().ok()?,
        kind: tag(xml, "type").unwrap_or_else(|| "single".into()),
        date: tag(xml, "date").unwrap_or_default(),
        description: tag(xml, "description").unwrap_or_default(),
        pre: tag(xml, "pre_num").and_then(|v| v.trim().parse().ok()),
        cleanup: tag(xml, "cleanup").unwrap_or_default(),
    })
}

/// Alle Snapshots, nach Nummer sortiert (Nummer 0 = aktueller Stand gibt es nicht als Datei)
pub fn list() -> Result<Vec<Snapshot>, String> {
    let dir = snapshots_dir();
    let rd = std::fs::read_dir(&dir)
        .map_err(|e| tf!("{}: {e} (kein Btrfs-Root mit /.snapshots?)", "{}: {e} (no Btrfs root with /.snapshots?)", dir.display()))?;
    let mut out: Vec<Snapshot> = rd
        .filter_map(Result::ok)
        .filter_map(|e| std::fs::read_to_string(e.path().join("info.xml")).ok())
        .filter_map(|x| parse_info(&x))
        .collect();
    out.sort_by_key(|s| s.id);
    Ok(out)
}

/// Beschreibung: 1–200 Zeichen, keine Steuerzeichen
pub fn validate_description(d: &str) -> Result<(), String> {
    if d.trim().is_empty() || d.chars().count() > 200 || d.chars().any(char::is_control) {
        return Err(tr("Beschreibung muss 1–200 Zeichen lang sein und darf keine Steuerzeichen enthalten").into());
    }
    Ok(())
}

/// Befehl ausführen (Testmodus: nur protokollieren) und stdout liefern
fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    if test_mode() {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(root().join("commands.log")).map_err(|e| e.to_string())?;
        writeln!(f, "{cmd} {}", args.join(" ")).map_err(|e| e.to_string())?;
        return Ok(String::new());
    }
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{cmd} {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Neuen Snapshot anlegen; liefert seine Nummer
pub fn create(description: &str) -> Result<u32, String> {
    validate_description(description)?;
    if test_mode() {
        // Testmodus: so ablegen, wie snapper es täte (Nummer, info.xml, Verzeichnis „snapshot“)
        let id = list().unwrap_or_default().iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let d = snapshots_dir().join(id.to_string());
        std::fs::create_dir_all(d.join("snapshot")).map_err(|e| e.to_string())?;
        let xml = format!(
            "<?xml version=\"1.0\"?>\n<snapshot>\n  <type>single</type>\n  <num>{id}</num>\n  <date>2026-12-17 12:00:00</date>\n  <description>{}</description>\n  <cleanup>number</cleanup>\n</snapshot>\n",
            escape(description)
        );
        std::fs::write(d.join("info.xml"), xml).map_err(|e| e.to_string())?;
        run(
            "snapper",
            &["-c", "root", "create", "--type", "single", "--cleanup-algorithm", "number", "--print-number", "--description", description],
        )?;
        return Ok(id);
    }
    let out = run(
        "snapper",
        &["-c", "root", "create", "--type", "single", "--cleanup-algorithm", "number", "--print-number", "--description", description],
    )?;
    out.trim().parse().map_err(|_| tf!("snapper lieferte keine Nummer: „{}“", "snapper returned no number: “{}”", out.trim()))
}

#[derive(Debug)]
pub struct Restored {
    /// Sicherung des Stands vor dem Zurücksetzen
    pub backup: u32,
    /// Name, unter dem das bisherige System-Subvolume erhalten bleibt
    pub old: String,
    /// Ergebnis von esp-sync (Kernel des zurückgesetzten Stands auf die ESP), Fehler als Text
    pub esp: String,
}

/// Gerät des Root-Dateisystems aus findmnt („/dev/vda2[/@]“ → „/dev/vda2“)
pub fn root_device(findmnt_source: &str) -> String {
    findmnt_source.trim().split('[').next().unwrap_or("").to_string()
}

/// System auf Snapshot `id` zurücksetzen (wirksam nach Neustart)
pub fn restore(id: u32, stamp: &str) -> Result<Restored, String> {
    let snap =
        list()?.into_iter().find(|s| s.id == id).ok_or_else(|| tf!("Snapshot {id} gibt es nicht", "Snapshot {id} does not exist"))?;
    let src = snapshots_dir().join(snap.id.to_string()).join("snapshot");
    if !src.is_dir() {
        return Err(tf!("{} fehlt", "{} is missing", src.display()));
    }
    if !stamp.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || stamp.is_empty() {
        return Err(tr("ungültiger Zeitstempel").into());
    }
    if !test_mode() {
        let fstype = run("findmnt", &["-no", "FSTYPE", "/"])?;
        if fstype.trim() != "btrfs" {
            return Err(tf!("Root-Dateisystem ist {}, nicht btrfs", "The root file system is {}, not btrfs", fstype.trim()));
        }
    }
    let backup = create(&tf!("Vor Wiederherstellung von #{id}", "Before restoring #{id}"))?;
    let dev = if test_mode() { "/dev/test".to_string() } else { root_device(&run("findmnt", &["-no", "SOURCE", "/"])?) };
    if !test_mode() && !dev.starts_with("/dev/") {
        return Err(tf!("Root-Gerät unbekannt: „{dev}“", "Root device unknown: “{dev}”"));
    }
    let top = root().join("run/nocta-snapshot/top");
    std::fs::create_dir_all(&top).map_err(|e| e.to_string())?;
    let top_s = top.to_string_lossy().into_owned();
    run("mount", &["-t", "btrfs", "-o", "subvolid=5", &dev, &top_s])?;
    let result = swap_root(&top, &src, stamp);
    // Kernel und initrd des zurückgesetzten Stands auf die ESP (KI-IMG-005), sonst startet der
    // neuere Kernel ein System ohne passende Module. Scheitert das, bleibt das Zurücksetzen gültig.
    let esp = if result.is_ok() {
        match run(ESP_SYNC, &[&top.join("@").to_string_lossy()]) {
            Ok(o) => o.trim().to_string(),
            Err(e) => tf!("Fehler: {e}", "Error: {e}"),
        }
    } else {
        String::new()
    };
    let _ = run("umount", &[&top_s]);
    let old = result?;
    Ok(Restored { backup, old, esp })
}

const ESP_SYNC: &str = "/usr/lib/nocta/esp-sync";

/// Alte System-Subvolumes (`@alt-*` vom Zurücksetzen, `@neu-*` von abgebrochenen Versuchen)
/// löschen, außer dem, von dem gerade gestartet wurde. Der Stand vor dem Zurücksetzen bleibt als
/// Snapshot „Vor Wiederherstellung von #N“ erhalten. Liefert die gelöschten Namen.
pub fn cleanup() -> Result<Vec<String>, String> {
    let (dev, current) = if test_mode() {
        ("/dev/test".to_string(), std::env::var("NOCTA_SNAPSHOT_CURRENT").unwrap_or_else(|_| "/@".into()))
    } else {
        let fstype = run("findmnt", &["-no", "FSTYPE", "/"])?;
        if fstype.trim() != "btrfs" {
            return Ok(Vec::new());
        }
        (root_device(&run("findmnt", &["-no", "SOURCE", "/"])?), run("findmnt", &["-no", "FSROOT", "/"])?.trim().to_string())
    };
    if !test_mode() && !dev.starts_with("/dev/") {
        return Err(tf!("Root-Gerät unbekannt: „{dev}“", "Root device unknown: “{dev}”"));
    }
    let top = root().join("run/nocta-snapshot/top");
    std::fs::create_dir_all(&top).map_err(|e| e.to_string())?;
    let top_s = top.to_string_lossy().into_owned();
    run("mount", &["-t", "btrfs", "-o", "subvolid=5", &dev, &top_s])?;
    let result = delete_old(&top, &current);
    let _ = run("umount", &[&top_s]);
    result
}

/// Namen, die `cleanup` löschen darf
pub fn is_old_root(name: &str, current: &str) -> bool {
    (name.starts_with("@alt-") || name.starts_with("@neu-")) && current.trim_start_matches('/') != name
}

fn delete_old(top: &Path, current: &str) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = std::fs::read_dir(top)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| is_old_root(n, current))
        .collect();
    names.sort();
    for n in &names {
        let p = top.join(n);
        run("btrfs", &["subvolume", "delete", "--recursive", &p.to_string_lossy()])?;
        if test_mode() {
            std::fs::remove_dir_all(&p).map_err(|e| e.to_string())?;
        }
    }
    Ok(names)
}

/// Auf der eingehängten obersten Ebene: neues `@` aus dem Snapshot, altes `@` umbenennen,
/// Standard-Subvolume setzen. Bei Fehlern wird die Umbenennung zurückgenommen.
fn swap_root(top: &Path, src: &Path, stamp: &str) -> Result<String, String> {
    let at = top.join("@");
    let new = top.join(format!("@neu-{stamp}"));
    let old_name = format!("@alt-{stamp}");
    let old = top.join(&old_name);
    if !test_mode() && !at.is_dir() {
        return Err(tr("Subvolume @ fehlt auf der obersten Ebene (unerwartetes Layout)").into());
    }
    run("btrfs", &["subvolume", "snapshot", &src.to_string_lossy(), &new.to_string_lossy()])?;
    if test_mode() {
        // Testmodus: Verzeichnisse stellvertretend für Subvolumes
        std::fs::create_dir_all(&new).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&at, &old).map_err(|e| tf!("@ umbenennen: {e}", "renaming @: {e}"))?;
    if let Err(e) = std::fs::rename(&new, &at) {
        let _ = std::fs::rename(&old, &at);
        return Err(tf!("neues @ einsetzen: {e}", "putting the new @ in place: {e}"));
    }
    if let Err(e) = run("btrfs", &["subvolume", "set-default", &at.to_string_lossy()]) {
        // Ursprünglichen Zustand wiederherstellen (Standard-Subvolume ist noch das alte @)
        let _ = std::fs::rename(&at, &new);
        let _ = std::fs::rename(&old, &at);
        return Err(e);
    }
    Ok(old_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_snapper_info() {
        let xml = "<?xml version=\"1.0\"?>\n<snapshot>\n  <type>post</type>\n  <num>12</num>\n  <date>2026-12-17 09:30:01</date>\n  <pre_num>11</pre_num>\n  <description>apt &amp; Co</description>\n  <cleanup>number</cleanup>\n</snapshot>\n";
        let s = parse_info(xml).unwrap();
        assert_eq!(s.id, 12);
        assert_eq!(s.kind, "post");
        assert_eq!(s.pre, Some(11));
        assert_eq!(s.description, "apt & Co");
        assert_eq!(s.date, "2026-12-17 09:30:01");
        assert!(parse_info("<snapshot><type>single</type></snapshot>").is_none());
    }

    #[test]
    fn cleanup_spares_current_root() {
        assert!(is_old_root("@alt-20261217-120000", "/@"));
        assert!(is_old_root("@neu-20261217-120000", "/@"));
        assert!(!is_old_root("@alt-20261217-120000", "/@alt-20261217-120000"));
        assert!(!is_old_root("@", "/@"));
        assert!(!is_old_root("@home", "/@"));
        assert!(!is_old_root("@snapshots", "/@"));
    }

    #[test]
    fn device_and_description_checks() {
        assert_eq!(root_device("/dev/vda2[/@]\n"), "/dev/vda2");
        assert_eq!(root_device("/dev/nvme0n1p2"), "/dev/nvme0n1p2");
        assert!(validate_description("Vor Update").is_ok());
        assert!(validate_description("  ").is_err());
        assert!(validate_description("a\nb").is_err());
        assert!(validate_description(&"x".repeat(201)).is_err());
    }
}
