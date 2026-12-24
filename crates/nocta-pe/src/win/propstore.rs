//! Eigenschaften einer Verknüpfung (IPropertyStore), z. B. die AppUserModelID, mit der ein
//! Installer seinen Starter der Taskleiste zuordnet. In der .lnk-Datei stehen sie als
//! PropertyStoreDataBlock nach [MS-SHLLINK] 2.5.7 im Format von [MS-PROPSTORE].

/// PROPERTYKEY: Format-GUID und Nummer
pub type Key = [u8; 20];

const VT_EMPTY: u16 = 0;
const VT_I4: u16 = 3;
const VT_BSTR: u16 = 8;
const VT_BOOL: u16 = 11;
const VT_UI4: u16 = 19;
const VT_LPWSTR: u16 = 31;
const VT_CLSID: u16 = 72;

const BLOCK: u32 = 0xA000_0009;
const VERSION: u32 = 0x5350_5331; // „1SPS“

#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub key: Key,
    vt: u16,
    /// Text als UTF-16 mit Nullzeichen, sonst der Wert selbst
    data: Vec<u8>,
}

/// Wert aus einem PROPVARIANT lesen; `None`: Typ nicht unterstützt. VT_EMPTY löscht (leerer Wert).
///
/// # Safety
/// `v` zeigt auf ein gültiges PROPVARIANT.
pub unsafe fn read(key: Key, v: *const u8) -> Option<Prop> {
    // Inno Setup übergibt Text als BSTR; gespeichert wird er wie unter Windows als LPWSTR
    let vt = match (v as *const u16).read_unaligned() {
        VT_BSTR => VT_LPWSTR,
        vt => vt,
    };
    let at = v.add(8);
    let bytes = |p: *const u8, n: usize| std::slice::from_raw_parts(p, n).to_vec();
    let data = match vt {
        VT_EMPTY => Vec::new(),
        VT_BOOL => bytes(at, 2),
        VT_I4 | VT_UI4 => bytes(at, 4),
        VT_LPWSTR | VT_CLSID => {
            let p = crate::wow::get_ptr(at) as *const u8;
            if p.is_null() {
                return None;
            }
            bytes(p, if vt == VT_CLSID { 16 } else { 2 * super::wstr_len(p as *const u16) + 2 })
        }
        _ => return None,
    };
    Some(Prop { key, vt, data })
}

/// Wert in ein PROPVARIANT schreiben (`None`: VT_EMPTY); Zeiger gibt der Aufrufer mit
/// PropVariantClear bzw. CoTaskMemFree frei.
///
/// # Safety
/// `v` zeigt auf ein beschreibbares PROPVARIANT.
pub unsafe fn write(p: Option<&Prop>, v: *mut u8) {
    std::ptr::write_bytes(v, 0, 8 + 2 * crate::wow::ptr_size());
    let Some(p) = p else { return };
    (v as *mut u16).write_unaligned(p.vt);
    if matches!(p.vt, VT_LPWSTR | VT_CLSID) {
        let m = super::heap::malloc(p.data.len());
        std::ptr::copy_nonoverlapping(p.data.as_ptr(), m, p.data.len());
        crate::wow::put_ptr(v.add(8), m as usize);
    } else {
        std::ptr::copy_nonoverlapping(p.data.as_ptr(), v.add(8), p.data.len());
    }
}

/// Eigenschaft setzen, ersetzen oder (leer) entfernen
pub fn set(all: &mut Vec<Prop>, p: Prop) {
    all.retain(|q| q.key != p.key);
    if p.vt != VT_EMPTY {
        all.push(p);
    }
}

/// Zusatzblock für die .lnk-Datei (ohne Eigenschaften leer)
pub fn encode(all: &[Prop]) -> Vec<u8> {
    if all.is_empty() {
        return Vec::new();
    }
    let mut stores = Vec::new();
    for p in all {
        // Je Eigenschaft ein Speicher: Größe, Version, Format, Werte, Abschluss
        let mut value = p.key[16..].to_vec();
        value.push(0);
        value.extend((p.vt as u32).to_le_bytes());
        if p.vt == VT_LPWSTR {
            value.extend((p.data.len() as u32 / 2).to_le_bytes());
        }
        value.extend(&p.data);
        value.resize(value.len() + p.data.len().next_multiple_of(4) - p.data.len(), 0);
        let mut store = VERSION.to_le_bytes().to_vec();
        store.extend(&p.key[..16]);
        store.extend((value.len() as u32 + 4).to_le_bytes());
        store.extend(value);
        store.extend(0u32.to_le_bytes());
        stores.extend((store.len() as u32 + 4).to_le_bytes());
        stores.extend(store);
    }
    stores.extend(0u32.to_le_bytes());
    let mut block = (stores.len() as u32 + 8).to_le_bytes().to_vec();
    block.extend(BLOCK.to_le_bytes());
    block.extend(stores);
    block
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Eigenschaften aus den Zusatzblöcken am Ende einer .lnk-Datei; Unbekanntes wird übergangen
pub fn decode(mut d: &[u8]) -> Vec<Prop> {
    let mut out = Vec::new();
    while let Some(size) = u32_at(d, 0).map(|n| n as usize).filter(|n| (4..=d.len()).contains(n)) {
        if u32_at(d, 4) == Some(BLOCK) {
            decode_stores(&d[8..size.max(8)], &mut out);
        }
        d = &d[size..];
    }
    out
}

fn decode_stores(mut d: &[u8], out: &mut Vec<Prop>) {
    while let Some(size) = u32_at(d, 0).map(|n| n as usize).filter(|n| (24..=d.len()).contains(n)) {
        let store = &d[..size];
        d = &d[size..];
        let mut at = 24;
        while let Some(n) = u32_at(store, at).map(|n| n as usize).filter(|n| *n >= 13 && at + n <= store.len()) {
            let v = &store[at + 4..at + n];
            at += n;
            let vt = u16::from_le_bytes([v[5], v[6]]);
            let data = match vt {
                VT_BOOL => v.get(9..11),
                VT_I4 | VT_UI4 => v.get(9..13),
                VT_CLSID => v.get(9..25),
                VT_LPWSTR => u32_at(v, 9).and_then(|n| v.get(13..13usize.checked_add(2 * n as usize)?)),
                _ => None,
            };
            if let Some(data) = data {
                let mut key = [0u8; 20];
                key[..16].copy_from_slice(&store[8..24]);
                key[16..].copy_from_slice(&v[..4]);
                out.push(Prop { key, vt, data: data.to_vec() });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_roundtrip() {
        let text: Vec<u8> = "Firma.Programm\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let all = vec![
            Prop { key: [7; 20], vt: VT_LPWSTR, data: text },
            Prop { key: [8; 20], vt: VT_BOOL, data: vec![0xFF, 0xFF] },
            Prop { key: [9; 20], vt: VT_CLSID, data: vec![3; 16] },
        ];
        let mut d = vec![8, 0, 0, 0, 1, 0, 0, 0xA0]; // fremder Block davor
        d.extend(encode(&all));
        d.extend(0u32.to_le_bytes());
        assert_eq!(decode(&d), all);
        // Abgeschnittene Daten dürfen nur weniger liefern, nie abbrechen
        for n in 0..d.len() {
            assert!(decode(&d[..n]).len() <= 3);
        }
    }

    #[test]
    fn variant_roundtrip() {
        let mut v = [0u8; 24];
        let id: Vec<u16> = "A.B\0".encode_utf16().collect();
        v[0] = VT_LPWSTR as u8;
        v[8..16].copy_from_slice(&(id.as_ptr() as usize).to_le_bytes());
        // SAFETY: vollständiges PROPVARIANT, der Text lebt bis zum Ende des Tests
        let p = unsafe { read([1; 20], v.as_ptr()) }.unwrap();
        let mut all = Vec::new();
        set(&mut all, p.clone());
        set(&mut all, p.clone());
        assert_eq!(all, [p.clone()]);
        let mut w = [0u8; 24];
        // SAFETY: eigener Puffer; der gelieferte Text wird unten freigegeben
        unsafe {
            write(Some(&p), w.as_mut_ptr());
            assert_eq!(read([1; 20], w.as_ptr()), Some(p));
            super::super::heap::free(crate::wow::get_ptr(w.as_ptr().add(8)) as *mut u8);
        }
        set(&mut all, Prop { key: [1; 20], vt: VT_EMPTY, data: vec![] });
        assert!(all.is_empty());
    }
}
