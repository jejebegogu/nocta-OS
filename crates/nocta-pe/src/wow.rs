//! 32-Bit-Windows-Programme im Kompatibilitätsmodus der CPU (D-030).
//!
//! Ein PE32-Programm läuft im selben 64-Bit-Prozess: Sein Code wird mit dem 32-Bit-Codesegment
//! des Linux-Kernels (0x23) ausgeführt, nocta-pe selbst im 64-Bit-Segment (0x33). Übergänge:
//!
//! - **32 → 64 (API-Aufrufe):** Jeder Import zeigt auf eine kleine Sprungstelle
//!   (`mov eax, Index; jmp far 0x33:verteiler`). Der Verteiler sichert die Register, holt die
//!   FS-Basis von Rust (glibc-TLS) zurück, ruft [`dispatch`] auf dem 32-Bit-Stapel auf und kehrt
//!   per `retfq` zurück; bei stdcall räumt er die Argumente ab.
//! - **64 → 32 (Rückrufe):** [`call32`] legt die Argumente auf den 32-Bit-Stapel des Threads,
//!   lädt FS mit dem TEB32-Selektor und springt per `retfq` hinein; die Rücksprungadresse ist
//!   eine 32-Bit-Sprungstelle zurück in den 64-Bit-Modus.
//!
//! Alles, was das Programm zu sehen bekommt, liegt unter 2 GiB: Image, Stapel, TEB32/PEB32,
//! Sprungstellen und – über den globalen Allokator [`Alloc`] – aller Speicher, den nocta-pe
//! nach [`activate`] anlegt. Darum dürfen 32-Bit-Argumente vorzeichenerweitert werden.
//!
//! Quellen: Intel/AMD-Handbücher (Kompatibilitätsmodus, Fernsprünge, Segmentregister), Linux
//! (modify_ldt, arch_prctl), Microsoft-Dokumentation zu TEB/PEB und den x86-Aufrufkonventionen.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;

mod sigs {
    include!(concat!(env!("OUT_DIR"), "/sigs32.rs"));
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Läuft ein 32-Bit-Programm?
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

// ---- Speicher unter 2 GiB --------------------------------------------------------------------

/// Obergrenze des für 32-Bit-Programme sichtbaren Adressraums (ohne LARGE_ADDRESS_AWARE)
pub const LIMIT: usize = 0x8000_0000;
const GRANULARITY: usize = 0x10000;
static CURSOR: AtomicUsize = AtomicUsize::new(0x1000_0000);

/// Anonymen Speicher unter 2 GiB abbilden. Benutzt nur Systemaufrufe (kein Heap), weil der
/// Allokator selbst darauf aufbaut.
pub fn low_map(size: usize, prot: i32) -> Option<usize> {
    let size = (size + GRANULARITY - 1) & !(GRANULARITY - 1);
    let start = CURSOR.load(Ordering::Relaxed);
    // Erst ab dem Zeiger aufwärts, dann von unten bis zum Zeiger
    for (lo, hi) in [(start, LIMIT), (GRANULARITY * 16, start)] {
        let mut at = lo;
        while at + size <= hi {
            // SAFETY: MAP_FIXED_NOREPLACE überschreibt keine bestehende Abbildung
            let p =
                unsafe { libc::mmap(at as *mut _, size, prot, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED_NOREPLACE, -1, 0) };
            if p != libc::MAP_FAILED {
                if p as usize == at {
                    CURSOR.store(at + size, Ordering::Relaxed);
                    return Some(at);
                }
                // Alter Kernel ohne FIXED_NOREPLACE: woanders gelandet
                // SAFETY: eben abgebildet
                unsafe { libc::munmap(p, size) };
            }
            at += GRANULARITY;
        }
    }
    None
}

/// Systemspeicher für dlmalloc: unter 2 GiB
struct LowSys;

// SAFETY: Regionen kommen frisch aus mmap und werden nur über munmap zurückgegeben
unsafe impl dlmalloc::Allocator for LowSys {
    fn alloc(&self, size: usize) -> (*mut u8, usize, u32) {
        match low_map(size, libc::PROT_READ | libc::PROT_WRITE) {
            Some(p) => (p as *mut u8, (size + GRANULARITY - 1) & !(GRANULARITY - 1), 0),
            None => (std::ptr::null_mut(), 0, 0),
        }
    }
    fn remap(&self, _ptr: *mut u8, _old: usize, _new: usize, _can_move: bool) -> *mut u8 {
        std::ptr::null_mut()
    }
    fn free_part(&self, ptr: *mut u8, old: usize, new: usize) -> bool {
        // SAFETY: Teil einer eigenen Region
        unsafe { libc::munmap(ptr.add(new) as *mut _, old - new) == 0 }
    }
    fn free(&self, ptr: *mut u8, size: usize) -> bool {
        // SAFETY: eigene Region
        unsafe { libc::munmap(ptr as *mut _, size) == 0 }
    }
    fn can_release_part(&self, _flags: u32) -> bool {
        true
    }
    fn allocates_zeros(&self) -> bool {
        true
    }
    fn page_size(&self) -> usize {
        4096
    }
}

static LOW: Mutex<dlmalloc::Dlmalloc<LowSys>> = Mutex::new(dlmalloc::Dlmalloc::new_with_allocator(LowSys));

/// Globaler Allokator von nocta-run: vor [`activate`] der System-Allokator, danach Speicher unter
/// 2 GiB. Freigegeben wird nach Adresse (glibc liefert nie Adressen unter 2 GiB, siehe D-030).
pub struct Alloc;

// SAFETY: Leitet an System bzw. dlmalloc weiter; die Zuordnung beim Freigeben ist eindeutig.
unsafe impl GlobalAlloc for Alloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if active() {
            LOW.lock().unwrap().malloc(l.size(), l.align())
        } else {
            System.alloc(l)
        }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if active() {
            LOW.lock().unwrap().calloc(l.size(), l.align())
        } else {
            System.alloc_zeroed(l)
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if (p as usize) < LIMIT {
            LOW.lock().unwrap().free(p, l.size(), l.align())
        } else {
            System.dealloc(p, l)
        }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        if (p as usize) < LIMIT {
            LOW.lock().unwrap().realloc(p, l.size(), l.align(), new)
        } else if active() {
            // Hoher Block aus der Zeit vor dem Umschalten: nach unten umziehen
            let n = LOW.lock().unwrap().malloc(new, l.align());
            if !n.is_null() {
                std::ptr::copy_nonoverlapping(p, n, l.size().min(new));
                System.dealloc(p, l);
            }
            n
        } else {
            System.realloc(p, l, new)
        }
    }
}

// ---- Maschinencode für die Übergänge ---------------------------------------------------------

const CS32: u8 = 0x23;
const CS64: u16 = 0x33;
const DS: u8 = 0x2B;
/// Eigener Platz im TEB32 (zweite Seite): FS-Basis des 64-Bit-Codes dieses Threads
pub const TEB_FSBASE64: usize = 0x1000;
/// errno der C-Laufzeit für diesen Thread (TEB32, zweite Seite)
pub const TEB_ERRNO: usize = 0x1010;
/// eax beim Eintritt in bestimmte Sprungstellen (FuncInfo für __CxxFrameHandler3)
pub const TEB_EAX: usize = 0x1020;

struct Code {
    /// 64-Bit: Einsprung des Verteilers (Ziel der Fernsprünge aus den Sprungstellen)
    dispatch64: u32,
    /// SysV-Funktion call32(f, args, n, stack, fs_sel) -> u64
    call32: usize,
    /// Signalhandler-Einstieg: stellt die 64-Bit-FS-Basis her, ruft seh::on_signal
    sig_entry: usize,
    /// Dasselbe für suspend::on_suspend
    suspend_entry: usize,
    /// 64-Bit-Einstieg nach einer Ausnahme im 32-Bit-Code (rdi = Record, rsi = Kontext)
    exc_entry: usize,
    /// SysV-Funktion restore32(ctx, fs_sel) -> !: setzt einen CONTEXT (x86) fort
    restore32: usize,
    /// 32-Bit-Hilfe call_ebp(f, ebp)
    call_ebp: u32,
    /// 32-Bit-Hilfen für thiscall mit einem bzw. keinem Argument
    thiscall1: u32,
    thiscall0: u32,
}
static CODE: std::sync::OnceLock<Code> = std::sync::OnceLock::new();

struct Asm(Vec<u8>);
impl Asm {
    fn b(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }
    fn d(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn q(&mut self, v: u64) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn here(&self) -> usize {
        self.0.len()
    }
    /// FS-Basis des 64-Bit-Codes wiederherstellen; FS zeigt noch auf den TEB32 (dort steht sie).
    /// Zerstört rax, rcx (und bei Systemaufruf rdi, rsi, r11).
    fn restore_fs64(&mut self, fsgsbase: bool) -> &mut Self {
        self.b(&[0x64, 0x48, 0x8B, 0x04, 0x25]).d(TEB_FSBASE64 as u32); // mov rax, fs:[0x1000]
        self.b(&[0x31, 0xC9]); // xor ecx, ecx
        self.b(&[0x8E, 0xE1]); // mov fs, ecx
        if fsgsbase {
            self.b(&[0xF3, 0x48, 0x0F, 0xAE, 0xD0]) // wrfsbase rax
        } else {
            self.b(&[0x48, 0x89, 0xC6]); // mov rsi, rax
            self.b(&[0xBF]).d(0x1002); // mov edi, ARCH_SET_FS
            self.b(&[0xB8]).d(158); // mov eax, SYS_arch_prctl
            self.b(&[0x0F, 0x05]) // syscall
        }
    }
    /// ds = es = 0x2b (Linux-Benutzerdatensegment; im 32-Bit-Modus nötig, im 64-Bit-Modus egal)
    fn data_segments(&mut self) -> &mut Self {
        self.b(&[0xB9]).d(DS as u32); // mov ecx, 0x2b
        self.b(&[0x8E, 0xD9]); // mov ds, ecx
        self.b(&[0x8E, 0xC1]) // mov es, ecx
    }
}

/// Baut die Übergangsstücke in eine Seite unter 2 GiB.
fn build_code() -> Code {
    // SAFETY: getauxval hat keine Vorbedingungen; HWCAP2_FSGSBASE = Bit 1
    let fsgsbase = unsafe { libc::getauxval(libc::AT_HWCAP2) } & 2 != 0;
    let page = low_map(4096, libc::PROT_READ | libc::PROT_WRITE).expect("nocta-pe: kein Speicher unter 2 GiB für 32-Bit-Übergänge");
    let mut a = Asm(Vec::new());

    // ---- Verteiler (64 Bit). Eingang: eax = Index, [esp] = Rücksprung, Argumente darüber.
    let dispatch64 = a.here();
    a.b(&[0x89, 0xE4]); // mov esp, esp  (obere Hälfte nach dem Moduswechsel undefiniert)
    a.b(&[0x56, 0x57]); // push rsi; push rdi  (im 32-Bit-ABI zu erhalten, in SysV nicht)
    a.b(&[0x53, 0x55]); // push rbx; push rbp  (nur für den Rahmen: Kontext für RaiseException/SEH)
    a.b(&[0x49, 0x8C, 0xE5]); // mov r13, fs  (Selektor merken)
    a.b(&[0x41, 0x89, 0xC6]); // mov r14d, eax (Index)
    a.restore_fs64(fsgsbase);
    a.b(&[0x48, 0x89, 0xE7]); // mov rdi, rsp  (Rahmen)
    a.b(&[0x44, 0x89, 0xF6]); // mov esi, r14d
    a.b(&[0x49, 0x89, 0xE4]); // mov r12, rsp
    a.b(&[0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    a.b(&[0x48, 0xB8]).q(dispatch as *const () as usize as u64); // mov rax, dispatch
    a.b(&[0xFF, 0xD0]); // call rax   → rax = Wert, rdx = Abräumen | Art << 16
    a.b(&[0x4C, 0x89, 0xE4]); // mov rsp, r12
    a.b(&[0x41, 0x8E, 0xE5]); // mov fs, r13d
    a.b(&[0x49, 0x89, 0xC4]); // mov r12, rax  (data_segments zerstört rcx)
    a.data_segments();
    a.b(&[0x4C, 0x89, 0xE0]); // mov rax, r12
    a.b(&[0x5D, 0x5B]); // pop rbp; pop rbx
    a.b(&[0x5F, 0x5E]); // pop rdi; pop rsi
                        // Gleitkomma-Rückgabe über x87 (32-Bit-ABI): Bit 16 double, Bit 17 float
    a.b(&[0xF7, 0xC2]).d(0x10000); // test edx, 0x10000
    a.b(&[0x74, 0x05]); // jz +5
    a.b(&[0x50, 0xDD, 0x04, 0x24, 0x58]); // push rax; fld qword [rsp]; pop rax
    a.b(&[0xF7, 0xC2]).d(0x20000); // test edx, 0x20000
    a.b(&[0x74, 0x05]); // jz +5
    a.b(&[0x50, 0xD9, 0x04, 0x24, 0x58]); // push rax; fld dword [rsp]; pop rax
    a.b(&[0x0F, 0xB7, 0xD2]); // movzx edx, dx  (Bytes zum Abräumen)
    a.b(&[0x8B, 0x0C, 0x24]); // mov ecx, [rsp]  (Rücksprung)
    a.b(&[0x48, 0x8D, 0x64, 0x14, 0x04]); // lea rsp, [rsp+rdx+4]
    a.b(&[0x48, 0x89, 0xC2]); // mov rdx, rax
    a.b(&[0x48, 0xC1, 0xEA, 0x20]); // shr rdx, 32  (edx:eax für 64-Bit-Rückgaben)
    a.b(&[0x6A, CS32]); // push 0x23
    a.b(&[0x51]); // push rcx
    a.b(&[0x48, 0xCB]); // retfq

    // ---- call32 (64 Bit, SysV): rdi = f, rsi = args, rdx = n, rcx = Stapel, r8 = FS-Selektor
    let call32 = a.here();
    a.b(&[0x53, 0x55, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57]); // push rbx, rbp, r12–r15
    a.b(&[0x49, 0x89, 0xE4]); // mov r12, rsp
    a.b(&[0x41, 0x89, 0xFF]); // mov r15d, edi (Ziel)
    a.b(&[0x48, 0x89, 0xE0]); // mov rax, rsp
    a.b(&[0x48, 0xC1, 0xE8, 0x20]); // shr rax, 32
    a.b(&[0x74, 0x03]); // jz +3  (schon auf dem 32-Bit-Stapel: weiter darauf)
    a.b(&[0x48, 0x89, 0xCC]); // mov rsp, rcx
    a.b(&[0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    a.b(&[0x48, 0x83, 0xEC, 0x10]); // sub rsp, 16
    a.b(&[0x4C, 0x89, 0x24, 0x24]); // mov [rsp], r12
    a.b(&[0x48, 0x89, 0xE5]); // mov rbp, rsp  (der 32-Bit-Code erhält ebp)
    a.b(&[0x48, 0x8D, 0x04, 0x95]).d(0); // lea rax, [rdx*4]
    a.b(&[0x48, 0x29, 0xC4]); // sub rsp, rax
    a.b(&[0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    a.b(&[0x48, 0x89, 0xE7]); // mov rdi, rsp
    a.b(&[0x48, 0x89, 0xD1]); // mov rcx, rdx
    a.b(&[0xFC, 0xF3, 0xA5]); // cld; rep movsd
    a.b(&[0x48, 0x83, 0xEC, 0x04]); // sub rsp, 4
    let ret_patch = a.here() + 3;
    a.b(&[0xC7, 0x04, 0x24]).d(0); // mov dword [rsp], ret32 (unten eingesetzt)
    a.data_segments();
    a.b(&[0x41, 0x8E, 0xE0]); // mov fs, r8d
    a.b(&[0x6A, CS32]); // push 0x23
    a.b(&[0x41, 0x57]); // push r15
    a.b(&[0x48, 0xCB]); // retfq

    // ---- call_ebp (32 Bit, cdecl): call_ebp(f, ebp) ruft f mit gesetztem ebp auf (Filter- und
    // __finally-Blöcke der MSVC-Ausnahmebehandlung greifen über ebp auf ihren Rahmen zu)
    let call_ebp = a.here();
    a.b(&[0x55, 0x53, 0x56, 0x57]); // push ebp, ebx, esi, edi
    a.b(&[0x8B, 0x44, 0x24, 0x14]); // mov eax, [esp+20]
    a.b(&[0x8B, 0x6C, 0x24, 0x18]); // mov ebp, [esp+24]
    a.b(&[0xFF, 0xD0]); // call eax
    a.b(&[0x5F, 0x5E, 0x5B, 0x5D, 0xC3]); // pop edi, esi, ebx, ebp; ret

    // ---- thiscall1 (32 Bit, cdecl): thiscall1(f, this, arg) – Kopierkonstruktor
    let thiscall1 = a.here();
    a.b(&[0x8B, 0x44, 0x24, 0x04]); // mov eax, [esp+4]
    a.b(&[0x8B, 0x4C, 0x24, 0x08]); // mov ecx, [esp+8]
    a.b(&[0xFF, 0x74, 0x24, 0x0C]); // push dword [esp+12]
    a.b(&[0xFF, 0xD0, 0xC3]); // call eax; ret  (thiscall räumt sein Argument selbst ab)
                              // ---- thiscall0 (32 Bit, cdecl): thiscall0(f, this) – Destruktor
    let thiscall0 = a.here();
    a.b(&[0x8B, 0x44, 0x24, 0x04]); // mov eax, [esp+4]
    a.b(&[0x8B, 0x4C, 0x24, 0x08]); // mov ecx, [esp+8]
    a.b(&[0xFF, 0xD0, 0xC3]); // call eax; ret

    // ---- ret32 (32 Bit): zurück in den 64-Bit-Modus
    let ret32 = a.here();
    let back64_patch = a.here() + 1;
    a.b(&[0xEA]).d(0).b(&CS64.to_le_bytes()); // jmp far 0x33:back64

    // ---- back64 (64 Bit)
    let back64 = a.here();
    a.b(&[0x89, 0xED]); // mov ebp, ebp
    a.b(&[0x48, 0x8B, 0x65, 0x00]); // mov rsp, [rbp]
    a.b(&[0x41, 0x89, 0xC4]); // mov r12d, eax
    a.b(&[0x41, 0x89, 0xD5]); // mov r13d, edx
    a.restore_fs64(fsgsbase);
    a.b(&[0x44, 0x89, 0xE0]); // mov eax, r12d
    a.b(&[0x49, 0xC1, 0xE5, 0x20]); // shl r13, 32
    a.b(&[0x4C, 0x09, 0xE8]); // or rax, r13
    a.b(&[0x41, 0x5F, 0x41, 0x5E, 0x41, 0x5D, 0x41, 0x5C, 0x5D, 0x5B]); // pop r15 … rbx
    a.b(&[0xC3]); // ret

    // ---- sig_entry (64 Bit, vom Kernel gerufen): rdi = Signal, rsi = siginfo, rdx = ucontext.
    // Kam das Signal aus dem 32-Bit-Code, zeigt FS (LDT-Selektor) noch auf den TEB32: erst die
    // FS-Basis des Rust-Codes herstellen, danach den Selektor wieder laden.
    let mut signal_entry = |handler: usize| {
        let start = a.here();
        a.b(&[0x53, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56]); // push rbx, r12, r13, r14
        a.b(&[0x48, 0x83, 0xEC, 0x08]); // sub rsp, 8
        a.b(&[0x49, 0x89, 0xFC, 0x49, 0x89, 0xF5, 0x49, 0x89, 0xD6]); // mov r12, rdi; mov r13, rsi; mov r14, rdx
        a.b(&[0x8C, 0xE3]); // mov ebx, fs
        a.b(&[0xF6, 0xC3, 0x04]); // test bl, 4  (LDT-Selektor = unser TEB32)
        let j1 = a.here();
        a.b(&[0x74, 0x00]); // jz .call (unten eingesetzt)
        a.restore_fs64(fsgsbase);
        let call_at = a.here();
        a.0[j1 + 1] = (call_at - (j1 + 2)) as u8;
        a.b(&[0x4C, 0x89, 0xE7, 0x4C, 0x89, 0xEE, 0x4C, 0x89, 0xF2]); // mov rdi, r12; mov rsi, r13; mov rdx, r14
        a.b(&[0x48, 0xB8]).q(handler as u64); // mov rax, handler
        a.b(&[0xFF, 0xD0]); // call rax
        a.b(&[0xF6, 0xC3, 0x04]); // test bl, 4
        a.b(&[0x74, 0x02]); // jz +2
        a.b(&[0x8E, 0xE3]); // mov fs, ebx  (Basis wieder TEB32)
        a.b(&[0x48, 0x83, 0xC4, 0x08]); // add rsp, 8
        a.b(&[0x41, 0x5E, 0x41, 0x5D, 0x41, 0x5C, 0x5B]); // pop r14, r13, r12, rbx
        a.b(&[0xC3]); // ret
        start
    };
    let sig_entry = signal_entry(crate::win::seh::on_signal as *const () as usize);
    let suspend_entry = signal_entry(crate::win::suspend::on_suspend as *const () as usize);

    // ---- exc_entry (64 Bit): Fortsetzung nach dem Signal, FS zeigt auf den TEB32
    let exc_entry = a.here();
    a.b(&[0x49, 0x89, 0xFC, 0x49, 0x89, 0xF5]); // mov r12, rdi; mov r13, rsi
    a.restore_fs64(fsgsbase);
    a.b(&[0x4C, 0x89, 0xE7, 0x4C, 0x89, 0xEE]); // mov rdi, r12; mov rsi, r13
    a.b(&[0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    a.b(&[0x48, 0xB8]).q(crate::win::seh32::exception32 as *const () as usize as u64); // mov rax, exception32
    a.b(&[0xFF, 0xD0]); // call rax
    a.b(&[0x0F, 0x0B]); // ud2 (kehrt nie zurück)

    // ---- restore32 (64 Bit, SysV): rdi = CONTEXT (x86), esi = FS-Selektor, rdx = FXSAVE-Bereich
    // (16-Byte-ausgerichtet) oder 0 → Gleitkomma-/SSE-Zustand laden, iretq in 32 Bit
    let restore32 = a.here();
    a.b(&[0x48, 0x85, 0xD2, 0x74, 0x03]); // test rdx, rdx; jz +3
    a.b(&[0x0F, 0xAE, 0x0A]); // fxrstor [rdx] (32-Bit-Format, wie im x86-CONTEXT)
    a.b(&[0x49, 0x89, 0xFF]); // mov r15, rdi
    a.b(&[0x89, 0xF0, 0x8E, 0xE0]); // mov eax, esi; mov fs, eax
    a.data_segments();
    a.b(&[0x6A, DS]); // push 0x2b (SS)
    let ld = |a: &mut Asm, modrm: u8, off: u32| {
        a.b(&[0x41, 0x8B, modrm]).d(off);
    };
    ld(&mut a, 0x87, 196); // mov eax, [r15+Esp]
    a.b(&[0x50]); // push rax
    ld(&mut a, 0x87, 192); // EFlags
    a.b(&[0x50]);
    a.b(&[0x6A, CS32]); // push 0x23
    ld(&mut a, 0x87, 184); // Eip
    a.b(&[0x50]);
    ld(&mut a, 0xBF, 156); // edi
    ld(&mut a, 0xB7, 160); // esi
    ld(&mut a, 0x9F, 164); // ebx
    ld(&mut a, 0x97, 168); // edx
    ld(&mut a, 0x8F, 172); // ecx
    ld(&mut a, 0xAF, 180); // ebp
    ld(&mut a, 0x87, 176); // eax
    a.b(&[0x48, 0xCF]); // iretq

    let mut code = a.0;
    code[ret_patch..ret_patch + 4].copy_from_slice(&((page + ret32) as u32).to_le_bytes());
    code[back64_patch..back64_patch + 4].copy_from_slice(&((page + back64) as u32).to_le_bytes());
    assert!(code.len() <= 4096);
    // SAFETY: eigene Seite, danach nur noch ausführbar
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
        libc::mprotect(page as *mut _, 4096, libc::PROT_READ | libc::PROT_EXEC);
    }
    Code {
        dispatch64: (page + dispatch64) as u32,
        call32: page + call32,
        sig_entry: page + sig_entry,
        suspend_entry: page + suspend_entry,
        exc_entry: page + exc_entry,
        restore32: page + restore32,
        call_ebp: (page + call_ebp) as u32,
        thiscall1: (page + thiscall1) as u32,
        thiscall0: (page + thiscall0) as u32,
    }
}

// ---- Sprungstellen und Verteiler -------------------------------------------------------------

#[derive(Clone)]
enum Target {
    /// win64-Funktion mit Argumentarten und Rückgabeart
    Func { addr: usize, args: &'static [u8], ret: u8, stdcall: bool },
    /// printf & Co.: feste Argumente + Zeiger auf den Rest (32-Bit-va_list)
    Variadic { imp: usize, fixed: usize },
    /// Nicht (für 32 Bit) verfügbar: klarer Abbruch beim Aufruf
    Missing(String),
}

struct Thunks {
    targets: Vec<Target>,
    /// aktuelle Seite für Sprungstellen und belegte Plätze
    page: usize,
    used: usize,
    /// (Adresse der win64-Funktion, stdcall) → Sprungstelle; damit GetProcAddress stabil bleibt
    cache: std::collections::BTreeMap<(usize, bool), u32>,
    /// Sprungstellen aus `native_thunk` je Funktion, Argumenten und Rückgabe
    typed: std::collections::BTreeMap<(usize, &'static [u8], u8), u32>,
    /// Sprungstelle → win64-Funktion (für Rückrufe, die auf eingebaute Funktionen zeigen)
    native: std::collections::BTreeMap<u32, usize>,
    /// nächste Sprungstelle sichert eax (siehe new_stub)
    save_eax: bool,
    /// Index → „dll!Name“ für NOCTA_PE_CALLTRACE
    names: std::collections::BTreeMap<u32, String>,
}
static THUNKS: Mutex<Thunks> = Mutex::new(Thunks {
    targets: Vec::new(),
    page: 0,
    used: 0,
    cache: std::collections::BTreeMap::new(),
    typed: std::collections::BTreeMap::new(),
    native: std::collections::BTreeMap::new(),
    save_eax: false,
    names: std::collections::BTreeMap::new(),
});

/// NOCTA_PE_CALLTRACE=1: jeden Aufruf einer eingebauten Funktion aus 32-Bit-Code mit
/// Stapelargumenten und Rückgabe auf stderr (Fehlersuche bei Programmen ohne Meldung)
pub(crate) fn calltrace() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var_os("NOCTA_PE_CALLTRACE").is_some())
}
/// NOCTA_PE_CALLTRACE_SKIP=Name1,Name2: diese Funktionen nicht protokollieren (häufige Schleifen)
pub(crate) fn calltrace_skip(name: &str) -> bool {
    static S: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let skip = S.get_or_init(|| {
        std::env::var("NOCTA_PE_CALLTRACE_SKIP").unwrap_or_default().split(',').filter(|x| !x.is_empty()).map(String::from).collect()
    });
    skip.iter().any(|x| name.ends_with(x.as_str()))
}
const STUB: usize = 24;

fn new_stub(t: &mut Thunks, target: Target) -> u32 {
    let code = CODE.get().expect("wow::activate fehlt").dispatch64;
    if t.page == 0 || t.used + STUB > 4096 {
        t.page =
            low_map(4096, libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC).expect("nocta-pe: kein Speicher für 32-Bit-Sprungstellen");
        t.used = 0;
    }
    let idx = t.targets.len() as u32;
    t.targets.push(target);
    let at = t.page + t.used;
    t.used += STUB;
    let mut s = Vec::with_capacity(STUB);
    if t.save_eax {
        // __CxxFrameHandler3 (x86) bekommt FuncInfo in eax: vor dem Überschreiben im TEB32 ablegen
        s.extend_from_slice(&[0x64, 0xA3]); // mov fs:[TEB_EAX], eax
        s.extend_from_slice(&(TEB_EAX as u32).to_le_bytes());
    }
    s.push(0xB8); // mov eax, idx
    s.extend_from_slice(&idx.to_le_bytes());
    s.push(0xEA); // jmp far 0x33:dispatch64
    s.extend_from_slice(&code.to_le_bytes());
    s.extend_from_slice(&CS64.to_le_bytes());
    s.resize(STUB, 0xCC);
    // SAFETY: frische, beschreibbare Seite der Sprungstellen
    unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), at as *mut u8, STUB) };
    at as u32
}

/// Funktionen, deren 32-Bit-Fassung andere Argumentbreiten hat als die win64-Signatur
/// oder deren Name kein Rust-Bezeichner ist (operator new und delete)
const SIG32_FIX: &[(&str, &[u8], u8)] = &[
    ("RtlUnwind", b"wwww", b'w'),
    ("_CxxThrowException", b"ww", b'w'),
    ("??2@YAPAXI@Z", b"w", b'w'),
    ("??_U@YAPAXI@Z", b"w", b'w'),
    ("??3@YAXPAX@Z", b"w", b'w'),
    ("??_V@YAXPAX@Z", b"w", b'w'),
];

/// C-Laufzeit-DLLs rufen cdecl (Aufrufer räumt ab), alle anderen stdcall.
fn is_cdecl_dll(dll: &str) -> bool {
    let d = crate::win::normalize_dll(dll);
    d.starts_with("msvcr") || d == "ucrtbase" || d.starts_with("api-ms-win-crt-") || d.starts_with("vcruntime") || d == "msvcp140"
}

/// Variadische Windows-Funktionen sind immer cdecl
fn variadic_of(name: &str) -> Option<(usize, usize)> {
    static V: std::sync::OnceLock<Vec<(&'static str, usize, usize)>> = std::sync::OnceLock::new();
    V.get_or_init(sigs::variadic).iter().find(|v| v.0 == name).map(|v| (v.1, v.2))
}

/// 32-Bit-Sprungstelle für eine eingebaute Funktion (`addr` = win64-Adresse aus der Exporttabelle).
pub fn thunk_for(dll: &str, name: &str, addr: usize) -> u32 {
    let name = name.strip_prefix("_o_").unwrap_or(name); // zweiter Name derselben Funktion (ucrtbase)
    let known = |n: &str| sigs::SIGS.binary_search_by(|e| e.0.cmp(n)).is_ok();
    // „_atof_l“ ist „atof“ mit einem Argument mehr, „_wcsicmp_l“ „_wcsicmp“
    let name = match crate::win::without_locale(name) {
        Some(n) if !known(name) => {
            if known(n) {
                n
            } else {
                &n[1..]
            }
        }
        _ => name,
    };
    // Funktionen mit Zeiger-Strukturen bekommen eine 32-Bit-Fassung (Stufe 2)
    let addr = crate::win::override32(dll, name).unwrap_or(addr);
    let stdcall = !is_cdecl_dll(dll);
    let mut t = THUNKS.lock().unwrap();
    if let Some(&s) = t.cache.get(&(addr, stdcall)) {
        return s;
    }
    let target = if let Some((imp, fixed)) = variadic_of(name) {
        Target::Variadic { imp, fixed }
    } else if let Some(&(_, args, ret)) = SIG32_FIX.iter().find(|e| e.0 == name) {
        Target::Func { addr, args, ret, stdcall }
    } else if let Ok(i) = sigs::SIGS.binary_search_by(|e| e.0.cmp(name)) {
        let (_, args, ret) = sigs::SIGS[i];
        // wsprintf & Co. sind trotz user32 cdecl – sie stehen in der Variadic-Liste
        Target::Func { addr, args, ret, stdcall }
    } else if sigs::AMBIGUOUS.contains(&name) {
        Target::Missing(format!("{}!{name}: 32-Bit-Signatur mehrdeutig (KI-PE-014)", crate::win::normalize_dll(dll)))
    } else {
        Target::Missing(format!("{}!{name}: 32-Bit-Signatur unbekannt (KI-PE-014)", crate::win::normalize_dll(dll)))
    };
    let native = matches!(target, Target::Func { .. });
    t.save_eax = name.starts_with("__CxxFrameHandler");
    let s = new_stub(&mut t, target);
    t.save_eax = false;
    let idx = t.targets.len() as u32 - 1;
    t.names.insert(idx, format!("{}!{name}", crate::win::normalize_dll(dll)));
    t.cache.insert((addr, stdcall), s);
    if native {
        t.native.insert(s, addr);
    }
    s
}

/// 32-Bit-Sprungstelle (stdcall) für eine eingebaute win64-Funktion, die das Programm als
/// Rückruf bekommt (z. B. die Fensterprozedur eines Steuerelements über GetWindowLong).
/// `args`: Argumentarten wie in den Signaturen ('w', 'q', …).
pub fn native_thunk(addr: usize, args: &'static [u8]) -> u32 {
    native_thunk_ret(addr, args, b'w')
}
/// Wie [`native_thunk`], aber cdecl: der Aufrufer räumt die Argumente ab
pub fn native_thunk_cdecl(addr: usize, args: &'static [u8]) -> u32 {
    let mut t = THUNKS.lock().unwrap();
    if let Some(&s) = t.cache.get(&(addr, false)) {
        return s;
    }
    let s = new_stub(&mut t, Target::Func { addr, args, ret: b'w', stdcall: false });
    t.cache.insert((addr, false), s);
    t.native.insert(s, addr);
    s
}
fn native_thunk_ret(addr: usize, args: &'static [u8], ret: u8) -> u32 {
    let mut t = THUNKS.lock().unwrap();
    // Dieselbe Funktion darf in Methodentabellen mit verschiedenen Argumenten stehen (E_NOTIMPL-Methoden);
    // mit stdcall räumt jede Sprungstelle ihre eigene Zahl ab.
    if let Some(&s) = t.typed.get(&(addr, args, ret)) {
        return s;
    }
    if let Some(&s) = t.cache.get(&(addr, true)) {
        let same = t
            .targets
            .iter()
            .any(|x| matches!(x, Target::Func { addr: a, args: g, ret: r, stdcall: true } if (*a, *g, *r) == (addr, args, ret)));
        if same {
            return s;
        }
    }
    let s = new_stub(&mut t, Target::Func { addr, args, ret, stdcall: true });
    t.typed.insert((addr, args, ret), s);
    t.cache.entry((addr, true)).or_insert(s);
    t.native.insert(s, addr);
    s
}

/// 32-Bit-Methodentabelle für ein eingebautes COM-Objekt: je Methode eine Sprungstelle
/// (stdcall, `argc` Argumente à 4 Byte inklusive `this`). Das Objekt liegt ohnehin unter 2 GiB,
/// `this` ist also in beiden Welten dieselbe Adresse; nur die Tabelle muss 32 Bit breit sein.
pub fn com_vtable(methods: &[*const ()], argc: &[u8]) -> usize {
    static TABLES: Mutex<std::collections::BTreeMap<usize, usize>> = Mutex::new(std::collections::BTreeMap::new());
    const W: &[u8] = b"wwwwwwwwwwwwwwww";
    let key = methods.as_ptr() as usize;
    let mut t = TABLES.lock().unwrap();
    if let Some(&v) = t.get(&key) {
        return v;
    }
    let v: Vec<u32> = methods.iter().zip(argc).map(|(&m, &n)| native_thunk(m as usize, &W[..n as usize])).collect();
    let p = Box::leak(v.into_boxed_slice()).as_ptr() as usize;
    t.insert(key, p);
    p
}

/// Wie [`com_vtable`], mit den Arten der Argumente je Methode (samt `this`), z. B. b"wqf"; eine
/// Rückgabe, die keine Ganzzahl ist, steht hinter `>` (b"w>f")
pub fn com_vtable_sig(methods: &[*const ()], sigs: &[&'static [u8]]) -> usize {
    static TABLES: Mutex<std::collections::BTreeMap<usize, usize>> = Mutex::new(std::collections::BTreeMap::new());
    let key = methods.as_ptr() as usize;
    let mut t = TABLES.lock().unwrap();
    *t.entry(key).or_insert_with(|| {
        let thunk = |(&m, &s): (&*const (), &&'static [u8])| match s.iter().position(|&b| b == b'>') {
            Some(i) => native_thunk_ret(m as usize, &s[..i], s[i + 1]),
            None => native_thunk(m as usize, s),
        };
        let v: Vec<u32> = methods.iter().zip(sigs).map(thunk).collect();
        Box::leak(v.into_boxed_slice()).as_ptr() as usize
    })
}

/// Zeigt `f` auf eine Sprungstelle zu einer eingebauten Funktion? Dann deren win64-Adresse.
pub fn native_of(f: usize) -> Option<usize> {
    if f >= LIMIT {
        return Some(f);
    }
    THUNKS.lock().unwrap().native.get(&(f as u32)).copied()
}

/// Liefert für eine Adresse, die ein 32-Bit-Programm sehen soll, die passende: eingebaute
/// win64-Funktionen werden zu Sprungstellen, Programmadressen bleiben.
pub fn proc_for_app(f: usize, args: &'static [u8]) -> usize {
    if active() && f >= LIMIT {
        native_thunk(f, args) as usize
    } else {
        f
    }
}

// ---- Strukturen umsetzen ----------------------------------------------------------------------
//
// Strukturbeschreibung als Bytefolge: 'w' = 4 Byte, 'p' = Zeigergröße (8 bzw. 4 Byte, ebenso
// ausgerichtet), 'a' = auf Zeigergröße ausrichten (Ende einer eingebetteten Struktur mit Zeigern).

fn walk(layout: &[u8], wide: bool, mut f: impl FnMut(usize, u8)) -> usize {
    let ps: usize = if wide { 8 } else { 4 };
    let mut off = 0usize;
    for &k in layout {
        match k {
            b'p' => {
                off = off.next_multiple_of(ps);
                f(off, k);
                off += ps;
            }
            b'a' => off = off.next_multiple_of(ps),
            _ => {
                f(off, k);
                off += 4;
            }
        }
    }
    off
}

/// Größe einer beschriebenen Struktur (64 bzw. 32 Bit), aufgerundet auf Zeigergröße bei Zeigern
pub fn layout_size(layout: &[u8], wide: bool) -> usize {
    let n = walk(layout, wide, |_, _| {});
    if layout.contains(&b'p') {
        n.next_multiple_of(if wide { 8 } else { 4 })
    } else {
        n
    }
}

/// Schreibt nur die Felder zurück in die 64-Bit-Struktur, die das Programm in der 32-Bit-Kopie
/// geändert hat (`old32` = Stand vor dem Aufruf). Unveränderte Zeiger bleiben so unangetastet.
///
/// # Safety
/// Alle Zeiger müssen für die jeweilige Größe gültig sein.
pub unsafe fn convert_back(layout: &[u8], new32: *const u8, old32: *const u8, dst64: *mut u8) {
    let mut changed = Vec::with_capacity(layout.len());
    walk(layout, false, |off, _| {
        let a = (new32.add(off) as *const u32).read_unaligned();
        let b = (old32.add(off) as *const u32).read_unaligned();
        changed.push((a != b, a as i32 as i64 as u64));
    });
    let mut i = 0;
    walk(layout, true, |off, k| {
        let (c, v) = changed[i];
        i += 1;
        if c {
            if k == b'p' {
                (dst64.add(off) as *mut u64).write_unaligned(v);
            } else {
                (dst64.add(off) as *mut u32).write_unaligned(v as u32);
            }
        }
    });
}

/// Wandelt eine Struktur zwischen 64- und 32-Bit-Form um. Zeiger werden beim Verbreitern
/// vorzeichenerweitert (wie alle 32-Bit-Argumente, D-030).
///
/// # Safety
/// `src`/`dst` müssen für die jeweilige Größe gültig sein.
pub unsafe fn convert(layout: &[u8], src: *const u8, from64: bool, dst: *mut u8) {
    let mut vals = Vec::with_capacity(layout.len());
    walk(layout, from64, |off, k| {
        let v = if k == b'p' && from64 {
            (src.add(off) as *const u64).read_unaligned()
        } else {
            (src.add(off) as *const i32).read_unaligned() as i64 as u64
        };
        vals.push((k, v));
    });
    let mut i = 0;
    walk(layout, !from64, |off, k| {
        let v = vals[i].1;
        i += 1;
        if k == b'p' && !from64 {
            (dst.add(off) as *mut u64).write_unaligned(v);
        } else {
            (dst.add(off) as *mut u32).write_unaligned(v as u32);
        }
    });
}

/// Sprungstelle, die beim Aufruf mit Meldung abbricht (fehlender Import).
pub fn missing_thunk(dll: &str, name: &str) -> u32 {
    let mut t = THUNKS.lock().unwrap();
    new_stub(&mut t, Target::Missing(format!("{}!{name}", crate::win::normalize_dll(dll))))
}

#[repr(C)]
struct Ret {
    val: u64,
    ctl: u64,
}

/// Rahmen des Verteilers: gesichertes rbp, rbx, rdi, rsi (je 8 Byte), dann Rücksprungadresse
/// und Argumente des 32-Bit-Aufrufers (je 4 Byte).
pub const FRAME_RBP: usize = 0;
pub const FRAME_RBX: usize = 8;
pub const FRAME_RDI: usize = 16;
pub const FRAME_RSI: usize = 24;
pub const FRAME_RET: usize = 32;
pub const FRAME_ARGS: usize = 36;

thread_local! {
    /// Rahmen des laufenden Aufrufs aus dem 32-Bit-Code (für RaiseException/RtlUnwind)
    static FRAME: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// Rahmen des innersten laufenden Aufrufs aus dem 32-Bit-Code (0 = keiner)
pub fn current_frame() -> usize {
    FRAME.with(|f| f.get())
}

/// Vom Verteiler aufgerufen (SysV, auf dem 32-Bit-Stapel, FS-Basis bereits wiederhergestellt).
extern "sysv64" fn dispatch(frame: *const u8, index: u32) -> Ret {
    let outer = FRAME.with(|f| f.replace(frame as usize));
    let r = dispatch_inner(frame, index);
    FRAME.with(|f| f.set(outer));
    r
}

fn dispatch_inner(frame: *const u8, index: u32) -> Ret {
    let target = THUNKS.lock().unwrap().targets[index as usize].clone();
    // SAFETY: Argumente liegen auf dem Stapel des 32-Bit-Programms
    let slot = |i: usize| -> u32 { unsafe { (frame.add(FRAME_ARGS + i * 4) as *const u32).read_unaligned() } };
    match target {
        Target::Func { addr, args, ret, stdcall } => {
            let mut v = [0u64; 24];
            let (mut n, mut s) = (0usize, 0usize);
            for &k in args {
                v[n] = match k {
                    b'q' | b'd' => {
                        let x = slot(s) as u64 | (slot(s + 1) as u64) << 32;
                        s += 2;
                        x
                    }
                    b'f' => {
                        s += 1;
                        slot(s - 1) as u64
                    }
                    _ => {
                        s += 1;
                        slot(s - 1) as i32 as i64 as u64
                    }
                };
                n += 1;
            }
            let mut xmm0 = 0u64;
            // SAFETY: win64-Funktion aus der Exporttabelle mit passender Argumentzahl
            let r = unsafe { call_win64(addr, v.as_ptr(), n, &mut xmm0) };
            if calltrace() {
                let name = THUNKS.lock().unwrap().names.get(&index).cloned().unwrap_or_else(|| format!("#{index}"));
                if !calltrace_skip(&name) {
                    let a: Vec<String> = v[..n].iter().map(|x| format!("{:#x}", *x as u32)).collect();
                    // SAFETY: Rücksprungadresse liegt direkt vor den Argumenten auf dem 32-Bit-Stapel
                    let ret_at = unsafe { (frame.add(FRAME_ARGS - 4) as *const u32).read_unaligned() };
                    // Rechteck-Ausgaben (GetClientRect, GetWindowRect …) mit Inhalt zeigen
                    let mut extra = String::new();
                    if name.ends_with("Rect") && n >= 2 {
                        let mut b = [0u8; 16];
                        if v[1] as usize > 0x10000 && crate::win::seh::read_safe(v[1] as usize, &mut b).is_some() {
                            let q: Vec<i32> = b.chunks(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
                            extra = format!(" → ({},{},{},{})", q[0], q[1], q[2], q[3]);
                        }
                    }
                    // Texte von W-Funktionen mitschreiben: Pfade, Schlüssel, Namen
                    if name.ends_with('W') {
                        for x in v[..n].iter().filter(|x| **x as usize > 0x10000) {
                            let mut b = [0u8; 200];
                            if crate::win::seh::read_safe(*x as usize, &mut b).is_none() {
                                continue;
                            }
                            let w: Vec<u16> = b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                            if w.len() > 1 && w.iter().all(|c| (0x20..0x250).contains(c)) {
                                extra += &format!(" „{}“", String::from_utf16_lossy(&w));
                            }
                        }
                    }
                    crate::calltrace64::line(&format!("nocta-pe/call {ret_at:08X} {name}({}) = {:#x}{extra}", a.join(", "), r as u32));
                }
            }
            let pop = if stdcall { s * 4 } else { 0 } as u64;
            match ret {
                b'd' => Ret { val: xmm0, ctl: pop | 0x10000 },
                b'f' => Ret { val: xmm0 & 0xFFFF_FFFF, ctl: pop | 0x20000 },
                _ => Ret { val: r, ctl: pop },
            }
        }
        Target::Variadic { imp, fixed } => {
            let mut v = [0u64; 8];
            for (i, x) in v.iter_mut().enumerate().take(fixed) {
                *x = slot(i) as i32 as i64 as u64;
            }
            // SAFETY: Zeiger auf die restlichen Argumente = 32-Bit-va_list
            v[fixed] = unsafe { frame.add(FRAME_ARGS + fixed * 4) } as u64;
            let mut xmm0 = 0u64;
            // SAFETY: va_list-Implementierung aus der Variadic-Liste
            let r = unsafe { call_win64(imp, v.as_ptr(), fixed + 1, &mut xmm0) };
            Ret { val: r, ctl: 0 }
        }
        Target::Missing(what) => {
            // Wie bei 64-Bit-Programmen (win::missing_called): Meldung und Exitcode 127
            eprintln!("nocta-pe: Programm rief nicht implementierte Funktion {what} auf – Abbruch.");
            if calltrace() {
                // Bei Importen per Ordinalzahl helfen die Argumente beim Zuordnen
                // SAFETY: Stapelplätze des 32-Bit-Aufrufers direkt hinter der Rücksprungadresse
                let a: Vec<String> =
                    (0..6).map(|i| format!("{:#x}", unsafe { (frame.add(FRAME_ARGS + i * 4) as *const u32).read_unaligned() })).collect();
                eprintln!("nocta-pe/call   Stapel: {}", a.join(", "));
                for i in 0..6 {
                    // SAFETY: wie oben
                    let p = unsafe { (frame.add(FRAME_ARGS + i * 4) as *const u32).read_unaligned() } as usize;
                    let mut b = [0u8; 160];
                    if p > 0x10000 && crate::win::seh::read_safe(p, &mut b).is_some() {
                        let w: Vec<u16> = b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                        let n = b.iter().take_while(|&&c| c != 0).count();
                        eprintln!("nocta-pe/call   Arg {i}: W„{}“ A„{}“", String::from_utf16_lossy(&w), String::from_utf8_lossy(&b[..n]));
                    }
                }
            }
            eprintln!("nocta-pe: Bitte in COMPATIBILITY.md eintragen, damit sie implementiert wird.");
            std::process::exit(127)
        }
    }
}

/// Ruft eine win64-Funktion mit `n` Argumenten auf. Die ersten vier stehen in rcx/rdx/r8/r9
/// und zugleich in xmm0–3 (so findet die Funktion Gleitkommazahlen dort, wo sie sie erwartet).
/// `args` muss mindestens vier Einträge haben.
#[unsafe(naked)]
unsafe extern "sysv64" fn call_win64(f: usize, args: *const u64, n: usize, xmm0: *mut u64) -> u64 {
    std::arch::naked_asm!(
        "push rbp",
        "mov rbp, rsp",
        "push rbx",
        "push r12",
        "mov r12, rcx",
        "mov rbx, rdi",
        "mov rax, rdx",
        "sub rax, 4",
        "jg 2f",
        "xor eax, eax",
        "2:",
        "lea rcx, [rax*8 + 32 + 15]",
        "and rcx, -16",
        "sub rsp, rcx",
        "and rsp, -16",
        "xor ecx, ecx",
        "3:",
        "cmp rcx, rax",
        "jge 4f",
        "mov r8, [rsi + 32 + rcx*8]",
        "mov [rsp + 32 + rcx*8], r8",
        "inc rcx",
        "jmp 3b",
        "4:",
        "mov rcx, [rsi]",
        "mov rdx, [rsi + 8]",
        "mov r8, [rsi + 16]",
        "mov r9, [rsi + 24]",
        "movq xmm0, rcx",
        "movq xmm1, rdx",
        "movq xmm2, r8",
        "movq xmm3, r9",
        "call rbx",
        "movq [r12], xmm0",
        "lea rsp, [rbp - 16]",
        "pop r12",
        "pop rbx",
        "pop rbp",
        "ret",
    )
}

// ---- Threads: TEB32, LDT-Selektor, Stapel ---------------------------------------------------

/// Größe des 32-Bit-Stapels; auch nocta-pe (Rust) läuft während API-Aufrufen darauf.
const STACK32: usize = 8 << 20;

#[derive(Clone, Copy)]
pub struct Thread32 {
    pub teb: usize,
    pub fs_sel: u16,
    pub stack_top: usize,
}

thread_local! {
    static THREAD: std::cell::Cell<Option<Thread32>> = const { std::cell::Cell::new(None) };
}
static LDT_NEXT: AtomicU32 = AtomicU32::new(0);
static PEB32: AtomicUsize = AtomicUsize::new(0);

/// TEB32 des aktuellen Threads, falls schon angelegt (legt keinen an)
pub fn thread_if_any() -> Option<Thread32> {
    THREAD.with(|t| t.get())
}

/// TEB32 und Stapel des aktuellen Threads (beim ersten Aufruf angelegt)
pub fn thread() -> Thread32 {
    if let Some(t) = THREAD.with(|t| t.get()) {
        return t;
    }
    let teb = low_map(0x2000, libc::PROT_READ | libc::PROT_WRITE).expect("nocta-pe: kein Speicher für TEB32");
    let stack = low_map(STACK32, libc::PROT_READ | libc::PROT_WRITE).expect("nocta-pe: kein Speicher für 32-Bit-Stapel");
    let top = stack + STACK32 - 64;
    // SAFETY: eigener, genullter TEB32
    unsafe {
        let w = |off: usize, v: u32| (teb as *mut u8).add(off).cast::<u32>().write_unaligned(v);
        w(0x00, u32::MAX); // ExceptionList: Ende der SEH-Kette
        w(0x04, top as u32); // StackBase
        w(0x08, stack as u32); // StackLimit
        w(0x18, teb as u32); // Self
        w(0x20, std::process::id()); // ClientId.UniqueProcess
        w(0x24, libc::syscall(libc::SYS_gettid) as u32); // ClientId.UniqueThread
        w(0x30, PEB32.load(Ordering::Relaxed) as u32); // ProcessEnvironmentBlock
                                                       // ThreadLocalStoragePointer: Feld von 4-Byte-Zeigern
        let exe_tls = TLS_TEMPLATE.lock().unwrap().clone();
        w(0x2C, crate::modules::new_tls_array(exe_tls.as_deref(), 4) as u32);
        let mut base: u64 = 0;
        libc::syscall(libc::SYS_arch_prctl, 0x1003, &mut base as *mut u64); // ARCH_GET_FS
        (teb as *mut u8).add(TEB_FSBASE64).cast::<u64>().write_unaligned(base);
    }
    let entry = LDT_NEXT.fetch_add(1, Ordering::Relaxed);
    // struct user_desc: entry_number, base_addr, limit, Flags (seg_32bit=1, limit_in_pages=0, useable=1)
    let desc: [u32; 4] = [entry, teb as u32, 0x1FFF, 1 | (1 << 6)];
    // SAFETY: modify_ldt(1 = schreiben) mit gültiger user_desc
    let r = unsafe { libc::syscall(libc::SYS_modify_ldt, 1, desc.as_ptr(), 16) };
    if r != 0 {
        eprintln!(
            "nocta-pe: modify_ldt fehlgeschlagen ({}) – der Kernel braucht MODIFY_LDT_SYSCALL für 32-Bit-Programme",
            std::io::Error::last_os_error()
        );
        std::process::exit(2);
    }
    let t = Thread32 { teb, fs_sel: ((entry << 3) | 7) as u16, stack_top: top };
    THREAD.with(|c| c.set(Some(t)));
    t
}

/// (StackBase, StackLimit) des 32-Bit-Stapels dieses Threads
pub fn stack_limits() -> (usize, usize) {
    let t = thread();
    // SAFETY: eigener TEB32
    unsafe { (*((t.teb + 4) as *const u32) as usize, *((t.teb + 8) as *const u32) as usize) }
}

/// Ruft 32-Bit-Code `f` mit Argumenten auf (stdcall und cdecl gleichermaßen: der Stapel wird
/// danach ohnehin zurückgesetzt). Rückgabe edx:eax.
pub fn call32(f: u32, args: &[u32]) -> u64 {
    let t = thread();
    let code = CODE.get().expect("wow::activate fehlt");
    // SAFETY: Übergangscode aus build_code; f ist Code des Programms
    let entry: extern "sysv64" fn(u32, *const u32, usize, usize, u64) -> u64 = unsafe { std::mem::transmute(code.call32) };
    entry(f, args.as_ptr(), args.len(), t.stack_top, t.fs_sel as u64)
}

/// Adresse des Signalhandler-Einstiegs für 32-Bit-Betrieb
pub fn signal_entry() -> usize {
    CODE.get().expect("wow::activate fehlt").sig_entry
}
/// Dasselbe für das Signal, mit dem SuspendThread anhält
pub fn suspend_entry() -> usize {
    CODE.get().expect("wow::activate fehlt").suspend_entry
}
/// 64-Bit-Einstieg der Ausnahmebehandlung nach einem Signal im 32-Bit-Code
pub fn exception_entry() -> usize {
    CODE.get().expect("wow::activate fehlt").exc_entry
}
/// Setzt den Thread mit einem x86-CONTEXT im 32-Bit-Code fort.
///
/// # Safety
/// `ctx` muss ein vollständiger CONTEXT (x86) dieses Threads sein.
pub unsafe fn restore32(ctx: *const u8) -> ! {
    /// FXSAVE-Bereich braucht 16-Byte-Ausrichtung, ExtendedRegisters im CONTEXT liegt bei +0xCC
    #[repr(C, align(16))]
    struct Fx([u8; 512]);
    let t = thread();
    let mut fx = Fx([0; 512]);
    let flags = std::ptr::read_unaligned(ctx as *const u32);
    let fxp = if flags & crate::win::seh32::CONTEXT_EXTENDED_REGISTERS == crate::win::seh32::CONTEXT_EXTENDED_REGISTERS {
        std::ptr::copy_nonoverlapping(ctx.add(crate::win::seh32::C_EXTENDED), fx.0.as_mut_ptr(), 512);
        fx.0.as_ptr()
    } else {
        std::ptr::null()
    };
    let f: extern "sysv64" fn(*const u8, u64, *const u8) -> ! = std::mem::transmute(CODE.get().expect("wow::activate fehlt").restore32);
    f(ctx, t.fs_sel as u64, fxp)
}

/// Ruft 32-Bit-Code `f` mit gesetztem ebp auf (Filter/__finally-Blöcke, Catch-Blöcke)
pub fn call_with_ebp(f: u32, ebp: u32) -> u32 {
    call32(CODE.get().expect("wow::activate fehlt").call_ebp, &[f, ebp]) as u32
}

/// thiscall-Methode des Programms (ecx = this) mit einem Argument bzw. ohne
pub fn thiscall(f: u32, this: u32, arg: Option<u32>) -> u32 {
    let c = CODE.get().expect("wow::activate fehlt");
    match arg {
        Some(a) => call32(c.thiscall1, &[f, this, a]) as u32,
        None => call32(c.thiscall0, &[f, this]) as u32,
    }
}

/// Ruft eine Funktion des Programms auf – 64-Bit-Programme direkt (win64), 32-Bit-Programme
/// über [`call32`]. Für Rückrufe mit bis zu sechs Argumenten in Registerbreite.
///
/// # Safety
/// `f` muss eine Funktion des Programms mit dieser Argumentzahl sein.
pub unsafe fn call_app(f: usize, a: &[usize]) -> usize {
    if active() {
        let v: Vec<u32> = a.iter().map(|&x| x as u32).collect();
        return call32(f as u32, &v) as u32 as i32 as isize as usize;
    }
    match a.len() {
        0 => std::mem::transmute::<usize, extern "win64" fn() -> usize>(f)(),
        1 => std::mem::transmute::<usize, extern "win64" fn(usize) -> usize>(f)(a[0]),
        2 => std::mem::transmute::<usize, extern "win64" fn(usize, usize) -> usize>(f)(a[0], a[1]),
        3 => std::mem::transmute::<usize, extern "win64" fn(usize, usize, usize) -> usize>(f)(a[0], a[1], a[2]),
        4 => std::mem::transmute::<usize, extern "win64" fn(usize, usize, usize, usize) -> usize>(f)(a[0], a[1], a[2], a[3]),
        5 => std::mem::transmute::<usize, extern "win64" fn(usize, usize, usize, usize, usize) -> usize>(f)(a[0], a[1], a[2], a[3], a[4]),
        6 => std::mem::transmute::<usize, extern "win64" fn(usize, usize, usize, usize, usize, usize) -> usize>(f)(
            a[0], a[1], a[2], a[3], a[4], a[5],
        ),
        n => panic!("call_app mit {n} Argumenten"),
    }
}

/// Ruft eine Funktion des Programms mit einem fertig belegten Stapel auf: `n` Plätze in Programmgröße ab `stack`.
/// Gleitkommazahlen stehen wie Ganzzahlen auf ihren Plätzen; Ergebnis: (Ganzzahl, Gleitkommazahl).
///
/// # Safety
/// `f` ist Code des Programms, `stack` umfasst `n` lesbare Plätze.
pub unsafe fn call_with_stack(f: usize, stack: *const u8, n: usize) -> (u64, u64) {
    if active() {
        let v: Vec<u32> = (0..n).map(|i| (stack.add(4 * i) as *const u32).read_unaligned()).collect();
        let r = call32(f as u32, &v);
        return (r, r);
    }
    let mut v: Vec<u64> = (0..n).map(|i| (stack.add(8 * i) as *const u64).read_unaligned()).collect();
    v.resize(n.max(4), 0);
    let mut float = 0;
    let r = call_win64(f, v.as_ptr(), v.len(), &mut float);
    (r, float)
}

/// Statische Daten (Zeichenketten der C-Laufzeit …) für das Programm sichtbar machen: in
/// 32-Bit-Programmen eine dauerhafte Kopie unter 2 GiB, sonst die Daten selbst.
pub fn low_static(s: &'static [u8]) -> *const u8 {
    if !active() {
        return s.as_ptr();
    }
    static COPIES: Mutex<std::collections::BTreeMap<usize, usize>> = Mutex::new(std::collections::BTreeMap::new());
    let mut c = COPIES.lock().unwrap();
    *c.entry(s.as_ptr() as usize).or_insert_with(|| Box::leak(s.to_vec().into_boxed_slice()).as_ptr() as usize) as *const u8
}

/// Zeigergröße des Programms (4 oder 8 Byte)
pub fn ptr_size() -> usize {
    if active() {
        4
    } else {
        8
    }
}
/// Schreibt einen Zeiger/Handle in Programmgröße (4 Byte in 32-Bit-Programmen).
///
/// # Safety
/// `dst` zeigt auf Speicher des Programms für einen Zeiger.
pub unsafe fn put_ptr(dst: *mut u8, v: usize) {
    if active() {
        (dst as *mut u32).write_unaligned(v as u32)
    } else {
        (dst as *mut usize).write_unaligned(v)
    }
}
/// Liest einen Zeiger/Handle in Programmgröße (32 Bit vorzeichenerweitert wie Argumente).
///
/// # Safety
/// `src` zeigt auf Speicher des Programms mit einem Zeiger.
pub unsafe fn get_ptr(src: *const u8) -> usize {
    if active() {
        (src as *const i32).read_unaligned() as isize as usize
    } else {
        (src as *const usize).read_unaligned()
    }
}

/// Schaltet den Prozess auf 32-Bit-Betrieb um: Übergangscode, PEB32, ab jetzt Speicher unter 2 GiB.
pub fn activate() {
    ACTIVE.store(true, Ordering::SeqCst);
    let _ = CODE.get_or_init(build_code);
    let peb = low_map(0x1000, libc::PROT_READ | libc::PROT_WRITE).expect("nocta-pe: kein Speicher für PEB32");
    PEB32.store(peb, Ordering::Relaxed);
    // PEB32.ProcessParameters @0x10 → RTL_USER_PROCESS_PARAMETERS in derselben Seite (@0x800):
    // MaximumLength/Length, Flags = PROCESS_PARAMS_FLAG_NORMALIZED (die MSVC-Laufzeit liest Flags)
    // SAFETY: eigene, genullte Seite
    unsafe {
        let w = |off: usize, v: u32| (peb as *mut u8).add(off).cast::<u32>().write_unaligned(v);
        w(0x10, (peb + 0x800) as u32);
        w(0x800, 0x2A0);
        w(0x804, 0x2A0);
        w(0x808, 1);
        // LoaderLock @0xA0 → RTL_CRITICAL_SECTION (24 Byte) in derselben Seite
        w(0xA0, (peb + 0xE00) as u32);
        crate::teb::init_loader_lock(peb + 0xE00);
    }
    // Adressbereich der Pseudo-Modul-Handles eingebauter DLLs freihalten,
    // damit kein echter Speicher dort landet (Handles müssen unter 2 GiB liegen).
    // SAFETY: MAP_FIXED_NOREPLACE überschreibt nichts; PROT_NONE, nur Reservierung.
    let r = unsafe {
        libc::mmap(
            PSEUDO_MODULES as *mut libc::c_void,
            0x100_0000,
            libc::PROT_NONE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED_NOREPLACE | libc::MAP_NORESERVE,
            -1,
            0,
        )
    };
    if r as usize != PSEUDO_MODULES {
        eprintln!("nocta-pe: Bereich für 32-Bit-Modul-Handles nicht reservierbar");
    }
    crate::win::msvcrt::activate32();
}

/// Basis der Pseudo-Modul-Handles in 32-Bit-Programmen (256 Module à 64 KiB)
pub const PSEUDO_MODULES: usize = 0x7E00_0000;

/// Nach dem Abbilden des Images: PEB32.ImageBaseAddress und C-Laufzeit-Daten
pub fn set_image_base(base: usize) {
    // SAFETY: eigener PEB32: ImageBaseAddress @8
    unsafe { (PEB32.load(Ordering::Relaxed) as *mut u8).add(8).cast::<u32>().write_unaligned(base as u32) };
}

static TLS_TEMPLATE: Mutex<Option<Vec<u8>>> = Mutex::new(None);
/// Vorlage des statischen TLS (jeder Thread bekommt eine Kopie, TEB32.ThreadLocalStoragePointer)
pub fn set_tls_template(t: Vec<u8>) {
    *TLS_TEMPLATE.lock().unwrap() = Some(t);
}

/// Datenexporte in 32 Bit: eigene Kopien unter 2 GiB (bisher nur die der C-Laufzeit).
pub fn data_import(dll: &str, name: &str) -> Option<usize> {
    if !is_cdecl_dll(dll) {
        return None;
    }
    crate::win::msvcrt::data32(name)
}

#[cfg(test)]
mod override_sig_tests {
    /// 32-Bit-Fassungen (override32) erben die Signatur der 64-Bit-Funktion über den Namen.
    /// Ein `u64`/`f64` dort würde zwei Stapelplätze lesen und alle folgenden Argumente
    /// verschieben (so geschehen bei __CxxFrameHandler3 und RtlUnwind).
    #[test]
    fn overrides_haben_nur_wortargumente() {
        for &(name, args, _) in super::sigs::SIGS {
            for dll in ["kernel32", "user32", "shell32", "msvcrt"] {
                if crate::win::override32(dll, name).is_some() {
                    assert!(args.iter().all(|&a| a == b'w'), "{dll}!{name}: Signatur {:?}", std::str::from_utf8(args));
                }
            }
        }
    }
}
