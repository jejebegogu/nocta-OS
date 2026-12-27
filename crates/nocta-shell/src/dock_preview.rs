//! Fenstervorschau am Dock (D-188): Steht der Zeiger auf einer laufenden App, zeigt eine
//! Glaskachel jedes ihrer Fenster mit Symbol, Titel und ×. Die Live-Bilder in den Feldern legt
//! der Compositor darüber (`dock_preview` in nocta-compositor), hier entstehen Maße und Rahmen.

use crate::canvas::{fade, Canvas, Rect};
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
const HEAD: i32 = 28;
/// Rand der Karte und der Zelle; zusammen der gleichmäßige Rand um ein Bild
const PAD: i32 = 2;
const CELL_PAD: i32 = 4;
/// Schmalste Zelle, damit auch über einem hohen Fenster ein Titel Platz hat
const MIN_CELL: i32 = 148;
const CLOSE: f32 = 20.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Kennung des Fensters im Compositor
    pub id: u64,
    pub title: String,
    pub minimized: bool,
    /// Größe des Fensters (logisch)
    pub size: (i32, i32),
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
    /// Zelle und Bild, je x, y, Breite, Höhe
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
    /// Fenster der Größen `wins` in höchstens `area`; am seitlichen Dock (`upright`) untereinander
    pub fn new(wins: &[(i32, i32)], area: (i32, i32), upright: bool) -> Grid {
        let mut last = Grid::default();
        for s in STEPS {
            last = Grid::arrange(wins, area, upright, s);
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

    fn arrange(wins: &[(i32, i32)], area: (i32, i32), upright: bool, s: f32) -> Grid {
        let max = if upright { COLUMN } else { ROW };
        let max = (max.0 as f32 * s, max.1 as f32 * s);
        // `along`: in Reihenrichtung, `across`: quer dazu
        let turn = |(a, b): (i32, i32)| if upright { (b, a) } else { (a, b) };
        let room = turn((area.0 - 2 * PAD, area.1 - 2 * PAD));
        let thumbs: Vec<(i32, i32)> = wins.iter().map(|w| fit(*w, max)).collect();
        let cell = |t: (i32, i32)| turn(((t.0 + 2 * CELL_PAD).max(MIN_CELL), t.1 + HEAD + CELL_PAD));
        // Reihen füllen, bis die nächste Zelle nicht mehr passt
        let mut lines: Vec<(std::ops::Range<usize>, i32, i32)> = Vec::new();
        let mut used = 0;
        for (i, t) in thumbs.iter().enumerate() {
            let (along, across) = cell(*t);
            match lines.last_mut().filter(|l| l.1 + PAD + along <= room.0) {
                Some(l) => *l = (l.0.start..i + 1, l.1 + PAD + along, l.2.max(across)),
                None => {
                    used = lines.iter().map(|l| l.2 + PAD).sum();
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
        let mut y = PAD;
        for (range, len, across) in &lines {
            let mut x = PAD + (long - len) / 2;
            for t in &thumbs[range.clone()] {
                let along = cell(*t).0;
                let ((cx, cy), (cw, ch)) = (turn((x, y)), turn((along, *across)));
                let tx = cx + (cw - t.0) / 2;
                let ty = cy + HEAD + (ch - HEAD - CELL_PAD - t.1) / 2;
                cells.push(([cx, cy, cw, ch], [tx, ty, t.0, t.1]));
                x += along + PAD;
            }
            y += across + PAD;
        }
        Grid { cells, size: turn((long + 2 * PAD, y)) }
    }

    fn cell(&self, i: usize) -> Rect {
        let [x, y, w, h] = self.cells[i].0.map(|v| v as f32);
        Rect::new(x, y, w, h)
    }

    /// Feld für das Bild von Fenster `i` (x, y, Breite, Höhe)
    pub fn thumb(&self, i: usize) -> [i32; 4] {
        self.cells[i].1
    }

    /// Eckenradius der Bilder: folgt der Rundung der Karte
    pub fn radius() -> i32 {
        tokens().radius("xl") as i32 - PAD - CELL_PAD
    }

    fn close(&self, i: usize) -> Rect {
        let c = self.cell(i);
        Rect::new(c.x + c.w - CLOSE - 5.0, c.y + (HEAD as f32 - CLOSE) / 2.0, CLOSE, CLOSE)
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<Hit> {
        let (x, y) = (x as f32, y as f32);
        let i = (0..self.len()).find(|i| self.cell(*i).has(x, y))?;
        Some(if self.close(i).grow(3.0).has(x, y) { Hit::Close(i) } else { Hit::Window(i) })
    }
}

/// Rahmen, Symbole, Titel und × (Grund transparent; Glas und Fensterbilder vom Compositor).
/// `glow`: Hover-Anteil je Fenster, 0..1.
pub fn render(cells: &[Cell], grid: &Grid, hover: Option<Hit>, glow: &[f32], icon: Option<&Pixmap>, k: f32) -> Canvas {
    let t = tokens();
    let mut cv = Canvas::new(grid.size.0 as f32, grid.size.1 as f32, k);
    let (round, body) = (Grid::radius() as f32, t.typography.size_body as f32);
    for (i, w) in cells.iter().enumerate().take(grid.len()) {
        let (c, on) = (grid.cell(i), glow.get(i).copied().unwrap_or(0.0));
        if on > 0.0 {
            cv.rrect(c, round + CELL_PAD as f32, fade(t.color("state-hover"), on));
        }
        let [x, y, tw, th] = grid.thumb(i).map(|v| v as f32);
        cv.rrect(Rect::new(x, y, tw, th), round.min(tw / 2.0).min(th / 2.0), fade(t.color("surface-sunken"), 0.55));
        let (cy, side) = (c.y + HEAD as f32 / 2.0, ICON as f32);
        let mut left = c.x + 10.0;
        if let Some(p) = icon {
            cv.image(p, Rect::new(left, cy - side / 2.0, side, side), 0.0, if w.minimized { 0.55 } else { 1.0 });
            left += side + 6.0;
        }
        let close = grid.close(i);
        let ink = t.color(if w.minimized { "text-tertiary" } else { "text-primary" });
        let title = if w.minimized { format!("{} · {}", w.title, tr("minimiert")) } else { w.title.clone() };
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

    const WIDE: (i32, i32) = (3440, 1350);
    const NORMAL: (i32, i32) = (1920, 1000);
    const TALL: (i32, i32) = (500, 1300);

    #[test]
    fn thumbs_follow_the_shape_of_their_window_with_an_even_border() {
        for win in [WIDE, NORMAL] {
            for upright in [false, true] {
                let g = Grid::new(&[win], (1900, 900), upright);
                let [x, y, w, h] = g.thumb(0);
                let want = win.0 as f32 / win.1 as f32;
                assert!((w as f32 / h as f32 - want).abs() < 0.03, "{win:?}: {w}×{h}");
                let rand = PAD + CELL_PAD;
                assert_eq!((x, g.size.0 - x - w, g.size.1 - y - h), (rand, rand, rand), "Rand rundum gleich");
            }
        }
        // Hohes Fenster: ganz zu sehen, mittig, Karte breit genug für den Titel
        let g = Grid::new(&[TALL], (1900, 900), false);
        let [x, _, w, h] = g.thumb(0);
        assert!(h == ROW.1 && w < 70 && g.size.0 == MIN_CELL + 2 * PAD);
        assert!((x + w / 2 - g.size.0 / 2).abs() <= 1);
        assert_eq!(Grid::new(&[(90, 60)], (1900, 900), false).thumb(0)[2..], [90, 60], "nie vergrößert");
    }

    #[test]
    fn grid_grows_shrinks_and_stays_on_the_screen() {
        let area = (1900, 900);
        let mixed = [WIDE, NORMAL, TALL];
        let (row, column) = (Grid::new(&mixed, area, false), Grid::new(&mixed, area, true));
        assert!((0..2).all(|i| row.cell(i).x + row.cell(i).w < row.cell(i + 1).x), "nebeneinander");
        assert!((0..2).all(|i| column.cell(i).y + column.cell(i).h < column.cell(i + 1).y), "untereinander");
        for (n, area) in [(9, (1000, 500)), (40, (1000, 500)), (500, (1000, 500)), (12, (600, 800))] {
            for upright in [false, true] {
                let wins: Vec<_> = (0..n).map(|i| mixed[i % 3]).collect();
                let g = Grid::new(&wins, area, upright);
                assert!(g.size.0 <= area.0 && g.size.1 <= area.1, "{n} in {area:?}: {:?}", g.size);
                assert!(!g.is_empty() && g.len() <= n);
                for i in 0..g.len() {
                    let c = g.cell(i);
                    assert!(c.x >= 0.0 && c.x + c.w <= g.size.0 as f32 && c.y + c.h <= g.size.1 as f32);
                }
            }
        }
        assert_eq!(Grid::new(&[NORMAL; 9], (1000, 500), false).len(), 9, "kleiner statt weggelassen");
    }

    #[test]
    fn close_button_and_window_are_told_apart() {
        let g = Grid::new(&[NORMAL, NORMAL], (1900, 900), false);
        let [x, y, w, h] = g.thumb(1);
        assert_eq!(g.hit((x + w / 2) as f64, (y + h / 2) as f64), Some(Hit::Window(1)));
        let c = g.close(1);
        assert_eq!(g.hit(c.cx() as f64, c.cy() as f64), Some(Hit::Close(1)));
        assert_eq!(g.hit(1.0, 1.0), None);
        // × nur auf dem Fenster unter dem Zeiger
        let cells = [1, 2].map(|id| Cell { id, title: "Titel".into(), minimized: id == 2, size: NORMAL });
        let cv = render(&cells, &g, None, &[1.0, 0.0], None, 1.0);
        let at = |i: usize| cv.pm.pixel(g.close(i).cx() as u32, g.close(i).cy() as u32).unwrap().alpha();
        assert!(at(0) > at(1) && at(1) == 0);
    }
}
