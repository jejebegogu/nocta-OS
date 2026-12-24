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
            // Der Trichter braucht Strecke: deutlich länger als ein Schließen, aber unter ½ s
            Kind::Minimize { .. } => m.close + 230,
            Kind::Restore { .. } => m.open + 120,
            Kind::Open | Kind::Resize { .. } => m.open,
            // Schwarzes Loch: Knittern, dann Einsaugen – braucht etwas mehr Zeit als ein Ausblenden
            Kind::Close => m.close + 260,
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
    /// Schließen: Fenster knittert und wird in ein schwarzes Loch in der Mitte gesaugt (0..1)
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
    pub fn get(&self) -> Option<WinAnim> {
        *self.0.borrow()
    }
    pub fn clear(&self) {
        *self.0.borrow_mut() = None;
    }
}

// ---- Schwarzes Loch (Schließen) ------------------------------------------------------------

/// Ein Stück des Fensterbilds beim Einsaugen: Quelle (Anteile 0..1), Ziel (logisch), Deckkraft
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoleTile {
    pub src: (f64, f64, f64, f64),
    pub dst: Rectangle<f64, Logical>,
    pub alpha: f32,
}

const HOLE_COLS: usize = 14;

/// Pseudozufall je Kachel (-1..1), fest pro Index: gleiches Knittermuster in jedem Bild
fn noise(i: usize, salt: u32) -> f64 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA77);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f64 / 32767.5 - 1.0
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Kacheln für Fortschritt `t` (0..1): Erst knittert das Fenster (Kacheln versetzen und
/// verziehen sich leicht), dann zieht ein Wirbel alles zur Mitte – innen zuerst, außen später,
/// immer schneller (wie Wasser im Abfluss). Nur Verschiebung und Größe je Kachel, keine
/// Drehung: billig genug für Software-Rendering.
pub fn hole_tiles(rect: Rectangle<f64, Logical>, t: f32) -> Vec<HoleTile> {
    let t = t.clamp(0.0, 1.0) as f64;
    let (w, h) = (rect.size.w.max(1.0), rect.size.h.max(1.0));
    let cols = HOLE_COLS;
    let rows = ((h / w * cols as f64).round() as usize).clamp(4, 20);
    let (tw, th) = (w / cols as f64, h / rows as f64);
    let c = (rect.loc.x + w / 2.0, rect.loc.y + h / 2.0);
    let rmax = (w * w + h * h).sqrt() / 2.0;
    // Knittern setzt sofort ein und ist nach gut einem Drittel voll da
    let crumple = smoothstep(0.0, 0.38, t);
    let mut out = Vec::with_capacity(cols * rows);
    for j in 0..rows {
        for i in 0..cols {
            let idx = j * cols + i;
            let (px, py) = (rect.loc.x + (i as f64 + 0.5) * tw, rect.loc.y + (j as f64 + 0.5) * th);
            let (dx, dy) = (px - c.0, py - c.1);
            let r = ((dx * dx + dy * dy).sqrt() / rmax).min(1.0);
            // Innen beginnt der Sog früher; alle sind bei t = 1 verschwunden
            let start = 0.12 + 0.36 * r;
            let u = ((t - start) / (1.0 - start)).clamp(0.0, 1.0);
            let e = u * u * (1.6 - 0.6 * u); // beschleunigt hinein
            let k = 1.0 - e;
            // Wirbel: innen stärker gedreht
            let ang = 2.4 * e * (1.25 - r);
            let (sa, ca) = ang.sin_cos();
            let (rx, ry) = ((dx * ca - dy * sa) * k, (dx * sa + dy * ca) * k);
            // Knittern: Versatz und Größe schwanken je Kachel, solange sie noch groß ist
            let jit = crumple * k;
            let ox = noise(idx, 1) * tw * 0.1 * jit;
            let oy = noise(idx, 2) * th * 0.1 * jit;
            let sx = (k.powf(1.25) * (1.0 - 0.14 * (0.5 + 0.5 * noise(idx, 3)) * jit)).max(0.0);
            let sy = (k.powf(1.25) * (1.0 - 0.14 * (0.5 + 0.5 * noise(idx, 4)) * jit)).max(0.0);
            // Knittern zieht die Kacheln etwas zusammen: feine Falten statt überlappender Kanten
            let (dw, dh) = (tw * sx + 0.5, th * sy + 0.5);
            let cx = c.0 + rx + ox;
            let cy = c.1 + ry + oy;
            let alpha = (1.0 - smoothstep(0.7, 1.0, e)) as f32;
            if alpha <= 0.002 || dw < 0.3 || dh < 0.3 {
                continue;
            }
            out.push(HoleTile {
                src: (i as f64 / cols as f64, j as f64 / rows as f64, (i + 1) as f64 / cols as f64, (j + 1) as f64 / rows as f64),
                dst: Rectangle::new((cx - dw / 2.0, cy - dh / 2.0).into(), (dw, dh).into()),
                alpha,
            });
        }
    }
    out
}

/// Größe des Lochs (Radius, logisch) bei Fortschritt `t`: wächst auf, schluckt, schließt sich
pub fn hole_radius(rect: Rectangle<f64, Logical>, t: f32) -> f64 {
    let t = t.clamp(0.0, 1.0) as f64;
    let m = rect.size.w.min(rect.size.h);
    let grow = smoothstep(0.05, 0.45, t);
    let close = 1.0 - smoothstep(0.82, 1.0, t);
    (m * 0.075).clamp(14.0, 44.0) * grow * close
}

#[cfg(test)]
mod tests {
    #[test]
    fn black_hole_starts_whole_and_ends_empty() {
        let r = Rectangle::new((100.0, 50.0).into(), (700.0, 500.0).into());
        let first = hole_tiles(r, 0.0);
        assert_eq!(first.len(), HOLE_COLS * 10);
        // Bei t = 0 deckt das Raster das Fenster ab (Kacheln minimal größer)
        let area: f64 = first.iter().map(|k| k.dst.size.w * k.dst.size.h).sum();
        assert!(area >= 700.0 * 500.0 && area < 700.0 * 500.0 * 1.05, "{area}");
        // In der Mitte: alles nah am Zentrum und klein
        let mid = hole_tiles(r, 0.8);
        let c = (450.0, 300.0);
        let spread: f64 = mid.iter().map(|k| ((k.dst.loc.x - c.0).abs()).max((k.dst.loc.y - c.1).abs())).fold(0.0, f64::max);
        assert!(spread < 350.0, "{spread}");
        assert!(hole_tiles(r, 1.0).is_empty(), "am Ende ist alles verschluckt");
        assert_eq!(hole_radius(r, 0.0), 0.0);
        assert!(hole_radius(r, 0.5) > 14.0);
        assert!(hole_radius(r, 1.0) < 0.5);
    }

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
