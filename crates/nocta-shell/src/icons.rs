//! App-Icons: Suche im Icon-Theme (hicolor, Pixmaps), Laden von PNG/SVG, und ein eigenes
//! Ersatz-Icon im Nocta-Stil (abgerundetes Quadrat, Radius 22 %, Verlauf, Initial).

use crate::text::{self, Weight};
use nocta_design::{tokens, Color};
use std::path::{Path, PathBuf};
use tiny_skia::{Pixmap, Transform};

const THEMES: &[&str] = &["Nocta", "hicolor"];
/// Große zuerst: Verkleinert bleibt ein Icon scharf, auch bei Zoom über 100 %; vergrößert nicht.
const SIZES: &[u32] = &[256, 128, 512, 96, 64, 48, 32];

fn icon_bases() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(h) = std::env::var_os("HOME") {
        v.push(Path::new(&h).join(".local/share/icons"));
    }
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    v.extend(data.split(':').filter(|s| !s.is_empty()).map(|d| Path::new(d).join("icons")));
    v
}

/// Datei zu einem Icon-Namen (oder absolutem Pfad) finden.
pub fn lookup(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let p = Path::new(name);
    if p.is_absolute() {
        return p.exists().then(|| p.to_path_buf());
    }
    for base in icon_bases() {
        for theme in THEMES {
            let t = base.join(theme);
            let svg = t.join("scalable/apps").join(format!("{name}.svg"));
            if svg.exists() {
                return Some(svg);
            }
            for s in SIZES {
                let png = t.join(format!("{s}x{s}/apps/{name}.png"));
                if png.exists() {
                    return Some(png);
                }
            }
        }
    }
    ["png", "svg"].iter().map(|e| PathBuf::from(format!("/usr/share/pixmaps/{name}.{e}"))).find(|p| p.exists())
}

/// Icon als Pixmap der Kantenlänge `size` laden (PNG, JPEG oder SVG).
pub fn load(path: &Path, size: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(size, size)?;
    if path.extension().is_some_and(|e| e == "svg") {
        let data = std::fs::read(path).ok()?;
        let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
        let s = tree.size();
        let k = size as f32 / s.width().max(s.height());
        let (dx, dy) = ((size as f32 - s.width() * k) / 2.0, (size as f32 - s.height() * k) / 2.0);
        resvg::render(&tree, Transform::from_row(k, 0.0, 0.0, k, dx, dy), &mut out.as_mut());
        return Some(out);
    }
    let data = std::fs::read(path).ok()?;
    // Steam legt die Symbole der Spiele als JPEG ab
    let mut src =
        if data.starts_with(&[0xFF, 0xD8]) { crate::wallpaper::decode(&data, 4096).ok()? } else { Pixmap::decode_png(&data).ok()? };
    // Bikubisch liest nur 4×4 Pixel; bei starkem Verkleinern flimmern sonst die Kanten
    while src.width().max(src.height()) >= size.max(1) * 2 && src.width().min(src.height()) >= 2 {
        src = halve(&src)?;
    }
    let k = size as f32 / src.width().max(src.height()) as f32;
    let (dx, dy) = ((size as f32 - src.width() as f32 * k) / 2.0, (size as f32 - src.height() as f32 * k) / 2.0);
    let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    out.draw_pixmap(0, 0, src.as_ref(), &paint, Transform::from_row(k, 0.0, 0.0, k, dx, dy), None);
    Some(out)
}

/// Halbe Größe, jedes Pixel das Mittel aus vieren (Farben sind vormultipliziert).
fn halve(src: &Pixmap) -> Option<Pixmap> {
    let (w, h) = (src.width() / 2, src.height() / 2);
    let mut out = Pixmap::new(w, h)?;
    let (from, row) = (src.data(), src.width() as usize * 4);
    for (i, px) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let at = (i / w as usize) * 2 * row + (i % w as usize) * 8;
        for (c, v) in px.iter_mut().enumerate() {
            let sum: u32 = [at, at + 4, at + row, at + row + 4].iter().map(|o| from[o + c] as u32).sum();
            *v = ((sum + 2) / 4) as u8;
        }
    }
    Some(out)
}

fn sk(c: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a)
}

/// Ersatz-Icon für Apps ohne Icon: Glas-Quadrat (Radius 22 %) in einer Palettenfarbe, die
/// stabil aus dem Namen folgt, mit dem Anfangsbuchstaben.
pub fn fallback(name: &str, size: u32) -> Pixmap {
    let t = tokens();
    let mut pm = Pixmap::new(size, size).unwrap();
    let hues = ["glow-lagoon", "glow-coral", "glow-sun", "info"];
    let h = name.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let base = t.color(hues[(h as usize) % hues.len()]);
    let f = size as f32;
    let r = f * 0.22;
    let light = |c: Color, k: f32| Color {
        r: (c.r as f32 + (255.0 - c.r as f32) * k) as u8,
        g: (c.g as f32 + (255.0 - c.g as f32) * k) as u8,
        b: (c.b as f32 + (255.0 - c.b as f32) * k) as u8,
        a: 255,
    };
    let dark = |c: Color, k: f32| Color {
        r: (c.r as f32 * (1.0 - k)) as u8,
        g: (c.g as f32 * (1.0 - k)) as u8,
        b: (c.b as f32 * (1.0 - k)) as u8,
        a: 255,
    };
    if let Some(path) = rounded(1.0, 1.0, f - 2.0, f - 2.0, r) {
        let mut p = tiny_skia::Paint::default();
        p.anti_alias = true;
        p.shader = tiny_skia::LinearGradient::new(
            (0.0, 0.0).into(),
            (0.0, f).into(),
            vec![tiny_skia::GradientStop::new(0.0, sk(light(base, 0.25))), tiny_skia::GradientStop::new(1.0, sk(dark(base, 0.25)))],
            tiny_skia::SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap();
        pm.fill_path(&path, &p, tiny_skia::FillRule::Winding, Transform::identity(), None);
        let mut s = tiny_skia::Stroke::default();
        s.width = 1.0;
        let mut e = tiny_skia::Paint::default();
        e.anti_alias = true;
        e.set_color(sk(t.color("edge-light")));
        if let Some(edge) = rounded(1.5, 1.5, f - 3.0, f - 3.0, r - 0.5) {
            pm.stroke_path(&edge, &e, &s, Transform::identity(), None);
        }
    }
    let letter: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    let px = f * 0.46;
    let w = text::measure(&letter, px, Weight::SemiBold);
    text::draw(&mut pm, &letter, px, Weight::SemiBold, (f - w) / 2.0, f / 2.0, t.color("text-primary"));
    pm
}

pub fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let k = 0.552_284_8 * r;
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Icon für eine App: aus dem Theme, sonst Ersatz-Icon.
pub fn for_app(icon: &str, name: &str, size: u32) -> Pixmap {
    lookup(icon).and_then(|p| load(&p, size)).unwrap_or_else(|| fallback(name, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_is_rounded_and_stable() {
        let a = fallback("Rechner", 48);
        let b = fallback("Rechner", 48);
        assert_eq!(a.data(), b.data(), "gleicher Name, gleiches Icon");
        assert_eq!(a.pixel(0, 0).unwrap().alpha(), 0, "runde Ecke");
        assert_eq!(a.pixel(24, 4).unwrap().alpha(), 255);
    }

    #[test]
    fn loads_png_and_svg_at_requested_size() {
        let dir = std::env::temp_dir().join(format!("nocta-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("x.svg");
        std::fs::write(
            &svg,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        let pm = load(&svg, 48).unwrap();
        assert_eq!((pm.width(), pm.height()), (48, 48));
        assert_eq!(pm.pixel(24, 24).unwrap().red(), 255);
        let mut src = Pixmap::new(16, 16).unwrap();
        src.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        let png = dir.join("y.png");
        src.save_png(&png).unwrap();
        let pm = load(&png, 48).unwrap();
        assert_eq!(pm.pixel(24, 24).unwrap().blue(), 255);
        // Schwarz-weiße Streifen, stark verkleinert: gleichmäßiges Grau statt Flimmern
        let mut src = Pixmap::new(256, 256).unwrap();
        for (i, px) in src.data_mut().chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(if i % 2 == 0 { &[255; 4] } else { &[0, 0, 0, 255] });
        }
        src.save_png(&png).unwrap();
        let pm = load(&png, 40).unwrap();
        assert!((8..32).all(|x| pm.pixel(x, 20).unwrap().red().abs_diff(128) <= 2));
        assert!(lookup("gibt-es-sicher-nicht-123").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
