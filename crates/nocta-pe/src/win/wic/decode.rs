//! Bilddateien lesen: PNG, JPEG, GIF und BMP.
//!
//! Quellen: W3C „Portable Network Graphics“, Microsoft-Dokumentation „BITMAPINFOHEADER“ und „Native
//! Codecs“ (Formate, die Windows für welche Datei meldet). Das Entpacken übernehmen die Pakete png,
//! zune-jpeg und gif.

use super::pixel::{Image, BGR, BGR24, BGRA, GRAY};

/// Art der Datei, in der Reihenfolge von [`super::CONTAINERS`]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Bmp,
}
/// Die ersten Byte entscheiden, nicht der Dateiname.
pub fn kind(d: &[u8]) -> Option<Kind> {
    if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else if d.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Kind::Jpeg)
    } else if d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a") {
        Some(Kind::Gif)
    } else if d.starts_with(b"BM") {
        Some(Kind::Bmp)
    } else {
        None
    }
}
/// Alle Bilder der Datei; `None`: beschädigt oder eine Spielart, die hier fehlt
pub fn frames(d: &[u8]) -> Option<Vec<Image>> {
    match kind(d)? {
        Kind::Png => png(d).map(|i| vec![i]),
        Kind::Jpeg => jpeg(d).map(|i| vec![i]),
        Kind::Gif => gif(d),
        Kind::Bmp => bmp(d).map(|i| vec![i]),
    }
}
/// Punkte mit Rot zuerst in ein Format mit Blau zuerst übernehmen
fn swapped(w: u32, h: u32, format: usize, src: &[u8]) -> Option<Image> {
    let i = Image::new(w, h, format)?;
    let n = i.bytes();
    let rows = src.chunks_exact(w as usize * n);
    if rows.len() < h as usize {
        return None;
    }
    for (y, row) in (0..h).zip(rows) {
        for (d, s) in i.row_mut(y).chunks_exact_mut(n).zip(row.chunks_exact(n)) {
            d.copy_from_slice(s);
            if n >= 3 {
                d.swap(0, 2);
            }
        }
    }
    Some(i)
}
fn png(d: &[u8]) -> Option<Image> {
    let mut dec = png::Decoder::new(d);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h, b) = (info.width, info.height, &buf[..info.buffer_size()]);
    let mut i = match info.color_type {
        png::ColorType::Rgba => swapped(w, h, BGRA, b)?,
        png::ColorType::Rgb => swapped(w, h, BGR24, b)?,
        png::ColorType::Grayscale => swapped(w, h, GRAY, b)?,
        png::ColorType::GrayscaleAlpha => {
            let wide: Vec<u8> = b.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect();
            swapped(w, h, BGRA, &wide)?
        }
        png::ColorType::Indexed => return None, // EXPAND löst Paletten auf
    };
    if let Some(p) = r.info().pixel_dims.filter(|p| p.unit == png::Unit::Meter) {
        i.dpi = (p.xppu as f64 * 0.0254, p.yppu as f64 * 0.0254);
    }
    Some(i)
}
fn jpeg(d: &[u8]) -> Option<Image> {
    use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    let mut dec = zune_jpeg::JpegDecoder::new(d);
    dec.decode_headers().ok()?;
    // Graustufen bleiben welche, alles andere kommt als Rot, Grün, Blau.
    let gray = dec.get_input_colorspace() == Some(ColorSpace::Luma);
    let (space, format) = if gray { (ColorSpace::Luma, GRAY) } else { (ColorSpace::RGB, BGR24) };
    dec.set_options(DecoderOptions::default().jpeg_set_out_colorspace(space));
    let b = dec.decode().ok()?;
    let info = dec.info()?;
    let mut i = swapped(info.width as u32, info.height as u32, format, &b)?;
    if let Some(dpi) = jfif_dpi(d) {
        i.dpi = dpi;
    }
    Some(i)
}
/// Auflösung aus dem JFIF-Kopf: Einheit 1 Punkte je Zoll, 2 je Zentimeter
fn jfif_dpi(d: &[u8]) -> Option<(f64, f64)> {
    let head = d.get(..18).filter(|h| h[2..4] == [0xFF, 0xE0] && &h[6..11] == b"JFIF\0")?;
    let v = |at: usize| u16::from_be_bytes([head[at], head[at + 1]]) as f64;
    let k = match head[13] {
        1 => 1.0,
        2 => 2.54,
        _ => return None,
    };
    (v(14) > 0.0 && v(16) > 0.0).then(|| (v(14) * k, v(16) * k))
}
/// Jedes Einzelbild in seiner eigenen Größe, wie Windows es liefert
fn gif(d: &[u8]) -> Option<Vec<Image>> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut dec = options.read_info(d).ok()?;
    let mut out = Vec::new();
    while let Some(f) = dec.read_next_frame().ok()? {
        out.push(swapped(f.width as u32, f.height as u32, BGRA, &f.buffer)?);
    }
    (!out.is_empty()).then_some(out)
}
/// Ohne Verdichtung, mit 1, 4, 8, 24 oder 32 Bit je Punkt
fn bmp(d: &[u8]) -> Option<Image> {
    let u32_at = |at: usize| d.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (start, head) = (u32_at(10)? as usize, u32_at(14)? as usize);
    if head < 40 {
        return None;
    }
    let (w, h) = (u32_at(18)? as i32, u32_at(22)? as i32);
    let (bits, packed, colors) = (u32_at(28)? & 0xFFFF, u32_at(30)?, u32_at(46)? as usize);
    if w <= 0 || h == 0 || h == i32::MIN || !(packed == 0 || (packed == 3 && bits == 32)) {
        return None;
    }
    // BI_BITFIELDS nur in der üblichen Anordnung Blau, Grün, Rot
    if packed == 3 && (u32_at(54)?, u32_at(58)?, u32_at(62)?) != (0x00FF_0000, 0xFF00, 0xFF) {
        return None;
    }
    let format = if bits == 32 { BGR } else { BGR24 };
    let mut i = Image::new(w as u32, h.unsigned_abs(), format)?;
    let stride = (w as usize * bits as usize).div_ceil(32) * 4;
    let palette = 14 + head;
    let count = if colors == 0 { 1usize << bits.min(8) } else { colors };
    for y in 0..i.h {
        let line = if h > 0 { i.h - 1 - y } else { y } as usize;
        let row = d.get(start.checked_add(line * stride)?..)?.get(..stride)?;
        let to = i.row_mut(y);
        match bits {
            24 | 32 => to.copy_from_slice(&row[..to.len()]),
            1 | 4 | 8 => {
                for (x, p) in to.chunks_exact_mut(3).enumerate() {
                    let at = x * bits as usize;
                    let index = (row[at / 8] >> (8 - bits as usize - at % 8)) as usize & ((1 << bits) - 1);
                    if index < count {
                        p.copy_from_slice(d.get(palette + index * 4..)?.get(..3)?);
                    }
                }
            }
            _ => return None,
        }
    }
    let per_metre = (u32_at(38)?, u32_at(42)?);
    if per_metre.0 > 0 && per_metre.1 > 0 {
        i.dpi = (per_metre.0 as f64 * 0.0254, per_metre.1 as f64 * 0.0254);
    }
    Some(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn png_and_bmp() {
        let mut d = Vec::new();
        {
            let mut e = png::Encoder::new(&mut d, 2, 1);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.set_pixel_dims(Some(png::PixelDimensions { xppu: 5906, yppu: 5906, unit: png::Unit::Meter }));
            e.write_header().unwrap().write_image_data(&[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        }
        let f = frames(&d).unwrap();
        assert_eq!((f.len(), f[0].format, f[0].row(0)), (1, BGRA, &[3u8, 2, 1, 4, 7, 6, 5, 8][..]));
        assert!((f[0].dpi.0 - 150.0).abs() < 0.1);
        assert!(frames(&d[..40]).is_none());

        // Zwei Farben, zwei Zeilen, unterste zuerst
        let mut b = vec![b'B', b'M'];
        b.extend([0u32, 0, 62].iter().flat_map(|v| v.to_le_bytes()));
        b.extend([40u32, 3, 2, 1 | 1 << 16, 0, 0, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        b.extend([10, 20, 30, 0, 40, 50, 60, 0]);
        b.extend([0b1010_0000, 0, 0, 0, 0b0100_0000, 0, 0, 0]);
        let i = &frames(&b).unwrap()[0];
        assert_eq!((i.w, i.h, i.row(0)), (3, 2, &[10u8, 20, 30, 40, 50, 60, 10, 20, 30][..]));
        assert_eq!(&i.row(1)[..3], &[40, 50, 60]);
    }
}
