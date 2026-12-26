#![allow(non_snake_case)]
//! Kleinere Funktionen, die Microsofts Installer für Office braucht, quer durch die System-DLLs.
//!
//! Quellen: Microsoft-Dokumentation zu den genannten Funktionen, besonders „SetupIterateCabinetW“ mit
//! „SPFILENOTIFY_FILEINCABINET“ und „SPFILENOTIFY_FILEEXTRACTED“, „CreateSortedAddressPairs“ (Reihenfolge nach
//! RFC 6724), „BCryptResolveProviders“ und „CreateMemoryResourceNotification“.

use super::certmsg::Image;
use super::{fs, heap, iphlpapi, paths, sync};
use crate::msi::cab::Cabinet;
use crate::{teb, wow};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::net::{IpAddr, Ipv6Addr};

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_DATA: u32 = 13;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;

fn fail(e: u32) -> i32 {
    teb::set_last_error(e);
    0
}

// ---- ole32: Aufrufe abbrechen --------------------------------------------------------------------------------

thread_local! {
    /// So oft hat der Thread das Abbrechen erlaubt und noch nicht wieder verboten
    static CANCELLABLE: Cell<u32> = const { Cell::new(0) };
}
const CO_E_CANCEL_DISABLED: i32 = 0x8001_0140_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;

extern "win64" fn CoEnableCallCancellation(_reserved: usize) -> i32 {
    CANCELLABLE.with(|c| c.set(c.get() + 1));
    0
}
extern "win64" fn CoDisableCallCancellation(_reserved: usize) -> i32 {
    CANCELLABLE.with(|c| match c.get() {
        0 => CO_E_CANCEL_DISABLED,
        n => {
            c.set(n - 1);
            0
        }
    })
}
/// Aufrufe über Prozessgrenzen gibt es nicht (KI-PE-031), also wartet auch nie einer, den man abbrechen könnte
extern "win64" fn CoCancelCall(_thread: u32, _timeout: u32) -> i32 {
    E_NOINTERFACE
}

// ---- kernel32 ------------------------------------------------------------------------------------------------

/// Dass der Rechner von selbst aufgewacht ist, kommt in Nocta nicht vor
extern "win64" fn IsSystemResumeAutomatic() -> i32 {
    0
}

/// Freier Speicher in Byte
fn available() -> u64 {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let line = info.lines().find_map(|l| l.strip_prefix("MemAvailable:"));
    line.and_then(|l| l.trim().trim_end_matches(" kB").parse::<u64>().ok()).unwrap_or(u64::MAX >> 10) << 10
}
/// Grenze für „wenig Speicher“: 32 MiB je 4 GiB, höchstens 64 MiB; „viel“ beginnt beim Dreifachen
fn low_limit(total: u64) -> u64 {
    (total / 128).min(64 << 20)
}
fn reached(high: bool) -> bool {
    // SAFETY: ohne Vorbedingungen
    let total = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) as u64 * libc::sysconf(libc::_SC_PAGESIZE) as u64 };
    let limit = low_limit(total);
    if high {
        available() > 3 * limit
    } else {
        available() < limit
    }
}
/// Ein Objekt, das gesetzt ist, solange wenig (0) oder viel (1) Speicher frei ist. Ein Thread hält es über ein
/// eigenes Handle aktuell.
extern "win64" fn CreateMemoryResourceNotification(kind: u32) -> usize {
    if kind > 1 {
        return fail(ERROR_INVALID_PARAMETER) as usize;
    }
    let high = kind == 1;
    let h = sync::create_event(true, reached(high));
    if let Some(own) = sync::duplicate(h) {
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            sync::set_event(own, reached(high));
        });
    }
    h
}
unsafe extern "win64" fn QueryMemoryResourceNotification(h: usize, out: *mut i32) -> i32 {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    match sync::WaitForSingleObject(h, 0) {
        0 => out.write_unaligned(1),
        0x102 => out.write_unaligned(0),
        _ => return 0,
    }
    1
}

// ---- shlwapi -------------------------------------------------------------------------------------------------

/// Anfang der Argumente: hinter dem ersten Leerzeichen außerhalb von Anführungszeichen, sonst das Ende
pub(super) fn args_at(path: &[u16]) -> usize {
    let mut quoted = false;
    for (i, &c) in path.iter().enumerate() {
        if c == b'"' as u16 {
            quoted = !quoted;
        } else if c == b' ' as u16 && !quoted {
            return i + 1;
        }
    }
    path.len()
}
unsafe extern "win64" fn PathGetArgsW(path: *const u16) -> *const u16 {
    if path.is_null() {
        return path;
    }
    path.add(args_at(std::slice::from_raw_parts(path, super::wstr_len(path))))
}
unsafe extern "win64" fn PathGetArgsA(path: *const u8) -> *const u8 {
    if path.is_null() {
        return path;
    }
    let wide: Vec<u16> = super::cstr_bytes(path).iter().map(|&b| b as u16).collect();
    path.add(args_at(&wide))
}
fn char_type(c: u32) -> u32 {
    const LONG: u32 = 1;
    const SHORT: u32 = 2;
    const WILD: u32 = 4;
    const SEPARATOR: u32 = 8;
    match char::from_u32(c) {
        Some('?' | '*') => WILD,
        Some('\\' | '/' | ':') => SEPARATOR,
        Some('"' | '<' | '>' | '|') => 0,
        Some(c) if (c as u32) < 32 => 0,
        Some('+' | ',' | ';' | '=' | '[' | ']' | ' ' | '.') => LONG,
        _ => LONG | SHORT,
    }
}
extern "win64" fn PathGetCharTypeW(c: u32) -> u32 {
    char_type(c & 0xFFFF)
}
extern "win64" fn PathGetCharTypeA(c: u32) -> u32 {
    char_type(c & 0xFF)
}

// ---- advapi32 ------------------------------------------------------------------------------------------------

/// Abhängigkeiten zwischen Diensten merkt sich Nocta nicht (KI-PE-066), also hängt auch keiner von einem anderen ab
unsafe extern "win64" fn EnumDependentServicesW(h: usize, _state: u32, _out: usize, _size: u32, need: *mut u32, count: *mut u32) -> i32 {
    if need.is_null() || count.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    need.write_unaligned(0);
    count.write_unaligned(0);
    super::services::is_service(h)
}

// ---- bcrypt --------------------------------------------------------------------------------------------------

/// Schnittstelle (Hash, Unterschrift, Zufall) und Verfahren, die bcrypt.rs beherrscht
const FUNCTIONS: [(u32, &str); 7] = [(2, "SHA256"), (2, "SHA384"), (2, "SHA512"), (2, "SHA1"), (2, "MD5"), (5, "ECDSA_P256"), (6, "RNG")];

unsafe extern "win64" fn BCryptResolveProviders(
    _context: usize,
    interface: u32,
    function: *const u16,
    provider: *const u16,
    mode: u32,
    flags: u32,
    size: *mut u32,
    out: *mut u8,
) -> u32 {
    const PROVIDER: &str = "Microsoft Primitive Provider";
    const ALL_FUNCTIONS: u32 = 1;
    const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
    const STATUS_BUFFER_TOO_SMALL: u32 = 0xC000_0023;
    const STATUS_NOT_FOUND: u32 = 0xC000_0225;
    let text = |p| fs::str_w(p).filter(|s| !s.is_empty());
    let (function, provider) = (text(function), text(provider));
    if size.is_null() || (interface == 0 && function.is_none()) || !matches!(mode, 1..=3) {
        return STATUS_INVALID_PARAMETER;
    }
    let fits = |(i, f): &&(u32, &str)| (interface == 0 || *i == interface) && function.as_ref().is_none_or(|w| w.eq_ignore_ascii_case(f));
    let mut found: Vec<_> = FUNCTIONS.iter().filter(fits).collect();
    if flags & ALL_FUNCTIONS == 0 {
        found.truncate(1);
    }
    // 2 = nur Kernelmodus; den gibt es nicht
    if found.is_empty() || mode == 2 || provider.is_some_and(|p| !p.eq_ignore_ascii_case(PROVIDER)) {
        return STATUS_NOT_FOUND;
    }
    // CRYPT_PROVIDER_REFS { cProviders, rgpProviders } → CRYPT_PROVIDER_REF { dwInterface, pszFunction,
    // pszProvider, cProperties, rgpProperties, pUM, pKM } → CRYPT_IMAGE_REF { pszImage, dwFlags }
    let mut m = Image::new(2);
    m.number(0, 0, found.len() as u32);
    let list = m.more(found.len());
    m.point(0, 1, list);
    for (n, (i, f)) in found.iter().enumerate() {
        let one = m.more(7);
        m.point(list, n, one);
        m.number(one, 0, *i);
        m.wide(one, 1, f);
        m.wide(one, 2, PROVIDER);
        let image = m.more(2);
        m.point(one, 5, image);
        m.wide(image, 0, "bcryptprimitives.dll");
    }
    let (have, need) = (size.read_unaligned() as usize, m.len());
    size.write_unaligned(need as u32);
    if out.is_null() {
        return 0;
    }
    let mut to = wow::get_ptr(out) as *mut u8;
    if to.is_null() {
        to = heap::malloc(need); // gibt das Programm mit BCryptFreeBuffer frei
        wow::put_ptr(out, to as usize);
    } else if have < need {
        return STATUS_BUFFER_TOO_SMALL;
    }
    std::ptr::copy_nonoverlapping(m.placed(to as usize).as_ptr(), to, need);
    0
}
unsafe extern "win64" fn BCryptFreeBuffer(p: *mut u8) {
    heap::free(p);
}

// ---- iphlpapi ------------------------------------------------------------------------------------------------

/// Vorrang, Kennzeichen und Reichweite einer Adresse nach RFC 6724, Abschnitte 2.1 und 3.1
fn precedence(ip: &Ipv6Addr) -> (u32, u32, u32) {
    let s = ip.segments();
    let (precedence, label) = match () {
        _ if ip.is_loopback() => (50, 0),
        _ if ip.to_ipv4_mapped().is_some() => (35, 4),
        _ if s[0] == 0x2002 => (30, 2),
        _ if s[0] == 0x2001 && s[1] == 0 => (5, 5),
        _ if s[0] & 0xFE00 == 0xFC00 => (3, 13),
        _ => (40, 1),
    };
    let scope = match ip.to_ipv4_mapped() {
        Some(v4) if v4.is_loopback() || v4.is_link_local() => 2,
        None if ip.is_loopback() || s[0] & 0xFFC0 == 0xFE80 => 2,
        _ => 14,
    };
    (precedence, label, scope)
}
/// Rang eines Paares, kleiner ist besser: unerreichbar, andere Reichweite, anderes Kennzeichen, Vorrang, Reichweite
fn rank(to: &Ipv6Addr, from: Option<&Ipv6Addr>) -> (bool, bool, bool, i32, u32) {
    let (p, label, scope) = precedence(to);
    let from = from.map(precedence);
    (from.is_none(), from.is_some_and(|f| f.2 != scope), from.is_some_and(|f| f.1 != label), -(p as i32), scope)
}
fn canonical(ip: Ipv6Addr) -> IpAddr {
    ip.to_ipv4_mapped().map_or(IpAddr::V6(ip), IpAddr::V4)
}
/// Paare aus SOCKADDR_IN6 { Familie, Port, Flussangabe, Adresse, Bereich }; die Zeiger zeigen hinter die Liste
unsafe extern "win64" fn CreateSortedAddressPairs(
    sources: usize,
    source_count: u32,
    to: *const u8,
    count: u32,
    _options: u32,
    out: *mut u8,
    out_count: *mut u32,
) -> u32 {
    const SIZE: usize = 28;
    if sources != 0 || source_count != 0 || to.is_null() || count > 500 || out.is_null() || out_count.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let mut pairs: Vec<([u8; SIZE], Ipv6Addr, Option<Ipv6Addr>)> = (0..count as usize)
        .map(|i| {
            let sa = (to.add(i * SIZE) as *const [u8; SIZE]).read_unaligned();
            let ip = Ipv6Addr::from(<[u8; 16]>::try_from(&sa[8..24]).unwrap());
            let own = iphlpapi::route_source(canonical(ip)).map(|a| match a {
                IpAddr::V4(a) => a.to_ipv6_mapped(),
                IpAddr::V6(a) => a,
            });
            (sa, ip, own)
        })
        .collect();
    pairs.sort_by_key(|(_, ip, own)| rank(ip, own.as_ref()));
    let ps = wow::ptr_size();
    let p = heap::calloc(1, pairs.len().max(1) * (2 * ps + 2 * SIZE));
    let addresses = p.add(pairs.len() * 2 * ps);
    for (i, (sa, _, own)) in pairs.iter().enumerate() {
        let at = addresses.add(2 * i * SIZE);
        let mut from = [0u8; SIZE];
        from[..2].copy_from_slice(&23u16.to_le_bytes()); // AF_INET6
        from[8..24].copy_from_slice(&own.unwrap_or(Ipv6Addr::UNSPECIFIED).octets());
        (at as *mut [u8; SIZE]).write_unaligned(from);
        (at.add(SIZE) as *mut [u8; SIZE]).write_unaligned(*sa);
        wow::put_ptr(p.add(2 * i * ps), at as usize);
        wow::put_ptr(p.add((2 * i + 1) * ps), at as usize + SIZE);
    }
    wow::put_ptr(out, p as usize);
    out_count.write_unaligned(pairs.len() as u32);
    0
}

// ---- setupapi: Archive auspacken -----------------------------------------------------------------------------

const FILE_IN_CABINET: usize = 0x11;
const FILE_EXTRACTED: usize = 0x13;

/// Ziel einer Datei; ist sie vollständig, erfährt es das Programm
struct Target<'a> {
    file: std::io::BufWriter<std::fs::File>,
    done: Box<dyn Fn() -> std::io::Result<()> + 'a>,
}
impl Write for Target<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.file.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()?;
        (self.done)()
    }
}
fn wide0(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
unsafe extern "win64" fn SetupIterateCabinetW(cabinet: *const u16, _reserved: u32, callback: usize, context: usize) -> i32 {
    const FILEOP_DOIT: usize = 1;
    const FILEOP_SKIP: usize = 2;
    const TARGET_CHARS: usize = 260;
    let Some(name) = fs::str_w(cabinet).filter(|_| callback != 0) else { return fail(ERROR_INVALID_PARAMETER) };
    let full = super::sysinfo::full_path(&name);
    let Some(bytes) = paths::to_unix(&full).ok().and_then(|p| std::fs::read(p).ok()) else { return fail(ERROR_FILE_NOT_FOUND) };
    let archive = match Cabinet::open(bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("nocta-pe: SetupIterateCabinet: {full}: {e}");
            return fail(ERROR_INVALID_DATA);
        }
    };
    let ps = wow::ptr_size();
    let error = Cell::new(0u32);
    let stop = |e: u32| {
        error.set(e);
        std::io::Error::other("abgebrochen")
    };
    // Alles, was das Programm sieht, liegt für 32-Bit-Programme im unteren Speicher
    let block = heap::calloc(1, 2 * (wide0(&full).len() + 4096));
    let path_at = block;
    std::ptr::copy_nonoverlapping(wide0(&full).as_ptr(), path_at as *mut u16, wide0(&full).len());
    let scratch = RefCell::new(block.add(2 * wide0(&full).len()));
    let result = archive.extract(|e| {
        // FILE_IN_CABINET_INFO_W { NameInCabinet, FileSize, Win32Error, DosDate, DosTime, DosAttribs, FullTargetName }
        let info = *scratch.borrow();
        let name_at = info.add(ps + 14 + 2 * TARGET_CHARS + 6);
        let name = wide0(&e.name);
        std::ptr::copy_nonoverlapping(name.as_ptr() as *const u8, name_at, (2 * name.len()).min(3000));
        wow::put_ptr(info, name_at as usize);
        (info.add(ps) as *mut u32).write_unaligned(e.size);
        (info.add(ps + 4) as *mut u32).write_unaligned(0);
        for (i, v) in [e.dos.0, e.dos.1, e.attributes].into_iter().enumerate() {
            (info.add(ps + 8 + 2 * i) as *mut u16).write_unaligned(v);
        }
        let target = info.add(ps + 14) as *mut u16;
        target.write_unaligned(0);
        match wow::call_app(callback, &[context, FILE_IN_CABINET, info as usize, path_at as usize]) as u32 as usize {
            FILEOP_DOIT => {}
            FILEOP_SKIP => return Ok(None),
            _ => return Err(stop(teb::last_error())), // FILEOP_ABORT
        }
        let chars: Vec<u16> = (0..TARGET_CHARS).map(|i| target.add(i).read_unaligned()).take_while(|c| *c != 0).collect();
        let to = super::sysinfo::full_path(&String::from_utf16_lossy(&chars));
        let unix = paths::to_unix(&to).map_err(|_| stop(ERROR_FILE_NOT_FOUND))?;
        let file = std::fs::File::create(&unix).map_err(|e| stop(fs::errno_to_win(e.raw_os_error().unwrap_or(0), Some(&unix))))?;
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(e.mtime.max(0) as u64);
        let (error, scratch) = (&error, &scratch);
        let done = Box::new(move || {
            let _ = std::fs::File::options().write(true).open(&unix).and_then(|f| f.set_modified(when));
            // FILEPATHS_W { Target, Source, Win32Error, Flags }
            let info = *scratch.borrow();
            let target = wide0(&to);
            let at = info.add(2 * ps + 8);
            std::ptr::copy_nonoverlapping(target.as_ptr() as *const u8, at, 2 * target.len());
            wow::put_ptr(info, at as usize);
            wow::put_ptr(info.add(ps), path_at as usize);
            (info.add(2 * ps) as *mut u64).write_unaligned(0);
            match wow::call_app(callback, &[context, FILE_EXTRACTED, info as usize, 0]) as u32 {
                0 => Ok(()),
                e => {
                    error.set(e);
                    Err(std::io::Error::other("abgebrochen"))
                }
            }
        });
        Ok(Some(Target { file: std::io::BufWriter::new(file), done }))
    });
    heap::free(block);
    match (result, error.get()) {
        (Ok(()), _) => 1,
        (Err(e), 0) => {
            eprintln!("nocta-pe: SetupIterateCabinet: {full}: {e}");
            fail(ERROR_INVALID_DATA)
        }
        (Err(_), e) => fail(e),
    }
}

// ---- credui, cryptdll ----------------------------------------------------------------------------------------

/// Anmeldefenster von Windows gibt es nicht (KI-PE-057)
#[allow(clippy::too_many_arguments)]
extern "win64" fn CredUIPromptForCredentialsW(
    _info: usize,
    _target: usize,
    _context: usize,
    _error: u32,
    _user: usize,
    _user_size: u32,
    _password: usize,
    _password_size: u32,
    _save: usize,
    _flags: u32,
) -> u32 {
    ERROR_NOT_SUPPORTED
}

/// MD5_CTX { Bitzahl (2), Zustand (4), angefangener Block (64 Byte), Ergebnis (16 Byte) }. Nocta sammelt den
/// Zustand außerhalb und legt nur das Ergebnis ab, wo Programme es lesen.
static DIGESTS: std::sync::Mutex<std::collections::BTreeMap<usize, md5::Md5>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
const MD5_RESULT: usize = 88;

extern "win64" fn MD5Init(ctx: usize) {
    use md5::Digest;
    DIGESTS.lock().unwrap().insert(ctx, md5::Md5::new());
}
unsafe extern "win64" fn MD5Update(ctx: usize, data: *const u8, len: u32) {
    use md5::Digest;
    if let (Some(d), false) = (DIGESTS.lock().unwrap().get_mut(&ctx), data.is_null()) {
        d.update(std::slice::from_raw_parts(data, len as usize));
    }
}
unsafe extern "win64" fn MD5Final(ctx: usize) {
    use md5::Digest;
    if let Some(d) = DIGESTS.lock().unwrap().remove(&ctx) {
        ((ctx + MD5_RESULT) as *mut [u8; 16]).write_unaligned(d.finalize().into());
    }
}

pub fn exports(dll: &str) -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    match dll {
        "ole32" | "combase" => t![CoCancelCall, CoDisableCallCancellation, CoEnableCallCancellation],
        "kernel32" => t![CreateMemoryResourceNotification, IsSystemResumeAutomatic, QueryMemoryResourceNotification],
        "shlwapi" => t![PathGetArgsA, PathGetArgsW, PathGetCharTypeA, PathGetCharTypeW],
        "advapi32" => t![EnumDependentServicesW],
        "bcrypt" => t![BCryptFreeBuffer, BCryptResolveProviders],
        "iphlpapi" => t![CreateSortedAddressPairs],
        "setupapi" => t![SetupIterateCabinetW],
        "credui" => t![CredUIPromptForCredentialsW],
        "cryptdll" => t![MD5Final, MD5Init, MD5Update],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reihenfolge_der_adressen() {
        let v6 = |s: &str| s.parse::<Ipv6Addr>().unwrap();
        let (global, v4, own4) = (v6("2001:db8::1"), v6("::ffff:192.0.2.1"), v6("::ffff:192.0.2.9"));
        // Ohne eigene globale Adresse gewinnt IPv4, mit ihr IPv6
        assert!(rank(&v4, Some(&own4)) < rank(&global, None));
        assert!(rank(&global, Some(&v6("2001:db8::9"))) < rank(&v4, Some(&own4)));
        assert!(rank(&v4, Some(&own4)) < rank(&global, Some(&v6("fe80::1"))));
    }

    #[test]
    fn wenig_speicher() {
        assert_eq!(low_limit(4 << 30), 32 << 20);
        assert_eq!(low_limit(64 << 30), 64 << 20);
    }

    #[test]
    fn argumente_im_pfad() {
        let at = |s: &str| args_at(&s.encode_utf16().collect::<Vec<_>>());
        assert_eq!(at("test.exe temp.txt"), 9);
        assert_eq!(at("\"a b.exe\" x"), 10);
        assert_eq!(at("test.exe"), 8);
    }
}
