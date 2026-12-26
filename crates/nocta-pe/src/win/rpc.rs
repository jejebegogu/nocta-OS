#![allow(non_snake_case)]
//! rpcrt4.dll: Entfernte Prozeduraufrufe (RPC) zwischen Programmen auf diesem Rechner (D-177).
//!
//! Ein Dienst öffnet einen Endpunkt und meldet Schnittstellen an, ein anderes Programm verbindet sich über eine
//! „Verbindungszeichenkette“ und ruft die Prozeduren wie eigene Funktionen. Der Weg dazwischen ist ein eigener:
//! ein Unix-Socket im Laufzeitordner des Benutzers. Er gilt für ncalrpc und für ncacn_np auf dem eigenen Rechner; Aufrufe
//! über das Netz lehnt Nocta ab (KI-PE-085).
//!
//! Quellen: Microsoft-Dokumentation „RpcServerUseProtseqEpW“, „RpcServerRegisterIf2“, „RpcServerRegisterIf3“,
//! „RpcServerListen“, „RpcStringBindingComposeW“, „RpcBindingSetAuthInfoExW“, „RpcBindingInqAuthClientW“,
//! „RpcMgmtWaitServerListen“, „RPC_IF_CALLBACK_FN“, „String Binding“ und „RPC Return Values“; Aufbau von
//! RPC_SERVER_INTERFACE nach der öffentlichen Kopfdatei rpcdcep.h.

mod call;
mod ndr;

use super::fs::str_w;
use super::{heap, security, seh, seh32, sync};
use crate::wow::{self, get_ptr, ptr_size, put_ptr};
use std::cell::Cell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex};

const RPC_S_OK: u32 = 0;
const ERROR_ACCESS_DENIED: u32 = 5;
const RPC_S_OUT_OF_MEMORY: u32 = 14;
const ERROR_INVALID_PARAMETER: u32 = 87;
const RPC_S_INVALID_STRING_BINDING: u32 = 1700;
const RPC_S_INVALID_BINDING: u32 = 1702;
const RPC_S_PROTSEQ_NOT_SUPPORTED: u32 = 1703;
const RPC_S_INVALID_ENDPOINT_FORMAT: u32 = 1706;
const RPC_S_ALREADY_LISTENING: u32 = 1713;
const RPC_S_NO_PROTSEQS_REGISTERED: u32 = 1714;
const RPC_S_NOT_LISTENING: u32 = 1715;
const RPC_S_UNKNOWN_IF: u32 = 1717;
const RPC_S_NO_BINDINGS: u32 = 1718;
const RPC_S_SERVER_UNAVAILABLE: u32 = 1722;
const RPC_S_NO_CALL_ACTIVE: u32 = 1725;
const RPC_S_CALL_FAILED: u32 = 1726;
const RPC_S_PROCNUM_OUT_OF_RANGE: u32 = 1745;
const RPC_S_BINDING_HAS_NO_AUTH: u32 = 1746;
const RPC_S_DUPLICATE_ENDPOINT: u32 = 1740;
const RPC_S_CANNOT_SUPPORT: u32 = 1764;

const RPC_IF_AUTOLISTEN: u32 = 1;
const RPC_IF_ALLOW_SECURE_ONLY: u32 = 8;

/// Prozedurnummer, mit der nur gefragt wird, ob der Dienst zuhört
const PING: u32 = u32::MAX;
const MAGIC: u32 = 0x4350_524E;
const MAX_CALL: usize = 256 << 20;

// ---- Verbindungen -------------------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Binding {
    object: Option<String>,
    protseq: String,
    network: String,
    endpoint: String,
    options: String,
    /// (Schutzstufe, Verfahren), wie vom Programm verlangt
    auth: Option<(u32, u32)>,
}
impl Binding {
    /// Steht der Dienst auf diesem Rechner?
    fn local(&self) -> bool {
        let n = self.network.trim_start_matches('\\');
        n.is_empty() || n == "." || n.eq_ignore_ascii_case("localhost") || n.eq_ignore_ascii_case(&super::sysinfo::host_name())
    }
}

/// Griffe sind Nummern, keine Zeiger: ein alter oder falscher Griff wird erkannt statt gelesen
static BINDINGS: Mutex<Option<(usize, HashMap<usize, Binding>)>> = Mutex::new(None);

fn add_binding(b: Binding) -> usize {
    let mut g = BINDINGS.lock().unwrap();
    let (next, all) = g.get_or_insert_with(|| (0x0B1D_0000, HashMap::new()));
    *next += 16;
    all.insert(*next, b);
    *next
}
fn with_binding<R>(h: usize, f: impl FnOnce(&mut Binding) -> R) -> Option<R> {
    BINDINGS.lock().unwrap().as_mut()?.1.get_mut(&h).map(f)
}
fn drop_binding(h: usize) -> bool {
    BINDINGS.lock().unwrap().as_mut().is_some_and(|b| b.1.remove(&h).is_some())
}

/// `[Objekt@]Protokoll:Rechner[Endpunkt,Optionen]`
fn compose(b: &Binding) -> String {
    let mut s = String::new();
    if let Some(o) = b.object.as_deref().filter(|o| !o.is_empty()) {
        s += &format!("{o}@");
    }
    s += &format!("{}:{}", b.protseq, b.network);
    match (b.endpoint.is_empty(), b.options.is_empty()) {
        (true, true) => {}
        (false, true) => s += &format!("[{}]", b.endpoint),
        (_, false) => s += &format!("[{},{}]", b.endpoint, b.options),
    }
    s
}
fn parse(s: &str) -> Option<Binding> {
    let mut b = Binding::default();
    let mut rest = s;
    if let Some((o, r)) = s.split_once('@') {
        b.object = Some(o.to_string());
        rest = r;
    }
    let (protseq, r) = rest.split_once(':')?;
    b.protseq = protseq.to_string();
    let Some((network, r)) = r.split_once('[') else {
        b.network = r.to_string();
        return Some(b);
    };
    b.network = network.to_string();
    let mut more = Vec::new();
    for (i, part) in r.strip_suffix(']')?.split(',').enumerate() {
        match part.split_once('=') {
            Some(("endpoint", e)) => b.endpoint = e.to_string(),
            None if i == 0 => b.endpoint = part.to_string(),
            _ => more.push(part),
        }
    }
    b.options = more.join(",");
    Some(b)
}

/// Gibt einen Text heraus; das Programm räumt ihn mit RpcStringFree weg. NULL heißt: kein Bedarf.
unsafe fn give(s: &str, out: *mut u8) -> u32 {
    if out.is_null() {
        return RPC_S_OK;
    }
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let p = heap::malloc(w.len() * 2) as *mut u16;
    if p.is_null() {
        return RPC_S_OUT_OF_MEMORY;
    }
    std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
    put_ptr(out, p as usize);
    RPC_S_OK
}
unsafe extern "win64" fn RpcStringBindingComposeW(
    object: *const u16,
    protseq: *const u16,
    network: *const u16,
    endpoint: *const u16,
    options: *const u16,
    out: *mut u8,
) -> u32 {
    let text = |p| str_w(p).unwrap_or_default();
    let b = Binding {
        object: str_w(object),
        protseq: text(protseq),
        network: text(network),
        endpoint: text(endpoint),
        options: text(options),
        auth: None,
    };
    give(&compose(&b), out)
}
unsafe extern "win64" fn RpcStringBindingParseW(
    s: *const u16,
    object: *mut u8,
    protseq: *mut u8,
    network: *mut u8,
    endpoint: *mut u8,
    options: *mut u8,
) -> u32 {
    let Some(b) = str_w(s).and_then(|s| parse(&s)) else { return RPC_S_INVALID_STRING_BINDING };
    for (text, out) in [
        (b.object.as_deref().unwrap_or(""), object),
        (&b.protseq, protseq),
        (&b.network, network),
        (&b.endpoint, endpoint),
        (&b.options, options),
    ] {
        if give(text, out) != RPC_S_OK {
            return RPC_S_OUT_OF_MEMORY;
        }
    }
    RPC_S_OK
}
/// Wege, die Nocta kennt. Netzprotokolle gehören nicht dazu.
fn supported(protseq: &str) -> bool {
    ["ncalrpc", "ncacn_np"].iter().any(|p| p.eq_ignore_ascii_case(protseq))
}
unsafe extern "win64" fn RpcBindingFromStringBindingW(s: *const u16, out: *mut u8) -> u32 {
    let Some(b) = str_w(s).and_then(|s| parse(&s)) else { return RPC_S_INVALID_STRING_BINDING };
    if !supported(&b.protseq) {
        return RPC_S_PROTSEQ_NOT_SUPPORTED;
    }
    put_ptr(out, add_binding(b));
    RPC_S_OK
}
unsafe extern "win64" fn RpcBindingToStringBindingW(h: usize, out: *mut u8) -> u32 {
    match with_binding(h, |b| compose(b)) {
        Some(s) => give(&s, out),
        None => RPC_S_INVALID_BINDING,
    }
}
unsafe extern "win64" fn RpcBindingCopy(h: usize, out: *mut u8) -> u32 {
    let Some(b) = with_binding(h, |b| b.clone()) else { return RPC_S_INVALID_BINDING };
    put_ptr(out, add_binding(b));
    RPC_S_OK
}
unsafe extern "win64" fn RpcBindingFree(p: *mut u8) -> u32 {
    if p.is_null() || !drop_binding(get_ptr(p)) {
        return RPC_S_INVALID_BINDING;
    }
    put_ptr(p, 0);
    RPC_S_OK
}
/// RPC_BINDING_VECTOR: Anzahl, dann die Griffe
unsafe extern "win64" fn RpcBindingVectorFree(p: *mut u8) -> u32 {
    let v = get_ptr(p);
    if v == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    for i in 0..*(v as *const u32) as usize {
        drop_binding(get_ptr((v + ptr_size() * (i + 1)) as *const u8));
    }
    heap::free(v as *mut u8);
    put_ptr(p, 0);
    RPC_S_OK
}

const RPC_C_AUTHN_LEVEL_DEFAULT: u32 = 0;
const RPC_C_AUTHN_LEVEL_NONE: u32 = 1;
const RPC_C_AUTHN_LEVEL_PRIVACY: u32 = 6;
const RPC_C_AUTHN_NONE: u32 = 0;
const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHN_DEFAULT: u32 = u32::MAX;

/// Der Socket gehört dem Benutzer allein, und der Kernel nennt beiden Seiten ihr Gegenüber. Damit gilt auf diesem Weg
/// immer die höchste Schutzstufe, wie unter Windows bei ncalrpc.
fn set_auth(h: usize, level: u32, service: u32) -> u32 {
    let auth = match (level, service) {
        (_, RPC_C_AUTHN_NONE) | (RPC_C_AUTHN_LEVEL_NONE, _) => None,
        (RPC_C_AUTHN_LEVEL_DEFAULT..=RPC_C_AUTHN_LEVEL_PRIVACY, RPC_C_AUTHN_DEFAULT) => {
            Some((RPC_C_AUTHN_LEVEL_PRIVACY, RPC_C_AUTHN_WINNT))
        }
        (RPC_C_AUTHN_LEVEL_DEFAULT..=RPC_C_AUTHN_LEVEL_PRIVACY, s) => Some((RPC_C_AUTHN_LEVEL_PRIVACY, s)),
        _ => return ERROR_INVALID_PARAMETER,
    };
    with_binding(h, |b| b.auth = auth).map_or(RPC_S_INVALID_BINDING, |_| RPC_S_OK)
}
extern "win64" fn RpcBindingSetAuthInfoW(h: usize, _principal: *const u16, level: u32, service: u32, _identity: usize, _authz: u32) -> u32 {
    set_auth(h, level, service)
}
extern "win64" fn RpcBindingSetAuthInfoExW(
    h: usize,
    _principal: *const u16,
    level: u32,
    service: u32,
    _identity: usize,
    _authz: u32,
    _qos: usize,
) -> u32 {
    set_auth(h, level, service)
}
unsafe extern "win64" fn RpcBindingInqAuthClientW(
    h: usize,
    privileges: *mut u8,
    principal: *mut u8,
    level: *mut u32,
    service: *mut u32,
    authz: *mut u32,
) -> u32 {
    let h = if h == 0 { CALL.get() } else { h };
    let Some(auth) = with_binding(h, |b| b.auth) else { return RPC_S_INVALID_BINDING };
    let Some((l, s)) = auth else { return RPC_S_BINDING_HAS_NO_AUTH };
    if !privileges.is_null() {
        put_ptr(privileges, 0);
    }
    for (p, v) in [(level, l), (service, s), (authz, 0)] {
        if !p.is_null() {
            p.write_unaligned(v);
        }
    }
    give("", principal)
}

// ---- Übertragung ----------------------------------------------------------------------------------------------------------

fn socket(protseq: &str, endpoint: &str) -> PathBuf {
    let name = format!("{protseq}:{endpoint}").to_lowercase();
    let hash = name.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
    super::user32::runtime_dir().join(format!("rpc-{hash:016x}"))
}

/// Kopf einer Anfrage: Kennung, Prozedur, Länge, Schutzstufe, Verfahren, Schnittstelle (GUID und Fassung)
const HEAD: usize = 40;
type InterfaceId = [u8; 20];

fn request(s: &mut UnixStream, number: u32, id: &InterfaceId, auth: Option<(u32, u32)>, data: &[u8]) -> std::io::Result<(u32, Vec<u8>)> {
    let (level, service) = auth.unwrap_or((RPC_C_AUTHN_LEVEL_NONE, 0));
    let mut m = Vec::with_capacity(HEAD + data.len());
    for v in [MAGIC, number, data.len() as u32, level, service] {
        m.extend(v.to_le_bytes());
    }
    m.extend(id);
    m.extend(data);
    s.write_all(&m)?;
    let mut head = [0u8; 8];
    s.read_exact(&mut head)?;
    let (status, len) = (word(&head, 0), word(&head, 1) as usize);
    if len > MAX_CALL {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut reply = vec![0; len];
    s.read_exact(&mut reply)?;
    Ok((status, reply))
}
fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap())
}

/// Schickt die gepackten Argumente zum Dienst und wartet auf die Antwort
unsafe fn invoke(h: usize, interface: usize, number: u32, data: &[u8]) -> Result<Vec<u8>, u32> {
    let mut b = with_binding(h, |b| b.clone()).ok_or(RPC_S_INVALID_BINDING)?;
    if !b.local() || data.len() > MAX_CALL {
        return Err(RPC_S_SERVER_UNAVAILABLE);
    }
    if b.endpoint.is_empty() {
        b.endpoint = default_endpoint(interface, &b.protseq).ok_or(RPC_S_SERVER_UNAVAILABLE)?;
    }
    let id = ((interface + 4) as *const InterfaceId).read_unaligned();
    let r = match UnixStream::connect(socket(&b.protseq, &b.endpoint)) {
        Err(_) => Err(RPC_S_SERVER_UNAVAILABLE),
        Ok(mut s) => match request(&mut s, number, &id, b.auth, data) {
            Ok((0, reply)) => Ok(reply),
            Ok((status, _)) => Err(status),
            Err(_) => Err(RPC_S_CALL_FAILED),
        },
    };
    if let (Err(e), true) = (&r, std::env::var_os("NOCTA_PE_TRACE").is_some()) {
        eprintln!("nocta-pe/rpc: Aufruf von „{}“, Prozedur {number}: Fehler {e}", b.endpoint);
    }
    r
}
/// Endpunkt, den die Schnittstelle selbst nennt (Attribut „endpoint“)
unsafe fn default_endpoint(interface: usize, protseq: &str) -> Option<String> {
    let (count, list) = if ptr_size() == 8 { (56, 64) } else { (48, 52) };
    let n = *((interface + count) as *const u32) as usize;
    let list = get_ptr((interface + list) as *const u8);
    let text = |i: usize| super::fs::str_a(get_ptr((list + i * ptr_size()) as *const u8) as *const u8);
    (0..n).find(|i| text(2 * i).is_some_and(|p| p.eq_ignore_ascii_case(protseq))).and_then(|i| text(2 * i + 1))
}

// ---- Dienst -----------------------------------------------------------------------------------------------------------------

#[derive(Clone)]
struct Interface {
    /// Adresse der RPC_SERVER_INTERFACE des Programms
    spec: usize,
    id: InterfaceId,
    epv: usize,
    flags: u32,
    max_size: usize,
    callback: usize,
    active: usize,
}
#[derive(Default)]
struct Server {
    endpoints: Vec<Binding>,
    interfaces: Vec<Interface>,
    listening: bool,
    active: usize,
}
static SERVER: Mutex<Server> = Mutex::new(Server { endpoints: Vec::new(), interfaces: Vec::new(), listening: false, active: 0 });
static CHANGED: Condvar = Condvar::new();

thread_local! {
    /// Verbindung des Aufrufs, den dieser Thread gerade bedient
    static CALL: Cell<usize> = const { Cell::new(0) };
    /// Fehler aus NdrServerCall2; der Verteiler des Programms gibt nichts zurück
    static FAULT: Cell<u32> = const { Cell::new(0) };
}

/// Der Sicherheitsdeskriptor entfällt: Den Endpunkt erreicht ohnehin nur der eigene Benutzer
unsafe extern "win64" fn RpcServerUseProtseqEpW(protseq: *const u16, _max: u32, endpoint: *const u16, _sd: usize) -> u32 {
    let (protseq, endpoint) = (str_w(protseq).unwrap_or_default(), str_w(endpoint).unwrap_or_default());
    if !supported(&protseq) {
        return RPC_S_PROTSEQ_NOT_SUPPORTED;
    }
    if endpoint.is_empty() {
        return RPC_S_INVALID_ENDPOINT_FORMAT;
    }
    let path = socket(&protseq, &endpoint);
    let mut g = SERVER.lock().unwrap();
    // Übrig gebliebene Datei eines beendeten Dienstes?
    if UnixStream::connect(&path).is_ok() {
        return RPC_S_DUPLICATE_ENDPOINT;
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("nocta-pe: RPC-Endpunkt „{endpoint}“ lässt sich nicht öffnen: {e}");
            return RPC_S_OUT_OF_MEMORY;
        }
    };
    g.endpoints.push(Binding { protseq, endpoint, ..Default::default() });
    drop(g);
    let started = std::thread::Builder::new().name("rpc-endpunkt".into()).spawn(move || {
        for s in listener.incoming().flatten() {
            // Bedient wird in einem Thread, in dem Code des Programms laufen darf
            sync::spawn_app_thread(move || connection(s));
        }
    });
    if started.is_err() {
        return RPC_S_OUT_OF_MEMORY;
    }
    RPC_S_OK
}

fn connection(mut s: UnixStream) {
    if !same_user(&s) {
        return;
    }
    let mut head = [0u8; HEAD];
    if s.read_exact(&mut head).is_err() || word(&head, 0) != MAGIC {
        return;
    }
    let len = word(&head, 2) as usize;
    if len > MAX_CALL {
        return;
    }
    let mut data = vec![0; len];
    if s.read_exact(&mut data).is_err() {
        return;
    }
    let auth = Some((word(&head, 3), word(&head, 4))).filter(|a| a.0 > RPC_C_AUTHN_LEVEL_NONE);
    let id: InterfaceId = head[20..40].try_into().unwrap();
    let (status, reply) = match answer(word(&head, 1), &id, auth, &data) {
        Ok(r) => (0, r),
        Err(e) => (e, Vec::new()),
    };
    let mut m = status.to_le_bytes().to_vec();
    m.extend((reply.len() as u32).to_le_bytes());
    m.extend(reply);
    let _ = s.write_all(&m);
}
fn same_user(s: &UnixStream) -> bool {
    // SAFETY: ucred auf dem Stapel mit passender Länge; getuid hat keine Vorbedingungen
    unsafe {
        let mut c: libc::ucred = std::mem::zeroed();
        let mut l = std::mem::size_of_val(&c) as libc::socklen_t;
        let r = libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut c as *mut _ as *mut _, &mut l);
        r == 0 && c.uid == libc::getuid()
    }
}

fn answer(number: u32, id: &InterfaceId, auth: Option<(u32, u32)>, data: &[u8]) -> Result<Vec<u8>, u32> {
    let found = {
        let mut g = SERVER.lock().unwrap();
        let listening = g.listening;
        if number == PING {
            return if listening { Ok(Vec::new()) } else { Err(RPC_S_NOT_LISTENING) };
        }
        // Gleiche Kennung und Hauptfassung; die Nebenfassung des Dienstes darf neuer sein
        let i = g.interfaces.iter_mut().find(|i| i.id[..18] == id[..18] && version(&i.id) >= version(id)).ok_or(RPC_S_UNKNOWN_IF)?;
        if !listening && i.flags & RPC_IF_AUTOLISTEN == 0 {
            return Err(RPC_S_NOT_LISTENING);
        }
        if i.flags & RPC_IF_ALLOW_SECURE_ONLY != 0 && auth.is_none() || data.len() > i.max_size {
            return Err(ERROR_ACCESS_DENIED);
        }
        i.active += 1;
        let found = i.clone();
        g.active += 1;
        found
    };
    let binding = add_binding(Binding { protseq: "ncalrpc".into(), auth, ..Default::default() });
    let before = CALL.replace(binding);
    // SAFETY: Die Schnittstelle stammt aus RpcServerRegisterIf und lebt laut Vertrag bis RpcServerUnregisterIf, das
    // auf laufende Aufrufe wartet
    let r = unsafe { dispatch(&found, binding, number, data) };
    security::impersonate(false);
    CALL.set(before);
    drop_binding(binding);
    if std::env::var_os("NOCTA_PE_TRACE").is_some() {
        let answer = r.as_ref().map(|r| format!("{:02x?}", &r[..r.len().min(16)]));
        eprintln!("nocta-pe/rpc {}: Prozedur {number}, {} Bytes hin, Antwort {answer:?}", std::process::id(), data.len());
    }
    let mut g = SERVER.lock().unwrap();
    g.active -= 1;
    if let Some(i) = g.interfaces.iter_mut().find(|i| i.spec == found.spec) {
        i.active -= 1;
    }
    CHANGED.notify_all();
    r
}
fn version(id: &InterfaceId) -> u16 {
    u16::from_le_bytes([id[18], id[19]])
}

unsafe fn dispatch(i: &Interface, binding: usize, number: u32, data: &[u8]) -> Result<Vec<u8>, u32> {
    if i.callback != 0 && wow::call_app(i.callback, &[i.spec + 4, binding]) as u32 != RPC_S_OK {
        return Err(ERROR_ACCESS_DENIED);
    }
    let table = get_ptr((i.spec + if ptr_size() == 8 { 48 } else { 44 }) as *const u8);
    if table == 0 {
        return Err(RPC_S_CANNOT_SUPPORT);
    }
    if number >= *(table as *const u32) {
        return Err(RPC_S_PROCNUM_OUT_OF_RANGE);
    }
    let entry = get_ptr((get_ptr((table + ptr_size()) as *const u8) + number as usize * ptr_size()) as *const u8);
    let (m, buffer) = (heap::calloc(1, call::MESSAGE_SIZE), heap::malloc(data.len().max(1)));
    if m.is_null() || buffer.is_null() {
        heap::free(m);
        heap::free(buffer);
        return Err(RPC_S_OUT_OF_MEMORY);
    }
    std::ptr::copy_nonoverlapping(data.as_ptr(), buffer, data.len());
    call::message(m, binding, buffer, data.len(), number, i.spec, i.epv);
    FAULT.set(0);
    wow::call_app(entry, &[m as usize]);
    let (reply, len) = call::message_buffer(m);
    let fault = FAULT.replace(0);
    let r = match fault {
        0 if reply != buffer => Ok(std::slice::from_raw_parts(reply, len).to_vec()),
        0 => Err(RPC_S_CANNOT_SUPPORT), // Verteiler, der nicht über NdrServerCall2 läuft
        e => Err(e),
    };
    if reply != buffer {
        heap::free(reply);
    }
    heap::free(buffer);
    heap::free(m);
    r
}
unsafe extern "win64" fn NdrServerCall2(message: *mut u8) {
    if let Err(e) = call::server(message) {
        FAULT.set(e);
    }
}

unsafe fn register(spec: usize, epv: usize, flags: u32, max_size: u32, callback: usize) -> u32 {
    if spec == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    let epv = if epv != 0 { epv } else { get_ptr((spec + if ptr_size() == 8 { 72 } else { 56 }) as *const u8) };
    let id = ((spec + 4) as *const InterfaceId).read_unaligned();
    let mut g = SERVER.lock().unwrap();
    // Erneutes Anmelden ändert nur Schalter und Rückruf
    if let Some(i) = g.interfaces.iter_mut().find(|i| i.spec == spec) {
        (i.flags, i.max_size, i.callback) = (flags, max_size as usize, callback);
    } else {
        g.interfaces.push(Interface { spec, id, epv, flags, max_size: max_size as usize, callback, active: 0 });
    }
    RPC_S_OK
}
unsafe extern "win64" fn RpcServerRegisterIf(spec: usize, _uuid: usize, epv: usize) -> u32 {
    register(spec, epv, 0, u32::MAX, 0)
}
unsafe extern "win64" fn RpcServerRegisterIfEx(spec: usize, _uuid: usize, epv: usize, flags: u32, _max: u32, callback: usize) -> u32 {
    register(spec, epv, flags, u32::MAX, callback)
}
unsafe extern "win64" fn RpcServerRegisterIf2(
    spec: usize,
    _uuid: usize,
    epv: usize,
    flags: u32,
    _max: u32,
    max_size: u32,
    callback: usize,
) -> u32 {
    register(spec, epv, flags, max_size, callback)
}
unsafe extern "win64" fn RpcServerRegisterIf3(
    spec: usize,
    _uuid: usize,
    epv: usize,
    flags: u32,
    _max: u32,
    max_size: u32,
    callback: usize,
    _sd: usize,
) -> u32 {
    register(spec, epv, flags, max_size, callback)
}
unsafe extern "win64" fn RpcServerUnregisterIf(spec: usize, _uuid: usize, wait: u32) -> u32 {
    let mut g = SERVER.lock().unwrap();
    if spec != 0 && !g.interfaces.iter().any(|i| i.spec == spec) {
        return RPC_S_UNKNOWN_IF;
    }
    while wait != 0 && g.interfaces.iter().any(|i| (spec == 0 || i.spec == spec) && i.active > 0) {
        g = CHANGED.wait(g).unwrap();
    }
    g.interfaces.retain(|i| spec != 0 && i.spec != spec);
    RPC_S_OK
}
/// Anmeldeverfahren prüft der Weg selbst (siehe `set_auth`), ein eigener Schlüssel ist nicht nötig
extern "win64" fn RpcServerRegisterAuthInfoW(_principal: *const u16, _service: u32, _key: usize, _arg: usize) -> u32 {
    RPC_S_OK
}
extern "win64" fn RpcServerListen(_min: u32, _max: u32, dont_wait: u32) -> u32 {
    {
        let mut g = SERVER.lock().unwrap();
        if g.listening {
            return RPC_S_ALREADY_LISTENING;
        }
        if g.endpoints.is_empty() {
            return RPC_S_NO_PROTSEQS_REGISTERED;
        }
        g.listening = true;
    }
    if dont_wait == 0 {
        return RpcMgmtWaitServerListen();
    }
    RPC_S_OK
}
extern "win64" fn RpcMgmtWaitServerListen() -> u32 {
    let mut g = SERVER.lock().unwrap();
    if !g.listening {
        return RPC_S_NOT_LISTENING;
    }
    while g.listening || g.active > 0 {
        g = CHANGED.wait(g).unwrap();
    }
    RPC_S_OK
}
extern "win64" fn RpcMgmtStopServerListening(binding: usize) -> u32 {
    if binding != 0 {
        return RPC_S_CANNOT_SUPPORT; // Fremde Dienste zu beenden erlaubt auch Windows nur auf Antrag
    }
    let mut g = SERVER.lock().unwrap();
    if !std::mem::take(&mut g.listening) {
        return RPC_S_NOT_LISTENING;
    }
    CHANGED.notify_all();
    RPC_S_OK
}
extern "win64" fn RpcMgmtIsServerListening(binding: usize) -> u32 {
    if binding == 0 {
        return if SERVER.lock().unwrap().listening { RPC_S_OK } else { RPC_S_NOT_LISTENING };
    }
    let Some(b) = with_binding(binding, |b| b.clone()) else { return RPC_S_INVALID_BINDING };
    let asked = b.local().then(|| UnixStream::connect(socket(&b.protseq, &b.endpoint)).ok()).flatten();
    match asked.and_then(|mut s| request(&mut s, PING, &[0; 20], None, &[]).ok()) {
        Some((status, _)) => status,
        None => RPC_S_SERVER_UNAVAILABLE,
    }
}
unsafe extern "win64" fn RpcServerInqBindings(out: *mut u8) -> u32 {
    let all: Vec<Binding> = SERVER.lock().unwrap().endpoints.clone();
    if all.is_empty() {
        return RPC_S_NO_BINDINGS;
    }
    let v = heap::calloc(all.len() + 1, ptr_size());
    if v.is_null() {
        return RPC_S_OUT_OF_MEMORY;
    }
    *(v as *mut u32) = all.len() as u32;
    for (i, b) in all.into_iter().enumerate() {
        put_ptr(v.add((i + 1) * ptr_size()), add_binding(b));
    }
    put_ptr(out, v as usize);
    RPC_S_OK
}
/// Der Anrufer ist immer derselbe Benutzer; der Thread bekommt nur ein eigenes Token
extern "win64" fn RpcImpersonateClient(binding: usize) -> u32 {
    match CALL.get() {
        0 => RPC_S_NO_CALL_ACTIVE,
        c if binding == 0 || binding == c => {
            security::impersonate(true);
            RPC_S_OK
        }
        _ => RPC_S_INVALID_BINDING,
    }
}
extern "win64" fn RpcRevertToSelf() -> u32 {
    if CALL.get() == 0 {
        return RPC_S_NO_CALL_ACTIVE;
    }
    security::impersonate(false);
    RPC_S_OK
}
/// Laufende Aufrufe von außen abbrechen kann Nocta nicht (KI-PE-085)
extern "win64" fn RpcCancelThread(_thread: usize) -> u32 {
    RPC_S_CANNOT_SUPPORT
}
/// Wartezeit nach einem Abbruch; ohne Abbrüche gibt es nichts zu warten
extern "win64" fn RpcMgmtSetCancelTimeout(_seconds: i32) -> u32 {
    RPC_S_OK
}

// ---- Aufruf aus dem Programm ----------------------------------------------------------------------------------------------------

/// Fehler einer entfernten Prozedur kommen als Ausnahme an, denn ihr Rückgabewert gehört der Prozedur selbst
unsafe extern "win64" fn client64(desc: usize, format: *const u8, stack: usize, error: *mut u32) -> u64 {
    match call::client(desc, format, stack) {
        Ok(v) => {
            *error = 0;
            v
        }
        Err(e) => {
            *error = e;
            0
        }
    }
}
/// 32 Bit: Das dritte Argument ist ein Zeiger auf die Argumente des Aufrufers
pub(crate) unsafe extern "win64" fn client32(desc: usize, format: *const u8, va: *const u8) -> u64 {
    match call::client(desc, format, get_ptr(va)) {
        Ok(v) => v,
        Err(e) => {
            seh32::raise(e, 0);
            0
        }
    }
}
// Wie die übrigen variadischen Funktionen; die 32-Bit-Seite findet `client32` über build.rs. Nach einem Fehler springt
// die Funktion zu RaiseException, als hätte der Aufrufer sie selbst gerufen: Rücksprungadresse und Register stimmen dann.
macro_rules! variadic {
    ($name:ident, $impl32:ident, $reg:literal, $fixed:literal) => {
        #[unsafe(naked)]
        extern "win64" fn $name() {
            std::arch::naked_asm!(
                "mov [rsp+24], r8",
                "mov [rsp+32], r9",
                "sub rsp, 56",
                "lea r8, [rsp+56+8+8*2]",
                "lea r9, [rsp+40]",
                "call {f}",
                "mov ecx, [rsp+40]",
                "add rsp, 56",
                "test ecx, ecx",
                "jnz 2f",
                "movq xmm0, rax", // Ergebnis vom Typ double
                "ret",
                "2:",
                "xor edx, edx",
                "xor r8d, r8d",
                "xor r9d, r9d",
                "jmp {raise}",
                f = sym client64,
                raise = sym seh::RaiseException,
            )
        }
    };
}
variadic!(NdrClientCall2, client32, "r8", 2);

/// RpcRaiseException: Fehler im Dienst oder beim Aufrufer melden
#[unsafe(naked)]
extern "win64" fn RpcRaiseException(_code: u32) {
    std::arch::naked_asm!("xor edx, edx", "xor r8d, r8d", "xor r9d, r9d", "jmp {raise}", raise = sym seh::RaiseException)
}
unsafe extern "win64" fn raise_exception32(code: u32) {
    seh32::raise(code, 1);
}
pub(super) fn override32(name: &str) -> Option<usize> {
    (name == "RpcRaiseException").then_some(raise_exception32 as *const () as usize)
}

pub(super) fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        NdrClientCall2,
        NdrServerCall2,
        RpcBindingCopy,
        RpcBindingFree,
        RpcBindingFromStringBindingW,
        RpcBindingInqAuthClientW,
        RpcBindingSetAuthInfoExW,
        RpcBindingSetAuthInfoW,
        RpcBindingToStringBindingW,
        RpcBindingVectorFree,
        RpcCancelThread,
        RpcImpersonateClient,
        RpcMgmtIsServerListening,
        RpcMgmtSetCancelTimeout,
        RpcMgmtStopServerListening,
        RpcMgmtWaitServerListen,
        RpcRaiseException,
        RpcRevertToSelf,
        RpcServerInqBindings,
        RpcServerListen,
        RpcServerRegisterAuthInfoW,
        RpcServerRegisterIf,
        RpcServerRegisterIf2,
        RpcServerRegisterIf3,
        RpcServerRegisterIfEx,
        RpcServerUnregisterIf,
        RpcServerUseProtseqEpW,
        RpcStringBindingComposeW,
        RpcStringBindingParseW,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_bindings_round_trip() {
        for s in ["ncalrpc:", "ncalrpc:[C2RClientAPI_Server]", "ncacn_np:\\\\server[\\pipe\\x,Security=Impersonation Static True]"] {
            assert_eq!(compose(&parse(s).unwrap()), s);
        }
        let b = parse("00112233-4455-6677-8899-aabbccddeeff@ncalrpc:[endpoint=abc,x=1]").unwrap();
        assert_eq!((b.endpoint.as_str(), b.options.as_str()), ("abc", "x=1"));
        assert!(b.object.is_some());
        assert!(parse("ohne Doppelpunkt").is_none());
        assert!(parse("ncalrpc:[offen").is_none());
    }
}
