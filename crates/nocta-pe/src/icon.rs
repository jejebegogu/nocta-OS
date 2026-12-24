//! Programmsymbole aus EXE-Dateien (Ressourcen RT_GROUP_ICON/RT_ICON) als PNG.
//!
//! Quellen: PE/COFF-Spezifikation (Ressourcenverzeichnis), Microsoft-Dokumentation zu
//! Symbolressourcen (GRPICONDIR/GRPICONDIRENTRY) und BITMAPINFOHEADER. Symbole liegen entweder
//! als PNG (große Symbole ab Vista) oder als DIB mit doppelter Höhe (Farb- und UND-Maske) vor.

use crate::pe::PeFile;

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Ressourcen-Leser über die Datei (nicht das geladene Abbild).
struct Res<'a> {
    pe: &'a PeFile<'a>,
    base: usize,
}

impl Res<'_> {
    /// Einträge eines Verzeichnisses: (Kennung oder None für Namen, Offset-Wert)
    fn entries(&self, dir: usize) -> Vec<(Option<u32>, u32)> {
        let d = self.pe.data;
        let o = self.base + dir;
        let (Some(named), Some(ids)) = (u16_at(d, o + 12), u16_at(d, o + 14)) else { return Vec::new() };
        (0..named as usize + ids as usize)
            .filter_map(|i| {
                let e = o + 16 + i * 8;
                let name = u32_at(d, e)?;
                let off = u32_at(d, e + 4)?;
                Some(((name & 0x8000_0000 == 0).then_some(name), off))
            })
            .collect()
    }
    /// Erstes Blatt unterhalb eines Eintrags (Name → Sprache → Daten).
    fn first_data(&self, mut off: u32) -> Option<&[u8]> {
        while off & 0x8000_0000 != 0 {
            off = self.entries((off & 0x7FFF_FFFF) as usize).first()?.1;
        }
        let d = self.pe.data;
        let e = self.base + off as usize;
        let rva = u32_at(d, e)?;
        let size = u32_at(d, e + 4)? as usize;
        let start = self.pe.rva_to_offset(rva)?;
        d.get(start..start + size)
    }
    fn of_type(&self, typ: u32) -> Vec<(Option<u32>, u32)> {
        let Some(&(_, off)) = self.entries(0).iter().find(|(id, _)| *id == Some(typ)) else { return Vec::new() };
        if off & 0x8000_0000 == 0 {
            return Vec::new();
        }
        self.entries((off & 0x7FFF_FFFF) as usize)
    }
}

/// Ressourcenverzeichnis einer EXE, wenn sie eins hat
fn resources<'a>(pe: &'a PeFile<'a>) -> Option<Res<'a>> {
    let dir = pe.dir(2);
    let base = (dir.rva != 0).then(|| pe.rva_to_offset(dir.rva)).flatten()?;
    Some(Res { pe, base })
}

fn manifest_of(pe: &PeFile) -> Option<String> {
    const RT_MANIFEST: u32 = 24;
    let res = resources(pe)?;
    let xml = res.first_data(res.of_type(RT_MANIFEST).first()?.1)?;
    Some(String::from_utf8_lossy(xml).into_owned())
}
/// Manifest (RT_MANIFEST) einer EXE
pub fn manifest(exe: &[u8]) -> Option<String> {
    manifest_of(&PeFile::parse(exe).ok()?)
}

/// Ressource mit eigenem Typnamen („DATA“) und Kennung, erste Sprache
pub fn named_resource<'a>(pe: &PeFile<'a>, typ: &str, id: u32) -> Option<&'a [u8]> {
    let res = resources(pe)?;
    let d = pe.data;
    let count = u16_at(d, res.base + 12)? as usize;
    let sub = (0..count).find_map(|i| {
        let e = res.base + 16 + 8 * i;
        let at = res.base + (u32_at(d, e)? & 0x7FFF_FFFF) as usize;
        let len = u16_at(d, at)? as usize;
        let name: Vec<u16> = (0..len).filter_map(|k| u16_at(d, at + 2 + 2 * k)).collect();
        String::from_utf16_lossy(&name).eq_ignore_ascii_case(typ).then(|| u32_at(d, e + 4)).flatten()
    })?;
    let list = if sub & 0x8000_0000 != 0 { res.entries((sub & 0x7FFF_FFFF) as usize) } else { return None };
    let found = res.first_data(list.iter().find(|e| e.0 == Some(id))?.1)?;
    let start = found.as_ptr() as usize - d.as_ptr() as usize;
    d.get(start..start + found.len())
}

/// Verlangt das Manifest der EXE (RT_MANIFEST) Administratorrechte, wo der Benutzer sie hat?
pub fn wants_admin(pe: &PeFile) -> bool {
    let Some(xml) = manifest_of(pe) else { return false };
    let Some(level) = xml.split_once("requestedExecutionLevel").and_then(|(_, r)| r.split_once('>')).map(|r| r.0) else { return false };
    level.contains("requireAdministrator") || level.contains("highestAvailable")
}

/// Größtes Symbol der ersten Symbolgruppe einer EXE als PNG (RGBA).
pub fn exe_icon_png(exe: &[u8]) -> Option<Vec<u8>> {
    let pe = PeFile::parse(exe).ok()?;
    let dir = pe.dir(2);
    if dir.rva == 0 {
        return None;
    }
    let res = Res { base: pe.rva_to_offset(dir.rva)?, pe: &pe };
    let group = res.first_data(res.of_type(RT_GROUP_ICON).first()?.1)?;
    // GRPICONDIR: reserviert, Typ (1), Anzahl; Einträge zu 14 Bytes
    let count = u16_at(group, 4)? as usize;
    let best = (0..count)
        .filter_map(|i| {
            let e = 6 + i * 14;
            let w = *group.get(e)? as u32;
            let bits = u16_at(group, e + 6)?;
            let id = u16_at(group, e + 12)? as u32;
            Some((if w == 0 { 256 } else { w }, bits, id))
        })
        .max_by_key(|&(w, bits, _)| (w, bits))?;
    let icons = res.of_type(RT_ICON);
    let &(_, off) = icons.iter().find(|(id, _)| *id == Some(best.2))?;
    let data = res.first_data(off)?;
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(data.to_vec());
    }
    let (w, h, rgba) = decode_icon_dib(data)?;
    encode_png(w, h, &rgba)
}

/// DIB eines Symbols (Höhe doppelt: Farbe + UND-Maske) → RGBA von oben nach unten.
pub fn decode_icon_dib(d: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let hs = u32_at(d, 0)? as usize;
    if hs < 40 {
        return None;
    }
    let w = u32_at(d, 4)? as i32;
    let h = (u32_at(d, 8)? as i32) / 2;
    let bpp = u16_at(d, 14)?;
    if w <= 0 || h <= 0 || w > 1024 || h > 1024 {
        return None;
    }
    // Farbteil mit halber Höhe über den gemeinsamen DIB-Dekoder
    let mut head = d.to_vec();
    head[8..12].copy_from_slice(&h.to_le_bytes());
    let (_, _, px) = crate::win::gdi32::decode_dib(&head)?;
    let used = u32_at(d, 32)? as usize;
    let pal = if bpp <= 8 {
        if used > 0 {
            used
        } else {
            1 << bpp
        }
    } else {
        0
    };
    let pixels = hs + pal * 4;
    let stride = ((w as usize * bpp as usize).div_ceil(8) + 3) & !3;
    let mask_off = pixels + stride * h as usize;
    let mask_stride = (w as usize).div_ceil(32) * 4;
    let mut alpha = vec![255u8; (w * h) as usize];
    let mut has_alpha = false;
    if bpp == 32 {
        for y in 0..h as usize {
            let row = pixels + (h as usize - 1 - y) * stride;
            for x in 0..w as usize {
                let a = *d.get(row + 4 * x + 3)?;
                alpha[y * w as usize + x] = a;
                has_alpha |= a != 0;
            }
        }
    }
    if !has_alpha {
        // UND-Maske: gesetztes Bit = durchsichtig
        for y in 0..h as usize {
            let row = mask_off + (h as usize - 1 - y) * mask_stride;
            for x in 0..w as usize {
                let bit = d.get(row + x / 8).map_or(0, |b| (b >> (7 - x % 8)) & 1);
                alpha[y * w as usize + x] = if bit == 1 { 0 } else { 255 };
            }
        }
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for (i, c) in px.iter().enumerate() {
        rgba.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, *c as u8, alpha[i]]);
    }
    Some((w as u32, h as u32, rgba))
}

pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut wr = e.write_header().ok()?;
        wr.write_image_data(rgba).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_dib_with_and_mask() {
        // 2×2, 24 Bit: Farbe (2 Zeilen à 8 Bytes), dann UND-Maske (2 Zeilen à 4 Bytes)
        let mut d = vec![0u8; 40];
        d[0] = 40;
        d[4] = 2;
        d[8] = 4; // doppelte Höhe
        d[12] = 1;
        d[14] = 24;
        d.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]); // unten: Rot, Grün
        d.extend_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0]); // oben: Blau, Weiß
        d.extend_from_slice(&[0b0100_0000, 0, 0, 0]); // unten: rechts durchsichtig
        d.extend_from_slice(&[0, 0, 0, 0]);
        let (w, h, rgba) = decode_icon_dib(&d).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(&rgba[0..4], &[0, 0, 255, 255]); // oben links blau
        assert_eq!(&rgba[8..12], &[255, 0, 0, 255]); // unten links rot
        assert_eq!(rgba[15], 0); // unten rechts durchsichtig
        assert!(encode_png(w, h, &rgba).unwrap().starts_with(b"\x89PNG"));
    }
}
