//! Fenster- und Panel-Animationen (Tokens aus `[motion]`): Öffnen federt auf, Minimieren fliegt
//! schrumpfend ins Dock-Symbol, Zurückholen kommt von dort, Maximieren/Wiederherstellen gleitet
//! von der alten zur neuen Größe. Berechnet nur die Transformation; render.rs wendet sie an.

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
    /// Von altem zu neuem Rechteck (Maximieren, Wiederherstellen)
    Resize {
        from: Rectangle<f64, Logical>,
        to: Rectangle<f64, Logical>,
    },
}

/// Zeitlupe für Aufnahmen und Fehlersuche: NOCTA_ANIM_SLOW=6 macht alles sechsmal langsamer.
fn slowdown() -> f32 {
    static F: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("NOCTA_ANIM_SLOW").ok().and_then(|v| v.parse().ok()).filter(|f: &f32| *f >= 1.0).unwrap_or(1.0))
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
        let m = &tokens().motion;
        let ms = match kind {
            Kind::Minimize { .. } => m.close + 90, // Flug ins Dock braucht etwas mehr Strecke
            Kind::Restore { .. } => m.open + 40,
            Kind::Open | Kind::Resize { .. } => m.open,
        };
        WinAnim { kind, start: Instant::now(), dur: Duration::from_millis(ms as u64).mul_f32(slowdown()) }
    }
    pub fn t(&self, now: Instant) -> f32 {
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

/// Animationszustand eines Fensters oder Layers (in dessen user_data).
#[derive(Default)]
pub struct AnimSlot(pub RefCell<Option<WinAnim>>);

impl AnimSlot {
    pub fn start(&self, kind: Kind) {
        // Unterbrechen ohne Sprung: Resize nach Resize startet einfach neu ab dem jetzigen Bild
        *self.0.borrow_mut() = Some(WinAnim::new(kind));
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
