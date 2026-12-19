//! Registerkarten-Steuerelement `SysTabControl32` (comctl32).
//!
//! Quellen: Microsoft-Dokumentation „Tab Control Reference“ (TCM_*, TCITEM, TCHITTESTINFO,
//! TCN_SELCHANGING/TCN_SELCHANGE, TCS_*), „DRAWITEMSTRUCT“ (ODT_TAB).
//! Umgesetzt: Einfügen/Ändern/Löschen, Auswahl per Maus und Pfeiltasten mit Benachrichtigungen,
//! feste Breite/Höhe (TCM_SETITEMSIZE, TCS_FIXEDWIDTH), Abstände, Mindestbreite, Bildlisten,
//! Owner-Draw (TCS_OWNERDRAWFIXED → WM_DRAWITEM), mehrzeilig (TCS_MULTILINE, ohne Umsortieren der
//! Zeilen), unten (TCS_BOTTOM), Schaltflächen-Stil (TCS_BUTTONS), Blättern mit zwei Pfeilen, wenn
//! einzeilig nicht alle Karten passen, TCM_ADJUSTRECT, TCM_HITTEST.
//! Nicht umgesetzt (klare Meldung): senkrechte Karten (TCS_VERTICAL), Zusatzbytes je Karte über
//! die Größe eines LPARAM hinaus (TCM_SETITEMEXTRA), eigene Quickinfos (TCS_TOOLTIPS liefert kein
//! Quickinfo-Fenster).

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_SINGLELINE, DT_VCENTER};
use super::controls::{disabled, font_of, info, invalidate, paint, Info, ACCENT, BORDER, FACE, TEXT, TEXT_DISABLED};
use super::*;

pub const TAB_ATOM: u16 = 0xC102;

const WM_NOTIFY: u32 = 0x004E;
const WM_DRAWITEM: u32 = 0x002B;
const WM_GETDLGCODE: u32 = 0x0087;
const WM_RBUTTONDOWN: u32 = 0x0204;

const TCS_BOTTOM: u32 = 0x0002;
const TCS_VERTICAL: u32 = 0x0080;
const TCS_BUTTONS: u32 = 0x0100;
const TCS_MULTILINE: u32 = 0x0200;
const TCS_FIXEDWIDTH: u32 = 0x0400;
const TCS_OWNERDRAWFIXED: u32 = 0x2000;
const TCS_FOCUSNEVER: u32 = 0x8000;

const TCIF_TEXT: u32 = 0x01;
const TCIF_IMAGE: u32 = 0x02;
const TCIF_PARAM: u32 = 0x08;
const TCIF_STATE: u32 = 0x10;
const TCIS_BUTTONPRESSED: u32 = 0x1;
const TCIS_HIGHLIGHTED: u32 = 0x2;

const NM_CLICK: i32 = -2;
const NM_RCLICK: i32 = -5;
const TCN_SELCHANGE: i32 = -551;
const TCN_SELCHANGING: i32 = -552;

const ODT_TAB: u32 = 101;
const ODA_DRAWENTIRE: u32 = 1;
const ODS_SELECTED: u32 = 1;

/// Breite eines Blätterpfeils
const ARROW_W: i32 = 18;

#[derive(Clone, Default)]
struct Item {
    text: String,
    image: i32,
    param: isize,
    state: u32,
}

#[derive(Clone)]
struct Tab {
    items: Vec<Item>,
    cur: i32,
    focus: i32,
    /// TCM_SETITEMSIZE (0 = aus dem Inhalt)
    size: (i32, i32),
    padding: (i32, i32),
    min_width: i32,
    imagelist: usize,
    ex_style: u32,
    /// Erste sichtbare Karte (einzeilig, beim Blättern)
    first: usize,
    tooltips: usize,
}

impl Default for Tab {
    fn default() -> Self {
        Tab {
            items: Vec::new(),
            cur: -1,
            focus: -1,
            size: (0, 0),
            padding: (6, 3),
            min_width: -1,
            imagelist: 0,
            ex_style: 0,
            first: 0,
            tooltips: 0,
        }
    }
}

static TABS: Mutex<Option<HashMap<usize, Tab>>> = Mutex::new(None);

fn tab<R>(hwnd: usize, f: impl FnOnce(&mut Tab) -> R) -> R {
    let mut g = TABS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

/// Textbreite und Zeilenhöhe mit der Schrift des Steuerelements
fn measure(hwnd: usize, texts: &[String]) -> (Vec<i32>, i32) {
    let dc = g::memory_dc();
    g::select(dc, font_of(hwnd));
    let h = g::text_size(dc, "Ag").1;
    let w = texts.iter().map(|t| g::text_size(dc, &t.replace('&', "")).0).collect();
    g::delete_dc(dc);
    (w, h)
}

/// Lage aller Karten. Rückgabe: Rechtecke (l, t, r, b) in Client-Koordinaten, Zeilenhöhe,
/// Zahl der Zeilen und ob Blätterpfeile nötig sind.
struct Layout {
    rects: Vec<(i32, i32, i32, i32)>,
    row_h: i32,
    rows: i32,
    arrows: bool,
}

fn layout(hwnd: usize, t: &Tab, i: &Info) -> Layout {
    let texts: Vec<String> = t.items.iter().map(|it| it.text.clone()).collect();
    let (tw, th) = measure(hwnd, &texts);
    let img = super::super::comctl32::icon_size(t.imagelist);
    let row_h = if t.size.1 > 0 { t.size.1 } else { th.max(img.map_or(0, |s| s.1)) + 2 * t.padding.1 + 4 };
    let buttons = i.style & TCS_BUTTONS != 0;
    let gap = if buttons { 3 } else { 0 };
    let min_w = if t.min_width >= 0 { t.min_width } else { 2 * t.padding.0 + 8 };
    let widths: Vec<i32> = t
        .items
        .iter()
        .enumerate()
        .map(|(k, it)| {
            if t.size.0 > 0 && i.style & TCS_FIXEDWIDTH != 0 {
                return t.size.0;
            }
            let icon = if it.image >= 0 { img.map_or(0, |s| s.0 + t.padding.0) } else { 0 };
            (tw[k] + icon + 2 * t.padding.0).max(min_w)
        })
        .collect();
    let multi = i.style & TCS_MULTILINE != 0;
    let mut rects = Vec::with_capacity(widths.len());
    let mut rows = if widths.is_empty() { 0 } else { 1 };
    let total: i32 = widths.iter().sum::<i32>() + gap * widths.len().saturating_sub(1) as i32;
    let arrows = !multi && total > i.cw && !widths.is_empty();
    let (mut x, mut row) = (0, 0);
    let first = if arrows { t.first.min(widths.len() - 1) } else { 0 };
    let skip: i32 = widths[..first].iter().map(|w| w + gap).sum();
    if !multi {
        x = -skip;
    }
    for w in &widths {
        if multi && x > 0 && x + w > i.cw {
            x = 0;
            row += 1;
            rows += 1;
        }
        rects.push((x, row * row_h, x + w, (row + 1) * row_h));
        x += w + gap;
    }
    if i.style & TCS_BOTTOM != 0 {
        let base = i.ch - rows * row_h;
        for r in rects.iter_mut() {
            r.1 += base;
            r.3 += base;
        }
    }
    Layout { rects, row_h, rows, arrows }
}

fn header_h(l: &Layout) -> i32 {
    l.rows.max(1) * l.row_h
}

fn hit(hwnd: usize, t: &Tab, i: &Info, x: i32, y: i32) -> i32 {
    let l = layout(hwnd, t, i);
    if l.arrows && x >= i.cw - 2 * ARROW_W {
        return -1;
    }
    l.rects.iter().position(|&(a, b, c, d)| x >= a && x < c && y >= b && y < d).map_or(-1, |k| k as i32)
}

fn nmhdr(hwnd: usize, i: &Info, code: i32) -> [u8; 24] {
    let mut nm = [0u8; 24];
    nm[0..8].copy_from_slice(&hwnd.to_le_bytes());
    nm[8..16].copy_from_slice(&i.id.to_le_bytes());
    nm[16..20].copy_from_slice(&code.to_le_bytes());
    nm
}
fn notify(hwnd: usize, i: &Info, code: i32) -> isize {
    if i.parent == 0 {
        return 0;
    }
    let nm = nmhdr(hwnd, i, code);
    send(i.parent, WM_NOTIFY, i.id, nm.as_ptr() as isize)
}

/// Auswahl durch den Benutzer: TCN_SELCHANGING (abbrechbar), dann TCN_SELCHANGE
fn user_select(hwnd: usize, i: &Info, k: i32) {
    if k < 0 || k == tab(hwnd, |t| t.cur) {
        return;
    }
    if notify(hwnd, i, TCN_SELCHANGING) != 0 {
        return;
    }
    tab(hwnd, |t| {
        t.cur = k;
        t.focus = k;
    });
    ensure_visible(hwnd, i, k as usize);
    invalidate(hwnd);
    notify(hwnd, i, TCN_SELCHANGE);
}

fn ensure_visible(hwnd: usize, i: &Info, k: usize) {
    let t = tab(hwnd, |t| t.clone());
    let l = layout(hwnd, &t, i);
    if !l.arrows || k >= l.rects.len() {
        return;
    }
    let avail = i.cw - 2 * ARROW_W;
    if k < t.first {
        tab(hwnd, |t| t.first = k);
    } else {
        let mut first = t.first;
        // so lange weiterblättern, bis Karte k ganz zu sehen ist
        while first < k {
            let off = l.rects[first].0 - l.rects[t.first].0;
            if l.rects[k].2 - (l.rects[t.first].0 + off) <= avail {
                break;
            }
            first += 1;
        }
        tab(hwnd, |t| t.first = first);
    }
}

unsafe fn text_in(p: usize, wide: bool) -> String {
    if p == 0 || p == usize::MAX {
        return String::new();
    }
    if wide { super::super::fs::str_w(p as *const u16) } else { super::super::fs::str_a(p as *const u8) }.unwrap_or_default()
}
unsafe fn text_out(s: &str, buf: usize, cch: i32, wide: bool) {
    if buf == 0 || cch <= 0 {
        return;
    }
    if wide {
        let w: Vec<u16> = s.encode_utf16().take(cch as usize - 1).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
        *(buf as *mut u16).add(w.len()) = 0;
    } else {
        let b = &s.as_bytes()[..s.len().min(cch as usize - 1)];
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, b.len());
        *(buf as *mut u8).add(b.len()) = 0;
    }
}

/// TCITEM (x64): mask@0, dwState@4, dwStateMask@8, pszText@16, cchTextMax@24, iImage@28, lParam@32
unsafe fn apply_item(it: &mut Item, p: *const u8, wide: bool) {
    let mask = (p as *const u32).read_unaligned();
    if mask & TCIF_TEXT != 0 {
        it.text = text_in((p.add(16) as *const usize).read_unaligned(), wide);
    }
    if mask & TCIF_IMAGE != 0 {
        it.image = (p.add(28) as *const i32).read_unaligned();
    }
    if mask & TCIF_PARAM != 0 {
        it.param = (p.add(32) as *const isize).read_unaligned();
    }
    if mask & TCIF_STATE != 0 {
        let sm = (p.add(8) as *const u32).read_unaligned();
        it.state = (it.state & !sm) | ((p.add(4) as *const u32).read_unaligned() & sm);
    }
}

pub extern "win64" fn tab_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        if i.style & TCS_VERTICAL != 0 {
            eprintln!("nocta-pe: SysTabControl32: senkrechte Karten (TCS_VERTICAL) werden waagerecht gezeichnet");
        }
        tab(hwnd, |_| ());
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(m) = TABS.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        if msg == 0x0030 {
            // WM_SETFONT: Kartengrößen hängen an der Schrift
            invalidate(hwnd);
        }
        return r;
    }
    // SAFETY: Zeiger-lParams der TCM_*-Nachrichten zeigen laut Doku auf die genannten Strukturen
    unsafe {
        match msg {
            WM_ERASEBKGND => 1,
            WM_GETDLGCODE => 0x0001, // DLGC_WANTARROWS
            WM_SIZE => {
                invalidate(hwnd);
                0
            }
            WM_PAINT => {
                let t = tab(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                paint(hwnd, |dc, i| draw(hwnd, dc, i, &t, &l));
                0
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                let t = tab(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                if msg == WM_LBUTTONDOWN && l.arrows && x >= i.cw - 2 * ARROW_W {
                    let max_first = t.items.len().saturating_sub(1);
                    tab(hwnd, |t| {
                        t.first = if x < i.cw - ARROW_W { t.first.saturating_sub(1) } else { (t.first + 1).min(max_first) };
                    });
                    invalidate(hwnd);
                    return 0;
                }
                let k = hit(hwnd, &t, &i, x, y);
                if msg == WM_LBUTTONDOWN {
                    if i.style & TCS_FOCUSNEVER == 0 {
                        SetFocus(hwnd);
                    }
                    user_select(hwnd, &i, k);
                }
                0
            }
            WM_LBUTTONUP => {
                notify(hwnd, &i, NM_CLICK);
                0
            }
            WM_RBUTTONUP => {
                notify(hwnd, &i, NM_RCLICK);
                0
            }
            WM_KEYDOWN => {
                let (cur, n) = tab(hwnd, |t| (t.cur, t.items.len() as i32));
                let k = match wp {
                    0x25 | 0x26 => cur - 1, // VK_LEFT, VK_UP
                    0x27 | 0x28 => cur + 1, // VK_RIGHT, VK_DOWN
                    0x24 => 0,              // VK_HOME
                    0x23 => n - 1,          // VK_END
                    _ => return DefWindowProcW(hwnd, msg, wp, lp),
                };
                if (0..n).contains(&k) {
                    user_select(hwnd, &i, k);
                }
                0
            }
            0x1302 => tab(hwnd, |t| t.imagelist) as isize, // TCM_GETIMAGELIST
            0x1303 => {
                // TCM_SETIMAGELIST: Rückgabe die alte
                let old = tab(hwnd, |t| std::mem::replace(&mut t.imagelist, lp as usize));
                invalidate(hwnd);
                old as isize
            }
            0x1304 => tab(hwnd, |t| t.items.len() as isize), // TCM_GETITEMCOUNT
            0x1305 | 0x133C => {
                // TCM_GETITEMA/W
                let Some(it) = tab(hwnd, |t| t.items.get(wp).cloned()) else { return 0 };
                if lp == 0 {
                    return 0;
                }
                let p = lp as *mut u8;
                let mask = (p as *const u32).read_unaligned();
                if mask & TCIF_TEXT != 0 {
                    text_out(
                        &it.text,
                        (p.add(16) as *const usize).read_unaligned(),
                        (p.add(24) as *const i32).read_unaligned(),
                        msg == 0x133C,
                    );
                }
                if mask & TCIF_IMAGE != 0 {
                    (p.add(28) as *mut i32).write_unaligned(it.image);
                }
                if mask & TCIF_PARAM != 0 {
                    (p.add(32) as *mut isize).write_unaligned(it.param);
                }
                if mask & TCIF_STATE != 0 {
                    let sm = (p.add(8) as *const u32).read_unaligned();
                    (p.add(4) as *mut u32).write_unaligned(it.state & sm);
                }
                1
            }
            0x1306 | 0x133D => {
                // TCM_SETITEMA/W
                if lp == 0 {
                    return 0;
                }
                let ok = tab(hwnd, |t| t.items.get_mut(wp).map(|it| apply_item(it, lp as *const u8, msg == 0x133D)).is_some());
                invalidate(hwnd);
                ok as isize
            }
            0x1307 | 0x133E => {
                // TCM_INSERTITEMA/W: Rückgabe Index oder -1
                if lp == 0 {
                    return -1;
                }
                let mut it = Item { image: -1, ..Default::default() };
                apply_item(&mut it, lp as *const u8, msg == 0x133E);
                let at = tab(hwnd, |t| {
                    let at = wp.min(t.items.len());
                    t.items.insert(at, it);
                    if t.cur >= at as i32 {
                        t.cur += 1;
                    }
                    if t.cur < 0 {
                        t.cur = 0; // die erste Karte wird ausgewählt
                    }
                    at as isize
                });
                invalidate(hwnd);
                at
            }
            0x1308 => {
                // TCM_DELETEITEM
                let ok = tab(hwnd, |t| {
                    if wp >= t.items.len() {
                        return false;
                    }
                    t.items.remove(wp);
                    let k = wp as i32;
                    if t.cur == k {
                        t.cur = -1;
                    } else if t.cur > k {
                        t.cur -= 1;
                    }
                    if t.focus >= t.items.len() as i32 {
                        t.focus = t.items.len() as i32 - 1;
                    }
                    t.first = t.first.min(t.items.len().saturating_sub(1));
                    true
                });
                invalidate(hwnd);
                ok as isize
            }
            0x1309 => {
                // TCM_DELETEALLITEMS
                tab(hwnd, |t| {
                    t.items.clear();
                    t.cur = -1;
                    t.focus = -1;
                    t.first = 0;
                });
                invalidate(hwnd);
                1
            }
            0x130A => {
                // TCM_GETITEMRECT
                let t = tab(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                let Some(&(a, b, c, d)) = l.rects.get(wp) else { return 0 };
                if lp != 0 {
                    std::ptr::copy_nonoverlapping([a, b, c, d].as_ptr(), lp as *mut i32, 4);
                }
                1
            }
            0x130B => tab(hwnd, |t| t.cur) as isize, // TCM_GETCURSEL
            0x130C => {
                // TCM_SETCURSEL: ohne Benachrichtigung, Rückgabe die vorige Auswahl
                let old = tab(hwnd, |t| {
                    if wp >= t.items.len() {
                        return None;
                    }
                    let old = t.cur;
                    t.cur = wp as i32;
                    t.focus = wp as i32;
                    Some(old as isize)
                });
                let Some(old) = old else { return -1 };
                ensure_visible(hwnd, &i, wp);
                invalidate(hwnd);
                old
            }
            0x130D => {
                // TCM_HITTEST: TCHITTESTINFO {POINT pt; UINT flags}
                if lp == 0 {
                    return -1;
                }
                let p = lp as *mut i32;
                let t = tab(hwnd, |t| t.clone());
                let k = hit(hwnd, &t, &i, p.read_unaligned(), p.add(1).read_unaligned());
                p.add(2).write_unaligned(if k < 0 { 1 } else { 6 }); // TCHT_NOWHERE / TCHT_ONITEM
                k as isize
            }
            0x130E => {
                // TCM_SETITEMEXTRA
                if wp > std::mem::size_of::<isize>() {
                    eprintln!("nocta-pe: SysTabControl32: TCM_SETITEMEXTRA mit {wp} Byte wird nicht unterstützt");
                    return 0;
                }
                1
            }
            0x1328 => {
                // TCM_ADJUSTRECT(fLarger, RECT*)
                if lp == 0 {
                    return 0;
                }
                let t = tab(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                let hh = header_h(&l);
                let r = lp as *mut i32;
                let border = if i.style & TCS_BUTTONS != 0 { 0 } else { 2 };
                let s: i32 = if wp != 0 { -1 } else { 1 };
                let (dt, db) = if i.style & TCS_BOTTOM != 0 { (border, hh + border) } else { (hh + border, border) };
                r.write_unaligned(r.read_unaligned() + s * border);
                r.add(1).write_unaligned(r.add(1).read_unaligned() + s * dt);
                r.add(2).write_unaligned(r.add(2).read_unaligned() - s * border);
                r.add(3).write_unaligned(r.add(3).read_unaligned() - s * db);
                0
            }
            0x1329 => {
                // TCM_SETITEMSIZE: Rückgabe alte Breite/Höhe
                let old = tab(hwnd, |t| std::mem::replace(&mut t.size, ((lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32)));
                invalidate(hwnd);
                ((old.1 as isize & 0xFFFF) << 16) | (old.0 as isize & 0xFFFF)
            }
            0x132A => {
                // TCM_REMOVEIMAGE: Bildnummern dahinter rücken auf
                tab(hwnd, |t| {
                    for it in t.items.iter_mut() {
                        if it.image == wp as i32 {
                            it.image = -1;
                        } else if it.image > wp as i32 {
                            it.image -= 1;
                        }
                    }
                });
                invalidate(hwnd);
                0
            }
            0x132B => {
                // TCM_SETPADDING
                tab(hwnd, |t| t.padding = ((lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32));
                invalidate(hwnd);
                0
            }
            0x132C => {
                // TCM_GETROWCOUNT
                let t = tab(hwnd, |t| t.clone());
                layout(hwnd, &t, &i).rows as isize
            }
            0x132D => tab(hwnd, |t| t.tooltips) as isize, // TCM_GETTOOLTIPS
            0x132E => {
                tab(hwnd, |t| t.tooltips = wp); // TCM_SETTOOLTIPS
                0
            }
            0x132F => tab(hwnd, |t| t.focus) as isize, // TCM_GETCURFOCUS
            0x1330 => {
                // TCM_SETCURFOCUS: einzeilig wie eine Auswahl durch den Benutzer
                user_select(hwnd, &i, wp as i32);
                tab(hwnd, |t| t.focus = wp as i32);
                0
            }
            0x1331 => {
                // TCM_SETMINTABWIDTH: Rückgabe alte Mindestbreite
                let old = tab(hwnd, |t| std::mem::replace(&mut t.min_width, lp as i32));
                invalidate(hwnd);
                old as isize
            }
            0x1332 => {
                // TCM_DESELECTALL (nur TCS_BUTTONS): gedrückte Karten lösen
                let keep_cur = wp != 0;
                tab(hwnd, |t| {
                    for (k, it) in t.items.iter_mut().enumerate() {
                        if !(keep_cur && k as i32 == t.cur) {
                            it.state &= !TCIS_BUTTONPRESSED;
                        }
                    }
                });
                invalidate(hwnd);
                0
            }
            0x1333 => {
                // TCM_HIGHLIGHTITEM
                let on = lp & 0xFFFF != 0;
                let ok = tab(hwnd, |t| {
                    t.items.get_mut(wp).map(|it| if on { it.state |= TCIS_HIGHLIGHTED } else { it.state &= !TCIS_HIGHLIGHTED }).is_some()
                });
                invalidate(hwnd);
                ok as isize
            }
            0x1334 => {
                // TCM_SETEXTENDEDSTYLE(mask, style): Rückgabe alter Stil
                tab(hwnd, |t| {
                    let old = t.ex_style;
                    let mask = if wp == 0 { u32::MAX } else { wp as u32 };
                    t.ex_style = (old & !mask) | (lp as u32 & mask);
                    old as isize
                })
            }
            0x1335 => tab(hwnd, |t| t.ex_style) as isize, // TCM_GETEXTENDEDSTYLE
            0x2005 => 1,                                  // CCM_SETUNICODEFORMAT
            0x2006 => 1,                                  // CCM_GETUNICODEFORMAT
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn draw(hwnd: usize, dc: usize, i: &Info, t: &Tab, l: &Layout) {
    let (w, h) = (i.cw, i.ch);
    let buttons = i.style & TCS_BUTTONS != 0;
    let bottom = i.style & TCS_BOTTOM != 0;
    let hh = header_h(l);
    // Hintergrund (Farbe des Elternfensters wie unter Windows: Dialogfläche)
    let bg = g::sys_px(15);
    g::fill(dc, 0, 0, w, h, bg);
    if !buttons {
        // Rahmen der Anzeigefläche
        let (top, bot) = if bottom { (0, h - hh) } else { (hh, h) };
        g::fill(dc, 0, top, w, bot, FACE);
        g::round_rect(dc, 0, top, w, bot, 0.0, None, Some(BORDER));
    }
    let clip_r = if l.arrows { w - 2 * ARROW_W } else { w };
    let owner = i.style & TCS_OWNERDRAWFIXED != 0;
    let fg = if disabled(i) { TEXT_DISABLED } else { TEXT };
    let img = super::super::comctl32::icon_size(t.imagelist);
    for (k, it) in t.items.iter().enumerate() {
        let Some(&(a, b, c, d)) = l.rects.get(k) else { break };
        if c <= 0 || a >= clip_r {
            continue;
        }
        let c = c.min(clip_r);
        let sel = k as i32 == t.cur || it.state & TCIS_BUTTONPRESSED != 0;
        let face = if sel {
            FACE
        } else if it.state & TCIS_HIGHLIGHTED != 0 {
            0xDCE8F6
        } else {
            0xEDEDED
        };
        if buttons {
            g::round_rect(dc, a + 1, b + 1, c - 1, d - 1, 4.0, Some(if sel { 0xD7E3F4 } else { face }), Some(BORDER));
        } else {
            g::fill(dc, a, b, c, d, face);
            g::line(dc, a, b, a, d, 1, BORDER);
            g::line(dc, c - 1, b, c - 1, d, 1, BORDER);
            if bottom {
                g::line(dc, a, d - 1, c, d - 1, 1, BORDER);
            } else {
                g::line(dc, a, b, c, b, 1, BORDER);
            }
            if sel {
                // ausgewählte Karte geht in die Anzeigefläche über, Akzentlinie an der Außenkante
                let y = if bottom { b } else { d - 1 };
                g::line(dc, a + 1, y, c - 1, y, 1, FACE);
                let ay = if bottom { d - 2 } else { b + 1 };
                g::line(dc, a + 1, ay, c - 1, ay, 2, ACCENT);
            }
        }
        if owner {
            draw_item_owner(hwnd, dc, i, k, it, (a, b, c, d), sel);
            continue;
        }
        let mut x = a + t.padding.0;
        if it.image >= 0 {
            if let Some((iw, ih)) = img {
                super::super::comctl32::draw(t.imagelist, it.image, dc, x, b + (d - b - ih) / 2);
                x += iw + t.padding.0;
            }
        }
        g::text_color(dc, fg);
        g::text(dc, &it.text, x, b, c - t.padding.0 + 2, d, DT_SINGLELINE | DT_VCENTER);
        if i.focused && k as i32 == t.focus {
            g::round_rect(dc, a + 3, b + 3, c - 3, d - 3, 2.0, None, Some(ACCENT));
        }
    }
    if l.arrows {
        // Blätterpfeile rechts in der Kartenzeile
        let (y0, y1) = if bottom { (h - l.row_h, h) } else { (0, l.row_h) };
        for (n, x0) in [(0, w - 2 * ARROW_W), (1, w - ARROW_W)] {
            g::round_rect(dc, x0 + 1, y0 + 2, x0 + ARROW_W - 1, y1 - 2, 3.0, Some(FACE), Some(BORDER));
            g::text_color(dc, fg);
            g::text(dc, if n == 0 { "<" } else { ">" }, x0, y0, x0 + ARROW_W, y1, DT_SINGLELINE | DT_VCENTER | 0x1);
        }
    }
}

/// WM_DRAWITEM an das Elternfenster (DRAWITEMSTRUCT, ODT_TAB). itemData ist das lParam der Karte.
fn draw_item_owner(hwnd: usize, dc: usize, i: &Info, k: usize, it: &Item, r: (i32, i32, i32, i32), sel: bool) {
    if i.parent == 0 {
        return;
    }
    let mut d = [0u8; 64];
    d[0..4].copy_from_slice(&ODT_TAB.to_le_bytes());
    d[4..8].copy_from_slice(&(i.id as u32).to_le_bytes());
    d[8..12].copy_from_slice(&(k as u32).to_le_bytes());
    d[12..16].copy_from_slice(&ODA_DRAWENTIRE.to_le_bytes());
    d[16..20].copy_from_slice(&(if sel { ODS_SELECTED } else { 0 }).to_le_bytes());
    d[24..32].copy_from_slice(&hwnd.to_le_bytes());
    d[32..40].copy_from_slice(&dc.to_le_bytes());
    for (n, v) in [r.0, r.1, r.2, r.3].iter().enumerate() {
        d[40 + 4 * n..44 + 4 * n].copy_from_slice(&v.to_le_bytes());
    }
    d[56..64].copy_from_slice(&it.param.to_le_bytes());
    send(i.parent, WM_DRAWITEM, i.id, d.as_ptr() as isize);
}
