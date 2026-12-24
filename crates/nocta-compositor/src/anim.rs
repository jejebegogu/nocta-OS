//! Fenster- und Panel-Animationen (Tokens aus `[motion]`): Öffnen federt auf, Minimieren wird
//! als Trichter („Genie“) ins Dock-Symbol gesaugt, Zurückholen quillt von dort wieder heraus,
//! Maximieren/Wiederherstellen gleitet von der alten zur neuen Größe. Hier steht nur die
//! Geometrie; render.rs wendet sie an.

use nocta_design::motion::ease;
use nocta_design::tokens;
use smithay::utils::{Logical, Point, Rectangle};
use std::cell::RefCell;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Open,
    /// Ins Ziel (Dock-Symbol, logische Koordinaten) – danach wirklich ausblenden
    Minimize {
        target: Point<f64, Logical>,
    },
    /// Aus dem Dock-Symbol zurück
    Restore {
        from: Point<f64, Logical>,
    },
    /// Fenster wurde geschlossen: Standbild schrumpft leicht und blendet aus
    Close,
    /// Von altem zu neuem Rechteck (Maximieren, Wiederherstellen)
    Resize {
        from: Rectangle<f64, Logical>,
        to: Rectangle<f64, Logical>,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct WinAnim {
    pub kind: Kind,
    pub start: Instant,
    pub dur: Duration,
}

/// Was render.rs anwenden soll: Deckkraft, Skalierung (x, y) um `origin`, dann Verschiebung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Xform {
    pub alpha: f32,
    pub scale: (f64, f64),
    pub origin: Point<f64, Logical>,
    pub offset: Point<f64, Logical>,
}

impl Xform {
    pub fn identity() -> Xform {
        Xform { alpha: 1.0, scale: (1.0, 1.0), origin: Point::from((0.0, 0.0)), offset: Point::from((0.0, 0.0)) }
    }
    pub fn is_identity(&self) -> bool {
        (self.alpha - 1.0).abs() < 1e-3
            && (self.scale.0 - 1.0).abs() < 1e-4
            && (self.scale.1 - 1.0).abs() < 1e-4
            && self.offset.x.abs() < 0.01
            && self.offset.y.abs() < 0.01
    }
}

impl WinAnim {
    pub fn new(kind: Kind) -> Self {
        Self::new_in(kind, None)
    }
    /// Wie `new`, aber im angegebenen Bereich (z. B. "shell" für Leiste und Dock)
    pub fn new_in(kind: Kind, area: Option<&str>) -> Self {
        let m = &tokens().motion;
        let ms = match kind {
            // Der Trichter braucht Strecke: deutlich länger als ein Schließen, aber unter ½ s
            Kind::Minimize { .. } => m.close + 230,
            Kind::Restore { .. } => m.open + 120,
            Kind::Open | Kind::Resize { .. } => m.open,
            // Schwarzes Loch: Knittern, dann Einsaugen – braucht etwas mehr Zeit als ein Ausblenden
            Kind::Close => m.close + 380,
        };
        // Tempo, Abschaltung je Bereich (Einstellungen → Animationen) und Zeitlupe
        let area = area.unwrap_or(match kind {
            Kind::Open => "open",
            Kind::Close => "close",
            Kind::Minimize { .. } | Kind::Restore { .. } => "minimize",
            Kind::Resize { .. } => "maximize",
        });
        WinAnim { kind, start: Instant::now(), dur: nocta_design::motion::scaled(area, ms) }
    }
    pub fn t(&self, now: Instant) -> f32 {
        if self.dur.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(self.start).as_secs_f32() / self.dur.as_secs_f32()).clamp(0.0, 1.0)
    }
    pub fn done(&self, now: Instant) -> bool {
        self.t(now) >= 1.0
    }

    /// Transformation für ein Fenster mit dem aktuellen sichtbaren Rechteck `rect`
    /// (inkl. Titelleiste, logische Koordinaten).
    pub fn xform(&self, rect: Rectangle<f64, Logical>, now: Instant) -> Xform {
        let m = &tokens().motion;
        let t = self.t(now);
        let center = Point::from((rect.loc.x + rect.size.w / 2.0, rect.loc.y + rect.size.h / 2.0));
        let lerp = |a: f64, b: f64, p: f64| a + (b - a) * p;
        match self.kind {
            Kind::Open => {
                let s = 0.9 + 0.1 * ease(m.ease_spring, t) as f64;
                Xform {
                    alpha: ease(m.ease_out, (t * 1.6).min(1.0)),
                    scale: (s, s),
                    origin: center,
                    offset: Point::from((0.0, lerp(14.0, 0.0, ease(m.ease_out, t) as f64))),
                }
            }
            Kind::Minimize { target } => {
                // beschleunigt hinein (Genie-artig: erst schrumpfen, dann fliegen)
                let e = ease(m.ease_accelerate, t) as f64;
                let s = lerp(1.0, 0.06, e);
                let fly = ease([0.5, 0.0, 0.75, 0.0], t) as f64 * 0.35 + e * 0.65;
                Xform {
                    alpha: 1.0 - ease([0.7, 0.0, 1.0, 1.0], t),
                    scale: (s, s),
                    origin: center,
                    offset: Point::from(((target.x - center.x) * fly, (target.y - center.y) * fly)),
                }
            }
            Kind::Restore { from } => {
                let e = ease(m.ease_out, t) as f64;
                let s = lerp(0.06, 1.0, ease(m.ease_spring, t) as f64);
                Xform {
                    alpha: ease(m.ease_out, (t * 1.8).min(1.0)),
                    scale: (s, s),
                    origin: center,
                    offset: Point::from(((from.x - center.x) * (1.0 - e), (from.y - center.y) * (1.0 - e))),
                }
            }
            Kind::Close => Xform { alpha: 1.0 - t, ..Xform::identity() },
            Kind::Resize { from, to: _ } => {
                // Inhalt hat (bald) die neue Größe `rect`; zeigen wir ihn so verzerrt, dass er das
                // Zwischenrechteck füllt.
                let p = ease(m.ease_out, t) as f64;
                let cur: Rectangle<f64, Logical> = Rectangle::new(
                    Point::from((lerp(from.loc.x, rect.loc.x, p), lerp(from.loc.y, rect.loc.y, p))),
                    (lerp(from.size.w, rect.size.w, p), lerp(from.size.h, rect.size.h, p)).into(),
                );
                Xform {
                    alpha: 1.0,
                    scale: (cur.size.w / rect.size.w.max(1.0), cur.size.h / rect.size.h.max(1.0)),
                    origin: rect.loc,
                    offset: Point::from((cur.loc.x - rect.loc.x, cur.loc.y - rect.loc.y)),
                }
            }
        }
    }
}

/// Animationen, die mit einem Standbild des Fensters arbeiten (render.rs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnapAnim {
    /// Genie-Fortschritt (0 = Fenster, 1 = ganz im Dock) und Ziel
    Genie(f64, Point<f64, Logical>),
    /// Standbild: Deckkraft, Skalierung um die Mitte, Verschiebung nach unten
    Fade { alpha: f32, scale: f64, dy: f64 },
    /// Schließen: Fenster wird wie ein Tuch geknüllt in die Mitte gezogen (0..1, hole.rs)
    Hole(f32),
}

impl WinAnim {
    pub fn snap(&self, now: Instant) -> Option<SnapAnim> {
        let t = self.t(now);
        let m = &tokens().motion;
        match self.kind {
            Kind::Minimize { target } => Some(SnapAnim::Genie(t as f64, target)),
            Kind::Restore { from } => Some(SnapAnim::Genie(1.0 - t as f64, from)),
            Kind::Close => {
                let _ = m;
                Some(SnapAnim::Hole(t))
            }
            _ => None,
        }
    }
}

/// Ein waagerechter Streifen des Fensterbilds: Quellzeilen (Anteil 0..1 der Bildhöhe) und
/// Zielrechteck (logisch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub src_v: (f64, f64),
    pub dst: Rectangle<f64, Logical>,
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Genie: Das Fensterbild `rect` wird bei Fortschritt `p` in Streifen zerlegt, die einem
/// Trichter zum Punkt `target` folgen.
///
/// Erst bildet sich der Trichter (die unteren Zeilen ziehen sich zur Symbolbreite und zur
/// Symbolmitte zusammen, oben bleibt das Fenster breit), dann rutscht der Inhalt beschleunigt
/// hinein und verschwindet am Symbol. `strip_h` ist die Streifenhöhe in logischen Pixeln.
pub fn genie_strips(rect: Rectangle<f64, Logical>, target: Point<f64, Logical>, p: f64, strip_h: f64) -> Vec<Strip> {
    let p = p.clamp(0.0, 1.0);
    let (y0, h, w) = (rect.loc.y, rect.size.h.max(1.0), rect.size.w.max(1.0));
    let cx = rect.loc.x + w / 2.0;
    // Trichterende: knapp über der Symbolmitte; liegt das Ziel nicht unter dem Fenster, wird
    // es künstlich darunter gelegt, damit der Trichter immer nach unten zeigt.
    let ty = target.y.max(y0 + h * 0.6);
    let span = ty - y0;
    let tip_w = 36.0_f64.min(w);
    let funnel = smooth(p / 0.45);
    let slide = nocta_design::motion::ease([0.55, 0.0, 0.85, 0.45], ((p - 0.22) / 0.78).clamp(0.0, 1.0) as f32) as f64;
    let shape = |y: f64| {
        let c = smooth((y - y0) / span) * funnel;
        (w + (tip_w - w) * c, cx + (target.x - cx) * c)
    };
    let n = (h / strip_h.max(1.0)).ceil().max(1.0) as usize;
    let row_y = |v: f64| y0 + v * h + slide * span;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (v0, v1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
        let (top, bottom) = (row_y(v0), row_y(v1));
        if top >= ty {
            break;
        }
        // Am Trichterende abschneiden: nur der Teil oberhalb ist noch zu sehen
        let (bottom, v1) = if bottom > ty { (ty, v0 + (v1 - v0) * (ty - top) / (bottom - top)) } else { (bottom, v1) };
        let (sw, scx) = shape((top + bottom) / 2.0);
        out.push(Strip { src_v: (v0, v1), dst: Rectangle::new((scx - sw / 2.0, top).into(), (sw, bottom - top).into()) });
    }
    out
}

/// Animationszustand eines Fensters oder Layers (in dessen user_data).
#[derive(Default)]
pub struct AnimSlot(pub RefCell<Option<WinAnim>>);

impl AnimSlot {
    pub fn start(&self, kind: Kind) {
        // Unterbrechen ohne Sprung: Resize nach Resize startet einfach neu ab dem jetzigen Bild
        *self.0.borrow_mut() = Some(WinAnim::new(kind));
    }
    /// Einblenden einer Shell-Fläche (Bereich "shell")
    pub fn start_shell(&self, kind: Kind) {
        *self.0.borrow_mut() = Some(WinAnim::new_in(kind, Some("shell")));
    }
    pub fn get(&self) -> Option<WinAnim> {
        *self.0.borrow()
    }
    pub fn clear(&self) {
        *self.0.borrow_mut() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rectangle<f64, Logical> {
        Rectangle::new((100.0, 100.0).into(), (400.0, 300.0).into())
    }

    #[test]
    fn open_starts_small_transparent_and_ends_identity() {
        let a = WinAnim::new(Kind::Open);
        let x0 = a.xform(rect(), a.start);
        assert!(x0.alpha < 0.01 && x0.scale.0 < 0.95);
        let end = a.xform(rect(), a.start + a.dur);
        assert!(end.is_identity(), "{end:?}");
    }

    #[test]
    fn minimize_flies_to_target_and_vanishes() {
        let target = Point::from((800.0, 950.0));
        let a = WinAnim::new(Kind::Minimize { target });
        let end = a.xform(rect(), a.start + a.dur);
        assert!(end.alpha < 0.01 && end.scale.0 < 0.1);
        let c = (300.0 + end.offset.x, 250.0 + end.offset.y);
        assert!((c.0 - 800.0).abs() < 1.0 && (c.1 - 950.0).abs() < 1.0, "{c:?}");
        // Mitte der Animation: schon kleiner, aber noch sichtbar
        let mid = a.xform(rect(), a.start + a.dur / 2);
        assert!(mid.alpha > 0.3 && mid.scale.0 < 1.0);
    }

    #[test]
    fn genie_starts_as_window_and_ends_in_target() {
        let r = rect();
        let target = Point::from((800.0, 950.0));
        let s0 = genie_strips(r, target, 0.0, 3.0);
        assert_eq!(s0.first().unwrap().dst.loc, r.loc);
        assert!(s0.iter().all(|s| (s.dst.size.w - 400.0).abs() < 1e-6));
        assert!((s0.last().unwrap().dst.loc.y + s0.last().unwrap().dst.size.h - 400.0).abs() < 1e-6);
        // Mitte: oben noch breit, unten schmal und Richtung Symbol verschoben
        let mid = genie_strips(r, target, 0.5, 3.0);
        let (first, last) = (mid.first().unwrap(), mid.last().unwrap());
        assert!(first.dst.size.w > last.dst.size.w);
        assert!(last.dst.loc.x + last.dst.size.w / 2.0 > 300.0);
        assert!(mid.iter().all(|s| s.dst.loc.y + s.dst.size.h <= 950.0 + 1e-6));
        // Ende: nichts mehr zu sehen
        assert!(genie_strips(r, target, 1.0, 3.0).is_empty());
    }

    #[test]
    fn resize_goes_from_old_to_new_rect() {
        let from = Rectangle::new((100.0, 100.0).into(), (400.0, 300.0).into());
        let to = Rectangle::new((0.0, 40.0).into(), (1600.0, 960.0).into());
        let a = WinAnim::new(Kind::Resize { from, to });
        let x0 = a.xform(to, a.start);
        // Anfang: neuer Inhalt auf altes Rechteck gestaucht
        assert!((x0.scale.0 - 0.25).abs() < 1e-3 && (x0.offset.x - 100.0).abs() < 1e-3 && (x0.offset.y - 60.0).abs() < 1e-3);
        assert!(a.xform(to, a.start + a.dur).is_identity());
        let _ = Duration::ZERO;
    }
}
