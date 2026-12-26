//! Punktformate von WIC, Bilder im Speicher und das Umrechnen dazwischen.
//!
//! Quellen: Microsoft-Dokumentation „Native Pixel Formats Overview“, „IWICFormatConverter“.

use crate::win::gfx::com::{guid, Iid};
use crate::win::gfx::surface::{self, Surface};
use std::sync::Arc;

/// Aufbau eines Punkts
#[derive(Clone, Copy, PartialEq, Debug)]
enum Layout {
    Gray,
    Alpha,
    /// Byte je Punkt, Blau zuerst?, Deckkraft
    Color(u8, bool, Opacity),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Opacity {
    None,
    Straight,
    Premultiplied,
}
pub struct Format {
    pub id: Iid,
    pub name: &'static str,
    layout: Layout,
}
/// Alle Punktformate, die diese Umsetzung kennt
pub static FORMATS: [Format; 10] = {
    use Opacity::*;
    const fn wic(last: u64) -> Iid {
        guid(0x6fdd_c324, 0x4e03, 0x4bfe, 0xb185_3d77_768d_c900 | last)
    }
    const fn f(id: Iid, name: &'static str, layout: Layout) -> Format {
        Format { id, name, layout }
    }
    [
        f(wic(0x10), "32bpp PBGRA", Layout::Color(4, true, Premultiplied)),
        f(wic(0x0F), "32bpp BGRA", Layout::Color(4, true, Straight)),
        f(wic(0x0E), "32bpp BGR", Layout::Color(4, true, None)),
        f(guid(0x3cc4_a650, 0xa527, 0x4d37, 0xa916_3142_c7eb_edba), "32bpp PRGBA", Layout::Color(4, false, Premultiplied)),
        f(guid(0xf5c7_ad2d, 0x6a8d, 0x43dd, 0xa7a8_a299_3526_1ae9), "32bpp RGBA", Layout::Color(4, false, Straight)),
        f(guid(0xd98c_6b95, 0x3efe, 0x47d6, 0xbb25_eb17_48ab_0cf1), "32bpp RGB", Layout::Color(4, false, None)),
        f(wic(0x0C), "24bpp BGR", Layout::Color(3, true, None)),
        f(wic(0x0D), "24bpp RGB", Layout::Color(3, false, None)),
        f(wic(0x08), "8bpp Gray", Layout::Gray),
        f(guid(0xe6cd_0116, 0xeeba, 0x4161, 0xaa85_27dd_9fb3_a895), "8bpp Alpha", Layout::Alpha),
    ]
};
pub const PBGRA: usize = 0;
pub const BGRA: usize = 1;
pub const BGR: usize = 2;
pub const BGR24: usize = 6;
pub const GRAY: usize = 8;

pub fn find(id: &Iid) -> Option<usize> {
    FORMATS.iter().position(|f| f.id == *id)
}
impl Format {
    pub fn bytes(&self) -> usize {
        match self.layout {
            Layout::Color(n, ..) => n as usize,
            _ => 1,
        }
    }
    pub fn channels(&self) -> u32 {
        match self.layout {
            Layout::Color(_, _, Opacity::None) => 3,
            Layout::Color(..) => 4,
            _ => 1,
        }
    }
    pub fn has_alpha(&self) -> bool {
        !matches!(self.layout, Layout::Gray | Layout::Color(_, _, Opacity::None))
    }
    /// Passendes Format von DXGI und D2D1_ALPHA_MODE, falls Direct2D es lesen kann
    pub fn dxgi(&self) -> Option<(u32, u32)> {
        match self.layout {
            Layout::Color(4, true, Opacity::Premultiplied) => Some((surface::B8G8R8A8_UNORM, 1)),
            Layout::Color(4, true, Opacity::None) => Some((surface::B8G8R8X8_UNORM, 3)),
            Layout::Color(4, false, Opacity::Premultiplied) => Some((surface::R8G8B8A8_UNORM, 1)),
            Layout::Alpha => Some((surface::A8_UNORM, 1)),
            _ => None,
        }
    }
    /// Rot, Grün, Blau, Deckkraft; nicht vorverrechnet, außer das Format ist es selbst
    fn get(&self, p: &[u8]) -> [u8; 4] {
        match self.layout {
            Layout::Gray => [p[0], p[0], p[0], 255],
            Layout::Alpha => [0, 0, 0, p[0]],
            Layout::Color(_, bgr, o) => {
                let a = if o == Opacity::None { 255 } else { p[3] };
                if bgr {
                    [p[2], p[1], p[0], a]
                } else {
                    [p[0], p[1], p[2], a]
                }
            }
        }
    }
    fn put(&self, p: &mut [u8], [r, g, b, a]: [u8; 4]) {
        match self.layout {
            // Gewichte nach ITU-R BT.601
            Layout::Gray => p[0] = ((r as u32 * 299 + g as u32 * 587 + b as u32 * 114 + 500) / 1000) as u8,
            Layout::Alpha => p[0] = a,
            Layout::Color(n, bgr, _) => {
                let c = if bgr { [b, g, r, a] } else { [r, g, b, a] };
                p[..n as usize].copy_from_slice(&c[..n as usize]);
            }
        }
    }
    fn premultiplied(&self) -> bool {
        matches!(self.layout, Layout::Alpha | Layout::Color(_, _, Opacity::Premultiplied))
    }
}

/// Bild im Speicher. Die Punkte liegen in einer [`Surface`], damit Direct2D hineinmalen kann; bei
/// 24 Bit je Punkt zählt sie drei schmale Punkte für einen.
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub format: usize,
    pub dpi: (f64, f64),
    pub surface: Arc<Surface>,
}
impl Image {
    pub fn new(w: u32, h: u32, format: usize) -> Option<Image> {
        let f = &FORMATS[format];
        let (id, wide) = match (f.dxgi(), f.bytes()) {
            (Some((id, _)), _) => (id, w),
            (None, 4) => (surface::B8G8R8A8_UNORM, w),
            (None, n) => (surface::R8_UNORM, w.checked_mul(n as u32)?),
        };
        Some(Image { w, h, format, dpi: (96.0, 96.0), surface: Arc::new(Surface::unbounded(wide, h, id)?) })
    }
    pub fn bytes(&self) -> usize {
        FORMATS[self.format].bytes()
    }
    pub fn row(&self, y: u32) -> &[u8] {
        &self.surface.bytes()[y as usize * self.surface.pitch..][..self.w as usize * self.bytes()]
    }
    #[allow(clippy::mut_from_ref)] // gemeinsamer Bildspeicher, siehe Surface
    pub fn row_mut(&self, y: u32) -> &mut [u8] {
        &mut self.surface.bytes()[y as usize * self.surface.pitch..][..self.w as usize * self.bytes()]
    }
    /// Zeilen aus dem Speicher des Programms übernehmen
    pub unsafe fn fill(&self, src: *const u8, pitch: usize) {
        for y in 0..self.h {
            let row = self.row_mut(y);
            std::ptr::copy_nonoverlapping(src.add(y as usize * pitch), row.as_mut_ptr(), row.len());
        }
    }
    pub fn convert(&self, format: usize) -> Option<Image> {
        let mut out = Image::new(self.w, self.h, format)?;
        out.dpi = self.dpi;
        let (from, to) = (&FORMATS[self.format], &FORMATS[format]);
        for y in 0..self.h {
            if format == self.format {
                out.row_mut(y).copy_from_slice(self.row(y));
                continue;
            }
            for (s, d) in self.row(y).chunks_exact(from.bytes()).zip(out.row_mut(y).chunks_exact_mut(to.bytes())) {
                let mut c = from.get(s);
                let a = c[3] as u32;
                if to.premultiplied() && !from.premultiplied() {
                    for v in &mut c[..3] {
                        *v = ((*v as u32 * a + 127) / 255) as u8;
                    }
                } else if from.premultiplied() && !to.premultiplied() && a != 0 {
                    for v in &mut c[..3] {
                        *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
                to.put(d, c);
            }
        }
        Some(out)
    }
    /// Ausschnitt; er muss im Bild liegen
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Option<Image> {
        if x.checked_add(w)? > self.w || y.checked_add(h)? > self.h {
            return None;
        }
        let mut out = Image::new(w, h, self.format)?;
        out.dpi = self.dpi;
        let n = self.bytes();
        for i in 0..h {
            out.row_mut(i).copy_from_slice(&self.row(y + i)[x as usize * n..(x + w) as usize * n]);
        }
        Some(out)
    }
    /// WICBitmapTransformOptions: Vierteldrehungen im Uhrzeigersinn (0–3), dann waagerecht (8) und
    /// senkrecht (16) spiegeln
    pub fn turn(&self, options: u32) -> Option<Image> {
        let quarter = options & 3;
        let (w, h) = if quarter & 1 == 1 { (self.h, self.w) } else { (self.w, self.h) };
        let mut out = Image::new(w, h, self.format)?;
        out.dpi = self.dpi;
        let n = self.bytes();
        for y in 0..h {
            let row = out.row_mut(y);
            for x in 0..w {
                let u = if options & 8 != 0 { w - 1 - x } else { x };
                let v = if options & 16 != 0 { h - 1 - y } else { y };
                let (sx, sy) = match quarter {
                    0 => (u, v),
                    1 => (v, self.h - 1 - u),
                    2 => (self.w - 1 - u, self.h - 1 - v),
                    _ => (self.w - 1 - v, u),
                };
                let at = sx as usize * n;
                row[x as usize * n..][..n].copy_from_slice(&self.row(sy)[at..at + n]);
            }
        }
        Some(out)
    }
    /// WICBitmapInterpolationMode: NEAREST_NEIGHBOR 0, LINEAR 1, CUBIC 2, FANT 3
    pub fn resize(&self, w: u32, h: u32, mode: u32) -> Option<Image> {
        use crate::win::gfx::d2d::paint::{Blend, Canvas, Ink, Mask, Paint, Picture};
        use crate::win::gfx::d2d::path::Matrix;
        let small = self.convert(PBGRA)?;
        let mut out = Image::new(w, h, PBGRA)?;
        out.dpi = self.dpi;
        let area = [0.0, 0.0, self.w as f32, self.h as f32];
        let picture = Picture { surface: small.surface, opaque: false, area, extend: [0, 0], quality: mode };
        let inverse = Matrix::scale(self.w as f32 / w as f32, self.h as f32 / h as f32);
        let canvas = Canvas { surface: out.surface.clone(), origin: (0, 0) };
        canvas.draw(&Mask::full([0, 0, w as i32, h as i32]), &Paint { ink: Ink::Picture(picture), inverse, opacity: 1.0 }, Blend::Copy);
        out.convert(self.format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn image(format: usize, w: u32, bytes: &[u8]) -> Image {
        let i = Image::new(w, (bytes.len() / FORMATS[format].bytes()) as u32 / w, format).unwrap();
        // SAFETY: genau die Zeilen des Bildes
        unsafe { i.fill(bytes.as_ptr(), w as usize * i.bytes()) };
        i
    }
    #[test]
    fn conversions() {
        let i = image(BGRA, 1, &[0, 100, 200, 128]);
        assert_eq!(i.convert(PBGRA).unwrap().row(0), &[0, 50, 100, 128]);
        assert_eq!(i.convert(PBGRA).unwrap().convert(BGRA).unwrap().row(0), &[0, 100, 199, 128]);
        assert_eq!(image(BGR24, 1, &[1, 2, 3]).convert(4).unwrap().row(0), &[3, 2, 1, 255]);
        assert_eq!(image(BGR24, 1, &[255, 255, 255]).convert(GRAY).unwrap().row(0), &[255]);
    }
    #[test]
    fn geometry() {
        let i = image(GRAY, 3, &[1, 2, 3, 4, 5, 6]);
        assert_eq!(i.crop(1, 1, 2, 1).unwrap().row(0), &[5, 6]);
        assert!(i.crop(2, 0, 2, 1).is_none());
        let t = i.turn(1).unwrap();
        assert_eq!((t.w, t.h, t.row(0), t.row(2)), (2, 3, &[4u8, 1][..], &[6u8, 3][..]));
        assert_eq!(i.turn(3).unwrap().row(0), &[3, 6]);
        assert_eq!(i.turn(8).unwrap().row(0), &[3, 2, 1]);
        assert_eq!(i.turn(2).unwrap().row(0), &[6, 5, 4]);
        let s = image(GRAY, 4, &[0, 0, 200, 200, 0, 0, 200, 200]).resize(2, 1, 3).unwrap();
        assert_eq!(s.row(0), &[0, 200]);
    }
}
