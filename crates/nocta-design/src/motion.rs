//! Bewegung: kubische Bézier-Kurven aus den Tokens auswerten und einfache Animationen
//! (Start, Dauer, Kurve) – gemeinsam für Compositor und Shell-Clients.

use std::time::{Duration, Instant};

/// y-Wert der Kurve (x1, y1, x2, y2) an der Stelle x ∈ [0,1] (wie CSS cubic-bezier).
pub fn ease(c: [f32; 4], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.0 || x >= 1.0 {
        return x;
    }
    let [x1, y1, x2, y2] = c;
    let bez = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let dbez = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    // Newton, Rückfall auf Bisektion
    let mut t = x;
    for _ in 0..8 {
        let d = dbez(x1, x2, t);
        if d.abs() < 1e-6 {
            break;
        }
        t = (t - (bez(x1, x2, t) - x) / d).clamp(0.0, 1.0);
    }
    if (bez(x1, x2, t) - x).abs() > 1e-4 {
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..30 {
            t = (lo + hi) / 2.0;
            if bez(x1, x2, t) < x {
                lo = t
            } else {
                hi = t
            }
        }
    }
    bez(y1, y2, t)
}

/// Zeitlupe für Aufnahmen und Fehlersuche: NOCTA_ANIM_SLOW=6 macht alle Animationen der
/// Shell-Clients sechsmal langsamer (der Compositor liest dieselbe Variable).
pub fn slowdown() -> f32 {
    static F: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("NOCTA_ANIM_SLOW").ok().and_then(|v| v.parse().ok()).filter(|f: &f32| *f >= 1.0).unwrap_or(1.0))
}

/// Eine laufende Animation von `from` nach `to`.
#[derive(Clone, Copy, Debug)]
pub struct Anim {
    pub from: f32,
    pub to: f32,
    pub start: Instant,
    pub dur: Duration,
    pub curve: [f32; 4],
}

impl Anim {
    pub fn new(from: f32, to: f32, ms: u32, curve: [f32; 4]) -> Self {
        let dur = Duration::from_secs_f32(ms as f32 / 1000.0 * slowdown());
        Anim { from, to, start: Instant::now(), dur, curve }
    }
    /// Fester Wert (keine Bewegung)
    pub fn still(v: f32) -> Self {
        Anim { from: v, to: v, start: Instant::now(), dur: Duration::ZERO, curve: [0.0, 0.0, 1.0, 1.0] }
    }
    pub fn progress_at(&self, now: Instant) -> f32 {
        if self.dur.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(self.start).as_secs_f32() / self.dur.as_secs_f32()).min(1.0)
    }
    pub fn value_at(&self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * ease(self.curve, self.progress_at(now))
    }
    pub fn value(&self) -> f32 {
        self.value_at(Instant::now())
    }
    pub fn done_at(&self, now: Instant) -> bool {
        self.progress_at(now) >= 1.0
    }
    pub fn done(&self) -> bool {
        self.done_at(Instant::now())
    }
    /// Neues Ziel ab dem aktuellen Wert (unterbrechbar, ohne Sprung)
    pub fn retarget(&mut self, to: f32, ms: u32, curve: [f32; 4]) {
        if (self.to - to).abs() < f32::EPSILON {
            return;
        }
        *self = Anim::new(self.value(), to, ms, curve);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_hit_ends_and_shape() {
        let out = [0.16, 1.0, 0.3, 1.0];
        assert_eq!(ease(out, 0.0), 0.0);
        assert_eq!(ease(out, 1.0), 1.0);
        // ease-out: nach einem Viertel der Zeit schon deutlich mehr als die Hälfte gefüllt
        assert!(ease(out, 0.25) > 0.6, "{}", ease(out, 0.25));
        let linear = [0.0, 0.0, 1.0, 1.0];
        assert!((ease(linear, 0.37) - 0.37).abs() < 1e-3);
        // Feder schießt über 1 hinaus und kommt zurück
        let spring = [0.34, 1.32, 0.64, 1.0];
        let peak = (1..100).map(|i| ease(spring, i as f32 / 100.0)).fold(0.0, f32::max);
        assert!(peak > 1.02 && peak < 1.1, "{peak}");
    }

    #[test]
    fn anim_interpolates_and_retargets_without_jump() {
        let mut a = Anim::new(0.0, 10.0, 100, [0.0, 0.0, 1.0, 1.0]);
        let mid = a.start + Duration::from_millis(50);
        assert!((a.value_at(mid) - 5.0).abs() < 0.1);
        assert!(a.done_at(a.start + Duration::from_millis(100)));
        let before = a.value();
        a.retarget(0.0, 100, [0.0, 0.0, 1.0, 1.0]);
        assert!((a.value_at(a.start) - before).abs() < 0.5);
        assert_eq!(Anim::still(3.0).value(), 3.0);
    }
}
