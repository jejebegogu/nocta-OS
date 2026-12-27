//! Zaun um die Seitenprozesse von Electron- und CEF-Programmen.
//!
//! Chromiums Windows-Sandbox beruht auf eingeschränkten Token, Desktops und Eingriffen in ntdll, die
//! der Windows-Kern durchsetzt. Das kann nocta-pe nicht, und so zu tun, als gäbe es sie, wäre
//! gelogen. Electron darf deshalb ohne sie starten (ELECTRON_DISABLE_SANDBOX, von Electron so
//! vorgesehen), Programme mit CEF (Steam) oder einem ganzen Chrome (ChatGPT) bekommen --no-sandbox,
//! und Prozesse, die fremde Seiten anzeigen, sperrt Nocta selbst ein, bevor sie die erste Zeile
//! Programmcode ausführen: Landlock erlaubt nur Lesen von System und Programmordner, seccomp
//! verbietet Netzwerk, neue Programme und Eingriffe in andere Prozesse. Was eine Seite braucht,
//! bekommt sie wie unter Windows als Handle vom Hauptprozess; eigene Pipes legt sie in einem
//! getrennten Ordner an, in dem die Pipes anderer Programme nicht zu sehen sind.
//!
//! Quellen: Linux-Dokumentation zu Landlock (userspace-api/landlock) und seccomp(2), Electron-
//! Dokumentation zu Umgebungsvariablen und zur Sandbox.

use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Browser {
    Electron,
    /// Chromium Embedded Framework (Steam) oder ein ganzer Chrome (ChatGPT)
    Cef,
}

/// Welche Chromium-Laufzeit liegt neben der EXE?
fn browser(exe: &Path) -> Option<Browser> {
    let dir = exe.parent()?;
    if !dir.join("icudtl.dat").exists() {
        return None;
    }
    // ChatGPT bringt app.asar wie bei Electron mit, darunter liegt aber ein ganzer Chrome
    if ["libcef.dll", "chrome.dll"].iter().any(|n| dir.join(n).exists()) {
        return Some(Browser::Cef);
    }
    let r = dir.join("resources");
    ["app.asar", "app", "default_app.asar"].iter().any(|n| r.join(n).exists()).then_some(Browser::Electron)
}

/// Verlangt dieser Prozess einen Zaun? Electron gibt nur Seiten ohne eigenen Dateizugriff
/// --enable-sandbox mit; die übrigen (nodeIntegration) haben auch unter Windows alle Rechte. Bei CEF
/// ist jeder Seitenprozess eingesperrt.
fn needs_fence(kind: Browser, args: &[String]) -> bool {
    let has = |s: &str| args.iter().any(|a| a == s);
    has("--type=renderer") && (kind == Browser::Cef || has("--enable-sandbox"))
}

/// Programm aus der Familie von VS Code: Electron mit ausgepackter App samt product.json
fn vscode(exe: &Path) -> bool {
    exe.parent().is_some_and(|d| d.join("resources/app/product.json").exists())
}
/// Als reines Node gestartet (`code` in der Befehlszeile): kennt den Schalter nicht
fn as_node() -> bool {
    std::env::var_os("ELECTRON_RUN_AS_NODE").is_some()
}
/// Hauptprozess ohne --no-sandbox
fn lacks_switch(args: &[String]) -> bool {
    !args.iter().any(|a| a.starts_with("--type=") || a == "--no-sandbox")
}
fn without_sandbox(args: &mut Vec<String>) {
    args.push("--no-sandbox".into());
    // Startet ein Windows-Programm den Prozess, zählt die unveränderte Befehlszeile
    if let Ok(line) = std::env::var(crate::win::process::CMDLINE_ENV) {
        std::env::set_var(crate::win::process::CMDLINE_ENV, format!("{line} --no-sandbox"));
    }
}

/// Vor allem anderen in `main` aufrufen, solange der Prozess nur einen Thread hat: Beide Sperren
/// gelten nur für den aufrufenden Thread und alles, was er danach startet.
pub fn prepare(args: &mut Vec<String>) {
    let Some(exe) = args.iter().find(|a| !a.starts_with("--")).map(PathBuf::from) else { return };
    let Some(kind) = browser(&exe) else { return };
    match kind {
        // VS Code und seine Ableger rufen app.enableSandbox() auf, dann zählt die Umgebungsvariable nicht
        // mehr. Mit dem Schalter bleibt --enable-sandbox bei den Seitenprozessen und damit der Zaun.
        Browser::Electron if vscode(&exe) && !as_node() && lacks_switch(args) => without_sandbox(args),
        Browser::Electron if std::env::var_os("ELECTRON_DISABLE_SANDBOX").is_none() => {
            std::env::set_var("ELECTRON_DISABLE_SANDBOX", "1");
        }
        // CEF und Chrome kennen dafür nur den Schalter; Kindprozesse bekommen ihn vom Hauptprozess
        Browser::Cef if lacks_switch(args) => without_sandbox(args),
        _ => {}
    }
    if needs_fence(kind, args) {
        ACTIVE.store(true, Ordering::SeqCst);
        if let Err(e) = enclose(&exe) {
            eprintln!("nocta-pe: Seitenprozess läuft ohne Schutzzaun: {e}");
        }
    }
}

// ---- Landlock ----------------------------------------------------------------------------------

#[repr(C)]
struct RulesetAttr {
    fs: u64,
    net: u64,
    scoped: u64,
}
#[repr(C, packed)]
struct PathBeneath {
    allowed: u64,
    parent: i32,
}

const EXECUTE: u64 = 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
const READ: u64 = EXECUTE | READ_FILE | READ_DIR;

/// Datei anlegen, beschreiben, kürzen und entfernen, Socket anlegen: nur für eigene Pipes
const PIPES: u64 = READ_FILE | READ_DIR | 1 << 1 | 1 << 5 | 1 << 8 | 1 << 9 | 1 << 14;

static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Läuft dieser Prozess hinter dem Zaun?
pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

fn last(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

fn enclose(exe: &Path) -> Result<(), String> {
    // SAFETY: Abfrage der Version ohne Zeiger (LANDLOCK_CREATE_RULESET_VERSION)
    let abi = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, 0usize, 0usize, 1u32) };
    if abi < 1 {
        return Err(last("der Kernel kennt Landlock nicht"));
    }
    // Alle Rechte sperren, die diese Fassung kennt; unbekannte Bits lehnt der Kernel ab
    let attr = RulesetAttr {
        fs: match abi {
            1 => 0x1FFF,
            2 => 0x3FFF,
            3 | 4 => 0x7FFF,
            _ => 0xFFFF,
        },
        net: if abi >= 4 { 3 } else { 0 },    // TCP: bind, connect
        scoped: if abi >= 6 { 3 } else { 0 }, // abstrakte Unix-Sockets, Signale
    };
    // SAFETY: gültige Struktur; ältere Kernel nehmen sie an, solange die neuen Felder 0 sind
    let set = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &attr, std::mem::size_of::<RulesetAttr>(), 0u32) } as i32;
    if set < 0 {
        return Err(last("Landlock"));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let windows = crate::win::paths::to_unix("C:\\Windows").ok();
    let mut read: Vec<PathBuf> =
        ["/usr", "/lib", "/lib32", "/lib64", "/etc", "/sys/devices/system/cpu", "/proc/self"].map(PathBuf::from).into();
    read.extend(["meminfo", "cpuinfo", "stat", "loadavg", "sys"].map(|n| Path::new("/proc").join(n)));
    read.extend(["null", "zero", "random", "urandom"].map(|n| Path::new("/dev").join(n)));
    read.extend(home.iter().flat_map(|h| [h.join(".fonts"), h.join(".local/share/fonts")]));
    read.extend(exe.parent().map(Path::to_path_buf));
    read.extend(windows);
    read.push(crate::win::advapi32::dir());
    let pipes = crate::win::aio::fenced_pipe_dir();
    let mut result = Ok(());
    for (p, pipe) in read.into_iter().map(|p| (p, false)).chain(pipes.map(|p| (p, true))) {
        // Was es nicht gibt, braucht keine Erlaubnis
        let Ok(f) = std::fs::File::open(&p) else { continue };
        let dir = f.metadata().is_ok_and(|m| m.is_dir());
        let allowed = match (pipe, dir) {
            (true, _) => PIPES & attr.fs,
            (_, true) => READ,
            _ => READ & !READ_DIR,
        };
        let rule = PathBeneath { allowed, parent: f.as_raw_fd() };
        // SAFETY: Regel vom Typ LANDLOCK_RULE_PATH_BENEATH mit offenem Deskriptor
        if unsafe { libc::syscall(libc::SYS_landlock_add_rule, set, 1u32, &rule, 0u32) } != 0 {
            result = Err(last(&p.to_string_lossy()));
        }
    }
    // SAFETY: Nur Zahlen; no_new_privs verlangen Landlock und seccomp
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            result = Err(last("no_new_privs"));
        } else if libc::syscall(libc::SYS_landlock_restrict_self, set, 0u32) != 0 {
            result = Err(last("Landlock einschalten"));
        }
        libc::close(set);
    }
    result.and_then(|_| filter_syscalls())
}

// ---- seccomp -----------------------------------------------------------------------------------

/// Verbotene Systemaufrufe: neue Programme, andere Prozesse, Kernel-Schnittstellen
const DENIED: &[libc::c_long] = &[
    libc::SYS_execve,
    libc::SYS_execveat,
    libc::SYS_ptrace,
    libc::SYS_pidfd_getfd,
    libc::SYS_mount,
    libc::SYS_umount2,
    libc::SYS_pivot_root,
    libc::SYS_chroot,
    libc::SYS_unshare,
    libc::SYS_setns,
    libc::SYS_open_by_handle_at,
    libc::SYS_bpf,
    libc::SYS_perf_event_open,
    libc::SYS_userfaultfd,
    libc::SYS_io_uring_setup,
    libc::SYS_keyctl,
    libc::SYS_add_key,
    libc::SYS_request_key,
    libc::SYS_kexec_load,
    libc::SYS_init_module,
    libc::SYS_finit_module,
    libc::SYS_delete_module,
];

/// BPF-Programm: fremde Aufrufkonventionen und `DENIED` abweisen, Sockets nur als AF_UNIX
fn program() -> Vec<libc::sock_filter> {
    const AUDIT_ARCH_X86_64: u32 = 0xC000_003E;
    const X32: u32 = 0x4000_0000;
    const DENY: u32 = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
    let stmt = |code: u32, k: u32| libc::sock_filter { code: code as u16, jt: 0, jf: 0, k };
    let jump = |op: u32, k: u32, jt: u8, jf: u8| libc::sock_filter { code: (libc::BPF_JMP | op | libc::BPF_K) as u16, jt, jf, k };
    let load = |off: u32| stmt(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, off);
    let deny = || stmt(libc::BPF_RET | libc::BPF_K, DENY);
    // struct seccomp_data: nr @0, arch @4, args[0] @16
    let mut p = vec![load(4), jump(libc::BPF_JEQ, AUDIT_ARCH_X86_64, 1, 0), deny(), load(0), jump(libc::BPF_JGE, X32, 0, 1), deny()];
    for nr in DENIED {
        p.push(jump(libc::BPF_JEQ, *nr as u32, 0, 1));
        p.push(deny());
    }
    p.extend([
        jump(libc::BPF_JEQ, libc::SYS_socket as u32, 0, 3),
        load(16),
        jump(libc::BPF_JEQ, libc::AF_UNIX as u32, 1, 0),
        deny(),
        stmt(libc::BPF_RET | libc::BPF_K, libc::SECCOMP_RET_ALLOW),
    ]);
    p
}

fn filter_syscalls() -> Result<(), String> {
    let mut p = program();
    let prog = libc::sock_fprog { len: p.len() as u16, filter: p.as_mut_ptr() };
    // SAFETY: gültiges Programm; der Kernel prüft und kopiert es
    let r = unsafe { libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &prog as *const libc::sock_fprog) };
    if r != 0 {
        return Err(last("seccomp"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{browser, lacks_switch, needs_fence, vscode, Browser};
    use std::path::Path;

    #[test]
    fn finds_browsers_and_their_pages() {
        let dir = std::env::temp_dir().join(format!("nocta-zaun-art-{}", std::process::id()));
        let exe = dir.join("app.exe");
        std::fs::create_dir_all(dir.join("resources")).unwrap();
        std::fs::write(dir.join("libcef.dll"), "").unwrap();
        assert_eq!(browser(&exe), None, "ohne icudtl.dat ist es kein Chromium");
        std::fs::write(dir.join("icudtl.dat"), "").unwrap();
        assert_eq!(browser(&exe), Some(Browser::Cef));
        std::fs::write(dir.join("resources/app.asar"), "").unwrap();
        std::fs::remove_file(dir.join("libcef.dll")).unwrap();
        assert_eq!(browser(&exe), Some(Browser::Electron));
        assert!(!vscode(&exe));
        std::fs::create_dir_all(dir.join("resources/app")).unwrap();
        std::fs::write(dir.join("resources/app/product.json"), "{}").unwrap();
        assert!(vscode(&exe));
        std::fs::write(dir.join("chrome.dll"), "").unwrap();
        assert_eq!(browser(&exe), Some(Browser::Cef), "ChatGPT: app.asar über einem ganzen Chrome");
        std::fs::remove_dir_all(dir).unwrap();

        let args = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert!(needs_fence(Browser::Cef, &args("app.exe --type=renderer --no-sandbox")));
        assert!(!needs_fence(Browser::Electron, &args("app.exe --type=renderer")));
        assert!(needs_fence(Browser::Electron, &args("app.exe --type=renderer --enable-sandbox")));
        assert!(!needs_fence(Browser::Cef, &args("app.exe --type=gpu-process")));
        assert!(lacks_switch(&args("code.exe --new-window")));
        assert!(!lacks_switch(&args("code.exe --type=renderer")));
        assert!(!lacks_switch(&args("code.exe --no-sandbox")));
    }

    /// Der Zaun gilt für einen Thread und alles darunter, der Testprozess selbst bleibt frei
    #[test]
    fn fence_keeps_files_network_and_programs_out() {
        // SAFETY: Abfrage der Version ohne Zeiger
        if unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, 0usize, 0usize, 1u32) } < 4 {
            eprintln!("ÜBERSPRUNGEN: Kernel ohne Landlock ABI 4");
            return;
        }
        let dir = std::env::temp_dir().join(format!("nocta-zaun-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("programm")).unwrap();
        std::fs::write(dir.join("geheim"), "x").unwrap();
        std::fs::write(dir.join("programm/seite"), "x").unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let d = dir.clone();
        std::thread::spawn(move || {
            super::enclose(&d.join("programm/app.exe")).unwrap();
            assert!(std::fs::read(d.join("programm/seite")).is_ok(), "Programmordner lesen");
            assert!(std::fs::read("/etc/passwd").is_ok(), "System lesen");
            assert!(std::fs::read(d.join("geheim")).is_err(), "fremde Datei lesen");
            assert!(std::fs::write(d.join("programm/neu"), "x").is_err(), "schreiben");
            assert!(std::net::TcpStream::connect(addr).is_err(), "Netzwerk");
            assert!(std::net::UdpSocket::bind("127.0.0.1:0").is_err(), "UDP");
            assert!(std::process::Command::new("/bin/true").status().is_err(), "Programme starten");
            assert!(std::os::unix::net::UnixStream::pair().is_ok(), "Sockets im eigenen Prozess");
        })
        .join()
        .unwrap();
        assert!(std::net::TcpStream::connect(addr).is_ok(), "nur der Thread ist eingesperrt");
        assert!(!Path::new(&dir.join("programm/neu")).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
