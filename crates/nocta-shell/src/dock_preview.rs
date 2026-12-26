//! Fenstervorschau am Dock (D-184): Steht der Zeiger auf einer laufenden App, zeigt eine
//! Glaskachel jedes ihrer Fenster mit Symbol, Titel und ×. Die Live-Bilder in den Feldern legt
//! der Compositor darüber (`dock_preview` in nocta-compositor), hier entstehen Maße und Rahmen.

use crate::canvas::{fade, Canvas, Rect};
use crate::text::Weight;
use nocta_design::tokens;
use nocta_i18n::tr;
use tiny_skia::Pixmap;

/// Kantenlänge des App-Symbols neben dem Titel (logisch)
pub const ICON: i32 = 16;
/// Größtes Feld für ein Fensterbild
const THUMB: (i32, i32) = (232, 144);
/// Verkleinerungen, wenn viele Fenster offen sind
const STEPS: [f32; 4] = [1.0, 0.8, 0.62, 0.48];
const HEAD: i32 = 30;
const CELL_PAD: i32 = 8;
const CLOSE: f32 = 20.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Kennung des Fensters im Compositor
    pub id: u64,
    pub title: String,
    pub minimized: bool,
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    /// Gezeigte Fenster (weniger als offen nur, wenn selbst die kleinsten nicht alle passen)
    pub n: usize,
    cols: usize,
    thumb: (i32, i32),
    pub size: (i32, i32),
}

fn gaps() -> (i32, i32) {
    let t = tokens();
    (t.spacing("sm") as i32, t.spacing("xs") as i32)
}

impl Grid {
    /// `n` Fenster in höchstens `area`; am seitlichen Dock (`upright`) untereinander
    pub fn new(n: usize, area: (i32, i32), upright: bool) -> Grid {
        let (pad, gap) = gaps();
        let mut last = Grid::default();
        for s in STEPS {
            let thumb = ((THUMB.0 as f32 * s) as i32, (THUMB.1 as f32 * s) as i32);
            let (cw, ch) = (thumb.0 + 2 * CELL_PAD, thumb.1 + HEAD + CELL_PAD);
            let fit = |room: i32, cell: i32| ((room - 2 * pad + gap) / (cell + gap)).max(1) as usize;
            let (max_cols, max_rows) = (fit(area.0, cw), fit(area.1, ch));
            let shown = n.min(max_cols * max_rows);
            let cols = if upright { shown.div_ceil(max_rows) } else { shown.min(max_cols) }.max(1);
            let rows = shown.div_ceil(cols).max(1);
            let len = |k: usize, cell: i32| k as i32 * (cell + gap) - gap + 2 * pad;
            last = Grid { n: shown, cols, thumb, size: (len(cols, cw), len(rows, ch)) };
            if shown == n {
                break;
            }
        }
        last
    }

    fn cell(&self, i: usize) -> Rect {
        let (pad, gap) = gaps();
        let (cw, ch) = (self.thumb.0 + 2 * CELL_PAD, self.thumb.1 + HEAD + CELL_PAD);
        let (c, r) = ((i % self.cols) as i32, (i / self.cols) as i32);
        Rect::new((pad + c * (cw + gap)) as f32, (pad + r * (ch + gap)) as f32, cw as f32, ch as f32)
    }

    /// Feld für das Bild von Fenster `i` (x, y, Breite, Höhe)
    pub fn thumb(&self, i: usize) -> [i32; 4] {
        let c = self.cell(i);
        [c.x as i32 + CELL_PAD, c.y as i32 + HEAD, self.thumb.0, self.thumb.1]
    }

    fn close(&self, i: usize) -> Rect {
        let c = self.cell(i);
        Rect::new(c.x + c.w - CELL_PAD as f32 - CLOSE + 2.0, c.y + (HEAD as f32 - CLOSE) / 2.0, CLOSE, CLOSE)
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<Hit> {
        let (x, y) = (x as f32, y as f32);
        let i = (0..self.n).find(|i| self.cell(*i).has(x, y))?;
        Some(if self.close(i).grow(3.0).has(x, y) { Hit::Close(i) } else { Hit::Window(i) })
    }
}

/// Rahmen, Symbole, Titel und × (Grund transparent; Glas und Fensterbilder vom Compositor).
/// `glow`: Hover-Anteil je Fenster, 0..1.
pub fn render(cells: &[Cell], grid: &Grid, hover: Option<Hit>, glow: &[f32], icon: Option<&Pixmap>, k: f32) -> Canvas {
    let t = tokens();
    let mut cv = Canvas::new(grid.size.0 as f32, grid.size.1 as f32, k);
    let (lg, md, body) = (t.radius("lg") as f32, t.radius("md") as f32, t.typography.size_body as f32);
    for (i, w) in cells.iter().enumerate().take(grid.n) {
        let (c, on) = (grid.cell(i), glow.get(i).copied().unwrap_or(0.0));
        if on > 0.0 {
            cv.rrect(c, lg, fade(t.color("state-hover"), on));
        }
        let [x, y, tw, th] = grid.thumb(i).map(|v| v as f32);
        cv.rrect(Rect::new(x, y, tw, th), md, fade(t.color("surface-sunken"), 0.55));
        let (cy, side) = (c.y + HEAD as f32 / 2.0, ICON as f32);
        let mut left = x;
        if let Some(p) = icon {
            cv.image(p, Rect::new(x, cy - side / 2.0, side, side), 0.0, if w.minimized { 0.55 } else { 1.0 });
            left += side + 6.0;
        }
        let close = grid.close(i);
        let ink = t.color(if w.minimized { "text-tertiary" } else { "text-primary" });
        let title = if w.minimized { format!("{} · {}", tr("minimiert"), w.title) } else { w.title.clone() };
        let title = cv.ellipsize(&title, body, Weight::Medium, close.x - 4.0 - left);
        cv.text(&title, body, Weight::Medium, left, cy, ink);
        // × erst, wenn der Zeiger auf dem Fenster steht
        if on > 0.0 {
            let hot = hover == Some(Hit::Close(i));
            if hot {
                cv.circle(close.cx(), close.cy(), CLOSE / 2.0, t.color("danger"));
            }
            let ink = fade(t.color(if hot { "text-on-danger" } else { "text-primary" }), on);
            let (x, y, a) = (close.cx(), close.cy(), 3.6);
            cv.line(&[(x - a, y - a), (x + a, y + a)], 1.5, ink);
            cv.line(&[(x - a, y + a), (x + a, y - a)], 1.5, ink);
        }
    }
    cv
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_grows_shrinks_and_stays_on_the_screen() {
        let area = (1900, 900);
        let one = Grid::new(1, area, false);
        let three = Grid::new(3, area, false);
        assert_eq!((one.n, one.thumb), (1, THUMB));
        assert!(three.size.0 > 2 * one.size.0 && three.size.1 == one.size.1, "nebeneinander");
        let side = Grid::new(3, area, true);
        assert!(side.size.0 == one.size.0 && side.size.1 > 2 * one.size.1, "am seitlichen Dock untereinander");
        for (n, area) in [(9, (1000, 500)), (40, (1000, 500)), (500, (1000, 500)), (12, (600, 800))] {
            for upright in [false, true] {
                let g = Grid::new(n, area, upright);
                assert!(g.size.0 <= area.0 && g.size.1 <= area.1, "{n} in {area:?}: {g:?}");
                assert!(g.n > 0 && g.n <= n);
            }
        }
        assert_eq!(Grid::new(9, (1000, 500), false).n, 9, "kleiner statt weggelassen");
    }

    #[test]
    fn close_button_and_window_are_told_apart() {
        let g = Grid::new(2, (1900, 900), false);
        let [x, y, w, h] = g.thumb(1);
        assert_eq!(g.hit((x + w / 2) as f64, (y + h / 2) as f64), Some(Hit::Window(1)));
        let c = g.close(1);
        assert_eq!(g.hit(c.cx() as f64, c.cy() as f64), Some(Hit::Close(1)));
        assert_eq!(g.hit(1.0, 1.0), None);
        // × nur auf dem Fenster unter dem Zeiger
        let cells = [1, 2].map(|id| Cell { id, title: "Titel".into(), minimized: id == 2 });
        let cv = render(&cells, &g, None, &[1.0, 0.0], None, 1.0);
        let at = |i: usize| cv.pm.pixel(g.close(i).cx() as u32, g.close(i).cy() as u32).unwrap().alpha();
        assert!(at(0) > at(1) && at(1) == 0);
    }
}
