#![allow(non_snake_case)]
//! C-Laufzeit: Dateideskriptoren (`_open`, `_read` …), `_stat`-Familie, Verzeichnisse und die
//! `FILE*`-Funktionen, die nicht zum Grundstock in stdio.rs gehören.
//!
//! CRT-Deskriptoren sind Linux-Deskriptoren. Textmodus (Vorgabe von `_open`): `\n` ↔ `\r\n`;
//! die Standardkanäle 0–2 bleiben wie in stdio.rs unverändert.

use super::msvcrt::set_errno_pub as set_errno;
use super::stdio;
use super::{paths, ExportTable};
use std::collections::HashSet;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::sync::Mutex;

const O_APPEND: i32 = 0x8;
const O_TEMPORARY: i32 = 0x40;
const O_CREAT: i32 = 0x100;
const O_TRUNC: i32 = 0x200;
const O_EXCL: i32 = 0x400;
const O_TEXT: i32 = 0x4000;
const O_BINARY: i32 = 0x8000;
/// _O_WTEXT, _O_U16TEXT, _O_U8TEXT
const O_UNICODE: i32 = 0x7_0000;
const S_IWRITE: i32 = 0x80;
const EINVAL: i32 = 22;

/// Deskriptoren im Textmodus
static TEXT: Mutex<Option<HashSet<i32>>> = Mutex::new(None);
fn is_text(fd: i32) -> bool {
    TEXT.lock().unwrap().as_ref().is_some_and(|t| t.contains(&fd))
}
fn set_text(fd: i32, on: bool) {
    let mut g = TEXT.lock().unwrap();
    let t = g.get_or_insert_with(HashSet::new);
    if on && fd > 2 {
        t.insert(fd);
    } else {
        t.remove(&fd);
    }
}

unsafe fn str8(p: *const u8) -> String {
    String::from_utf8_lossy(super::cstr_bytes(p)).into_owned()
}
unsafe fn str16(p: *const u16) -> String {
    super::fs::str_w(p).unwrap_or_default()
}
fn last() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO)
}
/// Linux-Ergebnis: bei < 0 errno setzen
fn check(r: i32) -> i32 {
    if r < 0 {
        set_errno(last());
        -1
    } else {
        r
    }
}
fn cpath(name: &str) -> Option<CString> {
    let p = paths::to_unix(name).ok()?;
    CString::new(p.as_os_str().as_bytes()).ok()
}
fn with_path(name: &str, f: impl FnOnce(&CString) -> i32) -> i32 {
    match cpath(name) {
        Some(c) => check(f(&c)),
        None => {
            set_errno(libc::ENOENT);
            -1
        }
    }
}

// ---- Deskriptoren -------------------------------------------------------------------------

fn open(name: &str, flags: i32, mode: i32) -> i32 {
    let mut o = match flags & 3 {
        0 => libc::O_RDONLY,
        1 => libc::O_WRONLY,
        2 => libc::O_RDWR,
        _ => {
            set_errno(EINVAL);
            return -1;
        }
    };
    for (win, lin) in [(O_APPEND, libc::O_APPEND), (O_CREAT, libc::O_CREAT), (O_TRUNC, libc::O_TRUNC), (O_EXCL, libc::O_EXCL)] {
        if flags & win != 0 {
            o |= lin;
        }
    }
    let name = if name.eq_ignore_ascii_case("nul") { "Z:\\dev\\null" } else { name };
    let perm = if flags & O_CREAT != 0 && mode & S_IWRITE == 0 { 0o444 } else { 0o666 };
    let fd = with_path(name, |c| {
        // SAFETY: gültiger Pfad
        unsafe {
            let fd = libc::open(c.as_ptr(), o | libc::O_CLOEXEC, perm);
            if fd >= 0 && flags & O_TEMPORARY != 0 {
                libc::unlink(c.as_ptr());
            }
            fd
        }
    });
    if fd >= 0 {
        // Verzeichnisse öffnet die CRT nicht
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd, &mut st) } == 0 && st.st_mode & libc::S_IFMT == libc::S_IFDIR {
            unsafe { libc::close(fd) };
            set_errno(libc::EACCES);
            return -1;
        }
        set_text(fd, wants_text(flags));
    }
    fd
}
fn wants_text(flags: i32) -> bool {
    // SAFETY: liest die Vorgabe _fmode des Programms
    flags & O_BINARY == 0 && (flags & (O_TEXT | O_UNICODE) != 0 || unsafe { super::msvcrt::fmode() } & O_BINARY == 0)
}
// `_open(name, flags, ...)`: das dritte Argument (Rechte) liegt wie ein normales in r9/auf dem Stapel
unsafe extern "win64" fn _open(name: *const u8, flags: i32, mode: i32) -> i32 {
    open(&str8(name), flags, mode)
}
unsafe extern "win64" fn _wopen(name: *const u16, flags: i32, mode: i32) -> i32 {
    open(&str16(name), flags, mode)
}
unsafe extern "win64" fn _sopen(name: *const u8, flags: i32, _share: i32, mode: i32) -> i32 {
    open(&str8(name), flags, mode)
}
unsafe extern "win64" fn _wsopen(name: *const u16, flags: i32, _share: i32, mode: i32) -> i32 {
    open(&str16(name), flags, mode)
}
unsafe fn sopen_s(out: *mut i32, name: &str, flags: i32, mode: i32) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    *out = open(name, flags, mode);
    if *out < 0 {
        super::msvcrt::errno_pub()
    } else {
        0
    }
}
unsafe extern "win64" fn _sopen_s(out: *mut i32, name: *const u8, flags: i32, _share: i32, mode: i32) -> i32 {
    sopen_s(out, &str8(name), flags, mode)
}
unsafe extern "win64" fn _wsopen_s(out: *mut i32, name: *const u16, flags: i32, _share: i32, mode: i32) -> i32 {
    sopen_s(out, &str16(name), flags, mode)
}
unsafe extern "win64" fn _close(fd: i32) -> i32 {
    set_text(fd, false);
    // Gehört der Deskriptor zu einem HANDLE (_open_osfhandle), schließt _close dieses mit
    if fd > 2 {
        if let Some(h) = super::handles::find_fd(fd) {
            let owned = matches!(super::handles::get(h), Some(super::handles::Object::Fd { owned: true, .. }));
            super::handles::close(h);
            if owned {
                return 0;
            }
        }
    }
    check(libc::close(fd))
}
unsafe extern "win64" fn _read(fd: i32, buf: *mut u8, n: u32) -> i32 {
    let r = loop {
        let r = libc::read(fd, buf as *mut _, n as usize);
        if r >= 0 || last() != libc::EINTR {
            break r;
        }
    };
    if r < 0 {
        set_errno(last());
        return -1;
    }
    if r == 0 || !is_text(fd) {
        return r as i32;
    }
    // CRLF → LF; ein CR am Ende entscheidet das nächste Byte
    let mut len = r as usize;
    if *buf.add(len - 1) == b'\r' {
        let mut c = 0u8;
        if libc::read(fd, &mut c as *mut u8 as *mut _, 1) == 1 {
            if c == b'\n' {
                *buf.add(len - 1) = b'\n';
            } else {
                libc::lseek(fd, -1, libc::SEEK_CUR);
            }
        }
    }
    let b = std::slice::from_raw_parts_mut(buf, len);
    let mut w = 0;
    for i in 0..len {
        if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') {
            continue;
        }
        b[w] = b[i];
        w += 1;
    }
    len = w;
    len as i32
}
unsafe extern "win64" fn _write(fd: i32, buf: *const u8, n: u32) -> i32 {
    let data = std::slice::from_raw_parts(if n == 0 { [].as_ptr() } else { buf }, n as usize);
    let ok = if is_text(fd) && data.contains(&b'\n') {
        let mut v = Vec::with_capacity(data.len() + 16);
        for &c in data {
            if c == b'\n' {
                v.push(b'\r');
            }
            v.push(c);
        }
        super::msvcrt::write_all(fd, &v)
    } else {
        super::msvcrt::write_all(fd, data)
    };
    if ok {
        n as i32
    } else {
        set_errno(last());
        -1
    }
}
unsafe extern "win64" fn _lseeki64(fd: i32, off: i64, whence: i32) -> i64 {
    let r = libc::lseek(fd, off, whence);
    if r < 0 {
        set_errno(last());
    }
    r
}
unsafe extern "win64" fn _lseek(fd: i32, off: i32, whence: i32) -> i32 {
    _lseeki64(fd, off as i64, whence) as i32
}
unsafe extern "win64" fn _telli64(fd: i32) -> i64 {
    _lseeki64(fd, 0, libc::SEEK_CUR)
}
unsafe extern "win64" fn _filelengthi64(fd: i32) -> i64 {
    let mut st: libc::stat = std::mem::zeroed();
    if check(libc::fstat(fd, &mut st)) < 0 {
        -1
    } else {
        st.st_size
    }
}
unsafe extern "win64" fn _chsize_s(fd: i32, size: i64) -> i32 {
    if check(libc::ftruncate(fd, size)) < 0 {
        super::msvcrt::errno_pub()
    } else {
        0
    }
}
unsafe extern "win64" fn _chsize(fd: i32, size: i32) -> i32 {
    check(libc::ftruncate(fd, size as i64))
}
unsafe extern "win64" fn _commit(fd: i32) -> i32 {
    check(libc::fsync(fd))
}
unsafe extern "win64" fn _dup(fd: i32) -> i32 {
    let n = check(libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3));
    if n >= 0 {
        set_text(n, is_text(fd));
    }
    n
}
unsafe extern "win64" fn _dup2(from: i32, to: i32) -> i32 {
    stdio::flush_all();
    if check(libc::dup2(from, to)) < 0 {
        return -1;
    }
    set_text(to, is_text(from));
    0
}
unsafe extern "win64" fn _setmode(fd: i32, mode: i32) -> i32 {
    if libc::fcntl(fd, libc::F_GETFD) < 0 {
        set_errno(libc::EBADF);
        return -1;
    }
    if mode & (O_TEXT | O_BINARY | O_UNICODE) == 0 {
        set_errno(EINVAL);
        return -1;
    }
    thread_local! {
        /// Zuletzt gesetzter Modus der Standardkanäle (nur für die Rückgabe)
        static STD: std::cell::Cell<[i32; 3]> = const { std::cell::Cell::new([O_TEXT; 3]) };
    }
    if (0..3).contains(&fd) {
        let mut s = STD.get();
        let old = std::mem::replace(&mut s[fd as usize], mode);
        STD.set(s);
        return old;
    }
    let old = if is_text(fd) { O_TEXT } else { O_BINARY };
    set_text(fd, mode & O_BINARY == 0);
    stdio::set_text_mode(fd, mode & O_BINARY == 0);
    old
}
unsafe extern "win64" fn _open_osfhandle(h: usize, flags: i32) -> i32 {
    match super::handles::get(h) {
        Some(super::handles::Object::Fd { fd, .. }) => {
            set_text(fd, flags & O_TEXT != 0);
            fd
        }
        _ => {
            set_errno(libc::EBADF);
            -1
        }
    }
}
unsafe extern "win64" fn _pipe(fds: *mut i32, _size: u32, mode: i32) -> i32 {
    if check(libc::pipe2(fds, libc::O_CLOEXEC)) < 0 {
        return -1;
    }
    for i in 0..2 {
        set_text(*fds.add(i), wants_text(mode));
    }
    0
}

// ---- stat -----------------------------------------------------------------------------------

/// Felder von `struct _stat*`; die Varianten unterscheiden sich in der Breite von Größe und Zeiten
struct Stat {
    dev: u32,
    mode: u16,
    nlink: i16,
    size: i64,
    times: [i64; 3],
}
fn convert(st: &libc::stat, executable: bool, drive: u32) -> Stat {
    let kind = match st.st_mode & libc::S_IFMT {
        libc::S_IFDIR => 0x4000,
        libc::S_IFCHR => 0x2000,
        libc::S_IFIFO | libc::S_IFSOCK => 0x1000,
        _ => 0x8000,
    };
    // Windows kennt nur „schreibbar“; ausführbar entscheidet die Endung
    let mut perm = 0o444;
    if st.st_mode & 0o200 != 0 {
        perm |= 0o222;
    }
    if executable || kind == 0x4000 {
        perm |= 0o111;
    }
    let size = if kind == 0x8000 { st.st_size } else { 0 };
    Stat {
        dev: drive,
        mode: kind | perm,
        nlink: if kind == 0x4000 { 1 } else { st.st_nlink.min(1024) as i16 },
        size,
        times: [st.st_atime, st.st_mtime, st.st_ctime],
    }
}
impl Stat {
    /// 0 bei Erfolg; passt die Größe nicht in 32 Bit, EOVERFLOW (132)
    unsafe fn store(&self, out: *mut u8, size64: bool, time64: bool) -> i32 {
        std::ptr::write_bytes(out, 0, 20);
        (out as *mut u32).write_unaligned(self.dev);
        (out.add(6) as *mut u16).write_unaligned(self.mode);
        (out.add(8) as *mut i16).write_unaligned(self.nlink);
        (out.add(16) as *mut u32).write_unaligned(self.dev);
        let mut at = 20;
        if size64 {
            (out.add(24) as *mut i64).write_unaligned(self.size);
            at = 32;
        } else {
            let Ok(s) = i32::try_from(self.size) else {
                set_errno(libc::EOVERFLOW);
                return -1;
            };
            (out.add(20) as *mut i32).write_unaligned(s);
            at += 4;
        }
        for t in self.times {
            if time64 {
                (out.add(at) as *mut i64).write_unaligned(t);
                at += 8;
            } else {
                (out.add(at) as *mut i32).write_unaligned(t as i32);
                at += 4;
            }
        }
        0
    }
}
unsafe fn stat_path(name: String, out: *mut u8, size64: bool, time64: bool) -> i32 {
    // Die CRT lehnt Platzhalter und einen Schrägstrich am Ende (außer bei Wurzeln) ab
    let root = name.len() <= 3 && name.as_bytes().get(1) == Some(&b':');
    if name.contains(['*', '?']) || (!root && name.len() > 1 && name.ends_with(['\\', '/'])) {
        set_errno(libc::ENOENT);
        return -1;
    }
    let mut st: libc::stat = std::mem::zeroed();
    if with_path(&name, |c| libc::stat(c.as_ptr(), &mut st)) < 0 {
        return -1;
    }
    let lower = name.to_ascii_lowercase();
    let exe = [".exe", ".cmd", ".bat", ".com"].iter().any(|e| lower.ends_with(e));
    let full = super::sysinfo::full_path(&name);
    let drive = full.bytes().next().filter(u8::is_ascii_alphabetic).map_or(0, |c| (c.to_ascii_uppercase() - b'A') as u32);
    convert(&st, exe, drive).store(out, size64, time64)
}
unsafe fn stat_fd(fd: i32, out: *mut u8, size64: bool, time64: bool) -> i32 {
    let mut st: libc::stat = std::mem::zeroed();
    if check(libc::fstat(fd, &mut st)) < 0 {
        return -1;
    }
    convert(&st, false, fd as u32 * (st.st_mode & libc::S_IFMT != libc::S_IFREG) as u32).store(out, size64, time64)
}
unsafe extern "win64" fn _stat64(name: *const u8, out: *mut u8) -> i32 {
    stat_path(str8(name), out, true, true)
}
unsafe extern "win64" fn _stat64i32(name: *const u8, out: *mut u8) -> i32 {
    stat_path(str8(name), out, false, true)
}
unsafe extern "win64" fn _stat32(name: *const u8, out: *mut u8) -> i32 {
    stat_path(str8(name), out, false, false)
}
unsafe extern "win64" fn _wstat64(name: *const u16, out: *mut u8) -> i32 {
    stat_path(str16(name), out, true, true)
}
unsafe extern "win64" fn _wstat64i32(name: *const u16, out: *mut u8) -> i32 {
    stat_path(str16(name), out, false, true)
}
unsafe extern "win64" fn _wstat32(name: *const u16, out: *mut u8) -> i32 {
    stat_path(str16(name), out, false, false)
}
unsafe extern "win64" fn _fstat64(fd: i32, out: *mut u8) -> i32 {
    stat_fd(fd, out, true, true)
}
unsafe extern "win64" fn _fstat64i32(fd: i32, out: *mut u8) -> i32 {
    stat_fd(fd, out, false, true)
}
unsafe extern "win64" fn _fstat32(fd: i32, out: *mut u8) -> i32 {
    stat_fd(fd, out, false, false)
}

// ---- Dateien und Verzeichnisse per Name --------------------------------------------------------

fn access(name: &str, mode: i32) -> i32 {
    // 0 = vorhanden, 2 = schreibbar, 4 = lesbar (Zahlen wie unter Linux)
    with_path(name, |c| unsafe { libc::access(c.as_ptr(), mode & 6) })
}
unsafe extern "win64" fn _access(name: *const u8, mode: i32) -> i32 {
    access(&str8(name), mode)
}
unsafe extern "win64" fn _waccess(name: *const u16, mode: i32) -> i32 {
    access(&str16(name), mode)
}
unsafe extern "win64" fn _waccess_s(name: *const u16, mode: i32) -> i32 {
    if access(&str16(name), mode) < 0 {
        super::msvcrt::errno_pub()
    } else {
        0
    }
}
unsafe extern "win64" fn _access_s(name: *const u8, mode: i32) -> i32 {
    if access(&str8(name), mode) < 0 {
        super::msvcrt::errno_pub()
    } else {
        0
    }
}
fn chmod(name: &str, mode: i32) -> i32 {
    with_path(name, |c| unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::stat(c.as_ptr(), &mut st) != 0 {
            return -1;
        }
        // Nur der Schreibschutz ist einstellbar
        let m = if mode & S_IWRITE != 0 { st.st_mode | 0o200 } else { st.st_mode & !0o222 };
        libc::chmod(c.as_ptr(), m & 0o7777)
    })
}
unsafe extern "win64" fn _chmod(name: *const u8, mode: i32) -> i32 {
    chmod(&str8(name), mode)
}
unsafe extern "win64" fn _wchmod(name: *const u16, mode: i32) -> i32 {
    chmod(&str16(name), mode)
}
unsafe extern "win64" fn _umask(mode: i32) -> i32 {
    // Auch hier zählt nur das Schreibrecht des Besitzers
    let old = libc::umask(0o022);
    libc::umask(if mode & S_IWRITE != 0 { 0o222 } else { 0o022 });
    if old & 0o200 != 0 {
        S_IWRITE
    } else {
        0
    }
}
fn mkdir(name: &str) -> i32 {
    with_path(name, |c| unsafe { libc::mkdir(c.as_ptr(), 0o777) })
}
fn rmdir(name: &str) -> i32 {
    with_path(name, |c| unsafe { libc::rmdir(c.as_ptr()) })
}
unsafe extern "win64" fn _mkdir(name: *const u8) -> i32 {
    mkdir(&str8(name))
}
unsafe extern "win64" fn _wmkdir(name: *const u16) -> i32 {
    mkdir(&str16(name))
}
unsafe extern "win64" fn _rmdir(name: *const u8) -> i32 {
    rmdir(&str8(name))
}
unsafe extern "win64" fn _wrmdir(name: *const u16) -> i32 {
    rmdir(&str16(name))
}
fn chdir(name: &str) -> i32 {
    with_path(name, |c| unsafe { libc::chdir(c.as_ptr()) })
}
unsafe extern "win64" fn _chdir(name: *const u8) -> i32 {
    chdir(&str8(name))
}
unsafe extern "win64" fn _wchdir(name: *const u16) -> i32 {
    chdir(&str16(name))
}
/// __utimbuf64: Zugriffs- und Änderungszeit; NULL = jetzt
unsafe fn utime64(name: &str, t: *const i64) -> i32 {
    let now = libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_NOW };
    let ts = if t.is_null() { [now, now] } else { [0, 1].map(|i| libc::timespec { tv_sec: t.add(i).read_unaligned(), tv_nsec: 0 }) };
    with_path(name, |c| libc::utimensat(libc::AT_FDCWD, c.as_ptr(), ts.as_ptr(), 0))
}
unsafe extern "win64" fn _utime64(name: *const u8, t: *const i64) -> i32 {
    utime64(&str8(name), t)
}
unsafe extern "win64" fn _wutime64(name: *const u16, t: *const i64) -> i32 {
    utime64(&str16(name), t)
}
/// _locking: Bereich ab der Dateiposition sperren (LK_LOCK 1 und LK_RLCK 3 versuchen es zehnmal im
/// Abstand einer Sekunde, LK_NBLCK 2 und LK_NBRLCK 4 einmal, LK_UNLCK 0 gibt frei)
unsafe extern "win64" fn _locking(fd: i32, mode: i32, n: i32) -> i32 {
    if !(0..=4).contains(&mode) || n < 0 {
        set_errno(EINVAL);
        return -1;
    }
    let mut l: libc::flock = std::mem::zeroed();
    l.l_type = if mode == 0 { libc::F_UNLCK } else { libc::F_WRLCK } as _;
    l.l_whence = libc::SEEK_CUR as _;
    l.l_len = n as _;
    // Sperren je Dateibeschreibung (OFD), wie unter Windows auch innerhalb eines Prozesses. Auf
    // nur lesbar geöffneten Dateien kennt Linux nur die Lesesperre.
    if mode != 0 && libc::fcntl(fd, libc::F_GETFL) & libc::O_ACCMODE == libc::O_RDONLY {
        l.l_type = libc::F_RDLCK as _;
    }
    for i in 0..10 {
        if libc::fcntl(fd, libc::F_OFD_SETLK, &l) == 0 {
            return 0;
        }
        let e = super::fs::errno();
        if e != libc::EAGAIN && e != libc::EACCES {
            set_errno(e);
            return -1;
        }
        if mode % 2 == 0 {
            set_errno(libc::EACCES);
            return -1;
        }
        if i < 9 {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    set_errno(36); // EDEADLOCK der Windows-Laufzeit
    -1
}
unsafe extern "win64" fn _wunlink(name: *const u16) -> i32 {
    with_path(&str16(name), |c| libc::unlink(c.as_ptr()))
}
unsafe extern "win64" fn _wrename(from: *const u16, to: *const u16) -> i32 {
    stdio::rename_path(cpath(&str16(from)), cpath(&str16(to)))
}

/// Zeichenkette in den Puffer des Aufrufers oder (NULL) in einen neuen malloc-Block legen
unsafe fn give<T: Copy + Default>(v: Vec<T>, d: *mut T, size: usize) -> *mut T {
    let d = if d.is_null() {
        super::heap::malloc(v.len().max(size) * std::mem::size_of::<T>() + std::mem::size_of::<T>()) as *mut T
    } else if v.len() >= size {
        set_errno(libc::ERANGE);
        return std::ptr::null_mut();
    } else {
        d
    };
    if !d.is_null() {
        std::ptr::copy_nonoverlapping(v.as_ptr(), d, v.len());
        *d.add(v.len()) = T::default();
    }
    d
}
unsafe extern "win64" fn _getcwd(d: *mut u8, size: i32) -> *mut u8 {
    give(paths::current_dir_windows().into_bytes(), d, size.max(0) as usize)
}
unsafe extern "win64" fn _wgetcwd(d: *mut u16, size: i32) -> *mut u16 {
    give(paths::current_dir_windows().encode_utf16().collect(), d, size.max(0) as usize)
}
unsafe extern "win64" fn _fullpath(d: *mut u8, name: *const u8, size: usize) -> *mut u8 {
    give(super::sysinfo::full_path(&str8(name)).into_bytes(), d, size)
}
unsafe extern "win64" fn _wfullpath(d: *mut u16, name: *const u16, size: usize) -> *mut u16 {
    give(super::sysinfo::full_path(&str16(name)).encode_utf16().collect(), d, size)
}
extern "win64" fn _getdrive() -> i32 {
    paths::current_dir_windows().bytes().next().map_or(3, |c| (c.to_ascii_uppercase() - b'A') as i32 + 1)
}

/// Teile eines Pfads: Laufwerk („C:“), Verzeichnis mit Trenner, Name, Endung mit Punkt
fn split(p: &str) -> [&str; 4] {
    let (drive, rest) = if p.as_bytes().get(1) == Some(&b':') { p.split_at(2) } else { ("", p) };
    let (dir, file) = rest.split_at(rest.rfind(['\\', '/']).map_or(0, |i| i + 1));
    let (name, ext) = file.split_at(file.rfind('.').unwrap_or(file.len()));
    [drive, dir, name, ext]
}
unsafe fn splitpath_s<T: Copy + Default>(parts: [Vec<T>; 4], outs: [(*mut T, usize); 4]) -> i32 {
    for (v, (d, n)) in parts.into_iter().zip(outs) {
        if !d.is_null() && give(v, d, n).is_null() {
            for (d, n) in outs {
                if !d.is_null() && n > 0 {
                    *d = T::default();
                }
            }
            return libc::ERANGE;
        }
    }
    0
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn _splitpath_s(
    p: *const u8,
    drive: *mut u8,
    nd: usize,
    dir: *mut u8,
    ndir: usize,
    name: *mut u8,
    nn: usize,
    ext: *mut u8,
    ne: usize,
) -> i32 {
    splitpath_s(split(&str8(p)).map(|s| s.as_bytes().to_vec()), [(drive, nd), (dir, ndir), (name, nn), (ext, ne)])
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn _wsplitpath_s(
    p: *const u16,
    drive: *mut u16,
    nd: usize,
    dir: *mut u16,
    ndir: usize,
    name: *mut u16,
    nn: usize,
    ext: *mut u16,
    ne: usize,
) -> i32 {
    splitpath_s(split(&str16(p)).map(|s| s.encode_utf16().collect()), [(drive, nd), (dir, ndir), (name, nn), (ext, ne)])
}
// Ohne Längen: Puffer haben laut Doku _MAX_DRIVE (3), _MAX_DIR, _MAX_FNAME und _MAX_EXT (je 256)
unsafe extern "win64" fn _splitpath(p: *const u8, drive: *mut u8, dir: *mut u8, name: *mut u8, ext: *mut u8) {
    _splitpath_s(p, drive, 3, dir, 256, name, 256, ext, 256);
}
unsafe extern "win64" fn _wsplitpath(p: *const u16, drive: *mut u16, dir: *mut u16, name: *mut u16, ext: *mut u16) {
    _wsplitpath_s(p, drive, 3, dir, 256, name, 256, ext, 256);
}
fn join(drive: &str, dir: &str, name: &str, ext: &str) -> String {
    let mut s = String::new();
    if let Some(c) = drive.chars().next() {
        s.push(c);
        s.push(':');
    }
    s += dir;
    if !dir.is_empty() && !dir.ends_with(['\\', '/']) {
        s.push('\\');
    }
    s += name;
    if !ext.is_empty() && !ext.starts_with('.') {
        s.push('.');
    }
    s + ext
}
unsafe extern "win64" fn _makepath_s(d: *mut u8, size: usize, drive: *const u8, dir: *const u8, name: *const u8, ext: *const u8) -> i32 {
    let v = join(&str8(drive), &str8(dir), &str8(name), &str8(ext)).into_bytes();
    if d.is_null() || give(v, d, size).is_null() {
        libc::ERANGE
    } else {
        0
    }
}
unsafe extern "win64" fn _wmakepath_s(
    d: *mut u16,
    size: usize,
    drive: *const u16,
    dir: *const u16,
    name: *const u16,
    ext: *const u16,
) -> i32 {
    let v = join(&str16(drive), &str16(dir), &str16(name), &str16(ext)).encode_utf16().collect();
    if d.is_null() || give(v, d, size).is_null() {
        libc::ERANGE
    } else {
        0
    }
}

// ---- FILE* --------------------------------------------------------------------------------------

unsafe fn open_s(out: *mut usize, f: usize) -> i32 {
    if out.is_null() {
        return EINVAL;
    }
    crate::wow::put_ptr(out as *mut u8, f);
    if f == 0 {
        super::msvcrt::errno_pub()
    } else {
        0
    }
}
unsafe extern "win64" fn fopen_s(out: *mut usize, name: *const u8, mode: *const u8) -> i32 {
    open_s(out, stdio::open(&str8(name), &str8(mode)))
}
unsafe extern "win64" fn _wfopen_s(out: *mut usize, name: *const u16, mode: *const u16) -> i32 {
    open_s(out, stdio::open(&str16(name), &str16(mode)))
}
unsafe extern "win64" fn _fsopen(name: *const u8, mode: *const u8, _share: i32) -> usize {
    stdio::open(&str8(name), &str8(mode))
}
unsafe extern "win64" fn _wfsopen(name: *const u16, mode: *const u16, _share: i32) -> usize {
    stdio::open(&str16(name), &str16(mode))
}
unsafe extern "win64" fn _fdopen(fd: i32, mode: *const u8) -> usize {
    stdio::open_fd(fd, &str8(mode))
}
unsafe extern "win64" fn _wfdopen(fd: i32, mode: *const u16) -> usize {
    stdio::open_fd(fd, &str16(mode))
}
unsafe extern "win64" fn freopen(name: *const u8, mode: *const u8, f: usize) -> usize {
    stdio::reopen(&str8(name), &str8(mode), f)
}
unsafe extern "win64" fn _wfreopen(name: *const u16, mode: *const u16, f: usize) -> usize {
    stdio::reopen(&str16(name), &str16(mode), f)
}
unsafe extern "win64" fn freopen_s(out: *mut usize, name: *const u8, mode: *const u8, f: usize) -> i32 {
    open_s(out, stdio::reopen(&str8(name), &str8(mode), f))
}
unsafe extern "win64" fn _wfreopen_s(out: *mut usize, name: *const u16, mode: *const u16, f: usize) -> i32 {
    open_s(out, stdio::reopen(&str16(name), &str16(mode), f))
}
unsafe extern "win64" fn fgetpos(f: usize, pos: *mut i64) -> i32 {
    match stdio::tell(f) {
        p if p >= 0 => {
            pos.write_unaligned(p);
            0
        }
        _ => {
            set_errno(EINVAL);
            -1
        }
    }
}
unsafe extern "win64" fn fsetpos(f: usize, pos: *const i64) -> i32 {
    stdio::seek(f, pos.read_unaligned(), libc::SEEK_SET)
}
/// Zeiger auf Puffer, Position und Rest im FILE. Unsere Puffer liegen nicht im FILE; die Zellen
/// dort sind 0 („Puffer leer“), dann nimmt die C++-Bibliothek den Weg über fgetc/fputc.
unsafe extern "win64" fn _get_stream_buffer_pointers(f: usize, base: *mut usize, ptr: *mut usize, cnt: *mut usize) -> i32 {
    if f == 0 {
        set_errno(EINVAL);
        return EINVAL;
    }
    let w = crate::wow::ptr_size();
    for (out, off) in [(ptr, 0), (cnt, w), (base, 2 * w)] {
        if !out.is_null() {
            crate::wow::put_ptr(out as *mut u8, f + off);
        }
    }
    0
}
unsafe extern "win64" fn _lock_file(f: usize) {
    stdio::lock(f, true)
}
unsafe extern "win64" fn _unlock_file(f: usize) {
    stdio::lock(f, false)
}
unsafe extern "win64" fn fputws(s: *const u16, f: usize) -> i32 {
    if stdio::write(f, str16(s).as_bytes()) {
        0
    } else {
        -1
    }
}
unsafe extern "win64" fn fputwc(c: u16, f: usize) -> u16 {
    use std::cell::Cell;
    thread_local! { static HIGH: Cell<u16> = const { Cell::new(0) }; }
    // Ersatzpaare kommen als zwei Aufrufe
    if (0xD800..0xDC00).contains(&c) {
        HIGH.set(c);
        return c;
    }
    let pair = [HIGH.take(), c];
    let w = if (0xDC00..0xE000).contains(&c) { &pair[..] } else { &pair[1..] };
    if stdio::write(f, String::from_utf16_lossy(w).as_bytes()) {
        c
    } else {
        0xFFFF
    }
}
unsafe extern "win64" fn fgetwc(f: usize) -> u16 {
    let c = stdio::read_char(f);
    if c < 0 {
        return 0xFFFF;
    }
    let mut b = vec![c as u8];
    let more = match c {
        0xC2..=0xDF => 1,
        0xE0..=0xEF => 2,
        _ => 0,
    };
    for _ in 0..more {
        match stdio::read_char(f) {
            x if x < 0 => break,
            x => b.push(x as u8),
        }
    }
    String::from_utf8_lossy(&b).encode_utf16().next().unwrap_or(0xFFFD)
}
unsafe extern "win64" fn fgetws(d: *mut u16, n: i32, f: usize) -> *mut u16 {
    let mut i = 0;
    while i + 1 < n.max(1) as usize {
        let c = fgetwc(f);
        if c == 0xFFFF {
            break;
        }
        *d.add(i) = c;
        i += 1;
        if c == 10 {
            break;
        }
    }
    if i == 0 {
        return std::ptr::null_mut();
    }
    *d.add(i) = 0;
    d
}
extern "win64" fn _setmaxstdio(n: i32) -> i32 {
    n
}
extern "win64" fn _getmaxstdio() -> i32 {
    512
}
unsafe extern "win64" fn _flushall() -> i32 {
    stdio::flush_all();
    0
}
/// `remove` mit Unicode-Namen
unsafe extern "win64" fn _wremove(name: *const u16) -> i32 {
    _wunlink(name)
}

// ---- _popen, Tastatur --------------------------------------------------------------------------

/// Offene _popen-Ströme: FILE* → Prozess-Handle
static POPEN: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

fn popen(cmd: &str, mode: &str) -> usize {
    use super::handles::{self, Object};
    let read = mode.starts_with('r');
    if !read && !mode.starts_with('w') {
        set_errno(EINVAL);
        return 0;
    }
    let mut fds = [0i32; 2];
    // SAFETY: neue Pipe, eigene Deskriptoren; STARTUPINFO (x64-Aufbau, wie create_process es
    // liest) liegt auf dem Stapel
    unsafe {
        if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            set_errno(libc::EMFILE);
            return 0;
        }
        let (mine, theirs) = if read { (fds[0], fds[1]) } else { (fds[1], fds[0]) };
        let child = handles::insert(Object::Fd { fd: theirs, owned: true });
        let mut si = [0usize; 13];
        (si.as_mut_ptr() as *mut u8).add(60).cast::<u32>().write_unaligned(0x100); // STARTF_USESTDHANDLES
        si[10] = if read { handles::std_handle(0) } else { child };
        si[11] = if read { child } else { handles::std_handle(1) };
        si[12] = handles::std_handle(2);
        let mut pi = [0usize; 3];
        let ok = super::process::create_process(
            None,
            Some(super::process::shell_command(cmd)),
            0,
            std::ptr::null(),
            None,
            si.as_ptr() as *const u8,
            pi.as_mut_ptr(),
            false,
        );
        handles::close(child);
        if ok == 0 {
            libc::close(mine);
            set_errno(libc::ENOENT);
            return 0;
        }
        handles::close(pi[1]);
        let f = super::stdio::open_fd(mine, mode);
        POPEN.lock().unwrap().push((f, pi[0]));
        f
    }
}
unsafe extern "win64" fn _popen(cmd: *const u8, mode: *const u8) -> usize {
    popen(&super::fs::str_a(cmd).unwrap_or_default(), &super::fs::str_a(mode).unwrap_or_default())
}
unsafe extern "win64" fn _wpopen(cmd: *const u16, mode: *const u16) -> usize {
    popen(&super::fs::str_w(cmd).unwrap_or_default(), &super::fs::str_w(mode).unwrap_or_default())
}
/// Schließt den Strom, wartet auf das Programm und liefert dessen Exitcode
unsafe extern "win64" fn _pclose(f: usize) -> i32 {
    let mut p = POPEN.lock().unwrap();
    let Some(i) = p.iter().position(|e| e.0 == f) else {
        set_errno(EINVAL);
        return -1;
    };
    let h = p.remove(i).1;
    drop(p);
    super::stdio::fclose(f);
    super::sync::wait(&[h], false, u32::MAX);
    let code = super::sync::process_state(h).map_or(-1, |s| s.2 as i32);
    super::handles::close(h);
    code
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        _popen,
        _wpopen,
        _pclose,
        _open,
        _wopen,
        _sopen,
        _wsopen,
        _sopen_s,
        _wsopen_s,
        _close,
        _read,
        _write,
        _lseeki64,
        _lseek,
        _telli64,
        _filelengthi64,
        _chsize_s,
        _chsize,
        _commit,
        _dup,
        _dup2,
        _setmode,
        _open_osfhandle,
        _pipe,
        _stat64,
        _stat64i32,
        _stat32,
        _wstat64,
        _wstat64i32,
        _wstat32,
        _fstat64,
        _fstat64i32,
        _fstat32,
        _access,
        _waccess,
        _access_s,
        _waccess_s,
        _chmod,
        _wchmod,
        _umask,
        _mkdir,
        _wmkdir,
        _rmdir,
        _wrmdir,
        _chdir,
        _wchdir,
        _utime64,
        _locking,
        _wutime64,
        _wunlink,
        _wremove,
        _wrename,
        _getcwd,
        _wgetcwd,
        _fullpath,
        _wfullpath,
        _getdrive,
        _splitpath_s,
        _wsplitpath_s,
        _splitpath,
        _wsplitpath,
        _makepath_s,
        _wmakepath_s,
        fopen_s,
        _wfopen_s,
        _fsopen,
        _wfsopen,
        _fdopen,
        _wfdopen,
        freopen,
        _wfreopen,
        freopen_s,
        _wfreopen_s,
        fgetpos,
        fsetpos,
        _get_stream_buffer_pointers,
        _lock_file,
        _unlock_file,
        fputws,
        fputwc,
        fgetwc,
        fgetws,
        _setmaxstdio,
        _getmaxstdio,
        _flushall,
    ];
    v.push(("putwc", fputwc as *const () as usize));
    v.push(("getwc", fgetwc as *const () as usize));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_parts() {
        assert_eq!(split(r"C:\a.b\c.tar.gz"), ["C:", r"\a.b\", "c.tar", ".gz"]);
        assert_eq!(split("name"), ["", "", "name", ""]);
        assert_eq!(join("C", r"\x", "n", "txt"), r"C:\x\n.txt");
    }

    #[test]
    fn stat_layouts() {
        let s = Stat { dev: 2, mode: 0x81B6, nlink: 1, size: 5, times: [1, 2, 3] };
        let mut b = [0u8; 56];
        // SAFETY: Puffer ist so groß wie die größte Variante
        unsafe {
            assert_eq!(s.store(b.as_mut_ptr(), false, true), 0);
            assert_eq!((b[20], b[24], b[32], b[40]), (5, 1, 2, 3));
            assert_eq!(s.store(b.as_mut_ptr(), true, true), 0);
            assert_eq!((b[24], b[32], b[40], b[48]), (5, 1, 2, 3));
        }
    }
}
