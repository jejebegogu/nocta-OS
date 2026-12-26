//! Bildspeicher, den Texturen, DXGI-Flächen und Direct2D-Bitmaps gemeinsam benutzen, samt dem Weg
//! über GDI: Gerätekontext auf eine Fläche und Ausgabe in ein Fenster oder einen Gerätekontext.
//!
//! Quellen: Microsoft-Dokumentation „DXGI_FORMAT“, „IDXGISurface1::GetDC“, „BITMAPINFOHEADER“.

use crate::win::gdi32;
use std::sync::Mutex;

pub const R8G8B8A8_TYPELESS: u32 = 27;
pub const R8G8B8A8_UNORM: u32 = 28;
pub const R8G8B8A8_SRGB: u32 = 29;
pub const R8_UNORM: u32 = 61;
pub const A8_UNORM: u32 = 65;
pub const B8G8R8A8_UNORM: u32 = 87;
pub const B8G8R8X8_UNORM: u32 = 88;
pub const B8G8R8A8_TYPELESS: u32 = 90;
pub const B8G8R8A8_SRGB: u32 = 91;

/// Byte je Pixel der unterstützten Formate
pub fn pixel_bytes(format: u32) -> Option<usize> {
    match format {
        R8G8B8A8_TYPELESS | R8G8B8A8_UNORM | R8G8B8A8_SRGB => Some(4),
        B8G8R8A8_UNORM | B8G8R8X8_UNORM | B8G8R8A8_TYPELESS | B8G8R8A8_SRGB => Some(4),
        A8_UNORM | R8_UNORM => Some(1),
        _ => None,
    }
}
/// Steht Blau im niedrigsten Byte?
pub fn is_bgr(format: u32) -> bool {
    matches!(format, B8G8R8A8_UNORM | B8G8R8X8_UNORM | B8G8R8A8_TYPELESS | B8G8R8A8_SRGB)
}

/// Größte Kantenlänge (D3D10_REQ_TEXTURE2D_U_OR_V_DIMENSION)
pub const MAX_SIDE: u32 = 8192;

/// Gemeinsamer Bildspeicher; die Zeilen liegen ohne Lücken untereinander.
///
/// Das Programm bekommt über Map seine Adresse, deshalb wandert er nie, und Zugriffe sind wie unter
/// Windows nicht gegeneinander gesichert.
pub struct Surface {
    pub w: u32,
    pub h: u32,
    pub format: u32,
    pub pitch: usize,
    bits: *mut u32,
    words: usize,
    dc: Mutex<Option<Link>>,
}
// SAFETY: Der Speicher lebt so lange wie die Fläche; die Reihenfolge der Zugriffe ordnet das Programm.
unsafe impl Send for Surface {}
unsafe impl Sync for Surface {}

/// Gerätekontext auf eine Kopie des Bildes, gültig bis ReleaseDC
struct Link {
    hdc: usize,
    bitmap: usize,
    old: usize,
    bits: *mut u32,
}

impl Surface {
    /// Leere (durchsichtig schwarze) Fläche; `None` bei fremdem Format oder unsinniger Größe
    pub fn new(w: u32, h: u32, format: u32) -> Option<Surface> {
        if w > MAX_SIDE || h > MAX_SIDE {
            return None;
        }
        Surface::unbounded(w, h, format)
    }
    /// Ohne die Obergrenze von Direct3D, für Bilder von WIC
    pub fn unbounded(w: u32, h: u32, format: u32) -> Option<Surface> {
        let pitch = (w as usize * pixel_bytes(format)?).next_multiple_of(4);
        // Höchstens 2 GiB, damit auch 32-Bit-Programme jede Zeile erreichen
        if w == 0 || h == 0 || pitch.checked_mul(h as usize)? > i32::MAX as usize {
            return None;
        }
        let words = pitch / 4 * h as usize;
        let bits = Box::into_raw(vec![0u32; words].into_boxed_slice()) as *mut u32;
        Some(Surface { w, h, format, pitch, bits, words, dc: Mutex::new(None) })
    }
    pub fn ptr(&self) -> *mut u8 {
        self.bits as *mut u8
    }
    /// Alle Pixel; bei Formaten mit einem Byte stehen vier davon in einem Wort.
    #[allow(clippy::mut_from_ref)] // gemeinsamer Bildspeicher, siehe Typ
    pub fn words(&self) -> &mut [u32] {
        // SAFETY: eigener Speicher dieser Länge
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.words) }
    }
    #[allow(clippy::mut_from_ref)]
    pub fn bytes(&self) -> &mut [u8] {
        // SAFETY: wie `words`
        unsafe { std::slice::from_raw_parts_mut(self.ptr(), self.words * 4) }
    }
    pub fn pixel(&self) -> usize {
        pixel_bytes(self.format).unwrap_or(4)
    }

    /// Rechteck aus fremdem Speicher übernehmen; `rect` liegt innerhalb der Fläche.
    pub unsafe fn write(&self, rect: [u32; 4], src: *const u8, pitch: usize) {
        let [l, t, r, b] = rect.map(|v| v as usize);
        let px = self.pixel();
        for y in t..b {
            let to = self.ptr().add(y * self.pitch + l * px);
            std::ptr::copy(src.add((y - t) * pitch), to, (r - l) * px);
        }
    }
    /// Rechteck einer Fläche gleicher Pixelgröße nach (x, y) kopieren, auf beide Flächen beschnitten
    pub fn copy(&self, x: u32, y: u32, from: &Surface, rect: Option<[u32; 4]>) -> bool {
        if from.pixel() != self.pixel() || is_bgr(from.format) != is_bgr(self.format) {
            return false;
        }
        let [l, t, r, b] = rect.unwrap_or([0, 0, from.w, from.h]);
        let (r, b) = (r.min(from.w), b.min(from.h));
        if l >= r || t >= b || x >= self.w || y >= self.h {
            return true;
        }
        let (w, h) = ((r - l).min(self.w - x), (b - t).min(self.h - y));
        let px = self.pixel();
        // SAFETY: Beide Rechtecke sind auf ihre Flächen beschnitten; `copy` erlaubt dieselbe Fläche.
        unsafe {
            for i in 0..h {
                // Bei Überlappung innerhalb einer Fläche nach unten: von unten nach oben kopieren
                let i = if std::ptr::eq(self, from) && y > t { h - 1 - i } else { i } as usize;
                let src = from.ptr().add((t as usize + i) * from.pitch + l as usize * px);
                let dst = self.ptr().add((y as usize + i) * self.pitch + x as usize * px);
                std::ptr::copy(src, dst, w as usize * px);
            }
        }
        true
    }

    /// Gerätekontext auf das Bild. Er arbeitet auf einer Kopie, die `release_dc` zurückschreibt.
    pub fn get_dc(&self, discard: bool) -> Option<usize> {
        let mut link = self.dc.lock().unwrap();
        if link.is_some() || !is_bgr(self.format) {
            return None;
        }
        let new = Link::new(self.w, self.h)?;
        // SAFETY: Beide Speicher haben w × h Pixel zu je vier Byte.
        unsafe {
            if !discard {
                std::ptr::copy_nonoverlapping(self.bits, new.bits, self.words);
            }
        }
        let hdc = new.hdc;
        *link = Some(new);
        Some(hdc)
    }
    pub fn release_dc(&self) -> bool {
        let Some(link) = self.dc.lock().unwrap().take() else { return false };
        // SAFETY: siehe get_dc
        unsafe { std::ptr::copy_nonoverlapping(link.bits, self.bits, self.words) };
        true
    }

    /// Ausschnitt des Bildes in einen Gerätekontext kopieren (Deckkraft bleibt unbeachtet)
    pub fn blit(&self, hdc: usize, to: (i32, i32), size: (u32, u32)) {
        if !is_bgr(self.format) {
            return;
        }
        let (w, h) = (size.0.min(self.w) as i32, size.1.min(self.h) as i32);
        let head = header(self.w, self.h);
        // SAFETY: Kopfdaten und Bild passen zusammen
        unsafe {
            gdi32::SetDIBitsToDevice(hdc, to.0, to.1, w as u32, h as u32, 0, 0, 0, self.h, self.ptr(), head.as_ptr() as *const u8, 0);
        }
    }
    /// Bild in den Inhalt eines Fensters kopieren
    pub fn show(&self, hwnd: usize) {
        let hdc = gdi32::GetDC(hwnd);
        if hdc != 0 {
            self.blit(hdc, (0, 0), (self.w, self.h));
            gdi32::ReleaseDC(hwnd, hdc);
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: genau so in `new` angelegt
        unsafe { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(self.bits, self.words))) };
    }
}

/// BITMAPINFOHEADER: 32 Bit je Pixel, oberste Zeile zuerst
fn header(w: u32, h: u32) -> [u32; 10] {
    [40, w, (h as i32).wrapping_neg() as u32, 1 | 32 << 16, 0, w * h * 4, 0, 0, 0, 0]
}
impl Link {
    fn new(w: u32, h: u32) -> Option<Link> {
        let hdc = gdi32::CreateCompatibleDC(0);
        let head = header(w, h);
        // Halde statt Stapel: 32-Bit-Programme bekommen eine 4 Byte breite Adresse
        let mut bits = [0u8; 8];
        // SAFETY: gültige Kopfdaten und Ausgabeplatz
        let bitmap = unsafe { gdi32::CreateDIBSection(hdc, head.as_ptr() as *const u8, 0, bits.as_mut_ptr() as *mut _, 0, 0) };
        // SAFETY: Platz für einen Zeiger
        let bits = unsafe { crate::wow::get_ptr(bits.as_ptr()) } as *mut u32;
        if bitmap == 0 || bits.is_null() {
            gdi32::DeleteDC(hdc);
            return None;
        }
        let old = gdi32::SelectObject(hdc, bitmap);
        Some(Link { hdc, bitmap, old, bits })
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        gdi32::SelectObject(self.hdc, self.old);
        gdi32::DeleteObject(self.bitmap);
        gdi32::DeleteDC(self.hdc);
    }
}
