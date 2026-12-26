//! Windows-Dienste (D-076): Dienstdatenbank, Starten und Steuern sowie die Gegenseite im Dienst.
//!
//! Die Datenbank liegt wie unter Windows in der Registry
//! (`HKLM\SYSTEM\CurrentControlSet\Services\<Name>`). Einen ständig laufenden Dienstverwalter gibt
//! es nicht: `StartService` startet das Programm des Dienstes selbst und wartet, bis es sich mit
//! `StartServiceCtrlDispatcher` meldet. Der laufende Dienst hört auf einem Unix-Socket im
//! Laufzeitordner des Benutzers; über ihn fragen andere Programme den Zustand ab und schicken
//! Steuerbefehle. Antwortet dort niemand, ist der Dienst angehalten, auch nach einem Absturz.
//!
//! Dienste laufen mit den Rechten des angemeldeten Benutzers, nie mit mehr. Treiber (Kernel) gibt
//! es nicht. Automatisch gestartet wird nichts (KI-PE-066).
//!
//! Quellen: Microsoft-Dokumentation „CreateServiceW“, „StartServiceW“, „ControlService“,
//! „StartServiceCtrlDispatcherW“, „RegisterServiceCtrlHandlerExW“, „SetServiceStatus“,
//! „SERVICE_STATUS_PROCESS“, „QUERY_SERVICE_CONFIGW“ und „Service Security and Access Rights“.

#![allow(non_snake_case, clippy::too_many_arguments)]

use super::advapi32::{edit, expand, sz};
use super::{handles, heap, process, sync};
use crate::teb::set_last_error;
use crate::wow;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INVALID_NAME: u32 = 123;
const ERROR_INVALID_LEVEL: u32 = 124;
const ERROR_INVALID_SERVICE_CONTROL: u32 = 1052;
const ERROR_SERVICE_REQUEST_TIMEOUT: u32 = 1053;
const ERROR_SERVICE_ALREADY_RUNNING: u32 = 1056;
const ERROR_SERVICE_DISABLED: u32 = 1058;
const ERROR_SERVICE_DOES_NOT_EXIST: u32 = 1060;
const ERROR_SERVICE_CANNOT_ACCEPT_CTRL: u32 = 1061;
const ERROR_SERVICE_NOT_ACTIVE: u32 = 1062;
const ERROR_FAILED_SERVICE_CONTROLLER_CONNECT: u32 = 1063;
const ERROR_DATABASE_DOES_NOT_EXIST: u32 = 1065;
const ERROR_SERVICE_EXISTS: u32 = 1073;
const ERROR_SERVICE_NEVER_STARTED: u32 = 1077;
const RPC_S_SERVER_UNAVAILABLE: u32 = 1722;

const SERVICE_NO_CHANGE: u32 = u32::MAX;
const SERVICE_DISABLED: u32 = 4;
const SERVICE_STOPPED: u32 = 1;
const SERVICE_START_PENDING: u32 = 2;
const SERVICE_STOP_PENDING: u32 = 3;

const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;
const REG_MULTI_SZ: u32 = 7;

/// Name des Dienstes und Startargumente (JSON) für den gestarteten Prozess
const SERVICE_ENV: &str = "NOCTA_PE_SERVICE";
/// Windows wartet 30 Sekunden darauf, dass sich ein gestarteter Dienst meldet
const START_TIMEOUT: Duration = Duration::from_secs(30);

fn fail(e: u32) -> i32 {
    set_last_error(e);
    0
}
fn done(r: Result<(), u32>) -> i32 {
    r.map_or_else(fail, |_| 1)
}
unsafe fn wide(p: *const u16) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(p, super::wstr_len(p))))
}
unsafe fn ansi(p: *const u8) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf8_lossy(super::cstr_bytes(p)).into_owned())
}
/// Liste „a\0b\0\0“ als REG_MULTI_SZ-Daten
unsafe fn multi(p: *const u16) -> Option<Vec<u8>> {
    if p.is_null() {
        return None;
    }
    let mut n = 0;
    while p.add(n).read_unaligned() != 0 {
        n += super::wstr_len(p.add(n)) + 1;
    }
    Some((0..=n).flat_map(|i| p.add(i).read_unaligned().to_le_bytes()).collect())
}

// ---- Datenbank ----------------------------------------------------------------------------------

/// SC_HANDLE → Dienstname; "" ist die Datenbank selbst
static HANDLES: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);

fn new_handle(name: &str) -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x5C4D_0000);
    let h = NEXT.fetch_add(4, std::sync::atomic::Ordering::Relaxed);
    HANDLES.lock().unwrap().get_or_insert_with(HashMap::new).insert(h, name.into());
    h
}
fn target(h: usize) -> Option<String> {
    HANDLES.lock().unwrap().as_ref()?.get(&h).cloned()
}
fn is_database(h: usize) -> bool {
    target(h).is_some_and(|n| n.is_empty())
}
/// Name des Dienstes hinter dem Handle
fn service(h: usize) -> Result<String, u32> {
    target(h).filter(|n| !n.is_empty()).ok_or(ERROR_INVALID_HANDLE)
}

/// Handle eines Dienstes? Sonst 0 mit ERROR_INVALID_HANDLE
pub(super) fn is_service(h: usize) -> i32 {
    done(service(h).map(|_| ()))
}

fn key(name: &str) -> String {
    format!("SYSTEM\\CurrentControlSet\\Services\\{name}")
}
fn exists(name: &str) -> bool {
    edit(|r| r.has_key(true, &key(name))).unwrap_or(false)
}

#[derive(Default)]
struct Config {
    kind: u32,
    start: u32,
    error: u32,
    path: String,
    display: String,
    user: String,
}
fn config(name: &str) -> Result<Config, u32> {
    let k = key(name);
    edit(|r| {
        if !r.has_key(true, &k) {
            return Err(ERROR_SERVICE_DOES_NOT_EXIST);
        }
        let num = |v: &str| r.get(true, &k, v).and_then(|(_, d)| Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?))).unwrap_or(0);
        let text = |v: &str| r.get_str(true, &k, v);
        Ok(Config {
            kind: num("Type"),
            start: num("Start"),
            error: num("ErrorControl"),
            path: text("ImagePath").unwrap_or_default(),
            display: text("DisplayName").unwrap_or_else(|| name.into()),
            user: text("ObjectName").unwrap_or_else(|| "LocalSystem".into()),
        })
    })
    .unwrap_or_else(|e| Err(e as u32))
}

/// Was CreateService und ChangeServiceConfig setzen; `None` lässt den Wert stehen
struct Change {
    kind: Option<u32>,
    start: Option<u32>,
    error: Option<u32>,
    path: Option<String>,
    group: Option<String>,
    deps: Option<Vec<u8>>,
    user: Option<String>,
    display: Option<String>,
}
impl Change {
    fn write(self, name: &str) -> Result<(), u32> {
        // Treiber laufen im Windows-Kernel, den es hier nicht gibt (0x10 eigener, 0x20 gemeinsamer Prozess)
        if self.kind.is_some_and(|k| k & 0x30 == 0) {
            eprintln!("nocta-pe: Dienst „{name}“ ist ein Kernel-Treiber, die gibt es in Nocta nicht");
            return Err(ERROR_ACCESS_DENIED);
        }
        let k = key(name);
        edit(|r| {
            r.create_key(true, &k);
            let nums = [("Type", self.kind), ("Start", self.start), ("ErrorControl", self.error)];
            for (n, v) in nums {
                if let Some(v) = v {
                    r.set(true, &k, n, REG_DWORD, v.to_le_bytes().to_vec());
                }
            }
            let texts = [("ImagePath", self.path), ("Group", self.group), ("ObjectName", self.user), ("DisplayName", self.display)];
            for (n, v) in texts {
                if let Some(v) = v {
                    r.set(true, &k, n, if n == "ImagePath" { REG_EXPAND_SZ } else { REG_SZ }, sz(&v));
                }
            }
            if let Some(d) = self.deps {
                r.set(true, &k, "DependOnService", REG_MULTI_SZ, d);
            }
        })
        .map_err(|e| e as u32)
    }
}

fn open_db(machine: Option<String>, db: Option<String>) -> usize {
    if machine.is_some_and(|m| !m.is_empty()) {
        return fail(RPC_S_SERVER_UNAVAILABLE) as usize;
    }
    if db.is_some_and(|d| !d.eq_ignore_ascii_case("ServicesActive")) {
        return fail(ERROR_DATABASE_DOES_NOT_EXIST) as usize;
    }
    new_handle("")
}
unsafe extern "win64" fn OpenSCManagerW(machine: *const u16, db: *const u16, _access: u32) -> usize {
    open_db(wide(machine), wide(db))
}
unsafe extern "win64" fn OpenSCManagerA(machine: *const u8, db: *const u8, _access: u32) -> usize {
    open_db(ansi(machine), ansi(db))
}

fn open_service(db: usize, name: Option<String>) -> usize {
    let e = match name {
        _ if !is_database(db) => ERROR_INVALID_HANDLE,
        None => ERROR_INVALID_PARAMETER,
        Some(n) if n.is_empty() || n.contains(['\\', '/']) => ERROR_INVALID_NAME,
        Some(n) if exists(&n) => return new_handle(&n),
        Some(_) => ERROR_SERVICE_DOES_NOT_EXIST,
    };
    fail(e) as usize
}
unsafe extern "win64" fn OpenServiceW(db: usize, name: *const u16, _access: u32) -> usize {
    open_service(db, wide(name))
}
unsafe extern "win64" fn OpenServiceA(db: usize, name: *const u8, _access: u32) -> usize {
    open_service(db, ansi(name))
}

fn create(db: usize, name: Option<String>, change: Change) -> usize {
    let r = match name {
        _ if !is_database(db) => Err(ERROR_INVALID_HANDLE),
        Some(n) if n.is_empty() || n.contains(['\\', '/']) => Err(ERROR_INVALID_NAME),
        Some(n) if exists(&n) => Err(ERROR_SERVICE_EXISTS),
        Some(n) if change.path.is_some() => change.write(&n).map(|_| new_handle(&n)),
        _ => Err(ERROR_INVALID_PARAMETER),
    };
    r.unwrap_or_else(|e| fail(e) as usize)
}
unsafe extern "win64" fn CreateServiceW(
    db: usize,
    name: *const u16,
    display: *const u16,
    _access: u32,
    kind: u32,
    start: u32,
    error: u32,
    path: *const u16,
    group: *const u16,
    tag: *mut u32,
    deps: *const u16,
    user: *const u16,
    _password: *const u16,
) -> usize {
    if !tag.is_null() {
        return fail(ERROR_INVALID_PARAMETER) as usize; // Gruppenmarken gibt es nur für Treiber
    }
    let change = Change {
        kind: Some(kind),
        start: Some(start),
        error: Some(error),
        path: wide(path),
        group: wide(group).filter(|g| !g.is_empty()),
        deps: multi(deps),
        user: wide(user).or_else(|| Some("LocalSystem".into())),
        display: wide(display),
    };
    create(db, wide(name), change)
}
unsafe extern "win64" fn CreateServiceA(
    db: usize,
    name: *const u8,
    display: *const u8,
    _access: u32,
    kind: u32,
    start: u32,
    error: u32,
    path: *const u8,
    group: *const u8,
    tag: *mut u32,
    deps: *const u8,
    user: *const u8,
    _password: *const u8,
) -> usize {
    if !tag.is_null() || !deps.is_null() && *deps != 0 {
        return fail(ERROR_INVALID_PARAMETER) as usize;
    }
    let change = Change {
        kind: Some(kind),
        start: Some(start),
        error: Some(error),
        path: ansi(path),
        group: ansi(group).filter(|g| !g.is_empty()),
        deps: None,
        user: ansi(user).or_else(|| Some("LocalSystem".into())),
        display: ansi(display),
    };
    create(db, ansi(name), change)
}
unsafe extern "win64" fn ChangeServiceConfigW(
    h: usize,
    kind: u32,
    start: u32,
    error: u32,
    path: *const u16,
    group: *const u16,
    tag: *mut u32,
    deps: *const u16,
    user: *const u16,
    _password: *const u16,
    display: *const u16,
) -> i32 {
    if !tag.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let num = |v: u32| (v != SERVICE_NO_CHANGE).then_some(v);
    let change = Change {
        kind: num(kind),
        start: num(start),
        error: num(error),
        path: wide(path),
        group: wide(group),
        deps: multi(deps),
        user: wide(user),
        display: wide(display),
    };
    done(service(h).and_then(|n| change.write(&n)))
}
/// Beschreibung (Stufe 1) und verzögerter Start (3) stehen in der Registry. Alles andere, etwa
/// Neustart nach Absturz (2), gibt es nicht und wird abgelehnt.
unsafe extern "win64" fn ChangeServiceConfig2W(h: usize, level: u32, info: *const u8) -> i32 {
    let name = match service(h) {
        Ok(n) => n,
        Err(e) => return fail(e),
    };
    if info.is_null() {
        return 1; // laut Doku: nichts ändern
    }
    let (value, kind, data) = match level {
        1 => {
            let Some(text) = wide(wow::get_ptr(info) as *const u16) else { return 1 };
            ("Description", REG_SZ, sz(&text))
        }
        3 => ("DelayedAutostart", REG_DWORD, (info as *const [u8; 4]).read_unaligned().to_vec()),
        _ => return fail(ERROR_INVALID_LEVEL),
    };
    done(edit(|r| r.set(true, &key(&name), value, kind, data)).map_err(|e| e as u32))
}
extern "win64" fn DeleteService(h: usize) -> i32 {
    done(service(h).and_then(|n| super::advapi32::remove_tree(&key(&n)).map_err(|e| e as u32)))
}
extern "win64" fn CloseServiceHandle(h: usize) -> i32 {
    let known = HANDLES.lock().unwrap().as_mut().and_then(|t| t.remove(&h)).is_some();
    if known {
        1
    } else {
        fail(ERROR_INVALID_HANDLE)
    }
}

/// Ausgabe in den Puffer des Programms; `need` bekommt immer die volle Größe
unsafe fn put(b: &[u8], out: *mut u8, cap: u32, need: *mut u32) -> i32 {
    if !need.is_null() {
        need.write_unaligned(b.len() as u32);
    }
    if out.is_null() || (cap as usize) < b.len() {
        return fail(ERROR_INSUFFICIENT_BUFFER);
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
    1
}

/// QUERY_SERVICE_CONFIGW: Typ, Start, Fehlerstufe, dann Zeiger auf die Texte dahinter
unsafe extern "win64" fn QueryServiceConfigW(h: usize, out: *mut u8, cap: u32, need: *mut u32) -> i32 {
    let c = match service(h).and_then(|n| config(&n)) {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    let ps = wow::ptr_size();
    let at = |i: usize| 12usize.next_multiple_of(ps) + i * ps;
    let mut b = vec![0u8; at(6)];
    for (i, v) in [c.kind, c.start, c.error].into_iter().enumerate() {
        b[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    // Pfad, Gruppe, (Marke), Abhängigkeiten, Benutzer, Anzeigename
    for (slot, text) in [(0, c.path.as_str()), (1, ""), (3, "\0"), (4, c.user.as_str()), (5, c.display.as_str())] {
        let p = out as usize + b.len();
        b[at(slot)..at(slot) + ps].copy_from_slice(&p.to_le_bytes()[..ps]);
        b.extend(sz(text));
    }
    put(&b, out, cap, need)
}

/// Zugriffsrechte auf Dienste setzt Nocta nicht durch (KI-PE-015): Alle Programme laufen als
/// derselbe Benutzer. Abgefragt wird deshalb „Vollzugriff für den Benutzer“.
unsafe extern "win64" fn QueryServiceObjectSecurity(h: usize, info: u32, out: *mut u8, cap: u32, need: *mut u32) -> i32 {
    if let Err(e) = service(h) {
        return fail(e);
    }
    match super::filesec::stat_of(Some("C:\\".into())) {
        Ok((_, st)) => put(&super::filesec::descriptor(&st, info), out, cap, need),
        Err(e) => fail(e),
    }
}
extern "win64" fn SetServiceObjectSecurity(h: usize, _info: u32, sd: usize) -> i32 {
    match service(h) {
        Ok(_) if sd == 0 => fail(ERROR_INVALID_PARAMETER),
        Ok(_) => 1,
        Err(e) => fail(e),
    }
}

// ---- Zustand und Steuerung -------------------------------------------------------------------

/// SERVICE_STATUS_PROCESS: Typ, Zustand, erlaubte Befehle, Exitcode, eigener Exitcode, Prüfpunkt,
/// Wartehinweis, PID, Flags. Die ersten sieben sind SERVICE_STATUS.
type Status = [u32; 9];
const STATUS_BYTES: usize = 36;

fn socket(name: &str) -> PathBuf {
    // Dienstnamen dürfen länger sein als ein Socketpfad
    let hash = name.to_lowercase().bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
    super::user32::runtime_dir().join(format!("dienst-{hash:016x}"))
}

/// Befehl an den laufenden Dienst (0 = nur Zustand); `None`, wenn keiner läuft
fn ask(name: &str, control: u32) -> Option<(u32, Status)> {
    let mut s = UnixStream::connect(socket(name)).ok()?;
    s.set_read_timeout(Some(START_TIMEOUT)).ok()?;
    s.write_all(&control.to_le_bytes()).ok()?;
    let mut b = [0u8; 4 + STATUS_BYTES];
    if let Err(e) = s.read_exact(&mut b) {
        // Beendet der Dienst sich gerade, bricht die Verbindung ab; antwortet er nicht, läuft er noch
        let hangs = matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut);
        return hangs.then_some((ERROR_SERVICE_REQUEST_TIMEOUT, [0; 9]));
    }
    let v: Vec<u32> = b.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
    Some((v[0], v[1..].try_into().unwrap()))
}

fn status(name: &str) -> Result<Status, u32> {
    let kind = config(name)?.kind;
    match ask(name, 0) {
        Some((0, s)) => Ok(s),
        Some((e, _)) => Err(e),
        None => {
            let never = if socket(name).exists() { 0 } else { ERROR_SERVICE_NEVER_STARTED };
            Ok([kind, SERVICE_STOPPED, 0, never, 0, 0, 0, 0, 0])
        }
    }
}
fn bytes(s: &[u32]) -> Vec<u8> {
    s.iter().flat_map(|v| v.to_le_bytes()).collect()
}

unsafe extern "win64" fn QueryServiceStatus(h: usize, out: *mut u8) -> i32 {
    match service(h).and_then(|n| status(&n)) {
        Ok(s) => put(&bytes(&s[..7]), out, 28, std::ptr::null_mut()),
        Err(e) => fail(e),
    }
}
unsafe extern "win64" fn QueryServiceStatusEx(h: usize, level: u32, out: *mut u8, cap: u32, need: *mut u32) -> i32 {
    if level != 0 {
        return fail(ERROR_INVALID_LEVEL);
    }
    match service(h).and_then(|n| status(&n)) {
        Ok(s) => put(&bytes(&s), out, cap, need),
        Err(e) => fail(e),
    }
}
unsafe extern "win64" fn ControlService(h: usize, control: u32, out: *mut u8) -> i32 {
    if !matches!(control, 1..=5 | 128..=255) {
        return fail(ERROR_INVALID_SERVICE_CONTROL);
    }
    let r = service(h).and_then(|n| ask(&n, control).ok_or(ERROR_SERVICE_NOT_ACTIVE));
    match r {
        Ok((e, s)) => {
            if !out.is_null() {
                put(&bytes(&s[..7]), out, 28, std::ptr::null_mut());
            }
            if e == 0 {
                1
            } else {
                fail(e)
            }
        }
        Err(e) => fail(e),
    }
}

fn start(h: usize, args: Vec<String>) -> Result<(), u32> {
    let name = service(h)?;
    let c = config(&name)?;
    if c.start == SERVICE_DISABLED {
        return Err(ERROR_SERVICE_DISABLED);
    }
    // Meldet der Dienst „beendet“, sein Prozess räumt aber noch auf, darf er wie unter Windows neu
    // starten: kurz warten, bis der alte Prozess weg ist
    let gone = Instant::now() + START_TIMEOUT;
    while let Some((e, s)) = ask(&name, 0) {
        if e != 0 || s[1] != SERVICE_STOPPED || Instant::now() > gone {
            return Err(ERROR_SERVICE_ALREADY_RUNNING);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let env = serde_json::json!([name, args]).to_string();
    let mut pi = [0usize; 3];
    let cwd = Some("C:\\Windows\\System32".to_string());
    // Dienste laufen unter Windows als LocalSystem und sehen sich deshalb als Administrator
    let started = process::as_admin(true, || {
        process::with_env(SERVICE_ENV, &env, || {
            // SAFETY: gültiger Puffer für PROCESS_INFORMATION, sonst nur NULL
            unsafe {
                process::create_process(None, Some(expand(&c.path)), 0, std::ptr::null(), cwd, std::ptr::null(), pi.as_mut_ptr(), false)
            }
        })
    });
    if started == 0 {
        return Err(crate::teb::last_error());
    }
    let until = Instant::now() + START_TIMEOUT;
    let r = loop {
        if ask(&name, 0).is_some() {
            break Ok(());
        }
        // Beendet, ohne sich zu melden: Windows antwortet dann sofort mit demselben Fehler
        let ended = sync::wait(&[pi[0]], false, 20) == 0;
        if ended || Instant::now() > until {
            break Err(ERROR_SERVICE_REQUEST_TIMEOUT);
        }
    };
    handles::close(pi[0]);
    handles::close(pi[1]);
    r
}
unsafe extern "win64" fn StartServiceW(h: usize, n: u32, args: *const u8) -> i32 {
    let list = |i: u32| wide(wow::get_ptr(args.add(i as usize * wow::ptr_size())) as *const u16).unwrap_or_default();
    let args = if args.is_null() { Vec::new() } else { (0..n).map(list).collect() };
    done(start(h, args))
}
unsafe extern "win64" fn StartServiceA(h: usize, n: u32, args: *const u8) -> i32 {
    let list = |i: u32| ansi(wow::get_ptr(args.add(i as usize * wow::ptr_size())) as *const u8).unwrap_or_default();
    let args = if args.is_null() { Vec::new() } else { (0..n).map(list).collect() };
    done(start(h, args))
}

// ---- Im Dienst selbst -------------------------------------------------------------------------

enum Event {
    Control(u32, UnixStream),
    Stopped,
}
struct Running {
    status: Status,
    /// Rückruf für Steuerbefehle: (Funktion, Ex-Fassung, Kontext)
    handler: Option<(usize, bool, usize)>,
    events: mpsc::Sender<Event>,
}
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
/// SERVICE_STATUS_HANDLE; dieser Prozess bedient höchstens einen Dienst
const STATUS_HANDLE: usize = 0x5C53_0000;

fn answer(mut s: UnixStream, error: u32) {
    let status = RUNNING.lock().unwrap().as_ref().map_or([0; 9], |r| r.status);
    let mut b = error.to_le_bytes().to_vec();
    b.extend(bytes(&status));
    // Hat der Fragende aufgegeben, ist das seine Sache
    let _ = s.write_all(&b);
}

/// Nimmt Anfragen an: Zustand sofort, Befehle der Reihe nach über den Dispatcher
fn listen(l: UnixListener, events: mpsc::Sender<Event>) {
    for mut s in l.incoming().flatten() {
        let mut b = [0u8; 4];
        if s.set_read_timeout(Some(Duration::from_secs(1))).is_err() || s.read_exact(&mut b).is_err() {
            continue;
        }
        match u32::from_le_bytes(b) {
            0 => answer(s, 0),
            c => {
                if events.send(Event::Control(c, s)).is_err() {
                    return;
                }
            }
        }
    }
}

/// Darf der Dienst diesen Befehl gerade bekommen?
fn accepts(status: &Status, control: u32) -> Result<(), u32> {
    let (state, accepted) = (status[1], status[2]);
    let bit = match control {
        1 => 1,     // STOP
        2 | 3 => 2, // PAUSE, CONTINUE
        5 => 4,     // SHUTDOWN
        _ => return Ok(()),
    };
    match state {
        SERVICE_STOPPED => Err(ERROR_SERVICE_NOT_ACTIVE),
        SERVICE_START_PENDING | SERVICE_STOP_PENDING if accepted & bit == 0 => Err(ERROR_SERVICE_CANNOT_ACCEPT_CTRL),
        _ if accepted & bit == 0 => Err(ERROR_INVALID_SERVICE_CONTROL),
        _ => Ok(()),
    }
}

/// `table`: SERVICE_TABLE_ENTRY { Name, ServiceMain }, abgeschlossen mit NULL
unsafe fn dispatch(table: *const u8, is_wide: bool) -> Result<(), u32> {
    let ps = wow::ptr_size();
    let Some(env) = std::env::var(SERVICE_ENV).ok() else {
        return Err(ERROR_FAILED_SERVICE_CONTROLLER_CONNECT); // von Hand gestartet
    };
    // Kindprozesse sind keine Dienste
    std::env::remove_var(SERVICE_ENV);
    let (name, args): (String, Vec<String>) = serde_json::from_str(&env).map_err(|_| ERROR_FAILED_SERVICE_CONTROLLER_CONNECT)?;
    let entries: Vec<(String, usize)> = (0..)
        .map(|i| (wow::get_ptr(table.add(2 * i * ps)), wow::get_ptr(table.add((2 * i + 1) * ps))))
        .take_while(|(n, f)| *n != 0 && *f != 0)
        .map(|(n, f)| (if is_wide { wide(n as *const u16) } else { ansi(n as *const u8) }.unwrap_or_default(), f))
        .collect();
    // Bei Diensten mit eigenem Prozess zählt der Name in der Tabelle nicht
    let main = entries.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)).or(entries.first()).ok_or(ERROR_INVALID_PARAMETER)?.1;

    let path = socket(&name);
    let _ = std::fs::remove_file(&path); // Rest eines früheren Laufs
    let listener = UnixListener::bind(&path).map_err(|e| {
        eprintln!("nocta-pe: Dienst „{name}“: {} lässt sich nicht anlegen: {e}", path.display());
        ERROR_FAILED_SERVICE_CONTROLLER_CONNECT
    })?;
    let (events, inbox) = mpsc::channel();
    let kind = config(&name).map_or(0x10, |c| c.kind);
    let status = [kind, SERVICE_START_PENDING, 0, 0, 0, 0, 0, std::process::id(), 0];
    *RUNNING.lock().unwrap() = Some(Running { status, handler: None, events: events.clone() });

    // Argumente im Speicher des Programms: Zeigerliste und Texte, sie bleiben bis zum Ende bestehen
    let argv = std::iter::once(&name).chain(&args).collect::<Vec<_>>();
    let list = heap::calloc(argv.len() + 1, ps);
    for (i, a) in argv.iter().enumerate() {
        let text = if is_wide { sz(a) } else { a.bytes().chain([0]).collect() };
        let p = heap::malloc(text.len());
        std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
        wow::put_ptr(list.add(i * ps), p as usize);
    }
    let (argc, list) = (argv.len(), list as usize);
    std::thread::Builder::new().name("dienst".into()).spawn(move || listen(listener, events)).map_err(|_| ERROR_ACCESS_DENIED)?;
    sync::spawn_app_thread(move || {
        // SAFETY: ServiceMain(dwArgc, lpszArgv) des Programms
        unsafe { wow::call_app(main, &[argc, list]) };
    });

    for e in inbox {
        let Event::Control(control, stream) = e else { break };
        let (status, handler) = RUNNING.lock().unwrap().as_ref().map(|r| (r.status, r.handler)).unwrap();
        match (accepts(&status, control), handler) {
            (Err(e), _) => answer(stream, e),
            (_, None) => answer(stream, ERROR_SERVICE_CANNOT_ACCEPT_CTRL),
            (_, Some((f, ex, ctx))) => {
                let args = [control as usize, 0, 0, ctx];
                // SAFETY: vom Programm angemeldeter Rückruf, Handler(Befehl) oder HandlerEx(4 Werte)
                let r = unsafe { wow::call_app(f, &args[..if ex { 4 } else { 1 }]) };
                // Nur HandlerEx hat einen Rückgabewert
                answer(stream, if ex { r as u32 } else { 0 });
            }
        }
    }
    Ok(())
}
unsafe extern "win64" fn StartServiceCtrlDispatcherW(table: *const u8) -> i32 {
    done(dispatch(table, true))
}
unsafe extern "win64" fn StartServiceCtrlDispatcherA(table: *const u8) -> i32 {
    done(dispatch(table, false))
}

fn register(f: usize, ex: bool, ctx: usize) -> usize {
    match RUNNING.lock().unwrap().as_mut() {
        Some(_) if f == 0 => fail(ERROR_INVALID_PARAMETER) as usize,
        Some(r) => {
            r.handler = Some((f, ex, ctx));
            STATUS_HANDLE
        }
        None => fail(ERROR_SERVICE_DOES_NOT_EXIST) as usize,
    }
}
extern "win64" fn RegisterServiceCtrlHandlerW(_name: usize, f: usize) -> usize {
    register(f, false, 0)
}
extern "win64" fn RegisterServiceCtrlHandlerA(_name: usize, f: usize) -> usize {
    register(f, false, 0)
}
extern "win64" fn RegisterServiceCtrlHandlerExW(_name: usize, f: usize, ctx: usize) -> usize {
    register(f, true, ctx)
}
extern "win64" fn RegisterServiceCtrlHandlerExA(_name: usize, f: usize, ctx: usize) -> usize {
    register(f, true, ctx)
}
unsafe extern "win64" fn SetServiceStatus(h: usize, status: *const [u32; 7]) -> i32 {
    let mut g = RUNNING.lock().unwrap();
    let Some(r) = g.as_mut().filter(|_| h == STATUS_HANDLE) else { return fail(ERROR_INVALID_HANDLE) };
    if status.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    r.status[..7].copy_from_slice(&status.read_unaligned());
    if r.status[1] == SERVICE_STOPPED {
        r.status[7] = 0;
        // Ist der Dispatcher schon zurückgekehrt, hört niemand mehr zu
        let _ = r.events.send(Event::Stopped);
    }
    1
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        OpenSCManagerW,
        OpenSCManagerA,
        OpenServiceW,
        OpenServiceA,
        CreateServiceW,
        CreateServiceA,
        ChangeServiceConfigW,
        ChangeServiceConfig2W,
        DeleteService,
        CloseServiceHandle,
        QueryServiceConfigW,
        QueryServiceObjectSecurity,
        SetServiceObjectSecurity,
        QueryServiceStatus,
        QueryServiceStatusEx,
        ControlService,
        StartServiceW,
        StartServiceA,
        StartServiceCtrlDispatcherW,
        StartServiceCtrlDispatcherA,
        RegisterServiceCtrlHandlerW,
        RegisterServiceCtrlHandlerA,
        RegisterServiceCtrlHandlerExW,
        RegisterServiceCtrlHandlerExA,
        SetServiceStatus,
    ]
}
