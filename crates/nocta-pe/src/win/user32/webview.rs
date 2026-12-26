//! Fenster der eingebetteten Browser-Komponente (`Internet Explorer_Server`): zeigt das Bild der Seite, reicht Maus und
//! Tastatur weiter. Den Rest macht `win/webbrowser.rs`.
//!
//! Quellen: Microsoft-Dokumentation „Mouse Input“, „Keyboard Input“, „WM_GETDLGCODE“; Chrome DevTools Protocol,
//! `Input.dispatchMouseEvent` und `Input.dispatchKeyEvent`.

use super::super::gdi32::api as g;
use super::super::webbrowser;
use super::controls::{invalidate, message_box, paint, WM_GETDLGCODE};
use super::*;
use serde_json::{json, Value};

pub const VIEW_ATOM: u16 = 0xBFF3;
pub const PUMP_ATOM: u16 = 0xBFF4;
/// Es liegen Meldungen der Seite bereit
const WM_NEWS: u32 = WM_USER + 1;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDBLCLK: u32 = 0x0206;
const WM_MBUTTONDBLCLK: u32 = 0x0209;
const DLGC_WANTALLKEYS: isize = 4;
const WS_VISIBLE_CHILD: u32 = 0x5600_0000; // WS_CHILD, WS_VISIBLE, WS_CLIPSIBLINGS, WS_CLIPCHILDREN

/// Unsichtbares Fenster, über das die Meldungen der Seite in den Thread des Programms kommen
pub fn pump(control: usize) -> usize {
    create("nocta-webpump", control, 0, 0, (0, 0, 0, 0))
}
pub fn view(control: usize, parent: usize, r: (i32, i32, i32, i32)) -> usize {
    create("internet explorer_server", control, WS_VISIBLE_CHILD, parent, r)
}
fn create(class: &str, control: usize, style: u32, parent: usize, (x, y, w, h): (i32, i32, i32, i32)) -> usize {
    // SAFETY: eingebaute Klasse, keine Zeiger des Programms
    let hwnd = unsafe { create_window(0, Ok(class.into()), String::new(), style, x, y, w, h, parent, 0, 0, 0, true, 0, 0) };
    CONTROLS.lock().unwrap().insert(hwnd, control);
    hwnd
}
/// Fenster und das Objekt dahinter; das Objekt zerstört sein Fenster, bevor es verschwindet
static CONTROLS: Mutex<std::collections::BTreeMap<usize, usize>> = Mutex::new(std::collections::BTreeMap::new());
fn control(hwnd: usize) -> Option<usize> {
    CONTROLS.lock().unwrap().get(&hwnd).copied()
}
pub fn destroy(hwnd: usize) {
    CONTROLS.lock().unwrap().remove(&hwnd);
    if IsWindow(hwnd) != 0 {
        DestroyWindow(hwnd);
    }
}
/// Dem Thread des Programms Bescheid geben (aus jedem Thread)
pub fn news(pump: usize) {
    post(pump, WM_NEWS, 0, 0);
}
pub fn repaint(hwnd: usize) {
    invalidate(hwnd);
}
pub fn place(hwnd: usize, (x, y, w, h): (i32, i32, i32, i32)) {
    MoveWindow(hwnd, x, y, w, h, 1);
}
pub fn set_visible(hwnd: usize, on: bool) {
    show(hwnd, on);
}
pub fn focus(hwnd: usize) {
    SetFocus(hwnd);
}
/// Meldung einer Seite (alert, confirm): Hat der Benutzer zugestimmt?
pub fn ask(owner: usize, text: String, question: bool) -> bool {
    const MB_OKCANCEL: u32 = 1;
    const IDOK: i32 = 1;
    message_box(owner, text, Some(String::new()), question as u32 * MB_OKCANCEL) == IDOK
}

pub unsafe extern "win64" fn pump_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_NEWS {
        if let Some(c) = control(hwnd) {
            webbrowser::news(c);
        }
        return 0;
    }
    def_window_proc(hwnd, msg, wp, lp, true)
}

/// Umschalt, Strg und Alt in der Zählung des DevTools Protocol
fn modifiers() -> i32 {
    let down = |vk| (GetKeyState(vk) < 0) as i32;
    down(0x12) | down(0x11) << 1 | down(0x10) << 3
}
/// Mausnachricht als `Input.dispatchMouseEvent`
fn mouse(msg: u32, wp: usize, lp: isize) -> Value {
    let (x, y) = ((lp & 0xFFFF) as i16, ((lp >> 16) & 0xFFFF) as i16);
    let (kind, button, clicks) = match msg {
        WM_LBUTTONDOWN => ("mousePressed", "left", 1),
        WM_LBUTTONDBLCLK => ("mousePressed", "left", 2),
        WM_LBUTTONUP => ("mouseReleased", "left", 1),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => ("mousePressed", "right", 1),
        WM_RBUTTONUP => ("mouseReleased", "right", 1),
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => ("mousePressed", "middle", 1),
        WM_MBUTTONUP => ("mouseReleased", "middle", 1),
        _ => ("mouseMoved", if wp & 1 != 0 { "left" } else { "none" }, 0),
    };
    // MK_LBUTTON 1, MK_RBUTTON 2, MK_MBUTTON 16 gegen 1, 2, 4
    let buttons = wp & 3 | (wp & 16) >> 2;
    json!({ "type": kind, "x": x, "y": y, "button": button, "buttons": buttons, "clickCount": clicks, "modifiers": modifiers() })
}
/// Name einer Taste in JavaScript (`KeyboardEvent.key`), soweit sie kein Zeichen liefert
fn key_name(vk: usize) -> Option<&'static str> {
    Some(match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x10 => "Shift",
        0x11 => "Control",
        0x12 => "Alt",
        0x1B => "Escape",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "ArrowLeft",
        0x26 => "ArrowUp",
        0x27 => "ArrowRight",
        0x28 => "ArrowDown",
        0x2D => "Insert",
        0x2E => "Delete",
        _ => return None,
    })
}
/// Bearbeitungsbefehl von Chromium zu einem Strg-Kürzel
fn shortcut(vk: usize) -> Option<&'static str> {
    let ctrl = GetKeyState(0x11) < 0 && GetKeyState(0x12) >= 0;
    ctrl.then_some(match vk {
        0x41 => "selectAll",
        0x59 => "redo",
        0x5A => "undo",
        _ => return None,
    })
}

pub unsafe extern "win64" fn view_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(c) = control(hwnd) else { return def_window_proc(hwnd, msg, wp, lp, true) };
    match msg {
        WM_PAINT => {
            paint(hwnd, |dc, _| match webbrowser::picture(c) {
                Some(p) => {
                    let (w, h, px) = &*p;
                    let mut r = [0i32; 4];
                    GetClientRect(hwnd, r.as_mut_ptr() as *mut Rect);
                    if (*w, *h) != (r[2], r[3]) {
                        g::fill(dc, 0, 0, r[2], r[3], 0xFFFFFF);
                    }
                    g::blend_pixels(dc, 0, 0, *w, *h, px);
                }
                None => g::fill(dc, 0, 0, 32767, 32767, 0xFFFFFF),
            });
            0
        }
        WM_PRINTCLIENT => controls::common(hwnd, msg, wp, lp).unwrap_or(0),
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            webbrowser::resized(c, (lp & 0xFFFF) as i32, (lp >> 16 & 0xFFFF) as i32);
            0
        }
        WM_GETDLGCODE => DLGC_WANTALLKEYS,
        WM_SETFOCUS => {
            webbrowser::focused(c);
            0
        }
        WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            webbrowser::mouse(c, mouse(msg, wp, lp));
            if wp & 0x13 == 0 {
                ReleaseCapture();
            }
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => {
            SetFocus(hwnd);
            SetCapture(hwnd);
            webbrowser::mouse(c, mouse(msg, wp, lp));
            0
        }
        WM_MOUSEWHEEL => {
            // Bildschirmkoordinaten; Windows zählt nach oben, die Seite nach unten
            let mut p = [(lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32];
            ScreenToClient(hwnd, &mut p);
            let turn = -((wp >> 16) as i16 as i32) * 100 / 120;
            let e = json!({ "type": "mouseWheel", "x": p[0], "y": p[1], "deltaX": 0, "deltaY": turn, "modifiers": modifiers() });
            webbrowser::mouse(c, e);
            0
        }
        WM_KEYDOWN | WM_KEYUP => {
            let kind = if msg == WM_KEYDOWN { "rawKeyDown" } else { "keyUp" };
            let mut e = json!({
                "type": kind, "windowsVirtualKeyCode": wp, "nativeVirtualKeyCode": wp, "modifiers": modifiers(),
                "autoRepeat": msg == WM_KEYDOWN && lp & 0x4000_0000 != 0,
            });
            if let Some(n) = key_name(wp) {
                e["key"] = json!(n);
            }
            if let (Some(s), WM_KEYDOWN) = (shortcut(wp), msg) {
                e["commands"] = json!([s]);
            }
            if msg == WM_KEYDOWN && GetKeyState(0x11) < 0 && GetKeyState(0x12) >= 0 {
                match wp {
                    0x43 => copy(hwnd, c),
                    0x56 => paste(hwnd, c),
                    0x58 => {
                        copy(hwnd, c);
                        e["commands"] = json!(["delete"]);
                    }
                    _ => {}
                }
            }
            webbrowser::key(c, e);
            0
        }
        WM_CHAR => {
            // Zeichen aus zwei Hälften kommen als zwei Nachrichten
            thread_local!(static HIGH: std::cell::Cell<u16> = const { std::cell::Cell::new(0) });
            let high = HIGH.replace(if (0xD800..0xDC00).contains(&wp) { wp as u16 } else { 0 });
            let text = String::from_utf16_lossy(&if high != 0 { vec![high, wp as u16] } else { vec![wp as u16] });
            if (0xD800..0xDC00).contains(&wp) || (wp < 32 && wp != 13) || wp == 127 {
                return 0;
            }
            webbrowser::key(c, json!({ "type": "char", "text": text, "key": text, "modifiers": modifiers() }));
            0
        }
        WM_DESTROY => {
            CONTROLS.lock().unwrap().remove(&hwnd);
            webbrowser::view_gone(c);
            0
        }
        _ => def_window_proc(hwnd, msg, wp, lp, true),
    }
}
/// Kopieren und Einfügen macht Nocta: Die Zwischenablage von Windows-Programmen kennt der unsichtbare Browser nicht
pub fn paste(hwnd: usize, c: usize) {
    webbrowser::insert(c, &clipboard::text(hwnd).unwrap_or_default());
}
pub fn copy(hwnd: usize, c: usize) {
    if let Some(t) = webbrowser::selection(c).filter(|t| !t.is_empty()) {
        clipboard::set_text(hwnd, &t);
    }
}
/// IOleInPlaceActiveObject::TranslateAccelerator: Tasten der Seite an der Dialogtastatur des Programms vorbei zustellen
pub unsafe fn translate(hwnd: usize, m: *const u8) -> bool {
    let p = |k: usize| crate::wow::get_ptr(m.add(k * crate::wow::ptr_size()));
    let (to, message) = (p(0), p(1) as u32);
    if to != hwnd || message != WM_KEYDOWN || (GetKeyState(0x12) < 0) {
        return false;
    }
    if crate::wow::active() {
        wow32::TranslateMessage32(m);
        wow32::DispatchMessage32(m);
    } else {
        TranslateMessage(m as *const MSG);
        dispatch(m as *const MSG);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_messages_become_page_events() {
        let e = mouse(WM_LBUTTONDOWN, 1, 20 << 16 | 10);
        assert_eq!(
            (&e["type"], &e["x"], &e["y"], &e["button"], &e["buttons"]),
            (&json!("mousePressed"), &json!(10), &json!(20), &json!("left"), &json!(1))
        );
        let e = mouse(WM_MOUSEMOVE, 0x12, 0xFFFF_FFFF);
        assert_eq!((&e["type"], &e["x"], &e["y"], &e["buttons"]), (&json!("mouseMoved"), &json!(-1), &json!(-1), &json!(6)));
    }
}
