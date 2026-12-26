//! Muster- und Schraffurpinsel: womit GDI Flächen füllt.
//!
//! Quellen: Microsoft-Dokumentation „CreatePatternBrush“ (einfarbige Bitmaps nehmen Text- und
//! Hintergrundfarbe des DC), „CreateHatchBrush“, „CreateDIBPatternBrushPt“, „SetBrushOrgEx“, „LOGBRUSH“.

use super::*;

#[derive(PartialEq, Debug)]
enum Dot {
    Color(u32),
    /// Schriftfarbe des DC
    Text,
    /// Hintergrundfarbe des DC
    Back,
    /// Hintergrundfarbe, bei durchsichtigem Hintergrund (SetBkMode) nichts
    Gap,
}
/// Kachel eines Pinsels
#[derive(PartialEq, Debug)]
pub(super) struct Tile {
    w: i32,
    h: i32,
    dots: Vec<Dot>,
    /// LOGBRUSH: Art, Farbe (COLORREF) und Schraffur bzw. Bitmap
    pub(super) log: (u32, u32, usize),
}

/// Womit gefüllt wird: eine Farbe oder eine Kachel samt den Farben des DC
#[derive(Clone, Copy)]
pub(super) enum Ink {
    Color(u32),
    Tile { tile: &'static Tile, org: (i32, i32), text: u32, bk: u32, opaque: bool },
}
impl From<u32> for Ink {
    fn from(c: u32) -> Ink {
        Ink::Color(c)
    }
}
impl Ink {
    pub(super) fn new(tile: &'static Tile, dc: &Dc) -> Ink {
        Ink::Tile { tile, org: dc.brush_org, text: dc.text, bk: dc.bk, opaque: dc.opaque }
    }
    /// Farbe am Gerätepunkt (x, y); `None`: bleibt, wie es ist
    pub(super) fn at(&self, x: i32, y: i32) -> Option<u32> {
        match *self {
            Ink::Color(c) => Some(c),
            Ink::Tile { tile, org, text, bk, opaque } => {
                let (x, y) = ((x - org.0).rem_euclid(tile.w), (y - org.1).rem_euclid(tile.h));
                match tile.dots[(y * tile.w + x) as usize] {
                    Dot::Color(c) => Some(c),
                    Dot::Text => Some(text),
                    Dot::Back => Some(bk),
                    Dot::Gap => opaque.then_some(bk),
                }
            }
        }
    }
}

fn add(tile: Tile) -> usize {
    let tile = Box::leak(Box::new(tile));
    gdi(|g| {
        let h = new_handle(g);
        g.objs.insert(h, Obj::Tile(tile));
        h
    })
}
/// Kachel eines gelöschten Pinsels freigeben
pub(super) fn free(tile: &'static Tile) {
    // SAFETY: in `add` angelegt; Kacheln werden nur unter der GDI-Sperre über ihr Objekt benutzt, und das
    // ist schon entfernt.
    drop(unsafe { Box::from_raw(tile as *const Tile as *mut Tile) });
}

/// Bitmaps, die mit einem Bit je Pixel angelegt wurden (GDI speichert hier alles mit 32 Bit)
static MONO: Mutex<Vec<usize>> = Mutex::new(Vec::new());
pub(super) fn set_mono(bitmap: usize, on: bool) {
    let mut m = MONO.lock().unwrap();
    m.retain(|b| *b != bitmap);
    if on {
        m.push(bitmap);
    }
}

const BS_HATCHED: u32 = 2;
const BS_PATTERN: u32 = 3;
const BS_DIBPATTERNPT: u32 = 6;

pub(super) extern "win64" fn CreatePatternBrush(bitmap: usize) -> usize {
    let Some((w, h, pixels)) = api::bitmap_pixels(bitmap) else {
        crate::teb::set_last_error(6); // ERROR_INVALID_HANDLE
        return 0;
    };
    let mono = MONO.lock().unwrap().contains(&bitmap) || dib::info(bitmap).is_some_and(|(f, _)| f.bpp == 1);
    let dot = |c: u32| match (mono, c & 0xFF_FFFF) {
        (true, 0) => Dot::Text,
        (true, _) => Dot::Back,
        (false, c) => Dot::Color(c),
    };
    add(Tile { w, h, dots: pixels.into_iter().map(dot).collect(), log: (BS_PATTERN, 0, bitmap) })
}
/// Gepackte DIB: Kopf, Farbtabelle und Pixel hintereinander
pub(super) unsafe extern "win64" fn CreateDIBPatternBrushPt(packed: *const u8, usage: u32) -> usize {
    let bad = || {
        crate::teb::set_last_error(87); // ERROR_INVALID_PARAMETER
        0
    };
    if packed.is_null() || usage != 0 {
        return bad();
    }
    let Ok(f) = dib::Fmt::parse(packed) else { return bad() };
    // Kopf, höchstens 256 Farben und Masken, danach die Pixel
    let head = (packed as *const u32).read_unaligned() as usize;
    let colors = if f.bpp <= 8 { f.colors.len() * 4 } else { 12 };
    let Some((w, h, pixels)) = decode_dib(std::slice::from_raw_parts(packed, head + colors + f.size())) else { return bad() };
    if pixels.len() != (w * h) as usize || pixels.is_empty() {
        return bad();
    }
    add(Tile { w, h, dots: pixels.into_iter().map(|c| Dot::Color(c & 0xFF_FFFF)).collect(), log: (BS_DIBPATTERNPT, 0, 0) })
}
/// HS_HORIZONTAL 0, HS_VERTICAL 1, HS_FDIAGONAL 2 (\), HS_BDIAGONAL 3 (/), HS_CROSS 4, HS_DIAGCROSS 5
pub(super) extern "win64" fn CreateHatchBrush(style: i32, color: u32) -> usize {
    if !(0..=5).contains(&style) {
        crate::teb::set_last_error(87);
        return 0;
    }
    let inked = |x: i32, y: i32| match style {
        0 => y == 3,
        1 => x == 4,
        2 => x == y,
        3 => x == 7 - y,
        4 => y == 3 || x == 4,
        _ => x == y || x == 7 - y,
    };
    let dots = (0..64).map(|i| if inked(i % 8, i / 8) { Dot::Color(px(color)) } else { Dot::Gap }).collect();
    add(Tile { w: 8, h: 8, dots, log: (BS_HATCHED, color, style as usize) })
}
/// LOGBRUSH: lbStyle, lbColor, lbHatch (ULONG_PTR)
pub(super) unsafe extern "win64" fn CreateBrushIndirect(lb: *const u32) -> usize {
    if lb.is_null() {
        return 0;
    }
    let hatch = || crate::wow::get_ptr(lb.add(2) as *const u8);
    match *lb {
        0 => CreateSolidBrush(*lb.add(1)),
        1 => gdi(|g| {
            let h = new_handle(g);
            g.objs.insert(h, Obj::Brush(None));
            h
        }),
        BS_HATCHED => CreateHatchBrush(hatch() as i32, *lb.add(1)),
        BS_PATTERN => CreatePatternBrush(hatch()),
        BS_DIBPATTERNPT => CreateDIBPatternBrushPt(hatch() as *const u8, *lb.add(1) & 0xFFFF),
        s => {
            eprintln!("nocta-pe: CreateBrushIndirect mit Stil {s} wird noch nicht unterstützt");
            crate::teb::set_last_error(87);
            0
        }
    }
}
