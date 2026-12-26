#![allow(non_snake_case)]
//! davclnt (auch über netapi32): Schreibweisen von WebDAV-Adressen umrechnen, `https://server/pfad` ↔ `\\server@SSL\DavWWWRoot\pfad`.
//!
//! Ordner im Netz einbinden kann Nocta nicht (KI-PE-089), hier wird nur Text umgeformt. Quellen: Microsoft-Dokumentation
//! „DavGetHTTPFromUNCPath“, „DavGetUNCFromHTTPPath“, „DavRegisterAuthCallback“.

use super::fs::str_w;
use std::sync::atomic::{AtomicU32, Ordering};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
/// Steht im UNC-Pfad für die Wurzel des Servers
const ROOT: &str = "DavWWWRoot";

/// `\\server[@SSL][@port][\pfad]` → Adresse
fn to_http(unc: &str) -> Option<String> {
    let rest = unc.strip_prefix("\\\\")?;
    let (host, path) = rest.split_once('\\').unwrap_or((rest, ""));
    let mut parts = host.split('@');
    let server = parts.next().filter(|s| !s.is_empty() && !matches!(*s, "?" | "."))?;
    let (mut ssl, mut port) = (false, None);
    for p in parts {
        match p.parse::<u16>() {
            Ok(n) if port.is_none() => port = Some(n),
            _ if p.eq_ignore_ascii_case("ssl") && !ssl && port.is_none() => ssl = true,
            _ => return None,
        }
    }
    let (first, below) = path.split_once('\\').unwrap_or((path, ""));
    let path = if first.eq_ignore_ascii_case(ROOT) { below } else { path };
    let (scheme, usual) = if ssl { ("https", 443) } else { ("http", 80) };
    let port = port.filter(|p| *p != usual).map(|p| format!(":{p}")).unwrap_or_default();
    let slash = if path.is_empty() { "" } else { "/" };
    Some(format!("{scheme}://{server}{port}{slash}{}", path.replace('\\', "/")))
}
/// Adresse, auch mit `\\` davor, → UNC-Pfad; ein UNC-Pfad bleibt, wie er ist
fn to_unc(url: &str) -> Option<String> {
    let bare = url.strip_prefix("\\\\").unwrap_or(url);
    let begins = |s: &str| bare.get(..s.len()).is_some_and(|b| b.eq_ignore_ascii_case(s));
    let (ssl, rest) = match () {
        _ if begins("https://") => (true, &bare[8..]),
        _ if begins("http://") => (false, &bare[7..]),
        _ if bare.len() < url.len() && !bare.is_empty() => return Some(url.trim_end_matches('\\').to_string()),
        _ => return None,
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (server, port) = host.split_once(':').unwrap_or((host, ""));
    if server.is_empty() || !port.is_empty() && port.parse::<u16>().is_err() {
        return None;
    }
    let port = if port.is_empty() || port == if ssl { "443" } else { "80" } { String::new() } else { format!("@{port}") };
    let path = path.trim_end_matches('/').replace('/', "\\");
    let path = if path.is_empty() { path } else { format!("\\{path}") };
    Some(format!("\\\\{server}{}{port}\\{ROOT}{path}", if ssl { "@SSL" } else { "" }))
}

unsafe fn convert(from: *const u16, out: *mut u16, size: *mut u32, f: fn(&str) -> Option<String>) -> u32 {
    if size.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(text) = str_w(from).and_then(|s| f(&s)) else { return ERROR_INVALID_PARAMETER };
    let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let room = size.read_unaligned() as usize;
    size.write_unaligned(w.len() as u32);
    if out.is_null() || room < w.len() {
        return ERROR_INSUFFICIENT_BUFFER;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, out as *mut u8, w.len() * 2);
    0
}
unsafe extern "win64" fn DavGetHTTPFromUNCPath(unc: *const u16, url: *mut u16, size: *mut u32) -> u32 {
    convert(unc, url, size, to_http)
}
unsafe extern "win64" fn DavGetUNCFromHTTPPath(url: *const u16, unc: *mut u16, size: *mut u32) -> u32 {
    convert(url, unc, size, to_unc)
}
/// Rückfrage nach Zugangsdaten anmelden. Verbindungen über WebDAV baut Nocta nie auf, gefragt wird also nie.
extern "win64" fn DavRegisterAuthCallback(_callback: usize, _version: u32) -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
extern "win64" fn DavUnregisterAuthCallback(_handle: u32) {}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![DavGetHTTPFromUNCPath, DavGetUNCFromHTTPPath, DavRegisterAuthCallback, DavUnregisterAuthCallback]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_in_both_directions() {
        let http = |s: &str| to_http(s).unwrap_or_default();
        assert_eq!(http(r"\\server\a\b.txt"), "http://server/a/b.txt");
        assert_eq!(http(r"\\server@SSL\DavWWWRoot\a"), "https://server/a");
        assert_eq!(http(r"\\server@SSL@8443"), "https://server:8443");
        assert_eq!(http(r"\\server@80\a"), "http://server/a");
        assert_eq!([r"C:\a", r"\\?\C:\a", r"\\server@x\a", r"\\"].map(to_http), [None, None, None, None]);
        let unc = |s: &str| to_unc(s).unwrap_or_default();
        assert_eq!(unc("https://server/a/b/"), r"\\server@SSL\DavWWWRoot\a\b");
        assert_eq!(unc(r"\\http://server:8080"), r"\\server@8080\DavWWWRoot");
        assert_eq!(unc(r"\\server\a"), r"\\server\a");
        assert_eq!(["ftp://server", "server", "http://"].map(to_unc), [None, None, None]);
    }
}
