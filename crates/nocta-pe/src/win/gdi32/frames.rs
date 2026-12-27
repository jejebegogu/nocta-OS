//! user32-Zeichenhilfen für 3D-Ränder und Standardsymbole: DrawEdge, DrawFrameControl,
//! DrawFocusRect, InvertRect. Farben sind die Systemfarben (GetSysColor), Verhalten nach der
//! Microsoft-Doku der Funktionen.

use super::*;

// BDR_* (innerer/äußerer Rand)
const RAISED_OUTER: u32 = 1;
const SUNKEN_OUTER: u32 = 2;
const RAISED_INNER: u32 = 4;
const SUNKEN_INNER: u32 = 8;
// BF_*
const BF_LEFT: u32 = 1;
const BF_TOP: u32 = 2;
const BF_RIGHT: u32 = 4;
const BF_BOTTOM: u32 = 8;
const BF_DIAGONAL: u32 = 0x10;
const BF_MIDDLE: u32 = 0x800;
const BF_ADJUST: u32 = 0x2000;
const BF_FLAT: u32 = 0x4000;
const BF_MONO: u32 = 0x8000;

// Systemfarben-Indizes
const C_WINDOW: usize = 5;
const C_WINDOWFRAME: usize = 6;
const C_BTNFACE: usize = 15;
const C_BTNSHADOW: usize = 16;
const C_GRAYTEXT: usize = 17;
const C_BTNTEXT: usize = 18;
const C_BTNHIGHLIGHT: usize = 20;
const C_DKSHADOW: usize = 21;
const C_LIGHT: usize = 22;

/// Ein Ring (1 Pixel) mit Farbe oben/links und unten/rechts, nur an den Seiten aus `sides`
fn ring(c: &mut Canvas, r: &mut Rect, tl: u32, br: u32, sides: u32) {
    if sides & BF_TOP != 0 {
        c.fill(r.l, r.t, r.r, r.t + 1, tl);
    }
    if sides & BF_LEFT != 0 {
        c.fill(r.l, r.t, r.l + 1, r.b, tl);
    }
    if sides & BF_BOTTOM != 0 {
        c.fill(r.l, r.b - 1, r.r, r.b, br);
    }
    if sides & BF_RIGHT != 0 {
        c.fill(r.r - 1, r.t, r.r, r.b, br);
    }
    if sides & BF_TOP != 0 {
        r.t += 1;
    }
    if sides & BF_LEFT != 0 {
        r.l += 1;
    }
    if sides & BF_BOTTOM != 0 {
        r.b -= 1;
    }
    if sides & BF_RIGHT != 0 {
        r.r -= 1;
    }
}

/// Zeichnet den Rand und gibt das Innere zurück
fn edge(c: &mut Canvas, mut r: Rect, edge: u32, flags: u32) -> Rect {
    let s = sys_color;
    let sides = flags & 0xF;
    let (outer, inner) = if flags & BF_MONO != 0 {
        ((s(C_WINDOWFRAME), s(C_WINDOWFRAME)), (s(C_WINDOW), s(C_WINDOW)))
    } else if flags & BF_FLAT != 0 {
        ((s(C_BTNSHADOW), s(C_BTNSHADOW)), (s(C_BTNFACE), s(C_BTNFACE)))
    } else {
        let o = if edge & RAISED_OUTER != 0 { (s(C_LIGHT), s(C_DKSHADOW)) } else { (s(C_BTNSHADOW), s(C_BTNHIGHLIGHT)) };
        let i = if edge & RAISED_INNER != 0 { (s(C_BTNHIGHLIGHT), s(C_BTNSHADOW)) } else { (s(C_DKSHADOW), s(C_LIGHT)) };
        (o, i)
    };
    if edge & (RAISED_OUTER | SUNKEN_OUTER) != 0 {
        ring(c, &mut r, outer.0, outer.1, sides);
    }
    if edge & (RAISED_INNER | SUNKEN_INNER) != 0 {
        ring(c, &mut r, inner.0, inner.1, sides);
    }
    if flags & BF_MIDDLE != 0 {
        let fill = if flags & BF_MONO != 0 { s(C_WINDOW) } else { s(C_BTNFACE) };
        c.fill(r.l, r.t, r.r, r.b, fill);
    }
    r
}

unsafe extern "win64" fn DrawEdge(hdc: usize, rc: *mut Rect, e: u32, flags: u32) -> i32 {
    if rc.is_null() {
        return 0;
    }
    if flags & BF_DIAGONAL != 0 {
        eprintln!("nocta-pe: DrawEdge mit BF_DIAGONAL wird noch nicht unterstützt");
        return 0;
    }
    let r = *rc;
    match draw(hdc, |_, _, c| edge(c, r, e, flags)) {
        Some(inner) => {
            if flags & BF_ADJUST != 0 {
                *rc = inner;
            }
            1
        }
        None => 0,
    }
}

// DFC_* und DFCS_*
const DFC_CAPTION: u32 = 1;
const DFC_MENU: u32 = 2;
const DFC_SCROLL: u32 = 3;
const DFC_BUTTON: u32 = 4;
const DFC_POPUPMENU: u32 = 5;
const DFCS_INACTIVE: u32 = 0x100;
const DFCS_PUSHED: u32 = 0x200;
const DFCS_CHECKED: u32 = 0x400;
const DFCS_TRANSPARENT: u32 = 0x800;
const DFCS_ADJUSTRECT: u32 = 0x2000;
const DFCS_FLAT: u32 = 0x4000;
const DFCS_MONO: u32 = 0x8000;

/// Symbole als Pixelmuster, in die Mitte eines Rechtecks gesetzt (Größe ∝ Rechteck)
#[derive(Clone, Copy, PartialEq, Debug)]
enum Glyph {
    Close,
    Min,
    Max,
    Restore,
    Help,
    Up,
    Down,
    Left,
    Right,
    Check,
    Bullet,
    Grip,
}

fn glyph(c: &mut Canvas, r: Rect, g: Glyph, col: u32) {
    let w = r.r - r.l;
    let h = r.b - r.t;
    let n = (w.min(h) * 5 / 9).max(3); // Symbolgröße
    let x0 = r.l + (w - n) / 2;
    let y0 = r.t + (h - n) / 2;
    let px = |c: &mut Canvas, x: i32, y: i32| c.fill(x, y, x + 1, y + 1, col);
    match g {
        Glyph::Close => {
            for i in 0..n {
                px(c, x0 + i, y0 + i);
                px(c, x0 + n - 1 - i, y0 + i);
                if i + 1 < n {
                    px(c, x0 + i + 1, y0 + i);
                    px(c, x0 + n - 2 - i, y0 + i);
                }
            }
        }
        Glyph::Min => c.fill(x0, y0 + n - 2, x0 + n, y0 + n, col),
        Glyph::Max => {
            c.fill(x0, y0, x0 + n, y0 + 2, col);
            c.fill(x0, y0, x0 + 1, y0 + n, col);
            c.fill(x0 + n - 1, y0, x0 + n, y0 + n, col);
            c.fill(x0, y0 + n - 1, x0 + n, y0 + n, col);
        }
        Glyph::Restore => {
            let m = n * 2 / 3;
            for (x, y) in [(x0 + n - m, y0), (x0, y0 + n - m)] {
                c.fill(x, y, x + m, y + 2, col);
                c.fill(x, y, x + 1, y + m, col);
                c.fill(x + m - 1, y, x + m, y + m, col);
                c.fill(x, y + m - 1, x + m, y + m, col);
            }
        }
        Glyph::Help => {
            // Fragezeichen aus Strichen
            c.fill(x0 + n / 4, y0, x0 + n * 3 / 4, y0 + 1, col);
            c.fill(x0 + n * 3 / 4, y0, x0 + n * 3 / 4 + 1, y0 + n / 3, col);
            c.fill(x0 + n / 2, y0 + n / 3, x0 + n * 3 / 4, y0 + n / 3 + 1, col);
            c.fill(x0 + n / 2, y0 + n / 3, x0 + n / 2 + 1, y0 + n * 2 / 3, col);
            c.fill(x0 + n / 2, y0 + n - 1, x0 + n / 2 + 1, y0 + n, col);
        }
        Glyph::Up | Glyph::Down | Glyph::Left | Glyph::Right => {
            // Dreieck, Höhe n/2
            let k = (n + 1) / 2;
            for i in 0..k {
                let (a, b) = (x0 + i, x0 + n - i);
                match g {
                    Glyph::Up => c.fill(a, y0 + n / 4 + k - 1 - i, b, y0 + n / 4 + k - i, col),
                    Glyph::Down => c.fill(a, y0 + n / 4 + i, b, y0 + n / 4 + i + 1, col),
                    Glyph::Left => c.fill(x0 + n / 4 + k - 1 - i, y0 + i, x0 + n / 4 + k - i, y0 + n - i, col),
                    _ => c.fill(x0 + n / 4 + i, y0 + i, x0 + n / 4 + i + 1, y0 + n - i, col),
                }
            }
        }
        Glyph::Check => {
            // Haken: kurzer Strich nach unten rechts, langer nach oben rechts, 2 Pixel stark
            let k = n / 3;
            for i in 0..=k {
                c.fill(x0 + i, y0 + n / 2 + i - 1, x0 + i + 1, y0 + n / 2 + i + 1, col);
            }
            for i in 0..(n - k) {
                c.fill(x0 + k + i, y0 + n / 2 + k - i - 1, x0 + k + i + 1, y0 + n / 2 + k - i + 1, col);
            }
        }
        Glyph::Bullet => {
            let d = (n / 2).max(2);
            disc(c, x0 + (n - d) / 2, y0 + (n - d) / 2, d, col);
        }
        // Griff wird in frame_control mit zwei Farben gezeichnet
        Glyph::Grip => {}
    }
}

/// Gefüllter Kreis mit Durchmesser d, linke obere Ecke (x, y)
fn disc(c: &mut Canvas, x: i32, y: i32, d: i32, col: u32) {
    let r2 = d * d;
    for yy in 0..d {
        for xx in 0..d {
            let (dx, dy) = (2 * xx + 1 - d, 2 * yy + 1 - d);
            if dx * dx + dy * dy <= r2 {
                c.fill(x + xx, y + yy, x + xx + 1, y + yy + 1, col);
            }
        }
    }
}

fn button_face(c: &mut Canvas, r: Rect, state: u32) -> Rect {
    let (e, f) = if state & DFCS_PUSHED != 0 { (SUNKEN_OUTER | SUNKEN_INNER, 0) } else { (RAISED_OUTER | RAISED_INNER, 0) };
    let mut flags = 0xF | BF_MIDDLE | f;
    if state & DFCS_FLAT != 0 {
        flags |= BF_FLAT;
    }
    if state & DFCS_MONO != 0 {
        flags |= BF_MONO;
    }
    let mut inner = edge(c, r, e, flags);
    if state & DFCS_PUSHED != 0 {
        inner.l += 1;
        inner.t += 1;
    }
    inner
}

fn frame_control(c: &mut Canvas, r: Rect, kind: u32, state: u32) -> Option<Rect> {
    let fg = if state & DFCS_INACTIVE != 0 { sys_color(C_GRAYTEXT) } else { sys_color(C_BTNTEXT) };
    let part = state & 0xFF;
    match kind {
        DFC_BUTTON if part & 0x10 != 0 => Some(button_face(c, r, state)), // DFCS_BUTTONPUSH
        DFC_BUTTON => {
            // Kästchen bzw. Kreis, 13 Pixel oder kleiner, zentriert
            let n = (r.r - r.l).min(r.b - r.t).min(13);
            let b = Rect { l: r.l + (r.r - r.l - n) / 2, t: r.t + (r.b - r.t - n) / 2, r: 0, b: 0 };
            let b = Rect { r: b.l + n, b: b.t + n, ..b };
            let bg = if state & (DFCS_INACTIVE | DFCS_PUSHED) != 0 { sys_color(C_BTNFACE) } else { sys_color(C_WINDOW) };
            if part & 0x3 != 0 || part & 0x4 != 0 {
                // DFCS_BUTTONRADIO(IMAGE/MASK)
                if part & 0x2 != 0 {
                    disc(c, b.l, b.t, n, 0);
                } else {
                    disc(c, b.l, b.t, n, sys_color(C_BTNSHADOW));
                    disc(c, b.l + 1, b.t + 1, n - 2, bg);
                    if state & DFCS_CHECKED != 0 {
                        disc(c, b.l + n / 3, b.t + n / 3, n - 2 * (n / 3), fg);
                    }
                }
            } else {
                let inner = edge(c, b, SUNKEN_OUTER | SUNKEN_INNER, 0xF | if state & DFCS_FLAT != 0 { BF_FLAT } else { 0 });
                c.fill(inner.l, inner.t, inner.r, inner.b, bg);
                if state & DFCS_CHECKED != 0 {
                    glyph(c, inner, Glyph::Check, fg);
                }
            }
            Some(r)
        }
        DFC_CAPTION | DFC_SCROLL => {
            let g = match (kind, part) {
                (DFC_CAPTION, 0) => Glyph::Close,
                (DFC_CAPTION, 1) => Glyph::Min,
                (DFC_CAPTION, 2) => Glyph::Max,
                (DFC_CAPTION, 3) => Glyph::Restore,
                (DFC_CAPTION, 4) => Glyph::Help,
                (DFC_SCROLL, 0) => Glyph::Up,
                (DFC_SCROLL, 1) | (DFC_SCROLL, 5) => Glyph::Down,
                (DFC_SCROLL, 2) => Glyph::Left,
                (DFC_SCROLL, 3) => Glyph::Right,
                (DFC_SCROLL, 8 | 16) => Glyph::Grip,
                _ => return None,
            };
            if g == Glyph::Grip {
                if state & DFCS_TRANSPARENT == 0 {
                    c.fill(r.l, r.t, r.r, r.b, sys_color(C_BTNFACE));
                }
                // Griff: diagonale Striche hell/dunkel
                let n = (r.r - r.l).min(r.b - r.t);
                for k in (2..n).step_by(4) {
                    for i in 0..k {
                        let (x, y) = (r.r - k + i, r.b - 1 - i);
                        c.fill(x, y, x + 1, y + 1, sys_color(C_BTNSHADOW));
                        c.fill(x + 1, y, x + 2, y + 1, sys_color(C_BTNHIGHLIGHT));
                    }
                }
                return Some(r);
            }
            let inner = button_face(c, r, state);
            glyph(c, inner, g, fg);
            Some(r)
        }
        DFC_MENU | DFC_POPUPMENU => {
            let g = match part {
                0 => Glyph::Right, // MENUARROW
                1 => Glyph::Check, // MENUCHECK
                2 => Glyph::Bullet,
                4 => Glyph::Left, // MENUARROWRIGHT (gespiegelt)
                _ => return None,
            };
            // Menüsymbole: schwarz auf weiß wie eine Maske (Doku: für MaskBlt gedacht)
            c.fill(r.l, r.t, r.r, r.b, 0xFFFFFF);
            glyph(c, r, g, 0);
            Some(r)
        }
        _ => None,
    }
}

unsafe extern "win64" fn DrawFrameControl(hdc: usize, rc: *mut Rect, kind: u32, state: u32) -> i32 {
    if rc.is_null() {
        return 0;
    }
    let r = *rc;
    match draw(hdc, |_, _, c| frame_control(c, r, kind, state)) {
        Some(Some(inner)) => {
            if state & DFCS_ADJUSTRECT != 0 && kind == DFC_BUTTON {
                *rc = Rect { l: r.l + 2, t: r.t + 2, r: r.r - 2, b: r.b - 2 };
            } else if state & DFCS_ADJUSTRECT != 0 {
                *rc = inner;
            }
            1
        }
        Some(None) => {
            eprintln!("nocta-pe: DrawFrameControl Art {kind}, Zustand 0x{state:x} wird noch nicht unterstützt");
            0
        }
        None => 0,
    }
}

/// Punktierter XOR-Rahmen; zweimal gezeichnet verschwindet er wieder
unsafe extern "win64" fn DrawFocusRect(hdc: usize, rc: *const Rect) -> i32 {
    if rc.is_null() {
        return 0;
    }
    let r = *rc;
    draw(hdc, |_, _, c| {
        let flip = |c: &mut Canvas, x: i32, y: i32| {
            if let Some(v) = c.get(x, y) {
                let old = std::mem::replace(&mut c.rop2, 13);
                c.set(x, y, v ^ 0xFFFFFF);
                c.rop2 = old;
            }
        };
        for x in (r.l..r.r).step_by(2) {
            flip(c, x, r.t);
            if r.b - 1 > r.t {
                flip(c, x, r.b - 1);
            }
        }
        for y in (r.t + 2..r.b - 1).step_by(2) {
            flip(c, r.l, y);
            if r.r - 1 > r.l {
                flip(c, r.r - 1, y);
            }
        }
    })
    .is_some() as i32
}

unsafe extern "win64" fn InvertRect(hdc: usize, rc: *const Rect) -> i32 {
    if rc.is_null() {
        return 0;
    }
    let r = *rc;
    draw(hdc, |_, _, c| {
        let old = std::mem::replace(&mut c.rop2, 6); // R2_NOT
        c.fill(r.l, r.t, r.r, r.b, 0);
        c.rop2 = old;
    })
    .is_some() as i32
}

/// OBM_CHECKBOXES: vier Spalten (leer, angekreuzt, beides noch einmal gedrückt), drei Zeilen (Kästchen,
/// Optionsfeld, Kästchen mit drittem Zustand). Programme teilen Breite durch 4 und Höhe durch 3.
fn check_boxes() -> usize {
    const SIZE: i32 = 13;
    let (w, h) = (4 * SIZE, 3 * SIZE);
    let mut px = vec![sys_color(C_BTNFACE); (w * h) as usize];
    let mut c = Canvas::new(&mut px, w, h, false);
    for (y, kind) in [0, 4, 8].into_iter().enumerate() {
        for (x, state) in [0, DFCS_CHECKED, DFCS_PUSHED, DFCS_PUSHED | DFCS_CHECKED].into_iter().enumerate() {
            let (l, t) = (x as i32 * SIZE, y as i32 * SIZE);
            frame_control(&mut c, Rect { l, t, r: l + SIZE, b: t + SIZE }, DFC_BUTTON, kind | state);
        }
    }
    api::bitmap_from_pixels(w, h, px.into_iter().map(|p| p | 0xFF00_0000).collect())
}

/// System-Bitmaps OBM_* (LoadBitmap mit hInstance = NULL), gezeichnet wie DrawFrameControl.
/// None für unbekannte bzw. nicht unterstützte Kennungen.
pub(crate) fn system_bitmap(id: u16) -> Option<usize> {
    if id == 32759 {
        return Some(check_boxes());
    }
    // (Art, Zustand, Breite, Höhe); Zustand: DFCS_PUSHED (…D) bzw. DFCS_INACTIVE (…I)
    let (kind, state, w, h) = match id {
        32754 => (DFC_CAPTION, 0, 16, 14),               // OBM_CLOSE
        32749 => (DFC_CAPTION, 1, 16, 14),               // OBM_REDUCE
        32748 => (DFC_CAPTION, 2, 16, 14),               // OBM_ZOOM
        32747 => (DFC_CAPTION, 3, 16, 14),               // OBM_RESTORE
        32746 => (DFC_CAPTION, 1 | DFCS_PUSHED, 16, 14), // OBM_REDUCED
        32745 => (DFC_CAPTION, 2 | DFCS_PUSHED, 16, 14), // OBM_ZOOMD
        32744 => (DFC_CAPTION, 3 | DFCS_PUSHED, 16, 14), // OBM_RESTORED
        32753 => (DFC_SCROLL, 0, 16, 16),                // OBM_UPARROW
        32752 => (DFC_SCROLL, 1, 16, 16),                // OBM_DNARROW
        32751 => (DFC_SCROLL, 3, 16, 16),                // OBM_RGARROW
        32750 => (DFC_SCROLL, 2, 16, 16),                // OBM_LFARROW
        32743 => (DFC_SCROLL, DFCS_PUSHED, 16, 16),      // OBM_UPARROWD
        32742 => (DFC_SCROLL, 1 | DFCS_PUSHED, 16, 16),
        32741 => (DFC_SCROLL, 3 | DFCS_PUSHED, 16, 16),
        32740 => (DFC_SCROLL, 2 | DFCS_PUSHED, 16, 16),
        32737 => (DFC_SCROLL, DFCS_INACTIVE, 16, 16), // OBM_UPARROWI
        32736 => (DFC_SCROLL, 1 | DFCS_INACTIVE, 16, 16),
        32735 => (DFC_SCROLL, 3 | DFCS_INACTIVE, 16, 16),
        32734 => (DFC_SCROLL, 2 | DFCS_INACTIVE, 16, 16),
        32738 => (DFC_SCROLL, 5, 16, 16),         // OBM_COMBO
        32766 | 32761 => (DFC_SCROLL, 8, 16, 16), // OBM_SIZE, OBM_BTSIZE
        32739 => (DFC_MENU, 0, 16, 16),           // OBM_MNARROW
        32760 => (DFC_MENU, 1, 16, 16),           // OBM_CHECK
        _ => return None,
    };
    let mut px = vec![sys_color(C_BTNFACE); (w * h) as usize];
    let mut c = Canvas::new(&mut px, w, h, false);
    frame_control(&mut c, Rect { l: 0, t: 0, r: w, b: h }, kind, state)?;
    // Bitmaps speichern 0xAARRGGBB, deckend
    Some(api::bitmap_from_pixels(w, h, px.into_iter().map(|p| p | 0xFF00_0000).collect()))
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![DrawEdge, DrawFrameControl, DrawFocusRect, InvertRect]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rand_und_symbole() {
        let mut px = vec![0u32; 20 * 20];
        let mut c = Canvas::new(&mut px, 20, 20, false);
        let inner = edge(&mut c, Rect { l: 0, t: 0, r: 20, b: 20 }, RAISED_OUTER | RAISED_INNER, 0xF | BF_MIDDLE);
        assert_eq!((inner.l, inner.t, inner.r, inner.b), (2, 2, 18, 18));
        assert_eq!(c.get(0, 0), Some(sys_color(C_LIGHT)));
        assert_eq!(c.get(19, 19), Some(sys_color(C_DKSHADOW)));
        assert_eq!(c.get(1, 5), Some(sys_color(C_BTNHIGHLIGHT)));
        assert_eq!(c.get(10, 10), Some(sys_color(C_BTNFACE)));
        // Schließen-Symbol: Mitte hat Vordergrundfarbe
        glyph(&mut c, Rect { l: 0, t: 0, r: 20, b: 20 }, Glyph::Close, 0x123456);
        assert_eq!(c.get(10, 10), Some(0x123456));
        // R2_NOT invertiert
        c.rop2 = 6;
        c.fill(0, 0, 1, 1, 0);
        assert_eq!(c.get(0, 0), Some(sys_color(C_LIGHT) ^ 0xFFFFFF));
    }
    #[test]
    fn system_bitmaps() {
        let b = system_bitmap(32754).expect("OBM_CLOSE");
        let (w, h, px) = api::bitmap_pixels(b).unwrap();
        assert_eq!((w, h), (16, 14));
        assert!(px.iter().any(|p| p & 0xFFFFFF == sys_color(C_BTNTEXT)));
        let (w, h, px) = api::bitmap_pixels(system_bitmap(32759).expect("OBM_CHECKBOXES")).unwrap();
        assert_eq!((w, h), (52, 39));
        // Leer und angekreuzt unterscheiden sich in jeder Zeile
        let cell = |x: i32, y: i32| (0..169).map(|i| px[((y * 13 + i / 13) * w + x * 13 + i % 13) as usize]).collect::<Vec<_>>();
        assert!((0..3).all(|y| cell(0, y) != cell(1, y)));
        assert!(system_bitmap(1).is_none());
    }
}
