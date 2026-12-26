#![allow(non_snake_case)]
//! Prozesse und anonyme Pipes (kernel32, Stufe W4 Teil 3).
//!
//! `CreateProcess` startet das Ziel als eigenen Linux-Prozess mit einer weiteren Instanz von
//! `nocta-run`. Die Befehlszeile wird unverändert über `NOCTA_PE_CMDLINE` weitergereicht, damit das
//! Kind `GetCommandLine` exakt so sieht, wie der Elternprozess sie übergeben hat. Ziele, die keine
//! PE-Datei sind, lehnt Windows mit ERROR_BAD_EXE_FORMAT ab – wir auch.

use super::handles::{self, Object};
use super::{paths, sync, ExportTable};
use crate::teb;
use std::os::fd::{FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_BAD_EXE_FORMAT: u32 = 193;
const STILL_ACTIVE: u32 = 259;

const CREATE_SUSPENDED: u32 = 0x4;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x400;
/// STARTUPINFOEX: hinter STARTUPINFO (104 Bytes) steht der Zeiger auf die Attributliste
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x8_0000;
const STARTUPINFO_SIZE: usize = 104;
const STARTF_USESTDHANDLES: u32 = 0x100;

/// Umgebungsvariable, über die ein Kind seine exakte Befehlszeile erhält.
pub const CMDLINE_ENV: &str = "NOCTA_PE_CMDLINE";

/// Zerlegt eine Windows-Befehlszeile nach den dokumentierten Regeln der C-Laufzeit
/// („Parsing C command-line arguments“): Leerraum trennt, `"` gruppiert, `\` nur vor `"` besonders
/// (2n Backslashes + `"` → n Backslashes und Gruppenwechsel, 2n+1 → n Backslashes und `"`),
/// `""` innerhalb einer Gruppe ergibt ein `"`.
pub fn split_command_line(cmd: &str) -> Vec<String> {
    let c: Vec<char> = cmd.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    // argv[0]: bis zum nächsten Leerraum, Anführungszeichen schalten nur um (keine Escapes)
    while i < c.len() && (c[i] == ' ' || c[i] == '\t') {
        i += 1;
    }
    if i >= c.len() {
        return out;
    }
    let mut first = String::new();
    let mut quoted = false;
    while i < c.len() {
        match c[i] {
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => break,
            ch => first.push(ch),
        }
        i += 1;
    }
    out.push(first);
    loop {
        while i < c.len() && (c[i] == ' ' || c[i] == '\t') {
            i += 1;
        }
        if i >= c.len() {
            break;
        }
        let mut arg = String::new();
        let mut quoted = false;
        while i < c.len() {
            match c[i] {
                '\\' => {
                    let start = i;
                    while i < c.len() && c[i] == '\\' {
                        i += 1;
                    }
                    let n = i - start;
                    if i < c.len() && c[i] == '"' {
                        arg.extend(std::iter::repeat_n('\\', n / 2));
                        if n % 2 == 1 {
                            arg.push('"');
                            i += 1;
                        }
                    } else {
                        arg.extend(std::iter::repeat_n('\\', n));
                    }
                    continue;
                }
                '"' => {
                    if quoted && c.get(i + 1) == Some(&'"') {
                        arg.push('"');
                        i += 2;
                        continue;
                    }
                    quoted = !quoted;
                }
                ' ' | '\t' if !quoted => break,
                ch => arg.push(ch),
            }
            i += 1;
        }
        out.push(arg);
    }
    out
}

/// Gegenstück zu [`split_command_line`]: Argumente so in Anführungszeichen setzen, dass sie dort
/// wieder genauso herauskommen
pub fn join_command_line(args: &[String]) -> String {
    let quote = |a: &String| {
        if !a.is_empty() && !a.contains([' ', '\t', '"']) {
            return a.clone();
        }
        let mut out = String::from("\"");
        let mut slashes = 0;
        for c in a.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => out.push_str(&"\\".repeat(std::mem::take(&mut slashes) + 1)),
                _ => slashes = 0,
            }
            out.push(c);
        }
        out.push_str(&"\\".repeat(slashes));
        out.push('"');
        out
    };
    args.iter().map(quote).collect::<Vec<_>>().join(" ")
}

/// Stapeldatei (.bat, .cmd)? Die führt CreateProcess über cmd.exe aus.
pub fn is_batch(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bat") || e.eq_ignore_ascii_case("cmd"))
}
pub fn batch_command_line(cmdline: &str) -> String {
    format!("cmd.exe /s /c \"{cmdline}\"")
}

/// Sucht das Programm wie Windows: mit Pfad direkt, sonst Programmverzeichnis des Aufrufers,
/// aktuelles Verzeichnis, System- und Windows-Ordner, PATH. Fehlt die Endung, wird `.exe` angehängt.
fn find_exe(name: &str) -> Option<PathBuf> {
    let has_ext = Path::new(&name.replace('\\', "/")).extension().is_some();
    let names: Vec<String> = if has_ext { vec![name.to_string()] } else { vec![format!("{name}.exe"), name.to_string()] };
    names.iter().find_map(|n| super::sysinfo::search_path(None, n, None)).and_then(|w| paths::to_unix(&w).ok()).filter(|p| p.is_file())
}

pub(crate) fn is_pe(p: &Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 2];
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"MZ"
}

/// Dupliziert den Deskriptor hinter einem Handle für das Kind.
fn stdio_for(h: usize) -> Option<Stdio> {
    match handles::get(h) {
        Some(Object::Fd { fd, .. }) => {
            super::aio::settle_handle(h);
            let d = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
            (d >= 0).then(|| Stdio::from(unsafe { OwnedFd::from_raw_fd(d) }))
        }
        _ => None,
    }
}

/// STARTUPINFOA/W (x64): cb@0, dwFlags@60, hStdInput@80, hStdOutput@88, hStdError@96.
struct StartupStd {
    handles: Option<[usize; 3]>,
}
unsafe fn read_startup(si: *const u8) -> StartupStd {
    if si.is_null() {
        return StartupStd { handles: None };
    }
    let flags = *(si.add(60) as *const u32);
    if flags & STARTF_USESTDHANDLES == 0 {
        return StartupStd { handles: None };
    }
    let h = |o: usize| *(si.add(o) as *const usize);
    StartupStd { handles: Some([h(80), h(88), h(96)]) }
}

/// Liest einen Umgebungsblock "K=V\0K=V\0\0".
unsafe fn read_env(env: *const u8, unicode: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if unicode {
        let mut p = env as *const u16;
        loop {
            let n = super::wstr_len(p);
            if n == 0 {
                break;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            if let Some((k, v)) = s.split_once('=').filter(|(k, _)| !k.is_empty()) {
                out.push((k.to_string(), v.to_string()));
            }
            p = p.add(n + 1);
        }
    } else {
        let mut p = env;
        loop {
            let b = super::cstr_bytes(p);
            if b.is_empty() {
                break;
            }
            let s = String::from_utf8_lossy(b);
            if let Some((k, v)) = s.split_once('=').filter(|(k, _)| !k.is_empty()) {
                out.push((k.to_string(), v.to_string()));
            }
            p = p.add(b.len() + 1);
        }
    }
    out
}

/// „regsvr32“, „regsvr32.exe“ oder ein Pfad darauf (z. B. C:\\Windows\\System32\\regsvr32.exe)
fn is_regsvr32(name: &str) -> bool {
    let base = name.trim_matches('"').rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
    base == "regsvr32" || base == "regsvr32.exe"
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn create_process(
    app: Option<String>,
    cmd: Option<String>,
    flags: u32,
    env: *const u8,
    cwd: Option<String>,
    si: *const u8,
    pi: *mut usize,
    inherit: bool,
) -> Bool {
    if pi.is_null() || (app.is_none() && cmd.is_none()) {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let cmdline = cmd.clone().unwrap_or_else(|| app.clone().unwrap_or_default());
    let exe_name = match &app {
        Some(a) => a.clone(),
        None => split_command_line(&cmdline).into_iter().next().unwrap_or_default(),
    };
    // regsvr32.exe gibt es nicht als Datei: eingebautes regsvr32 von nocta-run (KI-PE-037)
    let regsvr = find_exe(&exe_name).is_none() && is_regsvr32(&exe_name);
    let exe = match find_exe(&exe_name) {
        Some(e) => e,
        None if regsvr => PathBuf::from("--regsvr32"),
        None => {
            teb::set_last_error(ERROR_FILE_NOT_FOUND);
            return FALSE;
        }
    };
    let batch = !regsvr && is_batch(&exe);
    if !regsvr && !batch && !is_pe(&exe) {
        teb::set_last_error(ERROR_BAD_EXE_FORMAT);
        return FALSE;
    }
    let Ok(runner) = std::env::current_exe() else {
        teb::set_last_error(ERROR_FILE_NOT_FOUND);
        return FALSE;
    };
    let mut c = Command::new(runner);
    c.arg(&exe).args(split_command_line(&cmdline).into_iter().skip(1)).env(CMDLINE_ENV, &cmdline);
    if !env.is_null() {
        let block = read_env(env, flags & CREATE_UNICODE_ENVIRONMENT != 0);
        c.env_clear();
        // Woran nocta-pe selbst Laufwerk C:, Registry und Anzeige erkennt, bleibt erhalten, auch
        // wenn das Programm dem Kind eine eigene, knappe Umgebung mitgibt
        for (k, v) in std::env::vars_os() {
            let n = k.to_string_lossy();
            if n.starts_with("NOCTA_")
                || n.starts_with("XDG_")
                || matches!(&*n, "HOME" | "WAYLAND_DISPLAY" | "DBUS_SESSION_BUS_ADDRESS" | "PULSE_SERVER")
            {
                c.env(&k, v);
            }
        }
        c.envs(block).env(CMDLINE_ENV, &cmdline);
    }
    if AS_ADMIN.get() {
        c.env(super::security::ADMIN_ENV, "1");
    }
    if let Some((k, v)) = EXTRA_ENV.take() {
        c.env(k, v);
    }
    if let Some(d) = cwd.filter(|d| !d.is_empty()) {
        match paths::to_unix(&d) {
            Ok(p) if p.is_dir() => {
                c.current_dir(p);
            }
            _ => {
                teb::set_last_error(267); // ERROR_DIRECTORY
                return FALSE;
            }
        }
    }
    if let Some([i, o, e]) = read_startup(si).handles {
        for (h, set) in [(i, 0), (o, 1), (e, 2)] {
            // Windows prüft diese Handles nicht: Wer nur die Ausgabe umlenkt und den Rest leer
            // lässt (Office-Installer), bekommt trotzdem sein Kind, eben ohne diesen Strom.
            let s = stdio_for(h).unwrap_or_else(Stdio::null);
            match set {
                0 => c.stdin(s),
                1 => c.stdout(s),
                _ => c.stderr(s),
            };
        }
    }
    let inherited = match (inherit, flags & EXTENDED_STARTUPINFO_PRESENT != 0 && !si.is_null()) {
        (false, _) => Vec::new(),
        (true, true) => super::procmore::handle_list((si.add(STARTUPINFO_SIZE) as *const usize).read_unaligned())
            .unwrap_or_else(super::kernelmore::inheritable),
        (true, false) => super::kernelmore::inheritable(),
    };
    super::xproc::inherit(&mut c, &inherited);
    let gate = if flags & CREATE_SUSPENDED != 0 {
        match suspend_gate(&mut c) {
            Some(g) => Some(g),
            None => {
                teb::set_last_error(super::fs::errno_to_win_pub(super::fs::errno()));
                return FALSE;
            }
        }
    } else {
        c.env_remove(RESUME_ENV);
        None
    };
    let exit = exit_channel(&mut c);
    // Eigene Puffer leeren, sonst erscheinen sie nach der Ausgabe des Kindes
    super::stdio::flush_all();
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            teb::set_last_error(super::fs::errno_to_win_pub(e.raw_os_error().unwrap_or(libc::ENOENT)));
            return FALSE;
        }
    };
    let pid = child.id();
    if let Some((_, w)) = gate {
        SUSPENDED.lock().unwrap().push((pid, w));
    }
    super::jobs::child_started(pid);
    let hp = sync::new_process_object(pid);
    let ht = sync::new_process_object(pid);
    std::thread::spawn(move || {
        use std::os::unix::process::ExitStatusExt;
        // Erst nur auf das Ende warten: nach dem Abholen verschwinden die Prozesszeiten aus /proc.
        // SAFETY: waitid schreibt nur in die eigene Struktur; WNOWAIT lässt den Prozess abholbar
        unsafe {
            let mut si: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(libc::P_PID, child.id(), &mut si, libc::WEXITED | libc::WNOWAIT);
        }
        super::fsextra::remember_times(child.id());
        let code = match child.wait() {
            Ok(st) => match (st.code(), st.signal()) {
                (Some(c), _) => full_exit_code(exit.as_ref(), c) as u32,
                (None, Some(libc::SIGSEGV)) => 0xC000_0005, // STATUS_ACCESS_VIOLATION
                (None, Some(_)) => terminated_code(pid).unwrap_or(1),
                _ => 1,
            },
            Err(_) => 1,
        };
        SUSPENDED.lock().unwrap().retain(|s| s.0 != pid);
        super::jobs::process_ended(pid, code);
        sync::process_finished(hp, code);
        sync::process_finished(ht, code);
    });
    // PROCESS_INFORMATION: hProcess, hThread, dwProcessId, dwThreadId
    *pi = hp;
    *pi.add(1) = ht;
    *(pi.add(2) as *mut u32) = pid;
    *(pi.add(2) as *mut u32).add(1) = pid;
    TRUE
}

thread_local! {
    static AS_ADMIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static EXTRA_ENV: std::cell::Cell<Option<(&'static str, String)>> = const { std::cell::Cell::new(None) };
}
/// Prozesse, die `f` startet, laufen wie nach „Als Administrator ausführen“ (Verb „runas“, D-064)
pub(super) fn as_admin<R>(yes: bool, f: impl FnOnce() -> R) -> R {
    let before = AS_ADMIN.replace(yes);
    let r = f();
    AS_ADMIN.set(before);
    r
}

/// Der Prozess, den `f` startet, bekommt zusätzlich diese Umgebungsvariable
pub(super) fn with_env<R>(name: &'static str, value: &str, f: impl FnOnce() -> R) -> R {
    EXTRA_ENV.set(Some((name, value.into())));
    let r = f();
    EXTRA_ENV.set(None);
    r
}

/// Umgebungsvariable mit dem Deskriptor, über den ein Kind seinen vollen Exitcode meldet
const EXIT_ENV: &str = "NOCTA_PE_EXIT_FD";
/// Deskriptor aus `EXIT_ENV`, sonst -1
static EXIT_FD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Linux gibt vom Exitcode nur die unteren 8 Bit weiter, Windows alle 32 (msiexec meldet z. B.
/// 1603). Das Kind schreibt den vollen Wert deshalb in eine gemeinsame Speicherdatei.
pub(crate) fn exit_channel(c: &mut Command) -> Option<std::fs::File> {
    use std::os::unix::process::CommandExt;
    // SAFETY: gültiger Name; der neue Deskriptor gehört uns
    let fd = unsafe { libc::memfd_create(c"nocta-exit".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        c.env_remove(EXIT_ENV);
        return None;
    }
    c.env(EXIT_ENV, fd.to_string());
    // SAFETY: fcntl ist async-signal-sicher; nur dieses Kind erbt den Deskriptor
    unsafe {
        c.pre_exec(move || {
            libc::fcntl(fd, libc::F_SETFD, 0);
            Ok(())
        });
        Some(std::fs::File::from_raw_fd(fd))
    }
}

/// Voller Exitcode eines beendeten Kindes; `short` ist der Rest, den Linux meldet
pub(crate) fn full_exit_code(exit: Option<&std::fs::File>, short: i32) -> i32 {
    use std::os::unix::fs::FileExt;
    let mut b = [0u8; 4];
    let full = exit.and_then(|f| f.read_exact_at(&mut b, 0).ok()).map(|_| i32::from_le_bytes(b));
    // Nur glauben, was zum gemeldeten Rest passt
    full.filter(|f| f & 0xFF == short).unwrap_or(short)
}

/// Gegenstück im Kind: beim Prozessende den vollen Exitcode ablegen
pub fn report_exit_code() {
    extern "C" {
        fn on_exit(f: extern "C" fn(i32, *mut libc::c_void), arg: *mut libc::c_void) -> i32;
    }
    extern "C" fn write(code: i32, _: *mut libc::c_void) {
        note_exit_code(code);
    }
    let Some(fd) = std::env::var(EXIT_ENV).ok().and_then(|v| v.parse::<i32>().ok()) else { return };
    std::env::remove_var(EXIT_ENV);
    // SAFETY: geerbter Deskriptor, der an weitere Kinder nicht übergeht; on_exit (glibc) reicht
    // unserer Funktion den ungekürzten Exitcode
    unsafe {
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        EXIT_FD.store(fd, std::sync::atomic::Ordering::Relaxed);
        on_exit(write, std::ptr::null_mut());
    }
}

/// Vor `_exit` von Hand rufen, sonst über `on_exit`
pub(crate) fn note_exit_code(code: i32) {
    let fd = EXIT_FD.load(std::sync::atomic::Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: eigener Deskriptor, eigener Puffer
        unsafe { libc::pwrite(fd, code.to_le_bytes().as_ptr() as *const _, 4, 0) };
    }
}

/// Umgebungsvariable mit dem Deskriptor, auf dem ein angehalten gestartetes Kind wartet
const RESUME_ENV: &str = "NOCTA_PE_RESUME_FD";
/// Angehaltene Kinder (CREATE_SUSPENDED): PID und Schreibende der Startpipe
static SUSPENDED: std::sync::Mutex<Vec<(u32, OwnedFd)>> = std::sync::Mutex::new(Vec::new());

/// CREATE_SUSPENDED: Das Kind wartet in `wait_for_resume`, bis ResumeThread ein Byte schickt.
/// Liefert (Leseende, Schreibende); das Leseende muss bis nach dem Start offen bleiben.
unsafe fn suspend_gate(c: &mut Command) -> Option<(OwnedFd, OwnedFd)> {
    use std::os::unix::process::CommandExt;
    let mut fds = [0i32; 2];
    if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
        return None;
    }
    let r = fds[0];
    c.env(RESUME_ENV, r.to_string());
    // Nur dieses Kind erbt das Leseende; fcntl ist async-signal-sicher
    c.pre_exec(move || {
        libc::fcntl(r, libc::F_SETFD, 0);
        Ok(())
    });
    Some((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])))
}

/// Gegenstück im Kind, vor dem Laden des Programms. Endet der Elternprozess, ohne das Kind
/// fortzusetzen, endet auch das Kind.
pub fn wait_for_resume() {
    let Some(fd) = std::env::var(RESUME_ENV).ok().and_then(|v| v.parse::<i32>().ok()) else { return };
    std::env::remove_var(RESUME_ENV);
    let mut b = 0u8;
    // SAFETY: vom Elternprozess geerbter Deskriptor, eigener Puffer
    unsafe {
        while libc::read(fd, &mut b as *mut u8 as *mut _, 1) != 1 {
            if super::fs::errno() != libc::EINTR {
                std::process::exit(1);
            }
        }
        libc::close(fd);
    }
}

/// ResumeThread auf den Hauptthread eines Kindes: vorheriger Anhaltezähler (0 oder 1)
pub(crate) fn resume(pid: u32) -> u32 {
    let mut s = SUSPENDED.lock().unwrap();
    let Some(i) = s.iter().position(|e| e.0 == pid) else { return 0 };
    use std::io::Write;
    let _ = std::fs::File::from(s.remove(i).1).write_all(&[1]);
    1
}

/// Befehlszeile starten und auf das Ende warten (`system`); `None`, wenn nichts startet.
pub(crate) fn run_and_wait(cmd: &str) -> Option<i32> {
    let mut pi = [0usize; 3];
    // SAFETY: gültiger Puffer für PROCESS_INFORMATION, sonst nur NULL
    let ok = unsafe { create_process(None, Some(cmd.into()), 0, std::ptr::null(), None, std::ptr::null(), pi.as_mut_ptr(), false) };
    if ok == FALSE {
        return None;
    }
    sync::wait(&[pi[0]], false, u32::MAX);
    let code = sync::process_state(pi[0]).map_or(-1, |s| s.2 as i32);
    handles::close(pi[0]);
    handles::close(pi[1]);
    Some(code)
}

/// Programm für den eingebauten Installer starten; mit `wait` auf das Ende warten (sonst Rückgabe 0)
pub(crate) fn run(cmd: &str, cwd: Option<&str>, wait: bool) -> Option<u32> {
    run_for(cmd, cwd, wait.then_some(std::time::Duration::MAX))
}
/// Wie `run`, aber höchstens so lange warten. `None`: nicht gestartet oder nicht fertig geworden;
/// das Programm läuft dann weiter
pub(crate) fn run_for(cmd: &str, cwd: Option<&str>, wait: Option<std::time::Duration>) -> Option<u32> {
    let mut pi = [0usize; 3];
    let cwd = cwd.map(String::from);
    // SAFETY: gültiger Puffer für PROCESS_INFORMATION, sonst nur NULL
    let ok = unsafe { create_process(None, Some(cmd.into()), 0, std::ptr::null(), cwd, std::ptr::null(), pi.as_mut_ptr(), false) };
    if ok == FALSE {
        return None;
    }
    let code = match wait {
        None => Some(0),
        Some(t) => {
            // u32::MAX heißt unbegrenzt
            let done = sync::wait(&[pi[0]], false, t.as_millis().min(u32::MAX as u128) as u32) == 0;
            done.then(|| sync::process_state(pi[0]).map_or(1, |s| s.2))
        }
    };
    handles::close(pi[0]);
    handles::close(pi[1]);
    code
}

/// `system(NULL)`: Gibt es einen Befehlsinterpreter?
pub(crate) fn shell_available() -> i32 {
    1
}
/// Befehlszeile für `system` und `_popen`: läuft wie in der Microsoft-Laufzeit über cmd.exe
pub(crate) fn shell_command(cmd: &str) -> String {
    format!("cmd.exe /c {cmd}")
}

/// Exitcodes aus TerminateProcess (das Kind stirbt per SIGKILL und kann ihn nicht selbst melden).
static TERMINATED: std::sync::Mutex<Vec<(u32, u32)>> = std::sync::Mutex::new(Vec::new());
fn terminated_code(pid: u32) -> Option<u32> {
    TERMINATED.lock().unwrap().iter().find(|(p, _)| *p == pid).map(|(_, c)| *c)
}

unsafe fn opt_a(p: *const u8) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf8_lossy(super::cstr_bytes(p)).into_owned())
}
unsafe fn opt_w(p: *const u16) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(p, super::wstr_len(p))))
}

pub(crate) unsafe extern "win64" fn CreateProcessA(
    app: *const u8,
    cmd: *mut u8,
    _psa: usize,
    _tsa: usize,
    inherit: Bool,
    flags: u32,
    env: *const u8,
    cwd: *const u8,
    si: *const u8,
    pi: *mut usize,
) -> Bool {
    create_process(opt_a(app), opt_a(cmd), flags, env, opt_a(cwd), si, pi, inherit != 0)
}
pub(crate) unsafe extern "win64" fn CreateProcessW(
    app: *const u16,
    cmd: *mut u16,
    _psa: usize,
    _tsa: usize,
    inherit: Bool,
    flags: u32,
    env: *const u8,
    cwd: *const u16,
    si: *const u8,
    pi: *mut usize,
) -> Bool {
    create_process(opt_w(app), opt_w(cmd), flags, env, opt_w(cwd), si, pi, inherit != 0)
}

unsafe extern "win64" fn GetExitCodeProcess(h: usize, out: *mut u32) -> Bool {
    if h == usize::MAX {
        // eigener Prozess läuft noch
        if !out.is_null() {
            *out = STILL_ACTIVE;
        }
        return TRUE;
    }
    match sync::process_state(h) {
        Some((_, done, code)) if !out.is_null() => {
            *out = if done { code } else { STILL_ACTIVE };
            TRUE
        }
        _ => {
            teb::set_last_error(ERROR_INVALID_HANDLE);
            FALSE
        }
    }
}

/// Prozess beenden und den Exitcode vormerken
pub(super) fn kill_with(pid: u32, code: u32) {
    TERMINATED.lock().unwrap().push((pid, code));
    // SAFETY: kill ohne Speicherzugriff
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
}

/// Anders als bei ExitProcess erfahren die DLLs vom Ende nichts. Wer sich so selbst beendet, hat oft
/// schon halb aufgeräumt und verträgt keine Abmeldungen mehr (Office stürzt dabei ab).
extern "win64" fn TerminateProcess(h: usize, code: u32) -> Bool {
    if h == usize::MAX || GetProcessId(h) == std::process::id() {
        // SAFETY: beendet den Prozess sofort, danach läuft nichts mehr
        unsafe { libc::_exit(code as i32) }
    }
    let Some((pid, done, _)) = sync::process_state(h) else {
        teb::set_last_error(ERROR_INVALID_HANDLE);
        return FALSE;
    };
    if !done {
        kill_with(pid, code);
    }
    TRUE
}

pub(super) extern "win64" fn GetProcessId(h: usize) -> u32 {
    if h == usize::MAX {
        return unsafe { libc::getpid() as u32 };
    }
    sync::process_state(h).map_or(0, |s| s.0)
}

/// OpenProcess: Handle auf einen beliebigen laufenden Prozess (warten, PID, beenden). Das Ende
/// eines fremden Prozesses wird über pidfd erkannt; seinen Exitcode kann Linux nur dem
/// Elternprozess melden – GetExitCodeProcess liefert dann 0 (KI-PE-018).
extern "win64" fn OpenProcess(_access: u32, _inherit: Bool, pid: u32) -> usize {
    open(pid).unwrap_or_else(|| {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        0
    })
}

/// Prozess-Handle zu einer PID; None, wenn es den Prozess nicht gibt
pub(super) fn open(pid: u32) -> Option<usize> {
    if pid == std::process::id() {
        return sync::duplicate(sync::own_process_object());
    }
    if pid == 0 || !std::path::Path::new(&format!("/proc/{pid}")).exists() {
        return None;
    }
    let h = sync::new_process_object(pid);
    std::thread::spawn(move || {
        // SAFETY: pidfd_open/poll mit eigenen Argumenten; Fallback: /proc abfragen
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::c_int, 0) } as i32;
        if fd >= 0 {
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            while unsafe { libc::poll(&mut p, 1, -1) } < 0 {}
            unsafe { libc::close(fd) };
        } else {
            while std::path::Path::new(&format!("/proc/{pid}")).exists() {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        super::fsextra::remember_times(pid);
        sync::process_finished(h, terminated_code(pid).unwrap_or(0));
    });
    Some(h)
}

/// CreatePipe: anonyme Pipe, beide Enden als Handles.
unsafe extern "win64" fn CreatePipe(r: *mut usize, w: *mut usize, sa: usize, _size: u32) -> Bool {
    if r.is_null() || w.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let mut fds = [0i32; 2];
    if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
        teb::set_last_error(super::fs::errno_to_win_pub(std::io::Error::last_os_error().raw_os_error().unwrap_or(0)));
        return FALSE;
    }
    for (out, fd) in [(r, fds[0]), (w, fds[1])] {
        let h = handles::insert(Object::Fd { fd, owned: true });
        super::kernelmore::created(h, sa);
        crate::wow::put_ptr(out as *mut u8, h);
    }
    TRUE
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![CreateProcessA, CreateProcessW, GetExitCodeProcess, TerminateProcess, GetProcessId, OpenProcess, CreatePipe]
}

#[cfg(test)]
mod tests {
    use super::split_command_line as s;

    #[test]
    fn command_line_rules() {
        assert_eq!(s(r#"prog.exe a b"#), ["prog.exe", "a", "b"]);
        assert_eq!(s(r#""C:\Program Files\x.exe" "a b" c"#), [r"C:\Program Files\x.exe", "a b", "c"]);
        // Beispiele aus der Microsoft-Doku
        assert_eq!(s(r#"p "abc" d e"#), ["p", "abc", "d", "e"]);
        assert_eq!(s(r#"p a\\\b d"e f"g h"#), ["p", r"a\\\b", "de fg", "h"]);
        assert_eq!(s(r#"p a\\\"b c d"#), ["p", r#"a\"b"#, "c", "d"]);
        assert_eq!(s(r#"p a\\\\"b c" d e"#), ["p", r"a\\b c", "d", "e"]);
        assert_eq!(s(r#"p a"b"" c d"#), ["p", r#"ab" c d"#]);
        assert_eq!(s("   "), Vec::<String>::new());
    }
}
