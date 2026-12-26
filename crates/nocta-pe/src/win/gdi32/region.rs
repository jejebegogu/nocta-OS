//! Regionen (HRGN) und Ausschneidebereiche der DCs.
//!
//! Eine Region ist eine Menge sich nicht überlappender Rechtecke (l, t, r, b; rechts/unten
//! ausschließlich). Vereinigung, Schnitt, Differenz und XOR werden über Rechteck-Differenzen
//! gebildet. Der Ausschneidebereich eines DC ist eine eigene Kopie in Gerätekoordinaten.
//! Sperrreihenfolge: GDI vor REGIONS (Funktionen hier rufen `gdi` nie unter REGIONS auf).

use super::*;

pub(crate) type R = (i32, i32, i32, i32);

static REGIONS: Mutex<Option<HashMap<usize, Vec<R>>>> = Mutex::new(None);
static NEXT_KEY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x7000_0000);

fn regions<T>(f: impl FnOnce(&mut HashMap<usize, Vec<R>>) -> T) -> T {
    f(REGIONS.lock().unwrap().get_or_insert_with(HashMap::new))
}

// ---- Rechteck-Mengen ------------------------------------------------------------------------

pub(crate) fn intersect_rect(a: R, b: R) -> Option<R> {
    let r = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    (r.0 < r.2 && r.1 < r.3).then_some(r)
}
/// a − b als bis zu vier Rechtecke
fn subtract_rect(a: R, b: R) -> Vec<R> {
    let Some(i) = intersect_rect(a, b) else { return vec![a] };
    let mut v = Vec::with_capacity(4);
    if a.1 < i.1 {
        v.push((a.0, a.1, a.2, i.1)); // oben
    }
    if i.3 < a.3 {
        v.push((a.0, i.3, a.2, a.3)); // unten
    }
    if a.0 < i.0 {
        v.push((a.0, i.1, i.0, i.3)); // links
    }
    if i.2 < a.2 {
        v.push((i.2, i.1, a.2, i.3)); // rechts
    }
    v
}
pub(crate) fn diff(a: &[R], b: &[R]) -> Vec<R> {
    let mut cur: Vec<R> = a.to_vec();
    for &k in b {
        cur = cur.into_iter().flat_map(|r| subtract_rect(r, k)).collect();
    }
    cur
}
pub(crate) fn intersect(a: &[R], b: &[R]) -> Vec<R> {
    a.iter().flat_map(|&x| b.iter().filter_map(move |&y| intersect_rect(x, y))).collect()
}
pub(crate) fn union(a: &[R], b: &[R]) -> Vec<R> {
    let mut v = a.to_vec();
    v.extend(diff(b, a));
    v
}
fn xor(a: &[R], b: &[R]) -> Vec<R> {
    let mut v = diff(a, b);
    v.extend(diff(b, a));
    v
}
fn bbox(v: &[R]) -> Option<R> {
    let mut it = v.iter();
    let f = *it.next()?;
    Some(it.fold(f, |b, r| (b.0.min(r.0), b.1.min(r.1), b.2.max(r.2), b.3.max(r.3))))
}
fn area(v: &[R]) -> i64 {
    v.iter().map(|r| (r.2 - r.0) as i64 * (r.3 - r.1) as i64).sum()
}
/// NULLREGION 1, SIMPLEREGION 2, COMPLEXREGION 3
fn kind(v: &[R]) -> i32 {
    match bbox(v) {
        None => 1,
        Some(b) if area(&[b]) == area(v) => 2,
        _ => 3,
    }
}
fn norm(r: R) -> R {
    (r.0.min(r.2), r.1.min(r.3), r.0.max(r.2), r.1.max(r.3))
}

// ---- Verwaltung -----------------------------------------------------------------------------

/// Rechtecke einer Region bzw. eines Ausschneidebereichs (leer, wenn unbekannt)
pub(crate) fn rects(key: usize) -> Vec<R> {
    regions(|m| m.get(&key).cloned().unwrap_or_default())
}
fn set(key: usize, v: Vec<R>) {
    let v: Vec<R> = v.into_iter().filter(|r| r.0 < r.2 && r.1 < r.3).collect();
    regions(|m| m.insert(key, v));
}
pub(crate) fn free(key: usize) {
    if key != 0 {
        regions(|m| m.remove(&key));
    }
}
/// Kopie unter neuem Schlüssel (0 bleibt 0)
pub(crate) fn duplicate(key: usize) -> usize {
    if key == 0 {
        return 0;
    }
    let k = NEXT_KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let v = rects(key);
    regions(|m| m.insert(k, v));
    k
}
fn new_key() -> usize {
    NEXT_KEY.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
fn is_region(h: usize) -> bool {
    gdi(|g| g.objs.get(&h) == Some(&Obj::Region))
}
pub(crate) fn new_region(v: Vec<R>) -> usize {
    let h = gdi(|g| {
        let h = new_handle(g);
        g.objs.insert(h, Obj::Region);
        h
    });
    set(h, v);
    h
}

// ---- Regionen anlegen -----------------------------------------------------------------------

extern "win64" fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> usize {
    new_region(vec![norm((l, t, r, b))])
}
unsafe extern "win64" fn CreateRectRgnIndirect(r: *const Rect) -> usize {
    if r.is_null() {
        return 0;
    }
    let r = *r;
    CreateRectRgn(r.l, r.t, r.r, r.b)
}
/// Zeilenweise Spannen einer Ellipse in (l, t, r, b), mit Radien rx/ry an den Ecken (Rundrechteck)
pub(crate) fn rounded(l: i32, t: i32, r: i32, b: i32, ew: i32, eh: i32) -> Vec<R> {
    let (l, t, r, b) = norm((l, t, r, b));
    let rx = (ew.abs().min(r - l) as f32) / 2.0;
    let ry = (eh.abs().min(b - t) as f32) / 2.0;
    let mut v = Vec::new();
    for y in t..b {
        let yc = y as f32 + 0.5;
        // Abstand zur nächsten Rundungsmitte in y
        let dy = if yc < t as f32 + ry {
            t as f32 + ry - yc
        } else if yc > b as f32 - ry {
            yc - (b as f32 - ry)
        } else {
            0.0
        };
        let inset = if ry > 0.0 && dy > 0.0 { rx - rx * (1.0 - (dy / ry).powi(2)).max(0.0).sqrt() } else { 0.0 };
        let (x0, x1) = ((l as f32 + inset).round() as i32, (r as f32 - inset).round() as i32);
        if x0 < x1 {
            v.push((x0, y, x1, y + 1));
        }
    }
    // Gleiche Nachbarzeilen zusammenfassen
    let mut out: Vec<R> = Vec::new();
    for s in v {
        match out.last_mut() {
            Some(p) if p.0 == s.0 && p.2 == s.2 && p.3 == s.1 => p.3 = s.3,
            _ => out.push(s),
        }
    }
    out
}
extern "win64" fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, ew: i32, eh: i32) -> usize {
    new_region(rounded(l, t, r, b, ew, eh))
}
extern "win64" fn CreateEllipticRgn(l: i32, t: i32, r: i32, b: i32) -> usize {
    new_region(rounded(l, t, r, b, r - l, b - t))
}
unsafe extern "win64" fn CreateEllipticRgnIndirect(r: *const Rect) -> usize {
    if r.is_null() {
        return 0;
    }
    let r = *r;
    CreateEllipticRgn(r.l, r.t, r.r, r.b)
}
/// Polygon (Gerätekoordinaten) zeilenweise abtasten; mode 1 = ALTERNATE, 2 = WINDING
pub(crate) fn polygon_spans(pts: &[(i32, i32)], mode: i32) -> Vec<R> {
    if pts.len() < 3 {
        return Vec::new();
    }
    let ymin = pts.iter().map(|p| p.1).min().unwrap();
    let ymax = pts.iter().map(|p| p.1).max().unwrap();
    let mut out = Vec::new();
    for y in ymin..ymax {
        let yc = y as f32 + 0.5;
        let mut xs: Vec<(f32, i32)> = Vec::new();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if a.1 == b.1 {
                continue;
            }
            let (lo, hi, dir) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
            if yc >= lo.1 as f32 && yc < hi.1 as f32 {
                let x = lo.0 as f32 + (yc - lo.1 as f32) * (hi.0 - lo.0) as f32 / (hi.1 - lo.1) as f32;
                xs.push((x, dir));
            }
        }
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut wind = 0;
        for k in 0..xs.len() {
            let inside_before = if mode == 2 { wind != 0 } else { wind % 2 != 0 };
            wind += if mode == 2 { xs[k].1 } else { 1 };
            let inside_after = if mode == 2 { wind != 0 } else { wind % 2 != 0 };
            if !inside_before && inside_after {
                let x0 = xs[k].0.round() as i32;
                // Ende: nächster Übergang nach draußen
                let mut w2 = wind;
                for x in xs.iter().skip(k + 1) {
                    w2 += if mode == 2 { x.1 } else { 1 };
                    let inside = if mode == 2 { w2 != 0 } else { w2 % 2 != 0 };
                    if !inside {
                        let x1 = x.0.round() as i32;
                        if x0 < x1 {
                            out.push((x0, y, x1, y + 1));
                        }
                        break;
                    }
                }
            }
        }
    }
    out
}
unsafe extern "win64" fn CreatePolygonRgn(pts: *const [i32; 2], n: i32, mode: i32) -> usize {
    if pts.is_null() || n < 0 {
        return 0;
    }
    let p: Vec<(i32, i32)> = std::slice::from_raw_parts(pts, n as usize).iter().map(|a| (a[0], a[1])).collect();
    new_region(polygon_spans(&p, mode))
}

// ---- Regionen bearbeiten --------------------------------------------------------------------

const RGN_AND: i32 = 1;
const RGN_OR: i32 = 2;
const RGN_XOR: i32 = 3;
const RGN_DIFF: i32 = 4;
const RGN_COPY: i32 = 5;

fn combine(a: &[R], b: &[R], mode: i32) -> Option<Vec<R>> {
    Some(match mode {
        RGN_AND => intersect(a, b),
        RGN_OR => union(a, b),
        RGN_XOR => xor(a, b),
        RGN_DIFF => diff(a, b),
        RGN_COPY => a.to_vec(),
        _ => return None,
    })
}
extern "win64" fn CombineRgn(dst: usize, a: usize, b: usize, mode: i32) -> i32 {
    if !is_region(dst) || !is_region(a) || (mode != RGN_COPY && !is_region(b)) {
        return 0;
    }
    let (ra, rb) = (rects(a), if mode == RGN_COPY { Vec::new() } else { rects(b) });
    match combine(&ra, &rb, mode) {
        Some(v) => {
            let k = kind(&v);
            set(dst, v);
            k
        }
        None => 0,
    }
}
extern "win64" fn SetRectRgn(h: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    if !is_region(h) {
        return 0;
    }
    set(h, vec![norm((l, t, r, b))]);
    1
}
/// Umschließendes Rechteck; leere Region: leeres Rechteck
pub(super) fn bounds(h: usize) -> Option<(i32, i32, i32, i32)> {
    is_region(h).then(|| bbox(&rects(h)).unwrap_or((0, 0, 0, 0)))
}
unsafe extern "win64" fn GetRgnBox(h: usize, out: *mut Rect) -> i32 {
    if !is_region(h) || out.is_null() {
        return 0;
    }
    let v = rects(h);
    let b = bbox(&v).unwrap_or((0, 0, 0, 0));
    *out = Rect { l: b.0, t: b.1, r: b.2, b: b.3 };
    kind(&v)
}
extern "win64" fn OffsetRgn(h: usize, dx: i32, dy: i32) -> i32 {
    if !is_region(h) {
        return 0;
    }
    let v: Vec<R> = rects(h).into_iter().map(|r| (r.0 + dx, r.1 + dy, r.2 + dx, r.3 + dy)).collect();
    let k = kind(&v);
    set(h, v);
    k
}
extern "win64" fn PtInRegion(h: usize, x: i32, y: i32) -> i32 {
    rects(h).iter().any(|r| x >= r.0 && y >= r.1 && x < r.2 && y < r.3) as i32
}
unsafe extern "win64" fn RectInRegion(h: usize, r: *const Rect) -> i32 {
    if r.is_null() {
        return 0;
    }
    let q = norm(((*r).l, (*r).t, (*r).r, (*r).b));
    rects(h).iter().any(|k| intersect_rect(*k, q).is_some()) as i32
}
extern "win64" fn EqualRgn(a: usize, b: usize) -> i32 {
    if !is_region(a) || !is_region(b) {
        return -1; // ERROR
    }
    let (ra, rb) = (rects(a), rects(b));
    (diff(&ra, &rb).is_empty() && diff(&rb, &ra).is_empty()) as i32
}

// ---- Regionen zeichnen (Regionskoordinaten sind logisch) --------------------------------------

fn paint_rects(hdc: usize, v: &[R], brush: Option<usize>, invert: bool) -> i32 {
    draw(hdc, |dc, objs, c| {
        if invert {
            c.rop2 = 6; // R2_NOT
            for r in v {
                c.fill(r.0, r.1, r.2, r.3, 0);
            }
            return;
        }
        let Some(col) = brush_color(objs, dc, brush.unwrap_or(dc.brush)) else { return };
        for r in v {
            c.fill(r.0, r.1, r.2, r.3, col);
        }
    })
    .is_some() as i32
}
extern "win64" fn FillRgn(hdc: usize, h: usize, brush: usize) -> i32 {
    paint_rects(hdc, &rects(h), Some(brush), false)
}
extern "win64" fn PaintRgn(hdc: usize, h: usize) -> i32 {
    paint_rects(hdc, &rects(h), None, false)
}
extern "win64" fn InvertRgn(hdc: usize, h: usize) -> i32 {
    paint_rects(hdc, &rects(h), None, true)
}
/// Rahmen: alle Punkte der Region, deren Nachbar im Abstand w/h außerhalb liegt
extern "win64" fn FrameRgn(hdc: usize, h: usize, brush: usize, w: i32, hh: i32) -> i32 {
    let v = rects(h);
    let shift = |dx: i32, dy: i32| -> Vec<R> { v.iter().map(|r| (r.0 + dx, r.1 + dy, r.2 + dx, r.3 + dy)).collect() };
    let mut inner = v.clone();
    for (dx, dy) in [(w, 0), (-w, 0), (0, hh), (0, -hh)] {
        inner = intersect(&inner, &shift(dx, dy));
    }
    paint_rects(hdc, &diff(&v, &inner), Some(brush), false)
}

// ---- Ausschneidebereich des DC ----------------------------------------------------------------

/// Größe der Zielfläche des DC (Fenster-Client bzw. Bitmap)
fn target_size(hdc: usize) -> Option<(i32, i32)> {
    // Die Frage allein gilt nicht als Zeichnen (siehe `Wnd::drawn`)
    match gdi(|g| g.dcs.get(&hdc).map(|d| d.target))? {
        Target::Window(hwnd) => user32::drawing_size(hwnd),
        Target::Bitmap(_) => draw(hdc, |_, _, c| (c.w, c.h)),
    }
}
/// Aktuellen Ausschneidebereich (Gerät) durch `f` ersetzen; None = ganze Fläche
fn update_clip(hdc: usize, f: impl FnOnce(Option<Vec<R>>, (i32, i32), (i32, i32)) -> Option<Vec<R>>) -> i32 {
    let Some(size) = target_size(hdc) else { return 0 };
    let Some((key, off)) = gdi(|g| g.dcs.get(&hdc).map(|d| (d.clip, d.offset()))) else { return 0 };
    let cur = (key != 0).then(|| rects(key));
    let new = f(cur, size, off);
    // Ohne Bereich gilt die ganze Fläche: SIMPLEREGION
    let k = new.as_ref().map_or(2, |v| kind(v));
    match new {
        None => {
            free(key);
            gdi(|g| g.dcs.get_mut(&hdc).map(|d| d.clip = 0));
        }
        Some(v) => {
            let key = if key == 0 { new_key() } else { key };
            set(key, v);
            gdi(|g| g.dcs.get_mut(&hdc).map(|d| d.clip = key));
        }
    }
    k
}

/// Für GetDCEx: Region (um dx/dy verschoben) mit dem Ausschneidebereich verknüpfen;
/// `exclude` = DCX_EXCLUDERGN, sonst DCX_INTERSECTRGN
pub(crate) fn clip_with(hdc: usize, h: usize, dx: i32, dy: i32, exclude: bool) -> i32 {
    if !is_region(h) {
        return 0;
    }
    let moved: Vec<R> = rects(h).iter().map(|r| (r.0 + dx, r.1 + dy, r.2 + dx, r.3 + dy)).collect();
    let tmp = new_region(moved);
    let k = ExtSelectClipRgn(hdc, tmp, if exclude { RGN_DIFF } else { RGN_AND });
    free(tmp);
    gdi(|g| g.objs.remove(&tmp));
    k
}
/// Region auf ein Rechteck (bzw. leer) setzen; Rückgabe Regionsart oder 0 (keine Region)
pub(crate) fn set_rect(h: usize, r: Option<R>) -> i32 {
    if !is_region(h) {
        return 0;
    }
    let v = r.map(|r| vec![norm(r)]).unwrap_or_default();
    set(h, v.clone());
    kind(&rects(h))
}

pub(super) fn select_clip(hdc: usize, h: usize) -> i32 {
    ExtSelectClipRgn(hdc, h, RGN_COPY)
}

/// SelectClipRgn: Regionskoordinaten sind Gerätekoordinaten; NULL entfernt den Bereich
extern "win64" fn SelectClipRgn(hdc: usize, h: usize) -> i32 {
    ExtSelectClipRgn(hdc, h, RGN_COPY)
}
extern "win64" fn ExtSelectClipRgn(hdc: usize, h: usize, mode: i32) -> i32 {
    if h == 0 {
        if mode != RGN_COPY {
            return 0;
        }
        return update_clip(hdc, |_, _, _| None);
    }
    if !is_region(h) {
        return 0;
    }
    let rg = rects(h);
    update_clip(hdc, |cur, (w, hh), _| {
        let cur = cur.unwrap_or_else(|| vec![(0, 0, w, hh)]);
        combine(if mode == RGN_COPY { &rg } else { &cur }, if mode == RGN_COPY { &[] } else { &rg }, mode)
    })
}
fn logical_rect(off: (i32, i32), l: i32, t: i32, r: i32, b: i32) -> R {
    let n = norm((l, t, r, b));
    (n.0 + off.0, n.1 + off.1, n.2 + off.0, n.3 + off.1)
}
pub(super) extern "win64" fn IntersectClipRect(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    update_clip(hdc, |cur, (w, h), off| {
        let cur = cur.unwrap_or_else(|| vec![(0, 0, w, h)]);
        Some(intersect(&cur, &[logical_rect(off, l, t, r, b)]))
    })
}
extern "win64" fn ExcludeClipRect(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    update_clip(hdc, |cur, (w, h), off| {
        let cur = cur.unwrap_or_else(|| vec![(0, 0, w, h)]);
        Some(diff(&cur, &[logical_rect(off, l, t, r, b)]))
    })
}
extern "win64" fn OffsetClipRgn(hdc: usize, dx: i32, dy: i32) -> i32 {
    update_clip(hdc, |cur, _, _| cur.map(|v| v.into_iter().map(|r| (r.0 + dx, r.1 + dy, r.2 + dx, r.3 + dy)).collect()))
}
/// GetClipRgn: 1 und Kopie in `h`, wenn ein Bereich gesetzt ist; 0 sonst
extern "win64" fn GetClipRgn(hdc: usize, h: usize) -> i32 {
    if !is_region(h) {
        return -1;
    }
    let Some(key) = gdi(|g| g.dcs.get(&hdc).map(|d| d.clip)) else { return -1 };
    if key == 0 {
        return 0;
    }
    set(h, rects(key));
    1
}
/// Kleinstes Rechteck um den sichtbaren Bereich, in logischen Koordinaten
unsafe extern "win64" fn GetClipBox(hdc: usize, out: *mut Rect) -> i32 {
    let Some((w, h)) = target_size(hdc) else { return 0 };
    let Some((key, off)) = gdi(|g| g.dcs.get(&hdc).map(|d| (d.clip, d.offset()))) else { return 0 };
    let v = if key == 0 { vec![(0, 0, w, h)] } else { intersect(&rects(key), &[(0, 0, w, h)]) };
    let b = bbox(&v).unwrap_or((0, 0, 0, 0));
    if !out.is_null() {
        *out = Rect { l: b.0 - off.0, t: b.1 - off.1, r: b.2 - off.0, b: b.3 - off.1 };
    }
    kind(&v)
}
unsafe extern "win64" fn RectVisible(hdc: usize, r: *const Rect) -> i32 {
    let mut b = Rect { l: 0, t: 0, r: 0, b: 0 };
    if r.is_null() || GetClipBox(hdc, &mut b) == 0 {
        return 0;
    }
    let Some((key, off)) = gdi(|g| g.dcs.get(&hdc).map(|d| (d.clip, d.offset()))) else { return 0 };
    let q = logical_rect(off, (*r).l, (*r).t, (*r).r, (*r).b);
    let Some((w, h)) = target_size(hdc) else { return 0 };
    let v = if key == 0 { vec![(0, 0, w, h)] } else { rects(key) };
    v.iter().any(|k| intersect_rect(*k, q).is_some()) as i32
}
extern "win64" fn PtVisible(hdc: usize, x: i32, y: i32) -> i32 {
    let Some((key, off)) = gdi(|g| g.dcs.get(&hdc).map(|d| (d.clip, d.offset()))) else { return -1 };
    let Some((w, h)) = target_size(hdc) else { return -1 };
    let (x, y) = (x + off.0, y + off.1);
    if x < 0 || y < 0 || x >= w || y >= h {
        return 0;
    }
    (key == 0 || rects(key).iter().any(|r| x >= r.0 && y >= r.1 && x < r.2 && y < r.3)) as i32
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CreateRectRgn,
        CreateRectRgnIndirect,
        CreateRoundRectRgn,
        CreateEllipticRgn,
        CreateEllipticRgnIndirect,
        CreatePolygonRgn,
        CombineRgn,
        SetRectRgn,
        GetRgnBox,
        OffsetRgn,
        PtInRegion,
        RectInRegion,
        EqualRgn,
        FillRgn,
        PaintRgn,
        InvertRgn,
        FrameRgn,
        SelectClipRgn,
        ExtSelectClipRgn,
        IntersectClipRect,
        ExcludeClipRect,
        OffsetClipRgn,
        GetClipRgn,
        GetClipBox,
        RectVisible,
        PtVisible,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mengenoperationen() {
        let a = vec![(0, 0, 10, 10)];
        let b = vec![(5, 5, 15, 15)];
        assert_eq!(area(&union(&a, &b)), 175);
        assert_eq!(area(&intersect(&a, &b)), 25);
        assert_eq!(area(&diff(&a, &b)), 75);
        assert_eq!(area(&xor(&a, &b)), 150);
        assert_eq!(kind(&intersect(&a, &b)), 2);
        assert_eq!(kind(&union(&a, &b)), 3);
        assert_eq!(kind(&diff(&a, &a)), 1);
        // Dreieck (0,0)-(10,0)-(0,10): Fläche ≈ 50
        let t = polygon_spans(&[(0, 0), (10, 0), (0, 10)], 1);
        assert!((45..=55).contains(&area(&t)), "{}", area(&t));
        // Ellipse 10×10: Fläche ≈ π·25 ≈ 78
        let e = rounded(0, 0, 10, 10, 10, 10);
        assert!((70..=86).contains(&area(&e)), "{}", area(&e));
    }
}
