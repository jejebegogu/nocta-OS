//! kernel32: Systemordner, Windows-Umgebung, Versionsangaben, Zeichenketten (lstr*),
//! Global-/Local-Speicher, INI-Dateien, Temp-Dateien, Kopieren/Verschieben, Dateizeiten,
//! Speicherplatz und Pfadsuche.
//!
//! Quellen: Microsoft-Dokumentation der jeweiligen Funktionen (learn.microsoft.com).
//! Grundsatz: Was Linux nicht abbilden kann (z. B. Ersetzen beim Neustart), wird mit
//! Fehlercode abgelehnt und nicht still als Erfolg gemeldet.

#![allow(non_snake_case)]

use super::fs::{cpath, env_get, errno, errno_to_win, fd_of, filetime, put_a, put_w, str_a, str_w, unix};
use super::kernel32::{Bool, FALSE, TRUE};
use super::paths;
use crate::teb;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_FILE_EXISTS: u32 = 80;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_ALREADY_EXISTS: u32 = 183;

// ---- Windows-Benutzerprofil und Umgebung -----------------------------------------------------

/// Benutzername für das Windows-Profil (`C:\Users\<Name>`).
pub fn user_name() -> String {
    std::env::var("USER").ok().filter(|u| !u.is_empty() && !u.contains(['/', '\\'])).unwrap_or_else(|| "nocta".into())
}

pub fn profile_dir() -> String {
    format!("C:\\Users\\{}", user_name())
}

/// Legt einen Windows-Ordner (unter einem abgebildeten Laufwerk) an, falls er fehlt.
pub fn ensure_dir(win: &str) {
    if let Ok(p) = paths::to_unix(win) {
        let _ = std::fs::create_dir_all(p);
    }
}

/// Ordner des Windows-Profils und ihr Name in `user-dirs.dirs`. Der Desktop fehlt mit Absicht:
/// Installer legen dort Verknüpfungen ab, um die sich `shelllink` kümmert.
const USER_FOLDERS: [(&str, &str); 5] = [
    ("Documents", "XDG_DOCUMENTS_DIR"),
    ("Pictures", "XDG_PICTURES_DIR"),
    ("Music", "XDG_MUSIC_DIR"),
    ("Videos", "XDG_VIDEOS_DIR"),
    ("Downloads", "XDG_DOWNLOAD_DIR"),
];

/// Ordner aus `~/.config/user-dirs.dirs` (freedesktop.org, xdg-user-dirs): `NAME="$HOME/…"` oder
/// `NAME="/…"`. Zeigt ein Eintrag auf das Home-Verzeichnis selbst, gilt er als abgeschaltet.
fn parse_user_dir(text: &str, name: &str, home: &Path) -> Option<PathBuf> {
    let line = text.lines().rev().find_map(|l| l.trim().strip_prefix(name)?.trim_start().strip_prefix('='))?;
    let v = line.trim().trim_matches('"');
    let p = match v.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(v),
    };
    (p.is_absolute() && p != home && p.parent().is_some()).then_some(p)
}

/// Dokumente, Bilder, Musik, Videos und Downloads des Windows-Profils sind die Ordner des
/// Benutzers: Was ein Windows-Programm dort speichert, soll im Dateimanager zu finden sein.
/// Ein Ordner, in dem schon etwas liegt, bleibt wie er ist.
pub fn link_user_folders() {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return };
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    let Ok(text) = std::fs::read_to_string(config.join("user-dirs.dirs")) else { return };
    let Ok(profile) = paths::to_unix(&profile_dir()) else { return };
    for (win, xdg) in USER_FOLDERS {
        let link = profile.join(win);
        if link.is_symlink() {
            continue;
        }
        let Some(target) = parse_user_dir(&text, xdg, &home).filter(|t| t.is_dir()) else { continue };
        // remove_dir entfernt nur leere Ordner
        if link.exists() && std::fs::remove_dir(&link).is_err() {
            continue;
        }
        let _ = std::fs::create_dir_all(&profile);
        let _ = std::os::unix::fs::symlink(&target, &link);
    }
}

pub(super) fn host_name() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname schreibt höchstens buf.len() Bytes in den eigenen Puffer.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) } == 0;
    let n = buf.iter().position(|&b| b == 0).unwrap_or(0);
    if ok && n > 0 {
        String::from_utf8_lossy(&buf[..n]).to_uppercase()
    } else {
        "NOCTA".into()
    }
}

/// Standardwerte der Windows-Umgebungsvariablen, die Linux nicht (sinnvoll) setzt.
/// Ein echter Wert aus der Umgebung gewinnt, sofern er kein Linux-Pfad ist.
pub fn windows_env(name: &str) -> Option<String> {
    let profile = profile_dir();
    let v = match name.to_ascii_uppercase().as_str() {
        "SYSTEMROOT" | "WINDIR" => "C:\\Windows".to_string(),
        "SYSTEMDRIVE" => "C:".into(),
        "PROGRAMFILES" | "PROGRAMW6432" => "C:\\Program Files".into(),
        "PROGRAMFILES(X86)" => "C:\\Program Files (x86)".into(),
        "COMMONPROGRAMFILES" | "COMMONPROGRAMW6432" => "C:\\Program Files\\Common Files".into(),
        "COMMONPROGRAMFILES(X86)" => "C:\\Program Files (x86)\\Common Files".into(),
        "PROGRAMDATA" | "ALLUSERSPROFILE" => "C:\\ProgramData".into(),
        "PUBLIC" => "C:\\Users\\Public".into(),
        "USERPROFILE" => profile.clone(),
        "HOMEDRIVE" => "C:".into(),
        "HOMEPATH" => profile[2..].to_string(),
        "APPDATA" => format!("{profile}\\AppData\\Roaming"),
        "LOCALAPPDATA" => format!("{profile}\\AppData\\Local"),
        "TEMP" | "TMP" => format!("{profile}\\AppData\\Local\\Temp"),
        "USERNAME" => user_name(),
        "COMPUTERNAME" | "USERDOMAIN" => host_name(),
        "OS" => "Windows_NT".into(),
        "COMSPEC" => "C:\\Windows\\System32\\cmd.exe".into(),
        // Ein Linux-PATH (vom Aufrufer) nützt Windows-Programmen nichts
        "PATH" => "C:\\Windows\\System32;C:\\Windows".into(),
        "PATHEXT" => ".COM;.EXE;.BAT;.CMD".into(),
        "PROCESSOR_ARCHITECTURE" => "AMD64".into(),
        "NUMBER_OF_PROCESSORS" => std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).to_string(),
        _ => return None,
    };
    let real =
        std::env::vars_os().find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(name)).map(|(_, v)| v.to_string_lossy().into_owned());
    match real {
        Some(r) if !r.starts_with('/') => Some(r),
        _ => Some(v),
    }
}

// ---- Fehlermodus, Version, Sprache -----------------------------------------------------------

static ERROR_MODE: AtomicU32 = AtomicU32::new(0);

/// Steuert unter Windows, ob Fehlerdialoge erscheinen. Wir zeigen ohnehin keine
/// Systemdialoge für Laufwerksfehler; der Wert wird nur gespeichert und zurückgegeben.
extern "win64" fn SetErrorMode(mode: u32) -> u32 {
    ERROR_MODE.swap(mode, Ordering::Relaxed)
}
extern "win64" fn GetErrorMode() -> u32 {
    ERROR_MODE.load(Ordering::Relaxed)
}

static WER_FLAGS: AtomicU32 = AtomicU32::new(0);

/// Einstellungen der Fehlerberichte. Nocta verschickt keine Berichte; der Wert wird nur
/// gespeichert und zurückgegeben (Go-Programme setzen ihn beim Start).
extern "win64" fn WerSetFlags(flags: u32) -> i32 {
    WER_FLAGS.store(flags, Ordering::Relaxed);
    0
}
/// Nur für den eigenen Prozess; Einstellungen fremder Prozesse kennt Nocta nicht (E_NOTIMPL)
unsafe extern "win64" fn WerGetFlags(process: usize, flags: *mut u32) -> i32 {
    if flags.is_null() {
        return 0x8007_0057u32 as i32; // E_INVALIDARG
    }
    match super::process::GetProcessId(process) {
        0 => 0x8007_0006u32 as i32, // ungültiges Handle
        pid if pid == std::process::id() => {
            flags.write_unaligned(WER_FLAGS.load(Ordering::Relaxed));
            0
        }
        _ => 0x8000_4001u32 as i32,
    }
}

thread_local! {
    static THREAD_ERROR_MODE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
/// Wie SetErrorMode, nur für den laufenden Thread; `old` darf NULL sein
unsafe extern "win64" fn SetThreadErrorMode(mode: u32, old: *mut u32) -> Bool {
    let was = THREAD_ERROR_MODE.replace(mode);
    if !old.is_null() {
        old.write_unaligned(was);
    }
    TRUE
}
extern "win64" fn GetThreadErrorMode() -> u32 {
    THREAD_ERROR_MODE.get()
}

/// Gemeldete Version: Windows 10 22H2 (passt zur Registry, D-028).
pub(crate) const VERSION: (u32, u32, u32) = (10, 0, 19045);

/// OSVERSIONINFO(EX)A/W: Größe steht im ersten Feld.
pub(super) unsafe fn fill_version(p: *mut u8, wide: bool) -> Bool {
    if p.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let size = *(p as *const u32) as usize;
    let (base, ex) = if wide { (276, 284) } else { (148, 156) };
    if size != base && size != ex {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    std::ptr::write_bytes(p.add(4), 0, size - 4);
    let d = p as *mut u32;
    *d.add(1) = VERSION.0;
    *d.add(2) = VERSION.1;
    *d.add(3) = VERSION.2;
    *d.add(4) = 2; // VER_PLATFORM_WIN32_NT
                   // szCSDVersion bleibt leer (kein Service Pack)
    if size == ex {
        let tail = p.add(base);
        // wServicePackMajor/Minor = 0, wSuiteMask = 0x100 (VER_SUITE_SINGLEUSERTS), wProductType = 1 (Workstation)
        *(tail.add(4) as *mut u16) = 0x100;
        *tail.add(6) = 1;
    }
    TRUE
}
unsafe extern "win64" fn GetVersionExA(p: *mut u8) -> Bool {
    fill_version(p, false)
}
unsafe extern "win64" fn GetVersionExW(p: *mut u8) -> Bool {
    fill_version(p, true)
}
/// SetHandleCount: seit Win32 ohne Wirkung, liefert laut Doku die übergebene Zahl
extern "win64" fn SetHandleCount(n: u32) -> u32 {
    n
}
extern "win64" fn GetVersion() -> u32 {
    // Bit 31 = 0 (NT), Build in den oberen 16 Bit, Minor/Major unten
    (VERSION.2 << 16) | (VERSION.1 << 8) | VERSION.0
}

/// LANGID aus `LANG`/`LC_ALL` (z. B. `de_DE.UTF-8` → 0x0407).
pub fn lang_id() -> u16 {
    let lang = std::env::var("LC_ALL").ok().filter(|s| !s.is_empty()).or_else(|| std::env::var("LANG").ok()).unwrap_or_default();
    let (l, region) = lang.split(['.', '@']).next().unwrap_or("").split_once('_').unwrap_or((lang.as_str(), ""));
    match (l, region) {
        ("de", "AT") => 0x0C07,
        ("de", "CH") => 0x0807,
        ("de", _) => 0x0407,
        ("en", "GB") => 0x0809,
        ("fr", _) => 0x040C,
        ("es", _) => 0x0C0A,
        ("it", _) => 0x0410,
        ("nl", _) => 0x0413,
        ("pl", _) => 0x0415,
        ("pt", "BR") => 0x0416,
        ("pt", _) => 0x0816,
        ("ru", _) => 0x0419,
        ("tr", _) => 0x041F,
        ("ja", _) => 0x0411,
        ("zh", "TW") => 0x0404,
        ("zh", _) => 0x0804,
        _ => 0x0409,
    }
}
extern "win64" fn GetUserDefaultUILanguage() -> u16 {
    lang_id()
}
extern "win64" fn GetSystemDefaultUILanguage() -> u16 {
    lang_id()
}
extern "win64" fn GetUserDefaultLangID() -> u16 {
    lang_id()
}
extern "win64" fn GetSystemDefaultLangID() -> u16 {
    lang_id()
}
extern "win64" fn GetUserDefaultLCID() -> u32 {
    lang_id() as u32
}
extern "win64" fn GetSystemDefaultLCID() -> u32 {
    lang_id() as u32
}

/// (a·b)/c mit 64-Bit-Zwischenergebnis, kaufmännisch gerundet; Fehler → -1.
pub fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    if c == 0 {
        return -1;
    }
    let p = a as i64 * b as i64;
    let c = c as i64;
    let half = c.abs() / 2;
    let r = if (p < 0) != (c < 0) { (p - if p < 0 { half } else { -half }) / c } else { (p + if p < 0 { -half } else { half }) / c };
    i32::try_from(r).unwrap_or(-1)
}
extern "win64" fn MulDiv(a: i32, b: i32, c: i32) -> i32 {
    mul_div(a, b, c)
}

// ---- Systemordner --------------------------------------------------------------------------

unsafe fn put_dir_a(dir: &str, buf: *mut u8, size: u32) -> u32 {
    ensure_dir(dir);
    put_a(dir, buf, size)
}
unsafe fn put_dir_w(dir: &str, buf: *mut u16, size: u32) -> u32 {
    ensure_dir(dir);
    put_w(dir, buf, size)
}
unsafe extern "win64" fn GetWindowsDirectoryA(buf: *mut u8, size: u32) -> u32 {
    put_dir_a("C:\\Windows", buf, size)
}
unsafe extern "win64" fn GetWindowsDirectoryW(buf: *mut u16, size: u32) -> u32 {
    put_dir_w("C:\\Windows", buf, size)
}
/// 64-Bit-Windows hat für 32-Bit-Programme SysWOW64; nocta-pe gibt sich als 64-Bit-Windows aus
unsafe extern "win64" fn GetSystemWow64DirectoryW(buf: *mut u16, size: u32) -> u32 {
    put_dir_w("C:\\Windows\\SysWOW64", buf, size)
}
unsafe extern "win64" fn GetSystemWow64DirectoryA(buf: *mut u8, size: u32) -> u32 {
    put_dir_a("C:\\Windows\\SysWOW64", buf, size)
}
unsafe extern "win64" fn GetSystemDirectoryA(buf: *mut u8, size: u32) -> u32 {
    put_dir_a("C:\\Windows\\System32", buf, size)
}
unsafe extern "win64" fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32 {
    put_dir_w("C:\\Windows\\System32", buf, size)
}

/// Temp-Ordner mit abschließendem `\`, wie GetTempPath ihn liefert.
pub fn temp_dir() -> String {
    let t = env_get(Some("TMP".into())).or_else(|| env_get(Some("TEMP".into()))).unwrap_or_else(|| "C:\\Windows\\Temp".into());
    ensure_dir(&t);
    if t.ends_with('\\') {
        t
    } else {
        t + "\\"
    }
}
unsafe extern "win64" fn GetTempPathA(size: u32, buf: *mut u8) -> u32 {
    put_a(&temp_dir(), buf, size)
}
unsafe extern "win64" fn GetTempPathW(size: u32, buf: *mut u16) -> u32 {
    put_w(&temp_dir(), buf, size)
}
unsafe extern "win64" fn GetTempPath2W(size: u32, buf: *mut u16) -> u32 {
    put_w(&temp_dir(), buf, size)
}

static TEMP_COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_file_name(dir: Option<String>, prefix: Option<String>, unique: u32) -> Result<(String, u32), u32> {
    let dir = dir.ok_or(ERROR_INVALID_PARAMETER)?;
    let pre: String = prefix.unwrap_or_default().chars().take(3).collect();
    let sep = if dir.ends_with('\\') || dir.ends_with('/') { "" } else { "\\" };
    let make = |n: u32| format!("{dir}{sep}{pre}{:X}.tmp", n & 0xFFFF);
    if unique != 0 {
        return Ok((make(unique), unique & 0xFFFF));
    }
    let start = (std::process::id() ^ TEMP_COUNTER.fetch_add(1, Ordering::Relaxed).wrapping_mul(7919)) & 0xFFFF;
    for i in 0..0x10000u32 {
        let n = (start + i) & 0xFFFF;
        if n == 0 {
            continue;
        }
        let name = make(n);
        let p = unix(&name).ok_or(ERROR_FILE_NOT_FOUND)?;
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => return Ok((name, n)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&p))),
        }
    }
    Err(ERROR_FILE_EXISTS)
}
unsafe extern "win64" fn GetTempFileNameA(dir: *const u8, pre: *const u8, unique: u32, buf: *mut u8) -> u32 {
    match temp_file_name(str_a(dir), str_a(pre), unique) {
        Ok((name, n)) => {
            put_a(&name, buf, 260);
            n
        }
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}
unsafe extern "win64" fn GetTempFileNameW(dir: *const u16, pre: *const u16, unique: u32, buf: *mut u16) -> u32 {
    match temp_file_name(str_w(dir), str_w(pre), unique) {
        Ok((name, n)) => {
            put_w(&name, buf, 260);
            n
        }
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}

// ---- Umgebungsvariablen expandieren --------------------------------------------------------

/// `%NAME%` ersetzen; unbekannte Variablen bleiben samt Prozentzeichen stehen.
pub fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 => {
                let name = &after[..j];
                match env_get(Some(name.to_string())) {
                    Some(v) => {
                        out.push_str(&v);
                        rest = &after[j + 1..];
                    }
                    None => {
                        out.push('%');
                        out.push_str(name);
                        rest = &after[j..];
                    }
                }
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
/// Rückgabe: benötigte Zeichen inkl. NUL (auch bei Erfolg).
unsafe extern "win64" fn ExpandEnvironmentStringsA(src: *const u8, buf: *mut u8, size: u32) -> u32 {
    let s = expand_env(&str_a(src).unwrap_or_default());
    let n = s.len() as u32 + 1;
    if !buf.is_null() && size >= n {
        put_a(&s, buf, size);
    }
    n
}
unsafe extern "win64" fn ExpandEnvironmentStringsW(src: *const u16, buf: *mut u16, size: u32) -> u32 {
    let s = expand_env(&str_w(src).unwrap_or_default());
    let n = s.encode_utf16().count() as u32 + 1;
    if !buf.is_null() && size >= n {
        put_w(&s, buf, size);
    }
    n
}

// ---- Pfade -------------------------------------------------------------------------------

/// Vollständiger, normalisierter Windows-Pfad (ohne Dateisystemzugriff).
pub fn full_path(p: &str) -> String {
    let p = p.replace('/', "\\");
    let cwd = paths::current_dir_windows();
    let b = p.as_bytes();
    let (prefix, rest) = if let Some(unc) = p.strip_prefix("\\\\") {
        // UNC: \\server\share bleibt Präfix
        let parts: Vec<&str> = unc.splitn(3, '\\').collect();
        let pre = format!("\\\\{}\\{}", parts.first().unwrap_or(&""), parts.get(1).unwrap_or(&""));
        (pre, parts.get(2).unwrap_or(&"").to_string())
    } else if b.len() >= 2 && b[1] == b':' {
        let drive = p[..2].to_ascii_uppercase();
        let tail = &p[2..];
        if tail.starts_with('\\') {
            (drive, tail.to_string())
        } else if cwd[..2].eq_ignore_ascii_case(&drive) {
            (drive, format!("{}\\{}", &cwd[2..], tail))
        } else {
            (drive, format!("\\{tail}"))
        }
    } else if p.starts_with('\\') {
        (cwd[..2].to_string(), p.clone())
    } else {
        (cwd[..2].to_string(), format!("{}\\{}", &cwd[2..], p))
    };
    let trailing = rest.ends_with('\\') && rest.len() > 1;
    let mut parts: Vec<&str> = Vec::new();
    for c in rest.split('\\') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c.trim_end_matches(['.', ' ']).max_by_len(c)),
        }
    }
    let mut out = format!("{prefix}\\{}", parts.join("\\"));
    if trailing && !parts.is_empty() {
        out.push('\\');
    }
    out
}

trait MaxByLen<'a> {
    fn max_by_len(self, orig: &'a str) -> &'a str;
}
impl<'a> MaxByLen<'a> for &'a str {
    /// Windows entfernt abschließende Punkte/Leerzeichen; ein reiner Punktname bleibt erhalten.
    fn max_by_len(self, orig: &'a str) -> &'a str {
        if self.is_empty() {
            orig
        } else {
            self
        }
    }
}

/// Index des Dateinamenteils (nach dem letzten `\`), sofern vorhanden.
fn file_part_index(units: &[u16]) -> Option<usize> {
    let i = units.iter().rposition(|&c| c == b'\\' as u16)?;
    (i + 1 < units.len()).then_some(i + 1)
}

unsafe extern "win64" fn GetFullPathNameW(name: *const u16, size: u32, buf: *mut u16, file_part: *mut *mut u16) -> u32 {
    let Some(n) = str_w(name).filter(|n| !n.is_empty()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let full = full_path(&n);
    let r = put_w(&full, buf, size);
    if !file_part.is_null() {
        crate::wow::put_ptr(file_part as *mut u8, 0);
        if r < size {
            let units: Vec<u16> = full.encode_utf16().collect();
            if let Some(i) = file_part_index(&units) {
                crate::wow::put_ptr(file_part as *mut u8, buf.add(i) as usize);
            }
        }
    }
    r
}
unsafe extern "win64" fn GetFullPathNameA(name: *const u8, size: u32, buf: *mut u8, file_part: *mut *mut u8) -> u32 {
    let Some(n) = str_a(name).filter(|n| !n.is_empty()) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let full = full_path(&n);
    let r = put_a(&full, buf, size);
    if !file_part.is_null() {
        crate::wow::put_ptr(file_part as *mut u8, 0);
        if r < size {
            if let Some(i) = full.rfind('\\').filter(|&i| i + 1 < full.len()) {
                crate::wow::put_ptr(file_part as *mut u8, buf.add(i + 1) as usize);
            }
        }
    }
    r
}

/// Kurze 8.3-Namen gibt es auf Linux nicht. Windows liefert bei abgeschalteter 8.3-Erzeugung
/// den langen Namen zurück – genau das tun wir (Datei muss existieren).
fn long_name(p: Option<String>) -> Result<String, u32> {
    let p = p.ok_or(ERROR_INVALID_PARAMETER)?;
    let u = unix(&p).ok_or(ERROR_FILE_NOT_FOUND)?;
    if !u.exists() {
        return Err(ERROR_FILE_NOT_FOUND);
    }
    Ok(p)
}
unsafe extern "win64" fn GetShortPathNameW(p: *const u16, buf: *mut u16, size: u32) -> u32 {
    match long_name(str_w(p)) {
        Ok(s) => put_w(&s, buf, size),
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}
unsafe extern "win64" fn GetShortPathNameA(p: *const u8, buf: *mut u8, size: u32) -> u32 {
    match long_name(str_a(p)) {
        Ok(s) => put_a(&s, buf, size),
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}
unsafe extern "win64" fn GetLongPathNameW(p: *const u16, buf: *mut u16, size: u32) -> u32 {
    GetShortPathNameW(p, buf, size)
}
unsafe extern "win64" fn GetLongPathNameA(p: *const u8, buf: *mut u8, size: u32) -> u32 {
    GetShortPathNameA(p, buf, size)
}

/// SearchPath: im angegebenen Pfad, sonst Programmordner, Arbeitsverzeichnis, System32,
/// Windows-Ordner und die Windows-artigen Einträge von PATH.
pub fn search_path(path: Option<String>, file: &str, ext: Option<String>) -> Option<String> {
    let has_ext = file.rsplit(['\\', '/']).next().is_some_and(|n| n.contains('.'));
    let name = match ext {
        Some(e) if !has_ext => format!("{file}{e}"),
        _ => file.to_string(),
    };
    let exists = |w: &str| unix(w).is_some_and(|u| u.exists());
    if name.contains('\\') || name.contains('/') {
        let f = full_path(&name);
        return exists(&f).then_some(f);
    }
    let dirs: Vec<String> = match path {
        Some(p) => p.split(';').filter(|s| !s.is_empty()).map(String::from).collect(),
        None => {
            let mut d = Vec::new();
            if let Some(exe) = super::fs::EXE_PATH.lock().unwrap().clone() {
                if let Some(parent) = exe.parent() {
                    d.push(paths::to_windows(parent));
                }
            }
            d.push(paths::current_dir_windows());
            d.push("C:\\Windows\\System32".into());
            d.push("C:\\Windows".into());
            if let Some(p) = env_get(Some("PATH".into())) {
                d.extend(p.split(';').filter(|s| s.len() > 2 && s.as_bytes()[1] == b':').map(String::from));
            }
            d
        }
    };
    dirs.iter().map(|d| full_path(&format!("{}\\{name}", d.trim_end_matches('\\')))).find(|f| exists(f))
}
unsafe extern "win64" fn SearchPathW(
    path: *const u16,
    file: *const u16,
    ext: *const u16,
    size: u32,
    buf: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    let Some(f) = str_w(file) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let Some(found) = search_path(str_w(path), &f, str_w(ext)) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return 0;
    };
    let r = put_w(&found, buf, size);
    if !file_part.is_null() {
        crate::wow::put_ptr(file_part as *mut u8, 0);
        if r < size {
            let units: Vec<u16> = found.encode_utf16().collect();
            if let Some(i) = file_part_index(&units) {
                crate::wow::put_ptr(file_part as *mut u8, buf.add(i) as usize);
            }
        }
    }
    r
}
unsafe extern "win64" fn SearchPathA(
    path: *const u8,
    file: *const u8,
    ext: *const u8,
    size: u32,
    buf: *mut u8,
    file_part: *mut *mut u8,
) -> u32 {
    let Some(f) = str_a(file) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let Some(found) = search_path(str_a(path), &f, str_a(ext)) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return 0;
    };
    let r = put_a(&found, buf, size);
    if !file_part.is_null() {
        crate::wow::put_ptr(file_part as *mut u8, 0);
        if r < size {
            if let Some(i) = found.rfind('\\') {
                crate::wow::put_ptr(file_part as *mut u8, buf.add(i + 1) as usize);
            }
        }
    }
    r
}

// ---- Kopieren, Verschieben, Attribute, Zeiten ----------------------------------------------

pub(crate) fn copy_file(from: Option<String>, to: Option<String>, fail_if_exists: bool) -> Bool {
    let (Some(a), Some(b)) = (from.and_then(|n| unix(&n)), to.and_then(|n| unix(&n))) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    };
    if !a.is_file() {
        teb::set_last_error(if a.is_dir() { ERROR_ACCESS_DENIED } else { ERROR_FILE_NOT_FOUND });
        return FALSE;
    }
    if b.exists() {
        if fail_if_exists {
            teb::set_last_error(ERROR_FILE_EXISTS);
            return FALSE;
        }
        if std::fs::metadata(&b).is_ok_and(|m| m.permissions().readonly()) {
            teb::set_last_error(ERROR_ACCESS_DENIED); // Windows überschreibt keine schreibgeschützten Ziele
            return FALSE;
        }
    }
    match std::fs::copy(&a, &b) {
        Ok(_) => {
            // CopyFile übernimmt die Änderungszeit der Quelle
            if let Ok(m) = std::fs::metadata(&a) {
                if let Ok(t) = m.modified() {
                    let _ = std::fs::File::options().write(true).open(&b).and_then(|f| f.set_modified(t));
                }
            }
            TRUE
        }
        Err(e) => {
            teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&b)));
            FALSE
        }
    }
}
unsafe extern "win64" fn CopyFileA(a: *const u8, b: *const u8, fail: Bool) -> Bool {
    copy_file(str_a(a), str_a(b), fail != 0)
}
unsafe extern "win64" fn CopyFileW(a: *const u16, b: *const u16, fail: Bool) -> Bool {
    copy_file(str_w(a), str_w(b), fail != 0)
}

const MOVEFILE_REPLACE_EXISTING: u32 = 1;
const MOVEFILE_COPY_ALLOWED: u32 = 2;
const MOVEFILE_DELAY_UNTIL_REBOOT: u32 = 4;

pub(crate) fn move_file_ex(from: Option<String>, to: Option<String>, flags: u32) -> Bool {
    if flags & MOVEFILE_DELAY_UNTIL_REBOOT != 0 {
        return queue_pending(from, to);
    }
    let Some(a) = from.and_then(|n| unix(&n)) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    };
    let Some(b) = to.and_then(|n| unix(&n)) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    if b.exists() && (flags & MOVEFILE_REPLACE_EXISTING == 0 || b.is_dir()) {
        teb::set_last_error(ERROR_ALREADY_EXISTS);
        return FALSE;
    }
    // SAFETY: zwei gültige, NUL-terminierte Pfade.
    if unsafe { libc::rename(cpath(&a).as_ptr(), cpath(&b).as_ptr()) } == 0 {
        return TRUE;
    }
    let e = errno();
    if e == libc::EXDEV && flags & MOVEFILE_COPY_ALLOWED != 0 && a.is_file() {
        return match std::fs::copy(&a, &b).and_then(|_| std::fs::remove_file(&a)) {
            Ok(()) => TRUE,
            Err(e) => {
                teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&b)));
                FALSE
            }
        };
    }
    teb::set_last_error(if e == libc::EXDEV { 17 } else { errno_to_win(e, Some(&a)) }); // 17 = ERROR_NOT_SAME_DEVICE
    FALSE
}
// ---- Vorgemerkte Operationen („beim Neustart“) ---------------------------------------------
// Windows führt MOVEFILE_DELAY_UNTIL_REBOOT beim nächsten Systemstart aus (PendingFileRename-
// Operations). Unser Gegenstück: Die Liste liegt neben der Registry und wird beim
// Ende eines Windows-Programms abgearbeitet, sofern dann kein anderes mehr läuft. Unter Linux
// dürfen laufende Programme ohnehin gelöscht werden; der Aufschub bewahrt nur die von Windows
// erwartete Reihenfolge.

fn pending_file() -> PathBuf {
    super::advapi32::dir().join("pending-file-ops")
}

fn queue_pending(from: Option<String>, to: Option<String>) -> Bool {
    let Some(a) = from.and_then(|n| unix(&n)) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    };
    let line = match to.filter(|t| !t.is_empty()).map(|t| unix(&t)) {
        Some(Some(b)) => format!("MOV\t{}\t{}\n", a.display(), b.display()),
        Some(None) => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return FALSE;
        }
        None => format!("DEL\t{}\n", a.display()),
    };
    let p = pending_file();
    let r = std::fs::create_dir_all(p.parent().unwrap_or(Path::new("/"))).and_then(|_| {
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(&p)?.write_all(line.as_bytes())
    });
    match r {
        Ok(()) => TRUE,
        Err(e) => {
            teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&p)));
            FALSE
        }
    }
}

extern "C" fn pending_ops_at_exit() {
    run_pending_ops();
    // Starter-Einträge gelöschter Verknüpfungen aufräumen (Deinstallation)
    super::shelllink::sweep_desktop_entries();
}

/// Meldet die Abarbeitung beim Prozessende an (exit() aus Rust und aus der C-Laufzeit).
pub fn register_pending_ops_at_exit() {
    // SAFETY: atexit mit einer gewöhnlichen extern-"C"-Funktion ohne Argumente.
    unsafe { libc::atexit(pending_ops_at_exit) };
}

/// NOCTA_PE_REGISTRY eines anderen Prozesses (bestimmt, welche „Windows-Instanz“ er ist).
fn registry_env(proc_dir: &Path) -> Option<Vec<u8>> {
    let env = std::fs::read(proc_dir.join("environ")).ok()?;
    env.split(|&b| b == 0).find_map(|kv| kv.strip_prefix(b"NOCTA_PE_REGISTRY=").map(|v| v.to_vec()))
}

/// Läuft noch ein anderer Prozess derselben Windows-Instanz (gleiche ausführbare Datei, gleiche
/// Registry-Ablage)?
fn other_windows_programs_running() -> bool {
    let Ok(me) = std::fs::read_link("/proc/self/exe") else { return true };
    let my_pid = std::process::id().to_string();
    let my_registry = std::env::var_os("NOCTA_PE_REGISTRY").map(|v| v.as_encoded_bytes().to_vec());
    let Ok(rd) = std::fs::read_dir("/proc") else { return true };
    rd.flatten().any(|e| {
        let name = e.file_name();
        let pid = name.to_string_lossy();
        pid.bytes().all(|b| b.is_ascii_digit())
            && pid != my_pid
            && std::fs::read_link(e.path().join("exe")).is_ok_and(|x| x == me)
            && registry_env(&e.path()) == my_registry
    })
}

/// Arbeitet vorgemerkte Operationen ab (beim Ende von nocta-run, wenn kein anderes
/// Windows-Programm mehr läuft). Leere Ordner werden wie
/// unter Windows entfernt, volle bleiben stehen.
pub fn run_pending_ops() {
    if other_windows_programs_running() {
        return; // „Neustart“ heißt: keine Windows-Programme mehr aktiv
    }
    let p = pending_file();
    let Ok(text) = std::fs::read_to_string(&p) else { return };
    // Erst umbenennen, damit parallele Starts die Liste nicht doppelt abarbeiten
    let claimed = p.with_extension(format!("work{}", std::process::id()));
    if std::fs::rename(&p, &claimed).is_err() {
        return;
    }
    let mut dirs = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["DEL", a] => {
                let a = Path::new(a);
                if a.is_dir() {
                    dirs.push(a.to_path_buf()); // erst nach den Dateien darin
                } else {
                    let _ = std::fs::remove_file(a);
                }
            }
            ["MOV", a, b] => {
                let _ = std::fs::rename(a, b);
            }
            _ => {}
        }
    }
    for d in dirs.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
    let _ = std::fs::remove_file(&claimed);
}

unsafe extern "win64" fn MoveFileExA(a: *const u8, b: *const u8, flags: u32) -> Bool {
    move_file_ex(str_a(a), str_a(b), flags)
}
unsafe extern "win64" fn MoveFileExW(a: *const u16, b: *const u16, flags: u32) -> Bool {
    move_file_ex(str_w(a), str_w(b), flags)
}

/// Linux kennt nur „schreibgeschützt“ (Schreibrechte). Versteckt/System/Archiv lassen sich
/// nicht speichern und werden ignoriert (KNOWN_ISSUES KI-PE-012).
fn set_attributes(name: Option<String>, attrs: u32) -> Bool {
    let Some(p) = name.and_then(|n| unix(&n)) else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    };
    let meta = match std::fs::metadata(&p) {
        Ok(m) => m,
        Err(e) => {
            teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&p)));
            return FALSE;
        }
    };
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode();
    let new = if attrs & super::fs::FILE_ATTRIBUTE_READONLY != 0 { mode & !0o222 } else { mode | 0o200 };
    if new != mode {
        if let Err(e) = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(new)) {
            teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&p)));
            return FALSE;
        }
    }
    TRUE
}
unsafe extern "win64" fn SetFileAttributesA(n: *const u8, a: u32) -> Bool {
    set_attributes(str_a(n), a)
}
unsafe extern "win64" fn SetFileAttributesW(n: *const u16, a: u32) -> Bool {
    set_attributes(str_w(n), a)
}

const EPOCH_DIFF: u64 = 116_444_736_000_000_000;

fn ft_to_timespec(ft: u64) -> libc::timespec {
    let t = ft.saturating_sub(EPOCH_DIFF);
    libc::timespec { tv_sec: (t / 10_000_000) as libc::time_t, tv_nsec: ((t % 10_000_000) * 100) as libc::c_long }
}

unsafe extern "win64" fn CompareFileTime(a: *const u64, b: *const u64) -> i32 {
    match a.read_unaligned().cmp(&b.read_unaligned()) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

/// Erstellungszeit gibt es nicht überall; wir liefern die Statusänderungszeit (ctime).
pub(super) unsafe extern "win64" fn GetFileTime(h: usize, create: *mut u64, access: *mut u64, write: *mut u64) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    let mut st: libc::stat = std::mem::zeroed();
    if libc::fstat(fd, &mut st) != 0 {
        teb::set_last_error(errno_to_win(errno(), None));
        return FALSE;
    }
    if !create.is_null() {
        create.write_unaligned(filetime(st.st_ctime, st.st_ctime_nsec));
    }
    if !access.is_null() {
        access.write_unaligned(filetime(st.st_atime, st.st_atime_nsec));
    }
    if !write.is_null() {
        write.write_unaligned(filetime(st.st_mtime, st.st_mtime_nsec));
    }
    TRUE
}

/// Setzt Zugriffs- und Änderungszeit. Die Erstellungszeit kann Linux nicht setzen; sie wird
/// ignoriert (KI-PE-012). NULL oder 0 = unverändert, 0xFFFFFFFF_FFFFFFFF = unverändert.
unsafe extern "win64" fn SetFileTime(h: usize, _create: *const u64, access: *const u64, write: *const u64) -> Bool {
    let Some(fd) = fd_of(h) else { return FALSE };
    let pick = |p: *const u64| -> libc::timespec {
        // SAFETY: p ist NULL oder zeigt auf ein FILETIME des Programms.
        match if p.is_null() { None } else { Some(unsafe { p.read_unaligned() }) } {
            Some(v) if v != 0 && v != u64::MAX => ft_to_timespec(v),
            _ => libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_OMIT },
        }
    };
    let ts = [pick(access), pick(write)];
    if libc::futimens(fd, ts.as_ptr()) != 0 {
        teb::set_last_error(errno_to_win(errno(), None));
        return FALSE;
    }
    TRUE
}

// ---- Speicherplatz -------------------------------------------------------------------------

fn disk_space(root: Option<String>) -> Result<(u64, u64, u64, u64), u32> {
    let dir = match root {
        Some(r) => unix(&r).ok_or(3u32)?,
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
    };
    // Nicht vorhandene Unterordner: nächsten vorhandenen Elternordner messen
    let mut d: &Path = &dir;
    while !d.exists() {
        d = d.parent().ok_or(3u32)?;
    }
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: gültiger Pfad, s ist eine passende Struktur.
    if unsafe { libc::statvfs(cpath(d).as_ptr(), &mut s) } != 0 {
        return Err(errno_to_win(errno(), Some(d)));
    }
    let f = s.f_frsize as u64;
    Ok((s.f_bavail as u64 * f, s.f_blocks as u64 * f, s.f_bfree as u64 * f, f))
}
unsafe fn disk_space_ex(root: Option<String>, avail: *mut u64, total: *mut u64, free: *mut u64) -> Bool {
    match disk_space(root) {
        Ok((a, t, f, _)) => {
            if !avail.is_null() {
                avail.write_unaligned(a);
            }
            if !total.is_null() {
                total.write_unaligned(t);
            }
            if !free.is_null() {
                free.write_unaligned(f);
            }
            TRUE
        }
        Err(e) => {
            teb::set_last_error(e);
            FALSE
        }
    }
}
unsafe extern "win64" fn GetDiskFreeSpaceExA(r: *const u8, a: *mut u64, t: *mut u64, f: *mut u64) -> Bool {
    disk_space_ex(str_a(r), a, t, f)
}
unsafe extern "win64" fn GetDiskFreeSpaceExW(r: *const u16, a: *mut u64, t: *mut u64, f: *mut u64) -> Bool {
    disk_space_ex(str_w(r), a, t, f)
}
/// Alte Schnittstelle: Sektoren pro Cluster, Bytes pro Sektor, freie/gesamte Cluster
/// (wie Windows auf 32 Bit begrenzt).
unsafe fn disk_space_old(root: Option<String>, spc: *mut u32, bps: *mut u32, free_c: *mut u32, total_c: *mut u32) -> Bool {
    match disk_space(root) {
        Ok((_, t, f, block)) => {
            let bytes_per_sector = 512u64;
            let spc_v = (block / bytes_per_sector).max(1);
            let cluster = spc_v * bytes_per_sector;
            for (p, v) in [(spc, spc_v), (bps, bytes_per_sector), (free_c, f / cluster), (total_c, t / cluster)] {
                if !p.is_null() {
                    *p = v.min(u32::MAX as u64) as u32;
                }
            }
            TRUE
        }
        Err(e) => {
            teb::set_last_error(e);
            FALSE
        }
    }
}
unsafe extern "win64" fn GetDiskFreeSpaceA(r: *const u8, a: *mut u32, b: *mut u32, c: *mut u32, d: *mut u32) -> Bool {
    disk_space_old(str_a(r), a, b, c, d)
}
unsafe extern "win64" fn GetDiskFreeSpaceW(r: *const u16, a: *mut u32, b: *mut u32, c: *mut u32, d: *mut u32) -> Bool {
    disk_space_old(str_w(r), a, b, c, d)
}

// ---- lstr* -------------------------------------------------------------------------------

/// Sprachliche Reihenfolge (angenähert): zuerst ohne Schreibweise, bei Gleichheit
/// Kleinbuchstaben vor Großbuchstaben – wie CompareString mit Standard-Gebietsschema.
pub fn lstrcmp_str(a: &str, b: &str, ignore_case: bool) -> i32 {
    let la = a.to_lowercase();
    let lb = b.to_lowercase();
    let mut o = la.cmp(&lb);
    if o.is_eq() && !ignore_case {
        // Kleinbuchstabe < Großbuchstabe: invertierter Vergleich der Originale
        o = b.cmp(a);
    }
    match o {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

unsafe extern "win64" fn lstrlenA(s: *const u8) -> i32 {
    super::cstr_bytes(s).len() as i32
}
unsafe extern "win64" fn lstrlenW(s: *const u16) -> i32 {
    super::wstr_len(s) as i32
}
unsafe extern "win64" fn lstrcpyA(d: *mut u8, s: *const u8) -> *mut u8 {
    if d.is_null() || s.is_null() {
        return std::ptr::null_mut();
    }
    let b = super::cstr_bytes(s);
    std::ptr::copy(b.as_ptr(), d, b.len());
    *d.add(b.len()) = 0;
    d
}
unsafe extern "win64" fn lstrcpyW(d: *mut u16, s: *const u16) -> *mut u16 {
    if d.is_null() || s.is_null() {
        return std::ptr::null_mut();
    }
    let n = super::wstr_len(s);
    std::ptr::copy(s, d, n);
    *d.add(n) = 0;
    d
}
/// Kopiert höchstens n-1 Zeichen und terminiert immer (n = Puffergröße).
unsafe extern "win64" fn lstrcpynA(d: *mut u8, s: *const u8, n: i32) -> *mut u8 {
    if d.is_null() || s.is_null() || n <= 0 {
        return d;
    }
    let mut i = 0usize;
    while (i as i32) < n - 1 && *s.add(i) != 0 {
        *d.add(i) = *s.add(i);
        i += 1;
    }
    *d.add(i) = 0;
    d
}
unsafe extern "win64" fn lstrcpynW(d: *mut u16, s: *const u16, n: i32) -> *mut u16 {
    if d.is_null() || s.is_null() || n <= 0 {
        return d;
    }
    let mut i = 0usize;
    while (i as i32) < n - 1 && *s.add(i) != 0 {
        *d.add(i) = *s.add(i);
        i += 1;
    }
    *d.add(i) = 0;
    d
}
unsafe extern "win64" fn lstrcatA(d: *mut u8, s: *const u8) -> *mut u8 {
    if d.is_null() || s.is_null() {
        return std::ptr::null_mut();
    }
    lstrcpyA(d.add(super::cstr_bytes(d).len()), s);
    d
}
unsafe extern "win64" fn lstrcatW(d: *mut u16, s: *const u16) -> *mut u16 {
    if d.is_null() || s.is_null() {
        return std::ptr::null_mut();
    }
    lstrcpyW(d.add(super::wstr_len(d)), s);
    d
}
unsafe extern "win64" fn lstrcmpA(a: *const u8, b: *const u8) -> i32 {
    lstrcmp_str(&str_a(a).unwrap_or_default(), &str_a(b).unwrap_or_default(), false)
}
unsafe extern "win64" fn lstrcmpW(a: *const u16, b: *const u16) -> i32 {
    lstrcmp_str(&str_w(a).unwrap_or_default(), &str_w(b).unwrap_or_default(), false)
}
unsafe extern "win64" fn lstrcmpiA(a: *const u8, b: *const u8) -> i32 {
    lstrcmp_str(&str_a(a).unwrap_or_default(), &str_a(b).unwrap_or_default(), true)
}
unsafe extern "win64" fn lstrcmpiW(a: *const u16, b: *const u16) -> i32 {
    lstrcmp_str(&str_w(a).unwrap_or_default(), &str_w(b).unwrap_or_default(), true)
}

// ---- Global/Local-Speicher ------------------------------------------------------------------
// Ohne 16-Bit-Erbe: Das Handle ist die Adresse selbst (auch bei GMEM_MOVEABLE – Windows
// erlaubt das, Programme müssen ohnehin GlobalLock benutzen). Sperrzähler werden gezählt.

const GMEM_ZEROINIT: u32 = 0x40;

static LOCKS: std::sync::Mutex<Option<std::collections::HashMap<usize, u32>>> = std::sync::Mutex::new(None);

unsafe extern "win64" fn GlobalAlloc(flags: u32, size: usize) -> usize {
    let p = if flags & GMEM_ZEROINIT != 0 { super::heap::calloc(1, size.max(1)) } else { super::heap::malloc(size.max(1)) };
    if p.is_null() {
        teb::set_last_error(8); // ERROR_NOT_ENOUGH_MEMORY
    }
    p as usize
}
unsafe extern "win64" fn GlobalFree(h: usize) -> usize {
    if h != 0 {
        LOCKS.lock().unwrap().get_or_insert_with(Default::default).remove(&h);
        super::heap::free(h as *mut u8);
    }
    0
}
extern "win64" fn GlobalLock(h: usize) -> usize {
    if h == 0 {
        teb::set_last_error(6);
        return 0;
    }
    *LOCKS.lock().unwrap().get_or_insert_with(Default::default).entry(h).or_insert(0) += 1;
    h
}
/// Rückgabe: TRUE, solange das Objekt noch gesperrt ist; sonst FALSE mit LastError 0.
extern "win64" fn GlobalUnlock(h: usize) -> Bool {
    let mut g = LOCKS.lock().unwrap();
    let m = g.get_or_insert_with(Default::default);
    match m.get_mut(&h) {
        Some(c) if *c > 1 => {
            *c -= 1;
            TRUE
        }
        Some(_) => {
            m.remove(&h);
            teb::set_last_error(0);
            FALSE
        }
        None => {
            teb::set_last_error(158); // ERROR_NOT_LOCKED
            FALSE
        }
    }
}
unsafe extern "win64" fn GlobalSize(h: usize) -> usize {
    if h == 0 {
        return 0;
    }
    super::heap::size(h as *const u8)
}
unsafe extern "win64" fn GlobalReAlloc(h: usize, size: usize, flags: u32) -> usize {
    let old = super::heap::size(h as *const u8);
    let n = super::heap::realloc(h as *mut u8, size.max(1));
    if n.is_null() {
        teb::set_last_error(8);
        return 0;
    }
    if flags & GMEM_ZEROINIT != 0 && size > old {
        std::ptr::write_bytes(n.add(old), 0, size - old);
    }
    let mut g = LOCKS.lock().unwrap();
    let m = g.get_or_insert_with(Default::default);
    if let Some(c) = m.remove(&h) {
        m.insert(n as usize, c);
    }
    n as usize
}
extern "win64" fn GlobalHandle(p: usize) -> usize {
    p
}
pub(crate) unsafe extern "win64" fn LocalAlloc(flags: u32, size: usize) -> usize {
    GlobalAlloc(flags, size)
}
pub(crate) unsafe extern "win64" fn LocalFree(h: usize) -> usize {
    GlobalFree(h)
}
extern "win64" fn LocalLock(h: usize) -> usize {
    GlobalLock(h)
}
extern "win64" fn LocalUnlock(h: usize) -> Bool {
    GlobalUnlock(h)
}
unsafe extern "win64" fn LocalSize(h: usize) -> usize {
    GlobalSize(h)
}
unsafe extern "win64" fn LocalReAlloc(h: usize, size: usize, flags: u32) -> usize {
    GlobalReAlloc(h, size, flags)
}

// ---- INI-Dateien (Get/WritePrivateProfileString) -------------------------------------------

/// Eine INI-Datei als Abschnittsliste in Dateireihenfolge.
#[derive(Default, Debug, PartialEq)]
pub struct Ini {
    pub sections: Vec<(String, Vec<(String, String)>)>,
    utf16: bool,
}

impl Ini {
    pub fn parse(text: &str) -> Ini {
        let mut ini = Ini::default();
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with(';') {
                continue;
            }
            if let Some(name) = l.strip_prefix('[') {
                let name = name.split(']').next().unwrap_or("").trim().to_string();
                ini.sections.push((name, Vec::new()));
                continue;
            }
            let Some(sec) = ini.sections.last_mut() else { continue };
            let (k, v) = l.split_once('=').unwrap_or((l, ""));
            let mut v = v.trim();
            // Windows entfernt ein umschließendes Paar Anführungszeichen
            if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
                v = &v[1..v.len() - 1];
            }
            sec.1.push((k.trim().to_string(), v.to_string()));
        }
        ini
    }

    pub fn render(&self) -> String {
        let mut s = String::new();
        for (name, keys) in &self.sections {
            s.push_str(&format!("[{name}]\r\n"));
            for (k, v) in keys {
                s.push_str(&format!("{k}={v}\r\n"));
            }
        }
        s
    }

    fn section(&self, name: &str) -> Option<&Vec<(String, String)>> {
        self.sections.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, k)| k)
    }

    pub fn get(&self, sec: &str, key: &str) -> Option<&str> {
        self.section(sec)?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    /// `key = None` löscht den Abschnitt, `value = None` den Schlüssel.
    pub fn set(&mut self, sec: &str, key: Option<&str>, value: Option<&str>) {
        let idx = self.sections.iter().position(|(n, _)| n.eq_ignore_ascii_case(sec));
        let Some(key) = key else {
            if let Some(i) = idx {
                self.sections.remove(i);
            }
            return;
        };
        let i = match idx {
            Some(i) => i,
            None if value.is_none() => return,
            None => {
                self.sections.push((sec.to_string(), Vec::new()));
                self.sections.len() - 1
            }
        };
        let keys = &mut self.sections[i].1;
        let pos = keys.iter().position(|(k, _)| k.eq_ignore_ascii_case(key));
        match (pos, value) {
            (Some(p), Some(v)) => keys[p].1 = v.to_string(),
            (Some(p), None) => {
                keys.remove(p);
            }
            (None, Some(v)) => keys.push((key.to_string(), v.to_string())),
            (None, None) => {}
        }
    }
}

/// Dateiname ohne Pfad liegt im Windows-Ordner (wie unter Windows).
fn ini_path(file: Option<String>) -> Option<PathBuf> {
    let f = file.unwrap_or_else(|| "win.ini".into());
    let f = if f.contains('\\') || f.contains('/') { f } else { format!("C:\\Windows\\{f}") };
    unix(&f)
}

fn ini_load(p: &Path) -> Ini {
    let Ok(bytes) = std::fs::read(p) else { return Ini::default() };
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let mut ini = Ini::parse(&String::from_utf16_lossy(&u));
        ini.utf16 = true;
        return ini;
    }
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    Ini::parse(&String::from_utf8_lossy(b))
}

fn ini_store(p: &Path, ini: &Ini) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let text = ini.render();
    let bytes = if ini.utf16 {
        let mut b = vec![0xFF, 0xFE];
        b.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
        b
    } else {
        text.into_bytes()
    };
    std::fs::write(p, bytes)
}

/// Ergebnis von GetPrivateProfileString als Text; `multi` = Liste mit doppeltem NUL.
fn profile_get(sec: Option<String>, key: Option<String>, default: Option<String>, file: Option<String>) -> (Vec<String>, bool) {
    let ini = ini_path(file).map(|p| ini_load(&p)).unwrap_or_default();
    match (sec, key) {
        (None, _) => (ini.sections.iter().map(|(n, _)| n.clone()).collect(), true),
        (Some(s), None) => (ini.section(&s).map(|k| k.iter().map(|(k, _)| k.clone()).collect()).unwrap_or_default(), true),
        (Some(s), Some(k)) => {
            let v = ini.get(&s, &k).map(String::from).unwrap_or_else(|| default.unwrap_or_default().trim_end().to_string());
            (vec![v], false)
        }
    }
}

/// Schreibt das Ergebnis in Windows-Semantik (Kürzen statt Fehler) und liefert die
/// Zeichenzahl ohne abschließendes NUL.
fn profile_out(items: &[String], multi: bool, size: usize) -> Vec<u16> {
    if size == 0 {
        return Vec::new();
    }
    if !multi {
        let mut v: Vec<u16> = items[0].encode_utf16().take(size - 1).collect();
        v.push(0);
        return v;
    }
    let mut v: Vec<u16> = Vec::new();
    for it in items {
        v.extend(it.encode_utf16());
        v.push(0);
    }
    if v.len() + 1 > size {
        // gekürzt: Windows liefert size-2 und zwei abschließende NULs
        v.truncate(size.saturating_sub(2));
        v.push(0);
        v.push(0);
        v.truncate(size);
    } else {
        v.push(0);
    }
    v
}

unsafe extern "win64" fn GetPrivateProfileStringW(
    sec: *const u16,
    key: *const u16,
    def: *const u16,
    buf: *mut u16,
    size: u32,
    file: *const u16,
) -> u32 {
    let (items, multi) = profile_get(str_w(sec), str_w(key), str_w(def), str_w(file));
    if buf.is_null() {
        return 0;
    }
    let out = profile_out(&items, multi, size as usize);
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
    profile_ret(out.len(), size, multi && items.iter().map(|s| s.encode_utf16().count() + 1).sum::<usize>() + 1 > size as usize)
}
/// Rückgabe: kopierte Zeichen ohne letztes NUL; gekürzte Liste → size-2.
fn profile_ret(len: usize, size: u32, truncated_multi: bool) -> u32 {
    if truncated_multi {
        size.saturating_sub(2)
    } else {
        len.saturating_sub(1) as u32
    }
}
unsafe extern "win64" fn GetPrivateProfileStringA(
    sec: *const u8,
    key: *const u8,
    def: *const u8,
    buf: *mut u8,
    size: u32,
    file: *const u8,
) -> u32 {
    let (items, multi) = profile_get(str_a(sec), str_a(key), str_a(def), str_a(file));
    if buf.is_null() || size == 0 {
        return 0;
    }
    let mut out: Vec<u8> = Vec::new();
    if multi {
        for it in &items {
            out.extend_from_slice(it.as_bytes());
            out.push(0);
        }
        if out.len() + 1 > size as usize {
            out.truncate((size as usize).saturating_sub(2));
            out.extend_from_slice(&[0, 0]);
            out.truncate(size as usize);
        } else {
            out.push(0);
        }
    } else {
        out.extend(items[0].as_bytes().iter().take(size as usize - 1));
        out.push(0);
    }
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
    profile_ret(out.len(), size, multi && items.iter().map(|s| s.len() + 1).sum::<usize>() + 1 > size as usize)
}
/// Abschnittsnamen als Liste mit doppeltem NUL (wie GetPrivateProfileString mit NULL-Abschnitt)
unsafe extern "win64" fn GetPrivateProfileSectionNamesW(buf: *mut u16, size: u32, file: *const u16) -> u32 {
    GetPrivateProfileStringW(std::ptr::null(), std::ptr::null(), std::ptr::null(), buf, size, file)
}
unsafe extern "win64" fn GetPrivateProfileSectionNamesA(buf: *mut u8, size: u32, file: *const u8) -> u32 {
    GetPrivateProfileStringA(std::ptr::null(), std::ptr::null(), std::ptr::null(), buf, size, file)
}
/// Alle „Schlüssel=Wert“-Zeilen eines Abschnitts, Liste mit doppeltem NUL
fn section_lines(sec: Option<String>, file: Option<String>) -> Vec<String> {
    let ini = ini_path(file).map(|p| ini_load(&p)).unwrap_or_default();
    sec.and_then(|s| ini.section(&s).map(|k| k.iter().map(|(k, v)| format!("{k}={v}")).collect())).unwrap_or_default()
}
unsafe extern "win64" fn GetPrivateProfileSectionW(sec: *const u16, buf: *mut u16, size: u32, file: *const u16) -> u32 {
    if buf.is_null() || size == 0 {
        return 0;
    }
    let items = section_lines(str_w(sec), str_w(file));
    let out = profile_out(&items, true, size as usize);
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
    profile_ret(out.len(), size, items.iter().map(|s| s.encode_utf16().count() + 1).sum::<usize>() + 1 > size as usize)
}
unsafe extern "win64" fn GetPrivateProfileSectionA(sec: *const u8, buf: *mut u8, size: u32, file: *const u8) -> u32 {
    if buf.is_null() || size == 0 {
        return 0;
    }
    let items = section_lines(str_a(sec), str_a(file));
    let mut out: Vec<u8> = Vec::new();
    for it in &items {
        out.extend_from_slice(it.as_bytes());
        out.push(0);
    }
    let truncated = out.len() + 1 > size as usize;
    if truncated {
        out.truncate((size as usize).saturating_sub(2));
        out.extend_from_slice(&[0, 0]);
        out.truncate(size as usize);
    } else {
        out.push(0);
    }
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
    profile_ret(out.len(), size, truncated)
}
unsafe extern "win64" fn GetPrivateProfileIntW(sec: *const u16, key: *const u16, def: i32, file: *const u16) -> u32 {
    let (items, _) = profile_get(str_w(sec), str_w(key), None, str_w(file));
    parse_profile_int(items.first().map(String::as_str).unwrap_or(""), def)
}
unsafe extern "win64" fn GetPrivateProfileIntA(sec: *const u8, key: *const u8, def: i32, file: *const u8) -> u32 {
    let (items, _) = profile_get(str_a(sec), str_a(key), None, str_a(file));
    parse_profile_int(items.first().map(String::as_str).unwrap_or(""), def)
}
/// Führende Ziffern (dezimal oder 0x…) zählen; ohne Ziffern gilt der Vorgabewert.
fn parse_profile_int(s: &str, def: i32) -> u32 {
    let s = s.trim();
    let (neg, s) = s.strip_prefix('-').map(|r| (true, r)).unwrap_or((false, s));
    let (radix, digits) = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(r) => (16, r),
        None => (10, s),
    };
    let end = digits.find(|c: char| !c.is_digit(radix)).unwrap_or(digits.len());
    if end == 0 {
        return def as u32;
    }
    let v = u32::from_str_radix(&digits[..end], radix).unwrap_or(u32::MAX);
    if neg {
        v.wrapping_neg()
    } else {
        v
    }
}

fn profile_write(sec: Option<String>, key: Option<String>, value: Option<String>, file: Option<String>) -> Bool {
    let (Some(sec), Some(p)) = (sec, ini_path(file)) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    let mut ini = ini_load(&p);
    ini.set(&sec, key.as_deref(), value.as_deref());
    match ini_store(&p, &ini) {
        Ok(()) => TRUE,
        Err(e) => {
            teb::set_last_error(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&p)));
            FALSE
        }
    }
}
// GetProfile*/WriteProfile*: dieselben Funktionen auf C:\Windows\win.ini
unsafe extern "win64" fn GetProfileIntW(sec: *const u16, key: *const u16, def: i32) -> u32 {
    let (items, _) = profile_get(str_w(sec), str_w(key), None, None);
    parse_profile_int(items.first().map(String::as_str).unwrap_or(""), def)
}
unsafe extern "win64" fn GetProfileIntA(sec: *const u8, key: *const u8, def: i32) -> u32 {
    let (items, _) = profile_get(str_a(sec), str_a(key), None, None);
    parse_profile_int(items.first().map(String::as_str).unwrap_or(""), def)
}
unsafe extern "win64" fn GetProfileStringW(sec: *const u16, key: *const u16, def: *const u16, buf: *mut u16, size: u32) -> u32 {
    GetPrivateProfileStringW(sec, key, def, buf, size, std::ptr::null())
}
unsafe extern "win64" fn GetProfileStringA(sec: *const u8, key: *const u8, def: *const u8, buf: *mut u8, size: u32) -> u32 {
    GetPrivateProfileStringA(sec, key, def, buf, size, std::ptr::null())
}
unsafe extern "win64" fn WriteProfileStringW(sec: *const u16, key: *const u16, val: *const u16) -> Bool {
    profile_write(str_w(sec), str_w(key), str_w(val), None)
}
unsafe extern "win64" fn WriteProfileStringA(sec: *const u8, key: *const u8, val: *const u8) -> Bool {
    profile_write(str_a(sec), str_a(key), str_a(val), None)
}
unsafe extern "win64" fn WritePrivateProfileStringW(sec: *const u16, key: *const u16, val: *const u16, file: *const u16) -> Bool {
    profile_write(str_w(sec), str_w(key), str_w(val), str_w(file))
}
unsafe extern "win64" fn WritePrivateProfileStringA(sec: *const u8, key: *const u8, val: *const u8, file: *const u8) -> Bool {
    profile_write(str_a(sec), str_a(key), str_a(val), str_a(file))
}

// ---- user32: wsprintf, CharNext/CharPrev -----------------------------------------------------

/// wsprintf schreibt höchstens 1024 Zeichen (inkl. NUL) und kennt keine Gleitkommazahlen.
const WSPRINTF_MAX: usize = 1024;

pub(crate) unsafe extern "win64" fn wvsprintfA(buf: *mut u8, fmt: *const u8, va: *const u64) -> i32 {
    let out = super::printf::format(super::cstr_bytes(fmt), &mut super::printf::VaList(va), false);
    let n = out.len().min(WSPRINTF_MAX - 1);
    std::ptr::copy_nonoverlapping(out.as_ptr(), buf, n);
    *buf.add(n) = 0;
    n as i32
}
/// Wide-Variante: `%s` meint Breitzeichen, `%S` schmale Zeichen (wie wprintf).
pub(crate) unsafe extern "win64" fn wvsprintfW(buf: *mut u16, fmt: *const u16, va: *const u64) -> i32 {
    let narrow = str_w(fmt).unwrap_or_default().into_bytes();
    let out = super::printf::format(&narrow, &mut super::printf::VaList(va), true);
    let w: Vec<u16> = String::from_utf8_lossy(&out).encode_utf16().take(WSPRINTF_MAX - 1).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    w.len() as i32
}
super::msvcrt::variadic!(wsprintfA, wvsprintfA, "r8", 2);
super::msvcrt::variadic!(wsprintfW, wvsprintfW, "r8", 2);

/// ANSI-Codepage ist UTF-8: zum nächsten Zeichenanfang springen.
unsafe extern "win64" fn CharNextA(p: *const u8) -> *const u8 {
    if p.is_null() || *p == 0 {
        return p;
    }
    let mut q = p.add(1);
    while *q & 0xC0 == 0x80 {
        q = q.add(1);
    }
    q
}
unsafe extern "win64" fn CharPrevA(start: *const u8, p: *const u8) -> *const u8 {
    if p <= start {
        return start;
    }
    let mut q = p.sub(1);
    while q > start && *q & 0xC0 == 0x80 {
        q = q.sub(1);
    }
    q
}
unsafe extern "win64" fn CharPrevExA(_cp: u16, start: *const u8, p: *const u8, _flags: u32) -> *const u8 {
    CharPrevA(start, p)
}
/// UTF-16: Ersatzpaare zählen als ein Zeichen.
unsafe extern "win64" fn CharNextW(p: *const u16) -> *const u16 {
    if p.is_null() || *p == 0 {
        return p;
    }
    if (0xD800..0xDC00).contains(&*p) && (0xDC00..0xE000).contains(&*p.add(1)) {
        p.add(2)
    } else {
        p.add(1)
    }
}
unsafe extern "win64" fn CharPrevW(start: *const u16, p: *const u16) -> *const u16 {
    if p <= start {
        return start;
    }
    let q = p.sub(1);
    if q > start && (0xDC00..0xE000).contains(&*q) && (0xD800..0xDC00).contains(&*q.sub(1)) {
        q.sub(1)
    } else {
        q
    }
}

pub fn user32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![wvsprintfA, wvsprintfW, wsprintfA, wsprintfW, CharNextA, CharNextW, CharPrevA, CharPrevW, CharPrevExA]
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SetErrorMode,
        GetErrorMode,
        WerSetFlags,
        WerGetFlags,
        SetThreadErrorMode,
        GetThreadErrorMode,
        GetVersionExA,
        GetVersionExW,
        GetVersion,
        SetHandleCount,
        GetUserDefaultUILanguage,
        GetSystemDefaultUILanguage,
        GetUserDefaultLangID,
        GetSystemDefaultLangID,
        GetUserDefaultLCID,
        GetSystemDefaultLCID,
        MulDiv,
        GetWindowsDirectoryA,
        GetWindowsDirectoryW,
        GetSystemWindowsDirectoryW,
        GetSystemDirectoryA,
        GetSystemDirectoryW,
        GetSystemWow64DirectoryW,
        GetSystemWow64DirectoryA,
        GetTempPathA,
        GetTempPathW,
        GetTempPath2W,
        GetTempFileNameA,
        GetTempFileNameW,
        ExpandEnvironmentStringsA,
        ExpandEnvironmentStringsW,
        GetFullPathNameA,
        GetFullPathNameW,
        GetShortPathNameA,
        GetShortPathNameW,
        GetLongPathNameA,
        GetLongPathNameW,
        SearchPathA,
        SearchPathW,
        CopyFileA,
        CopyFileW,
        MoveFileExA,
        MoveFileExW,
        SetFileAttributesA,
        SetFileAttributesW,
        CompareFileTime,
        GetFileTime,
        SetFileTime,
        GetDiskFreeSpaceA,
        GetDiskFreeSpaceW,
        GetDiskFreeSpaceExA,
        GetDiskFreeSpaceExW,
        lstrlenA,
        lstrlenW,
        lstrcpyA,
        lstrcpyW,
        lstrcpynA,
        lstrcpynW,
        lstrcatA,
        lstrcatW,
        lstrcmpA,
        lstrcmpW,
        lstrcmpiA,
        lstrcmpiW,
        GlobalAlloc,
        GlobalFree,
        GlobalLock,
        GlobalUnlock,
        GlobalSize,
        GlobalReAlloc,
        GlobalHandle,
        LocalAlloc,
        LocalFree,
        LocalLock,
        LocalUnlock,
        LocalSize,
        LocalReAlloc,
        GetPrivateProfileStringA,
        GetPrivateProfileStringW,
        GetPrivateProfileIntA,
        GetPrivateProfileSectionNamesW,
        GetPrivateProfileSectionNamesA,
        GetPrivateProfileSectionW,
        GetPrivateProfileSectionA,
        GetPrivateProfileIntW,
        GetProfileIntW,
        GetProfileIntA,
        GetProfileStringW,
        GetProfileStringA,
        WriteProfileStringW,
        WriteProfileStringA,
        WritePrivateProfileStringA,
        WritePrivateProfileStringW,
    ]
}

unsafe extern "win64" fn GetSystemWindowsDirectoryW(buf: *mut u16, size: u32) -> u32 {
    put_dir_w("C:\\Windows", buf, size)
}

#[cfg(test)]
mod tests {
    #[test]
    fn user_dirs_file() {
        let home = std::path::Path::new("/home/x");
        let t = "# Kommentar\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumente\"\nXDG_MUSIC_DIR=\"/daten/Musik\"\nXDG_VIDEOS_DIR=\"$HOME/\"\n";
        let dir = |n| super::parse_user_dir(t, n, home);
        assert_eq!(dir("XDG_DOCUMENTS_DIR"), Some("/home/x/Dokumente".into()));
        assert_eq!(dir("XDG_MUSIC_DIR"), Some("/daten/Musik".into()));
        assert_eq!(dir("XDG_VIDEOS_DIR"), None);
        assert_eq!(dir("XDG_PICTURES_DIR"), None);
    }

    use super::*;

    #[test]
    fn muldiv_rounds_like_windows() {
        assert_eq!(mul_div(10, 3, 4), 8); // 7,5 → 8
        assert_eq!(mul_div(-10, 3, 4), -8);
        assert_eq!(mul_div(7, 1, 2), 4);
        assert_eq!(mul_div(1, 1, 0), -1);
        assert_eq!(mul_div(i32::MAX, 4, 1), -1);
        assert_eq!(mul_div(96, 120, 96), 120);
    }

    #[test]
    fn full_path_normalizes() {
        assert_eq!(full_path("C:\\a\\.\\b\\..\\c.txt"), "C:\\a\\c.txt");
        assert_eq!(full_path("c:/x//y/"), "C:\\x\\y\\");
        assert_eq!(full_path("C:\\..\\.."), "C:\\");
        assert_eq!(full_path("C:\\dir\\name. "), "C:\\dir\\name");
    }

    #[test]
    fn expand_env_keeps_unknown() {
        std::env::set_var("NOCTA_TEST_X", "wert");
        assert_eq!(expand_env("a%NOCTA_TEST_X%b"), "awertb");
        assert_eq!(expand_env("%GIBT_ES_NICHT_123%"), "%GIBT_ES_NICHT_123%");
        assert_eq!(expand_env("100%"), "100%");
        assert_eq!(expand_env("%windir%\\x"), "C:\\Windows\\x");
    }

    #[test]
    fn lstrcmp_order() {
        assert_eq!(lstrcmp_str("abc", "ABD", true), -1);
        assert_eq!(lstrcmp_str("abc", "ABC", true), 0);
        assert_eq!(lstrcmp_str("abc", "ABC", false), -1); // Kleinbuchstaben zuerst
        assert_eq!(lstrcmp_str("b", "a", false), 1);
    }

    #[test]
    fn ini_roundtrip() {
        let mut ini = Ini::parse("; Kommentar\r\n[Allgemein]\r\nName = \"Nocta\"\r\nZahl=0x10\r\n[Leer]\r\n");
        assert_eq!(ini.get("allgemein", "NAME"), Some("Nocta"));
        ini.set("Allgemein", Some("Neu"), Some("1"));
        ini.set("Leer", None, None);
        ini.set("Allgemein", Some("Zahl"), None);
        assert_eq!(ini.render(), "[Allgemein]\r\nName=Nocta\r\nNeu=1\r\n");
        assert_eq!(parse_profile_int("0x10", 5), 16);
        assert_eq!(parse_profile_int("12abc", 5), 12);
        assert_eq!(parse_profile_int("", 5), 5);
    }

    #[test]
    fn profile_multi_strings() {
        let v = profile_out(&["ab".into(), "c".into()], true, 100);
        assert_eq!(v, [97, 98, 0, 99, 0, 0]);
        let v = profile_out(&["abcdef".into()], false, 4);
        assert_eq!(v, [97, 98, 99, 0]);
    }
}
