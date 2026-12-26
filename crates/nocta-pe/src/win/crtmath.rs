//! Mathematik und Zahlenumwandlung der C-Laufzeit (msvcrt und `api-ms-win-crt-math`/`-convert`).
//!
//! Die Rechnung übernimmt Rusts `f64`/`f32` (glibc-libm). Wie die Microsoft-CRT setzen
//! Bereichsfehler `errno`: EDOM bei Argumenten außerhalb des Definitionsbereichs, ERANGE bei
//! Überlauf bzw. Polstelle.

#![allow(non_snake_case)]

use super::ExportTable;

const EDOM: i32 = 33;
const ERANGE: i32 = 34;

fn err(e: i32) {
    super::msvcrt::set_errno_pub(e);
}

/// Prüft das Ergebnis einer Funktion auf Bereichsfehler.
fn checked(x: f64, r: f64) -> f64 {
    if r.is_nan() && !x.is_nan() {
        err(EDOM);
    } else if r.is_infinite() && x.is_finite() {
        err(ERANGE);
    }
    r
}

// ---- Steuerwort der Gleitkommaeinheit ---------------------------------------------------------------
//
// Die Laufzeit rechnet mit eigenen Bits (float.h: _MCW_EM, _MCW_RC, _MCW_DN, _MCW_PC). Umgesetzt
// werden sie auf MXCSR und für 32-Bit-Programme auch auf das x87-Steuerwort.

/// (Bit der Laufzeit, Bit in MXCSR) für die Ausnahmemasken und die Merkbits, dort 7 Bit tiefer
const FP_BITS: [(u32, u32); 6] = [(0x10, 1 << 7), (0x8_0000, 1 << 8), (0x8, 1 << 9), (0x4, 1 << 10), (0x2, 1 << 11), (0x1, 1 << 12)];

fn mxcsr() -> u32 {
    let mut v = 0u32;
    // SAFETY: liest nur das Steuerregister des Threads
    unsafe { std::arch::asm!("stmxcsr [{0}]", in(reg) &mut v, options(nostack)) };
    v
}
fn set_mxcsr(v: u32) {
    // SAFETY: nur Bits, die jede x86-64-CPU kennt
    unsafe { std::arch::asm!("ldmxcsr [{0}]", in(reg) &v, options(nostack)) };
}
fn x87() -> u16 {
    let mut v = 0u16;
    // SAFETY: liest nur das Steuerwort des Threads
    unsafe { std::arch::asm!("fnstcw [{0}]", in(reg) &mut v, options(nostack)) };
    v
}
fn control_word() -> u32 {
    let m = mxcsr();
    let mut w: u32 = FP_BITS.iter().filter(|(_, bit)| m & bit != 0).map(|(ours, _)| ours).sum();
    w |= (m >> 13 & 3) << 8; // Runden: beide Male 0 nächste, 1 ab, 2 auf, 3 abschneiden
                             // _DN_FLUSH, _DN_FLUSH_OPERANDS_SAVE_RESULTS, _DN_SAVE_OPERANDS_FLUSH_RESULTS
    w |= match (m & 0x8000 != 0, m & 0x40 != 0) {
        (true, true) => 0x0100_0000,
        (false, true) => 0x0200_0000,
        (true, false) => 0x0300_0000,
        _ => 0,
    };
    if crate::wow::active() {
        w |= match x87() >> 8 & 3 {
            0 => 0x2_0000, // _PC_24
            2 => 0x1_0000, // _PC_53
            _ => 0,
        };
    }
    w
}
extern "win64" fn _control87(new: u32, mask: u32) -> u32 {
    if mask != 0 {
        let w = control_word() & !mask | new & mask;
        let mut m = mxcsr() & !(0x1F80 | 3 << 13 | 0x8040);
        m |= FP_BITS.iter().filter(|(ours, _)| w & ours != 0).map(|(_, bit)| bit).sum::<u32>();
        m |= (w >> 8 & 3) << 13;
        m |= match w & 0x0300_0000 {
            0x0100_0000 => 0x8040,
            0x0200_0000 => 0x40,
            0x0300_0000 => 0x8000,
            _ => 0,
        };
        set_mxcsr(m);
        if crate::wow::active() {
            // Maskenbits liegen im x87-Steuerwort sieben Stellen tiefer als in MXCSR
            let precision = match w & 0x3_0000 {
                0x2_0000 => 0,
                0x1_0000 => 2,
                _ => 3u16,
            };
            let c = (m >> 7 & 0x3F) as u16 | 0x40 | precision << 8 | (w >> 8 & 3) as u16 * 0x400;
            // SAFETY: gültiges Steuerwort; vorgemerkte Ausnahmen werden vorher gelöscht
            unsafe { std::arch::asm!("fnclex", "fldcw [{0}]", in(reg) &c, options(nostack)) };
        }
    }
    control_word()
}
/// Wie `_control87`, lässt aber die Maske für denormale Zahlen (_EM_DENORMAL) in Ruhe
extern "win64" fn _controlfp(new: u32, mask: u32) -> u32 {
    _control87(new, mask & !0x8_0000)
}
unsafe extern "win64" fn _controlfp_s(current: *mut u32, new: u32, mask: u32) -> i32 {
    const KNOWN: u32 = 0x0308_031F | 0x3_0000 | 0x4_0000;
    if new & mask & !KNOWN != 0 {
        err(22); // EINVAL
        return 22;
    }
    let w = _controlfp(new, mask);
    if !current.is_null() {
        *current = w;
    }
    0
}
/// Aufgetretene Ausnahmen (_SW_…)
extern "win64" fn _statusfp() -> u32 {
    let mut raised = mxcsr() << 7;
    if crate::wow::active() {
        let mut s = 0u16;
        // SAFETY: liest nur das Statuswort des Threads
        unsafe { std::arch::asm!("fnstsw [{0}]", in(reg) &mut s, options(nostack)) };
        raised |= (s as u32) << 7;
    }
    FP_BITS.iter().filter(|(_, bit)| raised & bit != 0).map(|(ours, _)| ours).sum()
}
extern "win64" fn _clearfp() -> u32 {
    let s = _statusfp();
    set_mxcsr(mxcsr() & !0x3F);
    if crate::wow::active() {
        // SAFETY: löscht nur die vorgemerkten Ausnahmen
        unsafe { std::arch::asm!("fnclex", options(nostack)) };
    }
    s
}

macro_rules! unary {
    ($($name:ident => $f:expr),* $(,)?) => {
        $(extern "win64" fn $name(x: f64) -> f64 {
            let f: fn(f64) -> f64 = $f;
            checked(x, f(x))
        })*
    };
}
macro_rules! unary_f {
    ($($name:ident => $f:expr),* $(,)?) => {
        $(extern "win64" fn $name(x: f32) -> f32 {
            let f: fn(f32) -> f32 = $f;
            checked(x as f64, f(x) as f64) as f32
        })*
    };
}

unary! {
    sin => f64::sin, cos => f64::cos, tan => f64::tan,
    asin => f64::asin, acos => f64::acos, atan => f64::atan,
    sinh => f64::sinh, cosh => f64::cosh, tanh => f64::tanh,
    asinh => f64::asinh, acosh => f64::acosh, atanh => f64::atanh,
    exp => f64::exp, exp2 => f64::exp2, expm1 => f64::exp_m1,
    log => f64::ln, log10 => f64::log10, log2 => f64::log2, log1p => f64::ln_1p,
    sqrt => f64::sqrt, cbrt => f64::cbrt,
    floor => f64::floor, ceil => f64::ceil, fabs => f64::abs,
    round => f64::round, trunc => f64::trunc,
    rint => f64::round_ties_even, nearbyint => f64::round_ties_even,
}
unary_f! {
    sinf => f32::sin, cosf => f32::cos, tanf => f32::tan,
    asinf => f32::asin, acosf => f32::acos, atanf => f32::atan,
    sinhf => f32::sinh, coshf => f32::cosh, tanhf => f32::tanh,
    expf => f32::exp, exp2f => f32::exp2,
    logf => f32::ln, log10f => f32::log10, log2f => f32::log2,
    sqrtf => f32::sqrt, cbrtf => f32::cbrt,
    floorf => f32::floor, ceilf => f32::ceil, fabsf => f32::abs,
    roundf => f32::round, truncf => f32::trunc,
}

extern "win64" fn atan2(y: f64, x: f64) -> f64 {
    y.atan2(x)
}
extern "win64" fn atan2f(y: f32, x: f32) -> f32 {
    y.atan2(x)
}
extern "win64" fn pow(x: f64, y: f64) -> f64 {
    let r = x.powf(y);
    if r.is_nan() && !x.is_nan() && !y.is_nan() {
        err(EDOM);
    } else if r.is_infinite() && x.is_finite() && y.is_finite() {
        err(ERANGE);
    }
    r
}
extern "win64" fn powf(x: f32, y: f32) -> f32 {
    pow(x as f64, y as f64) as f32
}
extern "win64" fn fmod(x: f64, y: f64) -> f64 {
    if y == 0.0 || x.is_infinite() {
        err(EDOM);
    }
    x % y
}
extern "win64" fn fmodf(x: f32, y: f32) -> f32 {
    fmod(x as f64, y as f64) as f32
}
extern "win64" fn hypot(x: f64, y: f64) -> f64 {
    let r = x.hypot(y);
    if r.is_infinite() && x.is_finite() && y.is_finite() {
        err(ERANGE);
    }
    r
}
extern "win64" fn hypotf(x: f32, y: f32) -> f32 {
    hypot(x as f64, y as f64) as f32
}
extern "win64" fn copysign(x: f64, y: f64) -> f64 {
    x.copysign(y)
}
extern "win64" fn copysignf(x: f32, y: f32) -> f32 {
    x.copysign(y)
}
extern "win64" fn fmin(x: f64, y: f64) -> f64 {
    x.min(y)
}
extern "win64" fn fmax(x: f64, y: f64) -> f64 {
    x.max(y)
}
extern "win64" fn fminf(x: f32, y: f32) -> f32 {
    x.min(y)
}
extern "win64" fn fmaxf(x: f32, y: f32) -> f32 {
    x.max(y)
}
extern "win64" fn ldexp(x: f64, e: i32) -> f64 {
    let r = x * 2f64.powi(e.clamp(-2100, 2100));
    // für sehr kleine Exponenten schrittweise, damit Subnormale korrekt werden
    let r = if e < -1022 { (x * 2f64.powi(-1022)) * 2f64.powi(e + 1022) } else { r };
    checked(x, r)
}
unsafe extern "win64" fn frexp(x: f64, e: *mut i32) -> f64 {
    if x == 0.0 || !x.is_finite() {
        *e = 0;
        return x;
    }
    let bits = x.to_bits();
    let mut exp = ((bits >> 52) & 0x7ff) as i32;
    if exp == 0 {
        // Subnormal: normalisieren
        let (m, e2) = (x * 2f64.powi(64), -64);
        let r = frexp(m, e);
        *e += e2;
        return r;
    }
    exp -= 1022;
    *e = exp;
    f64::from_bits((bits & !(0x7ff << 52)) | (1022u64 << 52))
}
unsafe extern "win64" fn modf(x: f64, ip: *mut f64) -> f64 {
    let t = x.trunc();
    ip.write_unaligned(t);
    if x.is_infinite() {
        0.0f64.copysign(x)
    } else {
        x - t
    }
}
extern "win64" fn lround(x: f64) -> i32 {
    x.round() as i32
}
extern "win64" fn lroundf(x: f32) -> i32 {
    x.round() as i32
}
extern "win64" fn llround(x: f64) -> i64 {
    x.round() as i64
}
extern "win64" fn lrint(x: f64) -> i32 {
    x.round_ties_even() as i32
}
extern "win64" fn llrint(x: f64) -> i64 {
    x.round_ties_even() as i64
}
extern "win64" fn _finite(x: f64) -> i32 {
    x.is_finite() as i32
}
extern "win64" fn _isnan(x: f64) -> i32 {
    x.is_nan() as i32
}

// ---- Ganzzahlen -------------------------------------------------------------------------

extern "win64" fn abs(x: i32) -> i32 {
    x.wrapping_abs()
}
extern "win64" fn labs(x: i32) -> i32 {
    x.wrapping_abs() // long ist auf Windows 32 Bit
}
extern "win64" fn llabs(x: i64) -> i64 {
    x.wrapping_abs()
}

// ---- Zahlen aus Text -----------------------------------------------------------------------
// glibc im "C"-Locale parst wie die Microsoft-CRT (Leerraum, Vorzeichen, 0x-Präfix bei Basis 0/16,
// inf/nan). `long` ist auf Windows 32 Bit: Werte außerhalb werden wie dort auf LONG_MIN/MAX
// begrenzt (ERANGE).

/// Endzeiger der strto*-Funktionen in Zeigergröße des Programms zurückschreiben (32 Bit: 4 Byte)
unsafe fn put_end(end: *mut *mut libc::c_char, e: *mut libc::c_char) {
    if !end.is_null() {
        crate::wow::put_ptr(end as *mut u8, e as usize);
    }
}

fn set_errno_from_libc() {
    let e = unsafe { *libc::__errno_location() };
    if e == libc::ERANGE {
        err(ERANGE);
    }
}

unsafe extern "win64" fn strtod(s: *const libc::c_char, end: *mut *mut libc::c_char) -> f64 {
    *libc::__errno_location() = 0;
    let mut e = std::ptr::null_mut();
    let r = libc::strtod(s, &mut e);
    put_end(end, e);
    set_errno_from_libc();
    r
}
unsafe extern "win64" fn strtof(s: *const libc::c_char, end: *mut *mut libc::c_char) -> f32 {
    *libc::__errno_location() = 0;
    let mut e = std::ptr::null_mut();
    let r = libc::strtof(s, &mut e);
    put_end(end, e);
    set_errno_from_libc();
    r
}
unsafe extern "win64" fn atof(s: *const libc::c_char) -> f64 {
    libc::strtod(s, std::ptr::null_mut())
}
pub(super) unsafe extern "win64" fn strtoll(s: *const libc::c_char, end: *mut *mut libc::c_char, base: i32) -> i64 {
    *libc::__errno_location() = 0;
    let mut e = std::ptr::null_mut();
    let r = libc::strtoll(s, &mut e, base);
    put_end(end, e);
    set_errno_from_libc();
    r
}
pub(super) unsafe extern "win64" fn strtoull(s: *const libc::c_char, end: *mut *mut libc::c_char, base: i32) -> u64 {
    *libc::__errno_location() = 0;
    let mut e = std::ptr::null_mut();
    let r = libc::strtoull(s, &mut e, base);
    put_end(end, e);
    set_errno_from_libc();
    r
}
unsafe extern "win64" fn strtol(s: *const libc::c_char, end: *mut *mut libc::c_char, base: i32) -> i32 {
    let v = strtoll(s, end, base);
    if v > i32::MAX as i64 {
        err(ERANGE);
        i32::MAX
    } else if v < i32::MIN as i64 {
        err(ERANGE);
        i32::MIN
    } else {
        v as i32
    }
}
unsafe extern "win64" fn strtoul(s: *const libc::c_char, end: *mut *mut libc::c_char, base: i32) -> u32 {
    // Wie die CRT: negatives Vorzeichen wird nach der Umwandlung angewandt (Modulo 2^32)
    *libc::__errno_location() = 0;
    let mut e = std::ptr::null_mut();
    let v = libc::strtoll(s, &mut e, base);
    put_end(end, e);
    if v > u32::MAX as i64 || v < -(u32::MAX as i64) {
        err(ERANGE);
        return u32::MAX;
    }
    v as u32
}
/// Bei Überlauf INT_MAX bzw. INT_MIN (Microsoft-Doku zu atoi).
unsafe extern "win64" fn atoi(s: *const libc::c_char) -> i32 {
    libc::strtoll(s, std::ptr::null_mut(), 10).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}
unsafe extern "win64" fn atoll(s: *const libc::c_char) -> i64 {
    libc::strtoll(s, std::ptr::null_mut(), 10)
}

// ---- Zeichenklassen (ctype, "C"-Locale) ---------------------------------------------------------
// Werte außerhalb 0..=255 (außer EOF) sind laut CRT undefiniert; wir antworten mit 0.

fn class(c: i32, t: fn(&u8) -> bool) -> i32 {
    ((0..=127).contains(&c) && t(&(c as u8))) as i32
}
extern "win64" fn isspace(c: i32) -> i32 {
    ((0..=127).contains(&c) && (c as u8 == b' ' || (9..=13).contains(&c))) as i32
}
/// Allgemeine Fassung der is…-Funktionen; `mask` mischt die Zeichenklassen aus ctype.h
extern "win64" fn _isctype(c: i32, mask: i32) -> i32 {
    let table: [(i32, extern "win64" fn(i32) -> i32); 7] =
        [(1, isupper), (2, islower), (4, isdigit), (8, isspace), (0x10, ispunct), (0x20, iscntrl), (0x80, isxdigit)];
    let mut found = table.iter().filter(|(bit, f)| mask & bit != 0 && f(c) != 0).fold(0, |v, (bit, _)| v | bit);
    if c == 32 {
        found |= mask & 0x40; // _BLANK: in der Tabelle der CRT nur das Leerzeichen, isblank nimmt den Tabulator dazu
    }
    if isalpha(c) != 0 {
        found |= mask & 0x100;
    }
    found
}
extern "win64" fn isblank(c: i32) -> i32 {
    matches!(c, 9 | 32) as i32
}
extern "win64" fn isdigit(c: i32) -> i32 {
    class(c, u8::is_ascii_digit)
}
extern "win64" fn isxdigit(c: i32) -> i32 {
    class(c, u8::is_ascii_hexdigit)
}
extern "win64" fn isalpha(c: i32) -> i32 {
    class(c, u8::is_ascii_alphabetic)
}
extern "win64" fn isalnum(c: i32) -> i32 {
    class(c, u8::is_ascii_alphanumeric)
}
extern "win64" fn isupper(c: i32) -> i32 {
    class(c, u8::is_ascii_uppercase)
}
extern "win64" fn islower(c: i32) -> i32 {
    class(c, u8::is_ascii_lowercase)
}
extern "win64" fn ispunct(c: i32) -> i32 {
    class(c, u8::is_ascii_punctuation)
}
extern "win64" fn iscntrl(c: i32) -> i32 {
    class(c, u8::is_ascii_control)
}
extern "win64" fn isgraph(c: i32) -> i32 {
    class(c, u8::is_ascii_graphic)
}
extern "win64" fn isprint(c: i32) -> i32 {
    ((0x20..=0x7e).contains(&c)) as i32
}
extern "win64" fn toupper(c: i32) -> i32 {
    if (b'a' as i32..=b'z' as i32).contains(&c) {
        c - 32
    } else {
        c
    }
}
extern "win64" fn tolower(c: i32) -> i32 {
    if (b'A' as i32..=b'Z' as i32).contains(&c) {
        c + 32
    } else {
        c
    }
}
/// Breitzeichen: ASCII nach obigen Regeln, darüber Unicode-Eigenschaften.
extern "win64" fn iswspace(c: u16) -> i32 {
    char::from_u32(c as u32).is_some_and(char::is_whitespace) as i32
}
extern "win64" fn iswdigit(c: u16) -> i32 {
    (c as u8).is_ascii_digit() as i32 * (c < 128) as i32
}
extern "win64" fn iswalpha(c: u16) -> i32 {
    char::from_u32(c as u32).is_some_and(char::is_alphabetic) as i32
}
pub(super) extern "win64" fn towupper(c: u16) -> u16 {
    char::from_u32(c as u32).map_or(c, |ch| {
        let mut u = ch.to_uppercase();
        match (u.next(), u.next()) {
            (Some(x), None) if (x as u32) < 0x10000 => x as u16,
            _ => c,
        }
    })
}
pub(super) extern "win64" fn towlower(c: u16) -> u16 {
    char::from_u32(c as u32).map_or(c, |ch| {
        let mut l = ch.to_lowercase();
        match (l.next(), l.next()) {
            (Some(x), None) if (x as u32) < 0x10000 => x as u16,
            _ => c,
        }
    })
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        sin,
        cos,
        tan,
        asin,
        acos,
        atan,
        sinh,
        cosh,
        tanh,
        asinh,
        acosh,
        atanh,
        exp,
        exp2,
        expm1,
        log,
        log10,
        log2,
        log1p,
        sqrt,
        cbrt,
        floor,
        ceil,
        fabs,
        round,
        trunc,
        rint,
        nearbyint,
        sinf,
        cosf,
        tanf,
        asinf,
        acosf,
        atanf,
        sinhf,
        coshf,
        tanhf,
        expf,
        exp2f,
        logf,
        log10f,
        log2f,
        sqrtf,
        cbrtf,
        floorf,
        ceilf,
        fabsf,
        roundf,
        truncf,
        atan2,
        atan2f,
        pow,
        powf,
        fmod,
        fmodf,
        hypot,
        hypotf,
        copysign,
        copysignf,
        fmin,
        fmax,
        fmaxf,
        fminf,
        ldexp,
        frexp,
        modf,
        lround,
        lroundf,
        llround,
        lrint,
        llrint,
        _finite,
        _isnan,
        abs,
        labs,
        llabs,
        strtod,
        strtof,
        atof,
        strtoll,
        strtoull,
        strtol,
        strtoul,
        atoi,
        atoll,
        isspace,
        isblank,
        _isctype,
        isdigit,
        isxdigit,
        isalpha,
        isalnum,
        isupper,
        islower,
        _control87,
        _controlfp,
        _controlfp_s,
        _statusfp,
        _clearfp,
        ispunct,
        iscntrl,
        isgraph,
        isprint,
        toupper,
        tolower,
        iswspace,
        iswdigit,
        iswalpha,
        towupper,
        towlower,
    ];
    for (alias, f) in [
        ("_hypot", hypot as *const () as usize),
        ("_hypotf", hypotf as *const () as usize),
        ("_copysign", copysign as *const () as usize),
        ("_abs64", llabs as *const () as usize),
        ("_atoi64", atoll as *const () as usize),
        ("_strtoi64", strtoll as *const () as usize),
        ("_strtoui64", strtoull as *const () as usize),
        ("atol", atoi as *const () as usize),
    ] {
        v.push((alias, f));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frexp_ldexp_roundtrip() {
        for x in [1.0, 0.75, -12345.678, 1e-310, 3e300] {
            let mut e = 0;
            let m = unsafe { frexp(x, &mut e) };
            assert!((0.5..1.0).contains(&m.abs()), "{x} → {m}");
            assert_eq!(ldexp(m, e), x);
        }
    }
}
