//! Einfügemarke (Caret): eine je Thread, nach der Microsoft-Doku zu CreateCaret & Co.
//!
//! Die Marke wird nicht in den Fensterpuffer gezeichnet, sondern beim Anzeigen (present) über das
//! fertige Bild gelegt (Farben invertiert). So bleibt der Puffer des Programms unverändert, und
//! Neuzeichnen kann keine Reste hinterlassen. Sie blinkt nicht (siehe KNOWN_ISSUES).

use super::*;

#[derive(Clone)]
struct Caret {
    hwnd: usize,
    w: i32,
    h: i32,
    /// 0 = voll, 1 = grau (Schachbrett), sonst Pixel der Bitmap (oben zuerst)
    kind: usize,
    bits: Vec<u32>,
    x: i32,
    y: i32,
    /// Zähler: 0 = sichtbar; neu erzeugt ist sie versteckt (1)
    hidden: u32,
}

static CARETS: Mutex<Option<HashMap<u32, Caret>>> = Mutex::new(None);
static BLINK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(530);

fn carets<R>(f: impl FnOnce(&mut HashMap<u32, Caret>) -> R) -> R {
    f(CARETS.lock().unwrap().get_or_insert_with(HashMap::new))
}

/// Fenster der Marke neu anzeigen
fn refresh(hwnd: usize) {
    if hwnd != 0 {
        flush_window(hwnd);
    }
}

/// Legt sichtbare Marken des Top-Levels `top` über `out` (Client-Koordinaten des Top-Levels)
pub(super) fn overlay(u: &Ui, top: usize, out: &mut [u32], ow: i32, oh: i32) {
    let list: Vec<Caret> = carets(|m| m.values().filter(|c| c.hidden == 0).cloned().collect());
    for c in list {
        if toplevel_of(u, c.hwnd) != top {
            continue;
        }
        // Lage des Client-Bereichs von c.hwnd im Top-Level und seine Größe (Marke wird beschnitten)
        let (mut ox, mut oy, mut h) = (0, 0, c.hwnd);
        let mut ok = true;
        while h != top {
            match u.wnds.get(&h) {
                Some(w) if w.visible => {
                    ox += w.x;
                    oy += w.y;
                    h = w.parent;
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        let Some(own) = u.wnds.get(&c.hwnd) else { continue };
        if !ok {
            continue;
        }
        for yy in 0..c.h {
            for xx in 0..c.w {
                let (lx, ly) = (c.x + xx, c.y + yy);
                if lx < 0 || ly < 0 || lx >= own.cw || ly >= own.ch {
                    continue;
                }
                let (tx, ty) = (ox + lx, oy + ly);
                if tx < 0 || ty < 0 || tx >= ow || ty >= oh {
                    continue;
                }
                let m = match c.kind {
                    0 => 0xFFFFFF,
                    1 => {
                        if (xx + yy) % 2 == 0 {
                            0xFFFFFF
                        } else {
                            0
                        }
                    }
                    _ => c.bits[(yy * c.w + xx) as usize] & 0xFFFFFF,
                };
                out[(ty * ow + tx) as usize] ^= m;
            }
        }
    }
}

extern "win64" fn CreateCaret(hwnd: usize, bitmap: usize, w: i32, h: i32) -> i32 {
    if !ui(|u| u.wnds.contains_key(&hwnd)) {
        teb::set_last_error(1400); // ERROR_INVALID_WINDOW_HANDLE
        return 0;
    }
    let (w, h, bits) = if bitmap > 1 {
        match super::super::gdi32::api::bitmap_pixels(bitmap) {
            Some(b) => b,
            None => {
                teb::set_last_error(87);
                return 0;
            }
        }
    } else {
        // Breite/Höhe 0: Systemrahmenbreite (1 Pixel)
        (w.max(1), h.max(1), Vec::new())
    };
    let old = carets(|m| m.insert(tid(), Caret { hwnd, w, h, kind: bitmap, bits, x: 0, y: 0, hidden: 1 }));
    if let Some(o) = old {
        if o.hidden == 0 {
            refresh(o.hwnd);
        }
    }
    1
}

extern "win64" fn DestroyCaret() -> i32 {
    match carets(|m| m.remove(&tid())) {
        Some(c) => {
            if c.hidden == 0 {
                refresh(c.hwnd);
            }
            1
        }
        None => 0, // keine Marke in diesem Thread
    }
}

/// Zähler ändern; nur wenn hwnd 0 oder das Fenster der Marke ist
fn show_hide(hwnd: usize, show: bool) -> i32 {
    let r = carets(|m| {
        let c = m.get_mut(&tid())?;
        if hwnd != 0 && hwnd != c.hwnd {
            return None;
        }
        let before = c.hidden;
        if show {
            c.hidden = c.hidden.saturating_sub(1);
        } else {
            c.hidden += 1;
        }
        Some((c.hwnd, (before == 0) != (c.hidden == 0)))
    });
    match r {
        Some((h, changed)) => {
            if changed {
                refresh(h);
            }
            1
        }
        None => 0,
    }
}
extern "win64" fn ShowCaret(hwnd: usize) -> i32 {
    show_hide(hwnd, true)
}
extern "win64" fn HideCaret(hwnd: usize) -> i32 {
    show_hide(hwnd, false)
}

extern "win64" fn SetCaretPos(x: i32, y: i32) -> i32 {
    match carets(|m| {
        m.get_mut(&tid()).map(|c| {
            c.x = x;
            c.y = y;
            (c.hwnd, c.hidden == 0)
        })
    }) {
        Some((h, vis)) => {
            if vis {
                refresh(h);
            }
            1
        }
        None => 0,
    }
}

unsafe extern "win64" fn GetCaretPos(p: *mut [i32; 2]) -> i32 {
    if p.is_null() {
        return 0;
    }
    match carets(|m| m.get(&tid()).map(|c| (c.x, c.y))) {
        Some((x, y)) => {
            *p = [x, y];
            1
        }
        None => 0,
    }
}

extern "win64" fn GetCaretBlinkTime() -> u32 {
    BLINK.load(std::sync::atomic::Ordering::Relaxed)
}
extern "win64" fn SetCaretBlinkTime(ms: u32) -> i32 {
    BLINK.store(ms, std::sync::atomic::Ordering::Relaxed);
    1
}

/// Zustand eines Threads mit Fenstern; 0 = der Thread mit dem aktiven Fenster. Menüs und das Ziehen
/// am Rahmen führt der Compositor oder eine eigene Schleife, beides meldet Nocta hier nicht.
unsafe extern "win64" fn GetGUIThreadInfo(thread: u32, info: *mut u8) -> i32 {
    const GUI_CARETBLINKING: u32 = 1;
    let p = crate::wow::ptr_size();
    let size = 24 + 6 * p;
    if info.is_null() || (info as *const u32).read_unaligned() as usize != size {
        teb::set_last_error(87); // ERROR_INVALID_PARAMETER
        return 0;
    }
    let found = ui(|u| {
        let owner = |h: usize| u.wnds.get(&h).map(|w| w.tid);
        let thread = if thread != 0 { thread } else { owner(u.active)? };
        if !u.wnds.values().any(|w| w.tid == thread) {
            return None;
        }
        let own = |h: usize| if owner(h) == Some(thread) { h } else { 0 };
        Some((thread, own(u.active), own(u.focus), own(u.capture)))
    });
    let Some((thread, active, focus, capture)) = found else {
        teb::set_last_error(87);
        return 0;
    };
    let caret = carets(|m| m.get(&thread).cloned());
    std::ptr::write_bytes(info.add(4), 0, size - 4);
    let put = |i: usize, h: usize| crate::wow::put_ptr(info.add(8 + i * p), h);
    put(0, active);
    put(1, focus);
    put(2, capture);
    if let Some(c) = caret {
        if c.hidden == 0 {
            (info.add(4) as *mut u32).write_unaligned(GUI_CARETBLINKING);
        }
        put(5, c.hwnd);
        (info.add(8 + 6 * p) as *mut [i32; 4]).write_unaligned([c.x, c.y, c.x + c.w, c.y + c.h]);
    }
    1
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![GetGUIThreadInfo, CreateCaret, DestroyCaret, ShowCaret, HideCaret, SetCaretPos, GetCaretPos, GetCaretBlinkTime, SetCaretBlinkTime]
}
