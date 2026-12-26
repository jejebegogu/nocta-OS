#![allow(non_snake_case)]
//! secur32.dll und sspicli.dll (SSPI) mit einem Sicherheitspaket: Schannel, also TLS.
//!
//! Quellen: Microsoft-Dokumentation „InitSecurityInterfaceW“, „SecurityFunctionTableW“,
//! „AcquireCredentialsHandle (Schannel)“, „InitializeSecurityContext (Schannel)“,
//! „EncryptMessage (Schannel)“, „DecryptMessage (Schannel)“, „QueryContextAttributes (Schannel)“,
//! „SecBuffer“, „SecPkgContext_StreamSizes“ und die übrigen SecPkgContext-Strukturen.
//!
//! Hier stehen die Strukturen des Programms, die Verbindung selbst führt `schannel.rs` (D-075).
//! NTLM, Kerberos und Negotiate gibt es nicht, ebenso wenig TLS als Server (KI-PE-048): Solche
//! Wünsche melden SEC_E_SECPKG_NOT_FOUND oder SEC_E_UNSUPPORTED_FUNCTION.

use super::certchain::ServerCheck;
use super::certstore;
use super::fs::{str_a, str_w};
use super::schannel::*;
use crate::wow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const SEC_E_INVALID_HANDLE: u32 = 0x8009_0301;
const SEC_E_SECPKG_NOT_FOUND: u32 = 0x8009_0305;
const SEC_E_UNKNOWN_CREDENTIALS: u32 = 0x8009_030D;
const SEC_E_BUFFER_TOO_SMALL: u32 = 0x8009_0321;

const PACKAGE: &str = "Microsoft Unified Security Protocol Provider";
/// SP_PROT_TLS1_2_CLIENT und SP_PROT_TLS1_3_CLIENT
const TLS12_CLIENT: u32 = 0x800;
const TLS13_CLIENT: u32 = 0x2000;

// ---- Handles ------------------------------------------------------------------------------------

struct Context {
    session: Mutex<Session>,
    /// Zertifikatspeicher mit der Kette des Servers, sobald jemand danach fragt
    store: Mutex<usize>,
}
#[derive(Default)]
struct State {
    next: usize,
    credentials: HashMap<usize, Credentials>,
    contexts: HashMap<usize, Arc<Context>>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(STATE.lock().unwrap().get_or_insert_with(State::default))
}
fn new_handle(s: &mut State) -> usize {
    s.next += 8;
    0x5353_0000 + s.next
}
/// CredHandle und CtxtHandle: zwei Zeigerbreiten, unsere Nummer steht in der ersten
unsafe fn put_handle(dst: usize, h: usize) {
    let p = dst as *mut u8;
    wow::put_ptr(p, h);
    wow::put_ptr(p.add(wow::ptr_size()), 0);
}
unsafe fn handle(src: usize) -> usize {
    if src == 0 {
        0
    } else {
        wow::get_ptr(src as *const u8)
    }
}
unsafe fn context(src: usize) -> Option<Arc<Context>> {
    let h = handle(src);
    with(|s| s.contexts.get(&h).cloned())
}

// ---- SecBuffer ----------------------------------------------------------------------------------

const BUFFER_EMPTY: u32 = 0;
const BUFFER_DATA: u32 = 1;
const BUFFER_TOKEN: u32 = 2;
const BUFFER_MISSING: u32 = 4;
const BUFFER_EXTRA: u32 = 5;
const BUFFER_TRAILER: u32 = 6;
const BUFFER_HEADER: u32 = 7;
const BUFFER_ALERT: u32 = 17;
const BUFFER_ALPN: u32 = 18;

/// SecBufferDesc { ulVersion, cBuffers, pBuffers } mit SecBuffer { cbBuffer, BufferType, pvBuffer }
#[derive(Clone, Copy)]
struct Buffers {
    list: *mut u8,
    count: usize,
}
impl Buffers {
    /// # Safety
    /// `desc` ist NULL oder zeigt auf ein SecBufferDesc des Programms.
    unsafe fn new(desc: usize) -> Buffers {
        if desc == 0 {
            return Buffers { list: std::ptr::null_mut(), count: 0 };
        }
        let p = desc as *const u8;
        let list = wow::get_ptr(p.add(8)) as *mut u8;
        let count = if list.is_null() { 0 } else { (p.add(4) as *const u32).read_unaligned().min(64) as usize };
        Buffers { list, count }
    }
    unsafe fn at(&self, i: usize) -> *mut u8 {
        self.list.add(i * (8 + wow::ptr_size()))
    }
    /// Erster Puffer dieser Art; die oberen vier Bits sind Merker (SECBUFFER_ATTRMASK)
    unsafe fn find(&self, kind: u32) -> Option<usize> {
        (0..self.count).find(|&i| (self.at(i).add(4) as *const u32).read_unaligned() & 0x0FFF_FFFF == kind)
    }
    unsafe fn get(&self, i: usize) -> (usize, usize) {
        ((self.at(i) as *const u32).read_unaligned() as usize, wow::get_ptr(self.at(i).add(8)))
    }
    unsafe fn bytes<'a>(&self, i: usize) -> &'a [u8] {
        match self.get(i) {
            (0, _) | (_, 0) => &[],
            (n, p) => std::slice::from_raw_parts(p as *const u8, n),
        }
    }
    unsafe fn set_len(&self, i: usize, n: usize) {
        (self.at(i) as *mut u32).write_unaligned(n as u32);
    }
    unsafe fn set(&self, i: usize, kind: u32, n: usize, p: usize) {
        self.set_len(i, n);
        (self.at(i).add(4) as *mut u32).write_unaligned(kind);
        wow::put_ptr(self.at(i).add(8), p);
    }
}

/// Speicher, den das Programm mit FreeContextBuffer zurückgibt
unsafe fn give(b: &[u8]) -> usize {
    let p = super::sysinfo::LocalAlloc(0, b.len());
    if p != 0 {
        std::ptr::copy_nonoverlapping(b.as_ptr(), p as *mut u8, b.len());
    }
    p
}
unsafe extern "win64" fn FreeContextBuffer(p: usize) -> u32 {
    if p != 0 {
        super::sysinfo::LocalFree(p);
    }
    SEC_E_OK
}

// ---- Pakete -------------------------------------------------------------------------------------

fn is_package(name: &str) -> bool {
    name.eq_ignore_ascii_case(PACKAGE) || name.eq_ignore_ascii_case("Schannel")
}

/// SecPkgInfo { fCapabilities, wVersion, wRPCID, cbMaxToken, Name, Comment } samt Texten in einem Block
unsafe fn package_info(ansi: bool) -> usize {
    const CAPABILITIES: u32 = 0x0001_07B3; // Integrität, Vertraulichkeit, nur Client-Token, Strom, …
    const RPC_C_AUTHN_GSS_SCHANNEL: u16 = 14;
    const MAX_TOKEN: u32 = 0x6000;
    let ps = wow::ptr_size();
    let text = |s: &str| -> Vec<u8> {
        if ansi {
            s.bytes().chain([0]).collect()
        } else {
            s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
        }
    };
    let (name, comment) = (text(PACKAGE), text("Schannel Security Package"));
    let texts = (12usize.next_multiple_of(ps)) + 2 * ps;
    let mut b = vec![0u8; texts];
    b[0..4].copy_from_slice(&CAPABILITIES.to_le_bytes());
    b[4..6].copy_from_slice(&1u16.to_le_bytes());
    b[6..8].copy_from_slice(&RPC_C_AUTHN_GSS_SCHANNEL.to_le_bytes());
    b[8..12].copy_from_slice(&MAX_TOKEN.to_le_bytes());
    b.extend(&name);
    b.extend(&comment);
    let p = give(&b);
    if p != 0 {
        let field = (p + texts - 2 * ps) as *mut u8;
        wow::put_ptr(field, p + texts);
        wow::put_ptr(field.add(ps), p + texts + name.len());
    }
    p
}

unsafe fn query_package(name: Option<String>, out: usize, ansi: bool) -> u32 {
    if !name.is_some_and(|n| is_package(&n)) || out == 0 {
        return SEC_E_SECPKG_NOT_FOUND;
    }
    wow::put_ptr(out as *mut u8, package_info(ansi));
    SEC_E_OK
}
unsafe extern "win64" fn QuerySecurityPackageInfoW(name: *const u16, out: usize) -> u32 {
    query_package(str_w(name), out, false)
}
unsafe extern "win64" fn QuerySecurityPackageInfoA(name: *const u8, out: usize) -> u32 {
    query_package(str_a(name), out, true)
}
unsafe fn enumerate(count: *mut u32, out: usize, ansi: bool) -> u32 {
    if count.is_null() || out == 0 {
        return SEC_E_INVALID_HANDLE;
    }
    count.write_unaligned(1);
    wow::put_ptr(out as *mut u8, package_info(ansi));
    SEC_E_OK
}
unsafe extern "win64" fn EnumerateSecurityPackagesW(count: *mut u32, out: usize) -> u32 {
    enumerate(count, out, false)
}
unsafe extern "win64" fn EnumerateSecurityPackagesA(count: *mut u32, out: usize) -> u32 {
    enumerate(count, out, true)
}

// ---- Anmeldedaten -------------------------------------------------------------------------------

/// SCHANNEL_CRED (Fassung 4) oder SCH_CREDENTIALS (Fassung 5)
unsafe fn read_credentials(auth: usize) -> Result<Credentials, u32> {
    let ps = wow::ptr_size();
    let d = |at: usize| ((auth + at) as *const u32).read_unaligned();
    let (certificates, flags, tls12, tls13);
    if auth == 0 {
        (certificates, flags, tls12, tls13) = (0, 0, true, true);
    } else {
        match d(0) {
            4 => {
                // dwVersion, cCreds, paCred, hRootStore, cMappers, aphMappers, cSupportedAlgs,
                // palgSupportedAlgs, grbitEnabledProtocols, zwei Stärken, dwSessionLifespan, dwFlags.
                // TLS 1.3 gibt es laut Dokumentation nur über SCH_CREDENTIALS.
                let at = 8 + 6 * ps;
                let enabled = d(at);
                certificates = d(4);
                flags = d(at + 16);
                tls12 = enabled == 0 || enabled & TLS12_CLIENT != 0;
                tls13 = false;
            }
            5 => {
                // dwVersion, dwCredFormat, cCreds, paCred, hRootStore, cMappers, aphMappers,
                // dwSessionLifespan, dwFlags, cTlsParameters, pTlsParameters
                let at = 8 + 5 * ps;
                certificates = d(8);
                flags = d(at + 4);
                let (n, list) = (d(at + 8), wow::get_ptr((auth + (at + 12).next_multiple_of(ps)) as *const u8));
                let mut disabled = 0;
                if n > 0 && list != 0 {
                    // TLS_PARAMETERS { cAlpnIds, rgstrAlpnIds, grbitDisabledProtocols, cDisabledCrypto, … }
                    disabled = ((list + 2 * ps) as *const u32).read_unaligned();
                    if ((list + 2 * ps + 4) as *const u32).read_unaligned() != 0 {
                        // Einzelne Verfahren abschalten können wir nicht; stillschweigend
                        // trotzdem benutzen dürfen wir sie nicht
                        eprintln!("nocta-pe: Schannel: das Programm will einzelne Verfahren abschalten (KI-PE-048)");
                        return Err(SEC_E_ALGORITHM_MISMATCH);
                    }
                }
                tls12 = disabled & TLS12_CLIENT == 0;
                tls13 = disabled & TLS13_CLIENT == 0;
            }
            _ => return Err(SEC_E_UNKNOWN_CREDENTIALS),
        }
    }
    if certificates != 0 {
        eprintln!("nocta-pe: Schannel: Client-Zertifikate gibt es noch nicht (KI-PE-048)");
        return Err(SEC_E_UNKNOWN_CREDENTIALS);
    }
    if !tls12 && !tls13 {
        eprintln!("nocta-pe: Schannel: das Programm verlangt eine TLS-Fassung vor 1.2 (KI-PE-048)");
        return Err(SEC_E_ALGORITHM_MISMATCH);
    }
    let on = |bit: u32| flags & bit != 0;
    Ok(Credentials {
        tls12,
        tls13,
        manual: on(0x8),
        any_name: on(0x4),
        check: ServerCheck {
            revocation_end: on(0x100),
            revocation_chain: on(0x200 | 0x400),
            ignore_no_check: on(0x800),
            ignore_offline: on(0x1000),
            ignore: 0,
        },
    })
}

unsafe fn acquire(package: Option<String>, usage: u32, auth: usize, cred: usize, expiry: *mut u64) -> u32 {
    const SECPKG_CRED_OUTBOUND: u32 = 2;
    if !package.is_some_and(|n| is_package(&n)) {
        return SEC_E_SECPKG_NOT_FOUND;
    }
    if cred == 0 {
        return SEC_E_INVALID_HANDLE;
    }
    if usage != SECPKG_CRED_OUTBOUND {
        eprintln!("nocta-pe: Schannel: TLS als Server gibt es noch nicht (KI-PE-048)");
        return SEC_E_UNSUPPORTED_FUNCTION;
    }
    let c = match read_credentials(auth) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let h = with(|s| {
        let h = new_handle(s);
        s.credentials.insert(h, c);
        h
    });
    put_handle(cred, h);
    put_expiry(expiry);
    SEC_E_OK
}
unsafe fn put_expiry(p: *mut u64) {
    if !p.is_null() {
        p.write_unaligned(i64::MAX as u64); // läuft nicht ab
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn AcquireCredentialsHandleW(
    _principal: usize,
    package: *const u16,
    usage: u32,
    _logon: usize,
    auth: usize,
    _get_key: usize,
    _arg: usize,
    cred: usize,
    expiry: *mut u64,
) -> u32 {
    acquire(str_w(package), usage, auth, cred, expiry)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn AcquireCredentialsHandleA(
    _principal: usize,
    package: *const u8,
    usage: u32,
    _logon: usize,
    auth: usize,
    _get_key: usize,
    _arg: usize,
    cred: usize,
    expiry: *mut u64,
) -> u32 {
    acquire(str_a(package), usage, auth, cred, expiry)
}
unsafe extern "win64" fn FreeCredentialsHandle(cred: usize) -> u32 {
    let h = handle(cred);
    with(|s| if s.credentials.remove(&h).is_some() { SEC_E_OK } else { SEC_E_INVALID_HANDLE })
}

// ---- Verbindungsaufbau --------------------------------------------------------------------------

/// SEC_APPLICATION_PROTOCOLS: Gesamtlänge, dann Listen { Art (2 = ALPN), Länge u16, Namen mit Längenbyte }
fn alpn_names(b: &[u8]) -> Vec<Vec<u8>> {
    let mut names = Vec::new();
    let Some(total) = b.first_chunk::<4>().map(|n| u32::from_le_bytes(*n) as usize) else { return names };
    let mut lists = b.get(4..4usize.saturating_add(total)).unwrap_or(&b[4..]);
    while lists.len() >= 6 {
        let kind = u32::from_le_bytes([lists[0], lists[1], lists[2], lists[3]]);
        let n = u16::from_le_bytes([lists[4], lists[5]]) as usize;
        let Some(mut list) = lists.get(6..6 + n) else { break };
        lists = &lists[6 + n..];
        while kind == 2 && !list.is_empty() {
            let end = 1 + list[0] as usize;
            let Some(name) = list.get(1..end).filter(|n| !n.is_empty()) else { break };
            names.push(name.to_vec());
            list = &list[end..];
        }
    }
    names
}

/// Antwort für den Partner in den Ausgabepuffer legen
unsafe fn put_token(session: &mut Session, out: Buffers, allocate: bool) -> Result<(), u32> {
    if let Some(i) = out.find(BUFFER_ALERT) {
        out.set_len(i, 0); // Alarme stehen im Token
    }
    let slot = out.find(BUFFER_TOKEN).or_else(|| out.find(BUFFER_EMPTY));
    let Some(i) = slot else { return if session.out.is_empty() { Ok(()) } else { Err(SEC_E_BUFFER_TOO_SMALL) } };
    let (room, at) = out.get(i);
    let n = session.out.len();
    if allocate {
        out.set(i, BUFFER_TOKEN, n, if n == 0 { 0 } else { give(&session.out) });
    } else if n > 0 && (at == 0 || room < n) {
        out.set_len(i, n);
        return Err(SEC_E_BUFFER_TOO_SMALL);
    } else {
        std::ptr::copy_nonoverlapping(session.out.as_ptr(), at as *mut u8, n);
        out.set(i, BUFFER_TOKEN, n, at);
    }
    session.out.clear();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
unsafe fn initialize(
    cred: usize,
    old: usize,
    target: Option<String>,
    request: u32,
    input: usize,
    new: usize,
    output: usize,
    attributes: *mut u32,
    expiry: *mut u64,
) -> u32 {
    const REQ_ALLOCATE_MEMORY: u32 = 0x100;
    const REQ_MANUAL_CRED_VALIDATION: u32 = 0x8_0000;
    let (input, output) = (Buffers::new(input), Buffers::new(output));
    let allocate = request & REQ_ALLOCATE_MEMORY != 0;
    if !attributes.is_null() {
        // Verschlüsselt, geordnet und gegen Wiederholung geschützt ist TLS immer; die ISC_RET-Werte
        // entsprechen den ISC_REQ-Werten
        attributes.write_unaligned(request & 0x000C_C1FF | 0x1C);
    }
    put_expiry(expiry);
    if old == 0 {
        let h = handle(cred);
        let Some(mut c) = with(|s| s.credentials.get(&h).copied()) else { return SEC_E_INVALID_HANDLE };
        if new == 0 {
            return SEC_E_INVALID_HANDLE;
        }
        c.manual |= request & REQ_MANUAL_CRED_VALIDATION != 0;
        let alpn = input.find(BUFFER_ALPN).map(|i| alpn_names(input.bytes(i))).unwrap_or_default();
        let mut session = match Session::new(c, target.as_deref(), alpn) {
            Ok(s) => s,
            Err(e) => return e,
        };
        if let Err(e) = put_token(&mut session, output, allocate) {
            return e;
        }
        let ctx = Arc::new(Context { session: Mutex::new(session), store: Mutex::new(0) });
        let h = with(|s| {
            let h = new_handle(s);
            s.contexts.insert(h, ctx);
            h
        });
        put_handle(new, h);
        return SEC_I_CONTINUE_NEEDED;
    }
    let Some(ctx) = context(old) else { return SEC_E_INVALID_HANDLE };
    if new != 0 && new != old {
        put_handle(new, handle(old));
    }
    let mut session = ctx.session.lock().unwrap();
    let token = input.find(BUFFER_TOKEN);
    let bytes = token.map_or(&[][..], |i| input.bytes(i));
    // Reste gehören laut Dokumentation in den zweiten, leeren Eingabepuffer
    let spare = input.find(BUFFER_EMPTY);
    let step = session.step(bytes);
    if let Some(i) = spare {
        if step.extra > 0 {
            input.set(i, BUFFER_EXTRA, step.extra, bytes.as_ptr() as usize + bytes.len() - step.extra);
        } else if step.code == SEC_E_INCOMPLETE_MESSAGE {
            input.set(i, BUFFER_MISSING, step.missing, 0);
        }
    }
    match put_token(&mut session, output, allocate) {
        Err(e) if step.code >> 31 == 0 => e,
        _ => step.code,
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn InitializeSecurityContextW(
    cred: usize,
    old: usize,
    target: *const u16,
    request: u32,
    _reserved1: u32,
    _representation: u32,
    input: usize,
    _reserved2: u32,
    new: usize,
    output: usize,
    attributes: *mut u32,
    expiry: *mut u64,
) -> u32 {
    initialize(cred, old, str_w(target), request, input, new, output, attributes, expiry)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn InitializeSecurityContextA(
    cred: usize,
    old: usize,
    target: *const u8,
    request: u32,
    _reserved1: u32,
    _representation: u32,
    input: usize,
    _reserved2: u32,
    new: usize,
    output: usize,
    attributes: *mut u32,
    expiry: *mut u64,
) -> u32 {
    initialize(cred, old, str_a(target), request, input, new, output, attributes, expiry)
}

unsafe extern "win64" fn DeleteSecurityContext(ctx: usize) -> u32 {
    let h = handle(ctx);
    let Some(c) = with(|s| s.contexts.remove(&h)) else { return SEC_E_INVALID_HANDLE };
    let store = *c.store.lock().unwrap();
    if store != 0 {
        certstore::close_store(store);
    }
    SEC_E_OK
}

/// Einzige Steuerung: SCHANNEL_SHUTDOWN (1), die Verbindung ordentlich beenden
unsafe extern "win64" fn ApplyControlToken(ctx: usize, input: usize) -> u32 {
    const SCHANNEL_SHUTDOWN: &[u8] = &[1, 0, 0, 0];
    let Some(c) = context(ctx) else { return SEC_E_INVALID_HANDLE };
    let input = Buffers::new(input);
    let Some(i) = input.find(BUFFER_TOKEN) else { return SEC_E_INVALID_TOKEN };
    if !input.bytes(i).starts_with(SCHANNEL_SHUTDOWN) {
        return SEC_E_UNSUPPORTED_FUNCTION;
    }
    c.session.lock().unwrap().shutdown();
    SEC_E_OK
}

// ---- Daten --------------------------------------------------------------------------------------

/// Kopf, Nutzlast und Anhang liegen in drei Puffern, meist hintereinander im selben Block
unsafe extern "win64" fn EncryptMessage(ctx: usize, _qop: u32, message: usize, _seq: u32) -> u32 {
    let Some(c) = context(ctx) else { return SEC_E_INVALID_HANDLE };
    let b = Buffers::new(message);
    let (Some(head), Some(data), Some(tail)) = (b.find(BUFFER_HEADER), b.find(BUFFER_DATA), b.find(BUFFER_TRAILER)) else {
        return SEC_E_INVALID_TOKEN;
    };
    let mut session = c.session.lock().unwrap();
    let (before, after) = session.overhead();
    let ((head_room, head_at), (n, data_at), (tail_room, tail_at)) = (b.get(head), b.get(data), b.get(tail));
    if head_room < before || tail_room < after || head_at == 0 || tail_at == 0 || (n > 0 && data_at == 0) {
        return SEC_E_BUFFER_TOO_SMALL;
    }
    let sealed = match session.seal(b.bytes(data)) {
        Ok(s) if s.len() == before + n + after || (n == 0 && s.is_empty()) => s,
        Ok(_) => return SEC_E_INTERNAL_ERROR,
        Err(e) => return e,
    };
    if sealed.is_empty() {
        // Nichts zu senden: kein Datensatz
        b.set_len(head, 0);
        b.set_len(tail, 0);
        return SEC_E_OK;
    }
    let (first, rest) = sealed.split_at(before);
    let (middle, last) = rest.split_at(n);
    for (part, at) in [(first, head_at), (middle, data_at), (last, tail_at)] {
        std::ptr::copy_nonoverlapping(part.as_ptr(), at as *mut u8, part.len());
    }
    b.set_len(head, before);
    b.set_len(tail, after);
    SEC_E_OK
}

/// Der Klartext ersetzt den Datensatz an Ort und Stelle; die vier Puffer beschreiben danach Kopf,
/// Klartext, Anhang und den unbenutzten Rest
unsafe extern "win64" fn DecryptMessage(ctx: usize, message: usize, _seq: u32, qop: *mut u32) -> u32 {
    let Some(c) = context(ctx) else { return SEC_E_INVALID_HANDLE };
    let b = Buffers::new(message);
    let Some(data) = b.find(BUFFER_DATA) else { return SEC_E_INVALID_TOKEN };
    let free: Vec<usize> = (0..b.count).filter(|&i| i != data).collect();
    if free.len() < 3 {
        return SEC_E_INVALID_TOKEN;
    }
    let (len, base) = b.get(data);
    let input = b.bytes(data);
    let opened = c.session.lock().unwrap().open(input);
    if !qop.is_null() {
        qop.write_unaligned(0);
    }
    match opened {
        Ok(Opened::Data { at, end, text }) => {
            let start = at + 5; // hinter dem Kopf ist immer Platz: Klartext ist kürzer als der Datensatz
            std::ptr::copy_nonoverlapping(text.as_ptr(), (base + start) as *mut u8, text.len());
            let stop = start + text.len();
            b.set(data, BUFFER_HEADER, start, base);
            b.set(free[0], BUFFER_DATA, text.len(), base + start);
            b.set(free[1], BUFFER_TRAILER, end - stop, base + stop);
            if end < len {
                b.set(free[2], BUFFER_EXTRA, len - end, base + end);
            } else {
                b.set(free[2], BUFFER_EMPTY, 0, 0);
            }
            SEC_E_OK
        }
        Ok(Opened::Incomplete(missing)) => {
            b.set(free[0], BUFFER_MISSING, missing, 0);
            SEC_E_INCOMPLETE_MESSAGE
        }
        Ok(Opened::Renegotiate) => {
            b.set(free[2], BUFFER_EXTRA, len, base);
            SEC_I_RENEGOTIATE
        }
        Ok(Opened::Closed) => SEC_I_CONTEXT_EXPIRED,
        Err(e) => e,
    }
}

// ---- Auskünfte ----------------------------------------------------------------------------------

/// Verfahren einer TLS-Kennung: (Name der Chiffre, Schlüsselbits, Hash, Hashbits, Zertifikatsart)
fn suite_parts(name: &str) -> (&'static str, u32, &'static str, u32, &'static str) {
    let (cipher, bits) = match name {
        n if n.contains("AES_128") || n.contains("AES128") => ("AES", 128),
        n if n.contains("AES_256") || n.contains("AES256") => ("AES", 256),
        _ => ("CHACHA20_POLY1305", 256),
    };
    let (hash, hash_bits) = if name.ends_with("SHA384") { ("SHA384", 384) } else { ("SHA256", 256) };
    let certificate = match name {
        n if n.contains("ECDSA") => "ECDSA",
        n if n.contains("RSA") => "RSA",
        _ => "",
    };
    (cipher, bits, hash, hash_bits, certificate)
}

unsafe fn query(ctx: usize, attribute: u32, out: usize, ansi: bool) -> u32 {
    let Some(c) = context(ctx) else { return SEC_E_INVALID_HANDLE };
    if out == 0 {
        return SEC_E_INVALID_HANDLE;
    }
    let s = c.session.lock().unwrap();
    if !s.ready() {
        return SEC_E_INVALID_HANDLE;
    }
    let put = |at: usize, v: u32| ((out + at) as *mut u32).write_unaligned(v);
    let (head, tail) = s.overhead();
    let suite = s.suite().map(|x| (u32::from(u16::from(x.suite())), format!("{:?}", x.suite()).replace("TLS13_", "TLS_")));
    let (id, name) = suite.unwrap_or_default();
    let (cipher, bits, hash, hash_bits, certificate) = suite_parts(&name);
    let (exchange, exchange_bits) = s.exchange();
    let protocol = if s.version() == 0x0304 { TLS13_CLIENT } else { TLS12_CLIENT };
    match attribute {
        // SECPKG_ATTR_SIZES { cbMaxToken, cbMaxSignature, cbBlockSize, cbSecurityTrailer }
        0 => [0x6000, 0, 1, (head + tail) as u32].iter().enumerate().for_each(|(i, v)| put(4 * i, *v)),
        // SECPKG_ATTR_STREAM_SIZES { cbHeader, cbTrailer, cbMaximumMessage, cBuffers, cbBlockSize }
        4 => [head as u32, tail as u32, MAX_MESSAGE as u32, 4, 1].iter().enumerate().for_each(|(i, v)| put(4 * i, *v)),
        // SECPKG_ATTR_APPLICATION_PROTOCOL { Status, Art, Länge, 255 Bytes }
        35 => {
            std::ptr::write_bytes(out as *mut u8, 0, 264);
            if let Some(p) = s.alpn().filter(|p| p.len() < 256) {
                put(0, 1); // SecApplicationProtocolNegotiationStatus_Success
                put(4, 2); // SecApplicationProtocolNegotiationExt_ALPN
                ((out + 8) as *mut u8).write(p.len() as u8);
                std::ptr::copy_nonoverlapping(p.as_ptr(), (out + 9) as *mut u8, p.len());
            }
        }
        // SECPKG_ATTR_REMOTE_CERT_CONTEXT: Zertifikat, in dessen Speicher auch die übrigen liegen
        0x53 => {
            let list = s.certificates();
            let Some(first) = list.first().cloned() else { return SEC_E_UNSUPPORTED_FUNCTION };
            let mut store = c.store.lock().unwrap();
            if *store == 0 {
                *store = certstore::new_store(list);
            }
            wow::put_ptr(out as *mut u8, certstore::context_in(first, *store, 0));
        }
        // SECPKG_ATTR_CONNECTION_INFO { Protokoll, Chiffre, Bits, Hash, Bits, Austausch, Bits }
        0x5A => {
            let algorithm = match (cipher, bits) {
                ("AES", 128) => 0x660E, // CALG_AES_128
                ("AES", _) => 0x6610,   // CALG_AES_256
                _ => 0,
            };
            // Der Hash ist 0, weil die Verschlüsselung selbst die Echtheit sichert (GCM, Poly1305)
            let all = [protocol, algorithm, bits, 0, 0, 0xAE06, exchange_bits]; // CALG_ECDH_EPHEM
            all.iter().enumerate().for_each(|(i, v)| put(4 * i, *v));
        }
        // SECPKG_ATTR_CIPHER_INFO: vier Zahlen, Texte zu je 64 Zeichen und ihre Längen
        0x64 if !ansi => {
            std::ptr::write_bytes(out as *mut u8, 0, 676);
            let text = |at: usize, t: &str| {
                for (i, c) in t.encode_utf16().take(63).enumerate() {
                    ((out + at + 2 * i) as *mut u16).write_unaligned(c);
                }
            };
            [1, u32::from(s.version()), id, id].iter().enumerate().for_each(|(i, v)| put(4 * i, *v));
            text(16, &name);
            text(144, cipher);
            put(272, bits);
            put(276, if cipher == "AES" { 16 } else { 1 });
            text(280, hash);
            put(408, hash_bits);
            text(412, exchange);
            put(540, exchange_bits);
            put(544, exchange_bits);
            text(548, certificate);
        }
        _ => return SEC_E_UNSUPPORTED_FUNCTION,
    }
    SEC_E_OK
}
unsafe extern "win64" fn QueryContextAttributesW(ctx: usize, attribute: u32, out: usize) -> u32 {
    query(ctx, attribute, out, false)
}
unsafe extern "win64" fn QueryContextAttributesA(ctx: usize, attribute: u32, out: usize) -> u32 {
    query(ctx, attribute, out, true)
}

// ---- Funktionstabelle ---------------------------------------------------------------------------

/// Platzhalter je Argumentzahl: 32-Bit-Programme brauchen die richtige Stapelgröße
macro_rules! unsupported {
    ($($n:ident($($a:ident),*)),* $(,)?) => { $(extern "win64" fn $n($($a: usize),*) -> u32 { SEC_E_UNSUPPORTED_FUNCTION })* };
}
unsupported![sspi1(_a), sspi2(_a, _b), sspi4(_a, _b, _c, _d), sspi6(_a, _b, _c, _d, _e, _f), sspi9(_a, _b, _c, _d, _e, _f, _g, _h, _i)];

const ARGS: &[u8] = b"wwwwwwwwwwww";

/// SecurityFunctionTable, Version 1: (Funktion, Argumentzahl) in der Reihenfolge der Felder
fn table(ansi: bool) -> usize {
    static T: [std::sync::OnceLock<usize>; 2] = [const { std::sync::OnceLock::new() }; 2];
    macro_rules! aw {
        ($a:ident, $w:ident) => {
            if ansi {
                $a as *const () as usize
            } else {
                $w as *const () as usize
            }
        };
    }
    *T[usize::from(ansi)].get_or_init(|| {
        let f: [(usize, usize); 27] = [
            (aw!(EnumerateSecurityPackagesA, EnumerateSecurityPackagesW), 2),
            (sspi4 as *const () as usize, 3), // QueryCredentialsAttributes
            (aw!(AcquireCredentialsHandleA, AcquireCredentialsHandleW), 9),
            (FreeCredentialsHandle as *const () as usize, 1),
            (0, 0),
            (aw!(InitializeSecurityContextA, InitializeSecurityContextW), 12),
            (sspi9 as *const () as usize, 9), // AcceptSecurityContext
            (sspi2 as *const () as usize, 2), // CompleteAuthToken
            (DeleteSecurityContext as *const () as usize, 1),
            (ApplyControlToken as *const () as usize, 2),
            (aw!(QueryContextAttributesA, QueryContextAttributesW), 3),
            (sspi1 as *const () as usize, 1), // ImpersonateSecurityContext
            (sspi1 as *const () as usize, 1), // RevertSecurityContext
            (sspi4 as *const () as usize, 4), // MakeSignature
            (sspi4 as *const () as usize, 4), // VerifySignature
            (FreeContextBuffer as *const () as usize, 1),
            (aw!(QuerySecurityPackageInfoA, QuerySecurityPackageInfoW), 2),
            (0, 0),
            (0, 0),
            (sspi4 as *const () as usize, 4), // ExportSecurityContext
            (sspi4 as *const () as usize, 4), // ImportSecurityContext
            (0, 0),                           // AddCredentials
            (0, 0),
            (sspi2 as *const () as usize, 2), // QuerySecurityContextToken
            (EncryptMessage as *const () as usize, 4),
            (DecryptMessage as *const () as usize, 4),
            (sspi6 as *const () as usize, 4), // SetContextAttributes
        ];
        let ps = wow::ptr_size();
        let b = Box::leak(vec![0u64; f.len() + 1].into_boxed_slice()).as_mut_ptr() as *mut u8;
        // SAFETY: eigener Block mit Platz für alle Felder
        unsafe {
            (b as *mut u32).write_unaligned(1); // dwVersion
            for (i, (p, n)) in f.into_iter().enumerate() {
                let v = if p == 0 { 0 } else { wow::proc_for_app(p, &ARGS[..n]) };
                wow::put_ptr(b.add((i + 1) * ps), v);
            }
        }
        b as usize
    })
}
extern "win64" fn InitSecurityInterfaceW() -> usize {
    table(false)
}
extern "win64" fn InitSecurityInterfaceA() -> usize {
    table(true)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        InitSecurityInterfaceW,
        InitSecurityInterfaceA,
        QuerySecurityPackageInfoW,
        QuerySecurityPackageInfoA,
        EnumerateSecurityPackagesW,
        EnumerateSecurityPackagesA,
        AcquireCredentialsHandleW,
        AcquireCredentialsHandleA,
        FreeCredentialsHandle,
        InitializeSecurityContextW,
        InitializeSecurityContextA,
        DeleteSecurityContext,
        ApplyControlToken,
        QueryContextAttributesW,
        QueryContextAttributesA,
        EncryptMessage,
        DecryptMessage,
        FreeContextBuffer,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protokollnamen() {
        let mut b = vec![18, 0, 0, 0, 2, 0, 0, 0, 12, 0];
        b.extend(b"\x02h2\x08http/1.1");
        assert_eq!(alpn_names(&b), [b"h2".to_vec(), b"http/1.1".to_vec()]);
        // Zu kurz angegebene oder abgeschnittene Listen lesen nie über das Ende hinaus
        assert!(alpn_names(&b[..9]).is_empty() && alpn_names(&[1, 0]).is_empty());
        assert_eq!(alpn_names(&[8, 0, 0, 0, 2, 0, 0, 0, 2, 0, 9, b'x']), Vec::<Vec<u8>>::new());
    }

    #[test]
    fn verfahren() {
        assert_eq!(suite_parts("TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384"), ("AES", 256, "SHA384", 384, "RSA"));
        assert_eq!(suite_parts("TLS_AES_128_GCM_SHA256"), ("AES", 128, "SHA256", 256, ""));
        assert_eq!(suite_parts("TLS_CHACHA20_POLY1305_SHA256").0, "CHACHA20_POLY1305");
    }
}
