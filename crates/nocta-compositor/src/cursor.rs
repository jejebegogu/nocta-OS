//! Eingebauter Mauszeiger für Backends ohne Host-Cursor (DRM).
//!
//! Ein schlichter Pfeil aus Vektorpfaden (tiny-skia): heller Körper, dunkle Kontur, weicher
//! Schatten. Client-Cursor (wl_pointer.set_cursor) werden noch nicht gezeichnet (KI-DRM-003).

use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Hotspot (Pfeilspitze) im Bild.
pub const HOTSPOT: (i32, i32) = (4, 3);

pub struct Image {
    pub pixels: Vec<u8>,
    pub size: (i32, i32),
}

pub fn arrow() -> Image {
    let (w, h) = (28, 32);
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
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
    pm.fill_path(&path(1.0, 1.5), &p, FillRule::Winding, Transform::identity(), None);
    // Körper + Kontur
    p.set_color_rgba8(250, 252, 252, 255);
    pm.fill_path(&path(0.0, 0.0), &p, FillRule::Winding, Transform::identity(), None);
    p.set_color_rgba8(20, 28, 34, 255);
    let mut s = Stroke::default();
    s.width = 1.2;
    s.line_join = tiny_skia::LineJoin::Round;
    pm.stroke_path(&path(0.0, 0.0), &p, &s, Transform::identity(), None);
    Image { pixels: crate::chrome::to_argb8888(&pm), size: (w, h) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn arrow_has_tip_at_hotspot_and_transparent_corner() {
        let img = super::arrow();
        let (w, _) = img.size;
        let a = |x: i32, y: i32| img.pixels[((y * w + x) * 4 + 3) as usize];
        assert!(a(super::HOTSPOT.0, super::HOTSPOT.1 + 2) > 200, "Spitze deckend");
        assert_eq!(a(w - 1, 0), 0, "Ecke transparent");
    }
}
