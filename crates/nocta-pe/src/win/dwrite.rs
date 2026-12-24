#![allow(non_snake_case)]
//! dwrite.dll: Schriften des Systems auflisten und lesen (DirectWrite).
//!
//! Quellen: Microsoft-Dokumentation zu DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection,
//! IDWriteFontFamily, IDWriteFont, IDWriteFontFace, IDWriteLocalizedStrings, IDWriteFontFile,
//! IDWriteLocalFontFileLoader, IDWriteFontFileStream, IDWriteGdiInterop, IDWriteFontFallback;
//! OpenType-Spezifikation (Tabelle „name“).
//!
//! Umgesetzt ist, womit Programme ihre Schriftauswahl füllen und Schriftdateien selbst lesen:
//! Familien, Schnitte, Namen, Maße, Zeichenvorrat, Tabellen, Dateipfade, Ersatzschriften. Text
//! setzen und zeichnen (IDWriteTextFormat, IDWriteTextLayout, Glyphenbilder) sowie Schriften aus
//! eigenen Ladern melden E_NOTIMPL (KI-PE-054).

use super::{fs, heap, paths};
use crate::wow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use ttf_parser::{name_id, Face, GlyphId, PlatformId, Tag};

type HResult = i32;
const S_OK: HResult = 0;
const E_NOTIMPL: HResult = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: HResult = 0x8000_4002_u32 as i32;
const E_POINTER: HResult = 0x8000_4003_u32 as i32;
const E_INVALIDARG: HResult = 0x8007_0057_u32 as i32;
const E_BUFFER: HResult = 0x8007_007A_u32 as i32; // ERROR_INSUFFICIENT_BUFFER
const DWRITE_E_FILEFORMAT: HResult = 0x8898_5000_u32 as i32;
const DWRITE_E_FILENOTFOUND: HResult = 0x8898_5003_u32 as i32;
const DWRITE_E_NOFONT: HResult = 0x8898_5002_u32 as i32;

// ---- Verzeichnis der Schriften --------------------------------------------------------------------

/// Texte je Sprache, Englisch zuerst
type Names = Vec<(String, String)>;

struct FontRec {
    path: PathBuf,
    index: u32,
    family: usize,
    faces: Names,
    weight: u16,
    stretch: u16,
    /// 0 aufrecht, 1 schräggestellt, 2 kursiv
    style: u32,
}
struct Family {
    names: Names,
    fonts: Vec<usize>,
}
#[derive(Default)]
struct Catalog {
    families: Vec<Family>,
    fonts: Vec<FontRec>,
}

fn font_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = ["/usr/share/fonts", "/usr/local/share/fonts"].iter().map(PathBuf::from).collect();
    if let Some(h) = std::env::var_os("HOME") {
        v.push(Path::new(&h).join(".local/share/fonts"));
        v.push(Path::new(&h).join(".fonts"));
    }
    v.extend(paths::to_unix("C:\\Windows\\Fonts"));
    v
}
fn collect(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 8 {
                collect(&p, depth + 1, out);
            }
        } else if p.extension().is_some_and(|x| ["ttf", "otf", "ttc", "otc"].iter().any(|k| x.eq_ignore_ascii_case(k))) {
            out.push(p);
        }
    }
}

/// Inhalt einer Schriftdatei; bleibt bis zum Programmende eingeblendet, weil Programme Zeiger hinein
/// bekommen
fn file_data(path: &Path) -> Option<&'static [u8]> {
    static MAPS: Mutex<Option<HashMap<PathBuf, &'static [u8]>>> = Mutex::new(None);
    let mut g = MAPS.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if let Some(d) = m.get(path) {
        return Some(d);
    }
    use std::os::fd::AsRawFd;
    let f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len() as usize;
    if len == 0 {
        return None;
    }
    // SAFETY: private, nur lesbare Einblendung einer offenen Datei; sie wird nie aufgehoben
    let d = unsafe {
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, f.as_raw_fd(), 0);
        if p == libc::MAP_FAILED {
            return None;
        }
        std::slice::from_raw_parts(p as *const u8, len)
    };
    m.insert(path.to_path_buf(), d);
    Some(d)
}

/// Namen einer Schrift zu einer Nummer der Tabelle „name“
fn names(face: &Face, id: u16) -> Names {
    let mut v: Names = Vec::new();
    for n in face.names() {
        if n.name_id != id {
            continue;
        }
        let text = match n.to_string() {
            Some(t) => t,
            // Alte Mac-Einträge: für ASCII gleich
            None if n.platform_id == PlatformId::Macintosh && n.name.is_ascii() => String::from_utf8_lossy(n.name).into_owned(),
            None => continue,
        };
        let locale = match (n.platform_id, n.language_id) {
            (PlatformId::Windows, l) => super::nls::locale_of(l as u32).unwrap_or_default().to_ascii_lowercase(),
            _ => "en-us".into(),
        };
        if !text.is_empty() && !locale.is_empty() && !v.iter().any(|(l, _)| *l == locale) {
            v.push((locale, text));
        }
    }
    v.sort_by_key(|(l, _)| l != "en-us");
    v
}

fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        let mut files = Vec::new();
        for d in font_dirs() {
            collect(&d, 0, &mut files);
        }
        files.sort();
        files.dedup();
        let mut c = Catalog::default();
        for path in files {
            let Some(data) = file_data(&path) else { continue };
            for index in 0..ttf_parser::fonts_in_collection(data).unwrap_or(1) {
                let Ok(face) = Face::parse(data, index) else { continue };
                let pick = |a, b| Some(names(&face, a)).filter(|n| !n.is_empty()).unwrap_or_else(|| names(&face, b));
                let fam = pick(name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY);
                let Some((_, main)) = fam.first() else { continue };
                let family = c.families.iter().position(|f| f.names[0].1.eq_ignore_ascii_case(main)).unwrap_or_else(|| {
                    c.families.push(Family { names: fam.clone(), fonts: Vec::new() });
                    c.families.len() - 1
                });
                c.families[family].fonts.push(c.fonts.len());
                c.fonts.push(FontRec {
                    path: path.clone(),
                    index,
                    family,
                    faces: pick(name_id::TYPOGRAPHIC_SUBFAMILY, name_id::SUBFAMILY),
                    weight: face.weight().to_number(),
                    stretch: face.width().to_number(),
                    style: match face.style() {
                        ttf_parser::Style::Normal => 0,
                        ttf_parser::Style::Oblique => 1,
                        ttf_parser::Style::Italic => 2,
                    },
                });
            }
        }
        c
    })
}

impl FontRec {
    fn face(&self) -> Option<Face<'static>> {
        Face::parse(file_data(&self.path)?, self.index).ok()
    }
    fn has(&self, c: u32) -> bool {
        self.face().zip(char::from_u32(c)).is_some_and(|(f, c)| f.glyph_index(c).is_some())
    }
}

/// Schnitte einer Familie, der passendste zuerst: Breite, dann Stil, dann Strichstärke
fn matching(family: &Family, weight: u32, stretch: u32, style: u32) -> Vec<usize> {
    let mut v = family.fonts.clone();
    v.sort_by_key(|&i| {
        let f = &catalog().fonts[i];
        let slant = match (style, f.style) {
            (a, b) if a == b => 0,
            (0, _) | (_, 0) => 2,
            _ => 1, // kursiv und schräggestellt vertreten einander
        };
        ((f.stretch as i32 - stretch as i32).abs(), slant, (f.weight as i32 - weight as i32).abs())
    });
    v
}

// ---- COM-Objekte ------------------------------------------------------------------------------------

enum Data {
    Factory,
    Collection,
    Family(usize),
    /// Liste von Schnitten (GetMatchingFonts)
    List(Vec<usize>),
    Font(usize),
    Strings(Names),
    Face {
        path: PathBuf,
        index: u32,
        simulations: u32,
    },
    /// Der Schlüssel einer lokalen Datei ist ihr Windows-Pfad mit Nullzeichen
    File {
        key: Box<[u16]>,
    },
    Loader,
    Stream(PathBuf),
    Interop,
    Fallback,
}
#[repr(C)]
struct Obj {
    vtbl: *const usize,
    refs: AtomicU32,
    data: Data,
}

struct Vtbl<const N: usize>([*const (); N]);
// SAFETY: unveränderliche Tabellen von Funktionsadressen
unsafe impl<const N: usize> Sync for Vtbl<N> {}

/// Tabelle einer Schnittstelle: Methoden hinter IUnknown mit der Zahl ihrer 32-Bit-Argumentplätze
macro_rules! vtable {
    ($name:ident, $argc:ident, $n:literal, [$($f:expr => $a:literal),* $(,)?]) => {
        static $name: Vtbl<$n> = Vtbl([qi as *const (), add as *const (), rel as *const (), $($f as *const ()),*]);
        const $argc: [u8; $n] = [3, 1, 1, $($a),*];
    };
}

vtable!(FACTORY, FACTORY_ARGC, 31, [
    get_system_collection => 3,
    missing => 5,
    missing => 2,
    missing => 2,
    create_file_reference => 4,
    missing => 5,
    create_font_face => 7,
    missing => 2,
    missing => 3,
    missing => 7,
    missing => 2,
    missing => 2,
    missing => 9,
    missing => 2,
    get_gdi_interop => 2,
    missing => 7,
    missing => 10,
    missing => 3,
    missing => 2,
    missing => 5,
    missing => 9,
    // IDWriteFactory1
    missing => 3,
    missing => 8,
    // IDWriteFactory2
    get_fallback => 2,
    missing => 2,
    missing => 9,
    missing => 9,
    missing => 10,
]);
vtable!(COLLECTION, COLLECTION_ARGC, 7, [
    family_count => 1,
    get_family => 3,
    find_family => 4,
    font_from_face => 3,
]);
vtable!(FAMILY, FAMILY_ARGC, 9, [
    list_collection => 2,
    list_count => 1,
    list_font => 3,
    family_names => 2,
    first_matching => 5,
    all_matching => 5,
]);
vtable!(FONT, FONT_ARGC, 19, [
    font_family => 2,
    font_weight => 1,
    font_stretch => 1,
    font_style => 1,
    font_symbol => 1,
    font_face_names => 2,
    font_info_strings => 4,
    font_simulations => 1,
    font_metrics => 2,
    font_has_character => 3,
    font_create_face => 2,
    // IDWriteFont1
    font_metrics1 => 2,
    font_panose => 2,
    font_ranges => 4,
    font_mono => 1,
    // IDWriteFont2
    font_color => 1,
]);
vtable!(STRINGS, STRINGS_ARGC, 9, [
    strings_count => 1,
    strings_find => 4,
    strings_locale_len => 3,
    strings_locale => 4,
    strings_len => 3,
    strings_get => 4,
]);
vtable!(FACE, FACE_ARGC, 18, [
    face_type => 1,
    face_files => 3,
    face_index => 1,
    face_simulations => 1,
    face_symbol => 1,
    face_metrics => 2,
    face_glyph_count => 1,
    face_glyph_metrics => 5,
    face_glyph_indices => 4,
    face_table => 6,
    face_release_table => 2,
    missing => 9,
    missing => 6,
    missing => 5,
    missing => 9,
]);
vtable!(FILE, FILE_ARGC, 6, [
    file_key => 3,
    file_loader => 2,
    file_analyze => 5,
]);
vtable!(LOADER, LOADER_ARGC, 7, [
    loader_stream => 4,
    loader_path_len => 4,
    loader_path => 5,
    loader_time => 4,
]);
vtable!(STREAM, STREAM_ARGC, 7, [
    stream_read => 5,
    stream_release => 2,
    stream_size => 2,
    stream_time => 2,
]);
/// 32 Bit: Lage und Größe sind je zwei Wörter
static STREAM32: Vtbl<7> = Vtbl([
    qi as *const (),
    add as *const (),
    rel as *const (),
    stream_read32 as *const (),
    stream_release as *const (),
    stream_size as *const (),
    stream_time as *const (),
]);
const STREAM32_ARGC: [u8; 7] = [3, 1, 1, 7, 2, 2, 2];
vtable!(INTEROP, INTEROP_ARGC, 8, [
    interop_from_logfont => 3,
    interop_to_logfont => 4,
    interop_face_to_logfont => 3,
    interop_from_hdc => 3,
    missing => 5,
]);
vtable!(FALLBACK, FALLBACK_ARGC, 4, [map_characters => 12]);

const fn guid(d1: u32, d2: u16, d3: u16, d4: u64) -> [u8; 16] {
    let (a, b, c, d) = (d1.to_le_bytes(), d2.to_le_bytes(), d3.to_le_bytes(), d4.to_be_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}
const IUNKNOWN: [u8; 16] = guid(0, 0, 0, 0xC000_0000_0000_0046);
const IFACTORY: [u8; 16] = guid(0xB859_EE5A, 0xD838, 0x4B5B, 0xA2E8_1ADC_7D93_DB48);
const IFACTORY1: [u8; 16] = guid(0x3057_2F99, 0xDAC6, 0x41DB, 0xA16E_0486_307E_606A);
const IFACTORY2: [u8; 16] = guid(0x0439_FC60, 0xCA44, 0x4994, 0x8DEE_3A9A_F7B7_32EC);
const ICOLLECTION: [u8; 16] = guid(0xA84C_EE02, 0x3EEA, 0x4EEE, 0xA827_87C1_A02A_0FCC);
const IFAMILY: [u8; 16] = guid(0xDA20_D8EF, 0x812A, 0x4C43, 0x9802_62EC_4ABD_7ADD);
const ILIST: [u8; 16] = guid(0x1A0D_8438, 0x1D97, 0x4EC1, 0xAEF9_A2FB_86ED_6ACB);
const IFONT: [u8; 16] = guid(0xACD1_6696, 0x8C14, 0x4F5D, 0x877E_FE3F_C1D3_2737);
const IFONT1: [u8; 16] = guid(0xACD1_6696, 0x8C14, 0x4F5D, 0x877E_FE3F_C1D3_2738);
const IFONT2: [u8; 16] = guid(0x2974_8ED6, 0x8C9C, 0x4A6A, 0xBE0B_D912_E853_8944);
const IFACE: [u8; 16] = guid(0x5F49_804D, 0x7024, 0x4D43, 0xBFA9_D259_84F5_3849);
const ISTRINGS: [u8; 16] = guid(0x0825_6209, 0x099A, 0x4B34, 0xB86D_C22B_110E_7771);
const IFILE: [u8; 16] = guid(0x739D_886A, 0xCEF5, 0x47DC, 0x8769_1A8B_41BE_BBB0);
const ILOADER: [u8; 16] = guid(0x727C_AD4E, 0xD6AF, 0x4C9E, 0x8A08_D695_B11C_AA49);
const ILOCAL: [u8; 16] = guid(0xB2D9_F3EC, 0xC9FE, 0x4A11, 0xA2EC_D862_08F7_C0A2);
const ISTREAM: [u8; 16] = guid(0x6D48_65FE, 0x0AB8, 0x4D91, 0x8F62_5DD6_BE34_A3E0);
const IINTEROP: [u8; 16] = guid(0x1EDD_9491, 0x9853, 0x4299, 0x898F_6432_983B_6F3A);
const IFALLBACK: [u8; 16] = guid(0xEFA0_08F9, 0xF7A1, 0x48BF, 0xB05C_F224_713C_C0FF);

impl Data {
    fn vtable(&self) -> (&'static [*const ()], &'static [u8]) {
        match self {
            Data::Factory => (&FACTORY.0, &FACTORY_ARGC),
            Data::Collection => (&COLLECTION.0, &COLLECTION_ARGC),
            Data::Family(_) | Data::List(_) => (&FAMILY.0, &FAMILY_ARGC),
            Data::Font(_) => (&FONT.0, &FONT_ARGC),
            Data::Strings(_) => (&STRINGS.0, &STRINGS_ARGC),
            Data::Face { .. } => (&FACE.0, &FACE_ARGC),
            Data::File { .. } => (&FILE.0, &FILE_ARGC),
            Data::Loader => (&LOADER.0, &LOADER_ARGC),
            Data::Stream(_) if wow::active() => (&STREAM32.0, &STREAM32_ARGC),
            Data::Stream(_) => (&STREAM.0, &STREAM_ARGC),
            Data::Interop => (&INTEROP.0, &INTEROP_ARGC),
            Data::Fallback => (&FALLBACK.0, &FALLBACK_ARGC),
        }
    }
    fn interfaces(&self) -> &'static [[u8; 16]] {
        match self {
            Data::Factory => &[IFACTORY, IFACTORY1, IFACTORY2],
            Data::Collection => &[ICOLLECTION],
            Data::Family(_) => &[IFAMILY, ILIST],
            Data::List(_) => &[ILIST],
            Data::Font(_) => &[IFONT, IFONT1, IFONT2],
            Data::Strings(_) => &[ISTRINGS],
            Data::Face { .. } => &[IFACE],
            Data::File { .. } => &[IFILE],
            Data::Loader => &[ILOADER, ILOCAL],
            Data::Stream(_) => &[ISTREAM],
            Data::Interop => &[IINTEROP],
            Data::Fallback => &[IFALLBACK],
        }
    }
}

fn new(data: Data) -> usize {
    let (methods, argc) = data.vtable();
    let vtbl = if wow::active() { wow::com_vtable(methods, argc) as *const usize } else { methods.as_ptr() as *const usize };
    Box::into_raw(Box::new(Obj { vtbl, refs: AtomicU32::new(1), data })) as usize
}
/// Neues Objekt an den Aufrufer geben
unsafe fn give(out: *mut u8, data: Data) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, new(data));
    S_OK
}
unsafe fn fail(out: *mut u8, e: HResult) -> HResult {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    e
}
unsafe fn data<'a>(this: usize) -> &'a Data {
    &(*(this as *const Obj)).data
}
/// Objekt, das ein Programm als Argument übergibt: nur eigene, erkennbar an der Methodentabelle
unsafe fn ours<'a>(p: usize) -> Option<&'a Data> {
    if p == 0 {
        return None;
    }
    let vt = wow::get_ptr(p as *const u8);
    let face = Data::Face { path: PathBuf::new(), index: 0, simulations: 0 };
    let kinds = [Data::Collection, Data::Family(0), Data::Font(0), Data::Loader, Data::File { key: Box::new([]) }, face];
    let known = kinds.iter().any(|k| {
        let (m, a) = k.vtable();
        vt == if wow::active() { wow::com_vtable(m, a) } else { m.as_ptr() as usize }
    });
    known.then(|| data(p))
}

unsafe extern "win64" fn qi(this: usize, iid: *const [u8; 16], out: *mut u8) -> HResult {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let id = iid.read_unaligned();
    if id == IUNKNOWN || data(this).interfaces().contains(&id) {
        add(this);
        wow::put_ptr(out, this);
        S_OK
    } else {
        fail(out, E_NOINTERFACE)
    }
}
unsafe extern "win64" fn add(this: usize) -> u32 {
    (*(this as *const Obj)).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn rel(this: usize) -> u32 {
    let n = (*(this as *const Obj)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(this as *mut Obj));
    }
    n
}
/// Methode, die es noch nicht gibt (KI-PE-054)
extern "win64" fn missing() -> HResult {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| eprintln!("nocta-pe: Programm will Text mit DirectWrite setzen; das gibt es noch nicht (KI-PE-054)"));
    E_NOTIMPL
}

// ---- Fabrik -------------------------------------------------------------------------------------------

unsafe extern "win64" fn DWriteCreateFactory(_kind: u32, iid: *const [u8; 16], out: *mut u8) -> HResult {
    let f = new(Data::Factory);
    let r = qi(f, iid, out);
    rel(f);
    r
}
unsafe extern "win64" fn get_system_collection(_this: usize, out: *mut u8, _update: i32) -> HResult {
    give(out, Data::Collection)
}
unsafe extern "win64" fn get_gdi_interop(_this: usize, out: *mut u8) -> HResult {
    give(out, Data::Interop)
}
unsafe extern "win64" fn get_fallback(_this: usize, out: *mut u8) -> HResult {
    give(out, Data::Fallback)
}
fn file_for(path: &Path) -> Data {
    Data::File { key: paths::to_windows(path).encode_utf16().chain([0]).collect() }
}
/// Eine fehlende Datei fällt wie unter Windows erst beim Lesen auf
unsafe extern "win64" fn create_file_reference(_this: usize, path: *const u16, _time: usize, out: *mut u8) -> HResult {
    match fs::str_w(path) {
        Some(p) => give(out, Data::File { key: p.encode_utf16().chain([0]).collect() }),
        None => fail(out, E_INVALIDARG),
    }
}
fn key_path(key: &[u16]) -> Option<PathBuf> {
    paths::to_unix(&String::from_utf16_lossy(key.strip_suffix(&[0]).unwrap_or(key))).ok()
}
unsafe extern "win64" fn create_font_face(
    _this: usize,
    _kind: u32,
    n: u32,
    files: *const u8,
    index: u32,
    simulations: u32,
    out: *mut u8,
) -> HResult {
    if n != 1 || files.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let Some(Data::File { key }) = ours(wow::get_ptr(files)) else { return fail(out, E_NOTIMPL) };
    let Some(path) = key_path(key) else { return fail(out, DWRITE_E_FILENOTFOUND) };
    let Some(d) = file_data(&path) else { return fail(out, DWRITE_E_FILENOTFOUND) };
    if Face::parse(d, index).is_err() {
        return fail(out, DWRITE_E_FILEFORMAT);
    }
    give(out, Data::Face { path, index, simulations })
}

// ---- Sammlung und Familien -----------------------------------------------------------------------------

extern "win64" fn family_count(_this: usize) -> u32 {
    catalog().families.len() as u32
}
unsafe extern "win64" fn get_family(_this: usize, i: u32, out: *mut u8) -> HResult {
    if i as usize >= catalog().families.len() {
        return fail(out, E_INVALIDARG);
    }
    give(out, Data::Family(i as usize))
}
unsafe extern "win64" fn find_family(_this: usize, name: *const u16, index: *mut u32, exists: *mut i32) -> HResult {
    if index.is_null() || exists.is_null() {
        return E_POINTER;
    }
    let name = fs::str_w(name).unwrap_or_default().to_lowercase();
    let i = catalog().families.iter().position(|f| f.names.iter().any(|(_, n)| n.to_lowercase() == name));
    index.write_unaligned(i.map_or(u32::MAX, |i| i as u32));
    exists.write_unaligned(i.is_some() as i32);
    S_OK
}
unsafe extern "win64" fn font_from_face(_this: usize, face: usize, out: *mut u8) -> HResult {
    let Some(Data::Face { path, index, .. }) = ours(face) else { return fail(out, E_INVALIDARG) };
    match catalog().fonts.iter().position(|f| f.path == *path && f.index == *index) {
        Some(i) => give(out, Data::Font(i)),
        None => fail(out, DWRITE_E_NOFONT),
    }
}

unsafe fn members<'a>(this: usize) -> &'a [usize] {
    match data(this) {
        Data::Family(f) => &catalog().families[*f].fonts,
        Data::List(l) => l,
        _ => &[],
    }
}
unsafe extern "win64" fn list_collection(_this: usize, out: *mut u8) -> HResult {
    give(out, Data::Collection)
}
unsafe extern "win64" fn list_count(this: usize) -> u32 {
    members(this).len() as u32
}
unsafe extern "win64" fn list_font(this: usize, i: u32, out: *mut u8) -> HResult {
    match members(this).get(i as usize) {
        Some(&f) => give(out, Data::Font(f)),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe fn family_of<'a>(this: usize) -> Option<&'a Family> {
    match data(this) {
        Data::Family(f) => catalog().families.get(*f),
        _ => None,
    }
}
unsafe extern "win64" fn family_names(this: usize, out: *mut u8) -> HResult {
    match family_of(this) {
        Some(f) => give(out, Data::Strings(f.names.clone())),
        None => fail(out, E_NOTIMPL),
    }
}
unsafe extern "win64" fn first_matching(this: usize, weight: u32, stretch: u32, style: u32, out: *mut u8) -> HResult {
    match family_of(this).and_then(|f| matching(f, weight, stretch, style).first().copied()) {
        Some(i) => give(out, Data::Font(i)),
        None => fail(out, DWRITE_E_NOFONT),
    }
}
unsafe extern "win64" fn all_matching(this: usize, weight: u32, stretch: u32, style: u32, out: *mut u8) -> HResult {
    match family_of(this) {
        Some(f) => give(out, Data::List(matching(f, weight, stretch, style))),
        None => fail(out, E_NOTIMPL),
    }
}

// ---- Schnitt ----------------------------------------------------------------------------------------------

unsafe fn rec<'a>(this: usize) -> &'a FontRec {
    let Data::Font(i) = data(this) else { unreachable!("Methodentabelle gehört zu Data::Font") };
    &catalog().fonts[*i]
}
unsafe extern "win64" fn font_family(this: usize, out: *mut u8) -> HResult {
    give(out, Data::Family(rec(this).family))
}
unsafe extern "win64" fn font_weight(this: usize) -> u32 {
    rec(this).weight as u32
}
unsafe extern "win64" fn font_stretch(this: usize) -> u32 {
    rec(this).stretch as u32
}
unsafe extern "win64" fn font_style(this: usize) -> u32 {
    rec(this).style
}
/// Symbolschrift: eigene Zeichentabelle (Windows-Plattform, Kodierung 0)
fn is_symbol(f: &Face) -> bool {
    f.tables().cmap.is_some_and(|c| c.subtables.into_iter().any(|s| s.platform_id == PlatformId::Windows && s.encoding_id == 0))
}
unsafe extern "win64" fn font_symbol(this: usize) -> i32 {
    rec(this).face().is_some_and(|f| is_symbol(&f)) as i32
}
unsafe extern "win64" fn font_face_names(this: usize, out: *mut u8) -> HResult {
    let mut n = rec(this).faces.clone();
    if n.is_empty() {
        n.push(("en-us".into(), "Regular".into()));
    }
    give(out, Data::Strings(n))
}
/// DWRITE_INFORMATIONAL_STRING_ID 1–18 → Nummer in der Tabelle „name“
const INFO: [u16; 18] = [0, 5, 7, 8, 9, 12, 10, 11, 13, 14, 1, 2, 16, 17, 19, 4, 6, 20];
unsafe extern "win64" fn font_info_strings(this: usize, id: u32, out: *mut u8, exists: *mut i32) -> HResult {
    if exists.is_null() || out.is_null() {
        return E_POINTER;
    }
    let n = INFO.get((id as usize).wrapping_sub(1)).zip(rec(this).face()).map(|(id, f)| names(&f, *id)).unwrap_or_default();
    exists.write_unaligned(!n.is_empty() as i32);
    if n.is_empty() {
        return fail(out, S_OK);
    }
    give(out, Data::Strings(n))
}
extern "win64" fn font_simulations(_this: usize) -> u32 {
    0
}
/// DWRITE_FONT_METRICS (20 Byte)
unsafe fn put_metrics(f: &Face, out: *mut u8) {
    let line = |m: Option<ttf_parser::LineMetrics>| m.map_or((0, 0), |m| (m.position, m.thickness));
    let (under, strike) = (line(f.underline_metrics()), line(f.strikeout_metrics()));
    let v: [i16; 10] = [
        f.units_per_em() as i16,
        f.ascender(),
        f.descender().saturating_neg(),
        f.line_gap(),
        f.capital_height().unwrap_or(0),
        f.x_height().unwrap_or(0),
        under.0,
        under.1,
        strike.0,
        strike.1,
    ];
    (out as *mut [i16; 10]).write_unaligned(v);
}
unsafe extern "win64" fn font_metrics(this: usize, out: *mut u8) {
    if let Some(f) = rec(this).face() {
        put_metrics(&f, out);
    }
}
/// DWRITE_FONT_METRICS1: dazu Umriss aller Zeichen, Tief- und Hochstellung, feste Breite
unsafe extern "win64" fn font_metrics1(this: usize, out: *mut u8) {
    let Some(f) = rec(this).face() else { return };
    put_metrics(&f, out);
    let b = f.global_bounding_box();
    let sub = f.subscript_metrics().map_or([0; 4], |m| [m.x_offset, -m.y_offset, m.x_size, m.y_size]);
    let sup = f.superscript_metrics().map_or([0; 4], |m| [m.x_offset, m.y_offset, m.x_size, m.y_size]);
    (out.add(20) as *mut [i16; 4]).write_unaligned([b.x_min, b.y_max, b.x_max, b.y_min]);
    (out.add(28) as *mut [[i16; 4]; 2]).write_unaligned([sub, sup]);
    (out.add(44) as *mut i32).write_unaligned(f.tables().os2.is_some() as i32); // hasTypographicMetrics
}
unsafe extern "win64" fn font_panose(this: usize, out: *mut u8) {
    let os2 = rec(this).face().and_then(|f| f.raw_face().table(Tag::from_bytes(b"OS/2")));
    let mut p = [0u8; 10];
    if let Some(b) = os2.and_then(|t| t.get(32..42)) {
        p.copy_from_slice(b);
    }
    (out as *mut [u8; 10]).write_unaligned(p);
}
fn ranges(f: &Face) -> Vec<[u32; 2]> {
    let mut cps = Vec::new();
    for s in f.tables().cmap.iter().flat_map(|c| c.subtables).filter(|s| s.is_unicode()) {
        s.codepoints(|c| cps.push(c));
    }
    cps.sort_unstable();
    cps.dedup();
    let mut v: Vec<[u32; 2]> = Vec::new();
    for c in cps {
        match v.last_mut() {
            Some(r) if r[1] + 1 == c => r[1] = c,
            _ => v.push([c, c]),
        }
    }
    v
}
unsafe extern "win64" fn font_ranges(this: usize, max: u32, out: *mut [u32; 2], count: *mut u32) -> HResult {
    let v = rec(this).face().map(|f| ranges(&f)).unwrap_or_default();
    if count.is_null() {
        return E_POINTER;
    }
    count.write_unaligned(v.len() as u32);
    if !out.is_null() {
        std::ptr::copy_nonoverlapping(v.as_ptr() as *const u8, out as *mut u8, 8 * v.len().min(max as usize));
    }
    if (max as usize) < v.len() {
        E_BUFFER
    } else {
        S_OK
    }
}
unsafe extern "win64" fn font_mono(this: usize) -> i32 {
    rec(this).face().is_some_and(|f| f.is_monospaced()) as i32
}
unsafe extern "win64" fn font_color(this: usize) -> i32 {
    let has = |f: Face| [b"COLR", b"CBDT", b"sbix", b"SVG "].iter().any(|t| f.raw_face().table(Tag::from_bytes(t)).is_some());
    rec(this).face().is_some_and(has) as i32
}
unsafe extern "win64" fn font_has_character(this: usize, c: u32, exists: *mut i32) -> HResult {
    if exists.is_null() {
        return E_POINTER;
    }
    exists.write_unaligned(rec(this).has(c) as i32);
    S_OK
}
unsafe extern "win64" fn font_create_face(this: usize, out: *mut u8) -> HResult {
    let r = rec(this);
    give(out, Data::Face { path: r.path.clone(), index: r.index, simulations: 0 })
}

// ---- Namenslisten --------------------------------------------------------------------------------------------

unsafe fn strings<'a>(this: usize) -> &'a [(String, String)] {
    match data(this) {
        Data::Strings(s) => s,
        _ => &[],
    }
}
unsafe extern "win64" fn strings_count(this: usize) -> u32 {
    strings(this).len() as u32
}
unsafe extern "win64" fn strings_find(this: usize, locale: *const u16, index: *mut u32, exists: *mut i32) -> HResult {
    if index.is_null() || exists.is_null() {
        return E_POINTER;
    }
    let l = fs::str_w(locale).unwrap_or_default();
    let i = strings(this).iter().position(|s| s.0.eq_ignore_ascii_case(&l));
    index.write_unaligned(i.map_or(u32::MAX, |i| i as u32));
    exists.write_unaligned(i.is_some() as i32);
    S_OK
}
unsafe fn put_len(s: Option<&String>, len: *mut u32) -> HResult {
    if len.is_null() {
        return E_POINTER;
    }
    len.write_unaligned(s.map_or(u32::MAX, |s| s.encode_utf16().count() as u32));
    if s.is_some() {
        S_OK
    } else {
        E_INVALIDARG
    }
}
unsafe fn put_text(s: Option<&String>, buf: *mut u16, size: u32) -> HResult {
    let Some(s) = s else { return E_INVALIDARG };
    if buf.is_null() || size as usize <= s.encode_utf16().count() {
        return E_BUFFER;
    }
    fs::put_w(s, buf, size);
    S_OK
}
unsafe extern "win64" fn strings_locale_len(this: usize, i: u32, len: *mut u32) -> HResult {
    put_len(strings(this).get(i as usize).map(|s| &s.0), len)
}
unsafe extern "win64" fn strings_locale(this: usize, i: u32, buf: *mut u16, size: u32) -> HResult {
    put_text(strings(this).get(i as usize).map(|s| &s.0), buf, size)
}
unsafe extern "win64" fn strings_len(this: usize, i: u32, len: *mut u32) -> HResult {
    put_len(strings(this).get(i as usize).map(|s| &s.1), len)
}
unsafe extern "win64" fn strings_get(this: usize, i: u32, buf: *mut u16, size: u32) -> HResult {
    put_text(strings(this).get(i as usize).map(|s| &s.1), buf, size)
}

// ---- Schriftseite (IDWriteFontFace) -----------------------------------------------------------------------------

unsafe fn parsed(this: usize) -> Option<Face<'static>> {
    let Data::Face { path, index, .. } = data(this) else { return None };
    Face::parse(file_data(path)?, *index).ok()
}
/// DWRITE_FONT_FACE_TYPE: CFF 0, TRUETYPE 1, OPENTYPE_COLLECTION 2
unsafe extern "win64" fn face_type(this: usize) -> u32 {
    let Data::Face { path, .. } = data(this) else { return 0 };
    match file_data(path) {
        Some(d) if d.starts_with(b"ttcf") => 2,
        Some(d) if d.starts_with(b"OTTO") => 0,
        _ => 1,
    }
}
unsafe extern "win64" fn face_files(this: usize, n: *mut u32, out: *mut u8) -> HResult {
    if n.is_null() {
        return E_POINTER;
    }
    let have = n.read_unaligned();
    n.write_unaligned(1);
    if out.is_null() {
        return S_OK;
    }
    let Data::Face { path, .. } = data(this) else { return E_INVALIDARG };
    if have == 0 {
        return E_INVALIDARG;
    }
    give(out, file_for(path))
}
unsafe extern "win64" fn face_index(this: usize) -> u32 {
    let Data::Face { index, .. } = data(this) else { return 0 };
    *index
}
unsafe extern "win64" fn face_simulations(this: usize) -> u32 {
    let Data::Face { simulations, .. } = data(this) else { return 0 };
    *simulations
}
unsafe extern "win64" fn face_symbol(this: usize) -> i32 {
    parsed(this).is_some_and(|f| is_symbol(&f)) as i32
}
unsafe extern "win64" fn face_metrics(this: usize, out: *mut u8) {
    if let Some(f) = parsed(this) {
        put_metrics(&f, out);
    }
}
unsafe extern "win64" fn face_glyph_count(this: usize) -> u16 {
    parsed(this).map_or(0, |f| f.number_of_glyphs())
}
/// DWRITE_GLYPH_METRICS (28 Byte) in Entwurfseinheiten
unsafe extern "win64" fn face_glyph_metrics(this: usize, glyphs: *const u16, n: u32, out: *mut u8, _sideways: i32) -> HResult {
    let Some(f) = parsed(this).filter(|_| !glyphs.is_null() && !out.is_null()) else { return E_INVALIDARG };
    for i in 0..n as usize {
        let g = GlyphId(glyphs.add(i).read_unaligned());
        if g.0 >= f.number_of_glyphs() {
            return E_INVALIDARG;
        }
        let adv = f.glyph_hor_advance(g).unwrap_or(0) as i32;
        let height = f.glyph_ver_advance(g).map_or(f.ascender() as i32 - f.descender() as i32, |h| h as i32);
        let origin = f.glyph_y_origin(g).unwrap_or(f.ascender()) as i32;
        let v = match f.glyph_bounding_box(g) {
            Some(b) => {
                let (l, r, t, u) = (b.x_min as i32, b.x_max as i32, b.y_max as i32, b.y_min as i32);
                [l, adv, adv - r, origin - t, height, height - origin + u, origin]
            }
            None => [0, adv, adv, 0, height, height, origin], // leeres Zeichen
        };
        (out.add(28 * i) as *mut [i32; 7]).write_unaligned(v);
    }
    S_OK
}
unsafe extern "win64" fn face_glyph_indices(this: usize, cps: *const u32, n: u32, out: *mut u16) -> HResult {
    let Some(f) = parsed(this).filter(|_| n == 0 || !cps.is_null() && !out.is_null()) else { return E_INVALIDARG };
    for i in 0..n as usize {
        let g = char::from_u32(cps.add(i).read_unaligned()).and_then(|c| f.glyph_index(c));
        out.add(i).write_unaligned(g.map_or(0, |g| g.0));
    }
    S_OK
}
/// Daten für das Programm: 64 Bit direkt in der eingeblendeten Datei; 32-Bit-Programme bekommen eine
/// Kopie unter 2 GiB. Rückgabe: (Zeiger, Kennung zum Freigeben)
unsafe fn expose(d: &'static [u8]) -> (usize, usize) {
    if !wow::active() {
        return (d.as_ptr() as usize, 0);
    }
    let p = heap::malloc(d.len().max(1));
    std::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len());
    (p as usize, p as usize)
}
unsafe extern "win64" fn face_table(this: usize, tag: u32, out: *mut u8, size: *mut u32, ctx: *mut u8, exists: *mut i32) -> HResult {
    if out.is_null() || size.is_null() || ctx.is_null() || exists.is_null() {
        return E_POINTER;
    }
    // DWRITE_MAKE_OPENTYPE_TAG: erstes Zeichen im niedrigsten Byte
    let t = parsed(this).and_then(|f| f.raw_face().table(Tag::from_bytes(&tag.to_le_bytes())));
    let (p, c) = t.map_or((0, 0), |d| expose(d));
    wow::put_ptr(out, p);
    wow::put_ptr(ctx, c);
    size.write_unaligned(t.map_or(0, |d| d.len() as u32));
    exists.write_unaligned(t.is_some() as i32);
    S_OK
}
unsafe extern "win64" fn face_release_table(_this: usize, ctx: usize) {
    if ctx != 0 {
        heap::free(ctx as *mut u8);
    }
}

// ---- Dateien ----------------------------------------------------------------------------------------------------

unsafe extern "win64" fn file_key(this: usize, key: *mut u8, size: *mut u32) -> HResult {
    let Data::File { key: k } = data(this) else { return E_INVALIDARG };
    if key.is_null() || size.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(key, k.as_ptr() as usize);
    size.write_unaligned(2 * k.len() as u32);
    S_OK
}
unsafe extern "win64" fn file_loader(_this: usize, out: *mut u8) -> HResult {
    give(out, Data::Loader)
}
/// Art der Datei: CFF 1, TRUETYPE 2, OPENTYPE_COLLECTION 3; Art der Seite wie [`face_type`]
unsafe extern "win64" fn file_analyze(this: usize, supported: *mut i32, kind: *mut u32, face: *mut u32, n: *mut u32) -> HResult {
    if supported.is_null() || kind.is_null() || n.is_null() {
        return E_POINTER;
    }
    let Data::File { key } = data(this) else { return E_INVALIDARG };
    let Some(d) = key_path(key).and_then(|p| file_data(&p)) else { return DWRITE_E_FILENOTFOUND };
    let ok = Face::parse(d, 0).is_ok();
    let (k, f) = match d {
        _ if !ok => (0, 7), // UNKNOWN
        _ if d.starts_with(b"ttcf") => (3, 2),
        _ if d.starts_with(b"OTTO") => (1, 0),
        _ => (2, 1),
    };
    supported.write_unaligned(ok as i32);
    kind.write_unaligned(k);
    if !face.is_null() {
        face.write_unaligned(f);
    }
    n.write_unaligned(if ok { ttf_parser::fonts_in_collection(d).unwrap_or(1) } else { 0 });
    S_OK
}

unsafe fn key<'a>(key: *const u16, size: u32) -> &'a [u16] {
    if key.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(key, size as usize / 2)
    }
}
unsafe extern "win64" fn loader_stream(_this: usize, k: *const u16, size: u32, out: *mut u8) -> HResult {
    match key_path(key(k, size)).filter(|p| file_data(p).is_some()) {
        Some(p) => give(out, Data::Stream(p)),
        None => fail(out, DWRITE_E_FILENOTFOUND),
    }
}
unsafe extern "win64" fn loader_path_len(_this: usize, k: *const u16, size: u32, len: *mut u32) -> HResult {
    let k = key(k, size);
    if len.is_null() || k.is_empty() {
        return E_INVALIDARG;
    }
    len.write_unaligned(k.len() as u32 - 1);
    S_OK
}
unsafe extern "win64" fn loader_path(_this: usize, k: *const u16, size: u32, buf: *mut u16, max: u32) -> HResult {
    let k = key(k, size);
    if buf.is_null() || k.is_empty() {
        return E_INVALIDARG;
    }
    if (max as usize) < k.len() {
        return E_BUFFER;
    }
    std::ptr::copy_nonoverlapping(k.as_ptr(), buf, k.len());
    S_OK
}
fn modified(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).ok().map(|m| fs::filetime(m.mtime(), m.mtime_nsec()))
}
unsafe extern "win64" fn loader_time(_this: usize, k: *const u16, size: u32, out: *mut u64) -> HResult {
    match key_path(key(k, size)).and_then(|p| modified(&p)) {
        Some(t) if !out.is_null() => {
            out.write_unaligned(t);
            S_OK
        }
        _ => DWRITE_E_FILENOTFOUND,
    }
}
unsafe fn stream_file<'a>(this: usize) -> Option<&'a Path> {
    match data(this) {
        Data::Stream(p) => Some(p),
        _ => None,
    }
}
unsafe extern "win64" fn stream_read(this: usize, out: *mut u8, at: u64, n: u64, ctx: *mut u8) -> HResult {
    if out.is_null() || ctx.is_null() {
        return E_POINTER;
    }
    let d = stream_file(this).and_then(file_data);
    let Some(d) = d.and_then(|d| d.get(at as usize..at.checked_add(n)? as usize)) else { return fail(out, DWRITE_E_FILEFORMAT) };
    let (p, c) = expose(d);
    wow::put_ptr(out, p);
    wow::put_ptr(ctx, c);
    S_OK
}
unsafe extern "win64" fn stream_read32(this: usize, out: *mut u8, al: u32, ah: u32, nl: u32, nh: u32, ctx: *mut u8) -> HResult {
    stream_read(this, out, (ah as u64) << 32 | al as u64, (nh as u64) << 32 | nl as u64, ctx)
}
unsafe extern "win64" fn stream_release(this: usize, ctx: usize) {
    face_release_table(this, ctx);
}
unsafe extern "win64" fn stream_size(this: usize, out: *mut u64) -> HResult {
    match stream_file(this).and_then(file_data) {
        Some(d) if !out.is_null() => {
            out.write_unaligned(d.len() as u64);
            S_OK
        }
        _ => DWRITE_E_FILENOTFOUND,
    }
}
unsafe extern "win64" fn stream_time(this: usize, out: *mut u64) -> HResult {
    match stream_file(this).and_then(modified) {
        Some(t) if !out.is_null() => {
            out.write_unaligned(t);
            S_OK
        }
        _ => DWRITE_E_FILENOTFOUND,
    }
}

// ---- GDI ------------------------------------------------------------------------------------------------------------

/// LOGFONTW: Strichstärke bei 16, kursiv bei 20, Name bei 28. Unbekannte Namen (auch „Segoe UI“ und
/// „Consolas“) bekommen die Schrift, mit der GDI sie zeichnet.
unsafe extern "win64" fn interop_from_logfont(_this: usize, lf: *const u8, out: *mut u8) -> HResult {
    if lf.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let name = fs::str_w(lf.add(28) as *const u16).unwrap_or_default().to_lowercase();
    let weight = match (lf.add(16) as *const i32).read_unaligned() {
        0 => 400,
        w => w as u32,
    };
    let c = catalog();
    let known = c.families.iter().find(|f| f.names.iter().any(|(_, n)| n.to_lowercase() == name));
    let found = known.and_then(|f| matching(f, weight, 5, if *lf.add(20) != 0 { 2 } else { 0 }).first().copied()).or_else(|| {
        let p = super::gdi32::face_path(&name, weight >= 600)?;
        c.fonts.iter().position(|f| f.path == p)
    });
    match found {
        Some(i) => give(out, Data::Font(i)),
        None => fail(out, DWRITE_E_NOFONT),
    }
}
unsafe fn put_logfont(r: &FontRec, lf: *mut u8) {
    std::ptr::write_bytes(lf, 0, 92);
    (lf.add(16) as *mut i32).write_unaligned(r.weight as i32);
    *lf.add(20) = (r.style != 0) as u8;
    *lf.add(23) = 1; // DEFAULT_CHARSET
    let name: String = catalog().families[r.family].names[0].1.chars().take(31).collect();
    fs::put_w(&name, lf.add(28) as *mut u16, 32);
}
unsafe extern "win64" fn interop_to_logfont(_this: usize, font: usize, lf: *mut u8, system: *mut i32) -> HResult {
    let Some(Data::Font(i)) = ours(font).filter(|_| !lf.is_null()) else { return E_INVALIDARG };
    put_logfont(&catalog().fonts[*i], lf);
    if !system.is_null() {
        system.write_unaligned(1);
    }
    S_OK
}
unsafe extern "win64" fn interop_face_to_logfont(_this: usize, face: usize, lf: *mut u8) -> HResult {
    let Some(Data::Face { path, index, .. }) = ours(face).filter(|_| !lf.is_null()) else { return E_INVALIDARG };
    match catalog().fonts.iter().find(|f| f.path == *path && f.index == *index) {
        Some(r) => {
            put_logfont(r, lf);
            S_OK
        }
        None => DWRITE_E_NOFONT,
    }
}
unsafe extern "win64" fn interop_from_hdc(_this: usize, hdc: usize, out: *mut u8) -> HResult {
    match super::gdi32::dc_font_path(hdc) {
        Some(path) => give(out, Data::Face { path, index: 0, simulations: 0 }),
        None => fail(out, E_INVALIDARG),
    }
}

// ---- Ersatzschriften -------------------------------------------------------------------------------------------------

/// Erste Schrift mit dem gesuchten Zeichen: Wunschfamilie, dann alle anderen
unsafe extern "win64" fn map_characters(
    _this: usize,
    source: usize,
    at: u32,
    len: u32,
    _collection: usize,
    family: *const u16,
    weight: u32,
    style: u32,
    stretch: u32,
    mapped: *mut u32,
    font: *mut u8,
    scale: *mut f32,
) -> HResult {
    if source == 0 || mapped.is_null() || font.is_null() {
        return E_POINTER;
    }
    // IDWriteTextAnalysisSource::GetTextAtPosition ist die erste Methode hinter IUnknown
    let ps = wow::ptr_size();
    let slots = heap::malloc(16);
    std::ptr::write_bytes(slots, 0, 16);
    let method = wow::get_ptr((wow::get_ptr(source as *const u8) + 3 * ps) as *const u8);
    let r = wow::call_app(method, &[source, at as usize, slots as usize, slots as usize + 8]) as i32;
    let (text, n) = (wow::get_ptr(slots) as *const u16, (slots.add(8) as *const u32).read_unaligned());
    let units: Vec<u16> = if r < 0 || text.is_null() { Vec::new() } else { std::slice::from_raw_parts(text, n.min(len) as usize).to_vec() };
    heap::free(slots);
    if !scale.is_null() {
        scale.write_unaligned(1.0);
    }
    wow::put_ptr(font, 0);
    let chars: Vec<(char, u32)> = char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).map(|c| (c, c.len_utf16() as u32)).collect();
    // Leer- und Steuerzeichen gehören zu jeder Schrift
    let neutral = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{FE00}'..='\u{FE0F}');
    let Some(first) = chars.iter().find(|(c, _)| !neutral(*c)).or(chars.first()) else {
        mapped.write_unaligned(len);
        return S_OK;
    };
    let c = catalog();
    let wish = fs::str_w(family).unwrap_or_default().to_lowercase();
    let mut order: Vec<&Family> = c.families.iter().collect();
    order.sort_by_key(|f| !f.names.iter().any(|(_, n)| n.to_lowercase() == wish));
    let found = order.iter().find_map(|f| matching(f, weight, stretch, style).first().copied().filter(|&i| c.fonts[i].has(first.0 as u32)));
    let covered = |x: char| neutral(x) || found.is_some_and(|i| c.fonts[i].has(x as u32));
    // Ohne passende Schrift gilt das Ergebnis nur für das eine Zeichen
    let n: u32 = match found {
        Some(_) => chars.iter().take_while(|(x, _)| covered(*x)).map(|(_, l)| l).sum(),
        None => chars.iter().take_while(|(x, _)| neutral(*x) || x == &first.0).map(|(_, l)| l).sum(),
    };
    mapped.write_unaligned(n.max(1));
    match found {
        Some(i) => give(font, Data::Font(i)),
        None => S_OK,
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![DWriteCreateFactory]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schnittstellenkennungen() {
        // {B859EE5A-D838-4B5B-A2E8-1ADC7D93DB48}
        assert_eq!(IFACTORY[..8], [0x5A, 0xEE, 0x59, 0xB8, 0x38, 0xD8, 0x5B, 0x4B]);
        assert_eq!(IFACTORY[8..], [0xA2, 0xE8, 0x1A, 0xDC, 0x7D, 0x93, 0xDB, 0x48]);
    }

    #[test]
    fn beste_schnitte_zuerst() {
        for f in &catalog().families {
            let best = matching(f, 700, 5, 0);
            assert_eq!(best.len(), f.fonts.len());
            if let Some(&i) = best.iter().find(|&&i| catalog().fonts[i].weight == 700 && catalog().fonts[i].style == 0) {
                assert_eq!(catalog().fonts[best[0]].weight, catalog().fonts[i].weight, "{}", f.names[0].1);
            }
        }
    }
}
