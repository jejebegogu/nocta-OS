#![allow(non_snake_case)]
//! crypt32.dll: Umwandlung zwischen Binärdaten und Text (Base64, Hex).
//!
//! Quellen: Microsoft-Dokumentation „CryptStringToBinaryA/W“ und „CryptBinaryToStringA/W“
//! (Formate CRYPT_STRING_*), RFC 4648 (Base64).
//! Umgesetzt: BASE64HEADER, BASE64, BINARY, BASE64REQUESTHEADER, HEX, BASE64_ANY, ANY, HEX_ANY,
//! BASE64X509CRLHEADER, HEXRAW, dazu NOCRLF/NOCR beim Erzeugen. HEXASCII/HEXADDR/HEXASCIIADDR
//! (Hexdump mit Adressen bzw. Zeichenspalte) melden ERROR_INVALID_PARAMETER (KI-PE-037);
//! HEX_ANY liest nur reine Hexpaare. Zertifikate und Schlüsselspeicher gibt es nicht.

use crate::teb;

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_DATA: u32 = 13;
const ERROR_MORE_DATA: u32 = 234;
const ERROR_NOT_SUPPORTED: u32 = 50;

const BASE64HEADER: u32 = 0;
const BASE64: u32 = 1;
const BINARY: u32 = 2;
const BASE64REQUESTHEADER: u32 = 3;
const HEX: u32 = 4;
const BASE64_ANY: u32 = 6;
const ANY: u32 = 7;
const HEX_ANY: u32 = 8;
const BASE64X509CRLHEADER: u32 = 9;
const HEXRAW: u32 = 0xC;
const NOCRLF: u32 = 0x4000_0000;
const NOCR: u32 = 0x8000_0000;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(super) fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Base64 lesen; Leerraum wird übersprungen, '=' beendet. None bei ungültigen Zeichen.
pub(super) fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for ch in s.bytes() {
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Text zwischen „-----BEGIN …-----“ und „-----END …-----“
pub(super) fn strip_header(s: &str) -> Option<&str> {
    let b = s.find("-----BEGIN")?;
    // Ende der Kopfzeile: die nächsten fünf Striche nach „BEGIN …“
    let start = b + 10 + s[b + 10..].find("-----")? + 5;
    let end = s[start..].find("-----END").map_or(s.len(), |k| start + k);
    Some(&s[start..end])
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if digits.len() % 2 != 0 {
        return None;
    }
    digits.chunks(2).map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()).collect()
}

/// Rückgabe: (Daten, tatsächliches Format)
fn decode(s: &str, raw: &[u8], fmt: u32) -> Result<(Vec<u8>, u32), u32> {
    let base64 = |t: &str| b64_decode(t).ok_or(ERROR_INVALID_DATA);
    let header = |t: &str| strip_header(t).ok_or(ERROR_INVALID_DATA).and_then(base64);
    match fmt {
        BASE64HEADER | BASE64REQUESTHEADER | BASE64X509CRLHEADER => header(s).map(|d| (d, fmt)),
        BASE64 => base64(s).map(|d| (d, BASE64)),
        BINARY => Ok((raw.to_vec(), BINARY)),
        HEX | HEXRAW | HEX_ANY => hex_decode(s).map(|d| (d, HEX)).ok_or(ERROR_INVALID_DATA),
        BASE64_ANY => header(s).map(|d| (d, BASE64HEADER)).or_else(|_| base64(s).map(|d| (d, BASE64))),
        ANY => {
            Ok(header(s).map(|d| (d, BASE64HEADER)).or_else(|_| base64(s).map(|d| (d, BASE64))).unwrap_or_else(|_| (raw.to_vec(), BINARY)))
        }
        _ => {
            eprintln!("nocta-pe: CryptStringToBinary: Format {fmt:#x} wird nicht unterstützt (KI-PE-037)");
            Err(ERROR_INVALID_PARAMETER)
        }
    }
}

fn encode(data: &[u8], flags: u32) -> Result<String, u32> {
    let nl = if flags & NOCRLF != 0 {
        ""
    } else if flags & NOCR != 0 {
        "\n"
    } else {
        "\r\n"
    };
    let lines = |s: String, width: usize| -> String {
        if nl.is_empty() {
            return s;
        }
        let mut out = String::new();
        for chunk in s.as_bytes().chunks(width) {
            out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
            out.push_str(nl);
        }
        out
    };
    let header = |kind: &str| format!("-----BEGIN {kind}-----{nl}{}-----END {kind}-----{nl}", lines(b64_encode(data), 64));
    Ok(match flags & 0xFFFF {
        BASE64 => lines(b64_encode(data), 64),
        BASE64HEADER => header("CERTIFICATE"),
        BASE64REQUESTHEADER => header("NEW CERTIFICATE REQUEST"),
        BASE64X509CRLHEADER => header("X509 CRL"),
        HEXRAW => {
            let s: String = data.iter().map(|b| format!("{b:02x}")).collect();
            format!("{s}{nl}")
        }
        HEX => {
            // 16 Byte je Zeile, durch Leerzeichen getrennt
            let mut out = String::new();
            for line in data.chunks(16) {
                let s: Vec<String> = line.iter().map(|b| format!("{b:02x}")).collect();
                out.push_str(&s.join(" "));
                out.push_str(nl);
            }
            out
        }
        f => {
            eprintln!("nocta-pe: CryptBinaryToString: Format {f:#x} wird nicht unterstützt (KI-PE-037)");
            return Err(ERROR_INVALID_PARAMETER);
        }
    })
}

/// Gemeinsamer Teil von CryptStringToBinaryA/W
unsafe fn to_binary(s: String, raw: Vec<u8>, fmt: u32, out: *mut u8, pcb: *mut u32, skip: *mut u32, pflags: *mut u32) -> i32 {
    if pcb.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (data, used) = match decode(&s, &raw, fmt) {
        Ok(v) => v,
        Err(e) => {
            teb::set_last_error(e);
            return 0;
        }
    };
    if !skip.is_null() {
        // Zeichen vor dem eigentlichen Inhalt (nur bei Kopfzeilen von Belang)
        let k =
            if matches!(used, BASE64HEADER | BASE64REQUESTHEADER | BASE64X509CRLHEADER) { s.find("-----BEGIN").unwrap_or(0) } else { 0 };
        *skip = k as u32;
    }
    if !pflags.is_null() {
        *pflags = used;
    }
    if !out.is_null() {
        if (*pcb as usize) < data.len() {
            *pcb = data.len() as u32;
            teb::set_last_error(ERROR_MORE_DATA);
            return 0;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len());
    }
    *pcb = data.len() as u32;
    1
}

unsafe extern "win64" fn CryptStringToBinaryW(
    s: *const u16,
    cch: u32,
    fmt: u32,
    out: *mut u8,
    pcb: *mut u32,
    skip: *mut u32,
    pflags: *mut u32,
) -> i32 {
    if s.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let n = if cch == 0 { super::wstr_len(s) } else { cch as usize };
    let w = std::slice::from_raw_parts(s, n);
    let raw: Vec<u8> = w.iter().flat_map(|c| c.to_le_bytes()).collect();
    to_binary(String::from_utf16_lossy(w), raw, fmt, out, pcb, skip, pflags)
}

unsafe extern "win64" fn CryptStringToBinaryA(
    s: *const u8,
    cch: u32,
    fmt: u32,
    out: *mut u8,
    pcb: *mut u32,
    skip: *mut u32,
    pflags: *mut u32,
) -> i32 {
    if s.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let b = if cch == 0 { super::cstr_bytes(s) } else { std::slice::from_raw_parts(s, cch as usize) };
    to_binary(String::from_utf8_lossy(b).into_owned(), b.to_vec(), fmt, out, pcb, skip, pflags)
}

/// Gemeinsamer Teil von CryptBinaryToStringA/W: `put` schreibt den Text samt NUL
unsafe fn to_string(data: *const u8, cb: u32, flags: u32, has_out: bool, pcch: *mut u32, wide: bool, put: impl FnOnce(&str)) -> i32 {
    if pcch.is_null() || (data.is_null() && cb > 0) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let bytes = if cb == 0 { &[][..] } else { std::slice::from_raw_parts(data, cb as usize) };
    let s = match encode(bytes, flags) {
        Ok(s) => s,
        Err(e) => {
            teb::set_last_error(e);
            return 0;
        }
    };
    let len = if wide { s.encode_utf16().count() } else { s.len() };
    if !has_out {
        *pcch = len as u32 + 1;
        return 1;
    }
    if (*pcch as usize) < len + 1 {
        *pcch = len as u32 + 1;
        teb::set_last_error(ERROR_MORE_DATA);
        return 0;
    }
    put(&s);
    *pcch = len as u32;
    1
}

unsafe extern "win64" fn CryptBinaryToStringW(data: *const u8, cb: u32, flags: u32, out: *mut u16, pcch: *mut u32) -> i32 {
    to_string(data, cb, flags, !out.is_null(), pcch, true, |s| {
        let w: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), out, w.len());
    })
}

unsafe extern "win64" fn CryptBinaryToStringA(data: *const u8, cb: u32, flags: u32, out: *mut u8, pcch: *mut u32) -> i32 {
    to_string(data, cb, flags, !out.is_null(), pcch, false, |s| {
        std::ptr::copy_nonoverlapping(s.as_ptr(), out, s.len());
        *out.add(s.len()) = 0;
    })
}

// ---- CryptProtectMemory -----------------------------------------------------------------------

/// Blockgröße laut Doku (CRYPTPROTECTMEMORY_BLOCK_SIZE)
const PROTECT_BLOCK: u32 = 16;
const SAME_PROCESS: u32 = 0;

/// Prozessweiter Zufallsschlüssel; der Schlüsselstrom ist SHA-256(Schlüssel ‖ Blockzähler).
/// Deterministisch je Prozess (gleicher Klartext → gleicher Geheimtext), wie das Original nur
/// innerhalb dieses Prozesses umkehrbar. CROSS_PROCESS/SAME_LOGON gibt es nicht (KI-PE-037).
static PROTECT_KEY: std::sync::OnceLock<Option<[u8; 32]>> = std::sync::OnceLock::new();

fn protect_xor(data: &mut [u8]) -> bool {
    use sha2::{Digest, Sha256};
    let Some(key) = PROTECT_KEY.get_or_init(|| {
        let mut k = [0u8; 32];
        super::capi::random(&mut k).then_some(k)
    }) else {
        return false;
    };
    for (i, chunk) in data.chunks_mut(32).enumerate() {
        let mut h = Sha256::new();
        h.update(key);
        h.update((i as u64).to_le_bytes());
        let ks = h.finalize();
        for (b, k) in chunk.iter_mut().zip(ks.iter()) {
            *b ^= k;
        }
    }
    true
}

unsafe fn protect_mem(p: *mut u8, cb: u32, flags: u32) -> i32 {
    if flags != SAME_PROCESS {
        teb::set_last_error(ERROR_NOT_SUPPORTED);
        return 0;
    }
    if p.is_null() || cb % PROTECT_BLOCK != 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: Puffer laut Aufrufer cb Bytes groß.
    if protect_xor(std::slice::from_raw_parts_mut(p, cb as usize)) {
        1
    } else {
        teb::set_last_error(ERROR_INVALID_DATA);
        0
    }
}

unsafe extern "win64" fn CryptProtectMemory(p: *mut u8, cb: u32, flags: u32) -> i32 {
    protect_mem(p, cb, flags)
}

unsafe extern "win64" fn CryptUnprotectMemory(p: *mut u8, cb: u32, flags: u32) -> i32 {
    protect_mem(p, cb, flags)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![CryptStringToBinaryW, CryptStringToBinaryA, CryptBinaryToStringW, CryptBinaryToStringA, CryptProtectMemory, CryptUnprotectMemory]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_und_hex() {
        assert_eq!(b64_encode(b"Nocta"), "Tm9jdGE=");
        assert_eq!(b64_decode("Tm9j\r\ndGE=").unwrap(), b"Nocta");
        assert!(b64_decode("Tm9j*").is_none());
        let pem = "-----BEGIN CERTIFICATE-----\r\nTm9jdGE=\r\n-----END CERTIFICATE-----\r\n";
        assert_eq!(decode(pem, pem.as_bytes(), ANY).unwrap(), (b"Nocta".to_vec(), BASE64HEADER));
        assert_eq!(decode("4e 6f", b"", HEX).unwrap().0, b"No");
        assert_eq!(encode(b"No", HEXRAW | NOCRLF).unwrap(), "4e6f");
        assert_eq!(encode(b"Nocta", BASE64).unwrap(), "Tm9jdGE=\r\n");
        assert_eq!(decode("", b"", BASE64).unwrap().0, b"");
        let mut m = *b"geheimes Passwort 0123456789abcd";
        // SAFETY: Puffer auf dem Stack, 32 Bytes.
        unsafe {
            assert_eq!(CryptProtectMemory(m.as_mut_ptr(), 32, 0), 1);
            assert_ne!(&m, b"geheimes Passwort 0123456789abcd");
            assert_eq!(CryptUnprotectMemory(m.as_mut_ptr(), 32, 0), 1);
            assert_eq!(CryptProtectMemory(m.as_mut_ptr(), 15, 0), 0);
        }
        assert_eq!(&m, b"geheimes Passwort 0123456789abcd");
    }
}
