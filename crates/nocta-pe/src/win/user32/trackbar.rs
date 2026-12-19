//! Schieberegler (`msctls_trackbar32`) aus comctl32.
//!
//! Quellen: Microsoft-Dokumentation „Trackbar Control Reference“ (TBM_*-Nachrichten,
//! TBS_*-Stile, Benachrichtigungen über WM_HSCROLL/WM_VSCROLL mit TB_*-Codes).
//! Umgesetzt: Bereich, Position, Zeilen-/Seitengröße, Markierungen (automatisch und einzeln),
//! Auswahlbereich, Daumen- und Bahnrechteck, feste Daumenlänge, Partnerfenster (werden wie unter
//! Windows neben den Regler gesetzt), Maus (Daumen ziehen, Klick in die Bahn = Seite) und
//! Tastatur (Pfeile, Bild auf/ab, Pos1/Ende).
//! Nicht umgesetzt (KI-PE-028): Quickinfo beim Ziehen (TBS_TOOLTIPS speichert nur das Fenster,
//! KI-PE-025), NM_CUSTOMDRAW, TRBN_THUMBPOSCHANGING (TBS_NOTIFYBEFOREMOVE).

use super::super::gdi32::api as g;
use super::controls::{common, ctl_color, disabled, info, invalidate, paint, Info, ACCENT, BORDER, FACE, FACE_PRESSED, TEXT_DISABLED};
use super::*;

pub const TRACKBAR_ATOM: u16 = 0xC108;

const WM_GETDLGCODE: u32 = 0x0087;
const WM_HSCROLL: u32 = 0x0114;
const WM_VSCROLL: u32 = 0x0115;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const WM_CAPTURECHANGED: u32 = 0x0215;

const TBS_AUTOTICKS: u32 = 0x0001;
const TBS_VERT: u32 = 0x0002;
const TBS_TOP: u32 = 0x0004; // = TBS_LEFT
const TBS_BOTH: u32 = 0x0008;
const TBS_NOTICKS: u32 = 0x0010;
const TBS_ENABLESELRANGE: u32 = 0x0020;
const TBS_FIXEDLENGTH: u32 = 0x0040;
const TBS_NOTHUMB: u32 = 0x0080;
const TBS_DOWNISLEFT: u32 = 0x0400;

// Benachrichtigungscodes (LOWORD von wParam bei WM_HSCROLL/WM_VSCROLL)
const TB_LINEUP: usize = 0;
const TB_LINEDOWN: usize = 1;
const TB_PAGEUP: usize = 2;
const TB_PAGEDOWN: usize = 3;
const TB_THUMBPOSITION: usize = 4;
const TB_THUMBTRACK: usize = 5;
const TB_TOP: usize = 6;
const TB_BOTTOM: usize = 7;
const TB_ENDTRACK: usize = 8;

/// Breite des Daumens quer zur Bahn bzw. längs: Windows nimmt ~11 px längs
const THUMB_ALONG: i32 = 11;
const CHANNEL: i32 = 4;

#[derive(Clone)]
struct Tb {
    min: i32,
    max: i32,
    pos: i32,
    line: i32,
    page: Option<i32>,
    freq: i32,
    tics: Vec<i32>,
    sel: (i32, i32),
    thumb_len: Option<i32>,
    tooltips: usize,
    tip_side: usize,
    buddies: [usize; 2],
    /// Ziehen: Abstand Mauszeiger ↔ Daumenmitte
    drag: Option<i32>,
    /// Puffer für TBM_GETPTICS (gehört dem Steuerelement)
    ptics: usize,
}

impl Default for Tb {
    fn default() -> Self {
        Tb {
            min: 0,
            max: 100,
            pos: 0,
            line: 1,
            page: None,
            freq: 1,
            tics: Vec::new(),
            sel: (0, 0),
            thumb_len: None,
            tooltips: 0,
            tip_side: 0,
            buddies: [0; 2],
            drag: None,
            ptics: 0,
        }
    }
}

static TB: Mutex<Option<HashMap<usize, Tb>>> = Mutex::new(None);

fn tb<R>(hwnd: usize, f: impl FnOnce(&mut Tb) -> R) -> R {
    let mut m = TB.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

impl Tb {
    fn clamp(&self, v: i32) -> i32 {
        v.clamp(self.min.min(self.max), self.max.max(self.min))
    }
    fn page(&self) -> i32 {
        self.page.unwrap_or(((self.max as i64 - self.min as i64) / 5).max(1) as i32)
    }
    /// Markierungen zwischen Anfang und Ende (ohne diese beiden), aufsteigend
    fn inner_tics(&self, style: u32) -> Vec<i32> {
        if style & TBS_NOTICKS != 0 {
            return Vec::new();
        }
        let mut v = self.tics.clone();
        if style & TBS_AUTOTICKS != 0 && self.freq > 0 && self.max > self.min {
            let mut t = self.min as i64 + self.freq as i64;
            while t < self.max as i64 && v.len() < 10_000 {
                v.push(t as i32);
                t += self.freq as i64;
            }
        }
        v.retain(|&t| t > self.min && t < self.max);
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// Maße längs (`len`) und quer (`cross`) zur Bahn
fn dims(i: &Info) -> (bool, i32, i32) {
    let vert = i.style & TBS_VERT != 0;
    if vert {
        (vert, i.ch, i.cw)
    } else {
        (vert, i.cw, i.ch)
    }
}

/// Länge des Daumens quer zur Bahn
fn thumb_cross(i: &Info, t: &Tb) -> i32 {
    let (_, _, cross) = dims(i);
    match t.thumb_len {
        Some(l) if i.style & TBS_FIXEDLENGTH != 0 => l.max(1),
        _ => (cross - 8).clamp(6, 20),
    }
}

/// Bahn längs: (Anfang, Ende) in Pixeln; quer: Mitte des Daumens
fn track(i: &Info, t: &Tb) -> (i32, i32, i32) {
    let (_, len, cross) = dims(i);
    let m = THUMB_ALONG / 2 + 4;
    let tc = thumb_cross(i, t);
    // Markierungen unten/rechts (Standard), oben/links (TBS_TOP) oder beidseitig
    let center = if i.style & TBS_BOTH != 0 || i.style & TBS_NOTICKS != 0 {
        cross / 2
    } else if i.style & TBS_TOP != 0 {
        (cross - tc / 2 - 4).max(tc / 2)
    } else {
        (tc / 2 + 4).min(cross / 2).max(tc / 2)
    };
    (m, (len - m).max(m + 1), center)
}

fn pos_to_px(i: &Info, t: &Tb, v: i32) -> i32 {
    let (a, b, _) = track(i, t);
    let span = (t.max as i64 - t.min as i64).max(1);
    a + ((v as i64 - t.min as i64).clamp(0, span) * (b - a) as i64 / span) as i32
}

fn px_to_pos(i: &Info, t: &Tb, px: i32) -> i32 {
    let (a, b, _) = track(i, t);
    let span = t.max as i64 - t.min as i64;
    let f = (px - a).clamp(0, b - a) as i64;
    t.clamp((t.min as i64 + (f * span + (b - a) as i64 / 2) / (b - a).max(1) as i64) as i32)
}

/// Rechteck (l, t, r, b) in Client-Koordinaten aus Längs-/Quer-Angaben
fn rect(vert: bool, a0: i32, a1: i32, c0: i32, c1: i32) -> (i32, i32, i32, i32) {
    if vert {
        (c0, a0, c1, a1)
    } else {
        (a0, c0, a1, c1)
    }
}

fn thumb_rect(i: &Info, t: &Tb) -> (i32, i32, i32, i32) {
    let (vert, _, _) = dims(i);
    let (_, _, c) = track(i, t);
    let p = pos_to_px(i, t, t.pos);
    let tc = thumb_cross(i, t);
    rect(vert, p - THUMB_ALONG / 2, p - THUMB_ALONG / 2 + THUMB_ALONG, c - tc / 2, c - tc / 2 + tc)
}

fn channel_rect(i: &Info, t: &Tb) -> (i32, i32, i32, i32) {
    let (a, b, c) = track(i, t);
    // Windows liefert das Bahnrechteck immer in waagerechter Ausrichtung
    (a - 2, c - CHANNEL / 2, b + 2, c - CHANNEL / 2 + CHANNEL)
}

fn write_rect(lp: isize, r: (i32, i32, i32, i32)) {
    if lp == 0 {
        return;
    }
    // SAFETY: lParam zeigt laut Vertrag von TBM_GETTHUMBRECT/TBM_GETCHANNELRECT auf ein RECT
    unsafe { std::ptr::copy_nonoverlapping([r.0, r.1, r.2, r.3].as_ptr(), lp as *mut i32, 4) };
}

fn scroll_msg(i: &Info) -> u32 {
    if i.style & TBS_VERT != 0 {
        WM_VSCROLL
    } else {
        WM_HSCROLL
    }
}

fn notify(i: &Info, hwnd: usize, code: usize, pos: i32) {
    if i.parent != 0 {
        let hi = if code == TB_THUMBTRACK || code == TB_THUMBPOSITION { (pos as u16 as usize) << 16 } else { 0 };
        send(i.parent, scroll_msg(i), hi | code, hwnd as isize);
    }
}

/// Neue Position setzen; true = geändert
fn move_to(hwnd: usize, v: i32) -> bool {
    let changed = tb(hwnd, |t| {
        let n = t.clamp(v);
        std::mem::replace(&mut t.pos, n) != n
    });
    if changed {
        invalidate(hwnd);
    }
    changed
}

/// Partnerfenster wie Windows neben den Regler setzen (links/oben bzw. rechts/unten)
fn place_buddies(hwnd: usize) {
    let Some(i) = info(hwnd) else { return };
    let buddies = tb(hwnd, |t| t.buddies);
    let me = ui(|u| u.wnds.get(&hwnd).map(|w| (w.x, w.y)));
    let Some((x, y)) = me else { return };
    let mut own = Rect::default();
    // SAFETY: lokales RECT
    unsafe { GetWindowRect(hwnd, &mut own) };
    let (w, h) = (own.r - own.l, own.b - own.t);
    for (k, &b) in buddies.iter().enumerate() {
        if b == 0 {
            continue;
        }
        let mut r = Rect::default();
        // SAFETY: lokales RECT
        if unsafe { GetWindowRect(b, &mut r) } == 0 {
            continue;
        }
        let (bw, bh) = (r.r - r.l, r.b - r.t);
        let (nx, ny) = match (i.style & TBS_VERT != 0, k == 0) {
            (false, true) => (x - bw, y + (h - bh) / 2),
            (false, false) => (x + w, y + (h - bh) / 2),
            (true, true) => (x + (w - bw) / 2, y - bh),
            (true, false) => (x + (w - bw) / 2, y + h),
        };
        SetWindowPos(b, 0, nx, ny, 0, 0, 0x0001 | 0x0004 | 0x0010); // SWP_NOSIZE|NOZORDER|NOACTIVATE
    }
}

fn free_ptics(t: &mut Tb) {
    if t.ptics != 0 {
        // SAFETY: Puffer stammt aus heap::malloc (TBM_GETPTICS)
        unsafe { super::super::heap::free(t.ptics as *mut u8) };
        t.ptics = 0;
    }
}

pub extern "win64" fn trackbar_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if let Some(r) = common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(mut t) = TB.lock().unwrap().as_mut().and_then(|m| m.remove(&hwnd)) {
                free_ptics(&mut t);
            }
        }
        return r;
    }
    let Some(i) = info(hwnd) else { return 0 };
    let redraw = |w: usize| {
        if w != 0 {
            invalidate(hwnd);
        }
    };
    match msg {
        WM_CREATE => {
            tb(hwnd, |_| ());
            0
        }
        WM_ERASEBKGND => 1,
        WM_GETDLGCODE => 0x0001, // DLGC_WANTARROWS
        WM_PAINT => {
            let t = tb(hwnd, |t| t.clone());
            paint(hwnd, |dc, i| draw(hwnd, dc, i, &t));
            0
        }
        WM_SIZE | WM_MOVE => {
            place_buddies(hwnd);
            def_window_proc(hwnd, msg, wp, lp, true)
        }
        WM_LBUTTONDOWN => {
            if disabled(&i) {
                return 0;
            }
            SetFocus(hwnd);
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            let t = tb(hwnd, |t| t.clone());
            let (vert, _, _) = dims(&i);
            let along = if vert { y } else { x };
            let th = thumb_rect(&i, &t);
            let on_thumb = i.style & TBS_NOTHUMB == 0 && x >= th.0 && x < th.2 && y >= th.1 && y < th.3;
            if on_thumb {
                let center = pos_to_px(&i, &t, t.pos);
                tb(hwnd, |t| t.drag = Some(along - center));
                SetCapture(hwnd);
            } else {
                // Klick in die Bahn: eine Seite in Richtung des Zeigers
                let cur = pos_to_px(&i, &t, t.pos);
                let (code, v) = if along < cur { (TB_PAGEUP, t.pos - t.page()) } else { (TB_PAGEDOWN, t.pos + t.page()) };
                move_to(hwnd, v);
                notify(&i, hwnd, code, 0);
                notify(&i, hwnd, TB_ENDTRACK, 0);
            }
            0
        }
        WM_MOUSEMOVE => {
            let Some(off) = tb(hwnd, |t| t.drag) else { return 0 };
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            let along = if i.style & TBS_VERT != 0 { y } else { x };
            let t = tb(hwnd, |t| t.clone());
            let v = px_to_pos(&i, &t, along - off);
            if move_to(hwnd, v) {
                notify(&i, hwnd, TB_THUMBTRACK, v);
            }
            0
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if tb(hwnd, |t| t.drag.take()).is_some() {
                if msg == WM_LBUTTONUP {
                    ReleaseCapture();
                }
                let p = tb(hwnd, |t| t.pos);
                notify(&i, hwnd, TB_THUMBPOSITION, p);
                notify(&i, hwnd, TB_ENDTRACK, 0);
            }
            0
        }
        WM_KEYDOWN => {
            let t = tb(hwnd, |t| t.clone());
            // TBS_DOWNISLEFT tauscht die Bedeutung von Pfeil runter/hoch
            let dil = i.style & TBS_DOWNISLEFT != 0;
            let (code, v) = match wp {
                0x25 => (TB_LINEUP, t.pos - t.line),           // VK_LEFT
                0x27 => (TB_LINEDOWN, t.pos + t.line),         // VK_RIGHT
                0x26 if !dil => (TB_LINEUP, t.pos - t.line),   // VK_UP
                0x28 if !dil => (TB_LINEDOWN, t.pos + t.line), // VK_DOWN
                0x26 => (TB_LINEDOWN, t.pos + t.line),
                0x28 => (TB_LINEUP, t.pos - t.line),
                0x21 => (TB_PAGEUP, t.pos - t.page()),   // VK_PRIOR
                0x22 => (TB_PAGEDOWN, t.pos + t.page()), // VK_NEXT
                0x24 => (TB_TOP, t.min.min(t.max)),      // VK_HOME
                0x23 => (TB_BOTTOM, t.max.max(t.min)),   // VK_END
                _ => return def_window_proc(hwnd, msg, wp, lp, true),
            };
            move_to(hwnd, v);
            notify(&i, hwnd, code, 0);
            0
        }
        WM_KEYUP => {
            if matches!(wp, 0x21..=0x28) {
                notify(&i, hwnd, TB_ENDTRACK, 0);
            }
            0
        }
        0x0400 => tb(hwnd, |t| t.pos as isize), // TBM_GETPOS
        0x0401 => tb(hwnd, |t| t.min as isize), // TBM_GETRANGEMIN
        0x0402 => tb(hwnd, |t| t.max as isize), // TBM_GETRANGEMAX
        0x0403 => tb(hwnd, |t| t.inner_tics(i.style).get(wp).map_or(-1, |&v| v as isize)), // TBM_GETTIC
        0x0404 => {
            // TBM_SETTIC: nur innerhalb des Bereichs, nicht mit TBS_NOTICKS
            let ok = tb(hwnd, |t| {
                let v = lp as i32;
                if i.style & TBS_NOTICKS != 0 || v < t.min || v > t.max {
                    return false;
                }
                t.tics.push(v);
                true
            });
            invalidate(hwnd);
            ok as isize
        }
        0x0405 => {
            // TBM_SETPOS(redraw, pos)
            tb(hwnd, |t| t.pos = t.clamp(lp as i32));
            redraw(wp);
            0
        }
        0x0406 => {
            // TBM_SETRANGE(redraw, MAKELONG(min, max))
            tb(hwnd, |t| {
                t.min = (lp & 0xFFFF) as u16 as i32;
                t.max = ((lp >> 16) & 0xFFFF) as u16 as i32;
                t.pos = t.clamp(t.pos);
            });
            redraw(wp);
            0
        }
        0x0407 | 0x0408 => {
            // TBM_SETRANGEMIN / TBM_SETRANGEMAX
            tb(hwnd, |t| {
                if msg == 0x0407 {
                    t.min = lp as i32;
                } else {
                    t.max = lp as i32;
                }
                t.pos = t.clamp(t.pos);
            });
            redraw(wp);
            0
        }
        0x0409 => {
            // TBM_CLEARTICS
            tb(hwnd, |t| t.tics.clear());
            redraw(wp);
            0
        }
        0x040A => {
            // TBM_SETSEL(redraw, MAKELONG(start, end))
            tb(hwnd, |t| t.sel = ((lp & 0xFFFF) as u16 as i32, ((lp >> 16) & 0xFFFF) as u16 as i32));
            redraw(wp);
            0
        }
        0x040B => {
            tb(hwnd, |t| t.sel.0 = lp as i32); // TBM_SETSELSTART
            redraw(wp);
            0
        }
        0x040C => {
            tb(hwnd, |t| t.sel.1 = lp as i32); // TBM_SETSELEND
            redraw(wp);
            0
        }
        0x040E => {
            // TBM_GETPTICS: Zeiger auf ein DWORD-Feld (ohne Anfang und Ende), gehört dem Regler
            tb(hwnd, |t| {
                free_ptics(t);
                let v = t.inner_tics(i.style);
                if v.is_empty() {
                    return 0;
                }
                // SAFETY: frischer Puffer passender Größe (unter 4 GiB für 32-Bit-Programme)
                unsafe {
                    let p = super::super::heap::malloc(v.len() * 4) as *mut i32;
                    std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
                    t.ptics = p as usize;
                }
                t.ptics as isize
            })
        }
        0x040F => {
            // TBM_GETTICPOS: Pixelposition einer inneren Markierung
            let t = tb(hwnd, |t| t.clone());
            t.inner_tics(i.style).get(wp).map_or(-1, |&v| pos_to_px(&i, &t, v) as isize)
        }
        0x0410 => {
            // TBM_GETNUMTICS: inklusive Anfang und Ende
            if i.style & TBS_NOTICKS != 0 {
                0
            } else {
                tb(hwnd, |t| t.inner_tics(i.style).len() as isize + 2)
            }
        }
        0x0411 => tb(hwnd, |t| t.sel.0 as isize), // TBM_GETSELSTART
        0x0412 => tb(hwnd, |t| t.sel.1 as isize), // TBM_GETSELEND
        0x0413 => {
            tb(hwnd, |t| t.sel = (0, 0)); // TBM_CLEARSEL
            redraw(wp);
            0
        }
        0x0414 => {
            tb(hwnd, |t| t.freq = (wp as i32).max(1)); // TBM_SETTICFREQ
            invalidate(hwnd);
            0
        }
        0x0415 => tb(hwnd, |t| std::mem::replace(&mut t.page, Some(lp as i32)).unwrap_or_else(|| t.page()) as isize), // TBM_SETPAGESIZE
        0x0416 => tb(hwnd, |t| t.page() as isize),                                                                    // TBM_GETPAGESIZE
        0x0417 => tb(hwnd, |t| std::mem::replace(&mut t.line, lp as i32) as isize),                                   // TBM_SETLINESIZE
        0x0418 => tb(hwnd, |t| t.line as isize),                                                                      // TBM_GETLINESIZE
        0x0419 => {
            let t = tb(hwnd, |t| t.clone());
            write_rect(lp, thumb_rect(&i, &t)); // TBM_GETTHUMBRECT
            0
        }
        0x041A => {
            let t = tb(hwnd, |t| t.clone());
            write_rect(lp, channel_rect(&i, &t)); // TBM_GETCHANNELRECT
            0
        }
        0x041B => {
            tb(hwnd, |t| t.thumb_len = Some(wp as i32)); // TBM_SETTHUMBLENGTH
            invalidate(hwnd);
            0
        }
        0x041C => {
            let t = tb(hwnd, |t| t.clone());
            thumb_cross(&i, &t) as isize // TBM_GETTHUMBLENGTH
        }
        0x041D => {
            tb(hwnd, |t| t.tooltips = wp); // TBM_SETTOOLTIPS
            0
        }
        0x041E => tb(hwnd, |t| t.tooltips as isize), // TBM_GETTOOLTIPS
        0x041F => tb(hwnd, |t| std::mem::replace(&mut t.tip_side, wp) as isize), // TBM_SETTIPSIDE
        0x0420 => {
            // TBM_SETBUDDY(TRUE = links/oben, hwnd) → bisheriger Partner
            let old = tb(hwnd, |t| std::mem::replace(&mut t.buddies[(wp == 0) as usize], lp as usize));
            place_buddies(hwnd);
            old as isize
        }
        0x0421 => tb(hwnd, |t| t.buddies[(wp == 0) as usize] as isize), // TBM_GETBUDDY
        0x0422 => {
            // TBM_SETPOSNOTIFY: wie TBM_SETPOS, meldet aber TB_THUMBPOSITION
            let v = tb(hwnd, |t| {
                t.pos = t.clamp(lp as i32);
                t.pos
            });
            invalidate(hwnd);
            notify(&i, hwnd, TB_THUMBPOSITION, v);
            0
        }
        0x2005 | 0x2006 => 1, // CCM_SETUNICODEFORMAT / CCM_GETUNICODEFORMAT
        _ => def_window_proc(hwnd, msg, wp, lp, true),
    }
}

fn draw(hwnd: usize, dc: usize, i: &Info, t: &Tb) {
    // Hintergrund wie bei statischen Steuerelementen beim Elternfenster erfragen
    let brush = ctl_color(i, hwnd, WM_CTLCOLORSTATIC, dc);
    g::fill_brush(dc, 0, 0, i.cw, i.ch, brush);
    let (vert, _, _) = dims(i);
    let (a, b, c) = track(i, t);
    let off = disabled(i);
    // Bahn
    let (l, tp, r, bt) = rect(vert, a - 2, b + 2, c - CHANNEL / 2, c - CHANNEL / 2 + CHANNEL);
    g::round_rect(dc, l, tp, r, bt, 2.0, Some(FACE_PRESSED), Some(BORDER));
    // Auswahlbereich
    if i.style & TBS_ENABLESELRANGE != 0 && t.sel.1 > t.sel.0 {
        let (s0, s1) = (pos_to_px(i, t, t.sel.0), pos_to_px(i, t, t.sel.1));
        let (l, tp, r, bt) = rect(vert, s0, s1, c - CHANNEL / 2, c - CHANNEL / 2 + CHANNEL);
        g::fill(dc, l, tp, r, bt, if off { TEXT_DISABLED } else { ACCENT });
    }
    // Markierungen: Anfang, Ende und innere
    if i.style & TBS_NOTICKS == 0 {
        let tc = thumb_cross(i, t);
        let mut marks = vec![t.min, t.max];
        marks.extend(t.inner_tics(i.style));
        let sides: &[i32] = if i.style & TBS_BOTH != 0 {
            &[-1, 1]
        } else if i.style & TBS_TOP != 0 {
            &[-1]
        } else {
            &[1]
        };
        for &m in &marks {
            let p = pos_to_px(i, t, m);
            let long = m == t.min || m == t.max;
            for &s in sides {
                let start = c + s * (tc / 2 + 2);
                let end = start + s * if long { 4 } else { 3 };
                let (l, tp, r, bt) = rect(vert, p, p + 1, start.min(end), start.max(end));
                g::fill(dc, l, tp, r, bt, TEXT_DISABLED);
            }
        }
    }
    // Daumen
    if i.style & TBS_NOTHUMB == 0 {
        let (l, tp, r, bt) = thumb_rect(i, t);
        let fill = if off { FACE } else { ACCENT };
        g::round_rect(dc, l, tp, r, bt, 3.0, Some(fill), Some(if off { BORDER } else { fill }));
        if i.focused && !off {
            g::round_rect(dc, l - 2, tp - 2, r + 2, bt + 2, 4.0, None, Some(ACCENT));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(style: u32, cw: i32, ch: i32) -> Info {
        Info { style, parent: 0, id: 0, cw, ch, title: String::new(), focused: false }
    }

    #[test]
    fn position_und_pixel_gehen_hin_und_zurueck() {
        let i = info(0, 200, 30);
        let t = Tb { min: 0, max: 255, ..Default::default() };
        for v in [0, 1, 50, 128, 254, 255] {
            let px = pos_to_px(&i, &t, v);
            let back = px_to_pos(&i, &t, px);
            assert!((back - v).abs() <= 1, "{v} → {px} → {back}");
        }
        assert_eq!(px_to_pos(&i, &t, -50), 0);
        assert_eq!(px_to_pos(&i, &t, 5000), 255);
    }

    #[test]
    fn automatische_markierungen() {
        let t = Tb { min: 0, max: 100, freq: 25, ..Default::default() };
        assert_eq!(t.inner_tics(TBS_AUTOTICKS), vec![25, 50, 75]);
        assert!(t.inner_tics(TBS_AUTOTICKS | TBS_NOTICKS).is_empty());
        assert!(t.inner_tics(0).is_empty());
        assert_eq!(t.page(), 20);
    }
}
