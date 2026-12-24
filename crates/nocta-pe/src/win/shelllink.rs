//! Verknüpfungen (W7): COM-Klasse ShellLink (IShellLinkW/A, IPersistFile, IPropertyStore) und das
//! .lnk-Dateiformat nach [MS-SHLLINK].
//!
//! Desktop-Integration: Speichert ein Programm eine Verknüpfung im Startmenü oder auf dem
//! Desktop seines Windows-Profils, legt Nocta dazu einen Starter-Eintrag
//! (`$XDG_DATA_HOME/applications/nocta-win-….desktop`) an – das Programm erscheint im Starter.
//! Verschwindet die .lnk-Datei (Deinstallation), wird der Eintrag beim Ende des Windows-Programms
//! wieder entfernt.

#![allow(non_snake_case)]

use super::fs::{str_a, str_w, unix};
use super::propstore::{self, Prop};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_FAIL: i32 = 0x8000_4005u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;

pub const CLSID_SHELLLINK: [u8; 16] = guid(0x0002_1401, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IUNKNOWN: [u8; 16] = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ISHELLLINKA: [u8; 16] = guid(0x0002_14EE, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ISHELLLINKW: [u8; 16] = guid(0x0002_14F9, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IPERSIST: [u8; 16] = guid(0x0000_010C, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IPERSISTFILE: [u8; 16] = guid(0x0000_010B, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

const IID_IPROPERTYSTORE: [u8; 16] = guid(0x886D_8EEB, 0x8CF2, 0x4446, [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99]);

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> [u8; 16] {
    let a = d1.to_le_bytes();
    let b = d2.to_le_bytes();
    let c = d3.to_le_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]]
}

// ---- Daten einer Verknüpfung und .lnk-Format -----------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    /// Ziel als Windows-Pfad
    pub path: String,
    pub args: String,
    pub workdir: String,
    pub description: String,
    pub icon: String,
    pub icon_index: i32,
    pub show: i32,
    pub hotkey: u16,
    pub props: Vec<Prop>,
}

const HAS_LINK_INFO: u32 = 0x2;
const HAS_NAME: u32 = 0x4;
const HAS_RELATIVE_PATH: u32 = 0x8;
const HAS_WORKING_DIR: u32 = 0x10;
const HAS_ARGUMENTS: u32 = 0x20;
const HAS_ICON_LOCATION: u32 = 0x40;
const IS_UNICODE: u32 = 0x80;
const HAS_ID_LIST: u32 = 0x1;

fn push_str(out: &mut Vec<u8>, s: &str) {
    let w: Vec<u16> = s.encode_utf16().collect();
    out.extend_from_slice(&(w.len() as u16).to_le_bytes());
    for c in w {
        out.extend_from_slice(&c.to_le_bytes());
    }
}

/// Schreibt eine .lnk-Datei (Kopf, LinkInfo mit lokalem Pfad, Zeichenketten, Abschluss).
pub fn encode(l: &Link, target_attrs: u32, target_size: u32) -> Vec<u8> {
    let mut flags = IS_UNICODE;
    if !l.path.is_empty() {
        flags |= HAS_LINK_INFO;
    }
    let strings: [(u32, &str); 5] = [
        (HAS_NAME, &l.description),
        (HAS_RELATIVE_PATH, ""),
        (HAS_WORKING_DIR, &l.workdir),
        (HAS_ARGUMENTS, &l.args),
        (HAS_ICON_LOCATION, &l.icon),
    ];
    for (f, s) in strings {
        if !s.is_empty() {
            flags |= f;
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0x4Cu32.to_le_bytes());
    out.extend_from_slice(&CLSID_SHELLLINK);
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&target_attrs.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]); // Zeiten (unbekannt)
    out.extend_from_slice(&target_size.to_le_bytes());
    out.extend_from_slice(&l.icon_index.to_le_bytes());
    out.extend_from_slice(&(if l.show == 0 { 1 } else { l.show } as u32).to_le_bytes());
    out.extend_from_slice(&l.hotkey.to_le_bytes());
    out.extend_from_slice(&[0u8; 10]);
    if flags & HAS_LINK_INFO != 0 {
        let base = l.path.as_bytes();
        let volume_size = 0x10 + 1;
        let header = 0x1Cu32;
        let base_off = header + volume_size;
        let suffix_off = base_off + base.len() as u32 + 1;
        let size = suffix_off + 1;
        for v in [size, header, 1, header, base_off, 0, suffix_off] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        // VolumeID: Größe, DRIVE_FIXED, Seriennummer, Offset der (leeren) Bezeichnung
        for v in [volume_size, 3, 0x4E4F_4354, 0x10] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(0);
        out.extend_from_slice(base);
        out.push(0);
        out.push(0); // CommonPathSuffix
    }
    for (f, s) in strings {
        if flags & f != 0 {
            push_str(&mut out, s);
        }
    }
    out.extend(propstore::encode(&l.props));
    out.extend_from_slice(&0u32.to_le_bytes()); // TerminalBlock
    out
}

/// Liest eine .lnk-Datei (eigene und übliche Windows-Verknüpfungen mit LinkInfo).
pub fn decode(d: &[u8]) -> Option<Link> {
    let u16_at = |o: usize| d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u32_at(0)? != 0x4C || d.get(4..20)? != CLSID_SHELLLINK {
        return None;
    }
    let flags = u32_at(20)?;
    let mut l = Link { icon_index: u32_at(56)? as i32, show: u32_at(60)? as i32, hotkey: u16_at(64)?, ..Default::default() };
    let mut off = 76;
    if flags & HAS_ID_LIST != 0 {
        off += 2 + u16_at(off)? as usize;
    }
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(off)? as usize;
        let info_flags = u32_at(off + 8)?;
        if info_flags & 1 != 0 {
            let cstr = |o: usize| -> Option<String> {
                let s = d.get(o..)?;
                let n = s.iter().position(|&b| b == 0)?;
                Some(String::from_utf8_lossy(&s[..n]).into_owned())
            };
            let base = cstr(off + u32_at(off + 16)? as usize)?;
            let suffix = cstr(off + u32_at(off + 24)? as usize).unwrap_or_default();
            l.path = if suffix.is_empty() {
                base
            } else if base.ends_with('\\') {
                format!("{base}{suffix}")
            } else {
                format!("{base}\\{suffix}")
            };
        }
        off += size;
    }
    let unicode = flags & IS_UNICODE != 0;
    let mut read = |present: bool| -> Option<String> {
        if !present {
            return Some(String::new());
        }
        let n = u16_at(off)? as usize;
        off += 2;
        let s = if unicode {
            let w: Vec<u16> = (0..n).map(|i| u16_at(off + 2 * i).unwrap_or(0)).collect();
            off += 2 * n;
            String::from_utf16_lossy(&w)
        } else {
            let s = String::from_utf8_lossy(d.get(off..off + n)?).into_owned();
            off += n;
            s
        };
        Some(s)
    };
    l.description = read(flags & HAS_NAME != 0)?;
    let relative = read(flags & HAS_RELATIVE_PATH != 0)?;
    l.workdir = read(flags & HAS_WORKING_DIR != 0)?;
    l.args = read(flags & HAS_ARGUMENTS != 0)?;
    l.icon = read(flags & HAS_ICON_LOCATION != 0)?;
    l.props = propstore::decode(d.get(off..).unwrap_or_default());
    if l.path.is_empty() {
        l.path = relative;
    }
    Some(l)
}

// ---- Starter-Einträge (.desktop) ----------------------------------------------------------

fn applications_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share")).join("applications")
}

fn icons_dir() -> PathBuf {
    applications_dir().with_file_name("icons").join("nocta-win")
}

/// Liegt die Verknüpfung in einem Startmenü- oder Desktop-Ordner des Windows-Profils?
fn is_launcher_location(lnk_win: &str) -> bool {
    let l = super::sysinfo::full_path(lnk_win).to_lowercase();
    [0x02, 0x17, 0x00, 0x19, 0x0B, 0x16]
        .iter()
        .filter_map(|&c| super::shell32::csidl_path(c))
        .any(|dir| l.starts_with(&format!("{}\\", dir.to_lowercase())))
}

/// Ein Argument für die Exec-Zeile nach der Desktop-Entry-Spezifikation quoten.
fn exec_quote(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                q.push('\\');
                q.push(c);
            }
            '%' => q.push_str("%%"),
            c => q.push(c),
        }
    }
    q.push('"');
    // Im Schlüsselwert ist der Rückstrich selbst noch einmal zu maskieren
    q.replace('\\', "\\\\")
}

fn desktop_name(lnk_unix: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in lnk_unix.as_os_str().as_encoded_bytes() {
        h = (h ^ *b as u64).wrapping_mul(0x100_0000_01b3);
    }
    format!("nocta-win-{h:016x}.desktop")
}

/// Starter-Eintrag zu einer gespeicherten Verknüpfung schreiben (nur Startmenü/Desktop).
pub fn sync_desktop_entry(lnk_win: &str, l: &Link) {
    if !is_launcher_location(lnk_win) {
        return;
    }
    let (Some(lnk_unix), Some(target)) = (unix(lnk_win), unix(&l.path)) else { return };
    let name = lnk_unix.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let is_exe = l.path.to_lowercase().ends_with(".exe") || l.path.to_lowercase().ends_with(".com");
    let mut exec = Vec::new();
    // Laufwerkszuordnung der Installation mitnehmen, sonst landet das Programm woanders
    let vars: Vec<String> = std::env::vars()
        .filter(|(k, _)| k.starts_with("NOCTA_PE_DRIVE_") || k == "NOCTA_PE_REGISTRY")
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if !vars.is_empty() {
        exec.push("env".to_string());
        exec.extend(vars.iter().map(|v| exec_quote(v)));
    }
    if is_exe {
        exec.push("nocta-run".into());
        exec.push("--open".into());
        exec.push(exec_quote(&target.to_string_lossy()));
        exec.extend(super::process::split_command_line(&l.args).iter().map(|a| exec_quote(a)));
    } else {
        exec.push("xdg-open".into());
        exec.push(exec_quote(&target.to_string_lossy()));
    }
    let mut s = String::from("[Desktop Entry]\nType=Application\n");
    s += &format!("Name={}\n", name.replace('\n', " "));
    if !l.description.is_empty() {
        s += &format!("Comment={}\n", l.description.replace('\n', " "));
    }
    s += &format!("Exec={}\n", exec.join(" "));
    if let Some(wd) = (!l.workdir.is_empty()).then(|| unix(&l.workdir)).flatten() {
        s += &format!("Path={}\n", wd.to_string_lossy());
    }
    // Programmsymbol: das der Verknüpfung, sonst aus der EXE (sonst allgemeines EXE-Symbol)
    let from = |p: PathBuf| std::fs::read(p).ok().and_then(|d| crate::icon::exe_icon_png(&d));
    let named = l.icon.to_lowercase().ends_with(".exe").then(|| unix(&l.icon)).flatten();
    let icon = if is_exe { named.and_then(from).or_else(|| from(target.clone())) } else { None };
    let icon_path = icon.and_then(|png| {
        let dir = icons_dir();
        std::fs::create_dir_all(&dir).ok()?;
        let p = dir.join(desktop_name(&lnk_unix).replace(".desktop", ".png"));
        std::fs::write(&p, png).ok()?;
        Some(p)
    });
    s += &format!(
        "Icon={}\nCategories=Utility;\n",
        icon_path.map_or("application-x-ms-dos-executable".into(), |p| p.to_string_lossy().into_owned())
    );
    s += &format!("X-Nocta-Lnk={}\n", lnk_unix.to_string_lossy());
    let dir = applications_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(desktop_name(&lnk_unix)), s);
    }
}

/// Starter-Einträge entfernen, deren Verknüpfung nicht mehr existiert (Deinstallation).
pub fn sweep_desktop_entries() {
    let Ok(rd) = std::fs::read_dir(applications_dir()) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("nocta-win-") || !name.ends_with(".desktop") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        if let Some(lnk) = text.lines().find_map(|l| l.strip_prefix("X-Nocta-Lnk=")) {
            if !Path::new(lnk).exists() {
                let _ = std::fs::remove_file(e.path());
                let _ = std::fs::remove_file(icons_dir().join(name.replace(".desktop", ".png")));
            }
        }
    }
}

// ---- COM-Objekt -----------------------------------------------------------------------------

#[repr(C)]
struct ShellLink {
    vtbl_w: *const usize,
    vtbl_a: *const usize,
    vtbl_persist: *const usize,
    vtbl_props: *const usize,
    refs: AtomicU32,
    link: Link,
    cur_file: Option<String>,
    dirty: bool,
}

/// Objekt aus einem Schnittstellenzeiger (Offset des jeweiligen Tabellenzeigers abziehen).
unsafe fn obj<'a>(this: usize, iface: usize) -> &'a mut ShellLink {
    &mut *((this - iface * 8) as *mut ShellLink)
}

unsafe fn query(o: &mut ShellLink, iid: *const u8, out: *mut usize) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let base = o as *mut ShellLink as usize;
    let iid = std::slice::from_raw_parts(iid, 16);
    let p = if iid == IID_IUNKNOWN || iid == IID_ISHELLLINKW {
        base
    } else if iid == IID_ISHELLLINKA {
        base + 8
    } else if iid == IID_IPERSISTFILE || iid == IID_IPERSIST {
        base + 16
    } else if iid == IID_IPROPERTYSTORE {
        base + 24
    } else {
        crate::wow::put_ptr(out as *mut u8, 0);
        return E_NOINTERFACE;
    };
    o.refs.fetch_add(1, Ordering::SeqCst);
    crate::wow::put_ptr(out as *mut u8, p);
    S_OK
}
unsafe fn release(o: &mut ShellLink) -> u32 {
    let n = o.refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(o as *mut ShellLink));
    }
    n
}

/// Neues ShellLink-Objekt, gleich nach `iid` gefragt (CoCreateInstance).
///
/// # Safety
/// `iid` zeigt auf eine GUID, `out` auf einen beschreibbaren Zeiger.
pub unsafe fn create(iid: *const u8, out: *mut usize) -> i32 {
    let o = Box::into_raw(Box::new(ShellLink {
        vtbl_w: VTBL_W.ptr(&ARGC_LINK),
        vtbl_a: VTBL_A.ptr(&ARGC_LINK),
        vtbl_persist: VTBL_PERSIST.ptr(&ARGC_PERSIST),
        vtbl_props: VTBL_PROPS.ptr(&ARGC_PROPS),
        refs: AtomicU32::new(1),
        link: Link { show: 1, ..Default::default() },
        cur_file: None,
        dirty: false,
    }));
    let r = query(&mut *o, iid, out);
    release(&mut *o);
    r
}

unsafe fn put_w(s: &str, buf: *mut u16, cch: i32) -> i32 {
    if buf.is_null() || cch <= 0 {
        return E_INVALIDARG;
    }
    let w: Vec<u16> = s.encode_utf16().take(cch as usize - 1).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    S_OK
}
unsafe fn put_a(s: &str, buf: *mut u8, cch: i32) -> i32 {
    if buf.is_null() || cch <= 0 {
        return E_INVALIDARG;
    }
    let b = &s.as_bytes()[..s.len().min(cch as usize - 1)];
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
    *buf.add(b.len()) = 0;
    S_OK
}

// Gemeinsame Methoden für W (Schnittstelle 0) und A (Schnittstelle 1)
macro_rules! unknown {
    ($qi:ident, $add:ident, $rel:ident, $idx:expr) => {
        unsafe extern "win64" fn $qi(this: usize, iid: *const u8, out: *mut usize) -> i32 {
            query(obj(this, $idx), iid, out)
        }
        unsafe extern "win64" fn $add(this: usize) -> u32 {
            obj(this, $idx).refs.fetch_add(1, Ordering::SeqCst) + 1
        }
        unsafe extern "win64" fn $rel(this: usize) -> u32 {
            release(obj(this, $idx))
        }
    };
}
unknown!(w_qi, w_add, w_rel, 0);
unknown!(a_qi, a_add, a_rel, 1);
unknown!(p_qi, p_add, p_rel, 2);
unknown!(s_qi, s_add, s_rel, 3);

/// Zeichenkettenfelder: (Getter W, Setter W, Getter A, Setter A)
macro_rules! string_field {
    ($gw:ident, $sw:ident, $ga:ident, $sa:ident, $field:ident) => {
        unsafe extern "win64" fn $gw(this: usize, buf: *mut u16, cch: i32) -> i32 {
            put_w(&obj(this, 0).link.$field, buf, cch)
        }
        unsafe extern "win64" fn $sw(this: usize, s: *const u16) -> i32 {
            let o = obj(this, 0);
            o.link.$field = str_w(s).unwrap_or_default();
            o.dirty = true;
            S_OK
        }
        unsafe extern "win64" fn $ga(this: usize, buf: *mut u8, cch: i32) -> i32 {
            put_a(&obj(this, 1).link.$field, buf, cch)
        }
        unsafe extern "win64" fn $sa(this: usize, s: *const u8) -> i32 {
            let o = obj(this, 1);
            o.link.$field = str_a(s).unwrap_or_default();
            o.dirty = true;
            S_OK
        }
    };
}
string_field!(get_desc_w, set_desc_w, get_desc_a, set_desc_a, description);
string_field!(get_wd_w, set_wd_w, get_wd_a, set_wd_a, workdir);
string_field!(get_args_w, set_args_w, get_args_a, set_args_a, args);

/// GetPath: WIN32_FIND_DATA wird (falls gewünscht) mit Name und Attributen gefüllt.
unsafe fn get_path(o: &ShellLink, fd: *mut u8, fd_size: usize, wide: bool) {
    if fd.is_null() {
        return;
    }
    std::ptr::write_bytes(fd, 0, fd_size);
    let name = o.link.path.rsplit('\\').next().unwrap_or("").to_string();
    if let Some(m) = unix(&o.link.path).and_then(|p| std::fs::metadata(p).ok()) {
        *(fd as *mut u32) = if m.is_dir() { 0x10 } else { 0x20 };
        *(fd.add(32) as *mut u32) = m.len() as u32;
    }
    if wide {
        put_w(&name, fd.add(44) as *mut u16, 260);
    } else {
        put_a(&name, fd.add(44), 260);
    }
}
unsafe extern "win64" fn get_path_w(this: usize, buf: *mut u16, cch: i32, fd: *mut u8, _flags: u32) -> i32 {
    let o = obj(this, 0);
    get_path(o, fd, 592, true);
    put_w(&o.link.path, buf, cch);
    if o.link.path.is_empty() {
        S_FALSE
    } else {
        S_OK
    }
}
unsafe extern "win64" fn get_path_a(this: usize, buf: *mut u8, cch: i32, fd: *mut u8, _flags: u32) -> i32 {
    let o = obj(this, 1);
    get_path(o, fd, 320, false);
    put_a(&o.link.path, buf, cch);
    if o.link.path.is_empty() {
        S_FALSE
    } else {
        S_OK
    }
}
unsafe extern "win64" fn set_path_w(this: usize, s: *const u16) -> i32 {
    let o = obj(this, 0);
    o.link.path = super::sysinfo::expand_env(&str_w(s).unwrap_or_default());
    o.dirty = true;
    S_OK
}
unsafe extern "win64" fn set_path_a(this: usize, s: *const u8) -> i32 {
    let o = obj(this, 1);
    o.link.path = super::sysinfo::expand_env(&str_a(s).unwrap_or_default());
    o.dirty = true;
    S_OK
}
unsafe fn get_id_list(o: &ShellLink, out: *mut *mut u8) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let pidl = if o.link.path.is_empty() { std::ptr::null_mut() } else { super::shell32::make_pidl(&o.link.path) };
    crate::wow::put_ptr(out as *mut u8, pidl as usize);
    if o.link.path.is_empty() {
        S_FALSE
    } else {
        S_OK
    }
}
unsafe extern "win64" fn get_idl_w(this: usize, out: *mut *mut u8) -> i32 {
    get_id_list(obj(this, 0), out)
}
unsafe extern "win64" fn get_idl_a(this: usize, out: *mut *mut u8) -> i32 {
    get_id_list(obj(this, 1), out)
}
unsafe fn set_id_list(o: &mut ShellLink, pidl: *const u8) -> i32 {
    match super::shell32::pidl_path(pidl) {
        Some(p) => {
            o.link.path = p;
            o.dirty = true;
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn set_idl_w(this: usize, pidl: *const u8) -> i32 {
    set_id_list(obj(this, 0), pidl)
}
unsafe extern "win64" fn set_idl_a(this: usize, pidl: *const u8) -> i32 {
    set_id_list(obj(this, 1), pidl)
}
unsafe fn get_hotkey(o: &ShellLink, out: *mut u16) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = o.link.hotkey;
    S_OK
}
unsafe extern "win64" fn get_hk_w(this: usize, out: *mut u16) -> i32 {
    get_hotkey(obj(this, 0), out)
}
unsafe extern "win64" fn get_hk_a(this: usize, out: *mut u16) -> i32 {
    get_hotkey(obj(this, 1), out)
}
unsafe extern "win64" fn set_hk_w(this: usize, hk: u16) -> i32 {
    obj(this, 0).link.hotkey = hk;
    S_OK
}
unsafe extern "win64" fn set_hk_a(this: usize, hk: u16) -> i32 {
    obj(this, 1).link.hotkey = hk;
    S_OK
}
unsafe fn get_show(o: &ShellLink, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = o.link.show;
    S_OK
}
unsafe extern "win64" fn get_show_w(this: usize, out: *mut i32) -> i32 {
    get_show(obj(this, 0), out)
}
unsafe extern "win64" fn get_show_a(this: usize, out: *mut i32) -> i32 {
    get_show(obj(this, 1), out)
}
unsafe extern "win64" fn set_show_w(this: usize, v: i32) -> i32 {
    obj(this, 0).link.show = v;
    S_OK
}
unsafe extern "win64" fn set_show_a(this: usize, v: i32) -> i32 {
    obj(this, 1).link.show = v;
    S_OK
}
unsafe extern "win64" fn get_icon_w(this: usize, buf: *mut u16, cch: i32, idx: *mut i32) -> i32 {
    let o = obj(this, 0);
    if !idx.is_null() {
        *idx = o.link.icon_index;
    }
    put_w(&o.link.icon, buf, cch)
}
unsafe extern "win64" fn get_icon_a(this: usize, buf: *mut u8, cch: i32, idx: *mut i32) -> i32 {
    let o = obj(this, 1);
    if !idx.is_null() {
        *idx = o.link.icon_index;
    }
    put_a(&o.link.icon, buf, cch)
}
unsafe extern "win64" fn set_icon_w(this: usize, s: *const u16, idx: i32) -> i32 {
    let o = obj(this, 0);
    o.link.icon = str_w(s).unwrap_or_default();
    o.link.icon_index = idx;
    S_OK
}
unsafe extern "win64" fn set_icon_a(this: usize, s: *const u8, idx: i32) -> i32 {
    let o = obj(this, 1);
    o.link.icon = str_a(s).unwrap_or_default();
    o.link.icon_index = idx;
    S_OK
}
/// Relativer Pfad dient Windows nur als Suchhilfe für Resolve; wir lösen über den absoluten Pfad.
unsafe extern "win64" fn set_rel_w(_this: usize, _s: *const u16, _r: u32) -> i32 {
    S_OK
}
unsafe extern "win64" fn set_rel_a(_this: usize, _s: *const u8, _r: u32) -> i32 {
    S_OK
}
/// Resolve: Ziel vorhanden → S_OK, sonst Fehler (gesucht wird nicht).
unsafe fn resolve(o: &ShellLink) -> i32 {
    if unix(&o.link.path).is_some_and(|p| p.exists()) {
        S_OK
    } else {
        E_FAIL
    }
}
unsafe extern "win64" fn resolve_w(this: usize, _hwnd: usize, _flags: u32) -> i32 {
    resolve(obj(this, 0))
}
unsafe extern "win64" fn resolve_a(this: usize, _hwnd: usize, _flags: u32) -> i32 {
    resolve(obj(this, 1))
}

// IPersistFile
unsafe extern "win64" fn p_class_id(_this: usize, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    std::ptr::copy_nonoverlapping(CLSID_SHELLLINK.as_ptr(), out, 16);
    S_OK
}
unsafe extern "win64" fn p_is_dirty(this: usize) -> i32 {
    if obj(this, 2).dirty {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn p_load(this: usize, name: *const u16, _mode: u32) -> i32 {
    let o = obj(this, 2);
    let Some(win) = str_w(name) else { return E_INVALIDARG };
    let Some(p) = unix(&win) else { return E_FAIL };
    let Ok(bytes) = std::fs::read(&p) else { return 0x8007_0002u32 as i32 };
    match decode(&bytes) {
        Some(l) => {
            o.link = l;
            o.cur_file = Some(win);
            o.dirty = false;
            S_OK
        }
        None => E_FAIL,
    }
}
unsafe extern "win64" fn p_save(this: usize, name: *const u16, remember: i32) -> i32 {
    let o = obj(this, 2);
    let Some(win) = str_w(name).or_else(|| o.cur_file.clone()) else { return E_INVALIDARG };
    let Some(p) = unix(&win) else { return E_FAIL };
    let (attrs, size) = match unix(&o.link.path).and_then(|t| std::fs::metadata(t).ok()) {
        Some(m) => (if m.is_dir() { 0x10 } else { 0x20 }, m.len() as u32),
        None => (0, 0),
    };
    if let Err(e) = std::fs::write(&p, encode(&o.link, attrs, size)) {
        return (0x8007_0000u32 | super::fs::errno_to_win_pub(e.raw_os_error().unwrap_or(0))) as i32;
    }
    sync_desktop_entry(&win, &o.link);
    if remember != 0 {
        o.cur_file = Some(win);
        o.dirty = false;
    }
    S_OK
}
unsafe extern "win64" fn p_save_completed(_this: usize, _name: *const u16) -> i32 {
    S_OK
}
unsafe extern "win64" fn p_get_cur_file(this: usize, out: *mut *mut u16) -> i32 {
    let o = obj(this, 2);
    if out.is_null() {
        return E_POINTER;
    }
    let s = o.cur_file.clone().unwrap_or_default();
    let w: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let m = super::heap::malloc(w.len() * 2) as *mut u16; // Freigabe per CoTaskMemFree (= free)
    std::ptr::copy_nonoverlapping(w.as_ptr(), m, w.len());
    crate::wow::put_ptr(out as *mut u8, m as usize);
    if o.cur_file.is_some() {
        S_OK
    } else {
        S_FALSE
    }
}

// IPropertyStore
unsafe fn prop_key(key: *const u8) -> propstore::Key {
    let mut k = [0u8; 20];
    std::ptr::copy_nonoverlapping(key, k.as_mut_ptr(), 20);
    k
}
unsafe extern "win64" fn s_count(this: usize, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = obj(this, 3).link.props.len() as u32;
    S_OK
}
unsafe extern "win64" fn s_at(this: usize, i: u32, key: *mut u8) -> i32 {
    match obj(this, 3).link.props.get(i as usize) {
        Some(p) if !key.is_null() => {
            std::ptr::copy_nonoverlapping(p.key.as_ptr(), key, 20);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}
/// Eine nicht gesetzte Eigenschaft ist kein Fehler, sondern VT_EMPTY
unsafe extern "win64" fn s_get(this: usize, key: *const u8, v: *mut u8) -> i32 {
    if key.is_null() || v.is_null() {
        return E_POINTER;
    }
    let k = prop_key(key);
    propstore::write(obj(this, 3).link.props.iter().find(|p| p.key == k), v);
    S_OK
}
unsafe extern "win64" fn s_set(this: usize, key: *const u8, v: *const u8) -> i32 {
    if key.is_null() || v.is_null() {
        return E_POINTER;
    }
    let Some(p) = propstore::read(prop_key(key), v) else {
        eprintln!("nocta-pe: Verknüpfung: Eigenschaft mit Typ {} wird nicht unterstützt", (v as *const u16).read_unaligned());
        return E_INVALIDARG;
    };
    let o = obj(this, 3);
    propstore::set(&mut o.link.props, p);
    o.dirty = true;
    S_OK
}
/// Auf die Platte kommt alles mit IPersistFile::Save
unsafe extern "win64" fn s_commit(_this: usize) -> i32 {
    S_OK
}

/// Funktionszeigertabelle; nur lesend benutzt, daher zwischen Threads teilbar.
struct Vtbl<const N: usize>([*const (); N]);
// SAFETY: unveränderliche Tabelle von Funktionsadressen.
unsafe impl<const N: usize> Sync for Vtbl<N> {}
impl<const N: usize> Vtbl<N> {
    /// Tabelle, wie das Programm sie sieht: in 32-Bit-Programmen Sprungstellen (D-030);
    /// `argc` = Argumente je Methode inklusive `this`.
    fn ptr(&self, argc: &[u8; N]) -> *const usize {
        if crate::wow::active() {
            return crate::wow::com_vtable(&self.0, argc) as *const usize;
        }
        self.0.as_ptr() as *const usize
    }
}
macro_rules! vt {
    ($($f:expr),* $(,)?) => { Vtbl([$($f as *const ()),*]) };
}
// Reihenfolge laut shobjidl.h: IUnknown, GetPath, GetIDList, SetIDList, GetDescription,
// SetDescription, GetWorkingDirectory, SetWorkingDirectory, GetArguments, SetArguments,
// GetHotkey, SetHotkey, GetShowCmd, SetShowCmd, GetIconLocation, SetIconLocation,
// SetRelativePath, Resolve, SetPath.
static VTBL_W: Vtbl<21> = vt![
    w_qi, w_add, w_rel, get_path_w, get_idl_w, set_idl_w, get_desc_w, set_desc_w, get_wd_w, set_wd_w, get_args_w, set_args_w, get_hk_w,
    set_hk_w, get_show_w, set_show_w, get_icon_w, set_icon_w, set_rel_w, resolve_w, set_path_w,
];
static VTBL_A: Vtbl<21> = vt![
    a_qi, a_add, a_rel, get_path_a, get_idl_a, set_idl_a, get_desc_a, set_desc_a, get_wd_a, set_wd_a, get_args_a, set_args_a, get_hk_a,
    set_hk_a, get_show_a, set_show_a, get_icon_a, set_icon_a, set_rel_a, resolve_a, set_path_a,
];
// IPersistFile: IUnknown, GetClassID (IPersist), IsDirty, Load, Save, SaveCompleted, GetCurFile
/// Argumente je Methode (mit `this`) für die 32-Bit-Tabellen, laut shobjidl.h/objidl.h
const ARGC_LINK: [u8; 21] = [3, 1, 1, 5, 2, 2, 3, 2, 3, 2, 3, 2, 2, 2, 2, 2, 4, 3, 3, 3, 2];
const ARGC_PERSIST: [u8; 9] = [3, 1, 1, 2, 1, 3, 3, 2, 2];
static VTBL_PERSIST: Vtbl<9> = vt![p_qi, p_add, p_rel, p_class_id, p_is_dirty, p_load, p_save, p_save_completed, p_get_cur_file];
// IPropertyStore: IUnknown, GetCount, GetAt, GetValue, SetValue, Commit (propsys.h)
const ARGC_PROPS: [u8; 8] = [3, 1, 1, 2, 3, 3, 3, 1];
static VTBL_PROPS: Vtbl<8> = vt![s_qi, s_add, s_rel, s_count, s_at, s_get, s_set, s_commit];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lnk_roundtrip() {
        let l = Link {
            path: "C:\\Program Files\\Test\\prog.exe".into(),
            args: "--a \"b c\"".into(),
            workdir: "C:\\Program Files\\Test".into(),
            description: "Grüße".into(),
            icon: "C:\\Program Files\\Test\\prog.exe".into(),
            icon_index: 2,
            show: 1,
            hotkey: 0,
            props: Vec::new(),
        };
        let d = encode(&l, 0x20, 1234);
        assert_eq!(&d[..4], &[0x4C, 0, 0, 0]);
        assert_eq!(decode(&d), Some(l));
    }

    #[test]
    fn exec_quoting() {
        assert_eq!(exec_quote("a b"), "\"a b\"");
        assert_eq!(exec_quote("x\"y$z%"), "\"x\\\\\"y\\\\$z%%\"");
    }
}
