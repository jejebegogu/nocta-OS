//! Ausklappbare Tab-Anzeige oben im Fenster.
//!
//! Ausgeklappt (Vorgabe beim Öffnen): je Tab eine Karte (Klick wählt, × oder Mittelklick
//! schließt), dahinter ein Plus für einen neuen Tab, rechts Zahnrad und Griff. Zugeklappt bleibt
//! im oberen Innenabstand nur der Griff („Tabs“ bzw. „3 Tabs“). Er bleibt dabei unter dem Zeiger, ein
//! zweiter Klick klappt wieder ein. Maße sind logische Pixel, gezeichnet wird in Gerätepixeln.

use crate::font::Ui;
use crate::render::Canvas;
use nocta_design::motion::Anim;
use nocta_design::{tokens, Color};
use std::time::Instant;

/// Platz über dem Terminal, zugeklappt: Der Griff nutzt den oberen Innenabstand mit.
pub const FOLDED_H: usize = 12;
/// Platz über dem Terminal, ausgeklappt
pub const OPEN_H: usize = 40;

const PILL_W: f32 = 74.0;
const PILL_H: f32 = 18.0;
const PILL_Y: f32 = 5.0;
/// Abstand zum Fensterrand und zwischen den Karten
const EDGE: f32 = 8.0;
const GAP: f32 = 4.0;
const CARD_Y: f32 = 6.0;
const CARD_H: f32 = 28.0;
const CARD_MAX: f32 = 200.0;
const PLUS_W: f32 = 28.0;
const GEAR_W: f32 = 28.0;
/// Schmalere Karten zeigen nur noch den Titel, das Kreuz bräuchte zu viel Platz
const CLOSE_MIN_W: f32 = 72.0;
const CLOSE_W: f32 = 22.0;

/// Was unter dem Zeiger liegt; Tabs mit ihrer Nummer (nicht der Position)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Griff: ein- und ausklappen
    Toggle,
    New,
    /// Zahnrad: Einstellungen des Terminals
    Settings,
    Tab(u32),
    Close(u32),
}

struct Card {
    id: u32,
    title: String,
    /// Linke Kante und Breite gleiten beim Öffnen, Schließen und Ändern der Fenstergröße
    x: Anim,
    w: Anim,
    hover: Anim,
    close_hover: Anim,
}

pub struct TabBar {
    open: bool,
    /// 0 = zugeklappt, 1 = ausgeklappt (federt beim Öffnen kurz darüber hinaus)
    unfold: Anim,
    cards: Vec<Card>,
    active: u32,
    /// Auswahl als Fläche mit eigener linker und rechter Kante: Die führende läuft voraus
    sel_l: Anim,
    sel_r: Anim,
    plus_x: Anim,
    plus_hover: Anim,
    pill_hover: Anim,
    gear_hover: Anim,
    hover: Option<Hit>,
    width: f32,
}

fn moved(a: &mut Anim, to: f32, ms: u32) {
    a.retarget(to, ms, tokens().motion.ease_out);
}

impl TabBar {
    pub fn new(id: u32, title: &str, width: usize, open: bool) -> TabBar {
        let mut b = TabBar {
            open,
            unfold: Anim::still(if open { 1.0 } else { 0.0 }),
            cards: Vec::new(),
            active: id,
            sel_l: Anim::still(0.0),
            sel_r: Anim::still(0.0),
            plus_x: Anim::still(EDGE),
            plus_hover: Anim::still(0.0),
            pill_hover: Anim::still(0.0),
            gear_hover: Anim::still(0.0),
            hover: None,
            width: width as f32,
        };
        b.push(id, title);
        b.settle();
        b
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        let m = &tokens().motion;
        self.open = open;
        if open {
            self.unfold.retarget(1.0, m.open, m.ease_spring);
        } else {
            self.unfold.retarget(0.0, m.close, m.ease_accelerate);
        }
    }

    /// Höhe, die das Terminal oben frei lässt (Ziel, nicht der Zwischenstand der Bewegung)
    pub fn height(&self) -> usize {
        if self.open {
            OPEN_H
        } else {
            FOLDED_H
        }
    }

    /// Höhe im laufenden Bild
    pub fn shown_height(&self) -> f32 {
        FOLDED_H as f32 + (OPEN_H - FOLDED_H) as f32 * self.unfold.value()
    }

    pub fn push(&mut self, id: u32, title: &str) {
        // Die neue Karte wächst aus der Stelle heraus, an der das Plus stand
        let x = self.plus_x.value();
        self.cards.push(Card {
            id,
            title: title.into(),
            x: Anim::still(x),
            w: Anim::still(0.0),
            hover: Anim::still(0.0),
            close_hover: Anim::still(0.0),
        });
        self.layout();
    }

    pub fn remove(&mut self, id: u32) {
        self.cards.retain(|c| c.id != id);
        if matches!(self.hover, Some(Hit::Tab(i) | Hit::Close(i)) if i == id) {
            self.hover = None;
        }
        self.layout();
    }

    pub fn set_title(&mut self, id: u32, title: &str) {
        if let Some(c) = self.cards.iter_mut().find(|c| c.id == id) {
            c.title = title.into();
        }
    }

    pub fn set_active(&mut self, id: u32) {
        self.active = id;
        self.layout();
    }

    pub fn set_width(&mut self, width: usize) {
        if self.width != width as f32 {
            self.width = width as f32;
            self.layout();
            // Beim Ziehen am Fensterrand direkt folgen statt hinterherzulaufen
            self.settle();
        }
    }

    /// Ziele der Karten: gleich breit, höchstens CARD_MAX, zusammen links vom Zahnrad
    fn layout(&mut self) {
        let m = &tokens().motion;
        let n = self.cards.len().max(1) as f32;
        let room = self.gear_x() - EDGE - PLUS_W - 2.0 * GAP;
        let w = ((room - GAP * n) / n).clamp(8.0, CARD_MAX);
        for (i, c) in self.cards.iter_mut().enumerate() {
            let x = EDGE + i as f32 * (w + GAP);
            moved(&mut c.x, x, m.normal);
            moved(&mut c.w, w, m.normal);
            if c.id == self.active {
                // Dehnen: vordere Kante schnell, hintere zieht nach
                let right = x > self.sel_l.to;
                moved(&mut self.sel_l, x, if right { m.slow } else { m.fast });
                moved(&mut self.sel_r, x + w, if right { m.fast } else { m.slow });
            }
        }
        moved(&mut self.plus_x, EDGE + self.cards.len() as f32 * (w + GAP), m.normal);
    }

    /// Lagen sofort ans Ziel setzen
    fn settle(&mut self) {
        for a in self.cards.iter_mut().flat_map(|c| [&mut c.x, &mut c.w]).chain([&mut self.sel_l, &mut self.sel_r, &mut self.plus_x]) {
            *a = Anim::still(a.to);
        }
    }

    pub fn animating(&self) -> bool {
        let now = Instant::now();
        let mut all = vec![&self.unfold, &self.sel_l, &self.sel_r, &self.plus_x, &self.plus_hover, &self.pill_hover, &self.gear_hover];
        all.extend(self.cards.iter().flat_map(|c| [&c.x, &c.w, &c.hover, &c.close_hover]));
        all.iter().any(|a| !a.done_at(now))
    }

    fn pill_x(&self) -> f32 {
        self.width - EDGE - PILL_W
    }

    fn gear_x(&self) -> f32 {
        self.pill_x() - GAP - GEAR_W
    }

    /// Der Griff wandert beim Ausklappen nur so weit, dass er mittig zu den Karten sitzt
    fn pill_y(&self, unfold: f32) -> f32 {
        PILL_Y + (CARD_Y + (CARD_H - PILL_H) / 2.0 - PILL_Y) * unfold
    }

    /// Element unter einem logischen Punkt. Zählt nach den Zielen, damit schnelle Klicks während
    /// einer Bewegung das Richtige treffen.
    pub fn hit(&self, x: f64, y: f64) -> Option<Hit> {
        let (x, y) = (x as f32, y as f32);
        // Etwas Spielraum um den kleinen Griff, aber nicht bis in die erste Textzeile
        let py = self.pill_y(self.unfold.to);
        if x >= self.pill_x() - 4.0 && x < self.width && y >= 0.0 && y < py + PILL_H + 1.0 {
            return Some(Hit::Toggle);
        }
        if !self.open || !(0.0..OPEN_H as f32).contains(&y) {
            return None;
        }
        if x >= self.plus_x.to && x < self.plus_x.to + PLUS_W {
            return Some(Hit::New);
        }
        if x >= self.gear_x() && x < self.gear_x() + GEAR_W {
            return Some(Hit::Settings);
        }
        let c = self.cards.iter().find(|c| x >= c.x.to && x < c.x.to + c.w.to)?;
        if self.closable(c.w.to) && x >= c.x.to + c.w.to - CLOSE_W - 3.0 {
            return Some(Hit::Close(c.id));
        }
        Some(Hit::Tab(c.id))
    }

    /// Beim einzigen Tab gibt es kein Kreuz: Es würde das ganze Fenster schließen
    fn closable(&self, w: f32) -> bool {
        self.cards.len() > 1 && w >= CLOSE_MIN_W
    }

    /// Element unter dem Zeiger melden; true, wenn sich etwas geändert hat
    pub fn set_hover(&mut self, hit: Option<Hit>) -> bool {
        if self.hover == hit {
            return false;
        }
        self.hover = hit;
        let ms = tokens().motion.hover;
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        moved(&mut self.pill_hover, on(hit == Some(Hit::Toggle)), ms);
        moved(&mut self.gear_hover, on(hit == Some(Hit::Settings)), ms);
        moved(&mut self.plus_hover, on(hit == Some(Hit::New)), ms);
        for c in &mut self.cards {
            let close = hit == Some(Hit::Close(c.id));
            moved(&mut c.close_hover, on(close), ms);
            moved(&mut c.hover, on(close || hit == Some(Hit::Tab(c.id))), ms);
        }
        true
    }

    /// Zeichnet über den schon gelöschten Bereich oben im Fenster (`canvas` = ganzes Fenster).
    pub fn draw(&self, canvas: &mut Canvas, ui: &mut Ui, scale: usize) {
        let s = scale as f32;
        let t = tokens();
        let (text, dim, accent) = (t.color("text-primary"), t.color("text-secondary"), t.color("accent"));
        let raw = self.unfold.value();
        let k = raw.clamp(0.0, 1.0);
        let radius = t.radius("sm") as f32 * s;
        if k > 0.0 {
            // Karten kommen mit der Leiste von oben herein; unterhalb der Leiste wird abgeschnitten
            let clip = ((self.shown_height() * s).round().max(0.0) as usize).min(canvas.height);
            let mut c = Canvas { data: &mut canvas.data[..clip * canvas.width * 4], width: canvas.width, height: clip };
            let y = (CARD_Y - (OPEN_H - FOLDED_H) as f32 * (1.0 - raw)) * s;
            let h = CARD_H * s;
            let hairline = t.color("divider");
            c.fill(0, clip as i32 - scale as i32, canvas.width as i32, scale as i32, rgb(hairline), alpha(hairline) * k);
            // Auswahl
            let (l, r) = (self.sel_l.value() * s, self.sel_r.value() * s);
            c.rounded(l, y, r - l, h, radius, accent, alpha(t.color("state-selected")) * k);
            c.rounded(l + 10.0 * s, y + h - 3.0 * s, r - l - 20.0 * s, 2.0 * s, s, accent, k);
            for card in &self.cards {
                let (x, w, hv) = (card.x.value() * s, card.w.value() * s, card.hover.value());
                let on = card.id == self.active;
                if !on && hv > 0.0 {
                    let f = t.color("state-hover");
                    c.rounded(x, y, w, h, radius, f, alpha(f) * hv * k);
                }
                // Schweben: Titel hebt sich leicht nach oben rechts
                let closable = self.closable(card.w.to);
                let end = if closable { CLOSE_W + 4.0 } else { 10.0 } * s;
                let (tx, ty) = (x + (10.0 + hv) * s, y + h / 2.0 - hv * s);
                let a = if on { 1.0 } else { 0.8 + 0.2 * hv };
                ui.text(&mut c, &card.title, tx, ty, x + w - end - tx, if on { text } else { dim }, a * k);
                if closable {
                    let ch = card.close_hover.value();
                    let (cx, cy) = (x + w - (CLOSE_W / 2.0 + 3.0) * s, y + h / 2.0);
                    // Füllung wächst als Kreis aus der Mitte, das Kreuz zoomt mit
                    let d = t.color("danger");
                    let fr = 9.0 * s * ch;
                    c.rounded(cx - fr, cy - fr, 2.0 * fr, 2.0 * fr, fr, d, ch * k);
                    let q = (3.2 + 0.6 * ch) * s;
                    let col = if ch > 0.5 { t.color("text-on-danger") } else { dim };
                    let a = k * if on { 0.9 } else { 0.45 + 0.45 * hv };
                    c.stroke(&[(cx - q, cy - q), (cx + q, cy + q)], 1.5 * s, col, a);
                    c.stroke(&[(cx + q, cy - q), (cx - q, cy + q)], 1.5 * s, col, a);
                }
            }
            // Plus
            let hv = self.plus_hover.value();
            let (cx, cy) = ((self.plus_x.value() + PLUS_W / 2.0) * s, y + h / 2.0);
            let fr = 12.0 * s * hv;
            c.rounded(cx - fr, cy - fr, 2.0 * fr, 2.0 * fr, fr, accent, 0.22 * hv * k);
            let q = (4.5 + hv) * s;
            let col = if hv > 0.5 { accent } else { dim };
            c.stroke(&[(cx - q, cy), (cx + q, cy)], 1.5 * s, col, k);
            c.stroke(&[(cx, cy - q), (cx, cy + q)], 1.5 * s, col, k);
            // Zahnrad: dreht sich unter dem Zeiger um einen Zahn weiter
            let hv = self.gear_hover.value();
            let (cx, cy) = ((self.gear_x() + GEAR_W / 2.0) * s, y + h / 2.0);
            let fr = 12.0 * s * hv;
            c.rounded(cx - fr, cy - fr, 2.0 * fr, 2.0 * fr, fr, accent, 0.22 * hv * k);
            c.stroke(&gear(cx, cy, (6.6 + 0.4 * hv) * s, hv), 1.3 * s, if hv > 0.5 { accent } else { dim }, k);
            let hole = 2.1 * s;
            let ring: Vec<_> = (0..=16).map(|i| on_circle(cx, cy, hole, i as f32 / 16.0)).collect();
            c.stroke(&ring, 1.3 * s, if hv > 0.5 { accent } else { dim }, k);
        }
        // Griff: immer da, Pfeil dreht sich beim Ausklappen
        let hv = self.pill_hover.value();
        let (x, y) = (self.pill_x() * s, self.pill_y(raw) * s);
        let (w, h) = (PILL_W * s, PILL_H * s);
        let f = t.color("state-hover");
        canvas.rounded(x, y, w, h, h / 2.0, f, alpha(f) * (1.0 + 1.2 * hv));
        let label = match self.cards.len() {
            0 | 1 => "Tabs".to_string(),
            n => format!("{n} Tabs"),
        };
        let a = 0.75 + 0.25 * hv;
        let arrow = 20.0 * s;
        let tw = ui.width(&label).min(w - arrow - 8.0 * s);
        ui.text(canvas, &label, x + (w - arrow - tw) / 2.0 + 2.0 * s, y + h / 2.0, w - arrow - 6.0 * s, text, a);
        let (cx, cy) = (x + w - 13.0 * s, y + h / 2.0);
        let (qx, qy) = ((3.5 + 0.5 * hv) * s, (1.8 + 0.2 * hv) * s * (1.0 - 2.0 * raw));
        canvas.stroke(&[(cx - qx, cy - qy), (cx, cy + qy), (cx + qx, cy - qy)], 1.5 * s, text, a);
    }
}

/// Punkt auf einem Kreis; `turn` in ganzen Umdrehungen
fn on_circle(cx: f32, cy: f32, r: f32, turn: f32) -> (f32, f32) {
    let a = turn * std::f32::consts::TAU;
    (cx + r * a.cos(), cy + r * a.sin())
}

/// Umriss eines Zahnrads mit acht Zähnen, um `step` Zähne gedreht
fn gear(cx: f32, cy: f32, r: f32, step: f32) -> Vec<(f32, f32)> {
    const TEETH: usize = 8;
    let corners = [(0.0, 0.74), (0.18, 1.0), (0.48, 1.0), (0.66, 0.74)];
    let mut p: Vec<_> =
        (0..TEETH).flat_map(|t| corners.map(|(o, k)| on_circle(cx, cy, r * k, (t as f32 + o + step) / TEETH as f32))).collect();
    p.push(p[0]);
    p
}

fn alpha(c: Color) -> f32 {
    c.a as f32 / 255.0
}

fn rgb(c: Color) -> alacritty_terminal::vte::ansi::Rgb {
    alacritty_terminal::vte::ansi::Rgb { r: c.r, g: c.g, b: c.b }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PILL: (f64, f64) = (760.0, 14.0);

    fn bar(n: u32) -> TabBar {
        let mut b = TabBar::new(0, "Terminal", 800, false);
        for i in 1..n {
            b.push(i, "Terminal");
        }
        b
    }

    #[test]
    fn handle_is_reachable_folded_and_unfolded() {
        let mut b = bar(1);
        assert_eq!(b.hit(PILL.0, PILL.1), Some(Hit::Toggle));
        assert_eq!(b.hit(20.0, 14.0), None); // zugeklappt gibt es sonst nichts zu treffen
        b.set_open(true);
        // derselbe Punkt klappt auch wieder ein
        assert_eq!(b.hit(PILL.0, PILL.1), Some(Hit::Toggle));
        assert_eq!(b.height(), OPEN_H);
        b.set_open(false);
        assert_eq!(b.height(), FOLDED_H);
    }

    #[test]
    fn handle_stays_above_the_first_text_line() {
        let b = bar(1);
        let text = (FOLDED_H + crate::render::PAD_Y) as f64;
        assert_eq!(b.hit(PILL.0, text), None);
        assert!(PILL_Y + PILL_H <= text as f32);
    }

    #[test]
    fn cards_select_close_and_add() {
        let mut b = bar(3);
        b.set_open(true);
        assert_eq!(b.hit(20.0, 20.0), Some(Hit::Tab(0)));
        assert_eq!(b.hit(EDGE as f64 + 195.0, 20.0), Some(Hit::Close(0)));
        assert_eq!(b.hit(EDGE as f64 + 210.0, 20.0), Some(Hit::Tab(1)));
        assert_eq!(b.hit((b.plus_x.to + 5.0) as f64, 20.0), Some(Hit::New));
        b.remove(1);
        assert_eq!(b.hit(EDGE as f64 + 210.0, 20.0), Some(Hit::Tab(2)));
        b.remove(2);
        // einziger Tab: kein Kreuz
        assert_eq!(b.hit(EDGE as f64 + 195.0, 20.0), Some(Hit::Tab(0)));
    }

    #[test]
    fn many_tabs_never_run_into_the_handle() {
        let mut b = bar(12);
        b.set_open(true);
        assert!(b.plus_x.to + PLUS_W <= b.gear_x());
        assert_eq!(b.hit((b.gear_x() + 14.0) as f64, 20.0), Some(Hit::Settings));
        let last = b.cards.last().unwrap();
        assert!(last.x.to + last.w.to <= b.plus_x.to);
    }
}
