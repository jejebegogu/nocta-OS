#![allow(non_snake_case)]
//! Ressourcen in EXE/DLL-Dateien ändern: BeginUpdateResource, UpdateResource, EndUpdateResource
//! (A/W). Nach der PE/COFF-Spezifikation (Abschnitt „The .rsrc Section“) und der Microsoft-Doku.
//!
//! Der Ressourcenbaum wird gelesen, geändert und als neuer Abschnitt geschrieben: Ist der alte
//! Ressourcenabschnitt der letzte, wird er ersetzt, sonst wird ein neuer angehängt (der alte
//! bleibt als ungenutzte Daten stehen). Daten hinter dem letzten Abschnitt (Overlay) bleiben
//! erhalten. Die PE-Prüfsumme wird neu berechnet.

use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    /// Namen stehen vor Nummern (Reihenfolge der Spezifikation); Windows speichert sie groß
    Name(Vec<u16>),
    Id(u16),
}

/// Typ → Name → Sprache → (Daten, Codepage)
pub(crate) type Tree = BTreeMap<Key, BTreeMap<Key, BTreeMap<u16, (Vec<u8>, u32)>>>;

struct Pe {
    opt: usize,
    plus: bool,
    nsect: usize,
    sect: usize,
}

fn rd16(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn rd32(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}
fn wr32(d: &mut [u8], o: usize, v: u32) {
    d[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn align(v: usize, a: usize) -> usize {
    v.div_ceil(a.max(1)) * a.max(1)
}

fn headers(d: &[u8]) -> Option<Pe> {
    if d.get(..2)? != b"MZ" {
        return None;
    }
    let pe = rd32(d, 0x3C)? as usize;
    if d.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let nsect = rd16(d, pe + 6)? as usize;
    let opt_size = rd16(d, pe + 20)? as usize;
    let opt = pe + 24;
    let plus = match rd16(d, opt)? {
        0x10B => false,
        0x20B => true,
        _ => return None,
    };
    Some(Pe { opt, plus, nsect, sect: opt + opt_size })
}
impl Pe {
    fn dir(&self, i: usize) -> usize {
        self.opt + if self.plus { 112 } else { 96 } + i * 8
    }
    /// (virtuelle Adresse, virtuelle Größe, Datei-Offset, Dateigröße) eines Abschnitts
    fn section(&self, d: &[u8], i: usize) -> Option<(u32, u32, u32, u32)> {
        let s = self.sect + i * 40;
        Some((rd32(d, s + 12)?, rd32(d, s + 8)?, rd32(d, s + 20)?, rd32(d, s + 16)?))
    }
    fn rva_to_off(&self, d: &[u8], rva: u32) -> Option<usize> {
        for i in 0..self.nsect {
            let (va, vs, off, raw) = self.section(d, i)?;
            if rva >= va && rva < va + vs.max(raw) {
                return Some((off + (rva - va)) as usize);
            }
        }
        None
    }
}

/// Ressourcenbaum einer PE-Datei lesen (leer, wenn sie keine Ressourcen hat)
pub(crate) fn read_tree(d: &[u8]) -> Option<Tree> {
    let pe = headers(d)?;
    let (rva, size) = (rd32(d, pe.dir(2))?, rd32(d, pe.dir(2) + 4)?);
    let mut tree = Tree::new();
    if rva == 0 || size == 0 {
        return Some(tree);
    }
    let base = pe.rva_to_off(d, rva)?;
    let key = |raw: u32| -> Option<Key> {
        if raw & 0x8000_0000 != 0 {
            let o = base + (raw & 0x7FFF_FFFF) as usize;
            let n = rd16(d, o)? as usize;
            Some(Key::Name((0..n).map(|i| rd16(d, o + 2 + 2 * i)).collect::<Option<_>>()?))
        } else {
            Some(Key::Id(raw as u16))
        }
    };
    let entries = |dir: usize| -> Option<Vec<(u32, u32)>> {
        let n = rd16(d, dir + 12)? as usize + rd16(d, dir + 14)? as usize;
        (0..n.min(4096)).map(|i| Some((rd32(d, dir + 16 + 8 * i)?, rd32(d, dir + 20 + 8 * i)?))).collect()
    };
    for (tk, toff) in entries(base)? {
        if toff & 0x8000_0000 == 0 {
            continue;
        }
        let names = tree.entry(key(tk)?).or_default();
        for (nk, noff) in entries(base + (toff & 0x7FFF_FFFF) as usize)? {
            if noff & 0x8000_0000 == 0 {
                continue;
            }
            let langs = names.entry(key(nk)?).or_default();
            for (lk, loff) in entries(base + (noff & 0x7FFF_FFFF) as usize)? {
                if loff & 0x8000_0000 != 0 {
                    continue;
                }
                let e = base + loff as usize;
                let (drva, dsize, cp) = (rd32(d, e)?, rd32(d, e + 4)? as usize, rd32(d, e + 8)?);
                let o = pe.rva_to_off(d, drva)?;
                langs.insert(lk as u16, (d.get(o..o + dsize)?.to_vec(), cp));
            }
        }
    }
    Some(tree)
}

/// Ressourcenabschnitt für die virtuelle Adresse `rva` erzeugen
pub(crate) fn build(tree: &Tree, rva: u32) -> Vec<u8> {
    let dir_size = |n: usize| 16 + 8 * n;
    // 1. Größen der Verzeichnisse (Wurzel, Typen, Namen), der Dateneinträge und der Namen
    let mut dirs_len = dir_size(tree.len());
    let mut n_data = 0;
    let mut strings: Vec<&Vec<u16>> = Vec::new();
    for (tk, names) in tree {
        dirs_len += dir_size(names.len());
        if let Key::Name(s) = tk {
            strings.push(s);
        }
        for (nk, langs) in names {
            dirs_len += dir_size(langs.len());
            n_data += langs.len();
            if let Key::Name(s) = nk {
                strings.push(s);
            }
        }
    }
    let data_entries_at = dirs_len;
    let strings_at = data_entries_at + 16 * n_data;
    let strings_len: usize = strings.iter().map(|s| 2 + 2 * s.len()).sum();
    let mut out = vec![0u8; align(strings_at + strings_len, 8)];
    let mut blob_pos = out.len();
    // 2. schreiben
    let mut next_dir = dir_size(tree.len());
    let mut next_data = data_entries_at;
    let mut next_str = strings_at;
    let put_dir = |out: &mut Vec<u8>, at: usize, named: usize, ids: usize| {
        out[at + 12..at + 14].copy_from_slice(&(named as u16).to_le_bytes());
        out[at + 14..at + 16].copy_from_slice(&(ids as u16).to_le_bytes());
    };
    let mut name_field = |out: &mut Vec<u8>, k: &Key| -> u32 {
        match k {
            Key::Id(i) => *i as u32,
            Key::Name(s) => {
                let at = next_str;
                out[at..at + 2].copy_from_slice(&(s.len() as u16).to_le_bytes());
                for (i, c) in s.iter().enumerate() {
                    out[at + 2 + 2 * i..at + 4 + 2 * i].copy_from_slice(&c.to_le_bytes());
                }
                next_str += 2 + 2 * s.len();
                0x8000_0000 | at as u32
            }
        }
    };
    let count = |keys: &mut dyn Iterator<Item = &Key>| {
        keys.fold((0, 0), |(n, i), k| if matches!(k, Key::Name(_)) { (n + 1, i) } else { (n, i + 1) })
    };
    let (tn, ti) = count(&mut tree.keys());
    put_dir(&mut out, 0, tn, ti);
    for (t, (tk, names)) in tree.iter().enumerate() {
        let tdir = next_dir;
        next_dir += dir_size(names.len());
        let f = name_field(&mut out, tk);
        wr32(&mut out, 16 + 8 * t, f);
        wr32(&mut out, 20 + 8 * t, 0x8000_0000 | tdir as u32);
        let (nn, ni) = count(&mut names.keys());
        put_dir(&mut out, tdir, nn, ni);
        for (n, (nk, langs)) in names.iter().enumerate() {
            let ndir = next_dir;
            next_dir += dir_size(langs.len());
            let f = name_field(&mut out, nk);
            wr32(&mut out, tdir + 16 + 8 * n, f);
            wr32(&mut out, tdir + 20 + 8 * n, 0x8000_0000 | ndir as u32);
            put_dir(&mut out, ndir, 0, langs.len());
            for (l, (lang, (data, cp))) in langs.iter().enumerate() {
                let e = next_data;
                next_data += 16;
                wr32(&mut out, ndir + 16 + 8 * l, *lang as u32);
                wr32(&mut out, ndir + 20 + 8 * l, e as u32);
                // Daten hinten anhängen, auf 8 Byte ausgerichtet
                let at = blob_pos;
                out.resize(align(at + data.len(), 8), 0);
                out[at..at + data.len()].copy_from_slice(data);
                blob_pos = out.len();
                wr32(&mut out, e, rva + at as u32);
                wr32(&mut out, e + 4, data.len() as u32);
                wr32(&mut out, e + 8, *cp);
            }
        }
    }
    out
}

/// PE-Prüfsumme (wie CheckSumMappedFile): 16-Bit-Summe mit Übertrag ohne das Prüfsummenfeld,
/// plus Dateilänge
fn checksum(d: &[u8], field: usize) -> u32 {
    let mut sum: u64 = 0;
    let mut i = 0;
    while i < d.len() {
        if i == field {
            i += 4;
            continue;
        }
        let w = d[i] as u64 | (*d.get(i + 1).unwrap_or(&0) as u64) << 8;
        sum += w;
        sum = (sum & 0xFFFF) + (sum >> 16);
        i += 2;
    }
    sum = (sum & 0xFFFF) + (sum >> 16);
    (sum as u32).wrapping_add(d.len() as u32)
}

/// Datei mit neuem Ressourcenbaum zusammensetzen
pub(crate) fn rewrite(d: &[u8], tree: &Tree) -> Result<Vec<u8>, String> {
    let pe = headers(d).ok_or("keine gültige PE-Datei")?;
    let falign = rd32(d, pe.opt + 36).unwrap_or(512) as usize;
    let salign = rd32(d, pe.opt + 32).unwrap_or(4096) as usize;
    let res_rva = rd32(d, pe.dir(2)).unwrap_or(0);
    let secs: Vec<(u32, u32, u32, u32)> = (0..pe.nsect).filter_map(|i| pe.section(d, i)).collect();
    let last = secs.iter().enumerate().max_by_key(|(_, s)| s.0).map(|(i, _)| i).ok_or("keine Abschnitte")?;
    let file_end = secs.iter().map(|s| (s.2 + s.3) as usize).max().unwrap_or(d.len());
    let overlay = d.get(file_end..).unwrap_or(&[]).to_vec();
    let res_sec = secs.iter().position(|s| res_rva != 0 && res_rva >= s.0 && res_rva < s.0 + s.1.max(s.3));
    let mut out;
    let idx;
    let (va, raw_off);
    if res_sec == Some(last) && (secs[last].2 + secs[last].3) as usize == file_end {
        // Letzter Abschnitt: ersetzen
        idx = last;
        va = secs[last].0;
        raw_off = secs[last].2 as usize;
        out = d[..raw_off].to_vec();
    } else {
        // Neuen Abschnitt anhängen: Platz im Kopf für einen weiteren Eintrag nötig
        let table_end = pe.sect + 40 * (pe.nsect + 1);
        let first_raw = secs.iter().filter(|s| s.3 > 0).map(|s| s.2 as usize).min().unwrap_or(d.len());
        if table_end > first_raw || table_end > rd32(d, pe.opt + 60).unwrap_or(0) as usize {
            return Err("kein Platz für einen weiteren Abschnittseintrag im PE-Kopf".into());
        }
        idx = pe.nsect;
        va = align((secs[last].0 + secs[last].1.max(secs[last].3)) as usize, salign) as u32;
        raw_off = align(file_end, falign);
        out = d[..file_end].to_vec();
        out.resize(raw_off, 0);
        let s = pe.sect + 40 * idx;
        out[s..s + 40].fill(0);
        out[s..s + 8].copy_from_slice(b".rsrc\0\0\0");
        wr32(&mut out, s + 36, 0x4000_0040); // INITIALIZED_DATA | MEM_READ
        let n = (pe.nsect + 1) as u16;
        let coff = pe.opt - 20;
        out[coff + 2..coff + 4].copy_from_slice(&n.to_le_bytes());
    }
    let sec = build(tree, va);
    let raw_size = align(sec.len(), falign);
    out.extend_from_slice(&sec);
    out.resize(raw_off + raw_size, 0);
    let s = pe.sect + 40 * idx;
    wr32(&mut out, s + 8, sec.len() as u32);
    wr32(&mut out, s + 12, va);
    wr32(&mut out, s + 16, raw_size as u32);
    wr32(&mut out, s + 20, raw_off as u32);
    // Datenverzeichnis, Bildgröße, Prüfsumme
    wr32(&mut out, pe.dir(2), if tree.is_empty() { 0 } else { va });
    wr32(&mut out, pe.dir(2) + 4, if tree.is_empty() { 0 } else { sec.len() as u32 });
    let image_end = (0..pe.nsect.max(idx + 1))
        .filter_map(|i| {
            let b = pe.sect + 40 * i;
            Some(rd32(&out, b + 12)? as usize + rd32(&out, b + 8)?.max(rd32(&out, b + 16)?) as usize)
        })
        .max()
        .unwrap_or(0);
    wr32(&mut out, pe.opt + 56, align(image_end, salign) as u32);
    out.extend_from_slice(&overlay);
    let field = pe.opt + 64;
    wr32(&mut out, field, 0);
    let c = checksum(&out, field);
    wr32(&mut out, field, c);
    Ok(out)
}

// ---- API ------------------------------------------------------------------------------------------

struct Update {
    path: std::path::PathBuf,
    tree: Tree,
}
static UPDATES: Mutex<Vec<(usize, Update)>> = Mutex::new(Vec::new());
static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x7E00_0000);

fn begin(name: Option<String>, delete: bool) -> usize {
    let Some(path) = name.and_then(|n| super::fs::unix(&n)) else {
        crate::teb::set_last_error(2);
        return 0;
    };
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => {
            crate::teb::set_last_error(super::fs::errno_to_win(e.raw_os_error().unwrap_or(2), Some(&path)));
            return 0;
        }
    };
    let tree = if delete { Some(Tree::new()) } else { read_tree(&data) };
    let Some(tree) = tree else {
        eprintln!("nocta-pe: BeginUpdateResource: {} ist keine lesbare PE-Datei", path.display());
        crate::teb::set_last_error(193); // ERROR_BAD_EXE_FORMAT
        return 0;
    };
    if headers(&data).is_none() {
        crate::teb::set_last_error(193);
        return 0;
    }
    let h = NEXT.fetch_add(4, std::sync::atomic::Ordering::Relaxed);
    UPDATES.lock().unwrap().push((h, Update { path, tree }));
    h
}

/// Typ/Name: MAKEINTRESOURCE (< 0x10000) oder Zeichenkette (groß geschrieben wie unter Windows)
unsafe fn key(p: usize, wide: bool) -> Option<Key> {
    if p < 0x10000 {
        return Some(Key::Id(p as u16));
    }
    let s = if wide { super::fs::str_w(p as *const u16)? } else { super::fs::str_a(p as *const u8)? };
    if let Some(n) = s.strip_prefix('#').and_then(|n| n.parse::<u16>().ok()) {
        return Some(Key::Id(n));
    }
    Some(Key::Name(s.to_uppercase().encode_utf16().collect()))
}

unsafe fn update(h: usize, typ: usize, name: usize, lang: u16, data: *const u8, size: u32, wide: bool) -> i32 {
    let (Some(t), Some(n)) = (key(typ, wide), key(name, wide)) else {
        crate::teb::set_last_error(87);
        return 0;
    };
    let mut u = UPDATES.lock().unwrap();
    let Some((_, up)) = u.iter_mut().find(|e| e.0 == h) else {
        crate::teb::set_last_error(6);
        return 0;
    };
    if data.is_null() && size == 0 {
        // Löschen
        if let Some(names) = up.tree.get_mut(&t) {
            if let Some(langs) = names.get_mut(&n) {
                langs.remove(&lang);
                if langs.is_empty() {
                    names.remove(&n);
                }
            }
            if names.is_empty() {
                up.tree.remove(&t);
            }
        }
        return 1;
    }
    if data.is_null() {
        crate::teb::set_last_error(87);
        return 0;
    }
    let bytes = std::slice::from_raw_parts(data, size as usize).to_vec();
    up.tree.entry(t).or_default().entry(n).or_default().insert(lang, (bytes, 0));
    1
}

unsafe extern "win64" fn BeginUpdateResourceW(name: *const u16, delete: i32) -> usize {
    begin(super::fs::str_w(name), delete != 0)
}
unsafe extern "win64" fn BeginUpdateResourceA(name: *const u8, delete: i32) -> usize {
    begin(super::fs::str_a(name), delete != 0)
}
unsafe extern "win64" fn UpdateResourceW(h: usize, typ: usize, name: usize, lang: u16, data: *const u8, size: u32) -> i32 {
    update(h, typ, name, lang, data, size, true)
}
unsafe extern "win64" fn UpdateResourceA(h: usize, typ: usize, name: usize, lang: u16, data: *const u8, size: u32) -> i32 {
    update(h, typ, name, lang, data, size, false)
}
extern "win64" fn EndUpdateResourceW(h: usize, discard: i32) -> i32 {
    let up = {
        let mut u = UPDATES.lock().unwrap();
        match u.iter().position(|e| e.0 == h) {
            Some(i) => u.remove(i).1,
            None => {
                crate::teb::set_last_error(6);
                return 0;
            }
        }
    };
    if discard != 0 {
        return 1;
    }
    let r = std::fs::read(&up.path).map_err(|e| e.to_string()).and_then(|d| rewrite(&d, &up.tree)).and_then(|out| {
        // Erst vollständig daneben schreiben, dann ersetzen
        let tmp = up.path.with_extension("nocta-res.tmp");
        std::fs::write(&tmp, &out).and_then(|_| std::fs::rename(&tmp, &up.path)).map_err(|e| e.to_string())
    });
    match r {
        Ok(()) => 1,
        Err(e) => {
            eprintln!("nocta-pe: EndUpdateResource({}): {e}", up.path.display());
            crate::teb::set_last_error(110); // ERROR_OPEN_FAILED
            0
        }
    }
}
extern "win64" fn EndUpdateResourceA(h: usize, discard: i32) -> i32 {
    EndUpdateResourceW(h, discard)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![BeginUpdateResourceW, BeginUpdateResourceA, UpdateResourceW, UpdateResourceA, EndUpdateResourceW, EndUpdateResourceA]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baum_hin_und_zurueck() {
        let mut t = Tree::new();
        t.entry(Key::Id(3)).or_default().entry(Key::Id(1)).or_default().insert(1033, (vec![1, 2, 3], 0));
        t.entry(Key::Name("MEIN".encode_utf16().collect()))
            .or_default()
            .entry(Key::Name("X".encode_utf16().collect()))
            .or_default()
            .insert(0, (vec![9; 20], 0));
        let sec = build(&t, 0x5000);
        // Minimale PE32-Datei mit dem Abschnitt bei 0x400 bauen und zurücklesen
        let mut f = vec![0u8; 0x400];
        f[0..2].copy_from_slice(b"MZ");
        wr32(&mut f, 0x3C, 0x80);
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        f[0x86] = 1; // eine Sektion
        f[0x94] = 0xE0; // SizeOfOptionalHeader
        let opt = 0x98;
        f[opt..opt + 2].copy_from_slice(&0x10Bu16.to_le_bytes());
        wr32(&mut f, opt + 32, 0x1000);
        wr32(&mut f, opt + 36, 0x200);
        wr32(&mut f, opt + 60, 0x400);
        wr32(&mut f, opt + 96 + 16, 0x5000);
        wr32(&mut f, opt + 96 + 20, sec.len() as u32);
        let s = opt + 0xE0;
        wr32(&mut f, s + 8, sec.len() as u32);
        wr32(&mut f, s + 12, 0x5000);
        wr32(&mut f, s + 16, align(sec.len(), 0x200) as u32);
        wr32(&mut f, s + 20, 0x400);
        f.extend_from_slice(&sec);
        f.resize(0x400 + align(sec.len(), 0x200), 0);
        f.extend_from_slice(b"OVERLAY");
        assert_eq!(read_tree(&f).unwrap(), t);
        // Ändern und neu schreiben: Overlay bleibt, Baum stimmt
        let mut t2 = t.clone();
        t2.entry(Key::Id(14)).or_default().entry(Key::Id(2)).or_default().insert(0, (vec![7; 5000], 0));
        let g = rewrite(&f, &t2).unwrap();
        assert_eq!(read_tree(&g).unwrap(), t2);
        assert!(g.ends_with(b"OVERLAY"));
        assert_ne!(rd32(&g, opt + 64), Some(0));
    }
}
