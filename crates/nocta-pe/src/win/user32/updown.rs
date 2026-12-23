//! Drehfeld (`msctls_updown32`) aus comctl32.
//!
//! Quellen: Microsoft-Dokumentation „Up-Down Control Reference“ (UDM_*-Nachrichten, UDS_*-Stile,
//! UDN_DELTAPOS mit NMUPDOWN, WM_VSCROLL/WM_HSCROLL mit SB_THUMBPOSITION und SB_ENDSCROLL).
//! Umgesetzt: Bereich (16 und 32 Bit, auch umgekehrt), Position, Umlauf (UDS_WRAP), Partnerfenster
//! (UDS_AUTOBUDDY, UDS_ALIGNLEFT/-RIGHT, UDS_SETBUDDYINT mit Tausendertrennung und Basis 10/16),
//! Beschleunigung (UDM_SETACCEL/GETACCEL), Maus mit Wiederholung, waagerechte Form (UDS_HORZ).
//! Nicht umgesetzt (KI-PE-028): Pfeiltasten im Partnerfenster (UDS_ARROWKEYS), UDS_HOTTRACK.

use super::super::gdi32::api as g;
use super::controls::{common, disabled, info, invalidate, paint, Info, BORDER, FACE, FACE_PRESSED, TEXT, TEXT_DISABLED};
use super::nm::{Buf, HDR};
use super::*;

pub const UPDOWN_ATOM: u16 = 0xC10B;

const WM_NOTIFY: u32 = 0x004E;
const WM_HSCROLL: u32 = 0x0114;
const WM_VSCROLL: u32 = 0x0115;
const SB_THUMBPOSITION: usize = 4;
const SB_ENDSCROLL: usize = 8;
/// UDN_DELTAPOS = UDN_FIRST (-721) - 1
pub const UDN_DELTAPOS: i32 = -722;

const UDS_WRAP: u32 = 0x1;
const UDS_SETBUDDYINT: u32 = 0x2;
const UDS_ALIGNRIGHT: u32 = 0x4;
const UDS_ALIGNLEFT: u32 = 0x8;
const UDS_AUTOBUDDY: u32 = 0x10;
const UDS_HORZ: u32 = 0x40;
const UDS_NOTHOUSANDS: u32 = 0x80;

const UDM_SETRANGE: u32 = 0x0465;
const UDM_GETRANGE: u32 = 0x0466;
const UDM_SETPOS: u32 = 0x0467;
const UDM_GETPOS: u32 = 0x0468;
const UDM_SETBUDDY: u32 = 0x0469;
const UDM_GETBUDDY: u32 = 0x046A;
const UDM_SETACCEL: u32 = 0x046B;
const UDM_GETACCEL: u32 = 0x046C;
const UDM_SETBASE: u32 = 0x046D;
const UDM_GETBASE: u32 = 0x046E;
const UDM_SETRANGE32: u32 = 0x046F;
const UDM_GETRANGE32: u32 = 0x0470;
const UDM_SETPOS32: u32 = 0x0471;
const UDM_GETPOS32: u32 = 0x0472;

const REPEAT_TIMER: usize = 0x5544;

#[derive(Clone)]
struct Ud {
    /// lower = nMinPos, upper = nMaxPos (Vorgabe wie Windows: 100 … 0)
    lower: i32,
    upper: i32,
    pos: i32,
    buddy: usize,
    base: u32,
    /// UDACCEL: (Sekunden, Schritt)
    accel: Vec<(u32, u32)>,
    /// gedrückter Pfeil: +1 / -1
    pressed: i32,
    since: Option<std::time::Instant>,
}

impl Default for Ud {
    fn default() -> Self {
        Ud { lower: 100, upper: 0, pos: 0, buddy: 0, base: 10, accel: vec![(0, 1)], pressed: 0, since: None }
    }
}

static UD: Mutex<Option<HashMap<usize, Ud>>> = Mutex::new(None);

fn ud<R>(hwnd: usize, f: impl FnOnce(&mut Ud) -> R) -> R {
    let mut m = UD.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

/// Zahl wie im Partnerfenster: Basis 10 mit Tausendertrennung (außer UDS_NOTHOUSANDS) oder 16
fn format_pos(v: i32, base: u32, thousands: bool) -> String {
    if base == 16 {
        return format!("0x{:04X}", v as u32);
    }
    let s = v.unsigned_abs().to_string();
    let s = if thousands && s.len() > 3 {
        let mut out = String::new();
        for (k, ch) in s.chars().enumerate() {
            if k > 0 && (s.len() - k) % 3 == 0 {
                out.push('.');
            }
            out.push(ch);
        }
        out
    } else {
        s
    };
    if v < 0 {
        format!("-{s}")
    } else {
        s
    }
}

fn parse_pos(t: &str, base: u32) -> Option<i32> {
    let t = t.trim();
    if base == 16 {
        let h = t.trim_start_matches("0x").trim_start_matches("0X");
        return u32::from_str_radix(h, 16).ok().map(|v| v as i32);
    }
    let digits: String = t.chars().filter(|c| !matches!(c, '.' | ',' | ' ' | '\u{a0}')).collect();
    digits.parse().ok()
}

fn title(h: usize) -> Option<String> {
    ui(|u| u.wnds.get(&h).map(|w| w.title.clone()))
}

/// Text ins Partnerfenster (WM_SETTEXT über die Fensterprozedur, Puffer im unteren Speicher für
/// 32-Bit-Programme)
fn set_buddy_text(buddy: usize, t: &str) {
    let w: Vec<u16> = t.encode_utf16().chain([0]).collect();
    // SAFETY: frischer Block passender Größe, nach dem Senden freigegeben
    unsafe {
        let p = crate::win::heap::malloc(w.len() * 2) as *mut u16;
        if p.is_null() {
            return;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        super::controls::with_charset(true, || send(buddy, WM_SETTEXT, 0, p as isize));
        crate::win::heap::free(p as *mut u8);
    }
}

/// Position aus dem Partnerfenster übernehmen (UDS_SETBUDDYINT); false = Text ist keine Zahl
fn sync_from_buddy(hwnd: usize, i: &Info) -> bool {
    if i.style & UDS_SETBUDDYINT == 0 {
        return true;
    }
    let (buddy, base) = ud(hwnd, |u| (u.buddy, u.base));
    if buddy == 0 {
        return true;
    }
    match title(buddy).and_then(|t| parse_pos(&t, base)) {
        Some(v) => {
            ud(hwnd, |u| u.pos = v);
            true
        }
        None => false,
    }
}

fn update_buddy(hwnd: usize, i: &Info) {
    if i.style & UDS_SETBUDDYINT == 0 {
        return;
    }
    let (buddy, pos, base) = ud(hwnd, |u| (u.buddy, u.pos, u.base));
    if buddy != 0 {
        set_buddy_text(buddy, &format_pos(pos, base, i.style & UDS_NOTHOUSANDS == 0));
    }
}

fn clamp(u: &Ud, v: i32) -> i32 {
    v.clamp(u.lower.min(u.upper), u.lower.max(u.upper))
}

/// Partnerfenster setzen und bei UDS_ALIGNLEFT/-RIGHT das Drehfeld daneben legen
fn attach(hwnd: usize, i: &Info, buddy: usize) {
    ud(hwnd, |u| u.buddy = buddy);
    if buddy == 0 || i.style & (UDS_ALIGNLEFT | UDS_ALIGNRIGHT) == 0 {
        return;
    }
    let b = ui(|u| u.wnds.get(&buddy).filter(|w| w.parent == i.parent).map(|w| (w.x, w.y, w.cw, w.ch, w.style)));
    let Some((bx, by, bcw, bch, bst)) = b else { return };
    let (l, t, r, bb) = nc_size(bst);
    let (bw, bh) = (bcw + l + r, bch + t + bb);
    let w = i.cw.max(1);
    // Windows verkleinert den Partner um die Breite des Drehfelds und setzt es bündig daneben
    let nbw = (bw - w + 2).max(1);
    let nx = if i.style & UDS_ALIGNLEFT != 0 { bx + w - 2 } else { bx };
    set_window_pos(buddy, 0, nx, by, nbw, bh, 0x14);
    let ux = if i.style & UDS_ALIGNLEFT != 0 { bx } else { nx + nbw - 2 };
    set_window_pos(hwnd, 0, ux, by, w, bh, 0x14);
}

/// Nächstes Fenster davor beim selben Elternfenster (UDS_AUTOBUDDY: GW_HWNDPREV)
fn previous_sibling(hwnd: usize, parent: usize) -> usize {
    ui(|u| u.wnds.iter().filter(|(h, w)| w.parent == parent && **h < hwnd).map(|(h, _)| *h).max().unwrap_or(0))
}

fn step_size(u: &Ud) -> i32 {
    let secs = u.since.map_or(0, |t| t.elapsed().as_secs() as u32);
    u.accel.iter().filter(|a| a.0 <= secs).map(|a| a.1).next_back().unwrap_or(1).max(1) as i32
}

/// Einen Schritt in Richtung `dir` (+1 = Pfeil nach oben/rechts): UDN_DELTAPOS, dann Position,
/// Partnerfenster und WM_VSCROLL/WM_HSCROLL
fn do_step(hwnd: usize, i: &Info, dir: i32) {
    if !sync_from_buddy(hwnd, i) {
        return;
    }
    let (pos, delta) = ud(hwnd, |u| {
        // Bei umgekehrtem Bereich (lower > upper) zählt der Pfeil nach oben abwärts
        let sign = if u.upper >= u.lower { 1 } else { -1 };
        (u.pos, dir * sign * step_size(u))
    });
    if i.parent != 0 {
        // NMUPDOWN: NMHDR, iPos, iDelta
        let nm = Buf::notify(hwnd, i.id, UDN_DELTAPOS, HDR + 8);
        nm.put_i32(HDR, pos);
        nm.put_i32(HDR + 4, delta);
        if send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize) != 0 {
            return; // vom Besitzer verhindert
        }
    }
    let new = ud(hwnd, |u| {
        let lo = u.lower.min(u.upper);
        let hi = u.lower.max(u.upper);
        let mut v = u.pos as i64 + delta as i64;
        if i.style & UDS_WRAP != 0 {
            if v > hi as i64 {
                v = lo as i64;
            } else if v < lo as i64 {
                v = hi as i64;
            }
        }
        u.pos = (v.clamp(lo as i64, hi as i64)) as i32;
        u.pos
    });
    if new != pos {
        update_buddy(hwnd, i);
    }
    let msg = if i.style & UDS_HORZ != 0 { WM_HSCROLL } else { WM_VSCROLL };
    if i.parent != 0 {
        send(i.parent, msg, SB_THUMBPOSITION | ((new as u16 as usize) << 16), hwnd as isize);
    }
}

fn draw(dc: usize, i: &Info, pressed: i32) {
    let horz = i.style & UDS_HORZ != 0;
    let (w, h) = (i.cw, i.ch);
    let off = disabled(i);
    // zwei Knöpfe: oben/rechts = +1, unten/links = -1
    let halves = if horz { [(w / 2, 0, w, h, 1), (0, 0, w / 2, h, -1)] } else { [(0, 0, w, h / 2, 1), (0, h / 2, w, h, -1)] };
    g::fill(dc, 0, 0, w, h, FACE);
    for (l, t, r, b, dir) in halves {
        let face = if pressed == dir { FACE_PRESSED } else { FACE };
        g::round_rect(dc, l, t, r, b, 2.0, Some(face), Some(BORDER));
        let (cx, cy) = ((l + r) / 2, (t + b) / 2);
        let col = if off { TEXT_DISABLED } else { TEXT };
        let s = ((r - l).min(b - t) / 4).clamp(2, 4);
        match (horz, dir) {
            (false, 1) => {
                g::line(dc, cx - s, cy + s / 2, cx, cy - s / 2, 1, col);
                g::line(dc, cx, cy - s / 2, cx + s, cy + s / 2, 1, col);
            }
            (false, _) => {
                g::line(dc, cx - s, cy - s / 2, cx, cy + s / 2, 1, col);
                g::line(dc, cx, cy + s / 2, cx + s, cy - s / 2, 1, col);
            }
            (true, 1) => {
                g::line(dc, cx - s / 2, cy - s, cx + s / 2, cy, 1, col);
                g::line(dc, cx + s / 2, cy, cx - s / 2, cy + s, 1, col);
            }
            (true, _) => {
                g::line(dc, cx + s / 2, cy - s, cx - s / 2, cy, 1, col);
                g::line(dc, cx - s / 2, cy, cx + s / 2, cy + s, 1, col);
            }
        }
    }
}

pub extern "win64" fn updown_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if let Some(r) = common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(m) = UD.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        return r;
    }
    let Some(i) = info(hwnd) else { return 0 };
    match msg {
        WM_CREATE => {
            ud(hwnd, |_| ());
            if i.style & UDS_AUTOBUDDY != 0 {
                let b = previous_sibling(hwnd, i.parent);
                attach(hwnd, &i, b);
                if b != 0 {
                    update_buddy(hwnd, &i);
                }
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let p = ud(hwnd, |u| u.pressed);
            paint(hwnd, |dc, i| draw(dc, i, p));
            0
        }
        WM_LBUTTONDOWN => {
            if disabled(&i) {
                return 0;
            }
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            let dir = if i.style & UDS_HORZ != 0 {
                if x >= i.cw / 2 {
                    1
                } else {
                    -1
                }
            } else if y < i.ch / 2 {
                1
            } else {
                -1
            };
            ud(hwnd, |u| {
                u.pressed = dir;
                u.since = Some(std::time::Instant::now());
            });
            SetCapture(hwnd);
            invalidate(hwnd);
            do_step(hwnd, &i, dir);
            SetTimer(hwnd, REPEAT_TIMER, 400, 0);
            0
        }
        WM_TIMER if wp == REPEAT_TIMER => {
            let dir = ud(hwnd, |u| u.pressed);
            if dir == 0 {
                KillTimer(hwnd, REPEAT_TIMER);
            } else {
                SetTimer(hwnd, REPEAT_TIMER, 80, 0);
                do_step(hwnd, &i, dir);
            }
            0
        }
        WM_LBUTTONUP => {
            let was = ud(hwnd, |u| std::mem::replace(&mut u.pressed, 0));
            KillTimer(hwnd, REPEAT_TIMER);
            ReleaseCapture();
            invalidate(hwnd);
            if was != 0 && i.parent != 0 {
                let pos = ud(hwnd, |u| u.pos);
                let msg = if i.style & UDS_HORZ != 0 { WM_HSCROLL } else { WM_VSCROLL };
                send(i.parent, msg, SB_ENDSCROLL | ((pos as u16 as usize) << 16), hwnd as isize);
            }
            0
        }
        UDM_SETRANGE => {
            // LOWORD = Maximum (upper), HIWORD = Minimum (lower)
            ud(hwnd, |u| {
                u.upper = (lp & 0xFFFF) as i16 as i32;
                u.lower = ((lp >> 16) & 0xFFFF) as i16 as i32;
                u.pos = clamp(u, u.pos);
            });
            0
        }
        UDM_SETRANGE32 => {
            ud(hwnd, |u| {
                u.lower = wp as i32;
                u.upper = lp as i32;
                u.pos = clamp(u, u.pos);
            });
            0
        }
        UDM_GETRANGE => ud(hwnd, |u| ((u.upper as u16 as u32) | ((u.lower as u16 as u32) << 16)) as isize),
        UDM_GETRANGE32 => {
            let (lo, hi) = ud(hwnd, |u| (u.lower, u.upper));
            // SAFETY: Zeiger des Programms auf int (oder NULL)
            unsafe {
                if wp != 0 {
                    std::ptr::write_unaligned(wp as *mut i32, lo);
                }
                if lp != 0 {
                    std::ptr::write_unaligned(lp as *mut i32, hi);
                }
            }
            0
        }
        UDM_SETPOS | UDM_SETPOS32 => {
            let v = if msg == UDM_SETPOS { (lp & 0xFFFF) as i16 as i32 } else { lp as i32 };
            let old = ud(hwnd, |u| {
                let o = u.pos;
                u.pos = clamp(u, v);
                o
            });
            update_buddy(hwnd, &i);
            if msg == UDM_SETPOS {
                old as u16 as isize
            } else {
                old as isize
            }
        }
        UDM_GETPOS | UDM_GETPOS32 => {
            let ok = sync_from_buddy(hwnd, &i);
            let pos = ud(hwnd, |u| u.pos);
            if msg == UDM_GETPOS {
                // HIWORD ≠ 0 meldet einen Fehler (Text im Partner ist keine Zahl)
                ((pos as u16 as u32) | if ok { 0 } else { 1 << 16 }) as isize
            } else {
                if lp != 0 {
                    // SAFETY: BOOL* des Programms
                    unsafe { std::ptr::write_unaligned(lp as *mut i32, (!ok) as i32) };
                }
                pos as isize
            }
        }
        UDM_SETBUDDY => {
            let old = ud(hwnd, |u| u.buddy);
            attach(hwnd, &i, wp);
            old as isize
        }
        UDM_GETBUDDY => ud(hwnd, |u| u.buddy) as isize,
        UDM_SETBASE => {
            if wp != 10 && wp != 16 {
                return 0;
            }
            let old = ud(hwnd, |u| std::mem::replace(&mut u.base, wp as u32));
            update_buddy(hwnd, &i);
            old as isize
        }
        UDM_GETBASE => ud(hwnd, |u| u.base) as isize,
        UDM_SETACCEL => {
            if wp == 0 || lp == 0 {
                return 0;
            }
            // UDACCEL: nSec, nInc (je UINT)
            // SAFETY: Feld mit wp Einträgen des Programms
            let v: Vec<(u32, u32)> = (0..wp.min(64))
                .map(|k| unsafe {
                    (std::ptr::read_unaligned((lp as *const u32).add(2 * k)), std::ptr::read_unaligned((lp as *const u32).add(2 * k + 1)))
                })
                .collect();
            ud(hwnd, |u| u.accel = v);
            1
        }
        UDM_GETACCEL => {
            let a = ud(hwnd, |u| u.accel.clone());
            if lp != 0 {
                for (k, (s, n)) in a.iter().take(wp).enumerate() {
                    // SAFETY: Feld mit wp Einträgen des Programms
                    unsafe {
                        std::ptr::write_unaligned((lp as *mut u32).add(2 * k), *s);
                        std::ptr::write_unaligned((lp as *mut u32).add(2 * k + 1), *n);
                    }
                }
            }
            a.len() as isize
        }
        _ => def_window_proc(hwnd, msg, wp, lp, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zahlen_im_partner() {
        assert_eq!(format_pos(1234567, 10, true), "1.234.567");
        assert_eq!(format_pos(-1234, 10, true), "-1.234");
        assert_eq!(format_pos(1234, 10, false), "1234");
        assert_eq!(format_pos(255, 16, true), "0x00FF");
        assert_eq!(parse_pos("1.234", 10), Some(1234));
        assert_eq!(parse_pos("0x00FF", 16), Some(255));
        assert_eq!(parse_pos("abc", 10), None);
    }
}
