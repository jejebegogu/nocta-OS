#![allow(non_snake_case)]
//! vcruntime140: Laufzeittypen (`dynamic_cast`, `typeid`, `type_info`) und die Hilfen für
//! `std::exception`.
//!
//! Aufbau der Typtabellen des Compilers: Vor jeder vtable steht ein Zeiger auf den „Complete
//! Object Locator“ (Signatur, Versatz der vtable im Objekt, Konstruktor-Versatz, Typ, Hierarchie).
//! Die Hierarchie zählt alle Basisklassen in Tiefensuche auf, beginnend mit der Klasse selbst; je
//! Eintrag stehen die Zahl der Nachfahren und die Lage (PMD). Unter x64 sind die Verweise RVAs,
//! unter x86 Zeiger – die Feldlagen sind gleich. LLVM erzeugt dieselben Tabellen
//! (clang/lib/CodeGen/MicrosoftCXXABI.cpp).

use super::ExportTable;
use crate::wow;

unsafe fn u32_at(p: usize) -> u32 {
    (p as *const u32).read_unaligned()
}
unsafe fn i32_at(p: usize) -> i32 {
    (p as *const i32).read_unaligned()
}
unsafe fn ptr_at(p: usize) -> usize {
    wow::get_ptr(p as *const u8)
}

// ---- std::exception -----------------------------------------------------------------------------

/// `__std_exception_data { char const* what; bool do_free; }`
unsafe extern "win64" fn __std_exception_copy(from: *const u8, to: *mut u8) {
    let w = wow::ptr_size();
    let what = wow::get_ptr(from);
    if *from.add(w) != 0 && what != 0 {
        let copy = super::heap::strdup(what as *const u8);
        wow::put_ptr(to, copy as usize);
        *to.add(w) = (!copy.is_null()) as u8;
    } else {
        wow::put_ptr(to, what);
        *to.add(w) = 0;
    }
}
unsafe extern "win64" fn __std_exception_destroy(d: *mut u8) {
    let w = wow::ptr_size();
    if *d.add(w) != 0 {
        super::heap::free(wow::get_ptr(d) as *mut u8);
    }
    wow::put_ptr(d, 0);
    *d.add(w) = 0;
}

// ---- type_info ----------------------------------------------------------------------------------

/// `__std_type_info_data { char const* undecorated; char decorated[]; }`: Name ohne den Punkt
unsafe fn decorated<'a>(d: *const u8) -> &'a [u8] {
    let n = super::cstr_bytes(d.add(wow::ptr_size()));
    n.get(1..).unwrap_or(&[])
}
unsafe extern "win64" fn __std_type_info_compare(a: *const u8, b: *const u8) -> i32 {
    if a == b {
        0
    } else {
        decorated(a).cmp(decorated(b)) as i32
    }
}
unsafe extern "win64" fn __std_type_info_hash(d: *const u8) -> usize {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for b in decorated(d) {
        h = (h ^ *b as u64).wrapping_mul(0x0100_0000_01B3);
    }
    if wow::active() {
        (h ^ h >> 32) as u32 as usize
    } else {
        h as usize
    }
}

/// Lesbarer Name für einfache Typen: „.?AVfoo@bar@@“ → „class bar::foo“, „.H“ → „int“.
/// Namen mit Vorlagen (?$) oder Zeigern bleiben im Rohzustand.
fn undecorate(n: &str) -> Option<String> {
    let basic = match n {
        ".X" => "void",
        ".D" => "char",
        ".C" => "signed char",
        ".E" => "unsigned char",
        ".F" => "short",
        ".G" => "unsigned short",
        ".H" => "int",
        ".I" => "unsigned int",
        ".J" => "long",
        ".K" => "unsigned long",
        ".M" => "float",
        ".N" => "double",
        ".O" => "long double",
        "._J" => "__int64",
        "._K" => "unsigned __int64",
        "._N" => "bool",
        "._W" => "wchar_t",
        _ => "",
    };
    if !basic.is_empty() {
        return Some(basic.into());
    }
    let (kind, rest) = [(".?AV", "class "), (".?AU", "struct "), (".?AT", "union "), (".?AW4", "enum ")]
        .into_iter()
        .find_map(|(p, k)| n.strip_prefix(p).map(|r| (k, r)))?;
    let parts: Vec<&str> = rest.strip_suffix("@@")?.split('@').collect();
    // Ziffern sind Rückverweise, „?“ leitet Vorlagen und namenlose Bereiche ein
    if parts.iter().any(|p| p.is_empty() || p.contains(['?', '$']) || p.starts_with(|c: char| c.is_ascii_digit())) {
        return None;
    }
    Some(kind.to_string() + &parts.into_iter().rev().collect::<Vec<_>>().join("::"))
}
unsafe extern "win64" fn __std_type_info_name(d: *mut u8, _head: usize) -> *const u8 {
    let have = wow::get_ptr(d);
    if have != 0 {
        return have as *const u8;
    }
    let raw = d.add(wow::ptr_size());
    let Some(name) = undecorate(&String::from_utf8_lossy(super::cstr_bytes(raw))) else { return raw };
    let mut b = name.into_bytes();
    b.push(0);
    // Bleibt wie der Typ selbst bis zum Programmende bestehen
    let p = Box::leak(b.into_boxed_slice()).as_ptr();
    wow::put_ptr(d, p as usize);
    p
}

// ---- dynamic_cast und typeid ------------------------------------------------------------------------

const NOT_VISIBLE: u32 = 1;
const AMBIGUOUS: u32 = 2;
const PRIVATE_IN_COMPLETE: u32 = 8;

struct Locator {
    /// Bezugspunkt der Verweise (Image-Basis, unter x86 0)
    base: usize,
    at: usize,
}
struct Base {
    ty: usize,
    contained: usize,
    addr: usize,
    attributes: u32,
}
impl Locator {
    unsafe fn of(obj: usize) -> Locator {
        let at = ptr_at(ptr_at(obj) - wow::ptr_size());
        let base = if u32_at(at) == 1 { at - u32_at(at + 20) as usize } else { 0 };
        Locator { base, at }
    }
    unsafe fn type_info(&self) -> usize {
        self.base + u32_at(self.at + 12) as usize
    }
    /// Beginn des vollständigen Objekts, zu dessen vtable `obj` zeigt
    unsafe fn complete(&self, obj: usize) -> usize {
        let mut p = obj - u32_at(self.at + 4) as usize;
        let cd = u32_at(self.at + 8) as usize;
        if cd != 0 {
            p = p.wrapping_sub(i32_at(obj - cd) as isize as usize);
        }
        p
    }
    unsafe fn bases(&self, complete: usize) -> Vec<Base> {
        let h = self.base + u32_at(self.at + 16) as usize;
        let list = self.base + u32_at(h + 12) as usize;
        (0..u32_at(h + 8) as usize)
            .map(|i| {
                let d = self.base + u32_at(list + 4 * i) as usize;
                let (mdisp, pdisp, vdisp) = (i32_at(d + 8), i32_at(d + 12), i32_at(d + 16));
                let mut addr = complete.wrapping_add_signed(mdisp as isize);
                if pdisp >= 0 {
                    let vbptr = complete + pdisp as usize;
                    let off = i32_at(ptr_at(vbptr).wrapping_add_signed(vdisp as isize));
                    addr = addr.wrapping_add_signed(pdisp as isize + off as isize);
                }
                Base { ty: self.base + u32_at(d) as usize, contained: u32_at(d + 4) as usize, addr, attributes: u32_at(d + 20) }
            })
            .collect()
    }
}
unsafe fn same_type(a: usize, b: usize) -> bool {
    // TypeDescriptor: vftable, Platz für den lesbaren Namen, dann der Name
    a == b || __std_type_info_compare((a + wow::ptr_size()) as *const u8, (b + wow::ptr_size()) as *const u8) == 0
}

unsafe fn cast(obj: usize, vf_delta: i32, src: usize, target: usize) -> Option<usize> {
    let l = Locator::of(obj);
    let complete = l.complete(obj);
    let bases = l.bases(complete);
    let src_addr = obj.wrapping_add_signed(-(vf_delta as isize));
    let hidden = |b: &Base| b.attributes & (NOT_VISIBLE | AMBIGUOUS) != 0;
    // 1. Abwärts: ein Zielobjekt, das genau dieses Quellobjekt als sichtbare Basis enthält
    let mut down: Vec<usize> = Vec::new();
    for (i, b) in bases.iter().enumerate().filter(|(_, b)| same_type(b.ty, target)) {
        let inner = &bases[i + 1..(i + 1 + b.contained).min(bases.len())];
        if inner.iter().any(|s| same_type(s.ty, src) && s.addr == src_addr && s.attributes & NOT_VISIBLE == 0) && !down.contains(&b.addr) {
            down.push(b.addr);
        }
    }
    if let [one] = down[..] {
        return Some(one);
    }
    // 2. Seitwärts über das vollständige Objekt: Quelle und Ziel sind sichtbare, eindeutige Basen
    let from = bases.iter().any(|b| same_type(b.ty, src) && b.addr == src_addr && b.attributes & (NOT_VISIBLE | PRIVATE_IN_COMPLETE) == 0);
    let mut to = bases.iter().filter(|b| same_type(b.ty, target) && !hidden(b)).map(|b| b.addr);
    let first = to.next()?;
    (from && down.is_empty() && to.all(|a| a == first)).then_some(first)
}

unsafe extern "win64" fn __RTDynamicCast(obj: usize, vf_delta: i32, src: usize, target: usize, is_ref: i32) -> usize {
    if obj == 0 {
        return 0;
    }
    match cast(obj, vf_delta, src, target) {
        Some(p) => p,
        None if is_ref != 0 => throw_std(".?AVbad_cast@std@@", "Bad dynamic_cast!"),
        None => 0,
    }
}
unsafe extern "win64" fn __RTtypeid(obj: usize) -> usize {
    if obj == 0 {
        throw_std(".?AVbad_typeid@std@@", "Attempted a typeid of nullptr pointer!");
    }
    Locator::of(obj).type_info()
}
unsafe extern "win64" fn __RTCastToVoid(obj: usize) -> usize {
    if obj == 0 {
        return 0;
    }
    Locator::of(obj).complete(obj)
}

/// vtable der hier geworfenen Ausnahmen: Destruktor (Objekt liegt nie auf dem Heap), what()
extern "win64" fn exception_dtor(this: usize, _flags: u32) -> usize {
    this
}
unsafe extern "win64" fn exception_what(this: usize) -> usize {
    ptr_at(this + 8)
}

/// Wirft eine Ausnahme der C++-Bibliothek (x64). Tabellen wie vom Compiler, aber mit absoluten
/// 32-Bit-Adressen statt RVAs (Basis 0); deshalb liegen sie im unteren Adressraum.
unsafe fn throw_std(name: &str, text: &str) -> ! {
    if wow::active() {
        super::cxxeh::terminate(text); // x86: thiscall-vtable fehlt (KI-PE-001)
    }
    let mem = libc::mmap(
        std::ptr::null_mut(),
        4096,
        libc::PROT_READ | libc::PROT_WRITE,
        libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_32BIT,
        -1,
        0,
    );
    if mem == libc::MAP_FAILED {
        super::cxxeh::terminate(text);
    }
    let m = mem as usize;
    // Aufteilung: 0 Objekt, 0x40 vtable, 0x80 ThrowInfo, 0xA0 Typliste, 0xC0/0x100 CatchableType,
    // 0x140/0x1C0 TypeDescriptor, 0x240 Text. Die Seite lebt weiter, solange die Ausnahme lebt.
    let put32 = |off: usize, v: usize| ((m + off) as *mut u32).write(v as u32);
    let put64 = |off: usize, v: usize| ((m + off) as *mut usize).write(v);
    let put_str = |off: usize, s: &str| std::ptr::copy_nonoverlapping(s.as_ptr(), (m + off) as *mut u8, s.len());
    put64(0, m + 0x40);
    put64(8, m + 0x240);
    put64(0x40, exception_dtor as *const () as usize);
    put64(0x48, exception_what as *const () as usize);
    put32(0x8C, m + 0xA0);
    put32(0xA0, 2);
    put32(0xA4, m + 0xC0);
    put32(0xA8, m + 0x100);
    for (ct, td, n) in [(0xC0, 0x140, name), (0x100, 0x1C0, ".?AVexception@std@@")] {
        put32(ct + 4, m + td);
        put32(ct + 12, u32::MAX as usize); // pdisp = -1
        put32(ct + 20, 24); // Größe von std::exception
        put_str(td + 16, n);
    }
    put_str(0x240, text);
    super::cxxeh::_CxxThrowException(m, m + 0x80)
}

// ---- Kleinigkeiten --------------------------------------------------------------------------------------

unsafe extern "win64" fn __uncaught_exceptions() -> i32 {
    super::cxxeh::uncaught()
}
unsafe extern "win64" fn __uncaught_exception() -> u8 {
    (super::cxxeh::uncaught() != 0) as u8
}
unsafe extern "win64" fn __processing_throw() -> *mut i32 {
    super::cxxeh::uncaught_cell()
}
static PURECALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
extern "win64" fn _set_purecall_handler(h: usize) -> usize {
    PURECALL.swap(h, std::sync::atomic::Ordering::Relaxed)
}
extern "win64" fn _get_purecall_handler() -> usize {
    PURECALL.load(std::sync::atomic::Ordering::Relaxed)
}
/// SEH-Übersetzer (/EHa): wird gespeichert, aber nicht aufgerufen (KI-PE-001)
static TRANSLATOR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
extern "win64" fn _set_se_translator(h: usize) -> usize {
    if h != 0 {
        eprintln!("nocta-pe: _set_se_translator: SEH-Ausnahmen werden nicht in C++-Ausnahmen übersetzt (KI-PE-001)");
    }
    TRANSLATOR.swap(h, std::sync::atomic::Ordering::Relaxed)
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        __std_exception_copy,
        __std_exception_destroy,
        __std_type_info_compare,
        __std_type_info_hash,
        __std_type_info_name,
        __RTDynamicCast,
        __RTtypeid,
        __RTCastToVoid,
        __uncaught_exceptions,
        __uncaught_exception,
        __processing_throw,
        _set_purecall_handler,
        _get_purecall_handler,
        _set_se_translator,
    ]
}

#[cfg(test)]
mod tests {
    use super::undecorate;

    #[test]
    fn type_names() {
        assert_eq!(undecorate(".?AVfoo@bar@@").as_deref(), Some("class bar::foo"));
        assert_eq!(undecorate(".?AUpoint@@").as_deref(), Some("struct point"));
        assert_eq!(undecorate(".H").as_deref(), Some("int"));
        assert_eq!(undecorate(".?AV?$vector@H@std@@"), None);
    }
}
