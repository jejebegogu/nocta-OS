//! windowscodecs.dll: die Bild-Bibliothek von Windows (Windows Imaging Component).
//!
//! Quellen: Microsoft-Dokumentation „Windows Imaging Component“ (IWICImagingFactory, IWICBitmapSource
//! und die davon abgeleiteten Schnittstellen, IWICStream, IWICPalette, IWICPixelFormatInfo, „WIC Error
//! Codes“); Reihenfolge der Methoden aus den Windows-Metadaten.
//! Grenzen (KI-PE-078): Umrechnen, Verkleinern und Drehen geschehen sofort, nicht erst beim Lesen; keine
//! Bilder mit Farbtabelle, keine Farbprofile, keine Zusatzdaten (EXIF), kein Speichern in Dateien.

mod decode;
mod pixel;

use crate::win::gfx::com::*;
use crate::win::gfx::surface::Surface;
use crate::win::{comrest, fs, gdi32, heap, icons, memstream, paths};
use crate::wow;
use pixel::{Image, FORMATS};
use std::sync::{Arc, Mutex};

const IFACTORY: Iid = guid(0xec5e_c8a9, 0xc395, 0x4314, 0x9c77_54d7_a935_ff70);
const IFACTORY2: Iid = guid(0x7b81_6b45, 0x1996, 0x4476, 0xb132_de9e_247c_8af0);
const ISOURCE: Iid = guid(0x0000_0120, 0xa8f2, 0x4877, 0xba0a_fd2b_6645_fb94);
const IBITMAP: Iid = guid(0x0000_0121, 0xa8f2, 0x4877, 0xba0a_fd2b_6645_fb94);
const ILOCK: Iid = guid(0x0000_0123, 0xa8f2, 0x4877, 0xba0a_fd2b_6645_fb94);
const ICONVERTER: Iid = guid(0x0000_0301, 0xa8f2, 0x4877, 0xba0a_fd2b_6645_fb94);
const ISCALER: Iid = guid(0x0000_0302, 0xa8f2, 0x4877, 0xba0a_fd2b_6645_fb94);
const ICLIPPER: Iid = guid(0xe4fb_cf03, 0x223d, 0x4e81, 0x9333_d635_556d_d1b5);
const IROTATOR: Iid = guid(0x5009_834f, 0x2d6a, 0x41ce, 0x9e1b_17c5_aff7_a782);
const IFRAME: Iid = guid(0x3b16_811b, 0x6a43, 0x4ec9, 0xa813_3d93_0c13_b940);
const IDECODER: Iid = guid(0x9edd_e9e7, 0x8dee, 0x47ea, 0x99df_e6fa_f2ed_44bf);
const ISEQUENTIAL: Iid = guid(0x0c73_3a30, 0x2a1c, 0x11ce, 0xade5_00aa_0044_773d);
const IISTREAM: Iid = guid(0x0000_000c, 0, 0, 0xc000_0000_0000_0046);
const IWICSTREAM: Iid = guid(0x135f_f860, 0x22b7, 0x4ddf, 0xb0f6_218f_4f29_9a43);
const IPALETTE: Iid = guid(0x0000_0040, 0xa8f2, 0x4877, 0xba0a_fd2b_6645_fb94);
const ICOMPONENT: Iid = guid(0x23bc_3f0a, 0x698b, 0x4357, 0x886b_f24d_5067_1334);
const IPIXEL_INFO: Iid = guid(0xe8ed_a601, 0x3d48, 0x431a, 0xab44_6905_9be8_8bbe);
const IPIXEL_INFO2: Iid = guid(0xa9db_33a2, 0xaf5f, 0x43c7, 0xb679_74f5_984b_5aa4);
/// CLSID_WICImagingFactory (1 und 2)
pub const CLSIDS: [Iid; 2] =
    [guid(0xcaca_f262, 0x9370, 0x4615, 0xa13b_9f55_39da_4c0a), guid(0x317d_06e8, 0x5f24, 0x433d, 0xbdf7_79ce_68d8_abc2)];
/// GUID_ContainerFormat… in der Reihenfolge von [`decode::Kind`]
const CONTAINERS: [Iid; 4] = [
    guid(0x1b7c_faf4, 0x713f, 0x473c, 0xbbcd_6137_425f_aeaf),
    guid(0x19e4_a5aa, 0x5662, 0x4fc5, 0xa0c0_1758_028e_1057),
    guid(0x1f8a_5601, 0x7d4d, 0x4cbd, 0x9c82_1bc8_d4ee_b9a5),
    guid(0x0af1_d87e, 0xfcfe, 0x4188, 0xbdeb_a790_6471_cbe3),
];
/// CLSID_WIC…Decoder; PNG hat zwei Kennungen
const DECODERS: [Iid; 5] = [
    guid(0x389e_a17b, 0x5078, 0x4cde, 0xb6ef_25c1_5175_c751),
    guid(0xe018_945b, 0xaa86, 0x4008, 0x9bd4_6777_a1e4_0c11),
    guid(0x9456_a480, 0xe88b, 0x43ea, 0x9e73_0b2d_9b71_b1ca),
    guid(0x381d_da3c, 0x9ce9, 0x4834, 0xa23e_1f98_f8fc_52be),
    guid(0x6b46_2062, 0x7cbf, 0x400d, 0x9fdb_813d_d10f_2778),
];

const WRONG_STATE: HResult = 0x8898_2F04_u32 as i32;
const UNKNOWN_FORMAT: HResult = 0x8898_2F07_u32 as i32;
const NOT_INITIALIZED: HResult = 0x8898_2F0C_u32 as i32;
const NO_THUMBNAIL: HResult = 0x8898_2F44_u32 as i32;
const NO_PALETTE: HResult = 0x8898_2F45_u32 as i32;
const COMPONENT_NOT_FOUND: HResult = 0x8898_2F50_u32 as i32;
const BAD_IMAGE: HResult = 0x8898_2F60_u32 as i32;
const FRAME_MISSING: HResult = 0x8898_2F62_u32 as i32;
const UNSUPPORTED_FORMAT: HResult = 0x8898_2F80_u32 as i32;
const UNSUPPORTED_OPERATION: HResult = 0x8898_2F81_u32 as i32;
const INSUFFICIENT_BUFFER: HResult = 0x8898_2F8C_u32 as i32;

// ---- Bildquellen ---------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Role {
    Bitmap,
    Converter,
    Scaler,
    Clipper,
    Rotator,
    Frame,
}
/// Alles, was Punkte liefert. Umrechner und Verwandte bekommen ihr Bild erst mit Initialize.
struct Source {
    role: Role,
    image: Mutex<Option<Arc<Image>>>,
}
impl Class for Source {
    fn interfaces(&self) -> &'static [&'static Interface] {
        match self.role {
            Role::Bitmap => const { &[&BITMAP] },
            Role::Converter => const { &[&CONVERTER] },
            Role::Scaler => const { &[&SCALER] },
            Role::Clipper => const { &[&CLIPPER] },
            Role::Rotator => const { &[&ROTATOR] },
            Role::Frame => const { &[&FRAME] },
        }
    }
}
impl Source {
    fn new(role: Role, image: Option<Arc<Image>>) -> Source {
        Source { role, image: Mutex::new(image) }
    }
}
/// Tabelle einer Bildquelle: IWICBitmapSource und die eigenen Methoden dahinter
macro_rules! source {
    ($name:ident, $iid:expr, { $($f:expr => $a:literal),* $(,)? }) => {
        interface!($name, [ISOURCE, $iid], {
            get_size => b"www",
            get_format => b"ww",
            get_resolution => b"www",
            copy_palette => b"ww",
            copy_pixels => b"wwwww",
            $($f => $a),*
        });
    };
}
source!(BITMAP, IBITMAP, { bitmap_lock => b"wwww", set_palette => b"ww", set_resolution => b"wdd" });
source!(CONVERTER, ICONVERTER, { convert => b"wwwwwdw", can_convert => b"wwww" });
source!(SCALER, ISCALER, { rescale => b"wwwww" });
source!(CLIPPER, ICLIPPER, { clip => b"www" });
source!(ROTATOR, IROTATOR, { rotate => b"www" });
source!(FRAME, IFRAME, { no_metadata => b"ww", no_contexts => b"wwww", no_thumbnail => b"ww" });

unsafe fn image(this: usize) -> Result<Arc<Image>, HResult> {
    data::<Source>(this).image.lock().unwrap().clone().ok_or(NOT_INITIALIZED)
}
/// Bild hinter einer Quelle des Programms; fremde Quellen werden über ihre Methoden gelesen.
unsafe fn load(p: usize) -> Result<Arc<Image>, HResult> {
    if p == 0 {
        return Err(E_INVALIDARG);
    }
    if ours::<Source>(p).is_some() {
        return image(p);
    }
    // Halde statt Stapel, damit 32-Bit-Programme die Adressen erreichen
    let head = heap::malloc(32) as *mut u32;
    let call = |slot: usize, args: &[usize]| comrest::method(p, slot, args) as HResult;
    let result = (|| {
        let r = call(3, &[head as usize, head.add(1) as usize]);
        if r < 0 {
            return Err(r);
        }
        let (w, h) = (head.read(), head.add(1).read());
        let r = call(4, &[head as usize]);
        if r < 0 {
            return Err(r);
        }
        let format = pixel::find(&(head as *const Iid).read_unaligned()).ok_or(UNSUPPORTED_FORMAT)?;
        let mut i = Image::new(w, h, format).ok_or(E_INVALIDARG)?;
        let r = call(7, &[0, i.surface.pitch, i.surface.pitch * h as usize, i.surface.ptr() as usize]);
        if r < 0 {
            return Err(r);
        }
        let dpi = head as *mut f64;
        if call(5, &[dpi as usize, dpi.add(1) as usize]) >= 0 {
            i.dpi = (dpi.read(), dpi.add(1).read());
        }
        Ok(Arc::new(i))
    })();
    heap::free(head as *mut u8);
    result
}
/// Für Direct2D: Maße, Format von DXGI, D2D1_ALPHA_MODE und die Punkte ohne Lücken zwischen den Zeilen
pub unsafe fn read(p: usize) -> Result<(u32, u32, u32, u32, Vec<u8>), HResult> {
    let i = load(p)?;
    let (format, alpha) = FORMATS[i.format].dxgi().ok_or(UNSUPPORTED_FORMAT)?;
    Ok((i.w, i.h, format, alpha, (0..i.h).flat_map(|y| i.row(y).to_vec()).collect()))
}
/// Bildspeicher einer IWICBitmap, in den Direct2D malen kann
pub unsafe fn surface_of(p: usize) -> Option<Arc<Surface>> {
    let s = ours::<Source>(p).filter(|s| matches!(s.role, Role::Bitmap))?;
    let i = s.image.lock().unwrap().clone()?;
    FORMATS[i.format].dxgi().map(|_| i.surface.clone())
}
/// Maße und DXGI-Format einer IWICBitmap, die das Programm selbst umsetzt
pub unsafe fn describe(p: usize) -> Result<(u32, u32, u32), HResult> {
    // Halde statt Stapel, damit 32-Bit-Programme die Adressen erreichen
    let bitmap = Ref::new(p).query(&IBITMAP).ok_or(E_INVALIDARG)?;
    let head = heap::malloc(16) as *mut u32;
    let mut r = comrest::method(bitmap.ptr(), 3, &[head as usize, head.add(1) as usize]) as HResult;
    let (w, h) = (head.read(), head.add(1).read());
    if r >= 0 {
        r = comrest::method(bitmap.ptr(), 4, &[head as usize]) as HResult;
    }
    let format = pixel::find(&(head as *const Iid).read_unaligned()).and_then(|f| FORMATS[f].dxgi());
    heap::free(head as *mut u8);
    if r < 0 {
        return Err(r);
    }
    Ok((w, h, format.ok_or(UNSUPPORTED_FORMAT)?.0))
}
/// Punkte zwischen einer gleich großen Fläche und einer fremden IWICBitmap austauschen, über deren Sperre.
/// `store`: von der Fläche ins Bild, sonst umgekehrt
pub unsafe fn exchange(p: usize, s: &Surface, store: bool) -> HResult {
    let Some(bitmap) = Ref::new(p).query(&IBITMAP) else { return E_INVALIDARG };
    let mem = heap::malloc(48);
    for (i, v) in [0, 0, s.w, s.h].into_iter().enumerate() {
        (mem as *mut u32).add(i).write(v);
    }
    let (out, stride, size) = (mem.add(16), mem.add(32) as *mut u32, mem.add(36) as *mut u32);
    wow::put_ptr(out, 0);
    // WICBitmapLockRead 1, WICBitmapLockWrite 2
    let mut r = comrest::method(bitmap.ptr(), 8, &[mem as usize, 1 + store as usize, out as usize]) as HResult;
    let lock = Ref::adopt(if r < 0 { 0 } else { wow::get_ptr(out) });
    if lock.ptr() != 0 {
        r = comrest::method(lock.ptr(), 4, &[stride as usize]) as HResult;
        if r >= 0 {
            r = comrest::method(lock.ptr(), 5, &[size as usize, out as usize]) as HResult;
        }
        let (at, pitch) = (wow::get_ptr(out) as *mut u8, stride.read() as usize);
        let line = s.w as usize * s.pixel();
        if r >= 0 && (pitch < line || pitch * (s.h as usize - 1) + line > size.read() as usize) {
            r = INSUFFICIENT_BUFFER;
        }
        if r >= 0 {
            for y in 0..s.h as usize {
                let (own, other) = (s.ptr().add(y * s.pitch), at.add(y * pitch));
                let (from, to) = if store { (own, other) } else { (other, own) };
                std::ptr::copy_nonoverlapping(from, to, line);
            }
        }
    } else if r >= 0 {
        r = E_FAIL;
    }
    drop(lock); // gibt die Sperre frei
    heap::free(mem);
    r
}

unsafe extern "win64" fn get_size(this: usize, w: *mut u32, h: *mut u32) -> HResult {
    if w.is_null() || h.is_null() {
        return E_INVALIDARG;
    }
    match image(this) {
        Ok(i) => {
            w.write_unaligned(i.w);
            h.write_unaligned(i.h);
            S_OK
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn get_format(this: usize, out: *mut Iid) -> HResult {
    match image(this) {
        Ok(_) if out.is_null() => E_INVALIDARG,
        Ok(i) => {
            out.write_unaligned(FORMATS[i.format].id);
            S_OK
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn get_resolution(this: usize, x: *mut f64, y: *mut f64) -> HResult {
    match image(this) {
        Ok(_) if x.is_null() || y.is_null() => E_INVALIDARG,
        Ok(i) => {
            x.write_unaligned(i.dpi.0);
            y.write_unaligned(i.dpi.1);
            S_OK
        }
        Err(e) => e,
    }
}
/// Bilder mit Farbtabelle gibt es hier nicht.
unsafe extern "win64" fn copy_palette(_this: usize, _palette: usize) -> HResult {
    NO_PALETTE
}
/// WICRect { x, y, breite, höhe } im Bild; null heißt das ganze Bild
unsafe fn area(i: &Image, rect: *const [i32; 4]) -> Option<[u32; 4]> {
    if rect.is_null() {
        return Some([0, 0, i.w, i.h]);
    }
    let r = rect.read_unaligned();
    if r.iter().any(|v| *v < 0) {
        return None;
    }
    let r = r.map(|v| v as u32);
    (r[0] + r[2] <= i.w && r[1] + r[3] <= i.h).then_some(r)
}
unsafe extern "win64" fn copy_pixels(this: usize, rect: *const [i32; 4], stride: u32, size: u32, out: *mut u8) -> HResult {
    let i = match image(this) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let Some([x, y, w, h]) = area(&i, rect) else { return E_INVALIDARG };
    let n = i.bytes();
    let line = w as usize * n;
    if out.is_null() || (stride as usize) < line {
        return E_INVALIDARG;
    }
    if h > 0 && (h as usize - 1) * stride as usize + line > size as usize {
        return INSUFFICIENT_BUFFER;
    }
    for k in 0..h {
        let from = &i.row(y + k)[x as usize * n..][..line];
        std::ptr::copy_nonoverlapping(from.as_ptr(), out.add(k as usize * stride as usize), line);
    }
    S_OK
}

// ---- Bild im Speicher (IWICBitmap) samt Sperre ---------------------------------------------------------

struct Lock {
    image: Arc<Image>,
    rect: [u32; 4],
}
impl Class for Lock {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&LOCK] }
    }
}
interface!(LOCK, [ILOCK], {
    lock_size => b"www",
    lock_stride => b"ww",
    lock_data => b"www",
    lock_format => b"ww",
});
unsafe extern "win64" fn bitmap_lock(this: usize, rect: *const [i32; 4], _flags: u32, out: *mut u8) -> HResult {
    let i = match image(this) {
        Ok(i) => i,
        Err(e) => return fail(out, e),
    };
    match area(&i, rect) {
        Some(rect) => give(out, Lock { image: i, rect }),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn lock_size(this: usize, w: *mut u32, h: *mut u32) -> HResult {
    let r = data::<Lock>(this).rect;
    w.write_unaligned(r[2]);
    h.write_unaligned(r[3]);
    S_OK
}
unsafe extern "win64" fn lock_stride(this: usize, out: *mut u32) -> HResult {
    out.write_unaligned(data::<Lock>(this).image.surface.pitch as u32);
    S_OK
}
unsafe extern "win64" fn lock_data(this: usize, size: *mut u32, out: *mut u8) -> HResult {
    if size.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let Lock { image: i, rect: [x, y, w, h] } = data::<Lock>(this);
    let pitch = i.surface.pitch;
    size.write_unaligned(((*h as usize).saturating_sub(1) * pitch + *w as usize * i.bytes()) as u32);
    wow::put_ptr(out, i.surface.ptr() as usize + *y as usize * pitch + *x as usize * i.bytes());
    S_OK
}
unsafe extern "win64" fn lock_format(this: usize, out: *mut Iid) -> HResult {
    out.write_unaligned(FORMATS[data::<Lock>(this).image.format].id);
    S_OK
}
unsafe extern "win64" fn set_palette(_this: usize, _palette: usize) -> HResult {
    NO_PALETTE
}
unsafe extern "win64" fn set_resolution(this: usize, x: f64, y: f64) -> HResult {
    let mut s = data::<Source>(this).image.lock().unwrap();
    let Some(i) = s.as_ref() else { return NOT_INITIALIZED };
    // Dieselben Punkte, nur mit anderer Angabe
    *s = Some(Arc::new(Image { dpi: (x, y), surface: i.surface.clone(), ..**i }));
    S_OK
}

// ---- Umrechner, Ausschnitt, Größe, Drehung -------------------------------------------------------------

/// Bild aus der Quelle bilden und behalten; das geht je Objekt nur einmal.
unsafe fn initialize(this: usize, source: usize, make: impl FnOnce(&Image) -> Result<Image, HResult>) -> HResult {
    let from = match load(source) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let new = match make(&from) {
        Ok(i) => i,
        Err(e) => return e,
    };
    let mut s = data::<Source>(this).image.lock().unwrap();
    if s.is_some() {
        return WRONG_STATE;
    }
    *s = Some(Arc::new(new));
    S_OK
}
unsafe extern "win64" fn convert(
    this: usize,
    source: usize,
    id: *const Iid,
    _dither: u32,
    _palette: usize,
    _threshold: f64,
    _kind: u32,
) -> HResult {
    if id.is_null() {
        return E_INVALIDARG;
    }
    let Some(f) = pixel::find(&id.read_unaligned()) else { return UNSUPPORTED_FORMAT };
    initialize(this, source, |i| i.convert(f).ok_or(E_INVALIDARG))
}
unsafe extern "win64" fn can_convert(_this: usize, from: *const Iid, to: *const Iid, out: *mut i32) -> HResult {
    if from.is_null() || to.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let known = |p: *const Iid| pixel::find(&p.read_unaligned()).is_some();
    out.write_unaligned((known(from) && known(to)) as i32);
    S_OK
}
unsafe extern "win64" fn rescale(this: usize, source: usize, w: u32, h: u32, mode: u32) -> HResult {
    initialize(this, source, |i| i.resize(w, h, mode).ok_or(E_INVALIDARG))
}
unsafe extern "win64" fn clip(this: usize, source: usize, rect: *const [i32; 4]) -> HResult {
    initialize(this, source, |i| {
        let r = area(i, rect).ok_or(E_INVALIDARG)?;
        i.crop(r[0], r[1], r[2], r[3]).ok_or(E_INVALIDARG)
    })
}
unsafe extern "win64" fn rotate(this: usize, source: usize, options: u32) -> HResult {
    initialize(this, source, |i| i.turn(options).ok_or(E_INVALIDARG))
}

// ---- Bilddateien ---------------------------------------------------------------------------------------

struct Decoder {
    /// Kennung des Behälters und seine Bilder, sobald Initialize gelesen hat
    file: Mutex<Option<(decode::Kind, Vec<Arc<Image>>)>>,
}
impl Class for Decoder {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&DECODER] }
    }
}
interface!(DECODER, [IDECODER], {
    decoder_query => b"www",
    decoder_init => b"www",
    decoder_container => b"ww",
    decoder_info => b"ww",
    copy_palette => b"ww",
    no_metadata => b"ww",
    no_preview => b"ww",
    no_contexts => b"wwww",
    no_thumbnail => b"ww",
    decoder_count => b"ww",
    decoder_frame => b"www",
});
/// Erstes Bild einer Datei als Breite, Höhe, Punkte (BGRA, nicht vormultipliziert) und „mit Deckkraft“, für GDI+
pub(super) fn first_picture(d: &[u8]) -> Option<(u32, u32, Vec<u32>, bool)> {
    let i = decode::frames(d)?.into_iter().next()?;
    let alpha = pixel::FORMATS[i.format].has_alpha();
    let c = i.convert(pixel::BGRA)?;
    let points = (0..c.h).flat_map(|y| c.row(y).chunks_exact(4).take(c.w as usize)).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]]));
    Some((c.w, c.h, points.collect(), alpha))
}
fn decoded(d: &[u8]) -> Result<Decoder, HResult> {
    let kind = decode::kind(d).ok_or(COMPONENT_NOT_FOUND)?;
    let frames = decode::frames(d).ok_or(BAD_IMAGE)?;
    Ok(Decoder { file: Mutex::new(Some((kind, frames.into_iter().map(Arc::new).collect()))) })
}
/// Datenstrom ab seiner Stelle bis zum Ende lesen (ISequentialStream::Read)
pub(super) unsafe fn drain(stream: usize) -> Vec<u8> {
    const CHUNK: usize = 64 * 1024;
    let buf = heap::malloc(CHUNK + 8);
    let got = buf.add(CHUNK) as *mut u32;
    let mut d = Vec::new();
    loop {
        *got = 0;
        let r = comrest::method(stream, 3, &[buf as usize, CHUNK, got as usize]) as HResult;
        let n = (*got as usize).min(CHUNK);
        d.extend_from_slice(std::slice::from_raw_parts(buf, n));
        if r < 0 || n == 0 {
            break;
        }
    }
    heap::free(buf);
    d
}
unsafe fn give_decoder(out: *mut u8, d: Result<Decoder, HResult>) -> HResult {
    match d {
        Ok(d) => give(out, d),
        Err(e) => fail(out, e),
    }
}
/// WICBitmapDecoderCapabilitySameEncoder 1, …CanDecodeAllImages 2, …CanDecodeSomeImages 4
unsafe extern "win64" fn decoder_query(_this: usize, stream: usize, out: *mut u32) -> HResult {
    if stream == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(if decoded(&drain(stream)).is_ok() { 2 } else { 0 });
    S_OK
}
unsafe extern "win64" fn decoder_init(this: usize, stream: usize, _options: u32) -> HResult {
    if stream == 0 {
        return E_INVALIDARG;
    }
    match decoded(&drain(stream)) {
        Ok(d) => {
            *data::<Decoder>(this).file.lock().unwrap() = d.file.into_inner().unwrap();
            S_OK
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn decoder_container(this: usize, out: *mut Iid) -> HResult {
    match &*data::<Decoder>(this).file.lock().unwrap() {
        Some((kind, _)) if !out.is_null() => {
            out.write_unaligned(CONTAINERS[*kind as usize]);
            S_OK
        }
        Some(_) => E_INVALIDARG,
        None => NOT_INITIALIZED,
    }
}
unsafe extern "win64" fn decoder_info(_this: usize, out: *mut u8) -> HResult {
    gap("Angaben zum Decoder (IWICBitmapDecoderInfo)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn no_metadata(_this: usize, out: *mut u8) -> HResult {
    fail(out, UNSUPPORTED_OPERATION)
}
unsafe extern "win64" fn no_preview(_this: usize, out: *mut u8) -> HResult {
    fail(out, UNSUPPORTED_OPERATION)
}
/// Farbprofile liest diese Umsetzung nicht: Es sind null.
unsafe extern "win64" fn no_contexts(_this: usize, _n: u32, _list: usize, count: *mut u32) -> HResult {
    if count.is_null() {
        return E_INVALIDARG;
    }
    count.write_unaligned(0);
    S_OK
}
unsafe extern "win64" fn no_thumbnail(_this: usize, out: *mut u8) -> HResult {
    fail(out, NO_THUMBNAIL)
}
unsafe extern "win64" fn decoder_count(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(data::<Decoder>(this).file.lock().unwrap().as_ref().map_or(0, |f| f.1.len() as u32));
    S_OK
}
unsafe extern "win64" fn decoder_frame(this: usize, i: u32, out: *mut u8) -> HResult {
    let frame = match &*data::<Decoder>(this).file.lock().unwrap() {
        Some((_, f)) => f.get(i as usize).cloned().ok_or(FRAME_MISSING),
        None => Err(NOT_INITIALIZED),
    };
    match frame {
        Ok(f) => give(out, Source::new(Role::Frame, Some(f))),
        Err(e) => fail(out, e),
    }
}

// ---- IWICStream ----------------------------------------------------------------------------------------

/// Datenstrom, der erst mit einer der Initialize-Methoden seine Quelle bekommt
struct Stream(Mutex<Ref>);
impl Class for Stream {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&STREAM] }
    }
}
interface!(STREAM, [ISEQUENTIAL, IISTREAM, IWICSTREAM], {
    pass3::<3> => b"wwww", // Read
    pass3::<4> => b"wwww", // Write
    stream_seek => b"wqww",
    stream_resize => b"wq",
    stream_copy => b"wwqww",
    pass1::<8> => b"ww", // Commit
    stream_revert => b"w",
    stream_lock::<10> => b"wqqw",
    stream_lock::<11> => b"wqqw",
    pass2::<12> => b"www", // Stat
    pass1::<13> => b"ww", // Clone
    stream_from_stream => b"ww",
    stream_from_file => b"www",
    stream_from_memory => b"www",
    stream_from_region => b"wwqq",
});
unsafe fn pass(this: usize, slot: usize, args: &[usize]) -> HResult {
    let inner = data::<Stream>(this).0.lock().unwrap().clone();
    if inner.ptr() == 0 {
        return NOT_INITIALIZED;
    }
    comrest::method(inner.ptr(), slot, args) as HResult
}
/// Eine Zahl mit 64 Bit als Argument: bei 32 Bit zwei Wörter
fn wide(out: &mut Vec<usize>, v: u64) {
    if wow::active() {
        out.extend([v as u32 as usize, (v >> 32) as usize]);
    } else {
        out.push(v as usize);
    }
}
unsafe extern "win64" fn pass1<const SLOT: usize>(this: usize, a: usize) -> HResult {
    pass(this, SLOT, &[a])
}
unsafe extern "win64" fn pass2<const SLOT: usize>(this: usize, a: usize, b: usize) -> HResult {
    pass(this, SLOT, &[a, b])
}
unsafe extern "win64" fn pass3<const SLOT: usize>(this: usize, a: usize, b: usize, c: usize) -> HResult {
    pass(this, SLOT, &[a, b, c])
}
unsafe extern "win64" fn stream_seek(this: usize, by: u64, origin: u32, out: usize) -> HResult {
    let mut a = Vec::new();
    wide(&mut a, by);
    a.extend([origin as usize, out]);
    pass(this, 5, &a)
}
unsafe extern "win64" fn stream_resize(this: usize, n: u64) -> HResult {
    let mut a = Vec::new();
    wide(&mut a, n);
    pass(this, 6, &a)
}
unsafe extern "win64" fn stream_copy(this: usize, to: usize, n: u64, read: usize, written: usize) -> HResult {
    let mut a = vec![to];
    wide(&mut a, n);
    a.extend([read, written]);
    pass(this, 7, &a)
}
unsafe extern "win64" fn stream_revert(this: usize) -> HResult {
    pass(this, 9, &[])
}
unsafe extern "win64" fn stream_lock<const SLOT: usize>(this: usize, at: u64, n: u64, kind: u32) -> HResult {
    let mut a = Vec::new();
    wide(&mut a, at);
    wide(&mut a, n);
    a.push(kind as usize);
    pass(this, SLOT, &a)
}
unsafe fn attach(this: usize, new: Ref) -> HResult {
    let mut s = data::<Stream>(this).0.lock().unwrap();
    if s.ptr() != 0 {
        return WRONG_STATE;
    }
    *s = new;
    S_OK
}
unsafe extern "win64" fn stream_from_stream(this: usize, p: usize) -> HResult {
    if p == 0 {
        return E_INVALIDARG;
    }
    attach(this, Ref::new(p))
}
/// `access`: GENERIC_READ; zum Schreiben in Dateien fehlt noch ein Weg.
unsafe extern "win64" fn stream_from_file(this: usize, name: *const u16, access: u32) -> HResult {
    const GENERIC_WRITE: u32 = 0x4000_0000;
    if access & GENERIC_WRITE != 0 {
        gap("Schreiben in eine Bilddatei (IWICStream)");
        return E_NOTIMPL;
    }
    match file(name) {
        Ok(d) => attach(this, Ref::adopt(memstream::new(d))),
        Err(e) => e,
    }
}
/// Die Daten bleiben beim Programm; gelesen werden sie wie unter Windows erst später, hier als Kopie.
unsafe extern "win64" fn stream_from_memory(this: usize, p: *const u8, n: u32) -> HResult {
    if p.is_null() {
        return E_INVALIDARG;
    }
    attach(this, Ref::adopt(memstream::new(std::slice::from_raw_parts(p, n as usize).to_vec())))
}
unsafe extern "win64" fn stream_from_region(this: usize, p: usize, at: u64, n: u64) -> HResult {
    if p == 0 {
        return E_INVALIDARG;
    }
    let mut a = Vec::new();
    wide(&mut a, at);
    a.extend([0, 0]); // STREAM_SEEK_SET
    let r = comrest::method(p, 5, &a) as HResult;
    if r < 0 {
        return r;
    }
    let mut d = drain(p);
    d.truncate(n.min(usize::MAX as u64) as usize);
    attach(this, Ref::adopt(memstream::new(d)))
}
unsafe fn file(name: *const u16) -> Result<Vec<u8>, HResult> {
    let name = fs::str_w(name).ok_or(E_INVALIDARG)?;
    let missing = 0x8007_0002_u32 as i32; // HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
    let host = paths::to_unix(&name).map_err(|_| missing)?;
    std::fs::read(paths::resolve_case(&host)).map_err(|_| missing)
}

// ---- Farbtabelle ---------------------------------------------------------------------------------------

/// Farben als 0xAARRGGBB
struct Palette(Mutex<Vec<u32>>);
impl Class for Palette {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&PALETTE] }
    }
}
interface!(PALETTE, [IPALETTE], {
    palette_predefined => b"www",
    palette_custom => b"www",
    palette_from_bitmap => b"wwww",
    palette_from_palette => b"ww",
    palette_kind => b"ww",
    palette_count => b"ww",
    palette_colors => b"wwww",
    palette_test::<0> => b"ww",
    palette_test::<1> => b"ww",
    palette_test::<2> => b"ww",
});
unsafe fn colors<'a>(this: usize) -> std::sync::MutexGuard<'a, Vec<u32>> {
    data::<Palette>(this).0.lock().unwrap()
}
unsafe extern "win64" fn palette_predefined(_this: usize, _kind: u32, _transparent: i32) -> HResult {
    gap("vorgefertigte Farbtabellen (IWICPalette)");
    E_NOTIMPL
}
unsafe extern "win64" fn palette_custom(this: usize, p: *const u32, n: u32) -> HResult {
    if p.is_null() || n == 0 || n > 256 {
        return E_INVALIDARG;
    }
    *colors(this) = (0..n as usize).map(|i| p.add(i).read_unaligned()).collect();
    S_OK
}
unsafe extern "win64" fn palette_from_bitmap(_this: usize, _source: usize, _n: u32, _transparent: i32) -> HResult {
    gap("Farbtabelle aus einem Bild (IWICPalette)");
    E_NOTIMPL
}
unsafe extern "win64" fn palette_from_palette(this: usize, p: usize) -> HResult {
    let Some(from) = ours::<Palette>(p) else { return E_INVALIDARG };
    let c = from.0.lock().unwrap().clone();
    *colors(this) = c;
    S_OK
}
/// WICBitmapPaletteTypeCustom ist 0.
unsafe extern "win64" fn palette_kind(_this: usize, out: *mut u32) -> HResult {
    out.write_unaligned(0);
    S_OK
}
unsafe extern "win64" fn palette_count(this: usize, out: *mut u32) -> HResult {
    out.write_unaligned(colors(this).len() as u32);
    S_OK
}
unsafe extern "win64" fn palette_colors(this: usize, n: u32, out: *mut u32, count: *mut u32) -> HResult {
    if out.is_null() || count.is_null() {
        return E_INVALIDARG;
    }
    let c = colors(this);
    let n = c.len().min(n as usize);
    for (i, v) in c[..n].iter().enumerate() {
        out.add(i).write_unaligned(*v);
    }
    count.write_unaligned(n as u32);
    S_OK
}
/// Schwarzweiß (0), nur Grau (1), Durchsichtiges (2)
unsafe extern "win64" fn palette_test<const WHAT: usize>(this: usize, out: *mut i32) -> HResult {
    let c = colors(this);
    let gray = |c: &u32| (c & 0xFF) == (c >> 8 & 0xFF) && (c & 0xFF) == (c >> 16 & 0xFF);
    let r = match WHAT {
        0 => c.len() == 2 && c.iter().all(|c| matches!(c & 0xFF_FFFF, 0 | 0xFF_FFFF)),
        1 => !c.is_empty() && c.iter().all(gray),
        _ => c.iter().any(|c| c >> 24 != 0xFF),
    };
    out.write_unaligned(r as i32);
    S_OK
}

// ---- Angaben zu einem Punktformat ----------------------------------------------------------------------

struct PixelInfo(usize);
impl Class for PixelInfo {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&PIXEL_INFO] }
    }
}
interface!(PIXEL_INFO, [ICOMPONENT, IPIXEL_INFO, IPIXEL_INFO2], {
    info_kind => b"ww",
    info_id => b"ww",
    info_signing => b"ww",
    info_empty => b"wwww", // GetAuthor
    info_vendor => b"ww",
    info_empty => b"wwww", // GetVersion
    info_empty => b"wwww", // GetSpecVersion
    info_name => b"wwww",
    info_id => b"ww",
    no_metadata => b"ww", // GetColorContext
    info_number::<0> => b"ww",
    info_number::<1> => b"ww",
    info_mask => b"wwwww",
    info_number::<2> => b"ww",
    info_number::<3> => b"ww",
});
unsafe fn info<'a>(this: usize) -> &'a pixel::Format {
    &FORMATS[data::<PixelInfo>(this).0]
}
unsafe extern "win64" fn info_kind(_this: usize, out: *mut u32) -> HResult {
    out.write_unaligned(32); // WICPixelFormat
    S_OK
}
unsafe extern "win64" fn info_id(this: usize, out: *mut Iid) -> HResult {
    out.write_unaligned(info(this).id);
    S_OK
}
unsafe extern "win64" fn info_signing(_this: usize, out: *mut u32) -> HResult {
    out.write_unaligned(4); // WICComponentSafe
    S_OK
}
unsafe extern "win64" fn info_vendor(_this: usize, out: *mut Iid) -> HResult {
    out.write_unaligned([0; 16]);
    S_OK
}
unsafe fn text(s: &str, n: u32, out: *mut u16, actual: *mut u32) -> HResult {
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    if !actual.is_null() {
        actual.write_unaligned(w.len() as u32);
    }
    if out.is_null() || n == 0 {
        return if actual.is_null() { E_INVALIDARG } else { S_OK };
    }
    if (n as usize) < w.len() {
        return INSUFFICIENT_BUFFER;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, out as *mut u8, w.len() * 2);
    S_OK
}
unsafe extern "win64" fn info_empty(_this: usize, n: u32, out: *mut u16, actual: *mut u32) -> HResult {
    text("", n, out, actual)
}
unsafe extern "win64" fn info_name(this: usize, n: u32, out: *mut u16, actual: *mut u32) -> HResult {
    text(info(this).name, n, out, actual)
}
/// Bit je Punkt, Zahl der Kanäle, Durchsichtigkeit, Darstellung (2: ganze Zahlen ohne Vorzeichen)
unsafe extern "win64" fn info_number<const WHAT: usize>(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let f = info(this);
    out.write_unaligned([f.bytes() as u32 * 8, f.channels(), f.has_alpha() as u32, 2][WHAT]);
    S_OK
}
/// Ein Byte 0xFF je Kanal, in der Reihenfolge im Speicher
unsafe extern "win64" fn info_mask(this: usize, channel: u32, n: u32, out: *mut u8, actual: *mut u32) -> HResult {
    let f = info(this);
    if channel >= f.channels() {
        return E_INVALIDARG;
    }
    let size = f.bytes();
    if !actual.is_null() {
        actual.write_unaligned(size as u32);
    }
    if out.is_null() {
        return S_OK;
    }
    if (n as usize) < size {
        return INSUFFICIENT_BUFFER;
    }
    for i in 0..size {
        out.add(i).write(if i == channel as usize { 0xFF } else { 0 });
    }
    S_OK
}

// ---- Fabrik --------------------------------------------------------------------------------------------

struct Factory;
impl Class for Factory {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&FACTORY] }
    }
}
interface!(FACTORY, [IFACTORY, IFACTORY2], {
    decoder_from_file => b"wwwwww",
    decoder_from_stream => b"wwwww",
    decoder_from_handle => b"wwwww",
    component_info => b"www",
    create_decoder => b"wwww",
    create_encoder => b"wwww",
    create_palette => b"ww",
    create_empty::<{ Role::Converter as u32 }> => b"ww",
    create_empty::<{ Role::Scaler as u32 }> => b"ww",
    create_empty::<{ Role::Clipper as u32 }> => b"ww",
    create_empty::<{ Role::Rotator as u32 }> => b"ww",
    create_stream => b"ww",
    create_context => b"ww",
    create_context => b"ww", // CreateColorTransformer
    create_bitmap => b"wwwwww",
    bitmap_from_source => b"wwww",
    bitmap_from_rect => b"wwwwwww",
    bitmap_from_memory => b"wwwwwwww",
    bitmap_from_gdi => b"wwwww",
    bitmap_from_icon => b"www",
    component_enumerator => b"wwww",
    metadata_encoder => b"www",
    metadata_encoder => b"www",
    query_writer => b"wwww",
    query_writer => b"wwww",
    image_encoder => b"www",
});

unsafe extern "win64" fn decoder_from_file(
    _this: usize,
    name: *const u16,
    _vendor: usize,
    access: u32,
    _options: u32,
    out: *mut u8,
) -> HResult {
    let _ = access; // Gelesen wird immer; Schreiben betrifft nur Zusatzdaten.
    give_decoder(out, file(name).and_then(|d| decoded(&d)))
}
unsafe extern "win64" fn decoder_from_stream(_this: usize, stream: usize, _vendor: usize, _options: u32, out: *mut u8) -> HResult {
    if stream == 0 {
        return fail(out, E_INVALIDARG);
    }
    give_decoder(out, decoded(&drain(stream)))
}
unsafe extern "win64" fn decoder_from_handle(_this: usize, _h: usize, _vendor: usize, _options: u32, out: *mut u8) -> HResult {
    gap("Bild aus einem Dateihandle (CreateDecoderFromFileHandle)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn component_info(_this: usize, id: *const Iid, out: *mut u8) -> HResult {
    if id.is_null() {
        return fail(out, E_INVALIDARG);
    }
    match pixel::find(&id.read_unaligned()) {
        Some(f) => give(out, PixelInfo(f)),
        None => fail(out, COMPONENT_NOT_FOUND),
    }
}
/// Decoder für einen Behälter; die Daten kommen erst mit Initialize.
unsafe extern "win64" fn create_decoder(_this: usize, container: *const Iid, _vendor: usize, out: *mut u8) -> HResult {
    if container.is_null() {
        return fail(out, E_INVALIDARG);
    }
    if !CONTAINERS.contains(&container.read_unaligned()) {
        return fail(out, COMPONENT_NOT_FOUND);
    }
    give(out, Decoder { file: Mutex::new(None) })
}
unsafe extern "win64" fn create_encoder(_this: usize, _container: usize, _vendor: usize, out: *mut u8) -> HResult {
    gap("Bilder speichern (IWICBitmapEncoder)");
    fail(out, COMPONENT_NOT_FOUND)
}
unsafe extern "win64" fn create_palette(_this: usize, out: *mut u8) -> HResult {
    give(out, Palette(Mutex::default()))
}
unsafe extern "win64" fn create_empty<const ROLE: u32>(_this: usize, out: *mut u8) -> HResult {
    let role = [Role::Converter, Role::Scaler, Role::Clipper, Role::Rotator][(ROLE - Role::Converter as u32) as usize];
    give(out, Source::new(role, None))
}
unsafe extern "win64" fn create_stream(_this: usize, out: *mut u8) -> HResult {
    give(out, Stream(Mutex::new(Ref::NONE)))
}
unsafe extern "win64" fn create_context(_this: usize, out: *mut u8) -> HResult {
    gap("Farbprofile (IWICColorContext, IWICColorTransform)");
    fail(out, E_NOTIMPL)
}
unsafe fn give_bitmap(out: *mut u8, i: Option<Image>) -> HResult {
    match i {
        Some(i) => give(out, Source::new(Role::Bitmap, Some(Arc::new(i)))),
        None => fail(out, E_INVALIDARG),
    }
}
/// Nummer des Punktformats; `Err` mit dem passenden Fehler
unsafe fn format(id: *const Iid) -> Result<usize, HResult> {
    if id.is_null() {
        return Err(E_INVALIDARG);
    }
    pixel::find(&id.read_unaligned()).ok_or(UNSUPPORTED_FORMAT)
}
unsafe extern "win64" fn create_bitmap(_this: usize, w: u32, h: u32, id: *const Iid, _cache: u32, out: *mut u8) -> HResult {
    match format(id) {
        Ok(f) => give_bitmap(out, Image::new(w, h, f)),
        Err(e) => fail(out, e),
    }
}
unsafe extern "win64" fn bitmap_from_source(_this: usize, source: usize, _cache: u32, out: *mut u8) -> HResult {
    match load(source) {
        Ok(i) => give_bitmap(out, i.crop(0, 0, i.w, i.h)),
        Err(e) => fail(out, e),
    }
}
unsafe extern "win64" fn bitmap_from_rect(_this: usize, source: usize, x: u32, y: u32, w: u32, h: u32, out: *mut u8) -> HResult {
    match load(source) {
        Ok(i) => give_bitmap(out, i.crop(x, y, w, h)),
        Err(e) => fail(out, e),
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn bitmap_from_memory(
    _this: usize,
    w: u32,
    h: u32,
    id: *const Iid,
    stride: u32,
    size: u32,
    p: *const u8,
    out: *mut u8,
) -> HResult {
    let f = match format(id) {
        Ok(f) => f,
        Err(e) => return fail(out, e),
    };
    let line = w as usize * FORMATS[f].bytes();
    let Some(i) = Image::new(w, h, f) else { return fail(out, E_INVALIDARG) };
    if p.is_null() || (stride as usize) < line {
        return fail(out, E_INVALIDARG);
    }
    if (h as usize - 1) * stride as usize + line > size as usize {
        return fail(out, INSUFFICIENT_BUFFER);
    }
    i.fill(p, stride as usize);
    give_bitmap(out, Some(i))
}
/// Bild aus Punkten 0xAARRGGBB, oberste Zeile zuerst
fn from_words(w: i32, h: i32, px: &[u32], format: usize) -> Option<Image> {
    let i = Image::new(w.try_into().ok()?, h.try_into().ok()?, format)?;
    i.surface.words().get_mut(..px.len())?.copy_from_slice(px);
    Some(i)
}
/// `alpha`: WICBitmapUseAlpha 0, WICBitmapUsePremultipliedAlpha 1, WICBitmapIgnoreAlpha 2
unsafe extern "win64" fn bitmap_from_gdi(_this: usize, bitmap: usize, _palette: usize, alpha: u32, out: *mut u8) -> HResult {
    let Some((w, h, px)) = gdi32::api::bitmap_pixels(bitmap) else { return fail(out, E_INVALIDARG) };
    let f = [pixel::BGRA, pixel::PBGRA, pixel::BGR][alpha.min(2) as usize];
    give_bitmap(out, from_words(w, h, &px, f))
}
unsafe extern "win64" fn bitmap_from_icon(_this: usize, icon: usize, out: *mut u8) -> HResult {
    let i = icons::size(icon).and_then(|(w, h)| from_words(w, h, &icons::pixels(icon, w, h)?, pixel::BGRA));
    give_bitmap(out, i)
}
unsafe extern "win64" fn component_enumerator(_this: usize, _kinds: u32, _options: u32, out: *mut u8) -> HResult {
    gap("Liste der Bausteine (CreateComponentEnumerator)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn metadata_encoder(_this: usize, _from: usize, out: *mut u8) -> HResult {
    fail(out, UNSUPPORTED_OPERATION)
}
unsafe extern "win64" fn query_writer(_this: usize, _format: usize, _vendor: usize, out: *mut u8) -> HResult {
    fail(out, UNSUPPORTED_OPERATION)
}
unsafe extern "win64" fn image_encoder(_this: usize, _device: usize, out: *mut u8) -> HResult {
    gap("Bilder speichern (IWICImageEncoder)");
    fail(out, E_NOTIMPL)
}

/// Für CoCreateInstance
pub unsafe fn create(iid: *const u8, out: *mut u8) -> HResult {
    give_as(iid as *const Iid, out, Factory)
}
#[allow(non_snake_case)]
unsafe extern "win64" fn WICCreateImagingFactory_Proxy(_version: u32, out: *mut u8) -> HResult {
    give(out, Factory)
}
/// Quelle im verlangten Punktformat; passt es schon, kommt sie selbst zurück.
#[allow(non_snake_case)]
unsafe extern "win64" fn WICConvertBitmapSource(id: *const Iid, source: usize, out: *mut u8) -> HResult {
    let r = format(id).and_then(|f| load(source).map(|i| (f, i)));
    match r {
        Ok((f, i)) if i.format == f => {
            Ref::new(source).put(out);
            S_OK
        }
        Ok((f, i)) => match i.convert(f) {
            Some(i) => give(out, Source::new(Role::Converter, Some(Arc::new(i)))),
            None => fail(out, UNKNOWN_FORMAT),
        },
        Err(e) => fail(out, e),
    }
}
/// CLSIDs der Decoder: dieselben Objekte wie über die Fabrik
pub fn is_decoder(clsid: &Iid) -> bool {
    DECODERS.contains(clsid)
}
pub unsafe fn create_any_decoder(iid: *const u8, out: *mut u8) -> HResult {
    give_as(iid as *const Iid, out, Decoder { file: Mutex::new(None) })
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![WICCreateImagingFactory_Proxy, WICConvertBitmapSource]
}
