//! Allgemeine Steuerelemente aus comctl32 (W7): Fortschrittsbalken (`msctls_progress32`) und
//! Listenansicht (`SysListView32`, Berichtsansicht).
//!
//! Quellen: Microsoft-Dokumentation (Progress Bar Messages, List-View Messages, LVITEM,
//! LVCOLUMN, NMLISTVIEW). Gezeichnet wird im hellen Stil der übrigen Steuerelemente.
//! Nicht umgesetzt (klare Meldung statt Attrappe): Bildlisten/Symbole in der Listenansicht,
//! Gruppen, Kacheln, Bearbeiten von Beschriftungen, Sortieren per Klick auf die Kopfzeile,
//! LPSTR_TEXTCALLBACK. Die Ansichten Symbol/Liste werden einspaltig gezeichnet (KI-PE-013).

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_SINGLELINE, DT_VCENTER};
use super::controls::{disabled, info, invalidate, paint, Info, ACCENT, BORDER, FACE, TEXT, TEXT_DISABLED};
use super::*;

pub const PROGRESS_ATOM: u16 = 0xC100;
pub const LISTVIEW_ATOM: u16 = 0xC101;

const WM_NOTIFY: u32 = 0x004E;
const WM_GETDLGCODE: u32 = 0x0087;
const WM_VSCROLL: u32 = 0x0115;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const CLR_NONE: u32 = 0xFFFF_FFFF;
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

// ---- Listenansicht (SysListView32) -------------------------------------------------------------

const LVS_TYPEMASK: u32 = 0x3;
const LVS_REPORT: u32 = 0x1;
const LVS_SINGLESEL: u32 = 0x4;
const LVS_SHOWSELALWAYS: u32 = 0x8;
const LVS_OWNERDATA: u32 = 0x1000;
const LVS_NOCOLUMNHEADER: u32 = 0x4000;
const LVS_OWNERDRAWFIXED: u32 = 0x400;

const LVIF_TEXT: u32 = 0x1;
const LVIF_IMAGE: u32 = 0x2;
const LVIF_PARAM: u32 = 0x4;
const LVIF_STATE: u32 = 0x8;
const LVIS_FOCUSED: u32 = 0x1;
const LVIS_SELECTED: u32 = 0x2;
const LVCF_WIDTH: u32 = 0x2;
const LVCF_TEXT: u32 = 0x4;
const LVNI_FOCUSED: u32 = 0x1;
const LVNI_SELECTED: u32 = 0x2;
const LVS_EX_FULLROWSELECT: u32 = 0x20;
const LVS_EX_GRIDLINES: u32 = 0x1;

const NM_CLICK: i32 = -2;
const NM_DBLCLK: i32 = -3;
const NM_RCLICK: i32 = -5;
const LVN_ITEMCHANGED: i32 = -101;

#[derive(Clone, Default)]
struct Row {
    texts: Vec<String>,
    param: isize,
    state: u32,
}

#[derive(Clone, Default)]
struct ListView {
    columns: Vec<(String, i32)>,
    rows: Vec<Row>,
    top: usize,
    ex_style: u32,
    bk: Option<u32>,
    text: Option<u32>,
    text_bk: Option<u32>,
    anchor: usize,
}

static LISTVIEWS: Mutex<Option<HashMap<usize, ListView>>> = Mutex::new(None);

fn lv<R>(hwnd: usize, f: impl FnOnce(&mut ListView) -> R) -> R {
    let mut m = LISTVIEWS.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

fn row_height(hwnd: usize) -> i32 {
    let dc = g::memory_dc();
    g::select(dc, super::controls::font_of(hwnd));
    let h = g::text_size(dc, "Ag").1;
    g::delete_dc(dc);
    h + 6
}

fn header_h(i: &Info, rh: i32) -> i32 {
    if i.style & LVS_TYPEMASK == LVS_REPORT && i.style & LVS_NOCOLUMNHEADER == 0 {
        rh + 2
    } else {
        0
    }
}

fn per_page(i: &Info, rh: i32) -> usize {
    ((i.ch - header_h(i, rh)) / rh).max(1) as usize
}

/// LVITEM (x64): mask@0, iItem@4, iSubItem@8, state@12, stateMask@16, pszText@24,
/// cchTextMax@32, iImage@36, lParam@40.
struct LvItem {
    mask: u32,
    item: i32,
    sub: i32,
    state: u32,
    state_mask: u32,
    text: usize,
    text_max: i32,
    param: isize,
}

unsafe fn read_item(p: isize) -> Option<LvItem> {
    if p == 0 {
        return None;
    }
    let b = p as *const u8;
    Some(LvItem {
        mask: (b as *const u32).read_unaligned(),
        item: (b.add(4) as *const i32).read_unaligned(),
        sub: (b.add(8) as *const i32).read_unaligned(),
        state: (b.add(12) as *const u32).read_unaligned(),
        state_mask: (b.add(16) as *const u32).read_unaligned(),
        text: (b.add(24) as *const usize).read_unaligned(),
        text_max: (b.add(32) as *const i32).read_unaligned(),
        param: (b.add(40) as *const isize).read_unaligned(),
    })
}

unsafe fn text_in(p: usize, wide: bool) -> Option<String> {
    if p == usize::MAX {
        eprintln!("nocta-pe: SysListView32: LPSTR_TEXTCALLBACK wird nicht unterstützt (KI-PE-013)");
        return None;
    }
    if p == 0 {
        return Some(String::new());
    }
    Some(if wide { super::super::fs::str_w(p as *const u16) } else { super::super::fs::str_a(p as *const u8) }.unwrap_or_default())
}

/// Text in einen Programm-Puffer (cch Zeichen inkl. NUL), gekürzt; Rückgabe: geschriebene Zeichen.
unsafe fn text_out(s: &str, buf: usize, cch: i32, wide: bool) -> isize {
    if buf == 0 || cch <= 0 {
        return 0;
    }
    if wide {
        let w: Vec<u16> = s.encode_utf16().take(cch as usize - 1).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
        *(buf as *mut u16).add(w.len()) = 0;
        w.len() as isize
    } else {
        let b = &s.as_bytes()[..s.len().min(cch as usize - 1)];
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, b.len());
        *(buf as *mut u8).add(b.len()) = 0;
        b.len() as isize
    }
}

fn set_cell(row: &mut Row, sub: usize, t: String) {
    if row.texts.len() <= sub {
        row.texts.resize(sub + 1, String::new());
    }
    row.texts[sub] = t;
}

/// WM_NOTIFY ans Elternfenster: NMLISTVIEW bzw. NMITEMACTIVATE (gleicher Anfang).
fn notify_lv(hwnd: usize, i: &Info, code: i32, item: i32, new_state: u32, old_state: u32, changed: u32, pt: (i32, i32)) -> isize {
    if i.parent == 0 {
        return 0;
    }
    let param = if item >= 0 { lv(hwnd, |l| l.rows.get(item as usize).map_or(0, |r| r.param)) } else { 0 };
    let mut nm = [0u8; 72];
    nm[0..8].copy_from_slice(&hwnd.to_le_bytes());
    nm[8..16].copy_from_slice(&i.id.to_le_bytes());
    nm[16..20].copy_from_slice(&code.to_le_bytes());
    nm[24..28].copy_from_slice(&item.to_le_bytes());
    nm[32..36].copy_from_slice(&new_state.to_le_bytes());
    nm[36..40].copy_from_slice(&old_state.to_le_bytes());
    nm[40..44].copy_from_slice(&changed.to_le_bytes());
    nm[44..48].copy_from_slice(&pt.0.to_le_bytes());
    nm[48..52].copy_from_slice(&pt.1.to_le_bytes());
    nm[56..64].copy_from_slice(&param.to_le_bytes());
    send(i.parent, WM_NOTIFY, i.id, nm.as_ptr() as isize)
}

/// Zustand eines Elements ändern und LVN_ITEMCHANGED senden, falls sich etwas ändert.
fn change_state(hwnd: usize, i: &Info, item: usize, state: u32, mask: u32) {
    let old = lv(hwnd, |l| {
        let r = l.rows.get_mut(item)?;
        let old = r.state;
        r.state = (r.state & !mask) | (state & mask);
        (old != r.state).then_some((old, r.state))
    });
    if let Some((old, new)) = old {
        notify_lv(hwnd, i, LVN_ITEMCHANGED, item as i32, new, old, LVIF_STATE, (0, 0));
    }
}

/// Auswahl auf genau ein Element setzen (mit Fokus).
fn select_only(hwnd: usize, i: &Info, item: usize) {
    let n = lv(hwnd, |l| l.rows.len());
    for k in 0..n {
        if k != item {
            change_state(hwnd, i, k, 0, LVIS_SELECTED | LVIS_FOCUSED);
        }
    }
    change_state(hwnd, i, item, LVIS_SELECTED | LVIS_FOCUSED, LVIS_SELECTED | LVIS_FOCUSED);
    lv(hwnd, |l| l.anchor = item);
}

fn ensure_visible(hwnd: usize, i: &Info, item: usize) {
    let rh = row_height(hwnd);
    let page = per_page(i, rh);
    lv(hwnd, |l| {
        if item < l.top {
            l.top = item;
        } else if item >= l.top + page {
            l.top = item + 1 - page;
        }
    });
}

fn sync_scrollbar(hwnd: usize, i: &Info) {
    let rh = row_height(hwnd);
    let page = per_page(i, rh);
    let (n, top) = lv(hwnd, |l| {
        let max_top = l.rows.len().saturating_sub(page);
        l.top = l.top.min(max_top);
        (l.rows.len(), l.top)
    });
    super::scroll::set_info(hwnd, 1, 0, n.max(1) as i32 - 1, page as u32, top as i32, false);
}

pub extern "win64" fn listview_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        if i.style & (LVS_OWNERDATA | LVS_OWNERDRAWFIXED) != 0 {
            eprintln!("nocta-pe: SysListView32 mit Owner-Data/Owner-Draw wird nicht unterstützt (KI-PE-013)");
            return -1;
        }
        if i.style & LVS_TYPEMASK != LVS_REPORT {
            eprintln!("nocta-pe: SysListView32: Symbol-/Listenansicht wird einspaltig ohne Symbole gezeichnet (KI-PE-013)");
        }
        lv(hwnd, |_| ());
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(m) = LISTVIEWS.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        return r;
    }
    let rh = row_height(hwnd);
    // A- und W-Varianten der Nachrichten: gleiche Logik, Zeichensatz aus der Kennung
    let r: isize = unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_GETDLGCODE => return 0x0001, // DLGC_WANTARROWS
            WM_PAINT => {
                sync_scrollbar(hwnd, &i);
                let l = lv(hwnd, |l| l.clone());
                paint(hwnd, |dc, i| draw_listview(dc, i, &l, rh));
                return 0;
            }
            0x1000 => return lv(hwnd, |l| l.bk.map_or(colorref(0xFFFFFF), colorref)) as isize, // LVM_GETBKCOLOR
            0x1001 => {
                // LVM_SETBKCOLOR
                lv(hwnd, |l| l.bk = (lp as u32 != CLR_NONE).then(|| rgb(lp as u32)));
                1
            }
            0x1002 => 0, // LVM_GETIMAGELIST: keine Bildlisten
            0x1003 => {
                // LVM_SETIMAGELIST: Symbole werden noch nicht gezeichnet
                eprintln!("nocta-pe: SysListView32: Bildlisten werden noch nicht unterstützt (KI-PE-013)");
                0
            }
            0x1004 => lv(hwnd, |l| l.rows.len() as isize), // LVM_GETITEMCOUNT
            0x1005 | 0x104B => {
                // LVM_GETITEMA/W
                let Some(it) = read_item(lp) else { return 0 };
                let row = lv(hwnd, |l| l.rows.get(it.item.max(0) as usize).cloned().filter(|_| it.item >= 0));
                let Some(row) = row else { return 0 };
                let b = lp as *mut u8;
                if it.mask & LVIF_TEXT != 0 {
                    text_out(row.texts.get(it.sub.max(0) as usize).map_or("", |s| s), it.text, it.text_max, msg == 0x104B);
                }
                if it.mask & LVIF_PARAM != 0 {
                    (b.add(40) as *mut isize).write_unaligned(row.param);
                }
                if it.mask & LVIF_STATE != 0 {
                    (b.add(12) as *mut u32).write_unaligned(row.state & it.state_mask);
                }
                if it.mask & LVIF_IMAGE != 0 {
                    (b.add(36) as *mut i32).write_unaligned(-1);
                }
                1
            }
            0x1006 | 0x104C => {
                // LVM_SETITEMA/W
                let Some(it) = read_item(lp) else { return 0 };
                if it.item < 0 || it.item as usize >= lv(hwnd, |l| l.rows.len()) {
                    return 0;
                }
                if it.mask & LVIF_TEXT != 0 {
                    let Some(t) = text_in(it.text, msg == 0x104C) else { return 0 };
                    lv(hwnd, |l| set_cell(&mut l.rows[it.item as usize], it.sub.max(0) as usize, t));
                }
                if it.mask & LVIF_PARAM != 0 && it.sub == 0 {
                    lv(hwnd, |l| l.rows[it.item as usize].param = it.param);
                }
                if it.mask & LVIF_STATE != 0 {
                    change_state(hwnd, &i, it.item as usize, it.state, it.state_mask);
                }
                1
            }
            0x1007 | 0x104D => {
                // LVM_INSERTITEMA/W: Rückgabe Index oder -1
                let Some(it) = read_item(lp) else { return -1 };
                if it.sub != 0 {
                    return -1;
                }
                let text = if it.mask & LVIF_TEXT != 0 {
                    match text_in(it.text, msg == 0x104D) {
                        Some(t) => t,
                        None => return -1,
                    }
                } else {
                    String::new()
                };
                let row = Row {
                    texts: vec![text],
                    param: if it.mask & LVIF_PARAM != 0 { it.param } else { 0 },
                    state: if it.mask & LVIF_STATE != 0 { it.state & it.state_mask } else { 0 },
                };
                lv(hwnd, |l| {
                    let at = (it.item.max(0) as usize).min(l.rows.len());
                    l.rows.insert(at, row);
                    at as isize
                })
            }
            0x1008 => lv(hwnd, |l| {
                // LVM_DELETEITEM
                if wp < l.rows.len() {
                    l.rows.remove(wp);
                    1
                } else {
                    0
                }
            }),
            0x1009 => {
                // LVM_DELETEALLITEMS
                lv(hwnd, |l| {
                    l.rows.clear();
                    l.top = 0;
                });
                1
            }
            0x100C => {
                // LVM_GETNEXTITEM: ab wParam (-1 = von Anfang) das nächste mit den Flags
                let flags = lp as u32 & 0xFFFF;
                let start = if wp as isize == -1 { 0 } else { wp + 1 };
                lv(hwnd, |l| {
                    let want = (if flags & LVNI_SELECTED != 0 { LVIS_SELECTED } else { 0 })
                        | (if flags & LVNI_FOCUSED != 0 { LVIS_FOCUSED } else { 0 });
                    (start..l.rows.len()).find(|&k| l.rows[k].state & want == want).map_or(-1, |k| k as isize)
                })
            }
            0x1013 => {
                // LVM_ENSUREVISIBLE
                if wp < lv(hwnd, |l| l.rows.len()) {
                    ensure_visible(hwnd, &i, wp);
                    1
                } else {
                    0
                }
            }
            0x1014 => {
                // LVM_SCROLL: dy in Pixeln
                let dy = lp as i32;
                lv(hwnd, |l| l.top = (l.top as i64 + (dy / rh) as i64).max(0) as usize);
                1
            }
            0x1018 => {
                // LVM_GETCOLUMNA/W (nur Breite)
                let w = lv(hwnd, |l| l.columns.get(wp).map(|c| c.1));
                match (w, lp) {
                    (Some(w), p) if p != 0 => {
                        let mask = (p as *const u32).read_unaligned();
                        if mask & LVCF_WIDTH != 0 {
                            ((p as *mut u8).add(8) as *mut i32).write_unaligned(w);
                        }
                        1
                    }
                    _ => 0,
                }
            }
            0x105F => listview_proc(hwnd, 0x1018, wp, lp),
            0x101A | 0x1060 => {
                // LVM_SETCOLUMNA/W
                let Some((mask, cx, text)) = read_column(lp, msg == 0x1060) else { return 0 };
                lv(hwnd, |l| match l.columns.get_mut(wp) {
                    Some(c) => {
                        if mask & LVCF_WIDTH != 0 {
                            c.1 = cx;
                        }
                        if let Some(t) = text {
                            c.0 = t;
                        }
                        1
                    }
                    None => 0,
                })
            }
            0x101B | 0x1061 => {
                // LVM_INSERTCOLUMNA/W
                let Some((mask, cx, text)) = read_column(lp, msg == 0x1061) else { return -1 };
                lv(hwnd, |l| {
                    let at = wp.min(l.columns.len());
                    l.columns.insert(at, (text.unwrap_or_default(), if mask & LVCF_WIDTH != 0 { cx } else { 100 }));
                    at as isize
                })
            }
            0x101C => lv(hwnd, |l| {
                // LVM_DELETECOLUMN
                if wp < l.columns.len() {
                    l.columns.remove(wp);
                    1
                } else {
                    0
                }
            }),
            0x101D => lv(hwnd, |l| l.columns.get(wp).map_or(0, |c| c.1 as isize)), // LVM_GETCOLUMNWIDTH
            0x101E => {
                // LVM_SETCOLUMNWIDTH: -1 = an Inhalt, -2 = an Inhalt/Kopf bzw. Rest der Breite
                let cx = lp as i32;
                let width = match cx {
                    -1 | -2 => {
                        let (texts, others, last): (Vec<String>, i32, bool) = lv(hwnd, |l| {
                            let texts = l
                                .rows
                                .iter()
                                .map(|r| r.texts.get(wp).cloned().unwrap_or_default())
                                .chain(l.columns.get(wp).map(|c| c.0.clone()))
                                .collect();
                            let others = l.columns.iter().enumerate().filter(|(k, _)| *k != wp).map(|(_, c)| c.1).sum();
                            (texts, others, wp + 1 == l.columns.len())
                        });
                        let dc = g::memory_dc();
                        g::select(dc, super::controls::font_of(hwnd));
                        let content = texts.iter().map(|t| g::text_size(dc, t).0).max().unwrap_or(0) + 16;
                        g::delete_dc(dc);
                        if cx == -2 && last {
                            content.max(i.cw - others)
                        } else {
                            content
                        }
                    }
                    w => w,
                };
                lv(hwnd, |l| match l.columns.get_mut(wp) {
                    Some(c) => {
                        c.1 = width;
                        1
                    }
                    None if wp == 0 && i.style & LVS_TYPEMASK != LVS_REPORT => 1,
                    None => 0,
                })
            }
            0x101F => 0, // LVM_GETHEADER: keine eigene Kopfzeilen-Steuerung
            0x1023 => return lv(hwnd, |l| l.text.map_or(colorref(TEXT), colorref)) as isize, // LVM_GETTEXTCOLOR
            0x1024 => {
                lv(hwnd, |l| l.text = (lp as u32 != CLR_DEFAULT).then(|| rgb(lp as u32)));
                1
            }
            0x1025 => return lv(hwnd, |l| l.text_bk.map_or(CLR_NONE, colorref)) as isize, // LVM_GETTEXTBKCOLOR
            0x1026 => {
                lv(hwnd, |l| l.text_bk = (lp as u32 != CLR_NONE).then(|| rgb(lp as u32)));
                1
            }
            0x1027 => return lv(hwnd, |l| l.top as isize), // LVM_GETTOPINDEX
            0x1028 => return per_page(&i, rh) as isize,    // LVM_GETCOUNTPERPAGE
            0x102B => {
                // LVM_SETITEMSTATE: wParam = Index oder -1 (alle)
                let Some(it) = read_item(lp) else { return 0 };
                let n = lv(hwnd, |l| l.rows.len());
                if wp as isize == -1 {
                    for k in 0..n {
                        change_state(hwnd, &i, k, it.state, it.state_mask);
                    }
                } else if wp < n {
                    change_state(hwnd, &i, wp, it.state, it.state_mask);
                } else {
                    return 0;
                }
                1
            }
            0x102C => return lv(hwnd, |l| l.rows.get(wp).map_or(0, |r| (r.state & lp as u32) as isize)), // LVM_GETITEMSTATE
            0x102D | 0x1073 => {
                // LVM_GETITEMTEXTA/W
                let Some(it) = read_item(lp) else { return 0 };
                let t = lv(hwnd, |l| l.rows.get(wp).and_then(|r| r.texts.get(it.sub.max(0) as usize).cloned()).unwrap_or_default());
                return text_out(&t, it.text, it.text_max, msg == 0x1073);
            }
            0x102E | 0x1074 => {
                // LVM_SETITEMTEXTA/W
                let Some(it) = read_item(lp) else { return 0 };
                let Some(t) = text_in(it.text, msg == 0x1074) else { return 0 };
                lv(hwnd, |l| match l.rows.get_mut(wp) {
                    Some(r) => {
                        set_cell(r, it.sub.max(0) as usize, t);
                        1
                    }
                    None => 0,
                })
            }
            0x102F => return 1, // LVM_SETITEMCOUNT: nur Vorbelegung, nichts zu tun
            0x1032 => return lv(hwnd, |l| l.rows.iter().filter(|r| r.state & LVIS_SELECTED != 0).count() as isize), // LVM_GETSELECTEDCOUNT
            0x1036 => {
                // LVM_SETEXTENDEDLISTVIEWSTYLE: wParam Maske (0 = alle), lParam Stil
                let mask = if wp == 0 { u32::MAX } else { wp as u32 };
                lv(hwnd, |l| {
                    let old = l.ex_style;
                    l.ex_style = (l.ex_style & !mask) | (lp as u32 & mask);
                    old as isize
                })
            }
            0x1037 => return lv(hwnd, |l| l.ex_style as isize), // LVM_GETEXTENDEDLISTVIEWSTYLE
            WM_VSCROLL => {
                let page = per_page(&i, rh);
                lv(hwnd, |l| {
                    let max = l.rows.len().saturating_sub(page) as i32;
                    let t = l.top as i32;
                    let nt = match wp & 0xFFFF {
                        0 => t - 1,
                        1 => t + 1,
                        2 => t - page as i32,
                        3 => t + page as i32,
                        4 | 5 => ((wp >> 16) & 0xFFFF) as i32,
                        6 => 0,
                        7 => max,
                        _ => t,
                    };
                    l.top = nt.clamp(0, max.max(0)) as usize;
                });
                1
            }
            WM_MOUSEWHEEL => {
                let d = ((wp >> 16) & 0xFFFF) as i16 as i32;
                let page = per_page(&i, rh);
                lv(hwnd, |l| {
                    let max = l.rows.len().saturating_sub(page) as i32;
                    l.top = (l.top as i32 - d.signum() * 3).clamp(0, max.max(0)) as usize;
                });
                1
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                if !i.focused {
                    SetFocus(hwnd);
                }
                let hh = header_h(&i, rh);
                let hit = if y >= hh {
                    let k = lv(hwnd, |l| l.top) + ((y - hh) / rh) as usize;
                    (k < lv(hwnd, |l| l.rows.len())).then_some(k)
                } else {
                    None
                };
                if let Some(k) = hit {
                    if !disabled(&i) {
                        let ctrl = wp & 0x8 != 0; // MK_CONTROL
                        if ctrl && i.style & LVS_SINGLESEL == 0 && msg == WM_LBUTTONDOWN {
                            let st = lv(hwnd, |l| l.rows[k].state);
                            change_state(hwnd, &i, k, st ^ LVIS_SELECTED, LVIS_SELECTED);
                        } else {
                            select_only(hwnd, &i, k);
                        }
                    }
                }
                let code = match msg {
                    WM_LBUTTONDOWN => NM_CLICK,
                    WM_RBUTTONDOWN => NM_RCLICK,
                    _ => NM_DBLCLK,
                };
                notify_lv(hwnd, &i, code, hit.map_or(-1, |k| k as i32), 0, 0, 0, (x, y));
                1
            }
            WM_KEYDOWN => {
                let n = lv(hwnd, |l| l.rows.len());
                if n == 0 || disabled(&i) {
                    return 0;
                }
                let cur = lv(hwnd, |l| l.rows.iter().position(|r| r.state & LVIS_FOCUSED != 0)).unwrap_or(0);
                let page = per_page(&i, rh);
                let next = match wp {
                    0x26 => cur.saturating_sub(1),    // ↑
                    0x28 => (cur + 1).min(n - 1),     // ↓
                    0x21 => cur.saturating_sub(page), // Bild ↑
                    0x22 => (cur + page).min(n - 1),  // Bild ↓
                    0x24 => 0,                        // Pos1
                    0x23 => n - 1,                    // Ende
                    _ => return def_window_proc(hwnd, msg, wp, lp, super::controls::wide()),
                };
                select_only(hwnd, &i, next);
                ensure_visible(hwnd, &i, next);
                1
            }
            _ => return def_window_proc(hwnd, msg, wp, lp, super::controls::wide()),
        }
    };
    invalidate(hwnd);
    r
}

/// LVCOLUMN (x64): mask@0, fmt@4, cx@8, pszText@16, cchTextMax@24, iSubItem@28.
unsafe fn read_column(p: isize, wide: bool) -> Option<(u32, i32, Option<String>)> {
    if p == 0 {
        return None;
    }
    let b = p as *const u8;
    let mask = (b as *const u32).read_unaligned();
    let cx = (b.add(8) as *const i32).read_unaligned();
    let text = if mask & LVCF_TEXT != 0 { text_in((b.add(16) as *const usize).read_unaligned(), wide) } else { None };
    Some((mask, cx, text))
}

fn draw_listview(dc: usize, i: &Info, l: &ListView, rh: i32) {
    let (w, h) = (i.cw, i.ch);
    let bg = l.bk.unwrap_or(0xFFFFFF);
    g::fill(dc, 0, 0, w, h, bg);
    let report = i.style & LVS_TYPEMASK == LVS_REPORT;
    let cols: Vec<(String, i32)> = if report && !l.columns.is_empty() { l.columns.clone() } else { vec![(String::new(), w)] };
    let hh = header_h(i, rh);
    if hh > 0 {
        g::fill(dc, 0, 0, w, hh, FACE);
        let mut x = 0;
        g::text_color(dc, TEXT);
        for (t, cw) in &cols {
            g::text(dc, t, x + 8, 0, x + cw - 4, hh, DT_SINGLELINE | DT_VCENTER);
            x += cw;
            g::line(dc, x - 1, 4, x - 1, hh - 4, 1, BORDER);
        }
        g::line(dc, 0, hh - 1, w, hh - 1, 1, BORDER);
    }
    let focused = i.focused;
    let full_row = l.ex_style & LVS_EX_FULLROWSELECT != 0 || !report;
    let show_sel = focused || i.style & LVS_SHOWSELALWAYS != 0;
    let fg_default = if disabled(i) { TEXT_DISABLED } else { l.text.unwrap_or(TEXT) };
    for (k, row) in l.rows.iter().enumerate().skip(l.top) {
        let y = hh + (k - l.top) as i32 * rh;
        if y >= h {
            break;
        }
        let selected = row.state & LVIS_SELECTED != 0 && show_sel;
        if let Some(tb) = l.text_bk {
            g::fill(dc, 0, y, w, y + rh, tb);
        }
        let mut x = 0;
        for (c, (_, cw)) in cols.iter().enumerate() {
            let text = row.texts.get(c).map_or("", |s| s.as_str());
            let sel_here = selected && (full_row || c == 0);
            if sel_here {
                let (l0, r0) = if full_row { (0, w) } else { (x + 2, x + cw - 2) };
                if c == 0 || !full_row {
                    g::fill(dc, l0, y, r0, y + rh, if focused { ACCENT } else { 0xD9D9D9 });
                }
            }
            g::text_color(dc, if sel_here && focused { 0xFFFFFF } else { fg_default });
            g::text(dc, text, x + 8, y, x + cw - 4, y + rh, DT_SINGLELINE | DT_VCENTER);
            x += cw;
        }
        if l.ex_style & LVS_EX_GRIDLINES != 0 {
            g::line(dc, 0, y + rh - 1, w, y + rh - 1, 1, 0xE5E5E5);
        }
        if focused && row.state & LVIS_FOCUSED != 0 && !selected {
            g::round_rect(dc, 1, y, w - 1, y + rh, 0.0, None, Some(ACCENT));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_roundtrip() {
        assert_eq!(rgb(0x00332211), 0x112233);
        assert_eq!(colorref(rgb(0x00ABCDEF)), 0x00ABCDEF);
    }

    #[test]
    fn progress_fraction() {
        let p = Progress { min: 0, max: 30000, pos: 15000, ..Default::default() };
        assert!((fraction(&p) - 0.5).abs() < 1e-9);
        let p = Progress { min: 10, max: 10, pos: 10, ..Default::default() };
        assert_eq!(fraction(&p), 0.0);
    }
}
