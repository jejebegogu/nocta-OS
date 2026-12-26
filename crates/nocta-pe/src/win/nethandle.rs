//! Was WinHTTP und WinINet gemeinsam haben: Handles, Reihenfolge der Aufträge, Kopffelder, Proxylisten.
//!
//! Quellen: Microsoft-Dokumentation „Query Info Flags“ (WinHTTP und WinINet), „WINHTTP_STATUS_CALLBACK“,
//! „InternetStatusCallback“, „WINHTTP_PROXY_INFO“.

use super::heap;
use super::http::{Head, Login, ProxyFor, Target};
use crate::wow;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

pub(super) const ERROR_INVALID_HANDLE: u32 = 6;
pub(super) const ERROR_INVALID_PARAMETER: u32 = 87;
pub(super) const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub(super) const HEADER_NOT_FOUND: u32 = 12150;

// ---- Handles -----------------------------------------------------------------------------------------------

/// Offene Handles einer der beiden Bibliotheken
pub(super) struct Table<T>(Mutex<Option<HashMap<usize, Arc<T>>>>);
impl<T> Table<T> {
    pub const fn new() -> Table<T> {
        Table(Mutex::new(None))
    }
    fn with<R>(&self, f: impl FnOnce(&mut HashMap<usize, Arc<T>>) -> R) -> R {
        f(self.0.lock().unwrap().get_or_insert_with(HashMap::new))
    }
    pub fn add(&self, make: impl FnOnce(usize) -> T) -> Arc<T> {
        static NEXT: Mutex<usize> = Mutex::new(0x00CC_0004);
        let id = {
            let mut n = NEXT.lock().unwrap();
            *n += 4;
            *n
        };
        let o = Arc::new(make(id));
        self.with(|m| m.insert(id, o.clone()));
        o
    }
    pub fn get(&self, h: usize) -> Option<Arc<T>> {
        self.with(|m| m.get(&h).cloned())
    }
    pub fn remove(&self, h: usize) -> Option<Arc<T>> {
        self.with(|m| m.remove(&h))
    }
    pub fn select(&self, f: impl Fn(&T) -> bool) -> Vec<Arc<T>> {
        self.with(|m| m.values().filter(|o| f(o)).cloned().collect())
    }
}

/// Aufträge eines Handles, die nacheinander laufen: Ein Programm stößt den nächsten oft schon im Rückruf des
/// vorigen an.
#[derive(Default)]
pub(super) struct Lane(Mutex<(VecDeque<Job>, bool)>);
type Job = Box<dyn FnOnce() + Send>;
impl Lane {
    pub fn push(self: &Arc<Self>, job: impl FnOnce() + Send + 'static) {
        let mut l = self.0.lock().unwrap();
        l.0.push_back(Box::new(job));
        if !l.1 {
            l.1 = true;
            let me = self.clone();
            super::threadpool::run(move || me.work());
        }
    }
    /// Sofort ausführen, wenn gerade nichts läuft, sonst als Letztes
    pub fn last(self: &Arc<Self>, job: impl FnOnce() + Send + 'static) {
        if self.0.lock().unwrap().1 {
            self.push(job);
        } else {
            job();
        }
    }
    fn work(&self) {
        loop {
            let job = {
                let mut l = self.0.lock().unwrap();
                match l.0.pop_front() {
                    Some(j) => j,
                    None => {
                        l.1 = false;
                        return;
                    }
                }
            };
            job();
        }
    }
}

/// Daten für einen Rückruf im Speicher des Programms (32-Bit-Programme sehen unseren Stapel nicht)
pub(super) struct Shared(*mut u8);
impl Shared {
    pub fn bytes(b: &[u8]) -> Shared {
        // SAFETY: eben mit genau dieser Größe angelegt
        unsafe {
            let p = heap::malloc(b.len().max(1));
            std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
            Shared(p)
        }
    }
    pub fn dword(v: u32) -> Shared {
        Shared::bytes(&v.to_le_bytes())
    }
    pub fn wide(s: &str) -> Shared {
        Shared::bytes(&wide(s).iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>())
    }
    /// Zahl in Zeigergröße, dahinter eine DWORD (…_ASYNC_RESULT)
    pub fn result(value: usize, error: u32) -> (Shared, u32) {
        let n = wow::ptr_size();
        let mut b = value.to_le_bytes()[..n].to_vec();
        b.extend_from_slice(&error.to_le_bytes());
        b.resize(2 * n, 0);
        (Shared::bytes(&b), 2 * n as u32)
    }
    pub fn at(&self) -> usize {
        self.0 as usize
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: gehört uns, der Rückruf ist vorbei
        unsafe { heap::free(self.0) };
    }
}
/// UTF-16 mit Endnull
pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
/// Text eines Programms; `n` Zeichen oder bei `u32::MAX` (und mit `zero` auch 0) bis zur Null
///
/// # Safety
/// `p` ist null oder zeigt auf so viele Zeichen.
pub(super) unsafe fn text(p: *const u16, n: u32, zero: bool) -> String {
    if p.is_null() {
        return String::new();
    }
    let n = if n == u32::MAX || (zero && n == 0) { super::wstr_len(p) } else { n as usize };
    let s: Vec<u16> = (0..n).map(|i| p.add(i).read_unaligned()).collect();
    String::from_utf16_lossy(&s)
}

/// Mit null beendete Liste von Zeigern auf Texte (angenommene Arten)
///
/// # Safety
/// `p` ist null oder zeigt auf eine solche Liste.
pub(super) unsafe fn list(p: *const u8) -> Vec<String> {
    let at = |i: usize| wow::get_ptr(p.add(i * wow::ptr_size())) as *const u16;
    (0..).take_while(|_| !p.is_null()).map(at).take_while(|s| !s.is_null()).map(|s| text(s, u32::MAX, false)).collect()
}

// ---- Kopffelder --------------------------------------------------------------------------------------------

/// Namen der Kopffelder nach ihrer Nummer (WINHTTP_QUERY_…, HTTP_QUERY_…); leer: eigene Bedeutung
const FIELDS: [&str; 79] = [
    "MIME-Version",
    "Content-Type",
    "Content-Transfer-Encoding",
    "Content-ID",
    "Content-Description",
    "Content-Length",
    "Content-Language",
    "Allow",
    "Public",
    "Date",
    "Expires",
    "Last-Modified",
    "Message-ID",
    "URI",
    "Derived-From",
    "Cost",
    "Link",
    "Pragma",
    "",
    "",
    "",
    "",
    "",
    "Connection",
    "Accept",
    "Accept-Charset",
    "Accept-Encoding",
    "Accept-Language",
    "Authorization",
    "Content-Encoding",
    "Forwarded",
    "From",
    "If-Modified-Since",
    "Location",
    "Orig-URI",
    "Referer",
    "Retry-After",
    "Server",
    "Title",
    "User-Agent",
    "WWW-Authenticate",
    "Proxy-Authenticate",
    "Accept-Ranges",
    "Set-Cookie",
    "Cookie",
    "",
    "Refresh",
    "Content-Disposition",
    "Age",
    "Cache-Control",
    "Content-Base",
    "Content-Location",
    "Content-MD5",
    "Content-Range",
    "ETag",
    "Host",
    "If-Match",
    "If-None-Match",
    "If-Range",
    "If-Unmodified-Since",
    "Max-Forwards",
    "Proxy-Authorization",
    "Range",
    "Transfer-Encoding",
    "Upgrade",
    "Vary",
    "Via",
    "Warning",
    "Expect",
    "Proxy-Connection",
    "Unless-Modified-Since",
    "",
    "",
    "",
    "",
    "Proxy-Support",
    "Authentication-Info",
    "PassportURLs",
    "PassportConfig",
];
/// Antwort auf eine Frage nach Kopffeldern
pub(super) enum Info {
    Text(String),
    Number(u64),
    /// SYSTEMTIME
    Time([u16; 8]),
}
/// Frage `level` mit ihren Zusätzen beantworten. `sent` ist die Anfrage samt erster Zeile, `index` zählt
/// gleichnamige Felder und rückt bei einem Treffer weiter.
pub(super) fn query(level: u32, name: &str, sent: &str, method: &str, head: Option<&Head>, index: &mut u32) -> Result<Info, u32> {
    const REQUEST: u32 = 0x8000_0000;
    const SYSTEMTIME: u32 = 0x4000_0000;
    const NUMBER: u32 = 0x2000_0000;
    const NUMBER64: u32 = 0x0800_0000;
    let what = level & 0xFFFF;
    let mut lines = sent.split("\r\n");
    let first = lines.next().unwrap_or("");
    let ours: Vec<(String, String)> = lines.filter_map(|l| l.split_once(": ").map(|(n, v)| (n.into(), v.into()))).collect();
    let (raw, fields) = match head {
        _ if level & REQUEST != 0 => (sent.trim_end_matches("\r\n").to_string() + "\r\n", &ours),
        Some(h) => (h.raw(), &h.fields),
        None => return Err(HEADER_NOT_FOUND),
    };
    let version = if level & REQUEST != 0 {
        first.rsplit(' ').next().unwrap_or("").into()
    } else {
        head.map_or(String::new(), |h| format!("HTTP/{}", h.version))
    };
    let single = match what {
        18 => Some(version),
        19 => head.map(|h| h.status.to_string()),
        20 => head.map(|h| h.reason.clone()),
        21 => Some(raw.replace("\r\n", "\0")),
        22 => Some(raw + "\r\n"),
        45 => Some(method.to_string()),
        _ => None,
    };
    let value = match single {
        Some(v) if *index == 0 => v,
        Some(_) => return Err(HEADER_NOT_FOUND),
        None => {
            let name = if what == 0xFFFF { name } else { FIELDS.get(what as usize).copied().unwrap_or("") };
            let mut hits = fields.iter().filter(|f| !name.is_empty() && f.0.eq_ignore_ascii_case(name));
            hits.nth(*index as usize).ok_or(HEADER_NOT_FOUND)?.1.clone()
        }
    };
    let bad = 12153; // ERROR_…_INVALID_HEADER
    let info = if level & (NUMBER | NUMBER64) != 0 {
        let n: u64 = value.trim().parse().map_err(|_| bad)?;
        if level & NUMBER != 0 && u32::try_from(n).is_err() {
            return Err(bad);
        }
        Info::Number(n)
    } else if level & SYSTEMTIME != 0 {
        let ft = super::fs::filetime(super::http::parse_date(&value).ok_or(bad)? as i64, 0);
        Info::Time(super::nls::ft_to_st(ft).ok_or(bad)?)
    } else {
        Info::Text(value)
    };
    *index += 1;
    Ok(info)
}

/// Felder zu einer Anfrage hinzufügen. `modifiers` wie WINHTTP_ADDREQ_FLAG_… und HTTP_ADDREQ_FLAG_….
pub(super) fn add_fields(all: &mut Vec<(String, String)>, new: &str, modifiers: u32) -> Result<(), u32> {
    const IF_NEW: u32 = 0x1000_0000;
    const ADD: u32 = 0x2000_0000;
    const COMMA: u32 = 0x4000_0000;
    const SEMICOLON: u32 = 0x0100_0000;
    const REPLACE: u32 = 0x8000_0000;
    let token = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?={}".contains(&b));
    let new =
        super::http::parse_fields(new).filter(|n| n.iter().all(|f| token(&f.0) && !f.1.contains('\0'))).ok_or(ERROR_INVALID_PARAMETER)?;
    for (n, v) in new {
        let at = all.iter().position(|f| f.0.eq_ignore_ascii_case(&n));
        match at {
            Some(_) if modifiers & IF_NEW != 0 => return Err(12155), // ERROR_…_HEADER_ALREADY_EXISTS
            Some(i) if modifiers & REPLACE != 0 => {
                all.retain(|f| !f.0.eq_ignore_ascii_case(&n));
                if !v.is_empty() {
                    all.insert(i.min(all.len()), (n, v));
                }
            }
            Some(i) if modifiers & (COMMA | SEMICOLON) != 0 => {
                all[i].1.push_str(if modifiers & COMMA != 0 { ", " } else { "; " });
                all[i].1.push_str(&v);
            }
            // Ersetzen, was es nicht gibt, geht nur zusammen mit ADD
            None if modifiers & REPLACE != 0 && modifiers & ADD == 0 => return Err(HEADER_NOT_FOUND),
            None if modifiers & REPLACE != 0 && v.is_empty() => {}
            _ => all.push((n, v)),
        }
    }
    Ok(())
}

// ---- Proxy -------------------------------------------------------------------------------------------------

/// Proxyliste eines Programms: `a:80` für alles oder `http=a:80;https=b:81`
fn from_list(list: &str, tls: bool) -> Option<String> {
    let want = if tls { "https" } else { "http" };
    let entries = list.split([';', ' ']).filter(|e| !e.is_empty());
    let hit = entries.filter_map(|e| match e.split_once('=') {
        Some((s, p)) => s.eq_ignore_ascii_case(want).then_some(p),
        None => Some(e),
    });
    let p = hit.map(|p| p.split_once("://").map_or(p, |x| x.1).trim_end_matches('/')).find(|p| !p.is_empty())?;
    Some(if p.contains(':') { p.to_string() } else { format!("{p}:80") })
}
/// Steht der Rechner auf der Liste der Ausnahmen? `<local>` sind Namen ohne Punkt, `*` steht für beliebig viel.
fn exempt(list: &str, t: &Target) -> bool {
    fn like(p: &[u8], s: &[u8]) -> bool {
        match p.split_first() {
            None => s.is_empty(),
            Some((b'*', rest)) => (0..=s.len()).any(|i| like(rest, &s[i..])),
            Some((c, rest)) => s.split_first().is_some_and(|(d, s)| c.eq_ignore_ascii_case(d) && like(rest, s)),
        }
    }
    list.split([';', ' ']).filter(|e| !e.is_empty()).any(|e| match e {
        "<local>" => !t.host.contains('.'),
        _ => {
            let e = e.split_once("://").map_or(e, |x| x.1);
            like(e.as_bytes(), t.host.as_bytes()) || like(e.as_bytes(), format!("{}:{}", t.host, t.port).as_bytes())
        }
    })
}
/// Woher der Proxy kommt
#[derive(Clone, PartialEq, Debug)]
pub(super) enum ProxyChoice {
    /// Einstellungen des Systems (Umgebungsvariablen)
    System,
    None,
    Named {
        list: String,
        bypass: String,
    },
}
impl ProxyChoice {
    /// Zugriffsart, wie WinHttpOpen und InternetOpen sie nennen
    pub fn new(access: u32, list: String, bypass: String) -> ProxyChoice {
        match access {
            1 => ProxyChoice::None,
            3 => ProxyChoice::Named { list, bypass },
            _ => ProxyChoice::System,
        }
    }
    pub fn chooser(&self) -> ProxyFor {
        let me = self.clone();
        Arc::new(move |t: &Target| -> Option<(String, Option<Login>)> {
            match &me {
                ProxyChoice::None => None,
                ProxyChoice::System => super::winhttp::system_proxy(t),
                ProxyChoice::Named { bypass, .. } if exempt(bypass, t) => None,
                ProxyChoice::Named { list, .. } => from_list(list, t.tls).map(|p| (p, None)),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxylisten() {
        assert_eq!(from_list("http=a:80;https=b", true).as_deref(), Some("b:80"));
        assert_eq!(from_list("http://c:3128", false).as_deref(), Some("c:3128"));
        assert_eq!(from_list("ftp=a", false), None);
        let t = Target::parse("http://x.firma.de:8080/").unwrap();
        assert!(exempt("*.Firma.de", &t) && exempt("a;x.firma.de:8080", &t));
        assert!(!exempt("<local>;firma.de", &t) && exempt("<local>", &Target::parse("http://pc/").unwrap()));
    }

    #[test]
    fn felder() {
        let mut f = Vec::new();
        assert_eq!(add_fields(&mut f, "Accept: a/b\r\nX-Eins: 1", 0x2000_0000), Ok(()));
        assert_eq!(add_fields(&mut f, "accept: c/d", 0x4000_0000), Ok(()));
        assert_eq!(f[0].1, "a/b, c/d");
        assert_eq!(add_fields(&mut f, "X-Eins: 2", 0x1000_0000), Err(12155));
        assert_eq!(add_fields(&mut f, "X-Eins:", 0xA000_0000), Ok(()));
        assert_eq!(add_fields(&mut f, "X-Zwei: 2", 0x8000_0000), Err(HEADER_NOT_FOUND));
        assert_eq!(add_fields(&mut f, "kein Feld", 0), Err(ERROR_INVALID_PARAMETER));
        assert_eq!(f.len(), 1);
        assert_eq!(
            [FIELDS[5], FIELDS[33], FIELDS[54], FIELDS[63], FIELDS[75]],
            ["Content-Length", "Location", "ETag", "Transfer-Encoding", "Proxy-Support"]
        );
        let h = Head {
            version: "1.1".into(),
            status: 200,
            reason: "OK".into(),
            fields: vec![("A".into(), "7".into()), ("a".into(), "8".into())],
        };
        let mut i = 1;
        assert!(matches!(query(0x2000_FFFF, "A", "", "GET", Some(&h), &mut i), Ok(Info::Number(8))));
        assert!(matches!(query(0xFFFF, "A", "", "GET", Some(&h), &mut i), Err(HEADER_NOT_FOUND)));
        assert!(matches!(query(22, "", "", "GET", Some(&h), &mut 0), Ok(Info::Text(t)) if t == "HTTP/1.1 200 OK\r\nA: 7\r\na: 8\r\n\r\n"));
    }
}
