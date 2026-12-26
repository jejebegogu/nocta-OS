//! scanf-Familie (msvcrt: sscanf/fscanf/scanf; UCRT: `__stdio_common_vsscanf`/`vfscanf`).
//!
//! Eigener Scanner nach C-Standard und Microsoft-Doku: Breite, `*` (ohne Zuweisung),
//! Längen `hh h l ll L I64 I32 z j t`, Umwandlungen `d i u o x X p f e g a E G A s c [ ] n %`.
//! `long` ist 32 Bit. Rückgabe: Zahl der Zuweisungen, EOF bei Eingabeende vor der ersten Umwandlung.

use super::printf::{ArgSource, VaList};
use super::ExportTable;

const EOF: i32 = -1;

/// Zeichenquelle mit einem Zeichen Rückschau.
pub trait Input {
    fn next(&mut self) -> Option<u8>;
    fn unget(&mut self, c: u8);
}

pub struct StrInput {
    s: *const u8,
    pos: usize,
    len: usize,
}
impl StrInput {
    /// # Safety
    /// `s` muss auf eine nullterminierte Zeichenkette zeigen, `len` ≤ deren Länge.
    pub unsafe fn new(s: *const u8, len: usize) -> Self {
        StrInput { s, pos: 0, len }
    }
}
impl Input for StrInput {
    fn next(&mut self) -> Option<u8> {
        if self.pos >= self.len {
            return None;
        }
        // SAFETY: pos < len, siehe new()
        let c = unsafe { *self.s.add(self.pos) };
        self.pos += 1;
        Some(c)
    }
    fn unget(&mut self, _c: u8) {
        self.pos -= 1;
    }
}

struct FileInput(usize);
impl Input for FileInput {
    fn next(&mut self) -> Option<u8> {
        let c = super::stdio::read_char(self.0);
        (c != EOF).then_some(c as u8)
    }
    fn unget(&mut self, c: u8) {
        super::stdio::unread_char(self.0, c);
    }
}

/// Zähler für %n und Einlese-Hilfen.
struct Scan<'a> {
    inp: &'a mut dyn Input,
    count: usize,
}
impl Scan<'_> {
    fn get(&mut self) -> Option<u8> {
        let c = self.inp.next();
        if c.is_some() {
            self.count += 1;
        }
        c
    }
    fn unget(&mut self, c: u8) {
        self.count -= 1;
        self.inp.unget(c);
    }
    fn skip_ws(&mut self) -> Option<()> {
        loop {
            let c = self.get()?;
            if !c.is_ascii_whitespace() {
                self.unget(c);
                return Some(());
            }
        }
    }
    /// Liest höchstens `width` Zeichen, solange `ok(bisher, c)` gilt.
    fn take(&mut self, width: usize, mut ok: impl FnMut(&[u8], u8) -> bool) -> Vec<u8> {
        let mut v = Vec::new();
        while v.len() < width {
            match self.get() {
                Some(c) if ok(&v, c) => v.push(c),
                Some(c) => {
                    self.unget(c);
                    break;
                }
                None => break,
            }
        }
        v
    }
}

fn int_text(sc: &mut Scan, width: usize, base: u32) -> Option<(Vec<u8>, u32)> {
    // Vorzeichen, ggf. 0x-Präfix, Ziffern
    let mut base = base;
    let txt = sc.take(width, |v, c| {
        let digits = if v.first().is_some_and(|&s| s == b'+' || s == b'-') { &v[1..] } else { v };
        if v.is_empty() && (c == b'+' || c == b'-') {
            return true;
        }
        if (base == 16 || base == 0) && digits == b"0" && (c == b'x' || c == b'X') {
            base = 16;
            return true;
        }
        if base == 0 && digits.is_empty() {
            if c == b'0' {
                return true;
            }
            if c.is_ascii_digit() {
                base = 10;
                return true;
            }
            return false;
        }
        if base == 0 && digits == b"0" {
            base = 8;
        }
        (c as char).to_digit(if base == 0 { 10 } else { base }).is_some()
    });
    let digits: Vec<u8> = txt.iter().copied().filter(|c| c.is_ascii_hexdigit()).collect();
    if digits.is_empty() {
        return None;
    }
    Some((txt, if base == 0 { 10 } else { base }))
}

fn parse_int(txt: &[u8], base: u32) -> i128 {
    let (neg, rest) = match txt.first() {
        Some(b'-') => (true, &txt[1..]),
        Some(b'+') => (false, &txt[1..]),
        _ => (false, txt),
    };
    let rest = if base == 16 && rest.len() >= 2 && rest[0] == b'0' && (rest[1] | 0x20) == b'x' { &rest[2..] } else { rest };
    let mut v: i128 = 0;
    for &c in rest {
        v = v.saturating_mul(base as i128).saturating_add((c as char).to_digit(base).unwrap_or(0) as i128);
    }
    if neg {
        -v
    } else {
        v
    }
}

fn float_text(sc: &mut Scan, width: usize) -> Vec<u8> {
    sc.take(width, |v, c| {
        let last = v.last().copied();
        match c {
            b'+' | b'-' => v.is_empty() || matches!(last, Some(b'e' | b'E' | b'p' | b'P')),
            b'0'..=b'9' => true,
            b'.' => !v.contains(&b'.'),
            _ if c.is_ascii_alphabetic() => {
                let hex = v.contains(&b'x') || v.contains(&b'X');
                let has_digit = v.iter().any(u8::is_ascii_digit);
                if hex {
                    // Hex-Gleitkomma: Ziffern a-f, Exponent p
                    return c.is_ascii_hexdigit() || ((c | 0x20) == b'p' && !v.iter().any(|&x| (x | 0x20) == b'p'));
                }
                if (c | 0x20) == b'x' {
                    return v == b"0" || v == b"-0" || v == b"+0";
                }
                if (c | 0x20) == b'e' && has_digit {
                    return !v.iter().any(|&x| (x | 0x20) == b'e');
                }
                if has_digit {
                    return false;
                }
                // inf / infinity / nan
                let mut cand: Vec<u8> = v.iter().filter(|x| x.is_ascii_alphabetic()).map(u8::to_ascii_lowercase).collect();
                cand.push(c.to_ascii_lowercase());
                [&b"infinity"[..], b"nan"].iter().any(|a| a.starts_with(&cand))
            }
            _ => false,
        }
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Len {
    None,
    Hh,
    H,
    L,
    Ll,
    BigL,
    Size,
}

/// Kern des Scanners. Mit `secure` (sscanf_s) steht hinter jedem Zeiger für `s`, `c` und `[` die Größe des Puffers.
///
/// # Safety
/// Schreibt über Zeiger aus `args`.
pub unsafe fn scan(fmt: &[u8], inp: &mut dyn Input, args: &mut dyn ArgSource, secure: bool) -> i32 {
    let mut sc = Scan { inp, count: 0 };
    let mut assigned = 0;
    let mut any_conv = false;
    let mut i = 0;
    // Text ablegen; passt er nicht in den angegebenen Puffer, wird der geleert und das Lesen endet
    macro_rules! put {
        ($len:expr, $txt:expr, $end:expr) => {{
            let p = args.next_word() as usize;
            if secure {
                let cap = args.next_word() as u32 as usize;
                let units = if $len == Len::L { String::from_utf8_lossy($txt).encode_utf16().count() } else { $txt.len() };
                if units + $end as usize > cap {
                    if cap > 0 {
                        store_str(p, $len, b"", true);
                    }
                    super::msvcrt::set_errno_pub(libc::ENOMEM);
                    return assigned;
                }
            }
            store_str(p, $len, $txt, $end);
            assigned += 1;
        }};
    }
    macro_rules! fail {
        () => {
            return if !any_conv && sc.inp.next().is_none() { EOF } else { assigned }
        };
    }
    while i < fmt.len() {
        let c = fmt[i];
        i += 1;
        if c.is_ascii_whitespace() {
            sc.skip_ws();
            continue;
        }
        if c != b'%' {
            match sc.get() {
                Some(x) if x == c => continue,
                Some(x) => {
                    sc.unget(x);
                    return assigned;
                }
                None => return if any_conv { assigned } else { EOF },
            }
        }
        // Umwandlung
        let suppress = fmt.get(i) == Some(&b'*');
        if suppress {
            i += 1;
        }
        let mut width = 0usize;
        while i < fmt.len() && fmt[i].is_ascii_digit() {
            width = width * 10 + (fmt[i] - b'0') as usize;
            i += 1;
        }
        let mut len = Len::None;
        loop {
            match fmt.get(i) {
                Some(b'h') if len == Len::H => len = Len::Hh,
                Some(b'h') => len = Len::H,
                Some(b'l') if len == Len::L => len = Len::Ll,
                Some(b'l') => len = Len::L,
                Some(b'L') => len = Len::BigL,
                Some(b'z' | b'j' | b't') => len = Len::Size,
                Some(b'I') if fmt[i..].starts_with(b"I64") => {
                    len = Len::Ll;
                    i += 2;
                }
                Some(b'I') if fmt[i..].starts_with(b"I32") => {
                    len = Len::None;
                    i += 2;
                }
                Some(b'I') => len = Len::Size,
                _ => break,
            }
            i += 1;
        }
        let Some(&conv) = fmt.get(i) else { break };
        i += 1;
        let w = if width == 0 { usize::MAX } else { width };
        match conv {
            b'%' => {
                sc.skip_ws();
                match sc.get() {
                    Some(b'%') => {}
                    Some(x) => {
                        sc.unget(x);
                        return assigned;
                    }
                    None => fail!(),
                }
            }
            b'n' => {
                if !suppress {
                    store_int(args.next_word() as usize, len, sc.count as i128);
                }
            }
            b'd' | b'i' | b'u' | b'o' | b'x' | b'X' | b'p' => {
                if sc.skip_ws().is_none() {
                    fail!();
                }
                let base = match conv {
                    b'd' | b'u' => 10,
                    b'i' => 0,
                    b'o' => 8,
                    _ => 16,
                };
                let Some((txt, b)) = int_text(&mut sc, w, base) else {
                    return assigned;
                };
                any_conv = true;
                if !suppress {
                    let v = parse_int(&txt, b);
                    let len = if conv == b'p' { Len::Size } else { len };
                    store_int(args.next_word() as usize, len, v);
                    assigned += 1;
                }
            }
            b'f' | b'e' | b'g' | b'a' | b'E' | b'G' | b'A' | b'F' => {
                if sc.skip_ws().is_none() {
                    fail!();
                }
                let txt = float_text(&mut sc, w);
                let mut cs = txt.clone();
                cs.push(0);
                let mut end: *mut libc::c_char = std::ptr::null_mut();
                let v = libc::strtod(cs.as_ptr() as *const _, &mut end);
                if txt.is_empty() || end as usize == cs.as_ptr() as usize {
                    return assigned;
                }
                any_conv = true;
                if !suppress {
                    let p = args.next_word() as usize;
                    match len {
                        Len::L | Len::Ll | Len::BigL => *(p as *mut f64) = v, // long double = double
                        _ => *(p as *mut f32) = v as f32,
                    }
                    assigned += 1;
                }
            }
            b's' => {
                if sc.skip_ws().is_none() {
                    fail!();
                }
                let txt = sc.take(w, |_, c| !c.is_ascii_whitespace());
                if txt.is_empty() {
                    fail!();
                }
                any_conv = true;
                if !suppress {
                    put!(len, &txt, true);
                }
            }
            b'c' => {
                let n = if width == 0 { 1 } else { width };
                let txt = sc.take(n, |_, _| true);
                if txt.len() < n {
                    fail!();
                }
                any_conv = true;
                if !suppress {
                    put!(len, &txt, false);
                }
            }
            b'[' => {
                let neg = fmt.get(i) == Some(&b'^');
                if neg {
                    i += 1;
                }
                let start = i;
                if fmt.get(i) == Some(&b']') {
                    i += 1;
                }
                while i < fmt.len() && fmt[i] != b']' {
                    i += 1;
                }
                let set = &fmt[start..i.min(fmt.len())];
                i += 1;
                let in_set = |c: u8| {
                    let mut k = 0;
                    let mut hit = false;
                    while k < set.len() {
                        if k + 2 < set.len() && set[k + 1] == b'-' {
                            hit |= (set[k]..=set[k + 2]).contains(&c);
                            k += 3;
                        } else {
                            hit |= set[k] == c;
                            k += 1;
                        }
                    }
                    hit != neg
                };
                let txt = sc.take(w, |_, c| in_set(c));
                if txt.is_empty() {
                    fail!();
                }
                any_conv = true;
                if !suppress {
                    put!(len, &txt, true);
                }
            }
            _ => return assigned, // unbekannte Umwandlung: abbrechen wie die CRT
        }
    }
    assigned
}

unsafe fn store_int(p: usize, len: Len, v: i128) {
    match len {
        Len::Hh => *(p as *mut u8) = v as u8,
        Len::H => *(p as *mut u16) = v as u16,
        Len::Size if crate::wow::active() => *(p as *mut u32) = v as u32,
        Len::Ll | Len::Size => *(p as *mut u64) = v as u64,
        _ => *(p as *mut u32) = v as u32, // auch %ld: long ist 32 Bit
    }
}

unsafe fn store_str(p: usize, len: Len, txt: &[u8], terminate: bool) {
    if len == Len::L {
        // %ls / %lc: Breitzeichen
        let w: Vec<u16> = String::from_utf8_lossy(txt).encode_utf16().collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), p as *mut u16, w.len());
        if terminate {
            *(p as *mut u16).add(w.len()) = 0;
        }
    } else {
        std::ptr::copy_nonoverlapping(txt.as_ptr(), p as *mut u8, txt.len());
        if terminate {
            *(p as *mut u8).add(txt.len()) = 0;
        }
    }
}

// ---- Einstiegspunkte ------------------------------------------------------------------------

pub(crate) unsafe extern "win64" fn vsscanf_impl(s: *const u8, fmt: *const u8, va: *const u64) -> i32 {
    let b = super::cstr_bytes(s);
    let mut inp = StrInput::new(s, b.len());
    scan(super::cstr_bytes(fmt), &mut inp, &mut VaList(va), false)
}
pub(crate) unsafe extern "win64" fn vfscanf_impl(f: usize, fmt: *const u8, va: *const u64) -> i32 {
    scan(super::cstr_bytes(fmt), &mut FileInput(f), &mut VaList(va), false)
}
pub(crate) unsafe extern "win64" fn vscanf_impl(fmt: *const u8, va: *const u64) -> i32 {
    vfscanf_impl(super::msvcrt::std_file(0), fmt, va)
}

/// _CRT_INTERNAL_SCANF_SECURECRT
const SECURE: u64 = 1;

// UCRT: (options, Puffer, Länge, Format, Locale, va_list)
unsafe extern "win64" fn __stdio_common_vsscanf(opt: u64, s: *const u8, n: usize, fmt: *const u8, _loc: usize, va: *const u64) -> i32 {
    let len = if n == usize::MAX { super::cstr_bytes(s).len() } else { n.min(super::cstr_bytes(s).len()) };
    let mut inp = StrInput::new(s, len);
    scan(super::cstr_bytes(fmt), &mut inp, &mut VaList(va), opt & SECURE != 0)
}
unsafe extern "win64" fn __stdio_common_vfscanf(opt: u64, f: usize, fmt: *const u8, _loc: usize, va: *const u64) -> i32 {
    scan(super::cstr_bytes(fmt), &mut FileInput(f), &mut VaList(va), opt & SECURE != 0)
}

macro_rules! variadic {
    ($name:ident, $impl:ident, $reg:literal, $fixed:literal) => {
        #[unsafe(naked)]
        extern "win64" fn $name() {
            std::arch::naked_asm!(
                "mov [rsp+8], rcx",
                "mov [rsp+16], rdx",
                "mov [rsp+24], r8",
                "mov [rsp+32], r9",
                "sub rsp, 40",
                concat!("lea ", $reg, ", [rsp+40+8+8*", $fixed, "]"),
                "call {f}",
                "add rsp, 40",
                "ret",
                f = sym $impl,
            )
        }
    };
}
variadic!(sscanf, vsscanf_impl, "r8", 2);
variadic!(fscanf, vfscanf_impl, "r8", 2);
variadic!(scanf, vscanf_impl, "rdx", 1);

/// Breites Muster als UTF-8: `s`, `c` und `[` ohne Längenangabe meinen hier breite Zeichen, `S` und `C` schmale
fn wide_format(fmt: &[u16]) -> Vec<u8> {
    let f: Vec<char> = String::from_utf16_lossy(fmt).chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < f.len() {
        out.push(f[i]);
        i += 1;
        if f[i - 1] != '%' {
            continue;
        }
        let start = i;
        while i < f.len() && (f[i] == '*' || f[i].is_ascii_digit()) {
            i += 1;
        }
        let sized = i;
        while i < f.len() && matches!(f[i], 'h' | 'l' | 'w' | 'L' | 'z' | 'j' | 't' | 'I') {
            i += 1;
            if f[i - 1] == 'I' && (f[i..].starts_with(&['6', '4']) || f[i..].starts_with(&['3', '2'])) {
                i += 2;
            }
        }
        out.extend(&f[start..sized]);
        let Some(&conv) = f.get(i) else { break };
        i += 1;
        let how: String = f[sized..i - 1].iter().collect();
        match conv {
            's' | 'c' | '[' => {
                out.push_str(if how == "h" { "" } else { "l" });
                out.push(conv);
            }
            'S' | 'C' => {
                out.push_str(if how == "l" { "l" } else { "" });
                out.push(conv.to_ascii_lowercase());
            }
            _ => {
                out.push_str(&how);
                out.push(conv);
            }
        }
        if conv == '[' {
            // Die Menge selbst enthält keine Umwandlungen
            while i < f.len() {
                out.push(f[i]);
                i += 1;
                if f[i - 1] == ']' && !matches!(f[i - 2], '[' | '^') {
                    break;
                }
            }
        }
    }
    out.into_bytes()
}
unsafe fn scan_wide(s: *const u16, n: usize, fmt: *const u16, va: *const u64, secure: bool) -> i32 {
    let text = std::slice::from_raw_parts(s, super::wstr_len(s).min(n));
    let text = String::from_utf16_lossy(text);
    let mut inp = StrInput::new(text.as_ptr(), text.len());
    let fmt = wide_format(std::slice::from_raw_parts(fmt, super::wstr_len(fmt)));
    scan(&fmt, &mut inp, &mut VaList(va), secure)
}
unsafe extern "win64" fn __stdio_common_vswscanf(opt: u64, s: *const u16, n: usize, fmt: *const u16, _loc: usize, va: *const u64) -> i32 {
    scan_wide(s, n, fmt, va, opt & SECURE != 0)
}
pub(crate) unsafe extern "win64" fn vswscanf_impl(s: *const u16, fmt: *const u16, va: *const u64) -> i32 {
    scan_wide(s, usize::MAX, fmt, va, false)
}
variadic!(swscanf, vswscanf_impl, "r8", 2);

pub fn msvcrt_exports() -> ExportTable {
    vec![
        ("sscanf", sscanf as *const () as usize),
        ("swscanf", swscanf as *const () as usize),
        ("vswscanf", vswscanf_impl as *const () as usize),
        ("fscanf", fscanf as *const () as usize),
        ("scanf", scanf as *const () as usize),
        ("vsscanf", vsscanf_impl as *const () as usize),
        ("vfscanf", vfscanf_impl as *const () as usize),
        ("vscanf", vscanf_impl as *const () as usize),
    ]
}
pub fn ucrt_exports() -> ExportTable {
    vec![
        ("__stdio_common_vsscanf", __stdio_common_vsscanf as *const () as usize),
        ("__stdio_common_vswscanf", __stdio_common_vswscanf as *const () as usize),
        ("__stdio_common_vfscanf", __stdio_common_vfscanf as *const () as usize),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn run(input: &[u8], fmt: &[u8], ptrs: Vec<u64>) -> i32 {
        let mut s = input.to_vec();
        s.push(0);
        let mut inp = StrInput::new(s.as_ptr(), input.len());
        scan(fmt, &mut inp, &mut ptrs.into_iter(), false)
    }

    #[test]
    fn basics() {
        unsafe {
            let (mut a, mut b, mut x) = (0i32, 0i32, 0u32);
            let mut f = 0f64;
            let mut s = [0u8; 16];
            let n = run(
                b"  42 -7 0x1f 2.5e1 wort",
                b"%d %i %x %lf %15s",
                vec![
                    &mut a as *mut _ as u64,
                    &mut b as *mut _ as u64,
                    &mut x as *mut _ as u64,
                    &mut f as *mut _ as u64,
                    s.as_mut_ptr() as u64,
                ],
            );
            assert_eq!((n, a, b, x, f), (5, 42, -7, 31, 25.0));
            assert_eq!(&s[..5], b"wort\0");
            // Literale, %[ ], %n, Unterdrückung
            let mut name = [0u8; 16];
            let mut cnt = 0i32;
            let mut v = 0i32;
            let n = run(
                b"key=wert;12",
                b"%*[^=]=%[a-z];%d%n",
                vec![name.as_mut_ptr() as u64, &mut v as *mut _ as u64, &mut cnt as *mut _ as u64],
            );
            assert_eq!((n, v, cnt), (2, 12, 11));
            assert_eq!(&name[..5], b"wert\0");
            // Eingabeende vor der ersten Umwandlung → EOF; Fehlanpassung → 0
            assert_eq!(run(b"   ", b"%d", vec![&mut a as *mut _ as u64]), EOF);
            assert_eq!(run(b"abc", b"%d", vec![&mut a as *mut _ as u64]), 0);
            // Breite begrenzt
            let n = run(b"12345", b"%2d%d", vec![&mut a as *mut _ as u64, &mut b as *mut _ as u64]);
            assert_eq!((n, a, b), (2, 12, 345));
        }
    }
}
