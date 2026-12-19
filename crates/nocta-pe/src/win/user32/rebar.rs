//! Leistenträger `ReBarWindow32` (comctl32).
//!
//! Quellen: Microsoft-Dokumentation „Rebar Control Reference“ (RB_*, REBARBANDINFO,
//! RBBIM_*, RBBS_*, RBN_HEIGHTCHANGE, CCS_*).
//! Umgesetzt: Bänder einfügen/ändern/abfragen/löschen/verschieben/zeigen (A/W), Zeilen (RBBS_BREAK),
//! Größen (cx, Mindest-/Idealgröße der Kindfenster, feste Bänder), Griff, Kopftext, Farben,
//! Kindfenster werden in ihr Band gelegt, RB_GETRECT/RB_HITTEST/RB_GETBARHEIGHT/RB_GETROWHEIGHT,
//! RB_MAXIMIZEBAND/RB_MINIMIZEBAND, RB_SIZETORECT, RBN_HEIGHTCHANGE, Ausrichtung am Elternfenster.
//! Nicht umgesetzt: Bänder mit der Maus ziehen (RB_BEGINDRAG …, Griffe sind nur gezeichnet),
//! Chevrons (Überlaufpfeile), Hintergrundbitmaps (hbmBack wird gespeichert, nicht gezeichnet),
//! senkrechte Leisten (CCS_VERT).

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_SINGLELINE, DT_VCENTER};
use super::controls::{info, invalidate, paint, Info, BORDER, TEXT};
use super::*;

pub const REBAR_ATOM: u16 = 0xC107;

const WM_NOTIFY: u32 = 0x004E;
const CCS_NORESIZE: u32 = 0x0004;
const CCS_NOPARENTALIGN: u32 = 0x0008;
const CCS_NODIVIDER: u32 = 0x0040;
const CCS_VERT: u32 = 0x0080;
const RBS_BANDBORDERS: u32 = 0x0400;

const RBBIM_STYLE: u32 = 0x1;
const RBBIM_COLORS: u32 = 0x2;
const RBBIM_TEXT: u32 = 0x4;
const RBBIM_IMAGE: u32 = 0x8;
const RBBIM_CHILD: u32 = 0x10;
const RBBIM_CHILDSIZE: u32 = 0x20;
const RBBIM_SIZE: u32 = 0x40;
const RBBIM_BACKGROUND: u32 = 0x80;
const RBBIM_ID: u32 = 0x100;
const RBBIM_IDEALSIZE: u32 = 0x200;
const RBBIM_LPARAM: u32 = 0x400;
const RBBIM_HEADERSIZE: u32 = 0x800;

const RBBS_BREAK: u32 = 0x1;
const RBBS_FIXEDSIZE: u32 = 0x2;
const RBBS_HIDDEN: u32 = 0x8;
const RBBS_VARIABLEHEIGHT: u32 = 0x40;
const RBBS_NOGRIPPER: u32 = 0x100;
const RBBS_HIDETITLE: u32 = 0x400;

const RBN_HEIGHTCHANGE: i32 = -831;
const GRIPPER_W: i32 = 10;

#[derive(Clone, Default)]
struct Band {
    style: u32,
    fore: u32,
    back: u32,
    text: String,
    image: i32,
    child: usize,
    cx_min: i32,
    cy_min: i32,
    cx: i32,
    bmp: usize,
    id: u32,
    cy_child: i32,
    cy_max: i32,
    cy_integral: i32,
    cx_ideal: i32,
    param: isize,
    cx_header: i32,
}

#[derive(Clone, Default)]
struct Rebar {
    bands: Vec<Band>,
    bk: Option<u32>,
    text_color: Option<u32>,
    tooltips: usize,
    notify: usize,
    ex_style: u32,
    height: i32,
}

static BARS: Mutex<Option<HashMap<usize, Rebar>>> = Mutex::new(None);

fn rb<R>(hwnd: usize, f: impl FnOnce(&mut Rebar) -> R) -> R {
    let mut g = BARS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

/// Versätze in REBARBANDINFO (Programmform): (lpText, cch, iImage, hwndChild, cxMinChild,
/// cyMinChild, cx, hbmBack, wID, cyChild, cyMaxChild, cyIntegral, cxIdeal, lParam, cxHeader)
fn off() -> [usize; 15] {
    if crate::wow::active() {
        [20, 24, 28, 32, 36, 40, 44, 48, 52, 56, 60, 64, 68, 72, 76]
    } else {
        [24, 32, 36, 40, 48, 52, 56, 64, 72, 76, 80, 84, 88, 96, 104]
    }
}

fn header_w(b: &Band, hwnd: usize) -> i32 {
    if b.cx_header > 0 {
        return b.cx_header;
    }
    let grip = if b.style & (RBBS_NOGRIPPER | RBBS_FIXEDSIZE) != 0 { 2 } else { GRIPPER_W };
    let text = if b.text.is_empty() || b.style & RBBS_HIDETITLE != 0 {
        0
    } else {
        let dc = g::memory_dc();
        g::select(dc, super::controls::font_of(hwnd));
        let w = g::text_size(dc, &b.text.replace('&', "")).0 + 8;
        g::delete_dc(dc);
        w
    };
    grip + text
}

/// Lage der Bänder: (Bandrechteck, Rechteck des Kindfensters)
type BandRect = ((i32, i32, i32, i32), (i32, i32, i32, i32));
fn layout(hwnd: usize, r: &Rebar, width: i32) -> (Vec<Option<BandRect>>, i32) {
    let bands: Vec<(usize, &Band)> = r.bands.iter().enumerate().filter(|(_, b)| b.style & RBBS_HIDDEN == 0).collect();
    // Zeilen bilden
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for (k, b) in &bands {
        if rows.is_empty() || b.style & RBBS_BREAK != 0 {
            rows.push(Vec::new());
        }
        rows.last_mut().unwrap().push(*k);
    }
    let mut out = vec![None; r.bands.len()];
    let mut y = 0;
    let sep = if r.bands.is_empty() { 0 } else { 2 };
    for row in rows {
        let h = row
            .iter()
            .map(|&k| {
                let b = &r.bands[k];
                let ch = if b.style & RBBS_VARIABLEHEIGHT != 0 && b.cy_child > 0 { b.cy_child } else { b.cy_min };
                ch.max(1) + 4
            })
            .max()
            .unwrap_or(0);
        let mut x = 0;
        for (n, &k) in row.iter().enumerate() {
            let b = &r.bands[k];
            let hw = header_w(b, hwnd);
            let want = if b.cx > 0 { b.cx } else { hw + b.cx_ideal.max(b.cx_min) };
            let w = if n + 1 == row.len() { (width - x).max(hw + b.cx_min) } else { want.max(hw + b.cx_min) };
            let band = (x, y, x + w, y + h);
            let child = (x + hw, y + 2, x + w - 2, y + h - 2);
            out[k] = Some((band, child));
            x += w + if n + 1 < row.len() { sep } else { 0 };
        }
        y += h + sep;
    }
    (out, (y - sep).max(0))
}

fn notify_target(hwnd: usize, i: &Info) -> usize {
    let n = rb(hwnd, |r| r.notify);
    if n != 0 {
        n
    } else {
        i.parent
    }
}

/// Kindfenster in ihre Bänder legen, Höhe anpassen und bei Änderung RBN_HEIGHTCHANGE senden
fn relayout(hwnd: usize) {
    let Some(i) = info(hwnd) else { return };
    let r = rb(hwnd, |r| r.clone());
    let (rects, h) = layout(hwnd, &r, i.cw);
    for (b, rc) in r.bands.iter().zip(&rects) {
        if b.child == 0 {
            continue;
        }
        match rc {
            Some((_, (l, t, rr, bb))) => {
                // Kindfenster: Höhe aus cyMinChild, senkrecht mittig
                let ch = if b.style & RBBS_VARIABLEHEIGHT != 0 && b.cy_child > 0 { b.cy_child } else { b.cy_min.max(1) };
                let ch = ch.min(bb - t);
                let ty = t + (bb - t - ch) / 2;
                SetWindowPos(b.child, 0, *l, ty, (rr - l).max(0), ch, 0x0004 | 0x0010 | 0x0040);
                // SWP_SHOWWINDOW
            }
            None => {
                ShowWindow(b.child, 0);
            }
        }
    }
    let total = h + if i.style & CCS_NODIVIDER != 0 { 0 } else { 2 };
    let changed = rb(hwnd, |r| std::mem::replace(&mut r.height, total) != total);
    if i.style & (CCS_NORESIZE | CCS_VERT) == 0 && i.parent != 0 {
        if i.style & CCS_NOPARENTALIGN != 0 {
            if i.ch != total {
                SetWindowPos(hwnd, 0, 0, 0, i.cw, total, 0x0002 | 0x0004 | 0x0010);
            }
        } else if let Some(pw) = ui(|u| u.wnds.get(&i.parent).map(|p| p.cw)) {
            if i.cw != pw || i.ch != total {
                SetWindowPos(hwnd, 0, 0, 0, pw, total, 0x0004 | 0x0010);
            }
        }
    }
    if changed {
        let target = notify_target(hwnd, &i);
        if target != 0 {
            let mut nm = [0u8; 24];
            nm[0..8].copy_from_slice(&hwnd.to_le_bytes());
            nm[8..16].copy_from_slice(&i.id.to_le_bytes());
            nm[16..20].copy_from_slice(&RBN_HEIGHTCHANGE.to_le_bytes());
            send(target, WM_NOTIFY, i.id, nm.as_ptr() as isize);
        }
    }
    invalidate(hwnd);
}

unsafe fn apply(b: &mut Band, p: *const u8, wide: bool) {
    let o = off();
    let cb = (p as *const u32).read_unaligned() as usize;
    let mask = (p.add(4) as *const u32).read_unaligned();
    let rd = |k: usize| if o[k] + 4 <= cb { (p.add(o[k]) as *const i32).read_unaligned() } else { 0 };
    let rp = |k: usize| if o[k] + crate::wow::ptr_size() <= cb { crate::wow::get_ptr(p.add(o[k])) } else { 0 };
    if mask & RBBIM_STYLE != 0 {
        b.style = (p.add(8) as *const u32).read_unaligned();
    }
    if mask & RBBIM_COLORS != 0 {
        b.fore = (p.add(12) as *const u32).read_unaligned();
        b.back = (p.add(16) as *const u32).read_unaligned();
    }
    if mask & RBBIM_TEXT != 0 {
        let t = rp(0);
        b.text = if t == 0 {
            String::new()
        } else if wide {
            super::super::fs::str_w(t as *const u16).unwrap_or_default()
        } else {
            super::super::fs::str_a(t as *const u8).unwrap_or_default()
        };
    }
    if mask & RBBIM_IMAGE != 0 {
        b.image = rd(2);
    }
    if mask & RBBIM_CHILD != 0 {
        b.child = rp(3);
    }
    if mask & RBBIM_CHILDSIZE != 0 {
        b.cx_min = rd(4);
        b.cy_min = rd(5);
        b.cy_child = rd(9);
        b.cy_max = rd(10);
        b.cy_integral = rd(11);
    }
    if mask & RBBIM_SIZE != 0 {
        b.cx = rd(6);
    }
    if mask & RBBIM_BACKGROUND != 0 {
        b.bmp = rp(7);
    }
    if mask & RBBIM_ID != 0 {
        b.id = rd(8) as u32;
    }
    if mask & RBBIM_IDEALSIZE != 0 {
        b.cx_ideal = rd(12);
    }
    if mask & RBBIM_LPARAM != 0 {
        b.param = rp(13) as isize;
    }
    if mask & RBBIM_HEADERSIZE != 0 {
        b.cx_header = rd(14);
    }
}

unsafe fn read_out(b: &Band, p: *mut u8, wide: bool) {
    let o = off();
    let cb = (p as *const u32).read_unaligned() as usize;
    let mask = (p.add(4) as *const u32).read_unaligned();
    let wr = |k: usize, v: i32| {
        if o[k] + 4 <= cb {
            (p.add(o[k]) as *mut i32).write_unaligned(v)
        }
    };
    let wp = |k: usize, v: usize| {
        if o[k] + crate::wow::ptr_size() <= cb {
            crate::wow::put_ptr(p.add(o[k]), v)
        }
    };
    if mask & RBBIM_STYLE != 0 {
        (p.add(8) as *mut u32).write_unaligned(b.style);
    }
    if mask & RBBIM_COLORS != 0 {
        (p.add(12) as *mut u32).write_unaligned(b.fore);
        (p.add(16) as *mut u32).write_unaligned(b.back);
    }
    if mask & RBBIM_TEXT != 0 {
        let buf = crate::wow::get_ptr(p.add(o[0]));
        let cch = (p.add(o[1]) as *const i32).read_unaligned();
        if buf != 0 && cch > 0 {
            if wide {
                let w: Vec<u16> = b.text.encode_utf16().take(cch as usize - 1).collect();
                std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
                *(buf as *mut u16).add(w.len()) = 0;
            } else {
                let s = &b.text.as_bytes()[..b.text.len().min(cch as usize - 1)];
                std::ptr::copy_nonoverlapping(s.as_ptr(), buf as *mut u8, s.len());
                *(buf as *mut u8).add(s.len()) = 0;
            }
        }
    }
    if mask & RBBIM_IMAGE != 0 {
        wr(2, b.image);
    }
    if mask & RBBIM_CHILD != 0 {
        wp(3, b.child);
    }
    if mask & RBBIM_CHILDSIZE != 0 {
        wr(4, b.cx_min);
        wr(5, b.cy_min);
        wr(9, b.cy_child);
        wr(10, b.cy_max);
        wr(11, b.cy_integral);
    }
    if mask & RBBIM_SIZE != 0 {
        wr(6, b.cx);
    }
    if mask & RBBIM_BACKGROUND != 0 {
        wp(7, b.bmp);
    }
    if mask & RBBIM_ID != 0 {
        wr(8, b.id as i32);
    }
    if mask & RBBIM_IDEALSIZE != 0 {
        wr(12, b.cx_ideal);
    }
    if mask & RBBIM_LPARAM != 0 {
        wp(13, b.param as usize);
    }
    if mask & RBBIM_HEADERSIZE != 0 {
        wr(14, b.cx_header);
    }
}

pub extern "win64" fn rebar_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        if i.style & CCS_VERT != 0 {
            eprintln!("nocta-pe: ReBarWindow32: senkrechte Leiste (CCS_VERT) wird waagerecht angeordnet");
        }
        rb(hwnd, |_| ());
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(m) = BARS.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        return r;
    }
    // SAFETY: Zeiger-lParams der RB_*-Nachrichten zeigen laut Doku auf die genannten Strukturen
    unsafe {
        match msg {
            WM_ERASEBKGND => 1,
            WM_SIZE => {
                relayout(hwnd);
                0
            }
            WM_PAINT => {
                let r = rb(hwnd, |r| r.clone());
                paint(hwnd, |dc, i| draw(hwnd, dc, i, &r));
                0
            }
            // Mausnachrichten auf dem Leistenträger selbst (z. B. in Lücken): Elternfenster
            // bekommt Befehle der Kindfenster direkt; WM_COMMAND/WM_NOTIFY der Kinder weiterreichen
            WM_COMMAND | WM_NOTIFY => {
                let t = notify_target(hwnd, &i);
                if t != 0 {
                    send(t, msg, wp, lp)
                } else {
                    0
                }
            }
            0x0401 | 0x040A => {
                // RB_INSERTBANDA/W(index, REBARBANDINFO*)
                if lp == 0 {
                    return 0;
                }
                let mut b = Band { image: -1, ..Default::default() };
                apply(&mut b, lp as *const u8, msg == 0x040A);
                if b.child != 0 {
                    // Kindfenster gehört jetzt zum Leistenträger
                    super::wndmisc::SetParent(b.child, hwnd);
                }
                rb(hwnd, |r| {
                    let at = if (wp as i32) < 0 { r.bands.len() } else { wp.min(r.bands.len()) };
                    r.bands.insert(at, b);
                });
                relayout(hwnd);
                1
            }
            0x0402 => {
                // RB_DELETEBAND
                let child = rb(hwnd, |r| (wp < r.bands.len()).then(|| r.bands.remove(wp).child));
                let Some(child) = child else { return 0 };
                if child != 0 {
                    ShowWindow(child, 0);
                }
                relayout(hwnd);
                1
            }
            0x0403 => {
                // RB_GETBARINFO(REBARINFO*): keine Bildliste
                if lp != 0 && (lp as *const u32).add(1).read_unaligned() & 1 != 0 {
                    crate::wow::put_ptr((lp as *mut u8).add(8), 0);
                }
                1
            }
            0x0404 => 1, // RB_SETBARINFO: Bildlisten werden nicht gezeichnet
            0x0406 | 0x040B => {
                // RB_SETBANDINFOA/W
                if lp == 0 {
                    return 0;
                }
                let old_child = rb(hwnd, |r| r.bands.get(wp).map(|b| b.child));
                let Some(old_child) = old_child else { return 0 };
                let new_child = rb(hwnd, |r| {
                    let b = &mut r.bands[wp];
                    apply(b, lp as *const u8, msg == 0x040B);
                    b.child
                });
                if new_child != old_child && new_child != 0 {
                    super::wndmisc::SetParent(new_child, hwnd);
                }
                relayout(hwnd);
                1
            }
            0x0407 => rb(hwnd, |r| std::mem::replace(&mut r.notify, wp)) as isize, // RB_SETPARENT
            0x0408 => {
                // RB_HITTEST(RBHITTESTINFO*): pt, flags, iBand
                if lp == 0 {
                    return -1;
                }
                let p = lp as *mut i32;
                let (x, y) = (p.read_unaligned(), p.add(1).read_unaligned());
                let r = rb(hwnd, |r| r.clone());
                let (rects, _) = layout(hwnd, &r, i.cw);
                let hit = rects.iter().enumerate().find_map(|(k, rc)| {
                    let ((a, b, c, d), _) = (*rc)?;
                    (x >= a && x < c && y >= b && y < d).then(|| (k, x < a + header_w(&r.bands[k], hwnd)))
                });
                match hit {
                    Some((k, on_header)) => {
                        p.add(2).write_unaligned(if on_header { 4 } else { 2 }); // RBHT_GRABBER / RBHT_CLIENT
                        p.add(3).write_unaligned(k as i32);
                        k as isize
                    }
                    None => {
                        p.add(2).write_unaligned(1); // RBHT_NOWHERE
                        p.add(3).write_unaligned(-1);
                        -1
                    }
                }
            }
            0x0409 => {
                // RB_GETRECT(index, RECT*)
                let r = rb(hwnd, |r| r.clone());
                let (rects, _) = layout(hwnd, &r, i.cw);
                let Some(Some(((a, b, c, d), _))) = rects.get(wp) else { return 0 };
                if lp != 0 {
                    std::ptr::copy_nonoverlapping([*a, *b, *c, *d].as_ptr(), lp as *mut i32, 4);
                }
                1
            }
            0x040C => rb(hwnd, |r| r.bands.len()) as isize, // RB_GETBANDCOUNT
            0x040D => {
                // RB_GETROWCOUNT
                rb(hwnd, |r| {
                    let vis: Vec<&Band> = r.bands.iter().filter(|b| b.style & RBBS_HIDDEN == 0).collect();
                    if vis.is_empty() {
                        0
                    } else {
                        1 + vis.iter().skip(1).filter(|b| b.style & RBBS_BREAK != 0).count() as isize
                    }
                })
            }
            0x040E => {
                // RB_GETROWHEIGHT(index)
                let r = rb(hwnd, |r| r.clone());
                let (rects, _) = layout(hwnd, &r, i.cw);
                rects.get(wp).and_then(|x| *x).map_or(0, |((_, b, _, d), _)| (d - b) as isize)
            }
            0x0410 => rb(hwnd, |r| r.bands.iter().position(|b| b.id as usize == wp).map_or(-1, |k| k as isize)), // RB_IDTOINDEX
            0x0411 => rb(hwnd, |r| r.tooltips) as isize,                                                         // RB_GETTOOLTIPS
            0x0412 => {
                rb(hwnd, |r| r.tooltips = wp); // RB_SETTOOLTIPS
                0
            }
            0x0413 | 0x2001 => {
                // RB_SETBKCOLOR: Rückgabe alte Farbe
                let old = rb(hwnd, |r| std::mem::replace(&mut r.bk, (lp as u32 != 0xFF00_0000).then_some(lp as u32)));
                invalidate(hwnd);
                old.unwrap_or(0xFF00_0000) as isize
            }
            0x0414 => rb(hwnd, |r| r.bk.unwrap_or(0xFF00_0000)) as isize, // RB_GETBKCOLOR
            0x0415 => rb(hwnd, |r| std::mem::replace(&mut r.text_color, Some(lp as u32)).unwrap_or(0)) as isize, // RB_SETTEXTCOLOR
            0x0416 => rb(hwnd, |r| r.text_color.unwrap_or(0)) as isize,   // RB_GETTEXTCOLOR
            0x0417 => {
                // RB_SIZETORECT: Bänder an die Breite anpassen
                relayout(hwnd);
                1
            }
            0x0418..=0x041A => 0,                      // RB_BEGINDRAG/ENDDRAG/DRAGMOVE: Ziehen nicht unterstützt
            0x041B => rb(hwnd, |r| r.height) as isize, // RB_GETBARHEIGHT
            0x041C | 0x041D => {
                // RB_GETBANDINFOW/A
                let Some(b) = rb(hwnd, |r| r.bands.get(wp).cloned()) else { return 0 };
                if lp != 0 {
                    read_out(&b, lp as *mut u8, msg == 0x041C);
                }
                1
            }
            0x041E | 0x041F => {
                // RB_MINIMIZEBAND / RB_MAXIMIZEBAND(index, fIdeal)
                let ok = rb(hwnd, |r| {
                    let Some(b) = r.bands.get_mut(wp) else { return false };
                    b.cx = if msg == 0x041E {
                        0
                    } else if lp != 0 && b.cx_ideal > 0 {
                        b.cx_ideal
                    } else {
                        i.cw
                    };
                    true
                });
                relayout(hwnd);
                ok as isize
            }
            0x0422 => {
                // RB_GETBANDBORDERS(index, RECT*)
                let Some(b) = rb(hwnd, |r| r.bands.get(wp).cloned()) else { return 0 };
                if lp != 0 {
                    std::ptr::copy_nonoverlapping([header_w(&b, hwnd), 2, 2, 2].as_ptr(), lp as *mut i32, 4);
                }
                1
            }
            0x0423 => {
                // RB_SHOWBAND(index, fShow)
                let ok = rb(hwnd, |r| {
                    let Some(b) = r.bands.get_mut(wp) else { return false };
                    if lp != 0 {
                        b.style &= !RBBS_HIDDEN;
                    } else {
                        b.style |= RBBS_HIDDEN;
                    }
                    true
                });
                relayout(hwnd);
                ok as isize
            }
            0x0425 | 0x0426 => 0, // RB_SET/GETPALETTE
            0x0427 => {
                // RB_MOVEBAND(from, to)
                let ok = rb(hwnd, |r| {
                    let to = lp as usize;
                    if wp < r.bands.len() && to < r.bands.len() {
                        let b = r.bands.remove(wp);
                        r.bands.insert(to, b);
                        true
                    } else {
                        false
                    }
                });
                relayout(hwnd);
                ok as isize
            }
            0x0428 => {
                // RB_GETBANDMARGINS(0, MARGINS*)
                if lp != 0 {
                    std::ptr::copy_nonoverlapping([0i32, 2, 2, 2].as_ptr(), lp as *mut i32, 4);
                }
                0
            }
            0x0429 => rb(hwnd, |r| {
                // RB_SETEXTENDEDSTYLE(mask, style): Rückgabe alter Stil
                let new = (r.ex_style & !(wp as u32)) | (lp as u32 & wp as u32);
                std::mem::replace(&mut r.ex_style, new)
            }) as isize,
            0x042A => rb(hwnd, |r| r.ex_style) as isize, // RB_GETEXTENDEDSTYLE
            0x042B => 0,                                 // RB_PUSHCHEVRON: keine Chevrons
            0x042C => {
                // RB_SETBANDWIDTH(index, cx)
                let ok = rb(hwnd, |r| r.bands.get_mut(wp).map(|b| b.cx = lp as i32).is_some());
                relayout(hwnd);
                ok as isize
            }
            0x2005 | 0x2006 => 1, // CCM_SET/GETUNICODEFORMAT
            0x2007 | 0x2008 => 6, // CCM_SET/GETVERSION
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn colorref(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

fn draw(hwnd: usize, dc: usize, i: &Info, r: &Rebar) {
    let bg = r.bk.map_or_else(|| g::sys_px(15), colorref);
    g::fill(dc, 0, 0, i.cw, i.ch, bg);
    let (rects, _) = layout(hwnd, r, i.cw);
    for (b, rc) in r.bands.iter().zip(&rects) {
        let Some(((a, t, c, d), _)) = rc else { continue };
        if i.style & RBS_BANDBORDERS != 0 {
            g::line(dc, *c, *t + 2, *c, *d - 2, 1, BORDER);
            g::line(dc, *a, *d, *c, *d, 1, BORDER);
        }
        if b.style & (RBBS_NOGRIPPER | RBBS_FIXEDSIZE) == 0 {
            // Griff: zwei Punktreihen
            for y in (*t + 4..*d - 4).step_by(4) {
                g::fill(dc, a + 3, y, a + 5, y + 2, BORDER);
                g::fill(dc, a + 6, y + 2, a + 8, y + 4, BORDER);
            }
        }
        if !b.text.is_empty() && b.style & RBBS_HIDETITLE == 0 {
            let x0 = a + if b.style & (RBBS_NOGRIPPER | RBBS_FIXEDSIZE) != 0 { 2 } else { GRIPPER_W };
            g::text_color(dc, r.text_color.map_or(TEXT, colorref));
            g::text(dc, &b.text, x0 + 2, *t, a + header_w(b, hwnd), *d, DT_SINGLELINE | DT_VCENTER);
        }
    }
    if i.style & CCS_NODIVIDER == 0 {
        g::line(dc, 0, 0, i.cw, 0, 1, BORDER);
    }
}
