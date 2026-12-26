//! Zwischenablage nach der Microsoft-Doku zu OpenClipboard, SetClipboardData & Co.
//!
//! Die Formate liegen im Prozess als HGLOBAL-Blöcke. Text (CF_UNICODETEXT/CF_TEXT/CF_OEMTEXT)
//! wird beim CloseClipboard als Wayland-Auswahl angeboten und beim Lesen von der Auswahl eines
//! anderen Programms übernommen – so geht Kopieren/Einfügen zwischen Windows- und
//! Linux-Programmen. Andere Formate bleiben im eigenen Prozess (KI-PE-021).

use super::*;
use crate::win::kernel32::{Bool, FALSE, TRUE};
use std::collections::BTreeMap;

const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_UNICODETEXT: u32 = 13;
const WM_DESTROYCLIPBOARD: u32 = 0x0307;
const WM_RENDERFORMAT: u32 = 0x0305;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_CLIPBOARD_NOT_OPEN: u32 = 1418;

#[derive(Default)]
struct Clip {
    /// Geöffnet von (Fenster, Thread)
    open: Option<(usize, u32)>,
    owner: usize,
    /// Format → HGLOBAL (0 = verzögerte Bereitstellung über WM_RENDERFORMAT)
    data: BTreeMap<u32, usize>,
    dirty: bool,
    seq: u32,
    /// Inhalt stammt aus der Wayland-Auswahl eines anderen Programms
    foreign: Option<String>,
    /// Format, das gerade per WM_RENDERFORMAT angefordert wird
    rendering: Option<u32>,
    /// Fenster aus AddClipboardFormatListener
    listeners: Vec<usize>,
}
static CLIP: Mutex<Option<Clip>> = Mutex::new(None);

fn clip<R>(f: impl FnOnce(&mut Clip) -> R) -> R {
    f(CLIP.lock().unwrap().get_or_insert_with(Default::default))
}

unsafe fn global_from(bytes: &[u8]) -> usize {
    let p = crate::win::heap::malloc(bytes.len().max(1));
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
    }
    p as usize
}
unsafe fn global_bytes(h: usize) -> &'static [u8] {
    if h == 0 {
        return &[];
    }
    std::slice::from_raw_parts(h as *const u8, crate::win::heap::size(h as *const u8))
}
fn free_all(c: &mut Clip) {
    for (_, h) in std::mem::take(&mut c.data) {
        if h != 0 {
            // SAFETY: Blöcke aus GlobalAlloc bzw. global_from, gehören der Zwischenablage
            unsafe { crate::win::heap::free(h as *mut u8) };
        }
    }
}

/// Text aus einem Textformat (bis zur ersten NUL)
unsafe fn text_of(fmt: u32, h: usize) -> Option<String> {
    let b = global_bytes(h);
    match fmt {
        CF_UNICODETEXT => {
            let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
            Some(String::from_utf16_lossy(&w))
        }
        CF_TEXT | CF_OEMTEXT => Some(String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).into_owned()),
        _ => None,
    }
}
fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
}
fn utf8z(s: &str) -> Vec<u8> {
    s.bytes().chain([0]).collect()
}

/// Auswahl eines anderen Wayland-Programms übernehmen, wenn wir sie nicht selbst halten
fn refresh_from_wayland() {
    let text = ui(|u| match u.wl.as_mut() {
        Some(wl) if !wl.owns_clipboard() => Some(wl.clipboard_text()),
        _ => None,
    });
    let Some(text) = text else { return };
    clip(|c| {
        if c.foreign == text && (text.is_some() || c.data.is_empty()) {
            return;
        }
        if text.is_none() && c.foreign.is_none() {
            return; // Unser Inhalt war nie auf Wayland (z. B. nur eigene Formate)
        }
        free_all(c);
        if let Some(t) = &text {
            // SAFETY: eigener Puffer
            c.data.insert(CF_UNICODETEXT, unsafe { global_from(&utf16z(t)) });
        }
        c.foreign = text;
        c.owner = 0;
        c.seq += 1;
    });
}

extern "win64" fn OpenClipboard(hwnd: usize) -> Bool {
    let me = tid();
    let ok = clip(|c| match c.open {
        Some((_, t)) if t != me => false,
        _ => {
            c.open = Some((hwnd, me));
            true
        }
    });
    if !ok {
        teb::set_last_error(ERROR_ACCESS_DENIED);
        return FALSE;
    }
    TRUE
}

fn is_open() -> bool {
    let me = tid();
    let open = clip(|c| c.open.is_some_and(|(_, t)| t == me) || c.rendering.is_some());
    if !open {
        teb::set_last_error(ERROR_CLIPBOARD_NOT_OPEN);
    }
    open
}

extern "win64" fn CloseClipboard() -> Bool {
    if !clip(|c| c.open.is_some_and(|(_, t)| t == tid())) {
        teb::set_last_error(ERROR_CLIPBOARD_NOT_OPEN);
        return FALSE;
    }
    let (publish, notify) = clip(|c| {
        c.open = None;
        if !std::mem::take(&mut c.dirty) {
            return (None, Vec::new());
        }
        // SAFETY: Blöcke der Zwischenablage
        let t = [CF_UNICODETEXT, CF_TEXT, CF_OEMTEXT]
            .iter()
            .find_map(|f| c.data.get(f).filter(|h| **h != 0).and_then(|h| unsafe { text_of(*f, *h) }));
        (t, c.listeners.clone())
    });
    // Inhalt geändert: WM_CLIPBOARDUPDATE an alle eingetragenen Fenster (Doku: nach dem Schließen)
    for w in notify {
        super::PostMessageW(w, WM_CLIPBOARDUPDATE, 0, 0);
    }
    if let Some(t) = publish {
        let shown = ui(|u| u.wl.as_mut().map(|wl| wl.set_clipboard_text(t.clone())));
        if shown == Some(true) {
            clip(|c| c.foreign = None);
        }
    }
    TRUE
}

extern "win64" fn EmptyClipboard() -> Bool {
    if !is_open() {
        return FALSE;
    }
    let (old, new) = clip(|c| {
        free_all(c);
        let old = c.owner;
        c.owner = c.open.map(|o| o.0).unwrap_or(0);
        c.dirty = true;
        c.foreign = None;
        c.seq += 1;
        (old, c.owner)
    });
    if old != 0 && old != new {
        send(old, WM_DESTROYCLIPBOARD, 0, 0);
    }
    TRUE
}

extern "win64" fn SetClipboardData(fmt: u32, h: usize) -> usize {
    if !is_open() || fmt == 0 {
        if fmt == 0 {
            teb::set_last_error(87);
        }
        return 0;
    }
    clip(|c| {
        if let Some(old) = c.data.insert(fmt, h) {
            if old != 0 && old != h {
                // SAFETY: alter Block gehörte der Zwischenablage
                unsafe { crate::win::heap::free(old as *mut u8) };
            }
        }
        // Abgeleitete Textfassungen verwerfen, damit sie neu gebildet werden
        if matches!(fmt, CF_UNICODETEXT | CF_TEXT | CF_OEMTEXT) && c.rendering.is_none() {
            for f in [CF_UNICODETEXT, CF_TEXT, CF_OEMTEXT] {
                if f != fmt {
                    if let Some(o) = c.data.remove(&f) {
                        if o != 0 {
                            // SAFETY: Block der Zwischenablage
                            unsafe { crate::win::heap::free(o as *mut u8) };
                        }
                    }
                }
            }
        }
        if c.rendering.is_none() {
            c.dirty = true;
            c.seq += 1;
        }
    });
    h
}

/// Vorhandene Formate inklusive der Textformate, die Windows aus einem anderen ableitet
fn formats() -> Vec<u32> {
    clip(|c| {
        let mut v: Vec<u32> = c.data.keys().copied().collect();
        if v.iter().any(|f| matches!(*f, CF_UNICODETEXT | CF_TEXT | CF_OEMTEXT)) {
            for f in [CF_UNICODETEXT, CF_TEXT, CF_OEMTEXT] {
                if !v.contains(&f) {
                    v.push(f);
                }
            }
        }
        v
    })
}

extern "win64" fn GetClipboardData(fmt: u32) -> usize {
    if !is_open() {
        return 0;
    }
    refresh_from_wayland();
    // Verzögerte Bereitstellung: Besitzer erzeugt die Daten jetzt
    let (pending, owner) = clip(|c| (c.data.get(&fmt) == Some(&0), c.owner));
    if pending && owner != 0 {
        clip(|c| c.rendering = Some(fmt));
        send(owner, WM_RENDERFORMAT, fmt as usize, 0);
        clip(|c| c.rendering = None);
    }
    let h = clip(|c| {
        if let Some(&h) = c.data.get(&fmt).filter(|h| **h != 0) {
            return h;
        }
        if !matches!(fmt, CF_UNICODETEXT | CF_TEXT | CF_OEMTEXT) {
            return 0;
        }
        // SAFETY: Blöcke der Zwischenablage
        let Some(t) = [CF_UNICODETEXT, CF_TEXT, CF_OEMTEXT]
            .iter()
            .find_map(|f| c.data.get(f).filter(|h| **h != 0).and_then(|h| unsafe { text_of(*f, *h) }))
        else {
            return 0;
        };
        let bytes = if fmt == CF_UNICODETEXT { utf16z(&t) } else { utf8z(&t) };
        // SAFETY: eigener Puffer
        let h = unsafe { global_from(&bytes) };
        c.data.insert(fmt, h);
        h
    });
    if h == 0 {
        teb::set_last_error(1168); // ERROR_NOT_FOUND
    }
    h
}

extern "win64" fn IsClipboardFormatAvailable(fmt: u32) -> Bool {
    refresh_from_wayland();
    formats().contains(&fmt) as Bool
}
extern "win64" fn CountClipboardFormats() -> i32 {
    refresh_from_wayland();
    formats().len() as i32
}
extern "win64" fn EnumClipboardFormats(prev: u32) -> u32 {
    if !is_open() {
        return 0;
    }
    let f = formats();
    let next = if prev == 0 { f.first() } else { f.iter().skip_while(|x| **x != prev).nth(1) };
    teb::set_last_error(0);
    next.copied().unwrap_or(0)
}
unsafe extern "win64" fn GetPriorityClipboardFormat(list: *const u32, n: i32) -> i32 {
    refresh_from_wayland();
    let f = formats();
    if f.is_empty() {
        return 0;
    }
    for i in 0..n.max(0) as usize {
        let x = *list.add(i);
        if f.contains(&x) {
            return x as i32;
        }
    }
    -1
}
extern "win64" fn GetClipboardOwner() -> usize {
    clip(|c| c.owner)
}
extern "win64" fn GetOpenClipboardWindow() -> usize {
    clip(|c| c.open.map(|o| o.0).unwrap_or(0))
}
extern "win64" fn GetClipboardSequenceNumber() -> u32 {
    clip(|c| c.seq)
}

const WM_CLIPBOARDUPDATE: u32 = 0x031D;

/// Meldet Änderungen, die über diese Zwischenablage laufen. Änderungen der Wayland-Auswahl durch
/// andere Programme lösen noch keine Meldung aus (KI-PE-021).
extern "win64" fn AddClipboardFormatListener(hwnd: usize) -> Bool {
    if !super::is_window(hwnd) {
        teb::set_last_error(1400); // ERROR_INVALID_WINDOW_HANDLE
        return FALSE;
    }
    clip(|c| {
        if !c.listeners.contains(&hwnd) {
            c.listeners.push(hwnd);
        }
    });
    TRUE
}
extern "win64" fn RemoveClipboardFormatListener(hwnd: usize) -> Bool {
    let found = clip(|c| {
        let n = c.listeners.len();
        c.listeners.retain(|&w| w != hwnd);
        c.listeners.len() != n
    });
    if !found {
        teb::set_last_error(87);
    }
    if found {
        TRUE
    } else {
        FALSE
    }
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        OpenClipboard,
        CloseClipboard,
        EmptyClipboard,
        SetClipboardData,
        GetClipboardData,
        IsClipboardFormatAvailable,
        CountClipboardFormats,
        EnumClipboardFormats,
        GetPriorityClipboardFormat,
        GetClipboardOwner,
        GetOpenClipboardWindow,
        GetClipboardSequenceNumber,
        AddClipboardFormatListener,
        RemoveClipboardFormatListener,
    ]
}

/// Text aus der Zwischenablage für ein eingebautes Fenster
pub(super) fn text(hwnd: usize) -> Option<String> {
    if OpenClipboard(hwnd) == 0 {
        return None;
    }
    let h = GetClipboardData(CF_UNICODETEXT);
    // SAFETY: Handle der offenen Zwischenablage
    let t = (h != 0).then(|| unsafe { text_of(CF_UNICODETEXT, h) }).flatten();
    CloseClipboard();
    t
}
/// Text eines eingebauten Fensters in die Zwischenablage legen
pub(super) fn set_text(hwnd: usize, s: &str) {
    if OpenClipboard(hwnd) != 0 {
        EmptyClipboard();
        // SAFETY: frischer Speicherblock, der an die Zwischenablage übergeht
        SetClipboardData(CF_UNICODETEXT, unsafe { global_from(&utf16z(s)) });
        CloseClipboard();
    }
}
