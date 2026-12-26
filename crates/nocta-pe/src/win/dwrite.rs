#![allow(non_snake_case)]
//! dwrite.dll: Schriften des Systems auflisten und lesen (DirectWrite).
//!
//! Quellen: Microsoft-Dokumentation zu DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection,
//! IDWriteFontFamily, IDWriteFont, IDWriteFontFace, IDWriteLocalizedStrings, IDWriteFontFile,
//! IDWriteLocalFontFileLoader, IDWriteFontFileStream, IDWriteGdiInterop, IDWriteFontFallback;
//! OpenType-Spezifikation (Tabelle „name“).
//!
//! Umgesetzt ist, womit Programme ihre Schriftauswahl füllen, Schriftdateien selbst lesen und Text
//! mit eigenem Satz zeichnen (Skia, Chromium): Familien, Schnitte, Namen, Maße, Zeichenvorrat,
//! Tabellen, Dateipfade, Ersatzschriften, Sammlungen und Dateien aus eigenen Ladern (custom.rs),
//! Umrisse und Glyphenbilder (draw.rs), der Satz mit IDWriteTextFormat, IDWriteTextLayout und
//! IDWriteTextAnalyzer (text.rs). Was fehlt, meldet E_NOTIMPL (KI-PE-054).

mod custom;
mod draw;
pub use draw::run_path;
mod face;
pub mod text;

use super::{fs, heap, paths};
use crate::wow;
use custom::CustomFile;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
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

/// Woher der Inhalt einer Schrift kommt
#[derive(Clone)]
enum Source {
    Local(PathBuf),
    Custom(Arc<CustomFile>),
}
impl Source {
    /// Inhalt der Datei. Bei `Custom` gilt er so lange wie das Objekt, das die Quelle hält.
    fn data(&self) -> Option<&'static [u8]> {
        match self {
            Source::Local(p) => file_data(p),
            Source::Custom(c) => c.data(),
        }
    }
}
impl PartialEq for Source {
    fn eq(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Local(a), Source::Local(b)) => a == b,
            (Source::Custom(a), Source::Custom(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

struct FontRec {
    source: Source,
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

fn family_names_of(face: &Face) -> Names {
    Some(names(face, name_id::TYPOGRAPHIC_FAMILY)).filter(|n| !n.is_empty()).unwrap_or_else(|| names(face, name_id::FAMILY))
}
fn face_names_of(face: &Face) -> Names {
    Some(names(face, name_id::TYPOGRAPHIC_SUBFAMILY)).filter(|n| !n.is_empty()).unwrap_or_else(|| names(face, name_id::SUBFAMILY))
}
/// DWRITE_FONT_STYLE
fn style_of(face: &Face) -> u32 {
    match face.style() {
        ttf_parser::Style::Normal => 0,
        ttf_parser::Style::Oblique => 1,
        ttf_parser::Style::Italic => 2,
    }
}

/// Schriften des Systems
fn catalog() -> &'static Arc<Catalog> {
    static C: OnceLock<Arc<Catalog>> = OnceLock::new();
    C.get_or_init(|| {
        let mut files = Vec::new();
        for d in font_dirs() {
            collect(&d, 0, &mut files);
        }
        files.sort();
        files.dedup();
        Arc::new(Catalog::new(files.into_iter().map(Source::Local)))
    })
}

impl Catalog {
    fn new(files: impl Iterator<Item = Source>) -> Catalog {
        let mut c = Catalog::default();
        for source in files {
            let Some(data) = source.data() else { continue };
            for index in 0..ttf_parser::fonts_in_collection(data).unwrap_or(1) {
                let Ok(face) = Face::parse(data, index) else { continue };
                let fam = family_names_of(&face);
                let Some((_, main)) = fam.first() else { continue };
                let family = c.families.iter().position(|f| f.names[0].1.eq_ignore_ascii_case(main)).unwrap_or_else(|| {
                    c.families.push(Family { names: fam.clone(), fonts: Vec::new() });
                    c.families.len() - 1
                });
                c.families[family].fonts.push(c.fonts.len());
                c.fonts.push(FontRec {
                    source: source.clone(),
                    index,
                    family,
                    faces: face_names_of(&face),
                    weight: face.weight().to_number(),
                    stretch: face.width().to_number(),
                    style: style_of(&face),
                });
            }
        }
        c
    }

    /// Nummer der Familie mit diesem Namen, Groß- und Kleinschreibung egal
    fn find(&self, name: &str) -> Option<usize> {
        let name = name.to_lowercase();
        self.families.iter().position(|f| f.names.iter().any(|(_, n)| n.to_lowercase() == name))
    }

    /// Schnitte einer Familie, der passendste zuerst: Breite, dann Stil, dann Strichstärke
    fn matching(&self, family: &Family, weight: u32, stretch: u32, style: u32) -> Vec<usize> {
        let mut v = family.fonts.clone();
        v.sort_by_key(|&i| {
            let f = &self.fonts[i];
            let slant = match (style, f.style) {
                (a, b) if a == b => 0,
                (0, _) | (_, 0) => 2,
                _ => 1, // kursiv und schräggestellt vertreten einander
            };
            ((f.stretch as i32 - stretch as i32).abs(), slant, (f.weight as i32 - weight as i32).abs())
        });
        v
    }
}

impl FontRec {
    fn face(&self) -> Option<Face<'static>> {
        Face::parse(self.source.data()?, self.index).ok()
    }
    fn has(&self, c: u32) -> bool {
        self.face().zip(char::from_u32(c)).is_some_and(|(f, c)| f.glyph_index(c).is_some())
    }
}

// ---- COM-Objekte ------------------------------------------------------------------------------------

enum Data {
    Factory,
    Collection(Arc<Catalog>),
    Family(Arc<Catalog>, usize),
    /// Liste von Schnitten (GetMatchingFonts)
    List(Arc<Catalog>, Vec<usize>),
    Font(Arc<Catalog>, usize),
    Strings(Names),
    Face {
        source: Source,
        index: u32,
        simulations: u32,
    },
    /// Verweis auf eine Schriftseite (IDWriteFontFaceReference)
    Reference {
        source: Source,
        index: u32,
        simulations: u32,
    },
    /// Der Schlüssel einer lokalen Datei ist ihr Windows-Pfad mit Nullzeichen
    File {
        key: Box<[u16]>,
    },
    /// Datei aus dem Lader eines Programms
    Custom(Arc<CustomFile>),
    Loader,
    Stream(PathBuf),
    Interop,
    Fallback,
    /// Ziffernersatz (IDWriteNumberSubstitution): hat keine eigenen Methoden
    Numbers,
    Params(draw::Params),
    Analysis(draw::Analysis),
}

/// Argumente der Methoden einer Tabelle für 32-Bit-Programme
#[derive(Clone, Copy)]
enum Args {
    /// Zahl der Wörter je Methode
    Words(&'static [u8]),
    /// Arten der Argumente je Methode (mit Gleitkommazahlen, siehe `com_vtable_sig`)
    Kinds(&'static [&'static [u8]]),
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
        static $name: Vtbl<$n> = Vtbl([qi as *const (), add as *const (), rel as *const (), $($f as *const (),)*]);
        const $argc: [u8; $n] = [3, 1, 1, $($a,)*];
    };
}
/// Wie `vtable!`, mit den Arten der Argumente
macro_rules! vtable_kinds {
    ($name:ident, $kinds:ident, $n:literal, [$($f:expr => $a:literal),* $(,)?]) => {
        static $name: Vtbl<$n> = Vtbl([qi as *const (), add as *const (), rel as *const (), $($f as *const (),)*]);
        static $kinds: [&[u8]; $n] = [b"www", b"w", b"w", $($a,)*];
    };
}

vtable_kinds!(FACTORY, FACTORY_KINDS, 40, [
    get_system_collection => b"www",
    custom::create_collection => b"wwwww",
    custom::register_loader => b"ww",
    custom::unregister_loader => b"ww",
    create_file_reference => b"wwww",
    custom::create_file_reference => b"wwwww",
    create_font_face => b"wwwwwww",
    draw::create_params => b"ww",
    draw::create_monitor_params => b"www",
    draw::create_custom_params => b"wfffwww",
    custom::register_loader => b"ww",
    custom::unregister_loader => b"ww",
    text::create_format => b"wwwwwwfww",
    text::create_typography => b"ww",
    get_gdi_interop => b"ww",
    text::create_layout => b"wwwwffw",
    text::create_gdi_layout => b"wwwwfffwww",
    text::create_sign => b"www",
    text::create_analyzer => b"ww",
    number_substitution => b"wwwww",
    draw::create_analysis => b"wwfwwwffw",
    // IDWriteFactory1
    missing => b"www",
    draw::create_custom_params1 => b"wffffwww",
    // IDWriteFactory2
    get_fallback => b"ww",
    missing => b"ww",
    draw::translate_color_run => b"wffwwwwww",
    draw::create_custom_params2 => b"wffffwwww",
    draw::create_analysis2 => b"wwwwwwwffw",
    // IDWriteFactory3: Schriftsätze und nachladbare Schriften gibt es nicht (KI-PE-054)
    draw::create_analysis3 => b"wwwwwwwffw",
    missing => b"wffffwwww",
    face::create_reference => b"wwwww",
    face::create_reference_path => b"wwwwww",
    missing => b"ww", // GetSystemFontSet
    missing => b"ww",
    missing => b"www",
    missing => b"wwww", // GetSystemFontCollection (IDWriteFontCollection1)
    missing => b"ww",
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
vtable_kinds!(FACE, FACE_KINDS, 49, [
    face_type => b"w",
    face_files => b"www",
    face_index => b"w",
    face_simulations => b"w",
    face_symbol => b"w",
    face_metrics => b"ww",
    face_glyph_count => b"w",
    face_glyph_metrics => b"wwwww",
    face_glyph_indices => b"wwww",
    face_table => b"wwwwww",
    face_release_table => b"ww",
    draw::glyph_run_outline => b"wfwwwwwww",
    draw::recommended_mode => b"wffwww",
    draw::gdi_metrics => b"wffww",
    draw::gdi_glyph_metrics => b"wffwwwwww",
    // IDWriteFontFace1
    font_metrics1 => b"ww",
    face::gdi_metrics1 => b"wffww",
    face::caret => b"ww",
    font_ranges => b"wwww",
    font_mono => b"w",
    face::advances => b"wwwww",
    face::gdi_advances => b"wffwwwwww",
    face::kerning => b"wwww",
    face::has_kerning => b"w",
    face::recommended_mode1 => b"wfffwwwww",
    face::vertical_variants => b"wwww",
    face::has_vertical_variants => b"w",
    // IDWriteFontFace2
    font_color => b"w",
    face::palette_count => b"w",
    face::palette_size => b"w",
    face::palette_entries => b"wwwww",
    face::recommended_mode2 => b"wfffwwwwwww",
    // IDWriteFontFace3
    face::reference => b"ww",
    font_panose => b"ww",
    face::weight => b"w",
    face::stretch => b"w",
    face::style => b"w",
    face::family_names => b"ww",
    face::face_names => b"ww",
    font_info_strings => b"wwww",
    face::has_character => b"ww",
    face::recommended_mode2 => b"wfffwwwwwww",
    face::is_local => b"ww",
    face::is_local => b"ww",
    face::are_local => b"wwwww",
    face::are_local => b"wwwww",
]);
vtable_kinds!(REFERENCE, REFERENCE_KINDS, 17, [
    face::reference_face => b"ww",
    face::reference_face_with => b"www",
    face::reference_equals => b"ww",
    face_index => b"w",
    face_simulations => b"w",
    face::reference_file => b"ww",
    face::reference_size => b"w>q",
    face::reference_size => b"w>q",
    face::reference_time => b"ww",
    face::locality => b"w",
    // Alles liegt schon auf dem Rechner, zu laden ist nichts
    face::enqueue => b"w",
    face::enqueue => b"www",
    face::enqueue => b"www",
    face::enqueue => b"wqq",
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

vtable_kinds!(PARAMS, PARAMS_KINDS, 10, [
    draw::params_gamma => b"w>f",
    draw::params_contrast => b"w>f",
    draw::params_clear_type => b"w>f",
    draw::params_geometry => b"w",
    draw::params_mode => b"w",
    // IDWriteRenderingParams1
    draw::params_gray_contrast => b"w>f",
    // IDWriteRenderingParams2
    draw::params_grid_fit => b"w",
]);
vtable!(NUMBERS, NUMBERS_ARGC, 3, []);
vtable!(ANALYSIS, ANALYSIS_ARGC, 6, [
    draw::analysis_bounds => 3,
    draw::analysis_texture => 5,
    draw::analysis_blend => 5,
]);

const fn guid(d1: u32, d2: u16, d3: u16, d4: u64) -> [u8; 16] {
    let (a, b, c, d) = (d1.to_le_bytes(), d2.to_le_bytes(), d3.to_le_bytes(), d4.to_be_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}
const IUNKNOWN: [u8; 16] = guid(0, 0, 0, 0xC000_0000_0000_0046);
const IFACTORY: [u8; 16] = guid(0xB859_EE5A, 0xD838, 0x4B5B, 0xA2E8_1ADC_7D93_DB48);
const IFACTORY1: [u8; 16] = guid(0x3057_2F99, 0xDAC6, 0x41DB, 0xA16E_0486_307E_606A);
const IFACTORY3: [u8; 16] = guid(0x9A1B_41C3, 0xD3BB, 0x466A, 0x87FC_FE67_556A_3B65);
const IFACTORY2: [u8; 16] = guid(0x0439_FC60, 0xCA44, 0x4994, 0x8DEE_3A9A_F7B7_32EC);
const ICOLLECTION: [u8; 16] = guid(0xA84C_EE02, 0x3EEA, 0x4EEE, 0xA827_87C1_A02A_0FCC);
const IFAMILY: [u8; 16] = guid(0xDA20_D8EF, 0x812A, 0x4C43, 0x9802_62EC_4ABD_7ADD);
const ILIST: [u8; 16] = guid(0x1A0D_8438, 0x1D97, 0x4EC1, 0xAEF9_A2FB_86ED_6ACB);
const IFONT: [u8; 16] = guid(0xACD1_6696, 0x8C14, 0x4F5D, 0x877E_FE3F_C1D3_2737);
const IFONT1: [u8; 16] = guid(0xACD1_6696, 0x8C14, 0x4F5D, 0x877E_FE3F_C1D3_2738);
const IFONT2: [u8; 16] = guid(0x2974_8ED6, 0x8C9C, 0x4A6A, 0xBE0B_D912_E853_8944);
const IFACE: [u8; 16] = guid(0x5F49_804D, 0x7024, 0x4D43, 0xBFA9_D259_84F5_3849);
const IFACE1: [u8; 16] = guid(0xA71E_FDB4, 0x9FDB, 0x4838, 0xAD90_CFC3_BE8C_3DAF);
const IFACE2: [u8; 16] = guid(0xD8B7_68FF, 0x64BC, 0x4E66, 0x982B_EC8E_87F6_93F7);
const IFACE3: [u8; 16] = guid(0xD37D_7598, 0x09BE, 0x4222, 0xA236_2081_341C_C1F2);
const IREFERENCE: [u8; 16] = guid(0x5E7F_A7CA, 0xDDE3, 0x424C, 0x89F0_9FCD_6FED_58CD);
const ISTRINGS: [u8; 16] = guid(0x0825_6209, 0x099A, 0x4B34, 0xB86D_C22B_110E_7771);
const IFILE: [u8; 16] = guid(0x739D_886A, 0xCEF5, 0x47DC, 0x8769_1A8B_41BE_BBB0);
const ILOADER: [u8; 16] = guid(0x727C_AD4E, 0xD6AF, 0x4C9E, 0x8A08_D695_B11C_AA49);
const ILOCAL: [u8; 16] = guid(0xB2D9_F3EC, 0xC9FE, 0x4A11, 0xA2EC_D862_08F7_C0A2);
const ISTREAM: [u8; 16] = guid(0x6D48_65FE, 0x0AB8, 0x4D91, 0x8F62_5DD6_BE34_A3E0);
const IINTEROP: [u8; 16] = guid(0x1EDD_9491, 0x9853, 0x4299, 0x898F_6432_983B_6F3A);
const IFALLBACK: [u8; 16] = guid(0xEFA0_08F9, 0xF7A1, 0x48BF, 0xB05C_F224_713C_C0FF);
const IPARAMS: [u8; 16] = guid(0x2F0D_A53A, 0x2ADD, 0x47CD, 0x82EE_D9EC_3468_8E75);
const IPARAMS1: [u8; 16] = guid(0x9441_3CF4, 0xA6FC, 0x4248, 0x8B50_6674_348F_CAD3);
const IPARAMS2: [u8; 16] = guid(0xF9D7_11C3, 0x9777, 0x40AE, 0x87E8_3E5A_F9BF_0948);
const INUMBERS: [u8; 16] = guid(0x1488_5CC9, 0xBAB0, 0x4F90, 0xB6ED_5C36_6A2C_D03D);
const IANALYSIS: [u8; 16] = guid(0x7D97_DBF7, 0xE085, 0x42D4, 0x81E3_6A88_3BDE_D118);

impl Data {
    fn vtable(&self) -> (&'static [*const ()], Args) {
        match self {
            Data::Factory => (&FACTORY.0, Args::Kinds(&FACTORY_KINDS)),
            Data::Collection(_) => (&COLLECTION.0, Args::Words(&COLLECTION_ARGC)),
            Data::Family(..) | Data::List(..) => (&FAMILY.0, Args::Words(&FAMILY_ARGC)),
            Data::Font(..) => (&FONT.0, Args::Words(&FONT_ARGC)),
            Data::Strings(_) => (&STRINGS.0, Args::Words(&STRINGS_ARGC)),
            Data::Face { .. } => (&FACE.0, Args::Kinds(&FACE_KINDS)),
            Data::Reference { .. } => (&REFERENCE.0, Args::Kinds(&REFERENCE_KINDS)),
            Data::File { .. } | Data::Custom(_) => (&FILE.0, Args::Words(&FILE_ARGC)),
            Data::Loader => (&LOADER.0, Args::Words(&LOADER_ARGC)),
            Data::Stream(_) if wow::active() => (&STREAM32.0, Args::Words(&STREAM32_ARGC)),
            Data::Stream(_) => (&STREAM.0, Args::Words(&STREAM_ARGC)),
            Data::Interop => (&INTEROP.0, Args::Words(&INTEROP_ARGC)),
            Data::Fallback => (&FALLBACK.0, Args::Words(&FALLBACK_ARGC)),
            Data::Numbers => (&NUMBERS.0, Args::Words(&NUMBERS_ARGC)),
            Data::Params(_) => (&PARAMS.0, Args::Kinds(&PARAMS_KINDS)),
            Data::Analysis(_) => (&ANALYSIS.0, Args::Words(&ANALYSIS_ARGC)),
        }
    }
    fn interfaces(&self) -> &'static [[u8; 16]] {
        match self {
            Data::Factory => &[IFACTORY, IFACTORY1, IFACTORY2, IFACTORY3],
            Data::Collection(_) => &[ICOLLECTION],
            Data::Family(..) => &[IFAMILY, ILIST],
            Data::List(..) => &[ILIST],
            Data::Font(..) => &[IFONT, IFONT1, IFONT2],
            Data::Strings(_) => &[ISTRINGS],
            Data::Face { .. } => &[IFACE, IFACE1, IFACE2, IFACE3],
            Data::Reference { .. } => &[IREFERENCE],
            Data::File { .. } | Data::Custom(_) => &[IFILE],
            Data::Loader => &[ILOADER, ILOCAL],
            Data::Stream(_) => &[ISTREAM],
            Data::Interop => &[IINTEROP],
            Data::Fallback => &[IFALLBACK],
            Data::Numbers => &[INUMBERS],
            Data::Params(_) => &[IPARAMS, IPARAMS1, IPARAMS2],
            Data::Analysis(_) => &[IANALYSIS],
        }
    }
}

/// Adresse der Methodentabelle, die das Programm sieht
fn table(data: &Data) -> usize {
    match data.vtable() {
        (methods, _) if !wow::active() => methods.as_ptr() as usize,
        (methods, Args::Words(n)) => wow::com_vtable(methods, n),
        (methods, Args::Kinds(k)) => wow::com_vtable_sig(methods, k),
    }
}
fn new(data: Data) -> usize {
    let vtbl = table(&data) as *const usize;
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
    let c = catalog();
    let face = Data::Face { source: Source::Local(PathBuf::new()), index: 0, simulations: 0 };
    let reference = Data::Reference { source: Source::Local(PathBuf::new()), index: 0, simulations: 0 };
    let kinds = [
        Data::Collection(c.clone()),
        Data::Family(c.clone(), 0),
        Data::Font(c.clone(), 0),
        Data::Loader,
        Data::File { key: Box::new([]) },
        Data::Params(draw::Params::default()),
        face,
        reference,
    ];
    let known = kinds.iter().any(|k| vt == table(k));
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
    ONCE.call_once(|| eprintln!("nocta-pe: Programm ruft einen Teil von DirectWrite, den es noch nicht gibt (KI-PE-054)"));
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
    give(out, Data::Collection(catalog().clone()))
}
unsafe extern "win64" fn get_gdi_interop(_this: usize, out: *mut u8) -> HResult {
    give(out, Data::Interop)
}
unsafe extern "win64" fn get_fallback(_this: usize, out: *mut u8) -> HResult {
    give(out, Data::Fallback)
}
/// CreateNumberSubstitution: Ziffern bleiben immer, wie sie sind (Methode NONE); andere Ersetzungen
/// wären erst beim Textsatz sichtbar, den es hier nicht gibt.
unsafe extern "win64" fn number_substitution(_this: usize, method: u32, _locale: usize, _ignore: i32, out: *mut u8) -> HResult {
    match method {
        0..=4 => give(out, Data::Numbers),
        _ => fail(out, E_INVALIDARG),
    }
}
fn file_for(source: &Source) -> Data {
    match source {
        Source::Local(path) => Data::File { key: paths::to_windows(path).encode_utf16().chain([0]).collect() },
        Source::Custom(c) => Data::Custom(c.clone()),
    }
}
/// Quelle hinter einem IDWriteFontFile, das wir angelegt haben
unsafe fn file_source(file: usize) -> Result<Source, HResult> {
    match ours(file) {
        Some(Data::File { key }) => key_path(key).map(Source::Local).ok_or(DWRITE_E_FILENOTFOUND),
        Some(Data::Custom(c)) => Ok(Source::Custom(c.clone())),
        _ => Err(E_INVALIDARG),
    }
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
    let source = match file_source(wow::get_ptr(files)) {
        Ok(s) => s,
        Err(e) => return fail(out, e),
    };
    let Some(d) = source.data() else { return fail(out, DWRITE_E_FILENOTFOUND) };
    if Face::parse(d, index).is_err() {
        return fail(out, DWRITE_E_FILEFORMAT);
    }
    give(out, Data::Face { source, index, simulations })
}

// ---- Sammlung und Familien -----------------------------------------------------------------------------

/// Schriften, die auf jedem Windows liegen, mit freien Schriften gleicher Maße bzw. Art
const STANDARD: [(&str, &[&str], bool); 14] = [
    ("Segoe UI", &[], false),
    ("Segoe UI Variable", &[], false),
    ("Tahoma", &[], false),
    ("Verdana", &["DejaVu Sans"], false),
    ("Microsoft Sans Serif", &["Liberation Sans", "Arimo"], false),
    ("Arial", &["Liberation Sans", "Arimo"], false),
    ("Calibri", &["Carlito"], false),
    ("Times New Roman", &["Liberation Serif", "Tinos", "DejaVu Serif"], false),
    ("Cambria", &["Caladea", "Liberation Serif", "DejaVu Serif"], false),
    ("Georgia", &["Gelasio", "DejaVu Serif"], false),
    ("Courier New", &["Liberation Mono", "Cousine"], true),
    ("Consolas", &[], true),
    ("Lucida Console", &[], true),
    ("Cascadia Mono", &[], true),
];
/// Ersatz für eine fehlende Windows-Schrift: Programme setzen voraus, dass es sie gibt (Chromium
/// sucht ohne Segoe UI endlos nach einer Vorgabe). Sonst die Schrift, mit der GDI den Namen zeichnet.
fn stand_in(c: &Catalog, name: &str) -> Option<usize> {
    let (_, similar, mono) = STANDARD.iter().find(|s| s.0.eq_ignore_ascii_case(name))?;
    similar.iter().find_map(|n| c.find(n)).or_else(|| {
        let path = super::gdi32::face_path(if *mono { "Consolas" } else { "Segoe UI" }, false)?;
        c.fonts.iter().find(|f| f.source == Source::Local(path.clone())).map(|f| f.family)
    })
}

/// Windows-Schriften, die eine Familie hier vertritt. Chromium verwirft eine gefundene Schrift, wenn
/// der gesuchte Name nicht unter ihren eigenen Namen ist; deshalb stehen die vertretenen Namen hinter
/// den echten, jeder unter einer privaten Sprachkennung (BCP 47, „x-…“).
fn roles(names: &Names) -> Names {
    let c = catalog();
    let Some(own) = names.first().and_then(|(_, n)| c.find(n)) else { return Names::new() };
    let mine = STANDARD.iter().filter(|s| c.find(s.0).is_none() && stand_in(c, s.0) == Some(own));
    mine.enumerate().map(|(i, s)| (format!("x-alias{i}"), s.0.to_string())).collect()
}
fn names_with_roles(names: &Names) -> Names {
    names.iter().cloned().chain(roles(names)).collect()
}
/// Tabelle „name“ mit den Namen aus `roles` als weiteren Familiennamen (Nummer 1). Ihre Sprachen
/// stehen als Kennung in der Tabelle (Fassung 1, Nummern ab 0x8000). `None`, wenn die Tabelle nicht
/// lesbar ist oder schon eigene Sprachkennungen hat.
fn name_table(old: &[u8], roles: &Names) -> Option<Vec<u8>> {
    let be = |at: usize| old.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize);
    let (0, count, strings) = (be(0)?, be(2)?, old.get(be(4)?..)?) else { return None };
    let mut records: Vec<[u16; 6]> = Vec::new();
    for r in old.get(6..6 + 12 * count)?.chunks_exact(12) {
        records.push(std::array::from_fn(|i| u16::from_be_bytes([r[2 * i], r[2 * i + 1]])));
    }
    let mut strings = strings.to_vec();
    let mut add = |s: &str| {
        let at = strings.len();
        strings.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
        Some([u16::try_from(strings.len() - at).ok()?, u16::try_from(at).ok()?])
    };
    let mut languages = Vec::new();
    for (i, (tag, name)) in roles.iter().enumerate() {
        languages.push(add(tag)?);
        let [len, at] = add(name)?;
        records.push([3, 1, 0x8000 + i as u16, name_id::FAMILY, len, at]);
    }
    records.sort_by_key(|r| [r[0], r[1], r[2], r[3]]);
    let start = 6 + 12 * records.len() + 2 + 4 * languages.len();
    let head = [1, records.len() as u16, u16::try_from(start).ok()?];
    let words = head.into_iter().chain(records.concat()).chain([languages.len() as u16]).chain(languages.concat());
    Some(words.flat_map(u16::to_be_bytes).chain(strings).collect())
}

/// Schriften hinter einer Sammlung, Familie oder Liste
unsafe fn list<'a>(this: usize) -> &'a Arc<Catalog> {
    match data(this) {
        Data::Collection(c) | Data::Family(c, _) | Data::List(c, _) | Data::Font(c, _) => c,
        _ => catalog(),
    }
}
unsafe extern "win64" fn family_count(this: usize) -> u32 {
    list(this).families.len() as u32
}
unsafe extern "win64" fn get_family(this: usize, i: u32, out: *mut u8) -> HResult {
    if i as usize >= list(this).families.len() {
        return fail(out, E_INVALIDARG);
    }
    give(out, Data::Family(list(this).clone(), i as usize))
}
unsafe extern "win64" fn find_family(this: usize, name: *const u16, index: *mut u32, exists: *mut i32) -> HResult {
    if index.is_null() || exists.is_null() {
        return E_POINTER;
    }
    let (c, name) = (list(this), fs::str_w(name).unwrap_or_default());
    let i = c.find(&name).or_else(|| if Arc::ptr_eq(c, catalog()) { stand_in(c, &name) } else { None });
    index.write_unaligned(i.map_or(u32::MAX, |i| i as u32));
    exists.write_unaligned(i.is_some() as i32);
    S_OK
}
unsafe extern "win64" fn font_from_face(this: usize, face: usize, out: *mut u8) -> HResult {
    let Some(Data::Face { source, index, .. }) = ours(face) else { return fail(out, E_INVALIDARG) };
    match list(this).fonts.iter().position(|f| f.source == *source && f.index == *index) {
        Some(i) => give(out, Data::Font(list(this).clone(), i)),
        None => fail(out, DWRITE_E_NOFONT),
    }
}

unsafe fn members<'a>(this: usize) -> &'a [usize] {
    match data(this) {
        Data::Family(c, f) => &c.families[*f].fonts,
        Data::List(_, l) => l,
        _ => &[],
    }
}
unsafe extern "win64" fn list_collection(this: usize, out: *mut u8) -> HResult {
    give(out, Data::Collection(list(this).clone()))
}
unsafe extern "win64" fn list_count(this: usize) -> u32 {
    members(this).len() as u32
}
unsafe extern "win64" fn list_font(this: usize, i: u32, out: *mut u8) -> HResult {
    match members(this).get(i as usize) {
        Some(&f) => give(out, Data::Font(list(this).clone(), f)),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe fn family_of<'a>(this: usize) -> Option<&'a Family> {
    match data(this) {
        Data::Family(c, f) => c.families.get(*f),
        _ => None,
    }
}
unsafe extern "win64" fn family_names(this: usize, out: *mut u8) -> HResult {
    match family_of(this) {
        Some(f) => give(out, Data::Strings(names_with_roles(&f.names))),
        None => fail(out, E_NOTIMPL),
    }
}
unsafe extern "win64" fn first_matching(this: usize, weight: u32, stretch: u32, style: u32, out: *mut u8) -> HResult {
    match family_of(this).and_then(|f| list(this).matching(f, weight, stretch, style).first().copied()) {
        Some(i) => give(out, Data::Font(list(this).clone(), i)),
        None => fail(out, DWRITE_E_NOFONT),
    }
}
unsafe extern "win64" fn all_matching(this: usize, weight: u32, stretch: u32, style: u32, out: *mut u8) -> HResult {
    match family_of(this) {
        Some(f) => give(out, Data::List(list(this).clone(), list(this).matching(f, weight, stretch, style))),
        None => fail(out, E_NOTIMPL),
    }
}

// ---- Schnitt ----------------------------------------------------------------------------------------------

unsafe fn rec<'a>(this: usize) -> &'a FontRec {
    let Data::Font(c, i) = data(this) else { unreachable!("Methodentabelle gehört zu Data::Font") };
    &c.fonts[*i]
}
/// Inhalt hinter einem Schnitt (IDWriteFont) oder einer Schriftseite (IDWriteFontFace)
unsafe fn face_of(this: usize) -> Option<Face<'static>> {
    match data(this) {
        Data::Font(..) => rec(this).face(),
        _ => parsed(this),
    }
}
unsafe extern "win64" fn font_family(this: usize, out: *mut u8) -> HResult {
    give(out, Data::Family(list(this).clone(), rec(this).family))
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
    let n = INFO.get((id as usize).wrapping_sub(1)).zip(face_of(this)).map(|(id, f)| names(&f, *id)).unwrap_or_default();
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
    if let Some(f) = face_of(this) {
        put_metrics(&f, out);
    }
}
/// DWRITE_FONT_METRICS1: dazu Umriss aller Zeichen, Tief- und Hochstellung, feste Breite
unsafe extern "win64" fn font_metrics1(this: usize, out: *mut u8) {
    let Some(f) = face_of(this) else { return };
    put_metrics(&f, out);
    let b = f.global_bounding_box();
    let sub = f.subscript_metrics().map_or([0; 4], |m| [m.x_offset, -m.y_offset, m.x_size, m.y_size]);
    let sup = f.superscript_metrics().map_or([0; 4], |m| [m.x_offset, m.y_offset, m.x_size, m.y_size]);
    (out.add(20) as *mut [i16; 4]).write_unaligned([b.x_min, b.y_max, b.x_max, b.y_min]);
    (out.add(28) as *mut [[i16; 4]; 2]).write_unaligned([sub, sup]);
    (out.add(44) as *mut i32).write_unaligned(f.tables().os2.is_some() as i32); // hasTypographicMetrics
}
unsafe extern "win64" fn font_panose(this: usize, out: *mut u8) {
    let os2 = face_of(this).and_then(|f| f.raw_face().table(Tag::from_bytes(b"OS/2")));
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
    let v = face_of(this).map(|f| ranges(&f)).unwrap_or_default();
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
    face_of(this).is_some_and(|f| f.is_monospaced()) as i32
}
unsafe extern "win64" fn font_color(this: usize) -> i32 {
    let has = |f: Face| [b"COLR", b"CBDT", b"sbix", b"SVG "].iter().any(|t| f.raw_face().table(Tag::from_bytes(t)).is_some());
    face_of(this).is_some_and(has) as i32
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
    give(out, Data::Face { source: r.source.clone(), index: r.index, simulations: 0 })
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
    let (Data::Face { source, index, .. } | Data::Reference { source, index, .. }) = data(this) else { return None };
    Face::parse(source.data()?, *index).ok()
}
/// DWRITE_FONT_FACE_TYPE: CFF 0, TRUETYPE 1, OPENTYPE_COLLECTION 2
unsafe extern "win64" fn face_type(this: usize) -> u32 {
    let Data::Face { source, .. } = data(this) else { return 0 };
    match source.data() {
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
    let Data::Face { source, .. } = data(this) else { return E_INVALIDARG };
    if have == 0 {
        return E_INVALIDARG;
    }
    give(out, file_for(source))
}
unsafe extern "win64" fn face_index(this: usize) -> u32 {
    let (Data::Face { index, .. } | Data::Reference { index, .. }) = data(this) else { return 0 };
    *index
}
unsafe extern "win64" fn face_simulations(this: usize) -> u32 {
    let (Data::Face { simulations, .. } | Data::Reference { simulations, .. }) = data(this) else { return 0 };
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
    let p = copy_out(d);
    (p, p)
}
/// Kopie, die `face_release_table` freigibt
unsafe fn copy_out(d: &[u8]) -> usize {
    let p = heap::malloc(d.len().max(1));
    std::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len());
    p as usize
}
unsafe extern "win64" fn face_table(this: usize, tag: u32, out: *mut u8, size: *mut u32, ctx: *mut u8, exists: *mut i32) -> HResult {
    if out.is_null() || size.is_null() || ctx.is_null() || exists.is_null() {
        return E_POINTER;
    }
    // DWRITE_MAKE_OPENTYPE_TAG: erstes Zeichen im niedrigsten Byte
    let t = parsed(this).and_then(|f| f.raw_face().table(Tag::from_bytes(&tag.to_le_bytes())));
    if let Some(d) = t.filter(|_| &tag.to_le_bytes() == b"name").and_then(|t| {
        let roles = parsed(this).map(|f| roles(&family_names_of(&f))).filter(|r| !r.is_empty())?;
        name_table(t, &roles)
    }) {
        let p = copy_out(&d);
        wow::put_ptr(out, p);
        wow::put_ptr(ctx, p);
        size.write_unaligned(d.len() as u32);
        exists.write_unaligned(1);
        return S_OK;
    }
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
    if key.is_null() || size.is_null() {
        return E_POINTER;
    }
    let (p, n) = match data(this) {
        Data::File { key: k } => (k.as_ptr() as usize, 2 * k.len()),
        Data::Custom(c) => (c.key.as_ptr() as usize, c.key.len()),
        _ => return E_INVALIDARG,
    };
    wow::put_ptr(key, p);
    size.write_unaligned(n as u32);
    S_OK
}
unsafe extern "win64" fn file_loader(this: usize, out: *mut u8) -> HResult {
    if let Data::Custom(c) = data(this) {
        return c.give_loader(out);
    }
    give(out, Data::Loader)
}
/// Art der Datei: CFF 1, TRUETYPE 2, OPENTYPE_COLLECTION 3; Art der Seite wie [`face_type`]
unsafe extern "win64" fn file_analyze(this: usize, supported: *mut i32, kind: *mut u32, face: *mut u32, n: *mut u32) -> HResult {
    if supported.is_null() || kind.is_null() || n.is_null() {
        return E_POINTER;
    }
    let Some(d) = file_source(this).ok().and_then(|s| s.data()) else { return DWRITE_E_FILENOTFOUND };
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
    let known = c.find(&name).map(|f| &c.families[f]);
    let found = known.and_then(|f| c.matching(f, weight, 5, if *lf.add(20) != 0 { 2 } else { 0 }).first().copied()).or_else(|| {
        let p = super::gdi32::face_path(&name, weight >= 600)?;
        c.fonts.iter().position(|f| f.source == Source::Local(p.clone()))
    });
    match found {
        Some(i) => give(out, Data::Font(c.clone(), i)),
        None => fail(out, DWRITE_E_NOFONT),
    }
}
unsafe fn put_logfont(c: &Catalog, r: &FontRec, lf: *mut u8) {
    std::ptr::write_bytes(lf, 0, 92);
    (lf.add(16) as *mut i32).write_unaligned(r.weight as i32);
    *lf.add(20) = (r.style != 0) as u8;
    *lf.add(23) = 1; // DEFAULT_CHARSET
    let name: String = c.families[r.family].names[0].1.chars().take(31).collect();
    fs::put_w(&name, lf.add(28) as *mut u16, 32);
}
unsafe extern "win64" fn interop_to_logfont(_this: usize, font: usize, lf: *mut u8, system: *mut i32) -> HResult {
    let Some(Data::Font(c, i)) = ours(font).filter(|_| !lf.is_null()) else { return E_INVALIDARG };
    put_logfont(c, &c.fonts[*i], lf);
    if !system.is_null() {
        system.write_unaligned(Arc::ptr_eq(c, catalog()) as i32);
    }
    S_OK
}
unsafe extern "win64" fn interop_face_to_logfont(_this: usize, face: usize, lf: *mut u8) -> HResult {
    let Some(Data::Face { source, index, .. }) = ours(face).filter(|_| !lf.is_null()) else { return E_INVALIDARG };
    match catalog().fonts.iter().find(|f| f.source == *source && f.index == *index) {
        Some(r) => {
            put_logfont(catalog(), r, lf);
            S_OK
        }
        None => DWRITE_E_NOFONT,
    }
}
unsafe extern "win64" fn interop_from_hdc(_this: usize, hdc: usize, out: *mut u8) -> HResult {
    match super::gdi32::dc_font_path(hdc) {
        Some(path) => give(out, Data::Face { source: Source::Local(path), index: 0, simulations: 0 }),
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
    let found =
        order.iter().find_map(|f| c.matching(f, weight, stretch, style).first().copied().filter(|&i| c.fonts[i].has(first.0 as u32)));
    let covered = |x: char| neutral(x) || found.is_some_and(|i| c.fonts[i].has(x as u32));
    // Ohne passende Schrift gilt das Ergebnis nur für das eine Zeichen
    let n: u32 = match found {
        Some(_) => chars.iter().take_while(|(x, _)| covered(*x)).map(|(_, l)| l).sum(),
        None => chars.iter().take_while(|(x, _)| neutral(*x) || x == &first.0).map(|(_, l)| l).sum(),
    };
    mapped.write_unaligned(n.max(1));
    match found {
        Some(i) => give(font, Data::Font(c.clone(), i)),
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
    fn vertretene_namen_stehen_in_der_tabelle() {
        let Ok(d) = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf") else { return };
        let raw = Face::parse(&d, 0).unwrap().raw_face().table(Tag::from_bytes(b"name")).unwrap();
        let new = name_table(raw, &vec![("x-alias0".into(), "Verdana".into())]).unwrap();
        // Von Hand gelesen: ttf-parser sucht die Sprachkennungen der Fassung 1 vor den Einträgen
        let be = |t: &[u8], at: usize| u16::from_be_bytes([t[at], t[at + 1]]) as usize;
        let n = be(&new, 2);
        assert_eq!((be(&new, 0), n), (1, be(raw, 2) + 1));
        let text = |len: usize, at: usize| {
            let at = be(&new, 4) + at;
            let units: Vec<u16> = new[at..at + len].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16(&units).unwrap()
        };
        let families: Vec<String> = (0..n)
            .map(|i| 6 + 12 * i)
            .filter(|&r| (be(&new, r), be(&new, r + 6)) == (3, 1))
            .map(|r| text(be(&new, r + 8), be(&new, r + 10)))
            .collect();
        assert_eq!(families, ["DejaVu Sans", "Verdana"]);
        let tags = 6 + 12 * n;
        assert_eq!((be(&new, tags), text(be(&new, tags + 2), be(&new, tags + 4))), (1, "x-alias0".to_string()));
    }

    #[test]
    fn beste_schnitte_zuerst() {
        for f in &catalog().families {
            let best = catalog().matching(f, 700, 5, 0);
            assert_eq!(best.len(), f.fonts.len());
            if let Some(&i) = best.iter().find(|&&i| catalog().fonts[i].weight == 700 && catalog().fonts[i].style == 0) {
                assert_eq!(catalog().fonts[best[0]].weight, catalog().fonts[i].weight, "{}", f.names[0].1);
            }
        }
    }
}
