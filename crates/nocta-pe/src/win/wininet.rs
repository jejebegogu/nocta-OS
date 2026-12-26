#![allow(non_snake_case)]
//! wininet.dll: Abrufe über HTTP und HTTPS, Cookies und Einstellungen. Adressen zerlegt [`super::weburl`].
//!
//! Quellen: Microsoft-Dokumentation „Windows Internet“ (die Seiten der einzelnen Funktionen, „Option Flags“,
//! „InternetStatusCallback“, „Asynchronous Operation“, „API Flags“).
//!
//! Das Protokoll selbst macht [`super::http`]. FTP, Gopher, der Zwischenspeicher auf der Platte und Dialoge
//! gibt es nicht; Cookies gelten, bis das Programm endet (KI-PE-059).

use super::http::{self, Cancel, Event, Exchange, Fault, Follow, Jar, Limits, Login, Options, Target, Trust};
use super::nethandle::{
    self, add_fields, Info, Lane, ProxyChoice, Shared, Table, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER,
};
use super::weburl::*;
use crate::{teb, wow};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const ERROR_IO_PENDING: u32 = 997;
const ERROR_CANCELLED: u32 = 1223;
const INVALID_OPTION: u32 = 12009;
const INVALID_OPERATION: u32 = 12016;
const INCORRECT_TYPE: u32 = 12018;
const INCORRECT_STATE: u32 = 12019;

const FLAG_SECURE: u32 = 0x0080_0000;
const FLAG_ASYNC: u32 = 0x1000_0000;
const FLAG_NO_REDIRECT: u32 = 0x0020_0000;
const FLAG_NO_COOKIES: u32 = 0x0008_0000;
const FLAG_NO_AUTH: u32 = 0x0004_0000;
const FLAG_REDIRECT_TO_HTTP: u32 = 0x8000;
const FLAG_ANY_DATE: u32 = 0x2000;
const FLAG_ANY_NAME: u32 = 0x1000;

const RESOLVING_NAME: u32 = 10;
const NAME_RESOLVED: u32 = 11;
const CONNECTING: u32 = 20;
const CONNECTED: u32 = 21;
const SENDING: u32 = 30;
const SENT: u32 = 31;
const RECEIVING: u32 = 40;
const RECEIVED: u32 = 41;
const HANDLE_CREATED: u32 = 60;
const HANDLE_CLOSING: u32 = 70;
const REQUEST_COMPLETE: u32 = 100;
const REDIRECT: u32 = 110;

// ---- Handles -----------------------------------------------------------------------------------------------

/// Zahlen wie INTERNET_HANDLE_TYPE_…
#[derive(Clone, Copy, PartialEq)]
#[repr(u32)]
enum Kind {
    Session = 1,
    Connect = 4,
    Request = 13,
}
#[derive(Clone)]
struct Config {
    callback: usize,
    /// Der Rückruf erwartet Texte in UTF-16
    wide: bool,
    context: usize,
    agent: String,
    proxy: ProxyChoice,
    /// Millisekunden: verbinden, senden, empfangen
    timeouts: [u32; 3],
    /// INTERNET_FLAG_… der Anfrage
    flags: u32,
    /// SECURITY_FLAG_IGNORE_…
    security: u32,
    unpack: bool,
    login: Option<Login>,
    proxy_login: Option<Login>,
}
/// Einstellungen für neue Sitzungen (Handle null)
static DEFAULTS: Mutex<Config> = Mutex::new(Config {
    callback: 0,
    wide: false,
    context: 0,
    agent: String::new(),
    proxy: ProxyChoice::System,
    timeouts: [60_000, 30_000, 30_000],
    flags: 0,
    security: 0,
    unpack: false,
    login: None,
    proxy_login: None,
});
struct Handle {
    id: usize,
    kind: Kind,
    asynchronous: bool,
    parent: usize,
    config: Mutex<Config>,
    place: (String, u16),
    lane: Arc<Lane>,
    cancel: Arc<Cancel>,
    /// Fehlt, solange ein Auftrag damit arbeitet
    exchange: Mutex<Option<Box<Exchange>>>,
    seen: Mutex<Seen>,
    /// Grund, aus dem zuletzt ein Zertifikat abgelehnt wurde
    refused: AtomicU32,
}
/// Was auch während eines Auftrags abgefragt werden darf
#[derive(Default, Clone)]
struct Seen {
    url: String,
    method: String,
    sent: String,
    head: Option<http::Head>,
    secure: bool,
    /// ungelesene Bytes, die schon da sind
    waiting: usize,
    end: bool,
}
static HANDLES: Table<Handle> = Table::new();
/// Cookies gelten im ganzen Prozess, auch für InternetGetCookie
static JAR: LazyLock<Arc<Mutex<Jar>>> = LazyLock::new(Arc::default);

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
    1
}
fn answer_handle(r: Result<usize, u32>) -> usize {
    r.unwrap_or_else(|e| {
        teb::set_last_error(e);
        0
    })
}
/// Mitlesen, was gerade schiefgeht: Zertifikatsfehler haben in WinINet eigene Nummern
fn certificate_error(code: u32) -> u32 {
    use super::schannel as s;
    match code {
        0x8009_2010 => 12170,               // SEC_CERT_REVOKED
        0x8009_2012 | 0x8009_2013 => 12057, // SEC_CERT_REV_FAILED
        s::SEC_E_UNTRUSTED_ROOT => 12045,
        s::SEC_E_WRONG_PRINCIPAL => 12038,
        s::SEC_E_CERT_EXPIRED => 12037,
        s::SEC_E_CERT_UNKNOWN => 12169, // SEC_INVALID_CERT
        _ => 12157,                     // SECURITY_CHANNEL_ERROR
    }
}

impl Handle {
    fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }
    /// Rückruf des Programms. Ohne Kontext gibt es laut Dokumentation keinen.
    fn tell(&self, status: u32, info: usize, n: u32) {
        let (f, context) = {
            let c = self.config.lock().unwrap();
            (c.callback, c.context)
        };
        if f != 0 && context != 0 {
            // SAFETY: vom Programm angemeldete Funktion mit dieser Form; `info` lebt, bis sie zurückkehrt
            unsafe { wow::call_app(f, &[self.id, context, status as usize, info, n as usize]) };
        }
    }
    fn tell_text(&self, status: u32, s: &str) {
        let (data, n) = if self.config.lock().unwrap().wide {
            (Shared::wide(s), s.encode_utf16().count())
        } else {
            (Shared::bytes(&s.bytes().chain([0]).collect::<Vec<_>>()), s.len())
        };
        self.tell(status, data.at(), n as u32 + 1);
    }
    fn tell_number(&self, status: u32, v: u32) {
        self.tell(status, Shared::dword(v).at(), 4);
    }
    /// INTERNET_ASYNC_RESULT: Rückgabewert und Fehler
    fn tell_result(&self, status: u32, value: usize, error: u32) {
        let (r, n) = Shared::result(value, error);
        self.tell(status, r.at(), n);
    }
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
            Event::Secured(_) => self.seen.lock().unwrap().secure = true,
            Event::Secure(code) => self.refused.store(certificate_error(code), Ordering::Relaxed),
        }
    }
    fn with_exchange<R>(&self, f: impl FnOnce(&mut Exchange) -> Result<R, u32>) -> Result<R, u32> {
        let mut x = self.exchange.lock().unwrap().take().ok_or(INCORRECT_STATE)?;
        self.refused.store(0, Ordering::Relaxed);
        let r = f(&mut x);
        *self.seen.lock().unwrap() = Seen {
            url: x.target.url(),
            method: x.method.clone(),
            sent: x.sent.clone(),
            head: x.head.clone(),
            secure: !x.certs.is_empty(),
            waiting: x.waiting(),
            end: x.finished(),
        };
        *self.exchange.lock().unwrap() = Some(x);
        r.map_err(|e| match self.refused.load(Ordering::Relaxed) {
            0 => e,
            refused => refused,
        })
    }
    fn waits(&self) -> bool {
        self.asynchronous && self.config.lock().unwrap().context != 0
    }
    /// Auftrag ausführen: gleich, oder in einem anderen Thread mit REQUEST_COMPLETE am Ende. Der Aufrufer
    /// bekommt dann ERROR_IO_PENDING.
    fn run(
        self: &Arc<Handle>,
        wait: bool,
        work: impl FnOnce(&Handle, &mut Exchange) -> Result<usize, Fault> + Send + 'static,
    ) -> Result<usize, u32> {
        if !wait {
            return self.with_exchange(|x| work(self, x));
        }
        let me = self.clone();
        self.lane.push(move || {
            let r = if me.cancel.is_set() { Err(http::CANCELLED) } else { me.with_exchange(|x| work(&me, x)) };
            match r {
                Ok(v) => me.tell_result(REQUEST_COMPLETE, v, 0),
                Err(e) => me.tell_result(REQUEST_COMPLETE, 0, e),
            }
        });
        Err(ERROR_IO_PENDING)
    }
}
fn create(kind: Kind, asynchronous: bool, parent: usize, config: Config, fill: impl FnOnce(&mut Handle)) -> Arc<Handle> {
    let o = HANDLES.add(|id| {
        let mut h = Handle {
            id,
            kind,
            asynchronous,
            parent,
            config: Mutex::new(config),
            place: (String::new(), 0),
            lane: Arc::default(),
            cancel: Arc::default(),
            exchange: Mutex::new(None),
            seen: Mutex::default(),
            refused: AtomicU32::new(0),
        };
        fill(&mut h);
        h
    });
    // Das neue Handle steht in der Meldung, sein Kontext kommt vom Aufrufer
    if let Some(p) = HANDLES.get(parent) {
        let (f, context) = (p.config.lock().unwrap().callback, o.config.lock().unwrap().context);
        if f != 0 && context != 0 {
            let (r, n) = Shared::result(o.id, 0);
            // SAFETY: vom Programm angemeldete Funktion mit dieser Form
            unsafe { wow::call_app(f, &[parent, context, HANDLE_CREATED as usize, r.at(), n as usize]) };
        }
    }
    o
}

unsafe fn open<U: Unit>(agent: *const u8, access: u32, proxy: *const u8, bypass: *const u8, flags: u32) -> usize {
    let mut c = DEFAULTS.lock().unwrap().clone();
    if !agent.is_null() {
        c.agent = read::<U>(agent, u32::MAX);
    }
    // 0 und 4 (PRECONFIG) nehmen die Einstellungen des Systems
    if matches!(access, 1 | 3) {
        c.proxy = ProxyChoice::new(access, read::<U>(proxy, u32::MAX), read::<U>(bypass, u32::MAX));
    }
    create(Kind::Session, flags & FLAG_ASYNC != 0, 0, c, |_| ()).id
}
unsafe extern "win64" fn InternetOpenA(agent: *const u8, access: u32, proxy: *const u8, bypass: *const u8, flags: u32) -> usize {
    open::<Ansi>(agent, access, proxy, bypass, flags)
}
unsafe extern "win64" fn InternetOpenW(agent: *const u8, access: u32, proxy: *const u8, bypass: *const u8, flags: u32) -> usize {
    open::<Wide>(agent, access, proxy, bypass, flags)
}
/// Schließt auch alles, was mit diesem Handle geöffnet wurde.
extern "win64" fn InternetCloseHandle(h: usize) -> i32 {
    let Some(o) = HANDLES.remove(h) else { return answer(Err(ERROR_INVALID_HANDLE)) };
    HANDLES.select(|c| c.parent == h).iter().for_each(|c| {
        InternetCloseHandle(c.id);
    });
    o.cancel.cancel();
    let lane = o.lane.clone();
    lane.last(move || o.tell(HANDLE_CLOSING, Shared::bytes(&o.id.to_le_bytes()).at(), wow::ptr_size() as u32));
    1
}
fn set_callback(h: usize, f: usize, wide: bool) -> usize {
    let Some(o) = HANDLES.get(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return usize::MAX; // INTERNET_INVALID_STATUS_CALLBACK
    };
    let mut c = o.config.lock().unwrap();
    c.wide = wide;
    std::mem::replace(&mut c.callback, f)
}
extern "win64" fn InternetSetStatusCallbackA(h: usize, f: usize) -> usize {
    set_callback(h, f, false)
}
extern "win64" fn InternetSetStatusCallbackW(h: usize, f: usize) -> usize {
    set_callback(h, f, true)
}
extern "win64" fn InternetSetStatusCallback(h: usize, f: usize) -> usize {
    set_callback(h, f, false)
}

/// Parameter von InternetConnect nach dem Handle
struct Place(*const u8, u16, *const u8, *const u8, u32, usize);
unsafe fn connect<U: Unit>(session: usize, Place(server, port, user, password, service, context): Place) -> usize {
    const HTTP: u32 = 3;
    answer_handle((|| {
        let s = find(session, Kind::Session)?;
        let host = read::<U>(server, u32::MAX);
        if host.is_empty() || !(1..=HTTP).contains(&service) {
            return Err(ERROR_INVALID_PARAMETER);
        }
        if service != HTTP {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| eprintln!("nocta-pe: FTP und Gopher über WinINet gibt es nicht (KI-PE-059)"));
            return Err(http::CANNOT_CONNECT);
        }
        let mut c = s.config();
        c.context = context;
        if !user.is_null() {
            c.login = Some((read::<U>(user, u32::MAX), read::<U>(password, u32::MAX)));
        }
        let host = host.trim_matches(['[', ']']).to_string();
        Ok(create(Kind::Connect, s.asynchronous, s.id, c, |h| h.place = (host, port)).id)
    })())
}
unsafe extern "win64" fn InternetConnectA(
    h: usize,
    server: *const u8,
    port: u16,
    user: *const u8,
    password: *const u8,
    service: u32,
    _flags: u32,
    context: usize,
) -> usize {
    connect::<Ansi>(h, Place(server, port, user, password, service, context))
}
unsafe extern "win64" fn InternetConnectW(
    h: usize,
    server: *const u8,
    port: u16,
    user: *const u8,
    password: *const u8,
    service: u32,
    _flags: u32,
    context: usize,
) -> usize {
    connect::<Wide>(h, Place(server, port, user, password, service, context))
}

// ---- Abruf -------------------------------------------------------------------------------------------------

fn options(c: &Config) -> Options {
    let time = |i: usize| (!matches!(c.timeouts[i], 0 | u32::MAX)).then(|| Duration::from_millis(c.timeouts[i] as u64));
    let all = c.flags & (FLAG_ANY_DATE | FLAG_ANY_NAME) | c.security;
    let ignore = [(0x80, 0xF00), (0x100, 0x10), (0x200, 0x20), (FLAG_ANY_DATE, 0x1)].iter().filter(|b| all & b.0 != 0).map(|b| b.1).sum();
    let on = |f: u32| c.flags & f != 0;
    Options {
        limits: Limits { connect: time(0), send: time(1), receive: time(2), response: time(2) },
        trust: Trust { ignore, any_name: all & FLAG_ANY_NAME != 0, ..Trust::default() },
        proxy: c.proxy.chooser(),
        follow: match () {
            _ if on(FLAG_NO_REDIRECT) => Follow::Never,
            _ if (c.flags | c.security) & FLAG_REDIRECT_TO_HTTP != 0 => Follow::Always,
            _ => Follow::KeepSecure,
        },
        max_redirects: 10,
        cookies: !on(FLAG_NO_COOKIES),
        keep_alive: true,
        unpack: if c.unpack { 3 } else { 0 },
        login: c.login.clone().filter(|_| !on(FLAG_NO_AUTH)),
        proxy_login: c.proxy_login.clone(),
    }
}
fn request(
    parent: &Handle,
    mut c: Config,
    target: Target,
    verb: &str,
    fields: Vec<(String, String)>,
    flags: u32,
    context: usize,
) -> Arc<Handle> {
    const RELOAD: u32 = 0x8000_0000;
    const NO_CACHE: u32 = 0x100;
    (c.flags, c.context) = (flags, context);
    let mut fields = fields;
    if flags & (RELOAD | NO_CACHE) != 0 {
        fields.push(("Cache-Control".into(), "no-cache".into()));
    }
    create(Kind::Request, parent.asynchronous, parent.id, c.clone(), |h| {
        let mut x = Exchange::new(target, verb, options(&c), JAR.clone(), h.cancel.clone());
        x.fields = fields;
        *h.seen.lock().unwrap() = Seen { url: x.target.url(), method: x.method.clone(), ..Seen::default() };
        h.exchange = Mutex::new(Some(Box::new(x)));
    })
}
/// Texte von HttpOpenRequest: Methode, Pfad, Herkunft, angenommene Arten
struct Ask(*const u8, *const u8, *const u8, *const u8);
unsafe fn open_request<U: Unit>(connect: usize, Ask(verb, object, referrer, accept): Ask, flags: u32, context: usize) -> usize {
    answer_handle((|| {
        let c = find(connect, Kind::Connect)?;
        // INTERNET_DEFAULT_HTTPS_PORT allein macht noch keine verschlüsselte Verbindung
        let tls = flags & FLAG_SECURE != 0;
        let port = match c.place.1 {
            0 if tls => 443,
            0 => 80,
            p => p,
        };
        let path = escape(read::<U>(object, u32::MAX).split('#').next().unwrap_or(""));
        let path = if path.starts_with('/') { path } else { format!("/{path}") };
        let mut fields = Vec::new();
        let ps = wow::ptr_size();
        let types = (0..).take_while(|_| !accept.is_null()).map(|i| wow::get_ptr(accept.add(i * ps)) as *const u8);
        let types: Vec<String> = types.take_while(|t| !t.is_null()).map(|t| read::<U>(t, u32::MAX)).collect();
        if !types.is_empty() {
            fields.push(("Accept".to_string(), types.join(", ")));
        }
        let from = read::<U>(referrer, u32::MAX);
        if !from.is_empty() {
            fields.push(("Referer".into(), from));
        }
        let target = Target { tls, host: c.place.0.clone(), port, path };
        Ok(request(&c, c.config(), target, &read::<U>(verb, u32::MAX), fields, flags, context).id)
    })())
}
unsafe extern "win64" fn HttpOpenRequestA(
    h: usize,
    verb: *const u8,
    object: *const u8,
    _version: *const u8,
    referrer: *const u8,
    accept: *const u8,
    flags: u32,
    context: usize,
) -> usize {
    open_request::<Ansi>(h, Ask(verb, object, referrer, accept), flags, context)
}
unsafe extern "win64" fn HttpOpenRequestW(
    h: usize,
    verb: *const u8,
    object: *const u8,
    _version: *const u8,
    referrer: *const u8,
    accept: *const u8,
    flags: u32,
    context: usize,
) -> usize {
    open_request::<Wide>(h, Ask(verb, object, referrer, accept), flags, context)
}
/// Länge -1 heißt bis zur Endnull, 0 heißt nichts.
unsafe fn headers<U: Unit>(p: *const u8, n: u32) -> String {
    if n == 0 {
        String::new()
    } else {
        read::<U>(p, n)
    }
}
unsafe extern "win64" fn HttpAddRequestHeadersA(h: usize, p: *const u8, n: u32, modifiers: u32) -> i32 {
    let new = headers::<Ansi>(p, n);
    answer(find(h, Kind::Request).and_then(|r| r.with_exchange(|x| add_fields(&mut x.fields, &new, modifiers))))
}
unsafe extern "win64" fn HttpAddRequestHeadersW(h: usize, p: *const u8, n: u32, modifiers: u32) -> i32 {
    let new = headers::<Wide>(p, n);
    answer(find(h, Kind::Request).and_then(|r| r.with_exchange(|x| add_fields(&mut x.fields, &new, modifiers))))
}
/// Anfrage abschicken und, mit `whole`, gleich auf die Antwort warten
fn start(r: &Arc<Handle>, wait: bool, new: &str, body: Vec<u8>, total: u64, whole: bool) -> Result<usize, u32> {
    const ADD_REPLACE: u32 = 0xA000_0000;
    let c = r.config();
    r.with_exchange(|x| {
        add_fields(&mut x.fields, new, ADD_REPLACE)?;
        x.options = options(&c);
        if !c.agent.is_empty() && http::field(&x.fields, "User-Agent").is_none() {
            x.fields.push(("User-Agent".into(), c.agent));
        }
        Ok(())
    })?;
    r.run(wait, move |h, x| {
        x.send(&body, total, &|e| h.note(e))?;
        if whole {
            x.receive(&|e| h.note(e))?;
        }
        Ok(1)
    })
}
unsafe fn bytes(p: *const u8, n: u32) -> Vec<u8> {
    if p.is_null() || n == 0 {
        Vec::new()
    } else {
        std::slice::from_raw_parts(p, n as usize).to_vec()
    }
}
unsafe fn send<U: Unit>(h: usize, p: *const u8, n: u32, body: *const u8, len: u32) -> i32 {
    let (new, body) = (headers::<U>(p, n), bytes(body, len));
    let total = body.len() as u64;
    answer(find(h, Kind::Request).and_then(|r| start(&r, r.waits(), &new, body, total, true)).map(|_| ()))
}
unsafe extern "win64" fn HttpSendRequestA(h: usize, p: *const u8, n: u32, body: *const u8, len: u32) -> i32 {
    send::<Ansi>(h, p, n, body, len)
}
unsafe extern "win64" fn HttpSendRequestW(h: usize, p: *const u8, n: u32, body: *const u8, len: u32) -> i32 {
    send::<Wide>(h, p, n, body, len)
}
/// Stellen in INTERNET_BUFFERS: Kopffelder, Puffer; dahinter steht je die Länge, nach der zweiten die Summe
fn buffers() -> (usize, usize, usize) {
    if wow::ptr_size() == 8 {
        (16, 32, 56)
    } else {
        (8, 20, 40)
    }
}
unsafe fn send_ex<U: Unit>(h: usize, from: *const u8) -> i32 {
    let (at_headers, at_data, size) = buffers();
    let ps = wow::ptr_size();
    let (mut new, mut body, mut total) = (String::new(), Vec::new(), 0u64);
    if !from.is_null() {
        if (from as *const u32).read_unaligned() as usize != size {
            return answer(Err(ERROR_INVALID_PARAMETER));
        }
        let number = |at: usize| (from.add(at) as *const u32).read_unaligned();
        new = headers::<U>(wow::get_ptr(from.add(at_headers)) as *const u8, number(at_headers + ps));
        body = bytes(wow::get_ptr(from.add(at_data)) as *const u8, number(at_data + ps));
        total = number(at_data + ps + 4) as u64;
    }
    let total = total.max(body.len() as u64);
    answer(find(h, Kind::Request).and_then(|r| start(&r, r.waits(), &new, body, total, false)).map(|_| ()))
}
unsafe extern "win64" fn HttpSendRequestExA(h: usize, from: *const u8, _out: usize, _flags: u32, _context: usize) -> i32 {
    send_ex::<Ansi>(h, from)
}
unsafe extern "win64" fn HttpSendRequestExW(h: usize, from: *const u8, _out: usize, _flags: u32, _context: usize) -> i32 {
    send_ex::<Wide>(h, from)
}
fn end_request(h: usize) -> i32 {
    answer(find(h, Kind::Request).and_then(|r| r.run(r.waits(), |h, x| x.receive(&|e| h.note(e)).map(|()| 1))).map(|_| ()))
}
extern "win64" fn HttpEndRequestA(h: usize, _out: usize, _flags: u32, _context: usize) -> i32 {
    end_request(h)
}
extern "win64" fn HttpEndRequestW(h: usize, _out: usize, _flags: u32, _context: usize) -> i32 {
    end_request(h)
}
unsafe extern "win64" fn InternetWriteFile(h: usize, data: *const u8, n: u32, written: *mut u32) -> i32 {
    let data = bytes(data, n);
    if written.is_null() {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    written.write_unaligned(n);
    answer(find(h, Kind::Request).and_then(|r| r.run(r.waits(), move |_, x| x.write(&data).map(|()| 1))).map(|_| ()))
}

unsafe fn open_url<U: Unit>(h: usize, url: *const u8, extra: *const u8, n: u32, flags: u32, context: usize) -> usize {
    answer_handle((|| {
        let s = find(h, Kind::Session)?;
        if url.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let url = read::<U>(url, u32::MAX);
        let mut target = Target::parse(url.trim()).ok_or(12006u32)?;
        target.path = escape(&target.path);
        let mut c = s.config();
        let place = url.split_once("://").map_or("", |x| x.1).split(['/', '?', '#']).next().unwrap_or("");
        if let Some((login, _)) = place.rsplit_once('@') {
            let (n, p) = login.split_once(':').unwrap_or((login, ""));
            c.login = Some((unescape(n), unescape(p)));
        }
        let new = headers::<U>(extra, n);
        let wait = s.asynchronous && context != 0;
        let r = request(&s, c, target, "GET", vec![("Accept".into(), "*/*".into())], flags, context);
        let fail = |e: u32| {
            InternetCloseHandle(r.id);
            e
        };
        if !wait {
            return start(&r, false, &new, Vec::new(), 0, true).map(|_| r.id).map_err(fail);
        }
        // Das Handle selbst ist das Ergebnis, gemeldet wird es im Rückruf
        let me = r.clone();
        r.lane.push(move || match start(&me, false, &new, Vec::new(), 0, true) {
            Ok(_) => me.tell_result(REQUEST_COMPLETE, me.id, 0),
            Err(e) => {
                me.tell_result(REQUEST_COMPLETE, 0, e);
                InternetCloseHandle(me.id);
            }
        });
        Err(ERROR_IO_PENDING)
    })())
}
unsafe extern "win64" fn InternetOpenUrlA(h: usize, url: *const u8, extra: *const u8, n: u32, flags: u32, context: usize) -> usize {
    open_url::<Ansi>(h, url, extra, n, flags, context)
}
unsafe extern "win64" fn InternetOpenUrlW(h: usize, url: *const u8, extra: *const u8, n: u32, flags: u32, context: usize) -> usize {
    open_url::<Wide>(h, url, extra, n, flags, context)
}

/// `n` Bytes nach `buf` lesen (weniger nur am Ende) und die Anzahl nach `count` schreiben. Was schon da ist,
/// kommt sofort, auch bei einer Sitzung im Hintergrund.
unsafe fn receive(h: usize, buf: usize, n: u32, count: usize, wait: bool, partial: bool) -> Result<(), u32> {
    let r = find(h, Kind::Request)?;
    if (buf == 0 && n != 0) || count == 0 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let ready = {
        let s = r.seen.lock().unwrap();
        s.end || s.waiting >= n as usize || (partial && s.waiting > 0)
    };
    let work = move |_: &Handle, x: &mut Exchange| {
        if x.head.is_none() {
            return Err(INCORRECT_STATE);
        }
        let mut got = 0;
        while got < n as usize {
            // SAFETY: Der Puffer gehört laut Vertrag bis zum Ende des Auftrags uns
            match x.read(unsafe { std::slice::from_raw_parts_mut((buf + got) as *mut u8, n as usize - got) })? {
                0 => break,
                k => got += k,
            }
            if partial {
                break;
            }
        }
        // SAFETY: vom Programm gegeben und bis zum Ende des Auftrags gültig
        unsafe { (count as *mut u32).write_unaligned(got as u32) };
        Ok(1)
    };
    r.run(wait && r.waits() && !ready, work).map(|_| ())
}
unsafe extern "win64" fn InternetReadFile(h: usize, buf: usize, n: u32, read: usize) -> i32 {
    answer(receive(h, buf, n, read, true, false))
}
/// Wie InternetReadFile, mit den Angaben in INTERNET_BUFFERS; IRF_NO_WAIT nimmt, was da ist.
unsafe fn read_ex(h: usize, out: *mut u8, flags: u32) -> i32 {
    const IRF_SYNC: u32 = 4;
    const IRF_NO_WAIT: u32 = 8;
    let (_, at, size) = buffers();
    if out.is_null() || (out as *const u32).read_unaligned() as usize != size {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    let count = out.add(at + wow::ptr_size());
    let n = (count as *const u32).read_unaligned();
    answer(receive(h, wow::get_ptr(out.add(at)), n, count as usize, flags & IRF_SYNC == 0, flags & IRF_NO_WAIT != 0))
}
unsafe extern "win64" fn InternetReadFileExA(h: usize, out: *mut u8, flags: u32, _context: usize) -> i32 {
    read_ex(h, out, flags)
}
unsafe extern "win64" fn InternetReadFileExW(h: usize, out: *mut u8, flags: u32, _context: usize) -> i32 {
    read_ex(h, out, flags)
}
unsafe extern "win64" fn InternetQueryDataAvailable(h: usize, n: usize, _flags: u32, _context: usize) -> i32 {
    answer((|| {
        let r = find(h, Kind::Request)?;
        let ready = {
            let s = r.seen.lock().unwrap();
            s.end || s.waiting > 0
        };
        let work = move |_: &Handle, x: &mut Exchange| {
            if x.head.is_none() {
                return Err(INCORRECT_STATE);
            }
            let have = x.available()?;
            if n != 0 {
                // SAFETY: vom Programm gegeben und bis zum Ende des Auftrags gültig
                unsafe { (n as *mut u32).write_unaligned(have as u32) };
            }
            Ok(1)
        };
        r.run(r.waits() && !ready, work).map(|_| ())
    })())
}
/// Zurückspringen ginge nur mit einer Kopie auf der Platte, die wir nicht anlegen.
extern "win64" fn InternetSetFilePointer(h: usize, _distance: i32, _reserved: usize, _from: u32, _context: usize) -> u32 {
    answer(find(h, Kind::Request).and(Err(INVALID_OPERATION)));
    u32::MAX
}

unsafe fn query_info<U: Unit>(h: usize, level: u32, buf: *mut u8, n: *mut u32, index: *mut u32) -> i32 {
    answer((|| {
        let r = find(h, Kind::Request)?;
        if n.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let seen = r.seen.lock().unwrap().clone();
        // Der Name eines eigenen Feldes steht im Puffer
        let name = if level & 0xFFFF == 0xFFFF { read::<U>(buf, u32::MAX) } else { String::new() };
        let mut i = if index.is_null() { 0 } else { index.read_unaligned() };
        match nethandle::query(level, &name, &seen.sent, &seen.method, seen.head.as_ref(), &mut i)? {
            Info::Number(v) if level & 0x2000_0000 != 0 => put(buf, n, &(v as u32).to_le_bytes())?,
            Info::Number(v) => put(buf, n, &v.to_le_bytes())?,
            Info::Time(t) => put(buf, n, &t.map(u16::to_le_bytes).concat())?,
            Info::Text(s) => write::<U>(buf, n, &s, 1)?,
        }
        if !index.is_null() {
            index.write_unaligned(i);
        }
        Ok(())
    })())
}
unsafe extern "win64" fn HttpQueryInfoA(h: usize, level: u32, buf: *mut u8, n: *mut u32, index: *mut u32) -> i32 {
    query_info::<Ansi>(h, level, buf, n, index)
}
unsafe extern "win64" fn HttpQueryInfoW(h: usize, level: u32, buf: *mut u8, n: *mut u32, index: *mut u32) -> i32 {
    query_info::<Wide>(h, level, buf, n, index)
}
unsafe fn put(buf: *mut u8, n: *mut u32, data: &[u8]) -> Result<(), u32> {
    let room = n.read_unaligned() as usize;
    n.write_unaligned(data.len() as u32);
    if buf.is_null() || room < data.len() {
        return Err(ERROR_INSUFFICIENT_BUFFER);
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
    Ok(())
}

// ---- Einstellungen -----------------------------------------------------------------------------------------

const CONNECT_TIMEOUT: u32 = 2;
const SEND_TIMEOUT: u32 = 5;
const RECEIVE_TIMEOUT: u32 = 6;
const HANDLE_TYPE: u32 = 9;
const PARENT_HANDLE: u32 = 21;
const REQUEST_FLAGS: u32 = 23;
const USERNAME: u32 = 28;
const PASSWORD: u32 = 29;
const SECURITY_FLAGS: u32 = 31;
const URL: u32 = 34;
const PROXY: u32 = 38;
const USER_AGENT: u32 = 41;
const END_BROWSER_SESSION: u32 = 42;
const PROXY_USERNAME: u32 = 43;
const PROXY_PASSWORD: u32 = 44;
const CONTEXT_VALUE: u32 = 45;
const CONNECTED_STATE: u32 = 50;
const HTTP_DECODING: u32 = 65;
const PER_CONNECTION: u32 = 75;

fn timeout_at(option: u32) -> Option<usize> {
    match option {
        CONNECT_TIMEOUT => Some(0),
        SEND_TIMEOUT | 7 => Some(1),
        RECEIVE_TIMEOUT | 8 => Some(2),
        _ => None,
    }
}
unsafe fn set_option<U: Unit>(h: usize, option: u32, value: *const u8, n: u32) -> i32 {
    answer((|| {
        let handle = if h == 0 { None } else { Some(HANDLES.get(h).ok_or(ERROR_INVALID_HANDLE)?) };
        let number = || if n < 4 || value.is_null() { Err(ERROR_INSUFFICIENT_BUFFER) } else { Ok((value as *const u32).read_unaligned()) };
        let string = || read::<U>(value, n);
        let mut c = match &handle {
            Some(o) => o.config.lock().unwrap(),
            None => DEFAULTS.lock().unwrap(),
        };
        let c = &mut *c;
        match option {
            _ if timeout_at(option).is_some() => c.timeouts[timeout_at(option).expect("eben geprüft")] = number()?,
            SECURITY_FLAGS => c.security = number()?,
            PROXY => {
                let ps = wow::ptr_size();
                if value.is_null() || (n as usize) < 3 * ps {
                    return Err(ERROR_INSUFFICIENT_BUFFER);
                }
                let at = |i: usize| read::<U>(wow::get_ptr(value.add(i * ps)) as *const u8, u32::MAX);
                c.proxy = ProxyChoice::new((value as *const u32).read_unaligned(), at(1), at(2));
            }
            USER_AGENT => c.agent = string(),
            USERNAME => c.login.get_or_insert_with(Default::default).0 = string(),
            PASSWORD => c.login.get_or_insert_with(Default::default).1 = string(),
            PROXY_USERNAME => c.proxy_login.get_or_insert_with(Default::default).0 = string(),
            PROXY_PASSWORD => c.proxy_login.get_or_insert_with(Default::default).1 = string(),
            CONTEXT_VALUE if (n as usize) < wow::ptr_size() || value.is_null() => return Err(ERROR_INSUFFICIENT_BUFFER),
            CONTEXT_VALUE => c.context = wow::get_ptr(value),
            HTTP_DECODING => c.unpack = number()? != 0,
            END_BROWSER_SESSION => JAR.lock().unwrap().end_session(),
            // Geänderte Einstellungen lesen wir ohnehin jedes Mal neu (37, 39, 95). Der Rest sind Hinweise ohne
            // sichtbare Folge: Versuche, Wartezeit für Server (hat auch Windows nie umgesetzt), Puffer, Vorrang, Fassung, Codepage, Zahl der Verbindungen, kein Einwählen
            3 | 4 | 11 | 12 | 13 | 37 | 39 | 58 | 59 | 63 | 68 | 70 | 73 | 74 | 77 | 81 | 95 | 100..=103 => {}
            _ => return Err(INVALID_OPTION),
        }
        Ok(())
    })())
}
unsafe extern "win64" fn InternetSetOptionA(h: usize, option: u32, value: *const u8, n: u32) -> i32 {
    set_option::<Ansi>(h, option, value, n)
}
unsafe extern "win64" fn InternetSetOptionW(h: usize, option: u32, value: *const u8, n: u32) -> i32 {
    set_option::<Wide>(h, option, value, n)
}
/// Proxyliste und Ausnahmen, wie sie für diese Einstellungen gelten
fn proxy_of(c: &Config) -> (Option<String>, Option<String>) {
    match &c.proxy {
        ProxyChoice::System => super::winhttp::settings(),
        ProxyChoice::None => (None, None),
        ProxyChoice::Named { list, bypass } => (Some(list.clone()), Some(bypass.clone()).filter(|b| !b.is_empty())),
    }
}
/// INTERNET_PROXY_INFO: Zugriffsart, Liste, Ausnahmen; die Texte stehen dahinter im selben Puffer
unsafe fn query_proxy<U: Unit>(c: &Config, buf: *mut u8, n: *mut u32) -> Result<(), u32> {
    let ps = wow::ptr_size();
    let (list, bypass) = proxy_of(c);
    let mut data = vec![0u8; 3 * ps];
    data[0] = if list.is_some() { 3 } else { 1 };
    let mut starts = [0; 2];
    for (s, at) in [list, bypass].iter().zip(&mut starts) {
        if let Some(s) = s {
            *at = data.len();
            let v: Vec<u16> = s.encode_utf16().chain([0]).collect();
            data.extend(v.iter().flat_map(|c| c.to_le_bytes()[..U::BYTES].to_vec()));
        }
    }
    put(buf, n, &data)?;
    for (i, at) in starts.iter().enumerate().filter(|s| *s.1 != 0) {
        wow::put_ptr(buf.add((i + 1) * ps), buf as usize + at);
    }
    Ok(())
}
/// INTERNET_PER_CONN_OPTION_LIST beantworten: Größe, Name der Verbindung, Anzahl, fehlerhafter Eintrag, Einträge
unsafe fn query_connection<U: Unit>(c: &Config, list: *mut u8) -> Result<(), u32> {
    let ps = wow::ptr_size();
    let count = (list.add(2 * ps) as *const u32).read_unaligned();
    let items = wow::get_ptr(list.add(if ps == 8 { 24 } else { 16 })) as *mut u8;
    if items.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let (proxy, bypass) = proxy_of(c);
    let size = if ps == 8 { 16 } else { 12 };
    for i in 0..count as usize {
        let item = items.add(i * size);
        let value = item.add(if ps == 8 { 8 } else { 4 });
        let give = |s: &Option<String>| {
            // Das Programm gibt die Texte mit GlobalFree frei
            let p = s.as_ref().map_or(0, |s| {
                let mut n = s.encode_utf16().count() as u32 + 1;
                let p = super::sysinfo::LocalAlloc(0, n as usize * U::BYTES);
                let _ = write::<U>(p as *mut u8, &mut n, s, U::BYTES);
                p
            });
            wow::put_ptr(value, p);
        };
        match (item as *const u32).read_unaligned() {
            1 | 10 => (value as *mut u32).write_unaligned(1 | if proxy.is_some() { 2 } else { 0 }), // PROXY_TYPE_…
            2 => give(&proxy),
            3 => give(&bypass),
            4 | 6 | 9 => give(&None), // Proxy-Skripte kennen wir nicht
            5 | 7 => (value as *mut u32).write_unaligned(0),
            _ => {
                (list.add(2 * ps + 4) as *mut u32).write_unaligned(i as u32);
                return Err(ERROR_INVALID_PARAMETER);
            }
        }
    }
    Ok(())
}
unsafe fn query_option<U: Unit>(h: usize, option: u32, buf: *mut u8, n: *mut u32) -> i32 {
    answer((|| {
        if n.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let handle = if h == 0 { None } else { Some(HANDLES.get(h).ok_or(ERROR_INVALID_HANDLE)?) };
        let c = handle.as_ref().map_or_else(|| DEFAULTS.lock().unwrap().clone(), |o| o.config());
        let seen = handle.as_ref().map_or(Seen::default(), |o| o.seen.lock().unwrap().clone());
        let ps = wow::ptr_size();
        let text = |s: &str| write::<U>(buf, n, s, 1);
        let login = |l: &Option<Login>| l.clone().unwrap_or_default();
        let number = match (option, &handle) {
            _ if timeout_at(option).is_some() => c.timeouts[timeout_at(option).expect("eben geprüft")],
            (HANDLE_TYPE, Some(o)) => o.kind as u32,
            (PARENT_HANDLE, Some(o)) => return put(buf, n, &o.parent.to_le_bytes()[..ps]),
            // INTERNET_REQFLAG_VIA_PROXY gibt es nicht her, aus dem Zwischenspeicher kommt nie etwas
            (REQUEST_FLAGS, Some(_)) => 0,
            // SECURITY_FLAG_SECURE, dazu starke Verschlüsselung (andere vereinbaren wir nicht)
            (SECURITY_FLAGS, Some(_)) => c.security | if seen.secure { 0x2000_0001 } else { 0 },
            (36, Some(_)) => 128 * seen.secure as u32, // SECURITY_KEY_BITNESS
            (URL, Some(o)) if o.kind == Kind::Request => return text(&seen.url),
            (CONTEXT_VALUE, Some(_)) => return put(buf, n, &c.context.to_le_bytes()[..ps]),
            (USER_AGENT, _) => return text(&c.agent),
            (USERNAME, _) => return text(&login(&c.login).0),
            (PASSWORD, _) => return text(&login(&c.login).1),
            (PROXY_USERNAME, _) => return text(&login(&c.proxy_login).0),
            (PROXY_PASSWORD, _) => return text(&login(&c.proxy_login).1),
            (PROXY, _) => return query_proxy::<U>(&c, buf, n),
            (PER_CONNECTION, _) if buf.is_null() => return Err(ERROR_INVALID_PARAMETER),
            (PER_CONNECTION, _) => return query_connection::<U>(&c, buf),
            (CONNECTED_STATE, _) => {
                if super::netlist::overall() != 0 {
                    1
                } else {
                    2
                }
            }
            (HTTP_DECODING, _) => c.unpack as u32,
            (149, Some(_)) => 0, // HTTP_PROTOCOL_USED: HTTP/1.1
            _ => return Err(INVALID_OPTION),
        };
        put(buf, n, &number.to_le_bytes())
    })())
}
unsafe extern "win64" fn InternetQueryOptionA(h: usize, option: u32, buf: *mut u8, n: *mut u32) -> i32 {
    query_option::<Ansi>(h, option, buf, n)
}
unsafe extern "win64" fn InternetQueryOptionW(h: usize, option: u32, buf: *mut u8, n: *mut u32) -> i32 {
    query_option::<Wide>(h, option, buf, n)
}

// ---- Cookies -----------------------------------------------------------------------------------------------

/// INTERNET_COOKIE_HTTPONLY: auch Cookies, die für Skripte tabu sind
const HTTP_ONLY: u32 = 0x2000;
unsafe fn set_cookie<U: Unit>(url: *const u8, name: *const u8, data: *const u8, flags: u32) -> bool {
    if url.is_null() || data.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return false;
    }
    let Some(t) = Target::parse(&read::<U>(url, u32::MAX)) else {
        teb::set_last_error(12006);
        return false;
    };
    let data = read::<U>(data, u32::MAX);
    let line = if name.is_null() { data } else { format!("{}={data}", read::<U>(name, u32::MAX)) };
    let ok = JAR.lock().unwrap().set(&t, &line, flags & HTTP_ONLY == 0);
    if !ok {
        teb::set_last_error(INVALID_OPERATION);
    }
    ok
}
unsafe extern "win64" fn InternetSetCookieA(url: *const u8, name: *const u8, data: *const u8) -> i32 {
    set_cookie::<Ansi>(url, name, data, 0) as i32
}
unsafe extern "win64" fn InternetSetCookieW(url: *const u8, name: *const u8, data: *const u8) -> i32 {
    set_cookie::<Wide>(url, name, data, 0) as i32
}
/// InternetCookieState: 1 angenommen, 5 abgelehnt
unsafe extern "win64" fn InternetSetCookieExA(url: *const u8, name: *const u8, data: *const u8, flags: u32, _reserved: usize) -> u32 {
    if set_cookie::<Ansi>(url, name, data, flags) {
        1
    } else {
        5
    }
}
unsafe extern "win64" fn InternetSetCookieExW(url: *const u8, name: *const u8, data: *const u8, flags: u32, _reserved: usize) -> u32 {
    if set_cookie::<Wide>(url, name, data, flags) {
        1
    } else {
        5
    }
}
unsafe fn get_cookie<U: Unit>(url: *const u8, name: *const u8, buf: *mut u8, n: *mut u32, flags: u32) -> i32 {
    answer((|| {
        if url.is_null() || n.is_null() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let t = Target::parse(&read::<U>(url, u32::MAX)).ok_or(12006u32)?;
        let line = JAR.lock().unwrap().line(&t, flags & HTTP_ONLY == 0).unwrap_or_default();
        let name = read::<U>(name, u32::MAX);
        let wanted = |c: &&str| name.is_empty() || c.split('=').next() == Some(&name[..]);
        let line = line.split("; ").filter(wanted).collect::<Vec<_>>().join("; ");
        if line.is_empty() {
            return Err(ERROR_NO_MORE_ITEMS);
        }
        match write::<U>(buf, n, &line, U::BYTES) {
            Err(ERROR_INSUFFICIENT_BUFFER) if buf.is_null() => Ok(()), // nur nach der Größe gefragt
            r => r,
        }
    })())
}
unsafe extern "win64" fn InternetGetCookieA(url: *const u8, name: *const u8, buf: *mut u8, n: *mut u32) -> i32 {
    get_cookie::<Ansi>(url, name, buf, n, 0)
}
unsafe extern "win64" fn InternetGetCookieW(url: *const u8, name: *const u8, buf: *mut u8, n: *mut u32) -> i32 {
    get_cookie::<Wide>(url, name, buf, n, 0)
}
unsafe extern "win64" fn InternetGetCookieExA(url: *const u8, name: *const u8, buf: *mut u8, n: *mut u32, flags: u32, _r: usize) -> i32 {
    get_cookie::<Ansi>(url, name, buf, n, flags)
}
unsafe extern "win64" fn InternetGetCookieExW(url: *const u8, name: *const u8, buf: *mut u8, n: *mut u32, flags: u32, _r: usize) -> i32 {
    get_cookie::<Wide>(url, name, buf, n, flags)
}

// ---- Zustand und Zeit --------------------------------------------------------------------------------------

unsafe extern "win64" fn InternetGetConnectedState(flags: *mut u32, _reserved: u32) -> i32 {
    const LAN: u32 = 2;
    const THROUGH_PROXY: u32 = 4;
    let on = super::netlist::overall() != 0;
    if !flags.is_null() {
        let proxy = super::winhttp::settings().0.is_some();
        flags.write_unaligned(if on { LAN | if proxy { THROUGH_PROXY } else { 0 } } else { 0 });
    }
    on as i32
}
unsafe fn connected_name<U: Unit>(flags: *mut u32, name: *mut u8, room: u32) -> i32 {
    if !name.is_null() && room > 0 {
        let mut room = room;
        if write::<U>(name, &mut room, "LAN", U::BYTES).is_err() {
            U::store(name, 0);
        }
    }
    InternetGetConnectedState(flags, 0)
}
unsafe extern "win64" fn InternetGetConnectedStateExA(flags: *mut u32, name: *mut u8, room: u32, _reserved: u32) -> i32 {
    connected_name::<Ansi>(flags, name, room)
}
unsafe extern "win64" fn InternetGetConnectedStateExW(flags: *mut u32, name: *mut u8, room: u32, _reserved: u32) -> i32 {
    connected_name::<Wide>(flags, name, room)
}
extern "win64" fn InternetAttemptConnect(_reserved: u32) -> u32 {
    const ERROR_NOT_CONNECTED: u32 = 2250;
    if super::netlist::overall() != 0 {
        0
    } else {
        ERROR_NOT_CONNECTED
    }
}
/// Mit FLAG_ICC_FORCE_CONNECTION wird wirklich eine Verbindung versucht, sonst zählt der Zustand des Netzes.
unsafe fn check<U: Unit>(url: *const u8, flags: u32) -> i32 {
    let proxy = DEFAULTS.lock().unwrap().proxy.chooser();
    let target = if url.is_null() { None } else { Target::parse(&read::<U>(url, u32::MAX)) };
    let ok = match target {
        Some(t) if flags & 1 != 0 => http::reachable(&t, proxy(&t).map(|p| p.0).as_deref(), Duration::from_secs(10)),
        None if !url.is_null() => return answer(Err(12006)),
        _ => super::netlist::overall() != 0,
    };
    answer(if ok { Ok(()) } else { Err(http::CANNOT_CONNECT) })
}
unsafe extern "win64" fn InternetCheckConnectionA(url: *const u8, flags: u32, _reserved: u32) -> i32 {
    check::<Ansi>(url, flags)
}
unsafe extern "win64" fn InternetCheckConnectionW(url: *const u8, flags: u32, _reserved: u32) -> i32 {
    check::<Wide>(url, flags)
}
/// Fragen (Anmeldung, zweifelhaftes Zertifikat) können wir nicht stellen. Das kommt einem Abbruch durch den
/// Nutzer gleich, nie einer Zustimmung.
extern "win64" fn InternetErrorDlg(_window: usize, _request: usize, error: u32, _flags: u32, _data: usize) -> u32 {
    if error == 0 {
        0
    } else {
        ERROR_CANCELLED
    }
}
/// Texte des Servers gibt es nur bei FTP.
unsafe fn response_info(error: *mut u32, n: *mut u32) -> i32 {
    if error.is_null() || n.is_null() {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    error.write_unaligned(0);
    n.write_unaligned(0);
    1
}
unsafe extern "win64" fn InternetGetLastResponseInfoA(error: *mut u32, _buf: usize, n: *mut u32) -> i32 {
    response_info(error, n)
}
unsafe extern "win64" fn InternetGetLastResponseInfoW(error: *mut u32, _buf: usize, n: *mut u32) -> i32 {
    response_info(error, n)
}
unsafe fn time_text<U: Unit>(st: *const [u16; 8], rfc: u32, buf: *mut u8, room: u32) -> i32 {
    if st.is_null() || buf.is_null() || rfc != 0 {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    let mut room = room;
    answer(http::format_date(&st.read_unaligned()).ok_or(ERROR_INVALID_PARAMETER).and_then(|s| write::<U>(buf, &mut room, &s, 1)))
}
unsafe extern "win64" fn InternetTimeFromSystemTimeA(st: *const [u16; 8], rfc: u32, buf: *mut u8, room: u32) -> i32 {
    time_text::<Ansi>(st, rfc, buf, room)
}
unsafe extern "win64" fn InternetTimeFromSystemTimeW(st: *const [u16; 8], rfc: u32, buf: *mut u8, room: u32) -> i32 {
    time_text::<Wide>(st, rfc, buf, room)
}
unsafe fn time_value<U: Unit>(s: *const u8, st: *mut [u16; 8]) -> i32 {
    if s.is_null() || st.is_null() {
        return answer(Err(ERROR_INVALID_PARAMETER));
    }
    let t = http::parse_date(&read::<U>(s, u32::MAX)).and_then(|t| super::nls::ft_to_st(super::fs::filetime(t as i64, 0)));
    answer(t.map(|t| st.write_unaligned(t)).ok_or(ERROR_INVALID_PARAMETER))
}
unsafe extern "win64" fn InternetTimeToSystemTimeA(s: *const u8, st: *mut [u16; 8], _reserved: u32) -> i32 {
    time_value::<Ansi>(s, st)
}
unsafe extern "win64" fn InternetTimeToSystemTimeW(s: *const u8, st: *mut [u16; 8], _reserved: u32) -> i32 {
    time_value::<Wide>(s, st)
}

// ---- Zwischenspeicher: immer leer, Abrufe kommen stets vom Server ------------------------------------------

extern "win64" fn GetUrlCacheEntryInfoA(_url: usize, _info: usize, _n: usize) -> i32 {
    answer(Err(ERROR_FILE_NOT_FOUND))
}
extern "win64" fn GetUrlCacheEntryInfoW(_url: usize, _info: usize, _n: usize) -> i32 {
    answer(Err(ERROR_FILE_NOT_FOUND))
}
extern "win64" fn DeleteUrlCacheEntryA(_url: usize) -> i32 {
    answer(Err(ERROR_FILE_NOT_FOUND))
}
extern "win64" fn DeleteUrlCacheEntryW(_url: usize) -> i32 {
    answer(Err(ERROR_FILE_NOT_FOUND))
}
extern "win64" fn FindFirstUrlCacheEntryA(_pattern: usize, _info: usize, _n: usize) -> usize {
    answer_handle(Err(ERROR_NO_MORE_ITEMS))
}
extern "win64" fn FindFirstUrlCacheEntryW(_pattern: usize, _info: usize, _n: usize) -> usize {
    answer_handle(Err(ERROR_NO_MORE_ITEMS))
}
extern "win64" fn RetrieveUrlCacheEntryFileA(_url: usize, _info: usize, _n: usize, _reserved: u32) -> i32 {
    answer(Err(ERROR_FILE_NOT_FOUND))
}
extern "win64" fn RetrieveUrlCacheEntryFileW(_url: usize, _info: usize, _n: usize, _reserved: u32) -> i32 {
    answer(Err(ERROR_FILE_NOT_FOUND))
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        InternetOpenA,
        InternetOpenW,
        InternetCloseHandle,
        InternetSetStatusCallbackA,
        InternetSetStatusCallbackW,
        InternetSetStatusCallback,
        InternetConnectA,
        InternetConnectW,
        HttpOpenRequestA,
        HttpOpenRequestW,
        HttpAddRequestHeadersA,
        HttpAddRequestHeadersW,
        HttpSendRequestA,
        HttpSendRequestW,
        HttpSendRequestExA,
        HttpSendRequestExW,
        HttpEndRequestA,
        HttpEndRequestW,
        InternetWriteFile,
        InternetOpenUrlA,
        InternetOpenUrlW,
        InternetReadFile,
        InternetReadFileExA,
        InternetReadFileExW,
        InternetQueryDataAvailable,
        InternetSetFilePointer,
        HttpQueryInfoA,
        HttpQueryInfoW,
        InternetSetOptionA,
        InternetSetOptionW,
        InternetQueryOptionA,
        InternetQueryOptionW,
        InternetSetCookieA,
        InternetSetCookieW,
        InternetSetCookieExA,
        InternetSetCookieExW,
        InternetGetCookieA,
        InternetGetCookieW,
        InternetGetCookieExA,
        InternetGetCookieExW,
        InternetGetConnectedState,
        InternetGetConnectedStateExA,
        InternetGetConnectedStateExW,
        InternetAttemptConnect,
        InternetCheckConnectionA,
        InternetCheckConnectionW,
        InternetErrorDlg,
        InternetGetLastResponseInfoA,
        InternetGetLastResponseInfoW,
        InternetTimeFromSystemTimeA,
        InternetTimeFromSystemTimeW,
        InternetTimeToSystemTimeA,
        InternetTimeToSystemTimeW,
        GetUrlCacheEntryInfoA,
        GetUrlCacheEntryInfoW,
        DeleteUrlCacheEntryA,
        DeleteUrlCacheEntryW,
        FindFirstUrlCacheEntryA,
        FindFirstUrlCacheEntryW,
        RetrieveUrlCacheEntryFileA,
        RetrieveUrlCacheEntryFileW,
        InternetCrackUrlA,
        InternetCrackUrlW,
        InternetCreateUrlA,
        InternetCreateUrlW,
        InternetCanonicalizeUrlA,
        InternetCanonicalizeUrlW,
        InternetCombineUrlA,
        InternetCombineUrlW,
    ]
}
