#![allow(non_snake_case)]
//! ntdll.dll: Dateien, Systemabfragen und die Socket-Bereitschaft über das Gerät „Afd“.
//!
//! Quellen: Microsoft-Dokumentation „NtCreateFile“, „NtOpenFile“, „OBJECT_ATTRIBUTES“,
//! „ZwQueryInformationFile“, „ZwSetInformationFile“, „NtQueryDirectoryFile“,
//! „FILE_ALL_INFORMATION“, „ZwQueryVolumeInformationFile“, „NtQueryInformationProcess“,
//! „NtQuerySystemInformation“, „RtlGetVersion“, [MS-FSCC].
//!
//! libuv (Node, CMake) und die Rust-Standardbibliothek rufen diese Funktionen direkt auf.
//! IOCTL_AFD_POLL ist die Grundlage von uv_poll und mio/tokio; Microsoft dokumentiert den Aufruf
//! nicht. Aufbau der Struktur und Ereigniswerte sind aus dem beobachteten Aufruf der Programme
//! und den gleichbedeutenden, dokumentierten Winsock-Ereignissen abgeleitet.

use super::aio::{status_of, submit_poll};
use super::fs::{attributes_of, errno, errno_to_win, filetime};
use super::handles::{self, Object};
use crate::{teb, wow};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const STATUS_NO_MORE_FILES: u32 = 0x8000_0006;
const STATUS_NO_SUCH_FILE: u32 = 0xC000_000F;
const STATUS_BUFFER_OVERFLOW: u32 = 0x8000_0005;
const STATUS_INVALID_INFO_CLASS: u32 = 0xC000_0003;
const STATUS_INFO_LENGTH_MISMATCH: u32 = 0xC000_0004;
const STATUS_INVALID_HANDLE: u32 = 0xC000_0008;
const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
const STATUS_INVALID_DEVICE_REQUEST: u32 = 0xC000_0010;
const STATUS_NOT_FOUND: u32 = 0xC000_0225;
const STATUS_OBJECT_NAME_INVALID: u32 = 0xC000_0033;

/// Bytepuffer für die Ausgabestrukturen
struct Buf(Vec<u8>);
impl Buf {
    fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    fn u32(mut self, v: u32) -> Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn u64(mut self, v: u64) -> Self {
        self.0.extend(v.to_le_bytes());
        self
    }
    /// Zeigergroßer Wert, passend ausgerichtet
    fn ptr(mut self, v: usize) -> Self {
        let ps = wow::ptr_size();
        self.0.resize(self.0.len().next_multiple_of(ps), 0);
        self.0.extend(&(v as u64).to_le_bytes()[..ps]);
        self
    }
    fn wide(mut self, s: &str) -> Self {
        self.0.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
        self
    }
}

/// IO_STATUS_BLOCK { Status (Zeigergröße), Information }
unsafe fn iosb(p: *mut u8, status: u32, info: usize) -> u32 {
    if !p.is_null() {
        wow::put_ptr(p, status as usize);
        wow::put_ptr(p.add(wow::ptr_size()), info);
    }
    status
}

/// Struktur ausgeben; reicht der Platz nur für den festen Teil, STATUS_BUFFER_OVERFLOW
unsafe fn emit(b: Buf, fixed: usize, out: *mut u8, len: u32, io: *mut u8) -> u32 {
    let n = b.0.len().min(len as usize);
    if (len as usize) < fixed {
        return iosb(io, STATUS_INFO_LENGTH_MISMATCH, 0);
    }
    std::ptr::copy_nonoverlapping(b.0.as_ptr(), out, n);
    iosb(io, if n < b.0.len() { STATUS_BUFFER_OVERFLOW } else { 0 }, n)
}

fn fd_of(h: usize) -> Option<i32> {
    match handles::get(h) {
        Some(Object::Fd { fd, .. }) => Some(fd),
        _ => None,
    }
}
fn path_of(fd: i32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/self/fd/{fd}")).ok()
}
fn fstat(fd: i32) -> Option<libc::stat> {
    // SAFETY: fstat füllt eine Struktur auf dem Stapel
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        (libc::fstat(fd, &mut st) == 0).then_some(st)
    }
}

// ---- Öffnen -----------------------------------------------------------------------------------

/// Name und Wurzel aus OBJECT_ATTRIBUTES { Length, RootDirectory, ObjectName*, Attributes … }
pub(super) unsafe fn object_name(oa: *const u8) -> Option<(usize, String)> {
    let ps = wow::ptr_size();
    let root = wow::get_ptr(oa.add(ps));
    let us = wow::get_ptr(oa.add(2 * ps)) as *const u8;
    if us.is_null() {
        return Some((root, String::new()));
    }
    // UNICODE_STRING { Length (Bytes), MaximumLength, Buffer }
    let n = (us as *const u16).read_unaligned() as usize / 2;
    let b = wow::get_ptr(us.add(ps)) as *const u16;
    let w: Vec<u16> = (0..n).map(|i| b.add(i).read_unaligned()).collect();
    Some((root, String::from_utf16_lossy(&w)))
}

const PIPE_DEVICE: &str = "\\device\\namedpipe\\";
const FILE_SYNCHRONOUS: u32 = 0x30; // FILE_SYNCHRONOUS_IO_ALERT | _NONALERT
const FILE_DIRECTORY_FILE: u32 = 1;
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
const FILE_DELETE_ON_CLOSE: u32 = 0x1000;

/// Namen der unbenannten Pipes je Serverhandle (Client öffnet „“ relativ zum Server)
static ANON: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
/// Handle auf das Wurzelverzeichnis der Pipes
static PIPE_ROOT: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn null_device() -> usize {
    // SAFETY: Konstante Zeichenkette
    let fd = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    handles::insert(Object::Fd { fd, owned: true })
}

unsafe fn create(access: u32, oa: *const u8, disposition: u32, options: u32) -> Result<(usize, usize), u32> {
    let (root, name) = object_name(oa).ok_or(STATUS_INVALID_PARAMETER)?;
    let lower = name.to_lowercase();
    if lower.starts_with("\\device\\afd") {
        // Hilfsgerät für IOCTL_AFD_POLL: trägt selbst keine Daten
        let h = null_device();
        super::aio::mark_overlapped(h);
        return Ok((h, 1));
    }
    if lower == PIPE_DEVICE {
        let h = null_device();
        PIPE_ROOT.lock().unwrap().push(h);
        return Ok((h, 1));
    }
    if name.is_empty() && root != 0 {
        if let Some(n) = ANON.lock().unwrap().as_ref().and_then(|m| m.get(&root).cloned()) {
            return super::aio::open_pipe(&n, options & FILE_SYNCHRONOUS == 0).map(|h| (h, 1)).map_err(status_of);
        }
    }
    let path = if root != 0 {
        let dir = fd_of(root).and_then(path_of).ok_or(STATUS_INVALID_HANDLE)?;
        super::paths::to_windows(&if name.is_empty() { dir } else { dir.join(name.replace('\\', "/")) })
    } else {
        name.strip_prefix("\\??\\").ok_or(STATUS_OBJECT_NAME_INVALID)?.to_string()
    };
    let unix = super::fs::unix(&path).ok_or(status_of(3))?;
    let meta = std::fs::symlink_metadata(&unix).ok();
    let existed = meta.is_some();
    let is_dir = std::fs::metadata(&unix).is_ok_and(|m| m.is_dir());
    if options & FILE_NON_DIRECTORY_FILE != 0 && is_dir {
        return Err(0xC000_00BA); // STATUS_FILE_IS_A_DIRECTORY
    }
    if options & FILE_DIRECTORY_FILE != 0 {
        if existed && !is_dir {
            return Err(0xC000_0103); // STATUS_NOT_A_DIRECTORY
        }
        if !existed && matches!(disposition, 2 | 3) {
            std::fs::create_dir(&unix).map_err(|e| status_of(errno_to_win(e.raw_os_error().unwrap_or(0), Some(&unix))))?;
        }
    }
    // FILE_SUPERSEDE, OPEN, CREATE, OPEN_IF, OVERWRITE, OVERWRITE_IF → Werte von CreateFile
    let disp = match disposition {
        _ if is_dir || options & FILE_DIRECTORY_FILE != 0 => {
            if existed && disposition == 2 {
                return Err(status_of(183));
            }
            3
        }
        0 | 5 => 2,
        1 => 3,
        2 => 1,
        3 => 4,
        4 => 5,
        _ => return Err(STATUS_INVALID_PARAMETER),
    };
    let mut flags = 0x0200_0000; // FILE_FLAG_BACKUP_SEMANTICS
    if options & FILE_DELETE_ON_CLOSE != 0 {
        flags |= 0x0400_0000;
    }
    if options & FILE_SYNCHRONOUS == 0 {
        flags |= 0x4000_0000;
    }
    let e = teb::last_error();
    let h = super::fs::create_file(Some(path), access, disp, flags);
    let code = teb::last_error();
    teb::set_last_error(e);
    if h == handles::INVALID_HANDLE_VALUE {
        return Err(status_of(code));
    }
    // Information: FILE_OPENED 1, FILE_CREATED 2, FILE_OVERWRITTEN 3
    Ok((
        h,
        if !existed {
            2
        } else if matches!(disposition, 0 | 4 | 5) {
            3
        } else {
            1
        },
    ))
}

unsafe fn finish(r: Result<(usize, usize), u32>, out: *mut u8, io: *mut u8) -> u32 {
    match r {
        Ok((h, info)) => {
            wow::put_ptr(out, h);
            iosb(io, 0, info)
        }
        Err(s) => iosb(io, s, 0),
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn NtCreateFile(
    out: *mut u8,
    access: u32,
    oa: *const u8,
    io: *mut u8,
    _alloc: usize,
    _attrs: u32,
    _share: u32,
    disposition: u32,
    options: u32,
    _ea: usize,
    _ea_len: u32,
) -> u32 {
    finish(create(access, oa, disposition, options), out, io)
}
unsafe extern "win64" fn NtOpenFile(out: *mut u8, access: u32, oa: *const u8, io: *mut u8, _share: u32, options: u32) -> u32 {
    finish(create(access, oa, 1, options), out, io)
}

/// Nur unbenannte Byte-Pipes relativ zu `\Device\NamedPipe\` (so legt Rust die Pipes für
/// Kindprozesse an) und benannte unter demselben Verzeichnis
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn NtCreateNamedPipeFile(
    out: *mut u8,
    access: u32,
    oa: *const u8,
    io: *mut u8,
    share: u32,
    _disposition: u32,
    options: u32,
    ty: u32,
    read_mode: u32,
    completion: u32,
    max: u32,
    _in: u32,
    _out: u32,
    _timeout: usize,
) -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let r = (|| {
        let (root, name) = object_name(oa).ok_or(STATUS_INVALID_PARAMETER)?;
        if !PIPE_ROOT.lock().unwrap().contains(&root) {
            return Err(STATUS_OBJECT_NAME_INVALID);
        }
        let anon = name.is_empty();
        let name = if anon {
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            format!("nocta-anon-{}-{n}", std::process::id())
        } else {
            name.to_lowercase()
        };
        // Richtung: FILE_SHARE_WRITE = der Client schreibt = PIPE_ACCESS_INBOUND
        let _ = access;
        let mut open = share & 3;
        open = match open {
            2 => 1,
            1 => 2,
            _ => 3,
        };
        if options & FILE_SYNCHRONOUS == 0 {
            open |= 0x4000_0000;
        }
        let mode = if ty & 1 != 0 { 4 } else { 0 } | if read_mode & 1 != 0 { 2 } else { 0 } | (completion & 1);
        let h = super::aio::create_pipe(Some(format!("\\\\.\\pipe\\{name}")), open, mode, max.clamp(1, 255)).map_err(status_of)?;
        if anon {
            ANON.lock().unwrap().get_or_insert_with(HashMap::new).insert(h, name);
        }
        Ok((h, 2))
    })();
    finish(r, out, io)
}

/// CloseHandle: Vermerke dieses Moduls löschen
pub(super) fn forget(h: usize) {
    if let Some(m) = ANON.lock().unwrap().as_mut() {
        m.remove(&h);
    }
    PIPE_ROOT.lock().unwrap().retain(|x| *x != h);
    if let Some(m) = DIRS.lock().unwrap().as_mut() {
        m.remove(&h);
    }
}

// ---- Abfragen ---------------------------------------------------------------------------------

fn times(st: &libc::stat) -> [u64; 4] {
    // CreationTime (Linux hat keine: letzte Statusänderung), LastAccess, LastWrite, Change
    let c = filetime(st.st_ctime, st.st_ctime_nsec);
    [c, filetime(st.st_atime, st.st_atime_nsec), filetime(st.st_mtime, st.st_mtime_nsec), c]
}
fn attributes(fd: i32, st: &libc::stat) -> u32 {
    if let Some(a) = super::fs::open_link(fd, st) {
        return a;
    }
    match path_of(fd).and_then(|p| std::fs::metadata(&p).ok().map(|m| attributes_of(&p, &m))) {
        Some(a) => a,
        None if st.st_mode & libc::S_IFMT == libc::S_IFDIR => 0x10,
        None => 0x80,
    }
}

unsafe extern "win64" fn NtQueryInformationFile(h: usize, io: *mut u8, out: *mut u8, len: u32, class: u32) -> u32 {
    let Some(fd) = fd_of(h) else { return iosb(io, STATUS_INVALID_HANDLE, 0) };
    let Some(st) = fstat(fd) else { return iosb(io, status_of(errno_to_win(errno(), None)), 0) };
    let dir = st.st_mode & libc::S_IFMT == libc::S_IFDIR;
    let basic = |mut b: Buf| {
        for t in times(&st) {
            b = b.u64(t);
        }
        b.u32(attributes(fd, &st)).u32(0)
    };
    let standard = |b: Buf| {
        b.u64(st.st_blocks as u64 * 512)
            .u64(if dir { 0 } else { st.st_size as u64 })
            .u32(st.st_nlink as u32)
            .u8(0)
            .u8(dir as u8)
            .u8(0)
            .u8(0)
    };
    let sync = !super::aio::is_overlapped(h);
    let mode = if sync { 0x20 } else { 0 }; // FILE_SYNCHRONOUS_IO_NONALERT
    let pos = libc::lseek(fd, 0, libc::SEEK_CUR).max(0) as u64;
    let name = || {
        if let Some(n) = super::aio::pipe_file_name(h) {
            return n;
        }
        let w = path_of(fd).map(|p| super::paths::to_windows(&p)).unwrap_or_default();
        w.get(2..).unwrap_or("").to_string()
    };
    let b = Buf(Vec::new());
    let (b, fixed) = match class {
        4 => (basic(b), 40),          // FileBasicInformation
        5 => (standard(b), 24),       // FileStandardInformation
        6 => (b.u64(st.st_ino), 8),   // FileInternalInformation
        8 => (b.u32(0x001F_01FF), 4), // FileAccessInformation: FILE_ALL_ACCESS
        9 | 48 => {
            // FileNameInformation, FileNormalizedNameInformation
            let n = name();
            (b.u32(n.encode_utf16().count() as u32 * 2).wide(&n), 8)
        }
        14 => (b.u64(pos), 8),  // FilePositionInformation
        16 => (b.u32(mode), 4), // FileModeInformation
        17 => (b.u32(0), 4),    // FileAlignmentInformation
        18 => {
            // FileAllInformation: Basic, Standard, Internal, Ea, Access, Position, Mode, Alignment, Name
            let n = name();
            let b = standard(basic(b)).u64(st.st_ino).u32(0).u32(0x001F_01FF).u64(pos).u32(mode).u32(0);
            (b.u32(n.encode_utf16().count() as u32 * 2).wide(&n), 100)
        }
        // FileNetworkOpenInformation
        34 => {
            let mut b = b;
            for t in times(&st) {
                b = b.u64(t);
            }
            (b.u64(st.st_blocks as u64 * 512).u64(st.st_size as u64).u32(attributes(fd, &st)).u32(0), 56)
        }
        35 => (b.u32(attributes(fd, &st)).u32(0), 8), // FileAttributeTagInformation
        // FilePipeLocalInformation: Type, Configuration, MaximumInstances, CurrentInstances,
        // InboundQuota, ReadDataAvailable, OutboundQuota, WriteQuotaAvailable, State, End
        24 => {
            let mut avail: libc::c_int = 0;
            let mut queued: libc::c_int = 0;
            libc::ioctl(fd, libc::FIONREAD, &mut avail);
            libc::ioctl(fd, libc::TIOCOUTQ, &mut queued);
            let quota = 65536u32;
            let b = b.u32(0).u32(2).u32(255).u32(1).u32(quota).u32(avail.max(0) as u32);
            (b.u32(quota).u32(quota.saturating_sub(queued.max(0) as u32)).u32(3).u32(0), 40)
        }
        _ => return iosb(io, STATUS_INVALID_INFO_CLASS, 0),
    };
    emit(b, fixed, out, len, io)
}

/// Klassen, die SetFileInformationByHandle genauso kennt: dorthin übersetzen
unsafe extern "win64" fn NtSetInformationFile(h: usize, io: *mut u8, info: *const u8, len: u32, class: u32) -> u32 {
    let Some(fd) = fd_of(h) else { return iosb(io, STATUS_INVALID_HANDLE, 0) };
    let win32 = match class {
        4 => 0,   // Basic
        10 => 3,  // Rename
        13 => 4,  // Disposition
        19 => 5,  // Allocation
        20 => 6,  // EndOfFile
        64 => 21, // DispositionEx
        65 => 22, // RenameEx
        14 => {
            if len < 8 {
                return iosb(io, STATUS_INFO_LENGTH_MISMATCH, 0);
            }
            libc::lseek(fd, (info as *const i64).read_unaligned(), libc::SEEK_SET);
            return iosb(io, 0, 0);
        }
        // CompletionInformation { Port, Key }: wie CreateIoCompletionPort
        30 => {
            let ps = wow::ptr_size();
            let r = super::aio::CreateIoCompletionPort(h, wow::get_ptr(info), wow::get_ptr(info.add(ps)), 0);
            return iosb(io, if r == 0 { STATUS_INVALID_PARAMETER } else { 0 }, 0);
        }
        _ => return iosb(io, STATUS_INVALID_INFO_CLASS, 0),
    };
    let e = teb::last_error();
    let ok = super::kernelmore::SetFileInformationByHandle(h, win32, info, len);
    let code = teb::last_error();
    teb::set_last_error(e);
    iosb(io, if ok != 0 { 0 } else { status_of(code) }, 0)
}

unsafe extern "win64" fn NtQueryVolumeInformationFile(h: usize, io: *mut u8, out: *mut u8, len: u32, class: u32) -> u32 {
    let Some(fd) = fd_of(h) else { return iosb(io, STATUS_INVALID_HANDLE, 0) };
    let Some(st) = fstat(fd) else { return iosb(io, status_of(errno_to_win(errno(), None)), 0) };
    let b = Buf(Vec::new());
    let (b, fixed) = match class {
        // FileFsVolumeInformation: CreationTime, SerialNumber, LabelLength, SupportsObjects, Label
        1 => (b.u64(0).u32((st.st_dev ^ (st.st_dev >> 32)) as u32).u32(10).u8(0).u8(0).wide("Nocta"), 24),
        // FileFsDeviceInformation: DeviceType, Characteristics
        4 => {
            let ty = match st.st_mode & libc::S_IFMT {
                libc::S_IFCHR if libc::isatty(fd) == 1 => 0x50, // FILE_DEVICE_CONSOLE
                libc::S_IFCHR => 0x15,                          // FILE_DEVICE_NULL
                libc::S_IFIFO | libc::S_IFSOCK => 0x11,         // FILE_DEVICE_NAMED_PIPE
                _ => 7,                                         // FILE_DEVICE_DISK
            };
            (b.u32(ty).u32(0), 8)
        }
        // FileFsFullSizeInformation: Total, CallerAvailable, ActualAvailable, Sektoren, Bytes
        7 => {
            let mut v: libc::statvfs = std::mem::zeroed();
            libc::fstatvfs(fd, &mut v);
            let sectors = (v.f_frsize / 512).max(1) as u32;
            (b.u64(v.f_blocks).u64(v.f_bavail).u64(v.f_bfree).u32(sectors).u32(512), 32)
        }
        _ => return iosb(io, STATUS_INVALID_INFO_CLASS, 0),
    };
    emit(b, fixed, out, len, io)
}

/// Eintrag: Name, Zustand (folgt Verknüpfungen, sonst die Verknüpfung selbst), Attribute
type DirEntry = (String, std::fs::Metadata, u32);
static DIRS: Mutex<Option<HashMap<usize, (Vec<DirEntry>, usize)>>> = Mutex::new(None);

fn scan(dir: &Path, pattern: &str) -> Vec<DirEntry> {
    let mut v = Vec::new();
    let mut names = vec![".".to_string(), "..".to_string()];
    let mut found: Vec<String> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    found.sort_by_key(|n| n.to_lowercase());
    names.extend(found);
    for n in names {
        if !pattern.is_empty() && !super::paths::wildcard_match(pattern, &n) {
            continue;
        }
        let p = dir.join(&n);
        let Ok(m) = std::fs::metadata(&p).or_else(|_| std::fs::symlink_metadata(&p)) else { continue };
        let a = attributes_of(&p, &m);
        v.push((n, m, a));
    }
    v
}

/// Klassen: Directory 1, FullDirectory 2, BothDirectory 3, Names 12, IdBothDirectory 37,
/// IdFullDirectory 38
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn NtQueryDirectoryFile(
    h: usize,
    _event: usize,
    _apc: usize,
    _apc_ctx: usize,
    io: *mut u8,
    out: *mut u8,
    len: u32,
    class: u32,
    single: u8,
    pattern: *const u8,
    restart: u8,
) -> u32 {
    let Some(dir) = fd_of(h).and_then(path_of) else { return iosb(io, STATUS_INVALID_HANDLE, 0) };
    if !dir.is_dir() {
        return iosb(io, STATUS_INVALID_PARAMETER, 0);
    }
    if !matches!(class, 1 | 2 | 3 | 12 | 37 | 38) {
        return iosb(io, STATUS_INVALID_INFO_CLASS, 0);
    }
    let mut g = DIRS.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    let first = !m.contains_key(&h);
    if first || restart != 0 {
        let pat = if pattern.is_null() {
            String::new()
        } else {
            let n = (pattern as *const u16).read_unaligned() as usize / 2;
            let b = wow::get_ptr(pattern.add(wow::ptr_size())) as *const u16;
            String::from_utf16_lossy(&(0..n).map(|i| b.add(i).read_unaligned()).collect::<Vec<_>>())
        };
        m.insert(h, (scan(&dir, &pat), 0));
    }
    let (list, at) = m.get_mut(&h).unwrap();
    let mut used = 0usize;
    let mut last = None;
    while let Some((name, md, attrs)) = list.get(*at) {
        let nlen = name.encode_utf16().count() as u32 * 2;
        let mut b = Buf(Vec::new()).u32(0).u32(0); // NextEntryOffset, FileIndex
        if class == 12 {
            b = b.u32(nlen);
        } else {
            let c = filetime(md.ctime(), md.ctime_nsec());
            b = b.u64(c).u64(filetime(md.atime(), md.atime_nsec())).u64(filetime(md.mtime(), md.mtime_nsec())).u64(c);
            b = b.u64(if md.is_dir() { 0 } else { md.len() }).u64(md.blocks() * 512).u32(*attrs).u32(nlen);
            if class != 1 {
                b = b.u32(0); // EaSize
            }
            if matches!(class, 3 | 37) {
                b.0.extend([0u8; 26]); // ShortNameLength (+Füllbyte), ShortName[12]: keine 8.3-Namen
            }
            if matches!(class, 37 | 38) {
                b.0.resize(b.0.len().next_multiple_of(8), 0);
                b = b.u64(md.ino());
            }
        }
        let b = b.wide(name).0;
        let start = used.next_multiple_of(8);
        if start + b.len() > len as usize {
            break;
        }
        std::ptr::copy_nonoverlapping(b.as_ptr(), out.add(start), b.len());
        if let Some(l) = last {
            (out.add(l) as *mut u32).write_unaligned((start - l) as u32);
        }
        last = Some(start);
        used = start + b.len();
        *at += 1;
        if single != 0 {
            break;
        }
    }
    if last.is_none() {
        let s = if *at < list.len() {
            STATUS_BUFFER_OVERFLOW
        } else if first {
            STATUS_NO_SUCH_FILE
        } else {
            STATUS_NO_MORE_FILES
        };
        return iosb(io, s, 0);
    }
    iosb(io, 0, used)
}

/// NtQueryDirectoryFile für GetFileInformationByHandleEx: Fehler landen in GetLastError
pub(super) unsafe fn read_directory(h: usize, out: *mut u8, len: u32, class: u32, restart: bool) -> i32 {
    let mut io = [0u64; 2];
    let st = NtQueryDirectoryFile(h, 0, 0, 0, io.as_mut_ptr() as *mut u8, out, len, class, 0, std::ptr::null(), restart as u8);
    if st != 0 {
        crate::teb::set_last_error(super::aio::win32_of(st));
    }
    (st == 0) as i32
}

// ---- System und Prozess -----------------------------------------------------------------------

unsafe fn reply(b: Buf, out: *mut u8, len: u32, ret: *mut u32) -> u32 {
    if !ret.is_null() {
        ret.write_unaligned(b.0.len() as u32);
    }
    if (len as usize) < b.0.len() {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    std::ptr::copy_nonoverlapping(b.0.as_ptr(), out, b.0.len());
    0
}

/// Klasse 8 (SystemProcessorPerformanceInformation): je Prozessor Leerlauf-, Kernel- (enthält
/// den Leerlauf) und Benutzerzeit in 100 ns
unsafe extern "win64" fn NtQuerySystemInformation(class: u32, out: *mut u8, len: u32, ret: *mut u32) -> u32 {
    // Empfohlener Abstand für gemeinsam benutzte Daten: Größe einer Cache-Zeile (KeGetRecommendedSharedDataAlignment).
    // CoreMessaging aus dem Windows App SDK gibt ohne diese Antwort auf.
    if class == 58 {
        let line = libc::sysconf(libc::_SC_LEVEL1_DCACHE_LINESIZE);
        return reply(Buf(Vec::new()).u32(if line > 0 { line as u32 } else { 64 }), out, len, ret);
    }
    if class != 8 {
        return STATUS_INVALID_INFO_CLASS;
    }
    let tick = 10_000_000 / libc::sysconf(libc::_SC_CLK_TCK).max(1) as u64;
    let text = std::fs::read_to_string("/proc/stat").unwrap_or_default();
    let mut b = Buf(Vec::new());
    for l in text.lines().filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit)) {
        let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
        let g = |i: usize| v.get(i).copied().unwrap_or(0) * tick;
        let (user, sys, idle) = (g(0) + g(1), g(2) + g(5) + g(6), g(3) + g(4));
        b = b.u64(idle).u64(sys + idle).u64(user).u64(g(6)).u64(g(5)).u32(0).u32(0);
    }
    // Ein kleinerer Puffer bekommt die ersten Prozessoren
    if len as usize % 48 == 0 && len > 0 {
        b.0.truncate(len as usize);
    }
    reply(b, out, len, ret)
}

/// Klasse 0 (ProcessBasicInformation): ExitStatus, PEB, Affinity, BasePriority, Pid, ParentPid;
/// 27 (ProcessImageFileName) und andere: nicht umgesetzt
unsafe extern "win64" fn NtQueryInformationProcess(h: usize, class: u32, out: *mut u8, len: u32, ret: *mut u32) -> u32 {
    if class != 0 {
        return STATUS_INVALID_INFO_CLASS;
    }
    let own = h == usize::MAX || h as u32 == u32::MAX;
    let (pid, code) = if own {
        (std::process::id(), 0x103)
    } else {
        match super::sync::process_state(h) {
            Some((p, _, c)) => (p, c),
            None => return STATUS_INVALID_HANDLE,
        }
    };
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let ppid = stat.rsplit(')').next().and_then(|r| r.split_whitespace().nth(1)?.parse::<usize>().ok()).unwrap_or(0);
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mask = if cpus >= usize::BITS as usize { usize::MAX } else { (1 << cpus) - 1 };
    let peb = if own { teb::peb() } else { 0 };
    let b = Buf(Vec::new()).u32(code).ptr(peb).ptr(mask).u32(8).ptr(pid as usize).ptr(ppid);
    reply(b, out, len, ret)
}

/// SectionBasicInformation: Basisadresse (0, frei wählbar), Merkmale, Größe. Abbildungen von
/// Programmdateien (SEC_IMAGE) legen wir nicht als Handle an, deshalb kommt das Merkmal nie vor.
unsafe extern "win64" fn NtQuerySection(h: usize, class: u32, out: *mut u8, len: usize, ret: *mut u8) -> u32 {
    const SECTION_BASIC_INFORMATION: u32 = 0;
    const SEC_FILE: u32 = 0x80_0000;
    const SEC_COMMIT: u32 = 0x800_0000;
    if class != SECTION_BASIC_INFORMATION {
        return STATUS_INVALID_INFO_CLASS;
    }
    // Zeiger, u32 und auf 8 Byte ausgerichtete Größe: 24 Byte bei 64 Bit, 16 bei 32 Bit
    let ptr = wow::ptr_size();
    let need = 2 * ptr + 8;
    if out.is_null() || len != need {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    let Some((size, pagefile)) = super::filemap::describe(h) else { return STATUS_INVALID_HANDLE };
    std::ptr::write_bytes(out, 0, need);
    (out.add(ptr) as *mut u32).write_unaligned(if pagefile { SEC_COMMIT } else { SEC_FILE });
    (out.add(2 * ptr) as *mut u64).write_unaligned(size);
    if !ret.is_null() {
        wow::put_ptr(ret, need);
    }
    0
}
/// Ist der letzte Teil eines Pfads ein reservierter Gerätename? 0 oder Lage (obere 16 Bit) und Länge
/// (untere 16 Bit) in Bytes. Namen und Regeln nach „Naming Files, Paths, and Namespaces“: Groß- und
/// Kleinschreibung egal, Endung und Leerzeichen am Ende zählen nicht mit.
unsafe extern "win64" fn RtlIsDosDeviceName_U(name: *const u16) -> u32 {
    super::fs::str_w(name).map_or(0, |p| dos_device(&p))
}
fn dos_device(path: &str) -> u32 {
    let start = path.rfind(['\\', '/', ':']).filter(|&i| i + 1 < path.len()).map_or(0, |i| i + 1);
    let base = path[start..].split(['.', ':']).next().unwrap_or_default().trim_end_matches(' ');
    let up = base.to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|k| {
        let mut rest = up.strip_prefix(k).unwrap_or_default().chars();
        matches!((rest.next(), rest.next()), (Some('1'..='9' | '¹' | '²' | '³'), None))
    });
    if !numbered && !["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&up.as_str()) {
        return 0;
    }
    let bytes = |s: &str| s.encode_utf16().count() as u32 * 2;
    bytes(&path[..start]) << 16 | bytes(base)
}
/// Version in drei Zahlen; die oberen vier Bits der Build-Nummer kennzeichnen eine freie Ausgabe
/// (Microsoft beschreibt die Funktion nicht, golang.org/x/sys ruft sie so auf)
unsafe extern "win64" fn RtlGetNtVersionNumbers(major: *mut u32, minor: *mut u32, build: *mut u32) {
    let v = super::sysinfo::VERSION;
    for (p, n) in [(major, v.0), (minor, v.1), (build, v.2 | 0xF000_0000)] {
        if !p.is_null() {
            p.write_unaligned(n);
        }
    }
}
/// RtlGetCurrentPeb: steht im TEB, 32 Bit bei FS:[0x30], 64 Bit bei GS:[0x60] (winternl.h)
unsafe extern "win64" fn RtlGetCurrentPeb() -> usize {
    if crate::wow::active() {
        return crate::wow::get_ptr((crate::wow::thread().teb as usize + 0x30) as *const u8);
    }
    crate::teb::peb()
}
/// RtlGetVersion(OSVERSIONINFO(EX)W*): wie GetVersionEx, liefert aber NTSTATUS
unsafe extern "win64" fn RtlGetVersion(p: *mut u8) -> u32 {
    if super::sysinfo::fill_version(p, true) == 0 {
        return STATUS_INVALID_PARAMETER;
    }
    0
}

// ---- Afd: Bereitschaft von Sockets ------------------------------------------------------------

const IOCTL_AFD_POLL: u32 = 0x0001_2024;

/// AFD_POLL_INFO { Timeout (100 ns, negativ = relativ), Anzahl, Exclusive, { Handle, Events, Status }[] }
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn NtDeviceIoControlFile(
    h: usize,
    event: usize,
    apc: usize,
    ctx: usize,
    io: *mut u8,
    code: u32,
    inb: *const u8,
    inlen: u32,
    out: *mut u8,
    outlen: u32,
) -> u32 {
    if handles::get(h).is_none() {
        return iosb(io, STATUS_INVALID_HANDLE, 0);
    }
    let need = 16 + 2 * wow::ptr_size().max(8);
    if code != IOCTL_AFD_POLL || apc != 0 || (inlen as usize) < need.min(28) || (outlen as usize) < need.min(28) {
        return iosb(io, STATUS_INVALID_DEVICE_REQUEST, 0);
    }
    if (inb.add(8) as *const u32).read_unaligned() != 1 {
        return iosb(io, STATUS_INVALID_PARAMETER, 0);
    }
    let timeout = (inb as *const i64).read_unaligned();
    let sock = wow::get_ptr(inb.add(16));
    let events = (inb.add(16 + wow::ptr_size()) as *const u32).read_unaligned();
    let Some(fd) = fd_of(sock) else { return iosb(io, STATUS_INVALID_HANDLE, 0) };
    // Eingabe und Ausgabe sind derselbe Puffer oder gleich aufgebaut
    std::ptr::copy(inb, out, need.min(outlen as usize).min(inlen as usize));
    submit_poll(h, sock, fd, events, timeout, out as usize, io as usize, event, ctx)
}

/// Bricht den Vorgang mit diesem IO_STATUS_BLOCK ab (NULL: alle des Handles)
unsafe extern "win64" fn NtCancelIoFileEx(h: usize, target: usize, io: *mut u8) -> u32 {
    if handles::get(h).is_none() {
        return iosb(io, STATUS_INVALID_HANDLE, 0);
    }
    iosb(io, if super::aio::cancel_block(h, target) { 0 } else { STATUS_NOT_FOUND }, 0)
}

extern "win64" fn NtClose(h: usize) -> u32 {
    if handles::close(h) || super::advapi32::RegCloseKey(h) == 0 {
        0
    } else {
        STATUS_INVALID_HANDLE
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        NtCreateFile,
        NtOpenFile,
        NtCreateNamedPipeFile,
        NtQueryInformationFile,
        NtSetInformationFile,
        NtQueryVolumeInformationFile,
        NtQueryDirectoryFile,
        NtQuerySystemInformation,
        NtQueryInformationProcess,
        NtQuerySection,
        NtDeviceIoControlFile,
        NtCancelIoFileEx,
        NtClose,
        RtlGetVersion,
        RtlGetCurrentPeb,
        RtlGetNtVersionNumbers,
        RtlIsDosDeviceName_U,
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn dos_device_names() {
        let d = super::dos_device;
        assert_eq!(d("nul"), 6);
        assert_eq!(d("C:\\a\\Com1.txt"), 10 << 16 | 8);
        assert_eq!(d("lpt² "), 8);
        for free in ["", "null", "COM", "COM0", "COM10", "a.nul", "C:\\con\\x", "ä"] {
            assert_eq!(d(free), 0, "{free}");
        }
    }
}
