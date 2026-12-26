#![allow(non_snake_case)]
//! WS_CHANNEL: eine Anfrage und ihre Antwort über HTTP(S). Nur WS_CHANNEL_TYPE_REQUEST; der Abruf selbst steckt in [`http`].

use super::message::Message;
use super::reader::Encoding;
use super::*;
use crate::win::http::{self, Cancel, Exchange, Follow, Jar, Limits, Login, Options, Target, Trust};
use crate::win::nethandle::ProxyChoice;
use crate::wow;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REQUEST: u32 = 8;
const HTTP: u32 = 0;
// WS_ENCODING
const MTOM_UTF8: u32 = 2;
const UTF8: u32 = 5;
const RAW: u32 = 8;

/// Alles, was Kanal und Dienst-Proxy beim Anlegen festlegen
#[derive(Clone)]
pub struct Config {
    pub encoding: u32,
    envelope: Option<u32>,
    addressing: Option<u32>,
    /// größte Nachricht in Bytes
    max: u64,
    /// Verbinden, Senden, Antwort abwarten, Empfangen, in Millisekunden
    pub times: [u32; 4],
    follow: bool,
    cookies: bool,
    proxy: ProxyChoice,
    login: Option<Login>,
    proxy_login: Option<Login>,
    /// WS_HTTP_MESSAGE_MAPPING: HTTP-Verb aus der Nachricht; Status und Statustext in die Nachricht
    verb: bool,
    status: u32,
    request_headers: Vec<String>,
    response_headers: Vec<String>,
}
impl Config {
    pub fn new() -> Config {
        Config {
            encoding: UTF8,
            envelope: None,
            addressing: None,
            max: 65536,
            times: [30_000, 30_000, 30_000, 30_000],
            follow: false,
            cookies: true,
            proxy: ProxyChoice::System,
            login: None,
            proxy_login: None,
            verb: false,
            status: 0,
            request_headers: Vec::new(),
            response_headers: Vec::new(),
        }
    }
    fn envelope(&self) -> u32 {
        self.envelope.unwrap_or(if self.encoding == RAW { 3 } else { 2 })
    }
    fn addressing(&self) -> u32 {
        self.addressing.unwrap_or(if self.encoding == RAW { 3 } else { 2 })
    }
    pub fn message(&self) -> Message {
        Message::new(self.envelope(), self.addressing())
    }
    fn encoder(&self) -> Encoding {
        match self.encoding {
            RAW => Encoding::Raw,
            MTOM_UTF8 => Encoding::Mtom,
            6 => Encoding::Text(3),
            7 => Encoding::Text(2),
            _ => Encoding::Text(1),
        }
    }
    /// WS_CHANNEL_PROPERTY-Liste übernehmen
    ///
    /// # Safety
    /// `props` zeigt auf `count` Eigenschaften des Programms.
    pub unsafe fn channel_properties(&mut self, props: usize, count: u32) -> Res<()> {
        for (id, value, size) in properties(props, count) {
            let number = || property_number(value, size);
            match id {
                0 | 1 => self.max = number()?,
                4 => {
                    self.encoding = number()? as u32;
                    if !matches!(self.encoding, MTOM_UTF8 | UTF8..=RAW) {
                        return unsupported("This message encoding");
                    }
                }
                5 => self.envelope = Some(number()? as u32),
                6 => self.addressing = Some(number()? as u32),
                12..=15 => self.times[[0, 1, 2, 3][id as usize - 12]] = number()? as u32,
                17 if number()? == 0 => self.times = [u32::MAX; 4],
                39 => self.cookies = number()? != 1,
                40 => match number()? {
                    1 => self.proxy = ProxyChoice::System,
                    2 => self.proxy = ProxyChoice::None,
                    _ => {}
                },
                41 if value != 0 => {
                    let mut l = Look(value);
                    let (list, bypass) = (String::from_utf16_lossy(&l.string()), String::from_utf16_lossy(&l.string()));
                    self.proxy = ProxyChoice::Named { list, bypass };
                }
                42 if value != 0 => self.mapping(value),
                43 => self.follow = number()? != 0,
                44 => return unsupported("A redirect callback"),
                24..=26 | 36 | 37 => return unsupported("A custom channel"),
                _ => {} // Grenzen und Feinheiten ohne sichtbare Wirkung
            }
        }
        Ok(())
    }
    unsafe fn mapping(&mut self, p: usize) {
        let mut l = Look(p);
        let (request, response) = (l.num::<u32>(), l.num::<u32>());
        self.verb = request & 2 != 0;
        self.status = response & 3;
        let mut names = || -> Vec<String> {
            let (list, n) = (l.ptr(), l.num::<u32>() as usize);
            let one = |i: usize| String::from_utf8_lossy(&Look(get_ptr((list + i * ptr_size()) as *const u8)).xml()).into_owned();
            (0..if list == 0 { 0 } else { n }).map(one).collect()
        };
        self.request_headers = names();
        self.response_headers = names();
    }
    /// WS_SECURITY_DESCRIPTION: TLS geht immer, HTTP-Anmeldung nur mit Name und Passwort („Basic“)
    ///
    /// # Safety
    /// `p` ist null oder zeigt auf eine solche Struktur.
    pub unsafe fn security(&mut self, p: usize) -> Res<()> {
        if p == 0 {
            return Ok(());
        }
        let mut l = Look(p);
        let (list, n) = (l.ptr(), l.num::<u32>() as usize);
        for i in 0..n {
            let mut b = Look(get_ptr((list + i * ptr_size()) as *const u8));
            let kind: u32 = b.num();
            let (props, count) = (b.ptr(), b.num::<u32>());
            b.align(ptr_size());
            self.binding(kind, props, count, b.ptr())?;
        }
        Ok(())
    }
    /// Eine Sicherheitsbindung; `credential` ist ihr Zertifikat oder ihre Zugangsdaten
    ///
    /// # Safety
    /// Wie [`Config::security`].
    pub unsafe fn binding(&mut self, kind: u32, props: usize, count: u32, credential: usize) -> Res<()> {
        match kind {
            1 if credential == 0 => Ok(()),
            1 => unsupported("A client certificate"),
            3 => {
                let mut target = 1;
                let mut scheme = 16;
                for (id, value, size) in properties(props, count) {
                    match id {
                        6 => scheme = property_number(value, size)? as u32,
                        7 => target = property_number(value, size)? as u32,
                        _ => {}
                    }
                }
                if credential == 0 || scheme & 2 == 0 {
                    // Negotiate, NTLM und Digest: Der Server lehnt ab, und das meldet der Kanal mit dem passenden Fehler
                    return Ok(());
                }
                let mut c = Look(credential);
                if c.num::<u32>() != 1 {
                    return Ok(());
                }
                let login = Some((String::from_utf16_lossy(&c.string()), String::from_utf16_lossy(&c.string())));
                *(if target == 2 { &mut self.proxy_login } else { &mut self.login }) = login;
                Ok(())
            }
            _ => unsupported("Message level security"),
        }
    }
    fn options(&self) -> Options {
        let time = |i: usize| (!matches!(self.times[i], 0 | u32::MAX)).then(|| Duration::from_millis(self.times[i] as u64));
        Options {
            limits: Limits { connect: time(0), send: time(1), response: time(2), receive: time(3) },
            trust: Trust::default(),
            proxy: self.proxy.chooser(),
            follow: if self.follow { Follow::KeepSecure } else { Follow::Never },
            max_redirects: 10,
            cookies: self.cookies,
            keep_alive: true,
            unpack: 3,
            login: self.login.clone(),
            proxy_login: self.proxy_login.clone(),
        }
    }
}
/// Adresse aus WS_ENDPOINT_ADDRESS
///
/// # Safety
/// `address` ist null oder zeigt auf eine solche Struktur.
pub unsafe fn target(address: usize) -> Res<(String, Target)> {
    if address == 0 {
        return fault(E_INVALIDARG, "The address is NULL.");
    }
    let url = String::from_utf16_lossy(&Look(address).string());
    match Target::parse(&url) {
        Some(t) => Ok((url, t)),
        None => fault(INVALID_URL, format!("The address '{url}' is not a valid HTTP URL.")),
    }
}
fn net_fault<T>(e: http::Fault) -> Res<T> {
    let (hr, text) = match e {
        http::TIMEOUT => (TIMED_OUT, "The operation timed out."),
        http::CANCELLED => (OPERATION_ABORTED, "The operation was aborted."),
        http::NAME_NOT_RESOLVED => (NOT_FOUND, "The server name could not be resolved."),
        http::CANNOT_CONNECT => (UNREACHABLE, "The server could not be reached."),
        http::CONNECTION => (DISCONNECTED, "The connection was closed."),
        http::INVALID_RESPONSE | http::HEADER_OVERFLOW => (INVALID_FORMAT, "The HTTP response is not valid."),
        http::REDIRECT_FAILED => (ENDPOINT_FAILURE, "There were too many redirects."),
        // Alles Übrige aus dieser Schicht sind Fehler beim Prüfen des Zertifikats
        _ => (VERIFICATION_FAILURE, "The secure connection could not be verified."),
    };
    Err(Fault { hr, text: text.into(), origin: (0x8007_0000 | e) as i32, soap: None })
}
/// HTTP-Status ohne SOAP-Antwort
fn status_fault(status: u32, reason: &str, asks: &str) -> Fault {
    let scheme = asks.trim_start().split([' ', ',']).next().unwrap_or("").to_ascii_lowercase();
    let auth = |base: u32, denied: i32| match &scheme[..] {
        "basic" => (WS + base) as i32,
        "digest" => (WS + base + 1) as i32,
        "ntlm" => (WS + base + 2) as i32,
        "negotiate" => (WS + base + 3) as i32,
        _ => denied,
    };
    let hr = match status {
        401 => auth(0x1C, ACCESS_DENIED),
        403 => ACCESS_DENIED,
        404 | 410 => NOT_FOUND,
        407 => auth(0x18, PROXY_DENIED),
        408 | 504 => TIMED_OUT,
        502 => PROXY_FAILURE,
        503 => TOO_BUSY,
        _ => ENDPOINT_FAILURE,
    };
    Fault { hr, text: format!("The server returned HTTP status code '{status}' with text '{reason}'."), origin: 0, soap: None }
}

pub struct Channel {
    pub config: Config,
    /// WS_CHANNEL_STATE
    state: u32,
    to: Option<(String, Target)>,
    cancel: Arc<Cancel>,
    jar: Arc<Mutex<Jar>>,
    exchange: Option<Exchange>,
}
impl Channel {
    pub fn new(config: Config) -> Channel {
        Channel { config, state: 0, to: None, cancel: Arc::default(), jar: Arc::default(), exchange: None }
    }
    pub fn open(&mut self, to: (String, Target)) {
        self.to = Some(to);
        self.state = 3;
    }
    /// Anfragen eines Dienst-Proxys teilen sich Cookies und Abbruch
    pub fn shared(config: Config, to: (String, Target), cancel: Arc<Cancel>, jar: Arc<Mutex<Jar>>) -> Channel {
        Channel { config, state: 3, to: Some(to), cancel, jar, exchange: None }
    }
    pub fn begin_write(&mut self, m: &mut Message) -> Res<()> {
        let Some((url, _)) = &self.to else { return fault(INVALID_OPERATION, "The channel is not open.") };
        m.address(url)?;
        m.begin_write(self.config.encoder())
    }
    pub fn end_write(&mut self, m: &mut Message) -> Res<()> {
        let (body, boundary) = m.end_write()?;
        let Some((_, target)) = self.to.clone() else { return fault(INVALID_OPERATION, "The channel is not open.") };
        if body.len() as u64 > self.config.max && self.config.encoding != RAW {
            return fault(QUOTA_EXCEEDED, format!("The message is larger than the quota of {} bytes.", self.config.max));
        }
        let mapped = |n: &str| m.mapped.iter().find(|h| h.0.eq_ignore_ascii_case(n)).map(|h| h.1.clone());
        let verb = if self.config.verb { mapped("Verb") } else { None };
        let mut x = Exchange::new(target, verb.as_deref().unwrap_or("POST"), self.config.options(), self.jar.clone(), self.cancel.clone());
        let mut fields: Vec<(String, String)> =
            m.mapped.iter().filter(|h| self.config.request_headers.iter().any(|n| n.eq_ignore_ascii_case(&h.0))).cloned().collect();
        let action = String::from_utf8_lossy(&m.action).into_owned();
        let kind = self.content_type(m.envelope, &action, boundary.as_deref());
        if let Some(k) = kind.filter(|_| http::field(&fields, "Content-Type").is_none()) {
            fields.push(("Content-Type".into(), k));
        }
        if m.envelope == 1 && http::field(&fields, "SOAPAction").is_none() {
            fields.push(("SOAPAction".into(), format!("\"{action}\"")));
        }
        x.fields = fields;
        self.exchange = None;
        x.send(&body, body.len() as u64, &|_| {}).or_else(net_fault)?;
        self.exchange = Some(x);
        Ok(())
    }
    fn content_type(&self, envelope: u32, action: &str, boundary: Option<&str>) -> Option<String> {
        let soap = if envelope == 1 { "text/xml" } else { "application/soap+xml" };
        if let Some(b) = boundary {
            let action = if envelope == 1 { String::new() } else { format!("; action=\"{action}\"") };
            return Some(format!(
                "multipart/related; type=\"application/xop+xml\"; start=\"<http://tempuri.org/0>\"; boundary=\"{b}\"; start-info=\"{soap}\"{action}"
            ));
        }
        let charset = match self.config.encoding {
            RAW => return None,
            6 => "utf-16BE",
            7 => "utf-16LE",
            _ => "utf-8",
        };
        match envelope {
            2 if !action.is_empty() => Some(format!("{soap}; charset={charset}; action=\"{action}\"")),
            3 => Some(format!("text/xml; charset={charset}")),
            _ => Some(format!("{soap}; charset={charset}")),
        }
    }
    /// Antwort holen; danach steht der Leser der Nachricht am Anfang ihres Inhalts
    pub fn read(&mut self, m: &mut Message) -> Res<()> {
        let Some(mut x) = self.exchange.take() else { return fault(INVALID_OPERATION, "There is no response to read.") };
        x.receive(&|_| {}).or_else(net_fault)?;
        let mut body = Vec::new();
        loop {
            let n = x.available().or_else(net_fault)?;
            if n == 0 {
                break;
            }
            let at = body.len();
            if (at + n) as u64 > self.config.max {
                return fault(QUOTA_EXCEEDED, format!("The message is larger than the quota of {} bytes.", self.config.max));
            }
            body.resize(at + n, 0);
            x.read(&mut body[at..]).or_else(net_fault)?;
        }
        let Some(head) = &x.head else { return fault(DISCONNECTED, "The connection was closed.") };
        let (status, reason) = (head.status, head.reason.clone());
        let asks = head.get(if status == 407 { "Proxy-Authenticate" } else { "WWW-Authenticate" }).unwrap_or("");
        for n in &self.config.response_headers {
            let all: Vec<&str> = head.fields.iter().filter(|f| f.0.eq_ignore_ascii_case(n)).map(|f| &f.1[..]).collect();
            if !all.is_empty() {
                m.mapped.push((n.clone(), all.join(", ")));
            }
        }
        if self.config.status & 1 != 0 {
            m.mapped.push(("StatusCode".into(), status.to_string()));
        }
        if self.config.status & 2 != 0 {
            m.mapped.push(("StatusText".into(), reason.clone()));
        }
        let kind = head.get("Content-Type").unwrap_or("").to_ascii_lowercase();
        let good = (200..300).contains(&status);
        // SOAP-Fehler kommen mit 500 oder 400 und sind trotzdem gültige Nachrichten
        let soap = matches!(status, 400 | 500) && m.envelope != 3 && (kind.contains("xml") || kind.starts_with("multipart/"));
        if !good && !soap && self.config.status & 1 == 0 {
            return Err(status_fault(status, &reason, asks));
        }
        let encoding = match () {
            _ if self.config.encoding == RAW => Encoding::Raw,
            _ if kind.starts_with("multipart/") => Encoding::Mtom,
            _ => Encoding::Text(0),
        };
        let r = m.begin_read(body, encoding);
        if !good && soap && r.is_err() {
            return Err(status_fault(status, &reason, asks));
        }
        r
    }
}

/// Arbeit, die auf das Netz wartet: mit WS_ASYNC_CONTEXT in einem eigenen Thread, danach der Rückruf
///
/// # Safety
/// `context` und `error` stammen vom Programm; die Objekte, die `work` anfasst, leben bis zum Rückruf.
pub unsafe fn run(context: usize, error: usize, work: impl FnOnce() -> Res<i32> + Send + 'static) -> i32 {
    if context == 0 {
        return answer(error, work());
    }
    let mut l = Look(context);
    let (callback, state) = (l.ptr(), l.ptr());
    if callback == 0 {
        return answer(error, fault(E_INVALIDARG, "The callback is NULL."));
    }
    crate::win::sync::spawn_app_thread(move || {
        // SAFETY: laut WS_ASYNC_CONTEXT bleiben Fehlerobjekt und Zustand bis zum Rückruf gültig
        unsafe {
            let hr = answer(error, work());
            wow::call_app(callback, &[hr as u32 as usize, 1, state]); // WS_LONG_CALLBACK: der Thread gehört nur diesem Aufruf
        }
    });
    WS_S_ASYNC
}

unsafe extern "win64" fn WsCreateChannel(
    kind: u32,
    binding: u32,
    props: usize,
    count: u32,
    security: usize,
    out: *mut u8,
    error: usize,
) -> i32 {
    create(out, error, || {
        if kind != REQUEST || binding != HTTP {
            return unsupported("A channel that is not an HTTP request channel");
        }
        let mut c = Config::new();
        c.channel_properties(props, count)?;
        c.security(security)?;
        Ok(Channel::new(c))
    })
}
unsafe extern "win64" fn WsFreeChannel(channel: usize) {
    free::<Channel>(channel);
}
unsafe extern "win64" fn WsOpenChannel(channel: usize, address: usize, _context: usize, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let c = object::<Channel>(channel)?;
            if c.state != 0 {
                return fault(INVALID_OPERATION, "The channel was already opened.");
            }
            c.open(target(address)?);
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsCloseChannel(channel: usize, _context: usize, error: usize) -> i32 {
    answer(
        error,
        object::<Channel>(channel).map(|c| {
            c.exchange = None;
            c.state = 6;
            0
        }),
    )
}
unsafe extern "win64" fn WsAbortChannel(channel: usize, error: usize) -> i32 {
    // Darf laut Doku neben einem laufenden Aufruf kommen, deshalb nur ein Blick auf den Abbruch-Schalter
    let c = (channel as *const Channel).as_ref().map(|c| c.cancel.clone());
    answer(
        error,
        match c {
            Some(c) => {
                c.cancel();
                Ok(0)
            }
            None => fault(E_INVALIDARG, "The channel is NULL."),
        },
    )
}
unsafe extern "win64" fn WsResetChannel(channel: usize, error: usize) -> i32 {
    answer(
        error,
        object::<Channel>(channel).and_then(|c| {
            if !matches!(c.state, 0 | 6) {
                return fault(INVALID_OPERATION, "The channel is still open.");
            }
            *c = Channel::new(c.config.clone());
            Ok(0)
        }),
    )
}
unsafe extern "win64" fn WsGetChannelProperty(channel: usize, id: u32, value: usize, size: u32, error: usize) -> i32 {
    answer(
        error,
        object::<Channel>(channel).and_then(|c| {
            let v = match id {
                0 => c.config.max as u32,
                4 => c.config.encoding,
                5 => c.config.envelope(),
                6 => c.config.addressing(),
                8 => c.state,
                12..=15 => c.config.times[id as usize - 12],
                18 => 0,
                34 => REQUEST,
                43 => c.config.follow as u32,
                _ => return unsupported("This channel property"),
            };
            give(&v.to_le_bytes(), value, size)
        }),
    )
}
unsafe extern "win64" fn WsCreateMessageForChannel(channel: usize, _props: usize, _count: u32, out: *mut u8, error: usize) -> i32 {
    create(out, error, || Ok(object::<Channel>(channel)?.config.message()))
}
unsafe extern "win64" fn WsWriteMessageStart(channel: usize, message: usize, _context: usize, error: usize) -> i32 {
    answer(error, (|| object::<Channel>(channel)?.begin_write(object(message)?).map(|_| 0))())
}
unsafe extern "win64" fn WsWriteMessageEnd(channel: usize, message: usize, context: usize, error: usize) -> i32 {
    run(context, error, move || object::<Channel>(channel)?.end_write(object(message)?).map(|_| 0))
}
unsafe extern "win64" fn WsReadMessageStart(channel: usize, message: usize, context: usize, error: usize) -> i32 {
    run(context, error, move || object::<Channel>(channel)?.read(object(message)?).map(|_| 0))
}
unsafe extern "win64" fn WsReadMessageEnd(channel: usize, message: usize, _context: usize, error: usize) -> i32 {
    answer(error, object::<Channel>(channel).and_then(|_| object::<Message>(message)?.end_read()).map(|_| 0))
}
unsafe extern "win64" fn WsAbandonMessage(channel: usize, message: usize, error: usize) -> i32 {
    answer(
        error,
        (|| {
            object::<Channel>(channel)?.exchange = None;
            object::<Message>(message)?.state = super::message::DONE;
            Ok(0)
        })(),
    )
}

pub fn exports() -> super::super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WsAbandonMessage,
        WsAbortChannel,
        WsCloseChannel,
        WsCreateChannel,
        WsCreateMessageForChannel,
        WsFreeChannel,
        WsGetChannelProperty,
        WsOpenChannel,
        WsReadMessageEnd,
        WsReadMessageStart,
        WsResetChannel,
        WsWriteMessageEnd,
        WsWriteMessageStart,
    ]
}
