//! Ordner `VFS` eines Programmpakets über den Systemordnern (D-181).
//!
//! Pakete (MSIX, App-V und damit auch Office) legen Dateien, die eigentlich nach `C:\Windows\System32` oder
//! `C:\Program Files\Common Files` gehören, in den eigenen Ordner `VFS`. Nur die Programme aus dem Paket sehen sie
//! an der gewohnten Stelle: Steht eine Datei im Paket, gilt sie; Ordner zeigen beides zusammen.
//!
//! Quelle: Microsoft-Dokumentation „Understanding how packaged desktop apps run on Windows“, Abschnitt „Packaged VFS
//! locations“. Office benutzt dazu die Namen von App-V: `System` statt `SystemX64` und `Fonts`.

use super::paths::{drive_root, resolve_real};
use crate::wow;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Systemordner unter C: und ihre Namen im Paket, die engeren zuerst
const FOLDERS: [(&str, &[&str]); 9] = [
    ("Program Files/Common Files", &["ProgramFilesCommonX64"]),
    ("Program Files (x86)/Common Files", &["ProgramFilesCommonX86"]),
    ("Program Files", &["ProgramFilesX64"]),
    ("Program Files (x86)", &["ProgramFilesX86"]),
    ("Windows/System32", &["SystemX64", "System"]),
    ("Windows/SysWOW64", &["SystemX86"]),
    ("Windows/Fonts", &["Fonts"]),
    ("Windows", &["Windows"]),
    ("ProgramData", &["Common AppData"]),
];

/// `VFS` des Pakets, aus dem die EXE stammt: im Ordner der EXE oder in einem darüber
fn find_root(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().skip(1).find_map(|dir| {
        let vfs = resolve_real(&dir.join("VFS"));
        let known = |n: &str| resolve_real(&vfs.join(n)).is_dir();
        (vfs.is_dir() && FOLDERS.iter().any(|f| f.1.iter().any(|n| known(n)))).then_some(vfs)
    })
}
fn root() -> Option<&'static PathBuf> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    if ROOT.get().is_none() {
        // Vor dem Start des Programms steht die EXE noch nicht fest
        let exe = super::fs::EXE_PATH.try_lock().ok()?.clone()?;
        return ROOT.get_or_init(|| find_root(&exe)).as_ref();
    }
    ROOT.get()?.as_ref()
}

/// Rest von `p` unter dem Ordner `dir`, ohne Beachtung der Schreibweise
fn below<'a>(p: &'a Path, dir: &str) -> Option<&'a Path> {
    let mut parts = p.components();
    for want in dir.split('/') {
        if !parts.next()?.as_os_str().to_str()?.eq_ignore_ascii_case(want) {
            return None;
        }
    }
    Some(parts.as_path())
}
fn in_package(vfs: &Path, drive: &Path, p: &Path, wow: bool) -> Option<PathBuf> {
    let rest = p.strip_prefix(drive).ok()?;
    let (names, rest) = FOLDERS.iter().find_map(|(dir, names)| Some((*names, below(rest, dir)?)))?;
    // Für 32-Bit-Programme ist System32 der Ordner mit den 32-Bit-Dateien
    let names = if wow && names.contains(&"SystemX64") { &["SystemX86"] } else { names };
    names.iter().map(|n| resolve_real(&vfs.join(n).join(rest))).find(|c| c.exists())
}

/// Dasselbe Ziel im Paket, wenn es dort vorhanden ist
pub(super) fn twin(p: &Path) -> Option<PathBuf> {
    let vfs = root()?;
    if p.starts_with(vfs) {
        return None;
    }
    in_package(vfs, &drive_root('C')?, p, wow::active())
}
/// Pfad, den das Programm statt `p` bekommt: Dateien des Pakets immer, seine Ordner nur, wenn es den echten nicht gibt
pub(super) fn overlay(p: &Path) -> Option<PathBuf> {
    let t = twin(p)?;
    (t.is_file() || !resolve_real(p).exists()).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_folders() {
        let dir = std::env::temp_dir().join(format!("nocta-pe-vfs-{}", std::process::id()));
        let app = dir.join("Program Files/Firma/root");
        for f in ["vfs/System/a.dll", "vfs/SystemX86/a.dll", "vfs/ProgramFilesCommonX64/Gemeinsam/b.dll", "Programm/x.exe"] {
            let f = app.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, b"x").unwrap();
        }
        let vfs = find_root(&app.join("Programm/x.exe")).unwrap();
        assert_eq!(vfs, app.join("vfs"));
        let at = |p: &str, wow| in_package(&vfs, &dir, &dir.join(p), wow);
        assert_eq!(at("windows/system32/A.DLL", false), Some(vfs.join("System/a.dll")));
        assert_eq!(at("Windows/System32/a.dll", true), Some(vfs.join("SystemX86/a.dll")));
        assert_eq!(at("Program Files/Common Files/gemeinsam", false), Some(vfs.join("ProgramFilesCommonX64/Gemeinsam")));
        assert_eq!(at("Windows/System32/b.dll", false), None);
        assert_eq!(at("Users/x/a.dll", false), None);
        // Ein Ordner namens VFS ohne bekannte Unterordner ist kein Paket
        std::fs::create_dir_all(dir.join("Spiel/vfs/daten")).unwrap();
        assert_eq!(find_root(&dir.join("Spiel/spiel.exe")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
