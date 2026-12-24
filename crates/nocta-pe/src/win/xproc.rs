//! Handles zwischen Prozessen: Vererbung bei CreateProcess und DuplicateHandle in oder aus einem
//! anderen Prozess (D-069).
//!
//! Quellen: Microsoft-Dokumentation „Handle Inheritance“, „DuplicateHandle“,
//! „PROC_THREAD_ATTRIBUTE_HANDLE_LIST“; Linux `unix(7)` (abstrakte Adressen, SCM_RIGHTS,
//! SO_PEERCRED).
//!
//! Hinter einem Handle steckt bei uns ein Linux-Deskriptor (Datei, Pipe, Socket, Dateiabbildung)
//! oder eine Prozessnummer. Beides lässt sich weitergeben:
//! - Vererbung: Das Kind bekommt die Deskriptoren beim Start; ihre Beschreibung steht in
//!   `NOCTA_PE_HANDLES`. Die Handles haben im Kind denselben Zahlenwert wie im Elternprozess.
//! - DuplicateHandle: Jeder Prozess hat einen Vermittler-Thread an einem abstrakten Unix-Socket
//!   mit seiner Prozessnummer im Namen. Er legt übergebene Handles an oder gibt eigene heraus.
//!   Beide Seiten prüfen, dass die andere demselben Benutzer gehört und, beim Vermittler, der
//!   erwartete Prozess ist.
//!
//! Events, Mutexe und Semaphoren werden dabei zu gemeinsamen Objekten (`shared`). Threads und
//! Zeitgeber lassen sich nicht weitergeben (KI-PE-016).

use super::handles::{self, Object};
use super::{aio, filemap, process, sync};
use serde_json::{json, Value};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::time::{Duration, Instant};

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;

/// Umgebungsvariable mit den Beschreibungen geerbter Handles
const HANDLES_ENV: &str = "NOCTA_PE_HANDLES";
/// Größte Nachricht an den Vermittler (Beschreibung samt Rest einer Pipe-Nachricht)
const MAX_MESSAGE: usize = 1 << 17;
/// So lange darf ein eben gestarteter Prozess brauchen, bis sein Vermittler antwortet
const START_TIME: Duration = Duration::from_secs(5);

// ---- Beschreibung eines Handles -------------------------------------------------------------------

fn dup(fd: RawFd) -> std::result::Result<OwnedFd, u32> {
    // SAFETY: fcntl ohne Zeiger; der neue Deskriptor gehört uns.
    unsafe {
        match libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) {
            -1 => Err(ERROR_INVALID_HANDLE),
            d => Ok(OwnedFd::from_raw_fd(d)),
        }
    }
}

/// Handle in Beschreibung und Deskriptor zerlegen; `access` wie bei DuplicateHandle (None: gleiche
/// Rechte). Fehler als Win32-Code.
fn export(h: usize, access: Option<u32>) -> std::result::Result<(Value, Option<OwnedFd>), u32> {
    if h == usize::MAX {
        return Ok((json!({"kind": "process", "pid": std::process::id()}), None));
    }
    match handles::get(h).ok_or(ERROR_INVALID_HANDLE)? {
        Object::Fd { fd, .. } => Ok((json!({"kind": "file", "io": aio::export(h)}), Some(dup(fd)?))),
        Object::Mapping => {
            let (info, fd) = filemap::export(h, access)?;
            Ok((json!({"kind": "section", "section": info}), Some(fd)))
        }
        Object::Sync => match sync::process_state(h) {
            Some((pid, ..)) => Ok((json!({"kind": "process", "pid": pid}), None)),
            None => Ok((json!({"kind": "sync"}), Some(sync::share(h).ok_or(ERROR_NOT_SUPPORTED)?))),
        },
        _ => Err(ERROR_NOT_SUPPORTED),
    }
}

/// Gegenstück zu `export`; `at` legt den Zahlenwert fest (Vererbung)
fn import(v: &Value, fd: Option<OwnedFd>, at: Option<usize>) -> Option<usize> {
    let place = |o: Object| match at {
        Some(h) => {
            handles::insert_at(h, o);
            h
        }
        None => handles::insert(o),
    };
    match v["kind"].as_str()? {
        "file" => {
            let h = place(Object::Fd { fd: fd?.into_raw_fd(), owned: true });
            aio::import(h, &v["io"]);
            Some(h)
        }
        "section" => {
            let section = filemap::import(&v["section"], fd?)?;
            let h = place(Object::Mapping);
            section(h);
            Some(h)
        }
        "sync" => sync::receive(fd?, at),
        "process" => {
            let h = process::open(v["pid"].as_u64()? as u32)?;
            Some(match at {
                Some(at) => {
                    sync::alias(h, at);
                    at
                }
                None => h,
            })
        }
        _ => None,
    }
}

// ---- Vererbung ------------------------------------------------------------------------------------

/// Handles an das Kind übergeben, das `c` startet. Was sich nicht vererben lässt, wird gemeldet
/// und ausgelassen: Unter Windows bekommt das Kind auch viele Handles, die es nie benutzt.
pub(super) fn inherit(c: &mut std::process::Command, list: &[usize]) {
    c.env_remove(HANDLES_ENV);
    let mut items = Vec::new();
    let mut fds = Vec::new();
    for &h in list {
        match export(h, None) {
            Ok((mut v, fd)) => {
                v["handle"] = json!(h);
                if let Some(fd) = fd {
                    v["fd"] = json!(fd.as_raw_fd());
                    fds.push(fd);
                }
                items.push(v);
            }
            Err(ERROR_INVALID_HANDLE) => {}
            Err(_) => eprintln!("nocta-pe: Handle 0x{h:x} lässt sich nicht vererben (KI-PE-016)"),
        }
    }
    if items.is_empty() {
        return;
    }
    c.env(HANDLES_ENV, Value::Array(items).to_string());
    // SAFETY: Der Abschluss ruft nur fcntl (async-signal-sicher); die Deskriptoren gehören ihm und
    // bleiben bis nach dem Start offen.
    unsafe {
        c.pre_exec(move || {
            for fd in &fds {
                libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, 0);
            }
            Ok(())
        });
    }
}

/// Im Kind, bevor irgendein anderes Handle entsteht: geerbte Handles anlegen und den Vermittler
/// starten.
pub fn start() {
    if let Ok(text) = std::env::var(HANDLES_ENV) {
        std::env::remove_var(HANDLES_ENV);
        let items: Vec<Value> = serde_json::from_str(&text).unwrap_or_default();
        for v in &items {
            let fd = v["fd"].as_i64().and_then(|fd| {
                // SAFETY: vom Elternprozess für uns geöffnet und sonst nirgends vermerkt; fcntl
                // scheitert bei einem ungültigen Wert.
                unsafe { (libc::fcntl(fd as i32, libc::F_SETFD, libc::FD_CLOEXEC) == 0).then(|| OwnedFd::from_raw_fd(fd as i32)) }
            });
            let handle = v["handle"].as_u64().map(|h| h as usize);
            if handle.is_none() || import(v, fd, handle).is_none() {
                eprintln!("nocta-pe: geerbtes Handle nicht nutzbar: {v}");
            }
        }
    }
    match listen() {
        Ok(l) => {
            let _ = std::thread::Builder::new().name("nocta-handles".into()).stack_size(256 << 10).spawn(move || serve(l));
        }
        Err(e) => eprintln!("nocta-pe: Vermittler für Handles nicht gestartet: {e}"),
    }
}

// ---- Vermittler -----------------------------------------------------------------------------------

fn address(pid: u32) -> (libc::sockaddr_un, libc::socklen_t) {
    // SAFETY: sockaddr_un aus Nullen ist gültig; getuid hat keine Vorbedingungen.
    let (mut a, uid): (libc::sockaddr_un, _) = unsafe { (std::mem::zeroed(), libc::getuid()) };
    a.sun_family = libc::AF_UNIX as u16;
    // Abstrakte Adresse (beginnt mit 0): verschwindet mit dem Prozess, keine Datei
    let name = format!("nocta-pe-handles-{uid}-{pid}");
    for (d, b) in a.sun_path[1..].iter_mut().zip(name.bytes()) {
        *d = b as libc::c_char;
    }
    (a, (std::mem::size_of::<libc::sa_family_t>() + 1 + name.len()) as libc::socklen_t)
}

fn socket() -> Result<OwnedFd> {
    // SAFETY: neuer Deskriptor, der danach uns gehört
    unsafe {
        match libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) {
            -1 => Err(Error::last_os_error()),
            fd => Ok(OwnedFd::from_raw_fd(fd)),
        }
    }
}

fn listen() -> Result<OwnedFd> {
    let s = socket()?;
    let (a, len) = address(std::process::id());
    // SAFETY: Adresse auf dem Stapel mit passender Länge
    unsafe {
        if libc::bind(s.as_raw_fd(), &a as *const _ as *const _, len) != 0 || libc::listen(s.as_raw_fd(), 64) != 0 {
            return Err(Error::last_os_error());
        }
    }
    Ok(s)
}

/// (Prozess, Benutzer) der Gegenseite
fn peer(fd: &OwnedFd) -> Option<(u32, u32)> {
    // SAFETY: ucred auf dem Stapel mit passender Länge
    unsafe {
        let mut c: libc::ucred = std::mem::zeroed();
        let mut l = std::mem::size_of_val(&c) as libc::socklen_t;
        let r = libc::getsockopt(fd.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut c as *mut _ as *mut _, &mut l);
        (r == 0).then_some((c.pid as u32, c.uid))
    }
}

fn own_user(uid: u32) -> bool {
    // SAFETY: getuid hat keine Vorbedingungen
    uid == unsafe { libc::getuid() }
}

fn send(s: &OwnedFd, v: &Value, fd: Option<&OwnedFd>) -> Result<()> {
    let text = v.to_string();
    let mut iov = libc::iovec { iov_base: text.as_ptr() as *mut _, iov_len: text.len() };
    let mut control = [0u64; 4];
    // SAFETY: Alle Zeiger zeigen auf Puffer dieses Aufrufs; `control` ist für einen Deskriptor
    // groß genug (CMSG_SPACE(4) = 24) und ausgerichtet.
    let n = unsafe {
        let mut m: libc::msghdr = std::mem::zeroed();
        m.msg_iov = &mut iov;
        m.msg_iovlen = 1;
        if let Some(fd) = fd {
            m.msg_control = control.as_mut_ptr().cast();
            m.msg_controllen = libc::CMSG_SPACE(4) as _;
            let c = libc::CMSG_FIRSTHDR(&m);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(4) as _;
            (libc::CMSG_DATA(c) as *mut RawFd).write_unaligned(fd.as_raw_fd());
        }
        libc::sendmsg(s.as_raw_fd(), &m, libc::MSG_NOSIGNAL)
    };
    match n {
        -1 => Err(Error::last_os_error()),
        _ => Ok(()),
    }
}

fn receive(s: &OwnedFd) -> Result<(Value, Option<OwnedFd>)> {
    let mut buf = vec![0u8; MAX_MESSAGE];
    let mut iov = libc::iovec { iov_base: buf.as_mut_ptr().cast(), iov_len: buf.len() };
    let mut control = [0u64; 4];
    // SAFETY: wie in `send`; ein empfangener Deskriptor gehört danach uns.
    let (n, fd) = unsafe {
        let mut m: libc::msghdr = std::mem::zeroed();
        m.msg_iov = &mut iov;
        m.msg_iovlen = 1;
        m.msg_control = control.as_mut_ptr().cast();
        m.msg_controllen = libc::CMSG_SPACE(4) as _;
        let n = libc::recvmsg(s.as_raw_fd(), &mut m, libc::MSG_CMSG_CLOEXEC);
        let c = libc::CMSG_FIRSTHDR(&m);
        let has_fd = n >= 0 && !c.is_null() && (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS;
        (n, has_fd.then(|| OwnedFd::from_raw_fd((libc::CMSG_DATA(c) as *const RawFd).read_unaligned())))
    };
    if n < 0 {
        return Err(Error::last_os_error());
    }
    Ok((serde_json::from_slice(&buf[..n as usize])?, fd))
}

fn time_limit(s: &OwnedFd, limit: Duration) {
    let t = libc::timeval { tv_sec: limit.as_secs() as _, tv_usec: 0 };
    for option in [libc::SO_RCVTIMEO, libc::SO_SNDTIMEO] {
        // SAFETY: timeval auf dem Stapel mit passender Länge
        unsafe { libc::setsockopt(s.as_raw_fd(), libc::SOL_SOCKET, option, &t as *const _ as *const _, std::mem::size_of_val(&t) as _) };
    }
}

fn serve(l: OwnedFd) {
    loop {
        // SAFETY: accept4 ohne Adresse; neuer Deskriptor gehört uns
        let c = unsafe { libc::accept4(l.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_CLOEXEC) };
        if c < 0 {
            match Error::last_os_error().raw_os_error() {
                Some(libc::EINTR | libc::ECONNABORTED) => continue,
                Some(libc::EMFILE | libc::ENFILE) => {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                _ => return,
            }
        }
        // SAFETY: eben angenommen
        let c = unsafe { OwnedFd::from_raw_fd(c) };
        if !peer(&c).is_some_and(|p| own_user(p.1)) {
            continue;
        }
        time_limit(&c, Duration::from_secs(1));
        if let Ok((v, fd)) = receive(&c) {
            let (answer, fd) = answer(&v, fd);
            let _ = send(&c, &answer, fd.as_ref());
        }
    }
}

fn answer(v: &Value, fd: Option<OwnedFd>) -> (Value, Option<OwnedFd>) {
    if v["op"] == "put" {
        let h = import(&v["item"], fd, None);
        return (h.map_or_else(|| json!({"error": ERROR_INVALID_PARAMETER}), |h| json!({"handle": h})), None);
    }
    let h = v["handle"].as_u64().unwrap_or(0) as usize;
    let r = export(h, v["access"].as_u64().map(|a| a as u32));
    // DUPLICATE_CLOSE_SOURCE schließt laut Dokumentation auch bei einem Fehler
    if v["close"] == true {
        handles::close(h);
    }
    match r {
        Ok((item, fd)) => (json!({"item": item}), fd),
        Err(e) => (json!({"error": e}), None),
    }
}

/// Eine Anfrage an den Vermittler eines anderen Prozesses
fn ask(pid: u32, v: &Value, fd: Option<&OwnedFd>) -> Result<(Value, Option<OwnedFd>)> {
    let s = socket()?;
    time_limit(&s, START_TIME);
    let (a, len) = address(pid);
    let begin = Instant::now();
    // SAFETY: Adresse auf dem Stapel mit passender Länge
    while unsafe { libc::connect(s.as_raw_fd(), &a as *const _ as *const _, len) } != 0 {
        let e = Error::last_os_error();
        let alive = std::path::Path::new(&format!("/proc/{pid}")).exists();
        if e.kind() != ErrorKind::ConnectionRefused || !alive || begin.elapsed() > START_TIME {
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    if peer(&s).is_none_or(|p| p.0 != pid || !own_user(p.1)) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    send(&s, v, fd)?;
    receive(&s)
}

/// DuplicateHandle mit mindestens einem fremden Prozess: Handle `h` aus `source` in `target`
/// anlegen. `keep` ist falsch, wenn das Programm nur schließen will (kein Zielhandle).
pub(super) fn duplicate(
    source: u32,
    h: usize,
    target: u32,
    access: Option<u32>,
    close: bool,
    keep: bool,
) -> std::result::Result<usize, u32> {
    let own = std::process::id();
    let lost = |e: Error| {
        eprintln!("nocta-pe: DuplicateHandle zwischen Prozess {source} und {target}: {e}");
        ERROR_INVALID_HANDLE
    };
    let (item, fd) = if source == own {
        let r = export(h, access);
        if close {
            handles::close(h);
        }
        r?
    } else {
        let (mut v, fd) = ask(source, &json!({"op": "get", "handle": h, "access": access, "close": close}), None).map_err(lost)?;
        if let Some(e) = v["error"].as_u64() {
            return Err(e as u32);
        }
        (v["item"].take(), fd)
    };
    if !keep {
        return Ok(0);
    }
    if target == own {
        return import(&item, fd, None).ok_or(ERROR_INVALID_PARAMETER);
    }
    let (v, _) = ask(target, &json!({"op": "put", "item": item}), fd.as_ref()).map_err(lost)?;
    v["handle"].as_u64().map(|h| h as usize).ok_or(v["error"].as_u64().map_or(ERROR_INVALID_PARAMETER, |e| e as u32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Vermittler im eigenen Prozess: Pipe-Ende hinein, Rest einer Nachricht und Deskriptor zurück
    #[test]
    fn vermittler_reicht_deskriptoren_weiter() {
        let l = listen().unwrap();
        std::thread::spawn(move || serve(l));
        let pid = std::process::id();
        let (mut a, b) = std::os::unix::net::UnixStream::pair().unwrap();
        let item = json!({"kind": "file", "io": null});
        let (v, _) = ask(pid, &json!({"op": "put", "item": item}), Some(&b.into())).unwrap();
        let h = v["handle"].as_u64().unwrap() as usize;
        let (v, fd) = ask(pid, &json!({"op": "get", "handle": h, "access": null, "close": true}), None).unwrap();
        assert_eq!(v["item"]["kind"], "file");
        assert!(handles::get(h).is_none(), "Quelle geschlossen");
        a.write_all(b"hallo").unwrap();
        drop(a);
        let mut text = String::new();
        std::fs::File::from(fd.unwrap()).read_to_string(&mut text).unwrap();
        assert_eq!(text, "hallo");
        let (v, _) = ask(pid, &json!({"op": "get", "handle": h, "close": false}), None).unwrap();
        assert_eq!(v["error"], ERROR_INVALID_HANDLE);
    }
}
