//! Rechnen mit Tintenstrichen: Abstände, Schnittpunkte, Treffer, Zuschneiden und Verformen.
//!
//! Quellen: Microsoft-Dokumentation zu `IInkStrokeDisp` und `IInkDisp` (NearestPoint, HitTestCircle,
//! HitTestWithRectangle, HitTestWithLasso, GetRectangleIntersections, Split, Clip, PolylineCusps).
//!
//! Punkte liegen im Tintenraum (HIMETRIC, 1/100 mm). Eine Stelle auf einem Strich ist wie in der
//! Dokumentation eine Kommazahl: 1,5 liegt halb zwischen dem zweiten und dem dritten Punkt.

pub type Point = (i32, i32);
type P = (f64, f64);

fn real(p: Point) -> P {
    (p.0 as f64, p.1 as f64)
}
fn minus(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}
fn cross(a: P, b: P) -> f64 {
    a.0 * b.1 - a.1 * b.0
}
fn dot(a: P, b: P) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

/// Rechteck: links, oben, rechts, unten
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl Rect {
    /// Dieselbe Fläche mit links ≤ rechts und oben ≤ unten
    pub fn ordered(self) -> Rect {
        Rect {
            left: self.left.min(self.right),
            top: self.top.min(self.bottom),
            right: self.left.max(self.right),
            bottom: self.top.max(self.bottom),
        }
    }
    fn holds(&self, p: Point) -> bool {
        (self.left..=self.right).contains(&p.0) && (self.top..=self.bottom).contains(&p.1)
    }
    pub fn union(self, o: Rect) -> Rect {
        Rect { left: self.left.min(o.left), top: self.top.min(o.top), right: self.right.max(o.right), bottom: self.bottom.max(o.bottom) }
    }
}

/// Umriss der Punkte, nach allen Seiten um eine halbe Stiftspitze vergrößert
pub fn bounds(points: &[Point], pen: (f32, f32)) -> Option<Rect> {
    let one = |&(x, y): &Point| Rect { left: x, top: y, right: x, bottom: y };
    let r = points.iter().map(one).reduce(Rect::union)?;
    let (dx, dy) = ((pen.0 / 2.0).ceil() as i32, (pen.1 / 2.0).ceil() as i32);
    Some(Rect {
        left: r.left.saturating_sub(dx),
        top: r.top.saturating_sub(dy),
        right: r.right.saturating_add(dx),
        bottom: r.bottom.saturating_add(dy),
    })
}

/// Nächste Stelle auf dem Strich und ihr Abstand
pub fn nearest(points: &[Point], to: Point) -> Option<(f64, f64)> {
    let to = real(to);
    let far = |a: P| dot(minus(to, a), minus(to, a)).sqrt();
    let mut best = (0.0, far(real(*points.first()?)));
    for (i, w) in points.windows(2).enumerate() {
        let (a, d) = (real(w[0]), minus(real(w[1]), real(w[0])));
        let len = dot(d, d);
        let t = if len == 0.0 { 0.0 } else { (dot(minus(to, a), d) / len).clamp(0.0, 1.0) };
        let dist = far((a.0 + t * d.0, a.1 + t * d.1));
        if dist < best.1 {
            best = (i as f64 + t, dist);
        }
    }
    Some(best)
}

/// Schnittpunkt zweier Strecken als Anteile (0 bis 1) auf beiden; gleichgerichtete zählen nicht
fn meet(a: [Point; 2], b: [Point; 2]) -> Option<(f64, f64)> {
    let (p, q) = (real(a[0]), real(b[0]));
    let (r, s) = (minus(real(a[1]), p), minus(real(b[1]), q));
    let n = cross(r, s);
    if n == 0.0 {
        return None;
    }
    let (t, u) = (cross(minus(q, p), s) / n, cross(minus(q, p), r) / n);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}
fn sorted(mut v: Vec<f64>) -> Vec<f64> {
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    v
}
/// Stellen, an denen `a` den Strich `b` kreuzt
pub fn crossings(a: &[Point], b: &[Point]) -> Vec<f64> {
    let hit = |(i, w): (usize, &[Point])| {
        b.windows(2).filter_map(|x| meet([w[0], w[1]], [x[0], x[1]])).map(|(t, _)| i as f64 + t).collect::<Vec<_>>()
    };
    sorted(a.windows(2).enumerate().flat_map(hit).collect())
}
/// Stellen, an denen ein Strich sich selbst kreuzt; jede Kreuzung zählt auf beiden Ästen
pub fn self_crossings(p: &[Point]) -> Vec<f64> {
    let mut v = Vec::new();
    for i in 0..p.len().saturating_sub(1) {
        for j in i + 2..p.len() - 1 {
            if let Some((t, u)) = meet([p[i], p[i + 1]], [p[j], p[j + 1]]) {
                v.extend([i as f64 + t, j as f64 + u]);
            }
        }
    }
    sorted(v)
}

/// Teil einer Strecke im Rechteck als Anteile von Anfang und Ende (Verfahren von Liang und Barsky)
fn inside(a: Point, b: Point, r: &Rect) -> Option<(f64, f64)> {
    let ((x, y), d) = (real(a), minus(real(b), real(a)));
    let (mut from, mut to) = (0.0_f64, 1.0_f64);
    let edges = [(-d.0, x - r.left as f64), (d.0, r.right as f64 - x), (-d.1, y - r.top as f64), (d.1, r.bottom as f64 - y)];
    for (p, q) in edges {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            from = from.max(q / p);
        } else {
            to = to.min(q / p);
        }
    }
    (from <= to).then_some((from, to))
}
/// Abschnitte des Strichs im Rechteck, als Stellen von Anfang und Ende
pub fn sections(points: &[Point], r: &Rect) -> Vec<(f64, f64)> {
    if let [p] = points {
        return if r.holds(*p) { vec![(0.0, 0.0)] } else { Vec::new() };
    }
    let mut v: Vec<(f64, f64)> = Vec::new();
    for (i, w) in points.windows(2).enumerate() {
        let Some((a, b)) = inside(w[0], w[1], r) else { continue };
        let (a, b) = (i as f64 + a, i as f64 + b);
        match v.last_mut() {
            Some(last) if a - last.1 < 1e-9 => last.1 = b,
            _ => v.push((a, b)),
        }
    }
    v
}

/// Punkt an einer Stelle des Strichs
fn at(points: &[Point], f: f64) -> Point {
    let i = (f as usize).min(points.len() - 1);
    let (a, b) = (points[i], points[(i + 1).min(points.len() - 1)]);
    let mix = |a: i32, b: i32| (a as f64 + (b as f64 - a as f64) * f.fract()).round() as i32;
    (mix(a.0, b.0), mix(a.1, b.1))
}
/// Stück des Strichs zwischen zwei Stellen, mit neuen Punkten an den Enden
pub fn piece(points: &[Point], from: f64, to: f64) -> Vec<Point> {
    let mut v = vec![at(points, from)];
    v.extend((from.floor() as usize + 1..to.ceil() as usize).map(|i| points[i]));
    if to > from {
        v.push(at(points, to));
    }
    v
}

/// Trifft eine Fläche genug vom Strich? Bei 0 Prozent reicht Berühren.
fn enough(points: &[Point], percent: f32, holds: impl Fn(Point) -> bool, touches: impl Fn() -> bool) -> bool {
    let n = points.iter().filter(|p| holds(**p)).count();
    if percent <= 0.0 {
        return n > 0 || touches();
    }
    n as f64 * 100.0 >= percent as f64 * points.len() as f64
}
pub fn in_rect(points: &[Point], r: &Rect, percent: f32) -> bool {
    enough(points, percent, |p| r.holds(p), || !sections(points, r).is_empty())
}
pub fn in_lasso(points: &[Point], lasso: &[Point], percent: f32) -> bool {
    if area(lasso) == 0.0 {
        return false;
    }
    let mut ring = lasso.to_vec();
    ring.push(lasso[0]);
    enough(points, percent, |p| in_polygon(lasso, p), || !crossings(points, &ring).is_empty())
}
fn area(p: &[Point]) -> f64 {
    (0..p.len()).map(|i| cross(real(p[i]), real(p[(i + 1) % p.len()]))).sum::<f64>().abs()
}
fn in_polygon(poly: &[Point], p: Point) -> bool {
    let p = real(p);
    let mut odd = false;
    for i in 0..poly.len() {
        let (a, b) = (real(poly[i]), real(poly[(i + 1) % poly.len()]));
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            odd = !odd;
        }
    }
    odd
}
/// Der wirksame Teil eines Lassos: die Schleife bis zur ersten Stelle, an der es sich selbst kreuzt
pub fn lasso_loop(p: &[Point]) -> Vec<Point> {
    for j in 2..p.len().saturating_sub(1) {
        let first = (0..j - 1).filter_map(|i| meet([p[i], p[i + 1]], [p[j], p[j + 1]]).map(|(t, u)| (i as f64 + t, u)));
        if let Some((from, _)) = first.min_by(|a, b| a.1.total_cmp(&b.1)) {
            let mut v = vec![at(p, from)];
            v.extend(&p[from.floor() as usize + 1..=j]);
            return v;
        }
    }
    p.to_vec()
}

/// Ecken: Anfang, Ende und jeder Punkt, an dem die Richtung um mehr als 60 Grad springt
pub fn cusps(p: &[Point]) -> Vec<i32> {
    let turn = |i: usize| {
        let (a, b) = (minus(real(p[i]), real(p[i - 1])), minus(real(p[i + 1]), real(p[i])));
        let len = (dot(a, a) * dot(b, b)).sqrt();
        len > 0.0 && dot(a, b) / len < 0.5
    };
    let last = p.len().saturating_sub(1);
    (0..p.len()).filter(|&i| i == 0 || i == last || turn(i)).map(|i| i as i32).collect()
}

/// Verformung wie XFORM: x' = m11·x + m21·y + dx, y' = m12·x + m22·y + dy
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    pub m: [f32; 6],
}
impl Matrix {
    pub const UNIT: Matrix = Matrix { m: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
    pub fn shift(x: f32, y: f32) -> Matrix {
        Matrix { m: [1.0, 0.0, 0.0, 1.0, x, y] }
    }
    pub fn scale(x: f32, y: f32) -> Matrix {
        Matrix { m: [x, 0.0, 0.0, y, 0.0, 0.0] }
    }
    pub fn shear(x: f32, y: f32) -> Matrix {
        Matrix { m: [1.0, y, x, 1.0, 0.0, 0.0] }
    }
    /// Drehung im Uhrzeigersinn (die y-Achse zeigt nach unten) um einen Punkt
    pub fn turn(degrees: f32, x: f32, y: f32) -> Matrix {
        let (s, c) = degrees.to_radians().sin_cos();
        Matrix::shift(-x, -y).then(Matrix { m: [c, s, -s, c, x, y] })
    }
    /// Von einem Rechteck auf ein anderes; eine Seite ohne Ausdehnung wird nur verschoben
    pub fn fit(from: Rect, to: Rect) -> Matrix {
        let ratio = |a: i64, b: i64| if a == 0 { 1.0 } else { b as f64 / a as f64 };
        let sx = ratio(from.right as i64 - from.left as i64, to.right as i64 - to.left as i64);
        let sy = ratio(from.bottom as i64 - from.top as i64, to.bottom as i64 - to.top as i64);
        let (dx, dy) = (to.left as f64 - sx * from.left as f64, to.top as f64 - sy * from.top as f64);
        Matrix { m: [sx as f32, 0.0, 0.0, sy as f32, dx as f32, dy as f32] }
    }
    /// Erst `self`, dann `o`
    pub fn then(self, o: Matrix) -> Matrix {
        let (a, b) = (self.m, o.m);
        Matrix {
            m: [
                a[0] * b[0] + a[1] * b[2],
                a[0] * b[1] + a[1] * b[3],
                a[2] * b[0] + a[3] * b[2],
                a[2] * b[1] + a[3] * b[3],
                a[4] * b[0] + a[5] * b[2] + b[4],
                a[4] * b[1] + a[5] * b[3] + b[5],
            ],
        }
    }
    /// Faktor für die Fläche; 0 heißt nicht umkehrbar
    pub fn det(&self) -> f32 {
        self.m[0] * self.m[3] - self.m[1] * self.m[2]
    }
    pub fn apply(&self, p: Point) -> Point {
        let ((x, y), m) = (real(p), self.m.map(f64::from));
        ((m[0] * x + m[2] * y + m[4]).round() as i32, (m[1] * x + m[3] * y + m[5]).round() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: Rect = Rect { left: 0, top: 0, right: 100, bottom: 100 };

    #[test]
    fn nearest_place_is_a_fraction() {
        assert_eq!(nearest(&[(0, 0), (100, 0), (200, 0)], (150, 30)), Some((1.5, 30.0)));
        assert_eq!(nearest(&[(5, 5)], (5, 9)), Some((0.0, 4.0)));
        assert_eq!(nearest(&[], (0, 0)), None);
    }
    #[test]
    fn clipping_keeps_what_is_inside() {
        let line = [(-100, 50), (50, 50), (300, 50)];
        let s = sections(&line, &BOX);
        assert_eq!(s.len(), 1);
        assert_eq!(piece(&line, s[0].0, s[0].1), [(0, 50), (50, 50), (100, 50)]);
        // Hinaus und wieder hinein: zwei Stücke
        assert_eq!(sections(&[(50, 50), (150, 50), (150, 60), (50, 60)], &BOX), [(0.0, 0.5), (2.5, 3.0)]);
        assert!(sections(&[(200, 0), (200, 100)], &BOX).is_empty());
    }
    #[test]
    fn percent_counts_points() {
        let line = [(50, 50), (60, 50), (300, 50), (400, 50)];
        assert!(in_rect(&line, &BOX, 50.0) && !in_rect(&line, &BOX, 51.0));
        // Durchgezogen, ohne dass ein Punkt innen liegt
        assert!(in_rect(&[(-50, 50), (150, 50)], &BOX, 0.0));
    }
    #[test]
    fn lasso_ends_at_its_first_crossing() {
        let tail = [(0, 0), (100, 0), (100, 100), (50, 100), (50, -100)];
        let l = lasso_loop(&tail);
        assert_eq!(l, [(50, 0), (100, 0), (100, 100), (50, 100)]);
        assert!(in_lasso(&[(75, 50), (80, 60)], &l, 100.0) && !in_lasso(&[(25, 50)], &l, 0.0));
        assert!(!in_lasso(&[(5, 0)], &[(0, 0), (10, 0), (20, 0)], 0.0), "eine Gerade umschließt nichts");
    }
    #[test]
    fn crossings_and_corners() {
        let l = [(0, 0), (0, 100), (100, 100)];
        assert_eq!(cusps(&l), [0, 1, 2]);
        assert_eq!(cusps(&[(0, 0), (10, 1), (20, 0)]), [0, 2]);
        assert_eq!(crossings(&[(0, 0), (100, 0)], &[(25, -5), (25, 5)]), [0.25]);
        assert_eq!(self_crossings(&[(0, 0), (100, 0), (100, 50), (50, 50), (50, -50)]), [0.5, 3.5]);
    }
    #[test]
    fn matrices_turn_and_fit() {
        assert_eq!(Matrix::turn(90.0, 0.0, 0.0).apply((10, 0)), (0, 10));
        assert_eq!(Matrix::turn(180.0, 10.0, 10.0).apply((0, 0)), (20, 20));
        assert_eq!(Matrix::shear(2.0, 0.0).apply((0, 10)), (20, 10));
        assert_eq!(Matrix::shear(1.0, 1.0).det(), 0.0);
        let to = Rect { left: 10, top: 10, right: 20, bottom: 210 };
        let m = Matrix::fit(BOX, to);
        assert_eq!((m.apply((0, 0)), m.apply((100, 100))), ((10, 10), (20, 210)));
    }
    #[test]
    fn bounds_include_the_pen() {
        let r = bounds(&[(0, 0), (10, 20)], (4.0, 2.0)).unwrap();
        assert_eq!(r, Rect { left: -2, top: -1, right: 12, bottom: 21 });
        assert_eq!(bounds(&[], (1.0, 1.0)), None);
    }
}
