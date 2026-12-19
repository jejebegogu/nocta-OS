//! Bildlaufleisten (W6f): WS_VSCROLL/WS_HSCROLL am Fensterrand (Nicht-Client-Bereich) und die
//! Klasse SCROLLBAR. Zustand je Fenster in `Wnd::sb` (0 waagerecht, 1 senkrecht, 2 Steuerelement).
//! Klicks und Ziehen werden direkt in WM_VSCROLL/WM_HSCROLL übersetzt (Windows macht das in
//! DefWindowProc nach WM_NCLBUTTONDOWN); die Anwendung setzt die Position wie unter Windows selbst.

use super::super::gdi32::api as g;
use super::*;

/// Breite einer senkrechten bzw. Höhe einer waagerechten Leiste (SM_CXVSCROLL/SM_CYHSCROLL)
pub(super) const SB_SIZE: i32 = 17;

pub(super) const WS_HSCROLL: u32 = 0x0010_0000;
pub(super) const WS_VSCROLL: u32 = 0x0020_0000;
pub(super) const SCROLLBAR_ATOM: u16 = 0x84;

const SB_HORZ: i32 = 0;
const SB_VERT: i32 = 1;
const SB_CTL: i32 = 2;
const SB_BOTH: i32 = 3;
const SBS_VERT: u32 = 1;

const SIF_RANGE: u32 = 1;
const SIF_PAGE: u32 = 2;
const SIF_POS: u32 = 4;
const SIF_DISABLENOSCROLL: u32 = 8;
const SIF_TRACKPOS: u32 = 0x10;

const SB_LINEUP: usize = 0;
const SB_LINEDOWN: usize = 1;
const SB_PAGEUP: usize = 2;
const SB_PAGEDOWN: usize = 3;
const SB_THUMBPOSITION: usize = 4;
const SB_THUMBTRACK: usize = 5;
const SB_ENDSCROLL: usize = 8;

const ESB_ENABLE_BOTH: u32 = 0;

const WM_HSCROLL: u32 = 0x0114;
const WM_VSCROLL: u32 = 0x0115;

#[derive(Clone, Copy, Default, Debug)]
pub struct Sb {
    pub min: i32,
    pub max: i32,
    pub page: u32,
    pub pos: i32,
    /// Daumenposition während des Ziehens (SIF_TRACKPOS)
    pub track: i32,
    pub tracking: bool,
    pub disabled: bool,
    /// Gedrückter Teil (zum Zeichnen)
    pub pressed: Option<Part>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Up,
    PageUp,
    Thumb,
    PageDown,
    Down,
}

/// Laufendes Ziehen/Drücken einer Leiste
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    pub hwnd: usize,
    pub bar: usize,
    pub part: Part,
    /// Abstand des Zeigers vom Daumenanfang beim Greifen
    pub grab: i32,
}

#[repr(C)]
struct ScrollInfo {
    size: u32,
    mask: u32,
    min: i32,
    max: i32,
    page: u32,
    pos: i32,
    track: i32,
}

/// Größte Position (Windows: nMax − max(nPage − 1, 0))
fn max_pos(s: &Sb) -> i32 {
    (s.max - (s.page.max(1) as i32 - 1)).max(s.min)
}

/// Lässt sich mit diesen Werten überhaupt etwas verschieben?
fn scrollable(s: &Sb) -> bool {
    s.max > s.min && (s.page == 0 || (s.page as i64) <= (s.max as i64 - s.min as i64))
}

/// (Pfeilknopf, Daumenanfang, Daumenlänge) entlang der Leiste; Daumenlänge 0 = kein Daumen
pub(super) fn geometry(len: i32, thick: i32, s: &Sb) -> (i32, i32, i32) {
    let arrow = thick.min(len / 2);
    let track = len - 2 * arrow;
    if !scrollable(s) || s.disabled || track < 8 {
        return (arrow, arrow, 0);
    }
    let range = s.max as i64 - s.min as i64 + 1;
    let tl = if s.page == 0 { thick as i64 } else { track as i64 * s.page as i64 / range };
    let tl = tl.clamp(8, track as i64) as i32;
    let span = (max_pos(s) - s.min) as i64;
    let p = if s.tracking { s.track } else { s.pos };
    let off = if span > 0 { ((track - tl) as i64 * (p - s.min) as i64 / span) as i32 } else { 0 };
    (arrow, arrow + off.clamp(0, track - tl), tl)
}

pub(super) fn hit(p: i32, len: i32, thick: i32, s: &Sb) -> Part {
    let (arrow, ts, tl) = geometry(len, thick, s);
    if p < arrow {
        Part::Up
    } else if p >= len - arrow {
        Part::Down
    } else if tl == 0 {
        // ohne Daumen wirkt die Bahn wie die Pfeile seitenweise
        if p < len / 2 {
            Part::PageUp
        } else {
            Part::PageDown
        }
    } else if p < ts {
        Part::PageUp
    } else if p < ts + tl {
        Part::Thumb
    } else {
        Part::PageDown
    }
}

/// Position aus dem Daumenanfang beim Ziehen
fn pos_from_thumb(start: i32, len: i32, thick: i32, s: &Sb) -> i32 {
    let (arrow, _, tl) = geometry(len, thick, s);
    let track = len - 2 * arrow - tl;
    if track <= 0 {
        return s.min;
    }
    let span = (max_pos(s) - s.min) as i64;
    let off = (start - arrow).clamp(0, track) as i64;
    s.min + ((off * span + track as i64 / 2) / track as i64) as i32
}

/// Leiste in einen Pixelpuffer zeichnen (bw × bh)
pub(super) fn draw(vertical: bool, bw: i32, bh: i32, s: &Sb) -> Vec<u32> {
    let mut px = vec![0xF0F0F0u32; (bw.max(1) * bh.max(1)) as usize];
    if bw <= 0 || bh <= 0 {
        return px;
    }
    let (len, thick) = if vertical { (bh, bw) } else { (bw, bh) };
    let (arrow, ts, tl) = geometry(len, thick, s);
    let dc = g::pixels_dc(&mut px, bw, bh);
    // Trennlinie zum Inhalt
    if vertical {
        g::fill(dc, 0, 0, 1, bh, 0xE3E3E3);
    } else {
        g::fill(dc, 0, 0, bw, 1, 0xE3E3E3);
    }
    let active = scrollable(s) && !s.disabled;
    let glyph = if active { 0x606060 } else { 0xBFBFBF };
    for (part, at) in [(Part::Up, 0), (Part::Down, len - arrow)] {
        let (l, t, r, b) = if vertical { (0, at, bw, at + arrow) } else { (at, 0, at + arrow, bh) };
        if s.pressed == Some(part) {
            g::fill(dc, l + 1, t + 1, r - 1, b - 1, 0xDADADA);
        }
        // Dreieck: Spitze zur Leistenmitte hin weg
        let (cx, cy) = ((l + r) / 2, (t + b) / 2);
        for i in 0..4 {
            let w = i;
            match (vertical, part) {
                (true, Part::Up) => g::fill(dc, cx - w, cy - 2 + i, cx + w + 1, cy - 1 + i, glyph),
                (true, _) => g::fill(dc, cx - w, cy + 1 - i, cx + w + 1, cy + 2 - i, glyph),
                (false, Part::Up) => g::fill(dc, cx - 2 + i, cy - w, cx - 1 + i, cy + w + 1, glyph),
                (false, _) => g::fill(dc, cx + 1 - i, cy - w, cx + 2 - i, cy + w + 1, glyph),
            }
        }
    }
    if tl > 0 {
        let c = if s.pressed == Some(Part::Thumb) { 0x8A8A8A } else { 0xB8B8B8 };
        let (l, t, r, b) = if vertical { (4, ts + 1, bw - 4, ts + tl - 1) } else { (ts + 1, 4, ts + tl - 1, bh - 4) };
        g::round_rect(dc, l, t, r, b, 4.0, Some(c), None);
    }
    g::delete_dc(dc);
    px
}

// ---- Geometrie im Fenster --------------------------------------------------------------------

/// Zusätzlicher Rand rechts/unten durch WS_VSCROLL/WS_HSCROLL
pub(super) fn nc_bars(style: u32) -> (i32, i32) {
    (if style & WS_VSCROLL != 0 { SB_SIZE } else { 0 }, if style & WS_HSCROLL != 0 { SB_SIZE } else { 0 })
}

/// Leisten eines Fensters (Nicht-Client) in `out` zeichnen; (bx, by) ist der Client-Ursprung
pub(super) fn blit_bars(w: &Wnd, out: &mut [u32], ow: i32, oh: i32, bx: i32, by: i32, clip: (i32, i32, i32, i32)) {
    let (vs, hs) = nc_bars(w.style);
    let (cl, ct, cr, cb) = (clip.0.max(0), clip.1.max(0), clip.2.min(ow), clip.3.min(oh));
    let mut put = |px: &[u32], x0: i32, y0: i32, pw: i32, ph: i32| {
        for y in 0..ph {
            let ty = y0 + y;
            if ty < ct || ty >= cb {
                continue;
            }
            for x in 0..pw {
                let tx = x0 + x;
                if tx >= cl && tx < cr {
                    out[(ty * ow + tx) as usize] = px[(y * pw + x) as usize];
                }
            }
        }
    };
    if vs > 0 {
        put(&draw(true, vs, w.ch, &w.sb[1]), bx + w.cw, by, vs, w.ch);
    }
    if hs > 0 {
        put(&draw(false, w.cw, hs, &w.sb[0]), bx, by + w.ch, w.cw, hs);
    }
    if vs > 0 && hs > 0 {
        put(&vec![0xF0F0F0; (vs * hs) as usize], bx + w.cw, by + w.ch, vs, hs);
    }
}

/// Welche Leiste liegt unter (lx, ly) (Client-Koordinaten von `w`, auch außerhalb des Clients)?
/// Liefert (Leiste, Position entlang, Länge, Dicke).
pub(super) fn bar_at(w: &Wnd, lx: i32, ly: i32) -> Option<(usize, i32, i32, i32)> {
    if w.class_atom == SCROLLBAR_ATOM {
        let vertical = w.style & SBS_VERT != 0;
        return Some(if vertical { (2, ly, w.ch, w.cw) } else { (2, lx, w.cw, w.ch) });
    }
    let (vs, hs) = nc_bars(w.style);
    if vs > 0 && lx >= w.cw && lx < w.cw + vs && ly >= 0 && ly < w.ch {
        return Some((1, ly, w.ch, vs));
    }
    if hs > 0 && ly >= w.ch && ly < w.ch + hs && lx >= 0 && lx < w.cw {
        return Some((0, lx, w.cw, hs));
    }
    None
}

/// Nachricht und Ziel für eine Leiste: Fensterleisten an das Fenster selbst (lParam 0),
/// SCROLLBAR an das Elternfenster (lParam = Steuerelement)
fn target(u: &Ui, hwnd: usize, bar: usize) -> Option<(usize, u32, isize)> {
    let w = u.wnds.get(&hwnd)?;
    Some(match bar {
        0 => (hwnd, WM_HSCROLL, 0),
        1 => (hwnd, WM_VSCROLL, 0),
        _ => (w.parent, if w.style & SBS_VERT != 0 { WM_VSCROLL } else { WM_HSCROLL }, hwnd as isize),
    })
}

fn notify(u: &mut Ui, hwnd: usize, bar: usize, code: usize, pos: i32) {
    if let Some((to, msg, lp)) = target(u, hwnd, bar) {
        if to != 0 {
            enqueue(u, to, msg, code | ((pos as u16 as usize) << 16), lp);
        }
    }
}

/// Neu zeichnen: SCROLLBAR-Steuerelement in seinen Puffer, sonst nur neu anzeigen
fn refresh(u: &mut Ui, hwnd: usize) {
    if let Some(w) = u.wnds.get_mut(&hwnd) {
        if w.class_atom == SCROLLBAR_ATOM {
            let px = draw(w.style & SBS_VERT != 0, w.cw, w.ch, &w.sb[2]);
            if px.len() == w.buf.len() {
                w.buf = px;
            }
        }
    }
    let top = toplevel_of(u, hwnd);
    present(u, top);
}

/// Mausknopf gedrückt auf einer Leiste (Linksklick)
pub(super) fn press(u: &mut Ui, hwnd: usize, bar: usize, p: i32, len: i32, thick: i32) {
    let Some(w) = u.wnds.get_mut(&hwnd) else { return };
    let s = &mut w.sb[bar];
    if s.disabled || !scrollable(s) {
        return;
    }
    let part = hit(p, len, thick, s);
    let (_, ts, _) = geometry(len, thick, s);
    s.pressed = Some(part);
    if part == Part::Thumb {
        s.tracking = true;
        s.track = s.pos;
    }
    let pos = s.pos;
    u.sb_drag = Some(Drag { hwnd, bar, part, grab: p - ts });
    let code = match part {
        Part::Up => Some(SB_LINEUP),
        Part::Down => Some(SB_LINEDOWN),
        Part::PageUp => Some(SB_PAGEUP),
        Part::PageDown => Some(SB_PAGEDOWN),
        Part::Thumb => None,
    };
    if let Some(c) = code {
        notify(u, hwnd, bar, c, 0);
    } else {
        notify(u, hwnd, bar, SB_THUMBTRACK, pos);
    }
    refresh(u, hwnd);
}

/// Zeigerbewegung während des Ziehens (p entlang der Leiste)
pub(super) fn motion(u: &mut Ui, p: i32) {
    let Some(d) = u.sb_drag else { return };
    if d.part != Part::Thumb {
        return;
    }
    let Some((len, thick)) = u.wnds.get(&d.hwnd).and_then(|w| bar_at_len(w, d.bar)) else { return };
    let Some(w) = u.wnds.get_mut(&d.hwnd) else { return };
    let s = &mut w.sb[d.bar];
    let np = pos_from_thumb(p - d.grab, len, thick, s).clamp(s.min, max_pos(s));
    if np != s.track {
        s.track = np;
        notify(u, d.hwnd, d.bar, SB_THUMBTRACK, np);
        refresh(u, d.hwnd);
    }
}

/// Mausknopf losgelassen: Ziehen beenden
pub(super) fn release(u: &mut Ui) {
    let Some(d) = u.sb_drag.take() else { return };
    let Some(w) = u.wnds.get_mut(&d.hwnd) else { return };
    let s = &mut w.sb[d.bar];
    s.pressed = None;
    let track = s.track;
    let was = s.tracking;
    s.tracking = false;
    if was {
        notify(u, d.hwnd, d.bar, SB_THUMBPOSITION, track);
    }
    notify(u, d.hwnd, d.bar, SB_ENDSCROLL, 0);
    refresh(u, d.hwnd);
}

/// Länge und Dicke einer Leiste
fn bar_at_len(w: &Wnd, bar: usize) -> Option<(i32, i32)> {
    match bar {
        0 => Some((w.cw, SB_SIZE)),
        1 => Some((w.ch, SB_SIZE)),
        _ if w.style & SBS_VERT != 0 => Some((w.ch, w.cw)),
        _ => Some((w.cw, w.ch)),
    }
}

/// Ursprung des Clients von `hwnd` in Client-Koordinaten seines Top-Levels
pub(super) fn origin(u: &Ui, mut h: usize) -> (i32, i32) {
    let (mut x, mut y) = (0, 0);
    while let Some(w) = u.wnds.get(&h) {
        if w.style & WS_CHILD == 0 {
            break;
        }
        x += w.x;
        y += w.y;
        h = w.parent;
    }
    (x, y)
}

/// Zeigerposition (Client des Top-Levels) entlang der gezogenen Leiste
pub(super) fn along(u: &Ui, x: i32, y: i32) -> Option<i32> {
    let d = u.sb_drag?;
    let w = u.wnds.get(&d.hwnd)?;
    let (ox, oy) = origin(u, d.hwnd);
    let vertical = d.bar == 1 || (d.bar == 2 && w.style & SBS_VERT != 0);
    Some(if vertical { y - oy } else { x - ox })
}

// ---- Leisten ein-/ausblenden (Client-Größe ändert sich, Außengröße bleibt) ----------------------

/// Stilbits der Fensterleisten setzen; liefert die neue Client-Größe, falls sie sich geändert hat
fn set_style_bars(u: &mut Ui, hwnd: usize, mask: u32, on: bool) -> Option<(i32, i32)> {
    let w = u.wnds.get_mut(&hwnd)?;
    let old = w.style;
    let new = if on { old | mask } else { old & !mask };
    if new == old {
        return None;
    }
    let (ov, oh) = nc_bars(old);
    let (nv, nh) = nc_bars(new);
    w.style = new;
    let (cw, ch) = ((w.cw + ov - nv).max(1), (w.ch + oh - nh).max(1));
    let mut nb = vec![0xFFFFFFu32; (cw * ch) as usize];
    for y in 0..ch.min(w.ch) {
        for x in 0..cw.min(w.cw) {
            nb[(y * cw + x) as usize] = w.buf[(y * w.cw + x) as usize];
        }
    }
    w.buf = nb;
    w.cw = cw;
    w.ch = ch;
    w.invalid = Some((0, 0, cw, ch));
    w.erase = true;
    Some((cw, ch))
}

fn style_bit(bar: i32) -> u32 {
    match bar {
        SB_HORZ => WS_HSCROLL,
        SB_VERT => WS_VSCROLL,
        _ => WS_HSCROLL | WS_VSCROLL,
    }
}

/// Nach einer Änderung: Fensterleiste je nach Bereich ein- oder ausblenden (wie Windows),
/// WM_SIZE senden, neu anzeigen
fn after_change(hwnd: usize, bar: i32, keep: bool) {
    let resized = ui(|u| {
        let r = if bar == SB_HORZ || bar == SB_VERT {
            let s = u.wnds.get(&hwnd).map(|w| w.sb[bar as usize]);
            match s {
                Some(s) => {
                    let need = scrollable(&s);
                    if let Some(w) = u.wnds.get_mut(&hwnd) {
                        // SIF_DISABLENOSCROLL: Leiste bleibt sichtbar, aber gesperrt
                        w.sb[bar as usize].disabled = keep && !need;
                    }
                    set_style_bars(u, hwnd, style_bit(bar), need || keep)
                }
                None => None,
            }
        } else {
            None
        };
        refresh(u, hwnd);
        r
    });
    if let Some((cw, ch)) = resized {
        send(hwnd, WM_SIZE, 0, mk_lparam(cw, ch));
    }
    wake();
}

fn index(bar: i32) -> Option<usize> {
    match bar {
        SB_HORZ => Some(0),
        SB_VERT => Some(1),
        SB_CTL => Some(2),
        _ => None,
    }
}

/// Für eingebaute Steuerelemente (LISTBOX): Bereich, Seite und Position setzen; nur bei Änderung
/// neu anzeigen bzw. die Leiste ein-/ausblenden
pub(super) fn set_info(hwnd: usize, bar: usize, min: i32, max: i32, page: u32, pos: i32, keep: bool) {
    let changed = ui(|u| {
        let w = u.wnds.get_mut(&hwnd)?;
        let s = &mut w.sb[bar];
        let old = (s.min, s.max, s.page, s.pos);
        s.min = min;
        s.max = max.max(min);
        s.page = page.min((s.max as i64 - s.min as i64 + 1) as u32);
        s.pos = pos.clamp(s.min, max_pos(s));
        let bit = if bar == 0 { WS_HSCROLL } else { WS_VSCROLL };
        let shown = w.style & bit != 0;
        Some(old != (s.min, s.max, s.page, s.pos) || shown != (scrollable(s) || keep))
    });
    if changed == Some(true) {
        after_change(hwnd, bar as i32, keep);
    }
}

// ---- API -----------------------------------------------------------------------------------

unsafe extern "win64" fn SetScrollInfo(hwnd: usize, bar: i32, si: *const ScrollInfo, redraw: i32) -> i32 {
    let _ = redraw;
    let Some(i) = index(bar) else { return 0 };
    if si.is_null() {
        return 0;
    }
    let si = &*si;
    let r = ui(|u| {
        let w = u.wnds.get_mut(&hwnd)?;
        let s = &mut w.sb[i];
        if si.mask & SIF_RANGE != 0 {
            s.min = si.min;
            s.max = si.max.max(si.min);
        }
        if si.mask & SIF_PAGE != 0 {
            s.page = si.page.min((s.max as i64 - s.min as i64 + 1).max(0) as u32);
        }
        if si.mask & SIF_POS != 0 {
            s.pos = si.pos;
        }
        s.pos = s.pos.clamp(s.min, max_pos(s));
        Some(s.pos)
    });
    let Some(pos) = r else {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    after_change(hwnd, bar, si.mask & SIF_DISABLENOSCROLL != 0);
    pos
}

unsafe extern "win64" fn GetScrollInfo(hwnd: usize, bar: i32, si: *mut ScrollInfo) -> i32 {
    let Some(i) = index(bar) else { return 0 };
    if si.is_null() {
        return 0;
    }
    let Some(s) = ui(|u| u.wnds.get(&hwnd).map(|w| w.sb[i])) else { return 0 };
    let si = &mut *si;
    if si.mask & SIF_RANGE != 0 {
        si.min = s.min;
        si.max = s.max;
    }
    if si.mask & SIF_PAGE != 0 {
        si.page = s.page;
    }
    if si.mask & SIF_POS != 0 {
        si.pos = s.pos;
    }
    if si.mask & SIF_TRACKPOS != 0 {
        si.track = if s.tracking { s.track } else { s.pos };
    }
    1
}

extern "win64" fn SetScrollPos(hwnd: usize, bar: i32, pos: i32, redraw: i32) -> i32 {
    let Some(i) = index(bar) else { return 0 };
    let _ = redraw;
    let old = ui(|u| {
        let w = u.wnds.get_mut(&hwnd)?;
        let s = &mut w.sb[i];
        let old = s.pos;
        s.pos = pos.clamp(s.min, max_pos(s));
        Some(old)
    });
    if old.is_some() {
        ui(|u| refresh(u, hwnd));
        wake();
    }
    old.unwrap_or(0)
}

extern "win64" fn GetScrollPos(hwnd: usize, bar: i32) -> i32 {
    index(bar).and_then(|i| ui(|u| u.wnds.get(&hwnd).map(|w| w.sb[i].pos))).unwrap_or(0)
}

extern "win64" fn SetScrollRange(hwnd: usize, bar: i32, min: i32, max: i32, redraw: i32) -> i32 {
    let si = ScrollInfo { size: 28, mask: SIF_RANGE, min, max, page: 0, pos: 0, track: 0 };
    // SAFETY: lokale Struktur
    unsafe { SetScrollInfo(hwnd, bar, &si, redraw) };
    1
}

unsafe extern "win64" fn GetScrollRange(hwnd: usize, bar: i32, min: *mut i32, max: *mut i32) -> i32 {
    let Some(i) = index(bar) else { return 0 };
    let Some(s) = ui(|u| u.wnds.get(&hwnd).map(|w| w.sb[i])) else { return 0 };
    if !min.is_null() {
        *min = s.min;
    }
    if !max.is_null() {
        *max = s.max;
    }
    1
}

extern "win64" fn ShowScrollBar(hwnd: usize, bar: i32, show: i32) -> i32 {
    if bar == SB_CTL {
        return super::ShowWindow(hwnd, if show != 0 { 5 } else { 0 });
    }
    if !(SB_HORZ..=SB_BOTH).contains(&bar) {
        return 0;
    }
    let resized = ui(|u| set_style_bars(u, hwnd, style_bit(bar), show != 0));
    ui(|u| refresh(u, hwnd));
    if let Some((cw, ch)) = resized {
        send(hwnd, WM_SIZE, 0, mk_lparam(cw, ch));
    }
    wake();
    1
}

extern "win64" fn EnableScrollBar(hwnd: usize, bar: i32, arrows: u32) -> i32 {
    let bars: &[usize] = match bar {
        SB_HORZ => &[0],
        SB_VERT => &[1],
        SB_CTL => &[2],
        SB_BOTH => &[0, 1],
        _ => return 0,
    };
    // Nur ganz an/aus: einzelne Pfeile (ESB_DISABLE_LTUP/RTDN) sperren die ganze Leiste
    let ok = ui(|u| {
        let w = u.wnds.get_mut(&hwnd)?;
        for b in bars {
            w.sb[*b].disabled = arrows != ESB_ENABLE_BOTH;
        }
        refresh(u, hwnd);
        Some(())
    });
    wake();
    ok.is_some() as i32
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Rc {
    l: i32,
    t: i32,
    r: i32,
    b: i32,
}

/// Client-Inhalt verschieben, frei gewordene Fläche ungültig machen (ScrollWindowEx)
unsafe extern "win64" fn ScrollWindowEx(
    hwnd: usize,
    dx: i32,
    dy: i32,
    scroll: *const Rc,
    clip: *const Rc,
    _rgn: usize,
    update: *mut Rc,
    flags: u32,
) -> i32 {
    const SW_SCROLLCHILDREN: u32 = 1;
    const SW_INVALIDATE: u32 = 2;
    const SW_ERASE: u32 = 4;
    let sc = if scroll.is_null() { None } else { Some(*scroll) };
    let cl = if clip.is_null() { None } else { Some(*clip) };
    let r = ui(|u| {
        let w = u.wnds.get_mut(&hwnd)?;
        let (cw, ch) = (w.cw, w.ch);
        let full = Rc { l: 0, t: 0, r: cw, b: ch };
        let s = sc.unwrap_or(full);
        let c = cl.unwrap_or(full);
        // Zielbereich: verschobene Quelle, beschnitten auf Clip und Client
        let (l, t, r, b) = (s.l.max(c.l).max(0), s.t.max(c.t).max(0), s.r.min(c.r).min(cw), s.b.min(c.b).min(ch));
        if l < r && t < b {
            let old = w.buf.clone();
            for y in t..b {
                for x in l..r {
                    let (sx, sy) = (x - dx, y - dy);
                    if sx >= s.l && sx < s.r && sy >= s.t && sy < s.b && sx >= 0 && sy >= 0 && sx < cw && sy < ch {
                        w.buf[(y * cw + x) as usize] = old[(sy * cw + sx) as usize];
                    }
                }
            }
        }
        // Frei gewordener Streifen (als ein umschließendes Rechteck)
        let ex = if dx > 0 {
            (l, t, (l + dx).min(r), b)
        } else if dx < 0 {
            ((r + dx).max(l), t, r, b)
        } else {
            (l, t, l, t)
        };
        let ey = if dy > 0 {
            (l, t, r, (t + dy).min(b))
        } else if dy < 0 {
            (l, (b + dy).max(t), r, b)
        } else {
            (l, t, l, t)
        };
        let mut inv: Option<(i32, i32, i32, i32)> = None;
        for e in [ex, ey] {
            if e.0 < e.2 && e.1 < e.3 {
                inv = Some(match inv {
                    Some(i) => (i.0.min(e.0), i.1.min(e.1), i.2.max(e.2), i.3.max(e.3)),
                    None => e,
                });
            }
        }
        if flags & SW_INVALIDATE != 0 {
            if let Some(e) = inv {
                w.invalid = Some(match w.invalid {
                    Some(i) => (i.0.min(e.0), i.1.min(e.1), i.2.max(e.2), i.3.max(e.3)),
                    None => e,
                });
                if flags & SW_ERASE != 0 {
                    w.erase = true;
                }
            }
        }
        if flags & SW_SCROLLCHILDREN != 0 {
            let kids: Vec<usize> = u.wnds.iter().filter(|(_, k)| k.parent == hwnd && k.style & WS_CHILD != 0).map(|(h, _)| *h).collect();
            for k in kids {
                if let Some(k) = u.wnds.get_mut(&k) {
                    k.x += dx;
                    k.y += dy;
                }
            }
        }
        let top = toplevel_of(u, hwnd);
        present(u, top);
        Some(inv)
    });
    let Some(inv) = r else { return 0 };
    if !update.is_null() {
        let (l, t, r, b) = inv.unwrap_or((0, 0, 0, 0));
        *update = Rc { l, t, r, b };
    }
    wake();
    if inv.is_some() {
        2 // SIMPLEREGION
    } else {
        1 // NULLREGION
    }
}

unsafe extern "win64" fn ScrollWindow(hwnd: usize, dx: i32, dy: i32, rect: *const Rc, clip: *const Rc) -> i32 {
    // Ohne Rechteck verschiebt Windows auch die Kindfenster
    let flags = 2 | 4 | if rect.is_null() { 1 } else { 0 };
    (ScrollWindowEx(hwnd, dx, dy, rect, clip, 0, std::ptr::null_mut(), flags) != 0) as i32
}

// ---- SCROLLBAR ---------------------------------------------------------------------------------

pub extern "win64" fn scrollbar_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    const WM_PAINT: u32 = 0x000F;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_CREATE: u32 = 0x0001;
    match msg {
        WM_CREATE => {
            // Standardbereich wie Windows: 0…100
            ui(|u| {
                if let Some(w) = u.wnds.get_mut(&hwnd) {
                    w.sb[2] = Sb { min: 0, max: 100, ..Default::default() };
                }
            });
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            // PAINTSTRUCT (72 Bytes) 8-Byte-ausgerichtet: BeginPaint schreibt den HDC als usize
            let mut ps = [0usize; 9];
            // SAFETY: lokale, ausgerichtete PAINTSTRUCT; der Inhalt kommt aus draw()
            unsafe {
                BeginPaint(hwnd, ps.as_mut_ptr() as *mut u8);
                ui(|u| refresh(u, hwnd));
                EndPaint(hwnd, ps.as_ptr() as *const u8);
            }
            0
        }
        WM_SIZE => {
            ui(|u| refresh(u, hwnd));
            0
        }
        _ => def_window_proc(hwnd, msg, wp, lp, true),
    }
}

pub(super) fn exports() -> crate::win::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SetScrollInfo,
        GetScrollInfo,
        SetScrollPos,
        GetScrollPos,
        SetScrollRange,
        GetScrollRange,
        ShowScrollBar,
        EnableScrollBar,
        ScrollWindow,
        ScrollWindowEx,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_follows_position() {
        let mut s = Sb { min: 0, max: 99, page: 10, pos: 0, ..Default::default() };
        let (arrow, ts, tl) = geometry(217, 17, &s);
        assert_eq!(arrow, 17);
        assert_eq!(ts, 17);
        assert_eq!(tl, 18); // 183 * 10 / 100
        s.pos = max_pos(&s);
        assert_eq!(max_pos(&s), 90);
        let (_, ts, tl) = geometry(217, 17, &s);
        assert_eq!(ts + tl, 217 - 17);
        assert_eq!(pos_from_thumb(ts, 217, 17, &s), 90);
        assert_eq!(hit(5, 217, 17, &s), Part::Up);
        assert_eq!(hit(210, 217, 17, &s), Part::Down);
        assert_eq!(hit(30, 217, 17, &s), Part::PageUp);
        assert_eq!(hit(ts + 2, 217, 17, &s), Part::Thumb);
    }

    #[test]
    fn nothing_to_scroll() {
        let s = Sb { min: 0, max: 9, page: 10, ..Default::default() };
        assert!(!scrollable(&s));
        assert_eq!(geometry(200, 17, &s).2, 0);
        let s = Sb { min: 0, max: 10, page: 10, ..Default::default() };
        assert!(scrollable(&s));
    }
}
