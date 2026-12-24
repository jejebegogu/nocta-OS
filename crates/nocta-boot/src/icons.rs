//! Symbole aus Abstandsfunktionen: scharf in jeder Größe, ohne Bilddateien.
use crate::gfx::{Color, Image, Mask};
use crate::loaders::Kind;
use crate::text::{Text, Weight};
use crate::tokens;
use libm::{fabsf, sqrtf};

fn len(x: f32, y: f32) -> f32 {
    sqrtf(x * x + y * y)
}
fn circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    len(x - cx, y - cy) - r
}
fn rbox(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let (qx, qy) = (fabsf(x - cx) - hw + r, fabsf(y - cy) - hh + r);
    len(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0) - r
}
/// Abstand zur Strecke a–b
fn seg(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py, bx, by) = (x - a.0, y - a.1, b.0 - a.0, b.1 - a.1);
    let h = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    len(px - bx * h, py - by * h)
}
/// Vierzackiger Stern
fn star(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 {
    let (a, b) = (fabsf(x - cx) / r, fabsf(y - cy) / r);
    let v = sqrtf(a) + sqrtf(b);
    (v - 1.0) * r * 0.5
}

/// Zeichnet `f` (Abstand in Einheiten des 100er-Rasters) mit Farbverlauf in das Bild
fn fill(im: &mut Image, top: Color, bottom: Color, f: impl Fn(f32, f32) -> f32) {
    let k = 100.0 / im.w as f32;
    for y in 0..im.h {
        let c = top.mix(bottom, y * 256 / im.h);
        for x in 0..im.w {
            let d = f((x as f32 + 0.5) * k, (y as f32 + 0.5) * k) / k;
            let cov = ((0.5 - d) * 255.0).clamp(0.0, 255.0) as u32;
            if cov > 0 {
                im.over(x, y, c, cov);
            }
        }
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

/// App-Symbol eines Systems: Glasquadrat wie die Nocta-Symbole, Motiv in der Mitte
pub fn system(kind: Kind, title: &str, size: i32, text: &mut Text) -> Image {
    let mut im = Image::new(size, size);
    let (top, bottom, glow) = match kind {
        Kind::Nocta => (rgb(0x2f, 0x45, 0x53), rgb(0x12, 0x1b, 0x22), tokens::ACCENT),
        Kind::Windows => (rgb(0x24, 0x50, 0x86), rgb(0x0f, 0x22, 0x40), tokens::INFO),
        _ => (rgb(0x5a, 0x3b, 0x36), rgb(0x22, 0x17, 0x18), tokens::CORAL),
    };
    let square = |x: f32, y: f32| rbox(x, y, 50.0, 50.0, 47.0, 47.0, 21.0);
    fill(&mut im, top, bottom, square);
    // Leuchten oben links
    let k = 100.0 / size as f32;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = ((x as f32 + 0.5) * k, (y as f32 + 0.5) * k);
            let inside = ((0.5 - square(fx, fy) / k) * 255.0).clamp(0.0, 255.0);
            let g = (1.0 - len(fx - 22.0, fy - 12.0) / 80.0).max(0.0);
            if inside > 0.0 && g > 0.0 {
                im.over(x, y, glow.with(150), (g * g * inside) as u32);
            }
        }
    }
    match kind {
        Kind::Nocta => {
            // Mondsichel mit Stern
            fill(&mut im, Color::WHITE, tokens::ACCENT, |x, y| circle(x, y, 47.0, 52.0, 25.0).max(-circle(x, y, 58.5, 43.5, 21.5)));
            fill(&mut im, Color::WHITE, tokens::ACCENT, |x, y| star(x, y, 66.0, 36.0, 10.0));
        }
        Kind::Windows => {
            for (cx, cy) in [(37.5, 37.5), (62.5, 37.5), (37.5, 62.5), (62.5, 62.5)] {
                fill(&mut im, rgb(0xd6, 0xee, 0xff), rgb(0x5c, 0xb4, 0xf5), |x, y| rbox(x, y, cx, cy, 11.3, 11.3, 2.2));
            }
        }
        _ => {
            let mut one = [0u8; 4];
            let c = title.chars().find(|c| c.is_alphanumeric()).unwrap_or('?').to_uppercase().next().unwrap_or('?');
            let s = c.encode_utf8(&mut one);
            let fs = size * 46 / 100;
            let w = text.width(Weight::SemiBold, fs, s);
            let mut cv = crate::gfx::Canvas::new(size, size);
            text.draw(&mut cv, Weight::SemiBold, fs, (size - w) / 2, size / 2 + fs * 36 / 100, s, Color::WHITE, 256);
            for y in 0..size {
                for x in 0..size {
                    let a = cv.px[(y * size + x) as usize] & 255;
                    im.over(x, y, Color::WHITE, a);
                }
            }
        }
    }
    // Lichtkante
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = ((x as f32 + 0.5) * k, (y as f32 + 0.5) * k);
            let d = square(fx, fy);
            let ring = ((0.5 - fabsf(d + 0.7) / k + 0.5) * 255.0).clamp(0.0, 255.0);
            if ring > 0.0 {
                let e = fabsf(fx + fy - 100.0) / 100.0;
                im.over(x, y, Color::WHITE.with((30.0 + 140.0 * e * e) as u8), ring as u32);
            }
        }
    }
    im
}

/// Liniensymbol der kleinen Knöpfe
pub fn glyph(kind: Kind, id: &str, size: i32) -> Mask {
    let mut m = Mask::new(size, size);
    let k = 18.0 / size as f32;
    let t = 0.8; // halbe Strichbreite im 18er-Raster
    let arc = |x: f32, y: f32, r: f32| fabsf(circle(x, y, 9.0, 9.0, r));
    let f = |x: f32, y: f32| -> f32 {
        match kind {
            Kind::PowerOff => {
                let gap = fabsf(x - 9.0) < 3.0 && y < 9.0;
                let ring = if gap { len(fabsf(x - 9.0) - 3.0, y - 3.8) } else { arc(x, y, 6.0) };
                ring.min(seg(x, y, (9.0, 2.2), (9.0, 8.0))) - t
            }
            Kind::Reboot => {
                let gap = x > 9.0 && y < 9.0 && x - 9.0 > (9.0 - y) * 0.75;
                let ring = if gap { len(x - 12.6, y - 4.2).min(len(x - 15.0, y - 9.0)) } else { arc(x, y, 6.0) };
                ring.min(seg(x, y, (12.8, 4.3), (12.8, 1.2))).min(seg(x, y, (12.8, 4.3), (9.6, 4.3))) - t
            }
            Kind::Firmware => {
                // Chip
                let b = fabsf(rbox(x, y, 9.0, 9.0, 4.6, 4.6, 1.2));
                let mut d = b.min(circle(x, y, 9.0, 9.0, 0.6));
                for p in [6.8, 11.2] {
                    for (a, c) in [((p, 1.8), (p, 4.0)), ((p, 14.0), (p, 16.2)), ((1.8, p), (4.0, p)), ((14.0, p), (16.2, p))] {
                        d = d.min(seg(x, y, a, c));
                    }
                }
                d - t
            }
            _ if id == "nocta-old.conf" => {
                // Uhr
                arc(x, y, 6.6).min(seg(x, y, (9.0, 5.6), (9.0, 9.0))).min(seg(x, y, (9.0, 9.0), (11.6, 10.6))) - t
            }
            _ if id == "nocta-safe.conf" => {
                // Schild
                let p = [(9.0, 2.0), (14.6, 4.2), (14.2, 10.0), (9.0, 16.0), (3.8, 10.0), (3.4, 4.2)];
                let mut d = f32::MAX;
                for i in 0..p.len() {
                    d = d.min(seg(x, y, p[i], p[(i + 1) % p.len()]));
                }
                d.min(seg(x, y, (6.6, 8.8), (8.4, 10.6))).min(seg(x, y, (8.4, 10.6), (11.6, 7.0))) - t
            }
            _ => {
                // Start-Dreieck
                seg(x, y, (6.0, 4.0), (13.5, 9.0)).min(seg(x, y, (13.5, 9.0), (6.0, 14.0))).min(seg(x, y, (6.0, 14.0), (6.0, 4.0))) - t
            }
        }
    };
    for y in 0..size {
        for x in 0..size {
            let d = f((x as f32 + 0.5) * k, (y as f32 + 0.5) * k) / k;
            m.a[(y * size + x) as usize] = ((0.5 - d) * 255.0).clamp(0.0, 255.0) as u8;
        }
    }
    m
}
