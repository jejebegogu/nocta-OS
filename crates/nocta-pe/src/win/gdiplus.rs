#![allow(non_snake_case)]
//! gdiplus.dll (flache API, `Gdip*`) – eigene Umsetzung.
//!
//! Quellen: Microsoft-Dokumentation „GDI+ Flat API“, „Status enumeration“, „PixelFormat
//! constants“, „BitmapData“, „ImageCodecInfo“, „GdiplusStartupInput/-Output“.
//! Objekte (Bilder, Grafikkontexte, Stifte, Pinsel, Pfade) sind Kennungen in einer Tabelle.
//! Gezeichnet wird mit eigener Rasterung (Polygone, Kantenglättung mit 4×4 Abtastungen) in
//! Gerätekontexte (über gdi32) oder in Bilder (ARGB, nicht vormultipliziert gespeichert).
//! Hier stehen Bilder, Pfade, Rasterung und das Zeichnen von Bildern; Matrizen, Regionen und Zustände in
//! [`space`], Pinsel, Stifte und Farbänderungen in [`paint`]. Nicht umgesetzt (klarer Status statt Attrappe,
//! KI-PE-030): JPEG/GIF/TIFF/EMF, Text, Verläufe entlang von Pfaden, eigene Linienenden.

mod paint;
mod space;

use super::gfx::com::first_time;
use super::gfx::d2d::path::Matrix;
use crate::wow;
use paint::*;
use space::View;
use std::collections::HashMap;
use std::sync::Mutex;

// Status
const OK: u32 = 0;
const GENERIC_ERROR: u32 = 1;
const INVALID_PARAMETER: u32 = 2;
const OBJECT_BUSY: u32 = 4;
const NOT_IMPLEMENTED: u32 = 6;
const WRONG_STATE: u32 = 8;
const FILE_NOT_FOUND: u32 = 10;
const UNKNOWN_IMAGE_FORMAT: u32 = 13;
const UNSUPPORTED_VERSION: u32 = 17;
const NOT_INITIALIZED: u32 = 18;

// Pixelformate
const PF_24RGB: u32 = 0x0002_1808;
const PF_32RGB: u32 = 0x0002_2009;
const PF_32ARGB: u32 = 0x0026_200A;
const PF_32PARGB: u32 = 0x000E_200B;

/// Bild: Pixel 0xAARRGGBB (nicht vormultipliziert), oben zuerst. `ext`: Speicher des Programms
/// (GdipCreateBitmapFromScan0 mit Scan0) – dann wird nach jeder Änderung zurückgeschrieben.
#[derive(Clone)]
struct Img {
    w: i32,
    h: i32,
    fmt: u32,
    px: Vec<u32>,
    ext: Option<(usize, i32)>,
    /// laufende Sperre: (Puffer, eigener Puffer?, Rechteck, Format, Schreibmodus)
    lock: Option<(usize, bool, (i32, i32, i32, i32), u32, bool, i32)>,
}

#[derive(Clone, Copy)]
enum Target {
    Dc(usize),
    Image(usize),
}

struct Gfx {
    target: Target,
    v: View,
    /// Gemerkte Zustände mit ihrer Kennung (GdipSaveGraphics, Container)
    saved: Vec<(u32, View)>,
    /// Gerätekontext, den das Programm gerade von GdipGetDC hat
    dc: Option<Lent>,
}
impl Gfx {
    fn new(target: Target) -> Gfx {
        Gfx { target, v: View::new(), saved: Vec::new(), dc: None }
    }
}

/// Verliehener Gerätekontext. Zeichnet der Grafikkontext in ein Bild, ist es ein Speicherkontext
/// mit einer Kopie davon; `before` sind deren Pixel bei der Übergabe.
struct Lent {
    hdc: usize,
    copy: Option<(usize, usize, Vec<u32>)>, // (Bitmap, vorher ausgewähltes Objekt, before)
}

#[derive(Clone)]
struct Path {
    figures: Vec<(Vec<(f32, f32)>, bool)>,
    /// neue Figur beginnen (nach StartPathFigure/ClosePathFigure)
    open_new: bool,
    winding: bool,
}

enum Obj {
    Image(Img),
    Graphics(Gfx),
    Pen(Pen),
    Brush(Brush),
    Path(Path),
    Matrix(Matrix),
    Region(space::Region),
    Attributes(Attributes),
}

struct Table {
    next: usize,
    objs: HashMap<usize, Obj>,
    started: usize,
}

static T: Mutex<Option<Table>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    let mut g = T.lock().unwrap();
    f(g.get_or_insert_with(|| Table { next: 0x4750_0000, objs: HashMap::new(), started: 0 }))
}

fn add(o: Obj) -> usize {
    with(|t| {
        t.next += 16;
        t.objs.insert(t.next, o);
        t.next
    })
}

/// Kennung ins Ausgabefeld des Programms schreiben
unsafe fn out(p: *mut u8, v: usize) -> u32 {
    if p.is_null() {
        return INVALID_PARAMETER;
    }
    wow::put_ptr(p, v);
    OK
}

fn started() -> bool {
    with(|t| t.started > 0)
}

// ---- Start ---------------------------------------------------------------------------------

extern "win64" fn notification_hook(token: *mut u8) -> u32 {
    if !token.is_null() {
        // SAFETY: Ausgabefeld des Programms
        unsafe { wow::put_ptr(token, 1) };
    }
    OK
}
extern "win64" fn notification_unhook(_token: usize) {}

/// GdiplusStartup(token*, GdiplusStartupInput*, GdiplusStartupOutput*)
unsafe extern "win64" fn GdiplusStartup(token: *mut u8, input: *const u8, output: *mut u8) -> u32 {
    if token.is_null() || input.is_null() {
        return INVALID_PARAMETER;
    }
    let version = *(input as *const u32);
    if !(1..=3).contains(&version) {
        return UNSUPPORTED_VERSION;
    }
    let ps = wow::ptr_size();
    // {Version, DebugEventCallback, SuppressBackgroundThread, SuppressExternalCodecs}
    let suppress = *(input.add(2 * ps) as *const i32) != 0;
    if suppress {
        if output.is_null() {
            return INVALID_PARAMETER;
        }
        let (hook, unhook) = if wow::active() {
            (
                wow::native_thunk(notification_hook as *const () as usize, b"w") as usize,
                wow::native_thunk(notification_unhook as *const () as usize, b"w") as usize,
            )
        } else {
            (notification_hook as *const () as usize, notification_unhook as *const () as usize)
        };
        wow::put_ptr(output, hook);
        wow::put_ptr(output.add(ps), unhook);
    }
    with(|t| t.started += 1);
    wow::put_ptr(token, 0x4750_0001);
    OK
}

extern "win64" fn GdiplusShutdown(_token: usize) {
    with(|t| {
        t.started = t.started.saturating_sub(1);
        if t.started == 0 {
            t.objs.clear();
        }
    });
}

unsafe extern "win64" fn GdipAlloc(n: usize) -> usize {
    super::heap::malloc(n.max(1)) as usize
}
unsafe extern "win64" fn GdipFree(p: usize) {
    if p != 0 {
        super::heap::free(p as *mut u8);
    }
}

// ---- Pixelformate --------------------------------------------------------------------------

fn bytes_per_px(fmt: u32) -> Option<usize> {
    match fmt {
        PF_24RGB => Some(3),
        PF_32RGB | PF_32ARGB | PF_32PARGB => Some(4),
        _ => None,
    }
}

/// Pixel im Format `fmt` lesen → 0xAARRGGBB (nicht vormultipliziert)
unsafe fn read_px(p: *const u8, fmt: u32) -> u32 {
    match fmt {
        PF_24RGB => 0xFF00_0000 | (*p.add(2) as u32) << 16 | (*p.add(1) as u32) << 8 | *p as u32,
        PF_32RGB => 0xFF00_0000 | (std::ptr::read_unaligned(p as *const u32) & 0xFF_FFFF),
        PF_32PARGB => unpremul(std::ptr::read_unaligned(p as *const u32)),
        _ => std::ptr::read_unaligned(p as *const u32),
    }
}
unsafe fn write_px(p: *mut u8, fmt: u32, c: u32) {
    match fmt {
        PF_24RGB => {
            *p = c as u8;
            *p.add(1) = (c >> 8) as u8;
            *p.add(2) = (c >> 16) as u8;
        }
        PF_32RGB => std::ptr::write_unaligned(p as *mut u32, c | 0xFF00_0000),
        PF_32PARGB => std::ptr::write_unaligned(p as *mut u32, premul(c)),
        _ => std::ptr::write_unaligned(p as *mut u32, c),
    }
}
fn premul(c: u32) -> u32 {
    let a = c >> 24;
    let m = |k: u32| (((c >> k) & 0xFF) * a / 255) << k;
    (a << 24) | m(16) | m(8) | m(0)
}
fn unpremul(c: u32) -> u32 {
    let a = c >> 24;
    if a == 0 {
        return 0;
    }
    let m = |k: u32| ((((c >> k) & 0xFF) * 255 / a).min(255)) << k;
    (a << 24) | m(16) | m(8) | m(0)
}

impl Img {
    fn new(w: i32, h: i32, fmt: u32) -> Img {
        let fill = if fmt == PF_32ARGB || fmt == PF_32PARGB { 0 } else { 0xFF00_0000 };
        Img { w, h, fmt, px: vec![fill; (w.max(0) * h.max(0)) as usize], ext: None, lock: None }
    }
    /// Pixel aus dem Programmspeicher neu einlesen (Scan0-Bitmaps)
    fn pull(&mut self) {
        if let Some((p, stride)) = self.ext {
            let bpp = bytes_per_px(self.fmt).unwrap_or(4);
            for y in 0..self.h {
                for x in 0..self.w {
                    let at = (p as isize + y as isize * stride as isize + (x as usize * bpp) as isize) as *const u8;
                    // SAFETY: Programmspeicher, laut GdipCreateBitmapFromScan0 h Zeilen zu stride Byte
                    self.px[(y * self.w + x) as usize] = unsafe { read_px(at, self.fmt) };
                }
            }
        }
    }
    fn push(&self) {
        if let Some((p, stride)) = self.ext {
            let bpp = bytes_per_px(self.fmt).unwrap_or(4);
            for y in 0..self.h {
                for x in 0..self.w {
                    let at = (p as isize + y as isize * stride as isize + (x as usize * bpp) as isize) as *mut u8;
                    // SAFETY: Programmspeicher (siehe pull)
                    unsafe { write_px(at, self.fmt, self.px[(y * self.w + x) as usize]) };
                }
            }
        }
    }
}

fn img<R>(h: usize, f: impl FnOnce(&mut Img) -> R) -> Option<R> {
    with(|t| match t.objs.get_mut(&h) {
        Some(Obj::Image(i)) => Some(f(i)),
        _ => None,
    })
}

// ---- Bilder anlegen ------------------------------------------------------------------------

unsafe extern "win64" fn GdipCreateBitmapFromScan0(w: i32, h: i32, stride: i32, fmt: u32, scan0: usize, outp: *mut u8) -> u32 {
    if w <= 0 || h <= 0 || outp.is_null() {
        return INVALID_PARAMETER;
    }
    let Some(bpp) = bytes_per_px(fmt) else {
        eprintln!("nocta-pe: GDI+: Pixelformat {fmt:#x} wird nicht unterstützt (KI-PE-030)");
        return NOT_IMPLEMENTED;
    };
    let mut i = Img::new(w, h, fmt);
    if scan0 != 0 {
        if (stride.unsigned_abs() as usize) < w as usize * bpp {
            return INVALID_PARAMETER;
        }
        i.ext = Some((scan0, stride));
        i.pull();
    }
    out(outp, add(Obj::Image(i)))
}

unsafe extern "win64" fn GdipCreateBitmapFromHBITMAP(hbm: usize, _pal: usize, outp: *mut u8) -> u32 {
    let Some((w, h, px)) = super::gdi32::api::bitmap_pixels(hbm) else { return INVALID_PARAMETER };
    // Geräteabhängige Bitmaps haben kein Alpha: wie Windows als 32bppRGB
    let px = px.into_iter().map(|c| c | 0xFF00_0000).collect();
    out(outp, add(Obj::Image(Img { w, h, fmt: PF_32RGB, px, ext: None, lock: None })))
}

/// Leere 32-Bit-DIB-Sektion, oberste Zeile zuerst: (Bitmap, Pixel)
unsafe fn section(w: i32, h: i32) -> Option<(usize, *mut u32)> {
    let mut head = [0u8; 40];
    for (at, v) in [(0, 40), (4, w), (8, -h), (12, 1 | 32 << 16)] {
        head[at..at + 4].copy_from_slice(&i32::to_le_bytes(v));
    }
    // CreateDIBSection schreibt die Adresse in der Zeigerbreite des Programms
    let mut bits = [0u8; 8];
    let hbm = super::gdi32::CreateDIBSection(0, head.as_ptr(), 0, bits.as_mut_ptr() as *mut usize, 0, 0);
    (hbm != 0).then(|| (hbm, wow::get_ptr(bits.as_ptr()) as *mut u32))
}

/// 32-Bit-DIB-Sektion mit dem Bild auf der Hintergrundfarbe; wie unter Windows behalten die Pixel
/// ihre Deckkraft (vormultipliziert), damit AlphaBlend damit arbeiten kann
unsafe extern "win64" fn GdipCreateHBITMAPFromBitmap(h: usize, outp: *mut u8, background: u32) -> u32 {
    if outp.is_null() {
        return INVALID_PARAMETER;
    }
    let mut hbm = 0;
    let r = img(h, |i| {
        i.pull();
        let Some((bitmap, bits)) = section(i.w, i.h) else { return Err(GENERIC_ERROR) };
        hbm = bitmap;
        let to = std::slice::from_raw_parts_mut(bits, i.px.len());
        for (d, &s) in to.iter_mut().zip(&i.px) {
            let a = s >> 24;
            let mix = |shift: u32| {
                let (fg, bg, bg_a) = (s >> shift & 255, background >> shift & 255, background >> 24);
                (fg * a + bg * bg_a / 255 * (255 - a) + 127) / 255
            };
            let alpha = a + ((background >> 24) * (255 - a) + 127) / 255;
            *d = alpha << 24 | mix(16) << 16 | mix(8) << 8 | mix(0);
        }
        Ok(())
    });
    if hbm != 0 {
        wow::put_ptr(outp, hbm);
    }
    match r {
        Some(r) => r.err().unwrap_or(OK),
        None => INVALID_PARAMETER,
    }
}

/// Bilddatei dekodieren: PNG, BMP, JPEG und GIF
fn decode(d: &[u8]) -> Result<Img, u32> {
    if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut dec = png::Decoder::new(d);
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = dec.read_info().map_err(|_| GENERIC_ERROR)?;
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).map_err(|_| GENERIC_ERROR)?;
        let (w, h) = (info.width as i32, info.height as i32);
        let b = &buf[..info.buffer_size()];
        let (px, alpha): (Vec<u32>, bool) = match info.color_type {
            png::ColorType::Rgba => {
                (b.chunks(4).map(|c| (c[3] as u32) << 24 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect(), true)
            }
            png::ColorType::Rgb => {
                (b.chunks(3).map(|c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect(), false)
            }
            png::ColorType::GrayscaleAlpha => (b.chunks(2).map(|c| (c[1] as u32) << 24 | (c[0] as u32) * 0x01_0101).collect(), true),
            png::ColorType::Grayscale => (b.iter().map(|&g| 0xFF00_0000 | g as u32 * 0x01_0101).collect(), false),
            _ => return Err(UNKNOWN_IMAGE_FORMAT),
        };
        return Ok(Img { w, h, fmt: if alpha { PF_32ARGB } else { PF_32RGB }, px, ext: None, lock: None });
    }
    if d.starts_with(b"BM") && d.len() > 54 {
        // BITMAPFILEHEADER (14 Byte, bfOffBits bei 10), dann BITMAPINFOHEADER
        let off = u32::from_le_bytes([d[10], d[11], d[12], d[13]]) as usize;
        let hdr = &d[14..];
        let w = i32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        let hh = i32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]);
        let bpp = u16::from_le_bytes([hdr[14], hdr[15]]);
        let comp = u32::from_le_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]);
        if w <= 0 || hh == 0 || !(bpp == 24 || bpp == 32) || !(comp == 0 || comp == 3) {
            return Err(UNKNOWN_IMAGE_FORMAT);
        }
        let h = hh.abs();
        let stride = ((w as usize * bpp as usize / 8) + 3) & !3;
        let mut px = vec![0u32; (w * h) as usize];
        for y in 0..h {
            let row = if hh > 0 { h - 1 - y } else { y } as usize;
            for x in 0..w as usize {
                let at = off + row * stride + x * bpp as usize / 8;
                let c = d.get(at..at + 3).ok_or(GENERIC_ERROR)?;
                px[(y * w) as usize + x] = 0xFF00_0000 | (c[2] as u32) << 16 | (c[1] as u32) << 8 | c[0] as u32;
            }
        }
        return Ok(Img { w, h, fmt: PF_32RGB, px, ext: None, lock: None });
    }
    // Übrige Formate liest der WIC-Teil: JPEG und das erste Bild einer GIF-Datei
    if let Some((w, h, px, alpha)) = super::wic::first_picture(d) {
        return Ok(Img { w: w as i32, h: h as i32, fmt: if alpha { PF_32ARGB } else { PF_32RGB }, px, ext: None, lock: None });
    }
    eprintln!("nocta-pe: GDI+: Bildformat wird nicht unterstützt – nur PNG, BMP, JPEG und GIF (KI-PE-030)");
    Err(UNKNOWN_IMAGE_FORMAT)
}

unsafe extern "win64" fn GdipCreateBitmapFromFile(file: *const u16, outp: *mut u8) -> u32 {
    let Some(name) = super::fs::str_w(file) else { return INVALID_PARAMETER };
    let Ok(host) = super::paths::to_unix(&name) else { return FILE_NOT_FOUND };
    let Ok(d) = std::fs::read(super::paths::resolve_case(&host)) else { return FILE_NOT_FOUND };
    match decode(&d) {
        Ok(i) => out(outp, add(Obj::Image(i))),
        Err(e) => e,
    }
}

/// IStream-Methode `k` des Programms aufrufen
unsafe fn stream_call(s: usize, k: usize, args: &[usize]) -> u32 {
    let vt = wow::get_ptr(s as *const u8);
    let f = wow::get_ptr((vt + k * wow::ptr_size()) as *const u8);
    let mut a = vec![s];
    a.extend_from_slice(args);
    wow::call_app(f, &a) as u32
}

unsafe extern "win64" fn GdipCreateBitmapFromStream(stream: usize, outp: *mut u8) -> u32 {
    if stream == 0 {
        return INVALID_PARAMETER;
    }
    // ISequentialStream::Read (3) in Blöcken bis zum Ende; Puffer unter 2 GiB für 32 Bit
    let chunk = 64 * 1024;
    let buf = super::heap::malloc(chunk + 8);
    let got = buf.add(chunk) as *mut u32;
    let mut d = Vec::new();
    loop {
        *got = 0;
        let hr = stream_call(stream, 3, &[buf as usize, chunk, got as usize]);
        let n = *got as usize;
        d.extend_from_slice(std::slice::from_raw_parts(buf, n.min(chunk)));
        if hr & 0x8000_0000 != 0 || n < chunk {
            break;
        }
    }
    super::heap::free(buf);
    match decode(&d) {
        Ok(i) => out(outp, add(Obj::Image(i))),
        Err(e) => e,
    }
}

unsafe extern "win64" fn GdipCloneImage(h: usize, outp: *mut u8) -> u32 {
    let Some(mut c) = img(h, |i| {
        i.pull();
        i.clone()
    }) else {
        return INVALID_PARAMETER;
    };
    c.ext = None;
    c.lock = None;
    out(outp, add(Obj::Image(c)))
}

unsafe extern "win64" fn GdipCloneBitmapAreaI(x: i32, y: i32, w: i32, h: i32, fmt: u32, src: usize, outp: *mut u8) -> u32 {
    if bytes_per_px(fmt).is_none() {
        return NOT_IMPLEMENTED;
    }
    let r = img(src, |i| {
        i.pull();
        if x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > i.w || y + h > i.h {
            return None;
        }
        let mut n = Img::new(w, h, fmt);
        for yy in 0..h {
            for xx in 0..w {
                let c = i.px[((y + yy) * i.w + x + xx) as usize];
                n.px[(yy * w + xx) as usize] = if fmt == PF_32ARGB || fmt == PF_32PARGB { c } else { c | 0xFF00_0000 };
            }
        }
        Some(n)
    });
    match r {
        None => INVALID_PARAMETER,
        Some(None) => INVALID_PARAMETER,
        Some(Some(n)) => out(outp, add(Obj::Image(n))),
    }
}

extern "win64" fn GdipDisposeImage(h: usize) -> u32 {
    with(|t| match t.objs.remove(&h) {
        Some(Obj::Image(i)) => {
            if let Some((p, own, ..)) = i.lock {
                if own {
                    // SAFETY: Sperrpuffer aus heap::malloc
                    unsafe { super::heap::free(p as *mut u8) };
                }
            }
            OK
        }
        Some(o) => {
            t.objs.insert(h, o);
            INVALID_PARAMETER
        }
        None => INVALID_PARAMETER,
    })
}

unsafe extern "win64" fn GdipGetImageWidth(h: usize, w: *mut u32) -> u32 {
    match img(h, |i| i.w) {
        Some(v) if !w.is_null() => {
            *w = v as u32;
            OK
        }
        _ => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipGetImageHeight(h: usize, v: *mut u32) -> u32 {
    match img(h, |i| i.h) {
        Some(x) if !v.is_null() => {
            *v = x as u32;
            OK
        }
        _ => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipGetImagePixelFormat(h: usize, v: *mut u32) -> u32 {
    match img(h, |i| i.fmt) {
        Some(x) if !v.is_null() => {
            *v = x;
            OK
        }
        _ => INVALID_PARAMETER,
    }
}
/// Nur Formate ohne Palette: ColorPalette {Flags, Count = 0, Entries[1]} = 12 Byte
unsafe extern "win64" fn GdipGetImagePaletteSize(h: usize, size: *mut i32) -> u32 {
    if img(h, |_| ()).is_none() || size.is_null() {
        return INVALID_PARAMETER;
    }
    *size = 12;
    OK
}
unsafe extern "win64" fn GdipGetImagePalette(h: usize, pal: *mut u32, size: i32) -> u32 {
    if img(h, |_| ()).is_none() || pal.is_null() || size < 8 {
        return INVALID_PARAMETER;
    }
    *pal = 0;
    *pal.add(1) = 0;
    OK
}

// ---- Pixel sperren -------------------------------------------------------------------------

const LOCK_READ: u32 = 1;
const LOCK_WRITE: u32 = 2;
const LOCK_USER_BUF: u32 = 4;

/// GdipBitmapLockBits(bitmap, rect*, flags, format, BitmapData*)
/// BitmapData: {Width, Height, Stride, PixelFormat, Scan0, Reserved}
unsafe extern "win64" fn GdipBitmapLockBits(h: usize, rect: *const i32, flags: u32, fmt: u32, data: *mut u8) -> u32 {
    if data.is_null() || flags & (LOCK_READ | LOCK_WRITE) == 0 {
        return INVALID_PARAMETER;
    }
    let Some(bpp) = bytes_per_px(fmt) else {
        eprintln!("nocta-pe: GDI+: LockBits mit Pixelformat {fmt:#x} wird nicht unterstützt (KI-PE-030)");
        return NOT_IMPLEMENTED;
    };
    let r = img(h, |i| {
        if i.lock.is_some() {
            return Err(WRONG_STATE);
        }
        i.pull();
        let (x, y, w, hh) = if rect.is_null() { (0, 0, i.w, i.h) } else { (*rect, *rect.add(1), *rect.add(2), *rect.add(3)) };
        if x < 0 || y < 0 || w <= 0 || hh <= 0 || x + w > i.w || y + hh > i.h {
            return Err(INVALID_PARAMETER);
        }
        let (buf, own, stride) = if flags & LOCK_USER_BUF != 0 {
            let p = wow::get_ptr(data.add(16));
            (p, false, *(data.add(8) as *const i32))
        } else {
            let stride = ((w as usize * bpp + 3) & !3) as i32;
            (super::heap::malloc(stride as usize * hh as usize) as usize, true, stride)
        };
        if buf == 0 {
            return Err(INVALID_PARAMETER);
        }
        if flags & LOCK_READ != 0 || own {
            for yy in 0..hh {
                for xx in 0..w {
                    let at = (buf as isize + yy as isize * stride as isize + xx as isize * bpp as isize) as *mut u8;
                    write_px(at, fmt, i.px[((y + yy) * i.w + x + xx) as usize]);
                }
            }
        }
        i.lock = Some((buf, own, (x, y, w, hh), fmt, flags & LOCK_WRITE != 0, stride));
        Ok((w, hh, stride, buf))
    });
    match r {
        None => INVALID_PARAMETER,
        Some(Err(e)) => e,
        Some(Ok((w, hh, stride, buf))) => {
            *(data as *mut u32) = w as u32;
            *(data.add(4) as *mut u32) = hh as u32;
            *(data.add(8) as *mut i32) = stride;
            *(data.add(12) as *mut u32) = fmt;
            wow::put_ptr(data.add(16), buf);
            OK
        }
    }
}

unsafe extern "win64" fn GdipBitmapUnlockBits(h: usize, _data: *mut u8) -> u32 {
    let r = img(h, |i| {
        let Some((buf, own, (x, y, w, hh), fmt, write, stride)) = i.lock.take() else { return WRONG_STATE };
        let bpp = bytes_per_px(fmt).unwrap_or(4);
        if write {
            for yy in 0..hh {
                for xx in 0..w {
                    let at = (buf as isize + yy as isize * stride as isize + xx as isize * bpp as isize) as *const u8;
                    let c = read_px(at, fmt);
                    let keep_alpha = i.fmt == PF_32ARGB || i.fmt == PF_32PARGB;
                    i.px[((y + yy) * i.w + x + xx) as usize] = if keep_alpha { c } else { c | 0xFF00_0000 };
                }
            }
            i.push();
        }
        if own {
            super::heap::free(buf as *mut u8);
        }
        OK
    });
    r.unwrap_or(INVALID_PARAMETER)
}

// ---- Speichern -----------------------------------------------------------------------------

const CLSID_BMP: [u8; 16] = guid(0x557C_F400, 0x1A04, 0x11D3, [0x9A, 0x73, 0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E]);
const CLSID_PNG: [u8; 16] = guid(0x557C_F406, 0x1A04, 0x11D3, [0x9A, 0x73, 0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E]);
const FORMAT_BMP: [u8; 16] = guid(0xB96B_3CAB, 0x0728, 0x11D3, [0x9D, 0x7B, 0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E]);
const FORMAT_PNG: [u8; 16] = guid(0xB96B_3CAF, 0x0728, 0x11D3, [0x9D, 0x7B, 0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E]);

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> [u8; 16] {
    let a = a.to_le_bytes();
    let b = b.to_le_bytes();
    let c = c.to_le_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}

/// (CLSID, FormatID, Name, Endungen, MIME)
const ENCODERS: [([u8; 16], [u8; 16], &str, &str, &str); 2] = [
    (CLSID_BMP, FORMAT_BMP, "Built-in BMP Codec", "*.BMP;*.DIB;*.RLE", "image/bmp"),
    (CLSID_PNG, FORMAT_PNG, "Built-in PNG Codec", "*.PNG", "image/png"),
];

fn codec_size() -> usize {
    if wow::ptr_size() == 4 {
        76
    } else {
        104
    }
}
fn encoders_bytes() -> usize {
    let strings: usize = ENCODERS.iter().map(|e| (e.2.len() + e.3.len() + e.4.len() + 3 + "BMP".len() + 1) * 2).sum();
    ENCODERS.len() * codec_size() + strings
}

unsafe extern "win64" fn GdipGetImageEncodersSize(num: *mut u32, size: *mut u32) -> u32 {
    if num.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    *num = ENCODERS.len() as u32;
    *size = encoders_bytes() as u32;
    OK
}

/// ImageCodecInfo-Feld; Zeichenketten folgen im selben Puffer
unsafe extern "win64" fn GdipGetImageEncoders(num: u32, size: u32, out: *mut u8) -> u32 {
    if out.is_null() || num as usize != ENCODERS.len() || (size as usize) < encoders_bytes() {
        return INVALID_PARAMETER;
    }
    let ps = wow::ptr_size();
    let mut strings = out.add(ENCODERS.len() * codec_size());
    let mut put_str = |s: &str| -> usize {
        let at = strings as usize;
        for (k, u) in s.encode_utf16().chain([0]).enumerate() {
            std::ptr::write_unaligned((strings as *mut u16).add(k), u);
        }
        strings = strings.add((s.len() + 1) * 2);
        at
    };
    for (k, (clsid, fmt, name, ext, mime)) in ENCODERS.iter().enumerate() {
        let e = out.add(k * codec_size());
        std::ptr::copy_nonoverlapping(clsid.as_ptr(), e, 16);
        std::ptr::copy_nonoverlapping(fmt.as_ptr(), e.add(16), 16);
        let desc = &mime[6..].to_uppercase();
        wow::put_ptr(e.add(32), put_str(name));
        wow::put_ptr(e.add(32 + ps), 0); // DllName: eingebaut
        wow::put_ptr(e.add(32 + 2 * ps), put_str(desc));
        wow::put_ptr(e.add(32 + 3 * ps), put_str(ext));
        wow::put_ptr(e.add(32 + 4 * ps), put_str(mime));
        let d = e.add(32 + 5 * ps) as *mut u32;
        *d = 0x1_0007; // Encoder | Decoder | SupportBitmap | Builtin
        *d.add(1) = 1;
        *d.add(2) = 0; // keine Signaturen angegeben
        *d.add(3) = 0;
        wow::put_ptr(e.add(32 + 5 * ps + 16), 0);
        wow::put_ptr(e.add(32 + 6 * ps + 16), 0);
    }
    OK
}

fn encode(i: &Img, clsid: &[u8]) -> Option<Vec<u8>> {
    if clsid == CLSID_PNG {
        let mut v = Vec::new();
        {
            let mut e = png::Encoder::new(&mut v, i.w as u32, i.h as u32);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            let mut wr = e.write_header().ok()?;
            let data: Vec<u8> = i.px.iter().flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8]).collect();
            wr.write_image_data(&data).ok()?;
        }
        return Some(v);
    }
    if clsid == CLSID_BMP {
        // 32-Bit-BMP von unten nach oben, BITMAPINFOHEADER
        let size = 14 + 40 + i.px.len() * 4;
        let mut v = Vec::with_capacity(size);
        v.extend_from_slice(b"BM");
        v.extend_from_slice(&(size as u32).to_le_bytes());
        v.extend_from_slice(&[0; 4]);
        v.extend_from_slice(&54u32.to_le_bytes());
        for x in [40u32, i.w as u32, i.h as u32] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&32u16.to_le_bytes());
        v.extend_from_slice(&[0; 24]);
        for y in (0..i.h).rev() {
            for x in 0..i.w {
                v.extend_from_slice(&i.px[(y * i.w + x) as usize].to_le_bytes());
            }
        }
        return Some(v);
    }
    None
}

unsafe extern "win64" fn GdipSaveImageToStream(h: usize, stream: usize, clsid: *const u8, _params: usize) -> u32 {
    if stream == 0 || clsid.is_null() {
        return INVALID_PARAMETER;
    }
    let id = std::slice::from_raw_parts(clsid, 16);
    let Some(enc) = img(h, |i| {
        i.pull();
        encode(i, id)
    }) else {
        return INVALID_PARAMETER;
    };
    let Some(bytes) = enc else {
        eprintln!("nocta-pe: GDI+: Kodierer nicht vorhanden – nur PNG und BMP (KI-PE-030)");
        return UNKNOWN_IMAGE_FORMAT;
    };
    // Zählerfeld vorn (ausgerichtet), Daten dahinter; alles unter 2 GiB für 32 Bit
    let buf = super::heap::malloc(bytes.len() + 8);
    let written = buf as *mut u32;
    let data = buf.add(8);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
    let hr = stream_call(stream, 4, &[data as usize, bytes.len(), written as usize]);
    super::heap::free(buf);
    if hr & 0x8000_0000 != 0 {
        GENERIC_ERROR
    } else {
        OK
    }
}

// ---- Grafikkontexte, Stifte, Pinsel --------------------------------------------------------

unsafe extern "win64" fn GdipCreateFromHDC(hdc: usize, outp: *mut u8) -> u32 {
    if hdc == 0 {
        return INVALID_PARAMETER;
    }
    if !started() {
        return NOT_INITIALIZED;
    }
    out(outp, add(Obj::Graphics(Gfx::new(Target::Dc(hdc)))))
}
unsafe extern "win64" fn GdipGetImageGraphicsContext(h: usize, outp: *mut u8) -> u32 {
    if img(h, |_| ()).is_none() {
        return INVALID_PARAMETER;
    }
    out(outp, add(Obj::Graphics(Gfx::new(Target::Image(h)))))
}

fn remove(h: usize, ok: impl Fn(&Obj) -> bool) -> u32 {
    with(|t| match t.objs.get(&h) {
        Some(o) if ok(o) => {
            t.objs.remove(&h);
            OK
        }
        _ => INVALID_PARAMETER,
    })
}
extern "win64" fn GdipDeleteGraphics(g: usize) -> u32 {
    give_back(g, None);
    remove(g, |o| matches!(o, Obj::Graphics(_)))
}
fn gfx_set(g: usize, f: impl FnOnce(&mut View)) -> u32 {
    with(|t| match t.objs.get_mut(&g) {
        Some(Obj::Graphics(x)) => {
            f(&mut x.v);
            OK
        }
        _ => INVALID_PARAMETER,
    })
}
extern "win64" fn GdipSetSmoothingMode(g: usize, m: i32) -> u32 {
    gfx_set(g, |x| x.smoothing = m)
}
extern "win64" fn GdipSetInterpolationMode(g: usize, m: i32) -> u32 {
    gfx_set(g, |x| x.interp = m)
}
extern "win64" fn GdipSetPixelOffsetMode(g: usize, m: i32) -> u32 {
    gfx_set(g, |x| x.pixel_offset = m)
}
extern "win64" fn GdipSetCompositingMode(g: usize, m: i32) -> u32 {
    gfx_set(g, |x| x.copy = m == 1)
}

unsafe fn gfx_get(g: usize, outp: *mut i32, f: impl FnOnce(&View) -> i32) -> u32 {
    let v = with(|t| match t.objs.get(&g) {
        Some(Obj::Graphics(x)) => Some(f(&x.v)),
        _ => None,
    });
    match v {
        Some(v) if !outp.is_null() => {
            outp.write_unaligned(v);
            OK
        }
        _ => INVALID_PARAMETER,
    }
}
unsafe extern "win64" fn GdipGetSmoothingMode(g: usize, outp: *mut i32) -> u32 {
    // HighSpeed und HighQuality meldet Windows als die Kantenglättung, für die sie stehen
    gfx_get(g, outp, |x| match x.smoothing {
        1 => 3, // SmoothingModeNone
        2 => 4, // SmoothingModeAntiAlias8x4
        m => m,
    })
}
unsafe extern "win64" fn GdipGetInterpolationMode(g: usize, outp: *mut i32) -> u32 {
    gfx_get(g, outp, |x| x.interp)
}
unsafe extern "win64" fn GdipGetPixelOffsetMode(g: usize, outp: *mut i32) -> u32 {
    gfx_get(g, outp, |x| x.pixel_offset)
}
unsafe extern "win64" fn GdipGetCompositingMode(g: usize, outp: *mut i32) -> u32 {
    gfx_get(g, outp, |x| x.copy as i32)
}

/// Speicherkontext mit einer Kopie der Pixel (vormultipliziert, wie GDI und AlphaBlend sie erwarten)
unsafe fn image_dc(w: i32, h: i32, px: Vec<u32>) -> Option<Lent> {
    let (hbm, bits) = section(w, h)?;
    std::ptr::copy_nonoverlapping(px.as_ptr(), bits, px.len());
    let hdc = super::gdi32::CreateCompatibleDC(0);
    let old = super::gdi32::SelectObject(hdc, hbm);
    Some(Lent { hdc, copy: Some((hbm, old, px)) })
}
/// Bis GdipReleaseDC gehört der Grafikkontext dem Programm: Zeichnen meldet so lange ObjectBusy.
unsafe extern "win64" fn GdipGetDC(g: usize, outp: *mut u8) -> u32 {
    if outp.is_null() {
        return INVALID_PARAMETER;
    }
    let target = with(|t| match t.objs.get(&g) {
        Some(Obj::Graphics(Gfx { dc: Some(_), .. })) => Err(OBJECT_BUSY),
        Some(Obj::Graphics(x)) => Ok(x.target),
        _ => Err(INVALID_PARAMETER),
    });
    let lent = match target {
        Err(e) => return e,
        Ok(Target::Dc(hdc)) => Some(Lent { hdc, copy: None }),
        Ok(Target::Image(h)) => {
            let Some((w, hh, px)) = img(h, |i| {
                i.pull();
                (i.w, i.h, i.px.iter().map(|&c| premul(c)).collect())
            }) else {
                return INVALID_PARAMETER;
            };
            image_dc(w, hh, px)
        }
    };
    let Some(lent) = lent else { return GENERIC_ERROR };
    let hdc = lent.hdc;
    with(|t| {
        if let Some(Obj::Graphics(x)) = t.objs.get_mut(&g) {
            x.dc = Some(lent);
        }
    });
    out(outp, hdc)
}
/// Verliehenen Kontext zurücknehmen; `hdc` muss ihn nennen, `None` nimmt jeden
fn give_back(g: usize, hdc: Option<usize>) -> u32 {
    let taken = with(|t| match t.objs.get_mut(&g) {
        Some(Obj::Graphics(x)) if x.dc.as_ref().is_some_and(|d| hdc.is_none_or(|h| h == d.hdc)) => Some((x.target, x.dc.take()?)),
        _ => None,
    });
    let Some((target, lent)) = taken else { return INVALID_PARAMETER };
    let (Target::Image(image), Some((hbm, old, before))) = (target, lent.copy) else { return OK };
    if let Some((_, _, now)) = super::gdi32::api::bitmap_pixels(hbm) {
        img(image, |i| {
            for ((d, &b), &n) in i.px.iter_mut().zip(&before).zip(&now) {
                if n != b {
                    // GDI kennt keine Deckkraft und hinterlässt dort 0: Was es gemalt hat, deckt
                    *d = if n >> 24 == 0 { n | 0xFF00_0000 } else { unpremul(n) };
                }
            }
            i.push();
        });
    }
    super::gdi32::SelectObject(lent.hdc, old);
    super::gdi32::DeleteDC(lent.hdc);
    super::gdi32::DeleteObject(hbm);
    OK
}
extern "win64" fn GdipReleaseDC(g: usize, hdc: usize) -> u32 {
    give_back(g, Some(hdc))
}

// ---- Pfade ---------------------------------------------------------------------------------

unsafe extern "win64" fn GdipCreatePath(fill_mode: i32, outp: *mut u8) -> u32 {
    out(outp, add(Obj::Path(Path { figures: Vec::new(), open_new: true, winding: fill_mode == 1 })))
}
extern "win64" fn GdipDeletePath(p: usize) -> u32 {
    remove(p, |o| matches!(o, Obj::Path(_)))
}
fn path<R>(p: usize, f: impl FnOnce(&mut Path) -> R) -> Option<R> {
    with(|t| match t.objs.get_mut(&p) {
        Some(Obj::Path(x)) => Some(f(x)),
        _ => None,
    })
}
impl Path {
    /// Punkte an die laufende Figur hängen (verbunden mit dem letzten Punkt)
    fn extend(&mut self, pts: &[(f32, f32)]) {
        if self.open_new || self.figures.is_empty() {
            self.figures.push((Vec::new(), false));
            self.open_new = false;
        }
        let fig = &mut self.figures.last_mut().unwrap().0;
        for &p in pts {
            if fig.last() != Some(&p) {
                fig.push(p);
            }
        }
    }
}
extern "win64" fn GdipAddPathLineI(p: usize, x1: i32, y1: i32, x2: i32, y2: i32) -> u32 {
    path(p, |x| x.extend(&[(x1 as f32, y1 as f32), (x2 as f32, y2 as f32)])).map_or(INVALID_PARAMETER, |_| OK)
}
extern "win64" fn GdipAddPathLine(p: usize, x1: f32, y1: f32, x2: f32, y2: f32) -> u32 {
    path(p, |x| x.extend(&[(x1, y1), (x2, y2)])).map_or(INVALID_PARAMETER, |_| OK)
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn GdipAddPathBezier(p: usize, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32, x4: f32, y4: f32) -> u32 {
    let pts = bezier([(x1, y1), (x2, y2), (x3, y3), (x4, y4)]);
    path(p, |x| x.extend(&pts)).map_or(INVALID_PARAMETER, |_| OK)
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn GdipAddPathBezierI(p: usize, x1: i32, y1: i32, x2: i32, y2: i32, x3: i32, y3: i32, x4: i32, y4: i32) -> u32 {
    let pts = bezier([(x1, y1), (x2, y2), (x3, y3), (x4, y4)].map(|(a, b)| (a as f32, b as f32)));
    path(p, |x| x.extend(&pts)).map_or(INVALID_PARAMETER, |_| OK)
}
extern "win64" fn GdipAddPathArcI(p: usize, x: i32, y: i32, w: i32, h: i32, start: f32, sweep: f32) -> u32 {
    GdipAddPathArc(p, x as f32, y as f32, w as f32, h as f32, start, sweep)
}
extern "win64" fn GdipAddPathArc(p: usize, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> u32 {
    if w <= 0.0 || h <= 0.0 {
        return INVALID_PARAMETER;
    }
    let pts = arc(x, y, w, h, start, sweep);
    path(p, |x| x.extend(&pts)).map_or(INVALID_PARAMETER, |_| OK)
}
/// Rechteck als eigene, geschlossene Figur
extern "win64" fn GdipAddPathRectangle(p: usize, x: f32, y: f32, w: f32, h: f32) -> u32 {
    path(p, |o| {
        if w > 0.0 && h > 0.0 {
            o.figures.push((corners(x, y, w, h), true));
        }
        o.open_new = true;
    })
    .map_or(INVALID_PARAMETER, |_| OK)
}
extern "win64" fn GdipAddPathRectangleI(p: usize, x: i32, y: i32, w: i32, h: i32) -> u32 {
    GdipAddPathRectangle(p, x as f32, y as f32, w as f32, h as f32)
}
extern "win64" fn GdipStartPathFigure(p: usize) -> u32 {
    path(p, |x| x.open_new = true).map_or(INVALID_PARAMETER, |_| OK)
}
extern "win64" fn GdipClosePathFigure(p: usize) -> u32 {
    path(p, |x| {
        if let Some(f) = x.figures.last_mut() {
            f.1 = true;
        }
        x.open_new = true;
    })
    .map_or(INVALID_PARAMETER, |_| OK)
}

fn corners(x: f32, y: f32, w: f32, h: f32) -> Vec<(f32, f32)> {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

/// Kubische Bézierkurve in Strecken
fn bezier(p: [(f32, f32); 4]) -> Vec<(f32, f32)> {
    let len =
        (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1) + (p[2].0 - p[1].0).hypot(p[2].1 - p[1].1) + (p[3].0 - p[2].0).hypot(p[3].1 - p[2].1);
    let n = (len / 3.0).clamp(4.0, 200.0) as usize;
    (0..=n)
        .map(|k| {
            let t = k as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            (a * p[0].0 + b * p[1].0 + c * p[2].0 + d * p[3].0, a * p[0].1 + b * p[1].1 + c * p[2].1 + d * p[3].1)
        })
        .collect()
}

/// Ellipsenbogen im Rechteck; Winkel in Grad im Uhrzeigersinn ab der x-Achse (echter Winkel
/// zum Mittelpunkt, nicht Parameterwinkel – wie GDI+)
fn arc(x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> Vec<(f32, f32)> {
    let (rx, ry) = (w / 2.0, h / 2.0);
    let (cx, cy) = (x + rx, y + ry);
    let n = ((sweep.abs() / 360.0) * (rx + ry) * 0.8).clamp(4.0, 360.0) as usize;
    (0..=n)
        .map(|k| {
            let a = (start + sweep * k as f32 / n as f32).to_radians();
            let t = (rx * a.sin()).atan2(ry * a.cos());
            (cx + rx * t.cos(), cy + ry * t.sin())
        })
        .collect()
}

// ---- Rasterung -----------------------------------------------------------------------------

/// Polygone füllen; `plot(x, y, Deckung 0…1)`. Kantenglättung: 4 Teilzeilen × Spaltenanteil.
fn fill_polys(polys: &[Vec<(f32, f32)>], winding: bool, aa: bool, bounds: (i32, i32, i32, i32), plot: &mut dyn FnMut(i32, i32, f32)) {
    let mut edges = Vec::new();
    let (mut miny, mut maxy) = (f32::MAX, f32::MIN);
    for p in polys {
        if p.len() < 2 {
            continue;
        }
        for k in 0..p.len() {
            let (a, b) = (p[k], p[(k + 1) % p.len()]);
            if a.1 != b.1 {
                edges.push((a, b));
            }
            miny = miny.min(a.1);
            maxy = maxy.max(a.1);
        }
    }
    if edges.is_empty() {
        return;
    }
    let y0 = (miny.floor() as i32).max(bounds.1);
    let y1 = (maxy.ceil() as i32).min(bounds.3);
    let sub: &[f32] = if aa { &[0.125, 0.375, 0.625, 0.875] } else { &[0.5] };
    let w = (bounds.2 - bounds.0).max(0) as usize;
    let mut row = vec![0f32; w + 1];
    for y in y0..y1 {
        row.iter_mut().for_each(|v| *v = 0.0);
        let (mut lo, mut hi) = (usize::MAX, 0usize);
        for &s in sub {
            let sy = y as f32 + s;
            let mut xs: Vec<(f32, i32)> = edges
                .iter()
                .filter_map(|&(a, b)| {
                    let (top, bot, dir) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
                    (sy >= top.1 && sy < bot.1).then(|| (top.0 + (sy - top.1) * (bot.0 - top.0) / (bot.1 - top.1), dir))
                })
                .collect();
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            for k in 0..xs.len().saturating_sub(1) {
                wind += xs[k].1;
                let inside = if winding { wind != 0 } else { (k + 1) % 2 == 1 };
                if !inside {
                    continue;
                }
                let (mut xa, mut xb) = (xs[k].0 - bounds.0 as f32, xs[k + 1].0 - bounds.0 as f32);
                if !aa {
                    xa = (xa - 0.5).ceil() + 0.0;
                    xb = (xb - 0.5).ceil();
                }
                xa = xa.clamp(0.0, w as f32);
                xb = xb.clamp(0.0, w as f32);
                if xb <= xa {
                    continue;
                }
                let weight = 1.0 / sub.len() as f32;
                let (ia, ib) = (xa.floor() as usize, xb.floor() as usize);
                lo = lo.min(ia);
                hi = hi.max(ib + 1);
                if ia == ib {
                    row[ia] += (xb - xa) * weight;
                } else {
                    row[ia] += (1.0 - (xa - ia as f32)) * weight;
                    for v in &mut row[ia + 1..ib] {
                        *v += weight;
                    }
                    if ib < row.len() {
                        row[ib] += (xb - ib as f32) * weight;
                    }
                }
            }
        }
        for (x, &cov) in row.iter().enumerate().take(hi.min(w)).skip(if lo == usize::MAX { w } else { lo }) {
            if cov > 0.003 {
                plot(bounds.0 + x as i32, y, cov.min(1.0));
            }
        }
    }
}

/// Linienzug als Polygone (Rechteck je Strecke, dazu die Gelenke) – Füllen mit Winding. `join` ist LineJoin:
/// 0 spitz (bis zur Länge `miter`, in halben Strichbreiten, sonst abgeschnitten), 1 abgeschnitten, 2 rund, 3 spitz.
/// Alle Polygone laufen gleich herum, sonst höben sie sich an den Überlappungen auf.
fn stroke(pts: &[(f32, f32)], closed: bool, width: f32, join: i32, miter: f32) -> Vec<Vec<(f32, f32)>> {
    let r = width.max(1.0) / 2.0;
    let mut out = Vec::new();
    // Gleiche Nachbarn haben keine Richtung
    let mut p: Vec<(f32, f32)> = Vec::with_capacity(pts.len());
    for &q in pts {
        if p.last().is_none_or(|l| (q.0 - l.0).hypot(q.1 - l.1) >= 1e-6) {
            p.push(q);
        }
    }
    while closed && p.len() > 1 && (p[0].0 - p[p.len() - 1].0).hypot(p[0].1 - p[p.len() - 1].1) < 1e-6 {
        p.pop();
    }
    let n = p.len();
    if n == 1 {
        out.push(octagon(p[0], r));
    }
    let segs = if closed && n > 2 { n } else { n.saturating_sub(1) };
    // Senkrechte auf jede Strecke, halbe Strichbreite lang
    let normal = |k: usize| {
        let (a, b) = (p[k % n], p[(k + 1) % n]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        (-(b.1 - a.1) / len * r, (b.0 - a.0) / len * r)
    };
    for k in 0..segs {
        let (a, b, (nx, ny)) = (p[k], p[(k + 1) % n], normal(k));
        out.push(vec![(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)]);
        if r <= 1.0 || (k + 1 == segs && !(closed && n > 2)) {
            continue;
        }
        if join == 2 {
            out.push(octagon(b, r));
            continue;
        }
        let (mx, my) = normal(k + 1);
        // Außen ist die Seite, von der weg die Linie knickt
        let turn = nx * my - ny * mx;
        let side = if turn > 0.0 { -1.0 } else { 1.0 };
        let (from, to) = ((b.0 + side * nx, b.1 + side * ny), (b.0 + side * mx, b.1 + side * my));
        let mut corner = vec![b, from, to];
        // Spitze: auf der Winkelhalbierenden, r / cos(halber Knick) weit draußen
        let (sx, sy) = (nx + mx, ny + my);
        let half = sx.hypot(sy) / (2.0 * r);
        if join != 1 && half > 1e-3 && 1.0 / half <= miter {
            let far = side / (2.0 * half * half);
            corner.insert(2, (b.0 + sx * far, b.1 + sy * far));
        }
        // gleicher Umlauf wie die Rechtecke
        if side < 0.0 {
            corner.reverse();
        }
        out.push(corner);
    }
    out
}
/// Linienenden eines offenen Linienzugs: Quadrat (1), Halbkreis (2), Dreieck (3); alles andere flach
fn cap_polys(pts: &[(f32, f32)], width: f32, caps: [i32; 2]) -> Vec<Vec<(f32, f32)>> {
    let r = width.max(1.0) / 2.0;
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    // (Ende, Punkt davor, Art): Das Ende zeigt vom Punkt davor weg
    [(pts[0], pts[1], caps[0]), (pts[n - 1], pts[n - 2], caps[1])]
        .into_iter()
        .filter_map(|(e, from, cap)| {
            let (dx, dy) = (e.0 - from.0, e.1 - from.1);
            let len = dx.hypot(dy);
            if len < 1e-6 {
                return None;
            }
            let (dx, dy) = (dx / len * r, dy / len * r);
            // Punkt am Ende: a in Strichrichtung, b quer dazu, je in halben Strichbreiten
            let at = |a: f32, b: f32| (e.0 + a * dx - b * dy, e.1 + a * dy + b * dx);
            match cap {
                1 => Some(vec![at(0.0, 1.0), at(1.0, 1.0), at(1.0, -1.0), at(0.0, -1.0)]),
                2 => Some(
                    (0..=12)
                        .map(|k| std::f32::consts::FRAC_PI_2 - k as f32 * std::f32::consts::PI / 12.0)
                        .map(|a| at(a.cos(), a.sin()))
                        .collect(),
                ),
                3 => Some(vec![at(0.0, 1.0), at(1.0, 0.0), at(0.0, -1.0)]),
                _ => None,
            }
        })
        .collect()
}
fn octagon(c: (f32, f32), r: f32) -> Vec<(f32, f32)> {
    (0..8).rev().map(|k| k as f32 * std::f32::consts::FRAC_PI_4).map(|a| (c.0 + r * a.cos(), c.1 + r * a.sin())).collect()
}

/// Ziel des Grafikkontexts ansteuern: `f(bounds, put(x, y, ARGB, Deckung))`
fn render(g: usize, f: impl FnOnce((i32, i32, i32, i32), bool, &mut dyn FnMut(i32, i32, u32, f32))) -> u32 {
    render_as(g, None, f)
}
/// Ausschneidebereich als Rechteck und, wenn er keines ist, eine Maske darin
fn limit(area: (i32, i32, i32, i32), clip: &Option<Vec<super::gdi32::region::R>>) -> ((i32, i32, i32, i32), Option<Vec<bool>>) {
    let Some(clip) = clip else { return (area, None) };
    let seen = super::gdi32::region::intersect(clip, &[area]);
    let Some(&first) = seen.first() else { return ((area.0, area.1, area.0, area.1), None) };
    let b = seen.iter().fold(first, |b, r| (b.0.min(r.0), b.1.min(r.1), b.2.max(r.2), b.3.max(r.3)));
    if seen.len() == 1 {
        return (b, None);
    }
    let w = (b.2 - b.0) as usize;
    let mut mask = vec![false; w * (b.3 - b.1) as usize];
    for r in seen {
        for y in r.1..r.3 {
            let row = (y - b.1) as usize * w;
            mask[row + (r.0 - b.0) as usize..row + (r.2 - b.0) as usize].fill(true);
        }
    }
    (b, Some(mask))
}
/// Wie `render`; `copy` überschreibt, ob gemischt oder ersetzt wird
fn render_as(g: usize, copy: Option<bool>, f: impl FnOnce((i32, i32, i32, i32), bool, &mut dyn FnMut(i32, i32, u32, f32))) -> u32 {
    let found = with(|t| match t.objs.get(&g) {
        Some(Obj::Graphics(x)) if x.dc.is_some() => Err(OBJECT_BUSY),
        Some(Obj::Graphics(x)) => Ok((x.target, matches!(x.v.smoothing, 2 | 4 | 5), copy.unwrap_or(x.v.copy), x.v.visible())),
        _ => Err(INVALID_PARAMETER),
    });
    let (target, aa, copy, clip) = match found {
        Ok(f) => f,
        Err(e) => return e,
    };
    let f = |area: (i32, i32, i32, i32), put: &mut dyn FnMut(i32, i32, u32, f32)| {
        let (b, mask) = limit(area, &clip);
        f(b, aa, &mut |x, y, c, cov| {
            let inside = x >= b.0 && y >= b.1 && x < b.2 && y < b.3;
            if inside && mask.as_ref().is_none_or(|m| m[((y - b.1) * (b.2 - b.0) + x - b.0) as usize]) {
                put(x, y, c, cov);
            }
        })
    };
    match target {
        Target::Dc(hdc) => {
            let ok = super::gdi32::api::raster(hdc, |b, put| {
                let mut p = |x: i32, y: i32, c: u32, cov: f32| {
                    let a = ((c >> 24) as f32 * cov).round() as u8;
                    if copy && cov >= 0.999 {
                        put(x, y, c & 0xFF_FFFF, (c >> 24) as u8, true);
                    } else {
                        put(x, y, c & 0xFF_FFFF, a, false);
                    }
                };
                f(b, &mut p)
            });
            if ok {
                OK
            } else {
                INVALID_PARAMETER
            }
        }
        Target::Image(h) => {
            // Bild außerhalb der Tabellensperre bearbeiten (f kann nichts nachschlagen müssen)
            let Some(mut im) = with(|t| match t.objs.get_mut(&h) {
                Some(Obj::Image(i)) => {
                    i.pull();
                    Some(std::mem::replace(&mut i.px, Vec::new()))
                }
                _ => None,
            }) else {
                return INVALID_PARAMETER;
            };
            let (w, hh) = img(h, |i| (i.w, i.h)).unwrap_or((0, 0));
            let alpha_img = img(h, |i| i.fmt == PF_32ARGB || i.fmt == PF_32PARGB).unwrap_or(true);
            {
                let mut p = |x: i32, y: i32, c: u32, cov: f32| {
                    if x < 0 || y < 0 || x >= w || y >= hh {
                        return;
                    }
                    let d = &mut im[(y * w + x) as usize];
                    let sa = (c >> 24) as f32 / 255.0 * cov;
                    if copy {
                        let a = ((c >> 24) as f32 * cov).round() as u32;
                        *d = (a << 24) | (c & 0xFF_FFFF);
                    } else {
                        *d = over(*d, c, sa);
                    }
                    if !alpha_img {
                        *d |= 0xFF00_0000;
                    }
                };
                f((0, 0, w, hh), &mut p);
            }
            img(h, |i| {
                i.px = im;
                i.push();
            });
            OK
        }
    }
}

/// Quelle (Deckung `sa`) über Ziel mischen, beides nicht vormultipliziert
fn over(d: u32, s: u32, sa: f32) -> u32 {
    let da = (d >> 24) as f32 / 255.0;
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return 0;
    }
    let ch = |k: u32| {
        let (sc, dc) = (((s >> k) & 0xFF) as f32, ((d >> k) & 0xFF) as f32);
        (((sc * sa + dc * da * (1.0 - sa)) / oa).round() as u32).min(255) << k
    };
    ((oa * 255.0).round() as u32) << 24 | ch(16) | ch(8) | ch(0)
}

fn draw_lines(g: usize, pen: usize, pts: Vec<(f32, f32)>, closed: bool) -> u32 {
    let (Some(pen), Some(v)) = (pen_of(pen), space::view(g)) else { return INVALID_PARAMETER };
    let (m, half) = (v.device(), v.centre());
    let pts: Vec<(f32, f32)> = pts.into_iter().map(|p| m.map(p)).map(|(x, y)| (x + half, y + half)).collect();
    // Ungleiche Streckung der Achsen verformt den Strich nicht, er wird im Mittel breiter (KI-PE-030)
    let width = if pen.fixed { pen.width } else { pen.width * m.determinant().abs().sqrt() };
    let polys = pen.outline(&pts, closed, width);
    let paint = pen.brush.painter(&v);
    render(g, |b, aa, put| fill_polys(&polys, true, aa, b, &mut |x, y, cov| put(x, y, paint(x, y), cov)))
}
/// Umrisse in Weltkoordinaten füllen; `centred`: ganze Koordinaten sind Pixelmitten (außer mit PixelOffsetMode Half)
fn fill_figures(g: usize, brush: usize, figs: &[Vec<(f32, f32)>], winding: bool, centred: bool) -> u32 {
    let (Some(brush), Some(v)) = (brush_of(brush), space::view(g)) else { return INVALID_PARAMETER };
    let (m, half) = (v.device(), if centred { v.centre() } else { 0.0 });
    let place = |&p: &(f32, f32)| m.map(p);
    let figs: Vec<Vec<(f32, f32)>> = figs.iter().map(|f| f.iter().map(place).map(|(x, y)| (x + half, y + half)).collect()).collect();
    let paint = brush.painter(&v);
    render(g, |b, aa, put| fill_polys(&figs, winding, aa, b, &mut |x, y, cov| put(x, y, paint(x, y), cov)))
}

extern "win64" fn GdipDrawLineI(g: usize, pen: usize, x1: i32, y1: i32, x2: i32, y2: i32) -> u32 {
    draw_lines(g, pen, vec![(x1 as f32, y1 as f32), (x2 as f32, y2 as f32)], false)
}
extern "win64" fn GdipDrawLine(g: usize, pen: usize, x1: f32, y1: f32, x2: f32, y2: f32) -> u32 {
    draw_lines(g, pen, vec![(x1, y1), (x2, y2)], false)
}
unsafe extern "win64" fn GdipDrawLinesI(g: usize, pen: usize, pts: *const i32, n: i32) -> u32 {
    if pts.is_null() || n < 2 {
        return INVALID_PARAMETER;
    }
    let v = (0..n as usize).map(|k| (*pts.add(2 * k) as f32, *pts.add(2 * k + 1) as f32)).collect();
    draw_lines(g, pen, v, false)
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn GdipDrawBezierI(g: usize, pen: usize, x1: i32, y1: i32, x2: i32, y2: i32, x3: i32, y3: i32, x4: i32, y4: i32) -> u32 {
    let pts = bezier([(x1, y1), (x2, y2), (x3, y3), (x4, y4)].map(|(a, b)| (a as f32, b as f32)));
    draw_lines(g, pen, pts, false)
}
extern "win64" fn GdipFillRectangleI(g: usize, brush: usize, x: i32, y: i32, w: i32, h: i32) -> u32 {
    GdipFillRectangle(g, brush, x as f32, y as f32, w as f32, h as f32)
}
extern "win64" fn GdipFillRectangle(g: usize, brush: usize, x: f32, y: f32, w: f32, h: f32) -> u32 {
    if w <= 0.0 || h <= 0.0 {
        return brush_of(brush).map_or(INVALID_PARAMETER, |_| OK);
    }
    fill_figures(g, brush, &[corners(x, y, w, h)], false, false)
}
extern "win64" fn GdipDrawRectangle(g: usize, pen: usize, x: f32, y: f32, w: f32, h: f32) -> u32 {
    if w <= 0.0 || h <= 0.0 {
        return OK;
    }
    draw_lines(g, pen, corners(x, y, w, h), true)
}
extern "win64" fn GdipDrawRectangleI(g: usize, pen: usize, x: i32, y: i32, w: i32, h: i32) -> u32 {
    GdipDrawRectangle(g, pen, x as f32, y as f32, w as f32, h as f32)
}
extern "win64" fn GdipFillPath(g: usize, brush: usize, p: usize) -> u32 {
    let Some((figs, winding)) = path(p, |x| (x.figures.iter().map(|f| f.0.clone()).collect::<Vec<_>>(), x.winding)) else {
        return INVALID_PARAMETER;
    };
    fill_figures(g, brush, &figs, winding, true)
}
extern "win64" fn GdipDrawPath(g: usize, pen: usize, p: usize) -> u32 {
    let Some(figs) = path(p, |x| x.figures.clone()) else { return INVALID_PARAMETER };
    for (pts, closed) in figs {
        let r = draw_lines(g, pen, pts, closed);
        if r != OK {
            return r;
        }
    }
    OK
}

// ---- Bilder zeichnen -----------------------------------------------------------------------

/// Ausschnitt (sx, sy, sw, sh) des Bildes nach (dx, dy, dw, dh) zeichnen
fn draw_image(g: usize, im: usize, d: (f32, f32, f32, f32), s: (f32, f32, f32, f32), attrs: usize) -> u32 {
    draw_image_onto(g, im, [[d.0, d.1], [d.0 + d.2, d.1], [d.0, d.1 + d.3]], s, attrs)
}
/// Ausschnitt auf ein Parallelogramm (Ecken links oben, rechts oben, links unten) in Weltkoordinaten legen
fn draw_image_onto(g: usize, im: usize, d: [[f32; 2]; 3], s: (f32, f32, f32, f32), attrs: usize) -> u32 {
    let Some(src) = img(im, |i| {
        i.pull();
        (i.w, i.h, i.px.clone())
    }) else {
        return INVALID_PARAMETER;
    };
    let (Some(v), attr) = (space::view(g), attributes(attrs)) else { return INVALID_PARAMETER };
    if attrs != 0 && attr.is_none() {
        return INVALID_PARAMETER;
    }
    if s.2 <= 0.0 || s.3 <= 0.0 {
        return OK;
    }
    let nearest = v.interp == 5;
    let d = d.map(|p| v.device().map((p[0], p[1]))).map(|p| [p.0, p.1]);
    let Some(back) = space::onto((0.0, 0.0, 1.0, 1.0), d).invert() else { return OK };
    let (sw, sh, mut px) = src;
    if let Some(a) = &attr {
        px.iter_mut().for_each(|c| *c = a.apply(*c));
    }
    let wrap = attr.map(|a| a.wrap);
    let at = |x: i32, y: i32| -> u32 {
        let inside = (0..sw).contains(&x) && (0..sh).contains(&y);
        match wrap {
            Some((kind, beyond)) if !inside => match (wrapped(x, sw, kind, 1), wrapped(y, sh, kind, 2)) {
                (Some(x), Some(y)) => px[(y * sw + x) as usize],
                _ if beyond != 0 => beyond,
                _ => px[(y.clamp(0, sh - 1) * sw + x.clamp(0, sw - 1)) as usize],
            },
            _ => px[(y.clamp(0, sh - 1) * sw + x.clamp(0, sw - 1)) as usize],
        }
    };
    let sample = |u: f32, v: f32| -> u32 {
        if nearest {
            return at(u.floor() as i32, v.floor() as i32);
        }
        // bilinear, mit vormultipliziertem Alpha
        let (u, v) = (u - 0.5, v - 0.5);
        let (x0, y0) = (u.floor() as i32, v.floor() as i32);
        let (fx, fy) = (u - x0 as f32, v - y0 as f32);
        let ps = [premul(at(x0, y0)), premul(at(x0 + 1, y0)), premul(at(x0, y0 + 1)), premul(at(x0 + 1, y0 + 1))];
        let ws = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
        let ch = |k: u32| (ps.iter().zip(ws).map(|(p, w)| ((p >> k) & 0xFF) as f32 * w).sum::<f32>().round() as u32).min(255) << k;
        unpremul(ch(24) | ch(16) | ch(8) | ch(0))
    };
    let upright = d[0][1] == d[1][1] && d[0][0] == d[2][0];
    let (dw, dh) = (d[1][0] - d[0][0], d[2][1] - d[0][1]);
    let area = vec![(d[0][0], d[0][1]), (d[1][0], d[1][1]), (d[2][0], d[2][1]), (d[1][0] + d[2][0] - d[0][0], d[1][1] + d[2][1] - d[0][1])];
    let area = space::bounds(&[area]).unwrap_or_default();
    render(g, |b, _aa, put| {
        for y in (area.1.floor() as i32).max(b.1)..(area.3.ceil() as i32).min(b.3) {
            for x in (area.0.floor() as i32).max(b.0)..(area.2.ceil() as i32).min(b.2) {
                let p = (x as f32 + 0.5, y as f32 + 0.5);
                // Ohne Drehung bleibt es bei der genauen Teilung, die Umkehrmatrix rundet
                let (fx, fy) = if upright { ((p.0 - d[0][0]) / dw, (p.1 - d[0][1]) / dh) } else { back.map(p) };
                let (u, v) = (s.0 + fx * s.2, s.1 + fy * s.3);
                if u < s.0 || v < s.1 || u >= s.0 + s.2 || v >= s.1 + s.3 {
                    continue;
                }
                put(x, y, sample(u, v), 1.0);
            }
        }
    })
}

extern "win64" fn GdipDrawImageI(g: usize, im: usize, x: i32, y: i32) -> u32 {
    GdipDrawImage(g, im, x as f32, y as f32)
}
extern "win64" fn GdipDrawImage(g: usize, im: usize, x: f32, y: f32) -> u32 {
    let Some((w, h)) = img(im, |i| (i.w as f32, i.h as f32)) else { return INVALID_PARAMETER };
    draw_image(g, im, (x, y, w, h), (0.0, 0.0, w, h), 0)
}
extern "win64" fn GdipDrawImageRectI(g: usize, im: usize, x: i32, y: i32, w: i32, h: i32) -> u32 {
    GdipDrawImageRect(g, im, x as f32, y as f32, w as f32, h as f32)
}
extern "win64" fn GdipDrawImageRect(g: usize, im: usize, x: f32, y: f32, w: f32, h: f32) -> u32 {
    let Some((iw, ih)) = img(im, |i| (i.w as f32, i.h as f32)) else { return INVALID_PARAMETER };
    draw_image(g, im, (x, y, w, h), (0.0, 0.0, iw, ih), 0)
}
/// …RectRectI(g, Bild, Ziel x/y/b/h, Quelle x/y/b/h, Einheit, ImageAttributes, Rückruf, Daten)
#[allow(clippy::too_many_arguments)]
extern "win64" fn GdipDrawImageRectRectI(
    g: usize,
    im: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    sx: i32,
    sy: i32,
    sw: i32,
    sh: i32,
    unit: i32,
    attrs: usize,
    _cb: usize,
    _cbdata: usize,
) -> u32 {
    let (d, s) = ([dx, dy, dw, dh].map(|v| v as f32), [sx, sy, sw, sh].map(|v| v as f32));
    GdipDrawImageRectRect(g, im, d[0], d[1], d[2], d[3], s[0], s[1], s[2], s[3], unit, attrs, 0, 0)
}
/// Der Rückruf zum Abbrechen wird nicht gefragt: Ein Bild ist fertig, bevor es sich lohnte
#[allow(clippy::too_many_arguments)]
extern "win64" fn GdipDrawImageRectRect(
    g: usize,
    im: usize,
    dx: f32,
    dy: f32,
    dw: f32,
    dh: f32,
    sx: f32,
    sy: f32,
    sw: f32,
    sh: f32,
    unit: i32,
    attrs: usize,
    _cb: usize,
    _cbdata: usize,
) -> u32 {
    if unit != 2 {
        return NOT_IMPLEMENTED; // nur UnitPixel
    }
    draw_image(g, im, (dx, dy, dw, dh), (sx, sy, sw, sh), attrs)
}
/// Drei Punkte: Ecken links oben, rechts oben, links unten. Andere Zahlen kennt Windows auch nicht.
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn GdipDrawImagePointsRect(
    g: usize,
    im: usize,
    to: *const [[f32; 2]; 3],
    n: i32,
    sx: f32,
    sy: f32,
    sw: f32,
    sh: f32,
    unit: i32,
    attrs: usize,
    _cb: usize,
    _cbdata: usize,
) -> u32 {
    if to.is_null() || n != 3 {
        return INVALID_PARAMETER;
    }
    if unit != 2 {
        return NOT_IMPLEMENTED;
    }
    draw_image_onto(g, im, to.read_unaligned(), (sx, sy, sw, sh), attrs)
}

// ---- Weitere Bilder ------------------------------------------------------------------------

unsafe fn give<T>(p: *mut T, v: Option<T>) -> u32 {
    match v {
        Some(v) if !p.is_null() => {
            p.write_unaligned(v);
            OK
        }
        _ => INVALID_PARAMETER,
    }
}
fn pixel_at(i: &Img, x: i32, y: i32) -> Option<usize> {
    ((0..i.w).contains(&x) && (0..i.h).contains(&y)).then_some((y * i.w + x) as usize)
}
unsafe extern "win64" fn GdipBitmapGetPixel(h: usize, x: i32, y: i32, to: *mut u32) -> u32 {
    let c = img(h, |i| {
        i.pull();
        pixel_at(i, x, y).map(|k| i.px[k])
    });
    give(to, c.flatten())
}
extern "win64" fn GdipBitmapSetPixel(h: usize, x: i32, y: i32, argb: u32) -> u32 {
    let done = img(h, |i| {
        i.pull();
        let k = pixel_at(i, x, y)?;
        i.px[k] = if matches!(i.fmt, PF_32ARGB | PF_32PARGB) { argb } else { argb | 0xFF00_0000 };
        i.push();
        Some(())
    });
    done.flatten().map_or(INVALID_PARAMETER, |_| OK)
}
/// Neues Bild aus Pixeln
unsafe fn give_pixels(found: Option<(i32, i32, Vec<u32>)>, fmt: u32, outp: *mut u8) -> u32 {
    match found {
        Some((w, h, px)) if !outp.is_null() => out(outp, add(Obj::Image(Img { w, h, fmt, px, ext: None, lock: None }))),
        _ => INVALID_PARAMETER,
    }
}
/// BITMAPINFO und Pixel an zwei Stellen. Höchstens 256 Farben, wie `decode_dib` sie kennt.
unsafe extern "win64" fn GdipCreateBitmapFromGdiDib(info: *const u8, bits: *const u8, outp: *mut u8) -> u32 {
    if info.is_null() || bits.is_null() {
        return INVALID_PARAMETER;
    }
    let at = |o: usize| (info.add(o) as *const u32).read_unaligned();
    let (size, w, h, bpp, comp, used) = (at(0) as usize, at(4) as i32, at(8) as i32, at(12) >> 16, at(16), at(32) as usize);
    if size < 40 || w <= 0 || h == 0 || w > 16384 || h.abs() > 16384 {
        return INVALID_PARAMETER;
    }
    let colors = match bpp {
        1 | 4 | 8 if used == 0 => 1 << bpp,
        _ if comp == 3 && size == 40 => 3,
        _ => used.min(256),
    };
    let rows = (w as usize * bpp as usize).div_ceil(32) * 4 * h.unsigned_abs() as usize;
    let mut dib = std::slice::from_raw_parts(info, size + colors * 4).to_vec();
    dib.extend_from_slice(std::slice::from_raw_parts(bits, rows));
    let px = super::gdi32::decode_dib(&dib).map(|(w, h, px)| (w, h, px.into_iter().map(|c| c | 0xFF00_0000).collect()));
    give_pixels(px, PF_32RGB, outp)
}
unsafe extern "win64" fn GdipCreateBitmapFromHICON(icon: usize, outp: *mut u8) -> u32 {
    let found = super::icons::size(icon).and_then(|(w, h)| Some((w, h, super::icons::pixels(icon, w, h)?)));
    give_pixels(found, PF_32ARGB, outp)
}
/// Ressource vom Typ RT_BITMAP
unsafe extern "win64" fn GdipCreateBitmapFromResource(module: usize, name: usize, outp: *mut u8) -> u32 {
    use super::rsrc::{find, Id};
    let found = find(module, &Id::Num(2), &Id::from_w(name), None);
    let dib = found.map(|(at, n)| std::slice::from_raw_parts(at as *const u8, n as usize));
    let px = dib.and_then(super::gdi32::decode_dib).map(|(w, h, px)| (w, h, px.into_iter().map(|c| c | 0xFF00_0000).collect()));
    give_pixels(px, PF_32RGB, outp)
}
/// Leeres Bild, passend zu einem Grafikkontext
unsafe extern "win64" fn GdipCreateBitmapFromGraphics(w: i32, h: i32, g: usize, outp: *mut u8) -> u32 {
    if space::view(g).is_none() {
        return INVALID_PARAMETER;
    }
    GdipCreateBitmapFromScan0(w, h, 0, PF_32PARGB, 0, outp)
}
unsafe extern "win64" fn GdipCloneBitmapArea(x: f32, y: f32, w: f32, h: f32, fmt: u32, src: usize, outp: *mut u8) -> u32 {
    let [x, y, w, h] = [x, y, w, h].map(|v| v.round() as i32);
    GdipCloneBitmapAreaI(x, y, w, h, fmt, src, outp)
}
/// Bilder sind immer Rasterbilder, Metadateien gibt es nicht
unsafe extern "win64" fn GdipLoadImageFromFile(file: *const u16, outp: *mut u8) -> u32 {
    GdipCreateBitmapFromFile(file, outp)
}
unsafe extern "win64" fn GdipLoadImageFromStream(stream: usize, outp: *mut u8) -> u32 {
    GdipCreateBitmapFromStream(stream, outp)
}
unsafe extern "win64" fn GdipGetImageType(h: usize, to: *mut i32) -> u32 {
    give(to, img(h, |_| 1)) // ImageTypeBitmap
}
unsafe extern "win64" fn GdipGetImageBounds(h: usize, r: *mut [f32; 4], unit: *mut i32) -> u32 {
    let b = img(h, |i| [0.0, 0.0, i.w as f32, i.h as f32]);
    match give(unit, b.map(|_| 2)) {
        OK => give(r, b),
        e => e,
    }
}
unsafe extern "win64" fn GdipGetImageDimension(h: usize, w: *mut f32, hh: *mut f32) -> u32 {
    match give(w, img(h, |i| i.w as f32)) {
        OK => give(hh, img(h, |i| i.h as f32)),
        e => e,
    }
}
unsafe extern "win64" fn GdipGetImageHorizontalResolution(h: usize, to: *mut f32) -> u32 {
    give(to, img(h, |_| 96.0))
}
unsafe extern "win64" fn GdipGetImageVerticalResolution(h: usize, to: *mut f32) -> u32 {
    give(to, img(h, |_| 96.0))
}
/// RotateFlipType: Bits 0 und 1 Vierteldrehungen im Uhrzeigersinn, Bit 2 danach waagerecht spiegeln
extern "win64" fn GdipImageRotateFlip(h: usize, kind: i32) -> u32 {
    if !(0..8).contains(&kind) {
        return INVALID_PARAMETER;
    }
    let r = img(h, |i| {
        if i.ext.is_some() && kind & 1 != 0 {
            return NOT_IMPLEMENTED; // Der Speicher des Programms passt nicht zu vertauschten Maßen
        }
        i.pull();
        for _ in 0..kind & 3 {
            let (w, hh) = (i.w, i.h);
            i.px = (0..w).flat_map(|y| (0..hh).map(move |x| ((hh - 1 - x) * w + y) as usize)).map(|k| i.px[k]).collect();
            (i.w, i.h) = (hh, w);
        }
        if kind & 4 != 0 {
            i.px.chunks_mut(i.w as usize).for_each(|row| row.reverse());
        }
        i.push();
        OK
    });
    r.unwrap_or(INVALID_PARAMETER)
}
unsafe extern "win64" fn GdipSaveImageToFile(h: usize, file: *const u16, clsid: *const [u8; 16], _params: usize) -> u32 {
    let Some(name) = super::fs::str_w(file).filter(|_| !clsid.is_null()) else { return INVALID_PARAMETER };
    let Ok(host) = super::paths::to_unix(&name) else { return GENERIC_ERROR };
    let id = clsid.read_unaligned();
    let Some(data) = img(h, |i| {
        i.pull();
        encode(i, &id)
    }) else {
        return INVALID_PARAMETER;
    };
    let Some(data) = data else {
        eprintln!("nocta-pe: GDI+: Kodierer nicht vorhanden – nur PNG und BMP (KI-PE-030)");
        return UNKNOWN_IMAGE_FORMAT;
    };
    match std::fs::write(super::paths::resolve_case(&host), data) {
        Ok(()) => OK,
        Err(_) => GENERIC_ERROR,
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut all = t![
        GdiplusStartup,
        GdiplusShutdown,
        GdipAlloc,
        GdipFree,
        GdipCreateBitmapFromScan0,
        GdipCreateBitmapFromHBITMAP,
        GdipCreateHBITMAPFromBitmap,
        GdipCreateBitmapFromFile,
        GdipCreateBitmapFromStream,
        GdipCloneImage,
        GdipCloneBitmapAreaI,
        GdipDisposeImage,
        GdipGetImageWidth,
        GdipGetImageHeight,
        GdipGetImagePixelFormat,
        GdipGetImagePaletteSize,
        GdipGetImagePalette,
        GdipBitmapLockBits,
        GdipBitmapUnlockBits,
        GdipGetImageEncodersSize,
        GdipGetImageEncoders,
        GdipSaveImageToStream,
        GdipCreateFromHDC,
        GdipGetImageGraphicsContext,
        GdipDeleteGraphics,
        GdipSetSmoothingMode,
        GdipSetInterpolationMode,
        GdipSetPixelOffsetMode,
        GdipSetCompositingMode,
        GdipGetSmoothingMode,
        GdipGetInterpolationMode,
        GdipGetPixelOffsetMode,
        GdipGetCompositingMode,
        GdipGetDC,
        GdipReleaseDC,
        GdipAddPathLine,
        GdipAddPathBezier,
        GdipAddPathArc,
        GdipAddPathRectangle,
        GdipAddPathRectangleI,
        GdipFillRectangle,
        GdipDrawRectangle,
        GdipDrawRectangleI,
        GdipDrawImage,
        GdipDrawImageRect,
        GdipCreatePath,
        GdipDeletePath,
        GdipAddPathLineI,
        GdipAddPathBezierI,
        GdipAddPathArcI,
        GdipStartPathFigure,
        GdipClosePathFigure,
        GdipDrawLineI,
        GdipDrawLine,
        GdipDrawLinesI,
        GdipDrawBezierI,
        GdipFillRectangleI,
        GdipFillPath,
        GdipDrawPath,
        GdipDrawImageI,
        GdipDrawImageRectI,
        GdipDrawImageRectRectI,
        GdipDrawImageRectRect,
        GdipDrawImagePointsRect,
        GdipBitmapGetPixel,
        GdipBitmapSetPixel,
        GdipCreateBitmapFromGdiDib,
        GdipCreateBitmapFromHICON,
        GdipCreateBitmapFromResource,
        GdipCreateBitmapFromGraphics,
        GdipCloneBitmapArea,
        GdipLoadImageFromFile,
        GdipLoadImageFromStream,
        GdipGetImageType,
        GdipGetImageBounds,
        GdipGetImageDimension,
        GdipGetImageHorizontalResolution,
        GdipGetImageVerticalResolution,
        GdipImageRotateFlip,
        GdipSaveImageToFile,
    ];
    all.extend(paint::exports());
    all.extend(space::exports());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rechteck_ohne_glaettung_deckt_genau() {
        let mut hits = Vec::new();
        fill_polys(&[vec![(1.0, 1.0), (4.0, 1.0), (4.0, 3.0), (1.0, 3.0)]], false, false, (0, 0, 10, 10), &mut |x, y, c| {
            hits.push((x, y, c))
        });
        assert_eq!(hits.len(), 6);
        assert!(hits.iter().all(|h| h.2 > 0.99 && (1..4).contains(&h.0) && (1..3).contains(&h.1)));
    }

    #[test]
    fn halbe_pixel_mit_glaettung() {
        let mut sum = 0.0;
        fill_polys(&[vec![(0.5, 0.0), (2.0, 0.0), (2.0, 1.0), (0.5, 1.0)]], false, true, (0, 0, 4, 4), &mut |_, _, c| sum += c);
        assert!((sum - 1.5).abs() < 0.05, "{sum}");
    }

    #[test]
    fn mischen_und_vormultiplizieren() {
        assert_eq!(over(0xFFFF_FFFF, 0xFF00_0000, 1.0), 0xFF00_0000);
        let m = over(0xFFFF_FFFF, 0xFF00_0000, 0.5);
        assert_eq!(m >> 24, 0xFF);
        assert!(((m >> 16) & 0xFF).abs_diff(128) <= 1);
        assert_eq!(unpremul(premul(0x80FF_0000)), 0x80FF_0000);
    }

    #[test]
    fn bogen_beginnt_beim_startwinkel() {
        let p = arc(0.0, 0.0, 20.0, 10.0, 90.0, 90.0);
        assert!((p[0].0 - 10.0).abs() < 1e-3 && (p[0].1 - 10.0).abs() < 1e-3);
        let l = p.last().unwrap();
        assert!((l.0 - 0.0).abs() < 1e-3 && (l.1 - 5.0).abs() < 1e-3);
    }
}
