//! Eingebauter Mauszeiger für Backends ohne Host-Cursor (DRM).
//!
//! Ein schlichter Pfeil aus Vektorpfaden (tiny-skia): heller Körper, dunkle Kontur, weicher
//! Schatten. Client-Cursor (wl_pointer.set_cursor) werden noch nicht gezeichnet (KI-DRM-003).

use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Hotspot (Pfeilspitze) im Bild, logisch (bei Skalierung k liegt er bei k·HOTSPOT).
pub const HOTSPOT: (i32, i32) = (4, 3);

pub struct Image {
    pub pixels: Vec<u8>,
    pub size: (i32, i32),
}

/// Pfeil für Faktor `k` = Gerätepixel je logischem Pixel × Vergrößerung beim Schütteln
/// (pointer_fx.rs). Gerastert in Gerätepixeln, damit er auf HiDPI gleich groß und scharf
/// bleibt; `size` in Gerätepixeln.
pub fn arrow_sized(k: f32) -> Image {
    let k = k.max(0.5);
    let (w, h) = ((28.0 * k).ceil() as i32, (32.0 * k).ceil() as i32);
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let tf = Transform::from_scale(k, k);
    let path = |dx: f32, dy: f32| {
        let mut pb = PathBuilder::new();
        let pts = [(0.0, 0.0), (0.0, 17.0), (4.2, 13.2), (7.2, 20.0), (10.0, 18.8), (7.0, 12.2), (12.6, 12.2)];
        pb.move_to(HOTSPOT.0 as f32 + pts[0].0 + dx, HOTSPOT.1 as f32 + pts[0].1 + dy);
        for (x, y) in &pts[1..] {
            pb.line_to(HOTSPOT.0 as f32 + x + dx, HOTSPOT.1 as f32 + y + dy);
        }
        pb.close();
        pb.finish().unwrap()
    };
    let mut p = Paint::default();
    p.anti_alias = true;
    // Schatten
    p.set_color_rgba8(0, 0, 0, 60);
    pm.fill_path(&path(1.0, 1.5), &p, FillRule::Winding, tf, None);
    // Körper + Kontur
    p.set_color_rgba8(250, 252, 252, 255);
    pm.fill_path(&path(0.0, 0.0), &p, FillRule::Winding, tf, None);
    p.set_color_rgba8(20, 28, 34, 255);
    let mut s = Stroke::default();
    s.width = 1.2;
    s.line_join = tiny_skia::LineJoin::Round;
    pm.stroke_path(&path(0.0, 0.0), &p, &s, tf, None);
    Image { pixels: crate::chrome::to_argb8888(&pm), size: (w, h) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn arrow_has_tip_at_hotspot_and_transparent_corner() {
        for k in [1, 2] {
            let img = super::arrow_sized(k as f32);
            let (w, h) = img.size;
            assert_eq!((w, h), (28 * k, 32 * k));
            let a = |x: i32, y: i32| img.pixels[((y * w + x) * 4 + 3) as usize];
            assert!(a(super::HOTSPOT.0 * k, (super::HOTSPOT.1 + 2) * k) > 200, "Spitze deckend");
            assert_eq!(a(w - 1, 0), 0, "Ecke transparent");
        }
    }

    /// Nur für Sichtprüfungen: `NOCTA_CURSOR_PNG=/pfad cargo test cursor_png`
    #[test]
    fn cursor_png() {
        let Some(path) = std::env::var_os("NOCTA_CURSOR_PNG") else { return };
        let img = super::arrow_sized(2.0);
        let mut pm = tiny_skia::Pixmap::new(img.size.0 as u32, img.size.1 as u32).unwrap();
        for (d, s) in pm.pixels_mut().iter_mut().zip(img.pixels.chunks_exact(4)) {
            *d = tiny_skia::PremultipliedColorU8::from_rgba(s[2], s[1], s[0], s[3]).unwrap();
        }
        pm.save_png(path).unwrap();
    }
}
