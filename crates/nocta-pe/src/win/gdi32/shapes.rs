//! Weitere GDI-Zeichenfunktionen: Ursprünge und Modi des DC, Pinsel/Stifte aus Strukturen,
//! Rasteroperationen (ROP3 für PatBlt/BitBlt), Polygone, Bézierkurven, Bögen, Rundrechtecke,
//! Füllen, ExtTextOut.

use super::advanced::AD_COUNTERCLOCKWISE;
use super::*;

// ---- Ursprünge, Modi -------------------------------------------------------------------------

pub(super) fn with_dc<T>(hdc: usize, f: impl FnOnce(&mut Dc) -> T) -> Option<T> {
    gdi(|g| g.dcs.get_mut(&hdc).map(f))
}
unsafe fn put_point(p: *mut [i32; 2], v: (i32, i32)) {
    if !p.is_null() {
        *p = [v.0, v.1];
    }
}
unsafe extern "win64" fn SetWindowOrgEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32 {
    match with_dc(hdc, |d| std::mem::replace(&mut d.worg, (x, y))) {
        Some(o) => {
            put_point(old, o);
            1
        }
        None => 0,
    }
}
unsafe extern "win64" fn GetWindowOrgEx(hdc: usize, out: *mut [i32; 2]) -> i32 {
    with_dc(hdc, |d| d.worg).map_or(0, |o| {
        put_point(out, o);
        1
    })
}
unsafe extern "win64" fn OffsetWindowOrgEx(hdc: usize, dx: i32, dy: i32, old: *mut [i32; 2]) -> i32 {
    match with_dc(hdc, |d| {
        let n = (d.worg.0 + dx, d.worg.1 + dy);
        std::mem::replace(&mut d.worg, n)
    }) {
        Some(o) => {
            put_point(old, o);
            1
        }
        None => 0,
    }
}
unsafe extern "win64" fn SetViewportOrgEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32 {
    match with_dc(hdc, |d| std::mem::replace(&mut d.vorg, (x, y))) {
        Some(o) => {
            put_point(old, o);
            1
        }
        None => 0,
    }
}
unsafe extern "win64" fn GetViewportOrgEx(hdc: usize, out: *mut [i32; 2]) -> i32 {
    with_dc(hdc, |d| d.vorg).map_or(0, |o| {
        put_point(out, o);
        1
    })
}
unsafe extern "win64" fn OffsetViewportOrgEx(hdc: usize, dx: i32, dy: i32, old: *mut [i32; 2]) -> i32 {
    match with_dc(hdc, |d| {
        let n = (d.vorg.0 + dx, d.vorg.1 + dy);
        std::mem::replace(&mut d.vorg, n)
    }) {
        Some(o) => {
            put_point(old, o);
            1
        }
        None => 0,
    }
}
/// Nur MM_TEXT (1 logische Einheit = 1 Pixel); andere Abbildungsmodi melden einen Fehler.
extern "win64" fn SetMapMode(hdc: usize, mode: i32) -> i32 {
    if mode != 1 {
        eprintln!("nocta-pe: SetMapMode({mode}) wird noch nicht unterstützt (nur MM_TEXT)");
        return 0;
    }
    with_dc(hdc, |_| 1).unwrap_or(0)
}
extern "win64" fn GetMapMode(hdc: usize) -> i32 {
    with_dc(hdc, |_| 1).unwrap_or(0)
}
/// In MM_TEXT werden Ausdehnungen laut Dokumentation ignoriert.
unsafe extern "win64" fn SetWindowExtEx(hdc: usize, _x: i32, _y: i32, old: *mut [i32; 2]) -> i32 {
    put_point(old, (1, 1));
    with_dc(hdc, |_| 1).unwrap_or(0)
}
unsafe extern "win64" fn SetViewportExtEx(hdc: usize, _x: i32, _y: i32, old: *mut [i32; 2]) -> i32 {
    put_point(old, (1, 1));
    with_dc(hdc, |_| 1).unwrap_or(0)
}
unsafe extern "win64" fn GetWindowExtEx(hdc: usize, out: *mut [i32; 2]) -> i32 {
    put_point(out, (1, 1));
    with_dc(hdc, |_| 1).unwrap_or(0)
}
unsafe extern "win64" fn GetViewportExtEx(hdc: usize, out: *mut [i32; 2]) -> i32 {
    put_point(out, (1, 1));
    with_dc(hdc, |_| 1).unwrap_or(0)
}
unsafe extern "win64" fn LPtoDP(hdc: usize, pts: *mut [i32; 2], n: i32) -> i32 {
    let Some((ox, oy)) = with_dc(hdc, |d| d.offset()) else { return 0 };
    for p in std::slice::from_raw_parts_mut(pts, n.max(0) as usize) {
        p[0] += ox;
        p[1] += oy;
    }
    1
}
unsafe extern "win64" fn DPtoLP(hdc: usize, pts: *mut [i32; 2], n: i32) -> i32 {
    let Some((ox, oy)) = with_dc(hdc, |d| d.offset()) else { return 0 };
    for p in std::slice::from_raw_parts_mut(pts, n.max(0) as usize) {
        p[0] -= ox;
        p[1] -= oy;
    }
    1
}
/// Pinselursprung wird gespeichert; nocta-pe hat nur einfarbige Pinsel, er wirkt also nicht.
unsafe extern "win64" fn SetBrushOrgEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32 {
    match with_dc(hdc, |d| std::mem::replace(&mut d.brush_org, (x, y))) {
        Some(o) => {
            put_point(old, o);
            1
        }
        None => 0,
    }
}
unsafe extern "win64" fn GetBrushOrgEx(hdc: usize, out: *mut [i32; 2]) -> i32 {
    with_dc(hdc, |d| d.brush_org).map_or(0, |o| {
        put_point(out, o);
        1
    })
}
extern "win64" fn SetROP2(hdc: usize, mode: i32) -> i32 {
    if !(1..=16).contains(&mode) {
        return 0;
    }
    with_dc(hdc, |d| std::mem::replace(&mut d.rop2, mode)).unwrap_or(0)
}
extern "win64" fn GetROP2(hdc: usize) -> i32 {
    with_dc(hdc, |d| d.rop2).unwrap_or(0)
}
/// Gestreckte Blits nehmen immer das nächste Pixel (wie COLORONCOLOR); der Modus wird gemerkt.
extern "win64" fn SetStretchBltMode(hdc: usize, mode: i32) -> i32 {
    if !(1..=4).contains(&mode) {
        return 0;
    }
    with_dc(hdc, |d| std::mem::replace(&mut d.stretch, mode)).unwrap_or(0)
}
extern "win64" fn GetStretchBltMode(hdc: usize) -> i32 {
    with_dc(hdc, |d| d.stretch).unwrap_or(0)
}
extern "win64" fn SetPolyFillMode(hdc: usize, mode: i32) -> i32 {
    if mode != 1 && mode != 2 {
        return 0;
    }
    with_dc(hdc, |d| std::mem::replace(&mut d.poly_fill, mode)).unwrap_or(0)
}
extern "win64" fn GetPolyFillMode(hdc: usize) -> i32 {
    with_dc(hdc, |d| d.poly_fill).unwrap_or(0)
}
unsafe extern "win64" fn GetCurrentPositionEx(hdc: usize, out: *mut [i32; 2]) -> i32 {
    with_dc(hdc, |d| d.pos).map_or(0, |p| {
        put_point(out, p);
        1
    })
}

// ---- Pinsel, Stifte, Sonstiges --------------------------------------------------------------

/// LOGBRUSH: lbStyle, lbColor, lbHatch (ULONG_PTR). Nur BS_SOLID und BS_NULL.
unsafe extern "win64" fn CreateBrushIndirect(lb: *const u32) -> usize {
    if lb.is_null() {
        return 0;
    }
    match *lb {
        0 => CreateSolidBrush(*lb.add(1)),
        1 => gdi(|g| {
            let h = new_handle(g);
            g.objs.insert(h, Obj::Brush(None));
            h
        }),
        s => {
            eprintln!("nocta-pe: CreateBrushIndirect mit Stil {s} (Schraffur/Muster) wird noch nicht unterstützt");
            crate::teb::set_last_error(87);
            0
        }
    }
}
extern "win64" fn CreateHatchBrush(style: i32, _c: u32) -> usize {
    eprintln!("nocta-pe: CreateHatchBrush (Stil {style}) wird noch nicht unterstützt – nur einfarbige Pinsel");
    crate::teb::set_last_error(87);
    0
}
/// LOGPEN: lopnStyle, lopnWidth (POINT, nur x zählt), lopnColor
unsafe extern "win64" fn CreatePenIndirect(lp: *const i32) -> usize {
    if lp.is_null() {
        return 0;
    }
    CreatePen(*lp, *lp.add(1), *lp.add(3) as u32)
}
/// ExtCreatePen: Stil (unteres Byte), Breite, LOGBRUSH. Gestrichelte Linien werden durchgezogen.
unsafe extern "win64" fn ExtCreatePen(style: u32, width: u32, lb: *const u32, _n: u32, _st: *const u32) -> usize {
    if lb.is_null() || *lb > 1 {
        crate::teb::set_last_error(87);
        return 0;
    }
    let s = if *lb == 1 { 5 } else { (style & 0xF) as i32 };
    CreatePen(s, width as i32, *lb.add(1))
}
extern "win64" fn GdiFlush() -> i32 {
    1 // gdi32 zeichnet sofort, es gibt nichts zu sammeln
}
extern "win64" fn UnrealizeObject(h: usize) -> i32 {
    gdi(|g| g.objs.contains_key(&h)) as i32
}
/// Halbton-Palette: 6×6×6-Farbwürfel und Graustufen
extern "win64" fn CreateHalftonePalette(_hdc: usize) -> usize {
    let mut lp = vec![0u8; 4 + 4 * 256];
    lp[0..2].copy_from_slice(&0x300u16.to_le_bytes());
    let mut n = 0usize;
    for r in 0..6u8 {
        for g in 0..6u8 {
            for b in 0..6u8 {
                lp[4 + 4 * n..4 + 4 * n + 3].copy_from_slice(&[r * 51, g * 51, b * 51]);
                n += 1;
            }
        }
    }
    for i in 0..(256 - n) {
        let v = (i * 255 / (255 - n).max(1)) as u8;
        lp[4 + 4 * n + 4 * i..4 + 4 * n + 4 * i + 3].copy_from_slice(&[v, v, v]);
    }
    lp[2..4].copy_from_slice(&256u16.to_le_bytes());
    // SAFETY: vollständiges LOGPALETTE
    unsafe { CreatePalette(lp.as_ptr()) }
}
/// Eigene Schriftdateien kann der Textsatz (zwei feste Familien) noch nicht laden.
unsafe extern "win64" fn AddFontResourceW(p: *const u16) -> i32 {
    eprintln!(
        "nocta-pe: AddFontResource({}) – zusätzliche Schriften werden noch nicht unterstützt",
        super::super::fs::str_w(p).unwrap_or_default()
    );
    0
}
unsafe extern "win64" fn AddFontResourceExW(p: *const u16, _fl: u32, _r: usize) -> i32 {
    AddFontResourceW(p)
}
extern "win64" fn RemoveFontResourceW(_p: usize) -> i32 {
    0
}
extern "win64" fn RemoveFontResourceExW(_p: usize, _fl: u32, _r: usize) -> i32 {
    0
}

// ---- Rasteroperationen ------------------------------------------------------------------------

/// ROP3: Bit i des Codes ist das Ergebnis für (Muster P, Quelle S, Ziel D) = Bits (2, 1, 0) von i.
pub(super) fn rop3(code: u8, p: u32, s: u32, d: u32) -> u32 {
    let mut r = 0;
    for i in 0..8 {
        if code >> i & 1 != 0 {
            let pp = if i & 4 != 0 { p } else { !p };
            let ss = if i & 2 != 0 { s } else { !s };
            let dd = if i & 1 != 0 { d } else { !d };
            r |= pp & ss & dd;
        }
    }
    r & 0xFFFFFF
}
/// Braucht die Operation eine Quelle? (Ergebnis hängt von S ab)
pub(super) fn uses_source(code: u8) -> bool {
    (code >> 2 & 0x33) != (code & 0x33)
}
extern "win64" fn PatBlt(hdc: usize, x: i32, y: i32, w: i32, h: i32, rop: u32) -> i32 {
    let code = (rop >> 16) as u8;
    if uses_source(code) {
        crate::teb::set_last_error(87);
        return 0;
    }
    let (x0, x1) = if w < 0 { (x + w, x) } else { (x, x + w) };
    let (y0, y1) = if h < 0 { (y + h, y) } else { (y, y + h) };
    draw(hdc, |dc, objs, c| {
        let p = brush_color(objs, dc, dc.brush).unwrap_or(0);
        for yy in y0..y1 {
            for xx in x0..x1 {
                if let Some(d) = c.get(xx, yy) {
                    c.set(xx, yy, rop3(code, p, 0, d));
                }
            }
        }
    })
    .is_some() as i32
}
/// MaskBlt ohne Maske ist BitBlt mit der Vordergrund-Operation; Masken gibt es noch nicht.
extern "win64" fn MaskBlt(
    dst: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    src: usize,
    sx: i32,
    sy: i32,
    mask: usize,
    _mx: i32,
    _my: i32,
    rop: u32,
) -> i32 {
    if mask != 0 {
        eprintln!("nocta-pe: MaskBlt mit Maske wird noch nicht unterstützt");
        return 0;
    }
    BitBlt(dst, x, y, w, h, src, sx, sy, rop & 0x00FF_FFFF)
}

// ---- Linien und Formen ------------------------------------------------------------------------

/// Linie ohne Endpunkt (wie LineTo), Stiftbreite als Quadrat
fn line(c: &mut Canvas, (mut x0, mut y0): (i32, i32), (x, y): (i32, i32), w: i32, col: u32) {
    let (dx, dy) = ((x - x0).abs(), -(y - y0).abs());
    let (sx, sy) = (if x0 < x { 1 } else { -1 }, if y0 < y { 1 } else { -1 });
    let mut err = dx + dy;
    let half = w / 2;
    while (x0, y0) != (x, y) {
        if w <= 1 {
            c.set(x0, y0, col);
        } else {
            c.fill(x0 - half, y0 - half, x0 - half + w, y0 - half + w, col);
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}
fn stroke(c: &mut Canvas, pts: &[(i32, i32)], closed: bool, w: i32, col: u32) {
    for k in 1..pts.len() {
        line(c, pts[k - 1], pts[k], w, col);
    }
    if closed && pts.len() > 2 {
        line(c, pts[pts.len() - 1], pts[0], w, col);
    }
}
fn fill_spans(c: &mut Canvas, spans: &[region::R], col: u32) {
    for r in spans {
        c.fill(r.0, r.1, r.2, r.3, col);
    }
}
/// Gefüllte Form mit Umriss: Pinsel innen, Stift außen (Mischmodus des DC)
fn shape(hdc: usize, outline: &[(i32, i32)], closed: bool, fill: bool) -> i32 {
    draw(hdc, |dc, objs, c| {
        c.rop2 = dc.rop2;
        if fill {
            if let Some(col) = brush_color(objs, dc, dc.brush) {
                fill_spans(c, &region::polygon_spans(outline, dc.poly_fill), col);
            }
        }
        let (w, pc) = pen(objs, dc);
        if let Some(pc) = pc {
            stroke(c, outline, closed, w, pc);
        }
    })
    .is_some() as i32
}
unsafe fn points(p: *const [i32; 2], n: i32) -> Vec<(i32, i32)> {
    if p.is_null() || n <= 0 {
        return Vec::new();
    }
    std::slice::from_raw_parts(p, n as usize).iter().map(|a| (a[0], a[1])).collect()
}
unsafe extern "win64" fn Polygon(hdc: usize, p: *const [i32; 2], n: i32) -> i32 {
    if n < 2 {
        return 0;
    }
    shape(hdc, &points(p, n), true, true)
}
unsafe extern "win64" fn Polyline(hdc: usize, p: *const [i32; 2], n: i32) -> i32 {
    if n < 2 {
        return 0;
    }
    shape(hdc, &points(p, n), false, false)
}
unsafe extern "win64" fn PolylineTo(hdc: usize, p: *const [i32; 2], n: i32) -> i32 {
    let Some(pos) = with_dc(hdc, |d| d.pos) else { return 0 };
    let mut v = vec![pos];
    v.extend(points(p, n));
    let r = shape(hdc, &v, false, false);
    with_dc(hdc, |d| d.pos = *v.last().unwrap());
    r
}
unsafe extern "win64" fn PolyPolygon(hdc: usize, p: *const [i32; 2], counts: *const i32, n: i32) -> i32 {
    let mut off = 0;
    for i in 0..n.max(0) as usize {
        let k = *counts.add(i);
        Polygon(hdc, p.add(off), k);
        off += k.max(0) as usize;
    }
    1
}
unsafe extern "win64" fn PolyPolyline(hdc: usize, p: *const [i32; 2], counts: *const u32, n: u32) -> i32 {
    let mut off = 0;
    for i in 0..n as usize {
        let k = *counts.add(i) as i32;
        Polyline(hdc, p.add(off), k);
        off += k.max(0) as usize;
    }
    1
}
/// Kubische Bézierkurven abflachen (Start + je drei Punkte)
fn flatten_bezier(start: (i32, i32), rest: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut out = vec![start];
    let mut p0 = start;
    for seg in rest.chunks_exact(3) {
        let (p1, p2, p3) = (seg[0], seg[1], seg[2]);
        let len =
            [(p0, p1), (p1, p2), (p2, p3)].iter().map(|(a, b)| (((b.0 - a.0).pow(2) + (b.1 - a.1).pow(2)) as f32).sqrt()).sum::<f32>();
        let steps = (len / 3.0).ceil().clamp(4.0, 256.0) as i32;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let u = 1.0 - t;
            let f = |a: i32, b: i32, c: i32, d: i32| {
                u * u * u * a as f32 + 3.0 * u * u * t * b as f32 + 3.0 * u * t * t * c as f32 + t * t * t * d as f32
            };
            out.push((f(p0.0, p1.0, p2.0, p3.0).round() as i32, f(p0.1, p1.1, p2.1, p3.1).round() as i32));
        }
        p0 = p3;
    }
    out
}
unsafe extern "win64" fn PolyBezier(hdc: usize, p: *const [i32; 2], n: u32) -> i32 {
    let v = points(p, n as i32);
    if v.len() < 4 || (v.len() - 1) % 3 != 0 {
        return 0;
    }
    shape(hdc, &flatten_bezier(v[0], &v[1..]), false, false)
}
unsafe extern "win64" fn PolyBezierTo(hdc: usize, p: *const [i32; 2], n: u32) -> i32 {
    let v = points(p, n as i32);
    if v.is_empty() || v.len() % 3 != 0 {
        return 0;
    }
    let Some(pos) = with_dc(hdc, |d| d.pos) else { return 0 };
    let r = shape(hdc, &flatten_bezier(pos, &v), false, false);
    with_dc(hdc, |d| d.pos = *v.last().unwrap());
    r
}

/// Bogen im Drehsinn des DC (SetArcDirection)
#[allow(clippy::too_many_arguments)]
fn dc_arc(hdc: usize, l: i32, t: i32, r: i32, b: i32, xs: i32, ys: i32, xe: i32, ye: i32) -> Vec<(i32, i32)> {
    if with_dc(hdc, |d| d.advanced.arc_direction).unwrap_or(AD_COUNTERCLOCKWISE) == AD_COUNTERCLOCKWISE {
        return arc_points(l, t, r, b, xs, ys, xe, ye);
    }
    // Im Uhrzeigersinn: derselbe Bogen rückwärts durchlaufen
    let mut v = arc_points(l, t, r, b, xe, ye, xs, ys);
    v.reverse();
    v
}

/// Punkte einer Ellipse (Rahmen l,t,r,b) vom Strahl zu (xs, ys) gegen den Uhrzeigersinn bis
/// zum Strahl zu (xe, ye); gleiche Strahlen = volle Ellipse
fn arc_points(l: i32, t: i32, r: i32, b: i32, xs: i32, ys: i32, xe: i32, ye: i32) -> Vec<(i32, i32)> {
    let (cx, cy) = ((l + r) as f32 / 2.0, (t + b) as f32 / 2.0);
    let (rx, ry) = (((r - l) as f32 / 2.0).abs(), ((b - t) as f32 / 2.0).abs());
    let ang = |x: i32, y: i32| (-(y as f32 - cy)).atan2(x as f32 - cx);
    let a0 = ang(xs, ys);
    let mut a1 = ang(xe, ye);
    if a1 <= a0 {
        a1 += std::f32::consts::TAU;
    }
    let steps = ((a1 - a0) * rx.max(ry) / 2.0).ceil().clamp(4.0, 720.0) as i32;
    (0..=steps)
        .map(|s| {
            let a = a0 + (a1 - a0) * s as f32 / steps as f32;
            ((cx + rx * a.cos()).round() as i32, (cy - ry * a.sin()).round() as i32)
        })
        .collect()
}
extern "win64" fn Arc(hdc: usize, l: i32, t: i32, r: i32, b: i32, xs: i32, ys: i32, xe: i32, ye: i32) -> i32 {
    shape(hdc, &dc_arc(hdc, l, t, r, b, xs, ys, xe, ye), false, false)
}
extern "win64" fn ArcTo(hdc: usize, l: i32, t: i32, r: i32, b: i32, xs: i32, ys: i32, xe: i32, ye: i32) -> i32 {
    let Some(pos) = with_dc(hdc, |d| d.pos) else { return 0 };
    let mut v = vec![pos];
    v.extend(dc_arc(hdc, l, t, r, b, xs, ys, xe, ye));
    let res = shape(hdc, &v, false, false);
    with_dc(hdc, |d| d.pos = *v.last().unwrap());
    res
}
extern "win64" fn Pie(hdc: usize, l: i32, t: i32, r: i32, b: i32, xs: i32, ys: i32, xe: i32, ye: i32) -> i32 {
    let mut v = vec![((l + r) / 2, (t + b) / 2)];
    v.extend(dc_arc(hdc, l, t, r, b, xs, ys, xe, ye));
    shape(hdc, &v, true, true)
}
extern "win64" fn Chord(hdc: usize, l: i32, t: i32, r: i32, b: i32, xs: i32, ys: i32, xe: i32, ye: i32) -> i32 {
    shape(hdc, &dc_arc(hdc, l, t, r, b, xs, ys, xe, ye), true, true)
}
/// AngleArc: Linie von der aktuellen Position zum Bogenanfang, Bogen (Grad, gegen den Uhrzeigersinn)
extern "win64" fn AngleArc(hdc: usize, x: i32, y: i32, radius: u32, start: f32, sweep: f32) -> i32 {
    let Some(pos) = with_dc(hdc, |d| d.pos) else { return 0 };
    let r = radius as f32;
    let steps = (sweep.abs().to_radians() * r / 2.0).ceil().clamp(2.0, 720.0) as i32;
    let mut v = vec![pos];
    for s in 0..=steps {
        let a = (start + sweep * s as f32 / steps as f32).to_radians();
        v.push(((x as f32 + r * a.cos()).round() as i32, (y as f32 - r * a.sin()).round() as i32));
    }
    let res = shape(hdc, &v, false, false);
    with_dc(hdc, |d| d.pos = *v.last().unwrap());
    res
}
extern "win64" fn RoundRect(hdc: usize, l: i32, t: i32, r: i32, b: i32, ew: i32, eh: i32) -> i32 {
    draw(hdc, |dc, objs, c| {
        c.rop2 = dc.rop2;
        let outer = region::rounded(l, t, r, b, ew, eh);
        let (w, pc) = pen(objs, dc);
        let inner = if pc.is_some() {
            region::rounded(l + w, t + w, r - w, b - w, (ew - 2 * w).max(0), (eh - 2 * w).max(0))
        } else {
            outer.clone()
        };
        if let Some(col) = brush_color(objs, dc, dc.brush) {
            fill_spans(c, &inner, col);
        }
        if let Some(pc) = pc {
            fill_spans(c, &region::diff(&outer, &inner), pc);
        }
    })
    .is_some() as i32
}

/// Füllen ab (x, y): FLOODFILLBORDER (0) bis zur Randfarbe, FLOODFILLSURFACE (1) solange die Farbe gleich ist
extern "win64" fn ExtFloodFill(hdc: usize, x: i32, y: i32, color: u32, kind: u32) -> i32 {
    draw(hdc, |dc, objs, c| {
        let Some(fill) = brush_color(objs, dc, dc.brush) else { return false };
        let target = px(color);
        let inside = |c: &Canvas, x: i32, y: i32| match c.get(x, y) {
            None => false,
            Some(p) if kind == 1 => p == target,
            Some(p) => p != target,
        };
        if !inside(c, x, y) || c.get(x, y) == Some(fill) {
            return false;
        }
        let mut stack = vec![(x, y)];
        let mut seen = std::collections::HashSet::new();
        while let Some((x, y)) = stack.pop() {
            if !seen.insert((x, y)) || !inside(c, x, y) {
                continue;
            }
            c.set(x, y, fill);
            stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
        true
    })
    .unwrap_or(false) as i32
}
extern "win64" fn FloodFill(hdc: usize, x: i32, y: i32, color: u32) -> i32 {
    ExtFloodFill(hdc, x, y, color, 0)
}
/// Ruft `proc(x, y, lp)` für jeden Punkt der Linie ohne den Endpunkt auf.
extern "win64" fn LineDDA(x0: i32, y0: i32, x1: i32, y1: i32, f: usize, lp: usize) -> i32 {
    let (mut x, mut y) = (x0, y0);
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let mut err = dx + dy;
    while (x, y) != (x1, y1) {
        // SAFETY: LINEDDAPROC des Programms
        unsafe { crate::wow::call_app(f, &[x as isize as usize, y as isize as usize, lp]) };
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
    1
}

// ---- ExtTextOut -------------------------------------------------------------------------------

const ETO_OPAQUE: u32 = 2;
const ETO_CLIPPED: u32 = 4;
const ETO_GLYPH_INDEX: u32 = 0x10;
const ETO_PDY: u32 = 0x2000;

unsafe fn ext_text_out(hdc: usize, x: i32, y: i32, opts: u32, rect: *const Rect, text: &[char], dx: *const i32) -> i32 {
    if opts & ETO_GLYPH_INDEX != 0 {
        eprintln!("nocta-pe: ExtTextOut mit Glyphenindizes wird noch nicht unterstützt");
        return 0;
    }
    let rc = (!rect.is_null()).then(|| *rect);
    // Abstände: dx[i] (bei ETO_PDY Paare dx/dy)
    let step = if opts & ETO_PDY != 0 { 2 } else { 1 };
    let advances: Option<Vec<i32>> = (!dx.is_null()).then(|| (0..text.len()).map(|i| *dx.add(i * step)).collect());
    draw(hdc, |dc, objs, c| {
        let fi = dc_font(objs, dc);
        if let (Some(r), true) = (rc, opts & ETO_OPAQUE != 0) {
            c.fill(r.l, r.t, r.r, r.b, dc.bk);
        }
        if let (Some(r), true) = (rc, opts & ETO_CLIPPED != 0) {
            let dev = (r.l + c.ox, r.t + c.oy, r.r + c.ox, r.b + c.oy);
            c.clip = Some(match c.clip.take() {
                Some(cl) => region::intersect(&cl, &[dev]),
                None => vec![dev],
            });
        }
        let s: String = text.iter().collect();
        let total = advances.as_ref().map_or_else(|| text_width(fi, &s), |a| a.iter().sum());
        let (asc, h) = metrics(fi);
        let x = match dc.align & 6 {
            6 => x - total / 2,
            2 => x - total,
            _ => x,
        };
        let y = match dc.align & 24 {
            24 => y - asc,
            8 => y - h,
            _ => y,
        };
        // Hintergrund nur ohne ETO_OPAQUE und im Modus OPAQUE
        let bk = (dc.opaque && opts & ETO_OPAQUE == 0).then_some(dc.bk);
        match &advances {
            None => render_line(c, fi, &s, x, y, dc.text, bk),
            Some(a) => {
                if let Some(b) = bk {
                    c.fill(x, y, x + total, y + h, b);
                }
                let mut px = x;
                for (ch, adv) in text.iter().zip(a) {
                    render_line(c, fi, &ch.to_string(), px, y, dc.text, None);
                    px += adv;
                }
            }
        }
    })
    .is_some() as i32
}
unsafe extern "win64" fn ExtTextOutW(
    hdc: usize,
    x: i32,
    y: i32,
    opts: u32,
    rect: *const Rect,
    s: *const u16,
    n: u32,
    dx: *const i32,
) -> i32 {
    let text: Vec<char> = if s.is_null() {
        Vec::new()
    } else {
        char::decode_utf16(std::slice::from_raw_parts(s, n as usize).iter().copied()).map(|r| r.unwrap_or('\u{FFFD}')).collect()
    };
    ext_text_out(hdc, x, y, opts, rect, &text, dx)
}
unsafe extern "win64" fn ExtTextOutA(
    hdc: usize,
    x: i32,
    y: i32,
    opts: u32,
    rect: *const Rect,
    s: *const u8,
    n: u32,
    dx: *const i32,
) -> i32 {
    let text: Vec<char> =
        if s.is_null() { Vec::new() } else { String::from_utf8_lossy(std::slice::from_raw_parts(s, n as usize)).chars().collect() };
    ext_text_out(hdc, x, y, opts, rect, &text, dx)
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SetWindowOrgEx,
        GetWindowOrgEx,
        OffsetWindowOrgEx,
        SetViewportOrgEx,
        GetViewportOrgEx,
        OffsetViewportOrgEx,
        SetMapMode,
        GetMapMode,
        SetWindowExtEx,
        SetViewportExtEx,
        GetWindowExtEx,
        GetViewportExtEx,
        LPtoDP,
        DPtoLP,
        SetBrushOrgEx,
        GetBrushOrgEx,
        SetROP2,
        GetROP2,
        SetStretchBltMode,
        GetStretchBltMode,
        SetPolyFillMode,
        GetPolyFillMode,
        GetCurrentPositionEx,
        CreateBrushIndirect,
        CreateHatchBrush,
        CreatePenIndirect,
        ExtCreatePen,
        GdiFlush,
        UnrealizeObject,
        CreateHalftonePalette,
        AddFontResourceW,
        AddFontResourceExW,
        RemoveFontResourceW,
        RemoveFontResourceExW,
        PatBlt,
        MaskBlt,
        Polygon,
        Polyline,
        PolylineTo,
        PolyPolygon,
        PolyPolyline,
        PolyBezier,
        PolyBezierTo,
        Arc,
        ArcTo,
        Pie,
        Chord,
        AngleArc,
        RoundRect,
        ExtFloodFill,
        FloodFill,
        LineDDA,
        ExtTextOutW,
        ExtTextOutA,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rop3_tabelle() {
        // SRCCOPY 0xCC, PATCOPY 0xF0, DSTINVERT 0x55, SRCINVERT 0x66, SRCAND 0x88, BLACKNESS 0x00
        assert_eq!(rop3(0xCC, 0x111111, 0xABCDEF, 0x222222), 0xABCDEF);
        assert_eq!(rop3(0xF0, 0x123456, 0, 0x654321), 0x123456);
        assert_eq!(rop3(0x55, 0, 0, 0x00FF00), 0xFF00FF);
        assert_eq!(rop3(0x66, 0, 0xFF0000, 0x0F0F0F), 0xF00F0F);
        assert_eq!(rop3(0x88, 0, 0xF0F0F0, 0x3C3C3C), 0x303030);
        assert_eq!(rop3(0x00, 1, 2, 3), 0);
        assert!(uses_source(0xCC) && !uses_source(0xF0) && !uses_source(0x55) && !uses_source(0x5A));
    }
}
