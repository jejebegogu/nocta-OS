//! comctl32: allgemeine Steuerelemente (W7, im Aufbau).
//!
//! Die Fensterklassen (Fortschrittsbalken, ListView, TreeView) leben in `user32/commctl.rs` und
//! `user32/treeview.rs` und sind immer registriert. Hier stehen die Initialisierung und die
//! Bildlisten (ImageList_*). Bildlisten halten ihre Bilder als 0xAARRGGBB-Pixel; Masken
//! (ILC_MASK) werden beim Hinzufügen in den Alphakanal übernommen.
//! Quellen: Microsoft-Dokumentation (Image Lists, ImageList_Create, ImageList_AddMasked …).
//! Noch nicht umgesetzt: Symbole (HICON) in Bildlisten – unsere Symbol-Handles tragen noch
//! keine Pixel (KI-PE-013), Überlagerungen, Ziehen-Bilder.

#![allow(non_snake_case)]

use super::gdi32::api as g;
use super::kernel32::{Bool, FALSE, TRUE};
use std::collections::HashMap;
use std::sync::Mutex;

/// Registriert unter Windows die Fensterklassen von comctl32. Unsere eingebauten Klassen sind
/// von Anfang an registriert; der Aufruf hat nichts zu tun.
extern "win64" fn InitCommonControls() {}

/// TRUE nur, wenn alle angefragten Klassengruppen eingebaut sind: Standardklassen,
/// ListView, TreeView und Fortschrittsbalken (ICC_PROGRESS_CLASS).
unsafe extern "win64" fn InitCommonControlsEx(icc: *const u32) -> Bool {
    const ICC_LISTVIEW_CLASSES: u32 = 0x1;
    const ICC_TREEVIEW_CLASSES: u32 = 0x2;
    const ICC_PROGRESS_CLASS: u32 = 0x20;
    const ICC_STANDARD_CLASSES: u32 = 0x4000;
    const KNOWN: u32 = ICC_LISTVIEW_CLASSES | ICC_TREEVIEW_CLASSES | ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES;
    if icc.is_null() {
        return FALSE;
    }
    let flags = *icc.add(1);
    if flags & !KNOWN == 0 {
        TRUE
    } else {
        FALSE
    }
}

// ---- Bildlisten -------------------------------------------------------------------------------

const ILC_MASK: u32 = 0x1;
const CLR_NONE: u32 = 0xFFFF_FFFF;
const CLR_DEFAULT: u32 = 0xFF00_0000;

struct ImageList {
    cx: i32,
    cy: i32,
    flags: u32,
    images: Vec<Vec<u32>>,
    bk: u32,
    /// Bitmaps der letzten ImageList_GetImageInfo-Antwort (Bild, Maske); gehören der Liste
    info_bmps: (usize, usize),
}

struct Lists {
    map: HashMap<usize, ImageList>,
    next: usize,
}

static LISTS: Mutex<Option<Lists>> = Mutex::new(None);

fn lists<R>(f: impl FnOnce(&mut Lists) -> R) -> R {
    let mut l = LISTS.lock().unwrap();
    f(l.get_or_insert_with(|| Lists { map: HashMap::new(), next: 0x00A1_0000 }))
}
fn with<R>(h: usize, f: impl FnOnce(&mut ImageList) -> R) -> Option<R> {
    lists(|l| l.map.get_mut(&h).map(f))
}

/// COLORREF 0x00BBGGRR → Pixel 0x00RRGGBB
fn px(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

/// Zerlegt ein Bitmap in Bilder der Listengröße. `transparent(x, y, pixel)` entscheidet, welche
/// Pixel durchsichtig werden. Ein Bild mit eigenem Alphakanal (32 Bit) behält ihn.
fn slice_bitmap(cx: i32, cy: i32, hbm: usize, transparent: &dyn Fn(i32, i32, u32) -> bool) -> Option<Vec<Vec<u32>>> {
    let (w, h, pix) = g::bitmap_pixels(hbm)?;
    let has_alpha = pix.iter().any(|p| p >> 24 != 0);
    let n = (w / cx.max(1)).max(0);
    let mut out = Vec::new();
    for k in 0..n {
        let mut img = vec![0u32; (cx * cy) as usize];
        for y in 0..cy.min(h) {
            for x in 0..cx {
                let (sx, p) = (k * cx + x, pix[(y * w + k * cx + x) as usize]);
                let a = if transparent(sx, y, p & 0xFFFFFF) {
                    0
                } else if has_alpha {
                    p >> 24
                } else {
                    255
                };
                img[(y * cx + x) as usize] = a << 24 | (p & 0xFFFFFF);
            }
        }
        out.push(img);
    }
    Some(out)
}

fn append(h: usize, imgs: Vec<Vec<u32>>) -> i32 {
    with(h, |l| {
        let first = l.images.len() as i32;
        l.images.extend(imgs);
        first
    })
    .unwrap_or(-1)
}

extern "win64" fn ImageList_Create(cx: i32, cy: i32, flags: u32, _initial: i32, _grow: i32) -> usize {
    if cx <= 0 || cy <= 0 {
        return 0;
    }
    lists(|l| {
        l.next += 0x10;
        l.map.insert(l.next, ImageList { cx, cy, flags, images: Vec::new(), bk: CLR_NONE, info_bmps: (0, 0) });
        l.next
    })
}
extern "win64" fn ImageList_Destroy(h: usize) -> Bool {
    let Some(old) = lists(|l| l.map.remove(&h)) else { return FALSE };
    free_info(old.info_bmps);
    TRUE
}
fn free_info((a, b): (usize, usize)) {
    for h in [a, b] {
        if h != 0 {
            super::gdi32::delete_object(h);
        }
    }
}
/// IMAGEINFO { HBITMAP hbmImage, hbmMask; int Unused1, Unused2; RECT rcImage }.
/// Die Liste speichert Bilder als Pixel; für die Antwort entstehen zwei Bitmaps mit genau
/// diesem einen Bild bei (0,0) (Bild 32 Bit mit Alpha, Maske weiß = durchsichtig). Sie gehören
/// der Liste und gelten bis zum nächsten Aufruf bzw. bis ImageList_Destroy.
unsafe extern "win64" fn ImageList_GetImageInfo(h: usize, i: i32, info: *mut u8) -> Bool {
    let Some(Some((cx, cy, img))) = with(h, |l| l.images.get(i.max(0) as usize).filter(|_| i >= 0).map(|im| (l.cx, l.cy, im.clone())))
    else {
        return FALSE;
    };
    if info.is_null() {
        return FALSE;
    }
    let mask: Vec<u32> = img.iter().map(|p| if p >> 24 == 0 { 0x00FF_FFFF } else { 0 }).collect();
    let bm = g::bitmap_from_pixels(cx, cy, img);
    let mk = g::bitmap_from_pixels(cx, cy, mask);
    if let Some(old) = with(h, |l| std::mem::replace(&mut l.info_bmps, (bm, mk))) {
        free_info(old);
    }
    let ps = crate::wow::ptr_size();
    crate::wow::put_ptr(info, bm);
    crate::wow::put_ptr(info.add(ps), mk);
    let r = info.add(2 * ps + 8) as *mut i32;
    // SAFETY: IMAGEINFO des Programms, rcImage liegt hinter den beiden Handles und Unused1/2
    for (k, v) in [0, 0, cx, cy].into_iter().enumerate() {
        r.add(k).write_unaligned(v);
    }
    TRUE
}
extern "win64" fn ImageList_GetImageCount(h: usize) -> i32 {
    with(h, |l| l.images.len() as i32).unwrap_or(0)
}
extern "win64" fn ImageList_SetImageCount(h: usize, n: u32) -> Bool {
    with(h, |l| {
        let size = (l.cx * l.cy) as usize;
        l.images.resize(n as usize, vec![0; size]);
    })
    .is_some() as Bool
}
unsafe extern "win64" fn ImageList_GetIconSize(h: usize, cx: *mut i32, cy: *mut i32) -> Bool {
    match with(h, |l| (l.cx, l.cy)) {
        Some((w, hh)) => {
            if let Some(p) = cx.as_mut() {
                *p = w;
            }
            if let Some(p) = cy.as_mut() {
                *p = hh;
            }
            TRUE
        }
        None => FALSE,
    }
}
/// Neue Größe verwirft laut Dokumentation alle Bilder.
extern "win64" fn ImageList_SetIconSize(h: usize, cx: i32, cy: i32) -> Bool {
    with(h, |l| {
        l.cx = cx;
        l.cy = cy;
        l.images.clear();
    })
    .is_some() as Bool
}
extern "win64" fn ImageList_SetBkColor(h: usize, c: u32) -> u32 {
    with(h, |l| std::mem::replace(&mut l.bk, c)).unwrap_or(CLR_NONE)
}
extern "win64" fn ImageList_GetBkColor(h: usize) -> u32 {
    with(h, |l| l.bk).unwrap_or(CLR_NONE)
}

/// Masken-Bitmap: gesetzte (weiße) Pixel sind durchsichtig.
fn mask_fn(hmask: usize, flags: u32) -> Box<dyn Fn(i32, i32, u32) -> bool> {
    match (flags & ILC_MASK != 0, g::bitmap_pixels(hmask)) {
        (true, Some((mw, mh, m))) => Box::new(move |x, y, _| x < mw && y < mh && m[(y * mw + x) as usize] & 0xFFFFFF != 0),
        _ => Box::new(|_, _, _| false),
    }
}

extern "win64" fn ImageList_Add(h: usize, hbm: usize, hmask: usize) -> i32 {
    let Some((cx, cy, flags)) = with(h, |l| (l.cx, l.cy, l.flags)) else { return -1 };
    match slice_bitmap(cx, cy, hbm, &*mask_fn(hmask, flags)) {
        Some(imgs) => append(h, imgs),
        None => -1,
    }
}
extern "win64" fn ImageList_AddMasked(h: usize, hbm: usize, mask: u32) -> i32 {
    let Some((cx, cy)) = with(h, |l| (l.cx, l.cy)) else { return -1 };
    let key = if mask == CLR_DEFAULT {
        // Farbe des Pixels links oben
        g::bitmap_pixels(hbm).and_then(|(_, _, p)| p.first().map(|c| c & 0xFFFFFF))
    } else {
        Some(px(mask))
    };
    match slice_bitmap(cx, cy, hbm, &|_, _, p| Some(p) == key) {
        Some(imgs) => append(h, imgs),
        None => -1,
    }
}
extern "win64" fn ImageList_Replace(h: usize, i: i32, hbm: usize, hmask: usize) -> Bool {
    let Some((cx, cy, flags)) = with(h, |l| (l.cx, l.cy, l.flags)) else { return FALSE };
    let Some(mut imgs) = slice_bitmap(cx, cy, hbm, &*mask_fn(hmask, flags)) else { return FALSE };
    if imgs.is_empty() {
        return FALSE;
    }
    with(h, |l| match l.images.get_mut(i.max(0) as usize).filter(|_| i >= 0) {
        Some(slot) => {
            *slot = imgs.swap_remove(0);
            TRUE
        }
        None => FALSE,
    })
    .unwrap_or(FALSE)
}
extern "win64" fn ImageList_Remove(h: usize, i: i32) -> Bool {
    with(h, |l| {
        if i == -1 {
            l.images.clear();
            TRUE
        } else if i >= 0 && (i as usize) < l.images.len() {
            l.images.remove(i as usize);
            TRUE
        } else {
            FALSE
        }
    })
    .unwrap_or(FALSE)
}
/// Symbol (HICON) in Bildgröße der Liste einfügen (i = -1) oder ersetzen. Systemsymbole ohne
/// Bild (Pseudo-Handles) werden abgelehnt.
extern "win64" fn ImageList_ReplaceIcon(h: usize, i: i32, icon: usize) -> i32 {
    let Some((cx, cy)) = with(h, |l| (l.cx, l.cy)) else { return -1 };
    let Some(px) = super::icons::pixels(icon, cx, cy) else {
        eprintln!("nocta-pe: ImageList_ReplaceIcon: Symbol {icon:#x} hat kein Bild (Systemsymbol, KI-PE-015)");
        return -1;
    };
    if i < 0 {
        return append(h, vec![px]);
    }
    with(h, |l| match l.images.get_mut(i as usize) {
        Some(slot) => {
            *slot = px;
            i
        }
        None => -1,
    })
    .unwrap_or(-1)
}

/// Bild `i` nach (x, y) zeichnen; für eingebaute Steuerelemente.
/// Für die Werkzeugleiste (TB_ADDBITMAP): eigene Bildliste anlegen, Bitmap mit hellgrauem
/// Hintergrund (192,192,192 → durchsichtig, wie CreateMappedBitmap) anhängen, Zahl der Bilder
pub(crate) fn new_list(cx: i32, cy: i32) -> usize {
    ImageList_Create(cx, cy, 0x20 | 0x1, 4, 4) // ILC_COLOR32 | ILC_MASK
}
pub(crate) fn add_mapped(h: usize, hbm: usize) -> i32 {
    ImageList_AddMasked(h, hbm, 0x00C0_C0C0)
}
pub(crate) fn count(h: usize) -> i32 {
    ImageList_GetImageCount(h)
}

pub(crate) fn draw(h: usize, i: i32, hdc: usize, x: i32, y: i32) -> bool {
    let Some((cx, cy, img, bk)) = with(h, |l| {
        let img = l.images.get(i.max(0) as usize).filter(|_| i >= 0).cloned();
        (l.cx, l.cy, img, l.bk)
    }) else {
        return false;
    };
    let Some(img) = img else { return false };
    if bk != CLR_NONE {
        g::fill(hdc, x, y, x + cx, y + cy, px(bk));
    }
    g::blend_pixels(hdc, x, y, cx, cy, &img);
    true
}
/// Bildgröße einer Liste (für eingebaute Steuerelemente)
pub(crate) fn icon_size(h: usize) -> Option<(i32, i32)> {
    with(h, |l| (l.cx, l.cy))
}

/// ILD_NORMAL/ILD_TRANSPARENT werden gezeichnet; Hervorhebungen (ILD_SELECTED/FOCUS/BLEND)
/// und Überlagerungen werden ignoriert, das Bild erscheint dann unverändert.
extern "win64" fn ImageList_Draw(h: usize, i: i32, hdc: usize, x: i32, y: i32, _style: u32) -> Bool {
    draw(h, i, hdc, x, y) as Bool
}
extern "win64" fn ImageList_DrawEx(
    h: usize,
    i: i32,
    hdc: usize,
    x: i32,
    y: i32,
    _dx: i32,
    _dy: i32,
    _bk: u32,
    _fg: u32,
    style: u32,
) -> Bool {
    ImageList_Draw(h, i, hdc, x, y, style)
}

const IMAGE_BITMAP: u32 = 0;

/// Bitmap-Ressource laden und in Bilder der Breite `cx` zerlegen (nur IMAGE_BITMAP).
unsafe fn load_image_list(bm: usize, cx: i32, mask: u32) -> usize {
    if bm == 0 {
        return 0;
    }
    let Some((_, h, _)) = g::bitmap_pixels(bm) else { return 0 };
    let flags = if mask == CLR_NONE { 0 } else { ILC_MASK };
    let il = ImageList_Create(cx, h, flags | 0x20, 4, 4);
    let n = if mask == CLR_NONE { ImageList_Add(il, bm, 0) } else { ImageList_AddMasked(il, bm, mask) };
    super::gdi32::delete_object(bm);
    if n < 0 {
        ImageList_Destroy(il);
        return 0;
    }
    il
}
unsafe extern "win64" fn ImageList_LoadImageW(inst: usize, name: usize, cx: i32, _grow: i32, mask: u32, kind: u32, flags: u32) -> usize {
    if kind != IMAGE_BITMAP {
        eprintln!("nocta-pe: ImageList_LoadImage: nur Bitmaps werden unterstützt, keine Symbole (KI-PE-013)");
        return 0;
    }
    load_image_list(super::rsrc::LoadImageW(inst, name, kind, 0, 0, flags), cx, mask)
}
unsafe extern "win64" fn ImageList_LoadImageA(inst: usize, name: usize, cx: i32, _grow: i32, mask: u32, kind: u32, flags: u32) -> usize {
    if kind != IMAGE_BITMAP {
        eprintln!("nocta-pe: ImageList_LoadImage: nur Bitmaps werden unterstützt, keine Symbole (KI-PE-013)");
        return 0;
    }
    load_image_list(super::rsrc::LoadImageA(inst, name, kind, 0, 0, flags), cx, mask)
}

// ---- Symbole in Systemgröße (LoadIconMetric, LoadIconWithScaleDown) -------------------------

const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
const HRESULT_NOT_FOUND: i32 = 0x8007_0716u32 as i32; // HRESULT_FROM_WIN32(ERROR_RESOURCE_NAME_NOT_FOUND)

/// Symbol aus den Ressourcen in genau der gewünschten Größe laden (Ordinal 381)
unsafe extern "win64" fn LoadIconWithScaleDown(inst: usize, name: usize, cx: i32, cy: i32, out: *mut u8) -> i32 {
    if out.is_null() || cx <= 0 || cy <= 0 {
        return E_INVALIDARG;
    }
    let h = super::rsrc::LoadImageW(inst, name, 1, cx, cy, 0); // IMAGE_ICON
    crate::wow::put_ptr(out, h);
    if h == 0 {
        HRESULT_NOT_FOUND
    } else {
        0
    }
}
/// LIM_SMALL (0) = SM_CXSMICON, LIM_LARGE (1) = SM_CXICON (Ordinal 380)
unsafe extern "win64" fn LoadIconMetric(inst: usize, name: usize, lims: i32, out: *mut u8) -> i32 {
    let s = match lims {
        0 => 16,
        1 => 32,
        _ => return E_INVALIDARG,
    };
    LoadIconWithScaleDown(inst, name, s, s, out)
}

pub fn exports() -> super::ExportTable {
    let mut v: super::ExportTable = vec![
        ("ImageList_Create", ImageList_Create as *const () as usize),
        ("ImageList_Destroy", ImageList_Destroy as *const () as usize),
        ("ImageList_GetImageCount", ImageList_GetImageCount as *const () as usize),
        ("ImageList_GetImageInfo", ImageList_GetImageInfo as *const () as usize),
        ("ImageList_SetImageCount", ImageList_SetImageCount as *const () as usize),
        ("ImageList_GetIconSize", ImageList_GetIconSize as *const () as usize),
        ("ImageList_SetIconSize", ImageList_SetIconSize as *const () as usize),
        ("ImageList_SetBkColor", ImageList_SetBkColor as *const () as usize),
        ("ImageList_GetBkColor", ImageList_GetBkColor as *const () as usize),
        ("ImageList_Add", ImageList_Add as *const () as usize),
        ("ImageList_AddMasked", ImageList_AddMasked as *const () as usize),
        ("ImageList_Replace", ImageList_Replace as *const () as usize),
        ("ImageList_Remove", ImageList_Remove as *const () as usize),
        ("ImageList_ReplaceIcon", ImageList_ReplaceIcon as *const () as usize),
        ("ImageList_Draw", ImageList_Draw as *const () as usize),
        ("ImageList_DrawEx", ImageList_DrawEx as *const () as usize),
        ("ImageList_LoadImageW", ImageList_LoadImageW as *const () as usize),
        ("ImageList_LoadImageA", ImageList_LoadImageA as *const () as usize),
        ("ImageList_LoadImage", ImageList_LoadImageA as *const () as usize),
        ("InitCommonControls", InitCommonControls as *const () as usize),
        ("InitCommonControlsEx", InitCommonControlsEx as *const () as usize),
        ("InitializeFlatSB", InitializeFlatSB as *const () as usize),
        ("UninitializeFlatSB", UninitializeFlatSB as *const () as usize),
        ("FlatSB_SetScrollProp", FlatSB_SetScrollProp as *const () as usize),
        ("FlatSB_GetScrollProp", FlatSB_GetScrollProp as *const () as usize),
    ];
    // Flache Bildlaufleisten: ab comctl32 Version 6 verhalten sich FlatSB_* laut Dokumentation
    // wie die normalen Bildlaufleisten-Funktionen; _TrackMouseEvent ist TrackMouseEvent.
    let user = super::user32::exports();
    for (alias, orig) in [
        ("FlatSB_SetScrollInfo", "SetScrollInfo"),
        ("FlatSB_GetScrollInfo", "GetScrollInfo"),
        ("FlatSB_SetScrollPos", "SetScrollPos"),
        ("FlatSB_GetScrollPos", "GetScrollPos"),
        ("FlatSB_SetScrollRange", "SetScrollRange"),
        ("FlatSB_GetScrollRange", "GetScrollRange"),
        ("FlatSB_ShowScrollBar", "ShowScrollBar"),
        ("FlatSB_EnableScrollBar", "EnableScrollBar"),
        ("_TrackMouseEvent", "TrackMouseEvent"),
    ] {
        if let Some(&(_, a)) = user.iter().find(|(n, _)| *n == orig) {
            v.push((alias, a));
        }
    }
    v.push(("LoadIconWithScaleDown", LoadIconWithScaleDown as *const () as usize));
    v.push(("LoadIconMetric", LoadIconMetric as *const () as usize));
    v.extend(super::user32::subclass_exports());
    v
}

/// InitializeFlatSB: gelingt; die Leisten sehen aus und verhalten sich wie gewöhnliche (comctl32 v6).
extern "win64" fn InitializeFlatSB(hwnd: usize) -> i32 {
    super::user32::is_window(hwnd) as i32
}
extern "win64" fn UninitializeFlatSB(_hwnd: usize) -> i32 {
    1 // S_FALSE wäre „war nicht initialisiert“; S_OK genügt, da nichts umzuschalten ist
}
/// Eigenschaften (Farben, Breiten, Stil) flacher Leisten haben ab v6 keine Wirkung.
extern "win64" fn FlatSB_SetScrollProp(_hwnd: usize, _index: u32, _v: isize, _redraw: i32) -> i32 {
    1
}
unsafe extern "win64" fn FlatSB_GetScrollProp(_hwnd: usize, index: i32, out: *mut i32) -> i32 {
    const WSB_PROP_CYVSCROLL: i32 = 1;
    const WSB_PROP_CXHSCROLL: i32 = 2;
    const WSB_PROP_CYHSCROLL: i32 = 4;
    const WSB_PROP_CXVSCROLL: i32 = 8;
    const WSB_PROP_VSTYLE: i32 = 0x100;
    const WSB_PROP_HSTYLE: i32 = 0x200;
    if out.is_null() {
        return 0;
    }
    *out = match index {
        WSB_PROP_CYVSCROLL | WSB_PROP_CXHSCROLL | WSB_PROP_CYHSCROLL | WSB_PROP_CXVSCROLL => super::user32::system_metric(2),
        WSB_PROP_VSTYLE | WSB_PROP_HSTYLE => 0, // FSB_REGULAR_MODE
        _ => return 0,
    };
    1
}
