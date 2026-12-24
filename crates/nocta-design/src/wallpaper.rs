//! Standard-Hintergrund „Nocta Glasshaus“: prozedural aus Design-Tokens erzeugt.
//!
//! Farbige Leuchtflecken (Lagune, Koralle, Sonne) auf canvas plus leichte Vignette: Das Glas
//! der Fenster braucht Farbe dahinter, die es brechen kann.

use crate::tokens;
use std::sync::Arc;

/// Hintergrundbild als ARGB8888 (B, G, R, A), deckend.
pub struct Wallpaper {
    pub width: i32,
    pub height: i32,
    pub pixels: Arc<Vec<u8>>,
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Deterministisches Rauschen gegen Farbstufen in Verläufen (Dithering).
fn noise(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xff) as f32 / 255.0 - 0.5
}

pub fn generate(width: i32, height: i32) -> Wallpaper {
    // Restkörnung gegen Farbringe; mit der Körnungs-Einstellung (look.rs) etwas schwächer
    let dither = crate::look::look().dither();
    let t = tokens();
    let bg = t.color("background");
    let (w, h) = (width.max(1), height.max(1));
    // Größe der Leuchtflecken relativ zu einem Bezugsrahmen zwischen 16:9 und der echten Breite
    // (geometrisches Mittel): Auf 21:9 und 32:9 blähen sie nicht mit der langen Diagonale auf
    // und färben alles ein, lassen aber auch keine leeren dunklen Lücken (hochkant entsprechend).
    let ref16 = h as f32 * 16.0 / 9.0;
    let ref_w = if (w as f32) > ref16 { (w as f32 * ref16).sqrt() } else { w as f32 };
    let diag = ref_w * (1.0f32 + (9.0f32 / 16.0).powi(2)).sqrt();
    let mut px = vec![0u8; (w * h * 4) as usize];
    // Zeilen auf die Prozessorkerne verteilt: Das Bild entsteht vor dem ersten Bild der Sitzung, auf
    // 3440×1440 stand sie sonst knapp eine halbe Sekunde still.
    let fill = |y: i32, px: &mut [u8]| {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut c = [bg.r as f32, bg.g as f32, bg.b as f32];
            // Grundverlauf: oben minimal heller (Licht von oben)
            let lift = (1.0 - fy) * 6.0;
            c.iter_mut().for_each(|v| *v += lift);
            for (g, col) in &t.wallpaper {
                let d = ((x as f32 - g.x * w as f32).powi(2) + (y as f32 - g.y * h as f32).powi(2)).sqrt() / (g.radius * diag);
                let a = g.alpha * (1.0 - smoothstep(0.0, 1.0, d)).powf(1.6);
                // Normale Deckung wie ein weichgezeichneter Leuchtfleck (CSS-Orb mit blur + opacity)
                for (ci, cc) in c.iter_mut().zip([col.r, col.g, col.b]) {
                    *ci = *ci * (1.0 - a) + cc as f32 * a;
                }
            }
            // Vignette: Ränder dunkler → Mitte wirkt räumlich nach vorn
            // Vignette ebenfalls im Bezugsrahmen messen: auf Breitbild bleibt sie ein flaches Oval
            // über die ganze Breite, ohne die Ränder links und rechts absaufen zu lassen.
            let vx = (fx - 0.5) * (w as f32 / ref_w).sqrt().recip();
            let vy = fy - 0.45;
            let v = 1.0 - 0.30 * smoothstep(0.25, 0.85, (vx * vx + vy * vy).sqrt() * 1.4);
            let n = noise(x, y) * dither;
            let i = (x * 4) as usize;
            px[i] = (c[2] * v + n).clamp(0.0, 255.0) as u8;
            px[i + 1] = (c[1] * v + n).clamp(0.0, 255.0) as u8;
            px[i + 2] = (c[0] * v + n).clamp(0.0, 255.0) as u8;
            px[i + 3] = 255;
        }
    };
    let row = (w * 4) as usize;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let rows = (h as usize).div_ceil(cores);
    std::thread::scope(|s| {
        for (n, part) in px.chunks_mut(rows * row).enumerate() {
            let fill = &fill;
            s.spawn(move || {
                for (l, line) in part.chunks_exact_mut(row).enumerate() {
                    fill((n * rows + l) as i32, line);
                }
            });
        }
    });
    Wallpaper { width: w, height: h, pixels: Arc::new(px) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_has_glow_and_vignette() {
        let wp = generate(400, 250);
        let lum = |x: i32, y: i32| {
            let i = ((y * 400 + x) * 4) as usize;
            wp.pixels[i] as u32 + wp.pixels[i + 1] as u32 + wp.pixels[i + 2] as u32
        };
        // Lichtfeld oben links heller als die dunkle Mitte unten links
        assert!(lum(64, 50) > lum(40, 200) + 30, "{} vs {}", lum(64, 50), lum(40, 200));
        assert!(wp.pixels.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn ultrawide_keeps_glow_size_of_same_height() {
        // Gleiche Höhe, 16:9 gegen 32:9: Der Fleck oben links (glow-1) wächst nur mäßig mit,
        // bei gleichem Abstand zu seinem Zentrum also fast gleich hell.
        let lum = |wp: &Wallpaper, x: i32, y: i32| {
            let i = ((y * wp.width + x) * 4) as usize;
            wp.pixels[i + 2] as i32
        };
        let normal = generate(320, 90);
        let wide = generate(640, 90);
        // glow-1 sitzt bei x = 0.20 · Breite, y = 0.12 · Höhe; 40 px rechts davon vergleichen
        let a = lum(&normal, 64 + 40, 11);
        let b = lum(&wide, 128 + 40, 11);
        assert!((a - b).abs() < 30, "16:9 {a} gegen 32:9 {b}");
    }
}
