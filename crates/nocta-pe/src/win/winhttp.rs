#![allow(non_snake_case)]
//! winhttp.dll: welchen Proxy das System benutzt.
//!
//! Quellen: Microsoft-Dokumentation „WinHttpGetIEProxyConfigForCurrentUser“,
//! „WinHttpGetDefaultProxyConfiguration“, „WinHttpGetProxyForUrl“, „WinHttpOpen“.
//! Die Angaben kommen aus den üblichen Umgebungsvariablen (`http_proxy`, `https_proxy`,
//! `no_proxy`, auch groß geschrieben). Abrufe über WinHTTP selbst und Proxy-Skripte (PAC/WPAD)
//! gibt es noch nicht (KI-PE-059).

use super::wininet::WinHttpCrackUrl;
use crate::{teb, wow};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_WINHTTP_INVALID_OPTION: u32 = 12009;
const ERROR_WINHTTP_AUTODETECTION_FAILED: u32 = 12180;
const WINHTTP_ACCESS_TYPE_NO_PROXY: u32 = 1;
const WINHTTP_ACCESS_TYPE_NAMED_PROXY: u32 = 3;
/// Kennung unserer Sitzungen (im Programm nur ein undurchsichtiger Wert)
const SESSION: usize = 0x5748_0008;

fn env(name: &str) -> Option<String> {
    let v = std::env::var(name).or_else(|_| std::env::var(name.to_ascii_uppercase())).ok()?;
    (!v.is_empty()).then_some(v)
}

/// `http://name:passwort@rechner:8080/` → `rechner:8080`. Zugangsdaten gehören laut
/// Dokumentation nicht in die Proxyliste. None bei Protokollen, die Windows hier nicht kennt.
fn host_port(url: &str) -> Option<&str> {
    let rest = match url.split_once("://") {
        Some(("http", r)) => r,
        Some(_) => return None,
        None => url,
    };
    let rest = rest.split('/').next()?;
    let host = rest.rsplit('@').next()?;
    (!host.is_empty()).then_some(host)
}

/// Proxy (`rechner:port`) für einen unverschlüsselten Abruf bei `address` (auch `rechner:port`)
pub(super) fn http_proxy_for(address: &str) -> Option<String> {
    let proxy = env("http_proxy")?;
    if env("no_proxy").is_some_and(|l| bypassed(&l, address)) {
        return None;
    }
    let p = host_port(&proxy)?;
    Some(if p.contains(':') { p.to_string() } else { format!("{p}:80") })
}
fn bypassed(no_proxy: &str, address: &str) -> bool {
    let host = address.rsplit_once(':').map_or(address, |a| a.0);
    no_proxy
        .split(',')
        .map(|p| p.trim().trim_start_matches("*.").trim_start_matches('.'))
        .filter(|p| !p.is_empty())
        .any(|p| p == "*" || p.eq_ignore_ascii_case(host) || host.to_ascii_lowercase().ends_with(&format!(".{}", p.to_ascii_lowercase())))
}

/// Windows-Schreibweise der Proxyliste, z. B. `http=a:80;https=b:81`
fn proxy_list(http: Option<&str>, https: Option<&str>) -> Option<String> {
    let parts: Vec<String> =
        [("http", http), ("https", https)].iter().filter_map(|(n, u)| Some(format!("{n}={}", host_port((*u)?)?))).collect();
    (!parts.is_empty()).then(|| parts.join(";"))
}

/// `.firma.de,localhost` → `*.firma.de;localhost`
fn bypass_list(no_proxy: &str) -> Option<String> {
    let parts: Vec<String> = no_proxy
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| if p.starts_with('.') { format!("*{p}") } else { p.to_string() })
        .collect();
    (!parts.is_empty()).then(|| parts.join(";"))
}

fn settings() -> (Option<String>, Option<String>) {
    let list = proxy_list(env("http_proxy").as_deref(), env("https_proxy").as_deref());
    let bypass = list.as_ref().and(env("no_proxy")).and_then(|v| bypass_list(&v));
    (list, bypass)
}

/// Text mit GlobalAlloc anlegen (das Programm gibt ihn mit GlobalFree frei)
///
/// # Safety
/// `dst` zeigt auf einen beschreibbaren Zeiger des Programms.
unsafe fn put_string(dst: *mut u8, s: Option<String>) {
    let p = s.map_or(0, |s| {
        let v: Vec<u16> = s.encode_utf16().chain([0]).collect();
        let p = super::sysinfo::LocalAlloc(0, v.len() * 2);
        std::ptr::copy_nonoverlapping(v.as_ptr(), p as *mut u16, v.len());
        p
    });
    wow::put_ptr(dst, p);
}

/// WINHTTP_CURRENT_USER_IE_PROXY_CONFIG: fAutoDetect, lpszAutoConfigUrl, lpszProxy, lpszProxyBypass
unsafe extern "win64" fn WinHttpGetIEProxyConfigForCurrentUser(out: *mut u8) -> i32 {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (list, bypass) = settings();
    let n = wow::ptr_size();
    (out as *mut u32).write_unaligned(0);
    put_string(out.add(n), None);
    put_string(out.add(2 * n), list);
    put_string(out.add(3 * n), bypass);
    1
}

/// WINHTTP_PROXY_INFO: dwAccessType, lpszProxy, lpszProxyBypass
unsafe extern "win64" fn WinHttpGetDefaultProxyConfiguration(out: *mut u8) -> i32 {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (list, bypass) = settings();
    let n = wow::ptr_size();
    let access = if list.is_some() { WINHTTP_ACCESS_TYPE_NAMED_PROXY } else { WINHTTP_ACCESS_TYPE_NO_PROXY };
    (out as *mut u32).write_unaligned(access);
    put_string(out.add(n), list);
    put_string(out.add(2 * n), bypass);
    1
}

extern "win64" fn WinHttpOpen(_agent: usize, _access: u32, _proxy: usize, _bypass: usize, _flags: u32) -> usize {
    SESSION
}

fn check(session: usize) -> i32 {
    if session == SESSION {
        return 1;
    }
    teb::set_last_error(ERROR_INVALID_HANDLE);
    0
}
extern "win64" fn WinHttpCloseHandle(session: usize) -> i32 {
    check(session)
}
/// Fristen gelten für Abrufe; ohne Abrufe gibt es nichts zu befristen.
extern "win64" fn WinHttpSetTimeouts(session: usize, _resolve: i32, _connect: i32, _send: i32, _receive: i32) -> i32 {
    check(session)
}
/// Einstellungen betreffen nur Abrufe. Keine davon hat eine Wirkung, also meldet der Aufruf das auch.
extern "win64" fn WinHttpSetOption(session: usize, _option: u32, _value: usize, _n: u32) -> i32 {
    if check(session) != 0 {
        teb::set_last_error(ERROR_WINHTTP_INVALID_OPTION);
    }
    0
}
/// Proxy-Skripte werden weder gesucht noch ausgeführt; Programme verbinden sich dann direkt.
extern "win64" fn WinHttpGetProxyForUrl(session: usize, _url: usize, _options: usize, _info: usize) -> i32 {
    if check(session) != 0 {
        teb::set_last_error(ERROR_WINHTTP_AUTODETECTION_FAILED);
    }
    0
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WinHttpGetIEProxyConfigForCurrentUser,
        WinHttpGetDefaultProxyConfiguration,
        WinHttpOpen,
        WinHttpCrackUrl,
        WinHttpSetOption,
        WinHttpCloseHandle,
        WinHttpSetTimeouts,
        WinHttpGetProxyForUrl,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxyangaben() {
        let list = proxy_list(Some("http://ich:geheim@proxy.lan:3128/"), Some("proxy.lan:3129"));
        assert_eq!(list.as_deref(), Some("http=proxy.lan:3128;https=proxy.lan:3129"));
        assert_eq!(proxy_list(None, None), None);
        assert_eq!(proxy_list(Some("socks5://a:1"), None), None);
        assert_eq!(bypass_list(".firma.de, localhost,").as_deref(), Some("*.firma.de;localhost"));
        assert_eq!(bypass_list(""), None);
        assert!(bypassed("localhost,.Firma.de", "crl.firma.de:80") && bypassed("127.0.0.1", "127.0.0.1:81"));
        assert!(!bypassed("firma.de", "andrefirma.de:80") && !bypassed("", "a.de:80"));
    }
}
