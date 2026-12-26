//! Registry (W7, D-028): advapi32 `Reg*` mit eigener Ablage je Linux-Benutzer.
//!
//! - HKEY_CURRENT_USER → `hkcu.json`, HKEY_LOCAL_MACHINE → `hklm.json` im Verzeichnis
//!   `$NOCTA_PE_REGISTRY` bzw. `~/.local/share/nocta/registry`. HKLM ist damit pro Benutzer
//!   (wie die UAC-Virtualisierung von Windows); Schreiben braucht keine Administratorrechte.
//! - HKEY_CLASSES_ROOT = HKLM\Software\Classes (ohne Überlagerung durch HKCU\Software\Classes).
//! - HKEY_USERS: der angemeldete Benutzer ist HKEY_CURRENT_USER, der Rest liegt in `hkusers.json`.
//! - HKEY_CURRENT_CONFIG und HKEY_PERFORMANCE_DATA gibt es nicht: klare Meldung,
//!   Fehlercode ERROR_ACCESS_DENIED.
//! - Werte liegen wie unter Windows als Bytes vor; Zeichenketten (REG_SZ/EXPAND_SZ/MULTI_SZ) als
//!   UTF-16LE. Die A-Funktionen wandeln von/nach UTF-8 (ANSI-Codepage von Nocta, siehe kernel32).
//! - Jede Änderung wird sofort geschrieben (Datei ersetzen); vor jedem Zugriff wird neu gelesen,
//!   wenn eine andere Instanz die Datei geändert hat. Gleichzeitiges Schreiben zweier Prozesse:
//!   der letzte gewinnt (KI-PE-010).

#![allow(non_snake_case, clippy::too_many_arguments)]

mod more;
mod nt;
pub use more::exports as more_exports;
pub use nt::exports as ntdll_exports;

use super::ExportTable;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

const ERROR_SUCCESS: i32 = 0;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_INVALID_HANDLE: i32 = 6;
const ERROR_INVALID_PARAMETER: i32 = 87;
const ERROR_MORE_DATA: i32 = 234;
const ERROR_NO_MORE_ITEMS: i32 = 259;
const ERROR_UNSUPPORTED_TYPE: i32 = 1630;
const ERROR_WRITE_FAULT: i32 = 29;

const REG_NONE: u32 = 0;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_BINARY: u32 = 3;
const REG_DWORD: u32 = 4;
const REG_MULTI_SZ: u32 = 7;
const REG_QWORD: u32 = 11;

const HKEY_CLASSES_ROOT: usize = 0x8000_0000;
const HKEY_CURRENT_USER: usize = 0x8000_0001;
const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
const HKEY_USERS: usize = 0x8000_0003;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hive {
    User,
    Machine,
    /// HKEY_USERS ohne den angemeldeten Benutzer (der ist HKEY_CURRENT_USER)
    Users,
}

#[derive(Clone, Default, Debug)]
struct Key {
    /// Schreibweise beim Anlegen (Pfad ohne Hive)
    name: String,
    /// Kleingeschriebener Name → (Schreibweise, Typ, Daten)
    values: BTreeMap<String, (String, u32, Vec<u8>)>,
}

#[derive(Default)]
struct Store {
    /// Kleingeschriebener Pfad → Schlüssel; "" ist die Wurzel
    keys: BTreeMap<String, Key>,
    loaded: Option<SystemTime>,
}

#[derive(Default)]
struct Reg {
    hives: HashMap<Hive, Store>,
    handles: HashMap<usize, (Hive, String)>,
    next: usize,
}

static REG: Mutex<Option<Reg>> = Mutex::new(None);

pub(crate) fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("NOCTA_PE_REGISTRY") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".local/share/nocta/registry")
}

fn file(h: Hive) -> PathBuf {
    dir().join(match h {
        Hive::User => "hkcu.json",
        Hive::Machine => "hklm.json",
        Hive::Users => "hkusers.json",
    })
}

fn norm(path: &str) -> String {
    path.split('\\').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\\")
}
fn lower(path: &str) -> String {
    path.to_lowercase()
}
fn join(a: &str, b: &str) -> String {
    norm(&format!("{a}\\{b}"))
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(std::iter::once(0)).flat_map(|c| c.to_le_bytes()).collect()
}

/// Grundeinträge, die Programme oft lesen (nur beim Anlegen von hklm.json)
fn seed(s: &mut Store) {
    let mut set = |k: &str, n: &str, t: u32, d: Vec<u8>| {
        ensure(s, k).values.insert(lower(n), (n.to_string(), t, d));
    };
    let cv = "Software\\Microsoft\\Windows\\CurrentVersion";
    set(cv, "ProgramFilesDir", REG_SZ, utf16("C:\\Program Files"));
    set(cv, "ProgramW6432Dir", REG_SZ, utf16("C:\\Program Files"));
    set(cv, "CommonFilesDir", REG_SZ, utf16("C:\\Program Files\\Common Files"));
    let nt = "Software\\Microsoft\\Windows NT\\CurrentVersion";
    set(nt, "ProductName", REG_SZ, utf16("Nocta (Windows-kompatibel)"));
    set(nt, "CurrentMajorVersionNumber", REG_DWORD, 10u32.to_le_bytes().to_vec());
    set(nt, "CurrentMinorVersionNumber", REG_DWORD, 0u32.to_le_bytes().to_vec());
    set(nt, "CurrentBuild", REG_SZ, utf16("19045"));
    set(nt, "CurrentBuildNumber", REG_SZ, utf16("19045"));
    ensure(s, "Software\\Classes");
}

/// HARDWARE\DESCRIPTION: unter Windows bei jedem Start neu erzeugt, hier bei jedem Laden
fn hardware(s: &mut Store) {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    for (i, cpu) in info.split("\n\n").filter(|c| c.contains("processor")).enumerate() {
        let get = |k: &str| {
            let line = cpu.lines().find(|l| l.split(':').next().is_some_and(|n| n.trim() == k));
            line.and_then(|l| l.split_once(':')).map(|v| v.1.trim().to_string()).unwrap_or_default()
        };
        let mhz = get("cpu MHz").parse::<f64>().unwrap_or(0.0) as u32;
        let id = format!("Intel64 Family {} Model {} Stepping {}", get("cpu family"), get("model"), get("stepping"));
        let key = ensure(s, &format!("Hardware\\Description\\System\\CentralProcessor\\{i}"));
        let mut set = |n: &str, t: u32, d: Vec<u8>| key.values.insert(lower(n), (n.to_string(), t, d));
        set("ProcessorNameString", REG_SZ, utf16(&get("model name")));
        set("VendorIdentifier", REG_SZ, utf16(&get("vendor_id")));
        set("Identifier", REG_SZ, utf16(&id));
        set("~MHz", REG_DWORD, mhz.to_le_bytes().to_vec());
    }
}

/// Anmeldung eingebauter Klassen: Office sieht hier nach, bevor es Tinte anlegt; XML-Dokumente legen viele Programme
/// über ihren Namen an
fn built_in_classes(s: &mut Store) {
    for (id, name) in super::ink::CLASSES {
        let text = |v: &str| (String::new(), REG_SZ, utf16(v));
        let clsid = super::ole32::guid_string(id.as_ptr());
        ensure(s, &format!("Software\\Classes\\CLSID\\{clsid}")).values.insert(String::new(), text(name));
        ensure(s, &format!("Software\\Classes\\msinkaut.{name}\\CLSID")).values.insert(String::new(), text(&clsid));
    }
    for (id, name) in super::msxml::CLASSES {
        let text = |v: &str| (String::new(), REG_SZ, utf16(v));
        let clsid = super::ole32::guid_string(id.as_ptr());
        ensure(s, &format!("Software\\Classes\\{name}\\CLSID")).values.insert(String::new(), text(&clsid));
    }
}

/// Schlüssel samt Eltern anlegen
fn ensure<'a>(s: &'a mut Store, path: &str) -> &'a mut Key {
    let path = norm(path);
    let mut acc = String::new();
    s.keys.entry(String::new()).or_default();
    for part in path.split('\\').filter(|p| !p.is_empty()) {
        acc = join(&acc, part);
        s.keys.entry(lower(&acc)).or_insert_with(|| Key { name: acc.clone(), values: BTreeMap::new() });
    }
    s.keys.get_mut(&lower(&path)).unwrap()
}

fn load(h: Hive) -> Store {
    let mut s = Store::default();
    let f = file(h);
    let text = std::fs::read_to_string(&f).ok();
    let v: Option<Value> = text.as_deref().and_then(|t| serde_json::from_str(t).ok());
    match v.as_ref().and_then(|v| v["keys"].as_object()) {
        Some(keys) => {
            for (path, k) in keys {
                let key = ensure(&mut s, path);
                if let Some(vals) = k["values"].as_object() {
                    for (name, val) in vals {
                        let t = val["type"].as_u64().unwrap_or(0) as u32;
                        let d = hex_dec(val["data"].as_str().unwrap_or(""));
                        key.values.insert(lower(name), (name.to_string(), t, d));
                    }
                }
            }
        }
        None => {
            if text.is_some() {
                eprintln!("nocta-pe: Registry-Datei {} ist beschädigt, beginne leer", f.display());
            }
            s.keys.entry(String::new()).or_default();
            match h {
                Hive::Machine => seed(&mut s),
                Hive::User => {}
                // Standardprofil und die Konten SYSTEM, Lokaler Dienst, Netzwerkdienst
                Hive::Users => [".DEFAULT", "S-1-5-18", "S-1-5-19", "S-1-5-20"].iter().for_each(|k| {
                    ensure(&mut s, k);
                }),
            }
        }
    }
    match h {
        Hive::Machine => {
            hardware(&mut s);
            built_in_classes(&mut s);
        }
        Hive::User => {}
        // Taucht beim Aufzählen auf; Zugriffe darauf leitet `locate` nach HKEY_CURRENT_USER um
        Hive::Users => {
            ensure(&mut s, &super::security::user_sid_text());
        }
    }
    s.loaded = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
    s
}

fn hex_dec(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect()
}
fn hex_enc(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn save(h: Hive, s: &mut Store) -> Result<(), i32> {
    let mut keys = Map::new();
    for k in s.keys.values() {
        let mut vals = Map::new();
        for (name, t, d) in k.values.values() {
            vals.insert(name.clone(), json!({"type": t, "data": hex_enc(d)}));
        }
        keys.insert(k.name.clone(), json!({ "values": vals }));
    }
    let text = serde_json::to_string_pretty(&json!({ "nocta-registry": 1, "keys": keys })).unwrap();
    let f = file(h);
    let tmp = f.with_extension(format!("json.{}", std::process::id()));
    let r = std::fs::create_dir_all(dir()).and_then(|_| std::fs::write(&tmp, text)).and_then(|_| std::fs::rename(&tmp, &f));
    if let Err(e) = r {
        eprintln!("nocta-pe: Registry {} nicht schreibbar: {e}", f.display());
        return Err(ERROR_WRITE_FAULT);
    }
    s.loaded = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
    Ok(())
}

fn with<R>(f: impl FnOnce(&mut Reg) -> R) -> R {
    let mut g = REG.lock().unwrap();
    let r = g.get_or_insert_with(|| Reg { next: 0x2000_0000, ..Default::default() });
    // Von anderen Prozessen geänderte Dateien neu einlesen
    for h in [Hive::User, Hive::Machine, Hive::Users] {
        let stamp = std::fs::metadata(file(h)).and_then(|m| m.modified()).ok();
        let stale = r.hives.get(&h).is_none_or(|s| s.loaded != stamp || stamp.is_none() && s.keys.is_empty());
        if stale {
            r.hives.insert(h, load(h));
        }
    }
    f(r)
}

/// Vordefinierte Schlüssel sind in den Headern `(HKEY)(ULONG_PTR)(LONG)0x8000000x`, also
/// vorzeichenerweitert (0xFFFFFFFF8000000x); beide Schreibweisen annehmen
fn predefined(hkey: usize) -> usize {
    if hkey >> 32 == 0xFFFF_FFFF {
        hkey & 0xFFFF_FFFF
    } else {
        hkey
    }
}

/// Schlüssel-Handle (vordefiniert oder geöffnet) → (Hive, Pfad)
fn base(r: &Reg, hkey: usize) -> Result<(Hive, String), i32> {
    match predefined(hkey) {
        HKEY_CLASSES_ROOT => Ok((Hive::Machine, "Software\\Classes".into())),
        HKEY_CURRENT_USER => Ok((Hive::User, String::new())),
        HKEY_LOCAL_MACHINE => Ok((Hive::Machine, String::new())),
        HKEY_USERS => Ok((Hive::Users, String::new())),
        h if h & !0xF == 0x8000_0000 => {
            eprintln!("nocta-pe: Registry-Wurzel 0x{h:08X} (HKEY_CURRENT_CONFIG/PERFORMANCE_DATA) wird nicht unterstützt (KI-PE-010)");
            Err(ERROR_ACCESS_DENIED)
        }
        h => r.handles.get(&h).cloned().ok_or(ERROR_INVALID_HANDLE),
    }
}

/// Eigenes Handle auf HKEY_CURRENT_USER
pub(super) fn user_key() -> usize {
    with(|r| new_handle(r, Hive::User, String::new()))
}

/// Unterschlüssel eines Handles → (Hive, Pfad); HKEY_USERS\\<SID des Benutzers> ist HKEY_CURRENT_USER
fn locate(r: &Reg, hkey: usize, sub: &str) -> Result<(Hive, String), i32> {
    let (h, p) = base(r, hkey)?;
    let path = join(&p, sub);
    if h == Hive::Users {
        let (first, rest) = path.split_once('\\').unwrap_or((&path, ""));
        let sid = super::security::user_sid_text();
        if first.eq_ignore_ascii_case(&sid) {
            return Ok((Hive::User, rest.into()));
        }
        if first.eq_ignore_ascii_case(&format!("{sid}_Classes")) {
            return Ok((Hive::User, join("Software\\Classes", rest)));
        }
    }
    Ok((h, path))
}

fn exists(r: &Reg, h: Hive, path: &str) -> bool {
    r.hives[&h].keys.contains_key(&lower(&norm(path)))
}

fn new_handle(r: &mut Reg, h: Hive, path: String) -> usize {
    let n = r.next;
    r.next += 4;
    r.handles.insert(n, (h, path));
    n
}

/// Direkte Unterschlüssel (Schreibweise), sortiert
fn children(r: &Reg, h: Hive, path: &str) -> Vec<String> {
    let p = lower(&norm(path));
    let prefix = if p.is_empty() { String::new() } else { format!("{p}\\") };
    r.hives[&h]
        .keys
        .iter()
        .filter(|(k, _)| !k.is_empty() && k.starts_with(&prefix) && !k[prefix.len()..].contains('\\'))
        .map(|(_, v)| v.name.rsplit('\\').next().unwrap_or("").to_string())
        .collect()
}

// ---- Zeichenketten ------------------------------------------------------------------------

unsafe fn arg_w(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, super::wstr_len(p)))
}
unsafe fn arg_a(p: *const u8) -> String {
    String::from_utf8_lossy(super::cstr_bytes(p)).into_owned()
}

fn is_str(t: u32) -> bool {
    matches!(t, REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ)
}

/// UTF-16LE-Daten → UTF-8-Daten (A-Funktionen), Nullzeichen bleiben erhalten
fn to_ansi(d: &[u8]) -> Vec<u8> {
    let w: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&w).into_bytes()
}
fn from_ansi(d: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(d).encode_utf16().flat_map(|c| c.to_le_bytes()).collect()
}

/// %VAR% aus der Umgebung einsetzen (REG_EXPAND_SZ in RegGetValue)
pub(super) fn expand(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                match std::env::var(name).ok().or_else(|| std::env::vars().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v)) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

// ---- Kern (gemeinsam für A und W) -------------------------------------------------------------

fn open(hkey: usize, sub: &str, create: bool) -> Result<(usize, bool), i32> {
    with(|r| {
        let (h, path) = locate(r, hkey, sub)?;
        let existed = exists(r, h, &path);
        if !existed {
            if !create {
                return Err(ERROR_FILE_NOT_FOUND);
            }
            let s = r.hives.get_mut(&h).unwrap();
            ensure(s, &path);
            save(h, s)?;
        }
        Ok((new_handle(r, h, path), !existed))
    })
}

fn query(hkey: usize, sub: &str, name: &str) -> Result<(u32, Vec<u8>), i32> {
    with(|r| {
        let (h, path) = locate(r, hkey, sub)?;
        let path = lower(&path);
        let k = r.hives[&h].keys.get(&path).ok_or(ERROR_FILE_NOT_FOUND)?;
        k.values.get(&lower(name)).map(|(_, t, d)| (*t, d.clone())).ok_or(ERROR_FILE_NOT_FOUND)
    })
}

fn set(hkey: usize, sub: &str, name: &str, t: u32, d: Vec<u8>) -> i32 {
    with(|r| {
        let (h, path) = match locate(r, hkey, sub) {
            Ok(b) => b,
            Err(e) => return e,
        };
        if sub.is_empty() && !exists(r, h, &path) {
            return ERROR_FILE_NOT_FOUND; // Schlüssel wurde inzwischen gelöscht
        }
        let s = r.hives.get_mut(&h).unwrap();
        ensure(s, &path).values.insert(lower(name), (name.to_string(), t, d));
        match save(h, s) {
            Ok(()) => ERROR_SUCCESS,
            Err(e) => e,
        }
    })
}

/// Daten in den Puffer des Programms (Größe in Bytes); data = NULL → nur Größe
unsafe fn out_data(d: &[u8], data: *mut u8, cb: *mut u32) -> i32 {
    if cb.is_null() {
        return if data.is_null() { ERROR_SUCCESS } else { ERROR_INVALID_PARAMETER };
    }
    let have = *cb as usize;
    *cb = d.len() as u32;
    if data.is_null() {
        return ERROR_SUCCESS;
    }
    if have < d.len() {
        return ERROR_MORE_DATA;
    }
    std::ptr::copy_nonoverlapping(d.as_ptr(), data, d.len());
    ERROR_SUCCESS
}

/// Name in den Puffer (cch in Zeichen ohne Null; zu klein → ERROR_MORE_DATA)
unsafe fn out_name(name: &str, buf: usize, cch: *mut u32, wide: bool) -> i32 {
    if cch.is_null() || buf == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    let have = *cch as usize;
    if wide {
        let w: Vec<u16> = name.encode_utf16().collect();
        if w.len() + 1 > have {
            return ERROR_MORE_DATA;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
        *(buf as *mut u16).add(w.len()) = 0;
        *cch = w.len() as u32;
    } else {
        let b = name.as_bytes();
        if b.len() + 1 > have {
            return ERROR_MORE_DATA;
        }
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, b.len());
        *(buf as *mut u8).add(b.len()) = 0;
        *cch = b.len() as u32;
    }
    ERROR_SUCCESS
}

unsafe fn put<T>(p: *mut T, v: T) {
    if !p.is_null() {
        *p = v;
    }
}

fn delete_key(hkey: usize, sub: &str, tree: bool) -> i32 {
    with(|r| {
        let (h, path) = match locate(r, hkey, sub) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let lp = lower(&path);
        if !exists(r, h, &path) {
            return ERROR_FILE_NOT_FOUND;
        }
        let has_kids = !children(r, h, &path).is_empty();
        let s = r.hives.get_mut(&h).unwrap();
        if tree {
            if lp.is_empty() {
                s.keys.retain(|k, _| k.is_empty());
            } else {
                let prefix = format!("{lp}\\");
                s.keys.retain(|k, _| !k.starts_with(&prefix));
            }
            if sub.is_empty() {
                // RegDeleteTree(hKey, NULL): Inhalt löschen, Schlüssel bleibt
                if let Some(k) = s.keys.get_mut(&lp) {
                    k.values.clear();
                }
            } else {
                s.keys.remove(&lp);
            }
        } else {
            if has_kids {
                return ERROR_ACCESS_DENIED;
            }
            if lp.is_empty() || sub.is_empty() {
                return ERROR_ACCESS_DENIED;
            }
            s.keys.remove(&lp);
        }
        match save(h, s) {
            Ok(()) => ERROR_SUCCESS,
            Err(e) => e,
        }
    })
}

/// Werte und Unterschlüssel von `sub` samt allem darunter in einen vorhandenen Schlüssel kopieren
fn copy_tree(from: usize, sub: &str, to: usize) -> i32 {
    with(|r| {
        let ((h, src), (th, dst)) = match (locate(r, from, sub), base(r, to)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => return e,
        };
        if !exists(r, h, &src) || !exists(r, th, &dst) {
            return ERROR_FILE_NOT_FOUND;
        }
        let root = lower(&norm(&src));
        let under = if root.is_empty() { String::new() } else { format!("{root}\\") };
        // Erst einsammeln: Das Ziel kann unter der Quelle liegen
        let all: Vec<(String, Vec<_>)> = r.hives[&h]
            .keys
            .iter()
            .filter(|(k, _)| **k == root || k.starts_with(&under))
            .map(|(_, v)| {
                let rest = v.name.get(root.len()..).unwrap_or("").trim_start_matches('\\');
                (join(&dst, rest), v.values.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            })
            .collect();
        let s = r.hives.get_mut(&th).unwrap();
        for (path, values) in all {
            ensure(s, &path).values.extend(values);
        }
        match save(th, s) {
            Ok(()) => ERROR_SUCCESS,
            Err(e) => e,
        }
    })
}

fn delete_value(hkey: usize, name: &str) -> i32 {
    with(|r| {
        let (h, p) = match base(r, hkey) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let s = r.hives.get_mut(&h).unwrap();
        let Some(k) = s.keys.get_mut(&lower(&p)) else { return ERROR_FILE_NOT_FOUND };
        if k.values.remove(&lower(name)).is_none() {
            return ERROR_FILE_NOT_FOUND;
        }
        match save(h, s) {
            Ok(()) => ERROR_SUCCESS,
            Err(e) => e,
        }
    })
}

/// Werte eines Schlüssels in fester Reihenfolge (nach Namen)
fn values_of(hkey: usize) -> Result<Vec<(String, u32, Vec<u8>)>, i32> {
    with(|r| {
        let (h, p) = base(r, hkey)?;
        let k = r.hives[&h].keys.get(&lower(&p)).ok_or(ERROR_FILE_NOT_FOUND)?;
        Ok(k.values.values().cloned().collect())
    })
}
fn subkeys_of(hkey: usize) -> Result<Vec<String>, i32> {
    with(|r| {
        let (h, p) = base(r, hkey)?;
        if !exists(r, h, &p) {
            return Err(ERROR_FILE_NOT_FOUND);
        }
        Ok(children(r, h, &p))
    })
}

// ---- Zugriff aus nocta-pe selbst (eingebauter Installer, Umgebung) ------------------------------

/// Bündelt Änderungen an der Registry: beide Dateien werden höchstens einmal geschrieben
pub(crate) struct Edit<'a> {
    reg: &'a mut Reg,
    dirty: [bool; 2],
}

fn hive(machine: bool) -> Hive {
    if machine {
        Hive::Machine
    } else {
        Hive::User
    }
}

impl Edit<'_> {
    fn store(&self, machine: bool) -> &Store {
        &self.reg.hives[&hive(machine)]
    }
    fn change(&mut self, machine: bool) -> &mut Store {
        self.dirty[machine as usize] = true;
        self.reg.hives.get_mut(&hive(machine)).unwrap()
    }
    pub fn get(&self, machine: bool, key: &str, name: &str) -> Option<(u32, Vec<u8>)> {
        self.store(machine).keys.get(&lower(&norm(key)))?.values.get(&lower(name)).map(|(_, t, d)| (*t, d.clone()))
    }
    pub fn get_str(&self, machine: bool, key: &str, name: &str) -> Option<String> {
        let (t, d) = self.get(machine, key, name)?;
        is_str(t).then(|| String::from_utf8_lossy(&to_ansi(&d)).trim_end_matches('\0').to_string())
    }
    pub fn set(&mut self, machine: bool, key: &str, name: &str, t: u32, d: Vec<u8>) {
        ensure(self.change(machine), key).values.insert(lower(name), (name.to_string(), t, d));
    }
    pub fn has_key(&self, machine: bool, key: &str) -> bool {
        self.store(machine).keys.contains_key(&lower(&norm(key)))
    }
    pub fn create_key(&mut self, machine: bool, key: &str) {
        ensure(self.change(machine), key);
    }
    pub fn remove_value(&mut self, machine: bool, key: &str, name: &str) {
        if let Some(k) = self.change(machine).keys.get_mut(&lower(&norm(key))) {
            k.values.remove(&lower(name));
        }
    }
    /// Name und Werte eines Schlüssels
    pub fn values(&self, machine: bool, key: &str) -> Vec<(String, u32, Vec<u8>)> {
        self.store(machine).keys.get(&lower(&norm(key))).map(|k| k.values.values().cloned().collect()).unwrap_or_default()
    }
    pub fn subkeys(&self, machine: bool, key: &str) -> Vec<String> {
        children(self.reg, hive(machine), key)
    }
    /// Schlüssel ohne Werte und Unterschlüssel entfernen; `true`, wenn er danach weg ist
    pub fn remove_if_empty(&mut self, machine: bool, key: &str) -> bool {
        if !self.has_key(machine, key) {
            return true;
        }
        if !self.values(machine, key).is_empty() || !self.subkeys(machine, key).is_empty() {
            return false;
        }
        self.change(machine).keys.remove(&lower(&norm(key)));
        true
    }
}

/// Registry lesen und ändern; gespeichert wird am Ende, wenn sich etwas geändert hat.
pub(crate) fn edit<R>(f: impl FnOnce(&mut Edit) -> R) -> Result<R, i32> {
    with(|reg| {
        let mut e = Edit { reg, dirty: [false; 2] };
        let out = f(&mut e);
        let dirty = e.dirty;
        for machine in [false, true] {
            if dirty[machine as usize] {
                let h = hive(machine);
                save(h, reg.hives.get_mut(&h).unwrap())?;
            }
        }
        Ok(out)
    })
}

/// Text als REG_SZ-Daten (UTF-16 mit Nullzeichen)
pub(crate) fn sz(s: &str) -> Vec<u8> {
    utf16(s)
}

/// Schlüssel unter HKEY_LOCAL_MACHINE samt allem darunter löschen
pub(super) fn remove_tree(key: &str) -> Result<(), i32> {
    match delete_key(HKEY_LOCAL_MACHINE, key, true) {
        ERROR_SUCCESS => Ok(()),
        e => Err(e),
    }
}

// ---- API: Schlüssel ----------------------------------------------------------------------------

unsafe fn open_api(hkey: usize, sub: String, out: *mut usize, create: bool, disp: *mut u32) -> i32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    match open(hkey, &sub, create) {
        Ok((h, created)) => {
            crate::wow::put_ptr(out as *mut u8, h);
            put(disp, if created { 1 } else { 2 }); // REG_CREATED_NEW_KEY / REG_OPENED_EXISTING_KEY
            ERROR_SUCCESS
        }
        Err(e) => e,
    }
}

unsafe extern "win64" fn RegOpenKeyExW(hkey: usize, sub: *const u16, _opt: u32, _sam: u32, out: *mut usize) -> i32 {
    open_api(hkey, arg_w(sub), out, false, std::ptr::null_mut())
}
unsafe extern "win64" fn RegOpenKeyExA(hkey: usize, sub: *const u8, _opt: u32, _sam: u32, out: *mut usize) -> i32 {
    open_api(hkey, arg_a(sub), out, false, std::ptr::null_mut())
}
/// Andere Rechner sind nicht erreichbar; NULL meint den eigenen
unsafe extern "win64" fn RegConnectRegistryW(machine: *const u16, hkey: usize, out: *mut u8) -> i32 {
    if !arg_w(machine).is_empty() {
        return 53; // ERROR_BAD_NETPATH
    }
    crate::wow::put_ptr(out, hkey);
    0
}
/// Registry-Dateien laden und sichern darf auch unter Windows nur, wer das Vorrecht dazu hat
const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
extern "win64" fn RegLoadKeyW(_hkey: usize, _sub: usize, _file: usize) -> i32 {
    ERROR_PRIVILEGE_NOT_HELD
}
extern "win64" fn RegSaveKeyW(_hkey: usize, _file: usize, _sec: usize) -> i32 {
    ERROR_PRIVILEGE_NOT_HELD
}
/// Änderungen an der Registry werden nicht gemeldet (KI-PE-010)
extern "win64" fn RegNotifyChangeKeyValue(_hkey: usize, _tree: i32, _filter: u32, _event: usize, _async: i32) -> i32 {
    120 // ERROR_CALL_NOT_IMPLEMENTED
}
unsafe extern "win64" fn RegOpenKeyW(hkey: usize, sub: *const u16, out: *mut usize) -> i32 {
    open_api(hkey, arg_w(sub), out, false, std::ptr::null_mut())
}
unsafe extern "win64" fn RegOpenKeyA(hkey: usize, sub: *const u8, out: *mut usize) -> i32 {
    open_api(hkey, arg_a(sub), out, false, std::ptr::null_mut())
}
unsafe extern "win64" fn RegCreateKeyExW(
    hkey: usize,
    sub: *const u16,
    _res: u32,
    _class: *const u16,
    _opt: u32,
    _sam: u32,
    _sec: usize,
    out: *mut usize,
    disp: *mut u32,
) -> i32 {
    open_api(hkey, arg_w(sub), out, true, disp)
}
unsafe extern "win64" fn RegCreateKeyExA(
    hkey: usize,
    sub: *const u8,
    _res: u32,
    _class: *const u8,
    _opt: u32,
    _sam: u32,
    _sec: usize,
    out: *mut usize,
    disp: *mut u32,
) -> i32 {
    open_api(hkey, arg_a(sub), out, true, disp)
}
unsafe extern "win64" fn RegCreateKeyW(hkey: usize, sub: *const u16, out: *mut usize) -> i32 {
    open_api(hkey, arg_w(sub), out, true, std::ptr::null_mut())
}
unsafe extern "win64" fn RegCreateKeyA(hkey: usize, sub: *const u8, out: *mut usize) -> i32 {
    open_api(hkey, arg_a(sub), out, true, std::ptr::null_mut())
}

// Mehrere Änderungen auf einmal gültig machen (Transaktionen) kann die Registry von Nocta nicht
extern "win64" fn RegCreateKeyTransactedW(
    _key: usize,
    _sub: usize,
    _res: u32,
    _class: usize,
    _opt: u32,
    _sam: u32,
    _sec: usize,
    _out: usize,
    _disp: usize,
    _transaction: usize,
    _ext: usize,
) -> i32 {
    ERROR_CALL_NOT_IMPLEMENTED
}
extern "win64" fn RegOpenKeyTransactedW(
    _key: usize,
    _sub: usize,
    _opt: u32,
    _sam: u32,
    _out: usize,
    _transaction: usize,
    _ext: usize,
) -> i32 {
    ERROR_CALL_NOT_IMPLEMENTED
}
const ERROR_CALL_NOT_IMPLEMENTED: i32 = 120;

/// Standardwert (REG_SZ) eines Schlüssels lesen, z. B. HKCR\<ProgID>\CLSID; None, wenn es ihn nicht gibt
pub(crate) fn default_string(root: usize, path: &str) -> Option<String> {
    let w: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut key = 0usize;
    // SAFETY: lokale Puffer; Schlüssel wird wieder geschlossen
    unsafe {
        if RegOpenKeyExW(root, w.as_ptr(), 0, 0x20019, &mut key) != 0 {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut cb = (buf.len() * 2) as u32;
        let mut typ = 0u32;
        let r = RegQueryValueExW(key, std::ptr::null(), 0, &mut typ, buf.as_mut_ptr() as *mut u8, &mut cb);
        RegCloseKey(key);
        if r != 0 || (typ != 1 && typ != 2) {
            return None;
        }
        let n = (cb as usize / 2).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
    }
}
pub(super) extern "win64" fn RegCloseKey(hkey: usize) -> i32 {
    if predefined(hkey) & !0xF == 0x8000_0000 {
        return ERROR_SUCCESS;
    }
    with(|r| if r.handles.remove(&hkey).is_some() { ERROR_SUCCESS } else { ERROR_INVALID_HANDLE })
}

/// Änderungen stehen sofort in der Datei
extern "win64" fn RegFlushKey(hkey: usize) -> i32 {
    with(|r| base(r, hkey).map_or_else(|e| e, |_| ERROR_SUCCESS))
}

unsafe extern "win64" fn RegDeleteKeyW(hkey: usize, sub: *const u16) -> i32 {
    delete_key(hkey, &arg_w(sub), false)
}
unsafe extern "win64" fn RegDeleteKeyA(hkey: usize, sub: *const u8) -> i32 {
    delete_key(hkey, &arg_a(sub), false)
}
unsafe extern "win64" fn RegDeleteKeyExW(hkey: usize, sub: *const u16, _sam: u32, _res: u32) -> i32 {
    delete_key(hkey, &arg_w(sub), false)
}
unsafe extern "win64" fn RegDeleteKeyExA(hkey: usize, sub: *const u8, _sam: u32, _res: u32) -> i32 {
    delete_key(hkey, &arg_a(sub), false)
}
unsafe extern "win64" fn RegDeleteTreeW(hkey: usize, sub: *const u16) -> i32 {
    delete_key(hkey, &arg_w(sub), true)
}
unsafe extern "win64" fn RegCopyTreeW(from: usize, sub: *const u16, to: usize) -> i32 {
    copy_tree(from, &arg_w(sub), to)
}
unsafe extern "win64" fn RegCopyTreeA(from: usize, sub: *const u8, to: usize) -> i32 {
    copy_tree(from, &arg_a(sub), to)
}
unsafe extern "win64" fn SHCopyKeyW(from: usize, sub: *const u16, to: usize, _reserved: u32) -> i32 {
    copy_tree(from, &arg_w(sub), to)
}
unsafe extern "win64" fn SHCopyKeyA(from: usize, sub: *const u8, to: usize, _reserved: u32) -> i32 {
    copy_tree(from, &arg_a(sub), to)
}
unsafe extern "win64" fn RegDeleteTreeA(hkey: usize, sub: *const u8) -> i32 {
    delete_key(hkey, &arg_a(sub), true)
}

// ---- API: Werte ---------------------------------------------------------------------------------

unsafe fn query_api(hkey: usize, name: String, typ: *mut u32, data: *mut u8, cb: *mut u32, wide: bool) -> i32 {
    match query(hkey, "", &name) {
        Ok((t, d)) => {
            put(typ, t);
            let d = if !wide && is_str(t) { to_ansi(&d) } else { d };
            out_data(&d, data, cb)
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn RegQueryValueExW(hkey: usize, name: *const u16, _res: usize, typ: *mut u32, data: *mut u8, cb: *mut u32) -> i32 {
    query_api(hkey, arg_w(name), typ, data, cb, true)
}
unsafe extern "win64" fn RegQueryValueExA(hkey: usize, name: *const u8, _res: usize, typ: *mut u32, data: *mut u8, cb: *mut u32) -> i32 {
    query_api(hkey, arg_a(name), typ, data, cb, false)
}

unsafe fn set_api(hkey: usize, sub: String, name: String, t: u32, data: *const u8, cb: u32, wide: bool) -> i32 {
    if data.is_null() && cb != 0 {
        return ERROR_INVALID_PARAMETER;
    }
    let d = if data.is_null() { Vec::new() } else { std::slice::from_raw_parts(data, cb as usize).to_vec() };
    let d = if !wide && is_str(t) { from_ansi(&d) } else { d };
    set(hkey, &sub, &name, t, d)
}
unsafe extern "win64" fn RegSetValueExW(hkey: usize, name: *const u16, _res: u32, t: u32, data: *const u8, cb: u32) -> i32 {
    set_api(hkey, String::new(), arg_w(name), t, data, cb, true)
}
unsafe extern "win64" fn RegSetValueExA(hkey: usize, name: *const u8, _res: u32, t: u32, data: *const u8, cb: u32) -> i32 {
    set_api(hkey, String::new(), arg_a(name), t, data, cb, false)
}
unsafe extern "win64" fn RegSetKeyValueW(hkey: usize, sub: *const u16, name: *const u16, t: u32, data: *const u8, cb: u32) -> i32 {
    set_api(hkey, arg_w(sub), arg_w(name), t, data, cb, true)
}
unsafe extern "win64" fn RegSetKeyValueA(hkey: usize, sub: *const u8, name: *const u8, t: u32, data: *const u8, cb: u32) -> i32 {
    set_api(hkey, arg_a(sub), arg_a(name), t, data, cb, false)
}

unsafe extern "win64" fn RegDeleteValueW(hkey: usize, name: *const u16) -> i32 {
    delete_value(hkey, &arg_w(name))
}
unsafe extern "win64" fn RegDeleteKeyValueW(hkey: usize, sub: *const u16, name: *const u16) -> i32 {
    match open(hkey, &arg_w(sub), false) {
        Ok((h, _)) => {
            let r = delete_value(h, &arg_w(name));
            RegCloseKey(h);
            r
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn RegDeleteValueA(hkey: usize, name: *const u8) -> i32 {
    delete_value(hkey, &arg_a(name))
}

/// RegGetValue: Typfilter (RRF_RT_*), REG_EXPAND_SZ wird ersetzt (außer RRF_NOEXPAND)
unsafe fn get_value(hkey: usize, sub: String, name: String, flags: u32, typ: *mut u32, data: *mut u8, cb: *mut u32, wide: bool) -> i32 {
    const RRF_NOEXPAND: u32 = 0x1000_0000;
    const RRF_ZEROONFAILURE: u32 = 0x2000_0000;
    let (mut t, mut d) = match query(hkey, &sub, &name) {
        Ok(v) => v,
        Err(e) => return e,
    };
    if t == REG_EXPAND_SZ && flags & RRF_NOEXPAND == 0 {
        let w: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        d = utf16(&expand(&String::from_utf16_lossy(&w)));
        t = REG_SZ;
    }
    // RRF_RT_REG_NONE 1, _SZ 2, _EXPAND_SZ 4, _BINARY 8, _DWORD 0x10, _MULTI_SZ 0x20, _QWORD 0x40
    let bit = match t {
        REG_NONE => 1,
        REG_SZ => 2,
        REG_EXPAND_SZ => 4,
        REG_BINARY => 8,
        REG_DWORD => 0x10,
        REG_MULTI_SZ => 0x20,
        REG_QWORD => 0x40,
        _ => 0,
    };
    if flags & 0xFFFF != 0xFFFF && flags & bit == 0 {
        return ERROR_UNSUPPORTED_TYPE;
    }
    put(typ, t);
    let d = if !wide && is_str(t) { to_ansi(&d) } else { d };
    let r = out_data(&d, data, cb);
    if r == ERROR_MORE_DATA && flags & RRF_ZEROONFAILURE != 0 && !data.is_null() && !cb.is_null() {
        std::ptr::write_bytes(data, 0, d.len().min(*cb as usize));
    }
    r
}
unsafe extern "win64" fn RegGetValueW(
    hkey: usize,
    sub: *const u16,
    name: *const u16,
    flags: u32,
    typ: *mut u32,
    data: *mut u8,
    cb: *mut u32,
) -> i32 {
    get_value(hkey, arg_w(sub), arg_w(name), flags, typ, data, cb, true)
}
unsafe extern "win64" fn RegGetValueA(
    hkey: usize,
    sub: *const u8,
    name: *const u8,
    flags: u32,
    typ: *mut u32,
    data: *mut u8,
    cb: *mut u32,
) -> i32 {
    get_value(hkey, arg_a(sub), arg_a(name), flags, typ, data, cb, false)
}

// ---- API: Aufzählen und Auskunft ------------------------------------------------------------------

unsafe fn enum_key(hkey: usize, idx: u32, name: usize, cch: *mut u32, last_write: *mut u64, wide: bool) -> i32 {
    let kids = match subkeys_of(hkey) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let Some(n) = kids.get(idx as usize) else { return ERROR_NO_MORE_ITEMS };
    put(last_write, 0);
    out_name(n, name, cch, wide)
}
unsafe extern "win64" fn RegEnumKeyExW(
    hkey: usize,
    idx: u32,
    name: *mut u16,
    cch: *mut u32,
    _res: usize,
    class: *mut u16,
    cch_class: *mut u32,
    lw: *mut u64,
) -> i32 {
    if !class.is_null() && !cch_class.is_null() && *cch_class > 0 {
        *class = 0;
        *cch_class = 0;
    }
    enum_key(hkey, idx, name as usize, cch, lw, true)
}
unsafe extern "win64" fn RegEnumKeyExA(
    hkey: usize,
    idx: u32,
    name: *mut u8,
    cch: *mut u32,
    _res: usize,
    class: *mut u8,
    cch_class: *mut u32,
    lw: *mut u64,
) -> i32 {
    if !class.is_null() && !cch_class.is_null() && *cch_class > 0 {
        *class = 0;
        *cch_class = 0;
    }
    enum_key(hkey, idx, name as usize, cch, lw, false)
}
unsafe extern "win64" fn RegEnumKeyW(hkey: usize, idx: u32, name: *mut u16, cch: u32) -> i32 {
    let mut c = cch;
    enum_key(hkey, idx, name as usize, &mut c, std::ptr::null_mut(), true)
}
unsafe extern "win64" fn RegEnumKeyA(hkey: usize, idx: u32, name: *mut u8, cch: u32) -> i32 {
    let mut c = cch;
    enum_key(hkey, idx, name as usize, &mut c, std::ptr::null_mut(), false)
}

unsafe fn enum_value(hkey: usize, idx: u32, name: usize, cch: *mut u32, typ: *mut u32, data: *mut u8, cb: *mut u32, wide: bool) -> i32 {
    let vals = match values_of(hkey) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let Some((n, t, d)) = vals.get(idx as usize) else { return ERROR_NO_MORE_ITEMS };
    let r = out_name(n, name, cch, wide);
    if r != ERROR_SUCCESS {
        return r;
    }
    put(typ, *t);
    let d = if !wide && is_str(*t) { to_ansi(d) } else { d.clone() };
    out_data(&d, data, cb)
}
unsafe extern "win64" fn RegEnumValueW(
    hkey: usize,
    idx: u32,
    name: *mut u16,
    cch: *mut u32,
    _res: usize,
    typ: *mut u32,
    data: *mut u8,
    cb: *mut u32,
) -> i32 {
    enum_value(hkey, idx, name as usize, cch, typ, data, cb, true)
}
unsafe extern "win64" fn RegEnumValueA(
    hkey: usize,
    idx: u32,
    name: *mut u8,
    cch: *mut u32,
    _res: usize,
    typ: *mut u32,
    data: *mut u8,
    cb: *mut u32,
) -> i32 {
    enum_value(hkey, idx, name as usize, cch, typ, data, cb, false)
}

unsafe fn query_info(
    hkey: usize,
    subkeys: *mut u32,
    max_sub: *mut u32,
    values: *mut u32,
    max_name: *mut u32,
    max_data: *mut u32,
    last_write: *mut u64,
    wide: bool,
) -> i32 {
    let kids = match subkeys_of(hkey) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let vals = match values_of(hkey) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let len = |s: &str| if wide { s.encode_utf16().count() } else { s.len() } as u32;
    put(subkeys, kids.len() as u32);
    put(max_sub, kids.iter().map(|k| len(k)).max().unwrap_or(0));
    put(values, vals.len() as u32);
    put(max_name, vals.iter().map(|v| len(&v.0)).max().unwrap_or(0));
    put(max_data, vals.iter().map(|(_, t, d)| if !wide && is_str(*t) { to_ansi(d).len() } else { d.len() } as u32).max().unwrap_or(0));
    put(last_write, 0);
    ERROR_SUCCESS
}
unsafe extern "win64" fn RegQueryInfoKeyW(
    hkey: usize,
    class: *mut u16,
    cch_class: *mut u32,
    _res: usize,
    subkeys: *mut u32,
    max_sub: *mut u32,
    max_class: *mut u32,
    values: *mut u32,
    max_name: *mut u32,
    max_data: *mut u32,
    sec: *mut u32,
    lw: *mut u64,
) -> i32 {
    if !class.is_null() && !cch_class.is_null() && *cch_class > 0 {
        *class = 0;
    }
    put(cch_class, 0);
    put(max_class, 0);
    put(sec, 0);
    query_info(hkey, subkeys, max_sub, values, max_name, max_data, lw, true)
}
unsafe extern "win64" fn RegQueryInfoKeyA(
    hkey: usize,
    class: *mut u8,
    cch_class: *mut u32,
    _res: usize,
    subkeys: *mut u32,
    max_sub: *mut u32,
    max_class: *mut u32,
    values: *mut u32,
    max_name: *mut u32,
    max_data: *mut u32,
    sec: *mut u32,
    lw: *mut u64,
) -> i32 {
    if !class.is_null() && !cch_class.is_null() && *cch_class > 0 {
        *class = 0;
    }
    put(cch_class, 0);
    put(max_class, 0);
    put(sec, 0);
    query_info(hkey, subkeys, max_sub, values, max_name, max_data, lw, false)
}

/// Registry-Helfer, die shlwapi anbietet
pub fn shlwapi_exports() -> ExportTable {
    vec![("SHCopyKeyW", SHCopyKeyW as *const () as usize), ("SHCopyKeyA", SHCopyKeyA as *const () as usize)]
}
pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        RegDeleteKeyValueW,
        RegConnectRegistryW,
        RegLoadKeyW,
        RegSaveKeyW,
        RegNotifyChangeKeyValue,
        RegOpenKeyExW,
        RegOpenKeyExA,
        RegOpenKeyW,
        RegOpenKeyA,
        RegCreateKeyExW,
        RegCreateKeyTransactedW,
        RegOpenKeyTransactedW,
        RegCreateKeyExA,
        RegCreateKeyW,
        RegCreateKeyA,
        RegCloseKey,
        RegFlushKey,
        RegDeleteKeyW,
        RegDeleteKeyA,
        RegDeleteKeyExW,
        RegDeleteKeyExA,
        RegDeleteTreeW,
        RegDeleteTreeA,
        RegCopyTreeW,
        RegCopyTreeA,
        RegQueryValueExW,
        RegQueryValueExA,
        RegSetValueExW,
        RegSetValueExA,
        RegSetKeyValueW,
        RegSetKeyValueA,
        RegDeleteValueW,
        RegDeleteValueA,
        RegGetValueW,
        RegGetValueA,
        RegEnumKeyExW,
        RegEnumKeyExA,
        RegEnumKeyW,
        RegEnumKeyA,
        RegEnumValueW,
        RegEnumValueA,
        RegQueryInfoKeyW,
        RegQueryInfoKeyA,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_strings() {
        assert_eq!(norm("\\Software\\\\Foo\\"), "Software\\Foo");
        assert_eq!(join("", "A\\B"), "A\\B");
        assert_eq!(to_ansi(&utf16("Grüße")), "Grüße\0".as_bytes());
        assert_eq!(from_ansi("ä\0".as_bytes()), utf16("ä"));
        std::env::set_var("NOCTA_REG_TEST_VAR", "X");
        assert_eq!(expand("a%NOCTA_REG_TEST_VAR%b%NOPE_UNSET%c%"), "aXb%NOPE_UNSET%c%");
        assert_eq!(hex_dec(&hex_enc(&[0, 1, 0xAB])), vec![0, 1, 0xAB]);
    }

    #[test]
    fn tree_ops() {
        let mut s = Store::default();
        ensure(&mut s, "Software\\Nocta\\Sub");
        assert!(s.keys.contains_key("software"));
        assert!(s.keys.contains_key("software\\nocta\\sub"));
        assert_eq!(s.keys["software\\nocta"].name, "Software\\Nocta");
        let mut m = Store::default();
        seed(&mut m);
        assert!(m.keys.contains_key("software\\microsoft\\windows nt\\currentversion"));
    }
}
