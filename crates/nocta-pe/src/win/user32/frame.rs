//! Fensterzustand (maximiert, minimiert) und eigene Titelleisten.
//!
//! Den Rahmen zeichnet Nocta. Programme mit eigener Titelleiste malen sie in ihre Clientfläche und
//! sagen über WM_NCHITTEST, was unter dem Zeiger liegt. Aus Mausnachrichten werden dann wie unter
//! Windows die WM_NC-Nachrichten, und DefWindowProc macht daraus Verschieben, Größe ziehen,
//! Maximieren, Minimieren und Schließen. Das Bewegen selbst übernimmt der Compositor (xdg_toplevel).
//!
//! Quelle: Microsoft-Dokumentation zu WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_SYSCOMMAND, ShowWindow
//! und TrackMouseEvent.

use super::*;
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;

const WM_NCMOUSEMOVE: u32 = 0x00A0;
pub(super) const WM_NCLBUTTONDOWN: u32 = 0x00A1;
pub(super) const WM_NCLBUTTONUP: u32 = 0x00A2;
pub(super) const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
pub(super) const WM_NCHITTEST: u32 = 0x0084;
pub(super) const WM_MOUSEACTIVATE: u32 = 0x0021;
const MA_ACTIVATE: isize = 1;
const MA_ACTIVATEANDEAT: isize = 2;
const MA_NOACTIVATEANDEAT: isize = 4;

pub(super) const SC_SIZE: usize = 0xF000;
pub(super) const SC_MOVE: usize = 0xF010;
pub(super) const SC_MINIMIZE: usize = 0xF020;
pub(super) const SC_MAXIMIZE: usize = 0xF030;
pub(super) const SC_RESTORE: usize = 0xF120;

const HTTRANSPARENT: isize = -1;
const HTCLIENT: isize = 1;
const HTCAPTION: usize = 2;
const HTGROWBOX: usize = 4;
const HTMINBUTTON: usize = 8;
const HTMAXBUTTON: usize = 9;
const HTLEFT: usize = 10;
const HTBOTTOMRIGHT: usize = 17;
const HTCLOSE: usize = 20;

const SIZE_MINIMIZED: usize = 1;
const SIZE_MAXIMIZED: usize = 2;

pub(super) const WS_MINIMIZE: u32 = 0x2000_0000;
pub(super) const WS_MAXIMIZE: u32 = 0x0100_0000;

/// Merker der Titelleisten: letzter Klick für Doppelklicks
#[derive(Default)]
pub(super) struct Track {
    click: Option<(usize, u32, (i32, i32), u32)>,
}

// ---- Wer zeichnet die Titelleiste? -------------------------------------------------------------

/// Zwei Leisten übereinander will niemand: Zeichnet das Programm Titel und Knöpfe selbst, lässt
/// Nocta seine weg. Windows kennt dafür keinen Schalter, es zeigt sich am Verhalten des Fensters.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Title {
    /// Noch die von Nocta; nächstes Nachsehen und der Abstand danach
    Nocta(Option<Instant>, Duration),
    Own,
}

impl Default for Title {
    fn default() -> Title {
        Title::Nocta(None, Duration::from_millis(100))
    }
}

/// Fenster dieses Threads ansehen, solange Nocta ihre Titelleiste zeichnet. Webseiten legen ihren
/// Ziehbereich erst fest, wenn sie geladen sind, deshalb mehrmals mit wachsendem Abstand.
pub(super) fn find_own_titles() {
    let me = tid();
    let now = Instant::now();
    let due: Vec<usize> = ui(|u| {
        let mut due = Vec::new();
        for (h, w) in u.wnds.iter_mut().filter(|(_, w)| w.tid == me && w.mapped && w.visible) {
            let Title::Nocta(at, wait) = w.title_bar else { continue };
            if at.is_some_and(|t| t > now) || w.toplevel.as_ref().and_then(|s| s.window()).is_none() {
                continue;
            }
            w.title_bar = Title::Nocta(Some(now + wait), (wait * 2).min(Duration::from_secs(2)));
            due.push(*h);
        }
        due
    });
    for h in due {
        if own_title(h) {
            ui(|u| {
                let Some(w) = u.wnds.get_mut(&h) else { return };
                w.title_bar = Title::Own;
                if let Some(win) = w.toplevel.as_ref().and_then(|s| s.window()) {
                    super::super::wl::own_title(win);
                }
            });
        }
    }
}

/// Ersetzt das Fenster die Titelleiste? Nur, wer bei WM_NCCALCSIZE keinen Platz für sie lässt; sonst
/// wäre eine HTCAPTION-Antwort nur ein Fenster, das sich auch am Inhalt ziehen lässt.
fn own_title(hwnd: usize) -> bool {
    let Some(top) = title_area(hwnd).filter(|t| *t < SM_CYCAPTION) else { return false };
    let style = ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.style));
    // Mit Titelleiste im Stil zeigt Windows dann auch keine
    style & WS_CAPTION == WS_CAPTION
        // winit nimmt sie ohne Rahmen aus dem Stil, behält das Systemmenü und gibt selbst den Rand her
        || (style & (WS_POPUP | controls::WS_SYSMENU) == controls::WS_SYSMENU && top <= 1)
        || draws_title(hwnd)
}

/// Meldet das Fenster oben in seiner Clientfläche einen Titel oder einen Schließen-Knopf? Unsere
/// DefWindowProc antwortet dort HTCLIENT, das kommt also vom Programm.
fn draws_title(hwnd: usize) -> bool {
    /// Unter der Kante zum Größe ziehen, aber noch in jeder üblichen Titelleiste
    const DOWN: i32 = 14;
    let Some((ox, oy, width)) = ui(|u| {
        let (ox, oy) = client_origin(u, hwnd);
        u.wnds.get(&hwnd).map(|w| (ox, oy, w.cw))
    }) else {
        return false;
    };
    // Rechts dicht (Knöpfe), dann über die ganze Breite (Ziehbereich zwischen Tabs und Suche)
    let right = (1..=12).map(|i| width - 12 * i);
    let across = (1..16).map(|i| width * i / 16);
    right.chain(across).filter(|x| (0..width).contains(x)).any(|x| {
        let hit = send(hwnd, WM_NCHITTEST, 0, mk_lparam(ox + x, oy + DOWN));
        hit == HTCAPTION as isize || hit == HTCLOSE as isize
    })
}

/// Platz, den das Programm bei WM_NCCALCSIZE über seiner Clientfläche lässt. Maximiert kann er
/// negativ sein: Manche nehmen dann die Fläche des Bildschirms.
fn title_area(hwnd: usize) -> Option<i32> {
    let (x, y, w, h) = ui(|u| {
        u.wnds.get(&hwnd).map(|w| {
            let (l, t, r, b) = nc_size(w.style, w.bars);
            (w.x, w.y, w.cw + l + r, w.ch + t + b)
        })
    })?;
    let pos = WinPos::new(hwnd, 0, (x, y, w, h), SWP_NOMOVE | SWP_NOZORDER)?;
    // NCCALCSIZE_PARAMS: neue Lage, alte Lage, alte Clientfläche, Zeiger auf WINDOWPOS
    // SAFETY: neuer Block vom Heap des Programms, wird unten freigegeben
    let p = unsafe { super::super::heap::malloc(56) };
    if p.is_null() {
        return None;
    }
    let outer = Rect { l: x, t: y, r: x + w, b: y + h };
    // SAFETY: 56 Byte vom Heap des Programms: drei RECT zu 16 Byte und ein Zeiger
    let top = unsafe {
        for i in 0..3 {
            (p as *mut Rect).add(i).write_unaligned(outer);
        }
        crate::wow::put_ptr(p.add(48), pos.0 as usize);
        send(hwnd, WM_NCCALCSIZE, 1, p as isize);
        let inner = (p as *const Rect).read_unaligned();
        super::super::heap::free(p);
        inner.t - y
    };
    Some(top)
}

// ---- WM_NCHITTEST und Mausnachrichten ----------------------------------------------------------

/// Eine abgeholte Mausnachricht so zustellen, wie WM_NCHITTEST es will: an das Fenster darunter
/// (HTTRANSPARENT) oder als WM_NC-Nachricht. Beim Wechsel zwischen den Bereichen geht vorher
/// WM_MOUSELEAVE bzw. WM_NCMOUSELEAVE an das Fenster, das darauf wartet.
pub(super) fn retarget(mut m: Msg, remove: bool) -> Msg {
    // Nur echte Eingaben (mods), keine Nachrichten, die sich Programme selbst schicken
    if m.mods & 0x80 == 0 || !(WM_MOUSEMOVE..=WM_MBUTTONDOWN + 2).contains(&m.message) {
        return m;
    }
    let raw = m;
    if ui(|u| u.capture) == 0 {
        let at = mk_lparam(m.pt.0, m.pt.1);
        let hit = loop {
            let hit = send(m.hwnd, WM_NCHITTEST, 0, at);
            // Durchsichtige Kindfenster reichen an ihr Elternfenster weiter
            let up = ui(|u| u.wnds.get(&m.hwnd).filter(|w| w.style & WS_CHILD != 0).map(|w| (w.parent, w.tid)))
                .filter(|(p, t)| hit == HTTRANSPARENT && ui(|u| u.wnds.get(p).is_some_and(|w| w.tid == *t)));
            match up {
                Some((p, _)) => m.hwnd = p,
                None => break hit,
            }
        };
        if hit > HTCLIENT {
            m.message = nc_message(&m, remove);
            m.wparam = hit as usize;
            m.lparam = at;
        } else if m.hwnd != raw.hwnd {
            let (ox, oy) = ui(|u| client_origin(u, m.hwnd));
            m.lparam = mk_lparam(m.pt.0 - ox, m.pt.1 - oy);
        }
        // Erst nach der Frage, ob das Fenster den Klick überhaupt haben will. MFC macht daran fest,
        // welche Ansicht in einem geteilten Fenster die aktive ist.
        let pressed = matches!(raw.message, 0x0201 | 0x0203 | 0x0204 | 0x0206 | 0x0207 | 0x0209);
        if remove && pressed && ui(|u| u.active) != m.hwnd {
            let answer = send(m.hwnd, WM_MOUSEACTIVATE, toplevel_of_hwnd(m.hwnd), mk_lparam(hit as i32, raw.message as i32));
            if matches!(answer, MA_ACTIVATEANDEAT | MA_NOACTIVATEANDEAT) {
                return Msg { message: 0, wparam: 0, lparam: 0, ..m }; // WM_NULL: der Klick ist verbraucht
            }
        }
    }
    if m.message != WM_MOUSEMOVE && m.message != WM_NCMOUSEMOVE {
        return m;
    }
    let me = tid();
    let nc = m.message == WM_NCMOUSEMOVE;
    if remove {
        ui(|u| wndmisc::hover_moved(u, me, m.hwnd, nc));
    }
    ui(|u| match u.track_leave.get(&me).copied() {
        Some((h, was_nc)) if remove && (h, was_nc) != (m.hwnd, nc) => {
            u.track_leave.remove(&me);
            u.queues.entry(me).or_default().push_front(raw);
            Msg { hwnd: h, message: leave_message(was_nc), wparam: 0, lparam: 0, mods: 0, ..raw }
        }
        _ => m,
    })
}

pub(super) fn leave_message(nc: bool) -> u32 {
    if nc {
        WM_NCMOUSELEAVE
    } else {
        WM_MOUSELEAVE
    }
}

/// WM_NC-Gegenstück einer Mausnachricht. Doppelklicks gibt es dort auch ohne CS_DBLCLKS.
fn nc_message(m: &Msg, remove: bool) -> u32 {
    let nc = m.message - WM_MOUSEMOVE + WM_NCMOUSEMOVE;
    if !matches!(m.message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
        return nc;
    }
    ui(|u| {
        let double = u.frame.click.is_some_and(|(h, msg, (x, y), t)| {
            (h, msg) == (m.hwnd, nc)
                && t != m.time
                && m.time.wrapping_sub(t) <= GetDoubleClickTime()
                && (x - m.pt.0).abs() <= 2
                && (y - m.pt.1).abs() <= 2
        });
        if remove {
            u.frame.click = (!double).then_some((m.hwnd, nc, m.pt, m.time));
        }
        if double {
            nc + 2
        } else {
            nc
        }
    })
}

/// DefWindowProc(WM_NCHITTEST): Alles im Fenster ist Clientfläche, denn Nocta zeichnet den Rahmen
pub(super) fn hit_test(hwnd: usize, lp: isize) -> isize {
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    let inside = ui(|u| {
        let (ox, oy) = client_origin(u, hwnd);
        u.wnds.get(&hwnd).is_some_and(|w| (0..w.cw + w.bars.0).contains(&(x - ox)) && (0..w.ch + w.bars.1).contains(&(y - oy)))
    });
    if inside {
        HTCLIENT
    } else {
        0 // HTNOWHERE
    }
}

/// DefWindowProc(WM_MOUSEACTIVATE): Kindfenster fragen zuerst ihr Elternfenster, sonst wird aktiviert
pub(super) fn mouse_activate(hwnd: usize, wp: usize, lp: isize) -> isize {
    let up = ui(|u| {
        let w = u.wnds.get(&hwnd).filter(|w| w.style & WS_CHILD != 0)?;
        u.wnds.get(&w.parent).filter(|p| p.tid == w.tid).map(|_| w.parent)
    });
    match up.map_or(0, |p| send(p, WM_MOUSEACTIVATE, wp, lp)) {
        0 => MA_ACTIVATE,
        answer => answer,
    }
}

/// DefWindowProc für WM_NCLBUTTONDOWN, -UP und -DBLCLK
pub(super) fn nc_button(hwnd: usize, msg: u32, hit: usize) {
    let syscommand = |cmd: usize| {
        send(hwnd, WM_SYSCOMMAND, cmd, 0);
    };
    let style = ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.style));
    let max = if style & WS_MAXIMIZE != 0 { SC_RESTORE } else { SC_MAXIMIZE };
    match (msg, hit) {
        (WM_NCLBUTTONDOWN, HTCAPTION) => syscommand(SC_MOVE | HTCAPTION),
        // SC_SIZE + WMSZ_LEFT (1) bis WMSZ_BOTTOMRIGHT (8), in der Reihenfolge von HTLEFT an
        (WM_NCLBUTTONDOWN, HTLEFT..=HTBOTTOMRIGHT) => syscommand(SC_SIZE | (hit - HTLEFT + 1)),
        (WM_NCLBUTTONDOWN, HTGROWBOX) => syscommand(SC_SIZE | 8),
        (WM_NCLBUTTONDBLCLK, HTCAPTION) if style & WS_MAXIMIZEBOX != 0 => syscommand(max),
        (WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) if released_on(hwnd, hit) => match hit {
            HTMINBUTTON => syscommand(SC_MINIMIZE),
            HTMAXBUTTON => syscommand(max),
            _ => syscommand(SC_CLOSE),
        },
        _ => {}
    }
}

/// Ein Fensterknopf ist gedrückt: Mausnachrichten hier abholen, bis die Taste oben ist, wie Windows
/// es in DefWindowProc tut. Das Programm sieht das Loslassen also nicht; Chromium löste sonst
/// seinen Knopf zusätzlich selbst aus, und Maximieren höbe sich auf. Liefert, ob die Taste über
/// demselben Knopf losgelassen wurde.
fn released_on(hwnd: usize, hit: usize) -> bool {
    const WM_MOUSELAST: u32 = 0x020E;
    const WM_CAPTURECHANGED: u32 = 0x0215;
    SetCapture(hwnd);
    let up = loop {
        dispatch_sent();
        match try_get(0, WM_MOUSEMOVE, WM_MOUSELAST, true) {
            Some(m) if m.message == WM_LBUTTONUP => break Some(m.pt),
            Some(_) => continue,
            // Ein anderes Fenster hat die Maus übernommen, oder unseres gibt es nicht mehr
            None if ui(|u| u.capture != hwnd || !u.wnds.contains_key(&hwnd)) => return false,
            // Taste längst oben und nichts mehr eingereiht: Das Programm hat die Nachricht selbst geschickt
            None if ui(|u| u.buttons & MK_LBUTTON == 0) => break None,
            None => wait_for_message(),
        }
    };
    ReleaseCapture();
    send(hwnd, WM_CAPTURECHANGED, 0, 0);
    up.is_some_and(|(x, y)| send(hwnd, WM_NCHITTEST, 0, mk_lparam(x, y)) == hit as isize)
}

/// SC_MOVE und SC_SIZE bei gedrückter Maustaste: Der Compositor zieht das Fenster weiter.
/// `edge`: WMSZ-Kante, None = verschieben
pub(super) fn drag(hwnd: usize, edge: Option<usize>) {
    let edge = match edge {
        None => None,
        Some(e) => Some(match e {
            1 => ResizeEdge::Left,
            2 => ResizeEdge::Right,
            3 => ResizeEdge::Top,
            4 => ResizeEdge::TopLeft,
            5 => ResizeEdge::TopRight,
            6 => ResizeEdge::Bottom,
            7 => ResizeEdge::BottomLeft,
            8 => ResizeEdge::BottomRight,
            // Größe über die Tastatur gibt es nicht
            _ => return,
        }),
    };
    ui(|u| {
        if u.buttons & MK_LBUTTON == 0 {
            return;
        }
        let started = match (u.wl.as_ref(), u.wnds.get(&hwnd).and_then(|w| w.toplevel.as_ref()).and_then(|s| s.window())) {
            (Some(wl), Some(win)) => wl.drag_window(win, edge),
            _ => false,
        };
        if started {
            // Das Loslassen sieht nur der Compositor
            u.buttons &= !MK_LBUTTON;
            u.capture = 0;
        }
    });
}

// ---- Maximieren und Minimieren -----------------------------------------------------------------

/// ShowWindow für Top-Level-Fenster; liefert, ob das Fenster vorher sichtbar war
pub(super) fn show_command(hwnd: usize, cmd: i32) -> bool {
    let top = ui(|u| u.wnds.get(&hwnd).is_some_and(is_toplevel));
    match cmd {
        0 => show(hwnd, false),
        _ if !top => show(hwnd, true),
        // SW_SHOWMINIMIZED, SW_MINIMIZE, SW_SHOWMINNOACTIVE, SW_FORCEMINIMIZE
        2 | 6 | 7 | 11 => {
            let was = show(hwnd, true);
            minimize(hwnd);
            was
        }
        // SW_SHOWMAXIMIZED
        3 => {
            unminimize(hwnd);
            zoom(hwnd, true);
            show(hwnd, true)
        }
        // SW_SHOWNORMAL, SW_SHOWNOACTIVATE, SW_RESTORE: Aus dem Dock zurück in den Zustand davor,
        // sonst zurück zur normalen Größe
        1 | 4 | 9 => {
            if !unminimize(hwnd) {
                zoom(hwnd, false);
            }
            show(hwnd, true)
        }
        _ => show(hwnd, true),
    }
}

fn zoom(hwnd: usize, on: bool) {
    ui(|u| {
        let Some(w) = u.wnds.get_mut(&hwnd) else { return };
        if (w.style & WS_MAXIMIZE != 0) == on {
            return;
        }
        w.style ^= WS_MAXIMIZE;
        if on {
            w.normal = Some((w.cw, w.ch));
        }
        // Ohne Wayland-Fenster fragt show() beim Anlegen nach
        if let Some(win) = w.toplevel.as_ref().and_then(|s| s.window()) {
            w.state_due = true;
            if on {
                win.set_maximized();
            } else {
                win.unset_maximized();
            }
        }
    });
}

fn minimize(hwnd: usize) {
    let done = ui(|u| {
        let w = u.wnds.get_mut(&hwnd)?;
        if w.style & WS_MINIMIZE != 0 {
            return None;
        }
        w.toplevel.as_ref()?.window()?.set_minimized();
        w.style |= WS_MINIMIZE;
        Some(())
    });
    if done.is_some() {
        send(hwnd, WM_SIZE, SIZE_MINIMIZED, 0);
    }
}

/// Minimiertes Fenster zurückholen. Wayland kennt dafür keine Anfrage, deshalb bekommt das
/// Programm ein neues Wayland-Fenster (das alte schließt); `show` legt es an.
fn unminimize(hwnd: usize) -> bool {
    ui(|u| {
        if u.wnds.get(&hwnd).is_none_or(|w| w.style & WS_MINIMIZE == 0) {
            return false;
        }
        detach_gpu(u, hwnd);
        popups::close_over(u, hwnd);
        let w = u.wnds.get_mut(&hwnd).unwrap();
        w.style &= !WS_MINIMIZE;
        w.toplevel = None;
        w.mapped = false;
        w.surface = 0;
        w.state_due = true;
        true
    })
}

/// Nocta hat das Fenster wieder nach vorn geholt (Dock, Übersicht)
pub(super) fn brought_back(u: &mut Ui, hwnd: usize) {
    let Some(w) = u.wnds.get_mut(&hwnd).filter(|w| w.style & WS_MINIMIZE != 0) else { return };
    w.style &= !WS_MINIMIZE;
    w.invalid = Some((0, 0, w.cw, w.ch));
    u.resized.push((hwnd, true));
}

/// Vom Compositor geänderte Fenster melden: wie unter Windows gesendet, nicht eingereiht, und als
/// WM_WINDOWPOSCHANGED. DefWindowProc macht WM_SIZE daraus; Chromium ordnet seinen Inhalt schon
/// bei der ersten Nachricht neu an. Liefert, ob es etwas zu melden gab.
pub(super) fn tell_resized() -> bool {
    let me = tid();
    let list = ui(|u| {
        let (mine, rest) =
            std::mem::take(&mut u.resized).into_iter().partition::<Vec<_>, _>(|(h, _)| u.wnds.get(h).is_none_or(|w| w.tid == me));
        u.resized = rest;
        mine
    });
    let any = !list.is_empty();
    for (h, state) in list {
        let Some((x, y, w, ht)) = ui(|u| {
            u.wnds.get(&h).map(|w| {
                let (l, t, r, b) = nc_size(w.style, w.bars);
                (w.x, w.y, w.cw + l + r, w.ch + t + b)
            })
        }) else {
            continue;
        };
        const SWP_NOACTIVATE: u32 = 0x10;
        let flags = SWP_NOMOVE | SWP_NOCLIENTMOVE | SWP_NOZORDER | SWP_NOACTIVATE | if state { SWP_FRAMECHANGED } else { 0 };
        match WinPos::new(h, 0, (x, y, w, ht), flags) {
            Some(p) => {
                send(h, WM_WINDOWPOSCHANGED, 0, p.0 as isize);
            }
            None => windowpos_changed(h, flags),
        }
    }
    any
}

/// Zustand aus dem configure übernehmen; true, wenn das Programm davon erfahren muss
pub(super) fn configured(w: &mut Wnd, maximized: bool) -> bool {
    let zoomed = w.style & WS_MAXIMIZE != 0;
    match (zoomed == maximized, w.state_due) {
        // Antwort auf einen eigenen Wunsch
        (true, due) => {
            w.state_due = false;
            due
        }
        // Noch unterwegs, der Wunsch ist beim Compositor nicht angekommen
        (false, true) => false,
        // Der Nutzer hat über den Rahmen von Nocta umgeschaltet
        (false, false) => {
            w.style ^= WS_MAXIMIZE;
            if maximized {
                w.normal = Some((w.cw, w.ch));
            }
            true
        }
    }
}

/// wParam von WM_SIZE
pub(super) fn size_kind(w: &Wnd) -> usize {
    if w.style & WS_MAXIMIZE != 0 {
        SIZE_MAXIMIZED
    } else {
        0
    }
}
