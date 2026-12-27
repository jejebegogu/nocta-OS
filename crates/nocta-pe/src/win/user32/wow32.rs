//! 32-Bit-Fassungen der user32-Funktionen mit Zeiger-Strukturen (W9 Stufe 2, D-030).
//!
//! Die eigentliche Fensterverwaltung arbeitet immer mit den 64-Bit-Strukturen. 32-Bit-Programme
//! bekommen beim Import (über [`override32`]) diese Fassungen, die MSG, WNDCLASS, PAINTSTRUCT …
//! an der Grenze umsetzen. In der Gegenrichtung setzt [`call_proc`] die Strukturen hinter dem
//! lParam von Nachrichten (CREATESTRUCT, NMHDR …) für 32-Bit-Fensterprozeduren um und merkt sich
//! die Zuordnung, damit DefWindowProc & Co. mit der 32-Bit-Kopie wieder das Original bekommen.
//!
//! Strukturbeschreibungen: siehe [`crate::wow::convert`] ('w' 4 Byte, 'p' Zeiger, 'a' ausrichten).

use super::*;
use crate::wow;
use std::cell::{Cell, RefCell};

const MSG_L: &[u8] = b"pwppwww";
const WNDCLASS_L: &[u8] = b"wpwwpppppp";
const WNDCLASSEX_L: &[u8] = b"wwpwwppppppp";
/// hdc, fErase, rcPaint, fRestore, fIncUpdate, rgbReserved[32]
const PAINT_L: &[u8] = b"pwwwwwwwwwwwwwww";
const CREATE_L: &[u8] = b"ppppwwwwwppw";
const NMHDR_L: &[u8] = b"ppwa";
/// NMUPDOWN: NMHDR, iPos, iDelta
const NMUPDOWN_L: &[u8] = b"ppwaww";
/// NMBCDROPDOWN: NMHDR, rcButton
const NMBCDROPDOWN_L: &[u8] = b"ppwawwww";
/// Owner-Draw: DRAWITEMSTRUCT, MEASUREITEMSTRUCT, COMPAREITEMSTRUCT, DELETEITEMSTRUCT
const DRAWITEM_L: &[u8] = b"wwwwwppwwwwp";
const MEASUREITEM_L: &[u8] = b"wwwwwp";
const COMPAREITEM_L: &[u8] = b"wwpwpwpw";
const DELETEITEM_L: &[u8] = b"wwwpp";
const NMTREEVIEW_L: &[u8] = b"ppwawawpwwpwwwwpawpwwpwwwwpww";
const NMTVDISPINFO_L: &[u8] = b"ppwawpwwpwwwwp";
const NMTVKEYDOWN_L: &[u8] = b"ppwaww";
const NMITEMACTIVATE_L: &[u8] = b"ppwawwwwwwwpw";
/// Listenansicht: NMLVDISPINFO (NMHDR + LVITEM), NMLVCACHEHINT, NMLVODSTATECHANGE,
/// NMLVKEYDOWN (gepackt, wVKey und flags als zwei Wörter kopiert), NMLVFINDITEM
const NMLVDISPINFO_L: &[u8] = b"ppwawwwwwpwwpw";
const NMLVCACHEHINT_L: &[u8] = b"ppwaww";
const NMLVODSTATE_L: &[u8] = b"ppwawwww";
const NMLVKEYDOWN_L: &[u8] = b"ppwaww";
const NMLVFINDITEM_L: &[u8] = b"ppwawawppwww";
/// Kopfzeile: NMHEADER (NMHDR, iItem, iButton, pitem – die HDITEM legt header.rs schon in
/// 32-Bit-Form an)
const NMHEADER_L: &[u8] = b"ppwawwp";
/// NMTOOLBAR: NMHDR, iItem, TBBUTTON (iBitmap, idCommand, fsState/fsStyle/bReserved, dwData,
/// iString), cchText, pszText, rcButton
const NMTOOLBAR_L: &[u8] = b"ppwawawwwppwpwwww";

/// NMLINK: NMHDR, LITEM (nur Zahlen und Text, in beiden Breiten gleich)
const NMLINK_L: &[u8] = &{
    let mut l = [b'w'; 4 + syslink::LITEM / 4];
    (l[0], l[1], l[3]) = (b'p', b'p', b'a');
    l
};

/// Vom Programm an Steuerelemente: LVITEM (bis lParam), LVCOLUMN (bis iSubItem),
/// TVINSERTSTRUCT, TVITEM, TVHITTESTINFO
const LVITEM_L: &[u8] = b"wwwwwpwwpw";
const LVCOLUMN_L: &[u8] = b"wwwpwwww";
/// LVFINDINFO (flags, psz, lParam, pt, vkDirection)
const LVFINDINFO_L: &[u8] = b"wppwww";
const TVITEM_L: &[u8] = b"wpwwpwwwwp";
const TVINSERT_L: &[u8] = b"ppwpwwpwwwwp";
const TVHITTEST_L: &[u8] = b"wwwp";
const TVM_GETITEMRECT: u32 = 0x1104;
/// TCITEM (mask, dwState, dwStateMask, pszText, cchTextMax, iImage, lParam)
const TCITEM_L: &[u8] = b"wwwpwwp";

const WM_CREATE: u32 = 0x0001;
const WM_NCCREATE: u32 = 0x0081;
const WM_NOTIFY: u32 = 0x004E;
const DIALOG_ATOM: u16 = 0x8002;
/// Argumentarten einer Fensterprozedur (hwnd, msg, wParam, lParam)
const PROC_SIG: &[u8] = b"wwww";

/// Die 32-Bit-Fassung zu einem user32-Export, falls es eine gibt
pub(crate) fn override32(name: &str) -> Option<usize> {
    let f: usize = match name {
        "RegisterClassA" => RegisterClassA32 as *const () as usize,
        "RegisterClassW" => RegisterClassW32 as *const () as usize,
        "RegisterClassExA" => RegisterClassExA32 as *const () as usize,
        "RegisterClassExW" => RegisterClassExW32 as *const () as usize,
        "GetClassInfoA" => GetClassInfoA32 as *const () as usize,
        "GetClassInfoW" => GetClassInfoW32 as *const () as usize,
        "GetClassInfoExA" => GetClassInfoExA32 as *const () as usize,
        "GetClassInfoExW" => GetClassInfoExW32 as *const () as usize,
        "GetMessageA" | "GetMessageW" => GetMessage32 as *const () as usize,
        "PeekMessageA" | "PeekMessageW" => PeekMessage32 as *const () as usize,
        "TranslateMessage" => TranslateMessage32 as *const () as usize,
        "DispatchMessageA" | "DispatchMessageW" => DispatchMessage32 as *const () as usize,
        "IsDialogMessageA" => IsDialogMessageA32 as *const () as usize,
        "IsDialogMessageW" => IsDialogMessageW32 as *const () as usize,
        "TranslateAcceleratorA" => TranslateAcceleratorA32 as *const () as usize,
        "TranslateAcceleratorW" => TranslateAcceleratorW32 as *const () as usize,
        "BeginPaint" => BeginPaint32 as *const () as usize,
        "EndPaint" => EndPaint32 as *const () as usize,
        "GetWindowLongA" | "GetWindowLongW" => GetWindowLong32 as *const () as usize,
        "SetWindowLongA" | "SetWindowLongW" => SetWindowLong32 as *const () as usize,
        "GetClassLongA" | "GetClassLongW" => GetClassLong32 as *const () as usize,
        "DefWindowProcA" => DefWindowProcA32 as *const () as usize,
        "DefWindowProcW" => DefWindowProcW32 as *const () as usize,
        "DefDlgProcA" => DefDlgProcA32 as *const () as usize,
        "DefDlgProcW" => DefDlgProcW32 as *const () as usize,
        "CallWindowProcA" | "CallWindowProcW" => CallWindowProc32 as *const () as usize,
        "SendMessageA" => SendMessageA32 as *const () as usize,
        "SendMessageW" => SendMessageW32 as *const () as usize,
        "SendDlgItemMessageA" => SendDlgItemMessageA32 as *const () as usize,
        "SendDlgItemMessageW" => SendDlgItemMessageW32 as *const () as usize,
        _ => return None,
    };
    Some(f)
}

// ---- Nachrichten an Fensterprozeduren ----------------------------------------------------------

/// Eine für eine 32-Bit-Prozedur umgesetzte Struktur (solange deren Aufruf läuft)
struct Mapped {
    msg: u32,
    lp32: usize,
    lp64: usize,
    layout: &'static [u8],
    /// Stand der 32-Bit-Kopie, wie das Programm ihn zuletzt bekommen hat
    snap: Vec<u64>,
}

thread_local! {
    static MAPPED: RefCell<Vec<Mapped>> = const { RefCell::new(Vec::new()) };
    /// lParam des nächsten Aufrufs stammt schon aus dem 32-Bit-Programm (SendMessage von dort)
    static RAW: Cell<bool> = const { Cell::new(false) };
}

/// Welche Struktur hinter dem lParam einer Nachricht steckt (64-Bit-Seite)
fn msg_layout(msg: u32, lp: isize) -> Option<&'static [u8]> {
    if lp == 0 {
        return None;
    }
    match msg {
        WM_NCCREATE | WM_CREATE => Some(CREATE_L),
        0x002B => Some(DRAWITEM_L),
        0x002C => Some(MEASUREITEM_L),
        0x002D => Some(DELETEITEM_L),
        0x0039 => Some(COMPAREITEM_L),
        WM_NOTIFY => {
            // SAFETY: WM_NOTIFY aus nocta-pe: lParam zeigt auf eine NMHDR (64 Bit)
            let (from, code) = unsafe { (*(lp as *const usize), *((lp as *const u8).add(16) as *const i32)) };
            let atom = eff_atom(from);
            Some(if atom == treeview::TREEVIEW_ATOM {
                match code {
                    -403 | -404 | -452 | -453 => NMTVDISPINFO_L,
                    -412 => NMTVKEYDOWN_L,
                    -409..=-401 | -458..=-450 => NMTREEVIEW_L,
                    _ => NMHDR_L,
                }
            } else if atom == toolbar::TOOLBAR_ATOM {
                match code {
                    // TBN_GETBUTTONINFOA/W, TBN_BEGINDRAG, TBN_ENDDRAG, TBN_DROPDOWN
                    -700 | -701 | -702 | -710 | -720 => NMTOOLBAR_L,
                    _ => NMHDR_L,
                }
            } else if atom == listview::LISTVIEW_ATOM {
                match code {
                    -150 | -151 | -177 | -178 | -175 | -176 | -105 | -106 => NMLVDISPINFO_L,
                    -113 => NMLVCACHEHINT_L,
                    -115 => NMLVODSTATE_L,
                    -155 => NMLVKEYDOWN_L,
                    -152 | -179 => NMLVFINDITEM_L,
                    // NM_RETURN, NM_SETFOCUS, NM_KILLFOCUS, NM_RELEASEDCAPTURE: nur NMHDR
                    -4 | -7 | -8 | -16 => NMHDR_L,
                    _ => NMITEMACTIVATE_L,
                }
            } else if atom == updown::UPDOWN_ATOM && code == updown::UDN_DELTAPOS {
                NMUPDOWN_L
            } else if atom == syslink::SYSLINK_ATOM && matches!(code, syslink::NM_CLICK | syslink::NM_RETURN) {
                NMLINK_L
            } else if atom == 0x80 && code == -1248 {
                NMBCDROPDOWN_L
            } else if atom == header::HEADER_ATOM {
                match code {
                    -399..=-300 => NMHEADER_L,
                    _ => NMHDR_L,
                }
            } else {
                NMHDR_L
            })
        }
        _ => None,
    }
}

fn snapshot(lp32: usize, layout: &[u8]) -> Vec<u64> {
    let n = wow::layout_size(layout, false);
    let mut v = vec![0u64; n.div_ceil(8)];
    // SAFETY: lp32 zeigt auf eine 32-Bit-Kopie dieser Größe
    unsafe { std::ptr::copy_nonoverlapping(lp32 as *const u8, v.as_mut_ptr() as *mut u8, n) };
    v
}

/// Ruft eine Fensterprozedur auf – eingebaute (win64) direkt, die eines 32-Bit-Programms über
/// den Kompatibilitätsmodus, mit umgesetzter lParam-Struktur.
pub(super) fn call_proc(f: usize, hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    call_proc_ex(f, hwnd, msg, wp, lp, None)
}

/// Wie `call_proc`, aber mit zwei Zusatzargumenten (SUBCLASSPROC: uIdSubclass, dwRefData).
pub(super) fn call_proc_ex(f: usize, hwnd: usize, msg: u32, wp: usize, lp: isize, extra: Option<(usize, usize)>) -> isize {
    type WndProc = extern "win64" fn(usize, u32, usize, isize) -> isize;
    type SubProc = extern "win64" fn(usize, u32, usize, isize, usize, usize) -> isize;
    let raw = RAW.with(|r| r.replace(false));
    let native = if wow::active() { wow::native_of(f) } else { Some(f) };
    if let Some(n) = native {
        if let Some((id, rd)) = extra {
            // SAFETY: Unterklassen-Prozedur eines 64-Bit-Programms (bzw. eingebaut), sechs Argumente
            let p: SubProc = unsafe { std::mem::transmute(n) };
            return p(hwnd, msg, wp, lp, id, rd);
        }
        // SAFETY: eingebaute Fensterprozedur bzw. die eines 64-Bit-Programms
        let p: WndProc = unsafe { std::mem::transmute(n) };
        return p(hwnd, msg, wp, lp);
    }
    let call = |lp: usize| {
        let mut a = vec![hwnd as u32, msg, wp as u32, lp as u32];
        if let Some((id, rd)) = extra {
            a.extend([id as u32, rd as u32]);
        }
        wow::call32(f as u32, &a) as u32 as i32 as isize
    };
    let layout = if raw { None } else { msg_layout(msg, lp) };
    let Some(layout) = layout else { return call(lp as usize) };
    let mut buf = vec![0u64; wow::layout_size(layout, false).div_ceil(8)];
    let lp32 = buf.as_mut_ptr() as usize;
    // SAFETY: lp zeigt auf die 64-Bit-Struktur, buf ist groß genug für die 32-Bit-Form
    unsafe { wow::convert(layout, lp as *const u8, true, buf.as_mut_ptr() as *mut u8) };
    MAPPED.with(|m| m.borrow_mut().push(Mapped { msg, lp32, lp64: lp as usize, layout, snap: snapshot(lp32, layout) }));
    let r = call(lp32);
    let e = MAPPED.with(|m| m.borrow_mut().pop()).expect("MAPPED leer");
    // SAFETY: wie oben; nur vom Programm geänderte Felder zurückschreiben
    unsafe { wow::convert_back(layout, lp32 as *const u8, e.snap.as_ptr() as *const u8, lp as *mut u8) };
    r
}

/// Bekommt eine eingebaute Funktion (DefWindowProc …) vom 32-Bit-Programm den lParam einer
/// umgesetzten Nachricht zurück, arbeitet sie mit dem 64-Bit-Original.
pub(super) fn with_native_lp(msg: u32, lp: isize, f: impl FnOnce(isize) -> isize) -> isize {
    let hit = MAPPED.with(|m| {
        let mut m = m.borrow_mut();
        let e = m.iter_mut().rev().find(|e| e.msg == msg && e.lp32 == lp as usize)?;
        // SAFETY: Kopie und Original leben, solange der Aufruf der Prozedur läuft
        unsafe { wow::convert_back(e.layout, e.lp32 as *const u8, e.snap.as_ptr() as *const u8, e.lp64 as *mut u8) };
        Some((e.lp32, e.lp64, e.layout))
    });
    let Some((lp32, lp64, layout)) = hit else { return f(lp) };
    let r = f(lp64 as isize);
    // Änderungen der eingebauten Funktion wieder in die Kopie des Programms
    // SAFETY: wie oben
    unsafe { wow::convert(layout, lp64 as *const u8, true, lp32 as *mut u8) };
    MAPPED.with(|m| {
        if let Some(e) = m.borrow_mut().iter_mut().rev().find(|e| e.lp32 == lp32) {
            e.snap = snapshot(lp32, layout);
        }
    });
    r
}

extern "win64" fn DefWindowProcA32(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    with_native_lp(msg, lp, |lp| DefWindowProcA(h, msg, wp, lp))
}
extern "win64" fn DefWindowProcW32(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    with_native_lp(msg, lp, |lp| DefWindowProcW(h, msg, wp, lp))
}
extern "win64" fn DefDlgProcA32(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    with_native_lp(msg, lp, |lp| dialogs::DefDlgProcA(h, msg, wp, lp))
}
extern "win64" fn DefDlgProcW32(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    with_native_lp(msg, lp, |lp| dialogs::DefDlgProcW(h, msg, wp, lp))
}
/// Überklassierte eingebaute Steuerelemente (VCL, ATL: eigene Klasse, deren Prozedur per
/// CallWindowProc an die eingebaute weitergibt): Fenster → Atom der eingebauten Klasse. Wird
/// beim ersten CallWindowProc auf die eingebaute Prozedur gemerkt.
static BASE_ATOM: std::sync::Mutex<Option<std::collections::HashMap<usize, u16>>> = std::sync::Mutex::new(None);

/// Atom der eingebauten Klasse eines Fensters (eigene Klasse oder Basis der Überklasse)
pub(super) fn eff_atom(h: usize) -> u16 {
    let atom = ui(|u| u.wnds.get(&h).map_or(0, |w| w.class_atom));
    if controls::builtin_classes().iter().any(|c| c.1 == atom) {
        return atom;
    }
    BASE_ATOM.lock().unwrap().as_ref().and_then(|m| m.get(&h).copied()).unwrap_or(atom)
}

extern "win64" fn CallWindowProc32(f: usize, h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let native = wow::native_of(f).unwrap_or(f);
    if let Some(c) = controls::builtin_classes().into_iter().find(|c| c.2 == native) {
        let own = ui(|u| u.wnds.get(&h).map_or(0, |w| w.class_atom));
        if own != c.1 {
            BASE_ATOM.lock().unwrap().get_or_insert_with(Default::default).entry(h).or_insert(c.1);
            // Nachricht mit Zeiger-Struktur des Programms: wie bei SendMessage umsetzen
            let mapped = MAPPED.with(|m| m.borrow().iter().any(|e| e.msg == msg && e.lp32 == lp as usize));
            if !mapped {
                if let Some(r) = app_struct_call(c.1, msg, lp, &mut |lp| call_proc(f, h, msg, wp, lp)) {
                    return r;
                }
            }
        }
    }
    with_native_lp(msg, lp, |lp| call_proc(f, h, msg, wp, lp))
}
/// Struktur hinter dem lParam einer Nachricht des Programms an ein eingebautes Steuerelement
fn app_msg_layout(atom: u16, msg: u32) -> Option<&'static [u8]> {
    if atom == listview::LISTVIEW_ATOM {
        return match msg {
            0x1005 | 0x104B | 0x1006 | 0x104C | 0x1007 | 0x104D | 0x102B | 0x102D | 0x1073 | 0x102E | 0x1074 => Some(LVITEM_L),
            0x1019 | 0x105F | 0x101A | 0x1060 | 0x101B | 0x1061 => Some(LVCOLUMN_L),
            0x100D | 0x1053 => Some(LVFINDINFO_L),
            _ => None,
        };
    }
    if atom == header::HEADER_ATOM {
        return match msg {
            0x1201 | 0x120A | 0x1203 | 0x120B | 0x1204 | 0x120C => Some(header::HDITEM_L),
            _ => None,
        };
    }
    if atom == tabctl::TAB_ATOM {
        return match msg {
            0x1305 | 0x133C | 0x1306 | 0x133D | 0x1307 | 0x133E => Some(TCITEM_L),
            _ => None,
        };
    }
    if atom == treeview::TREEVIEW_ATOM {
        return match msg {
            0x1100 | 0x1132 => Some(TVINSERT_L),
            0x110C | 0x113E | 0x110D | 0x113F => Some(TVITEM_L),
            0x1111 => Some(TVHITTEST_L),
            _ => None,
        };
    }
    None
}

/// Nachricht des Programms an ein Steuerelement mit Zeiger-Struktur: 32 → 64 → 32 umsetzen
fn send_app_struct(h: usize, msg: u32, wp: usize, lp: isize, wide: bool) -> Option<isize> {
    // Nur Fenster der eingebauten Klasse selbst; Überklassen setzt CallWindowProc32 um
    let atom = ui(|u| u.wnds.get(&h).map_or(0, |w| w.class_atom));
    app_struct_call(atom, msg, lp, &mut |lp| send_checked(h, msg, wp, lp, wide))
}

/// Struktur des Programms (32 Bit) für den Aufruf `call` in 64-Bit-Form umsetzen und Ergebnisse
/// zurückschreiben; None = Nachricht ohne bekannte Struktur
fn app_struct_call(atom: u16, msg: u32, lp: isize, call: &mut dyn FnMut(isize) -> isize) -> Option<isize> {
    if lp == 0 {
        return None;
    }
    if msg == TVM_GETITEMRECT && atom == treeview::TREEVIEW_ATOM {
        // *(HTREEITEM*)lParam hinein, RECT heraus
        // SAFETY: Programm übergibt einen RECT (16 Byte), vorne das Element
        let mut b = [unsafe { (lp as *const i32).read_unaligned() } as i64 as u64, 0];
        let r = call(b.as_mut_ptr() as isize);
        // SAFETY: wie oben
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr() as *const u8, lp as *mut u8, 16) };
        return Some(r);
    }
    if msg == 0x1205 && atom == header::HEADER_ATOM {
        // HDM_LAYOUT: HDLAYOUT { RECT *prc; WINDOWPOS *pwpos } – RECT ist gleich, WINDOWPOS nicht
        // SAFETY: Programm übergibt eine HDLAYOUT mit zwei 32-Bit-Zeigern
        let (rc, wpos32) = unsafe { ((lp as *const u32).read_unaligned() as usize, (lp as *const u32).add(1).read_unaligned() as usize) };
        let mut wpos = [0u64; 5];
        let hl = [rc as u64, wpos.as_mut_ptr() as u64];
        let r = call(hl.as_ptr() as isize);
        if wpos32 != 0 {
            // SAFETY: WINDOWPOS des Programms (hwnd, after, x, y, cx, cy, flags je 4 Byte)
            unsafe { wow::convert(b"ppwwwww", wpos.as_ptr() as *const u8, true, wpos32 as *mut u8) };
        }
        return Some(r);
    }
    let layout = app_msg_layout(atom, msg)?;
    let mut b = vec![0u64; wow::layout_size(layout, true).div_ceil(8)];
    // SAFETY: lParam zeigt auf die 32-Bit-Struktur des Programms
    unsafe { wow::convert(layout, lp as *const u8, false, b.as_mut_ptr() as *mut u8) };
    let r = call(b.as_mut_ptr() as isize);
    // SAFETY: wie oben; das Steuerelement kann Felder gefüllt haben (GETITEM …)
    unsafe { wow::convert(layout, b.as_ptr() as *const u8, true, lp as *mut u8) };
    Some(r)
}

/// SendMessage aus dem Programm: ein lParam, der keine umgesetzte Kopie ist, gehört dem
/// Programm selbst (32-Bit-Form) und wird nicht noch einmal umgesetzt.
fn send32(h: usize, msg: u32, wp: usize, lp: isize, wide: bool) -> isize {
    if let Some(r) = send_app_struct(h, msg, wp, lp, wide) {
        return r;
    }
    let mapped = MAPPED.with(|m| m.borrow().iter().any(|e| e.msg == msg && e.lp32 == lp as usize));
    if mapped {
        return with_native_lp(msg, lp, |lp| send_checked(h, msg, wp, lp, wide));
    }
    if msg_layout_is_pointer(msg) {
        RAW.with(|r| r.set(true));
    }
    let r = send_checked(h, msg, wp, lp, wide);
    RAW.with(|r| r.set(false));
    r
}
fn msg_layout_is_pointer(msg: u32) -> bool {
    matches!(msg, WM_NCCREATE | WM_CREATE | WM_NOTIFY | 0x002B | 0x002C | 0x002D | 0x0039)
}
extern "win64" fn SendMessageA32(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    send32(h, msg, wp, lp, false)
}
extern "win64" fn SendMessageW32(h: usize, msg: u32, wp: usize, lp: isize) -> isize {
    send32(h, msg, wp, lp, true)
}
extern "win64" fn SendDlgItemMessageA32(dlg: usize, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
    send32(GetDlgItem(dlg, id), msg, wp, lp, false)
}
extern "win64" fn SendDlgItemMessageW32(dlg: usize, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
    send32(GetDlgItem(dlg, id), msg, wp, lp, true)
}

// ---- Fensterklassen ----------------------------------------------------------------------------

unsafe fn class64(layout: &[u8], c: *const u8) -> [u64; 10] {
    let mut b = [0u64; 10];
    wow::convert(layout, c, false, b.as_mut_ptr() as *mut u8);
    b
}
unsafe extern "win64" fn RegisterClassA32(c: *const u8) -> u16 {
    let b = class64(WNDCLASS_L, c);
    RegisterClassA(b.as_ptr() as *const WndClassA)
}
unsafe extern "win64" fn RegisterClassW32(c: *const u8) -> u16 {
    let b = class64(WNDCLASS_L, c);
    RegisterClassW(b.as_ptr() as *const WndClassA)
}
unsafe extern "win64" fn RegisterClassExA32(c: *const u8) -> u16 {
    let b = class64(WNDCLASSEX_L, c);
    RegisterClassExA(b.as_ptr() as *const WndClassExA)
}
unsafe extern "win64" fn RegisterClassExW32(c: *const u8) -> u16 {
    let b = class64(WNDCLASSEX_L, c);
    RegisterClassExW(b.as_ptr() as *const WndClassExA)
}

/// GetClassInfo*: 64-Bit-Ergebnis umsetzen; eingebaute Fensterprozeduren als Sprungstelle
unsafe fn class_info32(ex: bool, out: *mut u8, get: impl FnOnce(*mut u8) -> i32) -> i32 {
    let mut b = [0u64; 10];
    let r = get(b.as_mut_ptr() as *mut u8);
    if r != 0 && !out.is_null() {
        b[1] = wow::proc_for_app(b[1] as usize, PROC_SIG) as u64;
        let (layout, size) = if ex { (WNDCLASSEX_L, 48u32) } else { (WNDCLASS_L, 0) };
        wow::convert(layout, b.as_ptr() as *const u8, true, out);
        if ex {
            *(out as *mut u32) = size;
        }
    }
    r
}
unsafe extern "win64" fn GetClassInfoA32(inst: usize, name: usize, out: *mut u8) -> i32 {
    class_info32(false, out, |b| GetClassInfoA(inst, name, b))
}
unsafe extern "win64" fn GetClassInfoW32(inst: usize, name: usize, out: *mut u8) -> i32 {
    class_info32(false, out, |b| GetClassInfoW(inst, name, b))
}
unsafe extern "win64" fn GetClassInfoExA32(inst: usize, name: usize, out: *mut u8) -> i32 {
    class_info32(true, out, |b| GetClassInfoExA(inst, name, b))
}
unsafe extern "win64" fn GetClassInfoExW32(inst: usize, name: usize, out: *mut u8) -> i32 {
    class_info32(true, out, |b| GetClassInfoExW(inst, name, b))
}

extern "win64" fn GetClassLong32(h: usize, idx: i32) -> u32 {
    let v = class_long_api(h, idx, 4, None);
    if idx == GCLP_WNDPROC {
        return wow::proc_for_app(v, PROC_SIG) as u32;
    }
    v as u32
}

// ---- Nachrichtenschleife -----------------------------------------------------------------------

unsafe fn msg64(m: *const u8) -> [u64; 6] {
    let mut b = [0u64; 6];
    wow::convert(MSG_L, m, false, b.as_mut_ptr() as *mut u8);
    b
}
unsafe extern "win64" fn GetMessage32(out: *mut u8, h: usize, min: u32, max: u32) -> i32 {
    let mut b = [0u64; 6];
    let r = get_message(b.as_mut_ptr() as *mut MSG, h, min, max);
    if !out.is_null() {
        wow::convert(MSG_L, b.as_ptr() as *const u8, true, out);
    }
    r
}
unsafe extern "win64" fn PeekMessage32(out: *mut u8, h: usize, min: u32, max: u32, flags: u32) -> i32 {
    let mut b = [0u64; 6];
    let r = PeekMessageA(b.as_mut_ptr() as *mut MSG, h, min, max, flags);
    if r != 0 && !out.is_null() {
        wow::convert(MSG_L, b.as_ptr() as *const u8, true, out);
    }
    r
}
pub(super) unsafe extern "win64" fn TranslateMessage32(m: *const u8) -> i32 {
    let b = msg64(m);
    TranslateMessage(b.as_ptr() as *const MSG)
}
pub(super) unsafe extern "win64" fn DispatchMessage32(m: *const u8) -> isize {
    let b = msg64(m);
    dispatch(b.as_ptr() as *const MSG)
}
unsafe extern "win64" fn IsDialogMessageA32(d: usize, m: *const u8) -> i32 {
    let b = msg64(m);
    controls::IsDialogMessageA(d, b.as_ptr() as *const MSG)
}
unsafe extern "win64" fn IsDialogMessageW32(d: usize, m: *const u8) -> i32 {
    let b = msg64(m);
    controls::IsDialogMessageW(d, b.as_ptr() as *const MSG)
}
unsafe extern "win64" fn TranslateAcceleratorA32(h: usize, a: usize, m: *const u8) -> i32 {
    let b = msg64(m);
    menus::TranslateAcceleratorA(h, a, b.as_ptr() as *const MSG)
}
unsafe extern "win64" fn TranslateAcceleratorW32(h: usize, a: usize, m: *const u8) -> i32 {
    let b = msg64(m);
    menus::TranslateAcceleratorW(h, a, b.as_ptr() as *const MSG)
}

// ---- Zeichnen ----------------------------------------------------------------------------------

unsafe extern "win64" fn BeginPaint32(h: usize, ps: *mut u8) -> usize {
    let mut b = [0u64; 9];
    let dc = BeginPaint(h, b.as_mut_ptr() as *mut u8);
    if !ps.is_null() {
        wow::convert(PAINT_L, b.as_ptr() as *const u8, true, ps);
    }
    dc
}
unsafe extern "win64" fn EndPaint32(h: usize, ps: *const u8) -> i32 {
    let mut b = [0u64; 9];
    if !ps.is_null() {
        wow::convert(PAINT_L, ps, false, b.as_mut_ptr() as *mut u8);
    }
    EndPaint(h, if ps.is_null() { std::ptr::null() } else { b.as_ptr() as *const u8 })
}

// ---- Fensterdaten ------------------------------------------------------------------------------

/// Dialoge legen DWL_MSGRESULT/DWL_DLGPROC/DWL_USER in 32 Bit bei 0/4/8 ab, intern bei 0/8/16.
fn dlg_index(h: usize, idx: i32) -> Option<i32> {
    let dialog = ui(|u| u.wnds.get(&h).is_some_and(|w| w.class_atom == DIALOG_ATOM));
    match idx {
        0 | 4 | 8 if dialog => Some(idx * 2),
        _ => None,
    }
}
extern "win64" fn GetWindowLong32(h: usize, idx: i32) -> i32 {
    if idx == GWLP_WNDPROC {
        return wow::proc_for_app(get_long(h, idx) as usize, PROC_SIG) as i32;
    }
    if let Some(i) = dlg_index(h, idx) {
        let v = get_long(h, i) as usize;
        // DWL_DLGPROC kann eine eingebaute Prozedur sein
        return if idx == 4 { wow::proc_for_app(v, PROC_SIG) as i32 } else { v as i32 };
    }
    get_long(h, idx) as i32
}
extern "win64" fn SetWindowLong32(h: usize, idx: i32, v: i32) -> i32 {
    if idx == GWLP_WNDPROC {
        let old = set_long(h, idx, v as isize, 8) as usize;
        return wow::proc_for_app(old, PROC_SIG) as i32;
    }
    if let Some(i) = dlg_index(h, idx) {
        let old = set_long(h, i, v as isize, 8) as usize;
        return if idx == 4 { wow::proc_for_app(old, PROC_SIG) as i32 } else { old as i32 };
    }
    set_long(h, idx, v as isize, 4) as i32
}
