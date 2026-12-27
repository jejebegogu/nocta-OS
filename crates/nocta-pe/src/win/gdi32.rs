#![allow(non_snake_case, clippy::too_many_arguments)]
//! gdi32 (W6): Gerätekontexte, Pinsel, Stifte, Schriften, Bitmaps und Zeichnen in Software.
//!
//! Ziel eines DC ist der Client-Puffer eines Fensters (user32) oder eine Bitmap. Farben kommen
//! als COLORREF (0x00BBGGRR) und werden als 0x00RRGGBB gespeichert, wie in einem 32-Bit-DIB.
//! Text wird mit fontdue gesetzt; Windows-Schriftnamen werden auf installierte Schriften
//! abgebildet (Proportional: Inter/DejaVu Sans, Festbreite: JetBrains Mono/DejaVu Sans Mono).

mod dib;
mod frames;
pub(crate) use frames::system_bitmap;
mod advanced;
mod brush;
mod privfonts;
pub(super) mod region;
mod shapes;

use super::user32::{self, Rect};
use super::ExportTable;
use brush::Ink;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Obj {
    Brush(Option<u32>),
    /// Muster- oder Schraffurpinsel
    Tile(&'static brush::Tile),
    Pen {
        width: i32,
        color: Option<u32>,
    },
    Font {
        px: f32,
        mono: bool,
        weight: i32,
        /// Vom Programm mitgebrachte Schrift statt der eingebauten
        own: Option<&'static privfonts::Face>,
    },
    Bitmap {
        w: i32,
        h: i32,
        ptr: usize,
        bottom_up: bool,
    },
    /// Farbpalette; Einträge in PALETTES
    Palette,
    /// Region; Rechtecke in region::REGIONS
    Region,
}

/// Paletteneinträge (PALETTEENTRY: rot, grün, blau, Flags) je Handle
static PALETTES: Mutex<Option<HashMap<usize, Vec<[u8; 4]>>>> = Mutex::new(None);

/// Die 20 festen Systemfarben (Einträge 0–9 und 246–255 der Systempalette)
const STATIC_COLORS: [[u8; 4]; 20] = [
    [0, 0, 0, 0],
    [128, 0, 0, 0],
    [0, 128, 0, 0],
    [128, 128, 0, 0],
    [0, 0, 128, 0],
    [128, 0, 128, 0],
    [0, 128, 128, 0],
    [192, 192, 192, 0],
    [192, 220, 192, 0],
    [166, 202, 240, 0],
    [255, 251, 240, 0],
    [160, 160, 164, 0],
    [128, 128, 128, 0],
    [255, 0, 0, 0],
    [0, 255, 0, 0],
    [255, 255, 0, 0],
    [0, 0, 255, 0],
    [255, 0, 255, 0],
    [0, 255, 255, 0],
    [255, 255, 255, 0],
];
const DEFAULT_PALETTE: usize = 15;

fn palettes<R>(f: impl FnOnce(&mut HashMap<usize, Vec<[u8; 4]>>) -> R) -> R {
    let mut g = PALETTES.lock().unwrap();
    let m = g.get_or_insert_with(|| {
        let mut m = HashMap::new();
        m.insert(STOCK_BASE + DEFAULT_PALETTE, STATIC_COLORS.to_vec());
        m
    });
    f(m)
}

#[derive(Clone, Copy)]
enum Target {
    Window(usize),
    Bitmap(usize),
}

#[derive(Clone, Copy)]
struct Dc {
    target: Target,
    brush: usize,
    pen: usize,
    font: usize,
    bitmap: usize,
    text: u32,
    bk: u32,
    opaque: bool,
    pos: (i32, i32),
    align: u32,
    dc_brush: u32,
    dc_pen: u32,
    /// Fensterursprung (logisch) und Viewport-Ursprung (Gerät): Gerät = logisch − worg + vorg
    worg: (i32, i32),
    vorg: (i32, i32),
    brush_org: (i32, i32),
    /// Mischmodus für Stift und Pinsel (R2_*, 13 = R2_COPYPEN)
    rop2: i32,
    stretch: i32,
    poly_fill: i32,
    /// LAYOUT_* aus SetLayout
    layout: u32,
    /// Ausschneidebereich in Gerätekoordinaten: Schlüssel in region::REGIONS (0 = keiner)
    clip: usize,
    advanced: advanced::Advanced,
}

impl Dc {
    fn offset(&self) -> (i32, i32) {
        let world = self.advanced.world;
        (world.0 + self.vorg.0 - self.worg.0, world.1 + self.vorg.1 - self.worg.1)
    }
}

struct Gdi {
    objs: HashMap<usize, Obj>,
    dcs: HashMap<usize, Dc>,
    next: usize,
    /// SaveDC-Stapel je DC
    saved: HashMap<usize, Vec<Dc>>,
}

static GDI: Mutex<Option<Gdi>> = Mutex::new(None);

const STOCK_BASE: usize = 0x0080_0000;
const WHITE_BRUSH: usize = 0;
const BLACK_PEN: usize = 7;
const SYSTEM_FONT: usize = 13;
const DC_BRUSH: usize = 18;
const DC_PEN: usize = 19;

fn gdi<R>(f: impl FnOnce(&mut Gdi) -> R) -> R {
    let mut g = GDI.lock().unwrap();
    let s = g.get_or_insert_with(|| {
        let mut objs = HashMap::new();
        let stock: [(usize, Obj); 13] = [
            (0, Obj::Brush(Some(0xFFFFFF))),
            (1, Obj::Brush(Some(0xC0C0C0))),
            (2, Obj::Brush(Some(0x808080))),
            (3, Obj::Brush(Some(0x404040))),
            (4, Obj::Brush(Some(0x000000))),
            (5, Obj::Brush(None)),
            (6, Obj::Pen { width: 1, color: Some(0xFFFFFF) }),
            (7, Obj::Pen { width: 1, color: Some(0x000000) }),
            (8, Obj::Pen { width: 1, color: None }),
            (10, Obj::Font { px: 13.0, mono: true, weight: 400, own: None }),
            (11, Obj::Font { px: 13.0, mono: true, weight: 400, own: None }),
            (12, Obj::Font { px: 12.0, mono: false, weight: 400, own: None }),
            (13, Obj::Font { px: 13.0, mono: false, weight: 700, own: None }),
        ];
        for (i, o) in stock {
            objs.insert(STOCK_BASE + i, o);
        }
        objs.insert(STOCK_BASE + 16, Obj::Font { px: 12.0, mono: false, weight: 400, own: None }); // SYSTEM_FIXED_FONT
        objs.insert(STOCK_BASE + 17, Obj::Font { px: 12.0, mono: false, weight: 400, own: None }); // DEFAULT_GUI_FONT
        objs.insert(STOCK_BASE + DC_BRUSH, Obj::Brush(Some(0xFFFFFF)));
        objs.insert(STOCK_BASE + DC_PEN, Obj::Pen { width: 1, color: Some(0) });
        objs.insert(STOCK_BASE + DEFAULT_PALETTE, Obj::Palette);
        Gdi { objs, dcs: HashMap::new(), next: 0x0090_0000, saved: HashMap::new() }
    });
    f(s)
}

fn new_handle(g: &mut Gdi) -> usize {
    g.next += 4;
    g.next
}

/// COLORREF (0x00BBGGRR) → Pixel (0x00RRGGBB)
fn px(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}
fn colorref(p: u32) -> u32 {
    px(p)
}

/// Systemfarben (GetSysColor) als Pixel
fn sys_color(i: usize) -> u32 {
    match i {
        1 => 0x000000,              // COLOR_BACKGROUND
        2 | 13 => 0x0078D7,         // ACTIVECAPTION, HIGHLIGHT
        5 => 0xFFFFFF,              // WINDOW
        6 => 0x646464,              // WINDOWFRAME
        7 | 8 | 9 | 18 => 0x000000, // MENUTEXT, WINDOWTEXT, CAPTIONTEXT, BTNTEXT
        19 | 23 => 0x000000,        // INACTIVECAPTIONTEXT, INFOTEXT
        24 => 0xFFFFE1,             // INFOBK
        26 => 0x0066CC,             // HOTLIGHT
        14 => 0xFFFFFF,             // HIGHLIGHTTEXT
        4 | 15 | 22 => 0xF0F0F0,    // MENU, BTNFACE/3DFACE, 3DLIGHT
        16 => 0xA0A0A0,             // BTNSHADOW
        17 => 0x6D6D6D,             // GRAYTEXT
        20 => 0xFFFFFF,             // BTNHIGHLIGHT
        21 => 0x696969,             // 3DDKSHADOW
        _ => 0xF0F0F0,
    }
}

// ---- Ziel-Zugriff ---------------------------------------------------------------------------

struct Canvas<'a> {
    px: &'a mut [u32],
    w: i32,
    h: i32,
    bottom_up: bool,
    /// Logisch → Gerät (siehe Dc::offset)
    ox: i32,
    oy: i32,
    /// Ausschneidebereich (Gerätekoordinaten); None = ganze Fläche
    clip: Option<Vec<region::R>>,
    /// Mischmodus R2_* für set/fill (13 = kopieren); Text und Blits setzen ihn nicht
    rop2: i32,
}
impl Canvas<'_> {
    fn new(px: &mut [u32], w: i32, h: i32, bottom_up: bool) -> Canvas<'_> {
        Canvas { px, w, h, bottom_up, ox: 0, oy: 0, clip: None, rop2: 13 }
    }
    fn idx_dev(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return None;
        }
        let row = if self.bottom_up { self.h - 1 - y } else { y };
        Some((row * self.w + x) as usize)
    }
    fn visible(&self, x: i32, y: i32) -> bool {
        self.clip.as_ref().is_none_or(|c| c.iter().any(|r| x >= r.0 && y >= r.1 && x < r.2 && y < r.3))
    }
    /// R2-Mischung: Wahrheitstabelle (rop2 − 1) über (Stift P, Ziel D), bitweise
    fn mix2(&self, p: u32, d: u32) -> u32 {
        let t = (self.rop2 - 1).clamp(0, 15) as u32;
        let mut r = 0;
        for i in 0..4 {
            if t >> i & 1 != 0 {
                let pp = if i & 2 != 0 { p } else { !p };
                let dd = if i & 1 != 0 { d } else { !d };
                r |= pp & dd;
            }
        }
        r & 0xFFFFFF
    }
    fn put_dev(&mut self, x: i32, y: i32, c: impl Into<Ink>) {
        if let (Some(i), Some(c)) = (self.idx_dev(x, y), c.into().at(x, y)) {
            self.px[i] = if self.rop2 == 13 { c } else { self.mix2(c, self.px[i]) };
        }
    }
    fn set(&mut self, x: i32, y: i32, c: impl Into<Ink>) {
        let (x, y) = (x + self.ox, y + self.oy);
        if self.visible(x, y) {
            self.put_dev(x, y, c);
        }
    }
    fn get(&self, x: i32, y: i32) -> Option<u32> {
        self.idx_dev(x + self.ox, y + self.oy).map(|i| self.px[i] & 0xFFFFFF)
    }
    /// Pixel samt Alphabyte (32-Bit-DIB-Sections tragen es mit)
    fn get_raw(&self, x: i32, y: i32) -> Option<u32> {
        self.idx_dev(x + self.ox, y + self.oy).map(|i| self.px[i])
    }
    /// Pixel samt Alphabyte setzen (ohne R2-Mischung)
    fn set_raw(&mut self, x: i32, y: i32, c: u32) {
        let (x, y) = (x + self.ox, y + self.oy);
        if self.visible(x, y) {
            if let Some(i) = self.idx_dev(x, y) {
                self.px[i] = c;
            }
        }
    }
    fn blend(&mut self, x: i32, y: i32, c: u32, a: u8) {
        if a == 0 {
            return;
        }
        let (x, y) = (x + self.ox, y + self.oy);
        if !self.visible(x, y) {
            return;
        }
        if let Some(i) = self.idx_dev(x, y) {
            if a == 255 {
                self.px[i] = c;
                return;
            }
            let d = self.px[i];
            let mix = |s: u32, d: u32| ((s * a as u32 + d * (255 - a as u32)) / 255) & 0xFF;
            self.px[i] = (mix(c >> 16 & 0xFF, d >> 16 & 0xFF) << 16) | (mix(c >> 8 & 0xFF, d >> 8 & 0xFF) << 8) | mix(c & 0xFF, d & 0xFF);
        }
    }
    /// Rechteck in Gerätekoordinaten, auf Fläche und Ausschneidebereich begrenzt
    fn fill_dev(&mut self, l: i32, t: i32, r: i32, b: i32, c: impl Into<Ink>) {
        let c = c.into();
        let (l, t, r, b) = (l.max(0), t.max(0), r.min(self.w), b.min(self.h));
        if l >= r || t >= b {
            return;
        }
        let parts: Vec<region::R> = match &self.clip {
            None => vec![(l, t, r, b)],
            Some(cl) => cl.iter().filter_map(|k| region::intersect_rect((l, t, r, b), *k)).collect(),
        };
        for (l, t, r, b) in parts {
            for y in t..b {
                for x in l..r {
                    self.put_dev(x, y, c);
                }
            }
        }
    }
    fn fill(&mut self, l: i32, t: i32, r: i32, b: i32, c: impl Into<Ink>) {
        self.fill_dev(l + self.ox, t + self.oy, r + self.ox, b + self.oy, c);
    }
}

/// Führt `f` mit dem Zielpuffer des DC aus. Fenster-DCs melden dem Fenster danach „geändert“.
fn with_canvas<R>(dc: &Dc, objs: &HashMap<usize, Obj>, f: impl FnOnce(&mut Canvas) -> R) -> Option<R> {
    match dc.target {
        Target::Window(hwnd) => user32::with_buffer(hwnd, |buf, w, h| f(&mut prepare(Canvas::new(buf, w, h, false), dc))),
        Target::Bitmap(b) => match objs.get(&b) {
            Some(Obj::Bitmap { w, h, ptr, bottom_up }) => {
                // SAFETY: Bitmapspeicher (eigener oder DIB-Section des Programms) mit w*h Pixeln.
                let s = unsafe { std::slice::from_raw_parts_mut(*ptr as *mut u32, (*w * *h) as usize) };
                // DIB-Section in anderem Format: Schattenpuffer abgleichen (siehe dib.rs)
                let shadow = dib::info(b).is_some_and(|(_, bits)| bits != *ptr);
                if shadow {
                    dib::sync_in(b, s);
                }
                let r = f(&mut prepare(Canvas::new(s, *w, *h, *bottom_up), dc));
                if shadow {
                    dib::sync_out(b, s);
                }
                Some(r)
            }
            _ => None,
        },
    }
}

/// Ursprung und Ausschneidebereich des DC auf die Zeichenfläche übertragen
fn prepare<'a>(mut c: Canvas<'a>, dc: &Dc) -> Canvas<'a> {
    (c.ox, c.oy) = dc.offset();
    if dc.clip != 0 {
        c.clip = Some(region::rects(dc.clip));
    }
    c
}

fn draw<R>(hdc: usize, f: impl FnOnce(&Dc, &HashMap<usize, Obj>, &mut Canvas) -> R) -> Option<R> {
    gdi(|g| {
        let dc = *g.dcs.get(&hdc)?;
        let objs = &g.objs;
        with_canvas(&dc, objs, |c| f(&dc, objs, c))
    })
}

fn brush_color(objs: &HashMap<usize, Obj>, dc: &Dc, h: usize) -> Option<Ink> {
    if h > 0 && h <= 31 {
        return Some(sys_color(h - 1).into()); // (HBRUSH)(COLOR_xxx + 1)
    }
    if h == STOCK_BASE + DC_BRUSH {
        return Some(dc.dc_brush.into());
    }
    match objs.get(&h) {
        Some(Obj::Brush(c)) => c.map(Ink::Color),
        Some(Obj::Tile(t)) => Some(Ink::new(t, dc)),
        _ => None,
    }
}
fn pen(objs: &HashMap<usize, Obj>, dc: &Dc) -> (i32, Option<u32>) {
    if dc.pen == STOCK_BASE + DC_PEN {
        return (1, Some(dc.dc_pen));
    }
    match objs.get(&dc.pen) {
        Some(Obj::Pen { width, color }) => (*width, *color),
        _ => (1, Some(0)),
    }
}

// ---- DCs -------------------------------------------------------------------------------------

fn new_dc(g: &mut Gdi, target: Target) -> usize {
    let h = new_handle(g);
    g.dcs.insert(
        h,
        Dc {
            target,
            brush: STOCK_BASE + WHITE_BRUSH,
            pen: STOCK_BASE + BLACK_PEN,
            font: STOCK_BASE + SYSTEM_FONT,
            bitmap: 0,
            text: 0,
            bk: 0xFFFFFF,
            opaque: true,
            pos: (0, 0),
            align: 0,
            dc_brush: 0xFFFFFF,
            dc_pen: 0,
            worg: (0, 0),
            vorg: (0, 0),
            brush_org: (0, 0),
            rop2: 13,
            stretch: 1,
            poly_fill: 1,
            layout: 0,
            clip: 0,
            advanced: Default::default(),
        },
    );
    h
}

/// DC für das Client-Fenster (BeginPaint/GetDC).
pub fn window_dc(hwnd: usize, _paint: bool) -> usize {
    gdi(|g| new_dc(g, Target::Window(hwnd)))
}
/// Zeichen-DC auf ein Rechteck beschneiden (BeginPaint: nur der ungültige Bereich)
pub(crate) fn clip_dc(hdc: usize, r: (i32, i32, i32, i32)) {
    region::IntersectClipRect(hdc, r.0, r.1, r.2, r.3);
}
/// Für user32: umschließendes Rechteck einer Region; `None`, wenn `h` keine ist (InvalidateRgn)
pub(crate) fn region_box(h: usize) -> Option<(i32, i32, i32, i32)> {
    region::bounds(h)
}
/// Für user32: Region auf ein Rechteck setzen (GetUpdateRgn)
pub(crate) fn region_set_rect(h: usize, r: Option<(i32, i32, i32, i32)>) -> i32 {
    region::set_rect(h, r)
}
/// DC freigeben (EndPaint/ReleaseDC).
pub fn release_dc(hdc: usize) {
    gdi(|g| {
        drop_dc(g, hdc);
    });
}
/// Hintergrund eines Fensters füllen (WM_ERASEBKGND) – Pinsel kann COLOR_xxx+1 sein.
pub fn fill_window(hwnd: usize, r: (i32, i32, i32, i32), brush: usize) {
    let dc = window_dc(hwnd, false);
    let rc = Rect { l: r.0, t: r.1, r: r.2, b: r.3 };
    // SAFETY: lokales RECT
    unsafe { FillRect(dc, &rc, brush) };
    release_dc(dc);
}

/// Rechteck in einem beliebigen DC mit einem Pinsel füllen
pub fn fill_dc(dc: usize, r: (i32, i32, i32, i32), brush: usize) {
    let rc = Rect { l: r.0, t: r.1, r: r.2, b: r.3 };
    // SAFETY: lokales RECT
    unsafe { FillRect(dc, &rc, brush) };
}

pub(super) extern "win64" fn GetDC(hwnd: usize) -> usize {
    if hwnd == 0 {
        // Bildschirm-DC: Speicher-DC als Ersatz (Wayland gibt keinen Zugriff auf den Bildschirm)
        return CreateCompatibleDC(0);
    }
    window_dc(hwnd, false)
}
/// CreateDC/CreateIC: nur für den Bildschirm („DISPLAY“ bzw. „\\\\.\\DISPLAYn“), wie GetDC(0) ein
/// Speicher-DC; Drucker gibt es nicht (Fehlermeldung, Rückgabe 0).
fn create_dc(driver: Option<String>, device: Option<String>) -> usize {
    let is_display = |s: &Option<String>| {
        s.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("DISPLAY") || d.to_ascii_uppercase().starts_with("\\\\.\\DISPLAY"))
    };
    if is_display(&driver) || (driver.is_none() && is_display(&device)) {
        return CreateCompatibleDC(0);
    }
    eprintln!("nocta-pe: CreateDC({driver:?}, {device:?}): Drucker-Gerätekontexte werden nicht unterstützt (KI-PE-036)");
    0
}
unsafe extern "win64" fn CreateDCW(driver: *const u16, device: *const u16, _port: *const u16, _devmode: usize) -> usize {
    create_dc(super::fs::str_w(driver), super::fs::str_w(device))
}
unsafe extern "win64" fn CreateDCA(driver: *const u8, device: *const u8, _port: *const u8, _devmode: usize) -> usize {
    create_dc(super::fs::str_a(driver), super::fs::str_a(device))
}
unsafe extern "win64" fn CreateICW(driver: *const u16, device: *const u16, port: *const u16, devmode: usize) -> usize {
    CreateDCW(driver, device, port, devmode)
}
unsafe extern "win64" fn CreateICA(driver: *const u8, device: *const u8, port: *const u8, devmode: usize) -> usize {
    CreateDCA(driver, device, port, devmode)
}
/// 0 bei Speicher-DCs, auch beim Ersatz für den Bildschirm
extern "win64" fn WindowFromDC(hdc: usize) -> usize {
    gdi(|g| match g.dcs.get(&hdc).map(|d| d.target) {
        Some(Target::Window(hwnd)) => hwnd,
        _ => 0,
    })
}
extern "win64" fn GetWindowDC(hwnd: usize) -> usize {
    GetDC(hwnd)
}
pub(super) extern "win64" fn ReleaseDC(hwnd: usize, hdc: usize) -> i32 {
    release_dc(hdc);
    if hwnd != 0 {
        user32::flush_window(hwnd);
    }
    1
}
pub(super) extern "win64" fn CreateCompatibleDC(_hdc: usize) -> usize {
    gdi(|g| {
        // Standard: 1×1-Bitmap wie unter Windows
        let mem = Box::leak(vec![0u32; 1].into_boxed_slice());
        let b = new_handle(g);
        g.objs.insert(b, Obj::Bitmap { w: 1, h: 1, ptr: mem.as_mut_ptr() as usize, bottom_up: false });
        let h = new_dc(g, Target::Bitmap(b));
        g.dcs.get_mut(&h).unwrap().bitmap = b;
        h
    })
}
/// DC-Zustand verwerfen (Ausschneidebereiche des DC und seines SaveDC-Stapels freigeben)
fn drop_dc(g: &mut Gdi, hdc: usize) -> bool {
    let Some(d) = g.dcs.remove(&hdc) else { return false };
    region::free(d.clip);
    for s in g.saved.remove(&hdc).unwrap_or_default() {
        region::free(s.clip);
    }
    true
}
pub(super) extern "win64" fn DeleteDC(hdc: usize) -> i32 {
    gdi(|g| drop_dc(g, hdc)) as i32
}
/// Legt den Zustand (Objekte, Ursprünge, Modi, Ausschneidebereich) auf den Stapel; Ergebnis: Tiefe
extern "win64" fn SaveDC(hdc: usize) -> i32 {
    gdi(|g| {
        let Some(mut d) = g.dcs.get(&hdc).copied() else { return 0 };
        d.clip = region::duplicate(d.clip);
        let st = g.saved.entry(hdc).or_default();
        st.push(d);
        st.len() as i32
    })
}
/// n > 0: Zustand Nummer n; n < 0: n Schritte zurück
extern "win64" fn RestoreDC(hdc: usize, n: i32) -> i32 {
    gdi(|g| {
        let Some(st) = g.saved.get_mut(&hdc) else { return 0 };
        let depth = st.len() as i32;
        let target = if n < 0 { depth + n + 1 } else { n };
        if target < 1 || target > depth || !g.dcs.contains_key(&hdc) {
            return 0;
        }
        while st.len() as i32 > target {
            region::free(st.pop().unwrap().clip);
        }
        let mut d = st.pop().unwrap();
        let cur = g.dcs.get_mut(&hdc).unwrap();
        region::free(cur.clip);
        // Der Ziel-DC bleibt derselbe (Fenster/Bitmap ändern sich durch SelectObject mit)
        d.target = match (cur.target, d.target) {
            (Target::Window(w), _) => Target::Window(w),
            (_, Target::Bitmap(_)) => Target::Bitmap(d.bitmap),
            (t, _) => t,
        };
        *cur = d;
        1
    })
}

// ---- Objekte ---------------------------------------------------------------------------------

extern "win64" fn GetStockObject(i: i32) -> usize {
    let h = STOCK_BASE + i as usize;
    if gdi(|g| g.objs.contains_key(&h)) {
        h
    } else {
        0
    }
}
extern "win64" fn CreateSolidBrush(c: u32) -> usize {
    gdi(|g| {
        let h = new_handle(g);
        g.objs.insert(h, Obj::Brush(Some(px(c))));
        h
    })
}
extern "win64" fn GetSysColorBrush(i: i32) -> usize {
    (i + 1) as usize
}
extern "win64" fn GetSysColor(i: i32) -> u32 {
    colorref(sys_color(i as usize))
}
extern "win64" fn CreatePen(style: i32, width: i32, c: u32) -> usize {
    gdi(|g| {
        let h = new_handle(g);
        // PS_NULL = 5
        g.objs.insert(h, Obj::Pen { width: width.max(1), color: if style == 5 { None } else { Some(px(c)) } });
        h
    })
}

#[repr(C)]
struct LogFontHead {
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u8,
    underline: u8,
    strike: u8,
    charset: u8,
    out_prec: u8,
    clip_prec: u8,
    quality: u8,
    pitch_family: u8,
}

fn font_obj(height: i32, weight: i32, pitch: u32, face: &str) -> usize {
    let f = face.to_lowercase();
    let mono = pitch & 3 == 1
        || f.contains("courier")
        || f.contains("consol")
        || f.contains("mono")
        || f.contains("fixedsys")
        || f.contains("terminal");
    // Negativ: Zeichenhöhe (em); positiv: Zellenhöhe inkl. interner Zeilenabstand; 0: Standard
    let px = match height {
        0 => 12.0,
        h if h < 0 => (-h) as f32,
        h => h as f32 / 1.2,
    };
    let own = privfonts::find(face, weight);
    let mono = own.map_or(mono, |o| o.mono);
    gdi(|g| {
        let h = new_handle(g);
        g.objs.insert(h, Obj::Font { px, mono, weight: if weight == 0 { 400 } else { weight }, own });
        h
    })
}
unsafe extern "win64" fn CreateFontIndirectA(lf: *const LogFontHead) -> usize {
    let l = &*lf;
    let face = String::from_utf8_lossy(super::cstr_bytes((lf as *const u8).add(28)));
    font_obj(l.height, l.weight, l.pitch_family as u32, &face)
}
unsafe extern "win64" fn CreateFontIndirectW(lf: *const LogFontHead) -> usize {
    let l = &*lf;
    let p = (lf as *const u8).add(28) as *const u16;
    let face = String::from_utf16_lossy(std::slice::from_raw_parts(p, super::wstr_len(p).min(32)));
    font_obj(l.height, l.weight, l.pitch_family as u32, &face)
}
unsafe extern "win64" fn CreateFontA(
    h: i32,
    _w: i32,
    _esc: i32,
    _or: i32,
    weight: i32,
    _it: u32,
    _ul: u32,
    _so: u32,
    _cs: u32,
    _op: u32,
    _cp: u32,
    _q: u32,
    pitch: u32,
    face: *const u8,
) -> usize {
    let f = if face.is_null() { String::new() } else { String::from_utf8_lossy(super::cstr_bytes(face)).into_owned() };
    font_obj(h, weight, pitch, &f)
}
unsafe extern "win64" fn CreateFontW(
    h: i32,
    _w: i32,
    _esc: i32,
    _or: i32,
    weight: i32,
    _it: u32,
    _ul: u32,
    _so: u32,
    _cs: u32,
    _op: u32,
    _cp: u32,
    _q: u32,
    pitch: u32,
    face: *const u16,
) -> usize {
    let f = if face.is_null() { String::new() } else { String::from_utf16_lossy(std::slice::from_raw_parts(face, super::wstr_len(face))) };
    font_obj(h, weight, pitch, &f)
}

pub(super) extern "win64" fn SelectObject(hdc: usize, h: usize) -> usize {
    // Region: wie SelectClipRgn, Ergebnis ist die Art der Region
    if gdi(|g| g.objs.get(&h) == Some(&Obj::Region)) {
        return region::select_clip(hdc, h) as usize;
    }
    gdi(|g| {
        let Some(o) = g.objs.get(&h).copied() else { return 0 };
        let Some(dc) = g.dcs.get_mut(&hdc) else { return 0 };
        match o {
            Obj::Brush(_) | Obj::Tile(_) => std::mem::replace(&mut dc.brush, h),
            Obj::Pen { .. } => std::mem::replace(&mut dc.pen, h),
            Obj::Font { .. } => std::mem::replace(&mut dc.font, h),
            Obj::Palette => 0, // Paletten wählt nur SelectPalette
            Obj::Region => 0,  // oben behandelt
            Obj::Bitmap { .. } => {
                if let Target::Bitmap(_) = dc.target {
                    dc.target = Target::Bitmap(h);
                    std::mem::replace(&mut dc.bitmap, h)
                } else {
                    0
                }
            }
        }
    })
}
pub(crate) fn delete_object(h: usize) -> bool {
    DeleteObject(h) != 0
}
pub(super) extern "win64" fn DeleteObject(h: usize) -> i32 {
    if (STOCK_BASE..STOCK_BASE + 0x100).contains(&h) {
        return 1; // Standardobjekte werden nie gelöscht
    }
    let r = gdi(|g| g.objs.remove(&h));
    dib::unregister(h);
    if r == Some(Obj::Palette) {
        palettes(|m| m.remove(&h));
    }
    if r == Some(Obj::Region) {
        region::free(h);
    }
    if let Some(Obj::Tile(t)) = r {
        brush::free(t);
    }
    brush::set_mono(h, false);
    r.is_some() as i32
}

// ---- Paletten ------------------------------------------------------------------------------
// Der Bildschirm hat 32 Bit Farbe (keine Palette): Paletten werden verwaltet, Farben aber nicht
// über sie abgebildet. RealizePalette ordnet deshalb nichts zu (0), wie auf Echtfarbgeräten.

unsafe extern "win64" fn CreatePalette(lp: *const u8) -> usize {
    if lp.is_null() {
        return 0;
    }
    let n = std::ptr::read_unaligned(lp.add(2) as *const u16) as usize;
    let mut v = vec![[0u8; 4]; n];
    std::ptr::copy_nonoverlapping(lp.add(4), v.as_mut_ptr() as *mut u8, 4 * n);
    let h = gdi(|g| {
        let h = new_handle(g);
        g.objs.insert(h, Obj::Palette);
        h
    });
    palettes(|m| m.insert(h, v));
    h
}

thread_local! {
    static DC_PALETTE: std::cell::RefCell<HashMap<usize, usize>> = std::cell::RefCell::new(HashMap::new());
}

extern "win64" fn SelectPalette(hdc: usize, hpal: usize, _background: i32) -> usize {
    if gdi(|g| g.objs.get(&hpal).copied()) != Some(Obj::Palette) || !gdi(|g| g.dcs.contains_key(&hdc)) {
        return 0;
    }
    DC_PALETTE.with(|m| m.borrow_mut().insert(hdc, hpal)).unwrap_or(STOCK_BASE + DEFAULT_PALETTE)
}
extern "win64" fn RealizePalette(_hdc: usize) -> u32 {
    0
}
unsafe extern "win64" fn GetPaletteEntries(hpal: usize, start: u32, n: u32, out: *mut u8) -> u32 {
    palettes(|m| {
        let Some(v) = m.get(&hpal) else { return 0 };
        if out.is_null() {
            return v.len() as u32;
        }
        let s = (start as usize).min(v.len());
        let k = (n as usize).min(v.len() - s);
        std::ptr::copy_nonoverlapping(v[s..].as_ptr() as *const u8, out, 4 * k);
        k as u32
    })
}
unsafe extern "win64" fn SetPaletteEntries(hpal: usize, start: u32, n: u32, src: *const u8) -> u32 {
    if hpal == STOCK_BASE + DEFAULT_PALETTE || src.is_null() {
        return 0;
    }
    palettes(|m| {
        let Some(v) = m.get_mut(&hpal) else { return 0 };
        let s = (start as usize).min(v.len());
        let k = (n as usize).min(v.len() - s);
        std::ptr::copy_nonoverlapping(src, v[s..].as_mut_ptr() as *mut u8, 4 * k);
        k as u32
    })
}
/// Zusätzliche Einträge sind schwarz, die feste Palette bleibt, wie sie ist
extern "win64" fn ResizePalette(hpal: usize, n: u32) -> i32 {
    if hpal == STOCK_BASE + DEFAULT_PALETTE || n > 1024 {
        return 0;
    }
    palettes(|m| m.get_mut(&hpal).map(|v| v.resize(n as usize, [0; 4])).is_some()) as i32
}
/// Der Bildschirm hat keine Palette, für die das eine Rolle spielt: SYSPAL_ERROR
extern "win64" fn GetSystemPaletteUse(_hdc: usize) -> u32 {
    0
}
/// Systempalette eines (gedachten) 256-Farben-Geräts: feste Farben vorn und hinten, dazwischen schwarz
unsafe extern "win64" fn GetSystemPaletteEntries(_hdc: usize, start: u32, n: u32, out: *mut u8) -> u32 {
    if out.is_null() {
        return 256;
    }
    let mut k = 0;
    for i in start..(start + n).min(256) {
        let e = match i {
            0..=9 => STATIC_COLORS[i as usize],
            246..=255 => STATIC_COLORS[(i - 236) as usize],
            _ => [0, 0, 0, 0],
        };
        std::ptr::copy_nonoverlapping(e.as_ptr(), out.add(4 * k), 4);
        k += 1;
    }
    k as u32
}
extern "win64" fn GetNearestPaletteIndex(hpal: usize, c: u32) -> u32 {
    let (r, g, b) = ((c & 0xFF) as i32, ((c >> 8) & 0xFF) as i32, ((c >> 16) & 0xFF) as i32);
    palettes(|m| {
        let Some(v) = m.get(&hpal) else { return u32::MAX };
        v.iter()
            .enumerate()
            .min_by_key(|(_, e)| (e[0] as i32 - r).pow(2) + (e[1] as i32 - g).pow(2) + (e[2] as i32 - b).pow(2))
            .map_or(u32::MAX, |(i, _)| i as u32)
    })
}
extern "win64" fn SetDCBrushColor(hdc: usize, c: u32) -> u32 {
    gdi(|g| g.dcs.get_mut(&hdc).map_or(0xFFFF_FFFF, |d| colorref(std::mem::replace(&mut d.dc_brush, px(c)))))
}
extern "win64" fn GetDCBrushColor(hdc: usize) -> u32 {
    gdi(|g| g.dcs.get(&hdc).map_or(0xFFFF_FFFF, |d| colorref(d.dc_brush)))
}
extern "win64" fn GetDCPenColor(hdc: usize) -> u32 {
    gdi(|g| g.dcs.get(&hdc).map_or(0xFFFF_FFFF, |d| colorref(d.dc_pen)))
}
extern "win64" fn SetDCPenColor(hdc: usize, c: u32) -> u32 {
    gdi(|g| g.dcs.get_mut(&hdc).map_or(0xFFFF_FFFF, |d| colorref(std::mem::replace(&mut d.dc_pen, px(c)))))
}

extern "win64" fn SetTextColor(hdc: usize, c: u32) -> u32 {
    gdi(|g| g.dcs.get_mut(&hdc).map_or(0xFFFF_FFFF, |d| colorref(std::mem::replace(&mut d.text, px(c)))))
}
extern "win64" fn GetTextColor(hdc: usize) -> u32 {
    gdi(|g| g.dcs.get(&hdc).map_or(0, |d| colorref(d.text)))
}
extern "win64" fn SetBkColor(hdc: usize, c: u32) -> u32 {
    gdi(|g| g.dcs.get_mut(&hdc).map_or(0xFFFF_FFFF, |d| colorref(std::mem::replace(&mut d.bk, px(c)))))
}
extern "win64" fn GetBkColor(hdc: usize) -> u32 {
    gdi(|g| g.dcs.get(&hdc).map_or(0, |d| colorref(d.bk)))
}
extern "win64" fn SetBkMode(hdc: usize, mode: i32) -> i32 {
    // TRANSPARENT = 1, OPAQUE = 2
    gdi(|g| g.dcs.get_mut(&hdc).map_or(0, |d| if std::mem::replace(&mut d.opaque, mode == 2) { 2 } else { 1 }))
}
extern "win64" fn GetTextAlign(hdc: usize) -> u32 {
    gdi(|g| g.dcs.get(&hdc).map_or(u32::MAX, |d| d.align)) // GDI_ERROR
}
extern "win64" fn GetBkMode(hdc: usize) -> i32 {
    gdi(|g| g.dcs.get(&hdc).map_or(0, |d| if d.opaque { 2 } else { 1 }))
}
extern "win64" fn GetLayout(hdc: usize) -> u32 {
    gdi(|g| g.dcs.get(&hdc).map_or(u32::MAX, |d| d.layout)) // GDI_ERROR
}
/// Gespiegelte Gerätekontexte (LAYOUT_RTL) gibt es nicht; das meldet der Aufruf als Fehler, statt
/// falsch herum zu zeichnen.
extern "win64" fn SetLayout(hdc: usize, layout: u32) -> u32 {
    const LAYOUT_BITMAPORIENTATIONPRESERVED: u32 = 8;
    if layout & !LAYOUT_BITMAPORIENTATIONPRESERVED != 0 {
        crate::teb::set_last_error(87); // ERROR_INVALID_PARAMETER
        return u32::MAX;
    }
    gdi(|g| g.dcs.get_mut(&hdc).map_or(u32::MAX, |d| std::mem::replace(&mut d.layout, layout)))
}
extern "win64" fn SetTextAlign(hdc: usize, a: u32) -> u32 {
    gdi(|g| g.dcs.get_mut(&hdc).map_or(0, |d| std::mem::replace(&mut d.align, a)))
}

// ---- Formen ----------------------------------------------------------------------------------

unsafe extern "win64" fn FillRect(hdc: usize, r: *const Rect, brush: usize) -> i32 {
    let r = *r;
    draw(hdc, |dc, objs, c| {
        if let Some(col) = brush_color(objs, dc, brush) {
            c.fill(r.l, r.t, r.r, r.b, col);
        }
    })
    .is_some() as i32
}
unsafe extern "win64" fn FrameRect(hdc: usize, r: *const Rect, brush: usize) -> i32 {
    let r = *r;
    draw(hdc, |dc, objs, c| {
        if let Some(col) = brush_color(objs, dc, brush) {
            c.fill(r.l, r.t, r.r, r.t + 1, col);
            c.fill(r.l, r.b - 1, r.r, r.b, col);
            c.fill(r.l, r.t, r.l + 1, r.b, col);
            c.fill(r.r - 1, r.t, r.r, r.b, col);
        }
    })
    .is_some() as i32
}
extern "win64" fn Rectangle(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    draw(hdc, |dc, objs, c| {
        if let Some(col) = brush_color(objs, dc, dc.brush) {
            c.fill(l, t, r, b, col);
        }
        let (w, pc) = pen(objs, dc);
        if let Some(pc) = pc {
            c.fill(l, t, r, t + w, pc);
            c.fill(l, b - w, r, b, pc);
            c.fill(l, t, l + w, b, pc);
            c.fill(r - w, t, r, b, pc);
        }
    })
    .is_some() as i32
}
extern "win64" fn Ellipse(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    draw(hdc, |dc, objs, c| {
        let (cx, cy) = ((l + r) as f32 / 2.0, (t + b) as f32 / 2.0);
        let (rx, ry) = ((r - l) as f32 / 2.0, (b - t) as f32 / 2.0);
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let fill = brush_color(objs, dc, dc.brush);
        let (w, pc) = pen(objs, dc);
        for y in t..b {
            for x in l..r {
                let dx = (x as f32 + 0.5 - cx) / rx;
                let dy = (y as f32 + 0.5 - cy) / ry;
                let d = dx * dx + dy * dy;
                if d <= 1.0 {
                    let inner_rx = (rx - w as f32).max(0.0);
                    let inner_ry = (ry - w as f32).max(0.0);
                    let inside = inner_rx > 0.0 && inner_ry > 0.0 && {
                        let ix = (x as f32 + 0.5 - cx) / inner_rx;
                        let iy = (y as f32 + 0.5 - cy) / inner_ry;
                        ix * ix + iy * iy <= 1.0
                    };
                    match (inside, pc, fill) {
                        (false, Some(p), _) => c.set(x, y, p),
                        (_, _, Some(f)) => c.set(x, y, f),
                        _ => {}
                    }
                }
            }
        }
    })
    .is_some() as i32
}
unsafe extern "win64" fn MoveToEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32 {
    gdi(|g| {
        let Some(d) = g.dcs.get_mut(&hdc) else { return 0 };
        if !old.is_null() {
            *old = [d.pos.0, d.pos.1];
        }
        d.pos = (x, y);
        1
    })
}
extern "win64" fn LineTo(hdc: usize, x: i32, y: i32) -> i32 {
    let r = draw(hdc, |dc, objs, c| {
        let (w, pc) = pen(objs, dc);
        let Some(pc) = pc else { return };
        let (mut x0, mut y0) = dc.pos;
        let (dx, dy) = ((x - x0).abs(), -(y - y0).abs());
        let (sx, sy) = (if x0 < x { 1 } else { -1 }, if y0 < y { 1 } else { -1 });
        let mut err = dx + dy;
        // Windows zeichnet den Endpunkt nicht
        while (x0, y0) != (x, y) {
            let half = w / 2;
            c.fill(x0 - half, y0 - half, x0 - half + w, y0 - half + w, pc);
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    });
    gdi(|g| {
        if let Some(d) = g.dcs.get_mut(&hdc) {
            d.pos = (x, y);
        }
    });
    r.is_some() as i32
}
extern "win64" fn SetPixel(hdc: usize, x: i32, y: i32, c: u32) -> u32 {
    draw(hdc, |_, _, cv| cv.set(x, y, px(c))).map_or(0xFFFF_FFFF, |_| c)
}
/// SetPixelV: wie SetPixel, liefert aber nur Erfolg (BOOL)
extern "win64" fn SetPixelV(hdc: usize, x: i32, y: i32, c: u32) -> i32 {
    draw(hdc, |_, _, cv| cv.set(x, y, px(c))).is_some() as i32
}
/// GetNearestColor: unsere DCs sind Echtfarben-Flächen, jede Farbe ist direkt darstellbar
extern "win64" fn GetNearestColor(_hdc: usize, c: u32) -> u32 {
    c & 0x00FF_FFFF
}

extern "win64" fn GetPixel(hdc: usize, x: i32, y: i32) -> u32 {
    draw(hdc, |_, _, cv| cv.get(x, y)).flatten().map_or(0xFFFF_FFFF, colorref)
}

// ---- Text ------------------------------------------------------------------------------------

type LoadedFont = (std::path::PathBuf, fontdue::Font);
fn load_font(cands: &[&str]) -> Option<LoadedFont> {
    cands.iter().find_map(|p| {
        let f = fontdue::Font::from_bytes(std::fs::read(p).ok()?, fontdue::FontSettings::default()).ok()?;
        Some((p.into(), f))
    })
}
fn font_file(fi: FontInfo) -> Option<&'static fontdue::Font> {
    match fi.own {
        Some(o) => Some(&o.font),
        None => loaded_font(fi.mono, fi.bold).map(|f| &f.1),
    }
}
/// Für DirectWrite: Datei hinter einem Schriftnamen, wie GDI sie wählt
pub(crate) fn face_path(name: &str, bold: bool) -> Option<std::path::PathBuf> {
    let mono = FACES.iter().any(|(n, mono)| *mono && n.eq_ignore_ascii_case(name));
    loaded_font(mono, bold).map(|f| f.0.clone())
}
/// Für DirectWrite: Datei der Schrift, die im Gerätekontext gewählt ist
pub(crate) fn dc_font_path(hdc: usize) -> Option<std::path::PathBuf> {
    let fi = gdi(|g| g.dcs.get(&hdc).map(|d| dc_font(&g.objs, d)))?;
    loaded_font(fi.mono, fi.bold).map(|f| f.0.clone())
}
/// GetFontData: eine Tabelle der gewählten Schriftdatei (`table` 0: die ganze Datei) ab `offset`.
/// Ohne Puffer die Größe, bei Fehlern GDI_ERROR.
unsafe extern "win64" fn GetFontData(hdc: usize, table: u32, offset: u32, buf: *mut u8, size: u32) -> u32 {
    const GDI_ERROR: u32 = u32::MAX;
    let own = gdi(|g| g.dcs.get(&hdc).and_then(|d| dc_font(&g.objs, d).own));
    let file = match own {
        Some(o) => Some(o.file.to_vec()),
        None => dc_font_path(hdc).and_then(|p| std::fs::read(p).ok()),
    };
    let Some(file) = file else { return GDI_ERROR };
    let data = if table == 0 {
        Some(&file[..])
    } else {
        let tag = ttf_parser::Tag::from_bytes(&table.to_le_bytes());
        ttf_parser::RawFace::parse(&file, 0).ok().and_then(|f| f.table(tag))
    };
    let Some(d) = data.and_then(|d| d.get(offset as usize..)) else { return GDI_ERROR };
    if buf.is_null() {
        return d.len() as u32;
    }
    let n = d.len().min(size as usize);
    std::ptr::copy_nonoverlapping(d.as_ptr(), buf, n);
    n as u32
}
fn loaded_font(mono: bool, bold: bool) -> Option<&'static LoadedFont> {
    static F: [OnceLock<Option<LoadedFont>>; 4] = [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let i = (mono as usize) * 2 + bold as usize;
    F[i].get_or_init(|| match (mono, bold) {
        (false, false) => load_font(&[
            "/usr/share/fonts/opentype/inter/Inter-Regular.otf",
            "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]),
        (false, true) => load_font(&[
            "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf",
            "/usr/share/fonts/truetype/inter/Inter-SemiBold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ]),
        (true, false) => load_font(&[
            "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ]),
        (true, true) => load_font(&[
            "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        ]),
    })
    .as_ref()
    .or_else(|| {
        if bold {
            loaded_font(mono, false)
        } else if mono {
            loaded_font(false, false)
        } else {
            None
        }
    })
}

#[derive(Clone, Copy)]
struct FontInfo {
    px: f32,
    mono: bool,
    bold: bool,
    own: Option<&'static privfonts::Face>,
}
fn dc_font(objs: &HashMap<usize, Obj>, dc: &Dc) -> FontInfo {
    match objs.get(&dc.font) {
        Some(Obj::Font { px, mono, weight, own }) => FontInfo { px: *px, mono: *mono, bold: *weight >= 600, own: *own },
        _ => FontInfo { px: 12.0, mono: false, bold: false, own: None },
    }
}
/// (Aufstieg, Zellenhöhe)
fn metrics(fi: FontInfo) -> (i32, i32) {
    match font_file(fi).and_then(|f| f.horizontal_line_metrics(fi.px)) {
        Some(m) => (m.ascent.ceil() as i32, (m.ascent - m.descent).ceil() as i32),
        None => ((fi.px * 0.8) as i32, (fi.px * 1.2) as i32),
    }
}
/// Zeichen, die etwas malen: Steuerzeichen für die Schreibrichtung stehen nicht als Kästchen da
fn shown(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().filter(|&c| !super::wl::direction_mark(c))
}
fn text_width(fi: FontInfo, s: &str) -> i32 {
    let Some(f) = font_file(fi) else { return (s.chars().count() as f32 * fi.px * 0.55) as i32 };
    shown(s).map(|c| f.metrics(c, fi.px).advance_width).sum::<f32>().round() as i32
}

/// Zeichnet eine Zeile; (x, y) = linke obere Ecke der Zelle.
fn render_line(c: &mut Canvas, fi: FontInfo, s: &str, x: i32, y: i32, color: u32, bk: Option<u32>) {
    let (asc, h) = metrics(fi);
    if let Some(b) = bk {
        c.fill(x, y, x + text_width(fi, s), y + h, b);
    }
    let Some(f) = font_file(fi) else {
        if !s.is_empty() {
            eprintln!("nocta-pe: keine Schrift installiert – Text „{s}“ wird nicht gezeichnet");
        }
        return;
    };
    let mut pen_x = x as f32;
    for ch in shown(s) {
        let index = f.lookup_glyph_index(ch);
        let (cell, glyph) = nocta_text::raster_at(f, index, fi.px, pen_x);
        glyph.each(cell, y + asc, |x, y, a| c.blend(x, y, color, a));
        pen_x += f.metrics_indexed(index, fi.px).advance_width;
    }
}

fn text_out(hdc: usize, x: i32, y: i32, s: &str) -> i32 {
    draw(hdc, |dc, objs, c| {
        let fi = dc_font(objs, dc);
        // TA_CENTER = 6, TA_RIGHT = 2, TA_BASELINE = 24, TA_BOTTOM = 8
        let w = text_width(fi, s);
        let (asc, h) = metrics(fi);
        let x = match dc.align & 6 {
            6 => x - w / 2,
            2 => x - w,
            _ => x,
        };
        let y = match dc.align & 24 {
            24 => y - asc,
            8 => y - h,
            _ => y,
        };
        render_line(c, fi, s, x, y, dc.text, dc.opaque.then_some(dc.bk));
    })
    .is_some() as i32
}
unsafe extern "win64" fn TextOutA(hdc: usize, x: i32, y: i32, s: *const u8, n: i32) -> i32 {
    let t = String::from_utf8_lossy(std::slice::from_raw_parts(s, n.max(0) as usize)).into_owned();
    text_out(hdc, x, y, &t)
}
unsafe extern "win64" fn TextOutW(hdc: usize, x: i32, y: i32, s: *const u16, n: i32) -> i32 {
    let t = String::from_utf16_lossy(std::slice::from_raw_parts(s, n.max(0) as usize));
    text_out(hdc, x, y, &t)
}

unsafe fn text_extent(hdc: usize, s: &str, size: *mut [i32; 2]) -> i32 {
    let r = gdi(|g| {
        let dc = g.dcs.get(&hdc)?;
        let fi = dc_font(&g.objs, dc);
        Some((text_width(fi, s), metrics(fi).1))
    });
    match r {
        Some((w, h)) => {
            *size = [w, h];
            1
        }
        None => 0,
    }
}
unsafe extern "win64" fn GetTextExtentPoint32A(hdc: usize, s: *const u8, n: i32, size: *mut [i32; 2]) -> i32 {
    text_extent(hdc, &String::from_utf8_lossy(std::slice::from_raw_parts(s, n.max(0) as usize)), size)
}
unsafe extern "win64" fn GetTextExtentPoint32W(hdc: usize, s: *const u16, n: i32, size: *mut [i32; 2]) -> i32 {
    text_extent(hdc, &String::from_utf16_lossy(std::slice::from_raw_parts(s, n.max(0) as usize)), size)
}

/// GetCharWidth(32)A/W: Vorschubbreite jedes Zeichens von `first` bis `last` (einschließlich)
unsafe fn char_widths(hdc: usize, first: u32, last: u32, buf: *mut i32, wide: bool) -> i32 {
    if buf.is_null() || last < first || last - first > 0x10000 {
        crate::teb::set_last_error(87);
        return 0;
    }
    for (i, code) in (first..=last).enumerate() {
        let c = if wide { char::from_u32(code).unwrap_or('\u{FFFD}') } else { cp_ansi_char(code) };
        let mut sz = [0i32; 2];
        if text_extent(hdc, &c.to_string(), &mut sz) == 0 {
            return 0;
        }
        *buf.add(i) = sz[0];
    }
    1
}
/// ANSI-Zeichen (Codepage 1252) als Unicode
fn cp_ansi_char(code: u32) -> char {
    char::from_u32(super::kernel32::cp1252_char(code as u8) as u32).unwrap_or('\u{FFFD}')
}
unsafe extern "win64" fn GetCharWidthW(hdc: usize, first: u32, last: u32, buf: *mut i32) -> i32 {
    char_widths(hdc, first, last, buf, true)
}
unsafe extern "win64" fn GetCharWidth32W(hdc: usize, first: u32, last: u32, buf: *mut i32) -> i32 {
    char_widths(hdc, first, last, buf, true)
}
unsafe extern "win64" fn GetCharWidthA(hdc: usize, first: u32, last: u32, buf: *mut i32) -> i32 {
    char_widths(hdc, first, last, buf, false)
}
unsafe extern "win64" fn GetCharWidth32A(hdc: usize, first: u32, last: u32, buf: *mut i32) -> i32 {
    char_widths(hdc, first, last, buf, false)
}
/// Breiten A, B, C jedes Zeichens: Abstand vor dem Schwarzen, Breite des Schwarzen, Abstand danach. Die
/// Summe ist der Vorschub; A und C sind bei überhängenden Zeichen negativ.
unsafe extern "win64" fn GetCharABCWidthsW(hdc: usize, first: u32, last: u32, abc: *mut [i32; 3]) -> i32 {
    if abc.is_null() || last < first || last - first > 0x10000 {
        crate::teb::set_last_error(87);
        return 0;
    }
    let Some(fi) = gdi(|g| g.dcs.get(&hdc).map(|dc| dc_font(&g.objs, dc))) else { return 0 };
    let Some(f) = font_file(fi) else { return 0 };
    for (i, code) in (first..=last).enumerate() {
        let c = char::from_u32(code).unwrap_or('\u{FFFD}');
        let m = f.metrics(c, fi.px);
        let (a, b) = (m.xmin, m.width as i32);
        abc.add(i).write_unaligned([a, b, m.advance_width.round() as i32 - a - b]);
    }
    1
}

/// GetTextExtentExPoint: Breite jedes Anfangsstücks (alpDx, in UTF-16-Einheiten des Aufrufers)
/// und wie viele Zeichen in `max` Pixel passen (lpnFit).
unsafe fn text_extent_ex(hdc: usize, units: &[u16], max: i32, fit: *mut i32, dx: *mut i32, size: *mut [i32; 2]) -> i32 {
    let r = gdi(|g| {
        let dc = g.dcs.get(&hdc)?;
        let fi = dc_font(&g.objs, dc);
        let mut widths = Vec::with_capacity(units.len());
        let mut prefix = String::new();
        let mut it = char::decode_utf16(units.iter().copied()).peekable();
        while let Some(c) = it.next() {
            let c = c.unwrap_or('\u{FFFD}');
            prefix.push(c);
            let w = text_width(fi, &prefix);
            widths.push(w);
            if c.len_utf16() == 2 {
                widths.push(w); // zweite Hälfte eines Ersatzpaars
            }
        }
        Some((widths, metrics(fi).1))
    });
    let Some((widths, h)) = r else { return 0 };
    if !fit.is_null() {
        *fit = widths.iter().take_while(|&&w| w <= max).count() as i32;
    }
    if !dx.is_null() {
        std::ptr::copy_nonoverlapping(widths.as_ptr(), dx, widths.len());
    }
    if !size.is_null() {
        *size = [widths.last().copied().unwrap_or(0), h];
    }
    1
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn GetTextExtentExPointW(
    hdc: usize,
    s: *const u16,
    n: i32,
    max: i32,
    fit: *mut i32,
    dx: *mut i32,
    size: *mut [i32; 2],
) -> i32 {
    text_extent_ex(hdc, std::slice::from_raw_parts(s, n.max(0) as usize), max, fit, dx, size)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn GetTextExtentExPointA(
    hdc: usize,
    s: *const u8,
    n: i32,
    max: i32,
    fit: *mut i32,
    dx: *mut i32,
    size: *mut [i32; 2],
) -> i32 {
    // Ein Byte je Zeichen (Latin-1): alpDx bleibt bytegenau
    let units: Vec<u16> = std::slice::from_raw_parts(s, n.max(0) as usize).iter().map(|&b| b as u16).collect();
    text_extent_ex(hdc, &units, max, fit, dx, size)
}

unsafe fn text_metrics(hdc: usize, out: *mut u8, wide: bool) -> i32 {
    let Some(fi) = gdi(|g| g.dcs.get(&hdc).map(|d| dc_font(&g.objs, d))) else { return 0 };
    font_metrics(fi, out, wide);
    1
}
/// TEXTMETRICW (60 Byte) bzw. TEXTMETRICA (56 Byte) einer Schrift
unsafe fn font_metrics(fi: FontInfo, out: *mut u8, wide: bool) {
    let (asc, h) = metrics(fi);
    let avg = text_width(fi, "x").max(1);
    let max = text_width(fi, "W").max(avg);
    let longs: [i32; 11] = [h, asc, h - asc, (h as f32 - fi.px).max(0.0) as i32, 0, avg, max, if fi.bold { 700 } else { 400 }, 0, 96, 96];
    std::ptr::copy_nonoverlapping(longs.as_ptr() as *const u8, out, 44);
    if wide {
        let chars: [u16; 4] = [0x20, 0xFFFC, 0x1F, 0x20];
        std::ptr::copy_nonoverlapping(chars.as_ptr() as *const u8, out.add(44), 8);
        let tail: [u8; 5] = [0, 0, 0, if fi.mono { 0x30 } else { 0x26 }, 0];
        std::ptr::copy_nonoverlapping(tail.as_ptr(), out.add(52), 5);
    } else {
        let tail: [u8; 9] = [0x20, 0xFF, 0x1F, 0x20, 0, 0, 0, if fi.mono { 0x30 } else { 0x26 }, 0];
        std::ptr::copy_nonoverlapping(tail.as_ptr(), out.add(44), 9);
    }
}

// ---- Schriften aufzählen -------------------------------------------------------------------
//
// nocta-pe setzt Text mit genau zwei Familien (proportional und Festbreite, siehe Kopf der Datei)
// und meldet sie unter den Namen, die auch GetObject liefert. Aufgezählt werden daher genau diese
// beiden Familien in Normal und Fett.

const FACES: [(&str, bool); 2] = [("Segoe UI", false), ("Consolas", true)];
const TRUETYPE_FONTTYPE: usize = 4;

/// Ruft `proc(LOGFONT*, TEXTMETRIC*, FontType, lp)` für jede passende Schrift auf.
/// `ex`: EnumFontFamiliesEx-Form (ENUMLOGFONTEX/NEWTEXTMETRICEX mit Voll- und Stilname).
unsafe fn enum_fonts(face: Option<String>, proc_: usize, lp: usize, wide: bool, ex: bool) -> i32 {
    let mut last = 1;
    let built_in = FACES.iter().flat_map(|&(name, mono)| [false, true].map(|bold| (name, FontInfo { px: 16.0, mono, bold, own: None })));
    let own = privfonts::listed().into_iter().map(|o| {
        let fi = FontInfo { px: 16.0, mono: o.mono, bold: o.weight >= 600, own: Some(o) };
        (o.family.as_str(), fi)
    });
    for (name, fi) in built_in.chain(own) {
        if face.as_ref().is_some_and(|f| !f.is_empty() && !f.eq_ignore_ascii_case(name)) {
            continue;
        }
        {
            let FontInfo { mono, bold, .. } = fi;
            let (_, h) = metrics(fi);
            let cw = if wide { 2 } else { 1 };
            // LOGFONT + elfFullName[64] + elfStyle[32] + elfScript[32]
            let mut lf = vec![0u8; 28 + 32 * cw + (64 + 32 + 32) * cw];
            lf[0..4].copy_from_slice(&(h).to_le_bytes());
            lf[16..20].copy_from_slice(&(if bold { 700i32 } else { 400 }).to_le_bytes());
            lf[23] = 1; // DEFAULT_CHARSET
            lf[24] = 3; // OUT_STROKE_PRECIS (so meldet Windows TrueType-Schriften)
            lf[26] = 1; // DRAFT_QUALITY
            lf[27] = if mono { 0x31 } else { 0x22 }; // FIXED_PITCH|FF_MODERN bzw. VARIABLE_PITCH|FF_SWISS
            let style = if bold { nocta_i18n::pick("Fett", "Bold") } else { nocta_i18n::pick("Standard", "Regular") };
            let full = if bold { format!("{name} Bold") } else { name.to_string() };
            let put = |buf: &mut Vec<u8>, off: usize, s: &str, max: usize| {
                if wide {
                    for (i, c) in s.encode_utf16().take(max - 1).enumerate() {
                        buf[off + 2 * i..off + 2 * i + 2].copy_from_slice(&c.to_le_bytes());
                    }
                } else {
                    for (i, c) in s.bytes().take(max - 1).enumerate() {
                        buf[off + i] = c;
                    }
                }
            };
            put(&mut lf, 28, name, 32);
            if ex {
                let base = 28 + 32 * cw;
                put(&mut lf, base, &full, 64);
                put(&mut lf, base + 64 * cw, style, 32);
                put(&mut lf, base + 96 * cw, "Western", 32);
            }
            // NEWTEXTMETRICEX: TEXTMETRIC (+4 ntmFlags, ntmSizeEM, ntmCellHeight, ntmAvgWidth) + FONTSIGNATURE
            let mut tm = vec![0u8; 60 + 16 + 24];
            font_metrics(fi, tm.as_mut_ptr(), wide);
            let tm_len = if wide { 60 } else { 56 };
            let ntm: [u32; 4] = [if bold { 0x20 } else { 0x40 }, 2048, h as u32, text_width(fi, "x").max(1) as u32];
            for (i, v) in ntm.iter().enumerate() {
                tm[tm_len + 4 * i..tm_len + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
            }
            // Zeichensatz Latin 1 (fsCsb[0] Bit 0)
            tm[tm_len + 16 + 16..tm_len + 16 + 20].copy_from_slice(&1u32.to_le_bytes());
            last = crate::wow::call_app(proc_, &[lf.as_ptr() as usize, tm.as_ptr() as usize, TRUETYPE_FONTTYPE, lp]) as u32 as i32;
            if last == 0 {
                return 0;
            }
        }
    }
    last
}
unsafe extern "win64" fn EnumFontsW(_hdc: usize, face: *const u16, proc_: usize, lp: usize) -> i32 {
    enum_fonts(super::fs::str_w(face), proc_, lp, true, false)
}
unsafe extern "win64" fn EnumFontsA(_hdc: usize, face: *const u8, proc_: usize, lp: usize) -> i32 {
    let f = (!face.is_null()).then(|| String::from_utf8_lossy(super::cstr_bytes(face)).into_owned());
    enum_fonts(f, proc_, lp, false, false)
}
unsafe extern "win64" fn EnumFontFamiliesW(_hdc: usize, face: *const u16, proc_: usize, lp: usize) -> i32 {
    enum_fonts(super::fs::str_w(face), proc_, lp, true, true)
}
unsafe extern "win64" fn EnumFontFamiliesA(_hdc: usize, face: *const u8, proc_: usize, lp: usize) -> i32 {
    let f = (!face.is_null()).then(|| String::from_utf8_lossy(super::cstr_bytes(face)).into_owned());
    enum_fonts(f, proc_, lp, false, true)
}
/// Filter: lfFaceName (leer = alle Familien) und lfCharSet (DEFAULT_CHARSET 1 oder ANSI 0)
unsafe extern "win64" fn EnumFontFamiliesExW(_hdc: usize, lf: *const u8, proc_: usize, lp: usize, _flags: u32) -> i32 {
    let charset = if lf.is_null() { 1 } else { *lf.add(23) };
    if charset != 0 && charset != 1 {
        return 1; // andere Zeichensätze bietet keine Schrift an
    }
    let face = if lf.is_null() { None } else { super::fs::str_w(lf.add(28) as *const u16) };
    enum_fonts(face, proc_, lp, true, true)
}
unsafe extern "win64" fn EnumFontFamiliesExA(_hdc: usize, lf: *const u8, proc_: usize, lp: usize, _flags: u32) -> i32 {
    let charset = if lf.is_null() { 1 } else { *lf.add(23) };
    if charset != 0 && charset != 1 {
        return 1;
    }
    let face = (!lf.is_null()).then(|| String::from_utf8_lossy(super::cstr_bytes(lf.add(28))).into_owned());
    enum_fonts(face, proc_, lp, false, true)
}
unsafe extern "win64" fn GetTextMetricsA(hdc: usize, tm: *mut u8) -> i32 {
    text_metrics(hdc, tm, false)
}
unsafe extern "win64" fn GetTextMetricsW(hdc: usize, tm: *mut u8) -> i32 {
    text_metrics(hdc, tm, true)
}

/// Name, unter dem GDI eine Schrift meldet
fn face_name(mono: bool, own: Option<&'static privfonts::Face>) -> &'static str {
    own.map_or(if mono { "Consolas" } else { "Segoe UI" }, |o| o.family.as_str())
}
fn dc_face(hdc: usize) -> Option<&'static str> {
    gdi(|g| {
        let f = dc_font(&g.objs, g.dcs.get(&hdc)?);
        Some(face_name(f.mono, f.own))
    })
}
/// Namen samt Null am Ende kopieren; ohne Puffer kommt die nötige Größe zurück.
unsafe extern "win64" fn GetTextFaceW(hdc: usize, n: i32, out: *mut u16) -> i32 {
    let Some(name) = dc_face(hdc) else { return 0 };
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    if out.is_null() {
        return w.len() as i32;
    }
    let k = w.len().min(n.max(0) as usize);
    for (i, c) in w[..k].iter().enumerate() {
        out.add(i).write_unaligned(if i + 1 == k { 0 } else { *c });
    }
    k as i32
}
unsafe extern "win64" fn GetTextFaceA(hdc: usize, n: i32, out: *mut u8) -> i32 {
    let Some(name) = dc_face(hdc) else { return 0 };
    if out.is_null() {
        return name.len() as i32 + 1;
    }
    let k = (name.len() + 1).min(n.max(0) as usize);
    for (i, c) in name.bytes().chain([0]).take(k).enumerate() {
        out.add(i).write(if i + 1 == k { 0 } else { c });
    }
    k as i32
}
/// Zeichensatz ANSI_CHARSET (0) wie in GetTextMetrics. FONTSIGNATURE { fsUsb[4], fsCsb[2] }: gesichert ist
/// nur Lateinisch (Unicode-Bereich 0, Codepage 1252).
unsafe extern "win64" fn GetTextCharsetInfo(hdc: usize, sig: *mut [u32; 6], _flags: u32) -> i32 {
    if dc_face(hdc).is_none() {
        return 1; // DEFAULT_CHARSET als Zeichen für einen Fehler
    }
    if !sig.is_null() {
        sig.write_unaligned([1, 0, 0, 0, 1, 0]);
    }
    0
}
unsafe extern "win64" fn GetTextCharset(hdc: usize) -> i32 {
    GetTextCharsetInfo(hdc, std::ptr::null_mut(), 0)
}

pub(crate) const DT_CENTER: u32 = 1;
pub(crate) const DT_RIGHT: u32 = 2;
pub(crate) const DT_VCENTER: u32 = 4;
pub(crate) const DT_BOTTOM: u32 = 8;
pub(crate) const DT_WORDBREAK: u32 = 0x10;
pub(crate) const DT_SINGLELINE: u32 = 0x20;
pub(crate) const DT_CALCRECT: u32 = 0x400;
pub(crate) const DT_NOPREFIX: u32 = 0x800;

unsafe fn draw_text(hdc: usize, s: &str, r: *mut Rect, flags: u32) -> i32 {
    let rc = *r;
    let text: String =
        if flags & DT_NOPREFIX != 0 { s.to_string() } else { s.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&") };
    let res = gdi(|g| {
        let dc = *g.dcs.get(&hdc)?;
        let fi = dc_font(&g.objs, &dc);
        let (_, lh) = metrics(fi);
        // Zeilen bilden
        let mut lines: Vec<String> = Vec::new();
        let raw: Vec<&str> = if flags & DT_SINGLELINE != 0 { vec![text.as_str()] } else { text.split('\n').collect() };
        for l in raw {
            let l = l.trim_end_matches('\r');
            if flags & DT_WORDBREAK != 0 && flags & DT_SINGLELINE == 0 {
                let mut cur = String::new();
                for word in l.split(' ') {
                    let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
                    if !cur.is_empty() && text_width(fi, &cand) > rc.r - rc.l {
                        lines.push(std::mem::take(&mut cur));
                        cur = word.to_string();
                    } else {
                        cur = cand;
                    }
                }
                lines.push(cur);
            } else {
                lines.push(l.to_string());
            }
        }
        let total_h = lh * lines.len() as i32;
        let max_w = lines.iter().map(|l| text_width(fi, l)).max().unwrap_or(0);
        if flags & DT_CALCRECT != 0 {
            return Some((total_h, Some((max_w, total_h))));
        }
        let mut y = if flags & DT_SINGLELINE != 0 && flags & DT_VCENTER != 0 {
            rc.t + (rc.b - rc.t - lh) / 2
        } else if flags & DT_SINGLELINE != 0 && flags & DT_BOTTOM != 0 {
            rc.b - lh
        } else {
            rc.t
        };
        let objs = &g.objs;
        with_canvas(&dc, objs, |c| {
            for l in &lines {
                let w = text_width(fi, l);
                let x = if flags & DT_CENTER != 0 {
                    rc.l + (rc.r - rc.l - w) / 2
                } else if flags & DT_RIGHT != 0 {
                    rc.r - w
                } else {
                    rc.l
                };
                render_line(c, fi, l, x, y, dc.text, dc.opaque.then_some(dc.bk));
                y += lh;
            }
        });
        Some((total_h, None))
    });
    match res {
        Some((h, Some((w, hh)))) => {
            (*r).r = rc.l + w;
            (*r).b = rc.t + hh;
            h
        }
        Some((h, None)) => h,
        None => 0,
    }
}
unsafe extern "win64" fn DrawTextA(hdc: usize, s: *const u8, n: i32, r: *mut Rect, flags: u32) -> i32 {
    let t = if n < 0 {
        String::from_utf8_lossy(super::cstr_bytes(s)).into_owned()
    } else {
        String::from_utf8_lossy(std::slice::from_raw_parts(s, n as usize)).into_owned()
    };
    draw_text(hdc, &t, r, flags)
}
unsafe extern "win64" fn DrawTextW(hdc: usize, s: *const u16, n: i32, r: *mut Rect, flags: u32) -> i32 {
    let len = if n < 0 { super::wstr_len(s) } else { n as usize };
    draw_text(hdc, &String::from_utf16_lossy(std::slice::from_raw_parts(s, len)), r, flags)
}

/// DrawTextEx: wie DrawText, zusätzlich linker/rechter Rand aus DRAWTEXTPARAMS
/// {cbSize, iTabLength, iLeftMargin, iRightMargin, uiLengthDrawn}. Eigene Tabulatorweiten
/// (DT_TABSTOP) werden nicht beachtet.
unsafe extern "win64" fn DrawTextExW(hdc: usize, s: *mut u16, n: i32, r: *mut Rect, flags: u32, p: *mut u32) -> i32 {
    if s.is_null() || r.is_null() {
        return 0;
    }
    let len = if n < 0 { super::wstr_len(s) } else { n as usize };
    let (lm, rm) = if p.is_null() { (0, 0) } else { (*p.add(2) as i32, *p.add(3) as i32) };
    (*r).l += lm;
    (*r).r -= rm;
    let h = draw_text(hdc, &String::from_utf16_lossy(std::slice::from_raw_parts(s, len)), r, flags);
    (*r).l -= lm;
    (*r).r += rm;
    if !p.is_null() {
        *p.add(4) = len as u32;
    }
    h
}
unsafe extern "win64" fn DrawTextExA(hdc: usize, s: *mut u8, n: i32, r: *mut Rect, flags: u32, p: *mut u32) -> i32 {
    if s.is_null() {
        return 0;
    }
    let len = if n < 0 { std::ffi::CStr::from_ptr(s as *const std::ffi::c_char).to_bytes().len() } else { n as usize };
    let mut w: Vec<u16> = String::from_utf8_lossy(std::slice::from_raw_parts(s, len)).encode_utf16().collect();
    let wl = w.len() as i32;
    DrawTextExW(hdc, w.as_mut_ptr(), wl, r, flags, p)
}
/// GetDCEx: DCX_WINDOW (0x1) wie GetWindowDC, sonst wie GetDC. DCX_INTERSECTRGN (0x80) bzw.
/// DCX_EXCLUDERGN (0x40) verknüpfen die Region (Bildschirmkoordinaten) mit dem Ausschneidebereich.
extern "win64" fn GetDCEx(hwnd: usize, rgn: usize, flags: u32) -> usize {
    let dc = if flags & 0x1 != 0 { GetWindowDC(hwnd) } else { GetDC(hwnd) };
    if dc != 0 && rgn > 1 && flags & 0xC0 != 0 {
        let (ox, oy) = user32::screen_offset(hwnd);
        region::clip_with(dc, rgn, -ox, -oy, flags & 0x40 != 0);
    }
    dc
}

// ---- Bitmaps ---------------------------------------------------------------------------------

extern "win64" fn CreateCompatibleBitmap(_hdc: usize, w: i32, h: i32) -> usize {
    if w <= 0 || h <= 0 || (w as i64 * h as i64) > 1 << 28 {
        return 0;
    }
    let mem = Box::leak(vec![0u32; (w * h) as usize].into_boxed_slice());
    gdi(|g| {
        let b = new_handle(g);
        g.objs.insert(b, Obj::Bitmap { w, h, ptr: mem.as_mut_ptr() as usize, bottom_up: false });
        b
    })
}

/// CreateBitmap: geräteabhängiges Bitmap, Zeilen von oben, auf WORD (2 Byte) ausgerichtet.
/// 1 Bit: 0 = Schwarz, 1 = Weiß (Monochrom-Bitmap); 16 Bit 5-5-5, 24 und 32 Bit BGR(A).
/// 4/8 Bit bräuchten die Systempalette des Geräts und melden einen Fehler.
unsafe extern "win64" fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: *const u8) -> usize {
    if w <= 0 || h <= 0 || (w as i64 * h as i64) > 1 << 28 || planes != 1 {
        crate::teb::set_last_error(87);
        return 0;
    }
    if !matches!(bpp, 1 | 16 | 24 | 32) {
        eprintln!("nocta-pe: CreateBitmap mit {bpp} Bit je Pixel wird nicht unterstützt (Gerätepalette fehlt)");
        crate::teb::set_last_error(87);
        return 0;
    }
    let (wu, hu) = (w as usize, h as usize);
    let mut px = vec![0u32; wu * hu];
    if !bits.is_null() {
        let stride = (wu * bpp as usize).div_ceil(16) * 2;
        for y in 0..hu {
            let row = std::slice::from_raw_parts(bits.add(y * stride), stride);
            for x in 0..wu {
                px[y * wu + x] = match bpp {
                    1 => {
                        if (row[x / 8] >> (7 - x % 8)) & 1 != 0 {
                            0xFFFFFF
                        } else {
                            0
                        }
                    }
                    16 => {
                        let v = u16::from_le_bytes([row[2 * x], row[2 * x + 1]]) as u32;
                        let c = |sh: u32| ((v >> sh) & 0x1F) * 255 / 31;
                        c(10) << 16 | c(5) << 8 | c(0)
                    }
                    24 => (row[3 * x + 2] as u32) << 16 | (row[3 * x + 1] as u32) << 8 | row[3 * x] as u32,
                    _ => u32::from_le_bytes([row[4 * x], row[4 * x + 1], row[4 * x + 2], row[4 * x + 3]]),
                };
            }
        }
    }
    let mem = Box::leak(px.into_boxed_slice());
    let b = gdi(|g| {
        let b = new_handle(g);
        g.objs.insert(b, Obj::Bitmap { w, h, ptr: mem.as_mut_ptr() as usize, bottom_up: false });
        b
    });
    if bpp == 1 {
        brush::set_mono(b, true);
    }
    b
}
/// Bildspeicher eines Bitmaps als Bytes in Zeilen von oben kopieren. Alle Bitmaps liegen mit 32 Bit
/// je Pixel vor, so meldet sie auch GetObject. Ergebnis: kopierte Bytes.
unsafe fn bitmap_bits(hbmp: usize, size: usize, buf: *mut u8, write: bool) -> usize {
    let info = gdi(|g| match g.objs.get(&hbmp) {
        Some(Obj::Bitmap { w, h, ptr, bottom_up }) => Some((*w as usize, *h as usize, *ptr, *bottom_up)),
        _ => None,
    });
    let Some((w, h, ptr, bottom_up)) = info else {
        crate::teb::set_last_error(6); // ERROR_INVALID_HANDLE
        return 0;
    };
    let total = w * h * 4;
    if buf.is_null() {
        return if write { 0 } else { total };
    }
    let n = size.min(total);
    let stride = w * 4;
    for y in 0..n.div_ceil(stride) {
        let line = (ptr as *mut u8).add(if bottom_up { h - 1 - y } else { y } * stride);
        let (app, len) = (buf.add(y * stride), stride.min(n - y * stride));
        if write {
            std::ptr::copy_nonoverlapping(app, line, len);
        } else {
            std::ptr::copy_nonoverlapping(line, app, len);
        }
    }
    n
}
unsafe extern "win64" fn SetBitmapBits(hbmp: usize, size: u32, bits: *mut u8) -> i32 {
    bitmap_bits(hbmp, size as usize, bits, true) as i32
}
unsafe extern "win64" fn GetBitmapBits(hbmp: usize, size: i32, bits: *mut u8) -> i32 {
    bitmap_bits(hbmp, size.max(0) as usize, bits, false) as i32
}
/// CreateBitmapIndirect: BITMAP {bmType, bmWidth, bmHeight, bmWidthBytes, bmPlanes, bmBitsPixel, bmBits}
unsafe extern "win64" fn CreateBitmapIndirect(bm: *const u8) -> usize {
    if bm.is_null() {
        return 0;
    }
    let rd = |o: usize| std::ptr::read_unaligned(bm.add(o) as *const i32);
    let planes = std::ptr::read_unaligned(bm.add(16) as *const u16) as u32;
    let bpp = std::ptr::read_unaligned(bm.add(18) as *const u16) as u32;
    let bits = crate::wow::get_ptr(bm.add(if crate::wow::active() { 20 } else { 24 })) as *const u8;
    CreateBitmap(rd(4), rd(8), planes, bpp, bits)
}

/// DIB_PAL_COLORS: Farbtabelle aus Indizes in die Palette des DC – nicht unterstützt
const DIB_PAL_COLORS: u32 = 1;

pub(super) unsafe extern "win64" fn CreateDIBSection(
    _hdc: usize,
    bmi: *const u8,
    usage: u32,
    bits: *mut usize,
    _sec: usize,
    _off: u32,
) -> usize {
    let fmt = match dib::Fmt::parse(bmi) {
        Ok(f) if usage != DIB_PAL_COLORS || f.bpp > 8 => f,
        Ok(_) => {
            eprintln!("nocta-pe: CreateDIBSection mit DIB_PAL_COLORS wird noch nicht unterstützt");
            crate::teb::set_last_error(87);
            return 0;
        }
        Err(e) => {
            eprintln!("nocta-pe: CreateDIBSection: {e} wird nicht unterstützt");
            crate::teb::set_last_error(87);
            return 0;
        }
    };
    let (w, ah, bottom_up) = (fmt.w, fmt.h, fmt.bottom_up);
    let shadow = Box::leak(vec![0u32; (w * ah) as usize].into_boxed_slice());
    // 32 Bit im Standardformat: der Programmspeicher ist zugleich der Zeichenpuffer
    let direct = fmt.bpp == 32 && fmt.masks == [0xFF0000, 0xFF00, 0xFF];
    let app = if direct { shadow.as_mut_ptr() as usize } else { Box::leak(vec![0u8; fmt.size()].into_boxed_slice()).as_mut_ptr() as usize };
    if !bits.is_null() {
        crate::wow::put_ptr(bits as *mut u8, app);
    }
    let ptr = shadow.as_mut_ptr() as usize;
    let b = gdi(|g| {
        let b = new_handle(g);
        g.objs.insert(b, Obj::Bitmap { w, h: ah, ptr, bottom_up });
        b
    });
    dib::register(b, fmt, app);
    b
}

/// Dekodiert eine gepackte DIB (BITMAPINFOHEADER/BITMAPCOREHEADER, Palette, Pixel) in
/// Zeilen von oben nach unten als 0x00RRGGBB. Unterstützt 1/4/8/16/24/32 Bit unkomprimiert
/// sowie BI_BITFIELDS; RLE-Kompression nicht (→ `None`).
pub fn decode_dib(d: &[u8]) -> Option<(i32, i32, Vec<u32>)> {
    let u16_at = |o: usize| d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let hs = u32_at(0)? as usize;
    let (w, h, bpp, comp, used, pal_entry) = if hs == 12 {
        (u16_at(4)? as i32, u16_at(6)? as i16 as i32, u16_at(10)?, 0, 0, 3)
    } else if hs >= 40 {
        (u32_at(4)? as i32, u32_at(8)? as i32, u16_at(14)?, u32_at(16)?, u32_at(32)? as usize, 4)
    } else {
        return None;
    };
    if w <= 0 || h == 0 || w > 16384 || h.abs() > 16384 || !matches!(comp, 0 | 3) {
        return None;
    }
    let (ah, bottom_up) = (h.abs(), h > 0);
    let mut off = hs;
    let masks = if comp == 3 {
        let m = if hs == 40 {
            let m = [u32_at(off)?, u32_at(off + 4)?, u32_at(off + 8)?];
            off += 12;
            m
        } else {
            [u32_at(40)?, u32_at(44)?, u32_at(48)?]
        };
        Some(m)
    } else {
        None
    };
    let pal_n = if bpp <= 8 {
        if used > 0 {
            used
        } else {
            1usize << bpp
        }
    } else {
        used
    };
    let pal: Vec<u32> = (0..pal_n)
        .map(|i| {
            let o = off + i * pal_entry;
            d.get(o..o + 3).map(|b| (b[2] as u32) << 16 | (b[1] as u32) << 8 | b[0] as u32).unwrap_or(0)
        })
        .collect();
    off += pal_n * pal_entry;
    let stride = ((w as usize * bpp as usize).div_ceil(8) + 3) & !3;
    if d.len() < off + stride * ah as usize {
        return None;
    }
    let channel = |v: u32, m: u32| -> u32 {
        if m == 0 {
            return 0;
        }
        let x = (v & m) >> m.trailing_zeros();
        let max = m >> m.trailing_zeros();
        x * 255 / max
    };
    let mut px = vec![0u32; (w * ah) as usize];
    for y in 0..ah as usize {
        let src_row = if bottom_up { ah as usize - 1 - y } else { y };
        let row = &d[off + src_row * stride..off + (src_row + 1) * stride];
        for x in 0..w as usize {
            let c = match bpp {
                1 => pal.get(((row[x / 8] >> (7 - x % 8)) & 1) as usize).copied().unwrap_or(0),
                4 => pal.get(((row[x / 2] >> if x % 2 == 0 { 4 } else { 0 }) & 0xF) as usize).copied().unwrap_or(0),
                8 => pal.get(row[x] as usize).copied().unwrap_or(0),
                16 => {
                    let v = u16::from_le_bytes([row[2 * x], row[2 * x + 1]]) as u32;
                    let [r, g, b] = masks.unwrap_or([0x7C00, 0x03E0, 0x001F]);
                    channel(v, r) << 16 | channel(v, g) << 8 | channel(v, b)
                }
                24 => (row[3 * x + 2] as u32) << 16 | (row[3 * x + 1] as u32) << 8 | row[3 * x] as u32,
                32 => {
                    let v = u32::from_le_bytes([row[4 * x], row[4 * x + 1], row[4 * x + 2], row[4 * x + 3]]);
                    match masks {
                        Some([r, g, b]) => channel(v, r) << 16 | channel(v, g) << 8 | channel(v, b),
                        // Alphakanal bleibt erhalten (Bildlisten nutzen ihn, GDI-Zeichnen ignoriert ihn)
                        None => v,
                    }
                }
                _ => return None,
            };
            px[y * w as usize + x] = c;
        }
    }
    Some((w, ah, px))
}

/// Legt ein GDI-Bitmap aus einer gepackten DIB an (für LoadImage/LoadBitmap); 0 bei Fehler.
pub fn bitmap_from_dib(d: &[u8]) -> usize {
    let Some((w, h, px)) = decode_dib(d) else { return 0 };
    let mem = Box::leak(px.into_boxed_slice());
    gdi(|g| {
        let b = new_handle(g);
        g.objs.insert(b, Obj::Bitmap { w, h, ptr: mem.as_mut_ptr() as usize, bottom_up: false });
        b
    })
}

/// GetObject: BITMAP, LOGBRUSH, LOGPEN, LOGFONT, Palettengröße in der Zeigerbreite des Programms.
/// Schriftnamen werden nicht gespeichert: LOGFONT meldet „Segoe UI“ bzw. „Consolas“ (fest).
unsafe fn get_object(h: usize, size: i32, out: *mut u8, wide: bool) -> i32 {
    let ps = crate::wow::ptr_size();
    let o = gdi(|g| g.objs.get(&h).copied());
    let mut b: Vec<u8> = Vec::new();
    match o {
        Some(Obj::Bitmap { w, h: bh, .. }) => {
            // BITMAP: bmType, bmWidth, bmHeight, bmWidthBytes, bmPlanes, bmBitsPixel, bmBits.
            // bmBits gibt es nur bei DIB-Sections (sonst NULL wie unter Windows).
            let sec = dib::info(h);
            let (bpp, stride, bits) = sec.as_ref().map_or((32u16, w * 4, 0usize), |(f, bits)| (f.bpp, f.stride as i32, *bits));
            for v in [0, w, bh, stride] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.extend_from_slice(&1u16.to_le_bytes());
            b.extend_from_slice(&bpp.to_le_bytes());
            b.resize(b.len().next_multiple_of(ps), 0);
            b.extend_from_slice(&bits.to_le_bytes()[..ps]);
            // DIBSECTION: zusätzlich BITMAPINFOHEADER, dsBitfields[3], dshSection, dsOffset
            if let Some((f, _)) = sec.filter(|_| size as usize > b.len()) {
                let comp: u32 = if f.bpp == 16 && f.masks != [0x7C00, 0x03E0, 0x001F] || f.bpp == 32 && f.masks != [0xFF0000, 0xFF00, 0xFF]
                {
                    3
                } else {
                    0
                };
                // Die Höhe ist hier immer positiv, auch wenn die oberste Zeile zuerst liegt (Microsoft, KB 186586)
                for v in [40u32, f.w as u32, f.h as u32] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                b.extend_from_slice(&1u16.to_le_bytes());
                b.extend_from_slice(&f.bpp.to_le_bytes());
                let used = if f.bpp <= 8 { 1u32 << f.bpp } else { 0 };
                for v in [comp, f.size() as u32, 0, 0, used, 0] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                for m in f.masks {
                    b.extend_from_slice(&m.to_le_bytes());
                }
                b.resize(b.len().next_multiple_of(ps), 0);
                b.extend_from_slice(&[0u8; 8][..ps]);
                b.extend_from_slice(&0u32.to_le_bytes());
                b.resize(b.len().next_multiple_of(ps), 0);
            }
        }
        Some(Obj::Brush(c)) => {
            // LOGBRUSH: lbStyle (BS_SOLID 0 / BS_NULL 1), lbColor, lbHatch (ULONG_PTR)
            b.extend_from_slice(&(if c.is_some() { 0u32 } else { 1 }).to_le_bytes());
            b.extend_from_slice(&colorref(c.unwrap_or(0)).to_le_bytes());
            b.extend_from_slice(&vec![0u8; ps]);
        }
        Some(Obj::Tile(t)) => {
            b.extend_from_slice(&t.log.0.to_le_bytes());
            b.extend_from_slice(&t.log.1.to_le_bytes());
            b.extend_from_slice(&t.log.2.to_le_bytes()[..ps]);
        }
        Some(Obj::Pen { width, color }) => {
            // LOGPEN: lopnStyle (PS_SOLID 0 / PS_NULL 5), lopnWidth (POINT), lopnColor
            b.extend_from_slice(&(if color.is_some() { 0u32 } else { 5 }).to_le_bytes());
            b.extend_from_slice(&width.to_le_bytes());
            b.extend_from_slice(&0i32.to_le_bytes());
            b.extend_from_slice(&colorref(color.unwrap_or(0)).to_le_bytes());
        }
        Some(Obj::Font { px, mono, weight, own }) => {
            b.extend_from_slice(&(-(px.round() as i32)).to_le_bytes());
            b.extend_from_slice(&[0u8; 12]);
            b.extend_from_slice(&weight.to_le_bytes());
            b.extend_from_slice(&[0, 0, 0, 1, 0, 0, 5, if mono { 1 } else { 0 }]);
            let face = face_name(mono, own);
            if wide {
                let mut w: Vec<u16> = face.encode_utf16().take(31).collect();
                w.resize(32, 0);
                w.iter().for_each(|c| b.extend_from_slice(&c.to_le_bytes()));
            } else {
                let mut a: Vec<u8> = face.bytes().take(31).collect();
                a.resize(32, 0);
                b.extend_from_slice(&a);
            }
        }
        Some(Obj::Palette) => {
            let n = palettes(|m| m.get(&h).map_or(0, |v| v.len())) as u16;
            b.extend_from_slice(&n.to_le_bytes());
        }
        Some(Obj::Region) => {
            // Regionen haben keine GetObject-Struktur (GetRegionData)
            crate::teb::set_last_error(87);
            return 0;
        }
        None => {
            crate::teb::set_last_error(6);
            return 0;
        }
    }
    if out.is_null() {
        return b.len() as i32;
    }
    let n = (size.max(0) as usize).min(b.len());
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, n);
    n as i32
}
unsafe extern "win64" fn GetObjectA(h: usize, size: i32, out: *mut u8) -> i32 {
    get_object(h, size, out, false)
}
unsafe extern "win64" fn GetObjectW(h: usize, size: i32, out: *mut u8) -> i32 {
    get_object(h, size, out, true)
}
extern "win64" fn GetObjectType(h: usize) -> u32 {
    match gdi(|g| g.objs.get(&h).copied()) {
        Some(Obj::Pen { .. }) => 1,
        Some(Obj::Brush(_) | Obj::Tile(_)) => 2,
        Some(Obj::Palette) => 5,
        Some(Obj::Font { .. }) => 6,
        Some(Obj::Bitmap { .. }) => 7,
        Some(Obj::Region) => 8,
        None => {
            if gdi(|g| g.dcs.contains_key(&h)) {
                3 // OBJ_DC
            } else {
                0
            }
        }
    }
}

const SRCCOPY: u32 = 0x00CC_0020;

extern "win64" fn StretchBlt(
    dst: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    src: usize,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    rop: u32,
) -> i32 {
    let code = (rop >> 16) as u8;
    let (dw, dh) = (dw.max(0), dh.max(0));
    let src_pix = if shapes::uses_source(code) {
        let Some(pix) = raw_pixels(src, sx, sy, sw, sh) else { return 0 };
        Some(pix)
    } else {
        None
    };
    draw(dst, |dc, objs, c| {
        let ink = brush_color(objs, dc, dc.brush).unwrap_or(Ink::Color(0));
        for y in 0..dh {
            for x in 0..dw {
                let s = src_pix.as_ref().map_or(0, |pix| {
                    let ux = (x * sw / dw.max(1)).clamp(0, sw.max(1) - 1);
                    let uy = (y * sh / dh.max(1)).clamp(0, sh.max(1) - 1);
                    pix.get((uy * sw + ux) as usize).copied().unwrap_or(0)
                });
                if code == 0xCC {
                    // SRCCOPY kopiert alle 32 Bit; der Strichmodus (SetROP2) gilt hier nicht
                    c.set_raw(dx + x, dy + y, s);
                } else if let Some(d) = c.get(dx + x, dy + y) {
                    let p = ink.at(dx + x + c.ox, dy + y + c.oy).unwrap_or(d);
                    c.set(dx + x, dy + y, shapes::rop3(code, p, s & 0xFF_FFFF, d));
                }
            }
        }
    })
    .is_some() as i32
}
/// Pixel eines DC samt oberstem Byte (Deckkraft), außerhalb 0. Eine Kopie, damit Quelle und Ziel
/// gleich sein dürfen.
pub(super) fn raw_pixels(hdc: usize, x: i32, y: i32, w: i32, h: i32) -> Option<Vec<u32>> {
    draw(hdc, |_, _, c| (0..h).flat_map(|j| (0..w).map(move |i| (i, j))).map(|(i, j)| c.get_raw(x + i, y + j).unwrap_or(0)).collect())
}
/// AlphaBlend / GdiAlphaBlend: BLENDFUNCTION als Wert (BlendOp, BlendFlags, SourceConstantAlpha,
/// AlphaFormat). Mit AC_SRC_ALPHA ist die Quelle vormultipliziertes ARGB (32 Bit), sonst wirkt nur
/// die konstante Deckkraft. Strecken wie StretchBlt (nächster Nachbar).
extern "win64" fn AlphaBlend(
    dst: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    src: usize,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    blend: u32,
) -> i32 {
    let (op, sca, fmt) = (blend & 0xFF, (blend >> 16) & 0xFF, (blend >> 24) & 0xFF);
    if op != 0 || dw < 0 || dh < 0 || sw < 0 || sh < 0 {
        crate::teb::set_last_error(87); // ERROR_INVALID_PARAMETER
        return 0;
    }
    let Some(pix) = raw_pixels(src, sx, sy, sw, sh) else { return 0 };
    let per_pixel = fmt & 1 != 0; // AC_SRC_ALPHA
    draw(dst, |_, _, c| {
        for y in 0..dh {
            for x in 0..dw {
                let ux = (x * sw / dw.max(1)).clamp(0, sw.max(1) - 1);
                let uy = (y * sh / dh.max(1)).clamp(0, sh.max(1) - 1);
                let s = pix.get((uy * sw + ux) as usize).copied().unwrap_or(0);
                let Some(d) = c.get_raw(dx + x, dy + y) else { continue };
                let ch = |v: u32, k: u32| (v >> k) & 0xFF;
                let out = if per_pixel {
                    // Ziel = Quelle·SCA + Ziel·(1 − Quellalpha·SCA)
                    let a = ch(s, 24) * sca / 255;
                    let mix = |k: u32| ((ch(s, k) * sca / 255 + ch(d, k) * (255 - a) / 255).min(255)) << k;
                    mix(0) | mix(8) | mix(16) | mix(24)
                } else {
                    let mix = |k: u32| ((ch(s, k) * sca + ch(d, k) * (255 - sca)) / 255) << k;
                    mix(0) | mix(8) | mix(16) | (d & 0xFF00_0000)
                };
                c.set_raw(dx + x, dy + y, out);
            }
        }
    })
    .is_some() as i32
}
/// gdi32-Name derselben Funktion (msimg32!AlphaBlend leitet unter Windows hierher)
extern "win64" fn GdiAlphaBlend(
    dst: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    src: usize,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    blend: u32,
) -> i32 {
    AlphaBlend(dst, dx, dy, dw, dh, src, sx, sy, sw, sh, blend)
}
/// Strecken mit einer durchsichtigen Farbe (COLORREF); das Alphabyte der Quelle zählt nicht
extern "win64" fn TransparentBlt(
    dst: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    src: usize,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    key: u32,
) -> i32 {
    if dw < 0 || dh < 0 || sw <= 0 || sh <= 0 {
        crate::teb::set_last_error(87); // ERROR_INVALID_PARAMETER
        return 0;
    }
    let Some(pix) = raw_pixels(src, sx, sy, sw, sh) else { return 0 };
    let key = px(key) & 0xFF_FFFF;
    draw(dst, |_, _, c| {
        for y in 0..dh {
            for x in 0..dw {
                let s = pix[(y * sh / dh * sw + x * sw / dw) as usize];
                if s & 0xFF_FFFF != key {
                    c.set_raw(dx + x, dy + y, s);
                }
            }
        }
    })
    .is_some() as i32
}
/// Farbverlauf über Rechtecke (GRADIENT_FILL_RECT_H 0, _V 1) oder Dreiecke (2).
/// TRIVERTEX { LONG x, y; COLOR16 Red, Green, Blue, Alpha } (16 Bytes); das Netz nennt je Figur
/// zwei bzw. drei Eckpunkte. Der rechte und der untere Rand gehören nicht dazu.
unsafe extern "win64" fn GradientFill(hdc: usize, vertices: *const u8, n: u32, mesh: *const u32, figures: u32, mode: u32) -> i32 {
    let corners = if mode == 2 { 3 } else { 2 };
    let invalid = || {
        crate::teb::set_last_error(87); // ERROR_INVALID_PARAMETER
        0
    };
    if vertices.is_null() || mesh.is_null() || mode > 2 {
        return invalid();
    }
    type Vertex = (i32, i32, [f32; 4]);
    let vertex = |i: u32| -> Vertex {
        let p = vertices.add(16 * i as usize);
        let [x, y] = (p as *const [i32; 2]).read_unaligned();
        (x, y, (p.add(8) as *const [u16; 4]).read_unaligned().map(|c| c as f32 / 256.0))
    };
    let index: Vec<u32> = (0..figures as usize * corners).map(|i| mesh.add(i).read_unaligned()).collect();
    if index.iter().any(|i| *i >= n) {
        return invalid();
    }
    let color = |v: [f32; 4]| {
        let [r, g, b, a] = v.map(|c| c.clamp(0.0, 255.0) as u32);
        a << 24 | r << 16 | g << 8 | b
    };
    draw(hdc, |_, _, c| {
        for f in index.chunks_exact(corners) {
            if mode < 2 {
                let (mut p, mut q) = (vertex(f[0]), vertex(f[1]));
                if if mode == 0 { p.0 > q.0 } else { p.1 > q.1 } {
                    std::mem::swap(&mut p, &mut q);
                }
                let (from, len) = if mode == 0 { (p.0, q.0 - p.0) } else { (p.1, q.1 - p.1) };
                for y in p.1.min(q.1)..p.1.max(q.1) {
                    for x in p.0.min(q.0)..p.0.max(q.0) {
                        let t = (if mode == 0 { x } else { y } - from) as f32 / len.max(1) as f32;
                        c.set_raw(x, y, color(std::array::from_fn(|k| p.2[k] + (q.2[k] - p.2[k]) * t)));
                    }
                }
            } else {
                let [p, q, r]: [Vertex; 3] = std::array::from_fn(|k| vertex(f[k]));
                let area = ((q.0 - p.0) * (r.1 - p.1) - (r.0 - p.0) * (q.1 - p.1)) as f32;
                if area == 0.0 {
                    continue;
                }
                for y in p.1.min(q.1).min(r.1)..p.1.max(q.1).max(r.1) {
                    for x in p.0.min(q.0).min(r.0)..p.0.max(q.0).max(r.0) {
                        // Baryzentrische Gewichte
                        let u = ((x - p.0) * (r.1 - p.1) - (r.0 - p.0) * (y - p.1)) as f32 / area;
                        let v = ((q.0 - p.0) * (y - p.1) - (x - p.0) * (q.1 - p.1)) as f32 / area;
                        let w = 1.0 - u - v;
                        if u >= 0.0 && v >= 0.0 && w >= 0.0 {
                            c.set_raw(x, y, color(std::array::from_fn(|k| p.2[k] * w + q.2[k] * u + r.2[k] * v)));
                        }
                    }
                }
            }
        }
    })
    .is_some() as i32
}
/// msimg32.dll
pub fn msimg32_exports() -> ExportTable {
    vec![
        ("AlphaBlend", AlphaBlend as *const () as usize),
        ("GradientFill", GradientFill as *const () as usize),
        ("TransparentBlt", TransparentBlt as *const () as usize),
    ]
}
pub(super) extern "win64" fn BitBlt(dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, rop: u32) -> i32 {
    StretchBlt(dst, x, y, w, h, src, sx, sy, w, h, rop)
}

/// DIB-Daten (32/24 Bit, unkomprimiert) in den DC zeichnen
unsafe extern "win64" fn StretchDIBits(
    hdc: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    bits: *const u8,
    bmi: *const u8,
    usage: u32,
    rop: u32,
) -> i32 {
    let fmt = match dib::Fmt::parse(bmi) {
        Ok(f) if rop == SRCCOPY && (usage != DIB_PAL_COLORS || f.bpp > 8) => f,
        Ok(f) => {
            eprintln!("nocta-pe: StretchDIBits mit {} Bit/Verwendung {usage}/ROP 0x{rop:x} wird noch nicht unterstützt", f.bpp);
            return 0;
        }
        Err(e) => {
            eprintln!("nocta-pe: StretchDIBits: {e} wird nicht unterstützt");
            return 0;
        }
    };
    if bits.is_null() {
        return 0;
    }
    let (w, ah) = (fmt.w, fmt.h);
    draw(hdc, |_, _, c| {
        for y in 0..dh {
            for x in 0..dw {
                let ux = sx + (x * sw / dw.max(1));
                let uy = sy + (y * sh / dh.max(1));
                if ux >= 0 && uy >= 0 && ux < w && uy < ah {
                    let row = if fmt.bottom_up { ah - 1 - uy } else { uy };
                    // SAFETY: bits zeigt laut Aufrufer auf ein Bild im Format von bmi
                    c.set(dx + x, dy + y, fmt.get(bits, ux, row));
                }
            }
        }
    })
    .map_or(0, |_| dh)
}

/// Farbtabelle der im DC gewählten DIB-Section (RGBQUAD = 0x00RRGGBB als DWORD)
fn selected_section(hdc: usize) -> Option<usize> {
    gdi(|g| match g.dcs.get(&hdc)?.target {
        Target::Bitmap(b) => Some(b),
        _ => None,
    })
    .filter(|b| dib::info(*b).is_some_and(|(f, _)| f.bpp <= 8))
}
unsafe extern "win64" fn GetDIBColorTable(hdc: usize, start: u32, n: u32, out: *mut u32) -> u32 {
    let Some((f, _)) = selected_section(hdc).and_then(dib::info) else { return 0 };
    let mut k = 0;
    for i in start as usize..(start as usize + n as usize).min(f.colors.len()) {
        *out.add(k) = f.colors[i];
        k += 1;
    }
    k as u32
}
unsafe extern "win64" fn SetDIBColorTable(hdc: usize, start: u32, n: u32, cols: *const u32) -> u32 {
    let Some(b) = selected_section(hdc) else { return 0 };
    let v = std::slice::from_raw_parts(cols, n as usize);
    dib::set_colors(b, start as usize, v) as u32
}
pub(super) unsafe extern "win64" fn SetDIBitsToDevice(
    hdc: usize,
    dx: i32,
    dy: i32,
    w: u32,
    h: u32,
    sx: i32,
    sy: i32,
    _start: u32,
    _lines: u32,
    bits: *const u8,
    bmi: *const u8,
    usage: u32,
) -> i32 {
    StretchDIBits(hdc, dx, dy, w as i32, h as i32, sx, sy, w as i32, h as i32, bits, bmi, usage, SRCCOPY)
}

/// Pixel einer Bitmap (Zeilen oben zuerst über `row_of`) bearbeiten; DIB-Sections mit eigenem
/// Format werden vorher/nachher mit dem Schattenpuffer abgeglichen
fn with_bitmap<R>(hbm: usize, f: impl FnOnce(&mut [u32], i32, i32, bool) -> R) -> Option<R> {
    gdi(|g| match g.objs.get(&hbm) {
        Some(Obj::Bitmap { w, h, ptr, bottom_up }) => {
            // SAFETY: Bitmapspeicher mit w*h Pixeln (siehe with_canvas)
            let s = unsafe { std::slice::from_raw_parts_mut(*ptr as *mut u32, (*w * *h) as usize) };
            let shadow = dib::info(hbm).is_some_and(|(_, bits)| bits != *ptr);
            if shadow {
                dib::sync_in(hbm, s);
            }
            let r = f(s, *w, *h, *bottom_up);
            if shadow {
                dib::sync_out(hbm, s);
            }
            Some(r)
        }
        _ => None,
    })
}

/// GetDIBits: Bitmap in ein DIB-Format kopieren. Mit `bits` = NULL oder biBitCount = 0 wird nur
/// der Kopf (Größe, 32 Bit, biSizeImage) ausgefüllt. Ziel 1/4/8 Bit: Graustufen-Farbtabelle
/// (1 Bit: Schwarz/Weiß), Pixel auf den nächsten Eintrag gerundet.
unsafe extern "win64" fn GetDIBits(_hdc: usize, hbm: usize, start: u32, lines: u32, bits: *mut u8, bmi: *mut u8, usage: u32) -> i32 {
    if bmi.is_null() || std::ptr::read_unaligned(bmi as *const u32) < 40 {
        return 0;
    }
    let Some((bw, bh, _)) = api::bitmap_pixels(hbm).map(|(w, h, _)| (w, h, ())) else {
        return 0;
    };
    let wr32 = |o: usize, v: u32| std::ptr::write_unaligned(bmi.add(o) as *mut u32, v);
    let bpp = std::ptr::read_unaligned(bmi.add(14) as *const u16);
    if bits.is_null() || bpp == 0 {
        if bpp == 0 {
            wr32(4, bw as u32);
            wr32(8, bh as u32);
            std::ptr::write_unaligned(bmi.add(12) as *mut u16, 1);
            std::ptr::write_unaligned(bmi.add(14) as *mut u16, 32);
            wr32(16, 0);
        }
        let w = std::ptr::read_unaligned(bmi.add(4) as *const i32);
        let b = std::ptr::read_unaligned(bmi.add(14) as *const u16) as usize;
        wr32(20, ((w as usize * b).div_ceil(32) * 4 * bh as usize) as u32);
        return bh;
    }
    if usage != 0 {
        eprintln!("nocta-pe: GetDIBits mit DIB_PAL_COLORS wird noch nicht unterstützt");
        return 0;
    }
    if bpp <= 8 {
        // Farbtabelle schreiben, bevor Fmt::parse sie liest
        let n = 1usize << bpp;
        let size = std::ptr::read_unaligned(bmi as *const u32) as usize;
        for i in 0..n {
            let v = (i * 255 / (n - 1)) as u32;
            std::ptr::write_unaligned(bmi.add(size + i * 4) as *mut u32, v << 16 | v << 8 | v);
        }
        wr32(32, 0);
    }
    let fmt = match dib::Fmt::parse(bmi) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("nocta-pe: GetDIBits: {e} wird nicht unterstützt");
            return 0;
        }
    };
    let plain32 = fmt.bpp == 32 && fmt.masks == [0xFF0000, 0xFF00, 0xFF];
    let mut cache = HashMap::new();
    with_bitmap(hbm, |px, w, h, bottom_up| {
        let mut n = 0;
        for s in start..(start + lines).min(fmt.h as u32) {
            // Speicherzeile s der DIB ↔ sichtbare Zeile y
            let y = if fmt.bottom_up { fmt.h - 1 - s as i32 } else { s as i32 };
            if y >= h {
                continue;
            }
            let src = if bottom_up { h - 1 - y } else { y };
            let row = s as i32 - start as i32;
            for x in 0..fmt.w.min(w) {
                let v = px[(src * w + x) as usize];
                if plain32 {
                    // Alpha bleibt erhalten (Symbole mit Transparenz)
                    std::ptr::write_unaligned(bits.add(row as usize * fmt.stride + x as usize * 4) as *mut u32, v);
                } else {
                    fmt.put(bits, x, row, v, &mut cache);
                }
            }
            n += 1;
        }
        n
    })
    .unwrap_or(0)
}

/// CreateDIBitmap: Farb-Bitmap in der Größe aus dem BITMAPINFOHEADER; mit CBM_INIT (4) werden
/// die DIB-Daten wie bei SetDIBits übertragen. (Windows erzeugt das Format des DCs; bei uns sind
/// Bitmaps immer 32 Bit, ein Monochrom-DC ergibt also ebenfalls ein Farb-Bitmap.)
unsafe extern "win64" fn CreateDIBitmap(hdc: usize, bih: *const u8, init: u32, bits: *const u8, bmi: *const u8, usage: u32) -> usize {
    if bih.is_null() {
        return CreateCompatibleBitmap(hdc, 1, 1);
    }
    let size = std::ptr::read_unaligned(bih as *const u32);
    let (w, h) = if size == 12 {
        // BITMAPCOREHEADER
        (std::ptr::read_unaligned(bih.add(4) as *const u16) as i32, std::ptr::read_unaligned(bih.add(6) as *const u16) as i32)
    } else {
        (std::ptr::read_unaligned(bih.add(4) as *const i32), std::ptr::read_unaligned(bih.add(8) as *const i32))
    };
    let hbm = CreateCompatibleBitmap(hdc, w, h.abs());
    if hbm != 0 && init & 4 != 0 && !bits.is_null() && !bmi.is_null() {
        SetDIBits(hdc, hbm, 0, h.unsigned_abs(), bits, bmi, usage);
    }
    hbm
}

/// SetDIBits: DIB-Zeilen `start..start+lines` in eine Bitmap übertragen
unsafe extern "win64" fn SetDIBits(_hdc: usize, hbm: usize, start: u32, lines: u32, bits: *const u8, bmi: *const u8, usage: u32) -> i32 {
    if bits.is_null() || bmi.is_null() {
        return 0;
    }
    let fmt = match dib::Fmt::parse(bmi) {
        Ok(f) if usage == 0 || f.bpp > 8 => f,
        Ok(_) => {
            eprintln!("nocta-pe: SetDIBits mit DIB_PAL_COLORS wird noch nicht unterstützt");
            return 0;
        }
        Err(e) => {
            eprintln!("nocta-pe: SetDIBits: {e} wird nicht unterstützt");
            return 0;
        }
    };
    let plain32 = fmt.bpp == 32 && fmt.masks == [0xFF0000, 0xFF00, 0xFF];
    with_bitmap(hbm, |px, w, h, bottom_up| {
        let mut n = 0;
        for s in start..(start + lines).min(fmt.h as u32) {
            let y = if fmt.bottom_up { fmt.h - 1 - s as i32 } else { s as i32 };
            if y >= h {
                continue;
            }
            let dst = if bottom_up { h - 1 - y } else { y };
            let row = s as i32 - start as i32;
            for x in 0..fmt.w.min(w) {
                px[(dst * w + x) as usize] = if plain32 {
                    std::ptr::read_unaligned(bits.add(row as usize * fmt.stride + x as usize * 4) as *const u32)
                } else {
                    fmt.get(bits, x, row)
                };
            }
            n += 1;
        }
        n
    })
    .unwrap_or(0)
}

/// GetDeviceCaps: Werte eines Bildschirm-Gerätekontexts (96 dpi, 32 Bit Farbe, Größe wie
/// GetSystemMetrics). Drucker-Kontexte gibt es nicht.
extern "win64" fn GetDeviceCaps(_hdc: usize, index: i32) -> i32 {
    let screen = &super::display::screens()[0];
    let (w, h) = (screen.w, screen.h);
    match index {
        0 => 0x0400,             // DRIVERVERSION
        2 => 1,                  // TECHNOLOGY: DT_RASDISPLAY
        4 => w * 254 / 960,      // HORZSIZE (mm bei 96 dpi)
        6 => h * 254 / 960,      // VERTSIZE
        8 | 118 => w,            // HORZRES, DESKTOPHORZRES
        10 | 117 => h,           // VERTRES, DESKTOPVERTRES
        12 => 32,                // BITSPIXEL
        14 => 1,                 // PLANES
        16 => -1,                // NUMBRUSHES
        18 => -1,                // NUMPENS
        20 => 0,                 // NUMMARKERS
        22 => -1,                // NUMFONTS
        24 => -1,                // NUMCOLORS (mehr als 8 Bit)
        26 => 0,                 // PDEVICESIZE
        28 => 0,                 // CURVECAPS
        30 => 0,                 // LINECAPS
        32 => 0,                 // POLYGONALCAPS
        34 => 0x7807,            // TEXTCAPS
        36 => 0,                 // CLIPCAPS
        38 => 0x7E99,            // RASTERCAPS (BITBLT, DI_BITMAP, STRETCHBLT …)
        40 | 42 => 36,           // ASPECTX, ASPECTY
        44 => 51,                // ASPECTXY
        88 | 90 => 96,           // LOGPIXELSX, LOGPIXELSY
        104 => 0,                // SIZEPALETTE
        106 => 0,                // NUMRESERVED
        108 => 24,               // COLORRES
        110..=115 => 0,          // PHYSICALWIDTH … SCALINGFACTORY (nur Drucker)
        116 => screen.hz as i32, // VREFRESH
        119 => 1,                // BLTALIGNMENT
        120 => 0,                // SHADEBLENDCAPS
        121 => 0,                // COLORMGMTCAPS
        _ => 0,
    }
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        GetDeviceCaps,
        GetObjectW,
        GetObjectType,
        CreatePalette,
        SelectPalette,
        RealizePalette,
        GetPaletteEntries,
        SetPaletteEntries,
        ResizePalette,
        GetSystemPaletteEntries,
        GetSystemPaletteUse,
        GetNearestPaletteIndex,
        CreateCompatibleDC,
        CreateDCW,
        CreateDCA,
        CreateICW,
        CreateICA,
        DeleteDC,
        SaveDC,
        RestoreDC,
        GetStockObject,
        CreateSolidBrush,
        CreatePen,
        CreateFontIndirectA,
        CreateFontIndirectW,
        CreateFontA,
        CreateFontW,
        SelectObject,
        DeleteObject,
        SetDCBrushColor,
        SetDCPenColor,
        SetTextColor,
        GetTextColor,
        SetBkColor,
        GetBkColor,
        SetBkMode,
        SetTextAlign,
        GetTextAlign,
        GetLayout,
        SetLayout,
        GetBkMode,
        GetDCBrushColor,
        GetDCPenColor,
        GetTextFaceW,
        GetTextFaceA,
        GetTextCharsetInfo,
        GetTextCharset,
        GetCharABCWidthsW,
        Rectangle,
        Ellipse,
        MoveToEx,
        LineTo,
        SetPixel,
        GetPixel,
        GetFontData,
        GetNearestColor,
        SetPixelV,
        TextOutA,
        TextOutW,
        GetTextExtentPoint32A,
        GetTextExtentPoint32W,
        GetCharWidthW,
        GetCharWidth32W,
        GetCharWidthA,
        GetCharWidth32A,
        GetTextExtentExPointW,
        GetTextExtentExPointA,
        GetTextMetricsA,
        GetTextMetricsW,
        CreateCompatibleBitmap,
        CreateBitmap,
        CreateBitmapIndirect,
        SetBitmapBits,
        GetBitmapBits,
        CreateDIBSection,
        CreateDIBitmap,
        EnumFontsW,
        EnumFontsA,
        EnumFontFamiliesW,
        EnumFontFamiliesA,
        EnumFontFamiliesExW,
        EnumFontFamiliesExA,
        GetDIBColorTable,
        SetDIBColorTable,
        GetObjectA,
        BitBlt,
        StretchBlt,
        GdiAlphaBlend,
        StretchDIBits,
        SetDIBitsToDevice,
        GetDIBits,
        SetDIBits,
    ];
    v.extend(region::exports());
    v.extend(shapes::exports());
    v.extend(privfonts::exports());
    v.extend(advanced::exports());
    // Eigene Funktionen statt Alias: die 32-Bit-Signatur kommt über den Namen
    v.push(("GetTextExtentPointA", GetTextExtentPointA as *const () as usize));
    v.push(("GetTextExtentPointW", GetTextExtentPointW as *const () as usize));
    v
}

/// Ältere Namen von GetTextExtentPoint32A/W (gleiches Verhalten)
unsafe extern "win64" fn GetTextExtentPointA(hdc: usize, s: *const u8, n: i32, size: *mut [i32; 2]) -> i32 {
    GetTextExtentPoint32A(hdc, s, n, size)
}
unsafe extern "win64" fn GetTextExtentPointW(hdc: usize, s: *const u16, n: i32, size: *mut [i32; 2]) -> i32 {
    GetTextExtentPoint32W(hdc, s, n, size)
}

/// user32-Funktionen, die in gdi32.rs umgesetzt sind (DCs, Text, Rechtecke)
pub fn user32_exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        GetDC,
        GetWindowDC,
        WindowFromDC,
        GetDCEx,
        ReleaseDC,
        FillRect,
        FrameRect,
        DrawTextA,
        DrawTextW,
        DrawTextExA,
        DrawTextExW,
        GetSysColor,
        GetSysColorBrush
    ];
    v.extend(frames::exports());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_marks_take_no_room() {
        assert_eq!(shown("\u{2068}Größe\u{2069}\u{200F}").collect::<String>(), "Größe");
    }

    #[test]
    fn decode_dib_formats() {
        // 2×2, 8 Bit, unten-nach-oben, Palette Rot/Blau
        let mut d = vec![0u8; 40];
        d[0] = 40;
        d[4] = 2;
        d[8] = 2;
        d[12] = 1;
        d[14] = 8;
        d[32] = 2;
        d.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]); // BGRA: Rot, Blau
        d.extend_from_slice(&[0, 1, 0, 0, 1, 0, 0, 0]); // untere Zeile: Rot Blau, obere: Blau Rot
        let (w, h, px) = decode_dib(&d).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(px, [0x0000FF, 0xFF0000, 0xFF0000, 0x0000FF]);
        // 24 Bit, oben-nach-unten (negative Höhe), 1×1, Zeile auf 4 Bytes aufgefüllt
        let mut e = vec![0u8; 40];
        e[0] = 40;
        e[4] = 1;
        e[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        e[14] = 24;
        e.extend_from_slice(&[0x11, 0x22, 0x33, 0]);
        assert_eq!(decode_dib(&e).unwrap().2, [0x332211]);
        // RLE (Kompression 1) wird abgelehnt
        e[16] = 1;
        assert!(decode_dib(&e).is_none());
    }
    #[test]
    fn colorref_roundtrip() {
        assert_eq!(px(0x0000FF), 0xFF0000); // RGB(255,0,0)
        assert_eq!(colorref(px(0x123456)), 0x123456);
    }
    #[test]
    fn memory_dc_drawing() {
        let dc = CreateCompatibleDC(0);
        let bmp = CreateCompatibleBitmap(0, 20, 10);
        SelectObject(dc, bmp);
        let red = CreateSolidBrush(0x0000FF);
        unsafe { FillRect(dc, &Rect { l: 2, t: 2, r: 6, b: 6 }, red) };
        assert_eq!(GetPixel(dc, 3, 3), 0x0000FF);
        assert_eq!(GetPixel(dc, 7, 3), 0);
        SetPixel(dc, 10, 5, 0x00FF00);
        assert_eq!(GetPixel(dc, 10, 5), 0x00FF00);
        // BitBlt innerhalb derselben Bitmap
        assert_eq!(BitBlt(dc, 12, 2, 4, 4, dc, 2, 2, SRCCOPY), 1);
        assert_eq!(GetPixel(dc, 13, 3), 0x0000FF);
        DeleteObject(red);
        DeleteDC(dc);
    }
}

// ---- Hilfen für eingebaute Steuerelemente (user32) -------------------------------------------
// Farben hier als Pixel 0x00RRGGBB.

pub(crate) mod api {
    use super::*;

    pub fn fill(hdc: usize, l: i32, t: i32, r: i32, b: i32, c: u32) {
        draw(hdc, |_, _, cv| cv.fill(l, t, r, b, c));
    }
    /// Füllt mit einem Pinsel (HBRUSH oder COLOR_xxx+1) – wie FillRect
    pub fn fill_brush(hdc: usize, l: i32, t: i32, r: i32, b: i32, brush: usize) {
        // SAFETY: lokales RECT
        unsafe { FillRect(hdc, &Rect { l, t, r, b }, brush) };
    }
    /// Abgerundetes Rechteck mit weicher Kante; `border` = None: ohne Rand
    pub fn round_rect(hdc: usize, l: i32, t: i32, r: i32, b: i32, radius: f32, fill: Option<u32>, border: Option<u32>) {
        draw(hdc, |_, _, cv| {
            let (w, h) = ((r - l) as f32, (b - t) as f32);
            let rad = radius.min(w / 2.0).min(h / 2.0);
            for y in t..b {
                for x in l..r {
                    // Abstand zur abgerundeten Form (negativ = innen)
                    let px = x as f32 + 0.5 - l as f32;
                    let py = y as f32 + 0.5 - t as f32;
                    let qx = (px - w / 2.0).abs() - (w / 2.0 - rad);
                    let qy = (py - h / 2.0).abs() - (h / 2.0 - rad);
                    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - rad;
                    let cover = (0.5 - outside).clamp(0.0, 1.0);
                    if cover <= 0.0 {
                        continue;
                    }
                    let inner = (0.5 - (outside + 1.0)).clamp(0.0, 1.0);
                    if let Some(f) = fill {
                        cv.blend(x, y, f, (inner * 255.0) as u8);
                    }
                    if let Some(bc) = border {
                        cv.blend(x, y, bc, ((cover - inner) * 255.0) as u8);
                    } else if let Some(f) = fill {
                        cv.blend(x, y, f, ((cover - inner) * 255.0) as u8);
                    }
                }
            }
        });
    }
    /// Linie mit Stiftbreite `w` (ohne Kantenglättung)
    pub fn line(hdc: usize, x0: i32, y0: i32, x1: i32, y1: i32, w: i32, c: u32) {
        draw(hdc, |_, _, cv| {
            let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
            for i in 0..=steps {
                let x = x0 + (x1 - x0) * i / steps;
                let y = y0 + (y1 - y0) * i / steps;
                cv.fill(x - w / 2, y - w / 2, x - w / 2 + w, y - w / 2 + w, c);
            }
        });
    }
    pub fn text_color(hdc: usize, c: u32) {
        SetTextColor(hdc, colorref(c));
    }
    /// Gewählte Textfarbe (0xRRGGBB)
    pub fn current_text_color(hdc: usize) -> u32 {
        colorref(GetTextColor(hdc)) // vertauscht Rot und Blau, also auch zurück
    }
    pub fn transparent(hdc: usize) {
        SetBkMode(hdc, 1);
    }
    pub fn select(hdc: usize, obj: usize) -> usize {
        SelectObject(hdc, obj)
    }
    /// Schrift aus Punktgröße und Namen (Dialogvorlagen, DS_SETFONT)
    pub fn font_pt(points: i32, weight: i32, face: &str) -> usize {
        font_obj(-(points * 96 / 72), weight, 0, face)
    }
    pub fn default_font() -> usize {
        GetStockObject(17)
    }
    /// DrawText mit Rust-Zeichenkette; liefert Höhe, bei DT_CALCRECT auch die Größe
    pub fn text(hdc: usize, s: &str, l: i32, t: i32, r: i32, b: i32, flags: u32) -> (i32, i32) {
        let mut rc = Rect { l, t, r, b };
        // SAFETY: lokales RECT
        let h = unsafe { draw_text(hdc, s, &mut rc, flags | DT_NOPREFIX) };
        (rc.r - rc.l, h)
    }
    /// Textbreite und Zeilenhöhe der aktuellen Schrift
    pub fn text_size(hdc: usize, s: &str) -> (i32, i32) {
        let mut sz = [0i32; 2];
        // SAFETY: lokales Feld
        unsafe { text_extent(hdc, s, &mut sz) };
        sz.into()
    }
    /// DC, der direkt in `buf` (w×h, 0x00RRGGBB, oben zuerst) zeichnet. Mit [`release_pixels`] freigeben.
    pub fn pixels_dc(buf: &mut [u32], w: i32, h: i32) -> usize {
        assert!(buf.len() >= (w * h).max(0) as usize);
        gdi(|g| {
            let b = new_handle(g);
            g.objs.insert(b, Obj::Bitmap { w, h, ptr: buf.as_mut_ptr() as usize, bottom_up: false });
            let dc = new_dc(g, Target::Bitmap(b));
            g.dcs.get_mut(&dc).unwrap().bitmap = b;
            dc
        })
    }
    pub fn release_pixels(hdc: usize) {
        gdi(|g| {
            if let Some(d) = g.dcs.remove(&hdc) {
                g.objs.remove(&d.bitmap);
            }
        });
    }
    /// BitBlt (SRCCOPY) für andere Module
    pub fn blit(dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32) -> bool {
        BitBlt(dst, x, y, w, h, src, sx, sy, SRCCOPY) != 0
    }
    pub fn get_dc(hwnd: usize) -> usize {
        GetDC(hwnd)
    }
    pub fn release_dc(hwnd: usize, hdc: usize) {
        ReleaseDC(hwnd, hdc);
    }
    pub fn memory_dc() -> usize {
        CreateCompatibleDC(0)
    }
    pub fn delete_dc(hdc: usize) {
        DeleteDC(hdc);
    }
    pub fn brush_px(brush: usize) -> Option<u32> {
        gdi(|g| {
            let dc = Dc {
                target: Target::Bitmap(0),
                brush: 0,
                pen: 0,
                font: 0,
                bitmap: 0,
                text: 0,
                bk: 0,
                opaque: false,
                pos: (0, 0),
                align: 0,
                dc_brush: 0xFFFFFF,
                dc_pen: 0,
                worg: (0, 0),
                vorg: (0, 0),
                brush_org: (0, 0),
                rop2: 13,
                stretch: 1,
                poly_fill: 1,
                layout: 0,
                clip: 0,
                advanced: Default::default(),
            };
            // Muster: die Farbe der ersten Ecke
            brush_color(&g.objs, &dc, brush).and_then(|i| i.at(0, 0))
        })
    }
    /// Pixel einer Bitmap (oben zuerst, 0xAARRGGBB wie gespeichert) für Bildlisten.
    pub fn bitmap_pixels(hbm: usize) -> Option<(i32, i32, Vec<u32>)> {
        gdi(|g| match g.objs.get(&hbm) {
            Some(Obj::Bitmap { w, h, ptr, bottom_up }) => {
                // SAFETY: Bitmapspeicher mit w*h Pixeln (siehe with_canvas)
                let s = unsafe { std::slice::from_raw_parts(*ptr as *const u32, (*w * *h) as usize) };
                let mut v = Vec::with_capacity(s.len());
                for y in 0..*h {
                    let row = if *bottom_up { *h - 1 - y } else { y };
                    v.extend_from_slice(&s[(row * *w) as usize..((row + 1) * *w) as usize]);
                }
                Some((*w, *h, v))
            }
            _ => None,
        })
    }
    /// Neue Bitmap aus Pixeln 0xAARRGGBB (oben zuerst)
    pub fn bitmap_from_pixels(w: i32, h: i32, px: Vec<u32>) -> usize {
        let mem = Box::leak(px.into_boxed_slice());
        gdi(|g| {
            let b = new_handle(g);
            g.objs.insert(b, Obj::Bitmap { w, h, ptr: mem.as_mut_ptr() as usize, bottom_up: false });
            b
        })
    }
    /// Zeichnet `w`×`h` Pixel 0xAARRGGBB mit Alpha-Mischung an (x, y).
    pub fn blend_pixels(hdc: usize, x: i32, y: i32, w: i32, h: i32, pix: &[u32]) {
        draw(hdc, |_, _, cv| {
            for yy in 0..h {
                for xx in 0..w {
                    let p = pix[(yy * w + xx) as usize];
                    cv.blend(x + xx, y + yy, p & 0xFFFFFF, (p >> 24) as u8);
                }
            }
        });
    }
    pub fn sys_px(i: usize) -> u32 {
        sys_color(i)
    }
    /// Eigene Rasterung (GDI+): `f` bekommt die logischen Grenzen (l, t, r, b) der Fläche und
    /// eine Zeichenfunktion (x, y, Farbe 0xRRGGBB, Deckung 0…255, ersetzen statt mischen). In einem Bild
    /// führt sie anders als GDI die Deckkraft im obersten Byte mit, vormultipliziert: So malen Programme
    /// den Inhalt durchscheinender Fenster (UpdateLayeredWindow) und mischen danach selbst weiter.
    pub fn raster(hdc: usize, f: impl FnOnce((i32, i32, i32, i32), &mut dyn FnMut(i32, i32, u32, u8, bool))) -> bool {
        draw(hdc, |dc, _, cv| {
            let b = (-cv.ox, -cv.oy, cv.w - cv.ox, cv.h - cv.oy);
            let picture = matches!(dc.target, Target::Bitmap(_));
            let mut put = |x: i32, y: i32, c: u32, a: u8, copy: bool| match (picture, copy) {
                (true, _) => {
                    let Some(d) = cv.get_raw(x, y) else { return };
                    let (a, rest) = (a as u32, if copy { 0 } else { 255 - a as u32 });
                    let c = c | 0xFF00_0000;
                    let mix = |k: u32| (((c >> k & 0xFF) * a + (d >> k & 0xFF) * rest + 127) / 255) << k;
                    cv.set_raw(x, y, mix(24) | mix(16) | mix(8) | mix(0));
                }
                (false, true) => cv.set(x, y, c),
                (false, false) => cv.blend(x, y, c, a),
            };
            f(b, &mut put)
        })
        .is_some()
    }
}
