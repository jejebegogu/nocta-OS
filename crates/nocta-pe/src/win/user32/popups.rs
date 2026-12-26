//! Aufklappfenster, die Programme selbst zeichnen (Menüs und Auswahllisten von Browsern und
//! Oberflächen-Baukästen, Quickinfos), und durchscheinende Fenster.
//!
//! Quellen: Microsoft-Dokumentation „Window Styles“, „Extended Window Styles“, „Layered Windows“,
//! „UpdateLayeredWindow“, „SetLayeredWindowAttributes“, „BLENDFUNCTION“.
//!
//! Unter Windows sind das gewöhnliche Top-Level-Fenster ohne Rahmen an einer Bildschirmstelle.
//! Wayland kennt keine Bildschirmkoordinaten; ein `xdg_popup` liegt relativ zu seinem Fenster.
//! Weil bei uns der Client-Bereich des obersten Fensters als Bildschirm gilt (`client_origin`),
//! ist die Lage des Popups genau diese Stelle (D-070). Ein Eingabe-Grab nehmen wir nicht: Die
//! Programme erkennen Klicks daneben selbst, mit SetCapture oder am Fokuswechsel.

use super::*;
use crate::wow;
use smithay_client_toolkit::shell::{xdg::XdgSurface, WaylandSurface};

const WS_EX_TOPMOST: u32 = 8;
const WS_EX_TRANSPARENT: u32 = 0x20;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_EX_APPWINDOW: u32 = 0x4_0000;
const WS_EX_LAYERED: u32 = 0x8_0000;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const ERROR_INVALID_PARAMETER: u32 = 87;

/// Wayland-Seite eines Top-Level-Fensters
pub(super) enum Shell {
    Window(smithay_client_toolkit::shell::xdg::window::Window),
    /// Popup und das Fenster, zu dem es gehört
    Popup(smithay_client_toolkit::shell::xdg::popup::Popup, usize),
}
impl Shell {
    pub fn surface(&self) -> &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface {
        match self {
            Shell::Window(w) => w.wl_surface(),
            Shell::Popup(p, _) => p.wl_surface(),
        }
    }
    pub fn xdg_surface(&self) -> &smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_surface::XdgSurface {
        match self {
            Shell::Window(w) => w.xdg_surface(),
            Shell::Popup(p, _) => p.xdg_surface(),
        }
    }
    pub fn window(&self) -> Option<&smithay_client_toolkit::shell::xdg::window::Window> {
        match self {
            Shell::Window(w) => Some(w),
            Shell::Popup(..) => None,
        }
    }
}

/// Ein rahmenloses Fenster, das nach seinen Stilen nur kurz über einem anderen liegt. Rahmenlose
/// Hauptfenster (Spiele, Startbilder) tragen diese Stile nicht oder haben kein Fenster unter sich.
fn is_overlay(w: &Wnd) -> bool {
    let brief = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | if w.parent != 0 { WS_EX_TOPMOST } else { 0 };
    w.style & WS_CHILD == 0
        && w.style & WS_POPUP != 0
        && w.style & WS_CAPTION != WS_CAPTION
        && w.style & WS_THICKFRAME == 0
        && w.exstyle & brief != 0
        && w.exstyle & WS_EX_APPWINDOW == 0
        && !matches!(w.toplevel, Some(Shell::Window(_)))
}
/// Lage des Client-Bereichs auf dem „Bildschirm“, wenn das Fenster ein Aufklappfenster ist
pub(super) fn origin(w: &Wnd) -> (i32, i32) {
    if !is_overlay(w) {
        return (0, 0);
    }
    let (l, t, ..) = frame_size(w.style);
    (w.x + l, w.y + t)
}
/// Fenster, zu dem ein angezeigtes Aufklappfenster gehört, sonst das Fenster selbst
pub(super) fn base(u: &Ui, top: usize) -> usize {
    match u.wnds.get(&top).and_then(|w| w.toplevel.as_ref()) {
        Some(Shell::Popup(_, b)) => *b,
        _ => top,
    }
}
/// Angezeigtes Fenster, über dem `hwnd` aufklappen kann: Besitzer, sonst das aktive des Programms
fn find_base(u: &Ui, hwnd: usize) -> Option<usize> {
    let w = u.wnds.get(&hwnd).filter(|w| is_overlay(w))?;
    [w.parent, u.active, u.focus]
        .into_iter()
        .map(|h| base(u, toplevel_of(u, h)))
        .find(|h| *h != hwnd && u.wnds.get(h).is_some_and(|b| b.mapped && matches!(b.toplevel, Some(Shell::Window(_)))))
}
/// Ein schmaler durchscheinender Streifen außen an der ganzen Kante eines Fensters: Schatten, wie ihn
/// Programme (Office) um ihre Fenster legen. Den Schatten zeichnet hier der Compositor, und nur er weiß,
/// wo das Fenster wirklich steht; der Streifen landete irgendwo. Er gilt als sichtbar, erscheint aber nicht.
fn is_shade(u: &Ui, hwnd: usize) -> bool {
    const THICK: i32 = 32;
    let Some(s) = u.wnds.get(&hwnd).filter(|w| is_overlay(w) && w.exstyle & WS_EX_LAYERED != 0) else { return false };
    let (l, t, r, b) = (s.x, s.y, s.x + s.cw, s.y + s.ch);
    let along = |w: &Wnd| {
        let (fl, ft, fr, fb) = nc_size(w.style, w.bars);
        let bar = if w.menu != 0 { menus::MENU_H } else { 0 };
        let (x0, y0, x1, y1) = (w.x, w.y, w.x + w.cw + fl + fr, w.y + w.ch + ft + fb + bar);
        let beside = (r == x0 || l == x1) && r - l <= THICK && t <= y0 && b >= y1 && t >= y0 - THICK && b <= y1 + THICK;
        let above = (b == y0 || t == y1) && b - t <= THICK && l <= x0 && r >= x1 && l >= x0 - THICK && r <= x1 + THICK;
        beside || above
    };
    u.wnds.iter().any(|(h, w)| *h != hwnd && matches!(w.toplevel, Some(Shell::Window(_))) && along(w))
}
/// Popup für `hwnd` anlegen. `false`: Es ist keins oder es fehlt ein Fenster darunter.
pub(super) fn open(u: &mut Ui, hwnd: usize) -> bool {
    if is_shade(u, hwnd) {
        return true;
    }
    let Some(b) = find_base(u, hwnd) else { return false };
    let (place, size) = placement(u, hwnd, b);
    let Some(parent) = u.wnds[&b].toplevel.as_ref().map(|t| t.xdg_surface().clone()) else { return false };
    let Some(wl) = u.wl.as_mut() else { return false };
    match wl.create_overlay(&parent, place, size) {
        Ok(p) => {
            let w = u.wnds.get_mut(&hwnd).expect("oben gefunden");
            w.surface = wl::surface_id(p.wl_surface());
            w.toplevel = Some(Shell::Popup(p, b));
            true
        }
        Err(e) => {
            eprintln!("nocta-pe: Aufklappfenster kann nicht geöffnet werden: {e}");
            false
        }
    }
}
/// Lage auf der Fläche des Fensters darunter (dort liegt die Menüleiste mit) und Größe
fn placement(u: &Ui, hwnd: usize, base: usize) -> ((i32, i32), (i32, i32)) {
    let w = &u.wnds[&hwnd];
    let (x, y) = origin(w);
    ((x, y + bar_h(u, base)), (w.cw, w.ch))
}
/// Nach SetWindowPos: angezeigtes Popup verschieben
pub(super) fn moved(u: &mut Ui, hwnd: usize) {
    let Some(w) = u.wnds.get(&hwnd) else { return };
    let Some(Shell::Popup(p, b)) = w.toplevel.as_ref() else {
        // Bisher ein Schatten (`is_shade`), jetzt vielleicht nicht mehr
        if w.visible && is_overlay(w) && find_base(u, hwnd).is_some() {
            open(u, hwnd);
        }
        return;
    };
    let (p, b) = (p.clone(), *b);
    if is_shade(u, hwnd) {
        return close(u, hwnd);
    }
    let (place, size) = placement(u, hwnd, b);
    let in_place = u.wl.as_mut().is_some_and(|wl| wl.move_overlay(&p, place, size));
    drop(p);
    if !in_place {
        close(u, hwnd);
        open(u, hwnd);
    }
}
/// Der Compositor hat das Popup gesetzt, am Bildschirmrand auch versetzt
pub(super) fn configured(u: &mut Ui, surface: u32, x: i32, y: i32) {
    let h = hwnd_for_surface(u, surface);
    let b = base(u, h);
    let bar = bar_h(u, b);
    let Some(w) = u.wnds.get_mut(&h) else { return };
    let (l, t, ..) = frame_size(w.style);
    (w.x, w.y) = (x - l, y - bar - t);
    w.mapped = true;
    present(u, h);
}
fn close(u: &mut Ui, hwnd: usize) {
    if let Some(w) = u.wnds.get_mut(&hwnd) {
        w.toplevel = None;
        w.mapped = false;
        w.surface = 0;
    }
}
/// Popups über `base` schließen, bevor dessen Wayland-Fenster verschwindet (verlangt das Protokoll)
pub(super) fn close_over(u: &mut Ui, base: usize) {
    let all: Vec<usize> =
        u.wnds.iter().filter(|(_, w)| matches!(w.toplevel, Some(Shell::Popup(_, b)) if b == base)).map(|(h, _)| *h).collect();
    for h in all {
        detach_gpu(u, h);
        close(u, h);
    }
}
/// Aufklappfenster an einer Bildschirmstelle, das zuletzt erzeugte zuerst
pub(super) fn at(u: &Ui, x: i32, y: i32) -> Option<usize> {
    let hit = |w: &Wnd| {
        let (ox, oy) = origin(w);
        w.visible && matches!(w.toplevel, Some(Shell::Popup(..))) && x >= ox && y >= oy && x < ox + w.cw && y < oy + w.ch
    };
    u.wnds.iter().filter(|(_, w)| hit(w)).map(|(h, _)| *h).max()
}

/// Deckkraft der gezeichneten Pixel gilt (Desktopfenster-Manager). `false`: kein Aufklappfenster
pub(super) fn set_alpha(hwnd: usize, on: bool) -> bool {
    ui(|u| {
        let Some(w) = u.wnds.get_mut(&hwnd).filter(|w| is_overlay(w)) else { return false };
        w.layer = if on { Layer::PerPixel(255) } else { Layer::Opaque };
        present(u, hwnd);
        true
    })
}

// ---- Durchscheinende Fenster (WS_EX_LAYERED) ------------------------------------------------------

/// Wie die Pixel des Fensters mit dem Bild dahinter gemischt werden
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Layer {
    #[default]
    Opaque,
    /// Deckkraft je Pixel (oberstes Byte, Farben schon damit malgenommen) und fürs ganze Fenster
    PerPixel(u8),
    /// Deckkraft fürs ganze Fenster und eine durchsichtige Farbe (0x00RRGGBB)
    Whole(u8, Option<u32>),
}
impl Layer {
    /// Pixel des Fensters → 0xAARRGGBB, Farben mit der Deckkraft malgenommen (wl_shm)
    pub fn pixel(self, p: u32) -> u32 {
        let scale = |p: u32, a: u8| match a {
            255 => p,
            _ => (0..4).fold(0, |v, i| v | ((p >> (8 * i) & 0xFF) * a as u32 / 255) << (8 * i)),
        };
        match self {
            Layer::Opaque => p | 0xFF00_0000,
            Layer::PerPixel(a) => scale(p, a),
            Layer::Whole(_, Some(key)) if p & 0xFF_FFFF == key => 0,
            Layer::Whole(a, _) => scale(p | 0xFF00_0000, a),
        }
    }
}
/// COLORREF 0x00BBGGRR ↔ 0x00RRGGBB
fn swap(c: u32) -> u32 {
    (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF
}

const LWA_COLORKEY: u32 = 1;
const LWA_ALPHA: u32 = 2;

extern "win64" fn SetLayeredWindowAttributes(hwnd: usize, key: u32, alpha: u32, flags: u32) -> i32 {
    let ok = ui(|u| {
        let Some(w) = u.wnds.get_mut(&hwnd).filter(|w| w.exstyle & WS_EX_LAYERED != 0) else { return false };
        let a = if flags & LWA_ALPHA != 0 { alpha as u8 } else { 255 };
        w.layer = Layer::Whole(a, (flags & LWA_COLORKEY != 0).then(|| swap(key)));
        present(u, hwnd);
        true
    });
    if !ok {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
    }
    ok as i32
}
/// Schlägt wie dokumentiert fehl, solange SetLayeredWindowAttributes nicht gerufen wurde
unsafe extern "win64" fn GetLayeredWindowAttributes(hwnd: usize, key: *mut u32, alpha: *mut u8, flags: *mut u32) -> i32 {
    let Some(Layer::Whole(a, k)) = ui(|u| u.wnds.get(&hwnd).map(|w| w.layer)) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if let Some(p) = key.as_mut() {
        *p = swap(k.unwrap_or(0));
    }
    if let Some(p) = alpha.as_mut() {
        *p = a;
    }
    if let Some(p) = flags.as_mut() {
        *p = LWA_ALPHA | if k.is_some() { LWA_COLORKEY } else { 0 };
    }
    1
}

/// Inhalt, Lage und Größe auf einmal setzen. `blend`: BLENDFUNCTION { Op, Flags, Alpha, Format }
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn UpdateLayeredWindow(
    hwnd: usize,
    _screen: usize,
    place: *const [i32; 2],
    size: *const [i32; 2],
    src: usize,
    from: *const [i32; 2],
    key: u32,
    blend: *const [u8; 4],
    flags: u32,
) -> i32 {
    const ULW_COLORKEY: u32 = 1;
    const ULW_ALPHA: u32 = 2;
    // Nach SetLayeredWindowAttributes geht UpdateLayeredWindow laut Beschreibung nicht mehr
    let usable = |w: &&Wnd| w.exstyle & WS_EX_LAYERED != 0 && !matches!(w.layer, Layer::Whole(..));
    if !ui(|u| u.wnds.get(&hwnd).is_some_and(|w| usable(&w))) || (src != 0 && size.is_null()) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (p, s) = (place.as_ref(), size.as_ref());
    if p.is_some() || s.is_some() {
        let keep = SWP_NOZORDER | SWP_NOREDRAW | if p.is_none() { SWP_NOMOVE } else { 0 } | if s.is_none() { SWP_NOSIZE } else { 0 };
        let ([x, y], [w, h]) = (p.copied().unwrap_or_default(), s.copied().unwrap_or_default());
        set_window_pos(hwnd, 0, x, y, w, h, keep);
    }
    // Das Bild außerhalb der Fenstersperre holen, gdi32 hat seine eigene
    let image = if src != 0 {
        let [x, y] = from.as_ref().copied().unwrap_or_default();
        let (w, h) = client_size(hwnd).unwrap_or_default();
        match crate::win::gdi32::raw_pixels(src, x, y, w, h) {
            Some(i) => Some(i),
            None => {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return 0;
            }
        }
    } else {
        None
    };
    ui(|u| {
        let Some(w) = u.wnds.get_mut(&hwnd) else { return 0 };
        if let Some(i) = image.filter(|i| i.len() == w.buf.len()) {
            w.buf = i;
            w.drawn = true;
            w.invalid = None;
        }
        w.layer = match blend.as_ref() {
            Some(b) if flags & ULW_ALPHA != 0 && b[3] & 1 != 0 => Layer::PerPixel(b[2]),
            Some(b) if flags & ULW_ALPHA != 0 => {
                // Ohne Deckkraft je Pixel zählt nur die fürs Fenster
                w.buf.iter_mut().for_each(|p| *p |= 0xFF00_0000);
                Layer::PerPixel(b[2])
            }
            _ if flags & ULW_COLORKEY != 0 => {
                let key = swap(key);
                w.buf.iter_mut().for_each(|p| *p = if *p & 0xFF_FFFF == key { 0 } else { *p | 0xFF00_0000 });
                Layer::PerPixel(255)
            }
            _ => Layer::Opaque,
        };
        present(u, hwnd);
        1
    })
}
/// Wie UpdateLayeredWindow, Angaben in UPDATELAYEREDWINDOWINFO; prcDirty ist nur ein Hinweis
unsafe extern "win64" fn UpdateLayeredWindowIndirect(hwnd: usize, info: *const u8) -> i32 {
    let ps = wow::ptr_size();
    if info.is_null() || (info as *const u32).read_unaligned() as usize != 10 * ps {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let ptr = |i: usize| wow::get_ptr(info.add(i * ps));
    let int = |i: usize| (info.add(i * ps) as *const u32).read_unaligned();
    UpdateLayeredWindow(hwnd, ptr(1), ptr(2) as _, ptr(3) as _, ptr(4), ptr(5) as _, int(6), ptr(7) as _, int(8))
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![SetLayeredWindowAttributes, GetLayeredWindowAttributes, UpdateLayeredWindow, UpdateLayeredWindowIndirect]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deckkraft() {
        assert_eq!(Layer::Opaque.pixel(0x0012_3456), 0xFF12_3456);
        assert_eq!(Layer::PerPixel(255).pixel(0x8010_2030), 0x8010_2030);
        assert_eq!(Layer::Whole(0, None).pixel(0xFF_FFFF), 0);
        assert_eq!(Layer::Whole(128, Some(0xFF00FF)).pixel(0xFF00FF), 0);
        assert_eq!(Layer::Whole(128, Some(0xFF00FF)).pixel(0xFFFFFF), 0x8080_8080);
        assert_eq!(swap(0x0011_2233), 0x0033_2211);
    }
}
