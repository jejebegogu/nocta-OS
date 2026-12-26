#![allow(non_snake_case)]
//! wininet.dll: Internetadressen zerlegen und Sitzungen. Die Zerlegung benutzt auch winhttp.dll.
//!
//! Quellen: Microsoft-Dokumentation „InternetCrackUrl“, „WinHttpCrackUrl“, „URL_COMPONENTS“,
//! „InternetOpen“, „InternetSetStatusCallback“; RFC 3986 (Aufbau einer Adresse).
//! Abrufe selbst gibt es noch nicht (KI-PE-059): InternetConnect und InternetOpenUrl scheitern.

use crate::{teb, wow};
use std::collections::HashMap;
use std::sync::Mutex;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INTERNET_INVALID_URL: u32 = 12005;
const ERROR_INTERNET_UNRECOGNIZED_SCHEME: u32 = 12006;
const ERROR_INTERNET_CANNOT_CONNECT: u32 = 12029;

// ---- Adressen ------------------------------------------------------------------------------------------

/// Teile einer Adresse als Bereiche darin
#[derive(Debug, PartialEq, Default, Clone)]
struct Parts {
    scheme: (usize, usize),
    host: (usize, usize),
    port: u16,
    user: (usize, usize),
    password: (usize, usize),
    path: (usize, usize),
    /// ab `?` oder `#`
    extra: (usize, usize),
}
/// Protokolle mit ihrem üblichen Port und INTERNET_SCHEME
const SCHEMES: [(&str, u16, i32); 6] =
    [("ftp", 21, 1), ("gopher", 70, 2), ("http", 80, 3), ("https", 443, 4), ("file", 0, 5), ("mailto", 0, 7)];

fn known(scheme: &str) -> Option<&'static (&'static str, u16, i32)> {
    SCHEMES.iter().find(|s| s.0.eq_ignore_ascii_case(scheme))
}
/// `url` besteht aus einzelnen Einheiten (Byte oder UTF-16); alles Wichtige ist ASCII.
fn split(url: &[u16]) -> Result<Parts, u32> {
    let find = |from: usize, to: usize, set: &str| {
        (from..to).find(|i| u8::try_from(url[*i]).is_ok_and(|c| set.as_bytes().contains(&c))).unwrap_or(to)
    };
    let end = url.len();
    let colon = find(0, end, ":/?#");
    if colon == end || url[colon] != b':' as u16 || colon == 0 {
        return Err(ERROR_INTERNET_UNRECOGNIZED_SCHEME);
    }
    let mut p = Parts { scheme: (0, colon), ..Parts::default() };
    let scheme = String::from_utf16_lossy(&url[..colon]);
    p.port = known(&scheme).map_or(0, |s| s.1);
    let mut at = colon + 1;
    if url[at..].starts_with(&[b'/' as u16; 2]) {
        at += 2;
        let stop = find(at, end, "/?#");
        let mut host = at;
        if let Some(i) = (at..stop).rev().find(|i| url[*i] == b'@' as u16) {
            let c = find(at, i, ":");
            p.user = (at, c);
            if c < i {
                p.password = (c + 1, i);
            }
            host = i + 1;
        }
        // IPv6-Adressen stehen in eckigen Klammern
        let from = if host < stop && url[host] == b'[' as u16 { find(host, stop, "]") } else { host };
        let c = find(from, stop, ":");
        p.host = (host, c);
        if c + 1 < stop {
            let port = String::from_utf16_lossy(&url[c + 1..stop]);
            p.port = port.parse().map_err(|_| ERROR_INTERNET_INVALID_URL)?;
        }
        at = stop;
    }
    let extra = find(at, end, "?#");
    p.path = (at, extra);
    p.extra = (extra, end);
    Ok(p)
}
/// ICU_DECODE: %XX durch das Zeichen ersetzen
fn decode(s: &[u16]) -> Vec<u16> {
    let hex = |c: u16| char::from_u32(c as u32).and_then(|c| c.to_digit(16));
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let pair = (s[i] == b'%' as u16).then(|| Some(hex(*s.get(i + 1)?)? * 16 + hex(*s.get(i + 2)?)?)).flatten();
        out.push(pair.map_or(s[i], |v| v as u16));
        i += if pair.is_some() { 3 } else { 1 };
    }
    out
}

/// Zeichen der Adresse in der Breite des Aufrufers
trait Unit: Copy {
    const BYTES: usize;
    unsafe fn load(p: *const u8) -> u16;
    unsafe fn store(p: *mut u8, v: u16);
}
#[derive(Clone, Copy)]
struct Ansi;
#[derive(Clone, Copy)]
struct Wide;
impl Unit for Ansi {
    const BYTES: usize = 1;
    unsafe fn load(p: *const u8) -> u16 {
        *p as u16
    }
    unsafe fn store(p: *mut u8, v: u16) {
        *p = v as u8;
    }
}
impl Unit for Wide {
    const BYTES: usize = 2;
    unsafe fn load(p: *const u8) -> u16 {
        (p as *const u16).read_unaligned()
    }
    unsafe fn store(p: *mut u8, v: u16) {
        (p as *mut u16).write_unaligned(v);
    }
}

/// URL_COMPONENTS füllen. Je Teil gilt: mit Puffer eine Kopie, ohne Puffer aber mit Länge ungleich null
/// ein Zeiger in die Adresse, sonst nichts.
unsafe fn crack<U: Unit>(url: *const u8, len: u32, flags: u32, out: *mut u8, number: fn(&str) -> i32) -> Result<(), u32> {
    const ICU_DECODE: u32 = 0x1000_0000;
    let n = wow::ptr_size();
    // cbSize, sechs Zeiger mit Längen, dazwischen Protokollnummer und Port
    let size = if n == 8 { 104 } else { 60 };
    if url.is_null() || out.is_null() || (out as *const u32).read_unaligned() as usize != size {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let mut text = Vec::new();
    while len == 0 || text.len() < len as usize {
        let c = U::load(url.add(text.len() * U::BYTES));
        if c == 0 {
            break;
        }
        text.push(c);
    }
    let p = split(&text)?;
    let field = |i: usize| n + i * 2 * n; // Zeiger und Länge, bei 64 Bit mit Lücke
                                          // Nach dem Protokoll folgt seine Nummer, nach der Länge des Rechners der Port, beide im Platz
                                          // neben der Länge; bei 32 Bit verschieben sie alles dahinter um vier Byte.
    let shift = |k: usize| if n == 8 { 0 } else { 4 * k };
    let places = [
        (field(0), p.scheme),
        (field(1) + shift(1), p.host),
        (field(2) + shift(2), p.user),
        (field(3) + shift(2), p.password),
        (field(4) + shift(2), p.path),
        (field(5) + shift(2), p.extra),
    ];
    let mut short = false;
    for (at, (from, to)) in places {
        let buf = wow::get_ptr(out.add(at)) as *mut u8;
        let count = out.add(at + n) as *mut u32;
        let room = count.read_unaligned() as usize;
        if !buf.is_null() {
            let s = if flags & ICU_DECODE != 0 { decode(&text[from..to]) } else { text[from..to].to_vec() };
            if room <= s.len() {
                count.write_unaligned(s.len() as u32 + 1);
                short = true;
                continue;
            }
            for (i, c) in s.iter().chain(&[0]).enumerate() {
                U::store(buf.add(i * U::BYTES), *c);
            }
            count.write_unaligned(s.len() as u32);
        } else if room != 0 {
            // Fehlende Teile zeigen auf null, leere Pfade in die Adresse
            wow::put_ptr(out.add(at), if to == 0 { 0 } else { url as usize + from * U::BYTES });
            count.write_unaligned((to - from) as u32);
        }
    }
    let scheme = number(&String::from_utf16_lossy(&text[p.scheme.0..p.scheme.1]));
    (out.add(field(0) + n + 4) as *mut i32).write_unaligned(scheme);
    (out.add(places[1].0 + n + 4) as *mut u16).write_unaligned(p.port);
    if short {
        return Err(ERROR_INSUFFICIENT_BUFFER);
    }
    Ok(())
}
fn answer(r: Result<(), u32>) -> i32 {
    match r {
        Ok(()) => 1,
        Err(e) => {
            teb::set_last_error(e);
            0
        }
    }
}
/// INTERNET_SCHEME_UNKNOWN ist -1.
fn internet_scheme(s: &str) -> i32 {
    known(s).map_or(-1, |s| s.2)
}
unsafe extern "win64" fn InternetCrackUrlA(url: *const u8, len: u32, flags: u32, out: *mut u8) -> i32 {
    answer(crack::<Ansi>(url, len, flags, out, internet_scheme))
}
unsafe extern "win64" fn InternetCrackUrlW(url: *const u8, len: u32, flags: u32, out: *mut u8) -> i32 {
    answer(crack::<Wide>(url, len, flags, out, internet_scheme))
}
/// WinHTTP kennt nur HTTP (1) und HTTPS (2).
pub(super) unsafe extern "win64" fn WinHttpCrackUrl(url: *const u8, len: u32, flags: u32, out: *mut u8) -> i32 {
    let number = |s: &str| if s.eq_ignore_ascii_case("https") { 2 } else { 1 };
    if !url.is_null() {
        let start: Vec<u16> = (0..6).map(|i| Wide::load(url.add(i * 2))).take_while(|c| *c != 0).collect();
        let start = String::from_utf16_lossy(&start).to_ascii_lowercase();
        if !start.starts_with("http:") && !start.starts_with("https:") {
            teb::set_last_error(ERROR_INTERNET_UNRECOGNIZED_SCHEME);
            return 0;
        }
    }
    answer(crack::<Wide>(url, len, flags, out, number))
}

// ---- Sitzungen -----------------------------------------------------------------------------------------

/// Offene Sitzungen und ihre Rückruffunktion
static SESSIONS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
fn sessions<R>(f: impl FnOnce(&mut HashMap<usize, usize>) -> R) -> R {
    f(SESSIONS.lock().unwrap().get_or_insert_with(HashMap::new))
}
fn open() -> usize {
    static NEXT: Mutex<usize> = Mutex::new(0x00CC_0004);
    let mut n = NEXT.lock().unwrap();
    *n += 4;
    sessions(|s| s.insert(*n, 0));
    *n
}
extern "win64" fn InternetOpenA(_agent: usize, _access: u32, _proxy: usize, _bypass: usize, _flags: u32) -> usize {
    open()
}
extern "win64" fn InternetOpenW(_agent: usize, _access: u32, _proxy: usize, _bypass: usize, _flags: u32) -> usize {
    open()
}
extern "win64" fn InternetCloseHandle(h: usize) -> i32 {
    answer(sessions(|s| s.remove(&h)).map(|_| ()).ok_or(ERROR_INVALID_HANDLE))
}
/// Meldungen gibt es nur zu Abrufen; die Funktion wird gemerkt und beim nächsten Mal zurückgegeben.
fn set_callback(h: usize, f: usize) -> usize {
    sessions(|s| s.get_mut(&h).map(|c| std::mem::replace(c, f))).unwrap_or_else(|| {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        usize::MAX // INTERNET_INVALID_STATUS_CALLBACK
    })
}
extern "win64" fn InternetSetStatusCallbackA(h: usize, f: usize) -> usize {
    set_callback(h, f)
}
extern "win64" fn InternetSetStatusCallbackW(h: usize, f: usize) -> usize {
    set_callback(h, f)
}
extern "win64" fn InternetSetStatusCallback(h: usize, f: usize) -> usize {
    set_callback(h, f)
}
/// Noch kein Abruf möglich: ERROR_INTERNET_CANNOT_CONNECT, als wäre der Rechner nicht erreichbar
fn no_connection() -> usize {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| eprintln!("nocta-pe: Abrufe über WinINet gibt es noch nicht (KI-PE-059)"));
    teb::set_last_error(ERROR_INTERNET_CANNOT_CONNECT);
    0
}
extern "win64" fn InternetConnectA(_h: usize, _s: usize, _p: u16, _u: usize, _w: usize, _k: u32, _f: u32, _c: usize) -> usize {
    no_connection()
}
extern "win64" fn InternetConnectW(_h: usize, _s: usize, _p: u16, _u: usize, _w: usize, _k: u32, _f: u32, _c: usize) -> usize {
    no_connection()
}
extern "win64" fn InternetOpenUrlA(_h: usize, _url: usize, _headers: usize, _n: u32, _flags: u32, _context: usize) -> usize {
    no_connection()
}
extern "win64" fn InternetOpenUrlW(_h: usize, _url: usize, _headers: usize, _n: u32, _flags: u32, _context: usize) -> usize {
    no_connection()
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        InternetCrackUrlA,
        InternetCrackUrlW,
        InternetOpenA,
        InternetOpenW,
        InternetCloseHandle,
        InternetSetStatusCallback,
        InternetSetStatusCallbackA,
        InternetSetStatusCallbackW,
        InternetConnectA,
        InternetConnectW,
        InternetOpenUrlA,
        InternetOpenUrlW,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        let u = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let s = "https://me:pw@host.example:8443/a/b?x=1#y";
        let p = split(&u(s)).unwrap();
        let part = |r: (usize, usize)| &s[r.0..r.1];
        let all = [p.scheme, p.user, p.password, p.host, p.path, p.extra].map(part);
        assert_eq!((all, p.port), (["https", "me", "pw", "host.example", "/a/b", "?x=1#y"], 8443));
        let p = split(&u("http://[::1]:81")).unwrap();
        assert_eq!((p.host, p.port, p.path), ((7, 12), 81, (15, 15)));
        assert_eq!(split(&u("http://a")).unwrap().port, 80);
        assert_eq!(split(&u("/nur/ein/pfad")), Err(ERROR_INTERNET_UNRECOGNIZED_SCHEME));
        assert_eq!(split(&u("http://a:9x/")), Err(ERROR_INTERNET_INVALID_URL));
        assert_eq!(decode(&u("a%20b%")), u("a b%"));
    }
}
