//! Listenansicht `SysListView32` (comctl32, W7).
//!
//! Quellen: Microsoft-Dokumentation (List-View Control Reference: LVM_*, LVN_*, LVITEM,
//! LVCOLUMN, LVFINDINFO, LVHITTESTINFO, NMLISTVIEW, NMITEMACTIVATE, NMLVDISPINFO,
//! NMLVCACHEHINT, NMLVODSTATECHANGE, NMLVFINDITEM, NMLVKEYDOWN, Extended List-View Styles).
//!
//! Umgesetzt: Berichtsansicht mit Spaltenköpfen als echtes Kindfenster (`SysHeader32`,
//! LVM_GETHEADER, LVN_COLUMNCLICK, Breite ziehen, Reihenfolge), virtuelle Listen
//! (LVS_OWNERDATA mit LVN_GETDISPINFO, LVN_ODCACHEHINT, LVN_ODSTATECHANGED, LVN_ODFINDITEM),
//! Texte und Bilder per Rückfrage (LPSTR_TEXTCALLBACK, I_IMAGECALLBACK), Bildlisten
//! (klein/normal/Zustand), Kontrollkästchen (LVS_EX_CHECKBOXES), Mehrfachauswahl mit Umschalt
//! und Strg, Tastatursuche, Sortieren (LVM_SORTITEMS/-EX), Trefferprüfung und Rechtecke,
//! waagerechter und senkrechter Bildlauf, LVS_OWNERDRAWFIXED (WM_DRAWITEM/WM_MEASUREITEM).
//!
//! Nicht umgesetzt (klare Meldung, KI-PE-013): Gruppen, Kacheln, Bearbeiten von Beschriftungen,
//! Hintergrundbilder, NM_CUSTOMDRAW, Ziehen von Elementen (LVN_BEGINDRAG). Die Ansichten
//! Symbol/Kleine Symbole/Liste werden als einspaltige Liste mit Symbol gezeichnet.

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_CENTER, DT_RIGHT, DT_SINGLELINE, DT_VCENTER};
use super::controls::{disabled, font_of, info, invalidate, paint, Info, ACCENT, BORDER, TEXT, TEXT_DISABLED};
use super::header;
use super::nm::{rd_i32, rd_usize, str_in, str_out, wr_i32, wr_usize, Buf, HDR};
use super::*;
use std::collections::BTreeMap;

pub const LISTVIEW_ATOM: u16 = 0xC101;

const WM_NOTIFY: u32 = 0x004E;
const WM_NOTIFYFORMAT: u32 = 0x0055;
const WM_SETFONT: u32 = 0x0030;
const WM_GETDLGCODE: u32 = 0x0087;
const WM_HSCROLL: u32 = 0x0114;
const WM_VSCROLL: u32 = 0x0115;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_DRAWITEM: u32 = 0x002B;
const WM_MEASUREITEM: u32 = 0x002C;
const WM_STYLECHANGED: u32 = 0x007D;
const CLR_NONE: u32 = 0xFFFF_FFFF;
const CLR_DEFAULT: u32 = 0xFF00_0000;

const LVS_TYPEMASK: u32 = 0x3;
const LVS_SINGLESEL: u32 = 0x4;
const LVS_SHOWSELALWAYS: u32 = 0x8;
const LVS_EDITLABELS: u32 = 0x200;
const LVS_OWNERDRAWFIXED: u32 = 0x400;
const LVS_OWNERDATA: u32 = 0x1000;
const LVS_NOCOLUMNHEADER: u32 = 0x4000;
const LVS_NOSORTHEADER: u32 = 0x8000;

const LV_VIEW_ICON: u32 = 0;
const LV_VIEW_DETAILS: u32 = 1;
const LV_VIEW_TILE: u32 = 4;

const LVIF_TEXT: u32 = 0x1;
const LVIF_IMAGE: u32 = 0x2;
const LVIF_PARAM: u32 = 0x4;
const LVIF_STATE: u32 = 0x8;
const LVIF_INDENT: u32 = 0x10;
const LVIF_NORECOMPUTE: u32 = 0x800;
const LVIF_DI_SETITEM: u32 = 0x1000;

const LVIS_FOCUSED: u32 = 0x1;
const LVIS_SELECTED: u32 = 0x2;
const LVIS_STATEIMAGEMASK: u32 = 0xF000;

const LVCF_FMT: u32 = 0x1;
const LVCF_WIDTH: u32 = 0x2;
const LVCF_TEXT: u32 = 0x4;
const LVCF_SUBITEM: u32 = 0x8;
const LVCF_IMAGE: u32 = 0x10;
const LVCF_ORDER: u32 = 0x20;

const LVNI_FOCUSED: u32 = 0x1;
const LVNI_SELECTED: u32 = 0x2;
const LVNI_PREVIOUS: u32 = 0x20;
const LVNI_ABOVE: u32 = 0x100;
const LVNI_BELOW: u32 = 0x200;

const LVS_EX_GRIDLINES: u32 = 0x1;
const LVS_EX_CHECKBOXES: u32 = 0x4;
const LVS_EX_FULLROWSELECT: u32 = 0x20;

const LVIR_BOUNDS: i32 = 0;
const LVIR_ICON: i32 = 1;
const LVIR_LABEL: i32 = 2;

const LVFI_PARAM: u32 = 0x1;
const LVFI_STRING: u32 = 0x2;
const LVFI_PARTIAL: u32 = 0x8;
const LVFI_WRAP: u32 = 0x20;

const I_IMAGECALLBACK: i32 = -1;
const LPSTR_TEXTCALLBACK: usize = usize::MAX;

const NM_CLICK: i32 = -2;
const NM_DBLCLK: i32 = -3;
const NM_RETURN: i32 = -4;
const NM_RCLICK: i32 = -5;
const NM_SETFOCUS: i32 = -7;
const NM_KILLFOCUS: i32 = -8;
const LVN_ITEMCHANGING: i32 = -100;
const LVN_ITEMCHANGED: i32 = -101;
const LVN_INSERTITEM: i32 = -102;
const LVN_DELETEITEM: i32 = -103;
const LVN_DELETEALLITEMS: i32 = -104;
const LVN_COLUMNCLICK: i32 = -108;
const LVN_ODCACHEHINT: i32 = -113;
const LVN_ITEMACTIVATE: i32 = -114;
const LVN_ODSTATECHANGED: i32 = -115;
/// (A, W)
const LVN_GETDISPINFO: (i32, i32) = (-150, -177);
const LVN_ODFINDITEM: (i32, i32) = (-152, -179);
const LVN_KEYDOWN: i32 = -155;

/// LVITEM (64 Bit): mask@0, iItem@4, iSubItem@8, state@12, stateMask@16, pszText@24,
/// cchTextMax@32, iImage@36, lParam@40, iIndent@48
const LI_TEXT: usize = 24;
const LI_CCH: usize = 32;
const LI_IMAGE: usize = 36;
const LI_PARAM: usize = 40;
const LI_INDENT: usize = 48;
const LVITEM_SIZE: usize = 88;
/// LVCOLUMN (64 Bit): mask@0, fmt@4, cx@8, pszText@16, cchTextMax@24, iSubItem@28, iImage@32,
/// iOrder@36
const LC_TEXT: usize = 16;
const LC_CCH: usize = 24;
const LC_SUB: usize = 28;
const LC_IMAGE: usize = 32;
const LC_ORDER: usize = 36;

fn rgb(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}
fn colorref(c: u32) -> u32 {
    rgb(c)
}

#[derive(Clone, Default)]
struct Row {
    /// Text je Unterelement; None = LPSTR_TEXTCALLBACK
    texts: Vec<Option<String>>,
    image: i32,
    param: isize,
    state: u32,
    indent: i32,
}

#[derive(Default)]
struct ListView {
    header: usize,
    /// iSubItem je Spalte (Index wie im Kopf)
    subs: Vec<i32>,
    rows: Vec<Row>,
    /// LVS_OWNERDATA: Anzahl und Zustände (nur Elemente mit Zustand ≠ 0)
    owner: bool,
    count: usize,
    states: BTreeMap<usize, u32>,
    top: usize,
    left: i32,
    ex_style: u32,
    bk: Option<u32>,
    text: Option<u32>,
    text_bk: Option<u32>,
    anchor: usize,
    mark: i32,
    /// LVSIL_NORMAL, LVSIL_SMALL, LVSIL_STATE
    images: [usize; 3],
    unicode: bool,
    view: u32,
    /// Zeilenhöhe aus WM_MEASUREITEM (LVS_OWNERDRAWFIXED), 0 = aus Schrift und Bildliste
    item_h: i32,
    callback_mask: u32,
    hot: i32,
    /// Tastatursuche: bisher getippt, Zeitpunkt
    search: String,
    search_at: Option<std::time::Instant>,
    /// Zuletzt gesetzte Lage der Kopfzeile (x, Breite, Höhe, sichtbar)
    header_geom: (i32, i32, i32, bool),
}

impl ListView {
    fn n(&self) -> usize {
        if self.owner {
            self.count
        } else {
            self.rows.len()
        }
    }
    fn state(&self, k: usize) -> u32 {
        if self.owner {
            self.states.get(&k).copied().unwrap_or(0)
        } else {
            self.rows.get(k).map_or(0, |r| r.state)
        }
    }
    fn set_state(&mut self, k: usize, v: u32) {
        if self.owner {
            if v == 0 {
                self.states.remove(&k);
            } else {
                self.states.insert(k, v);
            }
        } else if let Some(r) = self.rows.get_mut(k) {
            r.state = v;
        }
    }
    fn with_state(&self, want: u32) -> Vec<usize> {
        if self.owner {
            self.states.iter().filter(|(_, &s)| s & want == want).map(|(&k, _)| k).collect()
        } else {
            (0..self.rows.len()).filter(|&k| self.rows[k].state & want == want).collect()
        }
    }
    fn param(&self, k: usize) -> isize {
        if self.owner {
            0
        } else {
            self.rows.get(k).map_or(0, |r| r.param)
        }
    }
    fn report(&self) -> bool {
        self.view == LV_VIEW_DETAILS
    }
}

static LISTVIEWS: Mutex<Option<HashMap<usize, ListView>>> = Mutex::new(None);

fn lv<R>(hwnd: usize, f: impl FnOnce(&mut ListView) -> R) -> R {
    let mut m = LISTVIEWS.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

// ---- Maße -----------------------------------------------------------------------------------

fn text_h(hwnd: usize) -> i32 {
    let dc = g::memory_dc();
    g::select(dc, font_of(hwnd));
    let h = g::text_size(dc, "Ag").1;
    g::delete_dc(dc);
    h
}

fn text_w(hwnd: usize, s: &str) -> i32 {
    let dc = g::memory_dc();
    g::select(dc, font_of(hwnd));
    let w = g::text_size(dc, s).0;
    g::delete_dc(dc);
    w
}

/// Bildliste, die in der aktuellen Ansicht neben dem Text steht
fn icon_list(l: &ListView) -> usize {
    if l.view == LV_VIEW_ICON && l.images[0] != 0 {
        l.images[0]
    } else if l.images[1] != 0 {
        l.images[1]
    } else {
        0
    }
}

fn icon_dim(l: &ListView) -> (i32, i32) {
    match icon_list(l) {
        0 => (0, 0),
        h => super::super::comctl32::icon_size(h).unwrap_or((0, 0)),
    }
}

fn row_height(hwnd: usize) -> i32 {
    let (fixed, ih, checks) = lv(hwnd, |l| (l.item_h, icon_dim(l).1, l.ex_style & LVS_EX_CHECKBOXES != 0));
    if fixed > 0 {
        return fixed;
    }
    let mut h = (text_h(hwnd) + 6).max(ih + 2);
    if checks {
        h = h.max(18);
    }
    h
}

fn header_h(hwnd: usize) -> i32 {
    lv(hwnd, |l| if l.header_geom.3 { l.header_geom.2 } else { 0 })
}

fn per_page(i: &Info, hh: i32, rh: i32) -> usize {
    ((i.ch - hh) / rh).max(1) as usize
}

/// Spalten in Anzeigereihenfolge: (Spalte, iSubItem, links, Breite, Format) – ohne Bildlauf
fn layout_cols(hwnd: usize, i: &Info) -> Vec<(usize, i32, i32, i32, i32)> {
    let (hdr, subs, report) = lv(hwnd, |l| (l.header, l.subs.clone(), l.report()));
    if !report || hdr == 0 || header::count(hdr) == 0 {
        return vec![(0, 0, 0, i.cw.max(1), 0)];
    }
    let mut x = 0;
    header::columns(hdr)
        .into_iter()
        .map(|(k, it)| {
            let l = x;
            x += it.cx.max(0);
            (k, subs.get(k).copied().unwrap_or(k as i32), l, it.cx.max(0), it.fmt)
        })
        .collect()
}

fn total_width(cols: &[(usize, i32, i32, i32, i32)]) -> i32 {
    cols.last().map_or(0, |c| c.2 + c.3)
}

/// Kopfzeile an Bildlauf, Breite und Ansicht anpassen
fn layout_header(hwnd: usize, i: &Info) {
    let (hdr, left, report, old) = lv(hwnd, |l| (l.header, l.left, l.report(), l.header_geom));
    if hdr == 0 {
        return;
    }
    let show = report && i.style & LVS_NOCOLUMNHEADER == 0;
    let h = header::height_for(font_of(hwnd));
    let cols = layout_cols(hwnd, i);
    let w = (total_width(&cols) + 100).max(i.cw + left);
    let geom = (-left, w, h, show);
    if geom == old {
        return;
    }
    lv(hwnd, |l| l.header_geom = geom);
    let flags = 0x0004 | 0x0010 | if show { 0x0040 } else { 0x0080 }; // NOZORDER|NOACTIVATE|SHOW/HIDE
    set_window_pos(hdr, 0, -left, 0, w, h, flags);
}

// ---- Benachrichtigungen ---------------------------------------------------------------------

/// NMITEMACTIVATE (= NMLISTVIEW + uKeyFlags): iItem@24, iSubItem@28, uNewState@32,
/// uOldState@36, uChanged@40, ptAction@44, lParam@56, uKeyFlags@64
#[allow(clippy::too_many_arguments)]
fn notify_lv(hwnd: usize, i: &Info, code: i32, item: i32, sub: i32, new: u32, old: u32, changed: u32, pt: (i32, i32), keys: u32) -> isize {
    if i.parent == 0 {
        return 0;
    }
    let param = if item >= 0 { lv(hwnd, |l| l.param(item as usize)) } else { 0 };
    let nm = Buf::notify(hwnd, i.id, code, 72);
    nm.put_i32(24, item);
    nm.put_i32(28, sub);
    nm.put_i32(32, new as i32);
    nm.put_i32(36, old as i32);
    nm.put_i32(40, changed as i32);
    nm.put_i32(44, pt.0);
    nm.put_i32(48, pt.1);
    nm.put_u64(56, param as u64);
    nm.put_i32(64, keys as i32);
    send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize)
}

fn notify_simple(hwnd: usize, i: &Info, code: i32) -> isize {
    if i.parent == 0 {
        return 0;
    }
    let nm = Buf::notify(hwnd, i.id, code, HDR);
    send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize)
}

fn uni(hwnd: usize, c: (i32, i32)) -> i32 {
    if lv(hwnd, |l| l.unicode) {
        c.1
    } else {
        c.0
    }
}

/// Ergebnis einer Rückfrage beim Elternfenster
struct Disp {
    text: Option<String>,
    image: Option<i32>,
    indent: Option<i32>,
    state: Option<u32>,
}

/// LVN_GETDISPINFO: NMLVDISPINFO = NMHDR + LVITEM (ab 24)
fn dispinfo(hwnd: usize, i: &Info, k: usize, sub: i32, mask: u32) -> Disp {
    let (param, state, cbm, unicode, owner) = lv(hwnd, |l| (l.param(k), l.state(k), l.callback_mask, l.unicode, l.owner));
    let mut out = Disp { text: None, image: None, indent: None, state: None };
    if i.parent == 0 {
        return out;
    }
    let nm = Buf::notify(hwnd, i.id, uni(hwnd, LVN_GETDISPINFO), HDR + LVITEM_SIZE);
    let text = Buf::new(1040);
    let mask = mask | if cbm != 0 && sub == 0 { LVIF_STATE } else { 0 };
    nm.put_i32(HDR, mask as i32);
    nm.put_i32(HDR + 4, k as i32);
    nm.put_i32(HDR + 8, sub);
    nm.put_i32(HDR + 12, state as i32);
    nm.put_i32(HDR + 16, cbm as i32);
    nm.put_u64(HDR + LI_TEXT, text.addr() as u64);
    nm.put_i32(HDR + LI_CCH, 520);
    nm.put_u64(HDR + LI_PARAM, param as u64);
    send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize);
    let m2 = nm.i32_at(HDR) as u32;
    if mask & LVIF_TEXT != 0 {
        let p = nm.u64_at(HDR + LI_TEXT) as usize;
        // SAFETY: unser Puffer oder ein Text des Programms (laut Doku erlaubt)
        out.text = Some(if p == 0 || p == LPSTR_TEXTCALLBACK { String::new() } else { unsafe { str_in(p, unicode) }.unwrap_or_default() });
    }
    if mask & LVIF_IMAGE != 0 {
        out.image = Some(nm.i32_at(HDR + LI_IMAGE));
    }
    if mask & LVIF_INDENT != 0 {
        out.indent = Some(nm.i32_at(HDR + LI_INDENT));
    }
    if mask & LVIF_STATE != 0 {
        out.state = Some(nm.i32_at(HDR + 12) as u32 & cbm);
    }
    // LVIF_DI_SETITEM: Ergebnis behalten (nicht bei virtuellen Listen)
    if m2 & LVIF_DI_SETITEM != 0 && !owner {
        lv(hwnd, |l| {
            if let Some(r) = l.rows.get_mut(k) {
                if let Some(t) = &out.text {
                    set_cell(r, sub.max(0) as usize, Some(t.clone()));
                }
                if let Some(im) = out.image {
                    r.image = im;
                }
            }
        });
    }
    out
}

fn set_cell(row: &mut Row, sub: usize, t: Option<String>) {
    if row.texts.len() <= sub {
        let unset = unset_cell(row);
        row.texts.resize(sub + 1, unset);
    }
    row.texts[sub] = t;
}

/// Nie gesetztes Unterelement: leer. Kommt der Text des Elements selbst per Rückfrage, werden auch
/// seine Unterelemente erfragt (Größe und Datum in 7-Zip und WinSCP).
fn unset_cell(row: &Row) -> Option<String> {
    row.texts.first().is_some_and(|t| t.is_some()).then(String::new)
}
fn cell(row: &Row, sub: i32) -> Option<String> {
    row.texts.get(sub.max(0) as usize).cloned().unwrap_or_else(|| unset_cell(row))
}

/// Text eines Unterelements (mit Rückfrage bei Bedarf)
fn cell_text(hwnd: usize, i: &Info, k: usize, sub: i32) -> String {
    let local = lv(hwnd, |l| {
        if l.owner {
            return None;
        }
        Some(l.rows.get(k).map(|r| cell(r, sub)))
    });
    match local {
        Some(Some(Some(t))) => t,
        Some(None) => String::new(),
        _ => dispinfo(hwnd, i, k, sub, LVIF_TEXT).text.unwrap_or_default(),
    }
}

/// Bild und Einzug von Element k
fn item_image(hwnd: usize, i: &Info, k: usize) -> (i32, i32) {
    let local = lv(hwnd, |l| if l.owner { None } else { l.rows.get(k).map(|r| (r.image, r.indent)) });
    match local {
        Some((im, ind)) if im != I_IMAGECALLBACK => (im, ind),
        Some((_, ind)) => (dispinfo(hwnd, i, k, 0, LVIF_IMAGE).image.unwrap_or(-1), ind),
        None => {
            let d = dispinfo(hwnd, i, k, 0, LVIF_IMAGE | LVIF_INDENT);
            (d.image.unwrap_or(-1), d.indent.unwrap_or(0))
        }
    }
}

/// Zustand ändern mit LVN_ITEMCHANGING/-CHANGED; Fokus ist eindeutig, LVS_SINGLESEL beachtet
fn change_state(hwnd: usize, i: &Info, k: usize, state: u32, mask: u32) -> bool {
    let Some(old) = lv(hwnd, |l| (k < l.n()).then(|| l.state(k))) else { return false };
    let new = (old & !mask) | (state & mask);
    if new == old {
        return true;
    }
    if notify_lv(hwnd, i, LVN_ITEMCHANGING, k as i32, 0, new, old, LVIF_STATE, (0, 0), 0) != 0 {
        return false;
    }
    if new & LVIS_FOCUSED != 0 && old & LVIS_FOCUSED == 0 {
        for f in lv(hwnd, |l| l.with_state(LVIS_FOCUSED)) {
            if f != k {
                change_state(hwnd, i, f, 0, LVIS_FOCUSED);
            }
        }
    }
    if new & LVIS_SELECTED != 0 && old & LVIS_SELECTED == 0 && i.style & LVS_SINGLESEL != 0 {
        for s in lv(hwnd, |l| l.with_state(LVIS_SELECTED)) {
            if s != k {
                change_state(hwnd, i, s, 0, LVIS_SELECTED);
            }
        }
    }
    lv(hwnd, |l| l.set_state(k, new));
    notify_lv(hwnd, i, LVN_ITEMCHANGED, k as i32, 0, new, old, LVIF_STATE, (0, 0), 0);
    true
}

/// Zustand aller Elemente ändern (LVM_SETITEMSTATE mit -1)
fn change_all(hwnd: usize, i: &Info, state: u32, mask: u32) {
    if lv(hwnd, |l| l.owner) {
        // Virtuelle Liste: eine Meldung mit iItem = -1 (wie Windows)
        let n = lv(hwnd, |l| {
            let n = l.count;
            if state & mask == 0 {
                for v in l.states.values_mut() {
                    *v &= !mask;
                }
                l.states.retain(|_, v| *v != 0);
            } else {
                for k in 0..n {
                    let v = (l.state(k) & !mask) | (state & mask);
                    l.set_state(k, v);
                }
            }
            n
        });
        if n > 0 {
            notify_lv(hwnd, i, LVN_ITEMCHANGED, -1, 0, state & mask, 0, LVIF_STATE, (0, 0), 0);
        }
        return;
    }
    let n = lv(hwnd, |l| l.n());
    for k in 0..n {
        change_state(hwnd, i, k, state, mask);
    }
}

/// Nur k auswählen (mit Fokus)
fn select_only(hwnd: usize, i: &Info, k: usize) {
    for s in lv(hwnd, |l| l.with_state(LVIS_SELECTED)) {
        if s != k {
            change_state(hwnd, i, s, 0, LVIS_SELECTED);
        }
    }
    change_state(hwnd, i, k, LVIS_SELECTED | LVIS_FOCUSED, LVIS_SELECTED | LVIS_FOCUSED);
    lv(hwnd, |l| {
        l.anchor = k;
        l.mark = k as i32;
    });
}

/// Bereich anchor..=k auswählen (Umschalt), Fokus auf k
fn select_range(hwnd: usize, i: &Info, k: usize) {
    let (a, owner) = lv(hwnd, |l| (l.anchor.min(l.n().saturating_sub(1)), l.owner));
    let (from, to) = (a.min(k), a.max(k));
    for s in lv(hwnd, |l| l.with_state(LVIS_SELECTED)) {
        if s < from || s > to {
            change_state(hwnd, i, s, 0, LVIS_SELECTED);
        }
    }
    if owner {
        lv(hwnd, |l| {
            for j in from..=to {
                let v = l.state(j) | LVIS_SELECTED;
                l.set_state(j, v);
            }
        });
        if i.parent != 0 {
            // NMLVODSTATECHANGE: iFrom@24, iTo@28, uNewState@32, uOldState@36
            let nm = Buf::notify(hwnd, i.id, LVN_ODSTATECHANGED, 40);
            nm.put_i32(24, from as i32);
            nm.put_i32(28, to as i32);
            nm.put_i32(32, LVIS_SELECTED as i32);
            nm.put_i32(36, 0);
            send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize);
        }
    } else {
        for j in from..=to {
            change_state(hwnd, i, j, LVIS_SELECTED, LVIS_SELECTED);
        }
    }
    change_state(hwnd, i, k, LVIS_FOCUSED, LVIS_FOCUSED);
}

fn focused(hwnd: usize) -> Option<usize> {
    lv(hwnd, |l| l.with_state(LVIS_FOCUSED).first().copied())
}

fn ensure_visible(hwnd: usize, i: &Info, k: usize) {
    let page = per_page(i, header_h(hwnd), row_height(hwnd));
    lv(hwnd, |l| {
        if k < l.top {
            l.top = k;
        } else if k >= l.top + page {
            l.top = k + 1 - page;
        }
    });
}

fn sync_scrollbars(hwnd: usize, i: &Info) {
    let rh = row_height(hwnd);
    let page = per_page(i, header_h(hwnd), rh);
    let cols = layout_cols(hwnd, i);
    let total = total_width(&cols);
    let (n, top, left, report) = lv(hwnd, |l| {
        let n = l.n();
        l.top = l.top.min(n.saturating_sub(page));
        l.left = if l.report() { l.left.clamp(0, (total - i.cw).max(0)) } else { 0 };
        (n, l.top, l.left, l.report())
    });
    super::scroll::set_info(hwnd, 1, 0, n.max(1) as i32 - 1, page as u32, top as i32, false);
    if report {
        super::scroll::set_info(hwnd, 0, 0, total.max(1) - 1, i.cw.max(1) as u32, left, false);
    } else {
        super::scroll::set_info(hwnd, 0, 0, 0, 1, 0, false);
    }
}

// ---- Trefferprüfung -------------------------------------------------------------------------

/// Teile der ersten Spalte einer Zeile: (Kästchen, Symbol, Text) als (links, rechts)
struct ItemParts {
    check: Option<(i32, i32)>,
    icon: Option<(i32, i32)>,
    label: (i32, i32),
}

fn item_parts(l: &ListView, col_left: i32, col_w: i32, indent: i32) -> ItemParts {
    let mut x = col_left + 2;
    let check = (l.ex_style & LVS_EX_CHECKBOXES != 0).then(|| {
        let r = (x + 2, x + 16);
        x += 18;
        r
    });
    let (iw, _) = icon_dim(l);
    x += indent.max(0) * iw.max(16);
    let icon = (iw > 0).then(|| {
        let r = (x, x + iw);
        x += iw + 2;
        r
    });
    ItemParts { check, icon, label: (x, (col_left + col_w).max(x)) }
}

/// Element und Spalte unter (x, y) im Client: (Element, Spalte in Kopf-Index, Teil-Flags)
fn hit_test(hwnd: usize, i: &Info, x: i32, y: i32) -> (Option<usize>, Option<usize>, u32) {
    let hh = header_h(hwnd);
    let rh = row_height(hwnd);
    let cols = layout_cols(hwnd, i);
    let (top, left, n) = lv(hwnd, |l| (l.top, l.left, l.n()));
    if y < hh {
        return (None, None, 0x8); // LVHT_ABOVE
    }
    let k = top + ((y - hh) / rh) as usize;
    if k >= n {
        return (None, None, 0x1); // LVHT_NOWHERE
    }
    let xs = x + left;
    let col = cols.iter().find(|c| xs >= c.2 && xs < c.2 + c.3);
    let Some(&(c, sub, cl, cw, _)) = col else { return (Some(k), None, 0x1) };
    if sub != 0 {
        return (Some(k), Some(c), 0x4); // LVHT_ONITEMLABEL (Unterelement)
    }
    let p = lv(hwnd, |l| item_parts(l, cl, cw, 0));
    let flags = if p.check.is_some_and(|(a, b)| xs >= a && xs < b) {
        0x8 // LVHT_ONITEMSTATEICON
    } else if p.icon.is_some_and(|(a, b)| xs >= a && xs < b) {
        0x2 // LVHT_ONITEMICON
    } else {
        0x4
    };
    (Some(k), Some(c), flags)
}

/// Rechteck einer Zeile, Spalte bzw. eines Teils der ersten Spalte (Client-Koordinaten)
fn item_rect(hwnd: usize, i: &Info, k: usize, col: Option<usize>, code: i32) -> Option<(i32, i32, i32, i32)> {
    let hh = header_h(hwnd);
    let rh = row_height(hwnd);
    let cols = layout_cols(hwnd, i);
    let (top, left, n) = lv(hwnd, |l| (l.top, l.left, l.n()));
    if k >= n {
        return None;
    }
    let y = hh + (k as i64 - top as i64) as i32 * rh;
    let total = total_width(&cols).max(i.cw);
    let first = cols.iter().find(|c| c.1 == 0).or(cols.first()).copied()?;
    let target = match col {
        Some(c) => *cols.iter().find(|x| x.0 == c)?,
        None => first,
    };
    let (_, sub, cl, cw, _) = target;
    let (l0, r0) = if col.is_none() && code == LVIR_BOUNDS {
        (0, total)
    } else if sub == 0 && code != LVIR_BOUNDS {
        let p = lv(hwnd, |l| item_parts(l, cl, cw, 0));
        match code {
            LVIR_ICON => p.icon.unwrap_or((p.label.0, p.label.0)),
            LVIR_LABEL => p.label,
            _ => (p.icon.map_or(p.label.0, |i| i.0), p.label.1),
        }
    } else {
        (cl, cl + cw)
    };
    Some((l0 - left, y, r0 - left, y + rh))
}

// ---- Fensterprozedur ------------------------------------------------------------------------

pub extern "win64" fn listview_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        return create(hwnd, &i);
    }
    if msg == WM_DESTROY {
        delete_all(hwnd, &i);
    }
    if msg == WM_SETFONT {
        let hdr = lv(hwnd, |l| l.header);
        if hdr != 0 {
            send(hdr, WM_SETFONT, wp, 0);
        }
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        match msg {
            WM_NCDESTROY => {
                if let Some(m) = LISTVIEWS.lock().unwrap().as_mut() {
                    m.remove(&hwnd);
                }
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                notify_simple(hwnd, &i, if msg == WM_SETFOCUS { NM_SETFOCUS } else { NM_KILLFOCUS });
                invalidate(hwnd);
            }
            WM_SETFONT => {
                lv(hwnd, |l| l.header_geom = (0, 0, 0, false));
                layout_header(hwnd, &i);
            }
            _ => {}
        }
        return r;
    }
    // SAFETY: Zeiger in lParam kommen vom Programm laut Nachrichtendefinition (64-Bit-Form;
    // 32-Bit-Programme bekommen sie über wow32 umgesetzt)
    let r = unsafe { handle(hwnd, &i, msg, wp, lp) };
    match r {
        Handled::Redraw(v) => {
            invalidate(hwnd);
            v
        }
        Handled::Quiet(v) => v,
    }
}

enum Handled {
    Redraw(isize),
    Quiet(isize),
}
use Handled::{Quiet, Redraw};

fn create(hwnd: usize, i: &Info) -> isize {
    if i.style & LVS_EDITLABELS != 0 {
        eprintln!("nocta-pe: SysListView32: Bearbeiten von Beschriftungen (LVS_EDITLABELS) wird nicht unterstützt (KI-PE-013)");
    }
    let unicode = super::controls::wide();
    let view = i.style & LVS_TYPEMASK;
    let view = match view {
        0 => LV_VIEW_ICON,
        1 => LV_VIEW_DETAILS,
        v => v, // LVS_SMALLICON 2 = LV_VIEW_SMALLICON, LVS_LIST 3 = LV_VIEW_LIST
    };
    if view != LV_VIEW_DETAILS {
        eprintln!("nocta-pe: SysListView32: Symbol-/Listenansicht wird einspaltig gezeichnet (KI-PE-013)");
    }
    lv(hwnd, |l| {
        l.unicode = unicode;
        l.owner = i.style & LVS_OWNERDATA != 0;
        l.view = view;
        l.mark = -1;
        l.hot = -1;
    });
    // Kopfzeile als Kindfenster (Windows: Kennung 0)
    let hstyle = WS_CHILD | if i.style & LVS_NOSORTHEADER == 0 { 0x2 } else { 0 }; // HDS_BUTTONS
                                                                                   // SAFETY: eingebaute Klasse, gültiges Elternfenster
    let hdr =
        unsafe { create_window(0, Ok("sysheader32".into()), String::new(), hstyle, 0, 0, i.cw.max(1), 1, hwnd, 0, 0, 0, unicode, 0, 0) };
    if hdr != 0 {
        header::set_unicode(hdr, unicode);
        send(hdr, WM_SETFONT, font_of(hwnd), 0);
    }
    lv(hwnd, |l| l.header = hdr);
    if i.style & LVS_OWNERDRAWFIXED != 0 && i.parent != 0 {
        // MEASUREITEMSTRUCT (64 Bit): CtlType, CtlID, itemID, itemWidth, itemHeight, itemData@24
        let m = Buf::new(32);
        m.put_i32(0, 102); // ODT_LISTVIEW
        m.put_i32(4, i.id as i32);
        m.put_i32(12, i.cw);
        m.put_i32(16, text_h(hwnd) + 6);
        send(i.parent, WM_MEASUREITEM, i.id, m.addr() as isize);
        let h = m.i32_at(16);
        lv(hwnd, |l| l.item_h = h.max(1));
    }
    layout_header(hwnd, i);
    0
}

/// Alle Elemente entfernen, mit LVN_DELETEALLITEMS bzw. LVN_DELETEITEM je Element
fn delete_all(hwnd: usize, i: &Info) {
    let (n, owner) = lv(hwnd, |l| (l.n(), l.owner));
    if n > 0 {
        let skip = notify_lv(hwnd, i, LVN_DELETEALLITEMS, -1, 0, 0, 0, 0, (0, 0), 0) != 0;
        if !skip && !owner {
            for k in (0..n).rev() {
                notify_lv(hwnd, i, LVN_DELETEITEM, k as i32, 0, 0, 0, 0, (0, 0), 0);
            }
        }
    }
    lv(hwnd, |l| {
        l.rows.clear();
        l.count = 0;
        l.states.clear();
        l.top = 0;
    });
}

unsafe fn handle(hwnd: usize, i: &Info, msg: u32, wp: usize, lp: isize) -> Handled {
    let wide_msg = |a: u32| msg != a;
    match msg {
        WM_ERASEBKGND => Quiet(1),
        WM_GETDLGCODE => Quiet(0x0001 | 0x0080), // DLGC_WANTARROWS | DLGC_WANTCHARS
        WM_NOTIFYFORMAT => {
            if lp == 4 && i.parent != 0 {
                let f = send(i.parent, WM_NOTIFYFORMAT, hwnd, 3);
                if f == 1 || f == 2 {
                    lv(hwnd, |l| l.unicode = f == 2);
                }
            }
            Quiet(if lv(hwnd, |l| l.unicode) { 2 } else { 1 })
        }
        WM_SIZE => {
            layout_header(hwnd, i);
            Quiet(def_window_proc(hwnd, msg, wp, lp, super::controls::wide()))
        }
        WM_STYLECHANGED => {
            if wp as i32 == -16 {
                // GWL_STYLE: Ansicht aus dem neuen Stil
                let v = match i.style & LVS_TYPEMASK {
                    0 => LV_VIEW_ICON,
                    v => v,
                };
                lv(hwnd, |l| l.view = v);
                layout_header(hwnd, i);
            }
            Redraw(0)
        }
        WM_PAINT => {
            paint_listview(hwnd, i);
            Quiet(0)
        }
        WM_NOTIFY => Quiet(header_notify(hwnd, i, wp, lp)),
        0x1000 => Quiet(lv(hwnd, |l| l.bk.map_or(colorref(0xFFFFFF), colorref)) as isize), // LVM_GETBKCOLOR
        0x1001 => {
            lv(hwnd, |l| l.bk = (lp as u32 != CLR_NONE).then(|| rgb(lp as u32)));
            Redraw(1)
        }
        0x1002 => Quiet(lv(hwnd, |l| l.images.get(wp).copied().unwrap_or(0)) as isize), // LVM_GETIMAGELIST
        0x1003 => {
            // LVM_SETIMAGELIST: Rückgabe die vorige Liste
            let old = lv(hwnd, |l| l.images.get_mut(wp).map(|s| std::mem::replace(s, lp as usize)).unwrap_or(0));
            Redraw(old as isize)
        }
        0x1004 => Quiet(lv(hwnd, |l| l.n()) as isize), // LVM_GETITEMCOUNT
        0x1005 | 0x104B => Quiet(get_item(hwnd, i, lp as usize, wide_msg(0x1005))),
        0x1006 | 0x104C => Redraw(set_item(hwnd, i, lp as usize, wide_msg(0x1006))),
        0x1007 | 0x104D => Redraw(insert_item(hwnd, i, lp as usize, wide_msg(0x1007))),
        0x1008 => Redraw(delete_item(hwnd, i, wp)),
        0x1009 => {
            delete_all(hwnd, i);
            Redraw(1)
        }
        0x100A => Quiet(lv(hwnd, |l| l.callback_mask) as isize), // LVM_GETCALLBACKMASK
        0x100B => {
            lv(hwnd, |l| l.callback_mask = wp as u32);
            Redraw(1)
        }
        0x100C => Quiet(next_item(hwnd, wp as isize, lp as u32)),
        0x100D | 0x1053 => Quiet(find_item(hwnd, i, wp as isize, lp as usize, wide_msg(0x100D))),
        0x100E => {
            // LVM_GETITEMRECT: RECT.left = Teil
            if lp == 0 {
                return Quiet(0);
            }
            let code = rd_i32(lp as usize, 0);
            Quiet(put_rect(lp as usize, item_rect(hwnd, i, wp, None, code)))
        }
        0x1010 => {
            // LVM_GETITEMPOSITION
            let r = item_rect(hwnd, i, wp, None, LVIR_BOUNDS);
            if let (Some(r), true) = (r, lp != 0) {
                wr_i32(lp as usize, 0, r.0);
                wr_i32(lp as usize, 4, r.1);
                Quiet(1)
            } else {
                Quiet(0)
            }
        }
        0x100F => Quiet(0), // LVM_SETITEMPOSITION: nur in Symbolansichten
        0x1011 | 0x1057 => Quiet(str_in(lp as usize, wide_msg(0x1011)).map_or(0, |s| text_w(hwnd, &s)) as isize), // LVM_GETSTRINGWIDTH
        0x1012 | 0x1039 => {
            // LVM_HITTEST / LVM_SUBITEMHITTEST: LVHITTESTINFO { pt, flags, iItem, iSubItem }
            if lp == 0 {
                return Quiet(-1);
            }
            let (x, y) = (rd_i32(lp as usize, 0), rd_i32(lp as usize, 4));
            let (k, c, flags) = hit_test(hwnd, i, x, y);
            wr_i32(lp as usize, 8, flags as i32);
            wr_i32(lp as usize, 12, k.map_or(-1, |k| k as i32));
            if msg == 0x1039 {
                wr_i32(lp as usize, 16, c.map_or(-1, |c| c as i32));
            }
            Quiet(k.map_or(-1, |k| k as isize))
        }
        0x1013 => {
            // LVM_ENSUREVISIBLE
            if wp < lv(hwnd, |l| l.n()) {
                ensure_visible(hwnd, i, wp);
                Redraw(1)
            } else {
                Quiet(0)
            }
        }
        0x1014 => {
            // LVM_SCROLL: dx, dy in Pixeln (senkrecht in Zeilen gerundet)
            let rh = row_height(hwnd);
            let (dx, dy) = (wp as i32, lp as i32);
            lv(hwnd, |l| {
                l.top = (l.top as i64 + (dy / rh) as i64).max(0) as usize;
                l.left = (l.left + dx).max(0);
            });
            sync_scrollbars(hwnd, i);
            layout_header(hwnd, i);
            Redraw(1)
        }
        0x1015 | 0x102A => Redraw(1), // LVM_REDRAWITEMS, LVM_UPDATE
        0x1016 => Quiet(0),           // LVM_ARRANGE: nur in Symbolansichten
        0x1017 | 0x1076 => {
            eprintln!("nocta-pe: SysListView32: LVM_EDITLABEL wird nicht unterstützt (KI-PE-013)");
            Quiet(0)
        }
        0x1018 => Quiet(0), // LVM_GETEDITCONTROL: kein Bearbeitungsfeld
        0x1019 | 0x105F => Quiet(get_column(hwnd, wp, lp as usize, wide_msg(0x1019))),
        0x101A | 0x1060 => Redraw(set_column(hwnd, i, wp, lp as usize, wide_msg(0x101A))),
        0x101B | 0x1061 => Redraw(insert_column(hwnd, i, wp, lp as usize, wide_msg(0x101B))),
        0x101C => {
            // LVM_DELETECOLUMN
            let hdr = lv(hwnd, |l| l.header);
            let ok = header::delete(hdr, wp);
            if ok {
                lv(hwnd, |l| {
                    if wp < l.subs.len() {
                        l.subs.remove(wp);
                    }
                });
                lv(hwnd, |l| l.header_geom = (0, 0, 0, false));
                layout_header(hwnd, i);
            }
            Redraw(ok as isize)
        }
        0x101D => Quiet(header::item(lv(hwnd, |l| l.header), wp).map_or(0, |c| c.cx) as isize), // LVM_GETCOLUMNWIDTH
        0x101E => Redraw(set_column_width(hwnd, i, wp, lp as i32)),
        0x101F => Quiet(lv(hwnd, |l| l.header) as isize), // LVM_GETHEADER
        0x1021 => Quiet(0),                               // LVM_CREATEDRAGIMAGE
        0x1022 => Quiet(0),                               // LVM_GETVIEWRECT: nur in Symbolansichten
        0x1023 => Quiet(lv(hwnd, |l| l.text.map_or(colorref(TEXT), colorref)) as isize),
        0x1024 => {
            lv(hwnd, |l| l.text = (lp as u32 != CLR_DEFAULT).then(|| rgb(lp as u32)));
            Redraw(1)
        }
        0x1025 => Quiet(lv(hwnd, |l| l.text_bk.map_or(CLR_NONE, colorref)) as isize),
        0x1026 => {
            lv(hwnd, |l| l.text_bk = (lp as u32 != CLR_NONE).then(|| rgb(lp as u32)));
            Redraw(1)
        }
        0x1027 => Quiet(lv(hwnd, |l| l.top) as isize), // LVM_GETTOPINDEX
        0x1028 => Quiet(per_page(i, header_h(hwnd), row_height(hwnd)) as isize), // LVM_GETCOUNTPERPAGE
        0x1029 => Quiet(0),                            // LVM_GETORIGIN: in Bericht/Liste FALSE
        0x102B => {
            // LVM_SETITEMSTATE: wParam = Index oder -1 (alle)
            if lp == 0 {
                return Quiet(0);
            }
            let (state, mask) = (rd_i32(lp as usize, 12) as u32, rd_i32(lp as usize, 16) as u32);
            if wp as isize == -1 {
                change_all(hwnd, i, state, mask);
            } else if !change_state(hwnd, i, wp, state, mask) {
                return Quiet(0);
            }
            if state & mask & LVIS_SELECTED != 0 && wp as isize != -1 {
                lv(hwnd, |l| l.mark = wp as i32);
            }
            Redraw(1)
        }
        0x102C => Quiet(lv(hwnd, |l| (l.state(wp) & lp as u32) as isize)), // LVM_GETITEMSTATE
        0x102D | 0x1073 => {
            // LVM_GETITEMTEXTA/W: Rückgabe Länge
            if lp == 0 || wp >= lv(hwnd, |l| l.n()) {
                return Quiet(0);
            }
            let sub = rd_i32(lp as usize, 8);
            let t = cell_text(hwnd, i, wp, sub);
            Quiet(str_out(&t, rd_usize(lp as usize, LI_TEXT), rd_i32(lp as usize, LI_CCH), wide_msg(0x102D)) as isize)
        }
        0x102E | 0x1074 => {
            // LVM_SETITEMTEXTA/W
            if lp == 0 || lv(hwnd, |l| l.owner) {
                return Quiet(0);
            }
            let sub = rd_i32(lp as usize, 8).max(0) as usize;
            let t = text_arg(rd_usize(lp as usize, LI_TEXT), wide_msg(0x102E));
            Redraw(lv(hwnd, |l| match l.rows.get_mut(wp) {
                Some(r) => {
                    set_cell(r, sub, t);
                    1
                }
                None => 0,
            }))
        }
        0x102F => {
            // LVM_SETITEMCOUNT: bei virtuellen Listen die Anzahl, sonst nur Vorbelegung
            lv(hwnd, |l| {
                if l.owner {
                    l.count = wp;
                    l.states.retain(|&k, _| k < wp);
                    if lp & 0x2 == 0 {
                        // ohne LVSICF_NOSCROLL wieder nach oben, falls außerhalb
                        l.top = l.top.min(wp.saturating_sub(1));
                    }
                } else {
                    l.rows.reserve(wp.saturating_sub(l.rows.len()));
                }
            });
            Redraw(1)
        }
        0x1030 | 0x1051 => Redraw(sort_items(hwnd, wp, lp as usize, msg == 0x1051)),
        0x1032 => Quiet(lv(hwnd, |l| l.with_state(LVIS_SELECTED).len()) as isize), // LVM_GETSELECTEDCOUNT
        0x1033 => Quiet(((row_height(hwnd) as isize) << 16) | 16),                 // LVM_GETITEMSPACING
        0x1034 | 0x1075 => Quiet(0),                                               // LVM_GETISEARCHSTRING
        0x1035 => Quiet((64 << 16) | 64),                                          // LVM_SETICONSPACING: ohne Wirkung im Bericht
        0x1036 => {
            // LVM_SETEXTENDEDLISTVIEWSTYLE: wParam Maske (0 = alle), lParam Stil
            let mask = if wp == 0 { u32::MAX } else { wp as u32 };
            let (old, new) = lv(hwnd, |l| {
                let old = l.ex_style;
                l.ex_style = (l.ex_style & !mask) | (lp as u32 & mask);
                (old, l.ex_style)
            });
            if new & LVS_EX_CHECKBOXES != 0 && old & LVS_EX_CHECKBOXES == 0 {
                // Windows gibt allen Elementen das Bild „nicht angekreuzt“
                lv(hwnd, |l| {
                    for k in 0..l.n() {
                        let s = l.state(k);
                        if s & LVIS_STATEIMAGEMASK == 0 {
                            l.set_state(k, s | 0x1000);
                        }
                    }
                });
            }
            let unsupported =
                new & !(LVS_EX_GRIDLINES | LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | 0x10 | 0x400 | 0x8000 | 0x10000 | 0x4000);
            if unsupported & (0x40 | 0x80 | 0x800 | 0x100 | 0x200) != 0 {
                // ONECLICKACTIVATE, TWOCLICKACTIVATE, UNDERLINEHOT, FLATSB, REGIONAL
                eprintln!("nocta-pe: SysListView32: erweiterter Stil {unsupported:#x} wird teilweise nicht umgesetzt (KI-PE-013)");
            }
            Redraw(old as isize)
        }
        0x1037 => Quiet(lv(hwnd, |l| l.ex_style) as isize), // LVM_GETEXTENDEDLISTVIEWSTYLE
        0x1038 => {
            // LVM_GETSUBITEMRECT: RECT.top = Spalte, RECT.left = Teil
            if lp == 0 {
                return Quiet(0);
            }
            let (sub, code) = (rd_i32(lp as usize, 4), rd_i32(lp as usize, 0));
            let col = if sub == 0 && code == LVIR_BOUNDS { None } else { Some(sub.max(0) as usize) };
            let r = if sub == 0 && code == LVIR_BOUNDS {
                item_rect(hwnd, i, wp, None, LVIR_BOUNDS)
            } else {
                item_rect(hwnd, i, wp, col, if sub == 0 { code } else { LVIR_BOUNDS })
            };
            Quiet(put_rect(lp as usize, r))
        }
        0x103A => {
            // LVM_SETCOLUMNORDERARRAY
            if lp == 0 {
                return Quiet(0);
            }
            let o: Vec<usize> = (0..wp).map(|n| rd_i32(lp as usize, n * 4).max(0) as usize).collect();
            let ok = header::set_order(lv(hwnd, |l| l.header), &o);
            Redraw(ok as isize)
        }
        0x103B => {
            // LVM_GETCOLUMNORDERARRAY
            let o = header::order(lv(hwnd, |l| l.header));
            if lp == 0 || wp < o.len() {
                return Quiet(0);
            }
            for (n, k) in o.iter().enumerate() {
                wr_i32(lp as usize, n * 4, *k as i32);
            }
            Quiet(1)
        }
        0x103C => Quiet(lv(hwnd, |l| std::mem::replace(&mut l.hot, wp as i32)) as isize), // LVM_SETHOTITEM
        0x103D => Quiet(lv(hwnd, |l| l.hot) as isize),
        0x1042 => Quiet(lv(hwnd, |l| l.mark) as isize), // LVM_GETSELECTIONMARK
        0x1043 => Quiet(lv(hwnd, |l| std::mem::replace(&mut l.mark, lp as i32)) as isize),
        0x1044 | 0x108A => {
            eprintln!("nocta-pe: SysListView32: Hintergrundbilder werden nicht unterstützt (KI-PE-013)");
            Quiet(0)
        }
        0x1047 | 0x1048 => Quiet(-1), // LVM_SET/GETHOVERTIME: Vorgabe
        0x104A | 0x104E => Quiet(0),  // LVM_SETTOOLTIPS/GETTOOLTIPS: keine Quickinfo-Fenster
        0x108C => Redraw(0),          // LVM_SETSELECTEDCOLUMN: ohne Hervorhebung
        0x108E => {
            // LVM_SETVIEW
            let v = wp as u32;
            if v > 4 {
                return Quiet(-1);
            }
            if v == LV_VIEW_TILE {
                eprintln!("nocta-pe: SysListView32: Kachelansicht wird als Liste gezeichnet (KI-PE-013)");
            }
            lv(hwnd, |l| l.view = v);
            layout_header(hwnd, i);
            Redraw(1)
        }
        0x108F => Quiet(lv(hwnd, |l| l.view) as isize), // LVM_GETVIEW
        0x109D => {
            // LVM_ENABLEGROUPVIEW
            if wp != 0 {
                eprintln!("nocta-pe: SysListView32: Gruppen werden nicht unterstützt (KI-PE-013)");
                Quiet(-1)
            } else {
                Quiet(0)
            }
        }
        0x1091 => {
            eprintln!("nocta-pe: SysListView32: Gruppen werden nicht unterstützt (KI-PE-013)");
            Quiet(-1)
        }
        0x10A0 | 0x10AF => Quiet(0), // LVM_REMOVEALLGROUPS, LVM_ISGROUPVIEWENABLED
        0x10AD => Quiet(0),          // LVM_SETINFOTIP
        0x10B6 => {
            // LVM_ISITEMVISIBLE
            let page = per_page(i, header_h(hwnd), row_height(hwnd));
            Quiet(lv(hwnd, |l| wp < l.n() && wp >= l.top && wp < l.top + page) as isize)
        }
        0x2005 => Quiet(lv(hwnd, |l| std::mem::replace(&mut l.unicode, wp != 0)) as isize), // LVM_SETUNICODEFORMAT
        0x2006 => Quiet(lv(hwnd, |l| l.unicode) as isize),
        WM_VSCROLL => {
            let page = per_page(i, header_h(hwnd), row_height(hwnd));
            lv(hwnd, |l| {
                let max = l.n().saturating_sub(page) as i32;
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
            Redraw(0)
        }
        WM_HSCROLL => {
            let total = total_width(&layout_cols(hwnd, i));
            let max = (total - i.cw).max(0);
            lv(hwnd, |l| {
                let x = l.left;
                let nx = match wp & 0xFFFF {
                    0 => x - 16,
                    1 => x + 16,
                    2 => x - i.cw,
                    3 => x + i.cw,
                    4 | 5 => ((wp >> 16) & 0xFFFF) as i32,
                    6 => 0,
                    7 => max,
                    _ => x,
                };
                l.left = nx.clamp(0, max);
            });
            layout_header(hwnd, i);
            Redraw(0)
        }
        WM_MOUSEWHEEL => {
            let d = ((wp >> 16) & 0xFFFF) as i16 as i32;
            let page = per_page(i, header_h(hwnd), row_height(hwnd));
            lv(hwnd, |l| {
                let max = l.n().saturating_sub(page) as i32;
                l.top = (l.top as i32 - d.signum() * 3).clamp(0, max.max(0)) as usize;
            });
            Redraw(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONDBLCLK => {
            mouse(hwnd, i, msg, wp, lp);
            Redraw(0)
        }
        WM_RBUTTONUP => Quiet(0), // WM_CONTEXTMENU kam schon beim Drücken (wie Windows)
        WM_KEYDOWN => {
            key(hwnd, i, wp, lp);
            Redraw(0)
        }
        WM_CHAR => {
            type_search(hwnd, i, wp as u32);
            Redraw(0)
        }
        _ => Quiet(def_window_proc(hwnd, msg, wp, lp, super::controls::wide())),
    }
}

unsafe fn put_rect(p: usize, r: Option<(i32, i32, i32, i32)>) -> isize {
    let Some((l, t, rr, b)) = r else { return 0 };
    for (o, v) in [l, t, rr, b].into_iter().enumerate() {
        wr_i32(p, o * 4, v);
    }
    1
}

/// Text aus LVITEM/LVCOLUMN: None = LPSTR_TEXTCALLBACK
unsafe fn text_arg(p: usize, wide: bool) -> Option<String> {
    if p == LPSTR_TEXTCALLBACK {
        return None;
    }
    Some(str_in(p, wide).unwrap_or_default())
}

// ---- Elemente -------------------------------------------------------------------------------

unsafe fn get_item(hwnd: usize, i: &Info, p: usize, wide: bool) -> isize {
    if p == 0 {
        return 0;
    }
    let mask = rd_i32(p, 0) as u32;
    let k = rd_i32(p, 4);
    let sub = rd_i32(p, 8);
    if k < 0 || k as usize >= lv(hwnd, |l| l.n()) {
        return 0;
    }
    let k = k as usize;
    if mask & LVIF_TEXT != 0 {
        let callback = lv(hwnd, |l| l.owner || cell(&l.rows[k], sub).is_none());
        if callback && mask & LVIF_NORECOMPUTE != 0 {
            wr_usize(p, LI_TEXT, LPSTR_TEXTCALLBACK);
        } else {
            let t = cell_text(hwnd, i, k, sub);
            str_out(&t, rd_usize(p, LI_TEXT), rd_i32(p, LI_CCH), wide);
        }
    }
    if mask & (LVIF_IMAGE | LVIF_INDENT) != 0 && sub == 0 {
        let (im, ind) = item_image(hwnd, i, k);
        if mask & LVIF_IMAGE != 0 {
            wr_i32(p, LI_IMAGE, im);
        }
        if mask & LVIF_INDENT != 0 {
            wr_i32(p, LI_INDENT, ind);
        }
    }
    if mask & LVIF_PARAM != 0 {
        wr_usize(p, LI_PARAM, lv(hwnd, |l| l.param(k)) as usize);
    }
    if mask & LVIF_STATE != 0 {
        let sm = rd_i32(p, 16) as u32;
        wr_i32(p, 12, (lv(hwnd, |l| l.state(k)) & sm) as i32);
    }
    1
}

unsafe fn set_item(hwnd: usize, i: &Info, p: usize, wide: bool) -> isize {
    if p == 0 {
        return 0;
    }
    let mask = rd_i32(p, 0) as u32;
    let k = rd_i32(p, 4);
    let sub = rd_i32(p, 8);
    let (n, owner) = lv(hwnd, |l| (l.n(), l.owner));
    if k < 0 || k as usize >= n {
        return 0;
    }
    let k = k as usize;
    if !owner {
        if mask & LVIF_TEXT != 0 {
            let t = text_arg(rd_usize(p, LI_TEXT), wide);
            lv(hwnd, |l| set_cell(&mut l.rows[k], sub.max(0) as usize, t));
        }
        if sub == 0 {
            lv(hwnd, |l| {
                let r = &mut l.rows[k];
                if mask & LVIF_PARAM != 0 {
                    r.param = rd_usize(p, LI_PARAM) as isize;
                }
                if mask & LVIF_IMAGE != 0 {
                    r.image = rd_i32(p, LI_IMAGE);
                }
                if mask & LVIF_INDENT != 0 {
                    r.indent = rd_i32(p, LI_INDENT);
                }
            });
        }
    }
    if mask & LVIF_STATE != 0 {
        change_state(hwnd, i, k, rd_i32(p, 12) as u32, rd_i32(p, 16) as u32);
    }
    1
}

unsafe fn insert_item(hwnd: usize, i: &Info, p: usize, wide: bool) -> isize {
    if p == 0 {
        return -1;
    }
    let mask = rd_i32(p, 0) as u32;
    let k = rd_i32(p, 4);
    if rd_i32(p, 8) != 0 {
        return -1;
    }
    let at = if lv(hwnd, |l| l.owner) {
        // Virtuelle Liste: nur die Anzahl wächst
        lv(hwnd, |l| {
            let at = (k.max(0) as usize).min(l.count);
            l.count += 1;
            let moved: Vec<(usize, u32)> = l.states.range(at..).map(|(&a, &b)| (a, b)).collect();
            for (a, _) in &moved {
                l.states.remove(a);
            }
            for (a, b) in moved {
                l.states.insert(a + 1, b);
            }
            at
        })
    } else {
        let text = if mask & LVIF_TEXT != 0 { text_arg(rd_usize(p, LI_TEXT), wide) } else { Some(String::new()) };
        let checks = lv(hwnd, |l| l.ex_style & LVS_EX_CHECKBOXES != 0);
        let mut state = if mask & LVIF_STATE != 0 { rd_i32(p, 12) as u32 & rd_i32(p, 16) as u32 } else { 0 };
        if checks && state & LVIS_STATEIMAGEMASK == 0 {
            state |= 0x1000;
        }
        let row = Row {
            texts: vec![text],
            image: if mask & LVIF_IMAGE != 0 { rd_i32(p, LI_IMAGE) } else { 0 },
            param: if mask & LVIF_PARAM != 0 { rd_usize(p, LI_PARAM) as isize } else { 0 },
            state: state & !(LVIS_FOCUSED | LVIS_SELECTED),
            indent: if mask & LVIF_INDENT != 0 { rd_i32(p, LI_INDENT) } else { 0 },
        };
        let at = lv(hwnd, |l| {
            let at = (k.max(0) as usize).min(l.rows.len());
            l.rows.insert(at, row);
            if l.anchor >= at && l.rows.len() > 1 {
                l.anchor += 1;
            }
            at
        });
        notify_lv(hwnd, i, LVN_INSERTITEM, at as i32, 0, 0, 0, 0, (0, 0), 0);
        // Auswahl/Fokus über die üblichen Meldungen setzen
        if state & (LVIS_FOCUSED | LVIS_SELECTED) != 0 {
            change_state(hwnd, i, at, state, LVIS_FOCUSED | LVIS_SELECTED);
        }
        at
    };
    at as isize
}

fn delete_item(hwnd: usize, i: &Info, k: usize) -> isize {
    let (n, owner) = lv(hwnd, |l| (l.n(), l.owner));
    if k >= n {
        return 0;
    }
    if !owner {
        notify_lv(hwnd, i, LVN_DELETEITEM, k as i32, 0, 0, 0, 0, (0, 0), 0);
    }
    lv(hwnd, |l| {
        if l.owner {
            l.count -= 1;
            let moved: Vec<(usize, u32)> = l.states.range(k..).map(|(&a, &b)| (a, b)).collect();
            for (a, _) in &moved {
                l.states.remove(a);
            }
            for (a, b) in moved {
                if a > k {
                    l.states.insert(a - 1, b);
                }
            }
        } else if k < l.rows.len() {
            l.rows.remove(k);
        }
    });
    1
}

fn next_item(hwnd: usize, start: isize, flags: u32) -> isize {
    lv(hwnd, |l| {
        let want =
            (if flags & LVNI_SELECTED != 0 { LVIS_SELECTED } else { 0 }) | (if flags & LVNI_FOCUSED != 0 { LVIS_FOCUSED } else { 0 });
        let n = l.n() as isize;
        let back = flags & (LVNI_ABOVE | LVNI_PREVIOUS) != 0;
        let ok = |k: isize| l.state(k as usize) & want == want;
        if back {
            let from = if start < 0 { n - 1 } else { start - 1 };
            (0..=from).rev().find(|&k| ok(k)).unwrap_or(-1)
        } else {
            let from = if start < 0 { 0 } else { start + 1 };
            if want != 0 && l.owner && flags & LVNI_BELOW == 0 {
                // virtuelle Liste: nur Elemente mit Zustand durchsuchen
                return l.states.range(from.max(0) as usize..).find(|(_, &s)| s & want == want).map_or(-1, |(&k, _)| k as isize);
            }
            (from..n).find(|&k| ok(k)).unwrap_or(-1)
        }
    })
}

/// LVM_FINDITEM: LVFINDINFO { flags@0, psz@8, lParam@16, pt@24, vkDirection@32 }
unsafe fn find_item(hwnd: usize, i: &Info, start: isize, p: usize, wide: bool) -> isize {
    if p == 0 {
        return -1;
    }
    let flags = rd_i32(p, 0) as u32;
    if lv(hwnd, |l| l.owner) {
        if i.parent == 0 {
            return -1;
        }
        // NMLVFINDITEM: iStart@24, lvfi@32
        let nm = Buf::notify(hwnd, i.id, uni(hwnd, LVN_ODFINDITEM), 72);
        nm.put_i32(24, start as i32);
        std::ptr::copy_nonoverlapping(p as *const u8, (nm.addr() + 32) as *mut u8, 40);
        return send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize);
    }
    let param = rd_usize(p, 16) as isize;
    let needle = if flags & (LVFI_STRING | LVFI_PARTIAL) != 0 { str_in(rd_usize(p, 8), wide).map(|s| s.to_lowercase()) } else { None };
    let n = lv(hwnd, |l| l.n());
    let from = if start < 0 { 0 } else { start as usize + 1 };
    let order: Vec<usize> = if flags & LVFI_WRAP != 0 { (from..n).chain(0..from.min(n)).collect() } else { (from..n).collect() };
    for k in order {
        if flags & LVFI_PARAM != 0 {
            if lv(hwnd, |l| l.param(k)) == param {
                return k as isize;
            }
            continue;
        }
        if let Some(nd) = &needle {
            let t = cell_text(hwnd, i, k, 0).to_lowercase();
            let hit = if flags & LVFI_PARTIAL != 0 { t.starts_with(nd.as_str()) } else { t == *nd };
            if hit {
                return k as isize;
            }
        }
    }
    -1
}

/// Stabiles Mischsortieren, das auch mit widersprüchlichen Vergleichen des Programms nicht abbricht
fn merge_sort(v: &mut [usize], cmp: &mut dyn FnMut(usize, usize) -> i32) {
    if v.len() < 2 {
        return;
    }
    let mid = v.len() / 2;
    merge_sort(&mut v[..mid], cmp);
    merge_sort(&mut v[mid..], cmp);
    let mut out = Vec::with_capacity(v.len());
    let (mut a, mut b) = (0, mid);
    while a < mid && b < v.len() {
        if cmp(v[b], v[a]) < 0 {
            out.push(v[b]);
            b += 1;
        } else {
            out.push(v[a]);
            a += 1;
        }
    }
    out.extend_from_slice(&v[a..mid]);
    out.extend_from_slice(&v[b..]);
    v.copy_from_slice(&out);
}

/// LVM_SORTITEMS (Vergleich mit lParam) bzw. LVM_SORTITEMSEX (mit Indizes)
fn sort_items(hwnd: usize, sort_param: usize, f: usize, by_index: bool) -> isize {
    if f == 0 || lv(hwnd, |l| l.owner) {
        return 0;
    }
    let params: Vec<isize> = lv(hwnd, |l| l.rows.iter().map(|r| r.param).collect());
    let mut perm: Vec<usize> = (0..params.len()).collect();
    // Die Liste bleibt beim Vergleichen unverändert (SORTITEMSEX fragt Texte per Index ab)
    merge_sort(&mut perm, &mut |a, b| {
        let (x, y) = if by_index { (a, b) } else { (params[a] as usize, params[b] as usize) };
        // SAFETY: Vergleichsfunktion des Programms (PFNLVCOMPARE)
        unsafe { crate::wow::call_app(f, &[x, y, sort_param]) as i32 }
    });
    lv(hwnd, |l| {
        let old = std::mem::take(&mut l.rows);
        l.rows = perm.iter().map(|&k| old[k].clone()).collect();
    });
    1
}

// ---- Spalten --------------------------------------------------------------------------------

unsafe fn get_column(hwnd: usize, k: usize, p: usize, wide: bool) -> isize {
    let (hdr, sub) = lv(hwnd, |l| (l.header, l.subs.get(k).copied()));
    let Some(it) = header::item(hdr, k) else { return 0 };
    if p == 0 {
        return 0;
    }
    let mask = rd_i32(p, 0) as u32;
    if mask & LVCF_FMT != 0 {
        wr_i32(p, 4, it.fmt);
    }
    if mask & LVCF_WIDTH != 0 {
        wr_i32(p, 8, it.cx);
    }
    if mask & LVCF_TEXT != 0 {
        str_out(&it.text, rd_usize(p, LC_TEXT), rd_i32(p, LC_CCH), wide);
    }
    if mask & LVCF_SUBITEM != 0 {
        wr_i32(p, LC_SUB, sub.unwrap_or(k as i32));
    }
    if mask & LVCF_IMAGE != 0 {
        wr_i32(p, LC_IMAGE, it.image);
    }
    if mask & LVCF_ORDER != 0 {
        wr_i32(p, LC_ORDER, header::order(hdr).iter().position(|&o| o == k).unwrap_or(k) as i32);
    }
    1
}

unsafe fn read_column(p: usize, wide: bool) -> (u32, header::Item, i32, Option<usize>) {
    let mask = rd_i32(p, 0) as u32;
    let mut it = header::Item { cx: 100, image: -1, ..Default::default() };
    if mask & LVCF_FMT != 0 {
        it.fmt = rd_i32(p, 4);
    }
    if mask & LVCF_WIDTH != 0 {
        it.cx = rd_i32(p, 8);
    }
    if mask & LVCF_TEXT != 0 {
        it.text = text_arg(rd_usize(p, LC_TEXT), wide).unwrap_or_default();
    }
    if mask & LVCF_IMAGE != 0 {
        it.image = rd_i32(p, LC_IMAGE);
    }
    let sub = if mask & LVCF_SUBITEM != 0 { rd_i32(p, LC_SUB) } else { -1 };
    let order = (mask & LVCF_ORDER != 0).then(|| rd_i32(p, LC_ORDER).max(0) as usize);
    (mask, it, sub, order)
}

unsafe fn insert_column(hwnd: usize, i: &Info, k: usize, p: usize, wide: bool) -> isize {
    if p == 0 {
        return -1;
    }
    let (_, mut it, sub, order) = read_column(p, wide);
    let hdr = lv(hwnd, |l| l.header);
    if hdr == 0 {
        return -1;
    }
    let at = k.min(header::count(hdr));
    if at == 0 {
        // Die erste Spalte ist immer linksbündig (Doku zu LVCOLUMN)
        it.fmt &= !0x3;
    }
    let at = header::insert(hdr, at, it, order);
    lv(hwnd, |l| {
        let s = if sub >= 0 { sub } else { at as i32 };
        l.subs.insert(at.min(l.subs.len()), s);
        l.header_geom = (0, 0, 0, false);
    });
    layout_header(hwnd, i);
    at as isize
}

unsafe fn set_column(hwnd: usize, i: &Info, k: usize, p: usize, wide: bool) -> isize {
    if p == 0 {
        return 0;
    }
    let (mask, new, sub, order) = read_column(p, wide);
    let hdr = lv(hwnd, |l| l.header);
    let ok = header::update(hdr, k, |it| {
        if mask & LVCF_FMT != 0 {
            it.fmt = if k == 0 { new.fmt & !0x3 } else { new.fmt };
        }
        if mask & LVCF_WIDTH != 0 {
            it.cx = new.cx;
        }
        if mask & LVCF_TEXT != 0 {
            it.text = new.text.clone();
        }
        if mask & LVCF_IMAGE != 0 {
            it.image = new.image;
        }
    });
    if ok {
        if sub >= 0 {
            lv(hwnd, |l| {
                if let Some(s) = l.subs.get_mut(k) {
                    *s = sub;
                }
            });
        }
        if let Some(o) = order {
            let mut ord = header::order(hdr);
            ord.retain(|&x| x != k);
            ord.insert(o.min(ord.len()), k);
            header::set_order(hdr, &ord);
        }
        lv(hwnd, |l| l.header_geom = (0, 0, 0, false));
        layout_header(hwnd, i);
    }
    ok as isize
}

/// LVM_SETCOLUMNWIDTH: -1 = an den Inhalt, -2 = an Inhalt und Kopf (letzte Spalte: Rest der Breite)
fn set_column_width(hwnd: usize, i: &Info, k: usize, cx: i32) -> isize {
    let (hdr, report, sub) = lv(hwnd, |l| (l.header, l.report(), l.subs.get(k).copied().unwrap_or(k as i32)));
    if !report {
        // Listenansicht: Spaltenbreite der einspaltigen Darstellung, nichts zu speichern
        return (k == 0) as isize;
    }
    let Some(col) = header::item(hdr, k) else { return 0 };
    let width = match cx {
        -1 | -2 => {
            let n = lv(hwnd, |l| l.n()).min(2000);
            let mut content = (0..n).map(|r| text_w(hwnd, &cell_text(hwnd, i, r, sub))).max().unwrap_or(0) + 16;
            if sub == 0 {
                let (extra, iw) = lv(hwnd, |l| ((l.ex_style & LVS_EX_CHECKBOXES != 0) as i32 * 18, icon_dim(l).0));
                content += extra + if iw > 0 { iw + 2 } else { 0 };
            }
            if cx == -2 {
                content = content.max(text_w(hwnd, &col.text) + 20);
                let cols = layout_cols(hwnd, i);
                let last = cols.last().is_some_and(|c| c.0 == k);
                if last {
                    let others: i32 = cols.iter().filter(|c| c.0 != k).map(|c| c.3).sum();
                    content = content.max(i.cw - others);
                }
            }
            content
        }
        w => w.max(0),
    };
    let ok = header::update(hdr, k, |it| it.cx = width);
    lv(hwnd, |l| l.header_geom = (0, 0, 0, false));
    layout_header(hwnd, i);
    ok as isize
}

/// Meldungen der eigenen Kopfzeile: an das Elternfenster weiterreichen, Klick → LVN_COLUMNCLICK
fn header_notify(hwnd: usize, i: &Info, wp: usize, lp: isize) -> isize {
    if lp == 0 {
        return 0;
    }
    // SAFETY: NMHDR von unserer Kopfzeile (bzw. einem anderen Kindfenster)
    let (from, code) = unsafe { (rd_usize(lp as usize, 0), rd_i32(lp as usize, 16)) };
    if from != lv(hwnd, |l| l.header) {
        return 0;
    }
    let r = if i.parent != 0 { send(i.parent, WM_NOTIFY, wp, lp) } else { 0 };
    // SAFETY: NMHEADER: iItem@24
    let item = unsafe { rd_i32(lp as usize, 24) };
    if code == header::HDN_ITEMCLICK.0 || code == header::HDN_ITEMCLICK.1 {
        notify_lv(hwnd, i, LVN_COLUMNCLICK, -1, item, 0, 0, 0, (0, 0), 0);
    } else if code == header::HDN_DIVIDERDBLCLICK.0 || code == header::HDN_DIVIDERDBLCLICK.1 {
        set_column_width(hwnd, i, item.max(0) as usize, -1);
    }
    // Breiten können sich geändert haben
    lv(hwnd, |l| l.header_geom.1 = -1);
    layout_header(hwnd, i);
    invalidate(hwnd);
    r
}

// ---- Bedienung ------------------------------------------------------------------------------

fn key_flags() -> u32 {
    let down = |vk: i32| super::GetKeyState(vk) < 0;
    (down(0x12) as u32) | ((down(0x11) as u32) << 1) | ((down(0x10) as u32) << 2)
    // LVKF_ALT/CONTROL/SHIFT
}

fn screen_point(hwnd: usize, x: i32, y: i32) -> isize {
    let mut p = [x, y];
    // SAFETY: lokaler Punkt
    unsafe { super::ClientToScreen(hwnd, &mut p) };
    mk_lparam(p[0], p[1])
}

fn toggle_check(hwnd: usize, i: &Info, k: usize) {
    let s = lv(hwnd, |l| l.state(k));
    let next = if s & LVIS_STATEIMAGEMASK == 0x2000 { 0x1000 } else { 0x2000 };
    change_state(hwnd, i, k, next, LVIS_STATEIMAGEMASK);
}

fn mouse(hwnd: usize, i: &Info, msg: u32, wp: usize, lp: isize) {
    let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
    if !i.focused {
        SetFocus(hwnd);
    }
    let (hit, col, part) = hit_test(hwnd, i, x, y);
    let sub = col.map_or(0, |c| lv(hwnd, |l| l.subs.get(c).copied().unwrap_or(c as i32)));
    let ctrl = wp & 0x8 != 0; // MK_CONTROL
    let shift = wp & 0x4 != 0; // MK_SHIFT
    if !disabled(i) {
        match hit {
            Some(k) if msg == WM_LBUTTONDOWN && part == 0x8 && lv(hwnd, |l| l.ex_style & LVS_EX_CHECKBOXES != 0) => {
                toggle_check(hwnd, i, k);
                select_only(hwnd, i, k);
            }
            Some(k) if msg == WM_LBUTTONDOWN && ctrl && i.style & LVS_SINGLESEL == 0 => {
                let st = lv(hwnd, |l| l.state(k));
                change_state(hwnd, i, k, (st ^ LVIS_SELECTED) | LVIS_FOCUSED, LVIS_SELECTED | LVIS_FOCUSED);
                lv(hwnd, |l| {
                    l.anchor = k;
                    l.mark = k as i32;
                });
            }
            Some(k) if msg == WM_LBUTTONDOWN && shift && i.style & LVS_SINGLESEL == 0 => select_range(hwnd, i, k),
            Some(k) if msg == WM_RBUTTONDOWN && lv(hwnd, |l| l.state(k) & LVIS_SELECTED != 0) => {
                change_state(hwnd, i, k, LVIS_FOCUSED, LVIS_FOCUSED);
            }
            Some(k) => select_only(hwnd, i, k),
            None if !ctrl && !shift && msg != WM_LBUTTONDBLCLK => change_all(hwnd, i, 0, LVIS_SELECTED),
            None => {}
        }
    }
    let code = match msg {
        WM_LBUTTONDOWN => NM_CLICK,
        WM_RBUTTONDOWN => NM_RCLICK,
        _ => NM_DBLCLK,
    };
    let item = hit.map_or(-1, |k| k as i32);
    let r = notify_lv(hwnd, i, code, item, sub, 0, 0, 0, (x, y), key_flags());
    if msg == WM_LBUTTONDBLCLK && hit.is_some() {
        notify_lv(hwnd, i, LVN_ITEMACTIVATE, item, sub, 0, 0, 0, (x, y), key_flags());
    }
    if msg == WM_RBUTTONDOWN && r == 0 {
        send(hwnd, WM_CONTEXTMENU, hwnd, screen_point(hwnd, x, y));
    }
}

fn key(hwnd: usize, i: &Info, vk: usize, lp: isize) {
    if i.parent != 0 {
        // NMLVKEYDOWN (gepackt): wVKey@24 (WORD), flags@26
        let nm = Buf::notify(hwnd, i.id, LVN_KEYDOWN, 32);
        nm.put_i32(24, (vk as u16 as i32) | (((lp >> 16) as i32 & 0xFFFF) << 16));
        send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize);
    }
    let n = lv(hwnd, |l| l.n());
    if n == 0 || disabled(i) {
        return;
    }
    let cur = focused(hwnd).unwrap_or(0).min(n - 1);
    let page = per_page(i, header_h(hwnd), row_height(hwnd));
    let (ctrl, shift) = (super::GetKeyState(0x11) < 0, super::GetKeyState(0x10) < 0);
    let next = match vk {
        0x26 => cur.saturating_sub(1),    // ↑
        0x28 => (cur + 1).min(n - 1),     // ↓
        0x21 => cur.saturating_sub(page), // Bild ↑
        0x22 => (cur + page).min(n - 1),  // Bild ↓
        0x24 => 0,                        // Pos1
        0x23 => n - 1,                    // Ende
        0x25 | 0x27 => {
            // ← →: waagerechter Bildlauf im Bericht
            send(hwnd, WM_HSCROLL, if vk == 0x25 { 0 } else { 1 }, 0);
            return;
        }
        0x20 => {
            // Leertaste: Kästchen umschalten bzw. mit Strg die Auswahl
            if lv(hwnd, |l| l.ex_style & LVS_EX_CHECKBOXES != 0) {
                for k in lv(hwnd, |l| l.with_state(LVIS_SELECTED)) {
                    toggle_check(hwnd, i, k);
                }
            } else if ctrl {
                let st = lv(hwnd, |l| l.state(cur));
                change_state(hwnd, i, cur, st ^ LVIS_SELECTED, LVIS_SELECTED);
            } else {
                select_only(hwnd, i, cur);
            }
            return;
        }
        0x0D => {
            // Eingabe: NM_RETURN und LVN_ITEMACTIVATE
            notify_simple(hwnd, i, NM_RETURN);
            notify_lv(hwnd, i, LVN_ITEMACTIVATE, cur as i32, 0, 0, 0, 0, (0, 0), key_flags());
            return;
        }
        _ => return,
    };
    if shift && i.style & LVS_SINGLESEL == 0 {
        select_range(hwnd, i, next);
    } else if ctrl {
        change_state(hwnd, i, next, LVIS_FOCUSED, LVIS_FOCUSED);
    } else {
        select_only(hwnd, i, next);
    }
    ensure_visible(hwnd, i, next);
}

/// Tastatursuche: Anfangsbuchstaben tippen springt zum passenden Element
fn type_search(hwnd: usize, i: &Info, ch: u32) {
    let Some(c) = char::from_u32(ch).filter(|c| !c.is_control()) else { return };
    let n = lv(hwnd, |l| l.n());
    if n == 0 {
        return;
    }
    let s = lv(hwnd, |l| {
        let fresh = l.search_at.is_none_or(|t| t.elapsed().as_millis() > 1000);
        if fresh {
            l.search.clear();
        }
        l.search.push(c);
        l.search_at = Some(std::time::Instant::now());
        l.search.clone()
    });
    let cur = focused(hwnd).map_or(-1, |k| k as isize);
    // Bei erstem Zeichen ab dem nächsten Element, sonst ab dem aktuellen
    let start = if s.chars().count() == 1 { cur } else { cur - 1 };
    let wide = lv(hwnd, |l| l.unicode);
    let needle = Buf::new(s.len() * 2 + 4);
    // SAFETY: Puffer groß genug für den Text samt NUL
    unsafe { str_out(&s, needle.addr(), (s.len() + 2) as i32, wide) };
    let fi = Buf::new(40);
    fi.put_i32(0, (LVFI_STRING | LVFI_PARTIAL | LVFI_WRAP) as i32);
    fi.put_u64(8, needle.addr() as u64);
    // SAFETY: LVFINDINFO in unserem Puffer
    let k = unsafe { find_item(hwnd, i, start, fi.addr(), wide) };
    if k >= 0 && (k as usize) < n {
        select_only(hwnd, i, k as usize);
        ensure_visible(hwnd, i, k as usize);
    }
}

// ---- Zeichnen -------------------------------------------------------------------------------

struct VisRow {
    k: usize,
    texts: Vec<String>,
    image: i32,
    indent: i32,
    state: u32,
    param: isize,
}

fn paint_listview(hwnd: usize, i: &Info) {
    sync_scrollbars(hwnd, i);
    layout_header(hwnd, i);
    let hh = header_h(hwnd);
    let rh = row_height(hwnd);
    let cols = layout_cols(hwnd, i);
    let page = per_page(i, hh, rh) + 1;
    let (top, n, owner, owner_draw) = lv(hwnd, |l| (l.top, l.n(), l.owner, i.style & LVS_OWNERDRAWFIXED != 0 && l.report()));
    let end = (top + page).min(n);
    if owner && end > top && i.parent != 0 {
        // NMLVCACHEHINT: iFrom@24, iTo@28
        let nm = Buf::notify(hwnd, i.id, LVN_ODCACHEHINT, 32);
        nm.put_i32(24, top as i32);
        nm.put_i32(28, end as i32 - 1);
        send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize);
    }
    // Inhalte vor dem Zeichnen holen (Rückfragen beim Programm außerhalb von paint)
    let rows: Vec<VisRow> = if owner_draw {
        (top..end)
            .map(|k| VisRow { k, texts: vec![], image: -1, indent: 0, state: lv(hwnd, |l| l.state(k)), param: lv(hwnd, |l| l.param(k)) })
            .collect()
    } else {
        (top..end)
            .map(|k| {
                let texts = cols.iter().map(|c| cell_text(hwnd, i, k, c.1)).collect();
                let (image, indent) = item_image(hwnd, i, k);
                let (state, param) = lv(hwnd, |l| (l.state(k), l.param(k)));
                VisRow { k, texts, image, indent, state, param }
            })
            .collect()
    };
    let snap = lv(hwnd, |l| Snap {
        left: l.left,
        ex_style: l.ex_style,
        bk: l.bk,
        text: l.text,
        text_bk: l.text_bk,
        himl: icon_list(l),
        state_list: l.images[2],
        report: l.report(),
        parts: item_parts(l, 0, 0, 0),
        icon_w: icon_dim(l).0,
    });
    paint(hwnd, |dc, i| {
        if owner_draw {
            draw_owner(hwnd, dc, i, &snap, &rows, hh, rh);
        } else {
            draw(dc, i, &snap, &cols, &rows, hh, rh, top);
        }
    });
}

struct Snap {
    left: i32,
    ex_style: u32,
    bk: Option<u32>,
    text: Option<u32>,
    text_bk: Option<u32>,
    himl: usize,
    state_list: usize,
    report: bool,
    /// Teile der ersten Spalte relativ zu ihrem linken Rand (ohne Einzug)
    parts: ItemParts,
    icon_w: i32,
}

fn draw_check(dc: usize, x: i32, y: i32, checked: bool, fg: u32) {
    g::round_rect(dc, x, y, x + 13, y + 13, 2.0, Some(0xFFFFFF), Some(BORDER));
    if checked {
        g::line(dc, x + 3, y + 7, x + 5, y + 10, 2, fg);
        g::line(dc, x + 5, y + 10, x + 10, y + 3, 2, fg);
    }
}

/// Zu langer Text endet mit „…“, damit er nicht in die nächste Spalte läuft
fn elide(dc: usize, text: &str, width: i32) -> std::borrow::Cow<'_, str> {
    let fits = |t: &str| g::text_size(dc, t).0 <= width;
    if fits(text) {
        return text.into();
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let keep = ends.partition_point(|&e| fits(&format!("{}…", &text[..e])));
    format!("{}…", text[..ends[keep.saturating_sub(1)]].trim_end()).into()
}

#[allow(clippy::too_many_arguments)]
fn draw(dc: usize, i: &Info, s: &Snap, cols: &[(usize, i32, i32, i32, i32)], rows: &[VisRow], hh: i32, rh: i32, top: usize) {
    let (w, h) = (i.cw, i.ch);
    let bg = s.bk.unwrap_or(0xFFFFFF);
    g::fill(dc, 0, hh, w, h, bg);
    let focused = i.focused;
    let full_row = s.ex_style & LVS_EX_FULLROWSELECT != 0 || !s.report;
    let show_sel = focused || i.style & LVS_SHOWSELALWAYS != 0;
    let fg_default = if disabled(i) { TEXT_DISABLED } else { s.text.unwrap_or(TEXT) };
    let total = total_width(cols).max(w);
    for row in rows {
        let y = hh + (row.k - top) as i32 * rh;
        if y >= h {
            break;
        }
        let selected = row.state & LVIS_SELECTED != 0 && show_sel;
        let sel_bg = if focused { ACCENT } else { 0xD9D9D9 };
        if let Some(tb) = s.text_bk {
            g::fill(dc, 0, y, w, y + rh, tb);
        }
        if selected && full_row {
            g::fill(dc, -s.left, y, total - s.left, y + rh, sel_bg);
        }
        for (c, &(_, sub, cl, cw, fmt)) in cols.iter().enumerate() {
            let x = cl - s.left;
            if x >= w || x + cw <= 0 {
                continue;
            }
            let text = row.texts.get(c).map_or("", |t| t.as_str());
            let mut tl = x + 6;
            let mut sel_here = selected && full_row;
            if sub == 0 {
                let indent = row.indent.max(0) * s.icon_w.max(16);
                if let Some((a, _)) = s.parts.check {
                    let checked = row.state & LVIS_STATEIMAGEMASK == 0x2000;
                    draw_check(dc, x + a, y + (rh - 13) / 2, checked, ACCENT);
                }
                if s.state_list != 0 && s.ex_style & LVS_EX_CHECKBOXES == 0 {
                    let si = ((row.state & LVIS_STATEIMAGEMASK) >> 12) as i32;
                    if si > 0 {
                        if let Some((sw, sh)) = super::super::comctl32::icon_size(s.state_list) {
                            super::super::comctl32::draw(s.state_list, si - 1, dc, x + 2, y + (rh - sh) / 2);
                            tl = tl.max(x + 4 + sw);
                        }
                    }
                }
                if let Some((a, _)) = s.parts.icon {
                    if s.himl != 0 && row.image >= 0 {
                        if let Some((_, ih)) = super::super::comctl32::icon_size(s.himl) {
                            super::super::comctl32::draw(s.himl, row.image, dc, x + a + indent, y + (rh - ih) / 2);
                        }
                    }
                }
                tl = tl.max(x + s.parts.label.0 + indent + 4);
                if selected && !full_row {
                    let tw = {
                        let (tw, _) = g::text_size(dc, text);
                        tw + 8
                    };
                    g::fill(dc, tl - 4, y, (tl - 4 + tw).min(x + cw), y + rh, sel_bg);
                    sel_here = true;
                }
            }
            let align = match fmt & 0x3 {
                1 => DT_RIGHT,
                2 => DT_CENTER,
                _ => 0,
            };
            let tr = x + cw - 6;
            if tr > tl {
                g::text_color(dc, if sel_here && focused { 0xFFFFFF } else { fg_default });
                g::text(dc, &elide(dc, text, tr - tl), tl, y, tr, y + rh, DT_SINGLELINE | DT_VCENTER | align);
            }
            if s.ex_style & LVS_EX_GRIDLINES != 0 && s.report {
                g::line(dc, x + cw - 1, y, x + cw - 1, y + rh, 1, 0xE5E5E5);
            }
        }
        if s.ex_style & LVS_EX_GRIDLINES != 0 {
            g::line(dc, 0, y + rh - 1, w, y + rh - 1, 1, 0xE5E5E5);
        }
        if focused && row.state & LVIS_FOCUSED != 0 && !selected {
            g::round_rect(dc, 1, y, w - 1, y + rh, 0.0, None, Some(ACCENT));
        }
    }
}

/// LVS_OWNERDRAWFIXED: jede Zeile per WM_DRAWITEM (ODT_LISTVIEW) beim Elternfenster
fn draw_owner(hwnd: usize, dc: usize, i: &Info, s: &Snap, rows: &[VisRow], hh: i32, rh: i32) {
    g::fill(dc, 0, hh, i.cw, i.ch, s.bk.unwrap_or(0xFFFFFF));
    let top = rows.first().map_or(0, |r| r.k);
    for row in rows {
        let y = hh + (row.k - top) as i32 * rh;
        let mut state = 0;
        if row.state & LVIS_SELECTED != 0 {
            state |= 0x1; // ODS_SELECTED
        }
        if i.focused && row.state & LVIS_FOCUSED != 0 {
            state |= 0x10; // ODS_FOCUS
        }
        // DRAWITEMSTRUCT (64 Bit): CtlType, CtlID, itemID, itemAction, itemState, hwndItem@24,
        // hDC@32, rcItem@40, itemData@56
        let d = Buf::new(64);
        d.put_i32(0, 102); // ODT_LISTVIEW
        d.put_i32(4, i.id as i32);
        d.put_i32(8, row.k as i32);
        d.put_i32(12, 1); // ODA_DRAWENTIRE
        d.put_i32(16, state);
        d.put_u64(24, hwnd as u64);
        d.put_u64(32, dc as u64);
        d.put_i32(40, -s.left);
        d.put_i32(44, y);
        d.put_i32(48, i.cw);
        d.put_i32(52, y + rh);
        d.put_u64(56, row.param as u64);
        send(i.parent, WM_DRAWITEM, i.id, d.addr() as isize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mischsortieren_stabil_und_robust() {
        let mut v: Vec<usize> = (0..7).collect();
        let keys = [3, 1, 3, 0, 2, 1, 3];
        merge_sort(&mut v, &mut |a, b| keys[a] - keys[b]);
        assert_eq!(v, vec![3, 1, 5, 4, 0, 2, 6]);
        // Widersprüchlicher Vergleich darf nicht abbrechen
        let mut v: Vec<usize> = (0..50).collect();
        merge_sort(&mut v, &mut |_, _| 1);
        v.sort_unstable();
        assert_eq!(v, (0..50).collect::<Vec<_>>());
    }

    #[test]
    fn colorref_roundtrip() {
        assert_eq!(rgb(0x00332211), 0x112233);
        assert_eq!(colorref(rgb(0x00ABCDEF)), 0x00ABCDEF);
    }
}
