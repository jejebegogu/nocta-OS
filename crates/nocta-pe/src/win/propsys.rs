#![allow(non_snake_case)]
//! propsys.dll: Eigenschaftssystem der Shell (Namen und Beschreibungen von Eigenschaften,
//! PROPVARIANT-Hilfen).
//!
//! Quellen: Microsoft-Dokumentation „PSGetPropertyKeyFromName“, „PSGetNameFromPropertyKey“,
//! „PSGetPropertyDescription“, „PSEnumeratePropertyDescriptions“, „IPropertyDescription“,
//! „IPropertyDescriptionList“, „PSFormatForDisplayAlloc“, „PropVariantCompareEx“,
//! „InitPropVariantFromBuffer“ sowie die Liste der Systemeigenschaften (propkey.h:
//! FMTID und PID je Eigenschaft).
//!
//! Umgesetzt: eine feste Tabelle häufiger Systemeigenschaften (Name, Schlüssel, Typ,
//! englischer Anzeigename); Beschreibungsobjekte mit Schlüssel, Namen, Typ, Anzeigeart und
//! Formatierung. Nicht umgesetzt (KI-PE-035): weitere Eigenschaften und Eigenschafts-Schemata
//! (.propdesc), relative Beschreibungen, Sortierbeschriftungen, Aufzählungslisten (E_NOTIMPL);
//! Anzeigenamen sind nicht übersetzt; Datumsangaben werden als „JJJJ-MM-TT hh:mm“ (UTC)
//! formatiert.

use super::heap;
use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};

type HResult = i32;
const S_OK: HResult = 0;
const E_NOTIMPL: HResult = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: HResult = 0x8000_4002_u32 as i32;
const E_POINTER: HResult = 0x8000_4003_u32 as i32;
const E_FAIL: HResult = 0x8000_4005_u32 as i32;
const E_INVALIDARG: HResult = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: HResult = 0x8007_000E_u32 as i32;
const TYPE_E_ELEMENTNOTFOUND: HResult = 0x8002_802B_u32 as i32;

const VT_EMPTY: u16 = 0;
const VT_I2: u16 = 2;
const VT_I4: u16 = 3;
const VT_R4: u16 = 4;
const VT_R8: u16 = 5;
const VT_BSTR: u16 = 8;
const VT_BOOL: u16 = 11;
const VT_I1: u16 = 16;
const VT_UI1: u16 = 17;
const VT_UI2: u16 = 18;
const VT_UI4: u16 = 19;
const VT_I8: u16 = 20;
const VT_UI8: u16 = 21;
const VT_INT: u16 = 22;
const VT_UINT: u16 = 23;
const VT_LPSTR: u16 = 30;
const VT_LPWSTR: u16 = 31;
const VT_FILETIME: u16 = 64;
const VT_VECTOR: u16 = 0x1000;

/// GUIDs als Bytefolge (Data1–3 little-endian)
const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> [u8; 16] {
    let a = d1.to_le_bytes();
    let b = d2.to_le_bytes();
    let c = d3.to_le_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]]
}

const FMTID_STORAGE: [u8; 16] = guid(0xB725F130, 0x47EF, 0x101A, [0xA5, 0xF1, 0x02, 0x60, 0x8C, 0x9E, 0xEB, 0xAC]);
const FMTID_SUMMARY: [u8; 16] = guid(0xF29F85E0, 0x4FF9, 0x1068, [0xAB, 0x91, 0x08, 0x00, 0x2B, 0x27, 0xB3, 0xD9]);
const FMTID_VERSION: [u8; 16] = guid(0x0CEF7D53, 0xFA64, 0x11D1, [0xA2, 0x03, 0x00, 0x00, 0xF8, 0x1F, 0xED, 0xEE]);
const FMTID_IMAGE: [u8; 16] = guid(0x6444048F, 0x4C8B, 0x11D1, [0x8B, 0x70, 0x08, 0x00, 0x36, 0xB1, 0x1A, 0x03]);
const FMTID_MEDIA: [u8; 16] = guid(0x64440490, 0x4C8B, 0x11D1, [0x8B, 0x70, 0x08, 0x00, 0x36, 0xB1, 0x1A, 0x03]);
const FMTID_MEDIAFILE: [u8; 16] = guid(0x64440492, 0x4C8B, 0x11D1, [0x8B, 0x70, 0x08, 0x00, 0x36, 0xB1, 0x1A, 0x03]);
const FMTID_MUSIC: [u8; 16] = guid(0x56A3372E, 0xCE9C, 0x11D2, [0x9F, 0x0E, 0x00, 0x60, 0x97, 0xC6, 0x86, 0xF6]);
const FMTID_FILEEXT: [u8; 16] = guid(0xE4F10A3C, 0x49E6, 0x405D, [0x82, 0x88, 0xA2, 0x3B, 0xD4, 0xEE, 0xAA, 0x6C]);
const FMTID_FILENAME: [u8; 16] = guid(0x41CF5AE0, 0xF75A, 0x4806, [0xBD, 0x87, 0x59, 0xC7, 0xD9, 0x24, 0x8E, 0xB9]);
const FMTID_FOLDERPATH: [u8; 16] = guid(0xE3E0584C, 0xB788, 0x4A5A, [0xBB, 0x20, 0x7F, 0x5A, 0x44, 0xC9, 0xAC, 0xDD]);
const FMTID_OWNER: [u8; 16] = guid(0x9B174B34, 0x40FF, 0x11D2, [0xA2, 0x7E, 0x00, 0xC0, 0x4F, 0xC3, 0x08, 0x71]);

const IID_IUNKNOWN: [u8; 16] = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IPROPERTYDESCRIPTION: [u8; 16] = guid(0x6F79D558, 0x3E96, 0x4549, [0xA1, 0xD1, 0x7D, 0x75, 0xD2, 0x28, 0x88, 0x14]);
const IID_IPROPERTYDESCRIPTIONLIST: [u8; 16] = guid(0x1F9FC1D0, 0xC39B, 0x4B26, [0x81, 0x7F, 0x01, 0x19, 0x67, 0xD3, 0x44, 0x0E]);

/// Anzeigeart (PROPDESC_DISPLAYTYPE)
#[derive(Clone, Copy, PartialEq)]
enum Disp {
    Str = 0,
    Num = 1,
    Date = 4,
}

struct Prop {
    name: &'static str,
    fmtid: [u8; 16],
    pid: u32,
    vt: u16,
    label: &'static str,
    disp: Disp,
}

macro_rules! p {
    ($n:expr, $f:expr, $p:expr, $vt:expr, $l:expr, $d:ident) => {
        Prop { name: $n, fmtid: $f, pid: $p, vt: $vt, label: $l, disp: Disp::$d }
    };
}

static PROPS: &[Prop] = &[
    p!("System.ItemTypeText", FMTID_STORAGE, 4, VT_LPWSTR, "Item type", Str),
    p!("System.ItemNameDisplay", FMTID_STORAGE, 10, VT_LPWSTR, "Name", Str),
    p!("System.Size", FMTID_STORAGE, 12, VT_UI8, "Size", Num),
    p!("System.FileAttributes", FMTID_STORAGE, 13, VT_UI4, "Attributes", Str),
    p!("System.DateModified", FMTID_STORAGE, 14, VT_FILETIME, "Date modified", Date),
    p!("System.DateCreated", FMTID_STORAGE, 15, VT_FILETIME, "Date created", Date),
    p!("System.DateAccessed", FMTID_STORAGE, 16, VT_FILETIME, "Date accessed", Date),
    p!("System.Title", FMTID_SUMMARY, 2, VT_LPWSTR, "Title", Str),
    p!("System.Subject", FMTID_SUMMARY, 3, VT_LPWSTR, "Subject", Str),
    p!("System.Author", FMTID_SUMMARY, 4, VT_VECTOR | VT_LPWSTR, "Authors", Str),
    p!("System.Keywords", FMTID_SUMMARY, 5, VT_VECTOR | VT_LPWSTR, "Tags", Str),
    p!("System.Comment", FMTID_SUMMARY, 6, VT_LPWSTR, "Comments", Str),
    p!("System.FileDescription", FMTID_VERSION, 3, VT_LPWSTR, "File description", Str),
    p!("System.FileVersion", FMTID_VERSION, 4, VT_LPWSTR, "File version", Str),
    p!("System.Software.ProductName", FMTID_VERSION, 7, VT_LPWSTR, "Product name", Str),
    p!("System.Software.ProductVersion", FMTID_VERSION, 8, VT_LPWSTR, "Product version", Str),
    p!("System.Image.HorizontalSize", FMTID_IMAGE, 3, VT_UI4, "Width", Num),
    p!("System.Image.VerticalSize", FMTID_IMAGE, 4, VT_UI4, "Height", Num),
    p!("System.Image.Dimensions", FMTID_IMAGE, 13, VT_LPWSTR, "Dimensions", Str),
    p!("System.Media.Duration", FMTID_MEDIA, 3, VT_UI8, "Length", Num),
    p!("System.Copyright", FMTID_MEDIAFILE, 11, VT_LPWSTR, "Copyright", Str),
    p!("System.Music.Artist", FMTID_MUSIC, 2, VT_VECTOR | VT_LPWSTR, "Contributing artists", Str),
    p!("System.Music.AlbumTitle", FMTID_MUSIC, 4, VT_LPWSTR, "Album", Str),
    p!("System.FileExtension", FMTID_FILEEXT, 100, VT_LPWSTR, "File extension", Str),
    p!("System.FileName", FMTID_FILENAME, 100, VT_LPWSTR, "Filename", Str),
    p!("System.ItemFolderPathDisplay", FMTID_FOLDERPATH, 6, VT_LPWSTR, "Folder path", Str),
    p!("System.FileOwner", FMTID_OWNER, 4, VT_LPWSTR, "Owner", Str),
];

fn by_name(n: &str) -> Option<usize> {
    PROPS.iter().position(|p| p.name.eq_ignore_ascii_case(n))
}

/// PROPERTYKEY { GUID fmtid; DWORD pid } lesen
unsafe fn read_key(p: usize) -> Option<([u8; 16], u32)> {
    if p == 0 {
        return None;
    }
    let mut g = [0u8; 16];
    std::ptr::copy_nonoverlapping(p as *const u8, g.as_mut_ptr(), 16);
    Some((g, ((p + 16) as *const u32).read_unaligned()))
}

fn by_key(k: ([u8; 16], u32)) -> Option<usize> {
    PROPS.iter().position(|p| p.fmtid == k.0 && p.pid == k.1)
}

/// Zeichenkette mit CoTaskMemAlloc (UTF-16, NUL-terminiert); 0 bei Speichermangel
fn task_str(s: &str) -> usize {
    let w: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: frischer Block passender Größe
    unsafe {
        let p = heap::malloc(w.len() * 2);
        if p.is_null() {
            return 0;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p, w.len() * 2);
        p as usize
    }
}

unsafe fn put_out(out: usize, v: usize) -> HResult {
    if out == 0 {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, v);
    S_OK
}

unsafe fn guid_at(p: usize) -> [u8; 16] {
    let mut g = [0u8; 16];
    if p != 0 {
        std::ptr::copy_nonoverlapping(p as *const u8, g.as_mut_ptr(), 16);
    }
    g
}

// ---- API ------------------------------------------------------------------------------------

unsafe extern "win64" fn PSGetPropertyKeyFromName(name: *const u16, key: *mut u8) -> HResult {
    if name.is_null() || key.is_null() {
        return E_POINTER;
    }
    let n = super::fs::str_w(name).unwrap_or_default();
    let Some(k) = by_name(&n) else {
        return TYPE_E_ELEMENTNOTFOUND;
    };
    std::ptr::copy_nonoverlapping(PROPS[k].fmtid.as_ptr(), key, 16);
    (key.add(16) as *mut u32).write_unaligned(PROPS[k].pid);
    S_OK
}

unsafe extern "win64" fn PSGetNameFromPropertyKey(key: usize, out: usize) -> HResult {
    let Some(k) = read_key(key).and_then(by_key) else {
        return TYPE_E_ELEMENTNOTFOUND;
    };
    match task_str(PROPS[k].name) {
        0 => E_OUTOFMEMORY,
        s => put_out(out, s),
    }
}

unsafe extern "win64" fn PSGetPropertyDescription(key: usize, riid: usize, out: usize) -> HResult {
    if out == 0 {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, 0);
    let Some(k) = read_key(key).and_then(by_key) else {
        return TYPE_E_ELEMENTNOTFOUND;
    };
    let id = guid_at(riid);
    if id != IID_IPROPERTYDESCRIPTION && id != IID_IUNKNOWN {
        return E_NOINTERFACE;
    }
    put_out(out, new_desc(k))
}

unsafe extern "win64" fn PSGetPropertyDescriptionByName(name: *const u16, riid: usize, out: usize) -> HResult {
    let mut key = [0u8; 20];
    let r = PSGetPropertyKeyFromName(name, key.as_mut_ptr());
    if r != S_OK {
        if out != 0 {
            wow::put_ptr(out as *mut u8, 0);
        }
        return r;
    }
    PSGetPropertyDescription(key.as_ptr() as usize, riid, out)
}

/// PDEF_ALL (0) und PDEF_SYSTEM (1) liefern die ganze Tabelle; die übrigen Filter
/// (nicht-system, Ansicht, Spalten …) ebenfalls, weil sie alle in Spalten taugen.
unsafe extern "win64" fn PSEnumeratePropertyDescriptions(_filter: u32, riid: usize, out: usize) -> HResult {
    if out == 0 {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, 0);
    let id = guid_at(riid);
    if id != IID_IPROPERTYDESCRIPTIONLIST && id != IID_IUNKNOWN {
        return E_NOINTERFACE;
    }
    put_out(out, new_list())
}

/// Wert eines PROPVARIANT (vt@0, Daten ab 8)
enum Val {
    Empty,
    Int(i128),
    Real(f64),
    Text(String),
    Time(u64),
    Bool(bool),
    Texts(Vec<String>),
    Other(u16),
}

unsafe fn read_var(p: usize) -> Val {
    if p == 0 {
        return Val::Empty;
    }
    let vt = (p as *const u16).read_unaligned();
    let d = p + 8;
    let i32_at = |o: usize| ((d + o) as *const i32).read_unaligned();
    match vt {
        VT_EMPTY | 1 => Val::Empty, // VT_NULL
        VT_I1 => Val::Int((d as *const i8).read() as i128),
        VT_UI1 => Val::Int((d as *const u8).read() as i128),
        VT_I2 => Val::Int((d as *const i16).read_unaligned() as i128),
        VT_UI2 => Val::Int((d as *const u16).read_unaligned() as i128),
        VT_I4 | VT_INT => Val::Int(i32_at(0) as i128),
        VT_UI4 | VT_UINT => Val::Int(i32_at(0) as u32 as i128),
        VT_I8 => Val::Int((d as *const i64).read_unaligned() as i128),
        VT_UI8 => Val::Int((d as *const u64).read_unaligned() as i128),
        VT_R4 => Val::Real((d as *const f32).read_unaligned() as f64),
        VT_R8 => Val::Real((d as *const f64).read_unaligned()),
        VT_BOOL => Val::Bool((d as *const i16).read_unaligned() != 0),
        VT_FILETIME => Val::Time((d as *const u64).read_unaligned()),
        VT_LPWSTR | VT_BSTR => Val::Text(super::fs::str_w(wow::get_ptr(d as *const u8) as *const u16).unwrap_or_default()),
        VT_LPSTR => Val::Text(super::fs::str_a(wow::get_ptr(d as *const u8) as *const u8).unwrap_or_default()),
        x if x == VT_VECTOR | VT_LPWSTR => {
            // CALPWSTR { ULONG cElems; LPWSTR *pElems }
            let n = i32_at(0).max(0) as usize;
            let arr = wow::get_ptr((d + wow::ptr_size()) as *const u8);
            let ps = wow::ptr_size();
            let v = (0..n.min(4096))
                .map(|k| super::fs::str_w(wow::get_ptr((arr + k * ps) as *const u8) as *const u16).unwrap_or_default())
                .collect();
            Val::Texts(v)
        }
        other => Val::Other(other),
    }
}

/// FILETIME (UTC) → „JJJJ-MM-TT hh:mm“
fn format_time(ft: u64) -> String {
    let secs = (ft / 10_000_000) as i64 - 11_644_473_600;
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    let (y, m, d) = super::nls::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rest / 3600, (rest / 60) % 60)
}

/// Größe wie in Ordneransichten: auf KB aufgerundet
fn format_size(n: i128) -> String {
    let kb = (n.max(0) + 1023) / 1024;
    let digits = kb.to_string();
    let mut out = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    format!("{out} KB")
}

fn format(prop: Option<usize>, v: &Val) -> Option<String> {
    let size = prop.is_some_and(|k| PROPS[k].name == "System.Size");
    Some(match v {
        Val::Empty => String::new(),
        Val::Int(n) if size => format_size(*n),
        Val::Int(n) => n.to_string(),
        Val::Real(r) => format!("{r}"),
        Val::Text(s) => s.clone(),
        Val::Time(t) => format_time(*t),
        Val::Bool(b) => if *b { "Yes" } else { "No" }.to_string(),
        Val::Texts(v) => v.join("; "),
        Val::Other(vt) => {
            eprintln!("nocta-pe: propsys: PROPVARIANT-Typ {vt:#x} wird nicht formatiert (KI-PE-035)");
            return None;
        }
    })
}

unsafe extern "win64" fn PSFormatForDisplayAlloc(key: usize, var: usize, _flags: u32, out: usize) -> HResult {
    if out == 0 {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, 0);
    let prop = read_key(key).and_then(by_key);
    let Some(s) = format(prop, &read_var(var)) else { return E_INVALIDARG };
    match task_str(&s) {
        0 => E_OUTOFMEMORY,
        p => put_out(out, p),
    }
}

fn compare(a: &Val, b: &Val, flags: u32) -> i32 {
    use std::cmp::Ordering as O;
    let empty_greater = flags & 0x1 != 0; // PVCF_TREATEMPTYASGREATERTHAN
    let case_sensitive = flags & (0x2 | 0x4) != 0; // PVCF_USESTRCMP / PVCF_USESTRCMPC
    let ord = match (a, b) {
        (Val::Empty, Val::Empty) => O::Equal,
        (Val::Empty, _) => {
            if empty_greater {
                O::Greater
            } else {
                O::Less
            }
        }
        (_, Val::Empty) => {
            if empty_greater {
                O::Less
            } else {
                O::Greater
            }
        }
        (Val::Int(x), Val::Int(y)) => x.cmp(y),
        (Val::Int(x), Val::Real(y)) => (*x as f64).partial_cmp(y).unwrap_or(O::Equal),
        (Val::Real(x), Val::Int(y)) => x.partial_cmp(&(*y as f64)).unwrap_or(O::Equal),
        (Val::Real(x), Val::Real(y)) => x.partial_cmp(y).unwrap_or(O::Equal),
        (Val::Time(x), Val::Time(y)) => x.cmp(y),
        (Val::Bool(x), Val::Bool(y)) => x.cmp(y),
        (Val::Text(x), Val::Text(y)) => {
            if case_sensitive {
                x.cmp(y)
            } else {
                x.to_lowercase().cmp(&y.to_lowercase())
            }
        }
        (Val::Texts(x), Val::Texts(y)) => x.join("; ").to_lowercase().cmp(&y.join("; ").to_lowercase()),
        _ => rank(a).cmp(&rank(b)),
    };
    match ord {
        O::Less => -1,
        O::Equal => 0,
        O::Greater => 1,
    }
}

fn rank(v: &Val) -> u32 {
    match v {
        Val::Empty => 0,
        Val::Bool(_) => 1,
        Val::Int(_) | Val::Real(_) => 2,
        Val::Time(_) => 3,
        Val::Text(_) | Val::Texts(_) => 4,
        Val::Other(vt) => 5 + *vt as u32,
    }
}

unsafe extern "win64" fn PropVariantCompareEx(a: usize, b: usize, _unit: u32, flags: u32) -> i32 {
    compare(&read_var(a), &read_var(b), flags)
}

/// InitPropVariantFromBuffer: VT_VECTOR | VT_UI1 mit Kopie (CAUB { cElems; pElems })
unsafe extern "win64" fn InitPropVariantFromBuffer(buf: *const u8, cb: u32, var: *mut u8) -> HResult {
    if var.is_null() || (buf.is_null() && cb > 0) {
        return E_INVALIDARG;
    }
    let p = heap::malloc(cb.max(1) as usize);
    if p.is_null() {
        return E_OUTOFMEMORY;
    }
    if cb > 0 {
        std::ptr::copy_nonoverlapping(buf, p, cb as usize);
    }
    std::ptr::write_bytes(var, 0, 8 + 2 * wow::ptr_size());
    (var as *mut u16).write_unaligned(VT_VECTOR | VT_UI1);
    (var.add(8) as *mut u32).write_unaligned(cb);
    wow::put_ptr(var.add(8 + wow::ptr_size()), p as usize);
    S_OK
}

/// VT_CLSID mit einer Kopie der Kennung
unsafe extern "win64" fn InitPropVariantFromCLSID(id: *const u8, var: *mut u8) -> HResult {
    if id.is_null() || var.is_null() {
        return E_INVALIDARG;
    }
    let p = heap::malloc(16);
    if p.is_null() {
        return E_OUTOFMEMORY;
    }
    std::ptr::copy_nonoverlapping(id, p, 16);
    std::ptr::write_bytes(var, 0, 8 + 2 * wow::ptr_size());
    (var as *mut u16).write_unaligned(72); // VT_CLSID
    wow::put_ptr(var.add(8), p as usize);
    S_OK
}

/// VT_VECTOR | VT_LPWSTR mit Kopien der Texte (CALPWSTR { cElems; pElems })
unsafe extern "win64" fn InitPropVariantFromStringVector(list: *const u8, n: u32, var: *mut u8) -> HResult {
    if var.is_null() || (list.is_null() && n > 0) {
        return E_INVALIDARG;
    }
    let ps = wow::ptr_size();
    let arr = heap::calloc(n.max(1) as usize, ps);
    if arr.is_null() {
        return E_OUTOFMEMORY;
    }
    for i in 0..n as usize {
        let s = super::fs::str_w(wow::get_ptr(list.add(i * ps)) as *const u16).unwrap_or_default();
        wow::put_ptr(arr.add(i * ps), task_str(&s));
    }
    std::ptr::write_bytes(var, 0, 8 + 2 * ps);
    (var as *mut u16).write_unaligned(VT_VECTOR | 31);
    (var.add(8) as *mut u32).write_unaligned(n);
    wow::put_ptr(var.add(8 + ps), arr as usize);
    S_OK
}

// ---- IPropertyDescription / IPropertyDescriptionList ----------------------------------------

#[repr(C)]
struct Obj {
    vtbl: *const usize,
    refs: AtomicU32,
    /// Index in PROPS (Beschreibung) bzw. ungenutzt (Liste)
    prop: usize,
}

struct Vtbl<const N: usize>([*const (); N]);
// SAFETY: unveränderliche Tabelle von Funktionsadressen
unsafe impl<const N: usize> Sync for Vtbl<N> {}

static DESC_VT: Vtbl<24> = Vtbl([
    qi_desc as *const (),
    add as *const (),
    rel as *const (),
    d_key as *const (),
    d_canonical as *const (),
    d_type as *const (),
    d_display_name as *const (),
    d_edit_invitation as *const (),
    d_type_flags as *const (),
    d_view_flags as *const (),
    d_column_width as *const (),
    d_display_type as *const (),
    d_column_state as *const (),
    d_grouping as *const (),
    d_zero as *const (), // GetRelativeDescriptionType: PDRDT_GENERAL
    d_relative as *const (),
    d_zero as *const (), // GetSortDescription: PDSD_GENERAL
    d_sort_label as *const (),
    d_zero as *const (), // GetAggregationType: PDAT_DEFAULT
    d_condition as *const (),
    d_enum_list as *const (),
    d_coerce as *const (),
    d_format as *const (),
    d_canonical_value as *const (),
]);
const DESC_ARGC: [u8; 24] = [3, 1, 1, 2, 2, 2, 2, 2, 3, 2, 2, 2, 2, 2, 2, 5, 2, 3, 2, 3, 3, 2, 4, 2];

static LIST_VT: Vtbl<5> = Vtbl([qi_list as *const (), add as *const (), rel as *const (), l_count as *const (), l_at as *const ()]);
const LIST_ARGC: [u8; 5] = [3, 1, 1, 2, 4];

fn vt<const N: usize>(t: &'static Vtbl<N>, argc: &[u8]) -> *const usize {
    if wow::active() {
        wow::com_vtable(&t.0, argc) as *const usize
    } else {
        t.0.as_ptr() as *const usize
    }
}

fn new_desc(k: usize) -> usize {
    Box::into_raw(Box::new(Obj { vtbl: vt(&DESC_VT, &DESC_ARGC), refs: AtomicU32::new(1), prop: k })) as usize
}
fn new_list() -> usize {
    Box::into_raw(Box::new(Obj { vtbl: vt(&LIST_VT, &LIST_ARGC), refs: AtomicU32::new(1), prop: 0 })) as usize
}

unsafe fn obj<'a>(this: usize) -> &'a Obj {
    &*(this as *const Obj)
}
fn prop_of(this: usize) -> &'static Prop {
    // SAFETY: this ist eines unserer Beschreibungsobjekte
    &PROPS[unsafe { obj(this) }.prop]
}

unsafe fn qi(this: usize, iid: usize, out: usize, own: [u8; 16]) -> HResult {
    if out == 0 {
        return E_POINTER;
    }
    let id = guid_at(iid);
    if id == IID_IUNKNOWN || id == own {
        add(this);
        wow::put_ptr(out as *mut u8, this);
        S_OK
    } else {
        wow::put_ptr(out as *mut u8, 0);
        E_NOINTERFACE
    }
}
unsafe extern "win64" fn qi_desc(this: usize, iid: usize, out: usize) -> HResult {
    qi(this, iid, out, IID_IPROPERTYDESCRIPTION)
}
unsafe extern "win64" fn qi_list(this: usize, iid: usize, out: usize) -> HResult {
    qi(this, iid, out, IID_IPROPERTYDESCRIPTIONLIST)
}
unsafe extern "win64" fn add(this: usize) -> u32 {
    obj(this).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn rel(this: usize) -> u32 {
    let n = obj(this).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(this as *mut Obj));
    }
    n
}

unsafe extern "win64" fn d_key(this: usize, key: *mut u8) -> HResult {
    if key.is_null() {
        return E_POINTER;
    }
    let p = prop_of(this);
    std::ptr::copy_nonoverlapping(p.fmtid.as_ptr(), key, 16);
    (key.add(16) as *mut u32).write_unaligned(p.pid);
    S_OK
}
unsafe extern "win64" fn d_canonical(this: usize, out: usize) -> HResult {
    match task_str(prop_of(this).name) {
        0 => E_OUTOFMEMORY,
        s => put_out(out, s),
    }
}
unsafe extern "win64" fn d_type(this: usize, out: *mut u16) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(prop_of(this).vt);
    S_OK
}
unsafe extern "win64" fn d_display_name(this: usize, out: usize) -> HResult {
    match task_str(prop_of(this).label) {
        0 => E_OUTOFMEMORY,
        s => put_out(out, s),
    }
}
/// Keine Eingabeaufforderung hinterlegt (wie Windows bei den meisten Eigenschaften)
unsafe extern "win64" fn d_edit_invitation(_this: usize, out: usize) -> HResult {
    if out != 0 {
        wow::put_ptr(out as *mut u8, 0);
    }
    E_FAIL
}
unsafe extern "win64" fn d_type_flags(this: usize, mask: u32, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    // PDTF_ISINNATE (0x200) für die Dateisystem-Eigenschaften, PDTF_MULTIPLEVALUES (0x1) für Listen
    let p = prop_of(this);
    let mut f = 0;
    if p.fmtid == FMTID_STORAGE {
        f |= 0x200;
    }
    if p.vt & VT_VECTOR != 0 {
        f |= 0x1;
    }
    out.write_unaligned(f & mask);
    S_OK
}
unsafe extern "win64" fn d_view_flags(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    // PDVF_RIGHTALIGN (0x2) für Zahlen
    out.write_unaligned(if prop_of(this).disp == Disp::Num { 0x2 } else { 0 });
    S_OK
}
unsafe extern "win64" fn d_column_width(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    // in Zeichen
    out.write_unaligned(match prop_of(this).disp {
        Disp::Num => 10,
        Disp::Date => 16,
        Disp::Str => 20,
    });
    S_OK
}
unsafe extern "win64" fn d_display_type(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(prop_of(this).disp as u32);
    S_OK
}
unsafe extern "win64" fn d_column_state(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    // SHCOLSTATE_TYPE_STR 1, _INT 2, _DATE 3
    out.write_unaligned(match prop_of(this).disp {
        Disp::Str => 1,
        Disp::Num => 2,
        Disp::Date => 3,
    });
    S_OK
}
unsafe extern "win64" fn d_grouping(_this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(0); // PDGR_DISCRETE
    S_OK
}
unsafe extern "win64" fn d_zero(_this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(0);
    S_OK
}
unsafe extern "win64" fn d_relative(_this: usize, _a: usize, _b: usize, o1: usize, o2: usize) -> HResult {
    for o in [o1, o2] {
        if o != 0 {
            wow::put_ptr(o as *mut u8, 0);
        }
    }
    E_NOTIMPL
}
unsafe extern "win64" fn d_sort_label(_this: usize, _desc: i32, out: usize) -> HResult {
    if out != 0 {
        wow::put_ptr(out as *mut u8, 0);
    }
    E_NOTIMPL
}
unsafe extern "win64" fn d_condition(_this: usize, ct: *mut u32, op: *mut u32) -> HResult {
    if ct.is_null() || op.is_null() {
        return E_POINTER;
    }
    ct.write_unaligned(0); // PDCOT_NONE
    op.write_unaligned(0); // COP_IMPLICIT
    S_OK
}
unsafe extern "win64" fn d_enum_list(_this: usize, _riid: usize, out: usize) -> HResult {
    if out != 0 {
        wow::put_ptr(out as *mut u8, 0);
    }
    E_NOTIMPL
}
/// Werte bleiben unverändert (kein Schema mit Vorgaben zur Umwandlung)
unsafe extern "win64" fn d_coerce(_this: usize, _var: usize) -> HResult {
    S_OK
}
unsafe extern "win64" fn d_format(this: usize, var: usize, _flags: u32, out: usize) -> HResult {
    if out == 0 {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, 0);
    let Some(s) = format(Some(obj(this).prop), &read_var(var)) else { return E_INVALIDARG };
    match task_str(&s) {
        0 => E_OUTOFMEMORY,
        p => put_out(out, p),
    }
}
unsafe extern "win64" fn d_canonical_value(_this: usize, _var: usize) -> HResult {
    S_OK
}

unsafe extern "win64" fn l_count(_this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(PROPS.len() as u32);
    S_OK
}
unsafe extern "win64" fn l_at(_this: usize, i: u32, riid: usize, out: usize) -> HResult {
    if out == 0 {
        return E_POINTER;
    }
    wow::put_ptr(out as *mut u8, 0);
    if i as usize >= PROPS.len() {
        return E_INVALIDARG;
    }
    let id = guid_at(riid);
    if id != IID_IPROPERTYDESCRIPTION && id != IID_IUNKNOWN {
        return E_NOINTERFACE;
    }
    put_out(out, new_desc(i as usize))
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        InitPropVariantFromCLSID,
        InitPropVariantFromStringVector,
        PSGetPropertyKeyFromName,
        PSGetNameFromPropertyKey,
        PSGetPropertyDescription,
        PSGetPropertyDescriptionByName,
        PSEnumeratePropertyDescriptions,
        PSFormatForDisplayAlloc,
        PropVariantCompareEx,
        InitPropVariantFromBuffer,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen_und_formatierung() {
        assert_eq!(by_name("system.size"), Some(2));
        assert!(by_key((FMTID_STORAGE, 14)).is_some_and(|k| PROPS[k].name == "System.DateModified"));
        assert_eq!(format_size(1), "1 KB");
        assert_eq!(format_size(5_000_000), "4.883 KB");
        // 2026-12-19 12:00 UTC
        let secs: u64 = 1_797_681_600;
        assert_eq!(format_time((secs + 11_644_473_600) * 10_000_000), "2026-12-19 12:00");
        assert_eq!(compare(&Val::Empty, &Val::Int(1), 0), -1);
        assert_eq!(compare(&Val::Empty, &Val::Int(1), 1), 1);
        assert_eq!(compare(&Val::Text("abc".into()), &Val::Text("ABD".into()), 0), -1);
        assert_eq!(compare(&Val::Int(5), &Val::Real(4.5), 0), 1);
    }
}
