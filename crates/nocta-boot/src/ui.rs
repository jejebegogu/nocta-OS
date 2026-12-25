//! Oberfläche und Bedienung des Startmenüs. `Ui::key` und `Ui::tick` ändern den Zustand,
//! `Ui::render` zeichnet und meldet, welche Bereiche neu auf den Bildschirm müssen.
use crate::config::{Config, Mode};
use crate::gfx::{wallpaper, Canvas, Color, Image, Mask, Rect};
use crate::loaders::{default_index, Entry, Kind};
use crate::text::{Text, Weight};
use crate::{icons, tokens};
use alloc::{format, string::String, vec::Vec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Enter,
    Esc,
    Char(char),
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Eintrag starten (Index in `entries`)
    Launch(usize),
    /// Einfaches Menü von systemd-boot zeigen
    Classic,
}

/// Kubische Bézierkurve wie in CSS, t = 0..1
pub fn bezier(c: [f32; 4], t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let b = |a: f32, b: f32, s: f32| {
        let i = 1.0 - s;
        3.0 * i * i * s * a + 3.0 * i * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..14 {
        let m = (lo + hi) / 2.0;
        if b(c[0], c[2], m) < t {
            lo = m;
        } else {
            hi = m;
        }
    }
    b(c[1], c[3], (lo + hi) / 2.0)
}

/// Unterbrechbare Bewegung eines Werts
#[derive(Debug, Clone, Copy)]
struct Anim {
    from: f32,
    to: f32,
    start: u64,
    dur: u32,
    curve: [f32; 4],
}

impl Anim {
    fn fixed(v: f32) -> Anim {
        Anim { from: v, to: v, start: 0, dur: 0, curve: tokens::EASE_OUT }
    }
    fn at(&self, now: u64) -> f32 {
        if self.done(now) {
            return self.to;
        }
        let t = now.saturating_sub(self.start) as f32 / self.dur as f32;
        self.from + (self.to - self.from) * bezier(self.curve, t)
    }
    fn done(&self, now: u64) -> bool {
        now >= self.start + self.dur as u64
    }
    fn go(&mut self, to: f32, now: u64, dur: u32, curve: [f32; 4]) {
        if self.to != to {
            *self = Anim { from: self.at(now), to, start: now, dur, curve };
        }
    }
}

struct Item {
    entry: Entry,
    rect: Rect,
    radius: i32,
    /// Fertige Fläche in Ruhelage: Glas + Beschriftung, dazu das Symbol getrennt (es wächst)
    face: Image,
    icon: Option<Image>,
    icon_c: (i32, i32),
    heat: Anim,
}

struct Leaving {
    index: Option<usize>,
    start: u64,
    action: Action,
}

const LIFT: i32 = 10;
const INTRO_BG: u32 = 420;
const INTRO_STEP: u32 = 70;
const INTRO_ITEM: u32 = 480;
const LEAVE: u32 = 420;

pub struct Ui {
    pub w: i32,
    pub h: i32,
    items: Vec<Item>,
    cards: usize,
    focus: usize,
    default: usize,
    animate: bool,
    english: bool,
    /// Ende des Countdowns (ms), None = kein Timer (mehr)
    deadline: Option<u64>,
    total: u32,
    start: u64,
    leaving: Option<Leaving>,
    bg: Canvas,
    pub frame: Canvas,
    scratch: Canvas,
    text: Text,
    /// Auswahlrahmen: links, oben, rechts, unten, Radius
    ring: [Anim; 5],
    card_shadow: Mask,
    card_glow: Mask,
    status: Rect,
    digit: (u32, u32, u64),
    drawn_status: (u32, i32, bool),
    scale: i32,
    first: bool,
    settled: bool,
}

fn px(scale: i32, v: i32) -> i32 {
    (v * scale + 512) / 1024
}

impl Ui {
    /// `now` in ms. Der Aufbau zeichnet alles Unveränderliche vor.
    pub fn new(w: i32, h: i32, mut entries: Vec<Entry>, cfg: &Config, last: Option<&str>, countdown: bool, now: u64) -> Ui {
        if cfg.english {
            entries.iter_mut().for_each(crate::loaders::english);
        }
        let default = default_index(&entries, cfg, last);
        // Bezugsgröße 1600×1000: füllt 16:9, 21:9 und 4:3 ähnlich aus
        let scale = (h * 1024 / 1000).min(w * 1024 / 1280).max(480);
        let p = |v: i32| px(scale, v);
        let mut text = Text::new();
        let mut bg = wallpaper(w, h);

        // Kopf
        let title = if cfg.english { "Where do we start?" } else { "Womit legen wir los?" };
        let ts = p(44);
        let tw = text.width(Weight::Light, ts, title);
        text.draw(&mut bg, Weight::Light, ts, (w - tw) / 2, h / 2 - p(262), title, tokens::TEXT, 256);
        let hint = if cfg.english {
            "← → ↑ ↓  select     ↵  start     M  simple menu"
        } else {
            "← → ↑ ↓  auswählen     ↵  starten     M  einfaches Menü"
        };
        let hs = p(14);
        let hw = text.width(Weight::Regular, hs, hint);
        text.draw(&mut bg, Weight::Regular, hs, (w - hw) / 2, h - p(36), hint, tokens::TEXT3, 256);

        // Kacheln der Systeme
        let cards = entries.iter().filter(|e| e.kind.is_card()).count();
        let n = cards.max(1) as i32;
        let gap = p(28);
        let cw = p(232).min((w - p(80) - (n - 1) * gap) / n).max(p(90));
        let ch = p(268).min(cw * 268 / 232 + p(20));
        let cy = h / 2 - p(196) + (p(268) - ch) / 2;
        let x0 = (w - n * cw - (n - 1) * gap) / 2;
        // Knöpfe darunter
        let bs = p(16);
        let (bh, bgap, gs) = (p(46), p(14), p(20));
        let mut tools: Vec<i32> = Vec::new();
        for e in &entries[cards..] {
            tools.push(text.width(Weight::Regular, bs, &e.title) + p(20) + gs + p(10) + p(22));
        }
        let by = h / 2 + p(262);
        let mut bx = (w - tools.iter().sum::<i32>() - bgap * (tools.len() as i32 - 1).max(0)) / 2;

        let mut items = Vec::new();
        for (i, entry) in entries.into_iter().enumerate() {
            let card = i < cards;
            let rect = if card {
                Rect::new(x0 + i as i32 * (cw + gap), cy, cw, ch)
            } else {
                let r = Rect::new(bx, by, tools[i - cards], bh);
                bx += r.w + bgap;
                r
            };
            let radius = if card { p(26).min(cw / 4) } else { bh / 2 };
            // Fläche auf eine Kopie des Hintergrunds zeichnen und ausschneiden
            let mut cv = Canvas::new(rect.w, rect.h);
            for y in 0..rect.h {
                for x in 0..rect.w {
                    let (sx, sy) = ((rect.x + x).clamp(0, w - 1), (rect.y + y).clamp(0, h - 1));
                    cv.px[(y * rect.w + x) as usize] = bg.px[(sy * w + sx) as usize];
                }
            }
            cv.glass(cv.rect(), radius, p(1).max(1), !card);
            let (mut icon, mut icon_c) = (None, (0, 0));
            if card {
                let size = p(112).min(cw * 60 / 100);
                icon_c = (cw / 2, ch * 42 / 100);
                // Etwas größer gerastert, weil das Symbol bei Auswahl wächst
                icon = Some(icons::system(entry.kind, &entry.title, size * 9 / 8, &mut text));
                let fs = p(22);
                let t = text.fit(Weight::SemiBold, fs, &entry.title, cw - p(24));
                let tw = text.width(Weight::SemiBold, fs, &t);
                text.draw(&mut cv, Weight::SemiBold, fs, (cw - tw) / 2, ch - p(42), &t, tokens::TEXT, 256);
            } else {
                let g = icons::glyph(entry.kind, &entry.id, gs);
                cv.mask(&g, p(20), (bh - gs) / 2, tokens::TEXT, 256);
                text.draw(&mut cv, Weight::Regular, bs, p(20) + gs + p(10), bh / 2 + bs * 36 / 100, &entry.title, tokens::TEXT, 256);
            }
            let mut face = Image::new(rect.w, rect.h);
            for y in 0..rect.h {
                for x in 0..rect.w {
                    let k = (y * rect.w + x) as usize;
                    face.px[k] = crate::gfx::round_cov(x, y, rect.w, rect.h, radius) << 24 | cv.px[k] & 0xffffff;
                }
            }
            items.push(Item { entry, rect, radius, face, icon, icon_c, heat: Anim::fixed(0.0) });
        }

        let sw = p(420).min(w - p(40));
        let status = Rect::new((w - sw) / 2, h / 2 + p(132), sw, p(48));
        let animate = cfg.animations;
        let total = cfg.timeout * 1000;
        let intro = if animate { INTRO_BG as u64 } else { 0 };
        let mut ui = Ui {
            w,
            h,
            cards,
            focus: default.min(items.len().saturating_sub(1)),
            default,
            animate,
            english: cfg.english,
            deadline: (countdown && cfg.mode != Mode::Wait).then_some(now + intro + total as u64),
            total,
            start: now,
            leaving: None,
            frame: Canvas::new(w, h),
            scratch: Canvas::new(w, h),
            bg,
            text,
            ring: [Anim::fixed(0.0); 5],
            card_shadow: Mask::shadow(cw, ch, p(26), p(30)),
            card_glow: Mask::shadow(cw, ch, p(26), p(44)),
            status,
            digit: (0, 0, 0),
            drawn_status: (u32::MAX, -1, false),
            scale,
            items,
            first: true,
            settled: false,
        };
        let r = ui.ring_target();
        ui.ring = r.map(Anim::fixed);
        if let Some(it) = ui.items.get_mut(ui.focus) {
            it.heat = Anim::fixed(1.0);
        }
        ui
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.items.iter().map(|i| &i.entry)
    }
    pub fn focus(&self) -> usize {
        self.focus
    }
    /// Läuft noch ein Countdown?
    pub fn counting(&self) -> bool {
        self.deadline.is_some()
    }

    fn ring_target(&self) -> [f32; 5] {
        let Some(it) = self.items.get(self.focus) else { return [0.0; 5] };
        let r = self.lifted(it, 1.0);
        let g = px(self.scale, 5);
        [r.x - g, r.y - g, r.x + r.w + g, r.y + r.h + g, it.radius + g].map(|v| v as f32)
    }

    fn lifted(&self, it: &Item, heat: f32) -> Rect {
        let l = if it.icon.is_some() { LIFT } else { 3 };
        Rect { y: it.rect.y - (px(self.scale, l) as f32 * heat) as i32, ..it.rect }
    }

    fn select(&mut self, i: usize, now: u64) {
        if i == self.focus || i >= self.items.len() {
            return;
        }
        let old = self.focus;
        self.focus = i;
        let t = self.ring_target();
        if !self.animate {
            self.items[old].heat = Anim::fixed(0.0);
            self.items[i].heat = Anim::fixed(1.0);
            self.ring = t.map(Anim::fixed);
            return;
        }
        self.items[old].heat.go(0.0, now, tokens::NORMAL, tokens::EASE_OUT);
        self.items[i].heat.go(1.0, now, tokens::OPEN, tokens::EASE_SPRING);
        // Dehnen (DESIGN.md): die führende Kante läuft voraus, die hintere zieht nach
        let (fast, slow) = (tokens::HOVER + 40, tokens::SLOW + 60);
        let lead = |ahead: bool| if ahead { fast } else { slow };
        let right = t[0] > self.ring[0].at(now);
        let down = t[1] > self.ring[1].at(now);
        for (k, d) in [lead(!right), lead(!down), lead(right), lead(down), slow].into_iter().enumerate() {
            self.ring[k].go(t[k], now, d, tokens::EASE_OUT);
        }
    }

    /// Taste verarbeiten. Jede Taste hält den Countdown an.
    pub fn key(&mut self, key: Key, now: u64) {
        if self.leaving.is_some() {
            return;
        }
        self.deadline = None;
        let (f, c, n) = (self.focus, self.cards, self.items.len());
        let card = f < c;
        let (lo, hi) = if card { (0, c) } else { (c, n) };
        match key {
            Key::Left if f > lo => self.select(f - 1, now),
            Key::Right if f + 1 < hi => self.select(f + 1, now),
            Key::Home => self.select(lo, now),
            Key::End => self.select(hi.saturating_sub(1), now),
            // Zwischen den Reihen: das Element, das am nächsten darunter/darüber liegt
            Key::Down if card && n > c => self.select(self.nearest(f, c..n), now),
            Key::Up if !card && c > 0 => self.select(self.nearest(f, 0..c), now),
            Key::Enter => self.leave(Some(f), Action::Launch(f), now),
            Key::Char(ch) => {
                let find = |k: Kind| self.items.iter().position(|i| i.entry.kind == k);
                match ch.to_ascii_lowercase() {
                    ' ' => {}
                    'm' => self.leave(None, Action::Classic, now),
                    'n' => self.select(find(Kind::Nocta).unwrap_or(f), now),
                    'w' => self.select(find(Kind::Windows).unwrap_or(f), now),
                    d @ '1'..='9' => {
                        let i = d as usize - '1' as usize;
                        if i < c {
                            self.select(i, now);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn nearest(&self, from: usize, range: core::ops::Range<usize>) -> usize {
        let mid = |i: usize| self.items[i].rect.x + self.items[i].rect.w / 2;
        range.min_by_key(|&i| (mid(i) - mid(from)).abs()).unwrap_or(from)
    }

    fn leave(&mut self, index: Option<usize>, action: Action, now: u64) {
        self.leaving = Some(Leaving { index, start: now, action });
    }

    /// Zeit fortschreiben; liefert die Aktion, sobald auch die Abschlussanimation fertig ist
    pub fn tick(&mut self, now: u64) -> Option<Action> {
        if let Some(l) = &self.leaving {
            let dur = if self.animate { LEAVE as u64 } else { 0 };
            return (now >= l.start + dur).then_some(l.action);
        }
        if self.deadline.is_some_and(|d| now >= d) {
            self.deadline = None;
            self.select(self.default, now);
            self.leave(Some(self.default), Action::Launch(self.default), now);
        }
        None
    }

    fn remaining(&self, now: u64) -> u64 {
        self.deadline.map_or(0, |d| d.saturating_sub(now)).min(self.total as u64)
    }

    /// Zeichnet nach `self.frame`; liefert die geänderten Bereiche
    pub fn render(&mut self, now: u64) -> Vec<Rect> {
        let full = self.frame.rect();
        if let Some(l) = &self.leaving {
            let (start, index) = (l.start, l.index);
            let t = if self.animate { (now.saturating_sub(start) as f32 / LEAVE as f32).min(1.0) } else { 1.0 };
            return self.render_leave(index, t);
        }
        let age = now.saturating_sub(self.start);
        let intro_len = (INTRO_BG + INTRO_STEP * self.items.len() as u32 + INTRO_ITEM) as u64;
        let mut dirty = Vec::new();
        let intro = self.animate && age < intro_len;
        if intro || self.first || !self.settled {
            // Aufbau: Hintergrund blendet auf, Kacheln steigen nacheinander herein
            self.settled = !intro;
            self.first = false;
            let mut s = core::mem::replace(&mut self.scratch, Canvas::new(0, 0));
            s.copy_from(&self.bg, full);
            self.draw_status(&mut s, now);
            self.draw_items(&mut s, now, if intro { Some(age) } else { None });
            let t = if intro { (bezier(tokens::EASE_OUT, age as f32 / INTRO_BG as f32) * 256.0) as i32 } else { 256 };
            s.dim_into(&mut self.frame, full, t);
            self.scratch = s;
            dirty.push(full);
            return dirty;
        }
        let moving = self.ring.iter().any(|a| !a.done(now)) || self.items.iter().any(|i| !i.heat.done(now));
        if moving || self.was_moving() {
            self.set_moving(moving);
            let zone = self.zone();
            let mut s = core::mem::replace(&mut self.frame, Canvas::new(0, 0));
            s.copy_from(&self.bg, zone);
            self.draw_status(&mut s, now);
            self.draw_items(&mut s, now, None);
            self.frame = s;
            dirty.push(zone);
            return dirty;
        }
        let key = self.status_key(now);
        let rolling = self.animate && now < self.digit.2 + tokens::OPEN as u64;
        if key != self.drawn_status || rolling {
            let mut s = core::mem::replace(&mut self.frame, Canvas::new(0, 0));
            let z = self.status.grow(px(self.scale, 4)).clip(full);
            s.copy_from(&self.bg, z);
            self.draw_status(&mut s, now);
            self.frame = s;
            dirty.push(z);
        }
        dirty
    }

    // Letztes Bild einer Bewegung muss noch in Endlage gezeichnet werden: Merker steckt im
    // Startwert des Radius-Rahmens (from != to, bis die Endlage gezeichnet ist).
    fn was_moving(&self) -> bool {
        self.ring.iter().any(|a| a.from != a.to) || self.items.iter().any(|i| i.heat.from != i.heat.to)
    }
    fn set_moving(&mut self, moving: bool) {
        if !moving {
            for a in self.ring.iter_mut().chain(self.items.iter_mut().map(|i| &mut i.heat)) {
                *a = Anim::fixed(a.to);
            }
        }
    }

    /// Bereich, in dem sich etwas bewegt: Kacheln, Knöpfe, Schatten und der Weg des Rahmens
    /// dazwischen (dort steht auch der Countdown)
    fn zone(&self) -> Rect {
        let r = self.items.iter().map(|i| i.rect).fold(self.status, Rect::union);
        r.grow(px(self.scale, 48)).clip(self.frame.rect())
    }

    fn draw_items(&mut self, s: &mut Canvas, now: u64, intro: Option<u64>) {
        let sc = self.scale;
        let mut ring_alpha = 256;
        for i in 0..self.items.len() {
            let it = &self.items[i];
            let heat = it.heat.at(now);
            let mut r = self.lifted(it, heat);
            let mut alpha = 256;
            if let Some(age) = intro {
                let t = age.saturating_sub(120 + INTRO_STEP as u64 * i as u64) as f32 / INTRO_ITEM as f32;
                r.y += ((1.0 - bezier(tokens::EASE_SPRING, t)) * px(sc, 70) as f32) as i32;
                alpha = (bezier(tokens::EASE_OUT, t) * 256.0) as i32;
                if i == self.focus {
                    ring_alpha = (((t - 0.6) / 0.4).clamp(0.0, 1.0) * 256.0) as i32;
                }
            }
            if alpha <= 0 {
                continue;
            }
            let h = (heat.clamp(0.0, 1.2) * 256.0) as i32;
            if it.icon.is_some() {
                let b = (self.card_shadow.w - it.rect.w) / 2;
                s.mask(
                    &self.card_shadow,
                    r.x - b,
                    r.y - b + px(sc, 10) + px(sc, 8) * h / 256,
                    Color::BLACK.with(110),
                    (150 + h * 106 / 256) * alpha / 256,
                );
                let b = (self.card_glow.w - it.rect.w) / 2;
                s.mask(&self.card_glow, r.x - b, r.y - b, tokens::ACCENT.with(70), h.min(256) * alpha / 256);
            }
            s.image(&it.face, r.x, r.y, alpha);
            if h > 0 {
                // Auswahl: ein Hauch Lagune läuft von unten ein
                s.round_grad(r, it.radius, tokens::ACCENT.with(8), tokens::ACCENT.with(60), h.min(256) * alpha / 256);
            }
            if let Some(ic) = &it.icon {
                let w = ic.w * 8 / 9;
                let w = w + (ic.w - w) * h / 256;
                s.image_scaled(ic, r.x + it.icon_c.0, r.y + it.icon_c.1, w, alpha);
            }
        }
        let v: [i32; 5] = core::array::from_fn(|k| (self.ring[k].at(now) + 0.5) as i32);
        s.ring(Rect::new(v[0], v[1], v[2] - v[0], v[3] - v[1]), v[4], px(sc, 3).max(2), tokens::ACCENT, ring_alpha);
    }

    fn status_key(&mut self, now: u64) -> (u32, i32, bool) {
        let rem = self.remaining(now);
        let secs = rem.div_ceil(1000) as u32;
        if self.deadline.is_some() && secs != self.digit.0 {
            self.digit = (secs, self.digit.0, now);
        }
        let fill = if self.total > 0 { (self.status.w as i64 * rem as i64 / self.total as i64) as i32 } else { 0 };
        (secs, fill, self.deadline.is_some())
    }

    fn draw_status(&mut self, s: &mut Canvas, now: u64) {
        let key = self.status_key(now);
        let (secs, fill, counting) = key;
        self.drawn_status = key;
        let r = self.status;
        let sc = self.scale;
        let fs = px(sc, 18);
        let base = r.y + r.h / 2 + fs * 36 / 100;
        if !counting {
            let (de, en) = match self.items.get(self.focus).map(|i| i.entry.kind) {
                Some(Kind::Firmware) => ("Enter öffnet die BIOS-Einstellungen", "Enter opens the BIOS settings"),
                Some(Kind::Reboot) => ("Enter startet den Computer neu", "Enter restarts the computer"),
                Some(Kind::PowerOff) => ("Enter schaltet den Computer aus", "Enter shuts down the computer"),
                _ => ("Wähle ein System und drücke Enter", "Choose a system and press Enter"),
            };
            let t = if self.english { en } else { de };
            let w = self.text.width(Weight::Regular, fs, t);
            self.text.draw(s, Weight::Regular, fs, r.x + (r.w - w) / 2, base, t, tokens::TEXT2, 256);
            return;
        }
        // Kapsel, deren Füllung mit der Zeit abläuft
        s.round_rect(r, r.h / 2, tokens::SURFACE_SUNKEN.with(150), 256);
        let mut bar = Canvas::new(r.w, r.h);
        for y in 0..r.h {
            let o = ((r.y + y) * s.w + r.x) as usize;
            bar.row(y, 0, r.w).copy_from_slice(&s.px[o..o + r.w as usize]);
        }
        bar.round_grad(bar.rect(), r.h / 2, tokens::GLOW_LAGOON.with(200), tokens::ACCENT_PRESSED.with(150), 256);
        for y in 0..r.h {
            // Kante der Füllung folgt der Rundung der Kapsel
            let bulge = r.h / 2 - {
                let d = (2 * y + 1 - r.h).abs();
                (libm::sqrtf(((r.h * r.h - d * d).max(0)) as f32) / 2.0) as i32
            };
            let end = (fill - bulge).clamp(0, r.w) as usize;
            let o = ((r.y + y) * s.w + r.x) as usize;
            let b = (y * r.w) as usize;
            s.px[o..o + end].copy_from_slice(&bar.px[b..b + end]);
        }
        s.ring(r, r.h / 2, px(sc, 1).max(1), tokens::BORDER, 256);
        let name = self.items.get(self.default).map(|i| i.entry.title.clone()).unwrap_or_default();
        let (sec, num, old) = (String::from(" s"), format!("{secs}"), format!("{}", self.digit.1));
        let starts = if self.english { " starts in " } else { " startet in " };
        let nw = self.text.width(Weight::SemiBold, fs, &num).max(self.text.width(Weight::SemiBold, fs, "0"));
        let max = r.w - px(sc, 40) - nw - self.text.width(Weight::Regular, fs, &format!("{starts}{sec}"));
        let head = format!("{}{starts}", self.text.fit(Weight::Regular, fs, &name, max));
        let hw = self.text.width(Weight::Regular, fs, &head);
        let w = hw + nw + self.text.width(Weight::Regular, fs, &sec);
        let x = r.x + (r.w - w) / 2;
        self.text.draw(s, Weight::Regular, fs, x, base, &head, tokens::TEXT, 256);
        // Rollende Zahl: die alte wandert nach oben hinaus, die neue rollt nach
        let t = if self.animate && self.digit.1 != 0 {
            bezier(tokens::EASE_OUT, now.saturating_sub(self.digit.2) as f32 / tokens::OPEN as f32)
        } else {
            1.0
        };
        let travel = px(sc, 26) as f32;
        let clip = Rect::new(x, r.y + px(sc, 4), r.w, r.h - px(sc, 8));
        if t < 1.0 {
            let y = base - (travel * t) as i32;
            self.text.draw_clip(s, Weight::SemiBold, fs, x + hw, y, &old, tokens::TEXT, ((1.0 - t) * 256.0) as i32, clip);
        }
        let y = base + (travel * (1.0 - t)) as i32;
        self.text.draw_clip(s, Weight::SemiBold, fs, x + hw, y, &num, tokens::TEXT, (t * 256.0) as i32, clip);
        self.text.draw(s, Weight::Regular, fs, x + hw + nw, base, &sec, tokens::TEXT, 256);
    }

    /// Abschluss: alles blendet ins Schwarz, das Symbol des gewählten Systems gleitet in die Mitte
    fn render_leave(&mut self, index: Option<usize>, t: f32) -> Vec<Rect> {
        let full = self.frame.rect();
        if self.first {
            self.scratch.copy_from(&self.bg, full);
        } else if t == 0.0 || self.settled {
            // Letztes Menübild einmal festhalten
            self.scratch.copy_from(&self.frame, full);
            self.settled = false;
        }
        let dim = ((1.0 - bezier(tokens::EASE_OUT, t)) * 256.0) as i32;
        self.scratch.dim_into(&mut self.frame, full, dim);
        if let Some(it) = index.and_then(|i| self.items.get(i)) {
            if let Some(ic) = &it.icon {
                let e = bezier(tokens::EASE_OUT, t);
                let (sx, sy) = ((it.rect.x + it.icon_c.0) as f32, (it.rect.y + it.icon_c.1 - px(self.scale, LIFT)) as f32);
                let cx = sx + (self.w as f32 / 2.0 - sx) * e;
                let cy = sy + (self.h as f32 / 2.0 - sy) * e;
                // Am Ende ganz schwarz: der nächste Bootloader übernimmt einen leeren Bildschirm
                let a = ((1.0 - ((t - 0.75) / 0.25).clamp(0.0, 1.0)) * 256.0) as i32;
                self.frame.image_scaled(ic, cx as i32, cy as i32, ic.w, a);
            }
        }
        alloc::vec![full]
    }

    /// Meldung statt des Menüs (z. B. „Windows ließ sich nicht starten“): zurück in Ruhelage
    pub fn failed(&mut self, now: u64) {
        self.leaving = None;
        self.deadline = None;
        self.first = true;
        self.settled = false;
        self.start = now.saturating_sub(60_000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loaders::arrange;

    fn entries() -> Vec<Entry> {
        arrange(alloc::vec![
            Entry::new("nocta.conf", "Nocta", Kind::Nocta),
            Entry::new("auto-windows", "Windows", Kind::Windows),
            Entry::new("nocta-safe.conf", "Sicherer Modus", Kind::Variant),
            Entry::new("fw", "BIOS", Kind::Firmware),
            Entry::new("off", "Ausschalten", Kind::PowerOff),
        ])
    }
    fn ui(cfg: &Config) -> Ui {
        Ui::new(640, 400, entries(), cfg, None, cfg.mode == Mode::Timer, 0)
    }
    /// Läuft bis zur ersten Aktion, höchstens `max` ms
    fn run(u: &mut Ui, from: u64, max: u64) -> Option<(u64, Action)> {
        (from..=max).step_by(20).find_map(|t| {
            u.render(t);
            u.tick(t).map(|a| (t, a))
        })
    }

    #[test]
    fn timer_starts_default() {
        let c = Config { timeout: 3, default: "auto-windows".into(), ..Config::default() };
        let (t, a) = run(&mut ui(&c), 0, 9000).unwrap();
        assert_eq!(a, Action::Launch(1));
        assert!((3000..4500).contains(&t), "{t}");
    }

    #[test]
    fn wait_never_starts() {
        let c = Config { mode: Mode::Wait, ..Config::default() };
        assert_eq!(run(&mut ui(&c), 0, 200_000 / 10), None);
    }

    #[test]
    fn key_stops_timer_and_navigates() {
        let mut u = ui(&Config::default());
        u.key(Key::Right, 100);
        assert!(!u.counting());
        assert_eq!(u.focus(), 1);
        u.key(Key::Right, 120);
        assert_eq!(u.focus(), 1, "am Rand bleibt die Auswahl stehen");
        assert_eq!(run(&mut u, 120, 12_000), None);
        u.key(Key::Down, 12_000);
        assert!(u.focus() >= 2);
        u.key(Key::Up, 12_100);
        u.key(Key::Char('n'), 12_200);
        assert_eq!(u.focus(), 0);
        u.key(Key::Enter, 12_300);
        assert_eq!(run(&mut u, 12_300, 13_500).unwrap().1, Action::Launch(0));
    }

    #[test]
    fn m_opens_classic_menu() {
        let mut u = ui(&Config { animations: false, ..Config::default() });
        u.render(0);
        u.key(Key::Char('M'), 10);
        u.render(10);
        assert_eq!(u.tick(10), Some(Action::Classic));
    }

    #[test]
    fn partial_redraw_equals_full_redraw() {
        // Nach einer Auswahl muss das teilweise neu gezeichnete Bild dem vollständigen gleichen
        let c = Config { mode: Mode::Wait, ..Config::default() };
        let mut a = ui(&c);
        for t in (0..3000).step_by(16) {
            a.render(t);
        }
        a.key(Key::Right, 3000);
        for t in (3000..5000).step_by(16) {
            a.render(t);
        }
        let mut b = ui(&c);
        b.select(1, 0);
        b.first = true;
        b.start = 0;
        b.render(60_000);
        let diff: Vec<(i32, i32)> =
            (0..640 * 400).filter(|&i| a.frame.px[i as usize] != b.frame.px[i as usize]).map(|i| (i % 640, i / 640)).collect();
        assert!(diff.is_empty(), "{} Pixel verschieden: {:?} … {:?}", diff.len(), diff.first(), diff.last());
    }

    #[test]
    fn odd_screens_and_many_systems_do_not_panic() {
        for (w, h) in [(640, 480), (800, 600), (1080, 1920), (5120, 1440)] {
            let mut e = entries();
            for i in 0..7 {
                e.push(Entry::new(&format!("x{i}.conf"), "Ein ziemlich langer Name", Kind::Other));
            }
            let mut u = Ui::new(w, h, arrange(e), &Config::default(), None, true, 0);
            for t in [0, 200, 900, 5000] {
                u.render(t);
            }
        }
        // Gar kein Eintrag
        let mut u = Ui::new(800, 600, Vec::new(), &Config::default(), None, false, 0);
        u.key(Key::Down, 0);
        u.key(Key::Left, 0);
        u.render(10);
    }

    #[test]
    fn curve_ends() {
        assert_eq!(bezier(tokens::EASE_OUT, 0.0), 0.0);
        assert_eq!(bezier(tokens::EASE_OUT, 1.0), 1.0);
        assert!(bezier(tokens::EASE_OUT, 0.25) > 0.6);
    }
}
