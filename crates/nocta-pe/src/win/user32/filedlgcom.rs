//! Datei-Dialoge als COM-Objekte (CLSID_FileOpenDialog, CLSID_FileSaveDialog) mit IFileDialog,
//! IFileOpenDialog/IFileSaveDialog, IFileDialogCustomize und IOleWindow, dazu Shell-Elemente für
//! Dateisystempfade (IShellItem, IShellItemArray, IEnumShellItems) und
//! SHCreateItemFromParsingName. Schnittstellen und Methodenreihenfolge laut shobjidl.h, Verhalten
//! nach der Microsoft-Doku.
//!
//! Angezeigt wird der eigene Datei-Dialog aus filedlg.rs (bzw. bei FOS_PICKFOLDERS die
//! Ordnerauswahl). IFileDialogEvents bekommt OnTypeChange, OnFolderChanging und OnFolderChange
//! beim Öffnen und beim Wechseln, OnFileOk vor dem Schließen (S_FALSE hält den Dialog offen).
//! Grenzen (KI-PE-027): Zusatz-Steuerelemente aus IFileDialogCustomize werden gespeichert und
//! abgefragt, aber nicht angezeigt; OnSelectionChange, OnShareViolation und OnOverwrite kommen
//! nicht; AddPlace, SetFilter, SetClientGuid wirken nicht; keine Eigenschaftsspeicher.

#![allow(non_snake_case)]

use super::controls::IDCANCEL;
use super::filedlg::{self, Event, Request};
use super::*;
use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const E_FAIL: i32 = 0x8000_4005u32 as i32;
const E_UNEXPECTED: i32 = 0x8000_FFFFu32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
/// HRESULT_FROM_WIN32(ERROR_CANCELLED)
const HR_CANCELLED: i32 = 0x8007_04C7u32 as i32;
/// HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
const HR_FILE_NOT_FOUND: i32 = 0x8007_0002u32 as i32;
const MK_E_NOOBJECT: i32 = 0x8004_01E5u32 as i32;

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> [u8; 16] {
    let a = d1.to_le_bytes();
    let b = d2.to_le_bytes();
    let c = d3.to_le_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]]
}

pub const CLSID_FILEOPENDIALOG: [u8; 16] = guid(0xdc1c_5a9c, 0xe88a, 0x4dde, [0xa5, 0xa1, 0x60, 0xf8, 0x2a, 0x20, 0xae, 0xf7]);
pub const CLSID_FILESAVEDIALOG: [u8; 16] = guid(0xc0b4_e2f3, 0xba21, 0x4773, [0x8d, 0xba, 0x33, 0x5e, 0xc9, 0x46, 0xeb, 0x8b]);
const IID_IUNKNOWN: [u8; 16] = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IOLEWINDOW: [u8; 16] = guid(0x0000_0114, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IMODALWINDOW: [u8; 16] = guid(0xb4db_1657, 0x70d7, 0x485e, [0x8e, 0x3e, 0x6f, 0xcb, 0x5a, 0x5c, 0x18, 0x02]);
const IID_IFILEDIALOG: [u8; 16] = guid(0x42f8_5136, 0xdb7e, 0x439c, [0x85, 0xf1, 0xe4, 0x07, 0x5d, 0x13, 0x5f, 0xc8]);
const IID_IFILEOPENDIALOG: [u8; 16] = guid(0xd57c_7288, 0xd4ad, 0x4768, [0xbe, 0x02, 0x9d, 0x96, 0x95, 0x32, 0xd9, 0x60]);
const IID_IFILESAVEDIALOG: [u8; 16] = guid(0x84bc_cd23, 0x5fde, 0x4cdb, [0xae, 0xa4, 0xaf, 0x64, 0xb8, 0x3d, 0x78, 0xab]);
const IID_IFILEDIALOGCUSTOMIZE: [u8; 16] = guid(0xe6fd_d21a, 0x163f, 0x4975, [0x9c, 0x8c, 0xa6, 0x9f, 0x1b, 0xa3, 0x70, 0x34]);
const IID_ISHELLITEM: [u8; 16] = guid(0x4382_6d1e, 0xe718, 0x42ee, [0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe]);
const IID_ISHELLITEMARRAY: [u8; 16] = guid(0xb63e_a76d, 0x1f85, 0x456f, [0xa1, 0x9c, 0x48, 0x15, 0x9e, 0xfa, 0x85, 0x8b]);
const IID_IENUMSHELLITEMS: [u8; 16] = guid(0x7062_9033, 0xe363, 0x4a28, [0xa5, 0x67, 0x0d, 0xb7, 0x80, 0x06, 0xe6, 0xd7]);

// FOS_* (shobjidl.h)
const FOS_OVERWRITEPROMPT: u32 = 0x2;
const FOS_NOCHANGEDIR: u32 = 0x8;
const FOS_PICKFOLDERS: u32 = 0x20;
const FOS_NOVALIDATE: u32 = 0x100;
const FOS_ALLOWMULTISELECT: u32 = 0x200;
const FOS_PATHMUSTEXIST: u32 = 0x800;
const FOS_FILEMUSTEXIST: u32 = 0x1000;
const FOS_CREATEPROMPT: u32 = 0x2000;
const FOS_NOREADONLYRETURN: u32 = 0x8000;

// SIGDN (shobjidl.h)
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;
const SIGDN_URL: u32 = 0x8006_8000;
const SIGDN_DESKTOPABSOLUTEPARSING: u32 = 0x8002_8000;
const SIGDN_DESKTOPABSOLUTEEDITING: u32 = 0x8004_c000;

// SFGAO (shobjidl.h)
const SFGAO_STREAM: u32 = 0x0040_0000;
const SFGAO_FILESYSANCESTOR: u32 = 0x1000_0000;
const SFGAO_FOLDER: u32 = 0x2000_0000;
const SFGAO_FILESYSTEM: u32 = 0x4000_0000;

/// Zeichenkette mit CoTaskMemAlloc (der Aufrufer gibt sie mit CoTaskMemFree frei)
unsafe fn co_str(s: &str) -> usize {
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let p = super::super::heap::malloc(w.len() * 2) as *mut u16;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
    }
    p as usize
}
unsafe fn arg_str(p: usize) -> Option<String> {
    super::super::fs::str_w(p as *const u16)
}
unsafe fn out_ptr(out: usize, v: usize) {
    wow::put_ptr(out as *mut u8, v);
}
fn id_of(iid: usize) -> [u8; 16] {
    let mut g = [0u8; 16];
    if iid != 0 {
        // SAFETY: iid zeigt laut Vertrag auf eine GUID
        unsafe { std::ptr::copy_nonoverlapping(iid as *const u8, g.as_mut_ptr(), 16) };
    }
    g
}
fn unix_meta(win: &str) -> Option<std::fs::Metadata> {
    super::super::paths::to_unix(win).ok().and_then(|p| std::fs::metadata(p).ok())
}
/// Übergeordneter Windows-Pfad; None für ein Laufwerk („C:\“)
fn parent_of(path: &str) -> Option<String> {
    let t = path.trim_end_matches('\\');
    if t.len() <= 2 {
        return None;
    }
    let i = t.rfind('\\')?;
    Some(if i <= 2 { format!("{}\\", &t[..2]) } else { t[..i].to_string() })
}
fn leaf(path: &str) -> String {
    let t = path.trim_end_matches('\\');
    t.rsplit('\\').next().unwrap_or(t).to_string()
}

/// Funktionszeigertabelle (in 32-Bit-Programmen Sprungstellen, D-030)
struct Vtbl<const N: usize>([*const (); N]);
// SAFETY: unveränderliche Tabelle von Funktionsadressen
unsafe impl<const N: usize> Sync for Vtbl<N> {}
impl<const N: usize> Vtbl<N> {
    fn ptr(&self, argc: &[u8; N]) -> *const usize {
        if wow::active() {
            return wow::com_vtable(&self.0, argc) as *const usize;
        }
        self.0.as_ptr() as *const usize
    }
}
macro_rules! vt {
    ($($f:expr),* $(,)?) => { Vtbl([$($f as *const ()),*]) };
}

// ---- IShellItem --------------------------------------------------------------------------------

#[repr(C)]
struct Item {
    vtbl: *const usize,
    refs: AtomicU32,
    path: String,
}

fn item_vtbl() -> *const usize {
    ITEM_VT.ptr(&ITEM_ARGC)
}

/// Neues Shell-Element für einen Windows-Pfad (Referenzzähler 1)
fn new_item(path: String) -> usize {
    Box::into_raw(Box::new(Item { vtbl: item_vtbl(), refs: AtomicU32::new(1), path })) as usize
}

/// Pfad eines Shell-Elements – eigener oder fremder (über GetDisplayName(SIGDN_FILESYSPATH))
unsafe fn item_path(p: usize) -> Option<String> {
    if p == 0 {
        return None;
    }
    if wow::get_ptr(p as *const u8) == item_vtbl() as usize {
        return Some((*(p as *const Item)).path.clone());
    }
    let vt = wow::get_ptr(p as *const u8);
    let f = wow::get_ptr((vt + 5 * wow::ptr_size()) as *const u8);
    let mut out = [0usize; 1];
    let hr = wow::call_app(f, &[p, SIGDN_FILESYSPATH as usize, out.as_mut_ptr() as usize]) as i32;
    let s = wow::get_ptr(out.as_ptr() as *const u8);
    if hr < 0 || s == 0 {
        return None;
    }
    let r = arg_str(s);
    super::super::heap::free(s as *mut u8);
    r
}

unsafe extern "win64" fn it_qi(this: usize, iid: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let id = id_of(iid);
    if id == IID_IUNKNOWN || id == IID_ISHELLITEM {
        it_add(this);
        out_ptr(out, this);
        S_OK
    } else {
        out_ptr(out, 0);
        E_NOINTERFACE
    }
}
unsafe extern "win64" fn it_add(this: usize) -> u32 {
    (*(this as *const Item)).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn it_rel(this: usize) -> u32 {
    let n = (*(this as *const Item)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(this as *mut Item));
    }
    n
}
unsafe extern "win64" fn it_bind(_this: usize, _bc: usize, _bhid: usize, _iid: usize, out: usize) -> i32 {
    if out != 0 {
        out_ptr(out, 0);
    }
    E_NOTIMPL
}
unsafe extern "win64" fn it_parent(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    match parent_of(&(*(this as *const Item)).path) {
        Some(p) => {
            out_ptr(out, new_item(p));
            S_OK
        }
        None => {
            out_ptr(out, 0);
            MK_E_NOOBJECT
        }
    }
}
unsafe extern "win64" fn it_name(this: usize, sigdn: u32, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let path = &(*(this as *const Item)).path;
    let s = match sigdn {
        SIGDN_FILESYSPATH | SIGDN_DESKTOPABSOLUTEPARSING | SIGDN_DESKTOPABSOLUTEEDITING => path.clone(),
        SIGDN_URL => format!("file:///{}", path.replace('\\', "/")),
        _ => leaf(path),
    };
    out_ptr(out, co_str(&s));
    S_OK
}
fn attrs_of(path: &str) -> u32 {
    match unix_meta(path) {
        Some(m) if m.is_dir() => SFGAO_FOLDER | SFGAO_FILESYSTEM | SFGAO_FILESYSANCESTOR,
        Some(_) => SFGAO_FILESYSTEM | SFGAO_STREAM,
        None => SFGAO_FILESYSTEM,
    }
}
unsafe extern "win64" fn it_attrs(this: usize, mask: u32, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let a = attrs_of(&(*(this as *const Item)).path) & mask;
    *(out as *mut u32) = a;
    if a == mask {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn it_compare(this: usize, other: usize, _hint: u32, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let a = (*(this as *const Item)).path.to_lowercase();
    let Some(b) = item_path(other).map(|s| s.to_lowercase()) else { return E_INVALIDARG };
    let o = match a.cmp(&b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    *(out as *mut i32) = o;
    if o == 0 {
        S_OK
    } else {
        S_FALSE
    }
}
// QueryInterface, AddRef, Release, BindToHandler, GetParent, GetDisplayName, GetAttributes, Compare
static ITEM_VT: Vtbl<8> = vt![it_qi, it_add, it_rel, it_bind, it_parent, it_name, it_attrs, it_compare];
const ITEM_ARGC: [u8; 8] = [3, 1, 1, 5, 2, 3, 3, 4];

/// SHCreateItemFromParsingName: Shell-Element für einen vorhandenen Dateisystempfad
unsafe extern "win64" fn SHCreateItemFromParsingName(path: usize, _bc: usize, iid: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    out_ptr(out, 0);
    let Some(p) = arg_str(path) else { return E_INVALIDARG };
    item_for(p.replace('/', "\\"), iid, out)
}
/// SHCreateItemFromIDList: dasselbe für eine ITEMIDLIST
unsafe extern "win64" fn SHCreateItemFromIDList(pidl: *const u8, iid: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    out_ptr(out, 0);
    match crate::win::shell32::pidl_path(pidl) {
        Some(p) => item_for(p, iid, out),
        None => E_INVALIDARG,
    }
}
pub(crate) unsafe fn item_for(p: String, iid: usize, out: usize) -> i32 {
    if unix_meta(&p).is_none() {
        return HR_FILE_NOT_FOUND;
    }
    let it = new_item(p);
    let r = it_qi(it, iid, out);
    it_rel(it);
    r
}

// ---- IShellItemArray / IEnumShellItems -----------------------------------------------------------

#[repr(C)]
struct Items {
    vtbl: *const usize,
    refs: AtomicU32,
    paths: Vec<String>,
    /// nur für IEnumShellItems
    pos: usize,
}
fn new_items(paths: Vec<String>, en: bool) -> usize {
    let vtbl = if en { ENUM_VT.ptr(&ENUM_ARGC) } else { ARRAY_VT.ptr(&ARRAY_ARGC) };
    Box::into_raw(Box::new(Items { vtbl, refs: AtomicU32::new(1), paths, pos: 0 })) as usize
}
unsafe fn items<'a>(this: usize) -> &'a mut Items {
    &mut *(this as *mut Items)
}
unsafe extern "win64" fn ia_qi(this: usize, iid: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let id = id_of(iid);
    let en = wow::get_ptr(this as *const u8) == ENUM_VT.ptr(&ENUM_ARGC) as usize;
    if id == IID_IUNKNOWN || (!en && id == IID_ISHELLITEMARRAY) || (en && id == IID_IENUMSHELLITEMS) {
        ia_add(this);
        out_ptr(out, this);
        S_OK
    } else {
        out_ptr(out, 0);
        E_NOINTERFACE
    }
}
unsafe extern "win64" fn ia_add(this: usize) -> u32 {
    items(this).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn ia_rel(this: usize) -> u32 {
    let n = items(this).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(this as *mut Items));
    }
    n
}
unsafe extern "win64" fn ia_bind(_this: usize, _bc: usize, _bhid: usize, _iid: usize, out: usize) -> i32 {
    if out != 0 {
        out_ptr(out, 0);
    }
    E_NOTIMPL
}
unsafe extern "win64" fn ia_store(_this: usize, _flags: u32, _iid: usize, out: usize) -> i32 {
    if out != 0 {
        out_ptr(out, 0);
    }
    E_NOTIMPL
}
unsafe extern "win64" fn ia_attrs(this: usize, flags: u32, mask: u32, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    // SIATTRIBFLAGS_AND 1, _OR 2 (_APPCOMPAT 3 wie AND)
    let v: Vec<u32> = items(this).paths.iter().map(|p| attrs_of(p) & mask).collect();
    let a = if flags == 2 { v.iter().fold(0, |a, b| a | b) } else { v.iter().fold(mask, |a, b| a & b) };
    *(out as *mut u32) = a;
    if a == mask {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn ia_count(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    *(out as *mut u32) = items(this).paths.len() as u32;
    S_OK
}
unsafe extern "win64" fn ia_at(this: usize, i: u32, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    match items(this).paths.get(i as usize) {
        Some(p) => {
            out_ptr(out, new_item(p.clone()));
            S_OK
        }
        None => {
            out_ptr(out, 0);
            E_INVALIDARG
        }
    }
}
unsafe extern "win64" fn ia_enum(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    out_ptr(out, new_items(items(this).paths.clone(), true));
    S_OK
}
// QueryInterface, AddRef, Release, BindToHandler, GetPropertyStore, GetPropertyDescriptionList,
// GetAttributes, GetCount, GetItemAt, EnumItems
static ARRAY_VT: Vtbl<10> = vt![ia_qi, ia_add, ia_rel, ia_bind, ia_store, ia_store, ia_attrs, ia_count, ia_at, ia_enum];
const ARRAY_ARGC: [u8; 10] = [3, 1, 1, 5, 4, 4, 4, 2, 3, 2];

unsafe extern "win64" fn en_next(this: usize, n: u32, out: usize, fetched: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let e = items(this);
    let mut k = 0;
    while k < n as usize && e.pos < e.paths.len() {
        out_ptr(out + k * wow::ptr_size(), new_item(e.paths[e.pos].clone()));
        e.pos += 1;
        k += 1;
    }
    if fetched != 0 {
        *(fetched as *mut u32) = k as u32;
    }
    if k == n as usize {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn en_skip(this: usize, n: u32) -> i32 {
    let e = items(this);
    let left = e.paths.len() - e.pos;
    e.pos += (n as usize).min(left);
    if n as usize <= left {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn en_reset(this: usize) -> i32 {
    items(this).pos = 0;
    S_OK
}
unsafe extern "win64" fn en_clone(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let c = new_items(items(this).paths.clone(), true);
    items(c).pos = items(this).pos;
    out_ptr(out, c);
    S_OK
}
// QueryInterface, AddRef, Release, Next, Skip, Reset, Clone
static ENUM_VT: Vtbl<7> = vt![ia_qi, ia_add, ia_rel, en_next, en_skip, en_reset, en_clone];
const ENUM_ARGC: [u8; 7] = [3, 1, 1, 4, 2, 1, 2];

// ---- Datei-Dialog --------------------------------------------------------------------------------

/// Zusatz-Steuerelement aus IFileDialogCustomize (nur gespeichert, KI-PE-027)
struct Ctl {
    id: u32,
    label: String,
    state: u32,
    checked: bool,
    text: String,
    /// (Kennung, Text, Zustand)
    items: Vec<(u32, String, u32)>,
    selected: Option<u32>,
}

#[repr(C)]
struct Dlg {
    vtbl: *const usize,
    vtbl_custom: *const usize,
    vtbl_ole: *const usize,
    refs: AtomicU32,
    save: bool,
    filters: Vec<(String, String)>,
    /// ab 1 wie bei IFileDialog
    type_index: u32,
    options: u32,
    default_folder: Option<String>,
    folder: Option<String>,
    file_name: String,
    title: Option<String>,
    ok_label: Option<String>,
    def_ext: Option<String>,
    results: Vec<String>,
    /// (Cookie, IFileDialogEvents des Programms)
    events: Vec<(u32, usize)>,
    next_cookie: u32,
    controls: Vec<Ctl>,
    /// Dialogfenster während Show
    hwnd: usize,
    close_hr: Option<i32>,
}

/// Objekt aus einem Schnittstellenzeiger (Offset des Tabellenzeigers abziehen)
unsafe fn dlg<'a>(this: usize, iface: usize) -> &'a mut Dlg {
    &mut *((this - iface * 8) as *mut Dlg)
}

/// Neues Datei-Dialog-Objekt für CoCreateInstance; None, wenn die Klasse keine Datei-Dialog-Klasse ist
///
/// # Safety
/// `clsid`/`iid` zeigen auf GUIDs, `out` auf einen beschreibbaren Zeiger.
pub unsafe fn create(clsid: &[u8], iid: *const u8, out: *mut usize) -> Option<i32> {
    let save = if clsid == CLSID_FILESAVEDIALOG {
        true
    } else if clsid == CLSID_FILEOPENDIALOG {
        false
    } else {
        return None;
    };
    let vtbl = if save { SAVE_VT.ptr(&SAVE_ARGC) } else { OPEN_VT.ptr(&OPEN_ARGC) };
    // Voreinstellungen laut Doku zu IFileDialog::GetOptions
    let options = if save {
        FOS_OVERWRITEPROMPT | FOS_NOREADONLYRETURN | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR
    } else {
        FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR
    };
    let o = Box::into_raw(Box::new(Dlg {
        vtbl,
        vtbl_custom: CUSTOM_VT.ptr(&CUSTOM_ARGC),
        vtbl_ole: OLE_VT.ptr(&OLE_ARGC),
        refs: AtomicU32::new(1),
        save,
        filters: Vec::new(),
        type_index: 1,
        options,
        default_folder: None,
        folder: None,
        file_name: String::new(),
        title: None,
        ok_label: None,
        def_ext: None,
        results: Vec::new(),
        events: Vec::new(),
        next_cookie: 1,
        controls: Vec::new(),
        hwnd: 0,
        close_hr: None,
    })) as usize;
    let r = query(o, iid as usize, out as usize);
    release(o);
    Some(r)
}

unsafe fn query(base: usize, iid: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let d = dlg(base, 0);
    let id = id_of(iid);
    let p = if id == IID_IUNKNOWN
        || id == IID_IMODALWINDOW
        || id == IID_IFILEDIALOG
        || (d.save && id == IID_IFILESAVEDIALOG)
        || (!d.save && id == IID_IFILEOPENDIALOG)
    {
        base
    } else if id == IID_IFILEDIALOGCUSTOMIZE {
        base + 8
    } else if id == IID_IOLEWINDOW {
        base + 16
    } else {
        out_ptr(out, 0);
        return E_NOINTERFACE;
    };
    d.refs.fetch_add(1, Ordering::SeqCst);
    out_ptr(out, p);
    S_OK
}
unsafe fn release(base: usize) -> u32 {
    let d = dlg(base, 0);
    let n = d.refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        let ev: Vec<usize> = d.events.drain(..).map(|e| e.1).collect();
        for e in ev {
            app_release(e);
        }
        drop(Box::from_raw(base as *mut Dlg));
    }
    n
}

/// Methode `i` eines COM-Objekts des Programms aufrufen
unsafe fn app_call(obj: usize, i: usize, args: &[usize]) -> i32 {
    let vt = wow::get_ptr(obj as *const u8);
    let f = wow::get_ptr((vt + i * wow::ptr_size()) as *const u8);
    let mut a = vec![obj];
    a.extend_from_slice(args);
    wow::call_app(f, &a) as i32
}
unsafe fn app_release(obj: usize) {
    app_call(obj, 2, &[]);
}

// IFileDialogEvents: 3 OnFileOk, 4 OnFolderChanging, 5 OnFolderChange, 6 OnSelectionChange,
// 7 OnShareViolation, 8 OnTypeChange, 9 OnOverwrite
fn notify(base: usize, i: usize, item: Option<&str>) -> Vec<i32> {
    // SAFETY: base ist ein lebendes Dlg-Objekt (Show hält eine Referenz)
    let ev: Vec<usize> = unsafe { dlg(base, 0).events.iter().map(|e| e.1).collect() };
    ev.into_iter()
        .map(|e| {
            // SAFETY: e ist ein mit Advise übergebenes IFileDialogEvents des Programms
            unsafe {
                match item {
                    Some(p) => {
                        let it = new_item(p.to_string());
                        let r = app_call(e, i, &[base, it]);
                        it_rel(it);
                        r
                    }
                    None => app_call(e, i, &[base]),
                }
            }
        })
        .collect()
}

/// Ohne Vorgabe des Programms beginnt der Dialog wie unter Windows bei den Dokumenten
fn start_dir(d: &Dlg) -> String {
    let documents = || super::super::shell32::csidl_path(0x05).unwrap_or_else(super::super::paths::current_dir_windows);
    d.folder.clone().or_else(|| d.default_folder.clone()).unwrap_or_else(documents)
}

unsafe extern "win64" fn fd_qi(this: usize, iid: usize, out: usize) -> i32 {
    query(this, iid, out)
}
unsafe extern "win64" fn fd_add(this: usize) -> u32 {
    dlg(this, 0).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn fd_rel(this: usize) -> u32 {
    release(this)
}

unsafe extern "win64" fn fd_show(this: usize, owner: usize) -> i32 {
    let base = this;
    if dlg(base, 0).hwnd != 0 {
        return E_UNEXPECTED;
    }
    fd_add(base); // Events dürfen das Objekt während des Dialogs nicht freigeben
    let r = show_inner(base, owner);
    release(base);
    r
}

unsafe fn show_inner(base: usize, owner: usize) -> i32 {
    let d = dlg(base, 0);
    d.close_hr = None;
    d.results.clear();
    let title = d.title.clone();
    if d.options & FOS_PICKFOLDERS != 0 {
        let start = start_dir(d);
        let t = title.unwrap_or_else(|| nocta_i18n::pick("Ordner auswählen", "Select Folder").into());
        return match super::folderdlg::pick(owner, start, &t, 0, 0) {
            Some(p) => {
                let d = dlg(base, 0);
                d.folder = parent_of(&p);
                d.file_name = leaf(&p);
                d.results = vec![p];
                S_OK
            }
            None => HR_CANCELLED,
        };
    }
    let flags = d.options
        & (FOS_OVERWRITEPROMPT | FOS_NOVALIDATE | FOS_ALLOWMULTISELECT | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST | FOS_CREATEPROMPT);
    // FOS_FILEMUSTEXIST gilt nur beim Öffnen (Voreinstellung dort); der Speichern-Dialog legt
    // neue Dateien an
    let flags = if d.save { flags & !FOS_FILEMUSTEXIST } else { flags };
    let events: filedlg::Events = Box::new(move |ev| on_event(base, ev));
    let req = Request {
        save: d.save,
        flags,
        owner,
        dir: start_dir(d),
        name: d.file_name.clone(),
        filters: d.filters.clone(),
        filter: d.type_index.saturating_sub(1) as usize,
        def_ext: d.def_ext.clone(),
        title: title.unwrap_or_else(|| {
            if d.save {
                nocta_i18n::pick("Speichern unter", "Save As").into()
            } else {
                nocta_i18n::pick("Öffnen", "Open").into()
            }
        }),
        ok_label: d.ok_label.clone(),
        events: Some(events),
    };
    let cwd = std::env::current_dir().ok();
    let r = filedlg::show(req);
    let d = dlg(base, 0);
    d.hwnd = 0;
    if d.options & FOS_NOCHANGEDIR != 0 {
        if let Some(c) = cwd {
            let _ = std::env::set_current_dir(c);
        }
    }
    if let Some(hr) = d.close_hr.take() {
        return hr;
    }
    match r {
        Err(_) => E_FAIL,
        Ok(None) => HR_CANCELLED,
        Ok(Some(_)) => S_OK,
    }
}

/// Ereignisse des angezeigten Dialogs an das Objekt und an IFileDialogEvents weitergeben
fn on_event(base: usize, ev: Event) -> bool {
    // SAFETY: base lebt während Show (fd_show hält eine Referenz)
    let d = unsafe { dlg(base, 0) };
    match ev {
        Event::Init(h) => {
            d.hwnd = h;
            notify(base, 8, None); // OnTypeChange
            let dir = start_dir(d);
            notify(base, 4, Some(&dir)); // OnFolderChanging
            notify(base, 5, None); // OnFolderChange
            true
        }
        Event::Folder(dir) => {
            notify(base, 4, Some(dir));
            // SAFETY: wie oben
            unsafe { dlg(base, 0).folder = Some(dir.to_string()) };
            notify(base, 5, None);
            true
        }
        Event::Type(i) => {
            d.type_index = i as u32 + 1;
            notify(base, 8, None);
            true
        }
        Event::Ok(path, i) => {
            d.type_index = i as u32 + 1;
            d.results = vec![path.to_string()];
            d.folder = parent_of(path);
            d.file_name = leaf(path);
            // Doku: S_FALSE (oder ein Fehler) von OnFileOk hält den Dialog offen
            let ok = notify(base, 3, None).iter().all(|&hr| hr == S_OK);
            if !ok {
                // SAFETY: wie oben
                unsafe { dlg(base, 0).results.clear() };
            }
            ok
        }
    }
}

unsafe extern "win64" fn fd_set_types(this: usize, n: u32, spec: usize) -> i32 {
    let d = dlg(this, 0);
    if d.hwnd != 0 || !d.filters.is_empty() {
        return E_UNEXPECTED; // laut Doku nur einmal und vor Show
    }
    if spec == 0 && n > 0 {
        return E_INVALIDARG;
    }
    let ps = wow::ptr_size();
    for k in 0..n as usize {
        let e = spec + k * 2 * ps;
        let name = arg_str(wow::get_ptr(e as *const u8)).unwrap_or_default();
        let pat = arg_str(wow::get_ptr((e + ps) as *const u8)).unwrap_or_default();
        d.filters.push((name, pat));
    }
    S_OK
}
unsafe extern "win64" fn fd_set_type_index(this: usize, i: u32) -> i32 {
    dlg(this, 0).type_index = i.max(1);
    S_OK
}
unsafe extern "win64" fn fd_get_type_index(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    *(out as *mut u32) = dlg(this, 0).type_index;
    S_OK
}
unsafe extern "win64" fn fd_advise(this: usize, ev: usize, cookie: usize) -> i32 {
    if ev == 0 || cookie == 0 {
        return E_INVALIDARG;
    }
    app_call(ev, 1, &[]); // AddRef
    let d = dlg(this, 0);
    let c = d.next_cookie;
    d.next_cookie += 1;
    d.events.push((c, ev));
    *(cookie as *mut u32) = c;
    S_OK
}
unsafe extern "win64" fn fd_unadvise(this: usize, cookie: u32) -> i32 {
    let d = dlg(this, 0);
    match d.events.iter().position(|e| e.0 == cookie) {
        Some(i) => {
            let e = d.events.remove(i).1;
            app_release(e);
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn fd_set_options(this: usize, fos: u32) -> i32 {
    dlg(this, 0).options = fos;
    S_OK
}
unsafe extern "win64" fn fd_get_options(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    *(out as *mut u32) = dlg(this, 0).options;
    S_OK
}
unsafe extern "win64" fn fd_set_default_folder(this: usize, item: usize) -> i32 {
    let Some(p) = item_path(item) else { return E_INVALIDARG };
    dlg(this, 0).default_folder = Some(p);
    S_OK
}
unsafe extern "win64" fn fd_set_folder(this: usize, item: usize) -> i32 {
    let Some(p) = item_path(item) else { return E_INVALIDARG };
    let d = dlg(this, 0);
    d.folder = Some(p.clone());
    if d.hwnd != 0 {
        filedlg::set_dialog_dir(d.hwnd, &p);
    }
    S_OK
}
unsafe extern "win64" fn fd_get_folder(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let d = dlg(this, 0);
    let dir = if d.hwnd != 0 { filedlg::dialog_dir(d.hwnd).unwrap_or_else(|| start_dir(d)) } else { start_dir(d) };
    out_ptr(out, new_item(dir));
    S_OK
}
unsafe extern "win64" fn fd_get_selection(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let d = dlg(this, 0);
    let name = if d.hwnd != 0 { filedlg::dialog_name(d.hwnd) } else { d.file_name.clone() };
    if name.is_empty() {
        out_ptr(out, 0);
        return E_FAIL;
    }
    let dir = if d.hwnd != 0 { filedlg::dialog_dir(d.hwnd).unwrap_or_else(|| start_dir(d)) } else { start_dir(d) };
    let full = if filedlg::is_absolute(&name) { name } else { filedlg::join(&dir, &name) };
    out_ptr(out, new_item(full));
    S_OK
}
unsafe extern "win64" fn fd_set_file_name(this: usize, name: usize) -> i32 {
    let n = arg_str(name).unwrap_or_default();
    let d = dlg(this, 0);
    if d.hwnd != 0 {
        filedlg::set_dialog_name(d.hwnd, &n);
    }
    d.file_name = n;
    S_OK
}
unsafe extern "win64" fn fd_get_file_name(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let d = dlg(this, 0);
    let n = if d.hwnd != 0 { filedlg::dialog_name(d.hwnd) } else { d.file_name.clone() };
    out_ptr(out, co_str(&n));
    S_OK
}
unsafe extern "win64" fn fd_set_title(this: usize, t: usize) -> i32 {
    dlg(this, 0).title = arg_str(t);
    S_OK
}
unsafe extern "win64" fn fd_set_ok_label(this: usize, t: usize) -> i32 {
    dlg(this, 0).ok_label = arg_str(t);
    S_OK
}
unsafe extern "win64" fn fd_set_name_label(_this: usize, _t: usize) -> i32 {
    // Beschriftung „Dateiname:“ ist fest (KI-PE-027)
    S_OK
}
unsafe extern "win64" fn fd_get_result(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    match dlg(this, 0).results.first() {
        Some(p) => {
            out_ptr(out, new_item(p.clone()));
            S_OK
        }
        None => {
            out_ptr(out, 0);
            E_UNEXPECTED
        }
    }
}
unsafe extern "win64" fn fd_add_place(_this: usize, item: usize, _where: u32) -> i32 {
    // Keine Navigationsleiste, in die der Ort käme (KI-PE-027)
    if item_path(item).is_none() {
        return E_INVALIDARG;
    }
    S_OK
}
unsafe extern "win64" fn fd_set_def_ext(this: usize, e: usize) -> i32 {
    dlg(this, 0).def_ext = arg_str(e).filter(|s| !s.is_empty());
    S_OK
}
unsafe extern "win64" fn fd_close(this: usize, hr: i32) -> i32 {
    let d = dlg(this, 0);
    if d.hwnd == 0 {
        return E_UNEXPECTED;
    }
    d.close_hr = Some(hr);
    super::dialogs::EndDialog(d.hwnd, IDCANCEL as isize);
    S_OK
}
unsafe extern "win64" fn fd_set_client_guid(_this: usize, _g: usize) -> i32 {
    // Zustand je Programm wird nicht gespeichert (KI-PE-027)
    S_OK
}
unsafe extern "win64" fn fd_clear_client_data(_this: usize) -> i32 {
    S_OK
}
unsafe extern "win64" fn fd_set_filter(_this: usize, _f: usize) -> i32 {
    // IShellItemFilter: laut Doku ab Windows 7 ohne Wirkung
    S_OK
}
unsafe extern "win64" fn fd_get_results(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let r = dlg(this, 0).results.clone();
    if r.is_empty() {
        out_ptr(out, 0);
        return E_UNEXPECTED;
    }
    out_ptr(out, new_items(r, false));
    S_OK
}
unsafe extern "win64" fn fd_get_selected(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let mut sel = Vec::new();
    let mut one = 0usize;
    if fd_get_selection(this, &mut one as *mut usize as usize) == S_OK {
        let one = wow::get_ptr(&one as *const usize as *const u8);
        if let Some(p) = item_path(one) {
            sel.push(p);
        }
        it_rel(one);
    }
    out_ptr(out, new_items(sel, false));
    S_OK
}
unsafe extern "win64" fn fd_set_save_as_item(this: usize, item: usize) -> i32 {
    let Some(p) = item_path(item) else { return E_INVALIDARG };
    let d = dlg(this, 0);
    d.folder = parent_of(&p);
    d.file_name = leaf(&p);
    S_OK
}
unsafe extern "win64" fn fd_props(_this: usize, _a: usize) -> i32 {
    E_NOTIMPL
}
unsafe extern "win64" fn fd_props2(_this: usize, _a: usize, _b: u32) -> i32 {
    E_NOTIMPL
}
unsafe extern "win64" fn fd_get_props(_this: usize, out: usize) -> i32 {
    if out != 0 {
        out_ptr(out, 0);
    }
    E_NOTIMPL
}
unsafe extern "win64" fn fd_apply_props(_this: usize, _i: usize, _s: usize, _h: usize, _p: usize) -> i32 {
    E_NOTIMPL
}

// IUnknown, Show, SetFileTypes, SetFileTypeIndex, GetFileTypeIndex, Advise, Unadvise, SetOptions,
// GetOptions, SetDefaultFolder, SetFolder, GetFolder, GetCurrentSelection, SetFileName,
// GetFileName, SetTitle, SetOkButtonLabel, SetFileNameLabel, GetResult, AddPlace,
// SetDefaultExtension, Close, SetClientGuid, ClearClientData, SetFilter, dann je Art
static OPEN_VT: Vtbl<29> = vt![
    fd_qi,
    fd_add,
    fd_rel,
    fd_show,
    fd_set_types,
    fd_set_type_index,
    fd_get_type_index,
    fd_advise,
    fd_unadvise,
    fd_set_options,
    fd_get_options,
    fd_set_default_folder,
    fd_set_folder,
    fd_get_folder,
    fd_get_selection,
    fd_set_file_name,
    fd_get_file_name,
    fd_set_title,
    fd_set_ok_label,
    fd_set_name_label,
    fd_get_result,
    fd_add_place,
    fd_set_def_ext,
    fd_close,
    fd_set_client_guid,
    fd_clear_client_data,
    fd_set_filter,
    fd_get_results,
    fd_get_selected,
];
const OPEN_ARGC: [u8; 29] = [3, 1, 1, 2, 3, 2, 2, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 2, 2, 1, 2, 2, 2];
static SAVE_VT: Vtbl<32> = vt![
    fd_qi,
    fd_add,
    fd_rel,
    fd_show,
    fd_set_types,
    fd_set_type_index,
    fd_get_type_index,
    fd_advise,
    fd_unadvise,
    fd_set_options,
    fd_get_options,
    fd_set_default_folder,
    fd_set_folder,
    fd_get_folder,
    fd_get_selection,
    fd_set_file_name,
    fd_get_file_name,
    fd_set_title,
    fd_set_ok_label,
    fd_set_name_label,
    fd_get_result,
    fd_add_place,
    fd_set_def_ext,
    fd_close,
    fd_set_client_guid,
    fd_clear_client_data,
    fd_set_filter,
    fd_set_save_as_item,
    fd_props,
    fd_props2,
    fd_get_props,
    fd_apply_props,
];
const SAVE_ARGC: [u8; 32] = [3, 1, 1, 2, 3, 2, 2, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 2, 2, 1, 2, 2, 2, 3, 2, 5];

// ---- IFileDialogCustomize (Schnittstelle 1) -------------------------------------------------------

const CDCS_ENABLEDVISIBLE: u32 = 3;

fn ctl(this: usize, id: u32) -> Option<&'static mut Ctl> {
    // SAFETY: this ist die Customize-Schnittstelle eines lebenden Dlg
    let d = unsafe { dlg(this, 1) };
    d.controls.iter_mut().find(|c| c.id == id)
}
unsafe fn add_ctl(this: usize, id: u32, label: usize, checked: bool) -> i32 {
    let d = dlg(this, 1);
    if d.controls.iter().any(|c| c.id == id) {
        return E_INVALIDARG;
    }
    d.controls.push(Ctl {
        id,
        label: arg_str(label).unwrap_or_default(),
        state: CDCS_ENABLEDVISIBLE,
        checked,
        text: String::new(),
        items: Vec::new(),
        selected: None,
    });
    S_OK
}
unsafe extern "win64" fn cu_qi(this: usize, iid: usize, out: usize) -> i32 {
    query(this - 8, iid, out)
}
unsafe extern "win64" fn cu_add(this: usize) -> u32 {
    fd_add(this - 8)
}
unsafe extern "win64" fn cu_rel(this: usize) -> u32 {
    release(this - 8)
}
unsafe extern "win64" fn cu_enable_dropdown(this: usize, id: u32) -> i32 {
    add_ctl(this, id, 0, false)
}
unsafe extern "win64" fn cu_add_labeled(this: usize, id: u32, label: usize) -> i32 {
    add_ctl(this, id, label, false)
}
unsafe extern "win64" fn cu_add_plain(this: usize, id: u32) -> i32 {
    add_ctl(this, id, 0, false)
}
unsafe extern "win64" fn cu_add_check(this: usize, id: u32, label: usize, checked: i32) -> i32 {
    add_ctl(this, id, label, checked != 0)
}
unsafe extern "win64" fn cu_add_edit(this: usize, id: u32, text: usize) -> i32 {
    let r = add_ctl(this, id, 0, false);
    if let (S_OK, Some(c)) = (r, ctl(this, id)) {
        c.text = arg_str(text).unwrap_or_default();
    }
    r
}
unsafe extern "win64" fn cu_set_label(this: usize, id: u32, label: usize) -> i32 {
    match ctl(this, id) {
        Some(c) => {
            c.label = arg_str(label).unwrap_or_default();
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_get_state(this: usize, id: u32, out: usize) -> i32 {
    match (ctl(this, id), out) {
        (_, 0) => E_POINTER,
        (Some(c), _) => {
            *(out as *mut u32) = c.state;
            S_OK
        }
        (None, _) => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_set_state(this: usize, id: u32, st: u32) -> i32 {
    match ctl(this, id) {
        Some(c) => {
            c.state = st;
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_get_edit(this: usize, id: u32, out: usize) -> i32 {
    match (ctl(this, id), out) {
        (_, 0) => E_POINTER,
        (Some(c), _) => {
            out_ptr(out, co_str(&c.text));
            S_OK
        }
        (None, _) => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_set_edit(this: usize, id: u32, text: usize) -> i32 {
    match ctl(this, id) {
        Some(c) => {
            c.text = arg_str(text).unwrap_or_default();
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_get_check(this: usize, id: u32, out: usize) -> i32 {
    match (ctl(this, id), out) {
        (_, 0) => E_POINTER,
        (Some(c), _) => {
            *(out as *mut i32) = c.checked as i32;
            S_OK
        }
        (None, _) => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_set_check(this: usize, id: u32, b: i32) -> i32 {
    match ctl(this, id) {
        Some(c) => {
            c.checked = b != 0;
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_add_item(this: usize, id: u32, item: u32, label: usize) -> i32 {
    match ctl(this, id) {
        Some(c) if !c.items.iter().any(|i| i.0 == item) => {
            c.items.push((item, arg_str(label).unwrap_or_default(), CDCS_ENABLEDVISIBLE));
            S_OK
        }
        _ => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_remove_item(this: usize, id: u32, item: u32) -> i32 {
    match ctl(this, id) {
        Some(c) => {
            c.items.retain(|i| i.0 != item);
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_remove_all(this: usize, id: u32) -> i32 {
    match ctl(this, id) {
        Some(c) => {
            c.items.clear();
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_get_item_state(this: usize, id: u32, item: u32, out: usize) -> i32 {
    match (ctl(this, id).and_then(|c| c.items.iter().find(|i| i.0 == item).map(|i| i.2)), out) {
        (_, 0) => E_POINTER,
        (Some(s), _) => {
            *(out as *mut u32) = s;
            S_OK
        }
        (None, _) => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_set_item_state(this: usize, id: u32, item: u32, st: u32) -> i32 {
    match ctl(this, id).and_then(|c| c.items.iter_mut().find(|i| i.0 == item)) {
        Some(i) => {
            i.2 = st;
            S_OK
        }
        None => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_get_selected(this: usize, id: u32, out: usize) -> i32 {
    match (ctl(this, id), out) {
        (_, 0) => E_POINTER,
        (Some(c), _) => match c.selected {
            Some(s) => {
                *(out as *mut u32) = s;
                S_OK
            }
            None => E_FAIL,
        },
        (None, _) => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_set_selected(this: usize, id: u32, item: u32) -> i32 {
    match ctl(this, id) {
        Some(c) if c.items.iter().any(|i| i.0 == item) => {
            c.selected = Some(item);
            S_OK
        }
        _ => E_INVALIDARG,
    }
}
unsafe extern "win64" fn cu_end_group(_this: usize) -> i32 {
    S_OK
}
unsafe extern "win64" fn cu_make_prominent(this: usize, id: u32) -> i32 {
    if ctl(this, id).is_some() {
        S_OK
    } else {
        E_INVALIDARG
    }
}
unsafe extern "win64" fn cu_set_item_text(this: usize, id: u32, item: u32, label: usize) -> i32 {
    match ctl(this, id).and_then(|c| c.items.iter_mut().find(|i| i.0 == item)) {
        Some(i) => {
            i.1 = arg_str(label).unwrap_or_default();
            S_OK
        }
        None => E_INVALIDARG,
    }
}
// IUnknown, EnableOpenDropDown, AddMenu, AddPushButton, AddComboBox, AddRadioButtonList,
// AddCheckButton, AddEditBox, AddSeparator, AddText, SetControlLabel, GetControlState,
// SetControlState, GetEditBoxText, SetEditBoxText, GetCheckButtonState, SetCheckButtonState,
// AddControlItem, RemoveControlItem, RemoveAllControlItems, GetControlItemState,
// SetControlItemState, GetSelectedControlItem, SetSelectedControlItem, StartVisualGroup,
// EndVisualGroup, MakeProminent, SetControlItemText
static CUSTOM_VT: Vtbl<30> = vt![
    cu_qi,
    cu_add,
    cu_rel,
    cu_enable_dropdown,
    cu_add_labeled,
    cu_add_labeled,
    cu_add_plain,
    cu_add_plain,
    cu_add_check,
    cu_add_edit,
    cu_add_plain,
    cu_add_labeled,
    cu_set_label,
    cu_get_state,
    cu_set_state,
    cu_get_edit,
    cu_set_edit,
    cu_get_check,
    cu_set_check,
    cu_add_item,
    cu_remove_item,
    cu_remove_all,
    cu_get_item_state,
    cu_set_item_state,
    cu_get_selected,
    cu_set_selected,
    cu_add_labeled,
    cu_end_group,
    cu_make_prominent,
    cu_set_item_text,
];
const CUSTOM_ARGC: [u8; 30] = [3, 1, 1, 2, 3, 3, 2, 2, 4, 3, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 3, 2, 4, 4, 3, 3, 3, 1, 2, 4];

// ---- IOleWindow (Schnittstelle 2) ------------------------------------------------------------------

unsafe extern "win64" fn ow_qi(this: usize, iid: usize, out: usize) -> i32 {
    query(this - 16, iid, out)
}
unsafe extern "win64" fn ow_add(this: usize) -> u32 {
    fd_add(this - 16)
}
unsafe extern "win64" fn ow_rel(this: usize) -> u32 {
    release(this - 16)
}
unsafe extern "win64" fn ow_window(this: usize, out: usize) -> i32 {
    if out == 0 {
        return E_POINTER;
    }
    let h = dlg(this, 2).hwnd;
    out_ptr(out, h);
    if h != 0 {
        S_OK
    } else {
        E_FAIL
    }
}
unsafe extern "win64" fn ow_help(_this: usize, _on: i32) -> i32 {
    E_NOTIMPL
}
static OLE_VT: Vtbl<5> = vt![ow_qi, ow_add, ow_rel, ow_window, ow_help];
const OLE_ARGC: [u8; 5] = [3, 1, 1, 2, 2];

pub fn shell32_exports() -> ExportTable {
    vec![
        ("SHCreateItemFromParsingName", SHCreateItemFromParsingName as *const () as usize),
        ("SHCreateItemFromIDList", SHCreateItemFromIDList as *const () as usize),
    ]
}
