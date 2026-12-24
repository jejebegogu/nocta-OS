#![allow(non_snake_case)]
//! rpcrt4.dll: eindeutige Kennungen (UUID). Entfernte Aufrufe (RPC) gibt es nicht.
//!
//! Quelle: Microsoft-Dokumentation „UuidCreate“, „UuidToStringW“, „UuidFromStringW“,
//! „RpcStringFreeW“, „UuidCompare“, „UuidHash“; Aufbau der Kennungen nach RFC 9562.

use super::heap;

const RPC_S_OK: i32 = 0;
const RPC_S_OUT_OF_MEMORY: i32 = 14;
const RPC_S_INVALID_STRING_UUID: i32 = 1705;

/// Zufällige Kennung (Version 4)
pub(super) unsafe extern "win64" fn UuidCreate(out: *mut u8) -> i32 {
    let mut b = [0u8; 16];
    if libc::getrandom(b.as_mut_ptr() as *mut _, b.len(), 0) != b.len() as isize {
        return RPC_S_OUT_OF_MEMORY;
    }
    // Version steht in den oberen vier Bits von Data3 (Little Endian: Byte 7)
    b[7] = b[7] & 0x0F | 0x40;
    b[8] = b[8] & 0x3F | 0x80;
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, 16);
    RPC_S_OK
}

/// Ohne Netzwerkadresse in der Kennung ist auch unter Windows eine zufällige zulässig
unsafe extern "win64" fn UuidCreateSequential(out: *mut u8) -> i32 {
    UuidCreate(out)
}
unsafe extern "win64" fn UuidCreateNil(out: *mut u8) -> i32 {
    std::ptr::write_bytes(out, 0, 16);
    RPC_S_OK
}

unsafe fn uuid(p: *const u8) -> [u8; 16] {
    let mut b = [0u8; 16];
    // NULL steht laut Dokumentation für die Null-Kennung
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(p, b.as_mut_ptr(), 16);
    }
    b
}

fn text(b: &[u8; 16]) -> String {
    let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let (d2, d3) = (u16::from_le_bytes([b[4], b[5]]), u16::from_le_bytes([b[6], b[7]]));
    let tail: String = b[10..].iter().map(|x| format!("{x:02x}")).collect();
    format!("{d1:08x}-{d2:04x}-{d3:04x}-{:02x}{:02x}-{tail}", b[8], b[9])
}

fn parse(s: &str) -> Option<[u8; 16]> {
    let p: Vec<&str> = s.split('-').collect();
    let hex = p.iter().all(|x| x.bytes().all(|c| c.is_ascii_hexdigit()));
    if !hex || p.iter().map(|x| x.len()).ne([8, 4, 4, 4, 12]) {
        return None;
    }
    let mut b = [0u8; 16];
    b[..4].copy_from_slice(&u32::from_str_radix(p[0], 16).ok()?.to_le_bytes());
    b[4..6].copy_from_slice(&u16::from_str_radix(p[1], 16).ok()?.to_le_bytes());
    b[6..8].copy_from_slice(&u16::from_str_radix(p[2], 16).ok()?.to_le_bytes());
    b[8..10].copy_from_slice(&u16::from_str_radix(p[3], 16).ok()?.to_be_bytes());
    b[10..].copy_from_slice(&u64::from_str_radix(p[4], 16).ok()?.to_be_bytes()[2..]);
    Some(b)
}

/// Text in neuem Speicher ablegen; das Programm gibt ihn mit RpcStringFree zurück
unsafe fn give<T: Copy>(units: &[T], out: *mut u8) -> i32 {
    let p = heap::malloc(std::mem::size_of_val(units)) as *mut T;
    if p.is_null() {
        return RPC_S_OUT_OF_MEMORY;
    }
    std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
    crate::wow::put_ptr(out, p as usize);
    RPC_S_OK
}
unsafe extern "win64" fn UuidToStringA(u: *const u8, out: *mut u8) -> i32 {
    let mut s = text(&uuid(u)).into_bytes();
    s.push(0);
    give(&s, out)
}
unsafe extern "win64" fn UuidToStringW(u: *const u8, out: *mut u8) -> i32 {
    let s: Vec<u16> = text(&uuid(u)).encode_utf16().chain([0]).collect();
    give(&s, out)
}
unsafe fn from_string(s: Option<String>, out: *mut u8) -> i32 {
    // NULL ergibt die Null-Kennung
    let b = match s {
        None => [0; 16],
        Some(s) => match parse(&s) {
            Some(b) => b,
            None => return RPC_S_INVALID_STRING_UUID,
        },
    };
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, 16);
    RPC_S_OK
}
unsafe extern "win64" fn UuidFromStringA(s: *const u8, out: *mut u8) -> i32 {
    from_string(super::fs::str_a(s), out)
}
unsafe extern "win64" fn UuidFromStringW(s: *const u16, out: *mut u8) -> i32 {
    from_string(super::fs::str_w(s), out)
}
unsafe extern "win64" fn RpcStringFreeA(s: *mut u8) -> i32 {
    let p = crate::wow::get_ptr(s);
    if p != 0 {
        heap::free(p as *mut _);
        crate::wow::put_ptr(s, 0);
    }
    RPC_S_OK
}
unsafe extern "win64" fn RpcStringFreeW(s: *mut u8) -> i32 {
    RpcStringFreeA(s)
}

/// Reihenfolge nach Feldern, nicht nach Bytes
fn order(b: &[u8; 16]) -> (u32, u16, u16, [u8; 8]) {
    let mut t = [0; 8];
    t.copy_from_slice(&b[8..]);
    (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u16::from_le_bytes([b[4], b[5]]), u16::from_le_bytes([b[6], b[7]]), t)
}
unsafe fn ok(status: *mut i32) {
    if !status.is_null() {
        status.write_unaligned(RPC_S_OK);
    }
}
unsafe extern "win64" fn UuidCompare(a: *const u8, b: *const u8, status: *mut i32) -> i32 {
    ok(status);
    order(&uuid(a)).cmp(&order(&uuid(b))) as i32
}
unsafe extern "win64" fn UuidEqual(a: *const u8, b: *const u8, status: *mut i32) -> i32 {
    ok(status);
    (uuid(a) == uuid(b)) as i32
}
unsafe extern "win64" fn UuidIsNil(a: *const u8, status: *mut i32) -> i32 {
    ok(status);
    (uuid(a) == [0; 16]) as i32
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        UuidCreate,
        UuidCreateSequential,
        UuidCreateNil,
        UuidToStringA,
        UuidToStringW,
        UuidFromStringA,
        UuidFromStringW,
        RpcStringFreeA,
        RpcStringFreeW,
        UuidCompare,
        UuidEqual,
        UuidIsNil,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_hin_und_zurueck() {
        let s = "00112233-4455-6677-8899-aabbccddeeff";
        let b = parse(s).unwrap();
        assert_eq!(b[..4], [0x33, 0x22, 0x11, 0x00]);
        assert_eq!(b[10..], [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        assert_eq!(text(&b), s);
        assert!(parse("0011").is_none());
        let mut n = [0u8; 16];
        // SAFETY: 16 Bytes auf dem Stapel
        unsafe { UuidCreate(n.as_mut_ptr()) };
        assert_eq!(text(&n).as_bytes()[14], b'4');
    }
}
