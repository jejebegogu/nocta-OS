//! Menüs (W6d): Menüleiste im Fenster, Aufklappmenüs als xdg_popup, Kontextmenüs
//! (TrackPopupMenu), Menüs aus Ressourcen (MENU/MENUEX) und Tastenkürzel (Accelerators).
//!
//! Die Menüleiste liegt über dem Client-Bereich auf derselben Wayland-Surface (MENU_H Pixel).
//! Aufklappmenüs sind Popups mit Grab: Ein Klick außerhalb schließt sie (popup_done). Wie unter
//! Windows läuft die Menüauswahl in einer eigenen Schleife; das Ergebnis kommt als WM_COMMAND.

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_RIGHT, DT_SINGLELINE, DT_VCENTER};
use super::super::rsrc::{self, Id};
use super::*;
use smithay_client_toolkit::shell::xdg::popup::Popup;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const MENU_H: i32 = 26;

const MF_GRAYED: u32 = 0x1;
const MF_DISABLED: u32 = 0x2;
const MF_BITMAP: u32 = 0x4;
const MF_CHECKED: u32 = 0x8;
const MF_POPUP: u32 = 0x10;
const MF_BYPOSITION: u32 = 0x400;
const MF_SEPARATOR: u32 = 0x800;
const MF_OWNERDRAW: u32 = 0x100;
const MF_END: u16 = 0x80;
const MFS_GRAYED: u32 = 0x3;

const TPM_RETURNCMD: u32 = 0x100;
const TPM_NONOTIFY: u32 = 0x80;

pub const WM_INITMENU: u32 = 0x0116;
pub const WM_INITMENUPOPUP: u32 = 0x0117;
pub const WM_MENUSELECT: u32 = 0x011F;
pub const SC_MOUSEMENU: usize = 0xF090;
pub const SC_KEYMENU: usize = 0xF100;

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_MENU_HANDLE: u32 = 1401;

fn fail(code: u32) -> i32 {
    crate::teb::set_last_error(code);
    0
}

const ROW: i32 = 28;
const SEP: i32 = 9;
const PAD: i32 = 6;

#[derive(Clone, Debug, Default)]
struct Item {
    id: usize,
    text: String,
    flags: u32,
    sub: usize,
    /// dwItemData, Häkchen-Bitmaps (unchecked, checked), hbmpItem aus MENUITEMINFO
    data: usize,
    check_bmps: (usize, usize),
    bmp: usize,
}

#[derive(Clone, Debug, Default)]
struct Menu {
    items: Vec<Item>,
    /// MENUINFO ab dwStyle: Stil, größte Höhe, Pinsel, Hilfekennung, Daten
    info: [usize; 5],
}

static MENUS: Mutex<Option<HashMap<usize, Menu>>> = Mutex::new(None);
static NEXT: AtomicUsize = AtomicUsize::new(0x0070_0000);

fn menus<R>(f: impl FnOnce(&mut HashMap<usize, Menu>) -> R) -> R {
    let mut g = MENUS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new))
}
fn new_menu() -> usize {
    let h = NEXT.fetch_add(4, Ordering::SeqCst);
    menus(|m| m.insert(h, Menu::default()));
    h
}
fn is_menu(h: usize) -> bool {
    menus(|m| m.contains_key(&h))
}

/// Eintrag nach Position oder Befehl (Befehl wird auch in Untermenüs gesucht, wie Windows)
fn locate(m: &HashMap<usize, Menu>, h: usize, key: usize, flags: u32) -> Option<(usize, usize)> {
    let menu = m.get(&h)?;
    if flags & MF_BYPOSITION != 0 {
        return (key < menu.items.len()).then_some((h, key));
    }
    for (i, it) in menu.items.iter().enumerate() {
        if it.flags & MF_POPUP == 0 && it.id == key {
            return Some((h, i));
        }
    }
    for it in &menu.items {
        if it.sub != 0 {
            if let Some(r) = locate(m, it.sub, key, flags) {
                return Some(r);
            }
        }
    }
    None
}

/// Zugriffstaste eines Eintrags („&Datei“ → 'd'), kleingeschrieben
fn mnemonic(t: &str) -> Option<char> {
    let mut it = t.chars();
    while let Some(c) = it.next() {
        if c == '&' {
            match it.next() {
                Some('&') => continue,
                Some(m) => return m.to_lowercase().next(),
                None => return None,
            }
        }
    }
    None
}

fn label(t: &str) -> (String, String) {
    let clean = t.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&");
    match clean.split_once('\t') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (clean, String::new()),
    }
}

// ---- API: Menüs bauen ---------------------------------------------------------------------------

extern "win64" fn CreateMenu() -> usize {
    new_menu()
}
extern "win64" fn CreatePopupMenu() -> usize {
    new_menu()
}
extern "win64" fn DestroyMenu(h: usize) -> i32 {
    fn rec(m: &mut HashMap<usize, Menu>, h: usize) -> bool {
        match m.remove(&h) {
            Some(menu) => {
                for it in menu.items {
                    if it.sub != 0 {
                        rec(m, it.sub);
                    }
                }
                true
            }
            None => false,
        }
    }
    menus(|m| rec(m, h)) as i32
}
extern "win64" fn IsMenu(h: usize) -> i32 {
    is_menu(h) as i32
}

fn item_from(flags: u32, id_or_sub: usize, text: String) -> Item {
    if flags & (MF_BITMAP | MF_OWNERDRAW) != 0 {
        eprintln!("nocta-pe: Menüeintrag als Bitmap/Owner-Draw wird als Text ohne Inhalt gezeigt (KI-PE-009)");
    }
    let popup = flags & MF_POPUP != 0;
    Item { id: if popup { 0 } else { id_or_sub & 0xFFFF_FFFF }, text, flags, sub: if popup { id_or_sub } else { 0 }, ..Default::default() }
}
unsafe fn text_arg(flags: u32, p: usize, wide: bool) -> String {
    if flags & (MF_SEPARATOR | MF_BITMAP | MF_OWNERDRAW) != 0 || p == 0 {
        String::new()
    } else if wide {
        str_w(p as *const u16)
    } else {
        str_a(p as *const u8)
    }
}
unsafe extern "win64" fn AppendMenuA(h: usize, flags: u32, id: usize, text: usize) -> i32 {
    let it = item_from(flags, id, text_arg(flags, text, false));
    menus(|m| m.get_mut(&h).map(|menu| menu.items.push(it)).is_some()) as i32
}
unsafe extern "win64" fn AppendMenuW(h: usize, flags: u32, id: usize, text: usize) -> i32 {
    let it = item_from(flags, id, text_arg(flags, text, true));
    menus(|m| m.get_mut(&h).map(|menu| menu.items.push(it)).is_some()) as i32
}
unsafe fn insert(h: usize, pos: u32, flags: u32, id: usize, text: usize, wide: bool) -> i32 {
    let it = item_from(flags & !MF_BYPOSITION, id, text_arg(flags, text, wide));
    menus(|m| {
        let at = if pos == u32::MAX { None } else { locate(m, h, pos as usize, flags) };
        match at {
            Some((mh, i)) => m.get_mut(&mh).unwrap().items.insert(i, it),
            None => match m.get_mut(&h) {
                Some(menu) => menu.items.push(it),
                None => return 0,
            },
        }
        1
    })
}
unsafe extern "win64" fn InsertMenuA(h: usize, pos: u32, flags: u32, id: usize, text: usize) -> i32 {
    insert(h, pos, flags, id, text, false)
}
unsafe extern "win64" fn InsertMenuW(h: usize, pos: u32, flags: u32, id: usize, text: usize) -> i32 {
    insert(h, pos, flags, id, text, true)
}
unsafe fn modify(h: usize, pos: u32, flags: u32, id: usize, text: usize, wide: bool) -> i32 {
    let it = item_from(flags & !MF_BYPOSITION, id, text_arg(flags, text, wide));
    menus(|m| match locate(m, h, pos as usize, flags) {
        Some((mh, i)) => {
            m.get_mut(&mh).unwrap().items[i] = it;
            1
        }
        None => 0,
    })
}
unsafe extern "win64" fn ModifyMenuA(h: usize, pos: u32, flags: u32, id: usize, text: usize) -> i32 {
    modify(h, pos, flags, id, text, false)
}
unsafe extern "win64" fn ModifyMenuW(h: usize, pos: u32, flags: u32, id: usize, text: usize) -> i32 {
    modify(h, pos, flags, id, text, true)
}
fn remove(h: usize, pos: u32, flags: u32, destroy_sub: bool) -> i32 {
    let sub = menus(|m| locate(m, h, pos as usize, flags).map(|(mh, i)| m.get_mut(&mh).unwrap().items.remove(i).sub));
    match sub {
        Some(s) => {
            if destroy_sub && s != 0 {
                DestroyMenu(s);
            }
            1
        }
        None => 0,
    }
}
extern "win64" fn RemoveMenu(h: usize, pos: u32, flags: u32) -> i32 {
    remove(h, pos, flags, false)
}
extern "win64" fn DeleteMenu(h: usize, pos: u32, flags: u32) -> i32 {
    remove(h, pos, flags, true)
}

fn set_flag(h: usize, key: u32, flags: u32, mask: u32, on: bool) -> u32 {
    menus(|m| match locate(m, h, key as usize, flags) {
        Some((mh, i)) => {
            let it = &mut m.get_mut(&mh).unwrap().items[i];
            let old = it.flags & mask;
            if on {
                it.flags |= mask & flags;
                it.flags &= !(mask & !flags);
            } else {
                it.flags &= !mask;
            }
            old
        }
        None => u32::MAX,
    })
}
extern "win64" fn CheckMenuItem(h: usize, id: u32, flags: u32) -> u32 {
    set_flag(h, id, flags, MF_CHECKED, true)
}
extern "win64" fn EnableMenuItem(h: usize, id: u32, flags: u32) -> u32 {
    set_flag(h, id, flags, MF_GRAYED | MF_DISABLED, true)
}
extern "win64" fn CheckMenuRadioItem(h: usize, first: u32, last: u32, check: u32, flags: u32) -> i32 {
    // first..last sind je nach MF_BYPOSITION Positionen oder Befehls-IDs; set_flag deutet sie passend
    for k in first..=last {
        set_flag(h, k, (flags & MF_BYPOSITION) | if k == check { MF_CHECKED } else { 0 }, MF_CHECKED, true);
    }
    1
}
extern "win64" fn GetSubMenu(h: usize, pos: i32) -> usize {
    menus(|m| m.get(&h).and_then(|menu| menu.items.get(pos.max(0) as usize)).map_or(0, |it| it.sub))
}
extern "win64" fn GetMenuItemCount(h: usize) -> i32 {
    menus(|m| m.get(&h).map_or(-1, |menu| menu.items.len() as i32))
}
extern "win64" fn GetMenuItemID(h: usize, pos: i32) -> u32 {
    menus(|m| {
        m.get(&h)
            .and_then(|menu| menu.items.get(pos.max(0) as usize))
            .map_or(u32::MAX, |it| if it.sub != 0 { u32::MAX } else { it.id as u32 })
    })
}
/// MENUINFO { cbSize, fMask, dwStyle, cyMax, hbrBack, dwContextHelpID, dwMenuData }: Lage der
/// Felder ab dwStyle und ihr Bit in fMask
fn info_fields() -> [(usize, u32, bool); 5] {
    let ps = crate::wow::ptr_size();
    let back = 16;
    let help = back + ps;
    [(8, 0x10, false), (12, 0x1, false), (back, 0x2, true), (help, 0x4, false), (help + ps, 0x8, true)]
}
unsafe extern "win64" fn GetMenuInfo(h: usize, p: *mut u8) -> i32 {
    let Some(info) = menus(|m| m.get(&h).map(|m| m.info)) else { return fail(ERROR_INVALID_MENU_HANDLE) };
    if p.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let mask = (p.add(4) as *const u32).read_unaligned();
    for ((off, bit, ptr), v) in info_fields().into_iter().zip(info) {
        if mask & bit == 0 {
            continue;
        }
        if ptr {
            crate::wow::put_ptr(p.add(off), v);
        } else {
            (p.add(off) as *mut u32).write_unaligned(v as u32);
        }
    }
    1
}
/// Gemerkt wird alles; auf die Darstellung wirkt nichts davon (KI-PE-073)
unsafe extern "win64" fn SetMenuInfo(h: usize, p: *const u8) -> i32 {
    if p.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let mask = (p.add(4) as *const u32).read_unaligned();
    let ok = menus(|m| {
        let Some(menu) = m.get_mut(&h) else { return false };
        for ((off, bit, ptr), v) in info_fields().into_iter().zip(menu.info.iter_mut()) {
            if mask & bit != 0 {
                *v = if ptr { crate::wow::get_ptr(p.add(off)) } else { (p.add(off) as *const u32).read_unaligned() as usize };
            }
        }
        true
    });
    if ok {
        1
    } else {
        fail(ERROR_INVALID_MENU_HANDLE)
    }
}
/// MFS_DEFAULT (0x1000) höchstens an einem Eintrag; -1 nimmt die Vorauswahl zurück
extern "win64" fn SetMenuDefaultItem(h: usize, key: u32, by_pos: u32) -> i32 {
    menus(|m| {
        let Some(menu) = m.get_mut(&h) else { return fail(ERROR_INVALID_MENU_HANDLE) };
        let i = menu.items.iter().enumerate().position(|(i, it)| if by_pos != 0 { i == key as usize } else { it.id == key as usize });
        if i.is_none() && key != u32::MAX {
            return fail(1456); // ERROR_MENU_ITEM_NOT_FOUND
        }
        for (k, it) in menu.items.iter_mut().enumerate() {
            it.flags = if Some(k) == i { it.flags | 0x1000 } else { it.flags & !0x1000 };
        }
        1
    })
}
extern "win64" fn GetMenuState(h: usize, key: u32, flags: u32) -> u32 {
    menus(|m| match locate(m, h, key as usize, flags) {
        Some((mh, i)) => {
            let it = &m[&mh].items[i];
            if it.sub != 0 {
                (m.get(&it.sub).map_or(0, |s| s.items.len() as u32) << 8) | (it.flags & 0xFF)
            } else {
                it.flags & 0xFFFF
            }
        }
        None => u32::MAX,
    })
}
unsafe fn get_string(h: usize, key: u32, buf: usize, max: i32, flags: u32, wide: bool) -> i32 {
    let t = menus(|m| locate(m, h, key as usize, flags).map(|(mh, i)| m[&mh].items[i].text.clone()));
    match t {
        Some(t) if buf == 0 || max <= 0 => (if wide { t.encode_utf16().count() } else { t.len() }) as i32,
        Some(t) => copy_text_out(&t, buf, max as usize, wide) as i32,
        None => 0,
    }
}
unsafe extern "win64" fn GetMenuStringA(h: usize, key: u32, buf: usize, max: i32, flags: u32) -> i32 {
    get_string(h, key, buf, max, flags, false)
}
unsafe extern "win64" fn GetMenuStringW(h: usize, key: u32, buf: usize, max: i32, flags: u32) -> i32 {
    get_string(h, key, buf, max, flags, true)
}

// ---- MENUITEMINFO (Get/SetMenuItemInfo, InsertMenuItem) -------------------------------------
// Die Struktur kommt in der Form des Programms (32-Bit-Programme ohne Umsetzung).

const MIIM_STATE: u32 = 0x1;
const MIIM_ID: u32 = 0x2;
const MIIM_SUBMENU: u32 = 0x4;
const MIIM_CHECKMARKS: u32 = 0x8;
const MIIM_TYPE: u32 = 0x10;
const MIIM_DATA: u32 = 0x20;
const MIIM_STRING: u32 = 0x40;
const MIIM_BITMAP: u32 = 0x80;
const MIIM_FTYPE: u32 = 0x100;
/// fType- und fState-Bits (stimmen mit den MF_*-Bits überein)
const TYPE_BITS: u32 = 0x6B64;
const STATE_BITS: u32 = 0x108B;

/// Versätze: (hSubMenu, hbmpChecked, hbmpUnchecked, dwItemData, dwTypeData, cch, hbmpItem)
fn mii_off() -> [usize; 7] {
    if crate::wow::active() {
        [20, 24, 28, 32, 36, 40, 44]
    } else {
        [24, 32, 40, 48, 56, 64, 72]
    }
}

unsafe fn mii_text(p: *const u8, wide: bool) -> String {
    let t = crate::wow::get_ptr(p.add(mii_off()[4]));
    if t == 0 {
        String::new()
    } else if wide {
        str_w(t as *const u16)
    } else {
        str_a(t as *const u8)
    }
}

/// Eintrag gemäß fMask ändern
unsafe fn apply_mii(it: &mut Item, p: *const u8, wide: bool) {
    let o = mii_off();
    let cb = (p as *const u32).read_unaligned() as usize;
    let mask = (p.add(4) as *const u32).read_unaligned();
    let ftype = (p.add(8) as *const u32).read_unaligned();
    let gp = |k: usize| crate::wow::get_ptr(p.add(o[k]));
    if mask & (MIIM_FTYPE | MIIM_TYPE) != 0 {
        it.flags = (it.flags & !TYPE_BITS) | (ftype & TYPE_BITS);
    }
    if mask & MIIM_TYPE != 0 && ftype & (0x800 | 0x4 | 0x100) == 0 || mask & MIIM_STRING != 0 {
        it.text = mii_text(p, wide);
    }
    if mask & MIIM_STATE != 0 {
        let st = (p.add(12) as *const u32).read_unaligned();
        it.flags = (it.flags & !STATE_BITS) | (st & STATE_BITS);
    }
    if mask & MIIM_ID != 0 {
        it.id = (p.add(16) as *const u32).read_unaligned() as usize;
    }
    if mask & MIIM_SUBMENU != 0 {
        it.sub = gp(0);
        if it.sub != 0 {
            it.flags |= MF_POPUP;
        } else {
            it.flags &= !MF_POPUP;
        }
    }
    if mask & MIIM_CHECKMARKS != 0 {
        it.check_bmps = (gp(2), gp(1));
    }
    if mask & MIIM_DATA != 0 {
        it.data = gp(3);
    }
    if mask & MIIM_BITMAP != 0 && cb > o[6] {
        it.bmp = gp(6);
    }
}

unsafe fn item_info(h: usize, key: u32, by_pos: i32, p: *mut u8, wide: bool) -> i32 {
    if p.is_null() {
        teb::set_last_error(87);
        return 0;
    }
    let flags = if by_pos != 0 { MF_BYPOSITION } else { 0 };
    let Some(it) = menus(|m| locate(m, h, key as usize, flags).map(|(mh, i)| m[&mh].items[i].clone())) else {
        teb::set_last_error(1456); // ERROR_MENU_ITEM_NOT_FOUND
        return 0;
    };
    let o = mii_off();
    let cb = (p as *const u32).read_unaligned() as usize;
    let mask = (p.add(4) as *const u32).read_unaligned();
    if mask & (MIIM_FTYPE | MIIM_TYPE) != 0 {
        (p.add(8) as *mut u32).write_unaligned(it.flags & TYPE_BITS);
    }
    if mask & MIIM_STATE != 0 {
        (p.add(12) as *mut u32).write_unaligned(it.flags & STATE_BITS);
    }
    if mask & MIIM_ID != 0 {
        (p.add(16) as *mut u32).write_unaligned(it.id as u32);
    }
    if mask & MIIM_SUBMENU != 0 {
        crate::wow::put_ptr(p.add(o[0]), it.sub);
    }
    if mask & MIIM_CHECKMARKS != 0 {
        crate::wow::put_ptr(p.add(o[1]), it.check_bmps.1);
        crate::wow::put_ptr(p.add(o[2]), it.check_bmps.0);
    }
    if mask & MIIM_DATA != 0 {
        crate::wow::put_ptr(p.add(o[3]), it.data);
    }
    if mask & MIIM_BITMAP != 0 && cb > o[6] {
        crate::wow::put_ptr(p.add(o[6]), it.bmp);
    }
    if mask & (MIIM_STRING | MIIM_TYPE) != 0 {
        // dwTypeData = Puffer (cch Zeichen); ohne Puffer nur die Länge in cch
        let buf = crate::wow::get_ptr(p.add(o[4]));
        let cch = (p.add(o[5]) as *const u32).read_unaligned() as usize;
        let is_text = it.flags & (MF_SEPARATOR | MF_BITMAP | MF_OWNERDRAW) == 0;
        let len = if wide { it.text.encode_utf16().count() } else { it.text.len() };
        if !is_text {
            if mask & MIIM_STRING != 0 {
                (p.add(o[5]) as *mut u32).write_unaligned(0);
            }
        } else if buf == 0 || cch == 0 {
            (p.add(o[5]) as *mut u32).write_unaligned(len as u32);
        } else {
            let n = copy_text_out(&it.text, buf, cch, wide);
            (p.add(o[5]) as *mut u32).write_unaligned(n as u32);
        }
    }
    1
}
unsafe extern "win64" fn GetMenuItemInfoW(h: usize, key: u32, by_pos: i32, p: *mut u8) -> i32 {
    item_info(h, key, by_pos, p, true)
}
unsafe extern "win64" fn GetMenuItemInfoA(h: usize, key: u32, by_pos: i32, p: *mut u8) -> i32 {
    item_info(h, key, by_pos, p, false)
}
unsafe fn set_item_info(h: usize, key: u32, by_pos: i32, p: *const u8, wide: bool) -> i32 {
    if p.is_null() {
        teb::set_last_error(87);
        return 0;
    }
    let flags = if by_pos != 0 { MF_BYPOSITION } else { 0 };
    let ok = menus(|m| match locate(m, h, key as usize, flags) {
        Some((mh, i)) => {
            apply_mii(&mut m.get_mut(&mh).unwrap().items[i], p, wide);
            true
        }
        None => false,
    });
    if !ok {
        teb::set_last_error(1456);
    }
    ok as i32
}
unsafe extern "win64" fn SetMenuItemInfoW(h: usize, key: u32, by_pos: i32, p: *const u8) -> i32 {
    set_item_info(h, key, by_pos, p, true)
}
unsafe extern "win64" fn SetMenuItemInfoA(h: usize, key: u32, by_pos: i32, p: *const u8) -> i32 {
    set_item_info(h, key, by_pos, p, false)
}
/// InsertMenuItem: vor dem Eintrag `key` (Position oder Befehl); unbekannt bzw. -1 = ans Ende
unsafe fn insert_item(h: usize, key: u32, by_pos: i32, p: *const u8, wide: bool) -> i32 {
    if p.is_null() || !is_menu(h) {
        teb::set_last_error(87);
        return 0;
    }
    let mut it = Item::default();
    apply_mii(&mut it, p, wide);
    let flags = if by_pos != 0 { MF_BYPOSITION } else { 0 };
    menus(|m| {
        let at = if key == u32::MAX { None } else { locate(m, h, key as usize, flags) };
        match at {
            Some((mh, i)) => m.get_mut(&mh).unwrap().items.insert(i, it),
            None => m.get_mut(&h).unwrap().items.push(it),
        }
    });
    1
}
unsafe extern "win64" fn InsertMenuItemW(h: usize, key: u32, by_pos: i32, p: *const u8) -> i32 {
    insert_item(h, key, by_pos, p, true)
}
unsafe extern "win64" fn InsertMenuItemA(h: usize, key: u32, by_pos: i32, p: *const u8) -> i32 {
    insert_item(h, key, by_pos, p, false)
}
/// Häkchen-Bitmaps werden gespeichert; gezeichnet wird das eingebaute Häkchen (KI-PE-024)
extern "win64" fn SetMenuItemBitmaps(h: usize, key: u32, flags: u32, unchecked: usize, checked: usize) -> i32 {
    menus(|m| match locate(m, h, key as usize, flags) {
        Some((mh, i)) => {
            m.get_mut(&mh).unwrap().items[i].check_bmps = (unchecked, checked);
            1
        }
        None => 0,
    })
}

// ---- Menüleiste am Fenster --------------------------------------------------------------------------

pub(super) extern "win64" fn GetMenu(hwnd: usize) -> usize {
    ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.menu))
}
pub(super) extern "win64" fn SetMenu(hwnd: usize, menu: usize) -> i32 {
    if menu != 0 && !is_menu(menu) {
        return 0;
    }
    let ok = ui(|u| match u.wnds.get_mut(&hwnd) {
        Some(w) if w.style & WS_CHILD == 0 => {
            w.menu = menu;
            w.bar_dirty = true;
            true
        }
        _ => false,
    });
    if ok {
        refresh_bar(hwnd);
    }
    ok as i32
}
pub(super) extern "win64" fn DrawMenuBar(hwnd: usize) -> i32 {
    ui(|u| u.wnds.get_mut(&hwnd).map(|w| w.bar_dirty = true));
    refresh_bar(hwnd);
    1
}

/// Menüleiste zeichnen: Pixel (cw × MENU_H) und waagerechte Bereiche der Einträge
fn render_bar(menu: usize, width: i32, hot: Option<usize>) -> (Vec<u32>, Vec<(i32, i32)>) {
    let w = width.max(1);
    let mut px = vec![0xF9F9F9u32; (w * MENU_H) as usize];
    let items = menus(|m| m.get(&menu).map(|x| x.items.clone())).unwrap_or_default();
    let dc = g::pixels_dc(&mut px, w, MENU_H);
    g::select(dc, g::default_font());
    g::transparent(dc);
    let mut x = 4;
    let mut ranges = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let (t, _) = label(&it.text);
        let tw = g::text_size(dc, &t).0;
        let (x0, x1) = (x, x + tw + 2 * 10);
        if hot == Some(i) {
            g::round_rect(dc, x0, 3, x1, MENU_H - 3, 4.0, Some(0xE6E6E6), None);
        }
        g::text_color(dc, if it.flags & (MF_GRAYED | MF_DISABLED) != 0 { 0xA0A0A0 } else { 0x1B1B1B });
        g::text(dc, &t, x0 + 10, 0, x1, MENU_H, DT_SINGLELINE | DT_VCENTER);
        ranges.push((x0, x1));
        x = x1;
    }
    g::fill(dc, 0, MENU_H - 1, w, MENU_H, 0xE5E5E5);
    g::release_pixels(dc);
    (px, ranges)
}

/// Menüleiste neu zeichnen, wenn nötig (außerhalb der UI-Sperre), und anzeigen
pub(super) fn refresh_bar(hwnd: usize) {
    let job = ui(|u| u.wnds.get(&hwnd).filter(|w| w.menu != 0 && (w.bar_dirty || w.bar_w != w.cw)).map(|w| (w.menu, w.cw, w.bar_hot)));
    if let Some((menu, cw, hot)) = job {
        let (px, ranges) = render_bar(menu, cw, hot);
        ui(|u| {
            if let Some(w) = u.wnds.get_mut(&hwnd) {
                w.bar = px;
                w.bar_items = ranges;
                w.bar_w = cw;
                w.bar_dirty = false;
            }
        });
        flush_window(hwnd);
    }
}
/// Alle Menüleisten des Threads auffrischen (aus der Nachrichtenschleife)
pub(super) fn refresh_bars() {
    let me = tid();
    let list: Vec<usize> =
        ui(|u| u.wnds.iter().filter(|(_, w)| w.tid == me && w.menu != 0 && (w.bar_dirty || w.bar_w != w.cw)).map(|(h, _)| *h).collect());
    for h in list {
        refresh_bar(h);
    }
}

// ---- Aufklappmenüs zeichnen --------------------------------------------------------------------------

struct Layout {
    w: i32,
    h: i32,
    rows: Vec<(i32, i32)>,
}

fn layout(items: &[Item]) -> Layout {
    let dc = g::memory_dc();
    g::select(dc, g::default_font());
    let mut tw = 0;
    let mut aw = 0;
    for it in items {
        let (t, a) = label(&it.text);
        tw = tw.max(g::text_size(dc, &t).0);
        if !a.is_empty() {
            aw = aw.max(g::text_size(dc, &a).0);
        }
    }
    g::delete_dc(dc);
    let mut y = PAD;
    let mut rows = Vec::new();
    for it in items {
        let h = if it.flags & MF_SEPARATOR != 0 { SEP } else { ROW };
        rows.push((y, y + h));
        y += h;
    }
    let w = (PAD + 28 + tw + if aw > 0 { 32 + aw } else { 0 } + 28 + PAD).max(140);
    Layout { w, h: y + PAD, rows }
}

fn render_popup(items: &[Item], lay: &Layout, hot: Option<usize>) -> Vec<u32> {
    let mut px = vec![0u32; (lay.w * lay.h) as usize];
    let dc = g::pixels_dc(&mut px, lay.w, lay.h);
    g::fill(dc, 0, 0, lay.w, lay.h, 0xFFFFFF);
    g::fill(dc, 0, 0, lay.w, 1, 0xD5D5D5);
    g::fill(dc, 0, lay.h - 1, lay.w, lay.h, 0xD5D5D5);
    g::fill(dc, 0, 0, 1, lay.h, 0xD5D5D5);
    g::fill(dc, lay.w - 1, 0, lay.w, lay.h, 0xD5D5D5);
    g::select(dc, g::default_font());
    g::transparent(dc);
    for (i, it) in items.iter().enumerate() {
        let (y0, y1) = lay.rows[i];
        if it.flags & MF_SEPARATOR != 0 {
            g::fill(dc, PAD + 4, (y0 + y1) / 2, lay.w - PAD - 4, (y0 + y1) / 2 + 1, 0xE0E0E0);
            continue;
        }
        let off = it.flags & (MF_GRAYED | MF_DISABLED) != 0;
        if hot == Some(i) && !off {
            g::round_rect(dc, 4, y0 + 1, lay.w - 4, y1 - 1, 4.0, Some(0xE8F1FB), None);
        }
        let fg = if off { 0xA0A0A0 } else { 0x1B1B1B };
        if it.flags & MF_CHECKED != 0 {
            let (cx, cy) = (PAD + 10, (y0 + y1) / 2);
            g::line(dc, cx - 4, cy, cx - 1, cy + 3, 2, fg);
            g::line(dc, cx - 1, cy + 3, cx + 5, cy - 4, 2, fg);
        }
        let (t, a) = label(&it.text);
        g::text_color(dc, fg);
        g::text(dc, &t, PAD + 28, y0, lay.w, y1, DT_SINGLELINE | DT_VCENTER);
        if !a.is_empty() {
            g::text_color(dc, if off { 0xC0C0C0 } else { 0x707070 });
            g::text(dc, &a, 0, y0, lay.w - PAD - 28, y1, DT_SINGLELINE | DT_VCENTER | DT_RIGHT);
        }
        if it.sub != 0 {
            let (ax, ay) = (lay.w - PAD - 14, (y0 + y1) / 2);
            g::line(dc, ax, ay - 4, ax + 4, ay, 1, fg);
            g::line(dc, ax + 4, ay, ax, ay + 4, 1, fg);
        }
    }
    g::release_pixels(dc);
    px
}

// ---- Menüschleife ----------------------------------------------------------------------------------

struct Open {
    menu: usize,
    items: Vec<Item>,
    lay: Layout,
    popup: Popup,
    sid: u32,
    hot: Option<usize>,
    configured: bool,
}

enum Source {
    Bar { idx: usize },
    Context,
}

fn selectable(it: &Item) -> bool {
    it.flags & (MF_SEPARATOR | MF_GRAYED | MF_DISABLED) == 0 && it.sub == 0
}

/// Popup für `menu` öffnen (Eltern: Fenster oder anderes Popup)
fn open_popup(owner: usize, menu: usize, pos: usize, parent: Option<&Open>, place: wl::PopupPlace, notify: bool) -> Option<Open> {
    if notify {
        send(owner, WM_INITMENUPOPUP, menu, pos as isize);
    }
    let items = menus(|m| m.get(&menu).map(|x| x.items.clone()))?;
    if items.is_empty() {
        return None;
    }
    let lay = layout(&items);
    let popup = ui(|u| {
        let top = u.wnds.get(&owner)?;
        let parent_xdg = match parent {
            Some(p) => p.popup.xdg_surface().clone(),
            None => top.toplevel.as_ref()?.xdg_surface().clone(),
        };
        let wl = u.wl.as_mut()?;
        match wl.create_popup(&parent_xdg, place, lay.w, lay.h) {
            Ok(p) => Some(p),
            Err(e) => {
                eprintln!("nocta-pe: Menü kann nicht geöffnet werden: {e}");
                None
            }
        }
    })?;
    let sid = wl::surface_id(popup.wl_surface());
    Some(Open { menu, items, lay, popup, sid, hot: None, configured: false })
}

fn draw(o: &Open) {
    let px = render_popup(&o.items, &o.lay, o.hot);
    ui(|u| {
        if let Some(wl) = u.wl.as_mut() {
            let _ = wl.present_surface(o.popup.wl_surface(), &px, o.lay.w as u32, o.lay.h as u32);
        }
    });
}

fn row_at(o: &Open, y: f64) -> Option<usize> {
    let y = y as i32;
    o.lay.rows.iter().position(|(a, b)| y >= *a && y < *b)
}

fn set_bar_hot(hwnd: usize, hot: Option<usize>) {
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&hwnd) {
            w.bar_hot = hot;
            w.bar_dirty = true;
        }
    });
    refresh_bar(hwnd);
}

fn bar_item_at(hwnd: usize, x: f64) -> Option<usize> {
    let x = x as i32;
    ui(|u| u.wnds.get(&hwnd).and_then(|w| w.bar_items.iter().position(|(a, b)| x >= *a && x < *b)))
}

/// Öffnet das Untermenü des Eintrags `idx` der Menüleiste
fn open_bar_item(hwnd: usize, idx: usize) -> Option<Open> {
    let (menu, range) = ui(|u| u.wnds.get(&hwnd).map(|w| (w.menu, w.bar_items.get(idx).copied())))?;
    let range = range?;
    let sub = menus(|m| m.get(&menu).and_then(|x| x.items.get(idx)).map(|it| it.sub)).unwrap_or(0);
    set_bar_hot(hwnd, Some(idx));
    if sub == 0 {
        return None;
    }
    open_popup(hwnd, sub, idx, None, wl::PopupPlace::Below(range.0, 0, range.1 - range.0, MENU_H), true)
}

/// Die eigentliche Schleife. Liefert die gewählte Befehls-ID.
fn run(hwnd: usize, src: Source, first: Option<Open>) -> Option<usize> {
    let mut stack: Vec<Open> = first.into_iter().collect();
    let mut bar_idx = match src {
        Source::Bar { idx } => Some(idx),
        Source::Context => None,
    };
    let top_sid = ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.surface));
    let mut deferred = Vec::new();
    let mut result = None;
    // Menüleisten-Eintrag ohne Untermenü: direkt auslösen
    if stack.is_empty() {
        if let Some(i) = bar_idx {
            let menu = ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.menu));
            let it = menus(|m| m.get(&menu).and_then(|x| x.items.get(i).cloned()));
            set_bar_hot(hwnd, None);
            return it.filter(selectable).map(|it| it.id);
        }
        return None;
    }
    'outer: loop {
        let events = ui(|u| {
            let wl = u.wl.as_mut()?;
            if let Err(e) = wl.pump(Some(Duration::from_millis(100)), wake_fd()) {
                connection_lost(&e);
            }
            Some(std::mem::take(&mut wl.state.events))
        });
        let Some(events) = events else { break };
        for e in events {
            match e {
                Event::PopupConfigure { surface, .. } => {
                    if let Some(o) = stack.iter_mut().find(|o| o.sid == surface) {
                        o.configured = true;
                        draw(o);
                    }
                }
                Event::PopupDone { surface } => {
                    if let Some(k) = stack.iter().position(|o| o.sid == surface) {
                        if k == 0 {
                            break 'outer;
                        }
                        stack.truncate(k);
                    }
                }
                Event::PointerEnter { surface, x, y } | Event::PointerMotion { surface, x, y } => {
                    if let Some(k) = stack.iter().position(|o| o.sid == surface) {
                        let hot = row_at(&stack[k], y).filter(|i| stack[k].items[*i].flags & MF_SEPARATOR == 0);
                        if hot != stack[k].hot {
                            stack.truncate(k + 1);
                            stack[k].hot = hot;
                            draw(&stack[k]);
                            if let Some(i) = hot {
                                let it = stack[k].items[i].clone();
                                send(hwnd, WM_MENUSELECT, (it.id & 0xFFFF) | ((it.flags as usize & 0xFFFF) << 16), stack[k].menu as isize);
                                if it.sub != 0 && it.flags & (MF_GRAYED | MF_DISABLED) == 0 {
                                    let (y0, y1) = stack[k].lay.rows[i];
                                    let w = stack[k].lay.w;
                                    if let Some(o) =
                                        open_popup(hwnd, it.sub, i, Some(&stack[k]), wl::PopupPlace::Beside(0, y0, w, y1 - y0), true)
                                    {
                                        stack.push(o);
                                    }
                                }
                            }
                        }
                    } else if surface == top_sid && bar_idx.is_some() && y < MENU_H as f64 {
                        // Über die Menüleiste wandern: anderes Menü öffnen
                        if let Some(i) = bar_item_at(hwnd, x) {
                            if Some(i) != bar_idx {
                                stack.clear();
                                bar_idx = Some(i);
                                match open_bar_item(hwnd, i) {
                                    Some(o) => stack.push(o),
                                    None => break 'outer,
                                }
                            }
                        }
                    }
                }
                Event::Button { surface, y, pressed: false, button: 0x110, .. } => {
                    if let Some(k) = stack.iter().position(|o| o.sid == surface) {
                        if let Some(i) = row_at(&stack[k], y) {
                            if selectable(&stack[k].items[i]) {
                                result = Some(stack[k].items[i].id);
                                break 'outer;
                            }
                        }
                    }
                }
                Event::Button { surface, x, y, pressed: true, .. } => {
                    // Klick auf denselben Leisteneintrag schließt; sonst schließt der Compositor
                    if surface == top_sid && y < MENU_H as f64 && bar_item_at(hwnd, x) == bar_idx {
                        break 'outer;
                    }
                }
                Event::Key { keysym, pressed: true, .. } => {
                    let k = stack.len() - 1;
                    let n = stack[k].items.len();
                    let step = |from: Option<usize>, dir: isize| -> Option<usize> {
                        let mut i = from.map_or(if dir > 0 { n - 1 } else { 0 }, |v| v);
                        for _ in 0..n {
                            i = ((i as isize + dir).rem_euclid(n as isize)) as usize;
                            if stack[k].items[i].flags & MF_SEPARATOR == 0 {
                                return Some(i);
                            }
                        }
                        None
                    };
                    match keysym {
                        0xff1b => {
                            // Escape
                            if stack.len() == 1 {
                                break 'outer;
                            }
                            stack.pop();
                        }
                        0xff54 | 0xff52 => {
                            let hot = step(stack[k].hot, if keysym == 0xff54 { 1 } else { -1 });
                            stack[k].hot = hot;
                            draw(&stack[k]);
                        }
                        0xff0d | 0xff8d | 0x20 => {
                            if let Some(i) = stack[k].hot {
                                let it = stack[k].items[i].clone();
                                if selectable(&it) {
                                    result = Some(it.id);
                                    break 'outer;
                                }
                            }
                        }
                        0xff53 | 0xff51 => {
                            let right = keysym == 0xff53;
                            let hot_sub = stack[k].hot.map(|i| stack[k].items[i].clone()).filter(|it| it.sub != 0);
                            if let (true, Some(it)) = (right, hot_sub) {
                                let i = stack[k].hot.unwrap();
                                let (y0, y1) = stack[k].lay.rows[i];
                                let w = stack[k].lay.w;
                                if let Some(o) =
                                    open_popup(hwnd, it.sub, i, Some(&stack[k]), wl::PopupPlace::Beside(0, y0, w, y1 - y0), true)
                                {
                                    stack.push(o);
                                }
                            } else if !right && stack.len() > 1 {
                                stack.pop();
                            } else if let Some(b) = bar_idx {
                                let count = ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.bar_items.len()));
                                if count > 0 {
                                    let nb = if right { (b + 1) % count } else { (b + count - 1) % count };
                                    stack.clear();
                                    bar_idx = Some(nb);
                                    match open_bar_item(hwnd, nb) {
                                        Some(o) => stack.push(o),
                                        None => break 'outer,
                                    }
                                }
                            }
                        }
                        sym if (0x20..0x100).contains(&sym) => {
                            // Zugriffstaste im offenen Menü
                            let want = char::from_u32(sym).and_then(|c| c.to_lowercase().next());
                            let hit = stack[k].items.iter().position(|it| it.flags & MF_SEPARATOR == 0 && mnemonic(&it.text) == want);
                            if let Some(i) = hit {
                                let it = stack[k].items[i].clone();
                                if it.sub != 0 && it.flags & (MF_GRAYED | MF_DISABLED) == 0 {
                                    stack[k].hot = Some(i);
                                    draw(&stack[k]);
                                    let (y0, y1) = stack[k].lay.rows[i];
                                    let w = stack[k].lay.w;
                                    if let Some(mut o) =
                                        open_popup(hwnd, it.sub, i, Some(&stack[k]), wl::PopupPlace::Beside(0, y0, w, y1 - y0), true)
                                    {
                                        o.hot = o.items.iter().position(|it| it.flags & MF_SEPARATOR == 0);
                                        stack.push(o);
                                    }
                                } else if selectable(&it) {
                                    result = Some(it.id);
                                    break 'outer;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Event::Key { .. } | Event::Button { .. } | Event::PointerLeave { .. } | Event::Wheel { .. } => {}
                other => deferred.push(other),
            }
        }
        if stack.is_empty() {
            break;
        }
    }
    // Popups schließen (vom tiefsten an), Ereignisse zurückgeben
    while let Some(o) = stack.pop() {
        drop(o);
    }
    ui(|u| {
        if let Some(wl) = u.wl.as_mut() {
            let _ = wl.conn.flush();
            let mut rest = std::mem::take(&mut wl.state.events);
            deferred.append(&mut rest);
            wl.state.events = deferred;
        }
    });
    if bar_idx.is_some() {
        set_bar_hot(hwnd, None);
    }
    result
}

/// Klick in die Menüleiste (über WM_SYSCOMMAND SC_MOUSEMENU aus DefWindowProc)
pub(super) fn track_bar(hwnd: usize, idx: usize) {
    send(hwnd, WM_INITMENU, ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.menu)), 0);
    let first = open_bar_item(hwnd, idx);
    if let Some(id) = run(hwnd, Source::Bar { idx }, first) {
        post(hwnd, WM_COMMAND, id & 0xFFFF, 0);
    }
}

/// Menü über die Tastatur (WM_SYSCOMMAND/SC_KEYMENU): Alt allein oder F10 öffnet das erste
/// Menü, Alt+Buchstabe das Menü mit dieser Zugriffstaste. Unter Windows markiert Alt allein die
/// Leiste nur; Nocta klappt das erste Menü gleich auf (KI-PE-009).
pub(super) fn track_key(hwnd: usize, ch: usize) {
    let menu = ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.menu));
    let items = menus(|m| m.get(&menu).map(|x| x.items.clone())).unwrap_or_default();
    if items.is_empty() {
        return;
    }
    let idx = if ch == 0 {
        match items.iter().position(|it| it.sub != 0) {
            Some(i) => i,
            None => return,
        }
    } else {
        let want = char::from_u32(ch as u32).and_then(|c| c.to_lowercase().next());
        match items.iter().position(|it| want.is_some() && mnemonic(&it.text) == want) {
            Some(i) => i,
            None => return,
        }
    };
    send(hwnd, WM_INITMENU, menu, 0);
    let mut first = open_bar_item(hwnd, idx);
    if let Some(o) = first.as_mut() {
        o.hot = o.items.iter().position(|it| it.flags & MF_SEPARATOR == 0);
    }
    if let Some(id) = run(hwnd, Source::Bar { idx }, first) {
        post(hwnd, WM_COMMAND, id & 0xFFFF, 0);
    }
}

/// Eintrag der Menüleiste unter x (Client-x des Top-Levels)
pub(super) fn bar_hit(u: &Ui, hwnd: usize, x: f64) -> Option<usize> {
    let x = x as i32;
    u.wnds.get(&hwnd).and_then(|w| w.bar_items.iter().position(|(a, b)| x >= *a && x < *b))
}

/// TrackPopupMenu: x/y sind Bildschirmkoordinaten; nocta-pe nutzt Client-Koordinaten des
/// Top-Levels als „Bildschirm“ (ClientToScreen/GetCursorPos sind darauf abgestimmt, KI-PE-009).
extern "win64" fn TrackPopupMenu(menu: usize, flags: u32, x: i32, y: i32, _res: i32, hwnd: usize, _rc: usize) -> i32 {
    let top = ui(|u| toplevel_of(u, hwnd));
    let bar = ui(|u| u.wnds.get(&top).map_or(0, |w| if w.menu != 0 { MENU_H } else { 0 }));
    // Popups hängen am Top-Level (WM_INITMENUPOPUP geht daher an das Top-Level)
    let first = open_popup(top, menu, 0, None, wl::PopupPlace::At(x, y + bar), flags & TPM_NONOTIFY == 0);
    let Some(first) = first else { return 0 };
    match run(top, Source::Context, Some(first)) {
        Some(id) if flags & TPM_RETURNCMD != 0 => id as i32,
        Some(id) => {
            post(hwnd, WM_COMMAND, id & 0xFFFF, 0);
            1
        }
        None => 0,
    }
}
extern "win64" fn TrackPopupMenuEx(menu: usize, flags: u32, x: i32, y: i32, hwnd: usize, _p: usize) -> i32 {
    TrackPopupMenu(menu, flags, x, y, 0, hwnd, 0)
}

// ---- Menüs aus Ressourcen ----------------------------------------------------------------------------

unsafe fn rd16(p: &mut usize) -> u16 {
    let v = std::ptr::read_unaligned(*p as *const u16);
    *p += 2;
    v
}
unsafe fn rd32(p: &mut usize) -> u32 {
    let v = std::ptr::read_unaligned(*p as *const u32);
    *p += 4;
    v
}
unsafe fn rdsz(p: &mut usize) -> String {
    let mut w = Vec::new();
    loop {
        let c = rd16(p);
        if c == 0 {
            break;
        }
        w.push(c);
    }
    String::from_utf16_lossy(&w)
}

/// MENU (Version 0)
unsafe fn parse_menu(p: &mut usize, h: usize) {
    loop {
        let flags = rd16(p);
        let id = if flags & MF_POPUP as u16 == 0 { rd16(p) as usize } else { 0 };
        let text = rdsz(p);
        let f = (flags & !MF_END) as u32;
        let f = if text.is_empty() && flags & MF_POPUP as u16 == 0 && id == 0 { f | MF_SEPARATOR } else { f };
        if flags & MF_POPUP as u16 != 0 {
            let sub = new_menu();
            parse_menu(p, sub);
            menus(|m| m.get_mut(&h).unwrap().items.push(Item { id: 0, text, flags: f, sub, ..Default::default() }));
        } else {
            menus(|m| m.get_mut(&h).unwrap().items.push(Item { id, text, flags: f, sub: 0, ..Default::default() }));
        }
        if flags & MF_END != 0 {
            break;
        }
    }
}
/// MENUEX (Version 1)
unsafe fn parse_menuex(p: &mut usize, h: usize) {
    loop {
        *p = (*p + 3) & !3;
        let typ = rd32(p);
        let state = rd32(p);
        let id = rd32(p) as usize;
        let res = rd16(p);
        let text = rdsz(p);
        let mut f = typ & MF_SEPARATOR;
        if state & MFS_GRAYED != 0 {
            f |= MF_GRAYED;
        }
        if state & MF_CHECKED != 0 {
            f |= MF_CHECKED;
        }
        if res & 1 != 0 {
            *p = (*p + 3) & !3;
            let _help = rd32(p);
            let sub = new_menu();
            parse_menuex(p, sub);
            menus(|m| m.get_mut(&h).unwrap().items.push(Item { id, text, flags: f | MF_POPUP, sub, ..Default::default() }));
        } else {
            menus(|m| m.get_mut(&h).unwrap().items.push(Item { id, text, flags: f, sub: 0, ..Default::default() }));
        }
        if res & 0x80 != 0 {
            break;
        }
    }
}
/// # Safety
/// `tpl` zeigt auf eine MENU- oder MENUEX-Vorlage.
unsafe fn load_indirect(tpl: usize) -> usize {
    let mut p = tpl;
    let version = rd16(&mut p);
    let offset = rd16(&mut p);
    let h = new_menu();
    if version == 1 {
        p += offset as usize;
        parse_menuex(&mut p, h);
    } else {
        parse_menu(&mut p, h);
    }
    h
}
unsafe extern "win64" fn LoadMenuIndirectA(tpl: usize) -> usize {
    load_indirect(tpl)
}
unsafe extern "win64" fn LoadMenuIndirectW(tpl: usize) -> usize {
    load_indirect(tpl)
}
pub(super) fn load(inst: usize, name: Id) -> usize {
    match rsrc::find(inst, &Id::Num(4), &name, None) {
        // SAFETY: Ressource vom Typ RT_MENU aus dem Image
        Some((p, _)) => unsafe { load_indirect(p) },
        None => {
            eprintln!("nocta-pe: Menü {name:?} nicht in den Ressourcen");
            teb::set_last_error(1814);
            0
        }
    }
}
unsafe extern "win64" fn LoadMenuA(inst: usize, name: usize) -> usize {
    load(inst, Id::from_a(name))
}
unsafe extern "win64" fn LoadMenuW(inst: usize, name: usize) -> usize {
    load(inst, Id::from_w(name))
}

/// Klassenmenüs (WNDCLASS.lpszMenuName) je Atom
static CLASS_MENUS: Mutex<Vec<(u16, Id)>> = Mutex::new(Vec::new());
pub(super) fn set_class_menu(atom: u16, name: Id) {
    CLASS_MENUS.lock().unwrap().push((atom, name));
}
pub(super) fn class_menu(atom: u16, inst: usize) -> usize {
    let name = CLASS_MENUS.lock().unwrap().iter().find(|c| c.0 == atom).map(|c| c.1.clone());
    name.map_or(0, |n| load(inst, n))
}

// ---- Tastenkürzel (Accelerators) -----------------------------------------------------------------

#[derive(Clone, Copy)]
struct Accel {
    flags: u8,
    key: u16,
    cmd: u16,
}
static ACCELS: Mutex<Vec<(usize, Vec<Accel>)>> = Mutex::new(Vec::new());
const FVIRTKEY: u8 = 1;
const FSHIFT: u8 = 4;
const FCONTROL: u8 = 8;
const FALT: u8 = 0x10;

fn new_accel(list: Vec<Accel>) -> usize {
    let h = NEXT.fetch_add(4, Ordering::SeqCst);
    ACCELS.lock().unwrap().push((h, list));
    h
}
unsafe extern "win64" fn LoadAcceleratorsA(inst: usize, name: usize) -> usize {
    load_accel(inst, Id::from_a(name))
}
unsafe extern "win64" fn LoadAcceleratorsW(inst: usize, name: usize) -> usize {
    load_accel(inst, Id::from_w(name))
}
unsafe fn load_accel(inst: usize, name: Id) -> usize {
    let Some((p, size)) = rsrc::find(inst, &Id::Num(9), &name, None) else {
        teb::set_last_error(1814);
        return 0;
    };
    // ACCELTABLEENTRY: WORD fFlags, WORD wAnsi, WORD wId, WORD padding; Ende-Bit 0x80
    let mut v = Vec::new();
    let mut q = p;
    while q + 8 <= p + size as usize {
        let mut r = q;
        let f = rd16(&mut r);
        let key = rd16(&mut r);
        let cmd = rd16(&mut r);
        v.push(Accel { flags: f as u8 & 0x7F, key, cmd });
        q += 8;
        if f & 0x80 != 0 {
            break;
        }
    }
    new_accel(v)
}
/// ACCEL: BYTE fVirt, WORD key, WORD cmd (6 Bytes)
unsafe extern "win64" fn CreateAcceleratorTableA(p: usize, n: i32) -> usize {
    let v = (0..n.max(0) as usize)
        .map(|i| {
            let mut r = p + i * 6;
            let f = std::ptr::read_unaligned(r as *const u8);
            r += 2;
            let key = rd16(&mut r);
            let cmd = rd16(&mut r);
            Accel { flags: f, key, cmd }
        })
        .collect();
    new_accel(v)
}
unsafe extern "win64" fn CreateAcceleratorTableW(p: usize, n: i32) -> usize {
    CreateAcceleratorTableA(p, n)
}
/// Einträge in den Platz des Programms kopieren; ohne Platz die Zahl der Einträge
unsafe extern "win64" fn CopyAcceleratorTableW(h: usize, out: usize, n: i32) -> i32 {
    let Some(list) = ACCELS.lock().unwrap().iter().find(|e| e.0 == h).map(|e| e.1.clone()) else { return 0 };
    if out == 0 {
        return list.len() as i32;
    }
    let count = list.len().min(n.max(0) as usize);
    for (i, a) in list[..count].iter().enumerate() {
        let entry = (a.flags as u16).to_le_bytes().into_iter().chain(a.key.to_le_bytes()).chain(a.cmd.to_le_bytes());
        for (k, b) in entry.enumerate() {
            ((out + i * 6 + k) as *mut u8).write(b);
        }
    }
    count as i32
}
unsafe extern "win64" fn CopyAcceleratorTableA(h: usize, out: usize, n: i32) -> i32 {
    CopyAcceleratorTableW(h, out, n)
}
extern "win64" fn DestroyAcceleratorTable(h: usize) -> i32 {
    let mut a = ACCELS.lock().unwrap();
    let n = a.len();
    a.retain(|e| e.0 != h);
    (a.len() != n) as i32
}

unsafe fn translate_accel(hwnd: usize, h: usize, m: *const MSG) -> i32 {
    let msg = &*m;
    let Some(list) = ACCELS.lock().unwrap().iter().find(|e| e.0 == h).map(|e| e.1.clone()) else { return 0 };
    let (shift, ctrl, alt) = ui(|u| super::msg_mods(u));
    for a in list {
        let hit = if a.flags & FVIRTKEY != 0 {
            (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN)
                && msg.wparam == a.key as usize
                && (a.flags & FSHIFT != 0) == shift
                && (a.flags & FCONTROL != 0) == ctrl
                && (a.flags & FALT != 0) == alt
        } else {
            (msg.message == WM_CHAR || msg.message == WM_SYSCHAR) && msg.wparam == a.key as usize && (a.flags & FALT != 0) == alt
        };
        if hit {
            // Die Taste kommt nicht mehr bei DefWindowProc an: Das Loslassen von Alt darf danach
            // trotzdem nicht das Menü öffnen (Alt+F4 als Tastenkürzel in Notepad++)
            ui(|u| u.alt_alone = false);
            send(hwnd, WM_COMMAND, (1 << 16) | a.cmd as usize, 0);
            return 1;
        }
    }
    0
}
pub(super) unsafe extern "win64" fn TranslateAcceleratorA(hwnd: usize, h: usize, m: *const MSG) -> i32 {
    translate_accel(hwnd, h, m)
}
pub(super) unsafe extern "win64" fn TranslateAcceleratorW(hwnd: usize, h: usize, m: *const MSG) -> i32 {
    translate_accel(hwnd, h, m)
}

// ---- Systemmenü -------------------------------------------------------------------------------
// Das Fenstermenü zeichnet bei Nocta der Compositor (Titelleiste). Programme dürfen das Menü
// trotzdem lesen und ändern; gesperrtes „Schließen“ (SC_CLOSE) wirkt wie unter Windows:
// DefWindowProc ignoriert dann das Schließen über Titelleiste und Alt+F4.

static SYSMENUS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

fn new_system_menu() -> usize {
    let h = new_menu();
    let items = [
        (0xF120, nocta_i18n::pick("&Wiederherstellen", "&Restore")),
        (0xF010, nocta_i18n::pick("&Verschieben", "&Move")),
        (0xF000, nocta_i18n::pick("&Größe ändern", "&Size")),
        (0xF020, nocta_i18n::pick("&Minimieren", "Mi&nimize")),
        (0xF030, nocta_i18n::pick("Ma&ximieren", "Ma&ximize")),
        (0, ""),
        (0xF060, nocta_i18n::pick("&Schließen\tAlt+F4", "&Close\tAlt+F4")),
    ];
    menus(|m| {
        let menu = m.get_mut(&h).unwrap();
        for (id, text) in items {
            let flags = if id == 0 { MF_SEPARATOR } else { 0 };
            menu.items.push(Item { id, text: text.to_string(), flags, sub: 0, ..Default::default() });
        }
    });
    h
}

extern "win64" fn GetSystemMenu(hwnd: usize, revert: i32) -> usize {
    let mut g = SYSMENUS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    if revert != 0 {
        if let Some(h) = map.remove(&hwnd) {
            menus(|m| m.remove(&h));
        }
        return 0;
    }
    *map.entry(hwnd).or_insert_with(new_system_menu)
}

/// Hat das Programm „Schließen“ im Systemmenü gesperrt?
pub(super) fn close_disabled(hwnd: usize) -> bool {
    let Some(h) = SYSMENUS.lock().unwrap().as_ref().and_then(|m| m.get(&hwnd).copied()) else { return false };
    menus(|m| locate(m, h, 0xF060, 0).is_some_and(|(mh, i)| m[&mh].items[i].flags & (MF_GRAYED | MF_DISABLED) != 0))
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetMenuInfo,
        SetMenuInfo,
        SetMenuDefaultItem,
        GetSystemMenu,
        CreateMenu,
        CreatePopupMenu,
        DestroyMenu,
        IsMenu,
        AppendMenuA,
        AppendMenuW,
        InsertMenuA,
        InsertMenuW,
        ModifyMenuA,
        ModifyMenuW,
        RemoveMenu,
        DeleteMenu,
        CheckMenuItem,
        EnableMenuItem,
        CheckMenuRadioItem,
        GetSubMenu,
        GetMenuItemCount,
        GetMenuItemID,
        GetMenuState,
        GetMenuStringA,
        GetMenuStringW,
        GetMenuItemInfoW,
        GetMenuItemInfoA,
        SetMenuItemInfoW,
        SetMenuItemInfoA,
        InsertMenuItemW,
        InsertMenuItemA,
        SetMenuItemBitmaps,
        GetMenu,
        SetMenu,
        DrawMenuBar,
        TrackPopupMenu,
        TrackPopupMenuEx,
        LoadMenuA,
        LoadMenuW,
        LoadMenuIndirectA,
        LoadMenuIndirectW,
        LoadAcceleratorsA,
        LoadAcceleratorsW,
        CreateAcceleratorTableA,
        CreateAcceleratorTableW,
        CopyAcceleratorTableA,
        CopyAcceleratorTableW,
        DestroyAcceleratorTable,
        TranslateAcceleratorA,
        TranslateAcceleratorW,
    ]
}
