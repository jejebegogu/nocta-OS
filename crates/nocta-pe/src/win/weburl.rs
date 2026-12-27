#![allow(non_snake_case)]
//! Internetadressen zerlegen, zusammensetzen und säubern, für wininet.dll und winhttp.dll.
//!
//! Quellen: Microsoft-Dokumentation „InternetCrackUrl“, „InternetCreateUrl“, „InternetCanonicalizeUrl“,
//! „InternetCombineUrl“, „WinHttpCrackUrl“, „WinHttpCreateUrl“, „URL_COMPONENTS“; RFC 3986.

use super::http::{clean, Target};
use crate::{teb, wow};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INTERNET_INVALID_URL: u32 = 12005;
const ERROR_INTERNET_UNRECOGNIZED_SCHEME: u32 = 12006;

/// Teile einer Adresse als Bereiche darin
#[derive(Debug, PartialEq, Default, Clone)]
pub(super) struct Parts {
    pub(super) scheme: (usize, usize),
    pub(super) host: (usize, usize),
    pub(super) port: u16,
    pub(super) user: (usize, usize),
    pub(super) password: (usize, usize),
    pub(super) path: (usize, usize),
    /// ab `?` oder `#`
    pub(super) extra: (usize, usize),
}
/// Protokolle mit ihrem üblichen Port und INTERNET_SCHEME
const SCHEMES: [(&str, u16, i32); 6] =
    [("ftp", 21, 1), ("gopher", 70, 2), ("http", 80, 3), ("https", 443, 4), ("file", 0, 5), ("mailto", 0, 7)];

pub(super) fn known(scheme: &str) -> Option<&'static (&'static str, u16, i32)> {
    SCHEMES.iter().find(|s| s.0.eq_ignore_ascii_case(scheme))
}
/// `url` besteht aus einzelnen Einheiten (Byte oder UTF-16); alles Wichtige ist ASCII.
pub(super) fn split(url: &[u16]) -> Result<Parts, u32> {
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
pub(super) trait Unit: Copy {
    const BYTES: usize;
    unsafe fn load(p: *const u8) -> u16;
    unsafe fn store(p: *mut u8, v: u16);
}
#[derive(Clone, Copy)]
pub(super) struct Ansi;
#[derive(Clone, Copy)]
pub(super) struct Wide;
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

/// Stellen der sechs Zeiger in URL_COMPONENTS: Protokoll, Rechner, Name, Passwort, Pfad, Rest. Dahinter steht
/// jeweils die Länge. Nach dem Protokoll folgt seine Nummer, nach dem Rechner der Port, beide im Platz neben der
/// Länge; bei 32 Bit verschieben sie alles dahinter um vier Byte.
fn places(ps: usize) -> [usize; 6] {
    let shift = |k: usize| if ps == 8 { 0 } else { 4 * k };
    std::array::from_fn(|i| ps + i * 2 * ps + shift(i.min(2)))
}
/// URL_COMPONENTS füllen. Je Teil gilt: mit Puffer eine Kopie, ohne Puffer aber mit Länge ungleich null
/// ein Zeiger in die Adresse, sonst nichts.
unsafe fn crack<U: Unit>(url: *const u8, len: u32, flags: u32, out: *mut u8, number: fn(&str) -> i32) -> Result<(), u32> {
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
    let at = places(n);
    let places = [(at[0], p.scheme), (at[1], p.host), (at[2], p.user), (at[3], p.password), (at[4], p.path), (at[5], p.extra)];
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
    (out.add(places[0].0 + n + 4) as *mut i32).write_unaligned(scheme);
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
pub(super) unsafe extern "win64" fn InternetCrackUrlA(url: *const u8, len: u32, flags: u32, out: *mut u8) -> i32 {
    answer(crack::<Ansi>(url, len, flags, out, internet_scheme))
}
pub(super) unsafe extern "win64" fn InternetCrackUrlW(url: *const u8, len: u32, flags: u32, out: *mut u8) -> i32 {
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

/// Text eines Programms: `n` Zeichen, bei `u32::MAX` und 0 bis zur Endnull
///
/// # Safety
/// `p` ist null oder zeigt auf so viele Zeichen.
pub(super) unsafe fn read<U: Unit>(p: *const u8, n: u32) -> String {
    let mut s = Vec::new();
    while !p.is_null() && (matches!(n, 0 | u32::MAX) || s.len() < n as usize) {
        match U::load(p.add(s.len() * U::BYTES)) {
            0 => break,
            c => s.push(c),
        }
    }
    String::from_utf16_lossy(&s)
}
/// Text mit Endnull in den Puffer des Programms. `n` zählt Einheiten zu `unit` Bytes: vorher der Platz, bei
/// Erfolg die Länge ohne, sonst die nötige mit Endnull.
///
/// # Safety
/// `buf` ist null oder fasst `*n` Einheiten, `n` ist beschreibbar.
pub(super) unsafe fn write<U: Unit>(buf: *mut u8, n: *mut u32, s: &str, unit: usize) -> Result<(), u32> {
    if n.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let v: Vec<u16> = s.encode_utf16().collect();
    let count = |k: usize| (k * U::BYTES / unit) as u32;
    if buf.is_null() || n.read_unaligned() < count(v.len() + 1) {
        n.write_unaligned(count(v.len() + 1));
        return Err(ERROR_INSUFFICIENT_BUFFER);
    }
    v.iter().chain(&[0]).enumerate().for_each(|(i, c)| U::store(buf.add(i * U::BYTES), *c));
    n.write_unaligned(count(v.len()));
    Ok(())
}

// ---- Säubern und verbinden ---------------------------------------------------------------------------------

/// Unsichere Zeichen durch %XX ersetzen (UTF-8); schon Ersetztes bleibt
pub(super) fn escape(s: &str) -> String {
    escape_only(s, |c| !c.is_ascii_graphic() || "\"<>\\^`{|}".contains(c))
}
fn escape_only(s: &str, unsafe_char: impl Fn(char) -> bool) -> String {
    let mut out = String::new();
    let mut b = [0u8; 4];
    for c in s.chars() {
        if unsafe_char(c) {
            c.encode_utf8(&mut b).bytes().for_each(|b| out.push_str(&format!("%{b:02X}")));
        } else {
            out.push(c);
        }
    }
    out
}
/// %XX zurück in Zeichen (UTF-8)
pub(super) fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16));
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(c)) => {
                out.push((a * 16 + c) as u8);
                i += 3;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
const ICU_DECODE: u32 = 0x1000_0000;
/// ICU_…: wie InternetCanonicalizeUrl eine Adresse säubert
fn canonical(url: &str, flags: u32) -> String {
    const NO_ENCODE: u32 = 0x2000_0000;
    const NO_META: u32 = 0x0800_0000;
    const SPACES_ONLY: u32 = 0x0400_0000;
    const BROWSER_MODE: u32 = 0x0200_0000;
    const PERCENT: u32 = 0x1000;
    let url = url.trim();
    let v: Vec<u16> = url.encode_utf16().collect();
    let Ok(p) = split(&v) else { return url.to_string() };
    let part = |r: (usize, usize)| String::from_utf16_lossy(&v[r.0..r.1]);
    let (scheme, front) = (part(p.scheme).to_ascii_lowercase(), part((p.scheme.1, p.path.0)));
    let mut path = part(p.path);
    if matches!(&scheme[..], "http" | "https" | "ftp") {
        path = path.replace('\\', "/");
        path = if path.is_empty() { "/".into() } else { path };
        if flags & NO_META == 0 {
            path = clean(&path);
        }
    }
    let mut extra = part(p.extra);
    if flags & ICU_DECODE != 0 {
        path = unescape(&path);
    }
    if flags & NO_ENCODE == 0 {
        let encode = |s: &str| {
            let s = if flags & PERCENT != 0 { s.replace('%', "%25") } else { s.to_string() };
            if flags & SPACES_ONLY != 0 {
                escape_only(&s, |c| c == ' ')
            } else {
                escape(&s)
            }
        };
        path = encode(&path);
        if flags & BROWSER_MODE == 0 {
            extra = encode(&extra);
        }
    }
    format!("{scheme}{front}{path}{extra}")
}
unsafe fn canonicalize<U: Unit>(url: *const u8, buf: *mut u8, n: *mut u32, flags: u32) -> i32 {
    if url.is_null() {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    answer(write::<U>(buf, n, &canonical(&read::<U>(url, u32::MAX), flags), U::BYTES))
}
pub(super) unsafe extern "win64" fn InternetCanonicalizeUrlA(url: *const u8, buf: *mut u8, n: *mut u32, flags: u32) -> i32 {
    canonicalize::<Ansi>(url, buf, n, flags)
}
pub(super) unsafe extern "win64" fn InternetCanonicalizeUrlW(url: *const u8, buf: *mut u8, n: *mut u32, flags: u32) -> i32 {
    canonicalize::<Wide>(url, buf, n, flags)
}
unsafe fn combine<U: Unit>(base: *const u8, link: *const u8, buf: *mut u8, n: *mut u32, flags: u32) -> i32 {
    if base.is_null() || link.is_null() {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    let (base, link) = (read::<U>(base, u32::MAX), read::<U>(link, u32::MAX));
    let absolute = split(&link.encode_utf16().collect::<Vec<_>>()).is_ok();
    // Relativ geht nur unterhalb von HTTP; andere Protokolle kennen wir nicht genau genug
    let (link, mark) = link.split_at(link.find('#').unwrap_or(link.len()));
    let whole = match Target::parse(&base) {
        _ if absolute => format!("{link}{mark}"),
        Some(t) => match t.join(link) {
            Some(t) => t.url() + mark,
            None => return answer(Err(ERROR_INTERNET_INVALID_URL)),
        },
        None => return answer(Err(ERROR_INTERNET_UNRECOGNIZED_SCHEME)),
    };
    answer(write::<U>(buf, n, &canonical(&whole, flags), U::BYTES))
}
pub(super) unsafe extern "win64" fn InternetCombineUrlA(a: *const u8, b: *const u8, buf: *mut u8, n: *mut u32, flags: u32) -> i32 {
    combine::<Ansi>(a, b, buf, n, flags)
}
pub(super) unsafe extern "win64" fn InternetCombineUrlW(a: *const u8, b: *const u8, buf: *mut u8, n: *mut u32, flags: u32) -> i32 {
    combine::<Wide>(a, b, buf, n, flags)
}

// ---- Zusammensetzen ----------------------------------------------------------------------------------------

/// URL_COMPONENTS zu einer Adresse; `name` nennt das Protokoll zu seiner Nummer
unsafe fn create<U: Unit>(
    from: *const u8,
    flags: u32,
    buf: *mut u8,
    n: *mut u32,
    name: fn(i32) -> Option<&'static str>,
) -> Result<(), u32> {
    const ICU_ESCAPE: u32 = 0x8000_0000;
    let ps = wow::ptr_size();
    let size = if ps == 8 { 104 } else { 60 };
    if from.is_null() || (from as *const u32).read_unaligned() as usize != size {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let places = places(ps);
    let part = |i: usize| {
        let p = wow::get_ptr(from.add(places[i])) as *const u8;
        let len = (from.add(places[i] + ps) as *const u32).read_unaligned();
        (!p.is_null()).then(|| read::<U>(p, len))
    };
    let scheme = match part(0) {
        Some(s) => s,
        None => name((from.add(places[0] + ps + 4) as *const i32).read_unaligned()).ok_or(ERROR_INVALID_PARAMETER)?.into(),
    };
    let port = (from.add(places[1] + ps + 4) as *const u16).read_unaligned();
    let mut s = format!("{scheme}:");
    if let Some(host) = part(1) {
        s.push_str("//");
        if let Some(user) = part(2) {
            s.push_str(&user);
            part(3).iter().for_each(|p| s.push_str(&format!(":{p}")));
            s.push('@');
        }
        s.push_str(&host);
        if port != 0 && known(&scheme).is_none_or(|k| k.1 != port) {
            s.push_str(&format!(":{port}"));
        }
    }
    let rest = part(4).unwrap_or_default() + &part(5).unwrap_or_default();
    if part(1).is_some() && !rest.is_empty() && !rest.starts_with(['/', '?', '#']) {
        s.push('/');
    }
    s.push_str(&if flags & ICU_ESCAPE != 0 { escape(&rest) } else { rest });
    write::<U>(buf, n, &s, U::BYTES)
}
pub(super) unsafe extern "win64" fn InternetCreateUrlA(from: *const u8, flags: u32, buf: *mut u8, n: *mut u32) -> i32 {
    answer(create::<Ansi>(from, flags, buf, n, |i| SCHEMES.iter().find(|s| s.2 == i).map(|s| s.0)))
}
pub(super) unsafe extern "win64" fn InternetCreateUrlW(from: *const u8, flags: u32, buf: *mut u8, n: *mut u32) -> i32 {
    answer(create::<Wide>(from, flags, buf, n, |i| SCHEMES.iter().find(|s| s.2 == i).map(|s| s.0)))
}
pub(super) unsafe extern "win64" fn WinHttpCreateUrl(from: *const u8, flags: u32, buf: *mut u8, n: *mut u32) -> i32 {
    answer(create::<Wide>(from, flags, buf, n, |i| [None, Some("http"), Some("https")].get(i as usize).copied().flatten()))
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
        assert_eq!(canonical("HTTP://a/b c/./../d?x y", 0), "http://a/d?x%20y");
        assert_eq!(canonical("http://a", 0x2000_0000), "http://a/");
        assert_eq!(canonical("http://a/%20 b", 0x3000_0000), "http://a/  b");
        assert_eq!((escape("/ä%20"), unescape("%C3%A4%2")), ("/%C3%A4%20".into(), "ä%2".into()));
    }
}
