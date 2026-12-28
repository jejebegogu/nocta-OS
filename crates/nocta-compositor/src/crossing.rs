//! Mauszeiger von Bildschirm zu Bildschirm (D-215).
//!
//! Bildschirme liegen nach Pixeln nebeneinander. Stehen ein 34-Zoll-Bildschirm mit 1440 und ein
//! 27-Zoll-Bildschirm mit 1080 Zeilen gleich hoch auf dem Tisch, passen die Pixelhöhen nicht
//! zusammen: Der Zeiger käme weiter oben oder unten an, als er verschwand, und liefe unter dem
//! kürzeren ins Leere. Deshalb rechnet der Übergang nach der echten Größe (Millimeter aus der
//! EDID): Er kommt auf derselben Höhe an, auf der er den anderen Bildschirm verlassen hat. Hat der
//! Nachbar dort kein Bild, rutscht er an dessen nächste Stelle. Größe und Schärfe bleiben gleich.
//!
//! [`Span::Equal`]: benachbarte Bildschirme gelten als gleich hoch (bzw. breit), falls die
//! gemeldeten Millimeter nicht stimmen. [`Span::Pixels`]: nur Pixel zählen, wie unter Windows mit
//! „Cursorbewegung zwischen Bildschirmen erleichtern“.

use crate::state::Nocta;
use smithay::utils::{Logical, Point, Rectangle};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    #[default]
    Size,
    Equal,
    Pixels,
}

impl Span {
    pub fn id(self) -> &'static str {
        match self {
            Span::Size => "size",
            Span::Equal => "equal",
            Span::Pixels => "pixels",
        }
    }

    pub fn from_id(s: &str) -> Option<Span> {
        [Span::Size, Span::Equal, Span::Pixels].into_iter().find(|v| v.id() == s)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub rect: Rectangle<i32, Logical>,
    /// Breite und Höhe in Millimetern, schon gedreht; `None`: unbekannt
    pub mm: Option<(f64, f64)>,
}

/// Weicht die echte Länge höchstens so weit ab, gelten zwei Bildschirme als gleich lang
/// (die EDID rundet, und auf dem Tisch stehen sie bündig)
const SAME: f64 = 0.1;

/// Ein Bildschirm entlang der gemeinsamen Kante: Anfang, Länge (Pixel) und echte Länge
#[derive(Clone, Copy)]
struct Side {
    start: f64,
    len: f64,
    mm: Option<f64>,
}

/// Echte Längen zweier Nachbarn und wo der zweite beginnt, vom Anfang des ersten aus
fn real(a: Side, b: Side, span: Span) -> (f64, f64, f64) {
    let (la, lb) = match (span, a.mm, b.mm) {
        (Span::Equal, ..) => (1.0, 1.0),
        (Span::Size, Some(x), Some(y)) if (x - y).abs() <= SAME * x.max(y) => (1.0, 1.0),
        (Span::Size, Some(x), Some(y)) => (x, y),
        _ => return (a.len, b.len, b.start - a.start),
    };
    // Bündig oder mittig bleibt es auch in echt, sonst wandert die Lage anteilig mit
    let near = |x: f64, y: f64| (x - y).abs() <= 2.0;
    let at = if near(a.start, b.start) {
        0.0
    } else if near(a.start + a.len, b.start + b.len) {
        la - lb
    } else if near(2.0 * a.start + a.len, 2.0 * b.start + b.len) {
        (la - lb) / 2.0
    } else if la == lb {
        0.0
    } else {
        (b.start - a.start) / a.len * la
    };
    (la, lb, at)
}

/// Neue Zeigerstelle für die Bewegung `from` → `to`; immer auf einem Bildschirm
pub fn glide(screens: &[Screen], span: Span, from: Point<f64, Logical>, to: Point<f64, Logical>) -> Point<f64, Logical> {
    let (mut p, mut to) = ([from.x, from.y], [to.x, to.y]);
    let edge = |s: &Screen, axis: usize| {
        let (l, z) = (s.rect.loc, s.rect.size);
        let (start, len) = [(l.x, z.w), (l.y, z.h)][axis];
        (start as f64, (start + len) as f64)
    };
    let side = |s: &Screen, axis: usize| {
        let (start, end) = edge(s, axis);
        Side { start, len: end - start, mm: s.mm.map(|m| [m.0, m.1][axis]).filter(|v| *v > 0.0) }
    };
    let inside = |s: &Screen, p: [f64; 2]| (0..2).all(|a| p[a] >= edge(s, a).0 && p[a] < edge(s, a).1);
    let hold = |s: &Screen, p: [f64; 2]| -> [f64; 2] { std::array::from_fn(|a| p[a].clamp(edge(s, a).0, edge(s, a).1 - 1.0)) };
    let away = |s: &Screen| {
        let q = hold(s, p);
        (q[0] - p[0]).hypot(q[1] - p[1])
    };
    let start = screens
        .iter()
        .position(|s| inside(s, p))
        .or_else(|| (0..screens.len()).min_by(|a, b| away(&screens[*a]).total_cmp(&away(&screens[*b]))));
    let Some(mut at) = start else { return (to[0], to[1]).into() };
    if !inside(&screens[at], p) {
        p = hold(&screens[at], p);
    }
    // Ein schneller Ruck kann über mehrere Kanten gehen
    for _ in 0..2 * screens.len() + 2 {
        let s = &screens[at];
        if inside(s, to) {
            return (to[0], to[1]).into();
        }
        // Welche Kante zuerst? Anteil des Wegs bis dorthin
        let part = |a: usize| {
            let (lo, hi) = edge(s, a);
            let d = to[a] - p[a];
            if to[a] < lo {
                (lo - p[a]) / d
            } else if to[a] >= hi {
                (hi - p[a]) / d
            } else {
                f64::INFINITY
            }
        };
        let (px, py) = (part(0), part(1));
        let (axis, t) = if px <= py { (0, px) } else { (1, py) };
        let cross = 1 - axis;
        let (lo, hi) = edge(s, axis);
        let forward = to[axis] >= hi;
        let hit = p[cross] + (to[cross] - p[cross]) * t.clamp(0.0, 1.0);
        let rest = to[cross] - hit;
        // Nachbarn an dieser Kante: der, der in echt neben der Stelle steht, sonst der nächste
        let a = side(s, cross);
        let best = (0..screens.len())
            .filter(|n| {
                let e = edge(&screens[*n], axis);
                let touches = if forward { e.0 == hi } else { e.1 == lo };
                let (o, m) = (edge(&screens[*n], cross), edge(s, cross));
                *n != at && touches && o.0 < m.1 && m.0 < o.1
            })
            .map(|n| {
                let b = side(&screens[n], cross);
                let (la, lb, off) = real(a, b, span);
                let v = (hit - a.start) / a.len * la - off;
                let miss = (-v).max(v - lb).max(0.0) / la;
                (n, b.start + v.clamp(0.0, lb) / lb * b.len, miss)
            })
            .min_by(|x, y| x.2.total_cmp(&y.2));
        match best {
            Some((n, landed, _)) => {
                at = n;
                p[axis] = if forward { hi } else { lo - 1.0 };
                p[cross] = landed;
                p = hold(&screens[at], p);
                to[cross] = p[cross] + rest;
            }
            // Hier ist Schluss: an der Kante entlang weiter
            None => {
                p[axis] = if forward { hi - 1.0 } else { lo };
                p[cross] = hit;
                p = hold(s, p);
                to[axis] = p[axis];
            }
        }
    }
    let q = hold(&screens[at], to);
    (q[0], q[1]).into()
}

impl Nocta {
    /// Wohin eine Mausbewegung nach `to` führt
    pub fn pointer_glide(&self, to: Point<f64, Logical>) -> Point<f64, Logical> {
        let screens: Vec<Screen> = self
            .space
            .outputs()
            .filter_map(|o| {
                let size = o.current_transform().transform_size(o.physical_properties().size);
                let mm = (size.w > 0 && size.h > 0).then_some((size.w as f64, size.h as f64));
                Some(Screen { rect: self.space.output_geometry(o)?, mm })
            })
            .collect();
        glide(&screens, self.outputs_ui.span, self.pointer_location, to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: i32, y: i32, w: i32, h: i32, mm: (f64, f64)) -> Screen {
        Screen { rect: Rectangle::new((x, y).into(), (w, h).into()), mm: (mm.0 > 0.0).then_some(mm) }
    }

    /// 34 Zoll mit 3440×1440 neben 27 Zoll mit 1920×1080, oben bündig
    fn desk() -> [Screen; 2] {
        [screen(0, 0, 3440, 1440, (797.0, 334.0)), screen(3440, 0, 1920, 1080, (598.0, 336.0))]
    }

    fn go(s: &[Screen], span: Span, from: (f64, f64), to: (f64, f64)) -> (i32, i32) {
        let p = glide(s, span, from.into(), to.into());
        assert!(s.iter().any(|s| s.rect.to_f64().contains(p)), "{p:?} liegt auf keinem Bildschirm");
        (p.x.round() as i32, p.y.round() as i32)
    }

    #[test]
    fn same_height_on_the_desk_is_same_height_for_the_pointer() {
        let s = desk();
        assert_eq!(go(&s, Span::Size, (3435.0, 720.0), (3445.0, 720.0)), (3445, 540), "Mitte bleibt Mitte");
        assert_eq!(go(&s, Span::Size, (3445.0, 540.0), (3435.0, 540.0)), (3435, 720), "und zurück");
        assert_eq!(go(&s, Span::Size, (3435.0, 1430.0), (3445.0, 1430.0)), (3445, 1073), "unten bleibt unten");
        assert_eq!(go(&s, Span::Size, (3435.0, 0.0), (3445.0, 0.0)), (3445, 0));
        // Innerhalb eines Bildschirms ändert sich nichts
        assert_eq!(go(&s, Span::Size, (100.0, 100.0), (180.0, 90.0)), (180, 90));
    }

    #[test]
    fn pixels_ease_into_the_shorter_neighbour() {
        let s = desk();
        assert_eq!(go(&s, Span::Pixels, (3435.0, 720.0), (3445.0, 720.0)), (3445, 720));
        assert_eq!(go(&s, Span::Pixels, (3435.0, 1300.0), (3445.0, 1300.0)), (3445, 1079), "kein Hängenbleiben");
        let blind = [screen(0, 0, 3440, 1440, (0.0, 0.0)), s[1]];
        assert_eq!(go(&blind, Span::Size, (3435.0, 720.0), (3445.0, 720.0)), (3445, 720), "ohne Millimeter zählen Pixel");
        assert_eq!(go(&blind, Span::Equal, (3435.0, 720.0), (3445.0, 720.0)), (3445, 540));
    }

    #[test]
    fn pointer_never_leaves_the_screens() {
        let s = desk();
        assert_eq!(go(&s, Span::Size, (4000.0, 1070.0), (4100.0, 1300.0)), (4100, 1079), "nicht unter den kürzeren");
        assert_eq!(go(&s, Span::Size, (5300.0, 10.0), (9000.0, -500.0)), (5359, 0));
        assert_eq!(go(&s, Span::Size, (4000.0, 1200.0), (4000.0, 1201.0)), (4000, 1079), "Lücke von früher");
        assert_eq!(glide(&[], Span::Size, (1.0, 1.0).into(), (2.0, 2.0).into()), (2.0, 2.0).into());
    }

    #[test]
    fn different_sizes_line_up_by_millimetres() {
        // 24 Zoll (300 mm) oben bündig neben 32 Zoll (400 mm), beide 1080 Zeilen
        let s = [screen(0, 0, 1920, 1080, (700.0, 400.0)), screen(1920, 0, 1920, 1080, (530.0, 300.0))];
        assert_eq!(go(&s, Span::Size, (1915.0, 540.0), (1925.0, 540.0)), (1925, 720), "200 mm von oben");
        assert_eq!(go(&s, Span::Size, (1915.0, 1000.0), (1925.0, 1000.0)), (1925, 1079), "darunter: nächste Stelle");
        assert_eq!(go(&s, Span::Size, (1925.0, 1079.0), (1915.0, 1079.0)), (1915, 809));
    }

    #[test]
    fn stacked_and_fast_moves() {
        // Unterer schmaler und mittig
        let s = [screen(0, 0, 2000, 1000, (600.0, 300.0)), screen(500, 1000, 1000, 1000, (580.0, 330.0))];
        assert_eq!(go(&s, Span::Size, (0.0, 990.0), (0.0, 1010.0)), (500, 1010), "gleich breit in echt");
        assert_eq!(go(&s, Span::Size, (1000.0, 990.0), (1000.0, 1010.0)), (1000, 1010));
        // Ruck über den mittleren hinweg
        let row = [0, 1000, 2000].map(|x| screen(x, 0, 1000, 1000, (300.0, 300.0)));
        assert_eq!(go(&row, Span::Size, (900.0, 400.0), (2100.0, 400.0)), (2100, 400));
    }

    #[test]
    fn ids_round_trip() {
        for s in [Span::Size, Span::Equal, Span::Pixels] {
            assert_eq!(Span::from_id(s.id()), Some(s));
        }
        assert_eq!(Span::from_id("x"), None);
    }
}
