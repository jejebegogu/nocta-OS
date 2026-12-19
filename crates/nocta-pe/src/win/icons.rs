//! user32: Symbole (HICON) mit echten Pixeln.
//!
//! Quelle: Microsoft-Dokumentation zu ICONINFO, GetIconInfo, CreateIconIndirect, CreateIcon,
//! CreateIconFromResourceEx, LookupIconIdFromDirectoryEx, DrawIconEx, CopyImage, und zum Aufbau
//! der Symbolressourcen (GRPICONDIR, RT_ICON als DIB mit UND-Maske oder PNG).
//!
//! Symbole aus Programmressourcen und selbst erzeugte Symbole werden mit ihren Pixeln (RGBA)
//! gespeichert und gezeichnet. Systemsymbole (LoadIcon(NULL, IDI_*)) bleiben Pseudo-Handles ohne
//! Bild: GetIconInfo liefert für sie durchsichtige 32×32-Bitmaps (KI-PE-015).

#![allow(non_snake_case)]

use super::gdi32::api as g;
use super::kernel32::{Bool, FALSE, TRUE};
use crate::{teb, wow};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone)]
struct Icon {
    w: i32,
    h: i32,
    hot: (i32, i32),
    is_icon: bool,
    /// 0xAARRGGBB, oben zuerst
    px: Vec<u32>,
}

static ICONS: Mutex<Option<(usize, HashMap<usize, Icon>)>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut (usize, HashMap<usize, Icon>)) -> R) -> R {
    let mut g = ICONS.lock().unwrap();
    f(g.get_or_insert_with(|| (0x5200_0000, HashMap::new())))
}

fn insert(i: Icon) -> usize {
    with(|t| {
        t.0 += 4;
        t.1.insert(t.0, i);
        t.0
    })
}

fn get(h: usize) -> Option<Icon> {
    with(|t| t.1.get(&h).cloned())
}

/// Pseudo-Handle eines Systemsymbols/-zeigers (LoadIcon/LoadCursor ohne Modul)
fn is_pseudo(h: usize) -> bool {
    matches!(h >> 24, 0x50 | 0x51)
}

/// RT_ICON-Daten (PNG oder DIB mit Maske) → Symbol
pub(crate) fn from_resource_bits(d: &[u8], is_icon: bool) -> Option<usize> {
    // Zeiger beginnen mit dem Hotspot (2 × WORD)
    let (hot, d) = if is_icon {
        ((0, 0), d)
    } else {
        ((u16::from_le_bytes([d[0], d[1]]) as i32, u16::from_le_bytes([*d.get(2)?, *d.get(3)?]) as i32), d.get(4..)?)
    };
    let (w, h, rgba) = if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        let dec = png::Decoder::new(d);
        let mut r = dec.read_info().ok()?;
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).ok()?;
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
            png::ColorType::Rgb => buf[..info.buffer_size()].chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            _ => return None,
        };
        (info.width, info.height, rgba)
    } else {
        crate::icon::decode_icon_dib(d)?
    };
    let px = rgba.chunks(4).map(|c| (c[3] as u32) << 24 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
    Some(insert(Icon { w: w as i32, h: h as i32, hot, is_icon, px }))
}

/// Bester Eintrag eines GRPICONDIR für die Wunschgröße (0 = Standard 32)
pub(crate) fn best_in_group(dir: &[u8], cx: i32, cy: i32, is_icon: bool) -> Option<u16> {
    let n = u16::from_le_bytes([*dir.get(4)?, *dir.get(5)?]) as usize;
    let want = if cx > 0 { cx } else { 32 };
    let want_h = if cy > 0 { cy } else { want };
    (0..n)
        .filter_map(|i| {
            let e = dir.get(6 + 14 * i..6 + 14 * i + 14)?;
            let (w, h) = if is_icon {
                (if e[0] == 0 { 256 } else { e[0] as i32 }, if e[1] == 0 { 256 } else { e[1] as i32 })
            } else {
                // Zeigergruppen: WORD Breite, WORD Höhe (doppelt)
                (u16::from_le_bytes([e[0], e[1]]) as i32, u16::from_le_bytes([e[2], e[3]]) as i32 / 2)
            };
            let bits = u16::from_le_bytes([e[6], e[7]]);
            Some(((w - want).abs() + (h - want_h).abs(), std::cmp::Reverse(bits), u16::from_le_bytes([e[12], e[13]])))
        })
        .min()
        .map(|t| t.2)
}

/// LookupIconIdFromDirectoryEx(bits, fIcon, cx, cy, flags) → RT_ICON-Kennung
unsafe extern "win64" fn LookupIconIdFromDirectoryEx(dir: *const u8, icon: Bool, cx: i32, cy: i32, _flags: u32) -> i32 {
    if dir.is_null() {
        return 0;
    }
    let n = std::ptr::read_unaligned(dir.add(4) as *const u16) as usize;
    let d = std::slice::from_raw_parts(dir, 6 + 14 * n);
    best_in_group(d, cx, cy, icon != 0).map_or(0, |id| id as i32)
}
unsafe extern "win64" fn LookupIconIdFromDirectory(dir: *const u8, icon: Bool) -> i32 {
    LookupIconIdFromDirectoryEx(dir, icon, 0, 0, 0)
}

unsafe extern "win64" fn CreateIconFromResourceEx(
    bits: *const u8,
    size: u32,
    icon: Bool,
    _ver: u32,
    _cx: i32,
    _cy: i32,
    _flags: u32,
) -> usize {
    if bits.is_null() || size < 8 {
        teb::set_last_error(87);
        return 0;
    }
    from_resource_bits(std::slice::from_raw_parts(bits, size as usize), icon != 0).unwrap_or_else(|| {
        teb::set_last_error(13); // ERROR_INVALID_DATA
        0
    })
}
unsafe extern "win64" fn CreateIconFromResource(bits: *const u8, size: u32, icon: Bool, ver: u32) -> usize {
    CreateIconFromResourceEx(bits, size, icon, ver, 0, 0, 0)
}

/// Farbe und Maske zu einem Symbol zusammenführen: Ohne Alphakanal macht die UND-Maske
/// (weiß = durchsichtig) die Durchsichtigkeit.
fn combine(color: Option<(i32, i32, Vec<u32>)>, mask: Option<(i32, i32, Vec<u32>)>) -> Option<(i32, i32, Vec<u32>)> {
    match (color, mask) {
        (Some((w, h, mut c)), m) => {
            let has_alpha = c.iter().any(|p| p >> 24 != 0);
            if !has_alpha {
                for (i, p) in c.iter_mut().enumerate() {
                    let transparent = m
                        .as_ref()
                        .and_then(|(mw, _, mp)| mp.get((i as i32 / w * mw + i as i32 % w) as usize))
                        .is_some_and(|q| q & 0xFFFFFF != 0);
                    *p = (*p & 0xFFFFFF) | if transparent { 0 } else { 0xFF00_0000 };
                }
            }
            Some((w, h, c))
        }
        // Nur Maske (einfarbig): obere Hälfte UND, untere XOR
        (None, Some((w, h, m))) => {
            let hh = h / 2;
            let px = (0..(w * hh) as usize)
                .map(|i| {
                    let and = m[i] & 0xFFFFFF != 0;
                    let xor = m.get(i + (w * hh) as usize).is_some_and(|q| q & 0xFFFFFF != 0);
                    match (and, xor) {
                        (false, false) => 0xFF00_0000,
                        (false, true) => 0xFFFF_FFFF,
                        (true, false) => 0,
                        (true, true) => 0x8000_0000, // invertieren: als halbdurchsichtig schwarz
                    }
                })
                .collect();
            Some((w, hh, px))
        }
        _ => None,
    }
}

/// ICONINFO: fIcon, xHotspot, yHotspot, hbmMask, hbmColor (Handles in Zeigerbreite)
unsafe extern "win64" fn CreateIconIndirect(ii: *const u8) -> usize {
    if ii.is_null() {
        return 0;
    }
    let ps = wow::ptr_size();
    let is_icon = std::ptr::read_unaligned(ii as *const u32) != 0;
    let hot = (std::ptr::read_unaligned(ii.add(4) as *const i32), std::ptr::read_unaligned(ii.add(8) as *const i32));
    let base = 12usize.next_multiple_of(ps);
    let mask = wow::get_ptr(ii.add(base));
    let color = wow::get_ptr(ii.add(base + ps));
    let Some((w, h, px)) = combine(g::bitmap_pixels(color), g::bitmap_pixels(mask)) else {
        teb::set_last_error(87);
        return 0;
    };
    let hot = if is_icon { (w / 2, h / 2) } else { hot };
    insert(Icon { w, h, hot, is_icon, px })
}

/// CreateIcon mit 1-Bit-Masken und 1- oder 32-Bit-Farbdaten
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreateIcon(_inst: usize, w: i32, h: i32, planes: u8, bpp: u8, and: *const u8, xor: *const u8) -> usize {
    if w <= 0 || h <= 0 || and.is_null() || xor.is_null() || planes != 1 || !matches!(bpp, 1 | 32) {
        teb::set_last_error(87);
        return 0;
    }
    let mstride = ((w as usize).div_ceil(16)) * 2; // Zeilen auf WORD ausgerichtet
    let bit = |p: *const u8, stride: usize, x: i32, y: i32| (*p.add(y as usize * stride + x as usize / 8) >> (7 - x % 8)) & 1 == 1;
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let transparent = bit(and, mstride, x, y);
            let c = if bpp == 32 {
                std::ptr::read_unaligned(xor.add(4 * (y * w + x) as usize) as *const u32) & 0xFFFFFF
            } else if bit(xor, mstride, x, y) {
                0xFFFFFF
            } else {
                0
            };
            px.push(if transparent { 0 } else { 0xFF00_0000 | c });
        }
    }
    insert(Icon { w, h, hot: (w / 2, h / 2), is_icon: true, px })
}

unsafe extern "win64" fn GetIconInfo(h: usize, out: *mut u8) -> Bool {
    if out.is_null() {
        teb::set_last_error(87);
        return FALSE;
    }
    let ic = match get(h) {
        Some(i) => i,
        None if is_pseudo(h) => {
            Icon { w: 32, h: 32, hot: if h >> 24 == 0x50 { (0, 0) } else { (16, 16) }, is_icon: h >> 24 == 0x51, px: vec![0; 32 * 32] }
        }
        None => {
            teb::set_last_error(1402); // ERROR_INVALID_CURSOR_HANDLE
            return FALSE;
        }
    };
    let ps = wow::ptr_size();
    // Farb-Bitmap mit Alpha; Maske als Bitmap gleicher Größe (weiß = durchsichtig)
    let mask: Vec<u32> = ic.px.iter().map(|p| if p >> 24 == 0 { 0xFFFFFF } else { 0 }).collect();
    let hm = g::bitmap_from_pixels(ic.w, ic.h, mask);
    let hc = g::bitmap_from_pixels(ic.w, ic.h, ic.px.clone());
    std::ptr::write_unaligned(out as *mut u32, ic.is_icon as u32);
    std::ptr::write_unaligned(out.add(4) as *mut i32, ic.hot.0);
    std::ptr::write_unaligned(out.add(8) as *mut i32, ic.hot.1);
    let base = 12usize.next_multiple_of(ps);
    wow::put_ptr(out.add(base), hm);
    wow::put_ptr(out.add(base + ps), hc);
    TRUE
}

/// Größe eines Symbols (für Bildlisten und Zeichnen)
pub(crate) fn size(h: usize) -> Option<(i32, i32)> {
    get(h).map(|i| (i.w, i.h)).or(is_pseudo(h).then_some((32, 32)))
}

/// Pixel skaliert auf w×h (nächster Nachbar)
fn scaled(ic: &Icon, w: i32, h: i32) -> Vec<u32> {
    if w == ic.w && h == ic.h {
        return ic.px.clone();
    }
    let mut v = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            v.push(ic.px[((y * ic.h / h) * ic.w + x * ic.w / w) as usize]);
        }
    }
    v
}

/// Pixel eines Symbols in der Größe w×h (None für Systemsymbole ohne Bild)
pub(crate) fn pixels(h: usize, w: i32, hh: i32) -> Option<Vec<u32>> {
    get(h).map(|ic| scaled(&ic, w, hh))
}

/// Symbol in einen Gerätekontext zeichnen (Systemsymbole haben kein Bild)
pub(crate) fn draw(hdc: usize, x: i32, y: i32, h: usize, cx: i32, cy: i32) -> bool {
    let Some(ic) = get(h) else { return is_pseudo(h) };
    let (w, hh) = (if cx > 0 { cx } else { ic.w }, if cy > 0 { cy } else { ic.h });
    g::blend_pixels(hdc, x, y, w, hh, &scaled(&ic, w, hh));
    true
}

const DI_NORMAL: u32 = 3;
const DI_DEFAULTSIZE: u32 = 8;

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn DrawIconEx(hdc: usize, x: i32, y: i32, h: usize, cx: i32, cy: i32, _step: u32, bg: usize, flags: u32) -> Bool {
    let (w, hh) = if flags & DI_DEFAULTSIZE != 0 && cx == 0 { (32, 32) } else { (cx, cy) };
    let (w, hh) = if w == 0 { size(h).unwrap_or((32, 32)) } else { (w, hh) };
    if bg != 0 {
        g::fill_brush(hdc, x, y, x + w, y + hh, bg);
    }
    let _ = DI_NORMAL; // Maske und Bild werden immer zusammen (mit Alpha) gezeichnet
    if draw(hdc, x, y, h, w, hh) {
        TRUE
    } else {
        teb::set_last_error(1402);
        FALSE
    }
}
unsafe extern "win64" fn DrawIcon(hdc: usize, x: i32, y: i32, h: usize) -> Bool {
    DrawIconEx(hdc, x, y, h, 0, 0, 0, 0, DI_NORMAL)
}

/// Pseudo-Handles und echte Symbole freigeben
pub(crate) fn destroy(h: usize) -> bool {
    is_pseudo(h) || with(|t| t.1.remove(&h).is_some())
}

extern "win64" fn CopyIcon(h: usize) -> usize {
    match get(h) {
        Some(i) => insert(i),
        None if is_pseudo(h) => h,
        None => 0,
    }
}

const IMAGE_BITMAP: u32 = 0;
const LR_COPYDELETEORG: u32 = 0x8;

/// CopyImage: Bitmaps (optional skaliert) und Symbole/Zeiger
extern "win64" fn CopyImage(h: usize, kind: u32, cx: i32, cy: i32, flags: u32) -> usize {
    let r = if kind == IMAGE_BITMAP {
        match g::bitmap_pixels(h) {
            Some((w, hh, px)) => {
                let (nw, nh) = (if cx > 0 { cx } else { w }, if cy > 0 { cy } else { hh });
                let tmp = Icon { w, h: hh, hot: (0, 0), is_icon: false, px };
                g::bitmap_from_pixels(nw, nh, scaled(&tmp, nw, nh))
            }
            None => 0,
        }
    } else {
        match get(h) {
            Some(i) => {
                let (nw, nh) = (if cx > 0 { cx } else { i.w }, if cy > 0 { cy } else { i.h });
                let px = scaled(&i, nw, nh);
                insert(Icon { w: nw, h: nh, px, ..i })
            }
            None if is_pseudo(h) => h,
            None => 0,
        }
    };
    if r != 0 && flags & LR_COPYDELETEORG != 0 && r != h {
        if kind == IMAGE_BITMAP {
            super::gdi32::delete_object(h);
        } else {
            destroy(h);
        }
    }
    if r == 0 {
        teb::set_last_error(6);
    }
    r
}

// ---- ExtractIcon (shell32) -------------------------------------------------------------------

/// Herkunft der Symbole einer Datei
enum IconFile {
    /// .exe/.dll: als Datendatei geladen, Gruppen (RT_GROUP_ICON) in Dateireihenfolge
    Module(usize, Vec<super::rsrc::Id>),
    /// .ico: ein Symbol mit mehreren Größen
    Ico(Vec<u8>),
}

impl Drop for IconFile {
    fn drop(&mut self) {
        if let IconFile::Module(m, _) = self {
            crate::modules::free(*m);
        }
    }
}

impl IconFile {
    /// None = Datei fehlt oder ist weder PE noch .ico (ExtractIcon liefert dann 1)
    fn open(path: &str) -> Option<IconFile> {
        let host = super::paths::to_unix(path).ok()?;
        let head = std::fs::read(&host).ok()?;
        if head.len() >= 6 && head[..4] == [0, 0, 1, 0] {
            return Some(IconFile::Ico(head));
        }
        if !head.starts_with(b"MZ") {
            return None;
        }
        let m = crate::modules::load_datafile(path, None).ok()?;
        Some(IconFile::Module(m, super::rsrc::names(m, &super::rsrc::Id::Num(14))))
    }
    fn count(&self) -> usize {
        match self {
            IconFile::Module(_, g) => g.len(),
            IconFile::Ico(d) => (u16::from_le_bytes([d[4], d[5]]) > 0) as usize,
        }
    }
    /// Symbol `index` (≥ 0: Position, < 0: Ressourcenkennung −index) in der Wunschgröße
    fn icon(&self, index: i32, size: i32) -> Option<usize> {
        match self {
            IconFile::Ico(d) => {
                if index != 0 {
                    return None;
                }
                let n = u16::from_le_bytes([d[4], d[5]]) as usize;
                // ICONDIRENTRY: 16 Byte, Breite/Höhe 0 = 256, Größe und Versatz der Bilddaten
                let best = (0..n)
                    .filter_map(|i| {
                        let e = d.get(6 + 16 * i..22 + 16 * i)?;
                        let w = if e[0] == 0 { 256 } else { e[0] as i32 };
                        let bits = u16::from_le_bytes([e[6], e[7]]);
                        let len = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
                        let off = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
                        Some(((w - size).abs(), std::cmp::Reverse(bits), off, len))
                    })
                    .min()?;
                from_resource_bits(d.get(best.2..best.2 + best.3)?, true)
            }
            IconFile::Module(m, groups) => {
                use super::rsrc::{find, Id};
                let id = if index >= 0 {
                    match groups.get(index as usize)? {
                        Id::Num(k) => Id::Num(*k),
                        Id::Name(s) => Id::Name(s.clone()),
                    }
                } else {
                    Id::Num(u16::try_from(-(index as i64)).ok()?)
                };
                let (p, len) = find(*m, &Id::Num(14), &id, None)?;
                // SAFETY: Ressourcendaten des geladenen Images
                let dir = unsafe { std::slice::from_raw_parts(p as *const u8, len as usize) };
                let rid = best_in_group(dir, size, size, true)?;
                let (p, len) = find(*m, &Id::Num(3), &Id::Num(rid), None)?;
                // SAFETY: wie oben
                from_resource_bits(unsafe { std::slice::from_raw_parts(p as *const u8, len as usize) }, true)
            }
        }
    }
}

/// Erstes Symbol einer EXE/DLL/ICO als Pixel (0xAARRGGBB) in der Wunschgröße
pub(crate) fn file_icon_pixels(path: &str, size: i32) -> Option<Vec<u32>> {
    let f = IconFile::open(path)?;
    let h = f.icon(0, size)?;
    let px = pixels(h, size, size);
    destroy(h);
    px
}

/// Neues Symbol (HICON) aus Pixeln 0xAARRGGBB, oben zuerst
pub(crate) fn icon_from_pixels(w: i32, h: i32, px: Vec<u32>) -> usize {
    insert(Icon { w, h, hot: (w / 2, h / 2), is_icon: true, px })
}

/// ExtractIconW(hInst, Datei, Index): Index −1 = Anzahl; 1 = keine Symboldatei; 0 = kein Symbol
unsafe extern "win64" fn ExtractIconW(_inst: usize, file: *const u16, index: u32) -> usize {
    extract_icon(super::fs::str_w(file), index as i32)
}
unsafe extern "win64" fn ExtractIconA(_inst: usize, file: *const u8, index: u32) -> usize {
    extract_icon(super::fs::str_a(file), index as i32)
}
fn extract_icon(file: Option<String>, index: i32) -> usize {
    let Some(f) = file.as_deref().and_then(IconFile::open) else { return 1 };
    if index == -1 {
        return f.count();
    }
    f.icon(index, 32).unwrap_or(0)
}

/// ExtractIconExW(Datei, Index, groß[], klein[], Anzahl) → Zahl der gelieferten Symbole;
/// Index −1 ohne Felder = Gesamtzahl. Groß = 32, klein = 16 Pixel (SM_CXICON/SM_CXSMICON).
unsafe extern "win64" fn ExtractIconExW(file: *const u16, index: i32, large: *mut u8, small: *mut u8, n: u32) -> u32 {
    extract_icon_ex(super::fs::str_w(file), index, large, small, n)
}
unsafe extern "win64" fn ExtractIconExA(file: *const u8, index: i32, large: *mut u8, small: *mut u8, n: u32) -> u32 {
    extract_icon_ex(super::fs::str_a(file), index, large, small, n)
}
unsafe fn extract_icon_ex(file: Option<String>, index: i32, large: *mut u8, small: *mut u8, n: u32) -> u32 {
    let Some(f) = file.as_deref().and_then(IconFile::open) else { return 0 };
    if index == -1 && large.is_null() && small.is_null() {
        return f.count() as u32;
    }
    let ps = wow::ptr_size();
    let mut got = 0;
    for k in 0..n as i32 {
        // Negative Kennung: nur genau dieses eine Symbol
        let i = if index < 0 {
            if k > 0 {
                break;
            }
            index
        } else {
            index + k
        };
        let (l, s) = (f.icon(i, 32), f.icon(i, 16));
        if l.is_none() && s.is_none() {
            break;
        }
        if !large.is_null() {
            wow::put_ptr(large.add(k as usize * ps), l.unwrap_or(0));
        }
        if !small.is_null() {
            wow::put_ptr(small.add(k as usize * ps), s.unwrap_or(0));
        }
        got += 1;
    }
    got
}

pub fn shell32_exports() -> super::ExportTable {
    vec![
        ("ExtractIconW", ExtractIconW as *const () as usize),
        ("ExtractIconA", ExtractIconA as *const () as usize),
        ("ExtractIconExW", ExtractIconExW as *const () as usize),
        ("ExtractIconExA", ExtractIconExA as *const () as usize),
    ]
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        LookupIconIdFromDirectoryEx,
        LookupIconIdFromDirectory,
        CreateIconFromResourceEx,
        CreateIconFromResource,
        CreateIconIndirect,
        CreateIcon,
        GetIconInfo,
        DrawIconEx,
        DrawIcon,
        CopyIcon,
        CopyImage,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_aus_bitmaps() {
        // 2×2: Farbe ohne Alpha, Maske macht ein Pixel durchsichtig
        let color = g::bitmap_from_pixels(2, 2, vec![0x112233, 0x445566, 0x778899, 0xAABBCC]);
        let mask = g::bitmap_from_pixels(2, 2, vec![0, 0xFFFFFF, 0, 0]);
        let mut ii = [0u8; 32];
        ii[0] = 1;
        ii[16..24].copy_from_slice(&mask.to_le_bytes());
        ii[24..32].copy_from_slice(&color.to_le_bytes());
        // SAFETY: ICONINFO (64 Bit) auf dem Stack
        let h = unsafe { CreateIconIndirect(ii.as_ptr()) };
        assert_ne!(h, 0);
        let ic = get(h).unwrap();
        assert_eq!(ic.px, vec![0xFF11_2233, 0x0044_5566, 0xFF77_8899, 0xFFAA_BBCC]);
        let mut out = [0u8; 32];
        // SAFETY: Ausgabepuffer auf dem Stack
        assert_eq!(unsafe { GetIconInfo(h, out.as_mut_ptr()) }, TRUE);
        let hc = usize::from_le_bytes(out[24..32].try_into().unwrap());
        assert_eq!(g::bitmap_pixels(hc).unwrap().2[1] >> 24, 0);
        assert!(destroy(h));
    }
}
