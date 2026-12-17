//! Listenfelder (W6e): LISTBOX und COMBOBOX.
//!
//! LISTBOX: Einfach-, Mehrfach- (LBS_MULTIPLESEL) und erweiterte Auswahl (LBS_EXTENDEDSEL),
//! Sortierung, Elementdaten, Bildlauf mit Rad und Tasten, Buchstabensprung, LBN_*-Meldungen.
//! COMBOBOX: CBS_DROPDOWNLIST und CBS_DROPDOWN (mit eingebettetem EDIT, Kennung 1001). Die
//! aufgeklappte Liste ist ein `xdg_popup` mit Grab, wie die Menüs (W6d).
//! Nicht umgesetzt (klarer Fehler statt Attrappe): CBS_SIMPLE, Owner-Draw-Listen, LB_DIR/CB_DIR,
//! mehrspaltige Listen, Bildlaufleiste zum Ziehen (Rad und Tasten gehen).

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_SINGLELINE, DT_VCENTER};
use super::controls::{ctl_color, disabled, info, invalidate, notify, paint, wide, Info, ACCENT, BORDER, FACE, TEXT, TEXT_DISABLED};
use super::*;
use smithay_client_toolkit::shell::xdg::XdgSurface;

const LB_ERR: isize = -1;

const LBS_NOTIFY: u32 = 0x1;
const LBS_SORT: u32 = 0x2;
const LBS_MULTIPLESEL: u32 = 0x8;
const LBS_OWNERDRAW: u32 = 0x30;
const LBS_MULTICOLUMN: u32 = 0x200;
const LBS_EXTENDEDSEL: u32 = 0x800;
const LBS_NOSEL: u32 = 0x4000;
const LBS_DISABLENOSCROLL: u32 = 0x1000;
const WM_VSCROLL: u32 = 0x0115;

const CBS_TYPEMASK: u32 = 0x3;
const CBS_SIMPLE: u32 = 1;
const CBS_DROPDOWN: u32 = 2;
const CBS_OWNERDRAW: u32 = 0x30;
const CBS_SORT: u32 = 0x100;

const LBN_SELCHANGE: usize = 1;
const LBN_DBLCLK: usize = 2;
const LBN_SETFOCUS: usize = 4;
const LBN_KILLFOCUS: usize = 5;

const CBN_SELCHANGE: usize = 1;
const CBN_SETFOCUS: usize = 3;
const CBN_KILLFOCUS: usize = 4;
const CBN_EDITCHANGE: usize = 5;
const CBN_EDITUPDATE: usize = 6;
const CBN_DROPDOWN: usize = 7;
const CBN_CLOSEUP: usize = 8;
const CBN_SELENDOK: usize = 9;
const CBN_SELENDCANCEL: usize = 10;

const WM_CTLCOLORLISTBOX: u32 = 0x0134;
const WM_GETDLGCODE: u32 = 0x0087;
const EN_CHANGE: usize = 0x0300;
const EN_UPDATE: usize = 0x0400;

const VK_PRIOR: usize = 0x21;
const VK_NEXT: usize = 0x22;
const VK_END: usize = 0x23;
const VK_HOME: usize = 0x24;
const VK_UP: usize = 0x26;
const VK_DOWN: usize = 0x28;
const VK_F4: usize = 0x73;
const VK_SPACE: usize = 0x20;

/// Höhe des Kombinationsfelds (das Fenster wird darauf verkleinert; die in der Vorlage
/// angegebene Höhe ist die Höhe der aufgeklappten Liste, wie unter Windows)
const FIELD_H: i32 = 26;
const ARROW_W: i32 = 22;
const EDIT_ID: usize = 1001;

#[derive(Default, Clone)]
struct List {
    items: Vec<(String, isize)>,
    sel: Vec<bool>,
    /// Einfachauswahl bzw. Element mit Fokus (Mehrfachauswahl)
    cur: Option<usize>,
    anchor: usize,
    top: usize,
    last_click: (u32, usize),
    /// Kombinationsfeld: Höhe der Liste, eingebettetes Textfeld
    drop_h: i32,
    edit: usize,
    dropped: bool,
    /// Listenfeld mit WS_VSCROLL: echte Bildlaufleiste am Rand (W6f) statt der schmalen Anzeige
    vscroll: bool,
    /// LBS_DISABLENOSCROLL: Leiste bleibt sichtbar, auch wenn alles hineinpasst
    keep_bar: bool,
}

static LISTS: Mutex<Option<HashMap<usize, List>>> = Mutex::new(None);

fn list<R>(hwnd: usize, f: impl FnOnce(&mut List) -> R) -> R {
    let mut m = LISTS.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

fn row_h(hwnd: usize) -> i32 {
    let font = super::controls::font_of(hwnd);
    let dc = g::memory_dc();
    g::select(dc, font);
    let h = g::text_size(dc, "Ag").1;
    g::delete_dc(dc);
    h + 6
}

/// Zeichenkette aus lParam (A oder W je nach aufrufender Funktion)
unsafe fn arg_str(lp: isize) -> String {
    if lp == 0 {
        return String::new();
    }
    if wide() {
        str_w(lp as *const u16)
    } else {
        str_a(lp as *const u8)
    }
}

fn starts_ci(item: &str, prefix: &str) -> bool {
    item.to_lowercase().starts_with(&prefix.to_lowercase())
}

/// Suche ab dem Element nach `start` (−1: von vorn), ringsum
fn find(items: &[(String, isize)], start: isize, s: &str, exact: bool) -> isize {
    let n = items.len();
    if n == 0 {
        return LB_ERR;
    }
    let first = if start < 0 || start as usize >= n { 0 } else { start as usize + 1 };
    for k in 0..n {
        let i = (first + k) % n;
        let t = &items[i].0;
        if (exact && t.to_lowercase() == s.to_lowercase()) || (!exact && starts_ci(t, s)) {
            return i as isize;
        }
    }
    LB_ERR
}

/// Gemeinsame Listenoperationen für LB_* (und die entsprechenden CB_*). None = unbekannt
fn list_msg(hwnd: usize, sorted: bool, multi: bool, op: &str, wp: usize, lp: isize) -> Option<isize> {
    let r = match op {
        "add" | "insert" => {
            // SAFETY: Zeichenkette des Programms
            let s = unsafe { arg_str(lp) };
            list(hwnd, |l| {
                let n = l.items.len();
                let at = if op == "add" {
                    if sorted {
                        l.items.iter().position(|(t, _)| t.to_lowercase() > s.to_lowercase()).unwrap_or(n)
                    } else {
                        n
                    }
                } else if wp as isize == -1 || wp > n {
                    if wp as isize == -1 {
                        n
                    } else {
                        return LB_ERR;
                    }
                } else {
                    wp
                };
                l.items.insert(at, (s, 0));
                l.sel.insert(at, false);
                if let Some(c) = l.cur.filter(|c| *c >= at) {
                    l.cur = Some(c + 1);
                }
                at as isize
            })
        }
        "delete" => list(hwnd, |l| {
            if wp >= l.items.len() {
                return LB_ERR;
            }
            l.items.remove(wp);
            l.sel.remove(wp);
            l.cur = match l.cur {
                Some(c) if c == wp => None,
                Some(c) if c > wp => Some(c - 1),
                c => c,
            };
            l.top = l.top.min(l.items.len().saturating_sub(1));
            l.items.len() as isize
        }),
        "reset" => {
            list(hwnd, |l| {
                l.items.clear();
                l.sel.clear();
                l.cur = None;
                l.top = 0;
            });
            0
        }
        "count" => list(hwnd, |l| l.items.len() as isize),
        "getcur" => list(hwnd, |l| l.cur.map_or(LB_ERR, |c| c as isize)),
        "setcur" => list(hwnd, |l| {
            if multi {
                return LB_ERR;
            }
            l.sel.iter_mut().for_each(|s| *s = false);
            if wp < l.items.len() {
                l.cur = Some(wp);
                l.sel[wp] = true;
                wp as isize
            } else {
                l.cur = None;
                LB_ERR
            }
        }),
        "gettext" | "gettextlen" => {
            let t = list(hwnd, |l| l.items.get(wp).map(|x| x.0.clone()));
            match t {
                None => LB_ERR,
                Some(t) if op == "gettextlen" => {
                    if wide() {
                        t.encode_utf16().count() as isize
                    } else {
                        t.len() as isize
                    }
                }
                // SAFETY: Puffer des Programms; Windows setzt voraus, dass er groß genug ist
                Some(t) => unsafe { copy_text_out(&t, lp as usize, usize::MAX / 4, wide()) as isize },
            }
        }
        "getdata" => list(hwnd, |l| l.items.get(wp).map_or(LB_ERR, |x| x.1)),
        "setdata" => list(hwnd, |l| match l.items.get_mut(wp) {
            Some(x) => {
                x.1 = lp;
                0
            }
            None => LB_ERR,
        }),
        "find" | "findexact" | "select" => {
            // SAFETY: Zeichenkette des Programms
            let s = unsafe { arg_str(lp) };
            let i = list(hwnd, |l| find(&l.items, wp as isize, &s, op == "findexact"));
            if op == "select" && i >= 0 && !multi {
                list(hwnd, |l| {
                    l.sel.iter_mut().for_each(|s| *s = false);
                    l.sel[i as usize] = true;
                    l.cur = Some(i as usize);
                });
            }
            i
        }
        _ => return None,
    };
    if matches!(op, "add" | "insert" | "delete" | "reset" | "setcur" | "select") {
        invalidate(hwnd);
    }
    Some(r)
}

fn visible_rows(hwnd: usize, h: i32) -> usize {
    ((h - 4) / row_h(hwnd)).max(1) as usize
}

fn ensure_visible(l: &mut List, rows: usize) {
    if let Some(c) = l.cur {
        if c < l.top {
            l.top = c;
        } else if c >= l.top + rows {
            l.top = c + 1 - rows;
        }
    }
}

/// Liste zeichnen (Listenfeld oder aufgeklappte Kombinationsliste)
fn draw_rows(dc: usize, l: &List, w: i32, h: i32, rh: i32, focused: bool, enabled: bool, hot: Option<usize>) {
    let rows = ((h - 4) / rh).max(1) as usize;
    for (k, i) in (l.top..l.items.len()).take(rows).enumerate() {
        let y = 2 + k as i32 * rh;
        // Aufgeklappte Liste: nur die Zeile unter Zeiger/Tastatur; Listenfeld: die Auswahl
        let selected = match hot {
            Some(h) => h == i,
            None => l.sel.get(i).copied().unwrap_or(false),
        };
        if selected {
            let bg = if focused || hot.is_some() { ACCENT } else { 0xD9D9D9 };
            g::fill(dc, 2, y, w - 2, y + rh, bg);
        }
        let fg = if !enabled {
            TEXT_DISABLED
        } else if selected && (focused || hot.is_some()) {
            0xFFFFFF
        } else {
            TEXT
        };
        g::text_color(dc, fg);
        g::text(dc, &l.items[i].0, 8, y, w - 8, y + rh, DT_SINGLELINE | DT_VCENTER);
    }
}

/// Schmale Bildlaufanzeige (Listen ohne WS_VSCROLL, aufgeklappte Kombinationsliste)
fn draw_indicator(dc: usize, l: &List, w: i32, h: i32, rh: i32) {
    let rows = ((h - 4) / rh).max(1) as usize;
    let n = l.items.len();
    if n > rows {
        let track = h - 8;
        let th = (track as usize * rows / n).max(16) as i32;
        let ty = 4 + ((track - th) as usize * l.top / (n - rows)) as i32;
        g::round_rect(dc, w - 7, ty, w - 3, ty + th, 2.0, Some(0xA0A0A0), None);
    }
}

// ---- LISTBOX -------------------------------------------------------------------------------------

pub extern "win64" fn listbox_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        if i.style & (LBS_OWNERDRAW | LBS_MULTICOLUMN) != 0 {
            eprintln!("nocta-pe: LISTBOX mit Owner-Draw oder mehreren Spalten wird nicht unterstützt (KI-PE-009)");
            return -1;
        }
        list(hwnd, |l| {
            l.vscroll = i.style & super::scroll::WS_VSCROLL != 0;
            l.keep_bar = i.style & LBS_DISABLENOSCROLL != 0;
        });
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(m) = LISTS.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        return r;
    }
    let multi = i.style & (LBS_MULTIPLESEL | LBS_EXTENDEDSEL) != 0;
    let sorted = i.style & LBS_SORT != 0;
    let op = match msg {
        0x0180 => "add",
        0x0181 => "insert",
        0x0182 => "delete",
        0x0184 => "reset",
        0x0186 => "setcur",
        0x0188 => "getcur",
        0x0189 => "gettext",
        0x018A => "gettextlen",
        0x018B => "count",
        0x018C => "select",
        0x018F => "find",
        0x0199 => "getdata",
        0x019A => "setdata",
        0x01A2 => "findexact",
        _ => "",
    };
    if !op.is_empty() {
        if op == "getcur" && multi {
            return list(hwnd, |l| l.cur.map_or(0, |c| c as isize));
        }
        return list_msg(hwnd, sorted, multi, op, wp, lp).unwrap_or(0);
    }
    let rh = row_h(hwnd);
    match msg {
        // LB_SETSEL (wp = an/aus, lp = Index oder −1 für alle)
        0x0185 => {
            if !multi {
                return LB_ERR;
            }
            let r = list(hwnd, |l| {
                if lp == -1 {
                    l.sel.iter_mut().for_each(|s| *s = wp != 0);
                    0
                } else if (lp as usize) < l.items.len() {
                    l.sel[lp as usize] = wp != 0;
                    0
                } else {
                    LB_ERR
                }
            });
            invalidate(hwnd);
            r
        }
        0x0187 => list(hwnd, |l| l.sel.get(wp).map_or(LB_ERR, |s| *s as isize)), // LB_GETSEL
        0x0190 => {
            // LB_GETSELCOUNT
            if !multi {
                return LB_ERR;
            }
            list(hwnd, |l| l.sel.iter().filter(|s| **s).count() as isize)
        }
        0x0191 => {
            // LB_GETSELITEMS (wp = Platz im Feld, lp = int*)
            if !multi {
                return LB_ERR;
            }
            let v: Vec<i32> = list(hwnd, |l| l.sel.iter().enumerate().filter(|(_, s)| **s).map(|(k, _)| k as i32).collect());
            let n = v.len().min(wp);
            // SAFETY: Feld des Programms mit wp Einträgen
            unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), lp as *mut i32, n) };
            n as isize
        }
        0x018E => list(hwnd, |l| l.top as isize), // LB_GETTOPINDEX
        0x0197 => {
            // LB_SETTOPINDEX
            let r = list(hwnd, |l| {
                if wp < l.items.len() || wp == 0 {
                    l.top = wp;
                    0
                } else {
                    LB_ERR
                }
            });
            invalidate(hwnd);
            r
        }
        0x0198 => {
            // LB_GETITEMRECT
            let top = list(hwnd, |l| l.top) as i32;
            let y = 2 + (wp as i32 - top) * rh;
            // SAFETY: RECT des Programms
            unsafe { std::ptr::copy_nonoverlapping([0i32, y, i.cw, y + rh].as_ptr(), lp as *mut i32, 4) };
            1
        }
        0x019E => {
            // LB_SETCARETINDEX
            list(hwnd, |l| l.cur = (wp < l.items.len()).then_some(wp));
            invalidate(hwnd);
            0
        }
        0x019F => list(hwnd, |l| l.cur.map_or(0, |c| c as isize)), // LB_GETCARETINDEX
        0x01A1 => rh as isize,                                     // LB_GETITEMHEIGHT
        0x0192 | 0x0196 | 0x018D => {
            // LB_GETHORIZONTALEXTENT/LB_DIR/LB_SETTABSTOPS …
            eprintln!("nocta-pe: LISTBOX-Nachricht 0x{msg:04X} wird nicht unterstützt (KI-PE-009)");
            LB_ERR
        }
        WM_GETDLGCODE => 0x0001 | 0x0080, // DLGC_WANTARROWS | DLGC_WANTCHARS
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            // Bildlaufleiste mit dem sichtbaren Ausschnitt abgleichen (kann die Breite ändern)
            let (vs, keep, n, top) = list(hwnd, |l| (l.vscroll, l.keep_bar, l.items.len(), l.top));
            if vs {
                let rows = visible_rows(hwnd, i.ch);
                super::scroll::set_info(hwnd, 1, 0, n.max(1) as i32 - 1, rows as u32, top as i32, keep);
            }
            paint(hwnd, |dc, i| {
                let b = ctl_color(i, hwnd, WM_CTLCOLORLISTBOX, dc);
                g::fill_brush(dc, 0, 0, i.cw, i.ch, b);
                if i.style & WS_BORDER != 0 {
                    g::round_rect(dc, 0, 0, i.cw, i.ch, 0.0, None, Some(BORDER));
                }
                let l = list(hwnd, |l| l.clone());
                draw_rows(dc, &l, i.cw, i.ch, rh, i.focused, !disabled(i), None);
                if !l.vscroll {
                    draw_indicator(dc, &l, i.cw, i.ch, rh);
                }
                if l.items.is_empty() && i.focused {
                    g::round_rect(dc, 2, 2, i.cw - 2, 2 + rh, 0.0, None, Some(ACCENT));
                }
            });
            0
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            invalidate(hwnd);
            if i.style & LBS_NOTIFY != 0 {
                notify(&i, hwnd, if msg == WM_SETFOCUS { LBN_SETFOCUS } else { LBN_KILLFOCUS });
            }
            0
        }
        WM_LBUTTONDOWN => {
            if disabled(&i) {
                return 0;
            }
            SetFocus(hwnd);
            if i.style & LBS_NOSEL != 0 {
                return 0;
            }
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let idx = list(hwnd, |l| l.top) + ((y - 2).max(0) / rh) as usize;
            let (shift, ctrl) = ui(|u| (u.shift, u.ctrl));
            let now = now_ms();
            let changed = list(hwnd, |l| {
                if idx >= l.items.len() {
                    return None;
                }
                let dbl = l.last_click.1 == idx && now.wrapping_sub(l.last_click.0) < GetDoubleClickTime();
                l.last_click = (now, idx);
                let before = l.sel.clone();
                if i.style & LBS_EXTENDEDSEL != 0 {
                    if shift {
                        let (a, b) = (l.anchor.min(idx), l.anchor.max(idx));
                        if !ctrl {
                            l.sel.iter_mut().for_each(|s| *s = false);
                        }
                        (a..=b).for_each(|k| l.sel[k] = true);
                    } else if ctrl {
                        l.sel[idx] = !l.sel[idx];
                        l.anchor = idx;
                    } else {
                        l.sel.iter_mut().for_each(|s| *s = false);
                        l.sel[idx] = true;
                        l.anchor = idx;
                    }
                } else if i.style & LBS_MULTIPLESEL != 0 {
                    l.sel[idx] = !l.sel[idx];
                } else {
                    l.sel.iter_mut().for_each(|s| *s = false);
                    l.sel[idx] = true;
                }
                l.cur = Some(idx);
                Some((before != l.sel, dbl))
            });
            invalidate(hwnd);
            if let Some((sel_changed, dbl)) = changed {
                if i.style & LBS_NOTIFY != 0 {
                    if sel_changed {
                        notify(&i, hwnd, LBN_SELCHANGE);
                    }
                    if dbl {
                        notify(&i, hwnd, LBN_DBLCLK);
                    }
                }
            }
            0
        }
        WM_VSCROLL => {
            // Bildlaufleiste am Rand (W6f): Zeile, Seite, Daumen
            let rows = visible_rows(hwnd, i.ch);
            list(hwnd, |l| {
                let max = l.items.len().saturating_sub(rows) as i32;
                let t = l.top as i32;
                let nt = match wp & 0xFFFF {
                    0 => t - 1,
                    1 => t + 1,
                    2 => t - rows as i32,
                    3 => t + rows as i32,
                    4 | 5 => ((wp >> 16) & 0xFFFF) as i32,
                    6 => 0,
                    7 => max,
                    _ => t,
                };
                l.top = nt.clamp(0, max.max(0)) as usize;
            });
            invalidate(hwnd);
            0
        }
        WM_MOUSEWHEEL => {
            let d = ((wp >> 16) & 0xFFFF) as i16 as i32;
            let rows = visible_rows(hwnd, i.ch);
            list(hwnd, |l| {
                let max = l.items.len().saturating_sub(rows);
                let t = l.top as i32 - d.signum() * 3;
                l.top = t.clamp(0, max as i32) as usize;
            });
            invalidate(hwnd);
            0
        }
        WM_KEYDOWN => {
            if disabled(&i) {
                return 0;
            }
            let rows = visible_rows(hwnd, i.ch);
            let multisel = i.style & LBS_MULTIPLESEL != 0;
            let (shift, _) = ui(|u| (u.shift, u.ctrl));
            let changed = list(hwnd, |l| {
                let n = l.items.len();
                if n == 0 {
                    return false;
                }
                let c = l.cur.unwrap_or(0) as isize;
                let to = match wp {
                    VK_UP => c - 1,
                    VK_DOWN => {
                        if l.cur.is_none() {
                            0
                        } else {
                            c + 1
                        }
                    }
                    VK_PRIOR => c - rows as isize + 1,
                    VK_NEXT => c + rows as isize - 1,
                    VK_HOME => 0,
                    VK_END => n as isize - 1,
                    VK_SPACE if multisel => {
                        let k = c as usize;
                        l.sel[k] = !l.sel[k];
                        return true;
                    }
                    _ => return false,
                };
                let to = to.clamp(0, n as isize - 1) as usize;
                let before = l.sel.clone();
                l.cur = Some(to);
                if !multisel {
                    if i.style & LBS_EXTENDEDSEL != 0 && shift {
                        let (a, b) = (l.anchor.min(to), l.anchor.max(to));
                        l.sel.iter_mut().for_each(|s| *s = false);
                        (a..=b).for_each(|k| l.sel[k] = true);
                    } else {
                        l.sel.iter_mut().for_each(|s| *s = false);
                        l.sel[to] = true;
                        l.anchor = to;
                    }
                }
                ensure_visible(l, rows);
                before != l.sel
            });
            invalidate(hwnd);
            if changed && i.style & LBS_NOTIFY != 0 {
                notify(&i, hwnd, LBN_SELCHANGE);
            }
            0
        }
        WM_CHAR => {
            // Sprung zum nächsten Eintrag mit diesem Anfangsbuchstaben
            let Some(ch) = char::from_u32(wp as u32).filter(|c| !c.is_control() && *c != ' ') else { return 0 };
            let rows = visible_rows(hwnd, i.ch);
            let multisel = i.style & (LBS_MULTIPLESEL | LBS_EXTENDEDSEL) != 0;
            let changed = list(hwnd, |l| {
                let k = find(&l.items, l.cur.map_or(-1, |c| c as isize), &ch.to_string(), false);
                if k < 0 {
                    return false;
                }
                let k = k as usize;
                l.cur = Some(k);
                if !multisel {
                    l.sel.iter_mut().for_each(|s| *s = false);
                    l.sel[k] = true;
                }
                ensure_visible(l, rows);
                true
            });
            invalidate(hwnd);
            if changed && i.style & LBS_NOTIFY != 0 {
                notify(&i, hwnd, LBN_SELCHANGE);
            }
            0
        }
        _ => def_window_proc(hwnd, msg, wp, lp, wide()),
    }
}

// ---- COMBOBOX ------------------------------------------------------------------------------------

fn combo_text(hwnd: usize, i: &Info) -> String {
    let (edit, cur) = list(hwnd, |l| (l.edit, l.cur.and_then(|c| l.items.get(c).map(|x| x.0.clone()))));
    if i.style & CBS_TYPEMASK == CBS_DROPDOWN && edit != 0 {
        ui(|u| u.wnds.get(&edit).map(|w| w.title.clone())).unwrap_or_default()
    } else {
        cur.unwrap_or_default()
    }
}

/// Auswahl übernehmen; beim DROPDOWN-Feld auch den Text ins Textfeld schreiben
fn combo_select(hwnd: usize, idx: Option<usize>) {
    let (edit, text) = list(hwnd, |l| {
        l.cur = idx.filter(|k| *k < l.items.len());
        l.sel.iter_mut().for_each(|s| *s = false);
        if let Some(k) = l.cur {
            l.sel[k] = true;
        }
        (l.edit, l.cur.map(|k| l.items[k].0.clone()))
    });
    if edit != 0 {
        if let Some(t) = text {
            // Ohne EN_CHANGE-Weiterleitung (sonst CBN_EDITCHANGE bei Auswahl aus der Liste)
            let was = list(hwnd, |l| std::mem::replace(&mut l.dropped, true));
            set_edit_text(edit, &t);
            list(hwnd, |l| l.dropped = was);
        }
    }
    invalidate(hwnd);
}

fn set_edit_text(edit: usize, t: &str) {
    let w: Vec<u16> = t.encode_utf16().chain([0]).collect();
    super::controls::with_charset(true, || send(edit, WM_SETTEXT, 0, w.as_ptr() as isize));
}

pub extern "win64" fn combobox_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    let kind = i.style & CBS_TYPEMASK;
    if msg == WM_CREATE {
        if kind == CBS_SIMPLE || i.style & CBS_OWNERDRAW != 0 {
            eprintln!("nocta-pe: COMBOBOX mit CBS_SIMPLE oder Owner-Draw wird nicht unterstützt (KI-PE-009)");
            return -1;
        }
        let drop_h = i.ch.max(FIELD_H + 60);
        list(hwnd, |l| l.drop_h = drop_h);
        // Feldhöhe wie unter Windows: die angegebene Höhe gilt für die aufgeklappte Liste
        SetWindowPos(hwnd, 0, 0, 0, i.cw, FIELD_H, 0x2 | 0x4);
        if kind == CBS_DROPDOWN {
            // SAFETY: eingebaute Klasse, keine Zeiger aus dem Programm
            let e = unsafe {
                create_window(
                    0,
                    Ok("edit".into()),
                    String::new(),
                    0x4000_0000 | 0x1000_0000 | 0x80, // WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL
                    3,
                    3,
                    i.cw - ARROW_W - 4,
                    FIELD_H - 6,
                    hwnd,
                    EDIT_ID,
                    0,
                    0,
                    true,
                    0,
                    0,
                )
            };
            list(hwnd, |l| l.edit = e);
        }
        return 0;
    }
    if msg != WM_SETTEXT {
        if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
            if msg == WM_NCDESTROY {
                if let Some(m) = LISTS.lock().unwrap().as_mut() {
                    m.remove(&hwnd);
                }
            }
            return r;
        }
    }
    let sorted = i.style & CBS_SORT != 0;
    let op = match msg {
        0x0143 => "add",
        0x0144 => "delete",
        0x0146 => "count",
        0x0147 => "getcur",
        0x0148 => "gettext",
        0x0149 => "gettextlen",
        0x014A => "insert",
        0x014B => "reset",
        0x014C => "find",
        0x0150 => "getdata",
        0x0151 => "setdata",
        0x0158 => "findexact",
        _ => "",
    };
    if !op.is_empty() {
        let r = list_msg(hwnd, sorted, false, op, wp, lp).unwrap_or(0);
        if op == "reset" {
            combo_select(hwnd, None);
        }
        return r;
    }
    match msg {
        0x014E => {
            // CB_SETCURSEL
            let n = list(hwnd, |l| l.items.len());
            combo_select(hwnd, (wp < n).then_some(wp));
            if wp < n {
                wp as isize
            } else {
                LB_ERR
            }
        }
        0x014D => {
            // CB_SELECTSTRING
            // SAFETY: Zeichenkette des Programms
            let s = unsafe { arg_str(lp) };
            let k = list(hwnd, |l| find(&l.items, wp as isize, &s, false));
            if k >= 0 {
                combo_select(hwnd, Some(k as usize));
            }
            k
        }
        0x014F => {
            // CB_SHOWDROPDOWN
            if wp != 0 && !list(hwnd, |l| l.dropped) {
                post(hwnd, WM_KEYDOWN, VK_F4, 0);
            }
            1
        }
        0x0157 => list(hwnd, |l| l.dropped as isize), // CB_GETDROPPEDSTATE
        0x0141 => {
            // CB_LIMITTEXT
            let e = list(hwnd, |l| l.edit);
            if e != 0 {
                send(e, 0x00C5, wp, 0);
            }
            1
        }
        0x0140 | 0x0142 => {
            // CB_GETEDITSEL / CB_SETEDITSEL → EM_GETSEL / EM_SETSEL
            let e = list(hwnd, |l| l.edit);
            if e == 0 {
                return LB_ERR;
            }
            if msg == 0x0140 {
                send(e, 0x00B0, wp, lp)
            } else {
                send(e, 0x00B1, (lp & 0xFFFF) as i16 as isize as usize, ((lp >> 16) & 0xFFFF) as i16 as isize)
            }
        }
        0x0154 | 0x0153 => FIELD_H as isize, // CB_GETITEMHEIGHT / CB_SETITEMHEIGHT
        WM_GETTEXT => {
            let t = combo_text(hwnd, &i);
            // SAFETY: Puffer des Programms mit wp Zeichen
            unsafe { copy_text_out(&t, lp as usize, wp, wide()) as isize }
        }
        WM_GETTEXTLENGTH => {
            let t = combo_text(hwnd, &i);
            if wide() {
                t.encode_utf16().count() as isize
            } else {
                t.len() as isize
            }
        }
        WM_SETTEXT => {
            let e = list(hwnd, |l| l.edit);
            if e != 0 {
                // SAFETY: Zeichenkette des Programms
                let s = unsafe { arg_str(lp) };
                set_edit_text(e, &s);
                1
            } else {
                // DROPDOWNLIST: nur Text eines vorhandenen Eintrags
                // SAFETY: Zeichenkette des Programms
                let s = unsafe { arg_str(lp) };
                let k = list(hwnd, |l| find(&l.items, -1, &s, true));
                if k >= 0 {
                    combo_select(hwnd, Some(k as usize));
                    1
                } else {
                    LB_ERR
                }
            }
        }
        WM_COMMAND => {
            // Meldungen des eingebetteten Textfelds weiterreichen
            let code = wp >> 16;
            if lp as usize == list(hwnd, |l| l.edit) && !list(hwnd, |l| l.dropped) {
                match code {
                    EN_CHANGE => notify(&i, hwnd, CBN_EDITCHANGE),
                    EN_UPDATE => notify(&i, hwnd, CBN_EDITUPDATE),
                    _ => {}
                }
            }
            0
        }
        WM_GETDLGCODE => 0x0001 | 0x0080,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(hwnd, |dc, i| {
                let enabled = !disabled(i);
                let editable = kind == CBS_DROPDOWN;
                let bg = if editable { 0xFFFFFF } else { FACE };
                g::round_rect(dc, 0, 0, i.cw, i.ch, 4.0, Some(bg), Some(if i.focused { ACCENT } else { BORDER }));
                if !editable {
                    let t = combo_text(hwnd, i);
                    if i.focused {
                        g::round_rect(dc, 3, 3, i.cw - ARROW_W - 1, i.ch - 3, 3.0, Some(0xE5F1FB), None);
                    }
                    g::text_color(dc, if enabled { TEXT } else { TEXT_DISABLED });
                    g::text(dc, &t, 8, 0, i.cw - ARROW_W, i.ch, DT_SINGLELINE | DT_VCENTER);
                }
                // Pfeil nach unten
                let cx = i.cw - ARROW_W / 2 - 1;
                let cy = i.ch / 2;
                let col = if enabled { 0x505050 } else { TEXT_DISABLED };
                g::line(dc, cx - 4, cy - 2, cx, cy + 2, 2, col);
                g::line(dc, cx, cy + 2, cx + 4, cy - 2, 2, col);
            });
            0
        }
        WM_SETFOCUS => {
            let e = list(hwnd, |l| l.edit);
            if e != 0 {
                SetFocus(e);
            }
            invalidate(hwnd);
            notify(&i, hwnd, CBN_SETFOCUS);
            0
        }
        WM_KILLFOCUS => {
            invalidate(hwnd);
            notify(&i, hwnd, CBN_KILLFOCUS);
            0
        }
        WM_LBUTTONDOWN => {
            if disabled(&i) {
                return 0;
            }
            let x = (lp & 0xFFFF) as i16 as i32;
            if kind == CBS_DROPDOWN && x < i.cw - ARROW_W {
                return 0;
            }
            SetFocus(hwnd);
            drop_down(hwnd, &i);
            0
        }
        WM_MOUSEWHEEL => {
            let d = ((wp >> 16) & 0xFFFF) as i16 as i32;
            step(hwnd, &i, if d > 0 { -1 } else { 1 });
            0
        }
        WM_KEYDOWN => {
            if disabled(&i) {
                return 0;
            }
            let alt = ui(|u| u.alt);
            match wp {
                VK_F4 => drop_down(hwnd, &i),
                VK_DOWN if alt => drop_down(hwnd, &i),
                VK_UP => step(hwnd, &i, -1),
                VK_DOWN => step(hwnd, &i, 1),
                VK_HOME => step(hwnd, &i, isize::MIN / 2),
                VK_END => step(hwnd, &i, isize::MAX / 2),
                _ => {}
            }
            0
        }
        WM_CHAR if kind != CBS_DROPDOWN => {
            let Some(ch) = char::from_u32(wp as u32).filter(|c| !c.is_control()) else { return 0 };
            let k = list(hwnd, |l| find(&l.items, l.cur.map_or(-1, |c| c as isize), &ch.to_string(), false));
            if k >= 0 && list(hwnd, |l| l.cur) != Some(k as usize) {
                combo_select(hwnd, Some(k as usize));
                notify(&i, hwnd, CBN_SELCHANGE);
            }
            0
        }
        WM_SYSKEYDOWN if wp == VK_DOWN => {
            drop_down(hwnd, &i);
            0
        }
        _ => def_window_proc(hwnd, msg, wp, lp, wide()),
    }
}

/// Auswahl mit Pfeiltasten im zugeklappten Feld ändern (CBN_SELCHANGE)
fn step(hwnd: usize, i: &Info, d: isize) {
    let (n, cur) = list(hwnd, |l| (l.items.len(), l.cur));
    if n == 0 {
        return;
    }
    let to = match cur {
        None if d > 0 => 0,
        None => n - 1,
        Some(c) => (c as isize).saturating_add(d).clamp(0, n as isize - 1) as usize,
    };
    if Some(to) != cur {
        combo_select(hwnd, Some(to));
        notify(i, hwnd, CBN_SELCHANGE);
    }
}

/// Lage des Kindfensters im Top-Level (Client, inkl. Menüleiste), und das Top-Level selbst
fn offset_in_toplevel(hwnd: usize) -> (usize, i32, i32) {
    ui(|u| {
        let (mut x, mut y) = (0, 0);
        let mut h = hwnd;
        while let Some(w) = u.wnds.get(&h) {
            if w.parent == 0 || w.style & 0x4000_0000 == 0 {
                break;
            }
            x += w.x;
            y += w.y;
            h = w.parent;
        }
        let bar = bar_h(u, h);
        (h, x, y + bar)
    })
}

/// Liste aufklappen (xdg_popup unter dem Feld) und bis zur Auswahl/zum Schließen bedienen
fn drop_down(hwnd: usize, i: &Info) {
    if list(hwnd, |l| l.dropped || l.items.is_empty()) {
        return;
    }
    notify(i, hwnd, CBN_DROPDOWN);
    let rh = row_h(hwnd);
    let (top, ox, oy) = offset_in_toplevel(hwnd);
    let (n, drop_h, before) = list(hwnd, |l| (l.items.len(), l.drop_h, l.cur));
    let h = ((n as i32) * rh + 4).min((drop_h - FIELD_H).max(rh * 3 + 4));
    let w = i.cw;
    let popup = ui(|u| {
        let xdg = u.wnds.get(&top)?.toplevel.as_ref()?.xdg_surface().clone();
        let wl = u.wl.as_mut()?;
        wl.create_popup(&xdg, wl::PopupPlace::Below(ox, oy, w, FIELD_H), w, h)
            .map_err(|e| eprintln!("nocta-pe: Liste kann nicht aufgeklappt werden: {e}"))
            .ok()
    });
    let Some(popup) = popup else { return };
    let sid = wl::surface_id(popup.wl_surface());
    let rows = ((h - 4) / rh).max(1) as usize;
    list(hwnd, |l| {
        l.dropped = true;
        ensure_visible(l, rows);
    });
    invalidate(hwnd);
    let font = super::controls::font_of(hwnd);
    let draw = |hot: Option<usize>| {
        let mut px = vec![0xFFFFFFu32; (w * h) as usize];
        let l = list(hwnd, |l| l.clone());
        let dc = g::pixels_dc(&mut px, w, h);
        g::select(dc, font);
        g::transparent(dc);
        g::round_rect(dc, 0, 0, w, h, 0.0, None, Some(BORDER));
        draw_rows(dc, &l, w, h, rh, true, true, hot.or(l.cur));
        draw_indicator(dc, &l, w, h, rh);
        g::release_pixels(dc);
        ui(|u| {
            if let Some(wl) = u.wl.as_mut() {
                let _ = wl.present_surface(popup.wl_surface(), &px, w as u32, h as u32);
            }
        });
    };
    let row_at = |y: f64| -> Option<usize> {
        let t = list(hwnd, |l| l.top);
        let k = t + ((y as i32 - 2).max(0) / rh) as usize;
        (k < n).then_some(k)
    };
    let mut hot: Option<usize> = None;
    let mut chosen: Option<Option<usize>> = None; // Some(x) = beendet; x = gewählter Eintrag
    let mut deferred = Vec::new();
    while chosen.is_none() {
        let events = ui(|u| {
            let wl = u.wl.as_mut()?;
            if let Err(e) = wl.pump(Some(Duration::from_millis(100)), wake_fd()) {
                connection_lost(&e);
            }
            Some(std::mem::take(&mut wl.state.events))
        });
        let Some(events) = events else { break };
        for e in events {
            match e {
                Event::PopupConfigure { surface } if surface == sid => draw(hot),
                Event::PopupDone { surface } if surface == sid => chosen = Some(None),
                Event::PointerEnter { surface, y, .. } | Event::PointerMotion { surface, y, .. } if surface == sid => {
                    let k = row_at(y);
                    if k != hot {
                        hot = k;
                        draw(hot);
                    }
                }
                Event::Wheel { surface, delta, .. } if surface == sid => {
                    list(hwnd, |l| {
                        let t = l.top as i32 + if delta > 0.0 { 3 } else { -3 };
                        l.top = t.clamp(0, n.saturating_sub(rows) as i32) as usize;
                    });
                    draw(hot);
                }
                Event::Button { surface, y, pressed: false, button: 0x110, .. } if surface == sid => {
                    if let Some(k) = row_at(y) {
                        chosen = Some(Some(k));
                    }
                }
                Event::Key { keysym, pressed: true, .. } => match keysym {
                    0xff1b => chosen = Some(None),
                    0xff0d | 0xff8d => chosen = Some(hot.or(before)),
                    0xff54 | 0xff52 => {
                        let c = hot.or(before).map_or(-1, |c| c as isize);
                        let to = (c + if keysym == 0xff54 { 1 } else { -1 }).clamp(0, n as isize - 1) as usize;
                        hot = Some(to);
                        list(hwnd, |l| {
                            let saved = l.cur;
                            l.cur = Some(to);
                            ensure_visible(l, rows);
                            l.cur = saved;
                        });
                        draw(hot);
                    }
                    _ => {}
                },
                Event::Key { .. } | Event::Button { .. } | Event::PointerLeave { .. } | Event::Wheel { .. } => {}
                Event::PointerEnter { .. } | Event::PointerMotion { .. } | Event::PopupConfigure { .. } | Event::PopupDone { .. } => {}
                other => deferred.push(other),
            }
        }
    }
    drop(popup);
    ui(|u| {
        if let Some(wl) = u.wl.as_mut() {
            let _ = wl.conn.flush();
            let mut rest = std::mem::take(&mut wl.state.events);
            deferred.append(&mut rest);
            wl.state.events = deferred;
        }
    });
    list(hwnd, |l| l.dropped = false);
    match chosen.flatten() {
        Some(k) => {
            notify(i, hwnd, CBN_SELENDOK);
            if Some(k) != before {
                combo_select(hwnd, Some(k));
                notify(i, hwnd, CBN_SELCHANGE);
            }
        }
        None => notify(i, hwnd, CBN_SELENDCANCEL),
    }
    notify(i, hwnd, CBN_CLOSEUP);
    invalidate(hwnd);
}
