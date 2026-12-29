//! Bearbeiten direkt an der Leiste (Rechtsklick → „Leiste anpassen“, wie beim Dock): Tafel unter der
//! Leiste mit dem Vorrat. Der ist unerschöpflich: Was herausgezogen wurde, ploppt dort wieder auf.
//! Verschieben und Entfernen geht an der Leiste selbst (`nocta-panel`); jede Änderung gilt sofort.

use crate::bar::{self, Widget};
use crate::canvas::{fade, Canvas, Fx, Rect, Ui};
use crate::text::Weight;
use nocta_design::motion::Anim;
use nocta_design::tokens;
use nocta_i18n::tr;
use std::collections::HashMap;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Done,
    Add(Widget),
    /// Automatisch verstecken an oder aus
    Hide(bool),
    /// Seite „Leiste“ in den Einstellungen
    More,
}

const PAD: f32 = 20.0;
const HEAD: f32 = 74.0;
const COLS: usize = 6;
const CELL: (f32, f32) = (112.0, 70.0);
const FOOT: f32 = 58.0;
pub const WIDTH: i32 = 712;

pub fn height() -> i32 {
    (HEAD + Widget::ALL.len().div_ceil(COLS) as f32 * CELL.1 + FOOT) as i32
}

#[derive(Default)]
pub struct Panel {
    pub offers: Vec<Widget>,
    pub autohide: bool,
    /// Die Leiste hatte für den letzten Baustein keinen Platz
    pub full: bool,
    pub fx: Fx<Hit>,
    pub hits: Vec<(Rect, Hit)>,
    /// Baustein, der gerade unter dem Zeiger hängt, und wo
    pub carried: Option<(Widget, f32, f32)>,
    pops: HashMap<Widget, Anim>,
    /// Beispiele in Gerätepixeln und für welchen Faktor sie gezeichnet sind
    pictures: HashMap<Widget, Pixmap>,
    drawn: f32,
}

impl Panel {
    /// Der Nachschub ploppt auf
    pub fn pop(&mut self, w: Widget) {
        let m = &tokens().motion;
        self.pops.insert(w, Anim::new(0.0, 1.0, m.slow, m.ease_spring));
    }

    pub fn render(&mut self, k: f32) -> Canvas {
        let t = tokens();
        let (ink, dim) = (t.color("text-primary"), t.color("text-secondary"));
        let body = t.typography.size_body as f32;
        let small = t.typography.size_caption as f32;
        let w = WIDTH as f32;
        let mut cv = Canvas::new(w, height() as f32, k);
        self.fx.begin();
        if self.drawn != k {
            self.drawn = k;
            self.pictures.clear();
        }
        self.pops.retain(|_, a| !a.done());
        self.fx.moving |= !self.pops.is_empty();
        let mut ui = Ui { c: &mut cv, fx: &mut self.fx, hits: Vec::new() };

        ui.c.text(tr("Leiste anpassen"), t.typography.size_title as f32, Weight::SemiBold, PAD, 28.0, ink);
        let (hint, color) = if self.full {
            (tr("Die Leiste ist voll. Erst etwas mit × entfernen."), t.color("warning"))
        } else {
            (tr("In der Leiste ziehen zum Verschieben, × entfernt. Von hier beliebig oft hochziehen."), dim)
        };
        ui.c.text(hint, body, Weight::Medium, PAD, 50.0, color);
        ui.pill(Rect::new(w - PAD - 92.0, 20.0, 92.0, 34.0), tr("Fertig"), Hit::Done, true);

        let x0 = (w - COLS as f32 * CELL.0) / 2.0;
        for (n, o) in self.offers.iter().enumerate() {
            let cell = Rect::new(x0 + (n % COLS) as f32 * CELL.0, HEAD + (n / COLS) as f32 * CELL.1, CELL.0, CELL.1);
            ui.zone(cell, Hit::Add(*o));
            let (hv, pr) = (ui.fx.hovered(Hit::Add(*o)), ui.fx.press(Hit::Add(*o)));
            let gone = self.carried.is_some_and(|c| c.0 == *o);
            let pop = self.pops.get(o).map_or(1.0, |a| a.value());
            if !gone && pop > 0.01 {
                let img = self.pictures.entry(*o).or_insert_with(|| bar::preview(*o, k));
                chip(ui.c, img, (cell.cx(), cell.y + 26.0), pop * (1.0 + 0.04 * hv - 0.06 * pr), hv, false);
            }
            let label = ui.c.ellipsize(o.name(), small, Weight::Medium, CELL.0 - 8.0);
            ui.c.center(&label, small, Weight::Medium, cell.cx(), cell.y + CELL.1 - 15.0, if gone { fade(ink, 0.35) } else { ink });
        }

        let y = height() as f32 - FOOT;
        ui.c.rrect(Rect::new(PAD, y, w - 2.0 * PAD, 1.0), 0.0, t.color("divider"));
        let y = y + FOOT / 2.0;
        ui.c.text(tr("Verstecken"), body, Weight::SemiBold, PAD, y, ink);
        let pill = |x: f32| Rect::new(x, y - 15.0, 112.0, 30.0);
        ui.pill(pill(PAD + 104.0), tr("Nie"), Hit::Hide(false), !self.autohide);
        ui.pill(pill(PAD + 224.0), tr("Automatisch"), Hit::Hide(true), self.autohide);
        ui.pill(pill(w - PAD - 112.0), tr("Mehr …"), Hit::More, false);

        if let Some((o, x, y)) = self.carried {
            let img = self.pictures.entry(o).or_insert_with(|| bar::preview(o, k));
            chip(ui.c, img, (x, y), 1.1, 1.0, true);
        }
        self.hits = ui.hits;
        cv
    }
}

/// Ein Baustein, wie er auf der Leiste aussieht, in einer Kapsel um `at`
fn chip(c: &mut Canvas, img: &Pixmap, at: (f32, f32), s: f32, hover: f32, lifted: bool) {
    let t = tokens();
    let (w, h) = (img.width() as f32 / c.k, img.height() as f32 / c.k);
    // Breite Bausteine kleiner, damit sie ins Feld passen
    let s = s * ((CELL.0 - 28.0) / w).min(1.0);
    let r = Rect::new(at.0 - w / 2.0 - 10.0, at.1 - h / 2.0, w + 20.0, h).scaled(s);
    c.rrect(r, r.h / 2.0, if lifted { t.color("surface-sunken") } else { fade(t.color("text-primary"), 0.07 + 0.07 * hover) });
    if lifted {
        c.outline(r, r.h / 2.0, 1.0, t.color("accent"));
    }
    c.image(img, Rect::new(at.0 - w / 2.0, at.1 - h / 2.0, w, h).scaled(s), 0.0, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_can_be_hit_and_the_stock_refills() {
        let mut p = Panel { offers: Widget::ALL.to_vec(), ..Panel::default() };
        let c = p.render(1.0);
        assert_eq!((c.pm.width() as i32, c.pm.height() as i32), (WIDTH, height()));
        let all = Widget::ALL.into_iter().map(Hit::Add).chain([Hit::Done, Hit::Hide(true), Hit::Hide(false), Hit::More]);
        for h in all {
            let r = p.hits.iter().find(|x| x.1 == h).unwrap_or_else(|| panic!("{h:?} fehlt")).0;
            assert!(r.x >= 0.0 && r.x + r.w <= WIDTH as f32 && r.y + r.h <= height() as f32, "{h:?} {r:?}");
        }
        p.pop(Widget::Date);
        p.render(1.0);
        assert!(p.fx.moving, "der Nachschub ist unterwegs");
        assert!(p.hits.iter().any(|x| x.1 == Hit::Add(Widget::Date)), "und gleich wieder greifbar");
    }
}
