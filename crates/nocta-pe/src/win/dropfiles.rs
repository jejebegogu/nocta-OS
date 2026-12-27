#![allow(non_snake_case)]
//! shell32.dll: Dateilisten beim Ziehen und in der Zwischenablage (HDROP) lesen.
//!
//! Quellen: Microsoft-Dokumentation „DROPFILES“, „DragQueryFileW“, „DragQueryPoint“, „DragFinish“.
//! Ein HDROP ist ein Speicherblock mit Kopf, Dateinamen und einem leeren Namen als Ende.

use super::heap;

/// Kopf: Anfang der Namen (u32), Punkt (2 × i32), außerhalb des Client-Bereichs (i32), UTF-16 (i32)
const HEAD: usize = 20;

/// Alle Namen in UTF-16. Gelesen wird nie über den Block hinaus.
///
/// # Safety
/// `h` ist null oder stammt aus GlobalAlloc.
unsafe fn names(h: usize) -> Option<Vec<Vec<u16>>> {
    if h == 0 || heap::size(h as *const u8) < HEAD {
        return None;
    }
    let b = std::slice::from_raw_parts(h as *const u8, heap::size(h as *const u8));
    let num = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let list = b.get(num(0) as usize..)?;
    let units: Vec<u16> = if num(16) != 0 {
        list.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
    } else {
        String::from_utf8_lossy(list).encode_utf16().collect()
    };
    Some(units.split(|c| *c == 0).take_while(|n| !n.is_empty()).map(<[u16]>::to_vec).collect())
}

/// Nummer 0xFFFFFFFF fragt nach der Anzahl, ein Nullzeiger nach der Länge ohne Nullzeichen
unsafe fn query<T: Copy>(h: usize, index: u32, out: *mut T, size: u32, encode: impl Fn(Vec<u16>) -> Vec<T>, zero: T) -> u32 {
    let Some(names) = names(h) else { return 0 };
    if index == u32::MAX {
        return names.len() as u32;
    }
    let Some(name) = names.into_iter().nth(index as usize) else { return 0 };
    let name = encode(name);
    if out.is_null() {
        return name.len() as u32;
    }
    if size == 0 {
        return 0;
    }
    let n = name.len().min(size as usize - 1);
    std::ptr::copy_nonoverlapping(name.as_ptr(), out, n);
    out.add(n).write_unaligned(zero);
    n as u32
}
unsafe extern "win64" fn DragQueryFileW(h: usize, index: u32, out: *mut u16, size: u32) -> u32 {
    query(h, index, out, size, |n| n, 0)
}
unsafe extern "win64" fn DragQueryFileA(h: usize, index: u32, out: *mut u8, size: u32) -> u32 {
    query(h, index, out, size, |n| String::from_utf16_lossy(&n).into_bytes(), 0)
}
unsafe extern "win64" fn DragQueryPoint(h: usize, out: *mut [i32; 2]) -> i32 {
    if h == 0 || out.is_null() || heap::size(h as *const u8) < HEAD {
        return 0;
    }
    out.write_unaligned(((h + 4) as *const [i32; 2]).read_unaligned());
    (((h + 12) as *const i32).read_unaligned() == 0) as i32
}
unsafe extern "win64" fn DragFinish(h: usize) {
    if h != 0 {
        heap::free(h as *mut u8);
    }
}

/// Merkt den Wunsch am Fenster (WS_EX_ACCEPTFILES). WM_DROPFILES kommt noch nicht, weil Ablegen aus
/// anderen Programmen Nocta-weit noch nicht an Windows-Fenster zugestellt wird (KI-PE-023).
extern "win64" fn DragAcceptFiles(hwnd: usize, accept: i32) {
    super::user32::accept_files(hwnd, accept != 0);
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![DragAcceptFiles, DragQueryFileW, DragQueryFileA, DragQueryPoint, DragFinish]
}
