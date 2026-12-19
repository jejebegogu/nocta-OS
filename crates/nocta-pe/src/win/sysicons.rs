//! Systemsymbole und System-Bildliste (SHGetFileInfo mit SHGFI_SYSICONINDEX/SHGFI_ICON,
//! SHGetImageList).
//!
//! Quellen: Microsoft-Dokumentation „SHGetFileInfoW“ (SHGFI_*), „SHGetImageList“ (SHIL_*),
//! „System Image List“.
//!
//! Es gibt je Größe eine Bildliste (klein 16, groß 32, extragroß 48, jumbo 256); alle führen
//! dieselben Indizes. Ordner, Laufwerke und Dateien bekommen gezeichnete Nocta-Symbole in den
//! Farben der eingebauten Steuerelemente; EXE-, DLL- und ICO-Dateien ihr eigenes erstes Symbol
//! aus den Ressourcen. Dateitypen haben noch keine eigenen Symbole (KI-PE-044).

use std::collections::HashMap;
use std::sync::Mutex;

pub const SHIL_LARGE: i32 = 0;
pub const SHIL_SMALL: i32 = 1;
pub const SHIL_EXTRALARGE: i32 = 2;
pub const SHIL_SYSSMALL: i32 = 3;
pub const SHIL_JUMBO: i32 = 4;

const SIZES: [i32; 4] = [16, 32, 48, 256];

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Folder,
    FolderOpen,
    Drive,
    File,
    /// Programm ohne eigenes Symbol
    Program,
    /// Symbol aus der Datei selbst (Windows-Pfad, klein geschrieben)
    OwnIcon(String),
}

struct State {
    lists: [usize; 4],
    index: HashMap<Kind, i32>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn size_slot(list: i32) -> Option<usize> {
    match list {
        SHIL_SMALL | SHIL_SYSSMALL => Some(0),
        SHIL_LARGE => Some(1),
        SHIL_EXTRALARGE => Some(2),
        SHIL_JUMBO => Some(3),
        _ => None,
    }
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap();
    let s = g.get_or_insert_with(|| State { lists: SIZES.map(|s| super::comctl32::new_list(s, s)), index: HashMap::new() });
    f(s)
}

/// Bildliste der Größe SHIL_*; None bei unbekannter Liste
pub fn list(which: i32) -> Option<usize> {
    let k = size_slot(which)?;
    Some(with(|s| s.lists[k]))
}

/// Gehört das Handle zu den System-Bildlisten (die Programme nicht zerstören dürfen)?
pub fn is_system(h: usize) -> bool {
    STATE.lock().unwrap().as_ref().is_some_and(|s| s.lists.contains(&h))
}

/// Index des Symbols in allen System-Bildlisten (legt es bei Bedarf an)
pub fn index(kind: &Kind) -> i32 {
    if let Some(i) = with(|s| s.index.get(kind).copied()) {
        return i;
    }
    // Zeichnen außerhalb der Sperre (Symbole aus Dateien laden Module)
    let images: Vec<Vec<u32>> = SIZES.iter().map(|&sz| render(kind, sz)).collect();
    with(|s| {
        if let Some(i) = s.index.get(kind) {
            return *i;
        }
        let mut idx = -1;
        for (k, img) in images.into_iter().enumerate() {
            idx = super::comctl32::push_image(s.lists[k], img);
        }
        s.index.insert(kind.clone(), idx);
        idx
    })
}

/// Art des Symbols für einen Windows-Pfad
pub fn kind_for(path: &str, is_dir: bool, open: bool) -> Kind {
    let p = path.trim_end_matches('\\');
    if p.len() == 2 && p.as_bytes()[1] == b':' {
        return Kind::Drive;
    }
    if is_dir {
        return if open { Kind::FolderOpen } else { Kind::Folder };
    }
    let lower = path.to_lowercase();
    if [".exe", ".dll", ".ico", ".cpl", ".scr"].iter().any(|e| lower.ends_with(e)) {
        return Kind::OwnIcon(lower);
    }
    Kind::File
}

/// Pixel eines Symbols in Größe `size` (0xAARRGGBB)
pub fn render(kind: &Kind, size: i32) -> Vec<u32> {
    if let Kind::OwnIcon(p) = kind {
        if let Some(px) = super::icons::file_icon_pixels(p, size) {
            return px;
        }
        let k = if p.ends_with(".exe") || p.ends_with(".scr") { Kind::Program } else { Kind::File };
        return render(&k, size);
    }
    let mut c = Canvas::new(size);
    let [accent, text, border, face] = super::user32::UI_COLORS;
    let s = size as f32;
    match kind {
        Kind::Folder | Kind::FolderOpen => {
            let back = mix(accent, 0x000000, 0.25);
            // Reiter und Rückwand
            c.rrect(0.06 * s, 0.16 * s, 0.42 * s, 0.30 * s, 0.05 * s, back);
            c.rrect(0.06 * s, 0.24 * s, 0.94 * s, 0.86 * s, 0.07 * s, back);
            if *kind == Kind::FolderOpen {
                c.rrect(0.14 * s, 0.32 * s, 0.86 * s, 0.70 * s, 0.03 * s, face);
                c.rrect(0.02 * s, 0.42 * s, 0.98 * s, 0.86 * s, 0.07 * s, accent);
            } else {
                c.rrect(0.06 * s, 0.34 * s, 0.94 * s, 0.86 * s, 0.07 * s, accent);
            }
        }
        Kind::Drive => {
            c.rrect(0.06 * s, 0.30 * s, 0.94 * s, 0.76 * s, 0.10 * s, mix(border, text, 0.35));
            c.rrect(0.10 * s, 0.34 * s, 0.90 * s, 0.64 * s, 0.07 * s, mix(face, border, 0.4));
            c.rrect(0.70 * s, 0.66 * s, 0.84 * s, 0.72 * s, 0.03 * s, accent);
        }
        Kind::File => {
            c.rrect(0.18 * s, 0.06 * s, 0.82 * s, 0.94 * s, 0.06 * s, border);
            c.rrect(0.20 * s, 0.08 * s, 0.80 * s, 0.92 * s, 0.05 * s, face);
            for k in 0..4 {
                let y = 0.36 + 0.13 * k as f32;
                c.rrect(0.30 * s, y * s, (if k == 3 { 0.55 } else { 0.70 }) * s, (y + 0.05) * s, 0.02 * s, mix(border, text, 0.2));
            }
        }
        Kind::Program | Kind::OwnIcon(_) => {
            c.rrect(0.06 * s, 0.14 * s, 0.94 * s, 0.86 * s, 0.08 * s, border);
            c.rrect(0.08 * s, 0.16 * s, 0.92 * s, 0.84 * s, 0.07 * s, face);
            c.rrect(0.08 * s, 0.16 * s, 0.92 * s, 0.32 * s, 0.07 * s, accent);
            c.rrect(0.08 * s, 0.26 * s, 0.92 * s, 0.32 * s, 0.0, accent);
        }
    }
    c.finish()
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |sh: u32| {
        let x = ((a >> sh) & 0xFF) as f32;
        let y = ((b >> sh) & 0xFF) as f32;
        ((x + (y - x) * t).round() as u32) << sh
    };
    ch(16) | ch(8) | ch(0)
}

/// Kleine Zeichenfläche mit 4-fach-Überabtastung für weiche Kanten
struct Canvas {
    n: usize,
    /// Überabgetastete Pixel (Farbe, Deckung)
    px: Vec<(u32, f32)>,
}

const SS: usize = 4;

impl Canvas {
    fn new(size: i32) -> Canvas {
        let n = size.max(1) as usize * SS;
        Canvas { n, px: vec![(0, 0.0); n * n] }
    }
    /// Abgerundetes Rechteck in Symbolkoordinaten (0 … Größe)
    fn rrect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, color: u32) {
        let f = SS as f32;
        let (x0, y0, x1, y1, r) = (x0 * f, y0 * f, x1 * f, y1 * f, r * f);
        let n = self.n;
        for y in (y0.floor().max(0.0) as usize)..(y1.ceil().min(n as f32) as usize) {
            for x in (x0.floor().max(0.0) as usize)..(x1.ceil().min(n as f32) as usize) {
                let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                if cx < x0 || cx > x1 || cy < y0 || cy > y1 {
                    continue;
                }
                // Ecken: Abstand zum Eckmittelpunkt
                let qx = if cx < x0 + r {
                    x0 + r - cx
                } else if cx > x1 - r {
                    cx - (x1 - r)
                } else {
                    0.0
                };
                let qy = if cy < y0 + r {
                    y0 + r - cy
                } else if cy > y1 - r {
                    cy - (y1 - r)
                } else {
                    0.0
                };
                if qx * qx + qy * qy > r * r {
                    continue;
                }
                self.px[y * n + x] = (color, 1.0);
            }
        }
    }
    /// Herunterrechnen auf die Zielgröße: Farbe gemittelt, Deckung als Alpha
    fn finish(self) -> Vec<u32> {
        let size = self.n / SS;
        let mut out = vec![0u32; size * size];
        for y in 0..size {
            for x in 0..size {
                let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for sy in 0..SS {
                    for sx in 0..SS {
                        let (c, cov) = self.px[(y * SS + sy) * self.n + x * SS + sx];
                        r += ((c >> 16) & 0xFF) as f32 * cov;
                        g += ((c >> 8) & 0xFF) as f32 * cov;
                        b += (c & 0xFF) as f32 * cov;
                        a += cov;
                    }
                }
                if a > 0.0 {
                    let alpha = (a / (SS * SS) as f32 * 255.0).round() as u32;
                    out[y * size + x] = alpha << 24 | ((r / a) as u32) << 16 | ((g / a) as u32) << 8 | (b / a) as u32;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbole_haben_deckung_und_groesse() {
        for k in [Kind::Folder, Kind::FolderOpen, Kind::Drive, Kind::File, Kind::Program] {
            let px = render(&k, 16);
            assert_eq!(px.len(), 256);
            assert!(px.iter().any(|p| p >> 24 == 255), "{k:?} hat keine deckenden Pixel");
            assert!(px.iter().any(|p| p >> 24 == 0), "{k:?} hat keinen durchsichtigen Rand");
        }
        assert_eq!(kind_for("C:\\", true, false), Kind::Drive);
        assert_eq!(kind_for("C:\\x\\a.EXE", false, false), Kind::OwnIcon("c:\\x\\a.exe".into()));
        assert_eq!(kind_for("C:\\x", true, true), Kind::FolderOpen);
    }
}
