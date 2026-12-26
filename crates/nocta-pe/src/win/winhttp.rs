#![allow(non_snake_case)]
//! winhttp.dll: Abrufe über HTTP und HTTPS, sofort oder im Hintergrund, und der Proxy des Systems.
//!
//! Quellen: Microsoft-Dokumentation „Windows HTTP Services“ (die Seiten der einzelnen Funktionen, „Option
//! Flags“, „WINHTTP_STATUS_CALLBACK“, „Asynchronous Completion“), „WinHttpGetIEProxyConfigForCurrentUser“.
//! Das Protokoll selbst macht [`super::http`], WebSockets [`super::websocket`].
//!
//! Den Proxy nennen die üblichen Umgebungsvariablen (`http_proxy`, `https_proxy`, `no_proxy`, auch groß
//! geschrieben). Proxy-Skripte (PAC/WPAD), HTTP/2, Client-Zertifikate und Anmeldung mit NTLM oder Kerberos
//! gibt es noch nicht (KI-PE-059).

use super::http::{self, Cancel, Event, Exchange, Fault, Follow, Jar, Limits, Login, Options, Target, Trust};
use super::nethandle::{
    self, add_fields, text, wide, Info, Lane, ProxyChoice, Shared, Table, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_HANDLE,
    ERROR_INVALID_PARAMETER,
};
use super::websocket::Socket;
use super::weburl::{WinHttpCrackUrl, WinHttpCreateUrl};
use crate::{teb, wow};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ERROR_WINHTTP_INVALID_OPTION: u32 = 12009;
const ERROR_WINHTTP_AUTODETECTION_FAILED: u32 = 12180;
const WINHTTP_ACCESS_TYPE_NO_PROXY: u32 = 1;
const WINHTTP_ACCESS_TYPE_NAMED_PROXY: u32 = 3;
const INCORRECT_TYPE: u32 = 12018;
const INCORRECT_STATE: u32 = 12019;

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

/// Proxy des Systems für einen Abruf, mit den Zugangsdaten aus seiner Adresse
pub(super) fn system_proxy(t: &Target) -> Option<(String, Option<Login>)> {
    let proxy = env(if t.tls { "https_proxy" } else { "http_proxy" })?;
    let address = if t.host.contains(':') { format!("[{}]:{}", t.host, t.port) } else { format!("{}:{}", t.host, t.port) };
    if env("no_proxy").is_some_and(|l| bypassed(&l, &address)) {
        return None;
    }
    let p = host_port(&proxy)?;
    let login = proxy.split_once("://").map_or(&proxy[..], |x| x.1).rsplit_once('@').map(|(l, _)| {
        let (n, p) = l.split_once(':').unwrap_or((l, ""));
        (super::weburl::unescape(n), super::weburl::unescape(p))
    });
    Some((if p.contains(':') { p.to_string() } else { format!("{p}:80") }, login))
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

pub(super) fn settings() -> (Option<String>, Option<String>) {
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

// ---- Handles -----------------------------------------------------------------------------------------------

/// Zahlen wie WINHTTP_HANDLE_TYPE_…
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u32)]
enum Kind {
    Session = 1,
    Connect = 2,
    Request = 3,
    Socket = 4,
}
/// Einstellungen; ein neues Handle übernimmt die seines Elternteils
#[derive(Clone)]
struct Config {
    callback: usize,
    /// welche Meldungen der Rückruf bekommt
    mask: u32,
    context: usize,
    agent: String,
    proxy: ProxyChoice,
    /// Millisekunden: Name suchen, verbinden, senden, empfangen, Beginn der Antwort
    timeouts: [i32; 5],
    /// WINHTTP_OPTION_SECURITY_FLAGS
    security: u32,
    revocation: bool,
    /// WINHTTP_FLAG_SECURE_PROTOCOL_…
    protocols: u32,
    follow: Follow,
    max_redirects: u32,
    autologon: u32,
    /// WINHTTP_DISABLE_…
    disabled: u32,
    unpack: u32,
    login: Option<Login>,
    proxy_login: Option<Login>,
    /// WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET: Schlüssel der Anfrage
    websocket: Option<String>,
}
struct Handle {
    id: usize,
    kind: Kind,
    asynchronous: bool,
    parent: usize,
    config: Mutex<Config>,
    jar: Arc<Mutex<Jar>>,
    /// Verbindung: Rechner und Port
    place: (String, u16),
    lane: Arc<Lane>,
    cancel: Arc<Cancel>,
    /// Fehlt, solange ein Auftrag damit arbeitet
    exchange: Mutex<Option<Box<Exchange>>>,
    seen: Mutex<Seen>,
    socket: Option<Socket>,
    /// WebSocket: Senden läuft neben dem Empfangen
    sending: Arc<Lane>,
}
/// Was auch während eines Auftrags abgefragt werden darf, etwa aus dem Rückruf
#[derive(Default, Clone)]
struct Seen {
    url: String,
    method: String,
    sent: String,
    head: Option<http::Head>,
    certs: Vec<Vec<u8>>,
}
static HANDLES: Table<Handle> = Table::new();

fn find(h: usize, kind: Kind) -> Result<Arc<Handle>, u32> {
    let o = HANDLES.get(h).ok_or(ERROR_INVALID_HANDLE)?;
    if o.kind == kind {
        Ok(o)
    } else {
        Err(INCORRECT_TYPE)
    }
}
fn answer(r: Result<(), u32>) -> i32 {
    if let Err(e) = r {
        teb::set_last_error(e);
        return 0;
    }
    teb::set_last_error(0);
    1
}
/// Wie bei [`answer`] steht nach einem Erfolg 0 im letzten Fehler. Office fragt ihn auch dann ab, wenn es ein Handle
/// bekommen hat, und hält einen alten Wert sonst für einen Fehler dieses Aufrufs.
fn answer_handle(r: Result<usize, u32>) -> usize {
    let (h, e) = r.map_or_else(|e| (0, e), |h| (h, 0));
    teb::set_last_error(e);
    h
}

const RESOLVING_NAME: u32 = 0x1;
const NAME_RESOLVED: u32 = 0x2;
const CONNECTING: u32 = 0x4;
const CONNECTED: u32 = 0x8;
const SENDING: u32 = 0x10;
const SENT: u32 = 0x20;
const RECEIVING: u32 = 0x40;
const RECEIVED: u32 = 0x80;
const HANDLE_CREATED: u32 = 0x400;
const HANDLE_CLOSING: u32 = 0x800;
const REDIRECT: u32 = 0x4000;
const SECURE_FAILURE: u32 = 0x1_0000;
const HEADERS_AVAILABLE: u32 = 0x2_0000;
const DATA_AVAILABLE: u32 = 0x4_0000;
const READ_COMPLETE: u32 = 0x8_0000;
const WRITE_COMPLETE: u32 = 0x10_0000;
const REQUEST_ERROR: u32 = 0x20_0000;
const SENDREQUEST_COMPLETE: u32 = 0x40_0000;
const CLOSE_COMPLETE: u32 = 0x200_0000;
const SHUTDOWN_COMPLETE: u32 = 0x400_0000;
/// Nummern der Funktionen in WINHTTP_ASYNC_RESULT (API_…)
const API_RECEIVE_RESPONSE: usize = 1;
const API_QUERY_DATA_AVAILABLE: usize = 2;
const API_READ_DATA: usize = 3;
const API_WRITE_DATA: usize = 4;
const API_SEND_REQUEST: usize = 5;

impl Handle {
    fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }
    /// Rückruf des Programms, wenn es diese Meldung haben will
    fn tell(&self, status: u32, info: usize, n: u32) {
        let (f, context) = {
            let c = self.config.lock().unwrap();
            (if c.mask & status != 0 { c.callback } else { 0 }, c.context)
        };
        if f != 0 {
            // SAFETY: vom Programm angemeldete Funktion mit dieser Form; `info` lebt, bis sie zurückkehrt
            unsafe { wow::call_app(f, &[self.id, context, status as usize, info, n as usize]) };
        }
    }
    fn tell_text(&self, status: u32, s: &str) {
        self.tell(status, Shared::wide(s).at(), s.encode_utf16().count() as u32 + 1);
    }
    fn tell_number(&self, status: u32, v: u32) {
        self.tell(status, Shared::dword(v).at(), 4);
    }
    fn tell_error(&self, api: usize, error: u32) {
        let (r, n) = Shared::result(api, error);
        self.tell(REQUEST_ERROR, r.at(), n);
    }
    /// Fortschritt eines Abrufs melden
    fn note(&self, e: Event) {
        match e {
            Event::Resolving(s) => self.tell_text(RESOLVING_NAME, s),
            Event::Resolved(s) => self.tell_text(NAME_RESOLVED, s),
            Event::Connecting(s) => self.tell_text(CONNECTING, s),
            Event::Connected(s) => self.tell_text(CONNECTED, s),
            Event::Sending => self.tell(SENDING, 0, 0),
            Event::Sent(n) => self.tell_number(SENT, n),
            Event::Receiving => self.tell(RECEIVING, 0, 0),
            Event::Received(n) => self.tell_number(RECEIVED, n),
            Event::Redirect(url, head) => {
                self.seen.lock().unwrap().head = Some(head.clone());
                self.tell_text(REDIRECT, url);
            }
            Event::Secured(certs) => self.seen.lock().unwrap().certs = certs.to_vec(),
            Event::Secure(code) => self.tell_number(SECURE_FAILURE, secure_flags(code)),
        }
    }
    /// Mit dem Abruf arbeiten. Er ist so lange herausgenommen, damit Rückrufe das Handle benutzen können.
    fn with_exchange<R>(&self, f: impl FnOnce(&mut Exchange) -> Result<R, u32>) -> Result<R, u32> {
        let mut x = self.exchange.lock().unwrap().take().ok_or(INCORRECT_STATE)?;
        let r = f(&mut x);
        let seen =
            Seen { url: x.target.url(), method: x.method.clone(), sent: x.sent.clone(), head: x.head.clone(), certs: x.certs.clone() };
        *self.seen.lock().unwrap() = seen;
        *self.exchange.lock().unwrap() = Some(x);
        r
    }
    /// Auftrag ausführen: gleich oder, bei einer Sitzung im Hintergrund, hintereinander in einem anderen
    /// Thread. `done` meldet dann das Ergebnis; sonst bekommt es der Aufrufer.
    fn run<R: 'static>(
        self: &Arc<Handle>,
        api: usize,
        work: impl FnOnce(&Handle, &mut Exchange) -> Result<R, Fault> + Send + 'static,
        done: impl FnOnce(&Handle, R) + Send + 'static,
    ) -> Result<Option<R>, u32> {
        if !self.asynchronous {
            return self.with_exchange(|x| work(self, x)).map(Some);
        }
        let me = self.clone();
        self.lane.push(move || {
            let r = if me.cancel.is_set() { Err(http::CANCELLED) } else { me.with_exchange(|x| work(&me, x)) };
            match r {
                Ok(r) => done(&me, r),
                Err(e) => me.tell_error(api, e),
            }
        });
        Ok(None)
    }
}
/// WINHTTP_CALLBACK_STATUS_FLAG_…
fn secure_flags(code: u32) -> u32 {
    use super::schannel as s;
    match code {
        0x8009_2010 => 0x4,               // widerrufen
        0x8009_2012 | 0x8009_2013 => 0x1, // Sperrliste fehlt oder ist nicht erreichbar
        s::SEC_E_UNTRUSTED_ROOT => 0x8,
        s::SEC_E_WRONG_PRINCIPAL => 0x10,
        s::SEC_E_CERT_EXPIRED => 0x20,
        s::SEC_E_CERT_UNKNOWN => 0x2,
        _ => 0x8000_0000,
    }
}
fn create(kind: Kind, asynchronous: bool, parent: usize, config: Config, fill: impl FnOnce(&mut Handle)) -> usize {
    let o = HANDLES.add(|id| {
        let mut h = Handle {
            id,
            kind,
            asynchronous,
            parent,
            config: Mutex::new(config),
            jar: Arc::default(),
            place: (String::new(), 0),
            lane: Arc::default(),
            cancel: Arc::default(),
            exchange: Mutex::new(None),
            seen: Mutex::default(),
            socket: None,
            sending: Arc::default(),
        };
        fill(&mut h);
        h
    });
    // Gemeldet wird beim Elternteil, denn das Programm kennt das neue Handle noch nicht
    if let Some(p) = HANDLES.get(parent) {
        p.tell(HANDLE_CREATED, Shared::bytes(&o.id.to_le_bytes()).at(), wow::ptr_size() as u32);
    }
    o.id
}

unsafe extern "win64" fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> usize {
    const ASYNC: u32 = 0x1000_0000;
    let proxy = ProxyChoice::new(access, text(proxy, u32::MAX, false), text(bypass, u32::MAX, false));
    if !matches!(access, 0 | 1 | 3 | 4) || matches!(&proxy, ProxyChoice::Named { list, .. } if list.is_empty()) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let config = Config {
        callback: 0,
        mask: 0,
        context: 0,
        agent: text(agent, u32::MAX, false),
        proxy,
        timeouts: [0, 60_000, 30_000, 30_000, 90_000],
        security: 0,
        revocation: false,
        protocols: 0x2800, // TLS 1.2 und 1.3
        follow: Follow::KeepSecure,
        max_redirects: 10,
        autologon: 0, // MEDIUM, die Vorgabe
        disabled: 0,
        unpack: 0,
        login: None,
        proxy_login: None,
        websocket: None,
    };
    create(Kind::Session, flags & ASYNC != 0, 0, config, |_| ())
}
unsafe extern "win64" fn WinHttpConnect(session: usize, server: *const u16, port: u16, _reserved: u32) -> usize {
    answer_handle((|| {
        let s = find(session, Kind::Session)?;
        let host = text(server, u32::MAX, false);
        if host.is_empty() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        if host.contains(['/', '@', ' ', '?', '#']) {
            return Err(http::INVALID_URL);
        }
        let host = host.trim_matches(['[', ']']).to_string();
        Ok(create(Kind::Connect, s.asynchronous, s.id, s.config(), |h| (h.place, h.jar) = ((host, port), s.jar.clone())))
    })())
}
unsafe extern "win64" fn WinHttpOpenRequest(
    connect: usize,
    verb: *const u16,
    object: *const u16,
    _version: *const u16,
    referrer: *const u16,
    accept: *const u8,
    flags: u32,
) -> usize {
    const SECURE: u32 = 0x0080_0000;
    const REFRESH: u32 = 0x100;
    const ESCAPE_DISABLE: u32 = 0x40;
    const ESCAPE_DISABLE_QUERY: u32 = 0x80;
    answer_handle((|| {
        let c = find(connect, Kind::Connect)?;
        let tls = flags & SECURE != 0;
        let port = match c.place.1 {
            0 if tls => 443,
            0 => 80,
            p => p,
        };
        let path = text(object, u32::MAX, false);
        let path = path.split('#').next().unwrap_or("");
        let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        let (p, q) = path.split_at(path.find('?').unwrap_or(path.len()));
        let p = if flags & ESCAPE_DISABLE != 0 { p.to_string() } else { super::weburl::escape(p) };
        let q = if flags & (ESCAPE_DISABLE | ESCAPE_DISABLE_QUERY) != 0 { q.to_string() } else { super::weburl::escape(q) };
        let target = Target { tls, host: c.place.0.clone(), port, path: p + &q };
        let mut fields = Vec::new();
        let types = nethandle::list(accept);
        if !types.is_empty() {
            fields.push(("Accept".to_string(), types.join(", ")));
        }
        let from = text(referrer, u32::MAX, false);
        if !from.is_empty() {
            fields.push(("Referer".into(), from));
        }
        if flags & REFRESH != 0 {
            fields.push(("Pragma".into(), "no-cache".into()));
        }
        let config = c.config();
        let verb = text(verb, u32::MAX, false);
        Ok(create(Kind::Request, c.asynchronous, c.id, config.clone(), |h| {
            h.jar = c.jar.clone();
            let mut x = Exchange::new(target, &verb, options(&config), h.jar.clone(), h.cancel.clone());
            x.fields = fields;
            *h.seen.lock().unwrap() = Seen { url: x.target.url(), method: x.method.clone(), ..Seen::default() };
            h.exchange = Mutex::new(Some(Box::new(x)));
        }))
    })())
}
fn options(c: &Config) -> Options {
    let time = |i: usize| (c.timeouts[i] > 0).then(|| Duration::from_millis(c.timeouts[i] as u64));
    // SECURITY_FLAG_IGNORE_… in den Zahlen der Zertifikatsprüfung
    let ignore = [(0x100, 0x10), (0x200, 0x20), (0x2000, 0x1)].iter().filter(|b| c.security & b.0 != 0).map(|b| b.1).sum();
    Options {
        limits: Limits { connect: time(1), send: time(2), receive: time(3), response: time(4) },
        trust: Trust {
            ignore,
            any_name: c.security & 0x1000 != 0,
            revocation: c.revocation,
            no_tls12: c.protocols & 0x800 == 0,
            no_tls13: c.protocols & 0x2000 == 0,
        },
        proxy: c.proxy.chooser(),
        follow: if c.disabled & 2 != 0 { Follow::Never } else { c.follow },
        max_redirects: c.max_redirects,
        cookies: c.disabled & 1 == 0,
        keep_alive: c.disabled & 8 == 0,
        unpack: c.unpack,
        login: c.login.clone().filter(|_| c.disabled & 4 == 0),
        proxy_login: c.proxy_login.clone(),
    }
}
/// Ein geschlossenes Handle ist sofort ungültig. Ein laufender Auftrag bricht ab und meldet das noch, danach
/// kommt als Letztes HANDLE_CLOSING.
extern "win64" fn WinHttpCloseHandle(h: usize) -> i32 {
    let Some(o) = HANDLES.remove(h) else { return answer(Err(ERROR_INVALID_HANDLE)) };
    o.cancel.cancel();
    if let Some(s) = &o.socket {
        s.cancel();
    }
    let (lane, sending) = (o.lane.clone(), o.sending.clone());
    let bye = move || o.tell(HANDLE_CLOSING, Shared::bytes(&o.id.to_le_bytes()).at(), wow::ptr_size() as u32);
    // Nach dem letzten Auftrag beider Reihen
    sending.last(move || lane.last(bye));
    answer(Ok(()))
}
unsafe extern "win64" fn WinHttpAddRequestHeaders(request: usize, headers: *const u16, n: u32, modifiers: u32) -> i32 {
    let new = text(headers, n, false);
    answer(find(request, Kind::Request).and_then(|r| r.with_exchange(|x| add_fields(&mut x.fields, &new, modifiers))))
}

// ---- Abruf -------------------------------------------------------------------------------------------------

unsafe extern "win64" fn WinHttpSendRequest(
    request: usize,
    headers: *const u16,
    n: u32,
    body: *const u8,
    body_len: u32,
    total: u32,
    context: usize,
) -> i32 {
    const ADD: u32 = 0x2000_0000;
    answer((|| {
        let r = find(request, Kind::Request)?;
        let new = text(headers, n, false);
        let config = {
            let mut c = r.config.lock().unwrap();
            if context != 0 {
                c.context = context;
            }
            c.clone()
        };
        r.with_exchange(|x| {
            add_fields(&mut x.fields, &new, ADD)?;
            x.options = options(&config);
            Ok(())
        })?;
        let data = if body.is_null() { &[][..] } else { std::slice::from_raw_parts(body, body_len as usize) };
        let (at, data) = (body as usize, data.to_vec());
        let total = (total as u64).max(data.len() as u64);
        let sent = data.len() as u32;
        let work = move |h: &Handle, x: &mut Exchange| {
            if !config.agent.is_empty() && http::field(&x.fields, "User-Agent").is_none() {
                x.fields.push(("User-Agent".into(), config.agent));
            }
            if let Some(key) = &config.websocket {
                let all = format!("Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}");
                add_fields(&mut x.fields, &all, 0xA000_0000)?;
            }
            x.send(&data, total, &|e| h.note(e))
        };
        r.run(API_SEND_REQUEST, work, move |h, ()| h.tell(SENDREQUEST_COMPLETE, if sent == 0 { 0 } else { at }, sent)).map(|_| ())
    })())
}
unsafe extern "win64" fn WinHttpWriteData(request: usize, data: *const u8, n: u32, written: *mut u32) -> i32 {
    answer((|| {
        let r = find(request, Kind::Request)?;
        if data.is_null() && n != 0 {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let data = if n == 0 { Vec::new() } else { std::slice::from_raw_parts(data, n as usize).to_vec() };
        let done = r.run(API_WRITE_DATA, move |_, x| x.write(&data), move |h, ()| h.tell_number(WRITE_COMPLETE, n))?;
        if done.is_some() && !written.is_null() {
            written.write_unaligned(n);
        }
        Ok(())
    })())
}
extern "win64" fn WinHttpReceiveResponse(request: usize, _reserved: usize) -> i32 {
    answer(
        find(request, Kind::Request).and_then(|r| {
            r.run(API_RECEIVE_RESPONSE, |h, x| x.receive(&|e| h.note(e)), |h, ()| h.tell(HEADERS_AVAILABLE, 0, 0)).map(|_| ())
        }),
    )
}
unsafe extern "win64" fn WinHttpQueryDataAvailable(request: usize, n: *mut u32) -> i32 {
    answer((|| {
        let r = find(request, Kind::Request)?;
        let work = |_: &Handle, x: &mut Exchange| {
            if x.head.is_none() {
                return Err(INCORRECT_STATE);
            }
            x.available()
        };
        let have = r.run(API_QUERY_DATA_AVAILABLE, work, |h, n| h.tell_number(DATA_AVAILABLE, n as u32))?;
        if let Some(have) = have.filter(|_| !n.is_null()) {
            n.write_unaligned(have as u32);
        }
        Ok(())
    })())
}
unsafe extern "win64" fn WinHttpReadData(request: usize, buf: usize, n: u32, read: *mut u32) -> i32 {
    answer((|| {
        let r = find(request, Kind::Request)?;
        if buf == 0 && n != 0 {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let work = move |_: &Handle, x: &mut Exchange| {
            if x.head.is_none() {
                return Err(INCORRECT_STATE);
            }
            if n == 0 {
                return Ok(0);
            }
            // SAFETY: Der Puffer gehört laut Vertrag bis zum Ende des Auftrags uns
            x.read(unsafe { std::slice::from_raw_parts_mut(buf as *mut u8, n as usize) })
        };
        let have = r.run(API_READ_DATA, work, move |h, n| h.tell(READ_COMPLETE, buf, n as u32))?;
        if let Some(have) = have.filter(|_| !read.is_null()) {
            read.write_unaligned(have as u32);
        }
        Ok(())
    })())
}
unsafe extern "win64" fn WinHttpQueryHeaders(
    request: usize,
    level: u32,
    name: *const u16,
    buf: *mut u8,
    n: *mut u32,
    index: *mut u32,
) -> i32 {
    answer((|| {
        let r = find(request, Kind::Request)?;
        if n.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let seen = r.seen.lock().unwrap().clone();
        if seen.head.is_none() && level & 0x8000_0000 == 0 {
            return Err(INCORRECT_STATE);
        }
        let mut i = if index.is_null() { 0 } else { index.read_unaligned() };
        let info = nethandle::query(level, &text(name, u32::MAX, false), &seen.sent, &seen.method, seen.head.as_ref(), &mut i)?;
        match info {
            Info::Number(v) if level & 0x2000_0000 != 0 => put(buf, n, &(v as u32).to_le_bytes())?,
            Info::Number(v) => put(buf, n, &v.to_le_bytes())?,
            Info::Time(t) => put(buf, n, &t.map(u16::to_le_bytes).concat())?,
            Info::Text(s) => put_text(buf, n, &s)?,
        }
        if !index.is_null() {
            index.write_unaligned(i);
        }
        Ok(())
    })())
}
/// Feste Daten in den Puffer des Programms; reicht er nicht, steht danach die nötige Größe in `n`
unsafe fn put(buf: *mut u8, n: *mut u32, data: &[u8]) -> Result<(), u32> {
    let room = n.read_unaligned() as usize;
    n.write_unaligned(data.len() as u32);
    if buf.is_null() || room < data.len() {
        return Err(ERROR_INSUFFICIENT_BUFFER);
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
    Ok(())
}
/// Text mit Endnull; bei Erfolg zählt `n` ohne sie, sonst mit
unsafe fn put_text(buf: *mut u8, n: *mut u32, s: &str) -> Result<(), u32> {
    let data: Vec<u8> = wide(s).iter().flat_map(|c| c.to_le_bytes()).collect();
    put(buf, n, &data)?;
    n.write_unaligned(data.len() as u32 - 2);
    Ok(())
}

// ---- Einstellungen -----------------------------------------------------------------------------------------

const RESOLVE_TIMEOUT: u32 = 2;
const RESPONSE_TIMEOUT: u32 = 7;
const HANDLE_TYPE: u32 = 9;
const PARENT_HANDLE: u32 = 21;
const SECURITY_FLAGS: u32 = 31;
const URL: u32 = 34;
const PROXY: u32 = 38;
const USER_AGENT: u32 = 41;
const CONTEXT_VALUE: u32 = 45;
const CLIENT_CERT_CONTEXT: u32 = 47;
const DISABLE_FEATURE: u32 = 63;
const AUTOLOGON_POLICY: u32 = 77;
const SERVER_CERT_CONTEXT: u32 = 78;
const ENABLE_FEATURE: u32 = 79;
const CONFIGURE_PASSPORT_AUTH: u32 = 83;
const SECURE_PROTOCOLS: u32 = 84;
const REDIRECT_POLICY: u32 = 88;
const MAX_REDIRECTS: u32 = 89;
const UPGRADE_TO_WEB_SOCKET: u32 = 114;
const DECOMPRESSION: u32 = 118;
const HTTP_PROTOCOL_USED: u32 = 134;
const USERNAME: u32 = 0x1000;
const PROXY_PASSWORD: u32 = 0x1003;

/// Stelle in [`Config::timeouts`] zu einer Einstellung; 4 (Zahl der Versuche) gehört nicht dazu
fn timeout_at(option: u32) -> Option<usize> {
    [RESOLVE_TIMEOUT, 3, 5, 6, RESPONSE_TIMEOUT].iter().position(|o| *o == option)
}
unsafe extern "win64" fn WinHttpSetOption(h: usize, option: u32, value: *const u8, n: u32) -> i32 {
    answer((|| {
        // Ohne Handle gelten Einstellungen für den ganzen Prozess; davon kennen wir keine
        let o = if h == 0 { return Err(ERROR_WINHTTP_INVALID_OPTION) } else { HANDLES.get(h).ok_or(ERROR_INVALID_HANDLE)? };
        let number = || if n < 4 || value.is_null() { Err(ERROR_INSUFFICIENT_BUFFER) } else { Ok((value as *const u32).read_unaligned()) };
        // Texte zählen in Zeichen
        let string = || text(value as *const u16, n, true).trim_end_matches('\0').to_string();
        let mut c = o.config.lock().unwrap();
        match option {
            _ if timeout_at(option).is_some() => c.timeouts[timeout_at(option).expect("eben geprüft")] = number()? as i32,
            SECURITY_FLAGS if number()? & !0x3300 != 0 => return Err(ERROR_INVALID_PARAMETER),
            SECURITY_FLAGS => c.security = number()?,
            PROXY => {
                let ps = wow::ptr_size();
                if value.is_null() || (n as usize) < 3 * ps {
                    return Err(ERROR_INSUFFICIENT_BUFFER);
                }
                let at = |i: usize| text(wow::get_ptr(value.add(i * ps)) as *const u16, u32::MAX, false);
                c.proxy = ProxyChoice::new((value as *const u32).read_unaligned(), at(1), at(2));
            }
            USER_AGENT => c.agent = string(),
            CONTEXT_VALUE if (n as usize) < wow::ptr_size() || value.is_null() => return Err(ERROR_INSUFFICIENT_BUFFER),
            CONTEXT_VALUE => c.context = wow::get_ptr(value),
            // Ausdrücklich ohne Zertifikat: das ist, was wir ohnehin tun
            CLIENT_CERT_CONTEXT if value.is_null() => {}
            DISABLE_FEATURE => c.disabled |= number()?,
            ENABLE_FEATURE => c.revocation |= number()? & 1 != 0,
            SECURE_PROTOCOLS => c.protocols = number()?,
            REDIRECT_POLICY => {
                c.follow = match number()? {
                    0 => Follow::Never,
                    1 => Follow::KeepSecure,
                    2 => Follow::Always,
                    _ => return Err(ERROR_INVALID_PARAMETER),
                }
            }
            MAX_REDIRECTS => c.max_redirects = number()?,
            // Passport 1.4 spricht Nocta nicht: Verlangt ein Server es, bekommt das Programm dessen Antwort 302 oder 401
            // unverändert (KI-PE-059). Office schaltet es bei jeder Sitzung ein und gibt sonst auf.
            // Nur gemerkt: Mit dem Windows-Konto meldet Nocta niemanden von allein an
            AUTOLOGON_POLICY if number()? > 2 => return Err(ERROR_INVALID_PARAMETER),
            AUTOLOGON_POLICY => c.autologon = number()?,
            CONFIGURE_PASSPORT_AUTH => {
                number()?;
            }
            DECOMPRESSION => c.unpack = number()? & 3,
            UPGRADE_TO_WEB_SOCKET if o.kind != Kind::Request => return Err(INCORRECT_TYPE),
            UPGRADE_TO_WEB_SOCKET => c.websocket = Some(super::websocket::key().ok_or(12004u32)?),
            USERNAME..=PROXY_PASSWORD => {
                let s = string();
                let c = &mut *c;
                let l = if option < USERNAME + 2 { &mut c.login } else { &mut c.proxy_login }.get_or_insert_with(Default::default);
                *(if option % 2 == 0 { &mut l.0 } else { &mut l.1 }) = s;
            }
            // Hinweise ohne sichtbare Folge: Versuche beim Verbinden, Puffergrößen, Vorrang, Fassung, Codepage,
            // Zahl der Verbindungen, Zahl der Threads, Grenzen, Aufrufart der Meldungen, WebSocket-Puffer
            4 | 12 | 13 | 58 | 59 | 68 | 73 | 74 | 80 | 90 | 91 | 92 | 110 | 111 | 115 | 116 | 122 | 123 | 128 => {}
            _ => return Err(ERROR_WINHTTP_INVALID_OPTION),
        }
        Ok(())
    })())
}
unsafe extern "win64" fn WinHttpQueryOption(h: usize, option: u32, buf: *mut u8, n: *mut u32) -> i32 {
    answer((|| {
        if n.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let o = HANDLES.get(h).ok_or(ERROR_INVALID_HANDLE)?;
        let c = o.config();
        let seen = o.seen.lock().unwrap().clone();
        let ps = wow::ptr_size();
        let secured = !seen.certs.is_empty();
        let number = match option {
            _ if timeout_at(option).is_some() => c.timeouts[timeout_at(option).expect("eben geprüft")] as u32,
            HANDLE_TYPE => o.kind as u32,
            // SECURITY_FLAG_SECURE, dazu starke Verschlüsselung (andere vereinbaren wir nicht)
            SECURITY_FLAGS => c.security | if secured { 0x2000_0001 } else { 0 },
            36 if secured => 128, // SECURITY_KEY_BITNESS
            36 => 0,
            REDIRECT_POLICY => c.follow as u32,
            MAX_REDIRECTS => c.max_redirects,
            AUTOLOGON_POLICY => c.autologon,
            HTTP_PROTOCOL_USED => 0, // HTTP/1.1
            PARENT_HANDLE => return put(buf, n, &o.parent.to_le_bytes()[..ps]),
            CONTEXT_VALUE => return put(buf, n, &c.context.to_le_bytes()[..ps]),
            URL if o.kind == Kind::Request => return put_text(buf, n, &seen.url),
            URL => return Err(INCORRECT_TYPE),
            USER_AGENT => return put_text(buf, n, &c.agent),
            PROXY => {
                if buf.is_null() || (n.read_unaligned() as usize) < 3 * ps {
                    return put(std::ptr::null_mut(), n, &[0; 24][..3 * ps]);
                }
                let (access, list, bypass) = match c.proxy {
                    ProxyChoice::System => (0, None, None),
                    ProxyChoice::None => (1, None, None),
                    ProxyChoice::Named { list, bypass } => (3, Some(list), Some(bypass).filter(|b| !b.is_empty())),
                };
                (buf as *mut u32).write_unaligned(access);
                put_string(buf.add(ps), list);
                put_string(buf.add(2 * ps), bypass);
                n.write_unaligned(3 * ps as u32);
                return Ok(());
            }
            SERVER_CERT_CONTEXT => {
                let Some(cert) = seen.certs.first() else { return Err(INCORRECT_STATE) };
                if buf.is_null() || (n.read_unaligned() as usize) < ps {
                    return put(std::ptr::null_mut(), n, &[0; 8][..ps]);
                }
                // Das Programm gibt ihn mit CertFreeCertificateContext frei; die Kette liegt in seinem Speicher
                let ctx = super::certstore::context_in(cert.clone(), super::certstore::new_store(seen.certs.clone()), 0);
                return put(buf, n, &ctx.to_le_bytes()[..ps]);
            }
            _ => return Err(ERROR_WINHTTP_INVALID_OPTION),
        };
        put(buf, n, &number.to_le_bytes())
    })())
}
extern "win64" fn WinHttpSetTimeouts(h: usize, resolve: i32, connect: i32, send: i32, receive: i32) -> i32 {
    answer((|| {
        let o = HANDLES.get(h).ok_or(ERROR_INVALID_HANDLE)?;
        if [resolve, connect, send, receive].iter().any(|t| *t < -1) {
            return Err(ERROR_INVALID_PARAMETER);
        }
        o.config.lock().unwrap().timeouts[..4].copy_from_slice(&[resolve, connect, send, receive]);
        Ok(())
    })())
}
extern "win64" fn WinHttpSetStatusCallback(h: usize, f: usize, mask: u32, _reserved: usize) -> usize {
    let Some(o) = HANDLES.get(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return usize::MAX; // WINHTTP_INVALID_STATUS_CALLBACK
    };
    let mut c = o.config.lock().unwrap();
    c.mask = mask;
    std::mem::replace(&mut c.callback, f)
}
/// Zugangsdaten setzen. Verschickt werden sie nur mit Basic, das einzige Verfahren, das wir können.
unsafe extern "win64" fn WinHttpSetCredentials(
    request: usize,
    targets: u32,
    scheme: u32,
    user: *const u16,
    password: *const u16,
    _params: usize,
) -> i32 {
    const PROXY_TARGET: u32 = 1;
    const BASIC: u32 = 1;
    answer((|| {
        let r = find(request, Kind::Request)?;
        if scheme != BASIC || user.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let login = Some((text(user, u32::MAX, false), text(password, u32::MAX, false)));
        let mut c = r.config.lock().unwrap();
        *(if targets == PROXY_TARGET { &mut c.proxy_login } else { &mut c.login }) = login;
        Ok(())
    })())
}
/// Welche Anmeldeverfahren der Server (Status 401) oder der Proxy (407) anbietet
unsafe extern "win64" fn WinHttpQueryAuthSchemes(request: usize, supported: *mut u32, first: *mut u32, target: *mut u32) -> i32 {
    answer((|| {
        let r = find(request, Kind::Request)?;
        if supported.is_null() || first.is_null() || target.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let head = r.seen.lock().unwrap().head.clone().ok_or(INCORRECT_STATE)?;
        let (field, who) = match head.status {
            401 => ("WWW-Authenticate", 0),
            407 => ("Proxy-Authenticate", 1),
            _ => return Err(INCORRECT_STATE),
        };
        let number = |v: &str| {
            let name = v.trim().split([' ', ',']).next().unwrap_or("").to_ascii_lowercase();
            [("basic", 1), ("ntlm", 2), ("passport1.4", 4), ("digest", 8), ("negotiate", 16)].iter().find(|s| s.0 == name).map(|s| s.1)
        };
        let all: Vec<u32> = head.fields.iter().filter(|f| f.0.eq_ignore_ascii_case(field)).filter_map(|f| number(&f.1)).collect();
        supported.write_unaligned(all.iter().fold(0, |a, b| a | b));
        first.write_unaligned(*all.first().ok_or(INCORRECT_STATE)?);
        target.write_unaligned(who);
        Ok(())
    })())
}
extern "win64" fn WinHttpCheckPlatform() -> i32 {
    1
}
/// Zeitangabe für ein Kopffeld, z. B. `Sun, 06 Nov 1994 08:49:37 GMT` (30 Zeichen samt Endnull)
unsafe extern "win64" fn WinHttpTimeFromSystemTime(st: *const [u16; 8], out: *mut u16) -> i32 {
    answer((|| {
        if st.is_null() || out.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let s = http::format_date(&st.read_unaligned()).ok_or(ERROR_INVALID_PARAMETER)?;
        wide(&s).iter().enumerate().for_each(|(i, c)| out.add(i).write_unaligned(*c));
        Ok(())
    })())
}
unsafe extern "win64" fn WinHttpTimeToSystemTime(s: *const u16, st: *mut [u16; 8]) -> i32 {
    answer((|| {
        if s.is_null() || st.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let t = http::parse_date(&text(s, u32::MAX, false)).ok_or(ERROR_INVALID_PARAMETER)?;
        st.write_unaligned(super::nls::ft_to_st(super::fs::filetime(t as i64, 0)).ok_or(ERROR_INVALID_PARAMETER)?);
        Ok(())
    })())
}

// ---- WebSocket ---------------------------------------------------------------------------------------------

const API_SEND: usize = 0;
const API_RECEIVE: usize = 1;
const API_CLOSE: usize = 2;
const API_SHUTDOWN: usize = 3;

impl Handle {
    /// WINHTTP_WEB_SOCKET_ASYNC_RESULT: Fehler und die Art des Auftrags
    fn tell_socket_error(&self, api: usize, error: u32) {
        let n = wow::ptr_size();
        let mut b = vec![0u8; if n == 8 { 24 } else { 12 }];
        b[n..n + 4].copy_from_slice(&error.to_le_bytes());
        b[2 * n..2 * n + 4].copy_from_slice(&(api as u32).to_le_bytes());
        self.tell(REQUEST_ERROR, Shared::bytes(&b).at(), b.len() as u32);
    }
    fn tell_socket(&self, status: u32, n: u32, kind: u32) {
        self.tell(status, Shared::bytes(&[n.to_le_bytes(), kind.to_le_bytes()].concat()).at(), 8);
    }
}
/// Auftrag an einem WebSocket; liefert den Fehler oder 0
fn socket_run<R: 'static>(
    h: usize,
    api: usize,
    work: impl FnOnce(&Socket) -> Result<R, Fault> + Send + 'static,
    done: impl FnOnce(&Handle, R) + Send + 'static,
    now: impl FnOnce(R),
) -> u32 {
    let o = match find(h, Kind::Socket) {
        Ok(o) => o,
        Err(e) => return e,
    };
    if !o.asynchronous {
        return match work(o.socket.as_ref().expect("WebSocket hat eine Verbindung")) {
            Ok(r) => {
                now(r);
                0
            }
            Err(e) => e,
        };
    }
    let lane = if matches!(api, API_SEND | API_SHUTDOWN) { o.sending.clone() } else { o.lane.clone() };
    lane.push(move || match work(o.socket.as_ref().expect("WebSocket hat eine Verbindung")) {
        Ok(r) => done(&o, r),
        Err(e) => o.tell_socket_error(api, e),
    });
    0
}
extern "win64" fn WinHttpWebSocketCompleteUpgrade(request: usize, context: usize) -> usize {
    answer_handle((|| {
        let r = find(request, Kind::Request)?;
        let mut config = r.config();
        let key = config.websocket.take().ok_or(INCORRECT_STATE)?;
        config.context = context;
        let socket = r.with_exchange(|x| {
            let ok = x
                .head
                .as_ref()
                .is_some_and(|h| h.status == 101 && h.get("Sec-WebSocket-Accept").is_some_and(|a| a == super::websocket::accept(&key)));
            let c = if ok { x.upgrade() } else { None };
            c.map(Socket::new).ok_or(http::INVALID_RESPONSE)
        })?;
        Ok(create(Kind::Socket, r.asynchronous, r.id, config, |h| h.socket = Some(socket)))
    })())
}
unsafe extern "win64" fn WinHttpWebSocketSend(h: usize, kind: u32, data: *const u8, n: u32) -> u32 {
    if kind > 3 || (data.is_null() && n != 0) {
        return ERROR_INVALID_PARAMETER;
    }
    let data = if n == 0 { Vec::new() } else { std::slice::from_raw_parts(data, n as usize).to_vec() };
    socket_run(h, API_SEND, move |s| s.send(kind, &data), move |h, ()| h.tell_socket(WRITE_COMPLETE, n, kind), |()| ())
}
unsafe extern "win64" fn WinHttpWebSocketReceive(h: usize, buf: usize, n: u32, read: *mut u32, kind: *mut u32) -> u32 {
    if buf == 0 || n == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: Der Puffer gehört laut Vertrag bis zum Ende des Auftrags uns
    let work = move |s: &Socket| s.receive(unsafe { std::slice::from_raw_parts_mut(buf as *mut u8, n as usize) });
    let done = |h: &Handle, (n, kind): (usize, u32)| h.tell_socket(READ_COMPLETE, n as u32, kind);
    socket_run(h, API_RECEIVE, work, done, |(n, k)| {
        if !read.is_null() {
            read.write_unaligned(n as u32);
        }
        if !kind.is_null() {
            kind.write_unaligned(k);
        }
    })
}
/// Grund (höchstens 123 Bytes) aus dem Speicher des Programms
unsafe fn reason(p: *const u8, n: u32) -> Result<Vec<u8>, u32> {
    match n {
        0 => Ok(Vec::new()),
        1..=123 if !p.is_null() => Ok(std::slice::from_raw_parts(p, n as usize).to_vec()),
        _ => Err(ERROR_INVALID_PARAMETER),
    }
}
/// Abschied schicken, aber weiter empfangen können
unsafe extern "win64" fn WinHttpWebSocketShutdown(h: usize, status: u16, why: *const u8, n: u32) -> u32 {
    let why = match reason(why, n) {
        Ok(w) => w,
        Err(e) => return e,
    };
    socket_run(h, API_SHUTDOWN, move |s| s.shutdown(status, &why), |h, ()| h.tell(SHUTDOWN_COMPLETE, 0, 0), |()| ())
}
/// Abschied schicken und auf den der Gegenseite warten
unsafe extern "win64" fn WinHttpWebSocketClose(h: usize, status: u16, why: *const u8, n: u32) -> u32 {
    let why = match reason(why, n) {
        Ok(w) => w,
        Err(e) => return e,
    };
    socket_run(h, API_CLOSE, move |s| s.close(status, &why), |h, ()| h.tell(CLOSE_COMPLETE, 0, 0), |()| ())
}
unsafe extern "win64" fn WinHttpWebSocketQueryCloseStatus(h: usize, status: *mut u16, buf: *mut u8, room: u32, n: *mut u32) -> u32 {
    let o = match find(h, Kind::Socket) {
        Ok(o) => o,
        Err(e) => return e,
    };
    let Some((code, why)) = o.socket.as_ref().and_then(|s| s.farewell()) else { return INCORRECT_STATE };
    if status.is_null() || n.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    status.write_unaligned(code);
    n.write_unaligned(why.len() as u32);
    if (room as usize) < why.len() || (buf.is_null() && !why.is_empty()) {
        return ERROR_INSUFFICIENT_BUFFER;
    }
    std::ptr::copy_nonoverlapping(why.as_ptr(), buf, why.len());
    0
}

/// Proxy-Skripte werden weder gesucht noch ausgeführt; Programme verbinden sich dann direkt.
extern "win64" fn WinHttpGetProxyForUrl(session: usize, _url: usize, _options: usize, _info: usize) -> i32 {
    answer(find(session, Kind::Session).and(Err(ERROR_WINHTTP_AUTODETECTION_FAILED)))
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
        WinHttpCreateUrl,
        WinHttpConnect,
        WinHttpOpenRequest,
        WinHttpAddRequestHeaders,
        WinHttpSendRequest,
        WinHttpWriteData,
        WinHttpReceiveResponse,
        WinHttpQueryHeaders,
        WinHttpQueryDataAvailable,
        WinHttpReadData,
        WinHttpQueryOption,
        WinHttpSetOption,
        WinHttpSetStatusCallback,
        WinHttpSetCredentials,
        WinHttpQueryAuthSchemes,
        WinHttpCheckPlatform,
        WinHttpTimeFromSystemTime,
        WinHttpTimeToSystemTime,
        WinHttpWebSocketCompleteUpgrade,
        WinHttpWebSocketSend,
        WinHttpWebSocketReceive,
        WinHttpWebSocketShutdown,
        WinHttpWebSocketClose,
        WinHttpWebSocketQueryCloseStatus,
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
