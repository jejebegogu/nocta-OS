//! Umrisse rechnen: Figuren aus Strecken und kubischen Kurven, Striche, Maße und Punkttests.
//!
//! Quellen: Microsoft-Dokumentation „ID2D1Geometry“, „D2D1_ARC_SEGMENT“, „D2D1_STROKE_STYLE_PROPERTIES1“,
//! „D2D1::Matrix3x2F“ (Zeilenvektoren); die Umrechnung der Bögen steht in der SVG-Spezifikation, Anhang
//! „Elliptical arc implementation notes“. Striche rechnet das Paket tiny-skia-path.

pub type Point = (f32, f32);

/// Abbildung wie D2D1_MATRIX_3X2_F: x' = x·m11 + y·m21 + dx, y' = x·m12 + y·m22 + dy
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Matrix(pub [f32; 6]);
impl Matrix {
    pub const IDENTITY: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    pub fn scale(x: f32, y: f32) -> Matrix {
        Matrix([x, 0.0, 0.0, y, 0.0, 0.0])
    }
    pub fn shift(x: f32, y: f32) -> Matrix {
        Matrix([1.0, 0.0, 0.0, 1.0, x, y])
    }
    pub unsafe fn read(p: *const [f32; 6]) -> Matrix {
        if p.is_null() {
            Matrix::IDENTITY
        } else {
            Matrix(p.read_unaligned())
        }
    }
    pub fn map(&self, p: Point) -> Point {
        let m = &self.0;
        (p.0 * m[0] + p.1 * m[2] + m[4], p.0 * m[1] + p.1 * m[3] + m[5])
    }
    /// Erst `self`, dann `next`
    pub fn then(&self, next: &Matrix) -> Matrix {
        let (a, b) = (&self.0, &next.0);
        let row = |x: f32, y: f32| (x * b[0] + y * b[2], x * b[1] + y * b[3]);
        let (r, s, t) = (row(a[0], a[1]), row(a[2], a[3]), row(a[4], a[5]));
        Matrix([r.0, r.1, s.0, s.1, t.0 + b[4], t.1 + b[5]])
    }
    pub fn determinant(&self) -> f32 {
        self.0[0] * self.0[3] - self.0[1] * self.0[2]
    }
    pub fn invert(&self) -> Option<Matrix> {
        let d = self.determinant();
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        let m = &self.0;
        let (a, b, c, e) = (m[3] / d, -m[1] / d, -m[2] / d, m[0] / d);
        Some(Matrix([a, b, c, e, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * e)]))
    }
    /// Größte Streckung einer Richtung
    pub fn stretch(&self) -> f32 {
        let m = self.0.map(|v| v as f64);
        let sum = m[0] * m[0] + m[1] * m[1] + m[2] * m[2] + m[3] * m[3];
        let det = m[0] * m[3] - m[1] * m[2];
        ((sum + (sum * sum - 4.0 * det * det).max(0.0).sqrt()) / 2.0).sqrt() as f32
    }
    /// Bleiben waagerechte und senkrechte Kanten, was sie sind?
    pub fn is_upright(&self) -> bool {
        self.0[1] == 0.0 && self.0[2] == 0.0
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Segment {
    Line(Point),
    Curve(Point, Point, Point),
}
#[derive(Clone, Debug)]
pub struct Figure {
    pub start: Point,
    pub segments: Vec<Segment>,
    pub closed: bool,
    /// Nur solche Figuren zählen beim Füllen (D2D1_FIGURE_BEGIN_FILLED)
    pub filled: bool,
}
impl Figure {
    pub fn new(start: Point) -> Figure {
        Figure { start, segments: Vec::new(), closed: false, filled: true }
    }
    pub fn polygon(points: &[Point]) -> Figure {
        let segments = points[1..].iter().map(|p| Segment::Line(*p)).collect();
        Figure { start: points[0], segments, closed: true, filled: true }
    }
    pub fn end(&self) -> Point {
        match self.segments.last() {
            Some(Segment::Line(p) | Segment::Curve(_, _, p)) => *p,
            None => self.start,
        }
    }
    pub fn map(&self, m: &Matrix) -> Figure {
        let segments = self
            .segments
            .iter()
            .map(|s| match *s {
                Segment::Line(p) => Segment::Line(m.map(p)),
                Segment::Curve(a, b, c) => Segment::Curve(m.map(a), m.map(b), m.map(c)),
            })
            .collect();
        Figure { start: m.map(self.start), segments, ..*self }
    }
    /// Punkte des Streckenzugs, Kurven mit höchstens `tolerance` Abweichung zerlegt
    pub fn points(&self, tolerance: f32) -> Vec<Point> {
        let mut out = vec![self.start];
        let mut at = self.start;
        for s in &self.segments {
            match *s {
                Segment::Line(p) => out.push(p),
                Segment::Curve(a, b, c) => {
                    let bend = |p: Point, q: Point, r: Point| (p.0 - 2.0 * q.0 + r.0).hypot(p.1 - 2.0 * q.1 + r.1);
                    // Abweichung einer in n Strecken geteilten Kurve: höchstens 6/8 der Krümmung durch n²
                    let n = (bend(at, a, b).max(bend(a, b, c)) * 0.75 / tolerance.max(1e-4)).sqrt().ceil().clamp(1.0, 500.0) as u32;
                    for i in 1..n {
                        out.push(cubic(at, a, b, c, i as f32 / n as f32));
                    }
                    out.push(c);
                }
            }
            at = *out.last().unwrap_or(&at);
        }
        out
    }
}
fn cubic(p: Point, a: Point, b: Point, c: Point, t: f32) -> Point {
    let u = 1.0 - t;
    let (w, x, y, z) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (w * p.0 + x * a.0 + y * b.0 + z * c.0, w * p.1 + x * a.1 + y * b.1 + z * c.1)
}

/// Kreisbogen von 90 Grad als kubische Kurve: Länge der Stützstrecken
const KAPPA: f32 = 0.552_284_8;

#[derive(Clone, Debug, Default)]
pub struct Path {
    pub figures: Vec<Figure>,
    /// Füllregel „ungleich null“ (D2D1_FILL_MODE_WINDING), sonst abwechselnd
    pub winding: bool,
    /// Was ein Strich nachzieht, wenn einzelne Strecken davon ausgenommen sind
    pub lines: Option<Vec<Figure>>,
}
impl Path {
    pub fn rect([l, t, r, b]: [f32; 4]) -> Path {
        Path { figures: vec![Figure::polygon(&[(l, t), (r, t), (r, b), (l, b)])], winding: false, lines: None }
    }
    pub fn ellipse(c: Point, rx: f32, ry: f32) -> Path {
        Path::rounded([c.0 - rx, c.1 - ry, c.0 + rx, c.1 + ry], rx, ry)
    }
    pub fn rounded([l, t, r, b]: [f32; 4], rx: f32, ry: f32) -> Path {
        let (rx, ry) = (rx.abs().min((r - l).abs() / 2.0), ry.abs().min((b - t).abs() / 2.0));
        if rx == 0.0 || ry == 0.0 {
            return Path::rect([l, t, r, b]);
        }
        let (kx, ky) = (rx * (1.0 - KAPPA), ry * (1.0 - KAPPA));
        let mut f = Figure { closed: true, ..Figure::new((l + rx, t)) };
        f.segments = vec![
            Segment::Line((r - rx, t)),
            Segment::Curve((r - kx, t), (r, t + ky), (r, t + ry)),
            Segment::Line((r, b - ry)),
            Segment::Curve((r, b - ky), (r - kx, b), (r - rx, b)),
            Segment::Line((l + rx, b)),
            Segment::Curve((l + kx, b), (l, b - ky), (l, b - ry)),
            Segment::Line((l, t + ry)),
            Segment::Curve((l, t + ky), (l + kx, t), (l + rx, t)),
        ];
        Path { figures: vec![f], winding: false, lines: None }
    }
    pub fn line(a: Point, b: Point) -> Path {
        let mut f = Figure { filled: false, ..Figure::new(a) };
        f.segments.push(Segment::Line(b));
        Path { figures: vec![f], winding: false, lines: None }
    }
    pub fn map(&self, m: &Matrix) -> Path {
        let all = |f: &[Figure]| f.iter().map(|f| f.map(m)).collect();
        Path { figures: all(&self.figures), winding: self.winding, lines: self.lines.as_deref().map(all) }
    }
    /// Kanten der gefüllten Figuren, jede zum Anfang geschlossen
    pub fn edges(&self, tolerance: f32) -> Vec<(Point, Point)> {
        let mut out = Vec::new();
        for f in self.figures.iter().filter(|f| f.filled) {
            let p = f.points(tolerance);
            out.extend(p.windows(2).map(|w| (w[0], w[1])));
            if p[p.len() - 1] != p[0] {
                out.push((p[p.len() - 1], p[0]));
            }
        }
        out
    }
    /// Umschließendes Rechteck; ohne Punkte leer (links > rechts)
    pub fn bounds(&self, tolerance: f32) -> [f32; 4] {
        let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
        for (x, y) in self.figures.iter().flat_map(|f| f.points(tolerance)) {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
        b
    }
    pub fn contains(&self, p: Point, tolerance: f32) -> bool {
        let mut turns = 0;
        for (a, b) in self.edges(tolerance) {
            if (a.1 <= p.1) != (b.1 <= p.1) {
                let x = a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0);
                if x > p.0 {
                    turns += if a.1 <= p.1 { 1 } else { -1 };
                }
            }
        }
        if self.winding {
            turns != 0
        } else {
            turns % 2 != 0
        }
    }
    /// Länge aller Figuren
    pub fn length(&self, tolerance: f32) -> f32 {
        self.walk(tolerance).map(|(_, a, b)| distance(a, b)).sum()
    }
    /// Alle Strecken samt Nummer ihrer Figur, geschlossene Figuren mit der letzten Kante
    fn walk(&self, tolerance: f32) -> impl Iterator<Item = (usize, Point, Point)> + '_ {
        self.figures.iter().enumerate().flat_map(move |(i, f)| {
            let mut p = f.points(tolerance);
            if f.closed {
                p.push(f.start);
            }
            p.windows(2).map(|w| (i, w[0], w[1])).collect::<Vec<_>>()
        })
    }
    /// Punkt und Richtung (Länge 1) nach einer Strecke; hinter dem Ende der letzte Punkt
    pub fn point_at(&self, length: f32, tolerance: f32) -> Option<(Point, Point, usize)> {
        let mut left = length.max(0.0);
        let mut last = None;
        for (i, a, b) in self.walk(tolerance) {
            let d = distance(a, b);
            if d == 0.0 {
                continue;
            }
            let way = ((b.0 - a.0) / d, (b.1 - a.1) / d);
            if left <= d {
                return Some(((a.0 + way.0 * left, a.1 + way.1 * left), way, i));
            }
            left -= d;
            last = Some((b, way, i));
        }
        last
    }
    /// Fläche: bei der Regel „abwechselnd“ und bei Überschneidungen über Zeilen gerechnet
    pub fn area(&self, tolerance: f32) -> f32 {
        let edges = self.edges(tolerance);
        if self.figures.iter().filter(|f| f.filled).count() == 1 && convex(&edges) {
            return edges.iter().map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>().abs() / 2.0;
        }
        // Zwischen zwei Ecken ändert sich die Reihenfolge der Kanten höchstens in Schnittpunkten:
        // feine Streifen, in jedem zählt die Breite in der Mitte.
        let b = self.bounds(tolerance);
        if b[0] > b[2] {
            return 0.0;
        }
        const ROWS: usize = 4096;
        let step = (b[3] - b[1]) / ROWS as f32;
        let mut sum = 0.0f64;
        for i in 0..ROWS {
            let y = b[1] + (i as f32 + 0.5) * step;
            let mut cuts: Vec<(f32, i32)> = edges
                .iter()
                .filter(|(p, q)| (p.1 <= y) != (q.1 <= y))
                .map(|(p, q)| (p.0 + (y - p.1) / (q.1 - p.1) * (q.0 - p.0), if p.1 <= y { 1 } else { -1 }))
                .collect();
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut turns = 0;
            for w in cuts.windows(2) {
                turns += w[0].1;
                if if self.winding { turns != 0 } else { turns % 2 != 0 } {
                    sum += (w[1].0 - w[0].0) as f64;
                }
            }
        }
        (sum * step as f64) as f32
    }
}
fn distance(a: Point, b: Point) -> f32 {
    (b.0 - a.0).hypot(b.1 - a.1)
}
fn convex(edges: &[(Point, Point)]) -> bool {
    let mut sign = 0.0f32;
    let mut turn = 0.0f64;
    for (i, (a, b)) in edges.iter().enumerate() {
        let (c, d) = edges[(i + 1) % edges.len()];
        let (u, v) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
        let k = u.0 * v.1 - u.1 * v.0;
        if k * sign < 0.0 {
            return false;
        }
        if k != 0.0 {
            sign = k;
        }
        turn += (k as f64).atan2((u.0 * v.0 + u.1 * v.1) as f64);
    }
    turn.abs() < 1.5 * std::f64::consts::TAU // genau eine Umdrehung
}

/// Bogen einer Ellipse von `from` nach `to` als Kurven anhängen
pub fn arc(f: &mut Figure, to: Point, radius: Point, degrees: f32, clockwise: bool, large: bool) {
    let from = f.end();
    let (mut rx, mut ry) = (radius.0.abs() as f64, radius.1.abs() as f64);
    if from == to {
        return;
    }
    if rx == 0.0 || ry == 0.0 {
        f.segments.push(Segment::Line(to));
        return;
    }
    let (sin, cos) = (degrees as f64).to_radians().sin_cos();
    let half = ((from.0 - to.0) as f64 / 2.0, (from.1 - to.1) as f64 / 2.0);
    let p = (cos * half.0 + sin * half.1, -sin * half.0 + cos * half.1);
    // Zu kleine Radien wachsen, bis der Bogen beide Punkte erreicht
    let need = (p.0 / rx).powi(2) + (p.1 / ry).powi(2);
    if need > 1.0 {
        rx *= need.sqrt();
        ry *= need.sqrt();
    }
    let (a, b) = ((rx * p.1).powi(2), (ry * p.0).powi(2));
    let k = (((rx * ry).powi(2) - a - b) / (a + b)).max(0.0).sqrt() * if large == clockwise { -1.0 } else { 1.0 };
    let c = (k * rx * p.1 / ry, -k * ry * p.0 / rx);
    let start = ((p.1 - c.1) / ry).atan2((p.0 - c.0) / rx);
    let end = ((-p.1 - c.1) / ry).atan2((-p.0 - c.0) / rx);
    let mut sweep = end - start;
    if clockwise && sweep < 0.0 {
        sweep += std::f64::consts::TAU;
    } else if !clockwise && sweep > 0.0 {
        sweep -= std::f64::consts::TAU;
    }
    let middle = ((from.0 + to.0) as f64 / 2.0, (from.1 + to.1) as f64 / 2.0);
    let place = |x: f64, y: f64| {
        let (x, y) = (c.0 + rx * x, c.1 + ry * y);
        ((cos * x - sin * y + middle.0) as f32, (sin * x + cos * y + middle.1) as f32)
    };
    let n = (sweep.abs() / std::f64::consts::FRAC_PI_2 - 1e-6).ceil().max(1.0) as u32;
    let step = sweep / n as f64;
    let h = 4.0 / 3.0 * (step / 4.0).tan();
    for i in 0..n {
        let (s0, c0) = (start + step * i as f64).sin_cos();
        let (s1, c1) = (start + step * (i + 1) as f64).sin_cos();
        let last = if i + 1 == n { to } else { place(c1, s1) };
        f.segments.push(Segment::Curve(place(c0 - h * s0, s0 + h * c0), place(c1 + h * s1, s1 - h * c1), last));
    }
}

// ---- Striche -------------------------------------------------------------------------------------------

/// D2D1_STROKE_STYLE_PROPERTIES1 samt eigenem Strichmuster
#[derive(Clone, Debug)]
pub struct Style {
    /// Anfang, Ende, Strichenden: FLAT 0, SQUARE 1, ROUND 2, TRIANGLE 3
    pub caps: [u32; 3],
    /// MITER 0, BEVEL 1, ROUND 2, MITER_OR_BEVEL 3
    pub join: u32,
    pub miter: f32,
    pub dash: u32,
    pub offset: f32,
    /// NORMAL 0, FIXED 1 (Breite ohne Abbildung), HAIRLINE 2 (immer ein Bildpunkt)
    pub transform: u32,
    pub dashes: Vec<f32>,
}
impl Default for Style {
    fn default() -> Style {
        Style { caps: [0; 3], join: 0, miter: 10.0, dash: 0, offset: 0.0, transform: 0, dashes: Vec::new() }
    }
}
impl Style {
    /// Längen des Musters in Strichbreiten
    fn pattern(&self) -> &[f32] {
        match self.dash {
            1 => &[2.0, 2.0],
            2 => &[0.0, 2.0],
            3 => &[2.0, 2.0, 0.0, 2.0],
            4 => &[2.0, 2.0, 0.0, 2.0, 0.0, 2.0],
            5 => &self.dashes,
            _ => &[],
        }
    }
}

/// Fläche des Strichs entlang `p`, danach mit `world` abgebildet
pub fn stroke(p: &Path, width: f32, style: &Style, world: &Matrix) -> Path {
    match style.transform {
        0 => outline(p, width, style, world.stretch()).map(world),
        1 => outline(&p.map(world), width, style, 1.0),
        _ => outline(&p.map(world), 1.0, style, 1.0),
    }
}
fn outline(p: &Path, width: f32, style: &Style, scale: f32) -> Path {
    use tiny_skia_path::{LineCap, LineJoin, PathBuilder, PathSegment, Stroke, StrokeDash};
    let width = width.abs();
    let mut out = Path { figures: Vec::new(), winding: true, lines: None };
    if width == 0.0 || !width.is_finite() {
        return out;
    }
    let cap = |c: u32| match c {
        1 => LineCap::Square,
        2 | 3 => LineCap::Round,
        _ => LineCap::Butt,
    };
    let dashed = !style.pattern().is_empty();
    let line_cap = cap(if dashed { style.caps[2] } else { style.caps[0] });
    let mut pattern: Vec<f32> = style.pattern().iter().map(|d| d.max(0.0) * width).collect();
    if pattern.len() % 2 != 0 {
        pattern.extend_from_within(..);
    }
    // Punkte ohne Länge kennt das Paket nur als sehr kurze Striche.
    let dash = dashed.then(|| StrokeDash::new(pattern.iter().map(|d| d.max(width * 1e-3)).collect(), style.offset * width)).flatten();
    let stroke = Stroke {
        width,
        miter_limit: style.miter.max(1.0),
        line_cap,
        line_join: match style.join {
            1 => LineJoin::Bevel,
            2 => LineJoin::Round,
            3 => LineJoin::Miter,
            _ => LineJoin::MiterClip,
        },
        dash: None,
    };
    for f in p.lines.as_ref().unwrap_or(&p.figures) {
        let mut b = PathBuilder::new();
        b.move_to(f.start.0, f.start.1);
        for s in &f.segments {
            match *s {
                Segment::Line(p) => b.line_to(p.0, p.1),
                Segment::Curve(p, q, r) => b.cubic_to(p.0, p.1, q.0, q.1, r.0, r.1),
            }
        }
        if f.closed {
            b.close();
        }
        let Some(mut path) = b.finish() else { continue };
        if let Some(d) = &dash {
            match path.dash(d, scale) {
                Some(p) => path = p,
                None => continue,
            }
        }
        let Some(path) = path.stroke(&stroke, scale) else { continue };
        let mut at: Option<Figure> = None;
        for s in path.segments() {
            match s {
                PathSegment::MoveTo(p) => {
                    out.figures.extend(at.take());
                    at = Some(Figure { closed: true, ..Figure::new((p.x, p.y)) });
                }
                PathSegment::LineTo(p) => {
                    if let Some(f) = &mut at {
                        f.segments.push(Segment::Line((p.x, p.y)));
                    }
                }
                PathSegment::QuadTo(c, p) => {
                    if let Some(f) = &mut at {
                        quadratic(f, (c.x, c.y), (p.x, p.y));
                    }
                }
                PathSegment::CubicTo(a, b, c) => {
                    if let Some(f) = &mut at {
                        f.segments.push(Segment::Curve((a.x, a.y), (b.x, b.y), (c.x, c.y)));
                    }
                }
                PathSegment::Close => {}
            }
        }
        out.figures.extend(at);
    }
    out
}
/// Quadratische Kurve als kubische: Stützpunkte auf zwei Dritteln des Wegs
pub fn quadratic(f: &mut Figure, c: Point, p: Point) {
    let s = f.end();
    let toward = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
    f.segments.push(Segment::Curve((toward(s.0, c.0), toward(s.1, c.1)), (toward(p.0, c.0), toward(p.1, c.1)), p));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn near(a: f32, b: f32, e: f32) {
        assert!((a - b).abs() < e, "{a} statt {b}");
    }
    #[test]
    fn matrix_order_and_inverse() {
        let m = Matrix::scale(2.0, 3.0).then(&Matrix::shift(10.0, 20.0));
        assert_eq!(m.map((1.0, 1.0)), (12.0, 23.0));
        let r = Matrix([0.0, 1.0, -1.0, 0.0, 5.0, 6.0]);
        let back = r.then(&r.invert().unwrap());
        for (a, b) in back.0.iter().zip(Matrix::IDENTITY.0) {
            near(*a, b, 1e-5);
        }
        near(m.stretch(), 3.0, 1e-5);
        assert!(Matrix([0.0; 6]).invert().is_none());
    }
    #[test]
    fn measures() {
        let c = Path::ellipse((10.0, 10.0), 5.0, 5.0);
        near(c.area(0.001), std::f32::consts::PI * 25.0, 0.1);
        near(c.length(0.001), std::f32::consts::TAU * 5.0, 0.05);
        assert!(c.contains((10.0, 10.0), 0.1) && !c.contains((6.0, 6.0), 0.1));
        // Zwei gleichläufige Quadrate ineinander: abwechselnd ein Rahmen, sonst voll
        let mut two = Path::rect([0.0, 0.0, 10.0, 10.0]);
        two.figures.extend(Path::rect([2.0, 2.0, 8.0, 8.0]).figures);
        near(two.area(0.1), 64.0, 0.2);
        assert!(!two.contains((5.0, 5.0), 0.1));
        two.winding = true;
        near(two.area(0.1), 100.0, 0.2);
        let (p, way, _) = Path::rect([0.0, 0.0, 10.0, 10.0]).point_at(15.0, 0.1).unwrap();
        assert_eq!((p, way), ((10.0, 5.0), (0.0, 1.0)));
    }
    #[test]
    fn arcs_reach_their_end() {
        // Halbkreis im Uhrzeigersinn (y nach unten): von links nach rechts über oben
        let mut f = Figure::new((0.0, 10.0));
        arc(&mut f, (20.0, 10.0), (10.0, 10.0), 0.0, true, false);
        let b = Path { figures: vec![f], winding: false, lines: None }.bounds(0.01);
        near(b[1], 0.0, 0.02);
        near(b[3], 10.0, 0.001);
        // Dreiviertelkreis
        let mut f = Figure::new((10.0, 0.0));
        arc(&mut f, (0.0, 10.0), (10.0, 10.0), 0.0, true, true);
        let b = Path { figures: vec![f], winding: false, lines: None }.bounds(0.01);
        near(b[2], 20.0, 0.02);
        near(b[3], 20.0, 0.02);
    }
    #[test]
    fn strokes() {
        let s = stroke(&Path::line((0.0, 0.0), (10.0, 0.0)), 2.0, &Style::default(), &Matrix::scale(2.0, 1.0));
        assert_eq!(s.bounds(0.1), [0.0, -1.0, 20.0, 1.0]);
        let hair = Style { transform: 2, ..Style::default() };
        assert_eq!(stroke(&Path::line((0.0, 0.0), (10.0, 0.0)), 5.0, &hair, &Matrix::scale(3.0, 3.0)).bounds(0.1), [0.0, -0.5, 30.0, 0.5]);
        // Muster 2 an, 2 aus in Strichbreiten: vier Striche auf 32 bei Breite 2
        let dash = Style { dash: 1, ..Style::default() };
        assert_eq!(stroke(&Path::line((0.0, 0.0), (32.0, 0.0)), 2.0, &dash, &Matrix::IDENTITY).figures.len(), 4);
    }
}
