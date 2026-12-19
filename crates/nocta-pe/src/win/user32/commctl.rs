//! Fortschrittsbalken `msctls_progress32` aus comctl32 (W7). Die Listenansicht steht in
//! `listview.rs`, ihre Kopfzeile in `header.rs`.
//!
//! Quelle: Microsoft-Dokumentation (Progress Bar Messages). Gezeichnet wird im hellen Stil der
//! übrigen Steuerelemente.

use super::super::gdi32::api as g;
use super::controls::{disabled, info, invalidate, paint, Info, ACCENT, BORDER, FACE, TEXT_DISABLED};
use super::*;

pub const PROGRESS_ATOM: u16 = 0xC100;

const CLR_DEFAULT: u32 = 0xFF00_0000;

/// COLORREF (0x00BBGGRR) → 0xRRGGBB
fn rgb(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}
fn colorref(c: u32) -> u32 {
    rgb(c)
}

// ---- Fortschrittsbalken ----------------------------------------------------------------------

const PBS_VERTICAL: u32 = 0x04;
const PBS_MARQUEE: u32 = 0x08;
const MARQUEE_TIMER: usize = 0x4E50_4253; // eigene Kennung für die Animation

#[derive(Clone)]
struct Progress {
    min: i32,
    max: i32,
    pos: i32,
    step: i32,
    bar: Option<u32>,
    bk: Option<u32>,
    marquee: bool,
    phase: i32,
    state: u32,
}

impl Default for Progress {
    fn default() -> Self {
        Progress { min: 0, max: 100, pos: 0, step: 10, bar: None, bk: None, marquee: false, phase: 0, state: 1 }
    }
}

static PROGRESS: Mutex<Option<HashMap<usize, Progress>>> = Mutex::new(None);

fn progress<R>(hwnd: usize, f: impl FnOnce(&mut Progress) -> R) -> R {
    let mut m = PROGRESS.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

/// Anteil 0…1 des gefüllten Bereichs
fn fraction(p: &Progress) -> f64 {
    let span = (p.max as i64 - p.min as i64).max(1) as f64;
    ((p.pos as i64 - p.min as i64) as f64 / span).clamp(0.0, 1.0)
}

pub extern "win64" fn progress_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(m) = PROGRESS.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        return r;
    }
    let Some(i) = info(hwnd) else { return 0 };
    let set_pos = |p: &mut Progress, v: i32| {
        let old = p.pos;
        p.pos = v.clamp(p.min.min(p.max), p.max.max(p.min));
        old as isize
    };
    let r = match msg {
        WM_CREATE => {
            progress(hwnd, |p| p.marquee = i.style & PBS_MARQUEE != 0);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let p = progress(hwnd, |p| p.clone());
            paint(hwnd, |dc, i| draw_progress(dc, i, &p));
            return 0;
        }
        WM_TIMER if wp == MARQUEE_TIMER => {
            progress(hwnd, |p| p.phase = (p.phase + 4) % 1000);
            invalidate(hwnd);
            return 0;
        }
        0x0401 => {
            // PBM_SETRANGE: lParam = MAKELPARAM(min, max), Rückgabe alter Bereich
            progress(hwnd, |p| {
                let old = ((p.max as u16 as isize) << 16) | p.min as u16 as isize;
                p.min = (lp & 0xFFFF) as u16 as i32;
                p.max = ((lp >> 16) & 0xFFFF) as u16 as i32;
                p.pos = p.pos.clamp(p.min.min(p.max), p.max.max(p.min));
                old
            })
        }
        0x0402 => progress(hwnd, |p| set_pos(p, wp as i32)), // PBM_SETPOS
        0x0403 => progress(hwnd, |p| set_pos(p, p.pos.saturating_add(wp as i32))), // PBM_DELTAPOS
        0x0404 => progress(hwnd, |p| std::mem::replace(&mut p.step, wp as i32) as isize), // PBM_SETSTEP
        0x0405 => {
            // PBM_STEPIT: am Ende wieder von vorn (Windows-Verhalten)
            progress(hwnd, |p| {
                let old = p.pos;
                let mut n = p.pos.saturating_add(p.step);
                if n > p.max {
                    n = p.min + (n - p.max);
                }
                if n < p.min {
                    n = p.max - (p.min - n);
                }
                p.pos = n;
                old as isize
            })
        }
        0x0406 => {
            // PBM_SETRANGE32
            progress(hwnd, |p| {
                let old = ((p.max as u16 as isize) << 16) | p.min as u16 as isize;
                p.min = wp as i32;
                p.max = lp as i32;
                p.pos = p.pos.clamp(p.min.min(p.max), p.max.max(p.min));
                old
            })
        }
        0x0407 => {
            // PBM_GETRANGE: wParam TRUE = Minimum zurückgeben; lParam optional PBRANGE
            progress(hwnd, |p| {
                if lp != 0 {
                    // SAFETY: PBRANGE {iLow, iHigh} des Programms
                    unsafe { *(lp as *mut [i32; 2]) = [p.min, p.max] };
                }
                if wp != 0 {
                    p.min as isize
                } else {
                    p.max as isize
                }
            })
        }
        0x0408 => progress(hwnd, |p| p.pos as isize), // PBM_GETPOS
        0x0409 => progress(hwnd, |p| {
            // PBM_SETBARCOLOR
            let old = p.bar.map_or(CLR_DEFAULT, colorref);
            p.bar = (lp as u32 != CLR_DEFAULT).then(|| rgb(lp as u32));
            old as isize
        }),
        0x2001 => progress(hwnd, |p| {
            // PBM_SETBKCOLOR (= CCM_SETBKCOLOR)
            let old = p.bk.map_or(CLR_DEFAULT, colorref);
            p.bk = (lp as u32 != CLR_DEFAULT).then(|| rgb(lp as u32));
            old as isize
        }),
        0x040A => {
            // PBM_SETMARQUEE: wParam an/aus, lParam Intervall (0 = 30 ms)
            let on = wp != 0;
            progress(hwnd, |p| p.marquee = on && i.style & PBS_MARQUEE != 0);
            if on {
                SetTimer(hwnd, MARQUEE_TIMER, if lp == 0 { 30 } else { lp as u32 }, 0);
            } else {
                KillTimer(hwnd, MARQUEE_TIMER);
            }
            1
        }
        0x0410 => progress(hwnd, |p| std::mem::replace(&mut p.state, wp as u32) as isize), // PBM_SETSTATE
        0x0411 => progress(hwnd, |p| p.state as isize),                                    // PBM_GETSTATE
        0x040D => progress(hwnd, |p| p.step as isize),                                     // PBM_GETSTEP
        0x040E => progress(hwnd, |p| p.bk.map_or(CLR_DEFAULT, colorref) as isize),         // PBM_GETBKCOLOR
        0x040F => progress(hwnd, |p| p.bar.map_or(CLR_DEFAULT, colorref) as isize),        // PBM_GETBARCOLOR
        _ => return def_window_proc(hwnd, msg, wp, lp, super::controls::wide()),
    };
    invalidate(hwnd);
    r
}

fn draw_progress(dc: usize, i: &Info, p: &Progress) {
    let (w, h) = (i.cw, i.ch);
    g::fill(dc, 0, 0, w, h, p.bk.unwrap_or(FACE));
    let r = (h.min(w) as f32 / 2.0).min(4.0);
    g::round_rect(dc, 0, 0, w, h, r, None, Some(BORDER));
    // Farbe nach Zustand: normal (Akzent), Fehler (rot), angehalten (gelb)
    let color = match p.state {
        2 => 0xC42B1C,
        3 => 0xC29C00,
        _ => p.bar.unwrap_or(if disabled(i) { TEXT_DISABLED } else { ACCENT }),
    };
    let vertical = i.style & PBS_VERTICAL != 0;
    let (iw, ih) = (w - 4, h - 4);
    if iw <= 0 || ih <= 0 {
        return;
    }
    if p.marquee {
        // Unbestimmter Fortschritt: ein Segment wandert durch die Bahn
        let len = if vertical { ih } else { iw };
        let seg = (len / 4).max(8);
        let off = (p.phase as i64 * (len + seg) as i64 / 1000) as i32 - seg;
        let (a, b) = (off.max(0), (off + seg).min(len));
        if b > a {
            if vertical {
                g::round_rect(dc, 2, 2 + ih - b, 2 + iw, 2 + ih - a, r - 1.0, Some(color), None);
            } else {
                g::round_rect(dc, 2 + a, 2, 2 + b, 2 + ih, r - 1.0, Some(color), None);
            }
        }
        return;
    }
    let f = fraction(p);
    if vertical {
        let fill = (ih as f64 * f).round() as i32;
        if fill > 0 {
            g::round_rect(dc, 2, 2 + ih - fill, 2 + iw, 2 + ih, r - 1.0, Some(color), None);
        }
    } else {
        let fill = (iw as f64 * f).round() as i32;
        if fill > 0 {
            g::round_rect(dc, 2, 2, 2 + fill, 2 + ih, r - 1.0, Some(color), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_fraction() {
        let p = Progress { min: 0, max: 30000, pos: 15000, ..Default::default() };
        assert!((fraction(&p) - 0.5).abs() < 1e-9);
        let p = Progress { min: 10, max: 10, pos: 10, ..Default::default() };
        assert_eq!(fraction(&p), 0.0);
    }
}
