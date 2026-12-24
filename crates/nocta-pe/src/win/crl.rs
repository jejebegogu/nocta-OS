//! Sperrlisten (CRL): Adressen aus dem Zertifikat lesen, Liste holen und aufheben.
//!
//! Quellen: RFC 5280, Abschnitte 4.2.1.13 („CRL Distribution Points“) und 5; RFC 9110 (HTTP).
//! Sperrlisten kommen über unverschlüsseltes HTTP, denn sie sind selbst unterschrieben. Ob eine
//! Liste echt, zuständig und noch gültig ist, entscheidet rustls-webpki in `certchain.rs`; hier
//! werden nur Bytes besorgt. Was sich nicht holen lässt, fehlt eben, und die Kette gilt dann als
//! „Sperrung unbekannt“.

use super::certstore::tlv;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

/// Große Zertifizierungsstellen teilen ihre Listen auf; mehr ist kein ehrlicher Bedarf
const MAX_SIZE: u64 = 32 << 20;
/// So lange darf das Holen einer Liste insgesamt dauern
const TIME: Duration = Duration::from_secs(10);
/// So alt darf eine aufgehobene Liste sein, bevor nach einer neuen gefragt wird
const FRESH: Duration = Duration::from_secs(6 * 3600);

/// http-Adressen der Sperrlisten eines Zertifikats
pub(super) fn urls(cert: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(points) = extension(cert, &[0x55, 0x1D, 0x1F]) {
        collect_uris(points, 0, &mut out);
    }
    out
}

/// Inhalt einer Erweiterung (id: DER-Bytes der OID ohne Kopf)
fn extension<'a>(cert: &'a [u8], id: &[u8]) -> Option<&'a [u8]> {
    let mut rest = tlv(tlv(cert)?.1)?.1; // tbsCertificate
    let list = loop {
        let (tag, body, _, r) = tlv(rest)?;
        if tag == 0xA3 {
            break body;
        }
        rest = r;
    };
    let mut rest = tlv(list)?.1;
    while let Some((_, ext, _, r)) = tlv(rest) {
        let (_, oid, _, mut value) = tlv(ext)?;
        if oid == id {
            if value.first() == Some(&1) {
                value = tlv(value)?.3; // critical
            }
            return Some(tlv(value)?.1);
        }
        rest = r;
    }
    None
}

/// GeneralName [6] uniformResourceIdentifier in verschachtelten Elementen
fn collect_uris(mut b: &[u8], depth: u32, out: &mut Vec<String>) {
    while let Some((tag, body, _, rest)) = tlv(b) {
        if tag == 0x86 {
            if let Ok(s) = std::str::from_utf8(body) {
                if s.starts_with("http://") && out.len() < 4 {
                    out.push(s.to_string());
                }
            }
        } else if tag & 0x20 != 0 && depth < 6 {
            collect_uris(body, depth + 1, out);
        }
        b = rest;
    }
}

fn cache_file(url: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))?;
    let name: String = Sha256::digest(url).iter().map(|b| format!("{b:02x}")).collect();
    Some(base.join("nocta-pe/crl").join(name))
}

/// Liste zu einer Adresse, aus dem Zwischenspeicher oder aus dem Netz
pub(super) fn get(url: &str, cache_only: bool) -> Option<Vec<u8>> {
    let file = cache_file(url);
    let saved = || std::fs::read(file.as_ref()?).ok();
    let age = file.as_ref().and_then(|f| SystemTime::now().duration_since(f.metadata().ok()?.modified().ok()?).ok());
    if cache_only || age.is_some_and(|a| a < FRESH) {
        return saved();
    }
    let Some(list) = fetch(url).and_then(to_der) else {
        // Eine abgelaufene Liste lehnt webpki ab, eine noch gültige taugt
        return saved();
    };
    if let Some(f) = &file {
        // Erst daneben schreiben: Ein anderes Programm soll nie eine halbe Liste lesen
        let part = f.with_extension(format!("{}", std::process::id()));
        let dir = f.parent().map_or(Ok(()), std::fs::create_dir_all);
        if dir.and_then(|()| std::fs::write(&part, &list)).and_then(|()| std::fs::rename(&part, f)).is_err() {
            let _ = std::fs::remove_file(&part);
        }
    }
    Some(list)
}

/// Manche Stellen liefern PEM statt DER
fn to_der(body: Vec<u8>) -> Option<Vec<u8>> {
    if body.first() == Some(&0x30) {
        return Some(body);
    }
    let text = String::from_utf8(body).ok()?;
    let inner = text.split("-----BEGIN X509 CRL-----").nth(1)?.split("-----END").next()?;
    super::crypt32::b64_decode(inner)
}

/// `http://rechner[:port]/pfad` → (rechner:port, rechner wie geschrieben, /pfad)
fn split(url: &str) -> Option<(String, &str, String)> {
    let rest = url.strip_prefix("http://")?;
    if rest.bytes().any(|b| b <= b' ' || b == 0x7F) {
        return None; // sonst ließen sich Kopfzeilen einschleusen
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    if host.is_empty() || host.contains('@') {
        return None;
    }
    let path = path.split('#').next().unwrap_or("");
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    let port = host.rsplit(':').next().is_some_and(|p| p.parse::<u16>().is_ok()) && host.contains(':');
    Some((if port { host.to_string() } else { format!("{host}:80") }, host, path))
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    let until = Instant::now() + TIME;
    let mut url = url.to_string();
    for _ in 0..4 {
        match request(&url, until)? {
            Answer::Body(b) => return Some(b),
            Answer::Moved(to) => url = to,
        }
    }
    None
}

enum Answer {
    Body(Vec<u8>),
    Moved(String),
}

/// Eine Anfrage je Verbindung. HTTP/1.1, denn manche Rechner lehnen das ältere 1.0 ab (Status 426).
fn request(url: &str, until: Instant) -> Option<Answer> {
    let (address, host, path) = split(url)?;
    let proxy = super::winhttp::http_proxy_for(&address);
    let (to, target) = match &proxy {
        Some(p) => (p.as_str(), url),
        None => (address.as_str(), path.as_str()),
    };
    let left = || until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero());
    let mut s = to.to_socket_addrs().ok()?.find_map(|a| TcpStream::connect_timeout(&a, left()?).ok())?;
    s.set_write_timeout(left()).ok()?;
    // In einem Stück: write! schickte jeden Teil einzeln
    let request = format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nAccept: */*\r\nConnection: close\r\n\r\n");
    s.write_all(request.as_bytes()).ok()?;
    let mut all = Vec::new();
    let mut part = [0u8; 16384];
    loop {
        s.set_read_timeout(Some(left()?)).ok()?;
        match s.read(&mut part).ok()? {
            0 => break,
            n => all.extend_from_slice(&part[..n]),
        }
        if all.len() as u64 > MAX_SIZE {
            return None;
        }
    }
    let head_end = all.windows(4).position(|w| w == b"\r\n\r\n")?;
    let body = all.split_off(head_end + 4);
    let head = String::from_utf8_lossy(&all);
    let mut lines = head.split("\r\n");
    let code = lines.next()?.split(' ').nth(1)?;
    let field = |name: &str| {
        let hit = head.split("\r\n").skip(1).filter_map(|l| l.split_once(':')).find(|(n, _)| n.eq_ignore_ascii_case(name));
        hit.map(|(_, v)| v.trim().to_string())
    };
    match code {
        "200" if field("transfer-encoding").is_some() => {
            let chunked = field("transfer-encoding")?.eq_ignore_ascii_case("chunked");
            Some(Answer::Body(chunked.then(|| join_chunks(&body))??))
        }
        // Eine abgerissene Übertragung ist keine Liste
        "200" if field("content-length").is_none_or(|n| n.parse() == Ok(body.len())) => Some(Answer::Body(body)),
        "301" | "302" | "303" | "307" | "308" => Some(Answer::Moved(field("location")?)),
        _ => None,
    }
}

/// Gestückelte Übertragung zusammensetzen (RFC 9112, Abschnitt 7.1); ohne Schlussstück ist sie abgerissen
fn join_chunks(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let end = b.windows(2).position(|w| w == b"\r\n")?;
        let size = std::str::from_utf8(&b[..end]).ok()?.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        b = &b[end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(b.get(..size)?);
        b = b[size..].strip_prefix(b"\r\n")?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gestueckelt() {
        assert_eq!(join_chunks(b"3\r\nabc\r\nA;x=1\r\n0123456789\r\n0\r\n\r\n"), Some(b"abc0123456789".to_vec()));
        assert_eq!(join_chunks(b"3\r\nabc\r\n"), None, "abgerissen");
        assert_eq!(join_chunks(b"ffffffffffffffff\r\nabc"), None);
        assert_eq!(join_chunks(b"3\r\nabcd\r\n0\r\n"), None);
    }
    #[test]
    fn adressen() {
        let ok = |u| split(u).map(|(a, h, p)| (a, h.to_string(), p));
        assert_eq!(ok("http://a.de/x.crl"), Some(("a.de:80".into(), "a.de".into(), "/x.crl".into())));
        assert_eq!(ok("http://a.de:81?q"), Some(("a.de:81".into(), "a.de:81".into(), "/?q".into())));
        assert_eq!(ok("https://a.de/"), None);
        assert_eq!(ok("http://a.de/x\r\nHost: b"), None);
        assert_eq!(ok("http://ich@a.de/"), None);
    }
}
