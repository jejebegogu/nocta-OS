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

/// Merker der Titelleisten: gedrückter Knopf und letzter Klick für Doppelklicks
#[derive(Default)]
pub(super) struct Track {
    pressed: Option<(usize, usize)>,
    click: Option<(usize, u32, (i32, i32), u32)>,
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
            m.message = nc_message(&m, hit as usize, remove);
            m.wparam = hit as usize;
            m.lparam = at;
        } else if m.hwnd != raw.hwnd {
            let (ox, oy) = ui(|u| client_origin(u, m.hwnd));
            m.lparam = mk_lparam(m.pt.0 - ox, m.pt.1 - oy);
        }
    }
    if m.message != WM_MOUSEMOVE && m.message != WM_NCMOUSEMOVE {
        return m;
    }
    let me = tid();
    let nc = m.message == WM_NCMOUSEMOVE;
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
fn nc_message(m: &Msg, hit: usize, remove: bool) -> u32 {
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
            u.frame.pressed = Some((m.hwnd, hit));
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
        (WM_NCLBUTTONUP, _) if ui(|u| u.frame.pressed.take()) == Some((hwnd, hit)) => match hit {
            HTMINBUTTON => syscommand(SC_MINIMIZE),
            HTMAXBUTTON => syscommand(max),
            HTCLOSE => syscommand(SC_CLOSE),
            _ => {}
        },
        _ => {}
    }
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
