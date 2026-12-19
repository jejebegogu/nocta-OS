//! Kopfzeilen-Steuerelement `SysHeader32` (comctl32, W7): Spaltenköpfe mit Text, Bild,
//! Ausrichtung und Sortierpfeil, Breite per Ziehen am Trenner, Klick auf den Kopf.
//!
//! Quellen: Microsoft-Dokumentation (Header Control Reference: HDM_*, HDN_*, HDITEM,
//! HDLAYOUT, HDHITTESTINFO, NMHEADER, Header Control Styles). Die Listenansicht benutzt das
//! Steuerelement für ihre Spalten (LVM_GETHEADER).
//! Nicht umgesetzt (KI-PE-013): Umsortieren der Spalten per Ziehen (HDS_DRAGDROP), Filterleiste
//! (HDS_FILTERBAR), HDF_OWNERDRAW (wird normal gezeichnet), Text per LPSTR_TEXTCALLBACK,
//! Mauszeiger-Wechsel über dem Trenner (Zeiger werden allgemein noch nicht umgeschaltet).

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_CENTER, DT_RIGHT, DT_SINGLELINE, DT_VCENTER};
use super::controls::{info, invalidate, paint, Info, BORDER, FACE, FACE_PRESSED, TEXT, TEXT_DISABLED};
use super::nm::{rd_i32, rd_usize, str_in, str_out, wr_i32, wr_usize, Buf, HDR};
use super::*;

pub const HEADER_ATOM: u16 = 0xC10A;

const WM_NOTIFY: u32 = 0x004E;
const WM_NOTIFYFORMAT: u32 = 0x0055;
const WM_LBUTTONDBLCLK: u32 = 0x0203;

const HDS_BUTTONS: u32 = 0x2;
const HDS_HIDDEN: u32 = 0x8;
const HDS_DRAGDROP: u32 = 0x40;
const HDS_FILTERBAR: u32 = 0x100;

pub(super) const HDI_WIDTH: u32 = 0x1;
pub(super) const HDI_TEXT: u32 = 0x2;
pub(super) const HDI_FORMAT: u32 = 0x4;
pub(super) const HDI_LPARAM: u32 = 0x8;
const HDI_BITMAP: u32 = 0x10;
pub(super) const HDI_IMAGE: u32 = 0x20;
pub(super) const HDI_ORDER: u32 = 0x80;

const HDF_JUSTIFYMASK: i32 = 0x3;
const HDF_RIGHT: i32 = 0x1;
const HDF_CENTER: i32 = 0x2;
const HDF_IMAGE: i32 = 0x800;
const HDF_SORTUP: i32 = 0x400;
const HDF_SORTDOWN: i32 = 0x200;
const HDF_OWNERDRAW: i32 = 0x8000;

/// HDN_*: (A, W)
const HDN_ITEMCHANGING: (i32, i32) = (-300, -320);
const HDN_ITEMCHANGED: (i32, i32) = (-301, -321);
pub(super) const HDN_ITEMCLICK: (i32, i32) = (-302, -322);
const HDN_ITEMDBLCLICK: (i32, i32) = (-303, -323);
pub(super) const HDN_DIVIDERDBLCLICK: (i32, i32) = (-305, -325);
const HDN_BEGINTRACK: (i32, i32) = (-306, -326);
const HDN_ENDTRACK: (i32, i32) = (-307, -327);
const NM_RCLICK: i32 = -5;

/// HDITEM (64 Bit): mask@0, cxy@4, pszText@8, hbm@16, cchTextMax@24, fmt@28, lParam@32,
/// iImage@40, iOrder@44
const HI_TEXT: usize = 8;
const HI_HBM: usize = 16;
const HI_CCH: usize = 24;
const HI_FMT: usize = 28;
const HI_PARAM: usize = 32;
const HI_IMAGE: usize = 40;
const HI_ORDER: usize = 44;
const HDITEM_SIZE: usize = 48;
/// Gleiche Struktur für 32-Bit-Programme (siehe wow32)
pub(super) const HDITEM_L: &[u8] = b"wwppwwpww";

/// Abstand zum Trenner, in dem die Maus die Breite zieht
const GRIP: i32 = 5;

#[derive(Clone, Default)]
pub(super) struct Item {
    pub(super) text: String,
    pub(super) cx: i32,
    pub(super) fmt: i32,
    pub(super) param: isize,
    pub(super) image: i32,
    pub(super) hbm: usize,
}

#[derive(Clone, Default)]
struct Header {
    items: Vec<Item>,
    /// Anzeigereihenfolge: Position → Index
    order: Vec<usize>,
    himl: usize,
    /// Gedrückter Kopf (Index)
    pressed: Option<usize>,
    /// Breite ziehen: (Index, Start-x, Start-Breite)
    track: Option<(usize, i32, i32)>,
    unicode: bool,
}

static HEADERS: Mutex<Option<HashMap<usize, Header>>> = Mutex::new(None);

fn hd<R>(hwnd: usize, f: impl FnOnce(&mut Header) -> R) -> R {
    let mut m = HEADERS.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

// ---- Schnittstelle für die Listenansicht ----------------------------------------------------

/// Spalten in Anzeigereihenfolge: (Index, Element)
pub(super) fn columns(hwnd: usize) -> Vec<(usize, Item)> {
    hd(hwnd, |h| h.order.iter().filter_map(|&k| h.items.get(k).map(|it| (k, it.clone()))).collect())
}
pub(super) fn count(hwnd: usize) -> usize {
    hd(hwnd, |h| h.items.len())
}
pub(super) fn item(hwnd: usize, k: usize) -> Option<Item> {
    hd(hwnd, |h| h.items.get(k).cloned())
}
pub(super) fn image_list(hwnd: usize) -> usize {
    hd(hwnd, |h| h.himl)
}
pub(super) fn set_unicode(hwnd: usize, u: bool) {
    hd(hwnd, |h| h.unicode = u);
}
/// Element einfügen (Rückgabe: Index), Position in der Anzeige: `order` oder am Index
pub(super) fn insert(hwnd: usize, at: usize, it: Item, order: Option<usize>) -> usize {
    let r = hd(hwnd, |h| {
        let at = at.min(h.items.len());
        h.items.insert(at, it);
        for o in h.order.iter_mut() {
            if *o >= at {
                *o += 1;
            }
        }
        let pos = order.unwrap_or(at).min(h.order.len());
        h.order.insert(pos, at);
        at
    });
    invalidate(hwnd);
    r
}
pub(super) fn delete(hwnd: usize, k: usize) -> bool {
    let r = hd(hwnd, |h| {
        if k >= h.items.len() {
            return false;
        }
        h.items.remove(k);
        h.order.retain(|&o| o != k);
        for o in h.order.iter_mut() {
            if *o > k {
                *o -= 1;
            }
        }
        h.pressed = None;
        h.track = None;
        true
    });
    invalidate(hwnd);
    r
}
/// Element ändern (die Felder, die `f` setzt)
pub(super) fn update(hwnd: usize, k: usize, f: impl FnOnce(&mut Item)) -> bool {
    let r = hd(hwnd, |h| h.items.get_mut(k).map(f).is_some());
    invalidate(hwnd);
    r
}
pub(super) fn order(hwnd: usize) -> Vec<usize> {
    hd(hwnd, |h| h.order.clone())
}
/// Neue Anzeigereihenfolge; nur gültig, wenn sie jeden Index genau einmal enthält
pub(super) fn set_order(hwnd: usize, o: &[usize]) -> bool {
    let ok = hd(hwnd, |h| {
        let mut s = o.to_vec();
        s.sort_unstable();
        if s != (0..h.items.len()).collect::<Vec<_>>() {
            return false;
        }
        h.order = o.to_vec();
        true
    });
    invalidate(hwnd);
    ok
}
/// Höhe der Kopfzeile für eine Schrift
pub(super) fn height_for(font: usize) -> i32 {
    let dc = g::memory_dc();
    g::select(dc, font);
    let h = g::text_size(dc, "Ag").1;
    g::delete_dc(dc);
    h + 8
}

// ---- Benachrichtigungen ---------------------------------------------------------------------

fn code(hwnd: usize, c: (i32, i32)) -> i32 {
    if hd(hwnd, |h| h.unicode) {
        c.1
    } else {
        c.0
    }
}

/// NMHEADER: NMHDR, iItem@24, iButton@28, pitem@32 (HDITEM mit cxy/fmt/lParam …)
fn notify(hwnd: usize, i: &Info, code: i32, item: i32, button: i32, pitem: Option<(u32, &Item)>) -> isize {
    if i.parent == 0 {
        return 0;
    }
    let nm = Buf::notify(hwnd, i.id, code, HDR + 16);
    nm.put_i32(HDR, item);
    nm.put_i32(HDR + 4, button);
    let it = pitem.map(|(mask, it)| {
        let b = Buf::new(HDITEM_SIZE);
        b.put_i32(0, mask as i32);
        b.put_i32(4, it.cx);
        b.put_i32(HI_FMT, it.fmt);
        b.put_u64(HI_PARAM, it.param as u64);
        b.put_i32(HI_IMAGE, it.image);
        b.put_i32(HI_ORDER, hd(hwnd, |h| h.order.iter().position(|&o| o as i32 == item).unwrap_or(0) as i32));
        b
    });
    // 32-Bit-Programme bekommen die eingebettete HDITEM gleich in ihrer Form (wow32 setzt nur
    // die äußere Struktur um)
    let it32 = it.as_ref().filter(|_| crate::wow::active()).map(|b| {
        let c = Buf::new(HDITEM_SIZE);
        // SAFETY: beide Puffer haben die volle 64-Bit-Größe, die 32-Bit-Form ist kleiner
        unsafe { crate::wow::convert(HDITEM_L, b.addr() as *const u8, true, c.addr() as *mut u8) };
        c
    });
    if let Some(b) = it32.as_ref().or(it.as_ref()) {
        nm.put_u64(HDR + 8, b.addr() as u64);
    }
    send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize)
}

fn notify_simple(hwnd: usize, i: &Info, code: i32) -> isize {
    if i.parent == 0 {
        return 0;
    }
    let nm = Buf::notify(hwnd, i.id, code, HDR);
    send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize)
}

// ---- Geometrie ------------------------------------------------------------------------------

/// Rechtecke in Anzeigereihenfolge: (Index, links, rechts)
fn spans(h: &Header) -> Vec<(usize, i32, i32)> {
    let mut x = 0;
    h.order
        .iter()
        .filter_map(|&k| {
            let it = h.items.get(k)?;
            let l = x;
            x += it.cx.max(0);
            Some((k, l, x))
        })
        .collect()
}

/// Trefferprüfung: (Index, auf dem Trenner rechts davon)
fn hit(h: &Header, x: i32) -> Option<(usize, bool)> {
    let s = spans(h);
    // Trenner zuerst (von rechts, damit Spalten mit Breite 0 greifbar bleiben)
    if let Some(&(k, _, _)) = s.iter().rev().find(|&&(_, _, r)| (x - r).abs() <= GRIP) {
        return Some((k, true));
    }
    s.iter().find(|&&(_, l, r)| x >= l && x < r).map(|&(k, _, _)| (k, false))
}

// ---- Fensterprozedur ------------------------------------------------------------------------

pub extern "win64" fn header_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        if i.style & (HDS_DRAGDROP | HDS_FILTERBAR) != 0 {
            eprintln!("nocta-pe: SysHeader32: Spalten ziehen (HDS_DRAGDROP) und Filterleiste werden nicht unterstützt (KI-PE-013)");
        }
        let unicode = super::controls::wide();
        hd(hwnd, |h| h.unicode = unicode);
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(m) = HEADERS.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        return r;
    }
    let wide_msg = |a: u32| msg != a;
    // SAFETY: Zeiger in lParam kommen vom Programm laut Nachrichtendefinition
    unsafe {
        match msg {
            WM_ERASEBKGND => 1,
            WM_NOTIFYFORMAT => {
                if lp == 4 && i.parent != 0 {
                    let f = send(i.parent, WM_NOTIFYFORMAT, hwnd, 3);
                    if f == 1 || f == 2 {
                        hd(hwnd, |h| h.unicode = f == 2);
                    }
                }
                if hd(hwnd, |h| h.unicode) {
                    2
                } else {
                    1
                }
            }
            WM_PAINT => {
                let h = hd(hwnd, |h| h.clone());
                paint(hwnd, |dc, i| draw(dc, i, &h));
                0
            }
            0x1200 => count(hwnd) as isize, // HDM_GETITEMCOUNT
            0x1201 | 0x120A => {
                // HDM_INSERTITEMA/W
                if lp == 0 {
                    return -1;
                }
                let (mask, it) = read_item(lp as usize, wide_msg(0x1201));
                let order = (mask & HDI_ORDER != 0).then(|| rd_i32(lp as usize, HI_ORDER).max(0) as usize);
                insert(hwnd, wp, it, order) as isize
            }
            0x1202 => delete(hwnd, wp) as isize, // HDM_DELETEITEM
            0x1203 | 0x120B => {
                // HDM_GETITEMA/W
                if lp == 0 {
                    return 0;
                }
                let Some(it) = item(hwnd, wp) else { return 0 };
                let pos = hd(hwnd, |h| h.order.iter().position(|&o| o == wp).unwrap_or(0));
                write_item(lp as usize, &it, pos, wide_msg(0x1203));
                1
            }
            0x1204 | 0x120C => {
                // HDM_SETITEMA/W: mit HDN_ITEMCHANGING/-CHANGED wie Windows
                if lp == 0 || wp >= count(hwnd) {
                    return 0;
                }
                let (mask, new) = read_item(lp as usize, wide_msg(0x1204));
                let mut merged = item(hwnd, wp).unwrap_or_default();
                apply(&mut merged, mask, &new);
                if notify(hwnd, &i, code(hwnd, HDN_ITEMCHANGING), wp as i32, 0, Some((mask, &merged))) != 0 {
                    return 0;
                }
                update(hwnd, wp, |it| *it = merged.clone());
                if mask & HDI_ORDER != 0 {
                    let to = rd_i32(lp as usize, HI_ORDER).max(0) as usize;
                    hd(hwnd, |h| {
                        h.order.retain(|&o| o != wp);
                        let to = to.min(h.order.len());
                        h.order.insert(to, wp);
                    });
                }
                notify(hwnd, &i, code(hwnd, HDN_ITEMCHANGED), wp as i32, 0, Some((mask, &merged)));
                1
            }
            0x1205 => {
                // HDM_LAYOUT: HDLAYOUT { RECT *prc; WINDOWPOS *pwpos }
                if lp == 0 {
                    return 0;
                }
                let rc = rd_usize(lp as usize, 0);
                let wpos = rd_usize(lp as usize, 8);
                if rc == 0 || wpos == 0 {
                    return 0;
                }
                let (l, t, r) = (rd_i32(rc, 0), rd_i32(rc, 4), rd_i32(rc, 8));
                let hh = if i.style & HDS_HIDDEN != 0 { 0 } else { height_for(super::controls::font_of(hwnd)) };
                // WINDOWPOS: hwnd@0, hwndInsertAfter@8, x@16, y@20, cx@24, cy@28, flags@32
                wr_usize(wpos, 0, hwnd);
                wr_usize(wpos, 8, 0);
                wr_i32(wpos, 16, l);
                wr_i32(wpos, 20, t);
                wr_i32(wpos, 24, r - l);
                wr_i32(wpos, 28, hh);
                wr_i32(wpos, 32, 0x0004 | 0x0010); // SWP_NOZORDER | SWP_NOACTIVATE
                wr_i32(rc, 4, t + hh);
                1
            }
            0x1206 => {
                // HDM_HITTEST: HDHITTESTINFO { POINT pt; UINT flags; int iItem }
                if lp == 0 {
                    return -1;
                }
                let (x, y) = (rd_i32(lp as usize, 0), rd_i32(lp as usize, 4));
                let h = hd(hwnd, |h| h.clone());
                let total = spans(&h).last().map_or(0, |s| s.2);
                let (flags, k) = if y < 0 {
                    (0x8, -1) // HHT_ABOVE
                } else if y >= i.ch {
                    (0x10, -1) // HHT_BELOW
                } else if x < 0 {
                    (0x800, -1) // HHT_TOLEFT
                } else {
                    match hit(&h, x) {
                        Some((k, true)) => (0x4, k as i32),  // HHT_ONDIVIDER
                        Some((k, false)) => (0x2, k as i32), // HHT_ONHEADER
                        None if x >= total => (0x1, -1),     // HHT_NOWHERE
                        None => (0x1, -1),
                    }
                };
                wr_i32(lp as usize, 8, flags);
                wr_i32(lp as usize, 12, k);
                k as isize
            }
            0x1207 => {
                // HDM_GETITEMRECT
                let s = hd(hwnd, |h| spans(h).into_iter().find(|s| s.0 == wp));
                match (s, lp) {
                    (Some((_, l, r)), p) if p != 0 => {
                        for (o, v) in [l, 0, r, i.ch].into_iter().enumerate() {
                            wr_i32(p as usize, o * 4, v);
                        }
                        1
                    }
                    _ => 0,
                }
            }
            0x1208 => {
                // HDM_SETIMAGELIST (wParam: HDSIL_NORMAL = 0)
                let old = hd(hwnd, |h| std::mem::replace(&mut h.himl, lp as usize));
                invalidate(hwnd);
                old as isize
            }
            0x1209 => image_list(hwnd) as isize,                                 // HDM_GETIMAGELIST
            0x120F => hd(hwnd, |h| h.order.get(wp).map_or(wp, |&k| k)) as isize, // HDM_ORDERTOINDEX
            0x1211 => {
                // HDM_GETORDERARRAY
                let o = order(hwnd);
                if lp == 0 || wp < o.len() {
                    return 0;
                }
                for (n, k) in o.iter().enumerate() {
                    wr_i32(lp as usize, n * 4, *k as i32);
                }
                1
            }
            0x1212 => {
                // HDM_SETORDERARRAY
                if lp == 0 {
                    return 0;
                }
                let o: Vec<usize> = (0..wp).map(|n| rd_i32(lp as usize, n * 4).max(0) as usize).collect();
                set_order(hwnd, &o) as isize
            }
            0x1213 => 0,          // HDM_SETHOTDIVIDER: Einfügemarke beim Ziehen gibt es nicht
            0x1214 | 0x1215 => 0, // HDM_SET/GETBITMAPMARGIN
            0x121B => -1,         // HDM_GETFOCUSEDITEM
            0x2005 => hd(hwnd, |h| std::mem::replace(&mut h.unicode, wp != 0)) as isize, // HDM_SETUNICODEFORMAT
            0x2006 => hd(hwnd, |h| h.unicode) as isize,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let x = (lp & 0xFFFF) as i16 as i32;
                let h = hd(hwnd, |h| h.clone());
                match hit(&h, x) {
                    Some((k, true)) if msg == WM_LBUTTONDBLCLK => {
                        notify(hwnd, &i, code(hwnd, HDN_DIVIDERDBLCLICK), k as i32, 0, None);
                    }
                    Some((k, true)) => {
                        let it = h.items[k].clone();
                        if notify(hwnd, &i, code(hwnd, HDN_BEGINTRACK), k as i32, 0, Some((HDI_WIDTH, &it))) == 0 {
                            hd(hwnd, |h| h.track = Some((k, x, it.cx)));
                            SetCapture(hwnd);
                        }
                    }
                    Some((k, false)) if msg == WM_LBUTTONDBLCLK => {
                        notify(hwnd, &i, code(hwnd, HDN_ITEMDBLCLICK), k as i32, 0, None);
                    }
                    Some((k, false)) if i.style & HDS_BUTTONS != 0 => {
                        hd(hwnd, |h| h.pressed = Some(k));
                        SetCapture(hwnd);
                        invalidate(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_MOUSEMOVE => {
                let x = (lp & 0xFFFF) as i16 as i32;
                if let Some((k, x0, cx0)) = hd(hwnd, |h| h.track) {
                    let cx = (cx0 + x - x0).max(0);
                    let mut it = item(hwnd, k).unwrap_or_default();
                    if it.cx != cx {
                        it.cx = cx;
                        if notify(hwnd, &i, code(hwnd, HDN_ITEMCHANGING), k as i32, 0, Some((HDI_WIDTH, &it))) == 0 {
                            update(hwnd, k, |t| t.cx = cx);
                            notify(hwnd, &i, code(hwnd, HDN_ITEMCHANGED), k as i32, 0, Some((HDI_WIDTH, &it)));
                        }
                    }
                }
                0
            }
            WM_LBUTTONUP => {
                let x = (lp & 0xFFFF) as i16 as i32;
                let (track, pressed) = hd(hwnd, |h| (h.track.take(), h.pressed.take()));
                if track.is_some() || pressed.is_some() {
                    ReleaseCapture();
                }
                if let Some((k, _, _)) = track {
                    let it = item(hwnd, k).unwrap_or_default();
                    notify(hwnd, &i, code(hwnd, HDN_ENDTRACK), k as i32, 0, Some((HDI_WIDTH, &it)));
                }
                if let Some(k) = pressed {
                    invalidate(hwnd);
                    let h = hd(hwnd, |h| h.clone());
                    if hit(&h, x).map(|t| t.0) == Some(k) {
                        notify(hwnd, &i, code(hwnd, HDN_ITEMCLICK), k as i32, 0, None);
                    }
                }
                0
            }
            WM_RBUTTONUP => {
                notify_simple(hwnd, &i, NM_RCLICK);
                0
            }
            _ => def_window_proc(hwnd, msg, wp, lp, super::controls::wide()),
        }
    }
}

/// HDITEM des Programms lesen: (Maske, Felder laut Maske)
unsafe fn read_item(p: usize, wide: bool) -> (u32, Item) {
    let mask = rd_i32(p, 0) as u32;
    let mut it = Item { image: -1, cx: 100, ..Default::default() };
    if mask & HDI_WIDTH != 0 {
        it.cx = rd_i32(p, 4);
    }
    if mask & HDI_TEXT != 0 {
        let t = rd_usize(p, HI_TEXT);
        if t == usize::MAX {
            eprintln!("nocta-pe: SysHeader32: LPSTR_TEXTCALLBACK wird nicht unterstützt, Kopf bleibt leer (KI-PE-013)");
        } else {
            it.text = str_in(t, wide).unwrap_or_default();
        }
    }
    if mask & HDI_FORMAT != 0 {
        it.fmt = rd_i32(p, HI_FMT);
        if it.fmt & HDF_OWNERDRAW != 0 {
            eprintln!("nocta-pe: SysHeader32: HDF_OWNERDRAW wird wie ein normaler Kopf gezeichnet (KI-PE-013)");
        }
    }
    if mask & HDI_LPARAM != 0 {
        it.param = rd_usize(p, HI_PARAM) as isize;
    }
    if mask & HDI_IMAGE != 0 {
        it.image = rd_i32(p, HI_IMAGE);
    }
    if mask & HDI_BITMAP != 0 {
        it.hbm = rd_usize(p, HI_HBM);
    }
    (mask, it)
}

/// Gelesene Felder laut Maske übernehmen
fn apply(dst: &mut Item, mask: u32, src: &Item) {
    if mask & HDI_WIDTH != 0 {
        dst.cx = src.cx;
    }
    if mask & HDI_TEXT != 0 {
        dst.text = src.text.clone();
    }
    if mask & HDI_FORMAT != 0 {
        dst.fmt = src.fmt;
    }
    if mask & HDI_LPARAM != 0 {
        dst.param = src.param;
    }
    if mask & HDI_IMAGE != 0 {
        dst.image = src.image;
    }
    if mask & HDI_BITMAP != 0 {
        dst.hbm = src.hbm;
    }
}

unsafe fn write_item(p: usize, it: &Item, pos: usize, wide: bool) {
    let mask = rd_i32(p, 0) as u32;
    if mask & HDI_WIDTH != 0 {
        wr_i32(p, 4, it.cx);
    }
    if mask & HDI_TEXT != 0 {
        str_out(&it.text, rd_usize(p, HI_TEXT), rd_i32(p, HI_CCH), wide);
    }
    if mask & HDI_FORMAT != 0 {
        wr_i32(p, HI_FMT, it.fmt);
    }
    if mask & HDI_LPARAM != 0 {
        wr_usize(p, HI_PARAM, it.param as usize);
    }
    if mask & HDI_IMAGE != 0 {
        wr_i32(p, HI_IMAGE, it.image);
    }
    if mask & HDI_BITMAP != 0 {
        wr_usize(p, HI_HBM, it.hbm);
    }
    if mask & HDI_ORDER != 0 {
        wr_i32(p, HI_ORDER, pos as i32);
    }
}

// ---- Zeichnen -------------------------------------------------------------------------------

/// Sortierpfeil (Dreieck) mit Spitze nach oben oder unten, Mitte bei (cx, cy)
fn arrow(dc: usize, cx: i32, cy: i32, up: bool, c: u32) {
    for r in 0..4 {
        let (y, half) = if up { (cy - 2 + r, r) } else { (cy + 1 - r, r) };
        g::line(dc, cx - half, y, cx + half + 1, y, 1, c);
    }
}

fn draw(dc: usize, i: &Info, h: &Header) {
    let (w, ht) = (i.cw, i.ch);
    g::fill(dc, 0, 0, w, ht, FACE);
    let fg = if super::controls::disabled(i) { TEXT_DISABLED } else { TEXT };
    for (k, l, r) in spans(h) {
        if l >= w {
            break;
        }
        let it = &h.items[k];
        if h.pressed == Some(k) {
            g::fill(dc, l, 0, r, ht, FACE_PRESSED);
        }
        let mut tl = l + 8;
        let mut tr = r - 6;
        if it.fmt & HDF_IMAGE != 0 && h.himl != 0 && it.image >= 0 {
            if let Some((iw, ih)) = super::super::comctl32::icon_size(h.himl) {
                if tl + iw <= tr {
                    super::super::comctl32::draw(h.himl, it.image, dc, tl, (ht - ih) / 2);
                    tl += iw + 4;
                }
            }
        }
        if it.fmt & (HDF_SORTUP | HDF_SORTDOWN) != 0 && tr - tl > 14 {
            arrow(dc, tr - 5, ht / 2, it.fmt & HDF_SORTUP != 0, fg);
            tr -= 14;
        }
        let align = match it.fmt & HDF_JUSTIFYMASK {
            HDF_RIGHT => DT_RIGHT,
            HDF_CENTER => DT_CENTER,
            _ => 0,
        };
        if tr > tl {
            g::text_color(dc, fg);
            g::text(dc, &it.text, tl, 0, tr, ht, DT_SINGLELINE | DT_VCENTER | align);
        }
        g::line(dc, r - 1, 4, r - 1, ht - 4, 1, BORDER);
    }
    g::line(dc, 0, ht - 1, w, ht - 1, 1, BORDER);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdr(widths: &[i32]) -> Header {
        Header {
            items: widths.iter().map(|&cx| Item { cx, ..Default::default() }).collect(),
            order: (0..widths.len()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn trefferpruefung_und_trenner() {
        let mut h = hdr(&[100, 50, 80]);
        assert_eq!(hit(&h, 10), Some((0, false)));
        assert_eq!(hit(&h, 98), Some((0, true)));
        assert_eq!(hit(&h, 120), Some((1, false)));
        assert_eq!(hit(&h, 400), None);
        // Reihenfolge 2, 0, 1
        h.order = vec![2, 0, 1];
        assert_eq!(spans(&h), vec![(2, 0, 80), (0, 80, 180), (1, 180, 230)]);
        assert_eq!(hit(&h, 100), Some((0, false)));
    }
}
