#![allow(non_snake_case)]
//! Überlappte Ein-/Ausgabe (OVERLAPPED), Completion Ports und benannte Pipes.
//!
//! Quellen: Microsoft-Dokumentation „Synchronous and Asynchronous I/O“, „OVERLAPPED“,
//! „GetOverlappedResult“, „CancelIoEx“, „I/O Completion Ports“, „OVERLAPPED_ENTRY“,
//! „SetFileCompletionNotificationModes“, „Named Pipes“, „CreateNamedPipeA“, „ConnectNamedPipe“,
//! „PeekNamedPipe“ sowie [MS-ERREF] für die NTSTATUS-Werte.
//!
//! Aufbau: Jeder überlappte Aufruf wird zuerst ohne Warten versucht. Geht es nicht sofort, wartet
//! ein einziger Thread (`poll`) auf alle offenen Vorgänge und schließt sie ab: Status und
//! Byteanzahl in OVERLAPPED, Event setzen, Paket an den Completion Port oder Abschlussroutine
//! als APC. Dateien sind unter Linux immer „bereit“ und werden deshalb gleich erledigt – das
//! erlaubt Windows ausdrücklich (Rückgabe TRUE statt ERROR_IO_PENDING).
//!
//! Benannte Pipes sind Unix-Sockets im Laufzeitverzeichnis des Benutzers: SOCK_STREAM für
//! Byte-, SOCK_SEQPACKET für Nachrichten-Pipes. Alle Instanzen eines Namens teilen sich einen
//! lauschenden Socket. Eine noch nicht verbundene Instanz hält ein Duplikat davon; beim
//! Verbinden ersetzt `dup3` diesen Deskriptor durch die Verbindung, das Handle bleibt gleich.

use super::fs::{errno, errno_to_win, str_a, str_w};
use super::handles::{self, Object};
use super::kernel32::{Bool, FALSE, TRUE};
use crate::{teb, wow};
use std::collections::{HashMap, VecDeque};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_HANDLE_EOF: u32 = 38;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_BROKEN_PIPE: u32 = 109;
const ERROR_SEM_TIMEOUT: u32 = 121;
const ERROR_BAD_PIPE: u32 = 230;
const ERROR_PIPE_BUSY: u32 = 231;
const ERROR_NO_DATA: u32 = 232;
const ERROR_MORE_DATA: u32 = 234;
const WAIT_TIMEOUT: u32 = 258;
const ERROR_PIPE_CONNECTED: u32 = 535;
const ERROR_PIPE_LISTENING: u32 = 536;
const ERROR_ABANDONED_WAIT_0: u32 = 735;
const ERROR_OPERATION_ABORTED: u32 = 995;
const ERROR_IO_INCOMPLETE: u32 = 996;
pub(crate) const ERROR_IO_PENDING: u32 = 997;
const ERROR_NOT_FOUND: u32 = 1168;

const STATUS_PENDING: u32 = 0x103;
const INFINITE: u32 = u32::MAX;

// ---- Fehlercodes: Win32 ↔ NTSTATUS ------------------------------------------------------------

/// Paare (NTSTATUS, Win32) laut [MS-ERREF]; das erste Paar je Win32-Code gilt für die Rückrichtung
const STATUS: &[(u32, u32)] = &[
    (0, 0),
    (STATUS_PENDING, ERROR_IO_PENDING),
    (0x102, WAIT_TIMEOUT),                  // STATUS_TIMEOUT
    (0x8000_0006, 18),                      // STATUS_NO_MORE_FILES → ERROR_NO_MORE_FILES
    (0xC000_000F, 2),                       // STATUS_NO_SUCH_FILE → ERROR_FILE_NOT_FOUND
    (0x8000_0005, ERROR_MORE_DATA),         // STATUS_BUFFER_OVERFLOW
    (0xC000_0008, ERROR_INVALID_HANDLE),    // STATUS_INVALID_HANDLE
    (0xC000_000D, ERROR_INVALID_PARAMETER), // STATUS_INVALID_PARAMETER
    (0xC000_0011, ERROR_HANDLE_EOF),        // STATUS_END_OF_FILE
    (0xC000_0034, ERROR_FILE_NOT_FOUND),    // STATUS_OBJECT_NAME_NOT_FOUND
    (0xC000_003A, 3),                       // STATUS_OBJECT_PATH_NOT_FOUND
    (0xC000_0035, 183),                     // STATUS_OBJECT_NAME_COLLISION
    (0xC000_0022, ERROR_ACCESS_DENIED),     // STATUS_ACCESS_DENIED
    (0xC000_0043, 32),                      // STATUS_SHARING_VIOLATION
    (0xC000_0055, 33),                      // STATUS_LOCK_NOT_GRANTED
    (0xC000_0002, 1),                       // STATUS_NOT_IMPLEMENTED
    (0xC000_007F, 112),                     // STATUS_DISK_FULL
    (0xC000_0017, 8),                       // STATUS_NO_MEMORY
    (0xC000_0023, 122),                     // STATUS_BUFFER_TOO_SMALL
    (0xC000_00B5, ERROR_SEM_TIMEOUT),       // STATUS_IO_TIMEOUT
    (0xC000_00BB, 50),                      // STATUS_NOT_SUPPORTED
    (0xC000_00B1, ERROR_NO_DATA),           // STATUS_PIPE_CLOSING
    (0xC000_00B2, ERROR_PIPE_CONNECTED),    // STATUS_PIPE_CONNECTED
    (0xC000_00B3, ERROR_PIPE_LISTENING),    // STATUS_PIPE_LISTENING
    (0xC000_0120, ERROR_OPERATION_ABORTED), // STATUS_CANCELLED
    (0xC000_014B, ERROR_BROKEN_PIPE),       // STATUS_PIPE_BROKEN
    (0xC000_0225, ERROR_NOT_FOUND),         // STATUS_NOT_FOUND
    (0xC000_020D, 64),                      // STATUS_CONNECTION_RESET → ERROR_NETNAME_DELETED
    (0xC000_0236, 1225),                    // STATUS_CONNECTION_REFUSED
    (0xC000_023C, 1231),                    // STATUS_NETWORK_UNREACHABLE
    (0xC000_023D, 1232),                    // STATUS_HOST_UNREACHABLE
    (0xC000_0241, 1236),                    // STATUS_CONNECTION_ABORTED
];

pub(crate) fn status_of(win32: u32) -> u32 {
    // Übrige Codes: Einrichtung NTWIN32 (0xC007xxxx), wie das Makro NTSTATUS_FROM_WIN32
    STATUS.iter().find(|p| p.1 == win32).map_or(0xC007_0000 | (win32 & 0xFFFF), |p| p.0)
}

pub(crate) fn win32_of(status: u32) -> u32 {
    match STATUS.iter().find(|p| p.0 == status) {
        Some(p) => p.1,
        // Einrichtung NTWIN32 mit jedem Schweregrad: libuv (Node, Electron) bildet solche Werte
        // selbst als Warnung (0x8007xxxx), das Makro NTSTATUS_FROM_WIN32 als Fehler (0xC007xxxx)
        None if status & 0x3FFF_0000 == 0x0007_0000 => status & 0xFFFF,
        // ERROR_MR_MID_NOT_FOUND: so meldet Windows Werte ohne Entsprechung
        None => 317,
    }
}

/// Winsock-Fehler werden im OVERLAPPED wie unter Windows als NTSTATUS der Netzwerkschicht
/// abgelegt; GetLastError sieht dann den Win32-Code, WSAGetOverlappedResult wieder den WSA-Code.
const WSA: &[(u32, u32)] = &[(10054, 64), (10061, 1225), (10051, 1231), (10065, 1232), (10053, 1236), (10060, ERROR_SEM_TIMEOUT)];

fn wsa_to_win32(c: u32) -> u32 {
    WSA.iter().find(|p| p.0 == c).map_or(c, |p| p.1)
}
pub(super) fn win32_to_wsa(c: u32) -> u32 {
    WSA.iter().find(|p| p.1 == c).map_or(c, |p| p.0)
}

pub(super) extern "win64" fn RtlNtStatusToDosError(status: u32) -> u32 {
    win32_of(status)
}
/// Ohne den Status im TEB zu hinterlegen; das tut die Fassung darüber auch nicht
extern "win64" fn RtlNtStatusToDosErrorNoTeb(status: u32) -> u32 {
    win32_of(status)
}

// ---- OVERLAPPED -------------------------------------------------------------------------------

/// Felder: Internal, InternalHigh (Zeigergröße), Offset, OffsetHigh, hEvent
fn ov_status(ov: usize) -> &'static AtomicU32 {
    // SAFETY: OVERLAPPED muss laut Vertrag bis zum Abschluss gültig bleiben; das Feld ist
    // mindestens 4-Byte-ausgerichtet und wird nur atomar angefasst.
    unsafe { &*(ov as *const AtomicU32) }
}
pub(super) unsafe fn ov_offset(ov: usize) -> u64 {
    ((ov + 2 * wow::ptr_size()) as *const u64).read_unaligned()
}
unsafe fn ov_event(ov: usize) -> usize {
    wow::get_ptr((ov + 2 * wow::ptr_size() + 8) as *const u8)
}
unsafe fn ov_bytes(ov: usize) -> usize {
    wow::get_ptr((ov + wow::ptr_size()) as *const u8)
}

// ---- Zustand ----------------------------------------------------------------------------------

/// Puffer des Programms: Adresse und Länge
type Buf = (usize, usize);

pub(super) enum Kind {
    Read,
    Write,
    /// recvmsg; Zeiger auf Absenderadresse, deren Länge und die Flags (jeweils auch 0)
    Recv {
        from: usize,
        fromlen: usize,
        flags_out: usize,
        flags: i32,
    },
    /// sendmsg, bei Datagrammen mit Ziel
    Send {
        to: Option<(libc::sockaddr_storage, libc::socklen_t)>,
        flags: i32,
    },
    /// ConnectEx: Verbindungsaufbau läuft; danach werden die Puffer gesendet
    Connect {
        nonblocking: bool,
    },
    /// AcceptEx: Deskriptor des Ziel-Sockets und Adressbereich im Ausgabepuffer
    Accept {
        target: i32,
        nonblocking: bool,
        out: usize,
        data: usize,
        local: usize,
        remote: usize,
    },
    /// ConnectNamedPipe
    PipeConnect,
    /// TransmitFile: `bufs` sind Kopf und Schluss, dazwischen `len` Bytes der Datei ab `at`
    Transmit {
        file: std::fs::File,
        at: u64,
        len: usize,
    },
    /// ReadDirectoryChangesW; der Zustand steht in `State::watches`
    Watch,
    /// IOCTL_AFD_POLL: Ereignisse eines Sockets, Ausgabestruktur, Ablaufzeit
    AfdPoll {
        sock: usize,
        events: u32,
        out: usize,
        until: Option<Instant>,
    },
}

struct Op {
    id: u64,
    handle: usize,
    fd: i32,
    kind: Kind,
    bufs: Vec<Buf>,
    done: usize,
    ov: usize,
    /// Event, das beim Abschluss gesetzt wird
    event: usize,
    /// Wert für lpOverlapped im Paket an den Completion Port (0 = kein Paket)
    context: usize,
    /// Abschlussroutine
    routine: usize,
    winsock: bool,
    tid: u32,
}

impl Op {
    fn reading(&self) -> bool {
        matches!(self.kind, Kind::Read | Kind::Recv { .. } | Kind::Accept { .. } | Kind::PipeConnect | Kind::Watch)
    }
}

#[derive(Clone, PartialEq, Debug)]
enum PipeState {
    /// Serverinstanz ohne Client: das Handle hält ein Duplikat des lauschenden Sockets
    Listening,
    Connected,
}

#[derive(Clone)]
struct Pipe {
    /// Name nur bei Serverinstanzen
    server: Option<String>,
    state: PipeState,
    /// PIPE_TYPE_MESSAGE
    message: bool,
    /// PIPE_READMODE_MESSAGE
    read_message: bool,
    nowait: bool,
    /// Rest einer Nachricht, die nicht in den Puffer passte
    rest: Vec<u8>,
}

#[derive(Clone, Default)]
struct Info {
    overlapped: bool,
    /// Completion Port und Schlüssel
    port: Option<(usize, usize)>,
    /// FILE_SKIP_COMPLETION_PORT_ON_SUCCESS
    skip: bool,
    pipe: Option<Pipe>,
}

struct Listener {
    fd: i32,
    path: PathBuf,
    /// Sperrdatei: zeigt anderen Prozessen, dass der Name vergeben ist. None: Die Instanz kam von
    /// einem anderen Prozess.
    _lock: Option<std::fs::File>,
    /// Eine Instanz ging an einen anderen Prozess oder kam von dort: Der Socket muss bleiben, auch
    /// wenn dieser Prozess seine letzte Instanz schließt
    shared: bool,
    instances: u32,
    max: u32,
    message: bool,
}

struct Packet {
    key: usize,
    ov: usize,
    status: u32,
    bytes: usize,
}

#[derive(Default)]
struct State {
    info: HashMap<usize, Info>,
    ops: Vec<Op>,
    listeners: HashMap<String, Listener>,
    ports: HashMap<usize, VecDeque<Packet>>,
    watches: HashMap<usize, super::dirwatch::Changes>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Vorgang abgeschlossen oder Paket eingetroffen
static DONE: Condvar = Condvar::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn state() -> MutexGuard<'static, Option<State>> {
    let mut g = STATE.lock().unwrap();
    g.get_or_insert_with(State::default);
    g
}

/// Handle als „mit FILE_FLAG_OVERLAPPED geöffnet“ vermerken
pub(super) fn mark_overlapped(h: usize) {
    state().as_mut().unwrap().info.entry(h).or_default().overlapped = true;
}

/// Ist das Handle eine benannte Pipe? Dann übernimmt dieses Modul auch gewöhnliche E/A.
pub(super) fn is_pipe(h: usize) -> bool {
    state().as_ref().unwrap().info.get(&h).is_some_and(|i| i.pipe.is_some())
}

/// Eigenschaften auf ein mit DuplicateHandle erzeugtes Handle übertragen
pub(super) fn duplicated(from: usize, to: usize) {
    let mut g = state();
    let s = g.as_mut().unwrap();
    if let Some(i) = s.info.get(&from).cloned() {
        if let Some(l) = i.pipe.as_ref().and_then(|p| p.server.as_ref()).and_then(|n| s.listeners.get_mut(n)) {
            l.instances += 1;
        }
        s.info.insert(to, i);
    }
}

/// Eigenschaften für einen anderen Prozess (xproc.rs). Ein Completion Port bleibt hier.
pub(super) fn export(h: usize) -> serde_json::Value {
    settle_handle(h);
    let mut g = state();
    let s = g.as_mut().unwrap();
    let Some(i) = s.info.get(&h) else { return serde_json::Value::Null };
    if let Some((p, n)) = i.pipe.as_ref().filter(|p| p.state == PipeState::Listening).and_then(|p| Some((p, p.server.clone()?))) {
        // Noch niemand verbunden: Das Kind nimmt an seiner Stelle an (so übergibt Chromium seinem
        // Absturzmelder die Pipe)
        let Some(l) = s.listeners.get_mut(&n) else { return serde_json::Value::Null };
        l.shared = true;
        let server = serde_json::json!({"name": n, "max": l.max});
        let pipe = serde_json::json!({"message": p.message, "read_message": p.read_message, "nowait": p.nowait, "server": server});
        return serde_json::json!({"overlapped": i.overlapped, "pipe": pipe});
    }
    let pipe = i
        .pipe
        .as_ref()
        .filter(|p| p.state == PipeState::Connected)
        .map(|p| serde_json::json!({"message": p.message, "read_message": p.read_message, "nowait": p.nowait, "rest": p.rest}));
    serde_json::json!({"overlapped": i.overlapped, "pipe": pipe})
}

/// Gegenstück zu `export`. Ein verbundenes Ende gehört hier zu keiner eigenen Serverinstanz.
pub(super) fn import(h: usize, v: &serde_json::Value) {
    if v.is_null() {
        return;
    }
    let server = v["pipe"]["server"]["name"].as_str().map(str::to_string);
    let mut g = state();
    let s = g.as_mut().unwrap();
    if let (Some(n), Some(Object::Fd { fd, .. })) = (&server, handles::get(h)) {
        if !s.listeners.contains_key(n) {
            let Some(path) = socket_path(n) else { return };
            // SAFETY: Duplikat des geerbten lauschenden Sockets
            let fd = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
            let max = v["pipe"]["server"]["max"].as_u64().unwrap_or(1) as u32;
            let message = v["pipe"]["message"] == true;
            s.listeners.insert(n.clone(), Listener { fd, path, _lock: None, shared: true, instances: 0, max, message });
        }
        s.listeners.get_mut(n).unwrap().instances += 1;
    }
    let pipe = v["pipe"].as_object().map(|p| Pipe {
        state: if server.is_some() { PipeState::Listening } else { PipeState::Connected },
        server,
        message: p["message"] == true,
        read_message: p["read_message"] == true,
        nowait: p["nowait"] == true,
        rest: v["pipe"]["rest"].as_array().map(|a| a.iter().filter_map(|b| b.as_u64().map(|b| b as u8)).collect()).unwrap_or_default(),
    });
    s.info.insert(h, Info { overlapped: v["overlapped"] == true, pipe, ..Info::default() });
}

/// Dateiname einer Serverinstanz, wie ihn GetFileInformationByHandleEx liefert: `\\Name`
pub(super) fn pipe_file_name(h: usize) -> Option<String> {
    let name = state().as_ref().unwrap().info.get(&h)?.pipe.as_ref()?.server.clone()?;
    Some(format!("\\{name}"))
}

/// CloseHandle: offene Vorgänge abbrechen, Pipe-Instanz freigeben (Deskriptor ist noch offen)
pub(super) fn forget(h: usize) {
    let mut g = state();
    let s = g.as_mut().unwrap();
    if !s.info.contains_key(&h) && s.ops.is_empty() && !s.watches.contains_key(&h) {
        return;
    }
    cancel(s, |o| o.handle == h);
    s.watches.remove(&h);
    // Wer auf Ereignisse dieses Sockets wartet, erfährt vom Schließen
    while let Some(i) = s.ops.iter().position(|o| matches!(o.kind, Kind::AfdPoll { sock, .. } if sock == h)) {
        let op = s.ops.remove(i);
        if let Kind::AfdPoll { out, .. } = op.kind {
            // SAFETY: Ausgabestruktur des offenen Vorgangs
            unsafe { afd_result(out, 1, AFD_LOCAL_CLOSE) };
        }
        complete(s, &op, 0, 32, true);
    }
    if let Some(n) = s.info.remove(&h).and_then(|i| i.pipe).and_then(|p| p.server) {
        if let Some(l) = s.listeners.get_mut(&n) {
            l.instances -= 1;
            if l.instances == 0 {
                let l = s.listeners.remove(&n).unwrap();
                if !l.shared {
                    let _ = std::fs::remove_file(&l.path);
                }
                // SAFETY: eigener Deskriptor
                unsafe { libc::close(l.fd) };
            }
        }
    }
    drop(g);
    wake();
}

/// Offene Vorgänge abbrechen; liefert ihre Anzahl
fn cancel(s: &mut State, which: impl Fn(&Op) -> bool) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < s.ops.len() {
        if which(&s.ops[i]) {
            let op = s.ops.remove(i);
            if let Kind::Connect { nonblocking } = op.kind {
                set_blocking(op.fd, !nonblocking);
            }
            complete(s, &op, ERROR_OPERATION_ABORTED, op.done, true);
            n += 1;
        } else {
            i += 1;
        }
    }
    n
}

fn set_blocking(fd: i32, on: bool) {
    // SAFETY: fcntl auf einem Deskriptor des Programms
    unsafe {
        let fl = libc::fcntl(fd, libc::F_GETFL);
        if fl >= 0 {
            libc::fcntl(fd, libc::F_SETFL, if on { fl & !libc::O_NONBLOCK } else { fl | libc::O_NONBLOCK });
        }
    }
}

/// Ergebnis melden. `packet`: Completion Port bzw. Abschlussroutine bedienen
fn complete(s: &mut State, op: &Op, code: u32, bytes: usize, packet: bool) {
    let code = if op.winsock { wsa_to_win32(code) } else { code };
    if op.ov == 0 {
        return;
    }
    // SAFETY: OVERLAPPED des Programms, gültig bis zum Abschluss (Vertrag der Funktionen)
    unsafe { wow::put_ptr((op.ov + wow::ptr_size()) as *mut u8, bytes) };
    let status = status_of(code);
    if packet && op.routine != 0 {
        ov_status(op.ov).store(status, Ordering::Release);
        super::sync::queue_apc(op.tid, op.routine, vec![code as usize, bytes, op.ov, 0][..if op.winsock { 4 } else { 3 }].to_vec());
    } else {
        let port = s.info.get(&op.handle).and_then(|i| i.port).filter(|_| packet && op.context != 0);
        if let Some((p, key)) = port {
            if let Some(q) = s.ports.get_mut(&p) {
                q.push_back(Packet { key, ov: op.context, status, bytes });
            }
        }
        ov_status(op.ov).store(status, Ordering::Release);
        if op.routine == 0 && op.event != 0 {
            super::sync::set_event(op.event, true);
        }
    }
    DONE.notify_all();
}

// ---- Ausführen --------------------------------------------------------------------------------

/// Ergebnis eines Versuchs ohne Warten: `None` = noch nicht so weit
type Tried = Option<(u32, usize)>;

fn iov(bufs: &[Buf], skip: usize) -> Vec<libc::iovec> {
    let mut left = skip;
    let mut v = Vec::with_capacity(bufs.len());
    for &(p, n) in bufs {
        let s = left.min(n);
        left -= s;
        if n > s {
            v.push(libc::iovec { iov_base: (p + s) as *mut _, iov_len: n - s });
        }
    }
    v
}

/// poll, das nach einem Signal (SuspendThread) mit der restlichen Zeit weiterwartet
pub(super) fn poll(fds: &mut [libc::pollfd], ms: i32) -> i32 {
    let until = Instant::now() + Duration::from_millis(ms.max(0) as u64);
    let mut left = ms;
    loop {
        // SAFETY: gültiges Feld samt Länge
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, left) };
        if n >= 0 || errno() != libc::EINTR {
            return n;
        }
        if ms > 0 {
            left = until.saturating_duration_since(Instant::now()).as_millis() as i32;
        }
    }
}

fn revents(fd: i32, events: i16, ms: i32) -> i16 {
    let mut p = libc::pollfd { fd, events, revents: 0 };
    if poll(std::slice::from_mut(&mut p), ms) <= 0 {
        return 0;
    }
    p.revents
}

fn mode_of(fd: i32) -> libc::mode_t {
    // SAFETY: fstat füllt eine Struktur auf dem Stapel
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(fd, &mut st) == 0 {
            st.st_mode & libc::S_IFMT
        } else {
            0
        }
    }
}

/// Unix-Sockets sind die Enden benannter Pipes (auch geerbte Standard-Handles)
pub(super) fn is_unix_socket(fd: i32) -> bool {
    let mut d = 0i32;
    let mut l = 4 as libc::socklen_t;
    // SAFETY: int-Ausgabe auf dem Stapel
    unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_DOMAIN, &mut d as *mut i32 as *mut _, &mut l) == 0 && d == libc::AF_UNIX }
}

/// Wartende Verbindung einer Pipe-Instanz annehmen. `Ok(true)`: jetzt (oder schon) verbunden
fn settle(s: &mut State, h: usize, fd: i32) -> bool {
    let Some(p) = s.info.get_mut(&h).and_then(|i| i.pipe.as_mut()) else { return true };
    if p.state == PipeState::Connected {
        return true;
    }
    let Some(l) = p.server.as_ref().and_then(|n| s.listeners.get(n)) else { return false };
    // SAFETY: eigener lauschender Socket (nicht blockierend); dup3 ersetzt den Platzhalter
    unsafe {
        let c = libc::accept4(l.fd, std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_CLOEXEC);
        if c < 0 {
            return false;
        }
        libc::dup3(c, fd, libc::O_CLOEXEC);
        libc::close(c);
    }
    p.state = PipeState::Connected;
    true
}

/// Vor der Weitergabe an ein Kind: eine schon wartende Verbindung annehmen
pub(super) fn settle_handle(h: usize) {
    if let Some(Object::Fd { fd, .. }) = handles::get(h) {
        settle(state().as_mut().unwrap(), h, fd);
    }
}

fn try_op(s: &mut State, op: &mut Op) -> Tried {
    // SAFETY: Puffer und Ausgabezeiger des Programms bleiben bis zum Abschluss gültig (Vertrag
    // der überlappten Funktionen); alle Aufrufe arbeiten ohne Warten.
    unsafe {
        match &op.kind {
            Kind::Read => try_read(s, op),
            Kind::Write => try_write(s, op),
            &Kind::Recv { from, fromlen, flags_out, flags } => {
                let want: usize = op.bufs.iter().map(|b| b.1).sum();
                let mut ty = 0i32;
                let mut l = 4 as libc::socklen_t;
                libc::getsockopt(op.fd, libc::SOL_SOCKET, libc::SO_TYPE, &mut ty as *mut i32 as *mut _, &mut l);
                if want == 0 && ty == libc::SOCK_STREAM {
                    // Lesen von 0 Bytes meldet nur, dass Daten (oder das Ende) da sind
                    return (revents(op.fd, libc::POLLIN, 0) != 0).then_some((0, 0));
                }
                let mut st: libc::sockaddr_storage = std::mem::zeroed();
                let mut v = iov(&op.bufs, 0);
                let mut mh: libc::msghdr = std::mem::zeroed();
                mh.msg_iov = v.as_mut_ptr();
                mh.msg_iovlen = v.len() as _;
                mh.msg_name = &mut st as *mut _ as *mut _;
                mh.msg_namelen = std::mem::size_of_val(&st) as u32;
                let n = libc::recvmsg(op.fd, &mut mh, flags | libc::MSG_DONTWAIT);
                if n < 0 {
                    return match errno() {
                        libc::EAGAIN | libc::EINTR => None,
                        e => Some((super::ws2_32::wsa_code(e), 0)),
                    };
                }
                if from != 0 && fromlen != 0 && !super::ws2_32::sa_out(&st, mh.msg_namelen, from as *mut u8, fromlen as *mut i32) {
                    return Some((10014, n as usize)); // WSAEFAULT
                }
                if flags_out != 0 {
                    (flags_out as *mut u32).write_unaligned(0);
                }
                let cut = mh.msg_flags & libc::MSG_TRUNC != 0;
                Some((if cut { 10040 } else { 0 }, n as usize)) // WSAEMSGSIZE
            }
            Kind::Send { to, flags } => {
                let total: usize = op.bufs.iter().map(|b| b.1).sum();
                loop {
                    let mut v = iov(&op.bufs, op.done);
                    let mut mh: libc::msghdr = std::mem::zeroed();
                    mh.msg_iov = v.as_mut_ptr();
                    mh.msg_iovlen = v.len() as _;
                    if let Some((st, l)) = to {
                        mh.msg_name = st as *const _ as *mut _;
                        mh.msg_namelen = *l;
                    }
                    let n = libc::sendmsg(op.fd, &mh, flags | libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL);
                    if n < 0 {
                        return match errno() {
                            libc::EAGAIN => None,
                            libc::EINTR => continue,
                            e => Some((super::ws2_32::wsa_code(e), op.done)),
                        };
                    }
                    op.done += n as usize;
                    if op.done >= total || n == 0 {
                        return Some((0, op.done));
                    }
                }
            }
            &Kind::Connect { nonblocking } => {
                if revents(op.fd, libc::POLLOUT, 0) == 0 {
                    return None;
                }
                let mut e = 0i32;
                let mut l = 4 as libc::socklen_t;
                libc::getsockopt(op.fd, libc::SOL_SOCKET, libc::SO_ERROR, &mut e as *mut i32 as *mut _, &mut l);
                set_blocking(op.fd, !nonblocking);
                if e != 0 {
                    return Some((super::ws2_32::wsa_code(e), 0));
                }
                super::ws2_32::connected(op.handle);
                if op.bufs.iter().all(|b| b.1 == 0) {
                    return Some((0, 0));
                }
                op.kind = Kind::Send { to: None, flags: 0 };
                try_op(s, op)
            }
            &Kind::Accept { target, nonblocking, out, data, local, remote } => {
                // Verbindungen, die vor der Annahme abbrechen, überspringen; warten übernimmt poll
                if revents(op.fd, libc::POLLIN, 0) == 0 {
                    return None;
                }
                let c = libc::accept4(op.fd, std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_CLOEXEC);
                if c < 0 {
                    return match errno() {
                        libc::EAGAIN | libc::EINTR | libc::ECONNABORTED => None,
                        e => Some((super::ws2_32::wsa_code(e), 0)),
                    };
                }
                libc::dup3(c, target, libc::O_CLOEXEC);
                libc::close(c);
                set_blocking(target, !nonblocking);
                super::ws2_32::put_accept_addresses(target, out + data, local, remote);
                if data == 0 {
                    return Some((0, 0));
                }
                // dwReceiveDataLength ≠ 0: erst mit den ersten Daten abschließen
                op.fd = target;
                op.bufs = vec![(out, data)];
                op.kind = Kind::Recv { from: 0, fromlen: 0, flags_out: 0, flags: 0 };
                try_op(s, op)
            }
            Kind::PipeConnect => settle(s, op.handle, op.fd).then_some((0, 0)),
            Kind::Transmit { file, at, len } => {
                use std::os::unix::fs::FileExt;
                let (head, tail) = (op.bufs[0], op.bufs[1]);
                let mut chunk = Vec::new();
                loop {
                    let d = op.done;
                    let (p, n) = if d < head.1 {
                        (head.0 + d, head.1 - d)
                    } else if d < head.1 + len {
                        let off = d - head.1;
                        chunk.resize((len - off).min(64 * 1024), 0);
                        match file.read_at(&mut chunk, at + off as u64) {
                            Ok(0) => return Some((ERROR_HANDLE_EOF, d)), // Datei inzwischen kürzer
                            Ok(n) => (chunk.as_ptr() as usize, n),
                            Err(e) => return Some((errno_to_win(e.raw_os_error().unwrap_or(libc::EIO), None), d)),
                        }
                    } else {
                        let off = d - head.1 - len;
                        if off >= tail.1 {
                            return Some((0, d));
                        }
                        (tail.0 + off, tail.1 - off)
                    };
                    let n = libc::send(op.fd, p as *const _, n, libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL);
                    if n < 0 {
                        return match errno() {
                            libc::EAGAIN => None,
                            libc::EINTR => continue,
                            e => Some((super::ws2_32::wsa_code(e), d)),
                        };
                    }
                    op.done += n as usize;
                }
            }
            Kind::Watch => {
                let (buf, len) = op.bufs[0];
                match s.watches.get_mut(&op.handle) {
                    Some(w) => w.take(buf, len).map(|n| (0, n)),
                    None => Some((ERROR_OPERATION_ABORTED, 0)),
                }
            }
            &Kind::AfdPoll { events, out, until, .. } => try_afd_poll(op.fd, events, out, until),
        }
    }
}

// Ereignisse von IOCTL_AFD_POLL
const AFD_RECEIVE: u32 = 1;
const AFD_RECEIVE_EXPEDITED: u32 = 2;
const AFD_SEND: u32 = 4;
const AFD_DISCONNECT: u32 = 8;
const AFD_ABORT: u32 = 0x10;
const AFD_LOCAL_CLOSE: u32 = 0x20;
const AFD_ACCEPT: u32 = 0x80;
const AFD_CONNECT_FAIL: u32 = 0x100;

fn afd_wanted(events: u32) -> i16 {
    let mut e = 0;
    if events & (AFD_RECEIVE | AFD_ACCEPT) != 0 {
        e |= libc::POLLIN;
    }
    if events & AFD_DISCONNECT != 0 {
        e |= libc::POLLRDHUP;
    }
    if events & AFD_RECEIVE_EXPEDITED != 0 {
        e |= libc::POLLPRI;
    }
    if events & AFD_SEND != 0 {
        e |= libc::POLLOUT;
    }
    e
}

/// Ausgabe: Anzahl der Einträge bei 8, Ereignisse und Status hinter dem Handle bei 16
unsafe fn afd_result(out: usize, count: u32, events: u32) {
    ((out + 8) as *mut u32).write_unaligned(count);
    ((out + 16 + wow::ptr_size()) as *mut u32).write_unaligned(events);
    ((out + 20 + wow::ptr_size()) as *mut u32).write_unaligned(0);
}

unsafe fn try_afd_poll(fd: i32, events: u32, out: usize, until: Option<Instant>) -> Tried {
    let r = revents(fd, afd_wanted(events), 0);
    let mut got = 0;
    if r & libc::POLLIN != 0 {
        got |= AFD_RECEIVE | AFD_ACCEPT;
    }
    if r & libc::POLLPRI != 0 {
        got |= AFD_RECEIVE_EXPEDITED;
    }
    if r & libc::POLLOUT != 0 && r & libc::POLLERR == 0 {
        got |= AFD_SEND;
    }
    if r & (libc::POLLRDHUP | libc::POLLHUP) != 0 {
        got |= AFD_DISCONNECT;
    }
    if r & libc::POLLERR != 0 {
        got |= AFD_ABORT | AFD_CONNECT_FAIL;
    }
    // Abbruch und lokales Schließen meldet das Gerät immer
    got &= events | AFD_ABORT | AFD_LOCAL_CLOSE;
    let size = 16 + 2 * wow::ptr_size().max(8);
    if got != 0 {
        afd_result(out, 1, got);
        return Some((0, size));
    }
    if until.is_some_and(|u| Instant::now() >= u) {
        afd_result(out, 0, 0);
        return Some((WAIT_TIMEOUT, size)); // STATUS_TIMEOUT
    }
    None
}

unsafe fn try_read(s: &mut State, op: &mut Op) -> Tried {
    let (buf, len) = op.bufs[0];
    let mode = mode_of(op.fd);
    if mode == libc::S_IFREG || mode == libc::S_IFBLK {
        let off = ov_offset(op.ov);
        let n = libc::pread(op.fd, buf as *mut _, len, off as i64);
        if n < 0 {
            return Some((errno_to_win(errno(), None), 0));
        }
        if !overlapped(s, op.handle) {
            // Synchron geöffnete Datei: die Dateiposition rückt mit
            libc::lseek(op.fd, off as i64 + n as i64, libc::SEEK_SET);
        }
        return Some((if n == 0 && len > 0 { ERROR_HANDLE_EOF } else { 0 }, n as usize));
    }
    if !settle(s, op.handle, op.fd) {
        return Some((ERROR_PIPE_LISTENING, 0));
    }
    let pipe = s.info.get_mut(&op.handle).and_then(|i| i.pipe.as_mut());
    if let Some(p) = pipe {
        if p.message {
            return try_read_message(p, op.fd, buf, len);
        }
    }
    if mode == libc::S_IFSOCK {
        let mut probe = 0u8;
        let (b, l, f) = if len == 0 { (&mut probe as *mut u8 as usize, 1, libc::MSG_PEEK) } else { (buf, len, 0) };
        let n = libc::recv(op.fd, b as *mut _, l, f | libc::MSG_DONTWAIT);
        return match n {
            // Ende bei einer Pipe ist ein Fehler, bei einer Netzverbindung nur „0 Bytes“
            0 => Some((if is_unix_socket(op.fd) { ERROR_BROKEN_PIPE } else { 0 }, 0)),
            n if n > 0 => Some((0, if len == 0 { 0 } else { n as usize })),
            _ => match errno() {
                libc::EAGAIN | libc::EINTR => None,
                libc::ECONNRESET => Some((ERROR_BROKEN_PIPE, 0)),
                e => Some((errno_to_win(e, None), 0)),
            },
        };
    }
    let r = revents(op.fd, libc::POLLIN, 0);
    if r == 0 {
        return None;
    }
    if len == 0 {
        return Some((if r & libc::POLLIN == 0 { ERROR_BROKEN_PIPE } else { 0 }, 0));
    }
    let n = libc::read(op.fd, buf as *mut _, len);
    match n {
        0 if mode == libc::S_IFIFO => Some((ERROR_BROKEN_PIPE, 0)),
        n if n >= 0 => Some((0, n as usize)),
        _ if matches!(errno(), libc::EAGAIN | libc::EINTR) => None,
        _ => Some((errno_to_win(errno(), None), 0)),
    }
}

/// Nachrichten-Pipe: Passt eine Nachricht nicht, liefert ReadFile den Anfang und
/// ERROR_MORE_DATA; der Rest folgt beim nächsten Lesen.
unsafe fn try_read_message(p: &mut Pipe, fd: i32, buf: usize, len: usize) -> Tried {
    if p.rest.is_empty() {
        let n = libc::recv(fd, std::ptr::null_mut(), 0, libc::MSG_PEEK | libc::MSG_TRUNC | libc::MSG_DONTWAIT);
        if n < 0 {
            return match errno() {
                libc::EAGAIN | libc::EINTR => None,
                libc::ECONNRESET => Some((ERROR_BROKEN_PIPE, 0)),
                e => Some((errno_to_win(e, None), 0)),
            };
        }
        // 0: Gegenseite zu (leere Nachrichten verschickt try_write nicht)
        if n == 0 {
            return Some((ERROR_BROKEN_PIPE, 0));
        }
        let mut m = vec![0u8; n as usize];
        libc::recv(fd, m.as_mut_ptr() as *mut _, m.len(), libc::MSG_DONTWAIT);
        p.rest = m;
    }
    let n = len.min(p.rest.len());
    std::ptr::copy_nonoverlapping(p.rest.as_ptr(), buf as *mut u8, n);
    p.rest.drain(..n);
    Some((if p.rest.is_empty() || !p.read_message { 0 } else { ERROR_MORE_DATA }, n))
}

unsafe fn try_write(s: &mut State, op: &mut Op) -> Tried {
    let (buf, len) = op.bufs[0];
    let mode = mode_of(op.fd);
    if mode == libc::S_IFREG || mode == libc::S_IFBLK {
        let mut off = ov_offset(op.ov);
        if off == u64::MAX {
            off = libc::lseek(op.fd, 0, libc::SEEK_END).max(0) as u64; // beide Felder 0xFFFFFFFF: anhängen
        }
        while op.done < len {
            let n = libc::pwrite(op.fd, (buf + op.done) as *const _, len - op.done, (off + op.done as u64) as i64);
            if n < 0 && errno() == libc::EINTR {
                continue;
            }
            if n < 0 {
                return Some((errno_to_win(errno(), None), op.done));
            }
            op.done += n as usize;
        }
        if !overlapped(s, op.handle) {
            libc::lseek(op.fd, (off + len as u64) as i64, libc::SEEK_SET);
        }
        return Some((0, op.done));
    }
    if !settle(s, op.handle, op.fd) {
        return Some((ERROR_PIPE_LISTENING, 0));
    }
    while op.done < len {
        let n = if mode == libc::S_IFSOCK {
            libc::send(op.fd, (buf + op.done) as *const _, len - op.done, libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL)
        } else {
            // Ist eine FIFO beschreibbar, passen mindestens PIPE_BUF Bytes ohne Warten hinein
            if revents(op.fd, libc::POLLOUT, 0) == 0 {
                return None;
            }
            libc::write(op.fd, (buf + op.done) as *const _, (len - op.done).min(libc::PIPE_BUF))
        };
        if n < 0 {
            return match errno() {
                libc::EAGAIN => None,
                libc::EINTR => continue,
                libc::EPIPE | libc::ECONNRESET => Some((ERROR_NO_DATA, op.done)),
                e => Some((errno_to_win(e, None), op.done)),
            };
        }
        op.done += n as usize;
    }
    Some((0, op.done))
}

fn overlapped(s: &State, h: usize) -> bool {
    s.info.get(&h).is_some_and(|i| i.overlapped)
}

// ---- Thread für offene Vorgänge ---------------------------------------------------------------

static WAKE: OnceLock<i32> = OnceLock::new();

fn wake() {
    let Some(&fd) = WAKE.get() else { return };
    let one = 1u64;
    // SAFETY: 8 Bytes in das eigene eventfd
    unsafe { libc::write(fd, &one as *const u64 as *const _, 8) };
}

fn start_worker() {
    WAKE.get_or_init(|| {
        // SAFETY: neues eventfd
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        std::thread::Builder::new().name("nocta-aio".into()).spawn(move || worker(fd)).expect("nocta-pe: Thread für überlappte E/A");
        fd
    });
    wake();
}

/// Vorgänge, die an der Reihe sind: je Handle und Richtung nur der älteste
fn heads(s: &State) -> Vec<(u64, i32, i16)> {
    let mut seen: Vec<(usize, bool)> = Vec::new();
    let mut v = Vec::new();
    for o in &s.ops {
        if let Kind::AfdPoll { events, .. } = o.kind {
            v.push((o.id, o.fd, afd_wanted(events)));
            continue;
        }
        let k = (o.handle, o.reading());
        if !seen.contains(&k) {
            seen.push(k);
            v.push((o.id, o.fd, if k.1 { libc::POLLIN } else { libc::POLLOUT }));
        }
    }
    v
}

fn deadline(o: &Op) -> Option<Instant> {
    match o.kind {
        Kind::AfdPoll { until, .. } => until,
        _ => None,
    }
}

fn worker(wake_fd: i32) {
    loop {
        let (list, next) = {
            let g = state();
            let s = g.as_ref().unwrap();
            // Bis zum nächsten Ablauf eines AfdPoll-Vorgangs, aufgerundet
            let next = s.ops.iter().filter_map(deadline).min();
            let ms = next.map_or(-1, |t| t.saturating_duration_since(Instant::now()).as_millis().min(i32::MAX as u128 - 1) as i32 + 1);
            (heads(s), ms)
        };
        let mut pfd = vec![libc::pollfd { fd: wake_fd, events: libc::POLLIN, revents: 0 }];
        pfd.extend(list.iter().map(|&(_, fd, events)| libc::pollfd { fd, events, revents: 0 }));
        // SAFETY: gültiges pollfd-Feld
        if unsafe { libc::poll(pfd.as_mut_ptr(), pfd.len() as libc::nfds_t, next) } < 0 {
            continue;
        }
        let now = Instant::now();
        if pfd[0].revents != 0 {
            let mut v = 0u64;
            // SAFETY: eventfd leeren
            unsafe { libc::read(wake_fd, &mut v as *mut u64 as *mut _, 8) };
        }
        let mut g = state();
        let s = g.as_mut().unwrap();
        for (i, &(id, ..)) in list.iter().enumerate() {
            let Some(at) = s.ops.iter().position(|o| o.id == id) else { continue };
            if pfd[i + 1].revents == 0 && deadline(&s.ops[at]).is_none_or(|t| t > now) {
                continue;
            }
            let mut op = s.ops.remove(at);
            match try_op(s, &mut op) {
                Some((code, bytes)) => complete(s, &op, code, bytes, true),
                None => s.ops.insert(at, op),
            }
        }
    }
}

/// Vorgang starten. Rückgabe: Win32- bzw. WSA-Fehlercode, 0 = sofort fertig,
/// ERROR_IO_PENDING = läuft.
pub(super) fn submit(h: usize, fd: i32, kind: Kind, bufs: Vec<Buf>, ov: usize, routine: usize, winsock: bool) -> (u32, usize) {
    // SAFETY: OVERLAPPED vom Programm
    let ev = unsafe { ov_event(ov) };
    // Niedrigstes Bit von hEvent: kein Paket an den Port (siehe GetQueuedCompletionStatus)
    let (event, context) = (ev & !1, if ev & 1 == 0 { ov } else { 0 });
    let tid = super::sync::tid();
    start(Op { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), handle: h, fd, kind, bufs, done: 0, ov, event, context, routine, winsock, tid })
}

/// ReadDirectoryChangesW: Beobachtung des Handles beim ersten Aufruf anlegen, dann lesen
pub(super) fn watch(
    h: usize,
    make: impl FnOnce() -> Option<super::dirwatch::Changes>,
    buf: Buf,
    ov: usize,
    routine: usize,
) -> (u32, usize) {
    let fd = {
        let mut g = state();
        let w = &mut g.as_mut().unwrap().watches;
        if let Some(c) = w.get(&h) {
            c.fd
        } else {
            let Some(c) = make() else { return (ERROR_INVALID_PARAMETER, 0) };
            let fd = c.fd;
            w.insert(h, c);
            fd
        }
    };
    if ov == 0 {
        return blocking(h, fd, Kind::Watch, buf);
    }
    submit(h, fd, Kind::Watch, vec![buf], ov, routine, false)
}

/// IOCTL_AFD_POLL (ntfile.rs): `block` ist der IO_STATUS_BLOCK, `context` geht an den Port.
/// Rückgabe NTSTATUS
#[allow(clippy::too_many_arguments)]
pub(super) fn submit_poll(
    h: usize,
    sock: usize,
    fd: i32,
    events: u32,
    timeout: i64,
    out: usize,
    block: usize,
    event: usize,
    context: usize,
) -> u32 {
    // Negativ = relativ in 100 ns; große positive Werte (absolute Zeit) heißen „unbegrenzt“
    let until = (timeout <= 0).then(|| Instant::now() + Duration::from_nanos(timeout.unsigned_abs().saturating_mul(100).min(1 << 60)));
    let kind = Kind::AfdPoll { sock, events, out, until };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let tid = super::sync::tid();
    let op = Op { id, handle: h, fd, kind, bufs: Vec::new(), done: 0, ov: block, event, context, routine: 0, winsock: false, tid };
    status_of(start(op).0)
}

/// NtCancelIoFileEx: Vorgang anhand seines IO_STATUS_BLOCK abbrechen (0 = alle des Handles)
pub(super) fn cancel_block(h: usize, block: usize) -> bool {
    cancel(state().as_mut().unwrap(), |o| o.handle == h && (block == 0 || o.ov == block)) > 0
}

pub(super) fn is_overlapped(h: usize) -> bool {
    overlapped(state().as_ref().unwrap(), h)
}

fn start(mut op: Op) -> (u32, usize) {
    let (h, ov, routine) = (op.handle, op.ov, op.routine);
    if op.event != 0 && routine == 0 {
        super::sync::set_event(op.event, false);
    }
    let mut g = state();
    let s = g.as_mut().unwrap();
    ov_status(ov).store(STATUS_PENDING, Ordering::Release);
    let poll = matches!(op.kind, Kind::AfdPoll { .. });
    let queued = !poll && s.ops.iter().any(|o| o.handle == h && o.reading() == op.reading());
    match if queued { None } else { try_op(s, &mut op) } {
        Some((code, bytes)) => {
            // Sofortige Fehler meldet Windows nur über den Rückgabewert, ohne Paket
            let skip = s.info.get(&h).is_some_and(|i| i.skip) && routine == 0;
            let warning = code == ERROR_MORE_DATA || code == WAIT_TIMEOUT;
            complete(s, &op, code, bytes, (code == 0 && !skip) || warning);
            (code, bytes)
        }
        None => {
            s.ops.push(op);
            drop(g);
            start_worker();
            (ERROR_IO_PENDING, 0)
        }
    }
}

/// Vorgang ohne Datenübertragung gleich als erfolgreich abschließen
pub(super) fn finished(h: usize, ov: usize) {
    let kind = Kind::PipeConnect; // ohne Bedeutung: der Vorgang wird nicht ausgeführt
                                  // SAFETY: OVERLAPPED vom Programm
    let ev = unsafe { ov_event(ov) };
    let (event, context) = (ev & !1, if ev & 1 == 0 { ov } else { 0 });
    let op = Op { id: 0, handle: h, fd: -1, kind, bufs: Vec::new(), done: 0, ov, event, context, routine: 0, winsock: true, tid: 0 };
    let mut g = state();
    let s = g.as_mut().unwrap();
    let skip = s.info.get(&h).is_some_and(|i| i.skip);
    complete(s, &op, 0, 0, !skip);
}

/// ReadFile/WriteFile für überlappte Aufrufe und benannte Pipes
pub(super) fn read_write(h: usize, write: bool, buf: usize, len: usize, count: *mut u32, ov: usize) -> Bool {
    let Some(Object::Fd { fd, .. }) = handles::get(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    let kind = if write { Kind::Write } else { Kind::Read };
    let (code, n) = if ov != 0 && (overlapped(state().as_ref().unwrap(), h) || matches!(mode_of(fd), libc::S_IFREG | libc::S_IFBLK)) {
        submit(h, fd, kind, vec![(buf, len)], ov, 0, false)
    } else {
        blocking(h, fd, kind, (buf, len))
    };
    if !count.is_null() {
        // SAFETY: Ausgabezeiger vom Programm
        unsafe { count.write_unaligned(n as u32) };
    }
    if ov != 0 && code != ERROR_IO_PENDING && ov_status(ov).load(Ordering::Acquire) == STATUS_PENDING {
        ov_status(ov).store(status_of(code), Ordering::Release);
    }
    if code != 0 {
        teb::set_last_error(code);
        return FALSE;
    }
    TRUE
}

/// Gewöhnliche (blockierende) E/A auf einer Pipe
fn blocking(h: usize, fd: i32, kind: Kind, buf: Buf) -> (u32, usize) {
    let mut op =
        Op { id: 0, handle: h, fd, kind, bufs: vec![buf], done: 0, ov: 0, event: 0, context: 0, routine: 0, winsock: false, tid: 0 };
    let ev = if op.reading() { libc::POLLIN } else { libc::POLLOUT };
    let guard = super::procmore::Blocking::new();
    loop {
        if guard.cancelled() {
            return (ERROR_OPERATION_ABORTED, op.done);
        }
        {
            let mut g = state();
            let s = g.as_mut().unwrap();
            if let Some(r) = try_op(s, &mut op) {
                return r;
            }
            if s.info.get(&h).and_then(|i| i.pipe.as_ref()).is_some_and(|p| p.nowait) {
                return if op.reading() { (ERROR_NO_DATA, 0) } else { (0, op.done) };
            }
        }
        // Ohne Wiederholung bei EINTR (anders als `poll`): das Signal kommt von CancelSynchronousIo.
        // Node beendet so seine Lesevorgänge und wartet darauf (VS Code blieb sonst nach dem Schließen hängen).
        let mut p = libc::pollfd { fd, events: ev, revents: 0 };
        // SAFETY: gültige Struktur auf dem Stapel
        unsafe { libc::poll(&mut p, 1, -1) };
    }
}

// ---- Ergebnis abholen, abbrechen --------------------------------------------------------------

/// Wartet auf den Abschluss; `None` = Zeit abgelaufen. Sonst (Win32-Code, Bytes)
pub(super) fn overlapped_result(ov: usize, ms: u32, alertable: bool) -> Option<(u32, usize)> {
    let end = (ms != INFINITE).then(|| Instant::now() + Duration::from_millis(ms as u64));
    let mut g = state();
    loop {
        let st = ov_status(ov).load(Ordering::Acquire);
        if st != STATUS_PENDING {
            // SAFETY: abgeschlossenes OVERLAPPED des Programms
            return Some((win32_of(st), unsafe { ov_bytes(ov) }));
        }
        let left = end.map_or(Duration::MAX, |e| e.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            return None;
        }
        // Auch von Hand (ohne diesen Thread) gesetzte Ergebnisse bemerken
        let step = Duration::from_millis(if alertable { 5 } else { 100 });
        g = DONE.wait_timeout(g, left.min(step)).unwrap().0;
        if alertable {
            drop(g);
            if super::sync::run_apcs() {
                return None;
            }
            g = state();
        }
    }
}

unsafe fn get_result(ov: usize, bytes: *mut u32, ms: u32, alertable: bool) -> Bool {
    if ov == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let Some((code, n)) = overlapped_result(ov, ms, alertable) else {
        teb::set_last_error(match (ms, alertable) {
            (0, _) => ERROR_IO_INCOMPLETE,
            (_, true) => 0xC0, // WAIT_IO_COMPLETION
            _ => WAIT_TIMEOUT,
        });
        return FALSE;
    };
    let ev = ov_event(ov) & !1;
    if ms != 0 && ev != 0 {
        // Das Warten verbraucht ein Event mit automatischem Zurücksetzen
        let e = teb::last_error();
        super::sync::wait(&[ev], false, 0);
        teb::set_last_error(e);
    }
    if !bytes.is_null() {
        bytes.write_unaligned(n as u32);
    }
    if code != 0 {
        teb::set_last_error(code);
        return FALSE;
    }
    TRUE
}

unsafe extern "win64" fn GetOverlappedResult(_h: usize, ov: usize, bytes: *mut u32, wait: Bool) -> Bool {
    get_result(ov, bytes, if wait != 0 { INFINITE } else { 0 }, false)
}
unsafe extern "win64" fn GetOverlappedResultEx(_h: usize, ov: usize, bytes: *mut u32, ms: u32, alertable: Bool) -> Bool {
    get_result(ov, bytes, ms, alertable != 0)
}

extern "win64" fn CancelIoEx(h: usize, ov: usize) -> Bool {
    if handles::get(h).is_none() {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    let n = cancel(state().as_mut().unwrap(), |o| o.handle == h && (ov == 0 || o.ov == ov));
    if n == 0 {
        teb::set_last_error(ERROR_NOT_FOUND);
        return FALSE;
    }
    TRUE
}
/// CancelIo: nur Vorgänge, die dieser Thread gestartet hat
extern "win64" fn CancelIo(h: usize) -> Bool {
    if handles::get(h).is_none() {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    let me = super::sync::tid();
    cancel(state().as_mut().unwrap(), |o| o.handle == h && o.tid == me);
    TRUE
}

fn file_ex(h: usize, write: bool, buf: usize, len: u32, ov: usize, routine: usize) -> Bool {
    let Some(Object::Fd { fd, .. }) = handles::get(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    if ov == 0 || routine == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let (code, _) = submit(h, fd, if write { Kind::Write } else { Kind::Read }, vec![(buf, len as usize)], ov, routine, false);
    teb::set_last_error(if code == ERROR_IO_PENDING { 0 } else { code });
    (code == 0 || code == ERROR_IO_PENDING) as Bool
}
extern "win64" fn ReadFileEx(h: usize, buf: usize, len: u32, ov: usize, routine: usize) -> Bool {
    file_ex(h, false, buf, len, ov, routine)
}
extern "win64" fn WriteFileEx(h: usize, buf: usize, len: u32, ov: usize, routine: usize) -> Bool {
    file_ex(h, true, buf, len, ov, routine)
}

// ---- Completion Ports -------------------------------------------------------------------------

pub(super) extern "win64" fn CreateIoCompletionPort(file: usize, port: usize, key: usize, _threads: u32) -> usize {
    let none = file == handles::INVALID_HANDLE_VALUE || file as u32 == u32::MAX;
    if none && port != 0 || !none && handles::get(file).is_none() {
        teb::set_last_error(if none { ERROR_INVALID_PARAMETER } else { ERROR_INVALID_HANDLE });
        return 0;
    }
    if port != 0 && !state().as_ref().unwrap().ports.contains_key(&port) {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    let p = if port != 0 { port } else { handles::insert(Object::Port) };
    let mut g = state();
    let s = g.as_mut().unwrap();
    s.ports.entry(p).or_default();
    if !none {
        let i = s.info.entry(file).or_default();
        if i.port.is_some() {
            teb::set_last_error(ERROR_INVALID_PARAMETER); // schon einem Port zugeordnet
            return 0;
        }
        i.port = Some((p, key));
    }
    p
}

/// CloseHandle auf einen Port: Wartende kehren mit ERROR_ABANDONED_WAIT_0 zurück
pub(super) fn forget_port(h: usize) {
    state().as_mut().unwrap().ports.remove(&h);
    DONE.notify_all();
}

/// Paket einreihen (auch für Benachrichtigungen von Job-Objekten)
pub(super) fn post(port: usize, bytes: u32, key: usize, ov: usize) -> bool {
    let mut g = state();
    let Some(q) = g.as_mut().unwrap().ports.get_mut(&port) else { return false };
    q.push_back(Packet { key, ov, status: 0, bytes: bytes as usize });
    DONE.notify_all();
    true
}

extern "win64" fn PostQueuedCompletionStatus(port: usize, bytes: u32, key: usize, ov: usize) -> Bool {
    if !post(port, bytes, key, ov) {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    TRUE
}

/// Bis zu `max` Pakete holen; Fehlercode bei leerem Ergebnis
fn dequeue(port: usize, max: usize, ms: u32, alertable: bool) -> Result<Vec<Packet>, u32> {
    let end = (ms != INFINITE).then(|| Instant::now() + Duration::from_millis(ms as u64));
    let mut g = state();
    let mut known = false;
    loop {
        let Some(q) = g.as_mut().unwrap().ports.get_mut(&port) else {
            return Err(if known { ERROR_ABANDONED_WAIT_0 } else { ERROR_INVALID_HANDLE });
        };
        known = true;
        if !q.is_empty() {
            let n = max.min(q.len());
            return Ok(q.drain(..n).collect());
        }
        if alertable {
            drop(g);
            if super::sync::run_apcs() {
                return Err(0xC0); // WAIT_IO_COMPLETION
            }
            g = state();
        }
        let left = end.map_or(Duration::from_secs(3600), |e| e.saturating_duration_since(Instant::now()));
        if left.is_zero() {
            return Err(WAIT_TIMEOUT);
        }
        let step = if alertable { Duration::from_millis(5) } else { left };
        g = DONE.wait_timeout(g, left.min(step)).unwrap().0;
    }
}

unsafe extern "win64" fn GetQueuedCompletionStatus(port: usize, bytes: *mut u32, key: *mut usize, ov: *mut usize, ms: u32) -> Bool {
    match dequeue(port, 1, ms, false) {
        Ok(v) => {
            let p = &v[0];
            if !bytes.is_null() {
                bytes.write_unaligned(p.bytes as u32);
            }
            wow::put_ptr(key as *mut u8, p.key);
            wow::put_ptr(ov as *mut u8, p.ov);
            let code = win32_of(p.status);
            if code != 0 {
                teb::set_last_error(code);
                return FALSE;
            }
            TRUE
        }
        Err(e) => {
            wow::put_ptr(ov as *mut u8, 0);
            teb::set_last_error(e);
            FALSE
        }
    }
}

/// OVERLAPPED_ENTRY { lpCompletionKey, lpOverlapped, Internal, dwNumberOfBytesTransferred }
unsafe extern "win64" fn GetQueuedCompletionStatusEx(
    port: usize,
    out: *mut u8,
    count: u32,
    got: *mut u32,
    ms: u32,
    alertable: Bool,
) -> Bool {
    if out.is_null() || got.is_null() || count == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    match dequeue(port, count as usize, ms, alertable != 0) {
        Ok(v) => {
            let ps = wow::ptr_size();
            for (i, p) in v.iter().enumerate() {
                let e = out.add(i * 4 * ps);
                wow::put_ptr(e, p.key);
                wow::put_ptr(e.add(ps), p.ov);
                wow::put_ptr(e.add(2 * ps), p.status as usize);
                (e.add(3 * ps) as *mut u32).write_unaligned(p.bytes as u32);
            }
            got.write_unaligned(v.len() as u32);
            TRUE
        }
        Err(e) => {
            got.write_unaligned(0);
            teb::set_last_error(e);
            FALSE
        }
    }
}

extern "win64" fn SetFileCompletionNotificationModes(h: usize, flags: u8) -> Bool {
    if handles::get(h).is_none() {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    }
    // Bit 1 (FILE_SKIP_SET_EVENT_ON_HANDLE) betrifft nur das Datei-Handle als Wartobjekt
    state().as_mut().unwrap().info.entry(h).or_default().skip = flags & 1 != 0;
    TRUE
}

// ---- Benannte Pipes ---------------------------------------------------------------------------

const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const PIPE_NOWAIT: u32 = 1;
const PIPE_READMODE_MESSAGE: u32 = 2;
const PIPE_TYPE_MESSAGE: u32 = 4;
const PIPE_UNLIMITED_INSTANCES: u32 = 255;

/// `\\.\pipe\Name` → Name in Kleinbuchstaben (Pipe-Namen unterscheiden Groß/Klein nicht)
pub(super) fn pipe_name(p: &str) -> Option<String> {
    let l = p.replace('/', "\\").to_lowercase();
    let n = l.strip_prefix("\\\\.\\pipe\\").or_else(|| l.strip_prefix("\\\\?\\pipe\\"))?;
    (!n.is_empty()).then(|| n.to_string())
}

/// Nimmt irgendein Prozess unter diesem Pfad Verbindungen an? Steht in /proc/net/unix: Merker
/// 00010000 (lauscht), am Ende der Pfad. Nachsehen statt verbinden, sonst sähe der Server einen Gast.
fn is_listening(path: &std::path::Path) -> bool {
    let list = std::fs::read("/proc/net/unix").unwrap_or_default();
    let end = [b" ", path.as_os_str().as_encoded_bytes()].concat();
    list.split(|b| *b == b'\n').any(|l| l.ends_with(&end) && l.split(|b| *b == b' ').nth(3) == Some(b"00010000"))
}

/// Pfad des Sockets. Der Name darf fast beliebig lang sein, ein Socketpfad nur 107 Bytes: Hash
fn socket_path(name: &str) -> Option<PathBuf> {
    let mut h = super::hashes::Hasher::by_name("SHA256")?;
    h.update(name.as_bytes());
    let hex: String = h.finish()[..16].iter().map(|b| format!("{b:02x}")).collect();
    Some(pipe_dir()?.join(hex))
}

/// Pipes von Seitenprozessen eines Browsers: Der Schutzzaun lässt sie nur in diesem Ordner etwas
/// anlegen, damit sie Pipes anderer Prozesse weder entfernen noch besetzen können.
pub fn fenced_pipe_dir() -> Option<PathBuf> {
    let d = pipe_dir()?.join("seiten");
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d).ok()?;
    Some(d)
}
/// Eine vorhandene Pipe suchen: Die des Programms geht vor der eines Seitenprozesses
fn find_pipe(name: &str) -> Option<PathBuf> {
    let p = socket_path(name)?;
    if p.exists() {
        return Some(p);
    }
    Some(p.parent()?.join("seiten").join(p.file_name()?)).filter(|q| q.exists()).or(Some(p))
}

fn pipe_dir() -> Option<PathBuf> {
    // SAFETY: getuid hat keine Vorbedingungen
    let uid = unsafe { libc::getuid() };
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(format!("/tmp/nocta-pe-{uid}")));
    let dir = base.join("nocta-pe-pipes");
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).ok()?;
    // Nur ein eigenes Verzeichnis benutzen (in /tmp könnte es jemand anders angelegt haben)
    if std::fs::symlink_metadata(&dir).ok().filter(|m| m.is_dir() && m.uid() == uid).is_none() {
        return None;
    }
    Some(dir)
}

fn sockaddr(path: &std::path::Path) -> (libc::sockaddr_un, libc::socklen_t) {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: Struktur aus Zahlen, 0 ist gültig
    let mut a: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    a.sun_family = libc::AF_UNIX as u16;
    let b = path.as_os_str().as_bytes();
    for (d, s) in a.sun_path.iter_mut().zip(b.iter().take(107)) {
        *d = *s as libc::c_char;
    }
    (a, (2 + b.len().min(107) + 1) as libc::socklen_t)
}

fn listener(name: &str, message: bool, max: u32) -> Result<Listener, u32> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut path = socket_path(name).ok_or(ERROR_ACCESS_DENIED)?;
    if crate::fence::active() {
        if path.exists() {
            return Err(ERROR_ACCESS_DENIED);
        }
        path = path.with_file_name("seiten").join(path.file_name().unwrap_or_default());
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path.with_extension("lock"))
        .map_err(|_| ERROR_ACCESS_DENIED)?;
    // SAFETY: flock auf eigenem Deskriptor; danach neuer Socket am freien Pfad
    unsafe {
        if libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) != 0 {
            // Der Name gehört einem anderen Prozess
            return Err(ERROR_ACCESS_DENIED);
        }
        if is_listening(&path) {
            // Wer den Namen angelegt hat, ist fort, aber ein anderer Prozess bedient die Pipe weiter
            return Err(ERROR_ACCESS_DENIED);
        }
        let _ = std::fs::remove_file(&path);
        let ty = if message { libc::SOCK_SEQPACKET } else { libc::SOCK_STREAM };
        let fd = libc::socket(libc::AF_UNIX, ty | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, 0);
        let (a, l) = sockaddr(&path);
        if fd < 0 || libc::bind(fd, &a as *const _ as *const _, l) != 0 || libc::listen(fd, 128) != 0 {
            let e = errno_to_win(errno(), None);
            libc::close(fd);
            return Err(e);
        }
        Ok(Listener { fd, path, _lock: Some(lock), shared: false, instances: 0, max, message })
    }
}

pub(super) fn create_pipe(name: Option<String>, open: u32, mode: u32, max: u32) -> Result<usize, u32> {
    let name = name.as_deref().and_then(pipe_name).ok_or(123u32)?; // ERROR_INVALID_NAME
    if !(1..=3).contains(&(open & 3)) || max == 0 || max > PIPE_UNLIMITED_INSTANCES {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let message = mode & PIPE_TYPE_MESSAGE != 0;
    if !message && mode & PIPE_READMODE_MESSAGE != 0 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let mut g = state();
    let s = g.as_mut().unwrap();
    match s.listeners.get(&name) {
        Some(_) if open & FILE_FLAG_FIRST_PIPE_INSTANCE != 0 => return Err(ERROR_ACCESS_DENIED),
        Some(l) if l.message != message => return Err(ERROR_ACCESS_DENIED),
        Some(l) if l.max != PIPE_UNLIMITED_INSTANCES && l.instances >= l.max => return Err(ERROR_PIPE_BUSY),
        Some(_) => {}
        None => {
            let l = listener(&name, message, max)?;
            s.listeners.insert(name.clone(), l);
        }
    }
    let l = s.listeners.get_mut(&name).unwrap();
    // SAFETY: Duplikat des lauschenden Sockets als Platzhalter
    let fd = unsafe { libc::fcntl(l.fd, libc::F_DUPFD_CLOEXEC, 3) };
    l.instances += 1;
    let h = handles::insert(Object::Fd { fd, owned: true });
    let pipe = Pipe {
        server: Some(name),
        state: PipeState::Listening,
        message,
        read_message: mode & PIPE_READMODE_MESSAGE != 0,
        nowait: mode & PIPE_NOWAIT != 0,
        rest: Vec::new(),
    };
    s.info.insert(h, Info { overlapped: open & FILE_FLAG_OVERLAPPED != 0, pipe: Some(pipe), ..Info::default() });
    Ok(h)
}

fn handle_or(r: Result<usize, u32>) -> usize {
    match r {
        Ok(h) => {
            teb::set_last_error(0);
            h
        }
        Err(e) => {
            teb::set_last_error(e);
            handles::INVALID_HANDLE_VALUE
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreateNamedPipeW(
    name: *const u16,
    open: u32,
    mode: u32,
    max: u32,
    _out: u32,
    _in: u32,
    _ms: u32,
    sa: usize,
) -> usize {
    super::kernelmore::created(handle_or(create_pipe(str_w(name), open, mode, max)), sa)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreateNamedPipeA(
    name: *const u8,
    open: u32,
    mode: u32,
    max: u32,
    _out: u32,
    _in: u32,
    _ms: u32,
    sa: usize,
) -> usize {
    super::kernelmore::created(handle_or(create_pipe(str_a(name), open, mode, max)), sa)
}

/// CreateFile auf einen Pipe-Namen (Client)
pub(super) fn open_pipe(name: &str, overlapped: bool) -> Result<usize, u32> {
    let path = find_pipe(name).ok_or(ERROR_FILE_NOT_FOUND)?;
    let (a, l) = sockaddr(&path);
    for ty in [libc::SOCK_STREAM, libc::SOCK_SEQPACKET] {
        // SAFETY: neuer Socket, Adresse auf dem Stapel
        unsafe {
            let fd = libc::socket(libc::AF_UNIX, ty | libc::SOCK_CLOEXEC, 0);
            if fd < 0 {
                return Err(errno_to_win(errno(), None));
            }
            if libc::connect(fd, &a as *const _ as *const _, l) == 0 {
                let h = handles::insert(Object::Fd { fd, owned: true });
                let pipe = Pipe {
                    server: None,
                    state: PipeState::Connected,
                    message: ty == libc::SOCK_SEQPACKET,
                    read_message: false,
                    nowait: false,
                    rest: Vec::new(),
                };
                state().as_mut().unwrap().info.insert(h, Info { overlapped, pipe: Some(pipe), ..Info::default() });
                return Ok(h);
            }
            let e = errno();
            libc::close(fd);
            match e {
                libc::EPROTOTYPE => continue,
                libc::ENOENT | libc::ECONNREFUSED => return Err(ERROR_FILE_NOT_FOUND),
                libc::EAGAIN => return Err(ERROR_PIPE_BUSY),
                e => return Err(errno_to_win(e, None)),
            }
        }
    }
    Err(ERROR_FILE_NOT_FOUND)
}

/// (Deskriptor, Serverinstanz?) eines Pipe-Handles, sonst Fehlercode
fn pipe_of(h: usize) -> Result<(i32, Pipe), u32> {
    let Some(Object::Fd { fd, .. }) = handles::get(h) else { return Err(ERROR_INVALID_HANDLE) };
    let mut g = state();
    let known = g.as_ref().unwrap().info.get(&h).and_then(|i| i.pipe.clone());
    if let Some(p) = known {
        return Ok((fd, p));
    }
    // Geerbte Standard-Handles und anonyme Pipes (CreatePipe) sind noch nicht vermerkt
    if mode_of(fd) != libc::S_IFIFO && !is_unix_socket(fd) {
        return Err(ERROR_INVALID_HANDLE);
    }
    let mut ty = 0i32;
    let mut l = 4 as libc::socklen_t;
    // SAFETY: int-Ausgabe auf dem Stapel; bei FIFOs scheitert der Aufruf und ty bleibt 0
    unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_TYPE, &mut ty as *mut i32 as *mut _, &mut l) };
    let message = ty == libc::SOCK_SEQPACKET;
    let p = Pipe { server: None, state: PipeState::Connected, message, read_message: false, nowait: false, rest: Vec::new() };
    g.as_mut().unwrap().info.entry(h).or_default().pipe = Some(p.clone());
    Ok((fd, p))
}

fn result(r: Result<(), u32>) -> Bool {
    match r {
        Ok(()) => TRUE,
        Err(e) => {
            teb::set_last_error(e);
            FALSE
        }
    }
}

extern "win64" fn ConnectNamedPipe(h: usize, ov: usize) -> Bool {
    result((|| {
        let (fd, p) = pipe_of(h)?;
        if p.server.is_none() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        // War der Client schneller als dieser Aufruf, meldet Windows ERROR_PIPE_CONNECTED
        if settle(state().as_mut().unwrap(), h, fd) {
            return Err(ERROR_PIPE_CONNECTED);
        }
        let ovl = overlapped(state().as_ref().unwrap(), h);
        if ovl && ov != 0 {
            return match submit(h, fd, Kind::PipeConnect, Vec::new(), ov, 0, false).0 {
                0 => Ok(()),
                e => Err(e),
            };
        }
        if p.nowait {
            return Err(ERROR_PIPE_LISTENING);
        }
        match blocking(h, fd, Kind::PipeConnect, (0, 0)).0 {
            0 => Ok(()),
            e => Err(e),
        }
    })())
}

extern "win64" fn DisconnectNamedPipe(h: usize) -> Bool {
    result((|| {
        let (fd, p) = pipe_of(h)?;
        let name = p.server.ok_or(ERROR_INVALID_PARAMETER)?;
        let mut g = state();
        let s = g.as_mut().unwrap();
        cancel(s, |o| o.handle == h);
        let l = s.listeners.get(&name).ok_or(ERROR_BAD_PIPE)?.fd;
        if p.state == PipeState::Connected {
            // SAFETY: Verbindung trennen und wieder den Platzhalter einsetzen
            unsafe {
                libc::shutdown(fd, libc::SHUT_RDWR);
                libc::dup3(l, fd, libc::O_CLOEXEC);
            }
        }
        if let Some(q) = s.info.get_mut(&h).and_then(|i| i.pipe.as_mut()) {
            q.state = PipeState::Listening;
            q.rest.clear();
        }
        Ok(())
    })())
}

fn wait_pipe(name: Option<String>, ms: u32) -> Bool {
    result((|| {
        let n = name.as_deref().and_then(pipe_name).ok_or(161u32)?; // ERROR_BAD_PATHNAME
        let path = find_pipe(&n).ok_or(ERROR_FILE_NOT_FOUND)?;
        // Der lauschende Socket nimmt Verbindungen immer an; es gibt also nichts zu warten,
        // solange ein Server da ist. Ohne Server kehrt WaitNamedPipe sofort zurück.
        let _ = ms;
        is_listening(&path).then_some(()).ok_or(ERROR_FILE_NOT_FOUND)
    })())
}
unsafe extern "win64" fn WaitNamedPipeW(name: *const u16, ms: u32) -> Bool {
    wait_pipe(str_w(name), ms)
}
unsafe extern "win64" fn WaitNamedPipeA(name: *const u8, ms: u32) -> Bool {
    wait_pipe(str_a(name), ms)
}

unsafe extern "win64" fn SetNamedPipeHandleState(h: usize, mode: *const u32, _max: *const u32, _timeout: *const u32) -> Bool {
    result((|| {
        pipe_of(h)?;
        let mut g = state();
        let Some(p) = g.as_mut().unwrap().info.get_mut(&h).and_then(|i| i.pipe.as_mut()) else { return Err(ERROR_INVALID_HANDLE) };
        if !mode.is_null() {
            if *mode & PIPE_READMODE_MESSAGE != 0 && !p.message {
                return Err(ERROR_INVALID_PARAMETER);
            }
            p.read_message = *mode & PIPE_READMODE_MESSAGE != 0;
            p.nowait = *mode & PIPE_NOWAIT != 0;
        }
        Ok(())
    })())
}

unsafe fn put(p: *mut u32, v: u32) {
    if !p.is_null() {
        p.write_unaligned(v);
    }
}

unsafe extern "win64" fn GetNamedPipeHandleStateW(
    h: usize,
    mode: *mut u32,
    inst: *mut u32,
    _max: usize,
    _timeout: usize,
    _user: usize,
    _n: u32,
) -> Bool {
    result((|| {
        let (_, p) = pipe_of(h)?;
        put(mode, if p.nowait { PIPE_NOWAIT } else { 0 } | if p.read_message { PIPE_READMODE_MESSAGE } else { 0 });
        let g = state();
        put(inst, p.server.and_then(|n| g.as_ref().unwrap().listeners.get(&n).map(|l| l.instances)).unwrap_or(1));
        Ok(())
    })())
}

/// Flags: PIPE_SERVER_END 1, PIPE_TYPE_MESSAGE 4
unsafe extern "win64" fn GetNamedPipeInfo(h: usize, flags: *mut u32, out: *mut u32, inb: *mut u32, max: *mut u32) -> Bool {
    result((|| {
        let (_, p) = pipe_of(h)?;
        put(flags, p.server.is_some() as u32 | if p.message { PIPE_TYPE_MESSAGE } else { 0 });
        put(out, 65536);
        put(inb, 65536);
        let g = state();
        put(max, p.server.and_then(|n| g.as_ref().unwrap().listeners.get(&n).map(|l| l.max)).unwrap_or(PIPE_UNLIMITED_INSTANCES));
        Ok(())
    })())
}

unsafe fn peer_pid(h: usize, server: bool, out: *mut u32) -> Bool {
    result((|| {
        let (fd, p) = pipe_of(h)?;
        if p.server.is_some() == server {
            // Frage nach dem eigenen Ende
            put(out, std::process::id());
            return Ok(());
        }
        if !settle(state().as_mut().unwrap(), h, fd) {
            return Err(ERROR_PIPE_LISTENING);
        }
        let mut c: libc::ucred = std::mem::zeroed();
        let mut l = std::mem::size_of_val(&c) as libc::socklen_t;
        if libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, &mut c as *mut _ as *mut _, &mut l) != 0 {
            return Err(errno_to_win(errno(), None));
        }
        put(out, c.pid as u32);
        Ok(())
    })())
}
unsafe extern "win64" fn GetNamedPipeClientProcessId(h: usize, out: *mut u32) -> Bool {
    peer_pid(h, false, out)
}
unsafe extern "win64" fn GetNamedPipeServerProcessId(h: usize, out: *mut u32) -> Bool {
    peer_pid(h, true, out)
}

/// PeekNamedPipe: hineinsehen, ohne zu entnehmen – auch für anonyme Pipes
unsafe extern "win64" fn PeekNamedPipe(h: usize, buf: *mut u8, len: u32, read: *mut u32, avail: *mut u32, left: *mut u32) -> Bool {
    result((|| {
        let Some(Object::Fd { fd, .. }) = handles::get(h) else { return Err(ERROR_INVALID_HANDLE) };
        let mode = mode_of(fd);
        if mode != libc::S_IFIFO && mode != libc::S_IFSOCK {
            return Err(1); // ERROR_INVALID_FUNCTION
        }
        let mut g = state();
        let s = g.as_mut().unwrap();
        if !settle(s, h, fd) {
            return Err(ERROR_BAD_PIPE);
        }
        let rest = s.info.get(&h).and_then(|i| i.pipe.as_ref()).map(|p| p.rest.clone()).unwrap_or_default();
        let mut n: libc::c_int = 0;
        libc::ioctl(fd, libc::FIONREAD, &mut n);
        let total = rest.len() + n.max(0) as usize;
        if total == 0 && revents(fd, libc::POLLIN, 0) & (libc::POLLHUP | libc::POLLIN) != 0 {
            return Err(ERROR_BROKEN_PIPE);
        }
        let mut got = 0;
        if !buf.is_null() && len > 0 {
            got = rest.len().min(len as usize);
            std::ptr::copy_nonoverlapping(rest.as_ptr(), buf, got);
            if got == 0 && n > 0 {
                got = peek(fd, mode, buf, len as usize)?;
            }
        }
        put(read, got as u32);
        put(avail, total as u32);
        // Rest der aktuellen Nachricht (bei Byte-Pipes 0)
        put(left, rest.len().saturating_sub(got) as u32);
        Ok(())
    })())
}

unsafe fn peek(fd: i32, mode: libc::mode_t, buf: *mut u8, len: usize) -> Result<usize, u32> {
    if mode == libc::S_IFSOCK {
        let n = libc::recv(fd, buf as *mut _, len, libc::MSG_PEEK | libc::MSG_DONTWAIT);
        return if n < 0 { Err(errno_to_win(errno(), None)) } else { Ok(n as usize) };
    }
    // FIFO: tee kopiert den Inhalt in eine Hilfspipe, ohne ihn zu entnehmen
    let mut t = [0i32; 2];
    if libc::pipe2(t.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) != 0 {
        return Err(errno_to_win(errno(), None));
    }
    let n = libc::tee(fd, t[1], len, libc::SPLICE_F_NONBLOCK);
    let mut got = 0;
    while n > 0 && got < n as usize {
        let k = libc::read(t[0], buf.add(got) as *mut _, n as usize - got);
        if k <= 0 {
            break;
        }
        got += k as usize;
    }
    libc::close(t[0]);
    libc::close(t[1]);
    Ok(got)
}

unsafe extern "win64" fn TransactNamedPipe(h: usize, inb: usize, inlen: u32, out: usize, outlen: u32, read: *mut u32, ov: usize) -> Bool {
    if ov != 0 {
        teb::set_last_error(50); // ERROR_NOT_SUPPORTED: nur die wartende Form
        return FALSE;
    }
    match pipe_of(h) {
        Ok((_, p)) if p.message && p.read_message => {}
        Ok(_) => {
            teb::set_last_error(ERROR_BAD_PIPE);
            return FALSE;
        }
        Err(e) => {
            teb::set_last_error(e);
            return FALSE;
        }
    }
    let mut n = 0u32;
    if read_write(h, true, inb, inlen as usize, &mut n, 0) == FALSE {
        return FALSE;
    }
    read_write(h, false, out, outlen as usize, read, 0)
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        GetOverlappedResult,
        GetOverlappedResultEx,
        CancelIo,
        CancelIoEx,
        ReadFileEx,
        WriteFileEx,
        CreateIoCompletionPort,
        PostQueuedCompletionStatus,
        GetQueuedCompletionStatus,
        GetQueuedCompletionStatusEx,
        SetFileCompletionNotificationModes,
        CreateNamedPipeW,
        CreateNamedPipeA,
        ConnectNamedPipe,
        DisconnectNamedPipe,
        WaitNamedPipeW,
        WaitNamedPipeA,
        SetNamedPipeHandleState,
        GetNamedPipeHandleStateW,
        GetNamedPipeInfo,
        GetNamedPipeClientProcessId,
        GetNamedPipeServerProcessId,
        PeekNamedPipe,
        TransactNamedPipe,
    ];
    v.push(("GetNamedPipeHandleStateA", GetNamedPipeHandleStateW as *const () as usize));
    v
}

pub fn ntdll_exports() -> super::ExportTable {
    vec![
        ("RtlNtStatusToDosError", RtlNtStatusToDosError as *const () as usize),
        ("RtlNtStatusToDosErrorNoTeb", RtlNtStatusToDosErrorNoTeb as *const () as usize),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fehlercodes_hin_und_zurueck() {
        for c in [0, 2, 5, 38, 109, 234, 995, 997, 1225, 10054, 4711] {
            assert_eq!(win32_of(status_of(c)), c);
        }
        assert_eq!(status_of(ERROR_OPERATION_ABORTED), 0xC000_0120);
        // so legt libuv (Node, Electron) einen Win32-Fehler im OVERLAPPED ab
        assert_eq!(win32_of(0x8007_006D), ERROR_BROKEN_PIPE);
        assert_eq!(win32_to_wsa(wsa_to_win32(10061)), 10061);
        assert_eq!(win32_to_wsa(10040), 10040);
    }

    #[test]
    fn pipe_namen() {
        assert_eq!(pipe_name("\\\\.\\pipe\\Abc\\D").as_deref(), Some("abc\\d"));
        assert_eq!(pipe_name("//./pipe/x").as_deref(), Some("x"));
        assert_eq!(pipe_name("C:\\pipe\\x"), None);
        assert_eq!(pipe_name("\\\\.\\pipe\\"), None);
    }
}
