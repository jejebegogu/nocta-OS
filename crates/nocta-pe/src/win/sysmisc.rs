//! Weitere kernel32-Funktionen: Versionsprüfung (VerifyVersionInfo), Systeminformationen,
//! Laufwerke, Fehlermeldungstexte (FormatMessage), private Heaps.
//!
//! Quelle: Microsoft-Dokumentation der jeweiligen Funktionen und Strukturen.

#![allow(non_snake_case)]

use super::fs::{put_w, str_a, str_w};
use super::kernel32::{Bool, FALSE, TRUE};
use super::sysinfo::VERSION;
use crate::{teb, wow};

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_MR_MID_NOT_FOUND: u32 = 317;
const ERROR_OLD_WIN_VERSION: u32 = 1150;
const ERROR_NOT_SUPPORTED: u32 = 50;

// ---- VerSetConditionMask / VerifyVersionInfo ------------------------------------------------

const VER_MINORVERSION: u32 = 0x01;
const VER_MAJORVERSION: u32 = 0x02;
const VER_BUILDNUMBER: u32 = 0x04;
const VER_PLATFORMID: u32 = 0x08;
const VER_SERVICEPACKMINOR: u32 = 0x10;
const VER_SERVICEPACKMAJOR: u32 = 0x20;
const VER_SUITENAME: u32 = 0x40;
const VER_PRODUCT_TYPE: u32 = 0x80;

/// Die Maske ist nur für VerifyVersionInfo bestimmt: je Merkmal 3 Bit an Stelle seines Bits.
extern "win64" fn VerSetConditionMask(mask: u64, type_bit: u32, cond: u8) -> u64 {
    let mut m = mask;
    for i in 0..8 {
        if type_bit & (1 << i) != 0 {
            m = (m & !(7u64 << (3 * i))) | ((cond as u64 & 7) << (3 * i));
        }
    }
    m
}

fn cond_of(mask: u64, bit: u32) -> u8 {
    ((mask >> (3 * bit.trailing_zeros())) & 7) as u8
}

fn compare(have: u32, want: u32, cond: u8) -> bool {
    match cond {
        1 => have == want,        // VER_EQUAL
        2 => have > want,         // VER_GREATER
        3 => have >= want,        // VER_GREATER_EQUAL
        4 => have < want,         // VER_LESS
        5 => have <= want,        // VER_LESS_EQUAL
        6 => have & want == want, // VER_AND (Suite)
        7 => have & want != 0,    // VER_OR
        _ => false,
    }
}

/// OSVERSIONINFOEXW: Größe, Major, Minor, Build, Plattform, CSDVersion[128], SP-Major/Minor (WORD),
/// SuiteMask (WORD), ProductType (BYTE) – ohne Zeiger, in 32 und 64 Bit gleich
unsafe extern "win64" fn VerifyVersionInfoW(info: *const u8, type_mask: u32, cond_mask: u64) -> Bool {
    if info.is_null() || type_mask == 0 || cond_mask == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let d = |o: usize| std::ptr::read_unaligned(info.add(o) as *const u32);
    let w = |o: usize| std::ptr::read_unaligned(info.add(o) as *const u16) as u32;
    let mut ok = true;
    // Major/Minor/Service Pack werden hierarchisch verglichen (Bedingung des ersten Merkmals)
    let parts = [
        (VER_MAJORVERSION, VERSION.0, d(4)),
        (VER_MINORVERSION, VERSION.1, d(8)),
        (VER_SERVICEPACKMAJOR, 0, w(276)),
        (VER_SERVICEPACKMINOR, 0, w(278)),
    ];
    let used: Vec<_> = parts.iter().filter(|p| type_mask & p.0 != 0).collect();
    if let Some(first) = used.first() {
        let cond = cond_of(cond_mask, first.0);
        let have: Vec<u32> = used.iter().map(|p| p.1).collect();
        let want: Vec<u32> = used.iter().map(|p| p.2).collect();
        let o = have.cmp(&want);
        ok &= match cond {
            1 => o.is_eq(),
            2 => o.is_gt(),
            3 => o.is_ge(),
            4 => o.is_lt(),
            5 => o.is_le(),
            _ => false,
        };
    }
    if type_mask & VER_BUILDNUMBER != 0 {
        ok &= compare(VERSION.2, d(12), cond_of(cond_mask, VER_BUILDNUMBER));
    }
    if type_mask & VER_PLATFORMID != 0 {
        ok &= compare(2, d(16), cond_of(cond_mask, VER_PLATFORMID));
    }
    if type_mask & VER_SUITENAME != 0 {
        ok &= compare(0x100, w(280), cond_of(cond_mask, VER_SUITENAME));
    }
    if type_mask & VER_PRODUCT_TYPE != 0 {
        ok &= compare(1, *info.add(282) as u32, cond_of(cond_mask, VER_PRODUCT_TYPE));
    }
    if ok {
        TRUE
    } else {
        teb::set_last_error(ERROR_OLD_WIN_VERSION);
        FALSE
    }
}
unsafe extern "win64" fn VerifyVersionInfoA(info: *const u8, type_mask: u32, cond_mask: u64) -> Bool {
    // OSVERSIONINFOEXA: CSDVersion hat 128 Byte statt 128 WCHAR → Rest um 128 versetzt
    let mut b = [0u8; 284];
    std::ptr::copy_nonoverlapping(info, b.as_mut_ptr(), 20);
    std::ptr::copy_nonoverlapping(info.add(148), b.as_mut_ptr().add(276), 8);
    VerifyVersionInfoW(b.as_ptr(), type_mask, cond_mask)
}

// ---- GetSystemInfo -------------------------------------------------------------------------

/// SYSTEM_INFO in der Zeigerbreite des Programms
unsafe fn system_info(out: *mut u8, native: bool) {
    let ps = wow::ptr_size();
    let x86 = wow::active();
    let ncpu = libc::sysconf(libc::_SC_NPROCESSORS_ONLN).clamp(1, if x86 { 32 } else { 64 }) as u32;
    let arch: u16 = if x86 && !native { 0 } else { 9 }; // INTEL bzw. AMD64
    let (min, max): (usize, usize) = if x86 && !native { (0x10000, 0x7FFE_FFFF) } else { (0x10000, 0x7FFF_FFFE_FFFF) };
    let mut o = 0;
    std::ptr::write_unaligned(out as *mut u16, arch);
    std::ptr::write_unaligned(out.add(2) as *mut u16, 0);
    std::ptr::write_unaligned(out.add(4) as *mut u32, 4096); // dwPageSize
    o += 8;
    wow::put_ptr(out.add(o), min);
    o += ps;
    wow::put_ptr(out.add(o), max);
    o += ps;
    wow::put_ptr(out.add(o), if ncpu >= 64 { usize::MAX } else { (1usize << ncpu) - 1 });
    o += ps;
    std::ptr::write_unaligned(out.add(o) as *mut u32, ncpu);
    std::ptr::write_unaligned(out.add(o + 4) as *mut u32, if arch == 0 { 586 } else { 8664 }); // dwProcessorType
    std::ptr::write_unaligned(out.add(o + 8) as *mut u32, 0x10000); // dwAllocationGranularity
    std::ptr::write_unaligned(out.add(o + 12) as *mut u16, 6); // wProcessorLevel
    std::ptr::write_unaligned(out.add(o + 14) as *mut u16, 0); // wProcessorRevision
}
unsafe extern "win64" fn GetSystemInfo(out: *mut u8) {
    system_info(out, false)
}
unsafe extern "win64" fn GetNativeSystemInfo(out: *mut u8) {
    system_info(out, true)
}

// ---- Laufwerke -----------------------------------------------------------------------------

/// Laufwerk eines Stammpfads („C:\“, NULL = aktuelles) auflösen
fn drive_of(root: Option<String>) -> Option<String> {
    let r = root.unwrap_or_else(super::paths::current_dir_windows);
    let letter = r.chars().next().filter(|c| c.is_ascii_alphabetic())?;
    if r.chars().nth(1) != Some(':') {
        return None;
    }
    let d = format!("{}:\\", letter.to_ascii_uppercase());
    super::paths::to_unix_raw(&d).ok().filter(|p| p.is_dir()).map(|_| d)
}

fn get_drive_type(root: Option<String>) -> u32 {
    if drive_of(root).is_some() {
        3 // DRIVE_FIXED
    } else {
        1 // DRIVE_NO_ROOT_DIR
    }
}
unsafe extern "win64" fn GetDriveTypeW(root: *const u16) -> u32 {
    get_drive_type(str_w(root))
}
unsafe extern "win64" fn GetDriveTypeA(root: *const u8) -> u32 {
    get_drive_type(str_a(root))
}

/// GetVolumeInformationW: Bezeichnung „Nocta“, Dateisystem „NTFS“ (Programme prüfen oft darauf;
/// das darunterliegende Linux-Dateisystem wird nicht gemeldet), Seriennummer aus dem Pfad
#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "win64" fn GetVolumeInformationW(
    root: *const u16,
    name: *mut u16,
    name_len: u32,
    serial: *mut u32,
    max_comp: *mut u32,
    flags: *mut u32,
    fs_name: *mut u16,
    fs_len: u32,
) -> Bool {
    let Some(d) = drive_of(str_w(root)) else {
        teb::set_last_error(ERROR_PATH_NOT_FOUND);
        return FALSE;
    };
    let fill = |buf: *mut u16, len: u32, s: &str| -> bool { buf.is_null() || put_w(s, buf, len) < len };
    if !fill(name, name_len, "Nocta") || !fill(fs_name, fs_len, "NTFS") {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return FALSE;
    }
    if !serial.is_null() {
        let p = super::paths::to_unix_raw(&d).unwrap_or_default();
        *serial = p.as_os_str().as_encoded_bytes().iter().fold(0x811C_9DC5u32, |h, &b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    }
    if !max_comp.is_null() {
        *max_comp = 255;
    }
    if !flags.is_null() {
        // FILE_CASE_SENSITIVE_SEARCH | FILE_CASE_PRESERVED_NAMES | FILE_UNICODE_ON_DISK
        *flags = 0x1 | 0x2 | 0x4;
    }
    TRUE
}

// ---- FormatMessage -------------------------------------------------------------------------

const FORMAT_MESSAGE_ALLOCATE_BUFFER: u32 = 0x100;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x200;
const FORMAT_MESSAGE_FROM_STRING: u32 = 0x400;
const FORMAT_MESSAGE_FROM_HMODULE: u32 = 0x800;
const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x1000;
const FORMAT_MESSAGE_ARGUMENT_ARRAY: u32 = 0x2000;
const FORMAT_MESSAGE_MAX_WIDTH_MASK: u32 = 0xFF;

/// Systemmeldungen (Wortlaut der englischen Windows-Meldungen) für häufige Fehlercodes
fn system_message(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "The operation completed successfully.",
        1 => "Incorrect function.",
        2 => "The system cannot find the file specified.",
        3 => "The system cannot find the path specified.",
        4 => "The system cannot open the file.",
        5 => "Access is denied.",
        6 => "The handle is invalid.",
        8 => "Not enough memory resources are available to process this command.",
        14 => "Not enough memory resources are available to complete this operation.",
        15 => "The system cannot find the drive specified.",
        16 => "The directory cannot be removed.",
        17 => "The system cannot move the file to a different disk drive.",
        18 => "There are no more files.",
        19 => "The media is write protected.",
        21 => "The device is not ready.",
        23 => "Data error (cyclic redundancy check).",
        25 => "The drive cannot locate a specific area or track on the disk.",
        29 => "The system cannot write to the specified device.",
        30 => "The system cannot read from the specified device.",
        32 => "The process cannot access the file because it is being used by another process.",
        33 => "The process cannot access the file because another process has locked a portion of the file.",
        38 => "Reached the end of the file.",
        39 => "The disk is full.",
        50 => "The request is not supported.",
        53 => "The network path was not found.",
        80 => "The file exists.",
        82 => "The directory or file cannot be created.",
        87 => "The parameter is incorrect.",
        109 => "The pipe has been ended.",
        111 => "The file name is too long.",
        112 => "There is not enough space on the disk.",
        122 => "The data area passed to a system call is too small.",
        123 => "The filename, directory name, or volume label syntax is incorrect.",
        126 => "The specified module could not be found.",
        127 => "The specified procedure could not be found.",
        145 => "The directory is not empty.",
        183 => "Cannot create a file when that file already exists.",
        193 => "%1 is not a valid Win32 application.",
        203 => "The system could not find the environment option that was entered.",
        206 => "The filename or extension is too long.",
        234 => "More data is available.",
        258 => "The wait operation timed out.",
        259 => "No more data is available.",
        267 => "The directory name is invalid.",
        1004 => "Invalid flags.",
        1008 => "An attempt was made to reference a token that does not exist.",
        1150 => "The specified program requires a newer version of Windows.",
        1223 => "The operation was canceled by the user.",
        1300 => "Not all privileges or groups referenced are assigned to the caller.",
        1314 => "A required privilege is not held by the client.",
        1392 => "The file or directory is corrupted and unreadable.",
        _ => return None,
    })
}

/// Einfügungen %1 … %99 (mit !fmt!), %0 (Ende ohne Zeilenumbruch), %n, %%, %t, %r
unsafe fn expand(text: &str, args: usize, wide: bool, ignore: bool) -> (String, bool) {
    let mut out = String::new();
    let mut no_newline = false;
    let c: Vec<char> = text.chars().collect();
    let ps = wow::ptr_size();
    let mut i = 0;
    while i < c.len() {
        if c[i] != '%' || i + 1 >= c.len() {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let n = c[i + 1];
        match n {
            '0' => {
                no_newline = true;
                break;
            }
            '1'..='9' => {
                let mut j = i + 1;
                let mut num = 0usize;
                while j < c.len() && c[j].is_ascii_digit() && j < i + 3 {
                    num = num * 10 + c[j].to_digit(10).unwrap() as usize;
                    j += 1;
                }
                let mut fmt = String::from("s");
                if j < c.len() && c[j] == '!' {
                    if let Some(end) = c[j + 1..].iter().position(|&x| x == '!') {
                        fmt = c[j + 1..j + 1 + end].iter().collect();
                        j += end + 2;
                    }
                }
                if ignore || args == 0 {
                    out.extend(&c[i..j]);
                } else {
                    let v = wow::get_ptr((args + (num - 1) * ps) as *const u8);
                    let f = fmt.trim_start_matches(|x: char| x.is_ascii_digit() || x == '-' || x == '.');
                    out += &match f.chars().last() {
                        Some('s') | Some('S') => {
                            let wide_s = if f.contains('S') { !wide } else { wide };
                            if wide_s { str_w(v as *const u16) } else { str_a(v as *const u8) }.unwrap_or_default()
                        }
                        Some('d') | Some('i') => (v as u32 as i32).to_string(),
                        Some('u') => (v as u32).to_string(),
                        Some('x') => format!("{:x}", v as u32),
                        Some('X') => format!("{:X}", v as u32),
                        Some('c') => char::from_u32(v as u32).map(String::from).unwrap_or_default(),
                        _ => String::new(),
                    };
                }
                i = j;
                continue;
            }
            'n' => out.push_str("\r\n"),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            _ => out.push(n), // %% %. %! usw.
        }
        i += 2;
    }
    (out, no_newline)
}

unsafe fn format_message(flags: u32, src: usize, id: u32, args: usize, wide: bool) -> Result<String, u32> {
    let template = if flags & FORMAT_MESSAGE_FROM_STRING != 0 {
        if wide { str_w(src as *const u16) } else { str_a(src as *const u8) }.ok_or(ERROR_INVALID_PARAMETER)?
    } else if flags & FORMAT_MESSAGE_FROM_SYSTEM != 0 {
        // Meldungstabellen aus Modulen (FROM_HMODULE ohne FROM_SYSTEM) gibt es noch nicht
        let _ = FORMAT_MESSAGE_FROM_HMODULE;
        let m = system_message(id).ok_or(ERROR_MR_MID_NOT_FOUND)?;
        format!("{m}\r\n")
    } else {
        return Err(ERROR_MR_MID_NOT_FOUND);
    };
    let _ = FORMAT_MESSAGE_ARGUMENT_ARRAY; // va_list und Feld sind in beiden Breiten ein Zeiger auf Werte
    let (mut s, _) = expand(&template, args, wide, flags & FORMAT_MESSAGE_IGNORE_INSERTS != 0);
    if flags & FORMAT_MESSAGE_MAX_WIDTH_MASK == FORMAT_MESSAGE_MAX_WIDTH_MASK {
        s = s.replace("\r\n", " ").trim_end().to_string();
    }
    Ok(s)
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn FormatMessageW(flags: u32, src: usize, id: u32, _lang: u32, buf: *mut u16, size: u32, args: usize) -> u32 {
    let s = match format_message(flags, src, id, args, true) {
        Ok(s) => s,
        Err(e) => {
            // Wie Windows: bei ALLOCATE_BUFFER zeigt *lpBuffer nach einem Fehler auf NULL
            // (Programme geben ihn danach ungeprüft mit LocalFree frei)
            if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 && !buf.is_null() {
                wow::put_ptr(buf as *mut u8, 0);
            }
            teb::set_last_error(e);
            return 0;
        }
    };
    let w: Vec<u16> = s.encode_utf16().chain([0]).collect();
    if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 {
        let p = super::heap::malloc(w.len().max(size as usize) * 2) as *mut u16;
        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
        wow::put_ptr(buf as *mut u8, p as usize);
    } else {
        if buf.is_null() || (size as usize) < w.len() {
            teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    }
    w.len() as u32 - 1
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn FormatMessageA(flags: u32, src: usize, id: u32, _lang: u32, buf: *mut u8, size: u32, args: usize) -> u32 {
    let s = match format_message(flags, src, id, args, false) {
        Ok(s) => s,
        Err(e) => {
            // Wie Windows: bei ALLOCATE_BUFFER zeigt *lpBuffer nach einem Fehler auf NULL
            // (Programme geben ihn danach ungeprüft mit LocalFree frei)
            if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 && !buf.is_null() {
                wow::put_ptr(buf as *mut u8, 0);
            }
            teb::set_last_error(e);
            return 0;
        }
    };
    let b: Vec<u8> = s.bytes().chain([0]).collect();
    if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 {
        let p = super::heap::malloc(b.len().max(size as usize));
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        wow::put_ptr(buf, p as usize);
    } else {
        if buf.is_null() || (size as usize) < b.len() {
            teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
    }
    b.len() as u32 - 1
}

// ---- Heaps, Speicher, Threads --------------------------------------------------------------

/// Private Heaps teilen sich den Prozess-Heap (HeapAlloc beachtet das Handle nicht). HeapDestroy
/// gibt deshalb die Blöcke eines Heaps nicht gesammelt frei (KI-PE-015).
extern "win64" fn HeapCreate(_opts: u32, _init: usize, _max: usize) -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x0051_0000);
    NEXT.fetch_add(0x1_0000, std::sync::atomic::Ordering::Relaxed)
}
extern "win64" fn HeapDestroy(_h: usize) -> Bool {
    TRUE
}

unsafe extern "win64" fn VirtualQueryEx(process: usize, addr: usize, info: *mut u8, len: usize) -> usize {
    // Nur der eigene Prozess (Pseudo-Handle -1); fremde Prozesse haben einen anderen Adressraum
    if process != usize::MAX && process as u32 != u32::MAX {
        teb::set_last_error(ERROR_NOT_SUPPORTED);
        return 0;
    }
    if wow::active() {
        super::wow32k::VirtualQuery32(addr, info, len)
    } else {
        super::kernel32::VirtualQuery(addr, info as *mut _, len)
    }
}

/// DLL-Suchreihenfolge: eingebaute DLLs sind immer „System“-DLLs, fremde DLLs sucht LoadLibrary
/// ohnehin nur neben der EXE und im angegebenen Pfad – die Einschränkung ist damit erfüllt.
// ---- Aktivierungskontexte (Side-by-Side) ----------------------------------------------------
// nocta-pe hat je DLL genau eine Fassung (z. B. comctl32 6), Manifeste wählen also nichts aus.
// Kontexte werden trotzdem echt verwaltet (Handles, Stapel je Thread, Referenzen), damit
// Programme wie MFC sie anlegen, aktivieren und abfragen können (KI-PE-031).

/// (Handle, Referenzen, Datei mit dem Manifest als Windows-Pfad)
static ACTCTX: std::sync::Mutex<Vec<(usize, u32, Option<String>)>> = std::sync::Mutex::new(Vec::new());
thread_local! {
    static ACT_STACK: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) }; // (Handle, Cookie)
}

/// CreateActCtxW(ACTCTXW*) → Handle; cbSize muss stimmen. lpSource folgt auf cbSize und dwFlags.
unsafe extern "win64" fn CreateActCtxW(ctx: *const u8) -> usize {
    create_actctx(ctx, |p| super::fs::str_w(p as *const u16))
}
unsafe extern "win64" fn CreateActCtxA(ctx: *const u8) -> usize {
    create_actctx(ctx, |p| super::fs::str_a(p as *const u8))
}
unsafe fn create_actctx(ctx: *const u8, read: impl Fn(usize) -> Option<String>) -> usize {
    if ctx.is_null() || *(ctx as *const u32) < 4 * 2 + wow::ptr_size() as u32 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return usize::MAX; // INVALID_HANDLE_VALUE
    }
    new_actctx(read(wow::get_ptr(ctx.add(8))))
}
fn new_actctx(source: Option<String>) -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x4143_0000);
    let h = NEXT.fetch_add(16, std::sync::atomic::Ordering::Relaxed);
    ACTCTX.lock().unwrap().push((h, 1, source));
    h
}
/// Aktivierungskontext eines Moduls (einmal angelegt, lebt bis zum Prozessende)
fn module_actctx(base: usize) -> usize {
    static MODS: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
    let mut m = MODS.lock().unwrap();
    if let Some(e) = m.iter().find(|e| e.0 == base) {
        return e.1;
    }
    let h = new_actctx(super::fs::module_path(base));
    m.push((base, h));
    h
}
fn actctx_known(h: usize) -> bool {
    h == 0 || ACTCTX.lock().unwrap().iter().any(|e| e.0 == h)
}
extern "win64" fn AddRefActCtx(h: usize) {
    if let Some(e) = ACTCTX.lock().unwrap().iter_mut().find(|e| e.0 == h) {
        e.1 += 1;
    }
}
extern "win64" fn ReleaseActCtx(h: usize) {
    let mut v = ACTCTX.lock().unwrap();
    if let Some(k) = v.iter().position(|e| e.0 == h) {
        v[k].1 -= 1;
        if v[k].1 == 0 {
            v.remove(k);
        }
    }
}
unsafe extern "win64" fn ActivateActCtx(h: usize, cookie: *mut u8) -> Bool {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x100);
    if !actctx_known(h) || cookie.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let c = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ACT_STACK.with(|s| s.borrow_mut().push((h, c)));
    wow::put_ptr(cookie, c);
    TRUE
}
/// DeactivateActCtx(Flags, Cookie): nur der oberste Kontext (oder mit DEACTIVATE_ACTCTX_FLAG_FORCE_EARLY_DEACTIVATION = 1 auch tiefere)
extern "win64" fn DeactivateActCtx(flags: u32, cookie: usize) -> Bool {
    ACT_STACK.with(|s| {
        let mut s = s.borrow_mut();
        match s.iter().rposition(|e| e.1 == cookie) {
            Some(k) if k + 1 == s.len() || flags & 1 != 0 => {
                s.truncate(k);
                TRUE
            }
            _ => {
                teb::set_last_error(14015); // ERROR_SXS_INVALID_DEACTIVATION
                FALSE
            }
        }
    })
}
unsafe extern "win64" fn GetCurrentActCtx(out: *mut u8) -> Bool {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let h = ACT_STACK.with(|s| s.borrow().last().map_or(0, |e| e.0));
    AddRefActCtx(h);
    wow::put_ptr(out, h);
    TRUE
}
/// Struktur mit Texten dahinter: Zeigerfelder zeigen auf den Text im selben Puffer
struct WithTexts {
    head: Vec<u8>,
    /// (Versatz des Zeigerfelds, Text)
    texts: Vec<(usize, Vec<u16>)>,
}
impl WithTexts {
    fn new() -> Self {
        WithTexts { head: Vec::new(), texts: Vec::new() }
    }
    fn u32(&mut self, v: u32) {
        self.head.extend_from_slice(&v.to_le_bytes());
    }
    /// Zeigerfeld; ein leerer Text wird NULL
    fn text(&mut self, s: &str) {
        let ps = wow::ptr_size();
        self.head.resize(self.head.len().next_multiple_of(ps), 0);
        if !s.is_empty() {
            self.texts.push((self.head.len(), s.encode_utf16().chain([0]).collect()));
        }
        self.head.resize(self.head.len() + ps, 0);
    }
    fn build(mut self, buf: usize) -> Vec<u8> {
        let ps = wow::ptr_size();
        self.head.resize(self.head.len().next_multiple_of(ps), 0);
        for (field, text) in self.texts {
            let at = buf + self.head.len();
            self.head[field..field + ps].copy_from_slice(&at.to_le_bytes()[..ps]);
            self.head.extend(text.iter().flat_map(|u| u.to_le_bytes()));
        }
        self.head
    }
}
/// Länge in Bytes ohne Nullzeichen, wie in den Strukturen des Aktivierungskontexts
fn wide_bytes(s: &str) -> u32 {
    2 * s.encode_utf16().count() as u32
}
/// Ausführliche Angaben zu einem Kontext: die Datei selbst als einzige Baugruppe. Abhängigkeiten
/// (etwa Common Controls 6) sind eingebaut und haben kein eigenes Manifest (KI-PE-031).
/// Klasse 2 ACTIVATION_CONTEXT_DETAILED_INFORMATION, 3 ACTIVATION_CONTEXT_ASSEMBLY_DETAILED_INFORMATION
fn context_details(h: usize, class: u32, assembly: u32, buf: usize) -> Option<Vec<u8>> {
    const PATH_NONE: u32 = 1;
    const PATH_WIN32_FILE: u32 = 2;
    let file = match h {
        0 => super::fs::module_path(0)?, // Kontext des Prozesses
        _ => ACTCTX.lock().unwrap().iter().find(|e| e.0 == h)?.2.clone()?,
    };
    let manifest = super::paths::to_unix(&file).ok().and_then(|p| super::winrt::manifest_file(&p));
    let manifest = manifest.map_or_else(|| file.clone(), |p| super::paths::to_windows(&p));
    let dir = file.rsplit_once('\\').map_or(String::new(), |(d, _)| format!("{d}\\"));
    let mut s = WithTexts::new();
    match (class, assembly) {
        (2, _) => {
            for v in [0, 1, 1, PATH_WIN32_FILE, wide_bytes(&manifest), PATH_NONE, 0, PATH_WIN32_FILE, wide_bytes(&dir)] {
                s.u32(v);
            }
            for t in [&manifest, "", &dir] {
                s.text(t);
            }
        }
        // 1 = Wurzel, die 0 bezeichnet sie ebenfalls
        (3, 0 | 1) => {
            s.u32(0);
            s.u32(0); // Kennung der Baugruppe: nicht angegeben
            s.u32(PATH_WIN32_FILE);
            s.u32(wide_bytes(&manifest));
            s.head.extend_from_slice(&[0; 8]); // Zeitpunkt der letzten Änderung: nicht angegeben
            for v in [PATH_NONE, 0, 0, 0, 0, 1, 0, 0, 0, 0] {
                s.u32(v); // Richtlinie (Art, Länge, Zeit), Sprachdatei, Fassungen, Ordnername
            }
            for t in ["", &manifest, "", ""] {
                s.text(t);
            }
            s.u32(0); // Dateien
        }
        _ => return None,
    }
    Some(s.build(buf))
}

/// QueryActCtxW: ActivationContextBasicInformation (1), die ausführlichen Angaben zum Kontext
/// (2, 3) und RunlevelInformationInActivationContext (5, immer „asInvoker“); andere
/// Klassen melden ERROR_INVALID_PARAMETER (KI-PE-031)
unsafe extern "win64" fn QueryActCtxW(
    flags: u32,
    h: usize,
    sub: *const u32,
    class: u32,
    buf: *mut u8,
    len: usize,
    needed: *mut usize,
) -> Bool {
    const QUERY_USE_ACTIVE: u32 = 0x4;
    const QUERY_IS_HMODULE: u32 = 0x8;
    const QUERY_IS_ADDRESS: u32 = 0x10;
    let h = if flags & QUERY_USE_ACTIVE != 0 {
        ACT_STACK.with(|s| s.borrow().last().map_or(0, |e| e.0))
    } else if flags & (QUERY_IS_HMODULE | QUERY_IS_ADDRESS) != 0 {
        // Kontext des Moduls (aus seinem Manifest): je Modul ein fester Kontext
        let base = if flags & QUERY_IS_HMODULE != 0 { Some(h) } else { crate::modules::containing(h).map(|m| m.base) };
        // Adressen außerhalb geladener DLLs gehören zum Hauptprogramm
        let base = base.unwrap_or_else(|| *crate::win::kernel32::MAIN_IMAGE.lock().unwrap());
        module_actctx(base)
    } else {
        h
    };
    let ps = wow::ptr_size();
    let bytes: Vec<u8> = match class {
        1 => {
            let mut v = vec![0u8; 2 * ps];
            v[..ps].copy_from_slice(&h.to_le_bytes()[..ps]);
            v
        }
        2 | 3 => {
            let index = if sub.is_null() { 0 } else { sub.read_unaligned() };
            match context_details(h, class, index, buf as usize) {
                Some(b) => b,
                None => {
                    teb::set_last_error(ERROR_INVALID_PARAMETER);
                    return FALSE;
                }
            }
        }
        5 => [0u32, 1, 0].iter().flat_map(|x| x.to_le_bytes()).collect(), // Flags, ACTCTX_RUN_LEVEL_AS_INVOKER, UiAccess
        _ => {
            eprintln!("nocta-pe: QueryActCtxW: Informationsklasse {class} wird nicht unterstützt (KI-PE-031)");
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            return FALSE;
        }
    };
    if !needed.is_null() {
        wow::put_ptr(needed as *mut u8, bytes.len());
    }
    if buf.is_null() || len < bytes.len() {
        teb::set_last_error(122);
        return FALSE;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes.len());
    TRUE
}
/// Keine Side-by-Side-Abschnitte vorhanden
extern "win64" fn FindActCtxSectionStringW(_f: u32, _g: usize, _id: u32, _s: usize, _out: usize) -> Bool {
    teb::set_last_error(14007); // ERROR_SXS_KEY_NOT_FOUND
    FALSE
}

/// SetDllDirectoryW(Pfad): NULL = Standard-Suchreihenfolge, "" = ohne aktuellen Ordner,
/// sonst Ordner statt des aktuellen Ordners (nach dem Programmordner)
unsafe extern "win64" fn SetDllDirectoryW(p: *const u16) -> Bool {
    set_dll_dir(if p.is_null() { None } else { super::fs::str_w(p) })
}
unsafe extern "win64" fn SetDllDirectoryA(p: *const u8) -> Bool {
    set_dll_dir(if p.is_null() { None } else { super::fs::str_a(p) })
}
fn set_dll_dir(p: Option<String>) -> Bool {
    let v = match p {
        None => None,
        Some(s) if s.is_empty() => Some(None),
        Some(s) => match super::paths::to_unix(&s) {
            Ok(d) => Some(Some(d)),
            Err(_) => {
                teb::set_last_error(ERROR_INVALID_PARAMETER);
                return FALSE;
            }
        },
    };
    *crate::modules::DLL_DIR.lock().unwrap() = v;
    TRUE
}
/// GetDllDirectoryW(Länge, Puffer): Länge ohne Null, bzw. nötige Größe mit Null
unsafe extern "win64" fn GetDllDirectoryW(len: u32, buf: *mut u16) -> u32 {
    let d = crate::modules::DLL_DIR.lock().unwrap().clone().flatten();
    let s: Vec<u16> = d.map(|d| super::paths::to_windows(&d)).unwrap_or_default().encode_utf16().collect();
    if (len as usize) <= s.len() || buf.is_null() {
        return s.len() as u32 + 1;
    }
    std::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len());
    *buf.add(s.len()) = 0;
    s.len() as u32
}
/// AddDllDirectory(Pfad) → Kennung (DLL_DIRECTORY_COOKIE); nocta-pe durchsucht diese Ordner bei
/// jedem Laden (Windows nur mit LOAD_LIBRARY_SEARCH_USER_DIRS bzw. SetDefaultDllDirectories)
unsafe extern "win64" fn AddDllDirectory(p: *const u16) -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x1000);
    let Some(d) = super::fs::str_w(p).filter(|s| s.len() > 2 && s.as_bytes()[1] == b':').and_then(|s| super::paths::to_unix(&s).ok())
    else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    crate::modules::ADDED_DIRS.lock().unwrap().push((id, d));
    id
}
extern "win64" fn RemoveDllDirectory(cookie: usize) -> Bool {
    let mut v = crate::modules::ADDED_DIRS.lock().unwrap();
    let n = v.len();
    v.retain(|(id, _)| *id != cookie);
    if v.len() == n {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    TRUE
}

extern "win64" fn SetDefaultDllDirectories(flags: u32) -> Bool {
    if flags == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    TRUE
}
/// SearchPath sucht nicht im aktuellen Ordner zuerst, wenn das verlangt ist – nocta-pe tut das
/// nie zuerst, beide Modi werden angenommen
extern "win64" fn SetSearchPathMode(flags: u32) -> Bool {
    if flags & 0x3 == 0 || flags & 0x3 == 0x3 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    TRUE
}
/// DEP ist im Prozess immer aktiv (Linux setzt NX für nicht ausführbare Seiten)
extern "win64" fn SetProcessDEPPolicy(flags: u32) -> Bool {
    if flags & 1 == 0 {
        teb::set_last_error(5); // DEP lässt sich nicht abschalten
        return FALSE;
    }
    TRUE
}

/// WOW64-Dateisystemumleitung (System32 → SysWOW64) gibt es in nocta-pe nicht: 32-Bit-Programme
/// sehen dieselben Ordner. Ab- und Wiedereinschalten ist deshalb ohne Wirkung und gelingt.
unsafe extern "win64" fn Wow64DisableWow64FsRedirection(old: *mut u8) -> Bool {
    if !old.is_null() {
        wow::put_ptr(old, 0);
    }
    TRUE
}
extern "win64" fn Wow64RevertWow64FsRedirection(_old: usize) -> Bool {
    TRUE
}
extern "win64" fn Wow64EnableWow64FsRedirection(_enable: u8) -> u8 {
    1
}

// ---- Atome ----------------------------------------------------------------------------------
// Ganzzahl-Atome (MAKEINTATOM, „#123“) sind 1…0xBFFF, Text-Atome 0xC000…0xFFFF mit Zähler,
// Groß-/Kleinschreibung egal. Globale und lokale Atome teilen sich eine Tabelle (ein Prozess).

static ATOMS: std::sync::Mutex<Vec<Option<(String, u32)>>> = std::sync::Mutex::new(Vec::new());

/// Name aus einem Zeiger oder MAKEINTATOM-Wert
unsafe fn atom_name(p: usize, wide: bool) -> Option<Result<u16, String>> {
    if p == 0 {
        return None;
    }
    if p >> 16 == 0 {
        return Some(Ok(p as u16));
    }
    let s = if wide { str_w(p as *const u16) } else { str_a(p as *const u8) }?;
    if let Some(n) = s.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()) {
        return Some(Ok(n.min(0xFFFF) as u16));
    }
    Some(Err(s))
}

unsafe fn add_atom(p: usize, wide: bool) -> u16 {
    match atom_name(p, wide) {
        Some(Ok(n)) if (1..0xC000).contains(&n) => n,
        Some(Err(s)) if !s.is_empty() && s.len() <= 255 => {
            let mut t = ATOMS.lock().unwrap();
            if let Some(i) = t.iter().position(|e| e.as_ref().is_some_and(|(n, _)| n.eq_ignore_ascii_case(&s))) {
                t[i].as_mut().unwrap().1 += 1;
                return 0xC000 + i as u16;
            }
            let i = t.iter().position(|e| e.is_none()).unwrap_or_else(|| {
                t.push(None);
                t.len() - 1
            });
            if i >= 0x4000 {
                teb::set_last_error(8);
                return 0;
            }
            t[i] = Some((s, 1));
            0xC000 + i as u16
        }
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            0
        }
    }
}

unsafe fn find_atom(p: usize, wide: bool) -> u16 {
    match atom_name(p, wide) {
        Some(Ok(n)) if (1..0xC000).contains(&n) => n,
        Some(Err(s)) => {
            let t = ATOMS.lock().unwrap();
            match t.iter().position(|e| e.as_ref().is_some_and(|(n, _)| n.eq_ignore_ascii_case(&s))) {
                Some(i) => 0xC000 + i as u16,
                None => {
                    teb::set_last_error(2); // ERROR_FILE_NOT_FOUND
                    0
                }
            }
        }
        _ => {
            teb::set_last_error(ERROR_INVALID_PARAMETER);
            0
        }
    }
}

fn delete_atom(a: u16) -> u16 {
    if a < 0xC000 {
        return 0;
    }
    let mut t = ATOMS.lock().unwrap();
    match t.get_mut((a - 0xC000) as usize) {
        Some(Some(e)) => {
            e.1 -= 1;
            if e.1 == 0 {
                t[(a - 0xC000) as usize] = None;
            }
            0
        }
        _ => {
            teb::set_last_error(6); // ERROR_INVALID_HANDLE
            a
        }
    }
}

fn atom_text(a: u16) -> Option<String> {
    if a == 0 {
        return None;
    }
    if a < 0xC000 {
        return Some(format!("#{a}"));
    }
    ATOMS.lock().unwrap().get((a - 0xC000) as usize).cloned().flatten().map(|e| e.0)
}

/// Atom für SetProp/GetProp: Zeichenketten werden (bei `create`) als globales Atom angelegt,
/// sonst nur gesucht (ohne Fehlercode, wenn es den Namen nicht gibt).
pub(crate) unsafe fn prop_atom(p: usize, wide: bool, create: bool) -> u16 {
    match atom_name(p, wide) {
        Some(Ok(n)) => n,
        Some(Err(_)) if create => add_atom(p, wide),
        Some(Err(s)) => {
            let t = ATOMS.lock().unwrap();
            t.iter().position(|e| e.as_ref().is_some_and(|(n, _)| n.eq_ignore_ascii_case(&s))).map_or(0, |i| 0xC000 + i as u16)
        }
        None => 0,
    }
}

/// RegisterWindowMessage/RegisterClipboardFormat: Nummer aus der Atomtabelle (0xC000…0xFFFF)
pub(crate) unsafe fn register_message(p: usize, wide: bool) -> u32 {
    if p >> 16 == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    add_atom(p, wide) as u32
}

unsafe extern "win64" fn GlobalAddAtomW(p: usize) -> u16 {
    add_atom(p, true)
}
unsafe extern "win64" fn GlobalAddAtomA(p: usize) -> u16 {
    add_atom(p, false)
}
unsafe extern "win64" fn AddAtomW(p: usize) -> u16 {
    add_atom(p, true)
}
unsafe extern "win64" fn AddAtomA(p: usize) -> u16 {
    add_atom(p, false)
}
unsafe extern "win64" fn GlobalFindAtomW(p: usize) -> u16 {
    find_atom(p, true)
}
unsafe extern "win64" fn GlobalFindAtomA(p: usize) -> u16 {
    find_atom(p, false)
}
unsafe extern "win64" fn FindAtomW(p: usize) -> u16 {
    find_atom(p, true)
}
unsafe extern "win64" fn FindAtomA(p: usize) -> u16 {
    find_atom(p, false)
}
extern "win64" fn GlobalDeleteAtom(a: u16) -> u16 {
    delete_atom(a)
}
extern "win64" fn DeleteAtom(a: u16) -> u16 {
    delete_atom(a)
}
pub(super) unsafe extern "win64" fn GlobalGetAtomNameW(a: u16, buf: *mut u16, size: i32) -> u32 {
    let Some(s) = atom_text(a) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if buf.is_null() || size <= 0 {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // Zu kleiner Puffer: gekürzt (wie Windows)
    let w: Vec<u16> = s.encode_utf16().take(size as usize - 1).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    w.len() as u32
}
unsafe extern "win64" fn GlobalGetAtomNameA(a: u16, buf: *mut u8, size: i32) -> u32 {
    let Some(s) = atom_text(a) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if buf.is_null() || size <= 0 {
        teb::set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    let b: Vec<u8> = s.bytes().take(size as usize - 1).collect();
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
    *buf.add(b.len()) = 0;
    b.len() as u32
}
unsafe extern "win64" fn GetAtomNameW(a: u16, buf: *mut u16, size: i32) -> u32 {
    GlobalGetAtomNameW(a, buf, size)
}
unsafe extern "win64" fn GetAtomNameA(a: u16, buf: *mut u8, size: i32) -> u32 {
    GlobalGetAtomNameA(a, buf, size)
}

// ---- Prozessinfos ---------------------------------------------------------------------------

/// IsWow64Process: 32-Bit-Programme laufen wie unter WOW64 auf einem 64-Bit-System
unsafe extern "win64" fn IsWow64Process(_h: usize, out: *mut Bool) -> Bool {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    *out = wow::active() as Bool;
    TRUE
}
unsafe extern "win64" fn IsWow64Process2(_h: usize, process: *mut u16, native: *mut u16) -> Bool {
    if !process.is_null() {
        *process = if wow::active() { 0x014C } else { 0 }; // IMAGE_FILE_MACHINE_I386 / UNKNOWN
    }
    if !native.is_null() {
        *native = 0x8664;
    }
    TRUE
}
/// Alle Windows-Programme der Linux-Sitzung gehören zur Sitzung 1 (wie die erste interaktive)
unsafe extern "win64" fn ProcessIdToSessionId(_pid: u32, out: *mut u32) -> Bool {
    if out.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    *out = 1;
    TRUE
}
// ---- Rechnername -------------------------------------------------------------------------------

const ERROR_BUFFER_OVERFLOW: u32 = 111;

/// Hostname des Linux-Systems (kurz, ohne Domäne)
fn host_name() -> String {
    let h = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let h = h.trim().split('.').next().unwrap_or("").to_string();
    if h.is_empty() {
        "NOCTA".into()
    } else {
        h
    }
}

/// NetBIOS-Name wie unter Windows: Großbuchstaben, höchstens 15 Zeichen
pub(super) fn netbios_name() -> String {
    host_name().to_uppercase().chars().take(15).collect()
}

/// Gemeinsame Ausgabe: *size in Zeichen; Erfolg → Länge ohne Nullzeichen, sonst benötigte Größe
unsafe fn name_out(name: &str, wide: bool, buf: *mut u8, size: *mut u32) -> Bool {
    if size.is_null() {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let w: Vec<u16> = name.encode_utf16().collect();
    let len = if wide { w.len() } else { name.len() };
    if buf.is_null() || (*size as usize) < len + 1 {
        *size = len as u32 + 1;
        teb::set_last_error(ERROR_BUFFER_OVERFLOW);
        return FALSE;
    }
    if wide {
        std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, len);
        *(buf as *mut u16).add(len) = 0;
    } else {
        std::ptr::copy_nonoverlapping(name.as_ptr(), buf, len);
        *buf.add(len) = 0;
    }
    *size = len as u32;
    TRUE
}

unsafe extern "win64" fn GetComputerNameW(buf: *mut u16, size: *mut u32) -> Bool {
    name_out(&netbios_name(), true, buf as *mut u8, size)
}
unsafe extern "win64" fn GetComputerNameA(buf: *mut u8, size: *mut u32) -> Bool {
    name_out(&netbios_name(), false, buf, size)
}
/// COMPUTER_NAME_FORMAT: NetBIOS (0, 4), DNS-Hostname (1, 5), DNS-Domäne (2, 6, leer: Nocta
/// ist keiner Domäne beigetreten), voll qualifiziert (3, 7 = Hostname)
fn name_ex(format: u32) -> Option<String> {
    match format {
        0 | 4 => Some(netbios_name()),
        1 | 3 | 5 | 7 => Some(host_name()),
        2 | 6 => Some(String::new()),
        _ => None,
    }
}
unsafe extern "win64" fn GetComputerNameExW(format: u32, buf: *mut u16, size: *mut u32) -> Bool {
    let Some(n) = name_ex(format) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    name_out(&n, true, buf as *mut u8, size)
}
unsafe extern "win64" fn GetComputerNameExA(format: u32, buf: *mut u8, size: *mut u32) -> Bool {
    let Some(n) = name_ex(format) else {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    };
    name_out(&n, false, buf, size)
}

extern "win64" fn WTSGetActiveConsoleSessionId() -> u32 {
    1
}
/// GetSystemTimes: Leerlauf-, Kernel- und Benutzerzeit aller CPUs aus /proc/stat (100-ns-Einheiten;
/// Kernelzeit enthält wie unter Windows die Leerlaufzeit)
unsafe extern "win64" fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> Bool {
    let Some(line) = std::fs::read_to_string("/proc/stat").ok().and_then(|s| s.lines().next().map(String::from)) else {
        teb::set_last_error(ERROR_NOT_SUPPORTED);
        return FALSE;
    };
    let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    if v.len() < 5 {
        return FALSE;
    }
    // SAFETY: sysconf hat keine Vorbedingungen
    let hz = libc::sysconf(libc::_SC_CLK_TCK).max(1) as u64;
    let t = |ticks: u64| ticks * 10_000_000 / hz;
    let (usr, nice, sys, idl) = (v[0], v[1], v[2], v[3] + v.get(4).copied().unwrap_or(0));
    let irq = v.get(5).copied().unwrap_or(0) + v.get(6).copied().unwrap_or(0);
    let w = |p: *mut u64, x: u64| {
        if !p.is_null() {
            std::ptr::write_unaligned(p, x)
        }
    };
    w(idle, t(idl));
    w(kernel, t(sys + irq + idl));
    w(user, t(usr + nice));
    TRUE
}

// ---- wtsapi32 ------------------------------------------------------------------------------
// Anmeldesitzungen: Windows-Programme laufen in der Linux-Sitzung des Benutzers. Wechsel der
// Sitzung (Sperren, Benutzerwechsel) meldet nocta-pe noch nicht als WM_WTSSESSION_CHANGE;
// die Anmeldung für diese Nachricht gelingt, es kommen nur keine (KI-PE-015).

extern "win64" fn WTSRegisterSessionNotification(hwnd: usize, _flags: u32) -> Bool {
    if hwnd == 0 {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    TRUE
}
extern "win64" fn WTSUnRegisterSessionNotification(_hwnd: usize) -> Bool {
    TRUE
}

/// Der Dienst für Remotedesktop-Sitzungen fehlt (KI-PE-057)
unsafe extern "win64" fn WTSQuerySessionInformationW(_server: usize, _session: u32, _class: u32, out: *mut u8, bytes: *mut u32) -> Bool {
    if !out.is_null() {
        crate::wow::put_ptr(out, 0);
    }
    if !bytes.is_null() {
        bytes.write_unaligned(0);
    }
    teb::set_last_error(ERROR_NOT_SUPPORTED);
    FALSE
}
extern "win64" fn WTSFreeMemory(_p: usize) {}

pub fn wtsapi32_exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, WTSQuerySessionInformationW, WTSFreeMemory]
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        VerSetConditionMask,
        VerifyVersionInfoW,
        VerifyVersionInfoA,
        GetSystemInfo,
        GetNativeSystemInfo,
        GetDriveTypeW,
        GetDriveTypeA,
        GetVolumeInformationW,
        FormatMessageW,
        FormatMessageA,
        HeapCreate,
        HeapDestroy,
        VirtualQueryEx,
        SetDefaultDllDirectories,
        CreateActCtxW,
        CreateActCtxA,
        AddRefActCtx,
        ReleaseActCtx,
        ActivateActCtx,
        DeactivateActCtx,
        GetCurrentActCtx,
        QueryActCtxW,
        FindActCtxSectionStringW,
        SetDllDirectoryW,
        SetDllDirectoryA,
        GetDllDirectoryW,
        AddDllDirectory,
        RemoveDllDirectory,
        SetSearchPathMode,
        SetProcessDEPPolicy,
        IsWow64Process,
        IsWow64Process2,
        ProcessIdToSessionId,
        GetComputerNameW,
        GetComputerNameA,
        GetComputerNameExW,
        GetComputerNameExA,
        WTSGetActiveConsoleSessionId,
        GetSystemTimes,
        Wow64DisableWow64FsRedirection,
        GlobalAddAtomW,
        GlobalAddAtomA,
        AddAtomW,
        AddAtomA,
        GlobalFindAtomW,
        GlobalFindAtomA,
        FindAtomW,
        FindAtomA,
        GlobalDeleteAtom,
        DeleteAtom,
        GlobalGetAtomNameW,
        GlobalGetAtomNameA,
        GetAtomNameW,
        GetAtomNameA,
        Wow64RevertWow64FsRedirection,
        Wow64EnableWow64FsRedirection,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_pruefen() {
        let mut info = [0u8; 284];
        info[0..4].copy_from_slice(&284u32.to_le_bytes());
        info[4..8].copy_from_slice(&6u32.to_le_bytes());
        info[8..12].copy_from_slice(&1u32.to_le_bytes());
        let m = VerSetConditionMask(VerSetConditionMask(0, VER_MAJORVERSION, 3), VER_MINORVERSION, 3);
        // SAFETY: vollständige Struktur auf dem Stack
        assert_eq!(unsafe { VerifyVersionInfoW(info.as_ptr(), VER_MAJORVERSION | VER_MINORVERSION, m) }, TRUE);
        info[4..8].copy_from_slice(&11u32.to_le_bytes());
        assert_eq!(unsafe { VerifyVersionInfoW(info.as_ptr(), VER_MAJORVERSION | VER_MINORVERSION, m) }, FALSE);
    }

    #[test]
    fn meldung_mit_einfuegung() {
        let s: Vec<u16> = "Datei %1 fehlt (%2!d!)%n".encode_utf16().chain([0]).collect();
        let name: Vec<u16> = "a.txt".encode_utf16().chain([0]).collect();
        let args = [name.as_ptr() as usize, 7usize];
        let mut buf = [0u16; 64];
        // SAFETY: Puffer und Argumentfeld auf dem Stack
        let n = unsafe {
            FormatMessageW(
                FORMAT_MESSAGE_FROM_STRING | FORMAT_MESSAGE_ARGUMENT_ARRAY,
                s.as_ptr() as usize,
                0,
                0,
                buf.as_mut_ptr(),
                64,
                args.as_ptr() as usize,
            )
        };
        assert_eq!(String::from_utf16_lossy(&buf[..n as usize]), "Datei a.txt fehlt (7)\r\n");
    }
}
