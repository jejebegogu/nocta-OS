//! Fenstervorschau am Dock (D-188): Steht der Zeiger auf einer laufenden App, schwebt jedes ihrer
//! Fenster als Live-Bild über dem Dock, darüber eine Glas-Pille mit Symbol, Titel und ×. Bilder
//! und Glas legt der Compositor unter diese Fläche (`dock_preview` in nocta-compositor), hier
//! entstehen Maße, Schrift und Kanten.

use crate::canvas::{fade, mix, Canvas, Rect};
use crate::dock::Pill;
use crate::text::Weight;
use nocta_design::tokens;
use nocta_i18n::tr;
use tiny_skia::Pixmap;

/// Kantenlänge des App-Symbols neben dem Titel (logisch)
pub const ICON: i32 = 16;
/// Größtes Bild eines Fensters: unten gleich hoch nebeneinander, an der Seite gleich breit
/// untereinander. Das Bild behält das Seitenverhältnis seines Fensters.
const ROW: (i32, i32) = (380, 160);
const COLUMN: (i32, i32) = (280, 180);
/// Verkleinerungen, wenn viele Fenster offen sind
const STEPS: [f32; 4] = [1.0, 0.8, 0.62, 0.48];
/// Höhe der Pille
const PILL: i32 = 30;
/// Abstand zwischen den Fenstern
const SPACE: i32 = 14;
/// Breiteste Pille über einem schmalen Fenster
const NARROW: i32 = 200;
/// Abstand der Pille zum Bild; negativ: Sie sitzt halb auf seiner Oberkante
fn gap(style: Pill) -> i32 {
    match style {
        Pill::Float => tokens().spacing("sm") as i32,
        Pill::Edge => -PILL / 2,
    }
}
const CLOSE: f32 = 20.0;
/// Innenabstand der Pille links und rechts vom ×
const EDGE: f32 = 11.0;
const CLOSE_EDGE: f32 = 5.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Kennung des Fensters im Compositor
    pub id: u64,
    pub title: String,
    pub minimized: bool,
    /// Größe des Fensters (logisch)
    pub size: (i32, i32),
}

impl Cell {
    fn label(&self) -> String {
        if self.minimized {
            format!("{} · {}", self.title, tr("minimiert"))
        } else {
            self.title.clone()
        }
    }

    /// Breite der Pille, in die der ganze Titel passt
    fn pill(&self) -> i32 {
        let body = tokens().typography.size_body as f32;
        let text = Canvas::new(1.0, 1.0, 1.0).width(&self.label(), body, Weight::Medium);
        (EDGE + ICON as f32 + 7.0 + text + 6.0 + CLOSE + CLOSE_EDGE).ceil() as i32 + 1
    }
}

/// Was unter dem Zeiger liegt
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Window(usize),
    Close(usize),
}

impl Hit {
    pub fn cell(self) -> usize {
        match self {
            Hit::Window(i) | Hit::Close(i) => i,
        }
    }
}

/// Aufteilung der Kachel, alles logisch
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    /// Gezeigte Fenster (weniger als offen nur, wenn selbst die kleinsten nicht alle passen):
    /// Bild und Pille, je x, y, Breite, Höhe
    cells: Vec<([i32; 4], [i32; 4])>,
    pub size: (i32, i32),
}

/// Bildgröße für ein Fenster: ganz in `max`, Seitenverhältnis bleibt, nie vergrößert
fn fit(win: (i32, i32), max: (f32, f32)) -> (i32, i32) {
    let (w, h) = (win.0.max(1) as f32, win.1.max(1) as f32);
    let f = (max.0 / w).min(max.1 / h).min(1.0);
    (((w * f).round() as i32).max(1), ((h * f).round() as i32).max(1))
}

impl Grid {
    /// Fenster in höchstens `area`; am seitlichen Dock (`upright`) untereinander
    pub fn new(wins: &[Cell], area: (i32, i32), upright: bool, style: Pill) -> Grid {
        let mut last = Grid::default();
        for s in STEPS {
            last = Grid::arrange(wins, area, upright, gap(style), s);
            if last.cells.len() == wins.len() {
                break;
            }
        }
        last
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    fn arrange(wins: &[Cell], area: (i32, i32), upright: bool, gap: i32, s: f32) -> Grid {
        let max = if upright { COLUMN } else { ROW };
        let max = (max.0 as f32 * s, max.1 as f32 * s);
        // `along`: in Reihenrichtung, `across`: quer dazu
        let turn = |(a, b): (i32, i32)| if upright { (b, a) } else { (a, b) };
        let room = turn(area);
        let thumbs: Vec<(i32, i32)> = wins.iter().map(|w| fit(w.size, max)).collect();
        // Nie breiter als das Bild, über schmalen Fenstern aber so breit, dass etwas zu lesen ist
        let pills: Vec<i32> = wins.iter().zip(&thumbs).map(|(w, t)| w.pill().min((t.0 - 16).max(NARROW))).collect();
        let cell = |i: usize| turn((thumbs[i].0.max(pills[i]), PILL + gap + thumbs[i].1));
        // Reihen füllen, bis die nächste Zelle nicht mehr passt
        let mut lines: Vec<(std::ops::Range<usize>, i32, i32)> = Vec::new();
        let mut used = 0;
        for i in 0..wins.len() {
            let (along, across) = cell(i);
            match lines.last_mut().filter(|l| l.1 + SPACE + along <= room.0) {
                Some(l) => *l = (l.0.start..i + 1, l.1 + SPACE + along, l.2.max(across)),
                None => {
                    used = lines.iter().map(|l| l.2 + SPACE).sum();
                    lines.push((i..i + 1, along, across));
                }
            }
            let l = lines.last().unwrap();
            if used + l.2 > room.1 && lines.len() > 1 {
                lines.pop();
                break;
            }
        }
        let long = lines.iter().map(|l| l.1).max().unwrap_or(0);
        let mut cells = Vec::new();
        let mut y = 0;
        for (range, len, across) in &lines {
            let mut x = (long - len) / 2;
            for i in range.clone() {
                let (t, pill, along) = (thumbs[i], pills[i], cell(i).0);
                let ((cx, cy), (cw, ch)) = (turn((x, y)), turn((along, *across)));
                // Bilder stehen auf einer Linie, die Pille folgt ihrem Bild
                let ty = cy + ch - t.1;
                let image = [cx + (cw - t.0) / 2, ty, t.0, t.1];
                cells.push((image, [cx + (cw - pill) / 2, ty - gap - PILL, pill, PILL]));
                x += along + SPACE;
            }
            y += across + SPACE;
        }
        Grid { cells, size: turn((long, (y - SPACE).max(0))) }
    }

    /// Bild, Pille und die Lücke dazwischen: Auf dem Weg zum × bleibt das Fenster gewählt
    fn cell(&self, i: usize) -> Rect {
        let (t, p) = self.cells[i];
        let (x, r) = (t[0].min(p[0]), (t[0] + t[2]).max(p[0] + p[2]));
        Rect::new(x as f32, p[1] as f32, (r - x) as f32, (t[1] + t[3] - p[1]) as f32)
    }

    /// Feld für das Bild von Fenster `i` (x, y, Breite, Höhe)
    pub fn thumb(&self, i: usize) -> [i32; 4] {
        self.cells[i].0
    }

    /// Pille über Fenster `i`
    pub fn pill(&self, i: usize) -> [i32; 4] {
        self.cells[i].1
    }

    /// Eckenradius der Bilder: wie bei den Fenstern selbst
    pub fn radius() -> i32 {
        tokens().radius("lg") as i32
    }

    fn close(&self, i: usize) -> Rect {
        let [x, y, w, h] = self.pill(i).map(|v| v as f32);
        Rect::new(x + w - CLOSE - CLOSE_EDGE, y + (h - CLOSE) / 2.0, CLOSE, CLOSE)
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<Hit> {
        let (x, y) = (x as f32, y as f32);
        let i = (0..self.len()).find(|i| self.cell(*i).has(x, y))?;
        Some(if self.close(i).grow(3.0).has(x, y) { Hit::Close(i) } else { Hit::Window(i) })
    }
}

/// Kanten, Symbole, Titel und × (Grund transparent; Glas und Fensterbilder vom Compositor).
/// `glow`: Hover-Anteil je Fenster, 0..1.
pub fn render(cells: &[Cell], grid: &Grid, hover: Option<Hit>, glow: &[f32], icon: Option<&Pixmap>, k: f32) -> Canvas {
    let t = tokens();
    let mut cv = Canvas::new(grid.size.0 as f32, grid.size.1 as f32, k);
    let body = t.typography.size_body as f32;
    for (i, w) in cells.iter().enumerate().take(grid.len()) {
        let on = glow.get(i).copied().unwrap_or(0.0);
        let [x, y, tw, th] = grid.thumb(i).map(|v| v as f32);
        let round = (Grid::radius() as f32).min(tw / 2.0).min(th / 2.0);
        // Feine Kante um das Bild, unter dem Zeiger in der Akzentfarbe
        let image = Rect::new(x, y, tw, th);
        cv.outline(image, round, 1.0, t.color("border"));
        if on > 0.0 {
            cv.outline(image, round, 1.5, fade(t.color("accent"), on));
        }
        let [px, py, pw, ph] = grid.pill(i).map(|v| v as f32);
        cv.erase(Rect::new(px, py, pw, ph), ph / 2.0);
        if on > 0.0 {
            cv.rrect(Rect::new(px, py, pw, ph), ph / 2.0, fade(t.color("state-hover"), on));
        }
        let (cy, side) = (py + ph / 2.0, ICON as f32);
        let mut left = px + EDGE;
        if let Some(p) = icon {
            cv.image(p, Rect::new(left, cy - side / 2.0, side, side), 0.0, if w.minimized { 0.55 } else { 1.0 });
            left += side + 7.0;
        }
        let close = grid.close(i);
        let ink = t.color(if w.minimized { "text-secondary" } else { "text-primary" });
        let title = cv.ellipsize(&w.label(), body, Weight::Medium, close.x - 4.0 - left);
        cv.text(&title, body, Weight::Medium, left, cy, ink);
        let hot = hover == Some(Hit::Close(i));
        if hot {
            cv.circle(close.cx(), close.cy(), CLOSE / 2.0, t.color("danger"));
        }
        let ink = if hot { t.color("text-on-danger") } else { mix(t.color("text-secondary"), t.color("text-primary"), on) };
        let (x, y, a) = (close.cx(), close.cy(), 3.6);
        cv.line(&[(x - a, y - a), (x + a, y + a)], 1.5, ink);
        cv.line(&[(x - a, y + a), (x + a, y - a)], 1.5, ink);
    }
    cv
}

#[cfg(test)]
mod tests {
    use super::*;
    use Pill::{Edge, Float};

    const WIDE: (i32, i32) = (3440, 1350);
    const NORMAL: (i32, i32) = (1920, 1000);
    const TALL: (i32, i32) = (500, 1300);

    fn win(size: (i32, i32)) -> Cell {
        Cell { id: 1, title: "Titel".into(), minimized: false, size }
    }

    #[test]
    fn thumbs_follow_the_shape_of_their_window_and_carry_a_pill() {
        for size in [WIDE, NORMAL] {
            for upright in [false, true] {
                let g = Grid::new(&[win(size)], (1900, 900), upright, Float);
                let [x, y, w, h] = g.thumb(0);
                let want = size.0 as f32 / size.1 as f32;
                assert!((w as f32 / h as f32 - want).abs() < 0.03, "{size:?}: {w}×{h}");
                assert_eq!((x, g.size.0 - w, g.size.1 - y - h), (0, 0, 0), "kein Rand um das Bild");
                let [px, py, pw, ph] = g.pill(0);
                assert_eq!((py, ph, py + ph + gap(Float)), (0, PILL, y), "Pille über dem Bild");
                assert!(pw < w && (px + pw / 2 - w / 2).abs() <= 1, "nur so breit wie nötig und mittig");
            }
        }
        // Auf der Kante: ragt halb ins Bild und spart Höhe
        let g = Grid::new(&[win(NORMAL)], (1900, 900), false, Edge);
        assert_eq!((g.pill(0)[1], g.thumb(0)[1]), (0, PILL / 2));
        // Hohes Fenster: ganz zu sehen, die Pille darf breiter sein als das Bild
        let mut tall = win(TALL);
        tall.title = "Ein ziemlich langer Titel für so ein schmales Fenster".into();
        let g = Grid::new(&[tall], (1900, 900), false, Float);
        let [x, _, w, h] = g.thumb(0);
        assert!(h == ROW.1 && w < 70 && g.size.0 == NARROW);
        assert!((x + w / 2 - g.size.0 / 2).abs() <= 1);
        assert_eq!(Grid::new(&[win((90, 60))], (1900, 900), false, Float).thumb(0)[2..], [90, 60], "nie vergrößert");
    }

    #[test]
    fn grid_grows_shrinks_and_stays_on_the_screen() {
        let area = (1900, 900);
        let mixed = [WIDE, NORMAL, TALL].map(win);
        let (row, column) = (Grid::new(&mixed, area, false, Float), Grid::new(&mixed, area, true, Float));
        assert!((0..2).all(|i| row.cell(i).x + row.cell(i).w < row.cell(i + 1).x), "nebeneinander");
        assert!((0..2).all(|i| column.cell(i).y + column.cell(i).h < column.cell(i + 1).y), "untereinander");
        for (n, area) in [(9, (1000, 500)), (40, (1000, 500)), (500, (1000, 500)), (12, (600, 800))] {
            for upright in [false, true] {
                let wins: Vec<_> = (0..n).map(|i| mixed[i % 3].clone()).collect();
                let g = Grid::new(&wins, area, upright, Float);
                assert!(g.size.0 <= area.0 && g.size.1 <= area.1, "{n} in {area:?}: {:?}", g.size);
                assert!(!g.is_empty() && g.len() <= n);
                for i in 0..g.len() {
                    let c = g.cell(i);
                    assert!(c.x >= 0.0 && c.x + c.w <= g.size.0 as f32 && c.y + c.h <= g.size.1 as f32);
                }
            }
        }
        assert_eq!(Grid::new(&vec![win(NORMAL); 9], (1000, 500), false, Float).len(), 9, "kleiner statt weggelassen");
    }

    #[test]
    fn close_button_and_window_are_told_apart() {
        for style in [Float, Edge] {
            told_apart(style);
        }
    }

    fn told_apart(style: Pill) {
        let cells = [1, 2].map(|id| Cell { id, minimized: id == 2, ..win(NORMAL) });
        let g = Grid::new(&cells, (1900, 900), false, style);
        let [x, y, w, h] = g.thumb(1);
        assert_eq!(g.hit((x + w / 2) as f64, (y + h / 2) as f64), Some(Hit::Window(1)));
        let c = g.close(1);
        assert_eq!(g.hit(c.cx() as f64, c.cy() as f64), Some(Hit::Close(1)));
        // Auf dem Weg vom Bild zur Pille bleibt das Fenster gewählt, zwischen den Fenstern ist nichts
        assert_eq!(g.hit(c.cx() as f64, (PILL + gap(style).max(0) / 2) as f64), Some(Hit::Window(1)));
        assert_eq!(g.hit((x - SPACE / 2) as f64, (y + 9) as f64), None);
        // Die Kante des Bildes läuft nicht durch die Pille; Bild und Lücke bleiben durchsichtig
        let cv = render(&cells, &g, None, &[1.0, 0.0], None, 1.0);
        let at = |x: i32, y: i32| cv.pm.pixel(x as u32, y as u32).unwrap().alpha();
        assert!(at(x + w / 2, y + h / 2) == 0 && at(x + w / 2, y + h - 1) > 0);
        assert!(at(c.cx() as i32, c.cy() as i32) > 0, "× immer zu sehen");
    }
}
