#![allow(non_snake_case)]
//! msvcrt-Ströme (`FILE*`): fopen-Familie mit Pufferung und Textmodus.
//!
//! Ein `FILE*` ist für das Programm nur ein Zeiger. Die Standardströme liegen im `__iob_func`-Array
//! (siehe msvcrt.rs), jeder `fopen` bekommt einen eigenen, genullten 48-Byte-Block, damit Programme,
//! die hineinschauen, gültigen Speicher sehen. Direkt dahinter liegt wie bei msvcrt (`_FILEX`) eine
//! CRITICAL_SECTION: mingw-w64s `_lock_file` sperrt Ströme außerhalb von `_iob` genau dort. Der eigentliche Zustand liegt in `STREAMS`.
//!
//! Textmodus wie msvcrt: Beim Schreiben wird `\n` zu `\r\n`, beim Lesen `\r\n` zu `\n`.
//! Ausnahme: Die Standardströme bleiben binär, weil sie auf einem Linux-Terminal oder in einer
//! Linux-Pipe landen (siehe COMPATIBILITY.md).
//! stdout/stderr sind ungepuffert (KI-PE-004), Datei-Ströme haben 4 KiB Puffer.

use super::paths;
use super::ExportTable;
use std::collections::HashMap;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::sync::Mutex;

const EOF: i32 = -1;
const BUF: usize = 4096;
const O_BINARY: i32 = 0x8000;
const FILEX_WORDS: usize = (48 + 40) / 8;

#[repr(C, align(16))]
struct FileX([usize; FILEX_WORDS]);

struct Stream {
    fd: i32,
    text: bool,
    /// Schreibpuffer (bereits übersetzt).
    w: Vec<u8>,
    /// Lesepuffer mit Rohbytes; `r[rpos..]` ist noch nicht gelesen.
    r: Vec<u8>,
    rpos: usize,
    ungot: Vec<u8>,
    eof: bool,
    err: bool,
    buffered: bool,
    owned: bool,
}

impl Stream {
    fn new(fd: i32, text: bool, buffered: bool, owned: bool) -> Self {
        Stream { fd, text, w: Vec::new(), r: Vec::new(), rpos: 0, ungot: Vec::new(), eof: false, err: false, buffered, owned }
    }

    fn flush_w(&mut self) -> bool {
        if self.w.is_empty() {
            return true;
        }
        let data = std::mem::take(&mut self.w);
        if super::msvcrt::write_all(self.fd, &data) {
            true
        } else {
            self.err = true;
            false
        }
    }

    /// Gelesene, aber nicht verbrauchte Bytes verwerfen und den Dateizeiger zurücksetzen.
    fn drop_r(&mut self) {
        let unread = (self.r.len() - self.rpos) as i64 + self.ungot.len() as i64;
        if unread > 0 {
            unsafe { libc::lseek(self.fd, -unread, libc::SEEK_CUR) };
        }
        self.r.clear();
        self.rpos = 0;
        self.ungot.clear();
    }

    fn write(&mut self, b: &[u8]) -> bool {
        if self.rpos < self.r.len() || !self.ungot.is_empty() {
            self.drop_r();
        }
        let data: std::borrow::Cow<[u8]> = if self.text && b.contains(&b'\n') {
            let mut v = Vec::with_capacity(b.len() + 8);
            for &c in b {
                if c == b'\n' {
                    v.push(b'\r');
                }
                v.push(c);
            }
            v.into()
        } else {
            b.into()
        };
        if !self.buffered {
            if !self.flush_w() {
                return false;
            }
            if !super::msvcrt::write_all(self.fd, &data) {
                self.err = true;
                return false;
            }
            return true;
        }
        self.w.extend_from_slice(&data);
        if self.w.len() >= BUF {
            return self.flush_w();
        }
        true
    }

    /// Füllt den Lesepuffer. `keep` Rohbytes am Ende bleiben erhalten (für `\r` am Pufferende).
    fn fill(&mut self) -> bool {
        if !self.flush_w() {
            return false;
        }
        let keep: Vec<u8> = self.r[self.rpos..].to_vec();
        self.r = keep;
        self.rpos = 0;
        let old = self.r.len();
        self.r.resize(old + BUF, 0);
        loop {
            let n = unsafe { libc::read(self.fd, self.r[old..].as_mut_ptr() as *mut _, BUF) };
            if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if n < 0 {
                self.r.truncate(old);
                self.err = true;
                return false;
            }
            self.r.truncate(old + n as usize);
            if n == 0 {
                self.eof = true;
                return false;
            }
            return true;
        }
    }

    fn getc(&mut self) -> i32 {
        if let Some(c) = self.ungot.pop() {
            return c as i32;
        }
        if self.rpos >= self.r.len() && !self.fill() {
            return EOF;
        }
        let c = self.r[self.rpos];
        self.rpos += 1;
        if self.text && c == b'\r' {
            if self.rpos >= self.r.len() {
                // nächstes Byte holen, `\r` dabei behalten
                self.rpos -= 1;
                let had_eof = !self.fill();
                self.rpos += 1;
                if had_eof {
                    self.eof = true;
                    return b'\r' as i32;
                }
            }
            if self.r.get(self.rpos) == Some(&b'\n') {
                self.rpos += 1;
                return b'\n' as i32;
            }
        }
        c as i32
    }

    fn tell(&mut self) -> i64 {
        let cur = unsafe { libc::lseek(self.fd, 0, libc::SEEK_CUR) };
        if cur < 0 {
            return -1;
        }
        cur + self.w.len() as i64 - (self.r.len() - self.rpos) as i64 - self.ungot.len() as i64
    }

    fn seek(&mut self, off: i64, whence: i32) -> i32 {
        if !self.flush_w() {
            return -1;
        }
        let target = if whence == libc::SEEK_CUR { off + self.tell() } else { off };
        let whence = if whence == libc::SEEK_CUR { libc::SEEK_SET } else { whence };
        self.r.clear();
        self.rpos = 0;
        self.ungot.clear();
        if unsafe { libc::lseek(self.fd, target, whence) } < 0 {
            set_errno_last();
            return -1;
        }
        self.eof = false;
        0
    }
}

static STREAMS: Mutex<Option<HashMap<usize, Stream>>> = Mutex::new(None);

fn with<R>(f: usize, op: impl FnOnce(&mut Stream) -> R) -> Option<R> {
    let mut g = STREAMS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    let s = match map.entry(f) {
        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
        // Standardströme bei erster Benutzung anlegen
        std::collections::hash_map::Entry::Vacant(e) => {
            let fd = super::msvcrt::std_fd(f)?;
            e.insert(Stream::new(fd, false, fd == 0, false))
        }
    };
    Some(op(s))
}

fn set_errno_last() {
    super::msvcrt::set_errno_pub(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO));
}

/// Schreibt in einen Strom (von fwrite/fputs/fprintf … in msvcrt.rs genutzt).
pub fn write(f: usize, b: &[u8]) -> bool {
    match with(f, |s| s.write(b)) {
        Some(ok) => ok,
        None => {
            super::msvcrt::set_errno_pub(libc::EBADF);
            false
        }
    }
}

/// Ein Zeichen lesen (für scanf).
pub fn read_char(f: usize) -> i32 {
    with(f, |s| s.getc()).unwrap_or(EOF)
}
/// Ein Zeichen zurückgeben (für scanf).
pub fn unread_char(f: usize, c: u8) {
    with(f, |s| {
        s.ungot.push(c);
        s.eof = false;
    });
}

/// Alle Puffer leeren (Programmende, `fflush(NULL)`).
pub fn flush_all() {
    if let Some(map) = STREAMS.lock().unwrap().as_mut() {
        for s in map.values_mut() {
            s.flush_w();
        }
    }
}

// ---- Öffnen und Schließen ---------------------------------------------------------------

/// Wertet den fopen-Modus aus: (open-Flags, Textmodus).
fn parse_mode(mode: &str) -> Option<(i32, bool)> {
    let mut chars = mode.chars();
    let mut flags = match chars.next()? {
        'r' => libc::O_RDONLY,
        'w' => libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC,
        'a' => libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND,
        _ => return None,
    };
    let mut text = unsafe { super::msvcrt::fmode() } & O_BINARY == 0;
    for c in chars {
        match c {
            '+' => flags = (flags & !(libc::O_RDONLY | libc::O_WRONLY)) | libc::O_RDWR,
            'b' => text = false,
            't' => text = true,
            'x' => flags |= libc::O_EXCL,
            ',' => break, // ",ccs=…" – Kodierung wird nicht ausgewertet
            'c' | 'n' | 'N' | 'S' | 'R' | 'T' | 'D' | ' ' => {}
            _ => return None,
        }
    }
    Some((flags, text))
}

pub(super) fn open(name: &str, mode: &str) -> usize {
    let Some((fd, text)) = open_file(name, mode) else { return 0 };
    new_stream(fd, text)
}

/// Öffnet die Datei: (Deskriptor, Textmodus); bei Fehlern errno
fn open_file(name: &str, mode: &str) -> Option<(i32, bool)> {
    let Some((flags, text)) = parse_mode(mode) else {
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return None;
    };
    let Ok(p) = paths::to_unix(name) else {
        super::msvcrt::set_errno_pub(libc::ENOENT);
        return None;
    };
    let Ok(c) = CString::new(p.as_os_str().as_bytes()) else {
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return None;
    };
    let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_CLOEXEC, 0o666) };
    if fd < 0 {
        set_errno_last();
        return None;
    }
    if unsafe { libc::isatty(fd) } == 0 {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd, &mut st) } == 0 && st.st_mode & libc::S_IFMT == libc::S_IFDIR {
            unsafe { libc::close(fd) };
            super::msvcrt::set_errno_pub(libc::EACCES); // msvcrt meldet Verzeichnisse als EACCES
            return None;
        }
    }
    Some((fd, text))
}

/// `_fdopen`: Strom auf einem vorhandenen Deskriptor
pub(super) fn open_fd(fd: i32, mode: &str) -> usize {
    let Some((_, text)) = parse_mode(mode) else {
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return 0;
    };
    // SAFETY: prüft nur, ob der Deskriptor offen ist
    if unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
        super::msvcrt::set_errno_pub(libc::EBADF);
        return 0;
    }
    new_stream(fd, text)
}

/// `freopen`: Der Strom behält FILE* und Deskriptornummer (so folgen auch Kindprozesse der
/// Umleitung von stdout). Klappt das Öffnen nicht, ist der Strom geschlossen.
pub(super) fn reopen(name: &str, mode: &str, f: usize) -> usize {
    let Some(fd) = with(f, |s| {
        s.flush_w();
        s.fd
    }) else {
        super::msvcrt::set_errno_pub(libc::EBADF);
        return 0;
    };
    let Some((new, text)) = open_file(name, mode) else { return 0 };
    // SAFETY: beide Deskriptoren sind offen
    unsafe {
        libc::dup2(new, fd);
        libc::close(new);
    }
    with(f, |s| *s = Stream::new(fd, text, true, s.owned));
    f
}

pub(super) fn tell(f: usize) -> i64 {
    with(f, |s| s.tell()).unwrap_or(-1)
}
pub(super) fn seek(f: usize, off: i64, whence: i32) -> i32 {
    with(f, |s| s.seek(off, whence)).unwrap_or(-1)
}
/// `_setmode` auf dem Deskriptor eines offenen Stroms
pub(super) fn set_text_mode(fd: i32, text: bool) {
    if let Some(m) = STREAMS.lock().unwrap().as_mut() {
        m.values_mut().filter(|s| s.fd == fd && s.owned).for_each(|s| s.text = text);
    }
}
/// `_lock_file`/`_unlock_file`: rekursive Sperre des Stroms. Die Standardströme haben keine
/// CRITICAL_SECTION hinter ihrem FILE und benutzen je eine eigene.
pub(super) unsafe fn lock(f: usize, on: bool) {
    static STD: std::sync::OnceLock<[usize; 3]> = std::sync::OnceLock::new();
    let m = match super::msvcrt::std_fd(f) {
        Some(i) => STD.get_or_init(|| std::array::from_fn(|_| super::kernel32::new_recursive_mutex() as usize))[i.clamp(0, 2) as usize],
        None if STREAMS.lock().unwrap().as_ref().is_some_and(|s| s.contains_key(&f)) => *(f as *const usize).add(6),
        None => return,
    } as *mut libc::pthread_mutex_t;
    if on {
        libc::pthread_mutex_lock(m);
    } else {
        libc::pthread_mutex_unlock(m);
    }
}

fn new_stream(fd: i32, text: bool) -> usize {
    // FILE (48 Bytes) + CRITICAL_SECTION (40 Bytes), erstes Feld der Sektion = rekursiver Mutex
    let block = Box::into_raw(Box::new(FileX([0; FILEX_WORDS]))) as usize;
    // SAFETY: frisch angelegter, ausreichend großer Block; Wort 6 = Beginn der CRITICAL_SECTION.
    unsafe { *(block as *mut usize).add(6) = super::kernel32::new_recursive_mutex() as usize };
    let mut g = STREAMS.lock().unwrap();
    g.get_or_insert_with(HashMap::new).insert(block, Stream::new(fd, text, true, true));
    block
}

unsafe extern "win64" fn fopen(name: *const u8, mode: *const u8) -> usize {
    if name.is_null() || mode.is_null() {
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return 0;
    }
    let n = String::from_utf8_lossy(super::cstr_bytes(name)).into_owned();
    let m = String::from_utf8_lossy(super::cstr_bytes(mode)).into_owned();
    open(&n, &m)
}

unsafe fn wstr(p: *const u16) -> String {
    String::from_utf16_lossy(std::slice::from_raw_parts(p, super::wstr_len(p)))
}

unsafe extern "win64" fn _wfopen(name: *const u16, mode: *const u16) -> usize {
    if name.is_null() || mode.is_null() {
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return 0;
    }
    open(&wstr(name), &wstr(mode))
}

pub(super) unsafe extern "win64" fn fclose(f: usize) -> i32 {
    let s = STREAMS.lock().unwrap().as_mut().and_then(|m| m.remove(&f));
    let Some(mut s) = s else {
        if super::msvcrt::std_fd(f).is_some() {
            return 0; // Standardströme bleiben offen
        }
        super::msvcrt::set_errno_pub(libc::EBADF);
        return EOF;
    };
    let ok = s.flush_w();
    if s.owned {
        let r = libc::close(s.fd);
        let m = *(f as *mut usize).add(6) as *mut libc::pthread_mutex_t;
        libc::pthread_mutex_destroy(m);
        drop(Box::from_raw(m));
        drop(Box::from_raw(f as *mut FileX));
        if r != 0 || !ok {
            return EOF;
        }
    }
    0
}

// ---- Lesen ------------------------------------------------------------------------------

unsafe extern "win64" fn fread(p: *mut u8, size: usize, n: usize, f: usize) -> usize {
    let Some(total) = size.checked_mul(n) else {
        return 0;
    };
    if total == 0 {
        return 0;
    }
    let out = std::slice::from_raw_parts_mut(p, total);
    let got = with(f, |s| {
        let mut i = 0;
        if !s.text && s.ungot.is_empty() {
            // Binär: direkt aus dem Puffer kopieren
            while i < total {
                if s.rpos >= s.r.len() && !s.fill() {
                    break;
                }
                let k = (s.r.len() - s.rpos).min(total - i);
                out[i..i + k].copy_from_slice(&s.r[s.rpos..s.rpos + k]);
                s.rpos += k;
                i += k;
            }
        } else {
            while i < total {
                let c = s.getc();
                if c == EOF {
                    break;
                }
                out[i] = c as u8;
                i += 1;
            }
        }
        i
    });
    got.unwrap_or(0) / size
}

unsafe extern "win64" fn fgetc(f: usize) -> i32 {
    with(f, |s| s.getc()).unwrap_or(EOF)
}
unsafe extern "win64" fn getchar() -> i32 {
    fgetc(super::msvcrt::std_file(0))
}

unsafe extern "win64" fn fgets(buf: *mut u8, n: i32, f: usize) -> *mut u8 {
    if n <= 0 || buf.is_null() {
        return std::ptr::null_mut();
    }
    let max = n as usize - 1;
    let read = with(f, |s| {
        let mut i = 0;
        while i < max {
            let c = s.getc();
            if c == EOF {
                break;
            }
            *buf.add(i) = c as u8;
            i += 1;
            if c == b'\n' as i32 {
                break;
            }
        }
        i
    });
    match read {
        Some(0) | None if max > 0 => std::ptr::null_mut(),
        Some(i) => {
            *buf.add(i) = 0;
            buf
        }
        None => std::ptr::null_mut(),
    }
}

unsafe extern "win64" fn ungetc(c: i32, f: usize) -> i32 {
    if c == EOF {
        return EOF;
    }
    with(f, |s| {
        s.ungot.push(c as u8);
        s.eof = false;
        c & 0xff
    })
    .unwrap_or(EOF)
}

// ---- Positionieren und Zustand ------------------------------------------------------------

unsafe extern "win64" fn fseek(f: usize, off: i32, whence: i32) -> i32 {
    _fseeki64(f, off as i64, whence)
}
unsafe extern "win64" fn _fseeki64(f: usize, off: i64, whence: i32) -> i32 {
    if !(0..=2).contains(&whence) {
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return -1;
    }
    with(f, |s| s.seek(off, whence)).unwrap_or(-1)
}
unsafe extern "win64" fn ftell(f: usize) -> i32 {
    let v = _ftelli64(f);
    if v > i32::MAX as i64 {
        super::msvcrt::set_errno_pub(libc::EINVAL);
        return -1;
    }
    v as i32
}
unsafe extern "win64" fn _ftelli64(f: usize) -> i64 {
    with(f, |s| s.tell()).unwrap_or(-1)
}
unsafe extern "win64" fn rewind(f: usize) {
    with(f, |s| {
        s.seek(0, libc::SEEK_SET);
        s.err = false;
    });
}
unsafe extern "win64" fn feof(f: usize) -> i32 {
    with(f, |s| (s.eof && s.ungot.is_empty() && s.rpos >= s.r.len()) as i32).unwrap_or(0)
}
unsafe extern "win64" fn ferror(f: usize) -> i32 {
    with(f, |s| s.err as i32).unwrap_or(0)
}
unsafe extern "win64" fn clearerr(f: usize) {
    with(f, |s| {
        s.err = false;
        s.eof = false;
    });
}
unsafe extern "win64" fn fflush(f: usize) -> i32 {
    if f == 0 {
        flush_all();
        return 0;
    }
    with(f, |s| if s.flush_w() { 0 } else { EOF }).unwrap_or(EOF)
}
unsafe extern "win64" fn setvbuf(f: usize, _buf: *mut u8, mode: i32, _size: usize) -> i32 {
    // _IOFBF=0, _IOLBF=0x40, _IONBF=4 (msvcrt-Werte); eigener Puffer wird nicht benutzt
    with(f, |s| {
        s.flush_w();
        s.buffered = mode != 4;
        0
    })
    .unwrap_or(-1)
}
unsafe extern "win64" fn setbuf(f: usize, buf: *mut u8) {
    setvbuf(f, buf, if buf.is_null() { 4 } else { 0 }, 512);
}
unsafe extern "win64" fn _fileno(f: usize) -> i32 {
    with(f, |s| s.fd).unwrap_or(-1)
}

// ---- Dateien per Name -------------------------------------------------------------------

fn path_c(name: *const u8) -> Option<CString> {
    if name.is_null() {
        return None;
    }
    let n = String::from_utf8_lossy(unsafe { super::cstr_bytes(name) }).into_owned();
    let p = paths::to_unix(&n).ok()?;
    CString::new(p.as_os_str().as_bytes()).ok()
}

unsafe extern "win64" fn remove(name: *const u8) -> i32 {
    let Some(c) = path_c(name) else {
        super::msvcrt::set_errno_pub(libc::ENOENT);
        return -1;
    };
    if libc::unlink(c.as_ptr()) != 0 {
        set_errno_last();
        return -1;
    }
    0
}
unsafe extern "win64" fn rename(from: *const u8, to: *const u8) -> i32 {
    let (Some(a), Some(b)) = (path_c(from), path_c(to)) else {
        super::msvcrt::set_errno_pub(libc::ENOENT);
        return -1;
    };
    rename_path(Some(a), Some(b))
}
pub(super) unsafe fn rename_path(from: Option<CString>, to: Option<CString>) -> i32 {
    let (Some(a), Some(b)) = (from, to) else {
        super::msvcrt::set_errno_pub(libc::ENOENT);
        return -1;
    };
    // msvcrt-rename überschreibt nie (EACCES, wie unter Windows)
    if libc::access(b.as_ptr(), libc::F_OK) == 0 {
        super::msvcrt::set_errno_pub(libc::EACCES);
        return -1;
    }
    if libc::rename(a.as_ptr(), b.as_ptr()) != 0 {
        set_errno_last();
        return -1;
    }
    0
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        fopen, _wfopen, fclose, fread, fgetc, getchar, fgets, ungetc, fseek, _fseeki64, ftell, _ftelli64, rewind, feof, ferror, clearerr,
        fflush, setvbuf, setbuf, _fileno, remove, rename,
    ];
    v.push(("getc", fgetc as *const () as usize));
    for (n, f) in [
        ("_fgetc_nolock", "fgetc"),
        ("_getc_nolock", "fgetc"),
        ("_fread_nolock", "fread"),
        ("_fclose_nolock", "fclose"),
        ("_fflush_nolock", "fflush"),
        ("_ungetc_nolock", "ungetc"),
        ("_ftelli64_nolock", "_ftelli64"),
        ("_fseeki64_nolock", "_fseeki64"),
    ] {
        let a = v.iter().find(|e| e.0 == f).unwrap().1;
        v.push((n, a));
    }
    v.push(("_unlink", remove as *const () as usize));
    v.push(("fileno", _fileno as *const () as usize));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        assert_eq!(parse_mode("rb"), Some((libc::O_RDONLY, false)));
        assert_eq!(parse_mode("w+t"), Some((libc::O_RDWR | libc::O_CREAT | libc::O_TRUNC, true)));
        assert_eq!(parse_mode("ab,ccs=UTF-8"), Some((libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND, false)));
        assert_eq!(parse_mode("q"), None);
    }

    #[test]
    fn text_roundtrip_with_tell() {
        let dir = std::env::temp_dir().join(format!("nocta-stdio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.txt");
        let c = CString::new(p.as_os_str().as_bytes()).unwrap();
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_TRUNC, 0o600) };
        let mut s = Stream::new(fd, true, true, true);
        assert!(s.write(b"a\nb\n"));
        assert_eq!(s.tell(), 6);
        s.seek(0, libc::SEEK_SET);
        assert_eq!(std::fs::read(&p).unwrap(), b"a\r\nb\r\n");
        let got: Vec<i32> = (0..5).map(|_| s.getc()).collect();
        assert_eq!(got, vec![b'a' as i32, b'\n' as i32, b'b' as i32, b'\n' as i32, EOF]);
        s.seek(0, libc::SEEK_SET);
        s.getc();
        s.getc();
        assert_eq!(s.tell(), 3);
        unsafe { libc::close(fd) };
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
