//! Echtes Glas: die Szene *hinter* einem Fenster (Hintergrund und darunterliegende Fenster)
//! wird ausgeschnitten, weichgezeichnet und gesättigt – wie `backdrop-filter: blur() saturate()`.
//!
//! Die Szene liefert der Renderer (render.rs, `SceneCapture`); hier passiert die reine
//! Bildverarbeitung auf der CPU. Für Geschwindigkeit wird auf 1/4 verkleinert weichgezeichnet
//! und bilinear zurückskaliert (bei großen Radien optisch gleichwertig).

use crate::chrome::box_blur;

/// Pixel (ARGB8888, deckend) eines Bildschirms bzw. Ausschnitts.
pub struct Scene<'a> {
    pub width: i32,
    pub height: i32,
    pub pixels: &'a [u8],
    /// Szenenpixel je Rasterpixel: 1 bei ganzzahliger Skalierung; bei gebrochener (z. B. 1,5)
    /// wird das Chrom mit aufgerundetem Faktor (2) gerastert und liest die Szene mit 1,5/2.
    pub f: f32,
    /// Schlüssel des Szeneninhalts (render.rs, `scene_key`): gleicher Schlüssel = gleiche Pixel.
    /// 0 = unbekannt; dann prüfen die Glas-Caches den Ausschnitt per Prüfsumme.
    pub id: u64,
}

impl Scene<'_> {
    /// Szenenkoordinate zu einer Rasterkoordinate
    #[inline]
    fn at(&self, c: i32, max: i32) -> i32 {
        if self.f == 1.0 {
            c.clamp(0, max - 1)
        } else {
            ((c as f32 + 0.5) * self.f).floor().clamp(0.0, (max - 1) as f32) as i32
        }
    }
}

impl Scene<'_> {
    /// Ausschnitt (x, y, w, h); Bereiche außerhalb werden an den Rand geklemmt.
    pub fn crop(&self, x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
        let (w, h) = (w.max(1), h.max(1));
        let mut out = vec![0u8; (w * h * 4) as usize];
        for yy in 0..h {
            let sy = self.at(y + yy, self.height);
            for xx in 0..w {
                let sx = self.at(x + xx, self.width);
                let si = ((sy * self.width + sx) * 4) as usize;
                let di = ((yy * w + xx) * 4) as usize;
                out[di..di + 3].copy_from_slice(&self.pixels[si..si + 3]);
                out[di + 3] = 255;
            }
        }
        out
    }
}

/// Schnelle Prüfsumme (FNV-1a über 8-Byte-Wörter), um unveränderten Hintergrund zu erkennen.
pub fn hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        h ^= u64::from_le_bytes(c.try_into().unwrap());
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    for b in chunks.remainder() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

const DOWN: i32 = 4;

/// Faktor, der sehr helle Stellen hinter dem Glas dämpft (Helligkeit `l` 0…1 läuft weich gegen
/// 0,53): Noctas Schrift ist hell und muss auch vor einem weißen Foto lesbar bleiben. Die Farben
/// des Standard-Hintergrunds liegen darunter und bleiben unverändert. Gleiche Werte im Shader
/// (gpu_glass.rs).
pub fn calm(l: f32) -> f32 {
    const KNEE: f32 = 0.48;
    const SOFT: f32 = 0.05;
    if l <= KNEE {
        return 1.0;
    }
    (KNEE + SOFT * (1.0 - ((KNEE - l) / SOFT).exp())) / l
}

/// Weichzeichnen + Sättigen des Ausschnitts (x, y, w, h) aus `scene`. `radius` in Pixeln
/// (entspricht CSS blur(radius)), `saturation` 1.0 = unverändert.
pub fn frost(scene: &Scene, x: i32, y: i32, w: i32, h: i32, radius: i32, saturation: f32) -> Vec<u8> {
    let (w, h) = (w.max(1), h.max(1));
    let pad = radius * 2;
    // 1. Verkleinern (Boxmittel über DOWN×DOWN) inkl. Rand, damit der Blur über die Kante greift
    let (sw, sh) = ((w + 2 * pad + DOWN - 1) / DOWN, (h + 2 * pad + DOWN - 1) / DOWN);
    let mut ch = [vec![0f32; (sw * sh) as usize], vec![0f32; (sw * sh) as usize], vec![0f32; (sw * sh) as usize]];
    for sy in 0..sh {
        for sx in 0..sw {
            let mut acc = [0f32; 3];
            for dy in 0..DOWN {
                let py = scene.at(y - pad + sy * DOWN + dy, scene.height);
                for dx in 0..DOWN {
                    let px = scene.at(x - pad + sx * DOWN + dx, scene.width);
                    let i = ((py * scene.width + px) * 4) as usize;
                    acc[0] += scene.pixels[i] as f32;
                    acc[1] += scene.pixels[i + 1] as f32;
                    acc[2] += scene.pixels[i + 2] as f32;
                }
            }
            let n = (DOWN * DOWN) as f32;
            let di = (sy * sw + sx) as usize;
            for k in 0..3 {
                ch[k][di] = acc[k] / n;
            }
        }
    }
    // 2. Gauß-Näherung: drei Boxblur-Durchläufe (σ ≈ radius/2 → Box-Radius r/√3 je Durchlauf)
    let r = (((radius as f32 / 2.0) / DOWN as f32) * 3.0f32.sqrt()).round().max(1.0) as i32;
    for c in ch.iter_mut() {
        for _ in 0..3 {
            box_blur(c, sw, sh, r);
        }
    }
    // 3. Zurückskalieren (bilinear) + Sättigung (Luma-erhaltend, Rec. 709)
    let mut out = vec![0u8; (w * h * 4) as usize];
    let sample = |c: &Vec<f32>, fx: f32, fy: f32| -> f32 {
        let x0 = fx.floor().clamp(0.0, (sw - 1) as f32) as i32;
        let y0 = fy.floor().clamp(0.0, (sh - 1) as f32) as i32;
        let (x1, y1) = ((x0 + 1).min(sw - 1), (y0 + 1).min(sh - 1));
        let (tx, ty) = ((fx - x0 as f32).clamp(0.0, 1.0), (fy - y0 as f32).clamp(0.0, 1.0));
        let at = |xx: i32, yy: i32| c[(yy * sw + xx) as usize];
        let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
        let bot = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
        top * (1.0 - ty) + bot * ty
    };
    for yy in 0..h {
        let fy = (yy + pad) as f32 / DOWN as f32 - 0.5;
        for xx in 0..w {
            let fx = (xx + pad) as f32 / DOWN as f32 - 0.5;
            let (b, g, rr) = (sample(&ch[0], fx, fy), sample(&ch[1], fx, fy), sample(&ch[2], fx, fy));
            let l = 0.2126 * rr + 0.7152 * g + 0.0722 * b;
            let k = calm(l / 255.0);
            let s = |v: f32| ((l + (v - l) * saturation) * k).round().clamp(0.0, 255.0) as u8;
            let di = ((yy * w + xx) * 4) as usize;
            out[di] = s(b);
            out[di + 1] = s(g);
            out[di + 2] = s(rr);
            out[di + 3] = 255;
        }
    }
    out
}

/// Gewölbte Glaskante: Lichtbrechung und Lichtführung an der Kante eines abgerundeten Rechtecks.
///
/// `src` ist der weichgezeichnete Hintergrund mit `margin` px Rand rundum (Größe
/// (w+2·margin)×(h+2·margin), ARGB8888); das Ergebnis hat die Größe w×h.
/// Innerhalb von `bevel` px zur Kante wird der Hintergrund nach außen versetzt gelesen (bis
/// `refraction` px, quadratisch zur Kante hin): Wie bei einer dicken Glasscheibe biegt die Kante
/// das Bild dahinter. Dazu Licht von oben links: zur Lichtquelle gewandte Kanten werden heller,
/// abgewandte dunkler – so bekommt die Scheibe Volumen statt einer flachen Kontur.
pub struct Lens {
    pub radius: f32,
    pub bevel: f32,
    pub refraction: f32,
    /// Helligkeitsänderung (8-Bit-Stufen) der voll beleuchteten Kante.
    pub light: f32,
}

/// Abstand zur Kante (innen positiv) und nach außen zeigende Normale eines abgerundeten
/// Rechtecks [0,w]×[0,h] mit Radius r.
pub fn rounded_edge(px: f32, py: f32, w: f32, h: f32, r: f32) -> (f32, f32, f32) {
    let (cx, cy) = (w / 2.0, h / 2.0);
    let (dx, dy) = (px - cx, py - cy);
    let (qx, qy) = (dx.abs() - (cx - r), dy.abs() - (cy - r));
    let (sx, sy) = (dx.signum(), dy.signum());
    if qx > 0.0 && qy > 0.0 {
        let l = (qx * qx + qy * qy).sqrt().max(1e-4);
        (r - l, qx / l * sx, qy / l * sy)
    } else if qx > qy {
        (r - qx, sx, 0.0)
    } else {
        (r - qy, 0.0, sy)
    }
}

pub fn refract(src: &[u8], margin: i32, w: i32, h: i32, lens: &Lens) -> Vec<u8> {
    let (w, h) = (w.max(1), h.max(1));
    let (sw, sh) = (w + 2 * margin, h + 2 * margin);
    let mut out = vec![0u8; (w * h * 4) as usize];
    let at = |x: i32, y: i32, k: usize| src[((y.clamp(0, sh - 1) * sw + x.clamp(0, sw - 1)) * 4) as usize + k] as f32;
    let (lx, ly) = (-std::f32::consts::FRAC_1_SQRT_2, -std::f32::consts::FRAC_1_SQRT_2);
    let (wf, hf) = (w as f32, h as f32);
    for y in 0..h {
        for x in 0..w {
            let di = ((y * w + x) * 4) as usize;
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (d, nx, ny) = rounded_edge(px, py, wf, hf, lens.radius);
            if lens.bevel <= 0.0 || d >= lens.bevel {
                let si = (((y + margin) * sw + x + margin) * 4) as usize;
                out[di..di + 4].copy_from_slice(&src[si..si + 4]);
                out[di + 3] = 255;
                continue;
            }
            let t = (1.0 - d.max(0.0) / lens.bevel).clamp(0.0, 1.0);
            let disp = lens.refraction * t * t;
            // Bilinear lesen an der nach außen versetzten Stelle
            let (fx, fy) = (px + nx * disp + margin as f32 - 0.5, py + ny * disp + margin as f32 - 0.5);
            let (x0, y0) = (fx.floor() as i32, fy.floor() as i32);
            let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
            let facing = nx * lx + ny * ly; // 1 = zur Lichtquelle gewandt
            let shade = lens.light * t.powf(1.5) * if facing > 0.0 { facing } else { facing * 0.6 };
            for k in 0..3 {
                let top = at(x0, y0, k) * (1.0 - tx) + at(x0 + 1, y0, k) * tx;
                let bot = at(x0, y0 + 1, k) * (1.0 - tx) + at(x0 + 1, y0 + 1, k) * tx;
                out[di + k] = (top * (1.0 - ty) + bot * ty + shade).round().clamp(0.0, 255.0) as u8;
            }
            out[di + 3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes(w: i32, h: i32) -> Vec<u8> {
        // harte vertikale Streifen: links rot, rechts blau
        (0..w * h).flat_map(|i| if (i % w) < w / 2 { [0u8, 0, 255, 255] } else { [255u8, 0, 0, 255] }).collect()
    }

    #[test]
    fn frost_blurs_hard_edges() {
        let px = stripes(200, 100);
        let s = Scene { width: 200, height: 100, pixels: &px, f: 1.0, id: 0 };
        let f = frost(&s, 0, 0, 200, 100, 20, 1.0);
        let at = |x: i32| {
            let i = ((50 * 200 + x) * 4) as usize;
            (f[i + 2], f[i])
        };
        // Weit weg von der Kante bleibt die Farbe, an der Kante mischt sie sich
        assert!(at(10).0 > 200, "{:?}", at(10));
        let (r, b) = at(100);
        assert!(r > 60 && b > 60, "Kante muss weich sein: {r} {b}");
        assert_eq!(f.len(), 200 * 100 * 4);
    }

    #[test]
    fn bright_backdrops_are_calmed_dark_ones_untouched() {
        assert_eq!(calm(0.47), 1.0);
        for l in [0.5, 0.7, 1.0] {
            assert!(l * calm(l) < 0.531 && l * calm(l) > 0.48, "{l}");
        }
        // Stetig und steigend: keine Kante im Verlauf
        let at = |i: i32| (i as f32 / 100.0) * calm(i as f32 / 100.0);
        assert!((1..100).all(|i| at(i + 1) >= at(i) && at(i + 1) - at(i) < 0.011));
    }

    #[test]
    fn saturation_increases_chroma() {
        let px: Vec<u8> = (0..64 * 64).flat_map(|_| [120u8, 140, 160, 255]).collect();
        let s = Scene { width: 64, height: 64, pixels: &px, f: 1.0, id: 0 };
        let plain = frost(&s, 0, 0, 32, 32, 8, 1.0);
        let sat = frost(&s, 0, 0, 32, 32, 8, 1.8);
        let chroma = |p: &[u8]| p[2] as i32 - p[0] as i32; // R − B
        assert!(chroma(&sat[..4]) > chroma(&plain[..4]));
    }

    #[test]
    fn crop_clamps_at_edges_and_hash_detects_change() {
        let px = stripes(10, 10);
        let s = Scene { width: 10, height: 10, pixels: &px, f: 1.0, id: 0 };
        let c = s.crop(-5, -5, 4, 4);
        assert_eq!(&c[..4], &[0, 0, 255, 255]);
        let mut other = c.clone();
        assert_eq!(hash(&c), hash(&other));
        other[5] ^= 1;
        assert_ne!(hash(&c), hash(&other));
    }

    #[test]
    fn edge_distance_and_normal() {
        let (d, nx, ny) = rounded_edge(50.0, 1.0, 100.0, 80.0, 10.0);
        assert!((d - 1.0).abs() < 1e-3 && nx == 0.0 && ny == -1.0);
        let (d, nx, _) = rounded_edge(97.0, 40.0, 100.0, 80.0, 10.0);
        assert!((d - 3.0).abs() < 1e-3 && nx == 1.0);
        let (d, nx, ny) = rounded_edge(3.0, 3.0, 100.0, 80.0, 10.0);
        assert!(d < 3.0 && nx < 0.0 && ny < 0.0, "Ecke: {d} {nx} {ny}");
    }

    #[test]
    fn lens_bends_backdrop_at_edge_and_keeps_center() {
        // Hintergrund: links von x=margin (außerhalb der Scheibe) rot, sonst blau
        let (w, h, m) = (120, 80, 10);
        let (sw, sh) = (w + 2 * m, h + 2 * m);
        let src: Vec<u8> = (0..sw * sh).flat_map(|i| if i % sw < m { [0u8, 0, 255, 255] } else { [255u8, 0, 0, 255] }).collect();
        let lens = Lens { radius: 12.0, bevel: 12.0, refraction: 8.0, light: 0.0 };
        let out = refract(&src, m, w, h, &lens);
        let red = |x: i32, y: i32| out[((y * w + x) * 4 + 2) as usize];
        assert!(red(0, 40) > 200, "Kante zeigt Hintergrund von außerhalb (gebrochen)");
        assert_eq!(red(60, 40), 0, "Mitte unverändert");
        // Licht: obere Kante heller als untere
        let lit = refract(&vec![128u8; (sw * sh * 4) as usize], m, w, h, &Lens { light: 40.0, ..lens });
        let lum = |x: i32, y: i32| lit[((y * w + x) * 4) as usize] as i32;
        assert!(lum(60, 0) > 140 && lum(60, h - 1) < 128, "{} {}", lum(60, 0), lum(60, h - 1));
    }
}
