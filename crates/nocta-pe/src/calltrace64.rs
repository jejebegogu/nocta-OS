//! NOCTA_PE_CALLTRACE für 64-Bit-Programme: Importe eingebauter DLLs (ohne C-Laufzeit, deren
//! Datenexporte nicht umgeleitet werden dürfen) laufen über eine Sprungstelle, die Name,
//! Thread, Rücksprungadresse und die ersten sechs Argumente protokolliert und dann unverändert zur
//! Funktion springt. Rückgabewerte erscheinen nicht (der Stapel bleibt unangetastet).

use std::sync::Mutex;

struct Stubs {
    page: usize,
    used: usize,
    names: Vec<String>,
}
static STUBS: Mutex<Stubs> = Mutex::new(Stubs { page: 0, used: 0, names: Vec::new() });
const STUB: usize = 128;

/// Eine Zeile Protokoll: nach stderr, bei `NOCTA_PE_CALLTRACE=/pfad` in die Datei `/pfad.<Prozessnummer>`. Das braucht es
/// bei Programmen, die die Ausgabe ihrer Kindprozesse selbst auswerten.
pub fn line(text: &str) {
    static FILE: std::sync::OnceLock<Option<std::fs::File>> = std::sync::OnceLock::new();
    let file = FILE.get_or_init(|| {
        let path = std::env::var("NOCTA_PE_CALLTRACE").ok().filter(|p| p.starts_with('/'))?;
        std::fs::File::create(format!("{path}.{}", std::process::id())).ok()
    });
    match file {
        Some(f) => drop(std::io::Write::write_all(&mut &*f, format!("{text}\n").as_bytes())),
        None => eprintln!("{text}"),
    }
}

pub fn enabled() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var_os("NOCTA_PE_CALLTRACE").is_some())
}

/// `NOCTA_PE_CALLTRACE=ring`: nichts schreiben, je Thread nur die letzten Aufrufe merken. Das ändert den Zeitablauf kaum;
/// [`dump_ring`] gibt sie aus, wenn das Programm sich abbricht.
pub fn ring_mode() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("NOCTA_PE_CALLTRACE").is_ok_and(|v| v == "ring"))
}

const RING: usize = 600;
/// Name (Index), Rücksprung, sechs Argumente
type Entry = [u64; 8];
thread_local! {
    static LAST: std::cell::RefCell<std::collections::VecDeque<Entry>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Text hinter einem Zeiger, soweit dort lesbar UTF-16 oder ASCII steht
fn text_at(p: u64) -> Option<String> {
    if p < 0x10000 {
        return None;
    }
    let mut b = [0u8; 120];
    crate::win::seh::read_safe(p as usize, &mut b)?;
    let plain = |c: &u16| (0x20..0x7F).contains(c);
    let wide: Vec<u16> = b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(plain).collect();
    let narrow: Vec<u16> = b.iter().map(|c| u16::from(*c)).take_while(plain).collect();
    let best = if wide.len() >= 3 { wide } else { narrow };
    (best.len() >= 4).then(|| String::from_utf16_lossy(&best))
}

/// Die letzten Aufrufe dieses Threads nach stderr (nur im Ringbetrieb)
pub fn dump_ring() {
    if !ring_mode() {
        return;
    }
    let last = LAST.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let names = STUBS.lock().unwrap().names.clone();
    for e in last {
        let args: Vec<String> = e[2..].iter().map(|a| text_at(*a).map_or(format!("{a:#x}"), |t| format!("{a:#x} {t:?}"))).collect();
        let name = names.get(e[0] as usize).map_or("?", String::as_str);
        eprintln!("nocta-pe/ring {} {name}({})", place(e[1]), args.join(", "));
    }
}

/// Codeadresse als Modul und Versatz
fn place(at: u64) -> String {
    match crate::modules::containing(at as usize) {
        Some(m) => format!("{}+{:#x}", m.name, at as usize - m.base),
        None => format!("{at:#x}"),
    }
}

/// Eine vom Programm ausgelöste Ausnahme mit Parametern und Aufrufkette (nur im Ringbetrieb)
pub fn raised(code: u32, params: &[u64], frames: &[u64]) {
    let args: Vec<String> = params.iter().map(|a| text_at(*a).map_or(format!("{a:#x}"), |t| format!("{a:#x} {t:?}"))).collect();
    let chain: Vec<String> = frames.iter().map(|f| place(*f)).collect();
    eprintln!("nocta-pe/raise {code:08X} ({})\n  {}", args.join(", "), chain.join("\n  "));
}

/// Von GetProcAddress gelieferte Funktion einer eingebauten DLL (nachgeladene Importe): im Ringbetrieb über eine
/// Sprungstelle, sonst unverändert
pub fn wrap_loaded(dll: impl FnOnce() -> String, name: &str, target: usize) -> usize {
    static KNOWN: Mutex<std::collections::BTreeMap<usize, usize>> = Mutex::new(std::collections::BTreeMap::new());
    if !ring_mode() {
        return target;
    }
    let dll = dll();
    if crate::loader::is_crt_dll(&dll) {
        return target;
    }
    *KNOWN.lock().unwrap().entry(target).or_insert_with(|| wrap(format!("{dll}!{name}"), target))
}

/// Protokolliert einen Aufruf; `regs` zeigt auf r9, r8, rdx, rcx, Rücksprung, Schattenraum, Arg 5, 6
extern "win64" fn log(index: usize, regs: *const u64) {
    // SAFETY: Sprungstelle übergibt ihren eigenen Stapelbereich (siehe wrap)
    let r = |k: usize| unsafe { regs.add(k).read() };
    if ring_mode() {
        let _ = LAST.try_with(|l| {
            let mut l = l.borrow_mut();
            if l.len() == RING {
                l.pop_front();
            }
            l.push_back([index as u64, r(4), r(3), r(2), r(1), r(0), r(9), r(10)]);
        });
        return;
    }
    let name = STUBS.lock().unwrap().names.get(index).cloned().unwrap_or_default();
    let thread = crate::win::sync::tid();
    line(&format!(
        "nocta-pe/call64 {thread} {:X} {name}({:#x}, {:#x}, {:#x}, {:#x}, {:#x}, {:#x})",
        r(4),
        r(3),
        r(2),
        r(1),
        r(0),
        r(9),
        r(10)
    ));
}

/// Sprungstelle für `target` mit Namen `name`
pub fn wrap(name: String, target: usize) -> usize {
    if crate::wow::calltrace_skip(&name) {
        return target;
    }
    let mut s = STUBS.lock().unwrap();
    if s.page == 0 || s.used + STUB > 4096 {
        // SAFETY: neue anonyme Seite nur für Sprungstellen
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                4096,
                libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if p == libc::MAP_FAILED {
            return target;
        }
        s.page = p as usize;
        s.used = 0;
    }
    let index = s.names.len();
    s.names.push(name);
    let mut c: Vec<u8> = Vec::with_capacity(STUB);
    c.extend_from_slice(&[0x51, 0x52, 0x41, 0x50, 0x41, 0x51]); // push rcx, rdx, r8, r9
    c.extend_from_slice(&[0x48, 0x83, 0xEC, 0x68]); // sub rsp, 0x68
    for (k, m) in [0x44u8, 0x4C, 0x54, 0x5C].iter().enumerate() {
        c.extend_from_slice(&[0xF3, 0x0F, 0x7F, *m, 0x24, 0x20 + 16 * k as u8]);
        // movdqu [rsp+..], xmmK
    }
    c.extend_from_slice(&[0x48, 0xB9]); // mov rcx, index
    c.extend_from_slice(&(index as u64).to_le_bytes());
    c.extend_from_slice(&[0x48, 0x8D, 0x54, 0x24, 0x68]); // lea rdx, [rsp+0x68]
    c.extend_from_slice(&[0x48, 0xB8]); // mov rax, log
    c.extend_from_slice(&(log as *const () as u64).to_le_bytes());
    c.extend_from_slice(&[0xFF, 0xD0]); // call rax
    for (k, m) in [0x44u8, 0x4C, 0x54, 0x5C].iter().enumerate() {
        c.extend_from_slice(&[0xF3, 0x0F, 0x6F, *m, 0x24, 0x20 + 16 * k as u8]);
        // movdqu xmmK, [rsp+..]
    }
    c.extend_from_slice(&[0x48, 0x83, 0xC4, 0x68]); // add rsp, 0x68
    c.extend_from_slice(&[0x41, 0x59, 0x41, 0x58, 0x5A, 0x59]); // pop r9, r8, rdx, rcx
    c.extend_from_slice(&[0x48, 0xB8]); // mov rax, target
    c.extend_from_slice(&(target as u64).to_le_bytes());
    c.extend_from_slice(&[0xFF, 0xE0]); // jmp rax
    assert!(c.len() <= STUB);
    let at = s.page + s.used;
    // SAFETY: eigene Seite, Platz geprüft
    unsafe { std::ptr::copy_nonoverlapping(c.as_ptr(), at as *mut u8, c.len()) };
    s.used += STUB;
    at
}
