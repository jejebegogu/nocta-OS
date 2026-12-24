//! Geräteunabhängige Bitmaps (DIB) in allen unkomprimierten Formaten: 1, 4 und 8 Bit mit
//! Farbtabelle, 16 Bit (5-5-5 oder BI_BITFIELDS), 24 und 32 Bit.
//!
//! gdi32 zeichnet intern nur in 0x00RRGGBB-Puffer. Eine DIB-Section mit anderem Format bekommt
//! deshalb einen solchen Schattenpuffer; das Programm sieht über `bits` seinen Speicher im
//! eigenen Format. Vor jedem Zeichnen in die bzw. Lesen aus der Bitmap wird der Programmspeicher
//! in den Schatten übertragen, danach zurück (Farbtabellen-Formate: nächstliegende Farbe).

use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub(crate) struct Fmt {
    pub w: i32,
    pub h: i32,
    pub bottom_up: bool,
    pub bpp: u16,
    pub stride: usize,
    pub colors: Vec<u32>,
    /// Rot-, Grün-, Blau-Maske (16/32 Bit)
    pub masks: [u32; 3],
}

const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;

impl Fmt {
    /// Liest BITMAPINFOHEADER (40 Byte oder größer) samt Farbtabelle/Masken.
    ///
    /// # Safety
    /// `bmi` zeigt auf ein vollständiges BITMAPINFO.
    pub unsafe fn parse(bmi: *const u8) -> Result<Fmt, String> {
        let rd32 = |o: usize| std::ptr::read_unaligned(bmi.add(o) as *const u32);
        let size = rd32(0) as usize;
        if size < 40 {
            return Err(format!("BITMAPINFO-Kopf mit {size} Byte (nur ab 40 Byte unterstützt)"));
        }
        let w = rd32(4) as i32;
        let h = rd32(8) as i32;
        let bpp = std::ptr::read_unaligned(bmi.add(14) as *const u16);
        let comp = rd32(16);
        let used = rd32(32) as usize;
        if w <= 0 || h == 0 || (w as i64 * h.unsigned_abs() as i64) > 1 << 28 {
            return Err(format!("ungültige Größe {w}×{h}"));
        }
        let masks = match (bpp, comp) {
            (16, BI_RGB) => [0x7C00, 0x03E0, 0x001F],
            (24 | 32, BI_RGB) => [0xFF0000, 0xFF00, 0xFF],
            (16 | 32, BI_BITFIELDS) => {
                // Masken folgen dem 40-Byte-Kopf, bei V4/V5-Köpfen stehen sie in ihm (gleiche Stelle)
                [rd32(40), rd32(44), rd32(48)]
            }
            (1 | 4 | 8, BI_RGB) => [0; 3],
            _ => return Err(format!("{bpp} Bit mit Kompression {comp}")),
        };
        let mut colors = Vec::new();
        if bpp <= 8 {
            let n = if used == 0 { 1usize << bpp } else { used.min(1 << bpp) };
            let tab = bmi.add(size);
            for i in 0..n {
                // RGBQUAD (B, G, R, 0) als Little-Endian-DWORD = 0x00RRGGBB
                colors.push(std::ptr::read_unaligned(tab.add(i * 4) as *const u32) & 0xFFFFFF);
            }
            colors.resize(1 << bpp, 0);
        }
        let stride = ((w as usize * bpp as usize).div_ceil(32)) * 4;
        Ok(Fmt { w, h: h.abs(), bottom_up: h > 0, bpp, stride, colors, masks })
    }

    pub fn size(&self) -> usize {
        self.stride * self.h as usize
    }

    fn from_mask(v: u32, m: u32) -> u32 {
        if m == 0 {
            return 0;
        }
        let shift = m.trailing_zeros();
        let bits = (m >> shift).count_ones();
        let x = (v & m) >> shift;
        let max = (1u64 << bits) - 1;
        ((x as u64 * 255 + max / 2) / max) as u32
    }
    fn to_mask(c: u32, m: u32) -> u32 {
        if m == 0 {
            return 0;
        }
        let shift = m.trailing_zeros();
        let bits = (m >> shift).count_ones();
        let max = (1u64 << bits) - 1;
        (((c as u64 * max + 127) / 255) as u32) << shift & m
    }

    /// Pixel (x, Speicherzeile) als 0x00RRGGBB.
    ///
    /// # Safety
    /// `bits` zeigt auf `self.size()` Byte.
    pub unsafe fn get(&self, bits: *const u8, x: i32, row: i32) -> u32 {
        let line = bits.add(row as usize * self.stride);
        let x = x as usize;
        match self.bpp {
            1 | 4 | 8 => {
                let b = self.bpp as usize;
                let byte = *line.add(x * b / 8);
                let shift = 8 - b - (x * b % 8);
                self.colors[((byte >> shift) as usize) & ((1 << b) - 1)]
            }
            16 => {
                let v = std::ptr::read_unaligned(line.add(x * 2) as *const u16) as u32;
                Self::from_mask(v, self.masks[0]) << 16 | Self::from_mask(v, self.masks[1]) << 8 | Self::from_mask(v, self.masks[2])
            }
            24 => {
                let p = line.add(x * 3);
                (*p.add(2) as u32) << 16 | (*p.add(1) as u32) << 8 | *p as u32
            }
            _ => {
                let v = std::ptr::read_unaligned(line.add(x * 4) as *const u32);
                if self.masks == [0xFF0000, 0xFF00, 0xFF] {
                    v & 0xFFFFFF
                } else {
                    Self::from_mask(v, self.masks[0]) << 16 | Self::from_mask(v, self.masks[1]) << 8 | Self::from_mask(v, self.masks[2])
                }
            }
        }
    }

    /// Nächstliegender Farbtabellen-Eintrag (quadratischer Abstand), mit Zwischenspeicher
    fn nearest(&self, c: u32, cache: &mut HashMap<u32, u8>) -> u8 {
        *cache.entry(c).or_insert_with(|| {
            let d = |p: u32| {
                let dr = ((p >> 16) & 0xFF) as i32 - ((c >> 16) & 0xFF) as i32;
                let dg = ((p >> 8) & 0xFF) as i32 - ((c >> 8) & 0xFF) as i32;
                let db = (p & 0xFF) as i32 - (c & 0xFF) as i32;
                dr * dr + dg * dg + db * db
            };
            self.colors.iter().enumerate().min_by_key(|(_, p)| d(**p)).map_or(0, |(i, _)| i as u8)
        })
    }

    /// Schreibt ein Pixel 0x00RRGGBB im Format der DIB.
    ///
    /// # Safety
    /// `bits` zeigt auf `self.size()` beschreibbare Byte.
    pub unsafe fn put(&self, bits: *mut u8, x: i32, row: i32, c: u32, cache: &mut HashMap<u32, u8>) {
        let line = bits.add(row as usize * self.stride);
        let x = x as usize;
        let c = c & 0xFFFFFF;
        match self.bpp {
            1 | 4 | 8 => {
                let b = self.bpp as usize;
                let idx = self.nearest(c, cache);
                let p = line.add(x * b / 8);
                let shift = 8 - b - (x * b % 8);
                let mask = (((1u16 << b) - 1) << shift) as u8;
                *p = (*p & !mask) | ((idx << shift) & mask);
            }
            16 => {
                let v = Self::to_mask(c >> 16 & 0xFF, self.masks[0])
                    | Self::to_mask(c >> 8 & 0xFF, self.masks[1])
                    | Self::to_mask(c & 0xFF, self.masks[2]);
                std::ptr::write_unaligned(line.add(x * 2) as *mut u16, v as u16);
            }
            24 => {
                let p = line.add(x * 3);
                *p = c as u8;
                *p.add(1) = (c >> 8) as u8;
                *p.add(2) = (c >> 16) as u8;
            }
            _ => {
                let v = Self::to_mask(c >> 16 & 0xFF, self.masks[0])
                    | Self::to_mask(c >> 8 & 0xFF, self.masks[1])
                    | Self::to_mask(c & 0xFF, self.masks[2]);
                std::ptr::write_unaligned(line.add(x * 4) as *mut u32, v);
            }
        }
    }
}

/// DIB-Sections mit Schattenpuffer: Bitmap-Handle → (Format, Programmspeicher)
static SECTIONS: Mutex<Option<HashMap<usize, (Fmt, usize)>>> = Mutex::new(None);

fn sections<R>(f: impl FnOnce(&mut HashMap<usize, (Fmt, usize)>) -> R) -> R {
    f(SECTIONS.lock().unwrap().get_or_insert_with(HashMap::new))
}

pub(crate) fn register(hbm: usize, fmt: Fmt, bits: usize) {
    sections(|s| s.insert(hbm, (fmt, bits)));
}
pub(crate) fn unregister(hbm: usize) {
    sections(|s| s.remove(&hbm));
}
pub(crate) fn info(hbm: usize) -> Option<(Fmt, usize)> {
    sections(|s| s.get(&hbm).cloned())
}
pub(crate) fn set_colors(hbm: usize, start: usize, cols: &[u32]) -> usize {
    sections(|s| {
        let Some((f, _)) = s.get_mut(&hbm) else { return 0 };
        let mut n = 0;
        for (i, c) in cols.iter().enumerate() {
            if let Some(e) = f.colors.get_mut(start + i) {
                *e = c & 0xFFFFFF;
                n += 1;
            }
        }
        n
    })
}

/// Programmspeicher → Schatten (gleiche Zeilenreihenfolge)
pub(crate) fn sync_in(hbm: usize, shadow: &mut [u32]) {
    let Some((f, bits)) = info(hbm) else { return };
    for row in 0..f.h {
        for x in 0..f.w {
            // SAFETY: bits ist der Programmspeicher dieser DIB-Section (f.size() Byte)
            shadow[(row * f.w + x) as usize] = unsafe { f.get(bits as *const u8, x, row) };
        }
    }
}
/// Schatten → Programmspeicher
pub(crate) fn sync_out(hbm: usize, shadow: &[u32]) {
    let Some((f, bits)) = info(hbm) else { return };
    let mut cache = HashMap::new();
    for row in 0..f.h {
        for x in 0..f.w {
            // SAFETY: wie oben, beschreibbar
            unsafe { f.put(bits as *mut u8, x, row, shadow[(row * f.w + x) as usize], &mut cache) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(w: i32, h: i32, bpp: u16, comp: u32, extra: &[u32]) -> Vec<u8> {
        let mut v = Vec::new();
        for x in [40u32, w as u32, h as u32] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&bpp.to_le_bytes());
        v.extend_from_slice(&comp.to_le_bytes());
        v.resize(40, 0);
        for e in extra {
            v.extend_from_slice(&e.to_le_bytes());
        }
        if bpp <= 8 {
            // biClrUsed 0 heißt: volle Farbtabelle. Sie muss auch dastehen, sonst liest `parse` dahinter
            v.resize(v.len().max(40 + (4 << bpp)), 0);
        }
        v
    }

    #[test]
    fn formate_hin_und_zurueck() {
        // 8 Bit mit 3 Farben
        let bmi = header(3, -2, 8, 0, &[0x0000FF, 0x00FF00, 0xFF0000]);
        // SAFETY: vollständiger Kopf mit Farbtabelle
        let f = unsafe { Fmt::parse(bmi.as_ptr()) }.unwrap();
        assert_eq!((f.stride, f.colors.len(), f.bottom_up), (4, 256, false));
        let mut bits = vec![0u8; f.size()];
        let mut cache = HashMap::new();
        // SAFETY: bits hat f.size() Byte
        unsafe {
            f.put(bits.as_mut_ptr(), 1, 0, 0xEE0010, &mut cache);
            assert_eq!(bits[1], 2);
            assert_eq!(f.get(bits.as_ptr(), 1, 0), 0xFF0000);
        }
        // 4 Bit: zwei Pixel je Byte, linkes im oberen Halbbyte
        let bmi = header(3, 1, 4, 0, &[0, 0xFFFFFF]);
        // SAFETY: wie oben
        let f = unsafe { Fmt::parse(bmi.as_ptr()) }.unwrap();
        let mut bits = vec![0u8; f.size()];
        // SAFETY: wie oben
        unsafe {
            f.put(bits.as_mut_ptr(), 0, 0, 0xFFFFFF, &mut cache);
            f.put(bits.as_mut_ptr(), 1, 0, 0x000000, &mut cache);
        }
        assert_eq!(bits[0], 0x10);
        // 16 Bit 5-6-5
        let bmi = header(1, 1, 16, 3, &[0xF800, 0x07E0, 0x001F]);
        // SAFETY: wie oben
        let f = unsafe { Fmt::parse(bmi.as_ptr()) }.unwrap();
        let mut bits = vec![0u8; f.size()];
        // SAFETY: wie oben
        unsafe {
            f.put(bits.as_mut_ptr(), 0, 0, 0xFF8000, &mut HashMap::new());
            assert_eq!(u16::from_le_bytes([bits[0], bits[1]]), 0xFC00);
            assert_eq!(f.get(bits.as_ptr(), 0, 0), 0xFF8200);
        }
    }
}
