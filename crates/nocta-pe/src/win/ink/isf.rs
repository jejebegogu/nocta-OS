//! Tinte im Format ISF (Ink Serialized Format) lesen und schreiben.
//!
//! Quellen: Microsoft, „Ink Serialized Format (ISF) Specification“ 1.0 (Marken, Aufbau, Packverfahren und
//! Tabellen im Anhang). Was dort offen bleibt (Reihenfolge der Bits und der 7-Bit-Gruppen, Wahl der
//! Tabelle, gebrochene Stiftbreiten), ist an der Beispieldatei aus Microsofts Dokumentation zu
//! `StrokeCollectionConverter` nachgemessen; sie ist unten der Test.

use super::model::{Matrix, Point};

const DRAW_ATTRS_TABLE: u64 = 2;
const DRAW_ATTRS_BLOCK: u64 = 3;
const STROKE_DESC_TABLE: u64 = 4;
const STROKE_DESC_BLOCK: u64 = 5;
const NO_X: u64 = 7;
const NO_Y: u64 = 8;
const DIDX: u64 = 9;
const STROKE: u64 = 10;
const SIDX: u64 = 13;
const TRANSFORM_TABLE: u64 = 15;
const TRANSFORM: u64 = 16;
const TRANSFORM_ISOTROPIC: u64 = 17;
const TRANSFORM_ANISOTROPIC: u64 = 18;
const TRANSFORM_TRANSLATE: u64 = 20;
const TRANSFORM_SCALE_TRANSLATE: u64 = 21;
const TIDX: u64 = 23;
const MIDX: u64 = 26;
const MANTISSA: u64 = 27;
/// Vorgegebene Eigenschaften zählen ab 50, die eines Programms ab 100
const PEN_STYLE: u64 = 50 + 17;
const COLOR: u64 = 50 + 18;
const PEN_WIDTH: u64 = 50 + 19;
const PEN_HEIGHT: u64 = 50 + 20;
const PEN_TIP: u64 = 50 + 21;
const DRAWING_FLAGS: u64 = 50 + 22;
const TRANSPARENCY: u64 = 50 + 30;
const CURVE_FITTING_ERROR: u64 = 50 + 31;
const RASTER: u64 = 50 + 37;

pub const FIT_TO_CURVE: u32 = 1;
pub const IGNORE_PRESSURE: u32 = 4;
pub const ANTI_ALIASED: u32 = 16;

/// Stifteigenschaften; `None` steht für die Vorgabe
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pen {
    pub color: Option<u32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub tip: Option<u32>,
    pub flags: Option<u32>,
    pub transparency: Option<u32>,
    pub raster: Option<u32>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub points: Vec<Point>,
    /// Stelle in [`Content::pens`]
    pub pen: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub pens: Vec<Pen>,
    pub strokes: Vec<Stroke>,
    /// Es gab Angaben, die Nocta nicht übernimmt
    pub skipped: bool,
}

/// Warum sich ein Strom nicht lesen lässt
#[derive(Debug, PartialEq)]
pub enum Error {
    Damaged,
    /// Gültig, aber Nocta kennt den Teil nicht
    Unknown(&'static str),
}
type Res<T> = Result<T, Error>;

// ---- Zahlen ------------------------------------------------------------------------------------------------

#[derive(Clone)]
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).ok_or(Error::Damaged)?;
        self.0 = b;
        Ok(a)
    }
    /// 7 Bit je Byte, die niedrigsten zuerst; das oberste Bit heißt „es geht weiter“
    fn number(&mut self) -> Res<u64> {
        let mut v = 0;
        for shift in (0..64).step_by(7) {
            let b = self.take(1)?[0];
            v |= ((b & 0x7F) as u64) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(Error::Damaged)
    }
    fn small(&mut self) -> Res<u32> {
        u32::try_from(self.number()?).map_err(|_| Error::Damaged)
    }
    /// Länge und so viele Byte
    fn block(&mut self) -> Res<Reader<'a>> {
        let n = usize::try_from(self.number()?).map_err(|_| Error::Damaged)?;
        self.take(n).map(Reader)
    }
    /// Eigenschaft mit Länge: Davor steht ein Byte für das Packverfahren, das die Länge nicht mitzählt
    fn property(&mut self) -> Res<(u8, &'a [u8])> {
        let n = usize::try_from(self.number()?).map_err(|_| Error::Damaged)?;
        let method = self.take(1)?[0];
        Ok((method, self.take(n)?))
    }
    fn floats<const N: usize>(&mut self) -> Res<[f32; N]> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = f32::from_le_bytes(self.take(4)?.try_into().unwrap());
        }
        Ok(out)
    }
}
fn number(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}
fn block(out: &mut Vec<u8>, content: &[u8]) {
    number(out, content.len() as u64);
    out.extend_from_slice(content);
}

// ---- Punkte ------------------------------------------------------------------------------------------------

/// Oberste zwei Bit des Packverfahrens: Huffman; die unteren drei wählen die Tabelle
const HUFFMAN: u8 = 0x80;
/// Bits je Wert, abhängig von der Zahl der Einsen davor
const TABLES: [&[u32]; 8] = [
    &[0, 1, 2, 4, 6, 8, 12, 16, 24, 32],
    &[0, 1, 1, 2, 4, 8, 12, 16, 24, 32],
    &[0, 1, 1, 1, 2, 4, 8, 14, 22, 32],
    &[0, 2, 2, 3, 5, 8, 12, 16, 24, 32],
    &[0, 3, 4, 5, 8, 12, 16, 24, 32],
    &[0, 4, 6, 8, 12, 16, 24, 32],
    &[0, 6, 8, 12, 16, 24, 32],
    &[0, 7, 8, 12, 16, 24, 32],
];
/// Kleinster Betrag je Zahl von Einsen
fn lowest(table: &[u32]) -> Vec<u64> {
    let mut next = 1;
    let mut out = vec![0];
    for bits in &table[1..] {
        out.push(next);
        next += 1u64 << (bits - 1);
    }
    out
}
/// Bits, das oberste jedes Bytes zuerst
struct Bits<'a> {
    from: &'a [u8],
    at: usize,
}
impl Bits<'_> {
    fn take(&mut self, n: u32) -> Res<u64> {
        let mut v = 0;
        for _ in 0..n {
            let byte = self.from.get(self.at / 8).ok_or(Error::Damaged)?;
            v = v << 1 | (byte >> (7 - self.at % 8) & 1) as u64;
            self.at += 1;
        }
        Ok(v)
    }
}
/// Eine Reihe von Werten. Gespeichert ist, wie sehr sich der Abstand zum Vorgänger ändert; vor dem
/// ersten Wert steht gedacht zweimal die 0.
fn unpack(r: &mut Reader, count: usize) -> Res<Vec<i32>> {
    let method = r.take(1)?[0];
    if method & 0xC0 != HUFFMAN {
        return Err(Error::Unknown("Punkte ohne Huffman-Verfahren"));
    }
    let table = TABLES[(method & 7) as usize];
    let low = lowest(table);
    let mut bits = Bits { from: r.0, at: 0 };
    // Jeder Wert braucht mindestens ein Bit
    if count > 8 * bits.from.len() {
        return Err(Error::Damaged);
    }
    let (mut value, mut step) = (0i32, 0i32);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let mut ones = 0;
        while bits.take(1)? == 1 {
            ones += 1;
            if ones == table.len() {
                return Err(Error::Unknown("Werte über 32 Bit"));
            }
        }
        if ones > 0 {
            let v = bits.take(table[ones])?;
            let size = (low[ones] + (v >> 1)) as i32;
            step = step.wrapping_add(if v & 1 == 1 { size.wrapping_neg() } else { size });
        }
        value = value.wrapping_add(step);
        out.push(value);
    }
    let used = bits.at.div_ceil(8);
    r.take(used)?;
    Ok(out)
}
/// Mit der Tabelle packen, die am wenigsten Platz braucht
fn pack(out: &mut Vec<u8>, values: impl Iterator<Item = i32>) {
    let (mut before, mut step) = (0i32, 0i32);
    let changes: Vec<i32> = values
        .map(|v| {
            let s = v.wrapping_sub(before);
            let change = s.wrapping_sub(step);
            (before, step) = (v, s);
            change
        })
        .collect();
    let ones = |low: &[u64], v: i32| low.iter().rposition(|l| *l <= v.unsigned_abs() as u64).unwrap_or(0);
    let cost = |t: &[u32]| -> usize {
        let low = lowest(t);
        changes.iter().map(|v| ones(&low, *v)).map(|n| n + 1 + t[n] as usize).sum()
    };
    let best = (0..TABLES.len()).min_by_key(|i| cost(TABLES[*i])).unwrap_or(0);
    let (table, low) = (TABLES[best], lowest(TABLES[best]));
    out.push(HUFFMAN | best as u8);
    let mut used = 0;
    let mut push = |v: u64, n: u32| {
        for i in (0..n).rev() {
            if used % 8 == 0 {
                out.push(0);
            }
            *out.last_mut().unwrap() |= ((v >> i & 1) as u8) << (7 - used % 8);
            used += 1;
        }
    };
    for v in &changes {
        let n = ones(&low, *v);
        push((1 << (n + 1)) - 2, n as u32 + 1);
        push((v.unsigned_abs() as u64 - low[n]) << 1 | (*v < 0) as u64, table[n]);
    }
}

// ---- Lesen -------------------------------------------------------------------------------------------------

/// Breite oder Höhe: ganze Zahl, dahinter auf Wunsch Tausendstel mit Vorzeichen
fn size(r: &mut Reader) -> Res<f32> {
    let whole = r.small()? as f32;
    let mut ahead = r.clone();
    if ahead.number() != Ok(MANTISSA) {
        return Ok(whole);
    }
    let (0, &[a, b]) = ahead.property()? else { return Err(Error::Unknown("gepackte Stiftbreite")) };
    *r = ahead;
    Ok(whole + i16::from_le_bytes([a, b]) as f32 / 1000.0)
}
fn pen(mut r: Reader, skipped: &mut bool) -> Res<Pen> {
    let mut p = Pen::default();
    while !r.0.is_empty() {
        match r.number()? {
            COLOR => p.color = Some(r.small()?),
            PEN_WIDTH => p.width = Some(size(&mut r)?),
            PEN_HEIGHT => p.height = Some(size(&mut r)?),
            PEN_TIP => p.tip = Some(r.small()?),
            DRAWING_FLAGS => p.flags = Some(r.small()?),
            TRANSPARENCY => p.transparency = Some(r.small()?),
            RASTER => p.raster = Some(u32::from_le_bytes(r.take(4)?.try_into().unwrap())),
            PEN_STYLE | CURVE_FITTING_ERROR => {
                r.number()?;
            }
            100.. => {
                r.property()?;
                *skipped = true;
            }
            _ => return Err(Error::Unknown("Stifteigenschaft")),
        }
    }
    Ok(p)
}
/// Striche ohne x oder y kann Nocta nicht darstellen
fn description(mut r: Reader) -> Res<()> {
    match r.0.is_empty() || !matches!(r.number()?, NO_X | NO_Y) {
        true => Ok(()),
        false => Err(Error::Unknown("Striche ohne x oder y")),
    }
}
fn transform(tag: u64, r: &mut Reader) -> Res<Matrix> {
    let m = match tag {
        TRANSFORM => r.floats()?,
        TRANSFORM_ISOTROPIC => {
            let [s] = r.floats()?;
            [s, 0.0, 0.0, s, 0.0, 0.0]
        }
        TRANSFORM_ANISOTROPIC => {
            let [x, y] = r.floats()?;
            [x, 0.0, 0.0, y, 0.0, 0.0]
        }
        TRANSFORM_TRANSLATE => {
            let [dx, dy] = r.floats()?;
            [1.0, 0.0, 0.0, 1.0, dx, dy]
        }
        TRANSFORM_SCALE_TRANSLATE => {
            let [x, y, dx, dy] = r.floats()?;
            [x, 0.0, 0.0, y, dx, dy]
        }
        _ => return Err(Error::Unknown("Verformung")),
    };
    if m.iter().all(|v| v.is_finite()) {
        Ok(Matrix { m })
    } else {
        Err(Error::Damaged)
    }
}

pub fn read(bytes: &[u8]) -> Res<Content> {
    let mut r = Reader(bytes);
    if r.number()? != 0 {
        return Err(Error::Damaged);
    }
    let mut r = r.block()?;
    let mut out = Content { pens: Vec::new(), strokes: Vec::new(), skipped: false };
    let (mut shapes, mut shape, mut current) = (Vec::new(), 0, 0);
    while !r.0.is_empty() {
        match r.number()? {
            0 => {
                // Rechteck des Tintenraums, für die Striche ohne Belang
                for _ in 0..4 {
                    r.number()?;
                }
            }
            DRAW_ATTRS_TABLE => {
                let mut t = r.block()?;
                while !t.0.is_empty() {
                    out.pens.push(pen(t.block()?, &mut out.skipped)?);
                }
            }
            DRAW_ATTRS_BLOCK => out.pens.push(pen(r.block()?, &mut out.skipped)?),
            STROKE_DESC_TABLE => {
                let mut t = r.block()?;
                while !t.0.is_empty() {
                    description(t.block()?)?;
                }
            }
            STROKE_DESC_BLOCK => description(r.block()?)?,
            TRANSFORM_TABLE => {
                let mut t = r.block()?;
                while !t.0.is_empty() {
                    let tag = t.number()?;
                    shapes.push(transform(tag, &mut t)?);
                }
            }
            tag @ TRANSFORM..=22 => shapes.push(transform(tag, &mut r)?),
            DIDX => current = r.small()? as usize,
            TIDX => shape = r.small()? as usize,
            SIDX | MIDX => {
                r.number()?;
            }
            STROKE => {
                let mut s = r.block()?;
                let count = usize::try_from(s.number()?).map_err(|_| Error::Damaged)?;
                let (x, y) = (unpack(&mut s, count)?, unpack(&mut s, count)?);
                // Danach kommen Druck, Tasten und eigene Angaben
                out.skipped |= !s.0.is_empty();
                let m = match shapes.get(shape) {
                    Some(m) => *m,
                    None if shapes.is_empty() && shape == 0 => Matrix::UNIT,
                    None => return Err(Error::Damaged),
                };
                let points = x.into_iter().zip(y).map(|p| m.apply(p)).collect();
                out.strokes.push(Stroke { points, pen: current });
            }
            // GUID-Liste, Maßeinheiten, Größe und genauere Verformungen tragen eine Länge
            tag @ (1 | 14 | 24 | 25 | 28..=31) => {
                r.block()?;
                out.skipped |= tag == 28;
            }
            50.. => {
                r.property()?;
                out.skipped = true;
            }
            _ => return Err(Error::Unknown("Marke")),
        }
    }
    if out.pens.is_empty() {
        out.pens.push(Pen::default());
    }
    if out.strokes.iter().any(|s| s.pen >= out.pens.len()) {
        return Err(Error::Damaged);
    }
    Ok(out)
}

// ---- Schreiben ---------------------------------------------------------------------------------------------

fn put_size(out: &mut Vec<u8>, tag: u64, v: f32) {
    number(out, tag);
    let whole = v.round();
    number(out, whole as u64);
    let rest = ((v - whole) * 1000.0).round() as i16;
    if rest != 0 {
        number(out, MANTISSA);
        out.extend([2, 0]); // zwei Byte, ungepackt
        out.extend(rest.to_le_bytes());
    }
}
fn put_pen(p: &Pen) -> Vec<u8> {
    let mut b = Vec::new();
    let mut plain = |tag: u64, v: Option<u32>| {
        if let Some(v) = v {
            number(&mut b, tag);
            number(&mut b, v as u64);
        }
    };
    plain(COLOR, p.color);
    plain(DRAWING_FLAGS, p.flags);
    plain(PEN_TIP, p.tip);
    plain(TRANSPARENCY, p.transparency);
    for (tag, v) in [(PEN_WIDTH, p.width), (PEN_HEIGHT, p.height)] {
        if let Some(v) = v {
            put_size(&mut b, tag, v);
        }
    }
    if let Some(v) = p.raster {
        number(&mut b, RASTER);
        b.extend(v.to_le_bytes());
    }
    b
}
/// Striche in HIMETRIC, ohne Verformung
pub fn write(pens: &[Pen], strokes: &[Stroke]) -> Vec<u8> {
    let mut b = Vec::new();
    let blocks: Vec<Vec<u8>> = pens.iter().map(put_pen).collect();
    match blocks.as_slice() {
        [] => {}
        [one] => {
            number(&mut b, DRAW_ATTRS_BLOCK);
            block(&mut b, one);
        }
        many => {
            let mut table = Vec::new();
            many.iter().for_each(|p| block(&mut table, p));
            number(&mut b, DRAW_ATTRS_TABLE);
            block(&mut b, &table);
        }
    }
    let mut current = 0;
    for s in strokes {
        if s.pen != current {
            current = s.pen;
            number(&mut b, DIDX);
            number(&mut b, current as u64);
        }
        let mut c = Vec::new();
        number(&mut c, s.points.len() as u64);
        pack(&mut c, s.points.iter().map(|p| p.0));
        pack(&mut c, s.points.iter().map(|p| p.1));
        number(&mut b, STROKE);
        block(&mut b, &c);
    }
    let mut out = vec![0];
    block(&mut out, &b);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beispiel aus Microsofts Dokumentation zu `StrokeCollectionConverter`: zwölf handgeschriebene Striche
    const SAMPLE: &str = "\
        AOoFAxBIEEVqGwIAWf9GahsCAFn/GRQyCACAEAIAAABCMwgAgAwCAAAAQhWrqtNBq6rTQaVh0MSr+ivFHyEVVFVVVVV1OkBUVVVV\
        VXU6QJ70SZ80DJrAVFVVVVV/pcAKU3yC/gEb+AX/k5Z8PwWBO5KktgJSUAAKjzyCwBZYLEoCJLd+Cbti873JlTUvn158doCC/gKb\
        +ApwAJslSywE2ALAAWPPIFhKWBKWAKAmwJVglAKACiMjgv3d+8Xi+fHWM2WC0zcm89+NSoL+A5P4DluNlhFIqpLKAAoaF4L+AhP4\
        CFAWAWCggv4Dc/gNty2yy5SrlKAKIhyC/gIb+Ai+JZc2XZOyb46vLQCC/gOL+A5YDNlWFjN3CwAKQFeC/gOr+A7VhUFZKCsS2WTc\
        2SyhKuWVLR3ly2LAXx574ssUgv4Dm/gOcCwEEpUTYSixUsuWygVZ79AQsWGyWUAKLCiC/gQT+BA9SWbllDfGqy3Lcu+OmfH8EIL+\
        BDv4EPXLKSpY3lVFhZuVZvKACkFggv4F2/gXlKLFuCVKTcsqUlkoRKBmk8zfFllS2ySlACwAgv4Ds/gO+WWWWLBLFllllSksAoSk\
        WG1kSbFu5AoAAAo/YoL+Biv4GJJU+P4qSalUBKWdkBYCbm+Nliyk1CVKgCxYNYqC/gQb+BBwO8ABYolDz4gAEzaw2AVCUKAsWCoo\
        CiAegv4Hw/gfEJe8zUoSgLCC/gNT+A0xM7Gdmdliay2VaAo0PoL+B7v4Hx5Yq3lc2xZsseeC3N8aDXjUpWW4UIL+A5P4DnhYqAIW\
        FkqpcrLZuJuWqSyxVAovNoL+CJP4IjnlkDvHeSbSVd9FqFlIoWAAgv4Dk/gOVc7gbmdyZ1LajFFJmlRKsoAKVXmC/go7+CjdRvre\
        dypaKmyLC7ytZQqFiyWbikAEvfg2pSVKS7liSwWJNsrbi4CC/gQD+A/9M2ACxUqKjcVuXKiosCWWKQSyhvKRUUWULCwEmyyu4gA=";

    #[test]
    fn microsofts_sample() {
        let bytes = crate::win::crypt32::b64_decode(SAMPLE).unwrap();
        let c = read(&bytes).unwrap();
        let counts: Vec<usize> = c.strokes.iter().map(|s| s.points.len()).collect();
        assert_eq!(counts, [124, 35, 23, 28, 87, 40, 96, 98, 30, 62, 54, 121]);
        assert!(!c.skipped);
        let width = c.pens[0].width.unwrap();
        // Vier Bildpunkte bei 96 dpi
        assert!((width - 4.0 * 2540.0 / 96.0).abs() < 0.001, "{width}");
        assert_eq!(c.pens[0].flags, Some(ANTI_ALIASED));
        // Handschrift springt nicht: Nachbarpunkte liegen nah beieinander
        let jump = c.strokes.iter().flat_map(|s| s.points.windows(2)).map(|p| (p[0].0 - p[1].0).abs().max((p[0].1 - p[1].1).abs()));
        assert!(jump.max().unwrap() < 600);
        // Neu geschrieben kommt dasselbe heraus
        assert_eq!(read(&write(&c.pens, &c.strokes)).unwrap(), c);
        // Abgeschnitten oder verändert: Fehler statt Absturz
        for n in 0..bytes.len() {
            assert!(read(&bytes[..n]).is_err());
            for v in [0, 0x7F, 0xFF] {
                let mut b = bytes.clone();
                b[n] = v;
                let _ = read(&b);
            }
        }
    }

    #[test]
    fn extremes_survive() {
        let ends = [0, 1, -1, 2, i32::MAX, i32::MIN, 0, 77, 70_000, -5_000_000];
        let points: Vec<Point> = ends.iter().map(|v| (*v, v.wrapping_mul(3))).collect();
        let pens = [
            Pen { width: Some(0.25), color: Some(0xFF_80_01), raster: Some(9), transparency: Some(200), ..Pen::default() },
            Pen { height: Some(12.5), tip: Some(1), ..Pen::default() },
        ];
        let strokes = [Stroke { points: points.clone(), pen: 1 }, Stroke { points: vec![(5, 5)], pen: 0 }];
        let c = read(&write(&pens, &strokes)).unwrap();
        assert_eq!((c.pens.as_slice(), c.strokes.as_slice()), (&pens[..], &strokes[..]));
    }
}
