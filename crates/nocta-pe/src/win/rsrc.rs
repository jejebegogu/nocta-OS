#![allow(non_snake_case)]
//! Ressourcen aus dem geladenen Image (`.rsrc`, Datenverzeichnis 2), nach der PE/COFF-Spezifikation:
//! Verzeichnisbaum Typ → Name → Sprache, Einträge mit Namen (UTF-16, gezählt) oder Nummer.
//!
//! Exporte (kernel32): FindResourceA/W, FindResourceExA/W, LoadResource, LockResource,
//! SizeofResource, FreeResource; (user32): LoadStringA/W.

use super::ExportTable;
use crate::teb;

pub const RT_STRING: usize = 6;
pub const RT_DIALOG: usize = 5;

/// Name oder Nummer (MAKEINTRESOURCE: Zeigerwert < 0x10000)
#[derive(Clone, Debug, PartialEq)]
pub enum Id {
    Num(u16),
    Name(String),
}

impl Id {
    /// # Safety
    /// `p` ist eine Nummer (< 0x10000) oder zeigt auf eine nullterminierte Zeichenkette.
    pub unsafe fn from_a(p: usize) -> Id {
        if p < 0x10000 {
            Id::Num(p as u16)
        } else {
            Self::parse(String::from_utf8_lossy(super::cstr_bytes(p as *const u8)).into_owned())
        }
    }
    /// # Safety
    /// wie [`Id::from_a`], UTF-16
    pub unsafe fn from_w(p: usize) -> Id {
        if p < 0x10000 {
            Id::Num(p as u16)
        } else {
            let w = p as *const u16;
            Self::parse(String::from_utf16_lossy(std::slice::from_raw_parts(w, super::wstr_len(w))))
        }
    }
    /// „#123“ ist wie unter Windows die Nummer 123
    fn parse(s: String) -> Id {
        match s.strip_prefix('#').and_then(|n| n.parse().ok()) {
            Some(n) => Id::Num(n),
            None => Id::Name(s.to_uppercase()),
        }
    }
}

unsafe fn rd16(p: usize) -> u16 {
    std::ptr::read_unaligned(p as *const u16)
}
unsafe fn rd32(p: usize) -> u32 {
    std::ptr::read_unaligned(p as *const u32)
}

/// Basis des Hauptprogramms, wenn `module` 0 ist
fn module_base(module: usize) -> usize {
    if module == 0 {
        *super::kernel32::MAIN_IMAGE.lock().unwrap()
    } else {
        module
    }
}

/// (Adresse, Größe) des Ressourcenverzeichnisses
unsafe fn rsrc_dir(base: usize) -> Option<(usize, u32)> {
    // Ungültige Handles (Programmfehler, Pseudo-Handles ohne Speicher) nicht anfassen
    let mut probe = [0u8; 2];
    if base == 0 || super::seh::read_safe(base, &mut probe).is_none() || rd16(base) != 0x5A4D {
        return None; // eingebaute DLLs (Pseudo-Handles) haben keine Ressourcen
    }
    let nt = base + rd32(base + 0x3C) as usize;
    if rd32(nt) != 0x4550 {
        return None;
    }
    let opt = nt + 24;
    let dirs = match rd16(opt) {
        0x20B => opt + 112,
        0x10B => opt + 96,
        _ => return None,
    };
    let (rva, size) = (rd32(dirs + 2 * 8), rd32(dirs + 2 * 8 + 4));
    (rva != 0 && size != 0).then_some((base + rva as usize, size))
}

/// Sucht in einem Verzeichnis; `None` als Id = erster Eintrag. Liefert den Offset-Wert.
unsafe fn lookup(root: usize, dir: usize, id: Option<&Id>) -> Option<u32> {
    let named = rd16(dir + 12) as usize;
    let ids = rd16(dir + 14) as usize;
    for i in 0..named + ids {
        let e = dir + 16 + i * 8;
        let (name, off) = (rd32(e), rd32(e + 4));
        let hit = match id {
            None => true,
            Some(Id::Num(n)) => name & 0x8000_0000 == 0 && name as u16 == *n,
            Some(Id::Name(s)) => {
                if name & 0x8000_0000 == 0 {
                    false
                } else {
                    let p = root + (name & 0x7FFF_FFFF) as usize;
                    let len = rd16(p) as usize;
                    let w: Vec<u16> = (0..len).map(|k| rd16(p + 2 + 2 * k)).collect();
                    String::from_utf16_lossy(&w).to_uppercase() == *s
                }
            }
        };
        if hit {
            return Some(off);
        }
    }
    None
}

/// Ressource finden: (Adresse der Daten, Größe). Sprache: gewünschte, sonst die erste vorhandene.
pub fn find(module: usize, typ: &Id, name: &Id, lang: Option<u16>) -> Option<(usize, u32)> {
    let base = module_base(module);
    // SAFETY: das Image ist geladen; alle Offsets werden innerhalb von .rsrc gelesen
    unsafe {
        let (root, _) = rsrc_dir(base)?;
        let t = lookup(root, root, Some(typ))?;
        if t & 0x8000_0000 == 0 {
            return None;
        }
        let n = lookup(root, root + (t & 0x7FFF_FFFF) as usize, Some(name))?;
        if n & 0x8000_0000 == 0 {
            return None;
        }
        let langs = root + (n & 0x7FFF_FFFF) as usize;
        let l = lang.and_then(|l| lookup(root, langs, Some(&Id::Num(l)))).or_else(|| lookup(root, langs, None))?;
        if l & 0x8000_0000 != 0 {
            return None;
        }
        let entry = root + l as usize;
        Some((base + rd32(entry) as usize, rd32(entry + 4)))
    }
}

// ---- Handles: HRSRC zeigt auf eine kleine dauerhafte Beschreibung (Adresse, Größe) ---------------

fn hrsrc(data: usize, size: u32) -> usize {
    Box::leak(Box::new((data, size))) as *const (usize, u32) as usize
}

unsafe extern "win64" fn FindResourceA(module: usize, name: usize, typ: usize) -> usize {
    find_handle(module, Id::from_a(typ), Id::from_a(name), None)
}
unsafe extern "win64" fn FindResourceW(module: usize, name: usize, typ: usize) -> usize {
    find_handle(module, Id::from_w(typ), Id::from_w(name), None)
}
unsafe extern "win64" fn FindResourceExA(module: usize, typ: usize, name: usize, lang: u16) -> usize {
    find_handle(module, Id::from_a(typ), Id::from_a(name), Some(lang))
}
unsafe extern "win64" fn FindResourceExW(module: usize, typ: usize, name: usize, lang: u16) -> usize {
    find_handle(module, Id::from_w(typ), Id::from_w(name), Some(lang))
}
fn find_handle(module: usize, typ: Id, name: Id, lang: Option<u16>) -> usize {
    match find(module, &typ, &name, lang.filter(|l| *l != 0)) {
        Some((d, s)) => hrsrc(d, s),
        None => {
            teb::set_last_error(1814); // ERROR_RESOURCE_NAME_NOT_FOUND
            0
        }
    }
}
unsafe extern "win64" fn LoadResource(_module: usize, h: usize) -> usize {
    if h == 0 {
        0
    } else {
        (*(h as *const (usize, u32))).0
    }
}
extern "win64" fn LockResource(h: usize) -> usize {
    h
}
unsafe extern "win64" fn SizeofResource(_module: usize, h: usize) -> u32 {
    if h == 0 {
        0
    } else {
        (*(h as *const (usize, u32))).1
    }
}
extern "win64" fn FreeResource(_h: usize) -> i32 {
    0
}

// ---- Zeichenketten (RT_STRING: Blöcke zu 16, je Länge + UTF-16 ohne Null) ------------------------

/// Zeichenkette `id` als UTF-16 (ohne Null), falls vorhanden
pub fn string(module: usize, id: u32) -> Option<Vec<u16>> {
    let (data, size) = find(module, &Id::Num(RT_STRING as u16), &Id::Num((id / 16 + 1) as u16), None)?;
    let mut p = data;
    let end = data + size as usize;
    for k in 0..16 {
        if p + 2 > end {
            return None;
        }
        // SAFETY: innerhalb des Ressourcenblocks
        let len = unsafe { rd16(p) } as usize;
        if k == id % 16 {
            if len == 0 || p + 2 + 2 * len > end {
                return None;
            }
            // SAFETY: Länge geprüft
            return Some((0..len).map(|i| unsafe { rd16(p + 2 + 2 * i) }).collect());
        }
        p += 2 + 2 * len;
    }
    None
}

unsafe extern "win64" fn LoadStringW(module: usize, id: u32, buf: *mut u16, max: i32) -> i32 {
    let Some(s) = string(module, id) else {
        teb::set_last_error(1814);
        if !buf.is_null() && max > 0 {
            *buf = 0;
        }
        return 0;
    };
    if max == 0 {
        // Nur-Lesen-Zeiger auf die Ressource (ohne Null), Rückgabe = Länge
        let (data, _) = find(module, &Id::Num(RT_STRING as u16), &Id::Num((id / 16 + 1) as u16), None).unwrap();
        let mut p = data;
        for _ in 0..id % 16 {
            p += 2 + 2 * rd16(p) as usize;
        }
        *(buf as *mut usize) = p + 2;
        return s.len() as i32;
    }
    let n = s.len().min(max as usize - 1);
    std::ptr::copy_nonoverlapping(s.as_ptr(), buf, n);
    *buf.add(n) = 0;
    n as i32
}
unsafe extern "win64" fn LoadStringA(module: usize, id: u32, buf: *mut u8, max: i32) -> i32 {
    if buf.is_null() || max <= 0 {
        return 0;
    }
    let Some(s) = string(module, id) else {
        teb::set_last_error(1814);
        *buf = 0;
        return 0;
    };
    // ANSI-Codepage ist UTF-8 (KI-PE-003); nicht mitten in einem Zeichen abschneiden
    let t = String::from_utf16_lossy(&s);
    let mut n = t.len().min(max as usize - 1);
    while !t.is_char_boundary(n) {
        n -= 1;
    }
    std::ptr::copy_nonoverlapping(t.as_ptr(), buf, n);
    *buf.add(n) = 0;
    n as i32
}

// ---- Bilder (RT_BITMAP, RT_GROUP_ICON, RT_GROUP_CURSOR) -----------------------------------------

const RT_BITMAP: usize = 2;
const RT_GROUP_CURSOR: usize = 12;
const RT_GROUP_ICON: usize = 14;
const IMAGE_BITMAP: u32 = 0;
const IMAGE_ICON: u32 = 1;
const IMAGE_CURSOR: u32 = 2;
const LR_LOADFROMFILE: u32 = 0x10;

/// Symbole und Zeiger sind (noch) Pseudo-Handles wie bei LoadIcon/LoadCursor: Fenstersymbole
/// zeichnet der Compositor, eigene Mauszeiger der Programme fehlen (KI-PE-013). Wir prüfen
/// aber, dass die Ressource wirklich existiert – sonst Fehler wie unter Windows.
pub(crate) fn image_handle(kind: u32, id: &Id) -> usize {
    let tag = match id {
        Id::Num(n) => *n as usize,
        Id::Name(s) => s.bytes().fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize)) & 0xFFFF,
    };
    (if kind == IMAGE_CURSOR { 0x5000_0000 } else { 0x5100_0000 }) | tag
}

/// Symbol/Zeiger aus einer .ico/.cur-Datei (ICONDIR mit 16-Byte-Einträgen und Dateiversätzen)
fn icon_from_file(bytes: &[u8], kind: u32, cx: i32, cy: i32) -> Option<usize> {
    let n = u16::from_le_bytes([*bytes.get(4)?, *bytes.get(5)?]) as usize;
    // In GRPICONDIR-Form bringen (14-Byte-Einträge, Kennung = Index), dann den besten wählen
    let mut dir = bytes.get(..6)?.to_vec();
    for i in 0..n {
        let e = bytes.get(6 + 16 * i..6 + 16 * i + 16)?;
        dir.extend_from_slice(&e[..12]);
        dir.extend_from_slice(&(i as u16).to_le_bytes());
    }
    let is_icon = kind == IMAGE_ICON;
    let i = super::icons::best_in_group(&dir, cx, cy, true)? as usize;
    let e = &bytes[6 + 16 * i..6 + 16 * i + 16];
    let size = u32::from_le_bytes(e[8..12].try_into().ok()?) as usize;
    let off = u32::from_le_bytes(e[12..16].try_into().ok()?) as usize;
    let data = bytes.get(off..off + size)?;
    if is_icon {
        super::icons::from_resource_bits(data, true)
    } else {
        // .cur: Hotspot steht im Verzeichniseintrag (Planes/BitCount-Felder)
        let mut d = e[4..8].to_vec();
        d.extend_from_slice(data);
        super::icons::from_resource_bits(&d, false)
    }
}

/// Symbol/Zeiger aus den Ressourcen eines Moduls (Gruppe → bester RT_ICON/RT_CURSOR-Eintrag)
unsafe fn icon_from_module(inst: usize, name: &Id, kind: u32, cx: i32, cy: i32) -> Option<usize> {
    let (group_t, item_t) = if kind == IMAGE_CURSOR { (RT_GROUP_CURSOR, 1) } else { (RT_GROUP_ICON, 3) };
    let (addr, size) = find(inst, &Id::Num(group_t as u16), name, None)?;
    let dir = std::slice::from_raw_parts(addr as *const u8, size as usize);
    let id = super::icons::best_in_group(dir, cx, cy, kind != IMAGE_CURSOR)?;
    let (a, s) = find(inst, &Id::Num(item_t), &Id::Num(id), None)?;
    super::icons::from_resource_bits(std::slice::from_raw_parts(a as *const u8, s as usize), kind != IMAGE_CURSOR)
}

unsafe fn load_image(inst: usize, name: Id, path: Option<String>, kind: u32, flags: u32) -> usize {
    load_image_sized(inst, name, path, kind, flags, 0, 0)
}

unsafe fn load_image_sized(inst: usize, name: Id, path: Option<String>, kind: u32, flags: u32, cx: i32, cy: i32) -> usize {
    if flags & LR_LOADFROMFILE != 0 {
        let Some(p) = path.and_then(|p| super::fs::unix(&p)) else { return 0 };
        let Ok(bytes) = std::fs::read(&p) else {
            crate::teb::set_last_error(2);
            return 0;
        };
        return match kind {
            // BITMAPFILEHEADER (14 Bytes) überspringen
            IMAGE_BITMAP if bytes.starts_with(b"BM") && bytes.len() > 14 => super::gdi32::bitmap_from_dib(&bytes[14..]),
            IMAGE_ICON | IMAGE_CURSOR if bytes.len() >= 6 && bytes[..2] == [0, 0] => icon_from_file(&bytes, kind, cx, cy).unwrap_or(0),
            _ => 0,
        };
    }
    if inst == 0 {
        // Systemressourcen (OIC_*, OCR_*, OBM_*)
        return match kind {
            IMAGE_ICON | IMAGE_CURSOR => image_handle(kind, &name),
            IMAGE_BITMAP => match name {
                Id::Num(n) => super::gdi32::system_bitmap(n).unwrap_or_else(|| {
                    eprintln!("nocta-pe: System-Bitmap {n} (OBM_*) wird noch nicht unterstützt");
                    crate::teb::set_last_error(1814);
                    0
                }),
                Id::Name(_) => 0,
            },
            _ => 0,
        };
    }
    let typ = match kind {
        IMAGE_BITMAP => RT_BITMAP,
        IMAGE_ICON => RT_GROUP_ICON,
        IMAGE_CURSOR => RT_GROUP_CURSOR,
        _ => return 0,
    };
    let Some((addr, size)) = find(inst, &Id::Num(typ as u16), &name, None) else {
        crate::teb::set_last_error(1814); // ERROR_RESOURCE_NAME_NOT_FOUND
        return 0;
    };
    if kind == IMAGE_BITMAP {
        super::gdi32::bitmap_from_dib(std::slice::from_raw_parts(addr as *const u8, size as usize))
    } else {
        icon_from_module(inst, &name, kind, cx, cy).unwrap_or_else(|| {
            crate::teb::set_last_error(1813); // ERROR_RESOURCE_TYPE_NOT_FOUND
            0
        })
    }
}
pub(crate) unsafe extern "win64" fn LoadImageW(inst: usize, name: usize, kind: u32, cx: i32, cy: i32, flags: u32) -> usize {
    let path = if flags & LR_LOADFROMFILE != 0 && name >= 0x10000 { super::fs::str_w(name as *const u16) } else { None };
    load_image_sized(inst, Id::from_w(name), path, kind, flags, cx, cy)
}
pub(crate) unsafe extern "win64" fn LoadImageA(inst: usize, name: usize, kind: u32, cx: i32, cy: i32, flags: u32) -> usize {
    let path = if flags & LR_LOADFROMFILE != 0 && name >= 0x10000 { super::fs::str_a(name as *const u8) } else { None };
    load_image_sized(inst, Id::from_a(name), path, kind, flags, cx, cy)
}
/// LoadIcon/LoadCursor: ohne Modul Systemsymbole (Pseudo-Handles), sonst aus den Ressourcen
unsafe extern "win64" fn LoadIconW(inst: usize, name: usize) -> usize {
    if inst == 0 {
        return 0x5100_0000 | (name & 0xFFFF);
    }
    load_image(inst, Id::from_w(name), None, IMAGE_ICON, 0)
}
unsafe extern "win64" fn LoadIconA(inst: usize, name: usize) -> usize {
    if inst == 0 {
        return 0x5100_0000 | (name & 0xFFFF);
    }
    load_image(inst, Id::from_a(name), None, IMAGE_ICON, 0)
}
unsafe extern "win64" fn LoadCursorW(inst: usize, name: usize) -> usize {
    if inst == 0 {
        return 0x5000_0000 | (name & 0xFFFF);
    }
    load_image(inst, Id::from_w(name), None, IMAGE_CURSOR, 0)
}
unsafe extern "win64" fn LoadCursorA(inst: usize, name: usize) -> usize {
    if inst == 0 {
        return 0x5000_0000 | (name & 0xFFFF);
    }
    load_image(inst, Id::from_a(name), None, IMAGE_CURSOR, 0)
}
unsafe extern "win64" fn LoadBitmapW(inst: usize, name: usize) -> usize {
    load_image(inst, Id::from_w(name), None, IMAGE_BITMAP, 0)
}
unsafe extern "win64" fn LoadBitmapA(inst: usize, name: usize) -> usize {
    load_image(inst, Id::from_a(name), None, IMAGE_BITMAP, 0)
}
/// Pseudo-Handles belegen nichts.
extern "win64" fn DestroyIcon(h: usize) -> i32 {
    super::icons::destroy(h) as i32
}
extern "win64" fn DestroyCursor(h: usize) -> i32 {
    super::icons::destroy(h) as i32
}

// ---- Aufzählen (EnumResourceTypes/Names/Languages) --------------------------------------------------

/// Einträge eines Verzeichnisses: (Name oder Nummer, Offset-Wert)
unsafe fn dir_entries(root: usize, dir: usize) -> Vec<(Id, u32)> {
    let n = rd16(dir + 12) as usize + rd16(dir + 14) as usize;
    (0..n)
        .map(|i| {
            let e = dir + 16 + i * 8;
            let (name, off) = (rd32(e), rd32(e + 4));
            let id = if name & 0x8000_0000 != 0 {
                let p = root + (name & 0x7FFF_FFFF) as usize;
                let len = rd16(p) as usize;
                Id::Name(String::from_utf16_lossy(&(0..len).map(|k| rd16(p + 2 + 2 * k)).collect::<Vec<u16>>()))
            } else {
                Id::Num(name as u16)
            };
            (id, off)
        })
        .collect()
}

/// Unterverzeichnis zu `id` (None, wenn es fehlt)
unsafe fn subdir(root: usize, dir: usize, id: &Id) -> Option<usize> {
    let off = lookup(root, dir, Some(id))?;
    (off & 0x8000_0000 != 0).then(|| root + (off & 0x7FFF_FFFF) as usize)
}

/// Id als Argument für den Rückruf: Nummer direkt, Name als Zeichenkette (A oder W) in `keep`
fn id_arg(id: &Id, wide: bool, keep: &mut Vec<Vec<u8>>) -> usize {
    match id {
        Id::Num(n) => *n as usize,
        Id::Name(s) => {
            let mut b: Vec<u8> = if wide { s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect() } else { s.as_bytes().to_vec() };
            b.extend_from_slice(if wide { &[0, 0] } else { &[0] });
            let p = b.as_ptr() as usize;
            keep.push(b);
            p
        }
    }
}

/// Namen/Kennungen aller Ressourcen eines Typs in Dateireihenfolge (wie EnumResourceNames)
pub(crate) fn names(module: usize, typ: &Id) -> Vec<Id> {
    let base = module_base(module);
    // SAFETY: das Image ist geladen; Offsets bleiben innerhalb von .rsrc
    unsafe {
        let Some((root, _)) = rsrc_dir(base) else { return Vec::new() };
        let Some(dir) = subdir(root, root, typ) else { return Vec::new() };
        dir_entries(root, dir).into_iter().map(|(id, _)| id).collect()
    }
}

/// Gemeinsamer Ablauf; `level`: 0 Typen, 1 Namen (von `typ`), 2 Sprachen (von `typ`/`name`)
unsafe fn enum_res(module: usize, typ: Option<Id>, name: Option<Id>, f: usize, lp: usize, wide: bool) -> i32 {
    let base = module_base(module);
    let not_found = |e: u32| {
        teb::set_last_error(e);
        0
    };
    let Some((root, _)) = rsrc_dir(base) else { return not_found(1812) }; // ERROR_RESOURCE_DATA_NOT_FOUND
    let mut keep = Vec::new();
    let (dir, err) = match (&typ, &name) {
        (None, _) => (Some(root), 1813),
        (Some(t), None) => (subdir(root, root, t), 1813),
        (Some(t), Some(n)) => (subdir(root, root, t).and_then(|d| subdir(root, d, n)), 1814),
    };
    let Some(dir) = dir else { return not_found(err) };
    let list = dir_entries(root, dir);
    if list.is_empty() {
        return not_found(if name.is_some() { 1815 } else { err });
    }
    let t_arg = typ.as_ref().map_or(0, |t| id_arg(t, wide, &mut keep));
    let n_arg = name.as_ref().map_or(0, |n| id_arg(n, wide, &mut keep));
    for (id, _) in list {
        let a = id_arg(&id, wide, &mut keep);
        let go = match (&typ, &name) {
            (None, _) => crate::wow::call_app(f, &[module, a, lp]),
            (Some(_), None) => crate::wow::call_app(f, &[module, t_arg, a, lp]),
            (Some(_), Some(_)) => {
                let lang = if let Id::Num(l) = id { l as usize } else { 0 };
                crate::wow::call_app(f, &[module, t_arg, n_arg, lang, lp])
            }
        };
        if go as u32 == 0 {
            break; // Rückruf bricht ab: Windows liefert dann trotzdem TRUE
        }
    }
    1
}
unsafe extern "win64" fn EnumResourceTypesW(m: usize, f: usize, lp: usize) -> i32 {
    enum_res(m, None, None, f, lp, true)
}
unsafe extern "win64" fn EnumResourceTypesA(m: usize, f: usize, lp: usize) -> i32 {
    enum_res(m, None, None, f, lp, false)
}
unsafe extern "win64" fn EnumResourceNamesW(m: usize, t: usize, f: usize, lp: usize) -> i32 {
    enum_res(m, Some(Id::from_w(t)), None, f, lp, true)
}
unsafe extern "win64" fn EnumResourceNamesA(m: usize, t: usize, f: usize, lp: usize) -> i32 {
    enum_res(m, Some(Id::from_a(t)), None, f, lp, false)
}
unsafe extern "win64" fn EnumResourceLanguagesW(m: usize, t: usize, n: usize, f: usize, lp: usize) -> i32 {
    enum_res(m, Some(Id::from_w(t)), Some(Id::from_w(n)), f, lp, true)
}
unsafe extern "win64" fn EnumResourceLanguagesA(m: usize, t: usize, n: usize, f: usize, lp: usize) -> i32 {
    enum_res(m, Some(Id::from_a(t)), Some(Id::from_a(n)), f, lp, false)
}
/// Ex-Fassungen: MUI-Flags und Sprachfilter werden nicht ausgewertet (alle Sprachen der Datei)
unsafe extern "win64" fn EnumResourceLanguagesExW(m: usize, t: usize, n: usize, f: usize, lp: usize, _fl: u32, _lang: u16) -> i32 {
    EnumResourceLanguagesW(m, t, n, f, lp)
}
unsafe extern "win64" fn EnumResourceNamesExW(m: usize, t: usize, f: usize, lp: usize, _fl: u32, _lang: u16) -> i32 {
    EnumResourceNamesW(m, t, f, lp)
}
unsafe extern "win64" fn EnumResourceTypesExW(m: usize, f: usize, lp: usize, _fl: u32, _lang: u16) -> i32 {
    EnumResourceTypesW(m, f, lp)
}

pub fn kernel32_exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        FindResourceA,
        FindResourceW,
        FindResourceExA,
        FindResourceExW,
        LoadResource,
        LockResource,
        SizeofResource,
        FreeResource,
        EnumResourceTypesW,
        EnumResourceTypesA,
        EnumResourceNamesW,
        EnumResourceNamesA,
        EnumResourceLanguagesW,
        EnumResourceLanguagesA,
        EnumResourceLanguagesExW,
        EnumResourceNamesExW,
        EnumResourceTypesExW,
    ]
}
pub fn user32_exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        LoadStringA,
        LoadStringW,
        LoadImageA,
        LoadImageW,
        LoadBitmapA,
        LoadBitmapW,
        DestroyIcon,
        DestroyCursor,
        LoadIconW,
        LoadIconA,
        LoadCursorW,
        LoadCursorA
    ]
}
