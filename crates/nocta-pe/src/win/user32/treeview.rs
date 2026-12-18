//! Baumansicht aus comctl32 (`SysTreeView32`, W7).
//!
//! Quellen: Microsoft-Dokumentation (Tree-View Control Reference: TVM_*, TVITEM, TVINSERTSTRUCT,
//! TVHITTESTINFO, NMTREEVIEW, NMTVDISPINFO, Tree-View Control Window Styles).
//!
//! Umgesetzt: Einfügen/Löschen, Auf-/Zuklappen (Maus, Tastatur, TVM_EXPAND), Auswahl mit
//! TVN_SELCHANGING/-CHANGED, Zustandsbilder (TVSIL_STATE, z. B. die Häkchen der NSIS-Komponenten-
//! seite) und normale Bilder aus Bildlisten, TVS_CHECKBOXES mit eigenen Kästchen, Trefferprüfung,
//! Bildlauf, Farben, Text per LPSTR_TEXTCALLBACK (TVN_GETDISPINFO).
//! Nicht umgesetzt (klare Meldung statt Attrappe): Beschriftungen bearbeiten (TVS_EDITLABELS),
//! Ziehen und Ablegen, Sortieren, Kinder-/Bild-Rückfragen (I_CHILDRENCALLBACK/I_IMAGECALLBACK),
//! Tooltips. TVIS_BOLD wird durch doppeltes Zeichnen versetzt um 1 px angenähert.

use super::super::comctl32;
use super::super::gdi32::api as g;
use super::super::gdi32::{DT_SINGLELINE, DT_VCENTER};
use super::controls::{disabled, info, invalidate, paint, Info, ACCENT, TEXT, TEXT_DISABLED};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const TREEVIEW_ATOM: u16 = 0xC102;

const WM_NOTIFY: u32 = 0x004E;
const WM_GETDLGCODE: u32 = 0x0087;
const WM_NOTIFYFORMAT: u32 = 0x0055;
const WM_VSCROLL: u32 = 0x0115;
const WM_LBUTTONDBLCLK: u32 = 0x0203;

const TVS_HASBUTTONS: u32 = 0x1;
const TVS_HASLINES: u32 = 0x2;
const TVS_LINESATROOT: u32 = 0x4;
const TVS_EDITLABELS: u32 = 0x8;
const TVS_SHOWSELALWAYS: u32 = 0x20;
const TVS_CHECKBOXES: u32 = 0x100;
const TVS_SINGLEEXPAND: u32 = 0x400;
const TVS_FULLROWSELECT: u32 = 0x1000;

const TVIF_TEXT: u32 = 0x1;
const TVIF_IMAGE: u32 = 0x2;
const TVIF_PARAM: u32 = 0x4;
const TVIF_STATE: u32 = 0x8;
const TVIF_HANDLE: u32 = 0x10;
const TVIF_SELECTEDIMAGE: u32 = 0x20;
const TVIF_CHILDREN: u32 = 0x40;

const TVIS_SELECTED: u32 = 0x2;
const TVIS_BOLD: u32 = 0x10;
const TVIS_EXPANDED: u32 = 0x20;
const TVIS_EXPANDEDONCE: u32 = 0x40;
const TVIS_STATEIMAGEMASK: u32 = 0xF000;

const TVI_ROOT: usize = (-0x10000isize) as usize;
const TVI_FIRST: usize = (-0xFFFFisize) as usize;
const TVI_LAST: usize = (-0xFFFEisize) as usize;
const TVI_SORT: usize = (-0xFFFDisize) as usize;

const TVE_COLLAPSE: u32 = 0x1;
const TVE_EXPAND: u32 = 0x2;
const TVE_TOGGLE: u32 = 0x3;
const TVE_COLLAPSERESET: u32 = 0x8000;

const TVC_UNKNOWN: u32 = 0;
const TVC_BYMOUSE: u32 = 1;
const TVC_BYKEYBOARD: u32 = 2;

const TVHT_NOWHERE: u32 = 0x1;
const TVHT_ONITEMICON: u32 = 0x2;
const TVHT_ONITEMLABEL: u32 = 0x4;
const TVHT_ONITEMINDENT: u32 = 0x8;
const TVHT_ONITEMBUTTON: u32 = 0x10;
const TVHT_ONITEMRIGHT: u32 = 0x20;
const TVHT_ONITEMSTATEICON: u32 = 0x40;
const TVHT_ABOVE: u32 = 0x100;
const TVHT_BELOW: u32 = 0x200;
const TVHT_TORIGHT: u32 = 0x400;
const TVHT_TOLEFT: u32 = 0x800;

const NM_CLICK: i32 = -2;
const NM_DBLCLK: i32 = -3;
const NM_RCLICK: i32 = -5;
const NM_SETFOCUS: i32 = -7;
const NM_KILLFOCUS: i32 = -8;

/// (A, W) der Benachrichtigungen
const TVN_SELCHANGING: (i32, i32) = (-401, -450);
const TVN_SELCHANGED: (i32, i32) = (-402, -451);
const TVN_GETDISPINFO: (i32, i32) = (-403, -452);
const TVN_ITEMEXPANDING: (i32, i32) = (-405, -454);
const TVN_ITEMEXPANDED: (i32, i32) = (-406, -455);
const TVN_DELETEITEM: (i32, i32) = (-409, -458);
const TVN_KEYDOWN: i32 = -412;

const LPSTR_TEXTCALLBACK: usize = usize::MAX;
const CLR_NONE: u32 = 0xFFFF_FFFF;

#[derive(Clone, Default)]
struct Node {
    parent: usize,
    children: Vec<usize>,
    /// None = Text per TVN_GETDISPINFO
    text: Option<String>,
    param: isize,
    state: u32,
    image: i32,
    sel_image: i32,
    /// cChildren aus TVIF_CHILDREN; None = aus den tatsächlichen Kindern
    cchildren: Option<i32>,
}

#[derive(Default)]
struct Tree {
    nodes: HashMap<usize, Node>,
    roots: Vec<usize>,
    sel: usize,
    top: usize,
    indent: i32,
    item_h: Option<i32>,
    bk: Option<u32>,
    text: Option<u32>,
    line: Option<u32>,
    normal_il: usize,
    state_il: usize,
    unicode: bool,
    ex_style: u32,
}

static TREES: Mutex<Option<HashMap<usize, Tree>>> = Mutex::new(None);
/// HTREEITEM-Werte, prozessweit eindeutig
static NEXT_ITEM: AtomicUsize = AtomicUsize::new(0x0070_0000);

fn tv<R>(hwnd: usize, f: impl FnOnce(&mut Tree) -> R) -> R {
    let mut m = TREES.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

/// Eine sichtbare Zeile: Element, Tiefe, und für jede Ebene bis zur eigenen, ob dort noch
/// Geschwister folgen (für die Verbindungslinien).
#[derive(Clone)]
struct Row {
    item: usize,
    level: usize,
    more: Vec<bool>,
}

impl Tree {
    fn siblings(&self, parent: usize) -> &Vec<usize> {
        if parent == 0 {
            &self.roots
        } else {
            &self.nodes[&parent].children
        }
    }
    fn siblings_mut(&mut self, parent: usize) -> &mut Vec<usize> {
        if parent == 0 {
            &mut self.roots
        } else {
            &mut self.nodes.get_mut(&parent).unwrap().children
        }
    }
    fn has_children(&self, h: usize) -> bool {
        self.nodes.get(&h).is_some_and(|n| match n.cchildren {
            Some(c) => c != 0,
            None => !n.children.is_empty(),
        })
    }
    fn expanded(&self, h: usize) -> bool {
        self.nodes.get(&h).is_some_and(|n| n.state & TVIS_EXPANDED != 0)
    }
    fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        let mut more = Vec::new();
        self.walk(&self.roots, 0, &mut more, &mut out);
        out
    }
    fn walk(&self, list: &[usize], level: usize, more: &mut Vec<bool>, out: &mut Vec<Row>) {
        for (k, &h) in list.iter().enumerate() {
            more.push(k + 1 < list.len());
            out.push(Row { item: h, level, more: more.clone() });
            if self.expanded(h) {
                let ch = &self.nodes[&h].children;
                self.walk(ch, level + 1, more, out);
            }
            more.pop();
        }
    }
    /// Element und alle Nachfahren entfernen; liefert die entfernten (für TVN_DELETEITEM)
    fn remove(&mut self, h: usize) -> Vec<(usize, isize)> {
        let Some(n) = self.nodes.get(&h).cloned() else { return Vec::new() };
        let mut gone = Vec::new();
        for c in n.children.clone() {
            gone.extend(self.remove(c));
        }
        self.nodes.remove(&h);
        if n.parent == 0 || self.nodes.contains_key(&n.parent) {
            self.siblings_mut(n.parent).retain(|&x| x != h);
        }
        if self.sel == h {
            self.sel = 0;
        }
        gone.push((h, n.param));
        gone
    }
    fn is_ancestor(&self, anc: usize, mut h: usize) -> bool {
        while let Some(n) = self.nodes.get(&h) {
            if n.parent == anc {
                return true;
            }
            h = n.parent;
        }
        false
    }
}

fn text_h(hwnd: usize) -> i32 {
    let dc = g::memory_dc();
    g::select(dc, super::controls::font_of(hwnd));
    let h = g::text_size(dc, "Ag").1;
    g::delete_dc(dc);
    h
}

/// Zeilenhöhe: eingestellt (TVM_SETITEMHEIGHT) oder Schrift + Rand, mindestens so hoch wie die Bilder
fn item_h(hwnd: usize) -> i32 {
    let (set, nil, sil) = tv(hwnd, |t| (t.item_h, t.normal_il, t.state_il));
    if let Some(h) = set {
        return h.max(1);
    }
    let img = [nil, sil].iter().filter_map(|&il| comctl32::icon_size(il)).map(|s| s.1).max().unwrap_or(0);
    (text_h(hwnd) + 8).max(img + 2).max(20)
}

fn per_page(i: &Info, rh: i32) -> usize {
    (i.ch / rh).max(1) as usize
}

fn sz(il: usize) -> Option<(i32, i32)> {
    if il == 0 {
        None
    } else {
        comctl32::icon_size(il)
    }
}

/// Breite der eigenen Kästchen bei TVS_CHECKBOXES ohne eigene Zustandsbildliste
const BOX: i32 = 16;

/// Waagrechte Aufteilung einer Zeile
struct Layout {
    /// Mitte der Auf-/Zuklapp-Schaltfläche (None = keine)
    button: Option<i32>,
    /// Beginn der Einrückung des Elements
    x: i32,
    state: Option<(i32, i32)>,
    icon: Option<(i32, i32)>,
    label: (i32, i32),
}

fn layout(i: &Info, t: &Tree, row: &Row, label_w: i32) -> Layout {
    let at_root = i.style & TVS_LINESATROOT != 0 && i.style & (TVS_HASLINES | TVS_HASBUTTONS) != 0;
    let lvl = row.level as i32 + at_root as i32;
    let x = lvl * t.indent;
    let button = (lvl > 0 && i.style & TVS_HASBUTTONS != 0 && t.has_children(row.item)).then_some(x - t.indent / 2);
    let mut cx = x + 2;
    let st = t.nodes[&row.item].state >> 12;
    let state = match sz(t.state_il) {
        Some((w, _)) => {
            let r = (cx, cx + w);
            cx += w;
            (st > 0).then_some(r)
        }
        None if i.style & TVS_CHECKBOXES != 0 => {
            let r = (cx, cx + BOX);
            cx += BOX + 4;
            Some(r)
        }
        None => None,
    };
    let icon = sz(t.normal_il).map(|(w, _)| {
        let r = (cx, cx + w);
        cx += w + 2;
        r
    });
    Layout { button, x, state, icon, label: (cx, cx + label_w + 10) }
}

/// Text eines Elements, bei LPSTR_TEXTCALLBACK beim Elternfenster erfragt
fn item_text(hwnd: usize, i: &Info, h: usize) -> String {
    let (text, param, state, unicode) = tv(hwnd, |t| match t.nodes.get(&h) {
        Some(n) => (n.text.clone(), n.param, n.state, t.unicode),
        None => (Some(String::new()), 0, 0, t.unicode),
    });
    if let Some(t) = text {
        return t;
    }
    // NMTVDISPINFO: NMHDR (24) + TVITEM (56)
    let mut buf = [0u16; 260];
    let mut nm = [0u8; 80];
    nm[0..8].copy_from_slice(&hwnd.to_le_bytes());
    nm[8..16].copy_from_slice(&i.id.to_le_bytes());
    let code = if unicode { TVN_GETDISPINFO.1 } else { TVN_GETDISPINFO.0 };
    nm[16..20].copy_from_slice(&code.to_le_bytes());
    nm[24..28].copy_from_slice(&TVIF_TEXT.to_le_bytes());
    nm[32..40].copy_from_slice(&h.to_le_bytes());
    nm[40..44].copy_from_slice(&state.to_le_bytes());
    nm[48..56].copy_from_slice(&(buf.as_mut_ptr() as usize).to_le_bytes());
    nm[56..60].copy_from_slice(&260i32.to_le_bytes());
    nm[72..80].copy_from_slice(&param.to_le_bytes());
    if i.parent != 0 {
        send(i.parent, WM_NOTIFY, i.id, nm.as_mut_ptr() as isize);
    }
    let p = usize::from_le_bytes(nm[48..56].try_into().unwrap());
    if p == 0 {
        return String::new();
    }
    // SAFETY: Puffer gehört uns oder das Programm hat auf eigenen Text gezeigt (laut Doku erlaubt)
    unsafe {
        if unicode {
            super::super::fs::str_w(p as *const u16)
        } else {
            super::super::fs::str_a(p as *const u8)
        }
    }
    .unwrap_or_default()
}

fn label_w(hwnd: usize, i: &Info, h: usize) -> i32 {
    let t = item_text(hwnd, i, h);
    let dc = g::memory_dc();
    g::select(dc, super::controls::font_of(hwnd));
    let w = g::text_size(dc, &t).0;
    g::delete_dc(dc);
    w
}

// ---- TVITEM ---------------------------------------------------------------------------------

/// TVITEM (x64): mask@0, hItem@8, state@16, stateMask@20, pszText@24, cchTextMax@32,
/// iImage@36, iSelectedImage@40, cChildren@44, lParam@48.
struct TvItem {
    mask: u32,
    item: usize,
    state: u32,
    state_mask: u32,
    text: usize,
    text_max: i32,
    image: i32,
    sel_image: i32,
    children: i32,
    param: isize,
}

unsafe fn read_item(p: *const u8) -> TvItem {
    TvItem {
        mask: (p as *const u32).read_unaligned(),
        item: (p.add(8) as *const usize).read_unaligned(),
        state: (p.add(16) as *const u32).read_unaligned(),
        state_mask: (p.add(20) as *const u32).read_unaligned(),
        text: (p.add(24) as *const usize).read_unaligned(),
        text_max: (p.add(32) as *const i32).read_unaligned(),
        image: (p.add(36) as *const i32).read_unaligned(),
        sel_image: (p.add(40) as *const i32).read_unaligned(),
        children: (p.add(44) as *const i32).read_unaligned(),
        param: (p.add(48) as *const isize).read_unaligned(),
    }
}

/// TVITEM eines Elements in einen 56-Byte-Puffer (für NMTREEVIEW)
fn item_bytes(t: &Tree, h: usize, mask: u32) -> [u8; 56] {
    let mut b = [0u8; 56];
    if let Some(n) = t.nodes.get(&h) {
        b[0..4].copy_from_slice(&mask.to_le_bytes());
        b[8..16].copy_from_slice(&h.to_le_bytes());
        b[16..20].copy_from_slice(&n.state.to_le_bytes());
        b[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        b[36..40].copy_from_slice(&n.image.to_le_bytes());
        b[40..44].copy_from_slice(&n.sel_image.to_le_bytes());
        b[44..48].copy_from_slice(&(t.has_children(h) as i32).to_le_bytes());
        b[48..56].copy_from_slice(&n.param.to_le_bytes());
    }
    b
}

unsafe fn text_in(p: usize, wide: bool) -> Option<String> {
    if p == LPSTR_TEXTCALLBACK {
        return None;
    }
    if p == 0 {
        return Some(String::new());
    }
    Some(if wide { super::super::fs::str_w(p as *const u16) } else { super::super::fs::str_a(p as *const u8) }.unwrap_or_default())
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

/// Felder aus einem TVITEM übernehmen (TVM_SETITEM und Einfügen)
fn apply(n: &mut Node, it: &TvItem, text: Option<Option<String>>) {
    if let Some(t) = text {
        n.text = t;
    }
    if it.mask & TVIF_PARAM != 0 {
        n.param = it.param;
    }
    if it.mask & TVIF_STATE != 0 {
        n.state = (n.state & !it.state_mask) | (it.state & it.state_mask);
    }
    if it.mask & TVIF_IMAGE != 0 {
        n.image = it.image;
    }
    if it.mask & TVIF_SELECTEDIMAGE != 0 {
        n.sel_image = it.sel_image;
    }
    if it.mask & TVIF_CHILDREN != 0 {
        n.cchildren = Some(it.children);
    }
}

// ---- Benachrichtigungen ---------------------------------------------------------------------

fn code(hwnd: usize, c: (i32, i32)) -> i32 {
    if tv(hwnd, |t| t.unicode) {
        c.1
    } else {
        c.0
    }
}

fn nmhdr(hwnd: usize, i: &Info, code: i32, buf: &mut [u8]) {
    buf[0..8].copy_from_slice(&hwnd.to_le_bytes());
    buf[8..16].copy_from_slice(&i.id.to_le_bytes());
    buf[16..20].copy_from_slice(&code.to_le_bytes());
}

/// NMTREEVIEW: NMHDR, action@24, itemOld@32, itemNew@88, ptDrag@144
fn notify_tv(hwnd: usize, i: &Info, code: i32, action: u32, old: usize, new: usize) -> isize {
    if i.parent == 0 {
        return 0;
    }
    let mut nm = [0u8; 152];
    nmhdr(hwnd, i, code, &mut nm);
    nm[24..28].copy_from_slice(&action.to_le_bytes());
    let mask = TVIF_HANDLE | TVIF_PARAM | TVIF_STATE;
    let (o, n) = tv(hwnd, |t| (item_bytes(t, old, mask), item_bytes(t, new, mask)));
    nm[32..88].copy_from_slice(&o);
    nm[88..144].copy_from_slice(&n);
    send(i.parent, WM_NOTIFY, i.id, nm.as_ptr() as isize)
}

fn notify_simple(hwnd: usize, i: &Info, code: i32) -> isize {
    if i.parent == 0 {
        return 0;
    }
    let mut nm = [0u8; 24];
    nmhdr(hwnd, i, code, &mut nm);
    send(i.parent, WM_NOTIFY, i.id, nm.as_ptr() as isize)
}

/// Auswahl wechseln (mit Veto-Möglichkeit über TVN_SELCHANGING)
fn select(hwnd: usize, i: &Info, h: usize, action: u32) -> bool {
    let old = tv(hwnd, |t| t.sel);
    if old == h {
        return true;
    }
    if h != 0 && !tv(hwnd, |t| t.nodes.contains_key(&h)) {
        return false;
    }
    if notify_tv(hwnd, i, code(hwnd, TVN_SELCHANGING), action, old, h) != 0 {
        return false;
    }
    tv(hwnd, |t| {
        if let Some(n) = t.nodes.get_mut(&old) {
            n.state &= !TVIS_SELECTED;
        }
        if let Some(n) = t.nodes.get_mut(&h) {
            n.state |= TVIS_SELECTED;
        }
        t.sel = h;
    });
    if h != 0 {
        // Vorfahren aufklappen, damit die Auswahl sichtbar ist
        ensure_visible(hwnd, i, h);
    }
    notify_tv(hwnd, i, code(hwnd, TVN_SELCHANGED), action, old, h);
    true
}

/// Auf-/Zuklappen. `notify`: Benachrichtigungen senden (Benutzer, erstes TVM_EXPAND).
fn expand(hwnd: usize, i: &Info, h: usize, how: u32, by_user: bool) -> bool {
    let Some((state, has)) = tv(hwnd, |t| t.nodes.get(&h).map(|n| (n.state, t.has_children(h)))) else { return false };
    let open = state & TVIS_EXPANDED != 0;
    let want = match how & 0x3 {
        TVE_COLLAPSE => false,
        TVE_EXPAND => true,
        TVE_TOGGLE => !open,
        _ => return false,
    };
    if want && !has {
        return false;
    }
    // Benachrichtigt wird bei Benutzeraktionen und beim ersten Aufklappen per TVM_EXPAND
    let send_notes = by_user || (want && state & TVIS_EXPANDEDONCE == 0);
    let action = if want { TVE_EXPAND } else { TVE_COLLAPSE };
    if want != open {
        if send_notes && notify_tv(hwnd, i, code(hwnd, TVN_ITEMEXPANDING), action, 0, h) != 0 {
            return false;
        }
        tv(hwnd, |t| {
            let n = t.nodes.get_mut(&h).unwrap();
            if want {
                n.state |= TVIS_EXPANDED | TVIS_EXPANDEDONCE;
            } else {
                n.state &= !TVIS_EXPANDED;
                if how & TVE_COLLAPSERESET != 0 {
                    n.state &= !TVIS_EXPANDEDONCE;
                }
            }
            // Auswahl in einem zugeklappten Zweig wandert zum zugeklappten Element
            if !want && t.is_ancestor(h, t.sel) {
                t.sel = 0;
            }
        });
        if !want && tv(hwnd, |t| t.sel == 0) {
            select(hwnd, i, h, TVC_UNKNOWN);
        }
        if send_notes {
            notify_tv(hwnd, i, code(hwnd, TVN_ITEMEXPANDED), action, 0, h);
        }
    }
    true
}

fn ensure_visible(hwnd: usize, i: &Info, h: usize) {
    // Vorfahren aufklappen
    let mut chain = Vec::new();
    let mut p = tv(hwnd, |t| t.nodes.get(&h).map_or(0, |n| n.parent));
    while p != 0 {
        chain.push(p);
        p = tv(hwnd, |t| t.nodes.get(&p).map_or(0, |n| n.parent));
    }
    for a in chain.into_iter().rev() {
        if !tv(hwnd, |t| t.expanded(a)) {
            expand(hwnd, i, a, TVE_EXPAND, false);
        }
    }
    let page = per_page(i, item_h(hwnd));
    tv(hwnd, |t| {
        if let Some(k) = t.rows().iter().position(|r| r.item == h) {
            if k < t.top {
                t.top = k;
            } else if k >= t.top + page {
                t.top = k + 1 - page;
            }
        }
    });
}

fn sync_scrollbar(hwnd: usize, i: &Info, rh: i32) {
    let page = per_page(i, rh);
    let (n, top) = tv(hwnd, |t| {
        let n = t.rows().len();
        t.top = t.top.min(n.saturating_sub(page));
        (n, t.top)
    });
    super::scroll::set_info(hwnd, 1, 0, n.max(1) as i32 - 1, page as u32, top as i32, false);
}

/// Trefferprüfung in Client-Koordinaten: (Element, TVHT_*-Flags)
fn hit_test(hwnd: usize, i: &Info, x: i32, y: i32) -> (usize, u32) {
    let mut flags = 0;
    if y < 0 {
        flags |= TVHT_ABOVE;
    } else if y >= i.ch {
        flags |= TVHT_BELOW;
    }
    if x < 0 {
        flags |= TVHT_TOLEFT;
    } else if x >= i.cw {
        flags |= TVHT_TORIGHT;
    }
    if flags != 0 {
        return (0, flags);
    }
    let rh = item_h(hwnd);
    let (rows, top) = tv(hwnd, |t| (t.rows(), t.top));
    let Some(row) = rows.get(top + (y / rh) as usize).cloned() else { return (0, TVHT_NOWHERE) };
    let lw = label_w(hwnd, i, row.item);
    let l = tv(hwnd, |t| layout(i, t, &row, lw));
    let f = if l.button.is_some_and(|b| (x - b).abs() <= 8) {
        TVHT_ONITEMBUTTON
    } else if x < l.x {
        TVHT_ONITEMINDENT
    } else if l.state.is_some_and(|(a, b)| x >= a && x < b) {
        TVHT_ONITEMSTATEICON
    } else if l.icon.is_some_and(|(a, b)| x >= a && x < b) {
        TVHT_ONITEMICON
    } else if x >= l.label.0 && x < l.label.1 {
        TVHT_ONITEMLABEL
    } else if x >= l.label.1 {
        TVHT_ONITEMRIGHT
    } else {
        TVHT_ONITEMINDENT
    };
    (row.item, f)
}

/// Häkchen bei TVS_CHECKBOXES umschalten (Zustandsbild 1 ↔ 2)
fn toggle_check(hwnd: usize, h: usize) {
    tv(hwnd, |t| {
        if let Some(n) = t.nodes.get_mut(&h) {
            let s = if n.state >> 12 == 2 { 1 } else { 2 };
            n.state = (n.state & !TVIS_STATEIMAGEMASK) | (s << 12);
        }
    });
}

fn insert(hwnd: usize, i: &Info, lp: isize, wide: bool) -> usize {
    if lp == 0 {
        return 0;
    }
    // TVINSERTSTRUCT: hParent@0, hInsertAfter@8, item@16
    // SAFETY: Programm übergibt eine TVINSERTSTRUCT
    let (parent, after, it) = unsafe {
        let p = lp as *const u8;
        ((p as *const usize).read_unaligned(), (p.add(8) as *const usize).read_unaligned(), read_item(p.add(16)))
    };
    let parent = if parent == TVI_ROOT { 0 } else { parent };
    let text = if it.mask & TVIF_TEXT != 0 {
        // SAFETY: Text des Programms
        Some(unsafe { text_in(it.text, wide) })
    } else {
        Some(Some(String::new()))
    };
    let mut n = Node { parent, image: 0, sel_image: 0, ..Default::default() };
    apply(&mut n, &it, text);
    n.state &= !TVIS_SELECTED;
    if i.style & TVS_CHECKBOXES != 0 && n.state & TVIS_STATEIMAGEMASK == 0 {
        n.state |= 1 << 12; // neue Elemente erscheinen nicht angehakt
    }
    let h = NEXT_ITEM.fetch_add(0x10, Ordering::Relaxed);
    let ok = tv(hwnd, |t| {
        if parent != 0 && !t.nodes.contains_key(&parent) {
            return false;
        }
        let sort_key = n.text.clone().unwrap_or_default().to_lowercase();
        let pos = {
            let sibs = t.siblings(parent);
            match after {
                TVI_FIRST => 0,
                TVI_LAST => sibs.len(),
                TVI_SORT => {
                    sibs.iter().position(|s| t.nodes[s].text.as_deref().unwrap_or("").to_lowercase() > sort_key).unwrap_or(sibs.len())
                }
                a => sibs.iter().position(|&s| s == a).map_or(sibs.len(), |k| k + 1),
            }
        };
        t.nodes.insert(h, n);
        t.siblings_mut(parent).insert(pos, h);
        true
    });
    if ok {
        h
    } else {
        0
    }
}

fn delete(hwnd: usize, i: &Info, h: usize) -> bool {
    let all = h == 0 || h == TVI_ROOT;
    let gone = tv(hwnd, |t| {
        if all {
            let roots = t.roots.clone();
            roots.into_iter().flat_map(|r| t.remove(r)).collect::<Vec<_>>()
        } else {
            t.remove(h)
        }
    });
    if !all && gone.is_empty() {
        return false;
    }
    let c = code(hwnd, TVN_DELETEITEM);
    for (item, param) in gone {
        if i.parent == 0 {
            break;
        }
        let mut nm = [0u8; 152];
        nmhdr(hwnd, i, c, &mut nm);
        nm[32..36].copy_from_slice(&(TVIF_HANDLE | TVIF_PARAM).to_le_bytes());
        nm[40..48].copy_from_slice(&item.to_le_bytes());
        nm[80..88].copy_from_slice(&param.to_le_bytes());
        send(i.parent, WM_NOTIFY, i.id, nm.as_ptr() as isize);
    }
    true
}

/// TVM_GETNEXTITEM
fn next_item(hwnd: usize, flag: u32, h: usize) -> usize {
    tv(hwnd, |t| {
        let parent = t.nodes.get(&h).map(|n| n.parent);
        let sib = |d: isize| -> usize {
            let Some(p) = parent else { return 0 };
            let s = t.siblings(p);
            s.iter()
                .position(|&x| x == h)
                .and_then(|k| s.get((k as isize + d) as usize).filter(|_| k as isize + d >= 0))
                .copied()
                .unwrap_or(0)
        };
        let visible = || t.rows();
        match flag & 0xFF {
            0x0 => t.roots.first().copied().unwrap_or(0), // TVGN_ROOT
            0x1 => sib(1),                                // TVGN_NEXT
            0x2 => sib(-1),                               // TVGN_PREVIOUS
            0x3 => parent.unwrap_or(0),                   // TVGN_PARENT
            0x4 => {
                // TVGN_CHILD (hItem NULL = erstes Wurzelelement)
                if h == 0 || h == TVI_ROOT {
                    t.roots.first().copied().unwrap_or(0)
                } else {
                    t.nodes.get(&h).and_then(|n| n.children.first().copied()).unwrap_or(0)
                }
            }
            0x5 => visible().get(t.top).map_or(0, |r| r.item), // TVGN_FIRSTVISIBLE
            0x6 => {
                let v = visible();
                v.iter().position(|r| r.item == h).and_then(|k| v.get(k + 1)).map_or(0, |r| r.item)
            }
            0x7 => {
                let v = visible();
                v.iter().position(|r| r.item == h).filter(|&k| k > 0).map_or(0, |k| v[k - 1].item)
            }
            0x8 => 0,     // TVGN_DROPHILITE: kein Ziehen und Ablegen
            0x9 => t.sel, // TVGN_CARET
            0xA => {
                // TVGN_LASTVISIBLE: letztes aufgeklapptes Element überhaupt
                visible().last().map_or(0, |r| r.item)
            }
            0xB if h == 0 => t.sel, // TVGN_NEXTSELECTED: nur Einfachauswahl
            _ => 0,
        }
    })
}

// ---- Fensterprozedur -------------------------------------------------------------------------

pub extern "win64" fn treeview_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        if i.style & TVS_EDITLABELS != 0 {
            eprintln!("nocta-pe: SysTreeView32: Beschriftungen bearbeiten (TVS_EDITLABELS) wird noch nicht unterstützt (KI-PE-013)");
        }
        let unicode = super::controls::wide();
        let indent = text_h(hwnd) + 6;
        tv(hwnd, |t| {
            t.unicode = unicode;
            t.indent = indent.max(19);
        });
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            delete(hwnd, &i, 0);
            if let Some(m) = TREES.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        if msg == WM_SETFOCUS || msg == WM_KILLFOCUS {
            notify_simple(hwnd, &i, if msg == WM_SETFOCUS { NM_SETFOCUS } else { NM_KILLFOCUS });
        }
        return r;
    }
    let rh = item_h(hwnd);
    let wide_msg = |a: u32| msg != a; // W-Variante, wenn nicht die A-Kennung
    let r: isize = unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_GETDLGCODE => return 0x0001 | 0x0080, // DLGC_WANTARROWS | DLGC_WANTCHARS
            WM_NOTIFYFORMAT => {
                // NF_REQUERY (4): beim Elternfenster nachfragen; NFR_UNICODE = 2
                if lp == 4 && i.parent != 0 {
                    let f = send(i.parent, WM_NOTIFYFORMAT, hwnd, 3);
                    if f == 1 || f == 2 {
                        tv(hwnd, |t| t.unicode = f == 2);
                    }
                }
                return if tv(hwnd, |t| t.unicode) { 2 } else { 1 };
            }
            WM_PAINT => {
                sync_scrollbar(hwnd, &i, rh);
                let rows = tv(hwnd, |t| {
                    let page = per_page(&i, rh) + 1;
                    t.rows().into_iter().skip(t.top).take(page).collect::<Vec<_>>()
                });
                let texts: Vec<String> = rows.iter().map(|r| item_text(hwnd, &i, r.item)).collect();
                paint(hwnd, |dc, i| draw_tree(hwnd, dc, i, &rows, &texts, rh));
                return 0;
            }
            0x1100 | 0x1132 => return insert(hwnd, &i, lp, wide_msg(0x1100)) as isize, // TVM_INSERTITEMA/W
            0x1101 => delete(hwnd, &i, lp as usize) as isize,                          // TVM_DELETEITEM
            0x1102 => expand(hwnd, &i, lp as usize, wp as u32, false) as isize,        // TVM_EXPAND
            0x1104 => {
                // TVM_GETITEMRECT: *(HTREEITEM*)lParam rein, RECT raus; wParam: nur Text
                if lp == 0 {
                    return 0;
                }
                let h = (lp as *const usize).read_unaligned();
                let (rows, top) = tv(hwnd, |t| (t.rows(), t.top));
                let Some(k) = rows.iter().position(|r| r.item == h) else { return 0 };
                let y = (k as i32 - top as i32) * rh;
                let (l, r) = if wp != 0 {
                    let lw = label_w(hwnd, &i, h);
                    let lay = tv(hwnd, |t| layout(&i, t, &rows[k], lw));
                    lay.label
                } else {
                    (0, i.cw)
                };
                let out = lp as *mut i32;
                out.write_unaligned(l);
                out.add(1).write_unaligned(y);
                out.add(2).write_unaligned(r);
                out.add(3).write_unaligned(y + rh);
                return 1;
            }
            0x1105 => return tv(hwnd, |t| t.nodes.len() as isize), // TVM_GETCOUNT
            0x1106 => return tv(hwnd, |t| t.indent as isize),      // TVM_GETINDENT
            0x1107 => {
                tv(hwnd, |t| t.indent = (wp as i32).max(8));
                1
            }
            0x1108 => return tv(hwnd, |t| if wp == 2 { t.state_il } else { t.normal_il }) as isize, // TVM_GETIMAGELIST
            0x1109 => {
                // TVM_SETIMAGELIST: TVSIL_NORMAL 0, TVSIL_STATE 2
                tv(hwnd, |t| match wp {
                    0 => std::mem::replace(&mut t.normal_il, lp as usize) as isize,
                    2 => std::mem::replace(&mut t.state_il, lp as usize) as isize,
                    _ => 0,
                })
            }
            0x110A => return next_item(hwnd, wp as u32, lp as usize) as isize, // TVM_GETNEXTITEM
            0x110B => {
                // TVM_SELECTITEM: TVGN_CARET 9, TVGN_FIRSTVISIBLE 5, TVGN_DROPHILITE 8
                match wp as u32 & 0xFF {
                    0x9 => select(hwnd, &i, lp as usize, TVC_UNKNOWN) as isize,
                    0x5 => {
                        let k = tv(hwnd, |t| t.rows().iter().position(|r| r.item == lp as usize));
                        match k {
                            Some(k) => {
                                tv(hwnd, |t| t.top = k);
                                1
                            }
                            None => 0,
                        }
                    }
                    0x8 => 1,
                    _ => 0,
                }
            }
            0x110C | 0x113E => {
                // TVM_GETITEMA/W
                if lp == 0 {
                    return 0;
                }
                let it = read_item(lp as *const u8);
                let Some(n) = tv(hwnd, |t| t.nodes.get(&it.item).cloned().map(|n| (n, t.has_children(it.item)))) else { return 0 };
                let (n, has) = n;
                let b = lp as *mut u8;
                if it.mask & TVIF_TEXT != 0 {
                    let t = match &n.text {
                        Some(t) => t.clone(),
                        None => item_text(hwnd, &i, it.item),
                    };
                    text_out(&t, it.text, it.text_max, msg == 0x113E);
                }
                if it.mask & TVIF_STATE != 0 {
                    (b.add(16) as *mut u32).write_unaligned(n.state & it.state_mask);
                }
                if it.mask & TVIF_PARAM != 0 {
                    (b.add(48) as *mut isize).write_unaligned(n.param);
                }
                if it.mask & TVIF_IMAGE != 0 {
                    (b.add(36) as *mut i32).write_unaligned(n.image);
                }
                if it.mask & TVIF_SELECTEDIMAGE != 0 {
                    (b.add(40) as *mut i32).write_unaligned(n.sel_image);
                }
                if it.mask & TVIF_CHILDREN != 0 {
                    (b.add(44) as *mut i32).write_unaligned(n.cchildren.unwrap_or(has as i32));
                }
                return 1;
            }
            0x110D | 0x113F => {
                // TVM_SETITEMA/W
                if lp == 0 {
                    return 0;
                }
                let it = read_item(lp as *const u8);
                let text = (it.mask & TVIF_TEXT != 0).then(|| text_in(it.text, msg == 0x113F));
                let old = tv(hwnd, |t| t.nodes.get(&it.item).map(|n| n.state));
                let Some(old) = old else { return 0 };
                tv(hwnd, |t| {
                    let n = t.nodes.get_mut(&it.item).unwrap();
                    // Auswahl und Aufklappen laufen über ihre eigenen Wege
                    let mut it2 = it;
                    it2.state_mask &= !TVIS_SELECTED;
                    apply(n, &it2, text);
                });
                // Wird TVIS_EXPANDED direkt gesetzt, bleibt es ohne Benachrichtigung (wie Windows)
                let _ = old;
                1
            }
            0x1110 => return per_page(&i, rh) as isize, // TVM_GETVISIBLECOUNT
            0x1111 => {
                // TVM_HITTEST: TVHITTESTINFO pt@0, flags@8, hItem@16
                if lp == 0 {
                    return 0;
                }
                let p = lp as *mut u8;
                let (x, y) = ((p as *const i32).read_unaligned(), (p.add(4) as *const i32).read_unaligned());
                let (h, f) = hit_test(hwnd, &i, x, y);
                (p.add(8) as *mut u32).write_unaligned(f);
                (p.add(16) as *mut usize).write_unaligned(h);
                return h as isize;
            }
            0x1113 | 0x1115 => {
                eprintln!("nocta-pe: SysTreeView32: Sortieren (TVM_SORTCHILDREN*) wird noch nicht unterstützt (KI-PE-013)");
                return 0;
            }
            0x1114 => {
                // TVM_ENSUREVISIBLE
                let ok = tv(hwnd, |t| t.nodes.contains_key(&(lp as usize)));
                if ok {
                    ensure_visible(hwnd, &i, lp as usize);
                }
                ok as isize
            }
            0x111B => {
                // TVM_SETITEMHEIGHT: -1 = Standard; liefert die alte Höhe
                let old = rh;
                tv(hwnd, |t| t.item_h = if wp as isize == -1 { None } else { Some(wp as i32) });
                old as isize
            }
            0x111C => return rh as isize, // TVM_GETITEMHEIGHT
            0x111D => {
                // TVM_SETBKCOLOR (-1 = Standard); alte Farbe zurück
                let old = tv(hwnd, |t| std::mem::replace(&mut t.bk, (lp as u32 != CLR_NONE).then(|| px(lp as u32))));
                old.map_or(-1, |c| px(c) as isize)
            }
            0x111E => {
                let old = tv(hwnd, |t| std::mem::replace(&mut t.text, (lp as u32 != CLR_NONE).then(|| px(lp as u32))));
                old.map_or(-1, |c| px(c) as isize)
            }
            0x111F => return tv(hwnd, |t| t.bk.map_or(-1, |c| px(c) as isize)), // TVM_GETBKCOLOR
            0x1120 => return tv(hwnd, |t| t.text.map_or(-1, |c| px(c) as isize)), // TVM_GETTEXTCOLOR
            0x1127 => return tv(hwnd, |t| t.nodes.get(&wp).map_or(0, |n| (n.state & lp as u32) as isize)), // TVM_GETITEMSTATE
            0x1128 => {
                let old = tv(hwnd, |t| std::mem::replace(&mut t.line, (lp as u32 != CLR_NONE).then(|| px(lp as u32))));
                old.map_or(-1, |c| px(c) as isize)
            }
            0x1129 => return tv(hwnd, |t| t.line.map_or(-1, |c| px(c) as isize)), // TVM_GETLINECOLOR
            0x112C => {
                // TVM_SETEXTENDEDSTYLE: wParam Maske, lParam Stil
                let mask = wp as u32;
                tv(hwnd, |t| t.ex_style = (t.ex_style & !mask) | (lp as u32 & mask));
                0
            }
            0x112D => return tv(hwnd, |t| t.ex_style as isize), // TVM_GETEXTENDEDSTYLE
            0x2005 | 0x2006 => return 0,                        // CCM_SETUNICODEFORMAT/GET… (Standard bleibt)
            WM_VSCROLL => {
                let page = per_page(&i, rh);
                tv(hwnd, |t| {
                    let max = t.rows().len().saturating_sub(page) as i32;
                    let cur = t.top as i32;
                    let nt = match wp & 0xFFFF {
                        0 => cur - 1,
                        1 => cur + 1,
                        2 => cur - page as i32,
                        3 => cur + page as i32,
                        4 | 5 => ((wp >> 16) & 0xFFFF) as i32,
                        6 => 0,
                        7 => max,
                        _ => cur,
                    };
                    t.top = nt.clamp(0, max.max(0)) as usize;
                });
                1
            }
            WM_MOUSEWHEEL => {
                let d = ((wp >> 16) & 0xFFFF) as i16 as i32;
                let page = per_page(&i, rh);
                tv(hwnd, |t| {
                    let max = t.rows().len().saturating_sub(page) as i32;
                    t.top = (t.top as i32 - d.signum() * 3).clamp(0, max.max(0)) as usize;
                });
                1
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                if !i.focused {
                    SetFocus(hwnd);
                }
                let (h, f) = hit_test(hwnd, &i, x, y);
                if h != 0 && !disabled(&i) {
                    if msg == WM_LBUTTONDOWN && f & TVHT_ONITEMBUTTON != 0 {
                        expand(hwnd, &i, h, TVE_TOGGLE, true);
                    } else if f & (TVHT_ONITEMLABEL | TVHT_ONITEMICON | TVHT_ONITEMSTATEICON | TVHT_ONITEMRIGHT) != 0
                        || i.style & TVS_FULLROWSELECT != 0
                    {
                        if msg != WM_RBUTTONDOWN {
                            select(hwnd, &i, h, TVC_BYMOUSE);
                        }
                        if msg == WM_LBUTTONDOWN && f & TVHT_ONITEMSTATEICON != 0 && i.style & TVS_CHECKBOXES != 0 {
                            toggle_check(hwnd, h);
                        }
                        if msg == WM_LBUTTONDOWN && i.style & TVS_SINGLEEXPAND != 0 {
                            expand(hwnd, &i, h, TVE_TOGGLE, true);
                        }
                    }
                    if msg == WM_LBUTTONDBLCLK && f & TVHT_ONITEMBUTTON == 0 {
                        // Doppelklick klappt auf/zu, sofern das Elternfenster NM_DBLCLK nicht übernimmt
                        if notify_simple(hwnd, &i, NM_DBLCLK) == 0 {
                            expand(hwnd, &i, h, TVE_TOGGLE, true);
                        }
                        invalidate(hwnd);
                        return 0;
                    }
                }
                invalidate(hwnd);
                // NM_CLICK/NM_RCLICK; Windows sendet sie beim Loslassen – Programme fragen dabei
                // die Position mit GetMessagePos ab, die noch auf dem Klick steht
                notify_simple(hwnd, &i, if msg == WM_RBUTTONDOWN { NM_RCLICK } else { NM_CLICK });
                return 0;
            }
            WM_KEYDOWN => {
                // NMTVKEYDOWN: NMHDR, wVKey@24, flags@28
                let mut nm = [0u8; 32];
                nmhdr(hwnd, &i, TVN_KEYDOWN, &mut nm);
                nm[24..26].copy_from_slice(&(wp as u16).to_le_bytes());
                if i.parent != 0 {
                    send(i.parent, WM_NOTIFY, i.id, nm.as_ptr() as isize);
                }
                if disabled(&i) {
                    return 0;
                }
                let rows = tv(hwnd, |t| t.rows());
                if rows.is_empty() {
                    return 0;
                }
                let sel = tv(hwnd, |t| t.sel);
                let cur = rows.iter().position(|r| r.item == sel);
                let k = cur.unwrap_or(0);
                let page = per_page(&i, rh);
                let item = rows[k].item;
                let target = match wp {
                    0x26 => Some(k.saturating_sub(1)),                                         // ↑
                    0x28 => Some(if cur.is_some() { (k + 1).min(rows.len() - 1) } else { 0 }), // ↓
                    0x21 => Some(k.saturating_sub(page)),                                      // Bild ↑
                    0x22 => Some((k + page).min(rows.len() - 1)),                              // Bild ↓
                    0x24 => Some(0),                                                           // Pos1
                    0x23 => Some(rows.len() - 1),                                              // Ende
                    0x25 | 0x6D => {
                        // ← / Num-: zuklappen oder zum Elternelement
                        if tv(hwnd, |t| t.expanded(item)) {
                            expand(hwnd, &i, item, TVE_COLLAPSE, true);
                            None
                        } else {
                            let p = tv(hwnd, |t| t.nodes.get(&item).map_or(0, |n| n.parent));
                            rows.iter().position(|r| r.item == p)
                        }
                    }
                    0x27 | 0x6B => {
                        // → / Num+: aufklappen oder zum ersten Kind
                        if !tv(hwnd, |t| t.expanded(item)) {
                            expand(hwnd, &i, item, TVE_EXPAND, true);
                            None
                        } else {
                            rows.get(k + 1).filter(|r| r.level > rows[k].level).map(|_| k + 1)
                        }
                    }
                    0x20 if i.style & TVS_CHECKBOXES != 0 && cur.is_some() => {
                        toggle_check(hwnd, item);
                        None
                    }
                    _ => return def_window_proc(hwnd, msg, wp, lp, super::controls::wide()),
                };
                if let Some(t) = target {
                    select(hwnd, &i, rows[t].item, TVC_BYKEYBOARD);
                }
                1
            }
            _ => return def_window_proc(hwnd, msg, wp, lp, super::controls::wide()),
        }
    };
    invalidate(hwnd);
    r
}

/// COLORREF ↔ Pixel (beides Vertauschen von Rot und Blau)
fn px(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

fn draw_tree(hwnd: usize, dc: usize, i: &Info, rows: &[Row], texts: &[String], rh: i32) {
    let t = TREES.lock().unwrap();
    let Some(t) = t.as_ref().and_then(|m| m.get(&hwnd)) else { return };
    let (w, h) = (i.cw, i.ch);
    g::fill(dc, 0, 0, w, h, t.bk.unwrap_or(0xFFFFFF));
    let focused = i.focused;
    let show_sel = focused || i.style & TVS_SHOWSELALWAYS != 0;
    let fg = if disabled(i) { TEXT_DISABLED } else { t.text.unwrap_or(TEXT) };
    let line_c = t.line.unwrap_or(0xC8C8C8);
    let lines = i.style & TVS_HASLINES != 0;
    let at_root = i.style & TVS_LINESATROOT != 0;
    for (k, row) in rows.iter().enumerate() {
        let y = k as i32 * rh;
        if y >= h {
            break;
        }
        let Some(n) = t.nodes.get(&row.item) else { continue };
        let text = &texts[k];
        let dcm = g::memory_dc();
        g::select(dcm, super::controls::font_of(hwnd));
        let tw = g::text_size(dcm, text).0;
        g::delete_dc(dcm);
        let l = layout(i, t, row, tw);
        let mid = y + rh / 2;
        // Verbindungslinien: senkrecht für Ebenen mit folgenden Geschwistern, waagrecht zum Element
        if lines {
            let first_lvl = if at_root { 0 } else { 1 };
            for (lvl, &more) in row.more.iter().enumerate() {
                if lvl < first_lvl {
                    continue;
                }
                let cx = (lvl as i32 + at_root as i32) * t.indent - t.indent / 2;
                let own = lvl == row.level;
                if own {
                    let top = if row.level == 0 && k == 0 && t.top == 0 { mid } else { y };
                    g::line(dc, cx, top, cx, if more { y + rh } else { mid }, 1, line_c);
                    g::line(dc, cx, mid, l.x, mid, 1, line_c);
                } else if more {
                    g::line(dc, cx, y, cx, y + rh, 1, line_c);
                }
            }
        }
        // Auf-/Zuklapp-Schaltfläche als Winkel (› zu, ⌄ offen) auf hellem Grund
        if let Some(bx) = l.button {
            g::round_rect(dc, bx - 7, mid - 7, bx + 8, mid + 8, 3.0, Some(t.bk.unwrap_or(0xFFFFFF)), None);
            let c = 0x5A5A5A;
            if n.state & TVIS_EXPANDED != 0 {
                g::line(dc, bx - 4, mid - 2, bx, mid + 2, 2, c);
                g::line(dc, bx, mid + 2, bx + 4, mid - 2, 2, c);
            } else {
                g::line(dc, bx - 2, mid - 4, bx + 2, mid, 2, c);
                g::line(dc, bx + 2, mid, bx - 2, mid + 4, 2, c);
            }
        }
        // Zustandsbild (Häkchen)
        let st = (n.state >> 12) as i32;
        if let Some((sx, _)) = l.state {
            if t.state_il != 0 {
                let ih = comctl32::icon_size(t.state_il).map_or(16, |s| s.1);
                comctl32::draw(t.state_il, st, dc, sx, mid - ih / 2);
            } else {
                draw_check(dc, sx, mid - BOX / 2, st == 2, disabled(i));
            }
        }
        let selected = n.state & TVIS_SELECTED != 0 && show_sel;
        if let Some((ix, _)) = l.icon {
            let ih = comctl32::icon_size(t.normal_il).map_or(16, |s| s.1);
            let img = if selected { n.sel_image } else { n.image };
            comctl32::draw(t.normal_il, img, dc, ix, mid - ih / 2);
        }
        let (lx0, lx1) = if i.style & TVS_FULLROWSELECT != 0 && !lines { (0, w) } else { l.label };
        if selected {
            g::round_rect(dc, lx0, y + 1, lx1, y + rh - 1, 4.0, Some(if focused { ACCENT } else { 0xD9D9D9 }), None);
        }
        let color = if selected && focused { 0xFFFFFF } else { fg };
        g::text_color(dc, color);
        g::text(dc, text, l.label.0 + 5, y, l.label.1, y + rh, DT_SINGLELINE | DT_VCENTER);
        if n.state & TVIS_BOLD != 0 {
            g::text(dc, text, l.label.0 + 6, y, l.label.1 + 1, y + rh, DT_SINGLELINE | DT_VCENTER);
        }
    }
}

/// Eigene Kästchen für TVS_CHECKBOXES im Stil der übrigen Steuerelemente
fn draw_check(dc: usize, x: i32, y: i32, on: bool, off: bool) {
    let accent = if off { TEXT_DISABLED } else { ACCENT };
    if on {
        g::round_rect(dc, x, y, x + BOX, y + BOX, 4.0, Some(accent), None);
        g::line(dc, x + 4, y + 8, x + 7, y + 11, 2, 0xFFFFFF);
        g::line(dc, x + 7, y + 11, x + 12, y + 5, 2, 0xFFFFFF);
    } else {
        g::round_rect(dc, x, y, x + BOX, y + BOX, 4.0, Some(0xFFFFFF), Some(0x8A8A8A));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(parent: usize, children: Vec<usize>, expanded: bool) -> Node {
        Node { parent, children, state: if expanded { TVIS_EXPANDED } else { 0 }, text: Some(String::new()), ..Default::default() }
    }

    #[test]
    fn rows_follow_expansion() {
        let mut t = Tree::default();
        t.roots = vec![1, 4];
        t.nodes.insert(1, node(0, vec![2, 3], true));
        t.nodes.insert(2, node(1, vec![], false));
        t.nodes.insert(3, node(1, vec![5], false));
        t.nodes.insert(4, node(0, vec![], false));
        t.nodes.insert(5, node(3, vec![], false));
        let r: Vec<(usize, usize)> = t.rows().iter().map(|r| (r.item, r.level)).collect();
        assert_eq!(r, [(1, 0), (2, 1), (3, 1), (4, 0)]);
        // Linien: unter 1 folgt noch 4 (Ebene 0), 2 hat noch Geschwister 3
        assert_eq!(t.rows()[1].more, [true, true]);
        assert_eq!(t.rows()[2].more, [true, false]);
        assert!(t.has_children(3) && !t.has_children(2));
        assert!(t.is_ancestor(1, 5));
        let gone = t.remove(1);
        assert_eq!(gone.len(), 4);
        assert_eq!(t.roots, [4]);
        assert_eq!(t.nodes.len(), 1);
    }
}
