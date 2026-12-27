//! Statusleiste `msctls_statusbar32` (comctl32).
//!
//! Quellen: Microsoft-Dokumentation „Status Bar Reference“ (SB_*, SBT_*, SBARS_*, CCS_*).
//! Umgesetzt: Abschnitte (SB_SETPARTS/GETPARTS, rechte Kanten, -1 = bis zum Ende), Texte A/W
//! mit Ausrichtung per Tabulator (links|Mitte|rechts), Owner-Draw-Abschnitte (SBT_OWNERDRAW →
//! WM_DRAWITEM mit itemData), einfacher Modus (SB_SIMPLE, eigener Text in Abschnitt 255),
//! Mindesthöhe, Ränder, Rechtecke, Symbole je Abschnitt, Hintergrundfarbe, Größengriff
//! (SBARS_SIZEGRIP, nur gezeichnet). Bei WM_SIZE legt sie sich wie unter Windows an den unteren
//! (CCS_TOP: oberen) Rand des Elternfensters, außer mit CCS_NORESIZE/CCS_NOPARENTALIGN.
//! Nicht umgesetzt: Quickinfos je Abschnitt (SB_SETTIPTEXT wird gespeichert, aber wie alle
//! Quickinfos nicht angezeigt, KI-PE-025).

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_SINGLELINE, DT_VCENTER};
use super::controls::{disabled, font_of, info, invalidate, paint, Info, BORDER, TEXT, TEXT_DISABLED};
use super::*;

pub const STATUS_ATOM: u16 = 0xC105;

/// Statusleiste in einem Aufruf (Vorläufer von CreateWindowEx mit STATUSCLASSNAME)
pub(crate) unsafe extern "win64" fn CreateStatusWindowW(style: i32, text: *const u16, parent: usize, id: u32) -> usize {
    let class: Vec<u16> = "msctls_statusbar32\0".encode_utf16().collect();
    CreateWindowExW(0, class.as_ptr() as usize, text, style as u32 | WS_CHILD, 0, 0, 0, 0, parent, id as usize, 0, 0)
}
pub(crate) unsafe extern "win64" fn CreateStatusWindowA(style: i32, text: *const u8, parent: usize, id: u32) -> usize {
    let w: Vec<u16> = str_a(text).encode_utf16().chain([0]).collect();
    CreateStatusWindowW(style, w.as_ptr(), parent, id)
}

const WM_DRAWITEM: u32 = 0x002B;
const CCS_TOP: u32 = 0x0001;
const CCS_NORESIZE: u32 = 0x0004;
const CCS_NOPARENTALIGN: u32 = 0x0008;
const SBARS_SIZEGRIP: u32 = 0x0100;
const SBT_OWNERDRAW: usize = 0x1000;
const SBT_NOBORDERS: usize = 0x0100;
const SIMPLE: usize = 255;

#[derive(Clone, Default)]
struct Part {
    edge: i32,
    text: String,
    /// Owner-Draw: Daten aus SB_SETTEXT
    data: Option<isize>,
    kind: usize,
    icon: usize,
    tip: String,
}

#[derive(Clone)]
struct Status {
    parts: Vec<Part>,
    simple: bool,
    simple_part: Part,
    min_h: i32,
    bk: Option<u32>,
}

impl Default for Status {
    fn default() -> Self {
        Status { parts: vec![Part { edge: -1, ..Default::default() }], simple: false, simple_part: Part::default(), min_h: 0, bk: None }
    }
}

static BARS: Mutex<Option<HashMap<usize, Status>>> = Mutex::new(None);

fn bar<R>(hwnd: usize, f: impl FnOnce(&mut Status) -> R) -> R {
    let mut g = BARS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

/// Höhe: Schrifthöhe plus Ränder, mindestens SB_SETMINHEIGHT
fn height(hwnd: usize, s: &Status) -> i32 {
    let dc = g::memory_dc();
    g::select(dc, font_of(hwnd));
    let h = g::text_size(dc, "Ag").1;
    g::delete_dc(dc);
    (h + 8).max(s.min_h + 4)
}

/// Rechtecke der Abschnitte (Client-Koordinaten)
fn rects(s: &Status, i: &Info) -> Vec<(i32, i32, i32, i32)> {
    if s.simple {
        return vec![(0, 2, i.cw, i.ch)];
    }
    let mut left = 0;
    s.parts
        .iter()
        .map(|p| {
            let r = if p.edge < 0 { i.cw } else { p.edge.min(i.cw) };
            let rc = (left, 2, r.max(left), i.ch);
            left = r.max(left) + 2;
            rc
        })
        .collect()
}

unsafe fn str_in(p: isize, wide: bool) -> String {
    if p == 0 {
        return String::new();
    }
    if wide { super::super::fs::str_w(p as *const u16) } else { super::super::fs::str_a(p as *const u8) }.unwrap_or_default()
}
unsafe fn str_out(s: &str, buf: isize, wide: bool) {
    if buf == 0 {
        return;
    }
    if wide {
        let w: Vec<u16> = s.encode_utf16().collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
        *(buf as *mut u16).add(w.len()) = 0;
    } else {
        std::ptr::copy_nonoverlapping(s.as_ptr(), buf as *mut u8, s.len());
        *(buf as *mut u8).add(s.len()) = 0;
    }
}

/// An den Rand des Elternfensters legen (WM_SIZE, Erzeugung)
fn align(hwnd: usize, i: &Info) {
    if i.style & (CCS_NORESIZE | CCS_NOPARENTALIGN) != 0 || i.parent == 0 {
        return;
    }
    let Some((pw, ph)) = ui(|u| u.wnds.get(&i.parent).map(|p| (p.cw, p.ch))) else { return };
    let h = bar(hwnd, |s| s.clone());
    let h = height(hwnd, &h);
    let y = if i.style & CCS_TOP != 0 { 0 } else { ph - h };
    SetWindowPos(hwnd, 0, 0, y, pw, h, 0x0004 | 0x0010); // SWP_NOZORDER | SWP_NOACTIVATE
}

/// Länge und Art wie SB_GETTEXT/SB_GETTEXTLENGTH: LOWORD Länge, HIWORD SBT_*-Art
fn len_kind(p: &Part, wide: bool) -> isize {
    let n = if p.data.is_some() {
        0
    } else if wide {
        p.text.encode_utf16().count()
    } else {
        p.text.len()
    };
    ((p.kind as isize & 0xFFFF) << 16) | (n as isize & 0xFFFF)
}

pub extern "win64" fn status_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        // Der Fenstertext aus CreateWindowEx/CreateStatusWindow steht in Abschnitt 0
        let title = ui(|u| u.wnds.get(&hwnd).map(|w| w.title.clone())).unwrap_or_default();
        bar(hwnd, |s| s.parts[0].text = title);
        align(hwnd, &i);
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(m) = BARS.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
        }
        if msg == WM_SETTEXT {
            // WM_SETTEXT setzt den Text von Abschnitt 0
            let t = ui(|u| u.wnds.get(&hwnd).map(|w| w.title.clone())).unwrap_or_default();
            bar(hwnd, |s| {
                if let Some(p) = s.parts.first_mut() {
                    p.text = t;
                    p.data = None;
                }
            });
        }
        return r;
    }
    // SAFETY: Zeiger-lParams der SB_*-Nachrichten zeigen laut Doku auf die genannten Daten
    unsafe {
        match msg {
            WM_ERASEBKGND => 1,
            WM_SIZE => {
                align(hwnd, &i);
                invalidate(hwnd);
                0
            }
            WM_PAINT => {
                let s = bar(hwnd, |s| s.clone());
                paint(hwnd, |dc, i| draw(hwnd, dc, i, &s));
                0
            }
            0x0401 | 0x040B => {
                // SB_SETTEXTA/W: LOBYTE(wParam) Abschnitt, HIBYTE Art
                let idx = wp & 0xFF;
                let kind = wp & 0xFF00;
                let text = if kind & SBT_OWNERDRAW != 0 { String::new() } else { str_in(lp, msg == 0x040B) };
                let ok = bar(hwnd, |s| {
                    let p = if idx == SIMPLE { Some(&mut s.simple_part) } else { s.parts.get_mut(idx) };
                    match p {
                        Some(p) => {
                            p.text = text;
                            p.kind = kind;
                            p.data = (kind & SBT_OWNERDRAW != 0).then_some(lp);
                            true
                        }
                        None => false,
                    }
                });
                invalidate(hwnd);
                ok as isize
            }
            0x0402 | 0x040D => {
                // SB_GETTEXTA/W
                let p = bar(hwnd, |s| if wp == SIMPLE { Some(s.simple_part.clone()) } else { s.parts.get(wp).cloned() });
                let Some(p) = p else { return 0 };
                if let Some(d) = p.data {
                    return d;
                }
                str_out(&p.text, lp, msg == 0x040D);
                len_kind(&p, msg == 0x040D)
            }
            0x0403 | 0x040C => {
                // SB_GETTEXTLENGTHA/W
                bar(hwnd, |s| s.parts.get(wp).map_or(0, |p| len_kind(p, msg == 0x040C)))
            }
            0x0404 => {
                // SB_SETPARTS(n, int* rechte Kanten), höchstens 256
                if wp == 0 || wp > 256 || lp == 0 {
                    return 0;
                }
                let edges = std::slice::from_raw_parts(lp as *const i32, wp);
                bar(hwnd, |s| {
                    s.parts.resize(wp, Part::default());
                    for (p, e) in s.parts.iter_mut().zip(edges) {
                        p.edge = *e;
                    }
                });
                invalidate(hwnd);
                1
            }
            0x0406 => {
                // SB_GETPARTS(n, int*): Rückgabe Zahl der Abschnitte
                let edges: Vec<i32> = bar(hwnd, |s| s.parts.iter().map(|p| p.edge).collect());
                if lp != 0 {
                    let n = wp.min(edges.len());
                    std::ptr::copy_nonoverlapping(edges.as_ptr(), lp as *mut i32, n);
                }
                edges.len() as isize
            }
            0x0407 => {
                // SB_GETBORDERS: waagerecht, senkrecht, zwischen Abschnitten
                if lp != 0 {
                    std::ptr::copy_nonoverlapping([0i32, 2, 2].as_ptr(), lp as *mut i32, 3);
                }
                1
            }
            0x0408 => {
                // SB_SETMINHEIGHT
                bar(hwnd, |s| s.min_h = wp as i32);
                0
            }
            0x0409 => {
                // SB_SIMPLE
                bar(hwnd, |s| s.simple = wp != 0);
                invalidate(hwnd);
                0
            }
            0x040A => {
                // SB_GETRECT
                let s = bar(hwnd, |s| s.clone());
                let r = rects(&s, &i);
                let Some(&(a, b, c, d)) = r.get(if s.simple { 0 } else { wp }) else { return 0 };
                if lp != 0 {
                    std::ptr::copy_nonoverlapping([a, b, c, d].as_ptr(), lp as *mut i32, 4);
                }
                1
            }
            0x040E => bar(hwnd, |s| s.simple) as isize, // SB_ISSIMPLE
            0x040F => {
                // SB_SETICON
                let ok = bar(hwnd, |s| {
                    let p = if wp as i32 == -1 { Some(&mut s.simple_part) } else { s.parts.get_mut(wp) };
                    p.map(|p| p.icon = lp as usize).is_some()
                });
                invalidate(hwnd);
                ok as isize
            }
            0x0410 | 0x0411 => {
                // SB_SETTIPTEXTA/W (gespeichert, nicht angezeigt – KI-PE-025)
                let t = str_in(lp, msg == 0x0411);
                bar(hwnd, |s| s.parts.get_mut(wp).map(|p| p.tip = t));
                0
            }
            0x0412 | 0x0413 => {
                // SB_GETTIPTEXTA/W: LOWORD Abschnitt, HIWORD Puffergröße
                let t = bar(hwnd, |s| s.parts.get(wp & 0xFFFF).map(|p| p.tip.clone())).unwrap_or_default();
                let cch = (wp >> 16) & 0xFFFF;
                if lp != 0 && cch > 0 {
                    let t: String = t.chars().take(cch - 1).collect();
                    str_out(&t, lp, msg == 0x0413);
                }
                0
            }
            0x0414 => bar(hwnd, |s| s.parts.get(wp).map_or(0, |p| p.icon)) as isize, // SB_GETICON
            0x2001 => {
                // CCM_SETBKCOLOR (CLR_DEFAULT = 0xFF000000)
                let c = lp as u32;
                let old = bar(hwnd, |s| std::mem::replace(&mut s.bk, (c != 0xFF00_0000).then_some(c)));
                invalidate(hwnd);
                old.unwrap_or(0xFF00_0000) as isize
            }
            0x2005 | 0x2006 => 1, // CCM_SET/GETUNICODEFORMAT
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn colorref(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

fn draw(hwnd: usize, dc: usize, i: &Info, s: &Status) {
    let bg = s.bk.map_or_else(|| g::sys_px(15), colorref);
    g::fill(dc, 0, 0, i.cw, i.ch, bg);
    g::line(dc, 0, 0, i.cw, 0, 1, BORDER);
    let fg = if disabled(i) { TEXT_DISABLED } else { TEXT };
    let parts: Vec<Part> = if s.simple { vec![s.simple_part.clone()] } else { s.parts.clone() };
    for (k, (p, (a, b, c, d))) in parts.iter().zip(rects(s, i)).enumerate() {
        if c <= a {
            continue;
        }
        if p.kind & SBT_NOBORDERS == 0 && k + 1 < parts.len() {
            g::line(dc, c, b + 2, c, d - 2, 1, BORDER);
        }
        if let Some(data) = p.data {
            owner_draw(hwnd, dc, i, k, data, (a, b, c, d));
            continue;
        }
        let mut x = a + 4;
        if p.icon != 0 {
            crate::win::icons::draw(dc, x, b + (d - b - 16) / 2, p.icon, 16, 16);
            x += 20;
        }
        g::text_color(dc, fg);
        // Tabulatoren teilen in links | Mitte | rechts
        let cols: Vec<&str> = p.text.splitn(3, '\t').collect();
        let flags = [DT_SINGLELINE | DT_VCENTER, DT_SINGLELINE | DT_VCENTER | 0x1, DT_SINGLELINE | DT_VCENTER | 0x2];
        for (n, t) in cols.iter().enumerate() {
            g::text(dc, t, x, b, c - 4, d, flags[n]);
        }
    }
    if i.style & SBARS_SIZEGRIP != 0 {
        // Größengriff: drei Punkte-Diagonalen rechts unten
        for n in 0..3 {
            let o = 4 + n * 4;
            g::fill(dc, i.cw - o, i.ch - 4, i.cw - o + 2, i.ch - 2, BORDER);
            g::fill(dc, i.cw - 4, i.ch - o, i.cw - 2, i.ch - o + 2, BORDER);
        }
    }
}

fn owner_draw(hwnd: usize, dc: usize, i: &Info, k: usize, data: isize, r: (i32, i32, i32, i32)) {
    if i.parent == 0 {
        return;
    }
    let mut d = [0u8; 64];
    d[4..8].copy_from_slice(&(i.id as u32).to_le_bytes());
    d[8..12].copy_from_slice(&(k as u32).to_le_bytes());
    d[12..16].copy_from_slice(&1u32.to_le_bytes()); // ODA_DRAWENTIRE
    d[24..32].copy_from_slice(&hwnd.to_le_bytes());
    d[32..40].copy_from_slice(&dc.to_le_bytes());
    for (n, v) in [r.0, r.1, r.2, r.3].iter().enumerate() {
        d[40 + 4 * n..44 + 4 * n].copy_from_slice(&v.to_le_bytes());
    }
    d[56..64].copy_from_slice(&data.to_le_bytes());
    send(i.parent, WM_DRAWITEM, i.id, d.as_ptr() as isize);
}
