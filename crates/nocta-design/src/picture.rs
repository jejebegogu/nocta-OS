//! Bilder für den Hintergrund: PNG lesen und schreiben, scharf skalieren.
//! Fremde Formate (JPEG, WebP) liest nur `nocta-ctl`, nie der Compositor: Ein Fehler in einem
//! Bildleser darf nicht die Sitzung beenden.

use std::path::Path;

/// Bild als B, G, R, A (deckend)
pub struct Picture {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

/// `out` zeilenweise auf die Prozessorkerne verteilt füllen: `f(zeile, pixel)`
pub(crate) fn rows(out: &mut [u8], stride: usize, f: impl Fn(usize, &mut [u8]) + Sync) {
    let total = out.len() / stride;
    // Einen Kern für alles andere freilassen; kleine Bilder ohne Threads
    let n = if out.len() < 1 << 18 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, 8)) };
    let block = total.div_ceil(n).max(1);
    std::thread::scope(|s| {
        for (i, chunk) in out.chunks_mut(block * stride).enumerate() {
            let f = &f;
            let mut run = move || chunk.chunks_exact_mut(stride).enumerate().for_each(|(y, row)| f(i * block + y, row));
            if n == 1 {
                run();
            } else {
                s.spawn(run);
            }
        }
    });
}

/// Selbst geschriebenes PNG (RGB oder RGBA, 8 Bit) lesen
pub fn read_png(path: &Path) -> Result<Picture, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let n = match info.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        c => return Err(format!("Farbart {c:?} nicht erwartet")),
    };
    let pixels = buf[..info.buffer_size()].chunks_exact(n).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
    Ok(Picture { width: info.width as i32, height: info.height as i32, pixels })
}

pub fn write_png(path: &Path, pic: &Picture) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), pic.width as u32, pic.height as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_compression(png::Compression::Fast);
    let rgb: Vec<u8> = pic.pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&rgb).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())
}

/// Gewichte je Zielpixel (Catmull-Rom; beim Verkleinern entsprechend breiter, gegen Flimmern)
fn weights(src: i32, start: f32, len: f32, dst: i32) -> Vec<(usize, Vec<f32>)> {
    let scale = len / dst as f32;
    let wide = scale.max(1.0);
    let cubic = |x: f32| {
        let x = x.abs();
        if x < 1.0 {
            (1.5 * x - 2.5) * x * x + 1.0
        } else if x < 2.0 {
            ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
        } else {
            0.0
        }
    };
    (0..dst)
        .map(|i| {
            let mid = start + (i as f32 + 0.5) * scale;
            let from = ((mid - 2.0 * wide).floor() as i32).clamp(0, src - 1);
            let to = ((mid + 2.0 * wide).ceil() as i32).clamp(from + 1, src);
            let mut w: Vec<f32> = (from..to).map(|s| cubic((s as f32 + 0.5 - mid) / wide)).collect();
            let sum: f32 = w.iter().sum();
            w.iter_mut().for_each(|v| *v /= sum);
            (from as usize, w)
        })
        .collect()
}

fn blend<'a>(w: &[f32], px: impl Iterator<Item = &'a [u8]>) -> [u8; 4] {
    let mut c = [0.5f32; 3];
    for (w, p) in w.iter().zip(px) {
        for i in 0..3 {
            c[i] += w * p[i] as f32;
        }
    }
    [c[0] as u8, c[1] as u8, c[2] as u8, 255]
}

/// Ausschnitt `crop` (x, y, Breite, Höhe in Bildpixeln) auf dw×dh bringen; liefert B, G, R, A
pub fn resample(pic: &Picture, crop: (f32, f32, f32, f32), dw: i32, dh: i32) -> Vec<u8> {
    let (cols, lines) = (weights(pic.width, crop.0, crop.2, dw), weights(pic.height, crop.1, crop.3, dh));
    let (sw, dw) = (pic.width as usize, dw as usize);
    // Erst waagerecht, nur die gebrauchten Zeilen
    let first = lines.iter().map(|(y, _)| *y).min().unwrap_or(0);
    let last = lines.iter().map(|(y, w)| y + w.len()).max().unwrap_or(1);
    let mut mid = vec![0u8; dw * (last - first) * 4];
    rows(&mut mid, dw * 4, |y, row| {
        let src = &pic.pixels[(first + y) * sw * 4..][..sw * 4];
        for (d, (x, w)) in row.chunks_exact_mut(4).zip(&cols) {
            d.copy_from_slice(&blend(w, src[x * 4..].chunks_exact(4)));
        }
    });
    let mut out = vec![0u8; dw * dh as usize * 4];
    rows(&mut out, dw * 4, |y, row| {
        let (top, w) = &lines[y];
        for (x, d) in row.chunks_exact_mut(4).enumerate() {
            d.copy_from_slice(&blend(w, mid[(top - first) * dw * 4 + x * 4..].chunks(dw * 4)));
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_size_is_unchanged_and_png_round_trips() {
        let pixels: Vec<u8> = (0..40 * 30).flat_map(|i| [(i % 251) as u8, (i / 7 % 256) as u8, (i % 13 * 19) as u8, 255]).collect();
        let pic = Picture { width: 40, height: 30, pixels };
        assert_eq!(resample(&pic, (0.0, 0.0, 40.0, 30.0), 40, 30), pic.pixels);
        let f = std::env::temp_dir().join(format!("nocta-picture-{}.png", std::process::id()));
        write_png(&f, &pic).unwrap();
        let back = read_png(&f).unwrap();
        std::fs::remove_file(&f).unwrap();
        assert_eq!((back.width, back.height), (40, 30));
        assert!(back.pixels == pic.pixels);
    }

    #[test]
    fn plain_colour_stays_plain_at_any_size() {
        let pic = Picture { width: 33, height: 17, pixels: [90, 140, 200, 255].repeat(33 * 17) };
        for (w, h) in [(5, 5), (344, 144), (1, 1)] {
            let out = resample(&pic, (0.0, 0.0, 33.0, 17.0), w, h);
            assert!(out.chunks_exact(4).all(|p| p == [90, 140, 200, 255]), "{w}×{h}");
        }
    }
}
