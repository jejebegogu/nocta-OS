//! Netze aus Dreiecken: ID2D1Mesh, die Senke zum Füllen und das Zerlegen von Umrissen (Tessellate).
//!
//! Quellen: Microsoft-Dokumentation „ID2D1Mesh“, „ID2D1TessellationSink“, „ID2D1RenderTarget::FillMesh“,
//! „ID2D1Geometry::Tessellate“.

use super::super::com::*;
use super::path::{Figure, Path, Point};
use super::resources::IRESOURCE;
use super::{get_factory, WRONG_STATE};
use crate::win::{comrest, heap};
use std::sync::{Arc, Mutex, OnceLock};

const E_OUTOFMEMORY: HResult = 0x8007_000E_u32 as i32;
const IMESH: Iid = guid(0x2cd9_06c2, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);
const ITESSELLATION: Iid = guid(0x2cd9_06c1, 0x12e2, 0x11dc, 0x9fed_0011_43a0_55f9);

pub type Triangle = [Point; 3];
type Finished = OnceLock<Vec<Triangle>>;

pub struct Mesh {
    factory: Ref,
    triangles: Arc<Finished>,
    opened: Mutex<bool>,
}
impl Class for Mesh {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&MESH] }
    }
}
impl Mesh {
    pub fn new(factory: Ref) -> Mesh {
        Mesh { factory, triangles: Arc::default(), opened: Mutex::new(false) }
    }
    /// Alle Dreiecke als ein Umriss; `None`, solange die Senke offen ist
    pub fn path(&self) -> Option<Path> {
        let figures = self.triangles.get()?.iter().map(|t| Figure::polygon(&clockwise(*t))).collect();
        // Gleich gerichtete Dreiecke heben sich mit dieser Füllregel nirgends auf
        Some(Path { figures, winding: true, lines: None })
    }
}
fn clockwise([a, b, c]: Triangle) -> Triangle {
    if (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0) < 0.0 {
        [a, c, b]
    } else {
        [a, b, c]
    }
}
interface!(MESH, [IRESOURCE, IMESH], { mesh_factory => b"ww", open => b"ww" });

unsafe extern "win64" fn mesh_factory(this: usize, out: *mut u8) {
    get_factory(&data::<Mesh>(this).factory, out);
}
/// Ein Netz lässt sich genau einmal beschreiben
unsafe extern "win64" fn open(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let mesh = data::<Mesh>(this);
    if std::mem::replace(&mut *mesh.opened.lock().unwrap(), true) {
        return fail(out, WRONG_STATE);
    }
    give(out, Sink { target: mesh.triangles.clone(), list: Mutex::default() })
}

struct Sink {
    target: Arc<Finished>,
    list: Mutex<Vec<Triangle>>,
}
impl Class for Sink {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&SINK] }
    }
}
interface!(SINK, [ITESSELLATION], { add_triangles => b"www", close => b"w" });

unsafe extern "win64" fn add_triangles(this: usize, p: *const Triangle, n: u32) {
    if !p.is_null() {
        data::<Sink>(this).list.lock().unwrap().extend((0..n as usize).map(|i| p.add(i).read_unaligned()));
    }
}
unsafe extern "win64" fn close(this: usize) -> HResult {
    let sink = data::<Sink>(this);
    let list = std::mem::take(&mut *sink.list.lock().unwrap());
    sink.target.set(list).map_or(WRONG_STATE, |_| S_OK)
}

/// Dreiecke an eine Senke des Programms geben. Close ruft wie unter Windows das Programm selbst.
pub unsafe fn emit(list: &[Triangle], sink: usize) -> HResult {
    const ADD_TRIANGLES: usize = 3;
    const AT_ONCE: usize = 256;
    if sink == 0 {
        return E_INVALIDARG;
    }
    // Halde statt Stapel, damit 32-Bit-Programme die Punkte erreichen
    let room = heap::malloc(AT_ONCE * std::mem::size_of::<Triangle>()) as *mut Triangle;
    if room.is_null() {
        return E_OUTOFMEMORY;
    }
    for part in list.chunks(AT_ONCE) {
        for (i, t) in part.iter().enumerate() {
            room.add(i).write_unaligned(*t);
        }
        comrest::method(sink, ADD_TRIANGLES, &[room as usize, part.len()]);
    }
    heap::free(room as *mut u8);
    S_OK
}

/// Kante von oben nach unten; `turn` ist die ursprüngliche Richtung
struct Edge {
    top: (f64, f64),
    bottom: (f64, f64),
    turn: i32,
}
impl Edge {
    fn x(&self, y: f64) -> f64 {
        self.top.0 + (y - self.top.1) / (self.bottom.1 - self.top.1) * (self.bottom.0 - self.top.0)
    }
}

/// Zerlegt die gefüllte Fläche im Uhrzeigersinn in Dreiecke. Zwischen zwei Höhen, an denen eine Kante
/// anfängt, aufhört oder eine andere schneidet, besteht sie nur aus Trapezen.
pub fn triangles(path: &Path, tolerance: f32) -> Vec<Triangle> {
    let edges: Vec<Edge> = path
        .edges(tolerance)
        .into_iter()
        .filter(|(a, b)| a.1 != b.1 && [a.0, a.1, b.0, b.1].iter().all(|v| v.is_finite()))
        .map(|(a, b)| {
            let (p, q) = ((a.0 as f64, a.1 as f64), (b.0 as f64, b.1 as f64));
            if a.1 < b.1 {
                Edge { top: p, bottom: q, turn: 1 }
            } else {
                Edge { top: q, bottom: p, turn: -1 }
            }
        })
        .collect();
    let mut heights: Vec<f64> = edges.iter().flat_map(|e| [e.top.1, e.bottom.1]).collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup();
    let mut out = Vec::new();
    for w in heights.windows(2) {
        let band: Vec<&Edge> = edges.iter().filter(|e| e.top.1 <= w[0] && e.bottom.1 >= w[1]).collect();
        let mut cuts = vec![w[0], w[1]];
        for (i, a) in band.iter().enumerate() {
            for b in &band[i + 1..] {
                let (above, below) = (a.x(w[0]) - b.x(w[0]), a.x(w[1]) - b.x(w[1]));
                if above * below < 0.0 {
                    cuts.push(w[0] + (w[1] - w[0]) * above / (above - below));
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        for c in cuts.windows(2).filter(|c| c[1] > c[0]) {
            strip(&band, c[0], c[1], path.winding, &mut out);
        }
    }
    out
}
/// Ein Streifen, in dem sich keine Kanten schneiden
fn strip(band: &[&Edge], top: f64, bottom: f64, winding: bool, out: &mut Vec<Triangle>) {
    let mut order = band.to_vec();
    let middle = (top + bottom) / 2.0;
    order.sort_by(|a, b| a.x(middle).total_cmp(&b.x(middle)));
    let (mut turns, mut left) = (0, None);
    for e in order {
        turns += e.turn;
        let inside = if winding { turns != 0 } else { turns % 2 != 0 };
        match left {
            None if inside => left = Some(e),
            Some(l) if !inside => {
                let p = |e: &Edge, y: f64| (e.x(y) as f32, y as f32);
                let (a, b, c, d) = (p(l, top), p(e, top), p(e, bottom), p(l, bottom));
                if a.0 < b.0 {
                    out.push([a, b, c]);
                }
                if d.0 < c.0 {
                    out.push([a, c, d]);
                }
                left = None;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(list: &[Triangle]) -> f32 {
        list.iter()
            .map(|[a, b, c]| {
                let twice = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
                assert!(twice > 0.0, "im Uhrzeigersinn (y zeigt nach unten)");
                twice / 2.0
            })
            .sum()
    }
    fn close_to(a: f32, b: f32) {
        assert!((a - b).abs() < 0.02 * b, "{a} statt {b}");
    }

    #[test]
    fn covers_exactly_the_filled_area() {
        assert_eq!(triangles(&Path::rect([1.0, 2.0, 5.0, 4.0]), 0.1).len(), 2);
        close_to(size(&triangles(&Path::ellipse((10.0, 10.0), 5.0, 3.0), 0.01)), 15.0 * std::f32::consts::PI);
        // Loch bei abwechselnder Regel, volle Fläche bei „ungleich null“
        let mut ring = Path::rect([0.0, 0.0, 10.0, 10.0]);
        ring.figures.extend(Path::rect([2.0, 2.0, 8.0, 8.0]).figures);
        close_to(size(&triangles(&ring, 0.1)), 64.0);
        ring.winding = true;
        close_to(size(&triangles(&ring, 0.1)), 100.0);
        // Schleife, deren Kanten sich in der Mitte schneiden
        let bow = Figure::polygon(&[(0.0, 0.0), (4.0, 4.0), (4.0, 0.0), (0.0, 4.0)]);
        close_to(size(&triangles(&Path { figures: vec![bow], ..Path::default() }, 0.1)), 8.0);
        assert!(triangles(&Path::default(), 0.1).is_empty());
    }
}
