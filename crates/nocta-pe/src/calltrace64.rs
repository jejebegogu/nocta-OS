//! NOCTA_PE_CALLTRACE für 64-Bit-Programme: Importe eingebauter DLLs (ohne C-Laufzeit, deren
//! Datenexporte nicht umgeleitet werden dürfen) laufen über eine Sprungstelle, die Name,
//! Rücksprungadresse und die ersten sechs Argumente protokolliert und dann unverändert zur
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

/// Protokolliert einen Aufruf; `regs` zeigt auf r9, r8, rdx, rcx, Rücksprung, Schattenraum, Arg 5, 6
extern "win64" fn log(index: usize, regs: *const u64) {
    // SAFETY: Sprungstelle übergibt ihren eigenen Stapelbereich (siehe wrap)
    let r = |k: usize| unsafe { regs.add(k).read() };
    let name = STUBS.lock().unwrap().names.get(index).cloned().unwrap_or_default();
    line(&format!("nocta-pe/call64 {:X} {name}({:#x}, {:#x}, {:#x}, {:#x}, {:#x}, {:#x})", r(4), r(3), r(2), r(1), r(0), r(9), r(10)));
}

/// Sprungstelle für `target` mit Namen `name`
pub fn wrap(name: String, target: usize) -> usize {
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
