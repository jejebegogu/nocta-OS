//! x64-Abwicklung nach der öffentlichen Microsoft-Doku „x64 exception handling“:
//! `.pdata` (RUNTIME_FUNCTION), UNWIND_INFO mit Unwind-Codes, Epilog-Erkennung und die
//! Windows-CONTEXT-Struktur. Grundlage für SEH (win/seh.rs).

use std::sync::Mutex;

// ---- CONTEXT (x64, 0x4D0 Bytes, 16-Byte-ausgerichtet) --------------------------------------

pub const CONTEXT_SIZE: usize = 0x4D0;
pub const CTX_FLAGS: usize = 0x30;
pub const CTX_MXCSR: usize = 0x34;
pub const CTX_SEGCS: usize = 0x38;
pub const CTX_SEGSS: usize = 0x42;
pub const CTX_EFLAGS: usize = 0x44;
pub const CTX_RAX: usize = 0x78;
pub const CTX_RSP: usize = 0x98;
pub const CTX_RIP: usize = 0xF8;
pub const CTX_FLTSAVE: usize = 0x100;
pub const CTX_XMM0: usize = 0x1A0;
/// CONTEXT_AMD64 | CONTROL | INTEGER | SEGMENTS | FLOATING_POINT
pub const CONTEXT_FULL_FLAGS: u32 = 0x0010_001F;

#[repr(C, align(16))]
#[derive(Clone)]
pub struct Context(pub [u8; CONTEXT_SIZE]);

impl Default for Context {
    fn default() -> Self {
        Context([0; CONTEXT_SIZE])
    }
}

impl Context {
    /// Allzweckregister nach Windows-Nummerierung (0 RAX, 1 RCX, 2 RDX, 3 RBX, 4 RSP, 5 RBP,
    /// 6 RSI, 7 RDI, 8–15 R8–R15) – genau die Reihenfolge im CONTEXT ab Rax.
    pub fn reg(&self, n: u8) -> u64 {
        self.u64_at(CTX_RAX + 8 * n as usize)
    }
    pub fn set_reg(&mut self, n: u8, v: u64) {
        self.set_u64_at(CTX_RAX + 8 * n as usize, v)
    }
    pub fn rip(&self) -> u64 {
        self.u64_at(CTX_RIP)
    }
    pub fn set_rip(&mut self, v: u64) {
        self.set_u64_at(CTX_RIP, v)
    }
    pub fn rsp(&self) -> u64 {
        self.reg(4)
    }
    pub fn set_rsp(&mut self, v: u64) {
        self.set_reg(4, v)
    }
    pub fn u64_at(&self, off: usize) -> u64 {
        u64::from_le_bytes(self.0[off..off + 8].try_into().unwrap())
    }
    pub fn set_u64_at(&mut self, off: usize, v: u64) {
        self.0[off..off + 8].copy_from_slice(&v.to_le_bytes())
    }
    pub fn xmm(&self, n: u8) -> [u8; 16] {
        let o = CTX_XMM0 + 16 * n as usize;
        self.0[o..o + 16].try_into().unwrap()
    }
    pub fn set_xmm(&mut self, n: u8, v: [u8; 16]) {
        let o = CTX_XMM0 + 16 * n as usize;
        self.0[o..o + 16].copy_from_slice(&v);
    }
    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr()
    }
    /// Überträgt die Teile, die `flags` (ContextFlags) nennt, nach `to`: CONTROL (1), INTEGER (2),
    /// SEGMENTS (4), FLOATING_POINT (8)
    pub fn copy_parts(&self, flags: u32, to: &mut Context) {
        // RBP gehört in x64 zu INTEGER, RSP und RIP zu CONTROL
        const PARTS: [(u32, usize, usize); 9] = [
            (1, CTX_SEGCS, 2),
            (1, CTX_SEGSS, 2),
            (1, CTX_EFLAGS, 4),
            (1, CTX_RSP, 8),
            (1, CTX_RIP, 8),
            (2, CTX_RAX, 32),
            (2, CTX_RSP + 8, 88),
            (4, CTX_SEGCS + 2, 8),
            (8, CTX_MXCSR, 4),
        ];
        for (bit, at, len) in PARTS.into_iter().chain([(8, CTX_FLTSAVE, 512)]) {
            if flags & bit != 0 {
                to.0[at..at + len].copy_from_slice(&self.0[at..at + len]);
            }
        }
    }
}

// ---- Registrierte Images -------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct ImageTable {
    pub base: usize,
    pub size: usize,
    /// Laufzeitadresse und Anzahl der RUNTIME_FUNCTION-Einträge (je 12 Bytes, nach Adresse sortiert)
    pub pdata: usize,
    pub count: usize,
}

static IMAGES: Mutex<Vec<ImageTable>> = Mutex::new(Vec::new());

pub fn register_image(t: ImageTable) {
    IMAGES.lock().unwrap().push(t);
}

/// Tabelle eines Laufzeit-Übersetzers (RtlAddFunctionTable); eine frühere derselben Adresse entfällt
pub fn register_dynamic(t: ImageTable) {
    let mut g = IMAGES.lock().unwrap();
    g.retain(|i| i.pdata != t.pdata);
    g.push(t);
}
pub fn remove_dynamic(pdata: usize) -> bool {
    let mut g = IMAGES.lock().unwrap();
    let n = g.len();
    g.retain(|i| i.pdata != pdata);
    g.len() != n
}
pub fn grow_dynamic(pdata: usize, count: usize) {
    if let Some(i) = IMAGES.lock().unwrap().iter_mut().find(|i| i.pdata == pdata) {
        i.count = count;
    }
}

pub fn image_for(pc: u64) -> Option<ImageTable> {
    IMAGES.lock().unwrap().iter().copied().find(|i| (pc as usize) >= i.base && (pc as usize) < i.base + i.size)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}

/// RtlLookupFunctionEntry: Binärsuche in `.pdata`. Liefert Eintrag (Zeiger) und Image-Basis.
pub fn lookup(pc: u64) -> Option<(*const RuntimeFunction, usize)> {
    let img = image_for(pc)?;
    let rva = (pc as usize - img.base) as u32;
    let table = img.pdata as *const RuntimeFunction;
    let (mut lo, mut hi) = (0usize, img.count);
    while lo < hi {
        let mid = (lo + hi) / 2;
        // SAFETY: pdata liegt im gemappten Image, mid < count.
        let e = unsafe { &*table.add(mid) };
        if rva < e.begin {
            hi = mid;
        } else if rva >= e.end {
            lo = mid + 1;
        } else {
            return Some((e as *const _, img.base));
        }
    }
    None
}

/// Beginn (RVA) des Funktionsstücks `entry` und der Primärfunktion, zu der es über verkettete
/// UNWIND_INFO-Einträge gehört.
///
/// # Safety
/// `entry` muss ein gültiger `.pdata`-Eintrag des Images bei `base` sein.
pub unsafe fn function_starts(base: usize, entry: *const RuntimeFunction) -> (u32, u32) {
    let mut e = entry.read_unaligned();
    let chunk = e.begin;
    loop {
        let info = base + e.unwind as usize;
        if rd8(info) >> 3 & UNW_FLAG_CHAININFO == 0 {
            return (chunk, e.begin);
        }
        let count = rd8(info + 2) as usize;
        e = ((info + 4 + 2 * ((count + 1) & !1)) as *const RuntimeFunction).read_unaligned();
    }
}

// ---- UNWIND_INFO ---------------------------------------------------------------------------

pub const UNW_FLAG_EHANDLER: u8 = 1;
pub const UNW_FLAG_UHANDLER: u8 = 2;
pub const UNW_FLAG_CHAININFO: u8 = 4;

const UWOP_PUSH_NONVOL: u8 = 0;
const UWOP_ALLOC_LARGE: u8 = 1;
const UWOP_ALLOC_SMALL: u8 = 2;
const UWOP_SET_FPREG: u8 = 3;
const UWOP_SAVE_NONVOL: u8 = 4;
const UWOP_SAVE_NONVOL_FAR: u8 = 5;
const UWOP_EPILOG: u8 = 6; // Version 2: Epilog-Beschreibung, beim Abwickeln übersprungen
const UWOP_SAVE_XMM128: u8 = 8;
const UWOP_SAVE_XMM128_FAR: u8 = 9;
const UWOP_PUSH_MACHFRAME: u8 = 10;

unsafe fn rd8(a: usize) -> u8 {
    *(a as *const u8)
}
unsafe fn rd16(a: usize) -> u16 {
    (a as *const u16).read_unaligned()
}
unsafe fn rd32(a: usize) -> u32 {
    (a as *const u32).read_unaligned()
}
unsafe fn rd64(a: u64) -> u64 {
    (a as *const u64).read_unaligned()
}

/// Anzahl der Slots, die ein Unwind-Code belegt.
fn slots(op: u8, info: u8) -> usize {
    match op {
        UWOP_ALLOC_LARGE => {
            if info == 0 {
                2
            } else {
                3
            }
        }
        UWOP_SAVE_NONVOL | UWOP_SAVE_XMM128 | UWOP_EPILOG => 2,
        UWOP_SAVE_NONVOL_FAR | UWOP_SAVE_XMM128_FAR => 3,
        _ => 1,
    }
}

/// Ergebnis von [`virtual_unwind`].
pub struct UnwindResult {
    /// Sprachhandler (Laufzeitadresse) oder 0
    pub handler: u64,
    /// Zeiger auf die Handlerdaten (direkt hinter der Handler-RVA)
    pub handler_data: u64,
    pub establisher_frame: u64,
}

/// Liegt `pc` in einem Epilog? Dann wird dieser simuliert (add rsp / lea rsp; pop…; ret).
/// Erkennung nach der Doku: Epiloge bestehen nur aus diesen Befehlen.
unsafe fn try_epilog(ctx: &mut Context, pc: u64, frame_reg: u8, uses_frame: bool) -> bool {
    let mut p = pc as usize;
    let mut rsp = ctx.rsp();
    // optional: add rsp, imm  /  lea rsp, [frame + disp]
    let b0 = rd8(p);
    let b1 = rd8(p + 1);
    let b2 = rd8(p + 2);
    let mut pos = p;
    if b0 == 0x48 && b1 == 0x83 && b2 == 0xC4 {
        rsp = rsp.wrapping_add(rd8(p + 3) as i8 as i64 as u64);
        pos = p + 4;
    } else if b0 == 0x48 && b1 == 0x81 && b2 == 0xC4 {
        rsp = rsp.wrapping_add(rd32(p + 3) as i32 as i64 as u64);
        pos = p + 7;
    } else if (b0 & 0xFE) == 0x48 && b1 == 0x8D && uses_frame {
        // lea rsp, [frame_reg + disp8/32]
        let modrm = b2;
        let rm = (modrm & 7) | if b0 & 1 != 0 { 8 } else { 0 };
        let reg = (modrm >> 3) & 7;
        if reg != 4 || rm != frame_reg {
            return false;
        }
        match modrm >> 6 {
            1 => {
                rsp = ctx.reg(rm).wrapping_add(rd8(p + 3) as i8 as i64 as u64);
                pos = p + 4;
            }
            2 => {
                rsp = ctx.reg(rm).wrapping_add(rd32(p + 3) as i32 as i64 as u64);
                pos = p + 7;
            }
            _ => return false,
        }
    }
    // Prüfen, dass der Rest nur pops und ein ret/jmp ist
    p = pos;
    let mut pops = Vec::new();
    loop {
        let b = rd8(p);
        if (0x58..=0x5F).contains(&b) {
            pops.push(b - 0x58);
            p += 1;
        } else if b == 0x41 && (0x58..=0x5F).contains(&rd8(p + 1)) {
            pops.push(rd8(p + 1) - 0x58 + 8);
            p += 2;
        } else if b == 0xC3 || (b == 0xF3 && rd8(p + 1) == 0xC3) {
            break;
        } else if b == 0xE9 || (b == 0xFF && rd8(p + 1) == 0x25) || (b == 0x48 && rd8(p + 1) == 0xFF && rd8(p + 2) & 0x38 == 0x20) {
            // Endsprung (Tail-Call) zählt nur als Epilog, wenn davor Stack abgebaut wurde –
            // ein nackter jmp mitten in einer Funktion mit Prolog ist ein normaler Sprung.
            if pos == pc as usize && pops.is_empty() {
                return false;
            }
            break;
        } else {
            return false;
        }
    }
    for r in pops {
        ctx.set_reg(r, rd64(rsp));
        rsp += 8;
    }
    ctx.set_rip(rd64(rsp));
    ctx.set_rsp(rsp + 8);
    true
}

/// RtlVirtualUnwind: wickelt einen Frame ab (ändert `ctx` auf den Aufrufer).
/// `handler_type`: UNW_FLAG_EHANDLER oder UNW_FLAG_UHANDLER (oder 0).
///
/// # Safety
/// `entry` muss ein gültiger Eintrag aus `.pdata` des Images bei `base` sein, `ctx` der Zustand
/// eines Threads innerhalb dieser Funktion.
pub unsafe fn virtual_unwind(handler_type: u8, base: usize, pc: u64, entry: *const RuntimeFunction, ctx: &mut Context) -> UnwindResult {
    let mut entry = *entry;
    let func_off = pc.wrapping_sub(base as u64 + entry.begin as u64);
    let info = base + entry.unwind as usize;
    let flags = rd8(info) >> 3;
    let prolog = rd8(info + 1) as u64;
    let fr = rd8(info + 3);
    let frame_reg = fr & 0x0F;
    let frame_off = (fr >> 4) as u64 * 16;
    let mut result = UnwindResult { handler: 0, handler_data: 0, establisher_frame: ctx.rsp() };

    // Establisher-Frame: RSP bzw. Framepointer − Offset (nach dem Prolog)
    if frame_reg != 0 {
        if func_off >= prolog || prolog_has_setfp_done(info, func_off) {
            result.establisher_frame = ctx.reg(frame_reg).wrapping_sub(frame_off);
        }
    }
    // Im Epilog? (nur Primärfunktion, nicht im Prolog)
    if func_off >= prolog && flags & UNW_FLAG_CHAININFO == 0 && try_epilog(ctx, pc, frame_reg, frame_reg != 0) {
        return result;
    }

    let mut first = true;
    let mut info = info;
    loop {
        let count = rd8(info + 2) as usize;
        let codes = info + 4;
        let flags_here = rd8(info) >> 3;
        let mut i = 0;
        while i < count {
            let off = rd8(codes + 2 * i) as u64;
            let opinfo = rd8(codes + 2 * i + 1);
            let op = opinfo & 0x0F;
            let inf = opinfo >> 4;
            let n = slots(op, inf);
            // Im Prolog nur bereits ausgeführte Codes anwenden (nur Primärfunktion)
            let apply = !first || func_off >= prolog || off <= func_off;
            if apply {
                let rsp = ctx.rsp();
                match op {
                    UWOP_PUSH_NONVOL => {
                        ctx.set_reg(inf, rd64(rsp));
                        ctx.set_rsp(rsp + 8);
                    }
                    UWOP_ALLOC_LARGE => {
                        let size = if inf == 0 { rd16(codes + 2 * (i + 1)) as u64 * 8 } else { rd32(codes + 2 * (i + 1)) as u64 };
                        ctx.set_rsp(rsp + size);
                    }
                    UWOP_ALLOC_SMALL => ctx.set_rsp(rsp + inf as u64 * 8 + 8),
                    UWOP_SET_FPREG => {
                        ctx.set_rsp(ctx.reg(frame_reg).wrapping_sub(frame_off));
                    }
                    UWOP_SAVE_NONVOL => {
                        let o = rd16(codes + 2 * (i + 1)) as u64 * 8;
                        ctx.set_reg(inf, rd64(result_base_rsp(ctx, &result) + o));
                    }
                    UWOP_SAVE_NONVOL_FAR => {
                        let o = rd32(codes + 2 * (i + 1)) as u64;
                        ctx.set_reg(inf, rd64(result_base_rsp(ctx, &result) + o));
                    }
                    UWOP_SAVE_XMM128 => {
                        let o = rd16(codes + 2 * (i + 1)) as u64 * 16;
                        let a = result_base_rsp(ctx, &result) + o;
                        ctx.set_xmm(inf, std::ptr::read_unaligned(a as *const [u8; 16]));
                    }
                    UWOP_SAVE_XMM128_FAR => {
                        let o = rd32(codes + 2 * (i + 1)) as u64;
                        let a = result_base_rsp(ctx, &result) + o;
                        ctx.set_xmm(inf, std::ptr::read_unaligned(a as *const [u8; 16]));
                    }
                    UWOP_PUSH_MACHFRAME => {
                        let base_rsp = rsp + if inf == 1 { 8 } else { 0 };
                        ctx.set_rip(rd64(base_rsp));
                        ctx.set_rsp(rd64(base_rsp + 24));
                        // RIP/RSP stammen aus dem Maschinenrahmen – kein ret-Pop mehr
                        i += n;
                        if i >= count {
                            return result;
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            i += n;
        }
        if first {
            if flags_here & (UNW_FLAG_EHANDLER | UNW_FLAG_UHANDLER) != 0 && flags_here & UNW_FLAG_CHAININFO == 0 {
                let after = codes + 2 * ((count + 1) & !1);
                if flags_here & handler_type != 0 {
                    result.handler = base as u64 + rd32(after) as u64;
                    result.handler_data = (after + 4) as u64;
                }
            }
        }
        if flags_here & UNW_FLAG_CHAININFO != 0 {
            let after = codes + 2 * ((count + 1) & !1);
            entry = std::ptr::read_unaligned(after as *const RuntimeFunction);
            info = base + entry.unwind as usize;
            first = false;
            continue;
        }
        break;
    }
    // Rücksprungadresse
    let rsp = ctx.rsp();
    ctx.set_rip(rd64(rsp));
    ctx.set_rsp(rsp + 8);
    result
}

/// Basis für SAVE_NONVOL/SAVE_XMM: RSP nach dem Prolog bzw. Framepointer − Offset (= Establisher).
fn result_base_rsp(_ctx: &Context, r: &UnwindResult) -> u64 {
    r.establisher_frame
}

/// Ist UWOP_SET_FPREG an dieser Prolog-Position schon ausgeführt?
unsafe fn prolog_has_setfp_done(info: usize, func_off: u64) -> bool {
    let count = rd8(info + 2) as usize;
    let codes = info + 4;
    let mut i = 0;
    while i < count {
        let off = rd8(codes + 2 * i) as u64;
        let opinfo = rd8(codes + 2 * i + 1);
        if opinfo & 0x0F == UWOP_SET_FPREG {
            return off <= func_off;
        }
        i += slots(opinfo & 0x0F, opinfo >> 4);
    }
    false
}

/// Einen Frame abwickeln, auch ohne `.pdata` (Blattfunktion: Rücksprungadresse liegt bei RSP).
///
/// # Safety
/// `ctx` muss einen gültigen Thread-Zustand beschreiben.
pub unsafe fn step(handler_type: u8, ctx: &mut Context) -> Option<(UnwindResult, Option<(*const RuntimeFunction, usize)>)> {
    let pc = ctx.rip();
    match lookup(pc) {
        Some((entry, base)) => Some((virtual_unwind(handler_type, base, pc, entry, ctx), Some((entry, base)))),
        None if image_for(pc).is_some() => {
            let rsp = ctx.rsp();
            let r = UnwindResult { handler: 0, handler_data: 0, establisher_frame: rsp };
            ctx.set_rip(rd64(rsp));
            ctx.set_rsp(rsp + 8);
            Some((r, None))
        }
        None => None,
    }
}
