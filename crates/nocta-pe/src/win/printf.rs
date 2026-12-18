//! Formatierer für die printf-Familie (msvcrt-Semantik).
//!
//! Unterstützt: Flags `-+ #0`, Breite/Präzision (auch `*`), Längen `hh h l ll L z j t I I32 I64 w`,
//! Konversionen `d i u o x X c C s S p f F e E g G a A n %`.
//! Argumente kommen aus einer [`ArgSource`] – im Betrieb ein Windows-`va_list`
//! (8-Byte-Slots), in Tests ein Vektor.

pub trait ArgSource {
    /// Ein 64-Bit-Wert (long long, __int64, double)
    fn next_u64(&mut self) -> u64;
    /// Ein Wert in Registerbreite: int, long, Zeiger, size_t (32-Bit-Programme: 4 Byte)
    fn next_word(&mut self) -> u64 {
        self.next_u64()
    }
    fn next_f64(&mut self) -> f64 {
        f64::from_bits(self.next_u64())
    }
}

/// Windows-`va_list`: x64 aufeinanderfolgende 8-Byte-Slots; in 32-Bit-Programmen (D-030)
/// 4-Byte-Slots, 64-Bit-Werte belegen dort zwei.
pub struct VaList(pub *const u64);

impl ArgSource for VaList {
    fn next_u64(&mut self) -> u64 {
        unsafe {
            let v = self.0.read_unaligned();
            self.0 = self.0.add(1);
            v
        }
    }
    fn next_word(&mut self) -> u64 {
        if crate::wow::active() {
            // SAFETY: va_list des 32-Bit-Programms
            unsafe {
                let v = (self.0 as *const i32).read_unaligned() as i64 as u64;
                self.0 = (self.0 as *const u8).add(4) as *const u64;
                v
            }
        } else {
            self.next_u64()
        }
    }
}

impl ArgSource for std::vec::IntoIter<u64> {
    fn next_u64(&mut self) -> u64 {
        self.next().unwrap_or(0)
    }
}

#[derive(Default, Clone, Copy)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,
    width: Option<usize>,
    prec: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Len {
    Default,
    Char,
    Short,
    Long,
    LongLong,
    Size,
    Wide,
}

/// Formatiert `fmt` (Bytes, ohne Nullterminator) mit Argumenten aus `args`.
/// `wide_default`: bei `wprintf` bedeuten `%s`/`%c` Breitzeichen (msvcrt-Verhalten).
///
/// # Safety
/// `%s`, `%S` und `%n` dereferenzieren Zeiger aus `args`.
pub unsafe fn format(fmt: &[u8], args: &mut dyn ArgSource, wide_default: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(fmt.len() + 16);
    let mut i = 0;
    while i < fmt.len() {
        let c = fmt[i];
        i += 1;
        if c != b'%' {
            out.push(c);
            continue;
        }
        let mut s = Spec::default();
        while i < fmt.len() {
            match fmt[i] {
                b'-' => s.left = true,
                b'+' => s.plus = true,
                b' ' => s.space = true,
                b'#' => s.alt = true,
                b'0' => s.zero = true,
                _ => break,
            }
            i += 1;
        }
        if i < fmt.len() && fmt[i] == b'*' {
            i += 1;
            let w = args.next_word() as i32;
            if w < 0 {
                s.left = true;
            }
            s.width = Some(w.unsigned_abs() as usize);
        } else {
            let (n, ni) = number(fmt, i);
            s.width = n;
            i = ni;
        }
        if i < fmt.len() && fmt[i] == b'.' {
            i += 1;
            if i < fmt.len() && fmt[i] == b'*' {
                i += 1;
                let p = args.next_word() as i32;
                s.prec = if p < 0 { None } else { Some(p as usize) };
            } else {
                let (n, ni) = number(fmt, i);
                s.prec = Some(n.unwrap_or(0));
                i = ni;
            }
        }
        let mut len = Len::Default;
        loop {
            if i >= fmt.len() {
                break;
            }
            let rest = &fmt[i..];
            if rest.starts_with(b"I64") || rest.starts_with(b"ll") {
                len = Len::LongLong;
                i += if rest[0] == b'I' { 3 } else { 2 };
            } else if rest.starts_with(b"I32") {
                len = Len::Default;
                i += 3;
            } else if rest.starts_with(b"hh") {
                len = Len::Char;
                i += 2;
            } else {
                match rest[0] {
                    b'h' => len = Len::Short,
                    b'l' => len = if len == Len::Long { Len::LongLong } else { Len::Long },
                    b'w' => len = Len::Wide,
                    b'I' | b'z' | b'j' | b't' => len = Len::Size,
                    b'L' => len = Len::LongLong,
                    _ => break,
                }
                i += 1;
            }
        }
        if i >= fmt.len() {
            break;
        }
        let conv = fmt[i];
        i += 1;
        match conv {
            b'%' => out.push(b'%'),
            b'd' | b'i' => {
                let raw = if len == Len::LongLong { args.next_u64() } else { args.next_word() };
                let v: i64 = match len {
                    Len::Char => raw as i8 as i64,
                    Len::Short => raw as i16 as i64,
                    // msvcrt: long ist 32 Bit (LLP64)
                    Len::Default | Len::Long | Len::Wide => raw as i32 as i64,
                    Len::LongLong | Len::Size => raw as i64,
                };
                let sign = if v < 0 {
                    "-"
                } else if s.plus {
                    "+"
                } else if s.space {
                    " "
                } else {
                    ""
                };
                let digits = int_digits(v.unsigned_abs(), 10, false, s.prec);
                pad_num(&mut out, sign, &digits, s);
            }
            b'u' | b'o' | b'x' | b'X' => {
                let raw = if len == Len::LongLong { args.next_u64() } else { args.next_word() };
                let v: u64 = match len {
                    Len::Char => raw as u8 as u64,
                    Len::Short => raw as u16 as u64,
                    Len::Default | Len::Long | Len::Wide => raw as u32 as u64,
                    Len::LongLong | Len::Size => raw,
                };
                let (base, upper) = match conv {
                    b'o' => (8, false),
                    b'x' => (16, false),
                    b'X' => (16, true),
                    _ => (10, false),
                };
                let mut digits = int_digits(v, base, upper, s.prec);
                let prefix = if s.alt && v != 0 && base == 16 {
                    if upper {
                        "0X"
                    } else {
                        "0x"
                    }
                } else {
                    ""
                };
                if s.alt && base == 8 && !digits.starts_with('0') {
                    digits.insert(0, '0');
                }
                pad_num(&mut out, prefix, &digits, s);
            }
            b'p' => {
                // msvcrt: 16 Großbuchstaben-Hexziffern ohne Präfix
                let v = args.next_word();
                // 32-Bit-Programme: 8 Ziffern
                let digits = if crate::wow::active() { format!("{:08X}", v as u32) } else { format!("{v:016X}") };
                pad(&mut out, digits.as_bytes(), s);
            }
            b'c' | b'C' => {
                let raw = args.next_word();
                let wide = matches!(len, Len::Long | Len::Wide) || (conv == b'C') != wide_default && len != Len::Short;
                let mut buf = [0u8; 4];
                let bytes: &[u8] = if wide {
                    char::from_u32(raw as u16 as u32).unwrap_or('\u{FFFD}').encode_utf8(&mut buf).as_bytes()
                } else {
                    buf[0] = raw as u8;
                    &buf[..1]
                };
                pad(&mut out, bytes, s);
            }
            b's' | b'S' => {
                let p = args.next_word() as usize;
                let wide = matches!(len, Len::Long | Len::Wide) || (conv == b'S') != wide_default && len != Len::Short;
                let text: Vec<u8> = if p == 0 {
                    b"(null)".to_vec()
                } else if wide {
                    let n = super::wstr_len(p as *const u16);
                    let units = std::slice::from_raw_parts(p as *const u16, n);
                    let n = s.prec.map_or(n, |pr| pr.min(n));
                    String::from_utf16_lossy(&units[..n]).into_bytes()
                } else {
                    let mut n = 0usize;
                    let lim = s.prec.unwrap_or(usize::MAX);
                    while n < lim && *(p as *const u8).add(n) != 0 {
                        n += 1;
                    }
                    std::slice::from_raw_parts(p as *const u8, n).to_vec()
                };
                pad(&mut out, &text, s);
            }
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                let v = args.next_f64();
                let body = float(v, conv, s);
                let sign = if v.is_sign_negative() && !v.is_nan() {
                    "-"
                } else if s.plus {
                    "+"
                } else if s.space {
                    " "
                } else {
                    ""
                };
                if v.is_finite() {
                    pad_num(&mut out, sign, &body, Spec { prec: None, ..s });
                } else {
                    pad(&mut out, format!("{sign}{body}").as_bytes(), Spec { zero: false, ..s });
                }
            }
            b'n' => {
                let p = args.next_word() as usize;
                if p != 0 {
                    *(p as *mut i32) = out.len() as i32;
                }
            }
            other => {
                // Unbekannte Konversion: wie msvcrt unverändert ausgeben.
                out.push(b'%');
                out.push(other);
            }
        }
    }
    out
}

fn number(f: &[u8], mut i: usize) -> (Option<usize>, usize) {
    let start = i;
    let mut n = 0usize;
    while i < f.len() && f[i].is_ascii_digit() {
        n = n.saturating_mul(10).saturating_add((f[i] - b'0') as usize);
        i += 1;
    }
    (if i > start { Some(n) } else { None }, i)
}

fn int_digits(v: u64, base: u32, upper: bool, prec: Option<usize>) -> String {
    let mut s = match base {
        8 => format!("{v:o}"),
        16 if upper => format!("{v:X}"),
        16 => format!("{v:x}"),
        _ => v.to_string(),
    };
    if let Some(p) = prec {
        if p == 0 && v == 0 {
            s.clear();
        }
        while s.len() < p {
            s.insert(0, '0');
        }
    }
    s
}

fn pad(out: &mut Vec<u8>, body: &[u8], s: Spec) {
    let w = s.width.unwrap_or(0);
    let fill = w.saturating_sub(body.len());
    if !s.left {
        out.extend(std::iter::repeat_n(b' ', fill));
    }
    out.extend_from_slice(body);
    if s.left {
        out.extend(std::iter::repeat_n(b' ', fill));
    }
}

fn pad_num(out: &mut Vec<u8>, prefix: &str, digits: &str, s: Spec) {
    let w = s.width.unwrap_or(0);
    let len = prefix.len() + digits.len();
    let fill = w.saturating_sub(len);
    // Bei Ganzzahlen mit Präzision wird das 0-Flag ignoriert (C-Standard).
    let zero = s.zero && !s.left && s.prec.is_none();
    if !s.left && !zero {
        out.extend(std::iter::repeat_n(b' ', fill));
    }
    out.extend_from_slice(prefix.as_bytes());
    if zero {
        out.extend(std::iter::repeat_n(b'0', fill));
    }
    out.extend_from_slice(digits.as_bytes());
    if s.left {
        out.extend(std::iter::repeat_n(b' ', fill));
    }
}

/// Betrag einer Fließkommazahl formatiert (ohne Vorzeichen).
fn float(v: f64, conv: u8, s: Spec) -> String {
    let upper = conv.is_ascii_uppercase();
    let a = v.abs();
    if a.is_nan() {
        return if upper { "NAN".into() } else { "nan".into() };
    }
    if a.is_infinite() {
        return if upper { "INF".into() } else { "inf".into() };
    }
    let prec = s.prec.unwrap_or(6);
    let mut r = match conv.to_ascii_lowercase() {
        b'f' => {
            let mut t = format!("{a:.prec$}");
            if s.alt && prec == 0 {
                t.push('.');
            }
            t
        }
        b'e' => exp_form(a, prec, s.alt),
        b'g' => {
            let p = if prec == 0 { 1 } else { prec };
            let exp = if a == 0.0 { 0 } else { exp_of(a, p) };
            let mut t = if exp < -4 || exp >= p as i32 {
                exp_form(a, p - 1, s.alt)
            } else {
                let fp = (p as i32 - 1 - exp).max(0) as usize;
                format!("{a:.fp$}")
            };
            if !s.alt {
                t = strip_trailing_zeros(&t);
            }
            t
        }
        _ => hex_float(a, s.prec),
    };
    if upper {
        r = r.to_uppercase();
    }
    r
}

/// Dezimalexponent nach Rundung auf `p` signifikante Stellen.
fn exp_of(a: f64, p: usize) -> i32 {
    let t = format!("{a:.prec$e}", prec = p.saturating_sub(1));
    t.split('e').nth(1).and_then(|e| e.parse().ok()).unwrap_or(0)
}

thread_local! {
    /// UCRT-Verhalten: zweistellige Exponenten (gesetzt von ucrt.rs für die Dauer eines Aufrufs).
    pub static TWO_DIGIT_EXPONENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn exp_form(a: f64, prec: usize, alt: bool) -> String {
    let t = format!("{a:.prec$e}");
    let (mant, exp) = t.split_once('e').unwrap_or((&t, "0"));
    let e: i32 = exp.parse().unwrap_or(0);
    let mut mant = mant.to_string();
    if alt && prec == 0 {
        mant.push('.');
    }
    // msvcrt verwendet mindestens drei Exponentenstellen (z. B. 1.5e+003), die UCRT wie C99 zwei.
    let sign = if e < 0 { '-' } else { '+' };
    if TWO_DIGIT_EXPONENT.with(|t| t.get()) {
        format!("{mant}e{sign}{:02}", e.abs())
    } else {
        format!("{mant}e{sign}{:03}", e.abs())
    }
}

fn strip_trailing_zeros(t: &str) -> String {
    if let Some((mant, exp)) = t.split_once('e') {
        return format!("{}e{exp}", strip_trailing_zeros(mant));
    }
    if t.contains('.') {
        t.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        t.to_string()
    }
}

fn hex_float(a: f64, prec: Option<usize>) -> String {
    if a == 0.0 {
        return "0x0.0p+0".into();
    }
    let bits = a.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let mant = bits & ((1u64 << 52) - 1);
    let (lead, e) = if exp == 0 { (0, -1022) } else { (1, exp - 1023) };
    let mut m = format!("{mant:013x}");
    match prec {
        Some(p) => m.truncate(p),
        None => m = m.trim_end_matches('0').to_string(),
    }
    let dot = if m.is_empty() { String::new() } else { format!(".{m}") };
    format!("0x{lead}{dot}p{}{}", if e < 0 { '-' } else { '+' }, e.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(fmt: &str, args: Vec<u64>) -> String {
        let mut it = args.into_iter();
        String::from_utf8(unsafe { format(fmt.as_bytes(), &mut it, false) }).unwrap()
    }

    #[test]
    fn integers() {
        assert_eq!(f("%d|%5d|%-5d|%05d", vec![42, (-7i64) as u64, 3, 12]), "42|   -7|3    |00012");
        assert_eq!(f("%+d % d", vec![5, 5]), "+5  5");
        assert_eq!(f("%u", vec![0xffff_ffff]), "4294967295");
        assert_eq!(f("%d", vec![0xffff_ffff]), "-1");
        assert_eq!(f("%lld %I64d", vec![u64::MAX, 1 << 40]), "-1 1099511627776");
        assert_eq!(f("%x %X %#x %o %#o", vec![255, 255, 255, 8, 8]), "ff FF 0xff 10 010");
        assert_eq!(f("%.3d|%.0d|", vec![7, 0]), "007||");
        assert_eq!(f("%*d|%-*d", vec![4, 1, 3, 2]), "   1|2  ");
        assert_eq!(f("%hhd %hd", vec![0x1ff, 0x1ffff]), "-1 -1");
    }

    #[test]
    fn strings_and_chars() {
        let s = b"Nocta\0";
        let w: Vec<u16> = "Wide\0".encode_utf16().collect();
        assert_eq!(f("[%s] [%8s] [%-8s] [%.2s]", vec![s.as_ptr() as u64; 4]), "[Nocta] [   Nocta] [Nocta   ] [No]");
        assert_eq!(f("%ls %S", vec![w.as_ptr() as u64, w.as_ptr() as u64]), "Wide Wide");
        assert_eq!(f("%c%c%%", vec![b'o' as u64, b'k' as u64]), "ok%");
        assert_eq!(f("%s", vec![0]), "(null)");
    }

    #[test]
    fn floats() {
        let d = |v: f64| v.to_bits();
        assert_eq!(f("%f %.2f %8.3f %-8.1f|", vec![d(3.5), d(2.345), d(-1.0), d(0.25)]), "3.500000 2.35   -1.000 0.2     |");
        assert_eq!(f("%e %E", vec![d(1500.0), d(0.00012)]), "1.500000e+003 1.200000E-004");
        assert_eq!(f("%g %g %g %g", vec![d(100000.0), d(1000000.0), d(0.0001), d(0.5)]), "100000 1e+006 0.0001 0.5");
        assert_eq!(f("%f %f", vec![d(f64::INFINITY), d(f64::NAN)]), "inf nan");
        assert_eq!(f("%010.2f|%+.1f", vec![d(-3.14159), d(2.0)]), "-000003.14|+2.0");
        assert_eq!(f("%a", vec![d(1.0)]), "0x1p+0");
    }

    #[test]
    fn misc() {
        let mut n: i32 = 0;
        assert_eq!(f("abc%n", vec![&mut n as *mut i32 as u64]), "abc");
        assert_eq!(n, 3);
        assert_eq!(f("%p", vec![0x1234]), "0000000000001234");
        assert_eq!(f("%y", vec![]), "%y");
        assert_eq!(f("trailing %", vec![]), "trailing ");
    }
}
