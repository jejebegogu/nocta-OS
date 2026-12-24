//! Schriften, die ein Programm selbst mitbringt (`AddFontResource`, `AddFontMemResourceEx`).
//!
//! Sie gelten bis zum Entfernen und nur im eigenen Programm; auch ohne FR_PRIVATE bekommen andere
//! Programme sie nicht zu sehen (KI-PE-065). `CreateFont` findet sie über Familien- oder vollen
//! Namen und nimmt den Schnitt mit dem nächstgelegenen Gewicht.
//!
//! Quellen: Microsoft-Dokumentation „AddFontResourceEx“, „AddFontMemResourceEx“.

use super::super::{fs::str_w, paths::to_unix};
use std::sync::Mutex;

pub(super) struct Face {
    pub family: String,
    full: String,
    pub weight: i32,
    italic: bool,
    pub mono: bool,
    pub font: fontdue::Font,
    pub file: &'static [u8],
}

/// Jede Schrift gibt es nur einmal im Speicher, die Adresse ist ihre Identität
impl PartialEq for Face {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Face({})", self.full)
    }
}

const FR_NOT_ENUM: u32 = 0x20;

#[derive(PartialEq)]
enum Source {
    File(String),
    Memory(usize),
}
struct Added {
    source: Source,
    listed: bool,
    faces: &'static [Face],
}

/// Was gerade angemeldet ist
static ADDED: Mutex<Vec<Added>> = Mutex::new(Vec::new());
/// Alle je gelesenen Schriftdateien. Sie bleiben im Speicher, weil Schriftobjekte auch nach
/// RemoveFontResource weiter gelten; dieselbe Datei wird nur einmal gelesen.
static PARSED: Mutex<Vec<(&'static [u8], &'static [Face])>> = Mutex::new(Vec::new());

fn parse(data: &[u8]) -> Option<&'static [Face]> {
    let mut parsed = PARSED.lock().unwrap();
    if let Some((_, f)) = parsed.iter().find(|(d, _)| *d == data) {
        return Some(f);
    }
    let count = ttf_parser::fonts_in_collection(data).unwrap_or(1);
    // Erst prüfen, dann dauerhaft behalten
    ttf_parser::Face::parse(data, 0).ok()?;
    let file: &'static [u8] = Box::leak(data.to_vec().into_boxed_slice());
    let faces: Vec<Face> = (0..count)
        .filter_map(|i| {
            let f = ttf_parser::Face::parse(file, i).ok()?;
            let name = |id: u16| {
                let mut all = f.names().into_iter().filter(|n| n.name_id == id).filter_map(|n| n.to_string());
                all.next()
            };
            let settings = fontdue::FontSettings { collection_index: i, ..Default::default() };
            let family = name(ttf_parser::name_id::FAMILY)?;
            Some(Face {
                full: name(ttf_parser::name_id::FULL_NAME).unwrap_or_else(|| family.clone()),
                family,
                weight: f.weight().to_number() as i32,
                italic: f.is_italic(),
                mono: f.is_monospaced(),
                font: fontdue::Font::from_bytes(file, settings).ok()?,
                file,
            })
        })
        .collect();
    let faces: &'static [Face] = Box::leak(faces.into_boxed_slice());
    parsed.push((file, faces));
    Some(faces)
}

/// Mitgebrachte Schrift zu einem Namen
pub(super) fn find(name: &str, weight: i32) -> Option<&'static Face> {
    let weight = if weight == 0 { 400 } else { weight };
    let added = ADDED.lock().unwrap();
    let mut fit: Vec<&'static Face> =
        added.iter().flat_map(|a| a.faces).filter(|f| f.family.eq_ignore_ascii_case(name) || f.full.eq_ignore_ascii_case(name)).collect();
    fit.sort_by_key(|f| (f.italic, (f.weight - weight).abs()));
    fit.first().copied()
}
/// Mitgebrachte Schriften, die beim Aufzählen erscheinen sollen
pub(super) fn listed() -> Vec<&'static Face> {
    ADDED.lock().unwrap().iter().filter(|a| a.listed).flat_map(|a| a.faces).collect()
}

fn add_file(name: Option<String>, flags: u32) -> i32 {
    let Some(name) = name else { return 0 };
    // Außerhalb des Programmordners sucht Windows bloße Namen im Schriftenordner
    let read = |p: &str| std::fs::read(to_unix(p).ok()?).ok();
    let data = read(&name).or_else(|| read(&format!("C:\\Windows\\Fonts\\{name}")));
    let Some(faces) = data.and_then(|d| parse(&d)).filter(|f| !f.is_empty()) else {
        crate::teb::set_last_error(2); // ERROR_FILE_NOT_FOUND
        return 0;
    };
    ADDED.lock().unwrap().push(Added { source: Source::File(name.to_lowercase()), listed: flags & FR_NOT_ENUM == 0, faces });
    faces.len() as i32
}
fn remove(source: Source) -> i32 {
    let mut added = ADDED.lock().unwrap();
    match added.iter().rposition(|a| a.source == source) {
        Some(i) => {
            added.remove(i);
            1
        }
        None => 0,
    }
}
fn remove_file(name: Option<String>) -> i32 {
    name.map_or(0, |n| remove(Source::File(n.to_lowercase())))
}
unsafe fn ansi(p: *const u8) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf8_lossy(super::super::cstr_bytes(p)).into_owned())
}

unsafe extern "win64" fn AddFontResourceW(p: *const u16) -> i32 {
    add_file(str_w(p), 0)
}
unsafe extern "win64" fn AddFontResourceA(p: *const u8) -> i32 {
    add_file(ansi(p), 0)
}
unsafe extern "win64" fn AddFontResourceExW(p: *const u16, flags: u32, _r: usize) -> i32 {
    add_file(str_w(p), flags)
}
unsafe extern "win64" fn AddFontResourceExA(p: *const u8, flags: u32, _r: usize) -> i32 {
    add_file(ansi(p), flags)
}
unsafe extern "win64" fn RemoveFontResourceW(p: *const u16) -> i32 {
    remove_file(str_w(p))
}
unsafe extern "win64" fn RemoveFontResourceA(p: *const u8) -> i32 {
    remove_file(ansi(p))
}
unsafe extern "win64" fn RemoveFontResourceExW(p: *const u16, _flags: u32, _r: usize) -> i32 {
    remove_file(str_w(p))
}
unsafe extern "win64" fn RemoveFontResourceExA(p: *const u8, _flags: u32, _r: usize) -> i32 {
    remove_file(ansi(p))
}

/// Schriften aus dem Speicher; sie erscheinen laut Doku nie beim Aufzählen
unsafe extern "win64" fn AddFontMemResourceEx(data: *const u8, n: u32, _res: usize, count: *mut u32) -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x00F0_0000);
    let faces = if data.is_null() { None } else { parse(std::slice::from_raw_parts(data, n as usize)) };
    let Some(faces) = faces.filter(|f| !f.is_empty()) else {
        crate::teb::set_last_error(87); // ERROR_INVALID_PARAMETER
        return 0;
    };
    let h = NEXT.fetch_add(4, std::sync::atomic::Ordering::Relaxed);
    ADDED.lock().unwrap().push(Added { source: Source::Memory(h), listed: false, faces });
    if !count.is_null() {
        count.write_unaligned(faces.len() as u32);
    }
    h
}
extern "win64" fn RemoveFontMemResourceEx(h: usize) -> i32 {
    remove(Source::Memory(h))
}

pub fn exports() -> crate::win::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        AddFontResourceW,
        AddFontResourceA,
        AddFontResourceExW,
        AddFontResourceExA,
        RemoveFontResourceW,
        RemoveFontResourceA,
        RemoveFontResourceExW,
        RemoveFontResourceExA,
        AddFontMemResourceEx,
        RemoveFontMemResourceEx,
    ]
}
