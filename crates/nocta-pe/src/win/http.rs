//! HTTP für WinHTTP und WinINet: Verbindungen, Anfragen, Antworten, Weiterleitungen, Cookies.
//!
//! Quellen: RFC 9110 (HTTP), RFC 9112 (HTTP/1.1), RFC 6265 (Cookies), RFC 7617 (Basic), RFC 1950 und 1952
//! (Packformate); Microsoft-Dokumentation „WINHTTP_OPTION_REDIRECT_POLICY“ und „Cookie Handling in WinHTTP“.
//!
//! Gesprochen wird HTTP/1.1, über TLS mit der Prüfung aus [`super::schannel`]. HTTP/2 und 3, NTLM, Kerberos,
//! Digest und Client-Zertifikate fehlen (KI-PE-059).

use super::schannel::{self, Credentials};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Grund, aus dem ein Abruf scheitert. Die Zahlen sind in WinHTTP und WinINet dieselben.
pub(super) type Fault = u32;
pub(super) const TIMEOUT: Fault = 12002;
pub(super) const INVALID_URL: Fault = 12005;
pub(super) const NAME_NOT_RESOLVED: Fault = 12007;
pub(super) const CANCELLED: Fault = 12017;
pub(super) const CANNOT_CONNECT: Fault = 12029;
pub(super) const CONNECTION: Fault = 12030;
pub(super) const INVALID_RESPONSE: Fault = 12152;
pub(super) const REDIRECT_FAILED: Fault = 12156;
pub(super) const HEADER_OVERFLOW: Fault = 12182;
/// Größter Kopf einer Antwort (Voreinstellung von WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE)
const MAX_HEAD: usize = 64 * 1024;
/// So lange wartet eine freie Verbindung auf den nächsten Abruf
const KEEP: Duration = Duration::from_secs(30);

/// Was unterwegs geschieht; daraus machen die APIs ihre Statusmeldungen
pub(super) enum Event<'a> {
    Resolving(&'a str),
    Resolved(&'a str),
    Connecting(&'a str),
    Connected(&'a str),
    Sending,
    Sent(u32),
    Receiving,
    Received(u32),
    Redirect(&'a str, &'a Head),
    /// Verschlüsselt verbunden; Zertifikate des Servers, seines zuerst
    Secured(&'a [Vec<u8>]),
    /// Zertifikat abgelehnt (SEC_E_… oder CRYPT_E_…)
    Secure(u32),
}
pub(super) type Note<'a> = &'a dyn Fn(Event);

// ---- Ziel --------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Target {
    pub tls: bool,
    /// ohne eckige Klammern
    pub host: String,
    pub port: u16,
    /// Pfad mit Abfrage, beginnt mit `/`
    pub path: String,
}
impl Target {
    pub fn parse(url: &str) -> Option<Target> {
        let (scheme, rest) = url.split_once("://")?;
        let tls = match &scheme.to_ascii_lowercase()[..] {
            "http" => false,
            "https" => true,
            _ => return None,
        };
        let rest = rest.split('#').next()?;
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let place = rest[..end].rsplit('@').next()?;
        let (host, port) = match place.strip_prefix('[') {
            Some(v6) => {
                let (host, port) = v6.split_once(']')?;
                (host, port.strip_prefix(':'))
            }
            None => place.split_once(':').map_or((place, None), |(h, p)| (h, Some(p))),
        };
        let usual = if tls { 443 } else { 80 };
        let port = port.filter(|p| !p.is_empty()).map_or(Some(usual), |p| p.parse().ok())?;
        let path = match &rest[end..] {
            p if p.starts_with('/') => p.to_string(),
            p => format!("/{p}"),
        };
        (!host.is_empty()).then(|| Target { tls, host: host.into(), port, path })
    }
    /// Rechner, wie er in einer Adresse steht: ohne den üblichen Port
    pub fn authority(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == if self.tls { 443 } else { 80 } {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
    pub fn url(&self) -> String {
        format!("{}://{}{}", if self.tls { "https" } else { "http" }, self.authority(), self.path)
    }
    /// Verweis (Location) relativ zu diesem Ziel auflösen (RFC 3986, Abschnitt 5.2)
    pub fn join(&self, link: &str) -> Option<Target> {
        let link = link.trim().split('#').next()?;
        if link.find(':').is_some_and(|c| link.find(['/', '?']).is_none_or(|s| c < s)) {
            return Target::parse(link);
        }
        if let Some(rest) = link.strip_prefix("//") {
            return Target::parse(&format!("{}://{rest}", if self.tls { "https" } else { "http" }));
        }
        let old = self.path.split('?').next()?;
        let path = match link.chars().next() {
            None => self.path.clone(),
            Some('/') => clean(link),
            Some('?') => format!("{old}{link}"),
            _ => clean(&format!("{}{link}", &old[..=old.rfind('/')?])),
        };
        Some(Target { path, ..self.clone() })
    }
}
/// `.` und `..` im Pfad auflösen, die Abfrage bleibt
pub(super) fn clean(path: &str) -> String {
    let (path, query) = path.split_at(path.find('?').unwrap_or(path.len()));
    let mut out: Vec<&str> = Vec::new();
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    for (i, p) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        match *p {
            "." if last => out.push(""),
            "." => {}
            ".." => {
                out.pop();
                if last {
                    out.push("");
                }
            }
            p => out.push(p),
        }
    }
    format!("/{}{query}", out.join("/"))
}

// ---- Verbindung --------------------------------------------------------------------------------------------

/// Fristen; `None` wartet unbegrenzt
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub connect: Option<Duration>,
    pub send: Option<Duration>,
    pub receive: Option<Duration>,
    /// bis die Antwort beginnt
    pub response: Option<Duration>,
}
/// Regeln, nach denen das Zertifikat des Servers gilt
#[derive(Clone, PartialEq, Default)]
pub(super) struct Trust {
    /// übergangene Fehler (Zahlen wie bei `certchain::policy_error`)
    pub ignore: u32,
    /// Das Zertifikat darf für einen anderen Rechner gelten
    pub any_name: bool,
    pub revocation: bool,
    pub no_tls12: bool,
    pub no_tls13: bool,
}
/// Abbruch von außen: schließt die laufende Verbindung
#[derive(Default)]
pub(super) struct Cancel {
    set: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
}
impl Cancel {
    pub fn cancel(&self) {
        self.set.store(true, Ordering::SeqCst);
        if let Some(s) = self.socket.lock().unwrap().take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
    pub fn is_set(&self) -> bool {
        self.set.load(Ordering::SeqCst)
    }
    fn watch(&self, s: &TcpStream) -> Result<(), Fault> {
        *self.socket.lock().unwrap() = s.try_clone().ok();
        if self.is_set() {
            self.cancel();
            return Err(CANCELLED);
        }
        Ok(())
    }
    /// Fehler einer Verbindung, die wir selbst abgebrochen haben könnten
    fn explain(&self, e: Fault) -> Fault {
        if self.is_set() {
            CANCELLED
        } else {
            e
        }
    }
}

type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;
enum Stream {
    Plain(TcpStream),
    Secure(Box<Tls>),
}
impl Stream {
    fn socket(&self) -> &TcpStream {
        match self {
            Stream::Plain(s) => s,
            Stream::Secure(s) => &s.sock,
        }
    }
}
/// Was zwei Abrufe gemeinsam haben müssen, um dieselbe Verbindung zu benutzen
#[derive(Clone, PartialEq)]
struct Key {
    tls: bool,
    host: String,
    port: u16,
    proxy: Option<String>,
    trust: Trust,
    login: Option<Login>,
}
pub(super) struct Connection {
    stream: Stream,
    key: Key,
    /// gelesen, aber noch nicht verbraucht
    pub ahead: Vec<u8>,
    /// Zertifikate des Servers, seines zuerst
    pub certs: Vec<Vec<u8>>,
}
static FREE: Mutex<Vec<(Connection, Instant)>> = Mutex::new(Vec::new());

fn io_fault(e: &std::io::Error) -> Fault {
    match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => TIMEOUT,
        _ => CONNECTION,
    }
}
fn dial(host: &str, port: u16, limits: Limits, cancel: &Cancel, note: Note) -> Result<TcpStream, Fault> {
    note(Event::Resolving(host));
    let all: Vec<SocketAddr> = (host, port).to_socket_addrs().map_err(|_| NAME_NOT_RESOLVED)?.collect();
    if cancel.is_set() {
        return Err(CANCELLED);
    }
    if all.is_empty() {
        return Err(NAME_NOT_RESOLVED);
    }
    note(Event::Resolved(host));
    let mut last = CANNOT_CONNECT;
    for a in all {
        let ip = a.ip().to_string();
        note(Event::Connecting(&ip));
        let s = match limits.connect {
            Some(t) => TcpStream::connect_timeout(&a, t),
            None => TcpStream::connect(a),
        };
        if cancel.is_set() {
            return Err(CANCELLED);
        }
        match s {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                cancel.watch(&s)?;
                note(Event::Connected(&ip));
                return Ok(s);
            }
            Err(e) => last = if io_fault(&e) == TIMEOUT { TIMEOUT } else { CANNOT_CONNECT },
        }
    }
    Err(last)
}
impl Connection {
    /// Neue Verbindung, bei TLS über einen Proxy mit CONNECT hindurch
    fn open(key: Key, limits: Limits, cancel: &Cancel, note: Note) -> Result<Connection, Fault> {
        let (host, port) = match &key.proxy {
            Some(p) => {
                let (h, p) = p.rsplit_once(':').ok_or(INVALID_URL)?;
                (h.trim_matches(['[', ']']), p.parse().map_err(|_| INVALID_URL)?)
            }
            None => (&key.host[..], key.port),
        };
        let mut s = dial(host, port, limits, cancel, note)?;
        s.set_read_timeout(limits.receive).map_err(|_| CONNECTION)?;
        s.set_write_timeout(limits.send).map_err(|_| CONNECTION)?;
        if !key.tls {
            return Ok(Connection { stream: Stream::Plain(s), key, ahead: Vec::new(), certs: Vec::new() });
        }
        if key.proxy.is_some() {
            tunnel(&mut s, &key).map_err(|e| cancel.explain(e))?;
        }
        let check =
            super::certchain::ServerCheck { revocation_chain: key.trust.revocation, ignore: key.trust.ignore, ..Default::default() };
        let cred = Credentials {
            tls12: !key.trust.no_tls12,
            tls13: !key.trust.no_tls13,
            any_name: key.trust.any_name,
            check,
            ..Default::default()
        };
        let (conn, error) = schannel::client(cred, Some(&key.host), vec![b"http/1.1".to_vec()]).map_err(|e| {
            note(Event::Secure(e));
            secure_fault(e)
        })?;
        let mut tls = Box::new(rustls::StreamOwned::new(conn, s));
        while tls.conn.is_handshaking() {
            if let Err(e) = tls.conn.complete_io(&mut tls.sock) {
                let code = error.load(Ordering::Relaxed);
                if code != 0 {
                    note(Event::Secure(code));
                    return Err(cancel.explain(secure_fault(code)));
                }
                // rustls verpackt Protokollfehler als InvalidData
                return Err(cancel.explain(if e.kind() == ErrorKind::InvalidData { 12157 } else { io_fault(&e) }));
            }
        }
        let certs = tls.conn.peer_certificates().map_or(Vec::new(), |c| c.iter().map(|c| c.to_vec()).collect());
        Ok(Connection { stream: Stream::Secure(tls), key, ahead: Vec::new(), certs })
    }
    /// Freie Verbindung zum selben Ziel, die der Server noch nicht geschlossen hat
    fn reuse(key: &Key, limits: Limits, cancel: &Cancel) -> Option<Connection> {
        loop {
            let c = {
                let mut free = FREE.lock().unwrap();
                free.retain(|f| f.1.elapsed() < KEEP);
                let at = free.iter().position(|f| f.0.key == *key)?;
                free.remove(at).0
            };
            let s = c.stream.socket();
            let mut b = [0];
            // Lesbar ist eine ruhende Verbindung nur, wenn der Server sie beendet hat
            let _ = s.set_nonblocking(true);
            let quiet = matches!(s.peek(&mut b), Err(e) if e.kind() == ErrorKind::WouldBlock);
            let _ = s.set_nonblocking(false);
            if quiet && s.set_read_timeout(limits.receive).is_ok() && s.set_write_timeout(limits.send).is_ok() {
                cancel.watch(s).ok()?;
                return Some(c);
            }
        }
    }
    pub fn fd(&self) -> i32 {
        std::os::fd::AsRawFd::as_raw_fd(self.stream.socket())
    }
    /// Kommt etwas, ohne zu warten? Auch das Ende zählt.
    pub fn pending(&self) -> bool {
        let mut p = libc::pollfd { fd: self.fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: ein gültiger Eintrag
        unsafe { libc::poll(&mut p, 1, 0) > 0 }
    }
    pub fn write(&mut self, b: &[u8]) -> Result<(), Fault> {
        let r = match &mut self.stream {
            Stream::Plain(s) => s.write_all(b).and_then(|()| s.flush()),
            Stream::Secure(s) => s.write_all(b).and_then(|()| s.flush()),
        };
        r.map_err(|e| io_fault(&e))
    }
    /// Nächste Bytes an `ahead` hängen; 0: Ende
    pub fn more(&mut self) -> Result<usize, Fault> {
        let mut b = [0u8; 16384];
        let r = loop {
            let r = match &mut self.stream {
                Stream::Plain(s) => s.read(&mut b),
                Stream::Secure(s) => s.read(&mut b),
            };
            match r {
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                // Viele Server schließen, ohne sich nach den Regeln von TLS zu verabschieden
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => break 0,
                r => break r.map_err(|e| io_fault(&e))?,
            }
        };
        self.ahead.extend_from_slice(&b[..r]);
        Ok(r)
    }
    /// Zeile ohne Umbruch
    fn line(&mut self) -> Result<Vec<u8>, Fault> {
        let mut from = 0;
        loop {
            if let Some(n) = self.ahead[from..].iter().position(|b| *b == b'\n') {
                let mut l: Vec<u8> = self.ahead.drain(..=from + n).collect();
                l.pop();
                if l.last() == Some(&b'\r') {
                    l.pop();
                }
                return Ok(l);
            }
            from = self.ahead.len();
            if from > MAX_HEAD {
                return Err(HEADER_OVERFLOW);
            }
            if self.more()? == 0 {
                return Err(CONNECTION);
            }
        }
    }
    fn head(&mut self) -> Result<Head, Fault> {
        let first = self.line()?;
        let first = latin(&first);
        let mut words = first.splitn(3, ' ');
        let version = words.next().and_then(|v| v.strip_prefix("HTTP/")).ok_or(INVALID_RESPONSE)?.to_string();
        let status = words.next().and_then(|s| s.parse().ok()).filter(|s| (100..1000).contains(s)).ok_or(INVALID_RESPONSE)?;
        let mut h = Head { version, status, reason: words.next().unwrap_or("").to_string(), fields: Vec::new() };
        let mut size = first.len();
        loop {
            let l = self.line()?;
            if l.is_empty() {
                return Ok(h);
            }
            size += l.len();
            if size > MAX_HEAD {
                return Err(HEADER_OVERFLOW);
            }
            let l = latin(&l);
            match l.split_once(':') {
                // Alte Schreibweise: eingerückte Zeilen setzen die vorige fort
                _ if l.starts_with([' ', '\t']) => {
                    let last = h.fields.last_mut().ok_or(INVALID_RESPONSE)?;
                    last.1.push(' ');
                    last.1.push_str(l.trim());
                }
                Some((n, v)) => h.fields.push((n.trim().to_string(), v.trim().to_string())),
                None => {}
            }
        }
    }
}
/// Köpfe sind Bytes; jedes wird zum gleichnamigen Zeichen (ISO 8859-1)
fn latin(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}
fn bytes(s: &str) -> Vec<u8> {
    if s.chars().all(|c| (c as u32) < 256) {
        s.chars().map(|c| c as u8).collect()
    } else {
        s.as_bytes().to_vec()
    }
}
fn tunnel(s: &mut TcpStream, key: &Key) -> Result<(), Fault> {
    let host = if key.host.contains(':') { format!("[{}]", key.host) } else { key.host.clone() };
    let login = key.login.as_ref().map_or(String::new(), |l| format!("Proxy-Authorization: {}\r\n", basic(l)));
    let ask = format!("CONNECT {host}:{0} HTTP/1.1\r\nHost: {host}:{0}\r\n{login}\r\n", key.port);
    s.write_all(ask.as_bytes()).map_err(|e| io_fault(&e))?;
    // Byte für Byte: Was nach dem Kopf kommt, gehört schon zu TLS
    let mut head = Vec::new();
    let mut b = [0];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > MAX_HEAD || s.read(&mut b).map_err(|e| io_fault(&e))? == 0 {
            return Err(CANNOT_CONNECT);
        }
        head.push(b[0]);
    }
    let ok = latin(&head).split(' ').nth(1).is_some_and(|c| c.starts_with('2'));
    ok.then_some(()).ok_or(CANNOT_CONNECT)
}
/// ERROR_WINHTTP_SECURE_FAILURE; WinINet macht aus der Meldung davor genauere Zahlen
fn secure_fault(_code: u32) -> Fault {
    12175
}
pub(super) fn basic(login: &(String, String)) -> String {
    let b = super::crypt32::b64_encode(format!("{}:{}", login.0, login.1).as_bytes());
    format!("Basic {}", b.split_whitespace().collect::<String>())
}

/// Ist das Ziel (oder der Proxy davor) erreichbar?
pub(super) fn reachable(t: &Target, proxy: Option<&str>, wait: Duration) -> bool {
    let (host, port) = match proxy.and_then(|p| p.rsplit_once(':')) {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(0)),
        None => (t.host.clone(), t.port),
    };
    let limits = Limits { connect: Some(wait), send: None, receive: None, response: None };
    dial(&host, port, limits, &Cancel::default(), &|_| ()).is_ok()
}

// ---- Antwort -----------------------------------------------------------------------------------------------

#[derive(Clone, Default, Debug)]
pub(super) struct Head {
    pub version: String,
    pub status: u32,
    pub reason: String,
    pub fields: Vec<(String, String)>,
}
impl Head {
    pub fn get(&self, name: &str) -> Option<&str> {
        field(&self.fields, name)
    }
    /// Statuszeile und Felder, je mit CRLF
    pub fn raw(&self) -> String {
        let mut s = format!("HTTP/{} {} {}\r\n", self.version, self.status, self.reason);
        self.fields.iter().for_each(|(n, v)| s.push_str(&format!("{n}: {v}\r\n")));
        s
    }
}
pub(super) fn field<'a>(all: &'a [(String, String)], name: &str) -> Option<&'a str> {
    all.iter().find(|f| f.0.eq_ignore_ascii_case(name)).map(|f| &f.1[..])
}
fn has_word(v: Option<&str>, word: &str) -> bool {
    v.is_some_and(|v| v.split(',').any(|w| w.trim().eq_ignore_ascii_case(word)))
}

/// Wie viel vom Inhalt noch kommt
enum Rest {
    Length(u64),
    /// Reste des laufenden Stücks; `None` vor dem ersten
    Chunk(Option<u64>),
    UntilClose,
    Done,
}
/// Entpacken nach Content-Encoding
struct Unpack {
    state: Box<miniz_oxide::inflate::stream::InflateState>,
    /// noch nicht entpackte Bytes
    input: Vec<u8>,
    /// Der Kopf von gzip ist noch nicht vorbei
    gzip: bool,
    /// deflate: zlib oder roh, entscheidet sich am ersten Byte
    fresh: bool,
    end: bool,
}
impl Unpack {
    fn new(gzip: bool) -> Unpack {
        let state = miniz_oxide::inflate::stream::InflateState::new_boxed(miniz_oxide::DataFormat::Raw);
        Unpack { state, input: Vec::new(), gzip, fresh: true, end: false }
    }
    fn feed(&mut self, data: &[u8], out: &mut Vec<u8>) -> Result<(), Fault> {
        use miniz_oxide::{inflate::stream::inflate, MZFlush, MZStatus};
        self.input.extend_from_slice(data);
        if self.fresh {
            let Some(skip) = (if self.gzip { gzip_head(&self.input)? } else { zlib_head(&self.input) }) else { return Ok(()) };
            self.input.drain(..skip);
            self.fresh = false;
        }
        let mut buf = [0u8; 32768];
        while !self.end {
            let r = inflate(&mut self.state, &self.input, &mut buf, MZFlush::None);
            self.input.drain(..r.bytes_consumed);
            out.extend_from_slice(&buf[..r.bytes_written]);
            match r.status {
                Ok(MZStatus::StreamEnd) => self.end = true,
                Ok(_) if r.bytes_consumed + r.bytes_written > 0 => {}
                Ok(_) | Err(miniz_oxide::MZError::Buf) => break,
                Err(_) => return Err(INVALID_RESPONSE),
            }
        }
        Ok(())
    }
}
/// Länge des Kopfs von gzip; `None`: noch unvollständig
fn gzip_head(b: &[u8]) -> Result<Option<usize>, Fault> {
    if b.len() < 10 {
        return Ok(None);
    }
    if b[..3] != [0x1F, 0x8B, 8] {
        return Err(INVALID_RESPONSE);
    }
    let flags = b[3];
    let mut at = 10;
    if flags & 4 != 0 {
        let Some(n) = b.get(at..at + 2) else { return Ok(None) };
        at += 2 + u16::from_le_bytes([n[0], n[1]]) as usize;
    }
    for text in [8, 16] {
        if flags & text != 0 {
            let Some(n) = b.get(at..).and_then(|r| r.iter().position(|c| *c == 0)) else { return Ok(None) };
            at += n + 1;
        }
    }
    at += if flags & 2 != 0 { 2 } else { 0 };
    Ok((at <= b.len()).then_some(at))
}
/// „deflate“ heißt zlib, manche Server schicken es aber ohne dessen Kopf
fn zlib_head(b: &[u8]) -> Option<usize> {
    let (a, c) = (*b.first()?, *b.get(1)?);
    Some(if a & 0x0F == 8 && (a as u32 * 256 + c as u32) % 31 == 0 { 2 } else { 0 })
}

// ---- Cookies -----------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    /// gilt nur für genau diesen Rechner
    exact: bool,
    path: String,
    secure: bool,
    http_only: bool,
    /// Sekunden seit 1970; `None`: bis zum Ende der Sitzung
    until: Option<u64>,
}
#[derive(Default)]
pub(super) struct Jar(Vec<Cookie>);
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn within(host: &str, domain: &str) -> bool {
    let (host, domain) = (host.to_ascii_lowercase(), domain.to_ascii_lowercase());
    host == domain || (host.ends_with(&format!(".{domain}")) && host.parse::<std::net::IpAddr>().is_err())
}
impl Jar {
    /// Zeile Set-Cookie. Mit `script` kommt sie vom Programm und darf HttpOnly weder setzen noch ersetzen.
    pub fn set(&mut self, t: &Target, line: &str, script: bool) -> bool {
        let mut parts = line.split(';');
        let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { return false };
        let path = t.path.split('?').next().unwrap_or("/");
        let mut c = Cookie {
            name: name.trim().into(),
            value: value.trim().into(),
            domain: t.host.clone(),
            exact: true,
            path: path[..path.rfind('/').unwrap_or(0).max(1)].into(),
            secure: false,
            http_only: false,
            until: None,
        };
        let mut age = None;
        for p in parts {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let v = v.trim();
            match &k.trim().to_ascii_lowercase()[..] {
                "domain" if !v.trim_start_matches('.').is_empty() => {
                    c.domain = v.trim_start_matches('.').into();
                    c.exact = false;
                }
                "path" if v.starts_with('/') => c.path = v.into(),
                "secure" => c.secure = true,
                "httponly" => c.http_only = true,
                "expires" => c.until = parse_date(v),
                "max-age" => age = v.parse::<i64>().ok(),
                _ => {}
            }
        }
        if let Some(a) = age {
            c.until = Some(if a <= 0 { 0 } else { now().saturating_add(a as u64) });
        }
        // Für fremde Bereiche und ganze Endungen (`com`) gilt kein Cookie
        let foreign = !within(&t.host, &c.domain) || (!c.exact && !c.domain.contains('.') && c.domain != t.host);
        if c.name.is_empty() || foreign || (script && c.http_only) || (c.secure && !t.tls) {
            return false;
        }
        let same = |o: &Cookie| o.name == c.name && o.domain.eq_ignore_ascii_case(&c.domain) && o.path == c.path;
        if script && self.0.iter().any(|o| same(o) && o.http_only) {
            return false;
        }
        self.0.retain(|o| !same(o));
        if c.until.is_none_or(|u| u > now()) {
            self.0.push(c);
        }
        true
    }
    /// Cookies ohne Ablaufdatum vergessen
    pub fn end_session(&mut self) {
        self.0.retain(|c| c.until.is_some());
    }
    /// Zeile Cookie für einen Abruf; `script`: ohne die mit HttpOnly
    pub fn line(&self, t: &Target, script: bool) -> Option<String> {
        let path = t.path.split('?').next().unwrap_or("/");
        let fits = |c: &&Cookie| {
            let place = if c.exact { c.domain.eq_ignore_ascii_case(&t.host) } else { within(&t.host, &c.domain) };
            let deep = path == c.path || (path.starts_with(&c.path) && (c.path.ends_with('/') || path[c.path.len()..].starts_with('/')));
            place && deep && (t.tls || !c.secure) && !(script && c.http_only) && c.until.is_none_or(|u| u > now())
        };
        let mut v: Vec<&Cookie> = self.0.iter().filter(fits).collect();
        v.sort_by_key(|c| std::cmp::Reverse(c.path.len())); // genauere Pfade zuerst
        (!v.is_empty()).then(|| v.iter().map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; "))
    }
}
/// Zeitangabe für ein Kopffeld; `None` bei einer unmöglichen SYSTEMTIME
pub(super) fn format_date(st: &[u16; 8]) -> Option<String> {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let [y, m, wday, d, h, mi, s, _] = super::nls::ft_to_st(super::nls::st_to_ft(st)?)?;
    Some(format!("{}, {d:02} {} {y} {h:02}:{mi:02}:{s:02} GMT", DAYS[wday as usize], MONTHS[m as usize - 1]))
}
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// Zeitangabe in einer der drei erlaubten Schreibweisen (RFC 9110, Abschnitt 5.6.7), Sekunden seit 1970
pub(super) fn parse_date(s: &str) -> Option<u64> {
    let words: Vec<&str> = s.split([' ', ',', '-']).filter(|w| !w.is_empty()).collect();
    let (mut day, mut month, mut year, mut time) = (None, None, None, None);
    for w in words {
        if w.contains(':') {
            let p: Vec<u64> = w.split(':').map_while(|x| x.parse().ok()).collect();
            time = (p.len() == 3).then(|| p[0] * 3600 + p[1] * 60 + p[2]);
        } else if let Some(m) = MONTHS.iter().position(|m| w.len() >= 3 && w.is_char_boundary(3) && w[..3].eq_ignore_ascii_case(m)) {
            month = Some(m as i64 + 1);
        } else if let Ok(n) = w.parse::<i64>() {
            match (day, year) {
                (None, _) if w.len() <= 2 => day = Some(n),
                (_, None) if w.len() == 2 => year = Some(if n < 70 { 2000 + n } else { 1900 + n }),
                (_, None) => year = Some(n),
                _ => {}
            }
        }
    }
    let time = time.unwrap_or(0);
    let part = |v: i64| u16::try_from(v).ok();
    let st = [part(year?)?, part(month?)?, 0, part(day?)?, (time / 3600) as u16, (time / 60 % 60) as u16, (time % 60) as u16, 0];
    let ft = super::nls::st_to_ft(&st)?;
    (ft / 10_000_000).checked_sub(11_644_473_600) // FILETIME zählt ab 1601
}

// ---- Abruf -------------------------------------------------------------------------------------------------

/// Wann einer Weiterleitung gefolgt wird
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Follow {
    Never,
    /// nicht von https nach http
    KeepSecure,
    Always,
}
/// Zugangsdaten: Name und Passwort
pub(super) type Login = (String, String);
/// Proxy für ein Ziel: `rechner:port` und Zugangsdaten dafür
pub(super) type ProxyFor = Arc<dyn Fn(&Target) -> Option<(String, Option<Login>)> + Send + Sync>;
#[derive(Clone)]
pub(super) struct Options {
    pub limits: Limits,
    pub trust: Trust,
    pub proxy: ProxyFor,
    pub follow: Follow,
    pub max_redirects: u32,
    pub cookies: bool,
    pub keep_alive: bool,
    /// gzip (1) und deflate (2) anbieten und entpacken
    pub unpack: u32,
    pub login: Option<Login>,
    /// geht denen des Proxys selbst vor
    pub proxy_login: Option<Login>,
}
/// Eine Anfrage mit ihrer Antwort
pub(super) struct Exchange {
    pub target: Target,
    pub method: String,
    /// Felder der Anfrage vom Programm
    pub fields: Vec<(String, String)>,
    pub options: Options,
    pub cancel: Arc<Cancel>,
    pub jar: Arc<Mutex<Jar>>,
    pub head: Option<Head>,
    /// Felder, wie sie zuletzt verschickt wurden
    pub sent: String,
    pub certs: Vec<Vec<u8>>,
    conn: Option<Connection>,
    /// Gesendeter Inhalt, solange er vollständig bekannt ist (für Weiterleitungen und Wiederholung)
    body: Option<Vec<u8>>,
    reused: bool,
    rest: Rest,
    unpack: Option<Unpack>,
    /// fertig gelesene Bytes für das Programm
    ready: Vec<u8>,
    at: usize,
    keep: bool,
}
impl Exchange {
    pub fn new(target: Target, method: &str, options: Options, jar: Arc<Mutex<Jar>>, cancel: Arc<Cancel>) -> Exchange {
        Exchange {
            target,
            method: if method.is_empty() { "GET".into() } else { method.into() },
            fields: Vec::new(),
            options,
            cancel,
            jar,
            head: None,
            sent: String::new(),
            certs: Vec::new(),
            conn: None,
            body: None,
            reused: false,
            rest: Rest::Done,
            unpack: None,
            ready: Vec::new(),
            at: 0,
            keep: false,
        }
    }
    fn key(&self) -> Key {
        let t = &self.target;
        let (proxy, login) = (self.options.proxy)(t).unzip();
        let login = proxy.as_ref().and(self.options.proxy_login.clone().or(login.flatten()));
        // Über einen Proxy gehen unverschlüsselte Abrufe aller Ziele durch dieselbe Verbindung
        let trust = if t.tls { self.options.trust.clone() } else { Trust::default() };
        Key { tls: t.tls, host: t.host.clone(), port: t.port, proxy, trust, login }
    }
    /// Kopf der Anfrage; `total` ist die angekündigte Länge des Inhalts
    fn request(&self, key: &Key, total: u64) -> String {
        let t = &self.target;
        let through = !t.tls && key.proxy.is_some();
        let path = if through { t.url() } else { t.path.clone() };
        let mut s = format!("{} {path} HTTP/1.1\r\n", self.method);
        let mut add = |n: &str, v: &str| {
            if field(&self.fields, n).is_none() {
                s.push_str(&format!("{n}: {v}\r\n"));
            }
        };
        add("Host", &t.authority());
        add("Connection", if self.options.keep_alive { "Keep-Alive" } else { "close" });
        let chunked = has_word(field(&self.fields, "Transfer-Encoding"), "chunked");
        if !chunked && (total > 0 || !matches!(&self.method[..], "GET" | "HEAD" | "DELETE" | "OPTIONS" | "TRACE")) {
            add("Content-Length", &total.to_string());
        }
        let packs: Vec<&str> = [(1, "gzip"), (2, "deflate")].iter().filter(|p| self.options.unpack & p.0 != 0).map(|p| p.1).collect();
        if !packs.is_empty() {
            add("Accept-Encoding", &packs.join(", "));
        }
        if let (true, Some(l)) = (through, &key.login) {
            add("Proxy-Authorization", &basic(l));
        }
        if self.options.cookies {
            if let Some(c) = self.jar.lock().unwrap().line(t, false) {
                add("Cookie", &c);
            }
        }
        for (n, v) in &self.fields {
            s.push_str(&format!("{n}: {v}\r\n"));
        }
        s.push_str("\r\n");
        s
    }
    /// Anfrage abschicken; `body` ist der Anfang (oder alles) von `total` Bytes
    pub fn send(&mut self, body: &[u8], total: u64, note: Note) -> Result<(), Fault> {
        self.drop_response();
        self.certs.clear();
        let key = self.key();
        self.sent = self.request(&key, total);
        self.body = Some(body.to_vec());
        let mut first = bytes(&self.sent);
        first.extend_from_slice(body);
        if self.options.keep_alive {
            if let Some(mut c) = Connection::reuse(&key, self.options.limits, &self.cancel) {
                note(Event::Sending);
                if c.write(&first).is_ok() {
                    note(Event::Sent(first.len() as u32));
                    self.reused = true;
                    self.certs = c.certs.clone();
                    self.conn = Some(c);
                    return Ok(());
                }
            }
        }
        self.fresh(key, &first, note)
    }
    fn fresh(&mut self, key: Key, first: &[u8], note: Note) -> Result<(), Fault> {
        self.reused = false;
        let mut c = Connection::open(key, self.options.limits, &self.cancel, note).map_err(|e| self.cancel.explain(e))?;
        self.certs = c.certs.clone();
        if !self.certs.is_empty() {
            note(Event::Secured(&self.certs));
        }
        note(Event::Sending);
        c.write(first).map_err(|e| self.cancel.explain(e))?;
        note(Event::Sent(first.len() as u32));
        self.conn = Some(c);
        Ok(())
    }
    /// Weiterer Inhalt der Anfrage
    pub fn write(&mut self, b: &[u8]) -> Result<(), Fault> {
        const REMEMBER: usize = 1 << 20;
        self.body = self.body.take().filter(|k| k.len() + b.len() <= REMEMBER).map(|mut k| {
            k.extend_from_slice(b);
            k
        });
        let c = self.conn.as_mut().ok_or(CONNECTION)?;
        c.write(b).map_err(|e| self.cancel.explain(e))
    }
    /// Antwort abwarten, Weiterleitungen folgen
    pub fn receive(&mut self, note: Note) -> Result<(), Fault> {
        let mut hops = 0;
        let mut tried_login = false;
        loop {
            note(Event::Receiving);
            let head = match self.read_head() {
                // Der Server hat die ruhende Verbindung im selben Augenblick geschlossen: einmal neu
                Err(CONNECTION) if self.reused && self.body.is_some() && !self.cancel.is_set() => {
                    let body = self.body.clone().unwrap_or_default();
                    let mut first = bytes(&self.sent);
                    first.extend_from_slice(&body);
                    self.fresh(self.key(), &first, note)?;
                    self.read_head()
                }
                r => r,
            };
            let head = head.map_err(|e| self.cancel.explain(e))?;
            note(Event::Received(head.raw().len() as u32 + 2));
            if self.options.cookies {
                let mut jar = self.jar.lock().unwrap();
                for (_, v) in head.fields.iter().filter(|f| f.0.eq_ignore_ascii_case("Set-Cookie")) {
                    jar.set(&self.target, v, false);
                }
            }
            self.expect_body(&head);
            let (status, link) = (head.status, head.get("Location").map(str::to_string));
            let asks = head.get("WWW-Authenticate").is_some_and(|a| a.trim_start().to_ascii_lowercase().starts_with("basic"));
            self.head = Some(head);
            if status == 401 && asks && !tried_login && self.body.is_some() && field(&self.fields, "Authorization").is_none() {
                if let Some(l) = self.options.login.clone() {
                    tried_login = true;
                    self.fields.push(("Authorization".into(), basic(&l)));
                    self.again(note)?;
                    continue;
                }
            }
            let Some(link) = link.filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308)) else { return Ok(()) };
            let Some(to) = self.target.join(&link) else { return Ok(()) };
            let down = self.target.tls && !to.tls;
            if self.options.follow == Follow::Never || (down && self.options.follow == Follow::KeepSecure) {
                return Ok(());
            }
            let keep_method = matches!(status, 307 | 308) || matches!(&self.method[..], "GET" | "HEAD");
            if keep_method && self.body.is_none() {
                return Ok(()); // Der Inhalt ist nicht mehr da; das Programm sieht die Antwort selbst
            }
            hops += 1;
            if hops > self.options.max_redirects {
                return Err(REDIRECT_FAILED);
            }
            note(Event::Redirect(&to.url(), self.head.as_ref().expect("eben gesetzt")));
            if self.cancel.is_set() {
                return Err(CANCELLED);
            }
            if !keep_method {
                self.method = "GET".into();
                self.body = Some(Vec::new());
                self.fields.retain(|f| !f.0.to_ascii_lowercase().starts_with("content-") && !f.0.eq_ignore_ascii_case("Transfer-Encoding"));
            }
            // Zugangsdaten gehören dem alten Rechner
            if (&to.host, to.port, to.tls) != (&self.target.host, self.target.port, self.target.tls) {
                self.fields.retain(|f| !f.0.eq_ignore_ascii_case("Authorization") && !f.0.eq_ignore_ascii_case("Host"));
                self.options.login = None;
            }
            self.target = to;
            self.again(note)?;
        }
    }
    /// Dieselbe Anfrage an `target` wiederholen; der Rest der alten Antwort wird überlesen
    fn again(&mut self, note: Note) -> Result<(), Fault> {
        const DRAIN: usize = 1 << 20;
        let mut n = 0;
        while n < DRAIN && !matches!(self.rest, Rest::Done | Rest::UntilClose) {
            match self.pull() {
                Ok(()) => n += self.ready.len(),
                Err(_) => break,
            }
            self.ready.clear();
        }
        let body = self.body.clone().unwrap_or_default();
        self.send(&body, body.len() as u64, note)
    }
    fn read_head(&mut self) -> Result<Head, Fault> {
        let c = self.conn.as_mut().ok_or(CONNECTION)?;
        let limits = self.options.limits;
        // Der Anfang der Antwort hat eine eigene, meist längere Frist
        let _ = c.stream.socket().set_read_timeout(limits.response);
        loop {
            let h = c.head()?;
            // Zwischenmeldungen (100, 103) gehören nicht zur Antwort, der Wechsel des Protokolls schon
            if h.status >= 200 || h.status == 101 {
                let _ = c.stream.socket().set_read_timeout(limits.receive);
                return Ok(h);
            }
        }
    }
    fn expect_body(&mut self, h: &Head) {
        let length = h.get("Content-Length").and_then(|v| v.split(',').next()?.trim().parse().ok());
        let none = self.method == "HEAD" || matches!(h.status, 204 | 304) || h.status < 200;
        self.rest = match length {
            _ if none => Rest::Done,
            _ if has_word(h.get("Transfer-Encoding"), "chunked") => Rest::Chunk(None),
            Some(0) => Rest::Done,
            Some(n) => Rest::Length(n),
            None => Rest::UntilClose,
        };
        let persistent =
            if h.version == "1.0" { has_word(h.get("Connection"), "keep-alive") } else { !has_word(h.get("Connection"), "close") };
        self.keep = persistent && self.options.keep_alive && h.status != 101;
        let pack = h.get("Content-Encoding").map(|v| v.trim().to_ascii_lowercase());
        self.unpack = match pack.as_deref() {
            Some("gzip" | "x-gzip") if self.options.unpack & 1 != 0 => Some(Unpack::new(true)),
            Some("deflate") if self.options.unpack & 2 != 0 => Some(Unpack::new(false)),
            _ => None,
        };
        self.ready.clear();
        self.at = 0;
        // Nach „101“ gehört die Verbindung einem anderen Protokoll
        if h.status != 101 {
            self.finish();
        }
    }
    /// Nach dem letzten Byte: Verbindung für den nächsten Abruf aufheben
    fn finish(&mut self) {
        if !matches!(self.rest, Rest::Done) {
            return;
        }
        if let Some(c) = self.conn.take().filter(|c| self.keep && c.ahead.is_empty()) {
            self.cancel.socket.lock().unwrap().take();
            FREE.lock().unwrap().push((c, Instant::now()));
        }
    }
    /// Verbindung nach „101 Switching Protocols“
    pub fn upgrade(&mut self) -> Option<Connection> {
        let c = self.conn.take().filter(|_| self.head.as_ref().is_some_and(|h| h.status == 101))?;
        self.cancel.socket.lock().unwrap().take(); // gehört ab jetzt dem Empfänger
        let _ = c.stream.socket().set_read_timeout(None);
        Some(c)
    }
    fn drop_response(&mut self) {
        self.conn = None;
        self.head = None;
        self.rest = Rest::Done;
        self.unpack = None;
        self.ready.clear();
        self.at = 0;
    }
    /// Nächste Bytes des Inhalts nach `ready` holen
    fn pull(&mut self) -> Result<(), Fault> {
        let Some(c) = self.conn.as_mut() else {
            self.rest = Rest::Done;
            return Ok(());
        };
        if let Rest::Chunk(left @ (None | Some(0))) = self.rest {
            if left.is_some() && !c.line()?.is_empty() {
                return Err(INVALID_RESPONSE); // nach jedem Stück ein Umbruch
            }
            let l = latin(&c.line()?);
            let n = u64::from_str_radix(l.split(';').next().unwrap_or("").trim(), 16).map_err(|_| INVALID_RESPONSE)?;
            if n == 0 {
                while !c.line()?.is_empty() {} // Nachspann
                self.rest = Rest::Done;
                self.finish();
                return Ok(());
            }
            self.rest = Rest::Chunk(Some(n));
        }
        if c.ahead.is_empty() && c.more()? == 0 {
            // Vorzeitiges Ende ist nur bei „bis zum Schließen“ in Ordnung
            let ok = matches!(self.rest, Rest::UntilClose);
            self.rest = Rest::Done;
            self.keep = false;
            self.conn = None;
            return if ok { Ok(()) } else { Err(CONNECTION) };
        }
        let left = match &mut self.rest {
            Rest::Length(n) | Rest::Chunk(Some(n)) => Some(n),
            _ => None,
        };
        let take = left.as_ref().map_or(c.ahead.len(), |n| (**n).min(c.ahead.len() as u64) as usize);
        let part: Vec<u8> = c.ahead.drain(..take).collect();
        if let Some(n) = left {
            *n -= take as u64;
        }
        if matches!(self.rest, Rest::Length(0)) {
            self.rest = Rest::Done;
        }
        match &mut self.unpack {
            Some(u) => u.feed(&part, &mut self.ready)?,
            None => self.ready.extend_from_slice(&part),
        }
        self.finish();
        Ok(())
    }
    /// So viele Bytes liegen bereit; 0 erst am Ende
    pub fn available(&mut self) -> Result<usize, Fault> {
        while self.at == self.ready.len() {
            if matches!(self.rest, Rest::Done) {
                return Ok(0);
            }
            self.ready.clear();
            self.at = 0;
            self.pull().map_err(|e| self.cancel.explain(e))?;
        }
        Ok(self.ready.len() - self.at)
    }
    /// Liegt schon etwas bereit, ohne auf das Netz zu warten?
    pub fn waiting(&self) -> usize {
        self.ready.len() - self.at
    }
    /// Vom Netz kommt nichts mehr
    pub fn finished(&self) -> bool {
        self.head.is_some() && matches!(self.rest, Rest::Done)
    }
    pub fn read(&mut self, to: &mut [u8]) -> Result<usize, Fault> {
        let n = self.available()?.min(to.len());
        to[..n].copy_from_slice(&self.ready[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// Zeilen `Name: Wert` eines Programms, getrennt durch CR, LF oder beides
pub(super) fn parse_fields(s: &str) -> Option<Vec<(String, String)>> {
    let lines = s.split(['\r', '\n']).filter(|l| !l.trim().is_empty());
    lines.map(|l| l.split_once(':').map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verweise() {
        let t = Target::parse("https://a.example:8443/x/y?q=1#z").unwrap();
        assert_eq!((t.tls, &t.host[..], t.port, &t.path[..]), (true, "a.example", 8443, "/x/y?q=1"));
        let to = |l: &str| t.join(l).unwrap().url();
        assert_eq!(to("../b?c=/../d"), "https://a.example:8443/b?c=/../d");
        assert_eq!(to("/w"), "https://a.example:8443/w");
        assert_eq!(to("?n=2"), "https://a.example:8443/x/y?n=2");
        assert_eq!(to("//b.example/p"), "https://b.example/p");
        assert_eq!(to("http://c.example"), "http://c.example/");
        assert_eq!(Target::parse("http://[::1]:81/").unwrap().authority(), "[::1]:81");
    }

    #[test]
    fn cookies() {
        let t = |u: &str| Target::parse(u).unwrap();
        let mut j = Jar::default();
        let here = t("https://www.a.example/shop/cart");
        assert!(j.set(&here, "a=1", false) && j.set(&here, "b=2; Domain=.a.example; Path=/; Secure; HttpOnly", false));
        assert!(!j.set(&here, "c=3; Domain=b.example", false) && !j.set(&here, "d=4; Domain=example", false));
        assert_eq!(j.line(&here, false).as_deref(), Some("a=1; b=2"));
        assert_eq!(j.line(&here, true).as_deref(), Some("a=1"));
        assert_eq!(j.line(&t("https://x.a.example/"), false).as_deref(), Some("b=2"));
        assert_eq!(j.line(&t("http://www.a.example/shopping"), false), None);
        assert!(!j.set(&here, "b=9; Domain=a.example; Path=/", true));
        assert!(j.set(&here, "a=; Max-Age=0", false));
        assert_eq!(j.line(&here, true), None);
    }

    #[test]
    fn zeitangaben() {
        for s in ["Sun, 06 Nov 1994 08:49:37 GMT", "Sunday, 06-Nov-94 08:49:37 GMT", "Sun Nov  6 08:49:37 1994"] {
            assert_eq!(parse_date(s), Some(784_111_777), "{s}");
        }
        assert_eq!(parse_date("morgen"), None);
    }

    #[test]
    fn gepackt_in_stuecken() {
        let raw = miniz_oxide::deflate::compress_to_vec(b"hallo hallo hallo", 6);
        let mut gz = vec![0x1F, 0x8B, 8, 8, 0, 0, 0, 0, 0, 3];
        gz.extend_from_slice(b"name\0");
        gz.extend_from_slice(&raw);
        let mut u = Unpack::new(true);
        let mut out = Vec::new();
        gz.iter().for_each(|b| u.feed(&[*b], &mut out).unwrap());
        assert_eq!(out, b"hallo hallo hallo");
        let mut out = Vec::new();
        Unpack::new(false).feed(&raw, &mut out).unwrap();
        assert_eq!(out, b"hallo hallo hallo");
    }
}
