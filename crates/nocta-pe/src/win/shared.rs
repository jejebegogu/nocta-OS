//! Synchronisationsobjekte, die mehreren Prozessen gehören (D-074).
//!
//! Quellen: Microsoft-Dokumentation „Interprocess Synchronization“, „Object Names“, „Kernel object
//! namespaces“; Linux futex(2), futex_waitv (Documentation/userspace-api/futex2.rst), fcntl(2)
//! (Open file description locks), memfd_create(2).
//!
//! Der Zustand liegt in einer gemeinsam eingeblendeten Speicherseite und passt in ein 64-Bit-Wort,
//! das nur mit Vergleichen-und-Tauschen geändert wird. Es gibt also keine Sperre, die ein
//! abgestürzter Prozess behalten könnte. Ein Zähler daneben ist zugleich der Futex, auf den die
//! anderen Prozesse warten: Ein Thread je Prozess beobachtet alle gemeinsamen Objekte und weckt die
//! Wartenden der eigenen Tabelle (`sync`).
//!
//! Namenlose Objekte sind ein memfd, das vererbt oder verschickt wird. Benannte liegen als Datei im
//! Laufzeitordner des Benutzers. Wer ein Handle hält, hält eine Lesesperre auf seiner geöffneten
//! Datei; der Kern löst sie mit dem letzten Handle, auch nach einem Absturz. Eine Datei ohne Sperre
//! ist ein Rest und wird neu belegt.

use super::sync;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Error, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

const MAGIC: u32 = 0x4E53_5931;
const SIZE: usize = 4096;

#[repr(C)]
struct State {
    magic: AtomicU32,
    kind: AtomicU32,
    /// Unveränderlich: Handbetrieb (Event) bzw. Höchstwert (Semaphore)
    param: AtomicU32,
    /// Futex: zählt jede Änderung, die einen Wartenden angeht
    changes: AtomicU32,
    word: AtomicU64,
}

/// Eingeblendete Seite
struct Page(*const State);
// SAFETY: Alle Felder sind atomar; die Seite bleibt bis zum Drop eingeblendet.
unsafe impl Send for Page {}
unsafe impl Sync for Page {}
impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: selbst eingeblendet, niemand hält mehr einen Verweis
        unsafe { libc::munmap(self.0 as *mut _, SIZE) };
    }
}
impl std::ops::Deref for Page {
    type Target = State;
    fn deref(&self) -> &State {
        // SAFETY: gültig bis zum Drop, siehe `map`
        unsafe { &*self.0 }
    }
}

pub(super) struct Shared {
    page: Arc<Page>,
    fd: Fd,
    pub kind: u32,
    pub param: u32,
}
impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Shared({}, {:x})", self.kind, self.load())
    }
}

/// Woran die Seite hängt
enum Fd {
    Plain(OwnedFd),
    Named(Name),
}

/// Art, unveränderliche Angabe und Anfangszustand eines Objekts
pub(super) struct Init {
    pub kind: u32,
    pub param: u32,
    pub word: u64,
}

fn map(fd: &OwnedFd) -> Result<Page> {
    // Auch eine Abbildung hält die geöffnete Datei und damit die Sperre auf dem Namen. Der Beobachter
    // gibt sie erst verzögert frei, deshalb über eine eigene Öffnung abbilden. Eingesperrte Prozesse
    // dürfen das nicht, sie nehmen den vorhandenen Deskriptor.
    let own = File::options().read(true).write(true).open(format!("/proc/self/fd/{}", fd.as_raw_fd())).map(OwnedFd::from);
    let fd = own.as_ref().unwrap_or(fd);
    // SAFETY: neue Abbildung; die Länge ist vorher geprüft, damit kein Zugriff hinter das Dateiende geht
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(fd.as_raw_fd(), &mut st) != 0 {
            return Err(Error::last_os_error());
        }
        if st.st_size < SIZE as i64 {
            return Err(Error::from_raw_os_error(libc::EINVAL));
        }
        match libc::mmap(std::ptr::null_mut(), SIZE, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0) {
            libc::MAP_FAILED => Err(Error::last_os_error()),
            p => Ok(Page(p as *const State)),
        }
    }
}

impl State {
    fn fill(&self, i: &Init) {
        self.kind.store(i.kind, SeqCst);
        self.param.store(i.param, SeqCst);
        self.word.store(i.word, SeqCst);
        self.magic.store(MAGIC, SeqCst);
    }
}

impl Shared {
    fn new(fd: Fd, init: Option<&Init>) -> Result<Shared> {
        let page = map(match &fd {
            Fd::Plain(f) => f,
            Fd::Named(n) => n.fd(),
        })?;
        if let Some(i) = init {
            page.fill(i);
        }
        if page.magic.load(SeqCst) != MAGIC {
            return Err(Error::from_raw_os_error(libc::EINVAL));
        }
        let (kind, param) = (page.kind.load(SeqCst), page.param.load(SeqCst));
        let page = Arc::new(page);
        watch(&page);
        Ok(Shared { page, fd, kind, param })
    }

    /// Namenloses Objekt, das sich an andere Prozesse weitergeben lässt
    pub fn anonymous(init: &Init) -> Result<Shared> {
        // SAFETY: neuer Deskriptor, der danach uns gehört. Versiegelt: Kein Empfänger kann die Seite
        // kürzen und damit die anderen Prozesse zum Absturz bringen.
        let fd = unsafe {
            let fd = libc::memfd_create(c"nocta-sync".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING);
            if fd < 0 {
                return Err(Error::last_os_error());
            }
            let fd = OwnedFd::from_raw_fd(fd);
            if libc::ftruncate(fd.as_raw_fd(), SIZE as i64) != 0
                || libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL) != 0
            {
                return Err(Error::last_os_error());
            }
            fd
        };
        Shared::new(Fd::Plain(fd), Some(init))
    }

    /// Von einem anderen Prozess bekommen
    pub fn received(fd: OwnedFd) -> Result<Shared> {
        Shared::new(Fd::Plain(fd), None)
    }

    pub fn fd(&self) -> &OwnedFd {
        match &self.fd {
            Fd::Plain(f) => f,
            Fd::Named(n) => n.fd(),
        }
    }
    pub fn load(&self) -> u64 {
        self.page.word.load(SeqCst)
    }
    /// Zustand ändern, falls er noch `old` ist; `wake`: Wartende müssen neu prüfen
    pub fn swap(&self, old: u64, new: u64, wake: bool) -> bool {
        if self.page.word.compare_exchange(old, new, SeqCst, SeqCst).is_err() {
            return false;
        }
        if wake {
            wake_all(&self.page.changes);
        }
        true
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unwatch(&self.page);
    }
}

// ---- Namen -------------------------------------------------------------------------------------

/// Geöffnete Datei hinter einem Namen; der Name gilt, solange irgendwer sie offen hält
pub(super) struct Name {
    fd: Option<OwnedFd>,
    path: PathBuf,
}
impl Name {
    pub fn fd(&self) -> &OwnedFd {
        self.fd.as_ref().unwrap()
    }
}
impl Drop for Name {
    fn drop(&mut self) {
        self.fd = None; // löst unsere Sperre, falls kein anderer Prozess denselben Deskriptor hat
        let _ = locked(|| {
            if !in_use(&open_file(&self.path, false)?) {
                std::fs::remove_file(&self.path)?;
            }
            Ok(())
        });
    }
}

fn dir() -> PathBuf {
    super::user32::runtime_dir().join("names")
}

/// Suchen, Anlegen und Aufräumen benannter Objekte nacheinander
fn locked<R>(f: impl FnOnce() -> Result<R>) -> Result<R> {
    let d = dir();
    std::fs::create_dir_all(&d)?;
    let l = File::options().create(true).truncate(false).write(true).open(d.join("lock"))?;
    l.lock()?;
    static SWEEP: std::sync::Once = std::sync::Once::new();
    SWEEP.call_once(|| sweep(&d));
    f()
}

/// Dateien beendeter Prozesse wegräumen; einmal je Prozess, solange die Sperre gehalten wird
fn sweep(d: &Path) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_name() != "lock") {
        if open_file(&e.path(), false).is_ok_and(|f| !in_use(&f)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn open_file(p: &Path, create: bool) -> Result<OwnedFd> {
    Ok(File::options().read(true).write(true).create(create).truncate(false).mode(0o600).open(p)?.into())
}

fn first_byte(kind: i32) -> libc::flock {
    // SAFETY: flock aus Nullen ist gültig
    let mut l: libc::flock = unsafe { std::mem::zeroed() };
    (l.l_type, l.l_whence, l.l_len) = (kind as i16, libc::SEEK_SET as i16, 1);
    l
}

/// Hält ein anderes Handle (auch eines anderen Prozesses) dieses Objekt?
fn in_use(fd: &OwnedFd) -> bool {
    let mut l = first_byte(libc::F_WRLCK as i32);
    // SAFETY: flock auf dem Stapel
    let r = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_OFD_GETLK, &mut l) };
    r == 0 && l.l_type != libc::F_UNLCK as i16
}

/// Datei zu einem Namen öffnen oder anlegen und mit `init` füllen. Zweiter Wert: Es gab sie schon.
/// `Ok(None)`: Es gibt keine, und angelegt werden sollte keine.
pub(super) fn name(name: &str, init: Option<&dyn Fn(&OwnedFd) -> Result<()>>) -> Result<Option<(Name, bool)>> {
    use sha1::Digest;
    let sum: String = sha1::Sha1::digest(name.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let path = dir().join(sum);
    locked(|| {
        if init.is_none() && !path.exists() {
            return Ok(None);
        }
        let fd = open_file(&path, true)?;
        let existed = in_use(&fd);
        if !existed {
            let Some(init) = init else {
                std::fs::remove_file(&path)?;
                return Ok(None);
            };
            // Reste eines früheren Besitzers verschwinden
            // SAFETY: Größe einer eigenen Datei
            if unsafe { libc::ftruncate(fd.as_raw_fd(), 0) } != 0 {
                return Err(Error::last_os_error());
            }
            init(&fd)?;
        }
        // SAFETY: flock auf dem Stapel
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_OFD_SETLK, &first_byte(libc::F_RDLCK as i32)) } != 0 {
            return Err(Error::last_os_error());
        }
        Ok(Some((Name { fd: Some(fd), path: path.clone() }, existed)))
    })
}

/// Benanntes Synchronisationsobjekt öffnen oder mit `init` anlegen (Rückgabe wie bei `name`)
pub(super) fn named(object: &str, init: Option<&Init>) -> Result<Option<(Shared, bool)>> {
    let fill = init.map(|i| {
        move |fd: &OwnedFd| {
            // SAFETY: Größe einer eigenen Datei
            if unsafe { libc::ftruncate(fd.as_raw_fd(), SIZE as i64) } != 0 {
                return Err(Error::last_os_error());
            }
            map(fd)?.fill(i);
            Ok(())
        }
    });
    let found = name(&format!("sync:{object}"), fill.as_ref().map(|f| f as &dyn Fn(&OwnedFd) -> Result<()>))?;
    found.map(|(n, existed)| Ok((Shared::new(Fd::Named(n), None)?, existed))).transpose()
}

// ---- Beobachter ----------------------------------------------------------------------------------

#[repr(C)]
struct Waiter {
    value: u64,
    address: u64,
    flags: u32,
    reserved: u32,
}
const FUTEX_32: u32 = 2;
/// Mehr Adressen nimmt futex_waitv nicht
const MOST: usize = 128;

static WATCHED: Mutex<Vec<Arc<Page>>> = Mutex::new(Vec::new());
/// Zählt Änderungen an WATCHED
static LIST: AtomicU32 = AtomicU32::new(0);

fn wake_all(word: &AtomicU32) {
    word.fetch_add(1, SeqCst);
    // SAFETY: Adresse eines lebenden Futex; ohne FUTEX_PRIVATE_FLAG gilt er für alle Prozesse
    unsafe { libc::syscall(libc::SYS_futex, word.as_ptr(), libc::FUTEX_WAKE, i32::MAX) };
}

fn watch(p: &Arc<Page>) {
    static START: std::sync::Once = std::sync::Once::new();
    WATCHED.lock().unwrap().push(p.clone());
    wake_all(&LIST);
    START.call_once(|| {
        if let Err(e) = std::thread::Builder::new().name("nocta-sync".into()).stack_size(256 << 10).spawn(observe) {
            eprintln!("nocta-pe: Beobachter für gemeinsame Objekte nicht gestartet: {e}");
        }
    });
}

fn unwatch(p: &Arc<Page>) {
    WATCHED.lock().unwrap().retain(|x| !Arc::ptr_eq(x, p));
    wake_all(&LIST);
}

fn observe() {
    let mut seen: HashMap<usize, u32> = HashMap::new();
    loop {
        let list = LIST.load(SeqCst);
        let pages = WATCHED.lock().unwrap().clone();
        let now: HashMap<usize, u32> = pages.iter().map(|p| (p.0 as usize, p.changes.load(SeqCst))).collect();
        if now != seen {
            seen = now;
            sync::changed_elsewhere();
            continue;
        }
        // Sehr viele Objekte: in kurzen Abständen nachsehen
        let pause = || std::thread::sleep(std::time::Duration::from_millis(5));
        if pages.len() >= MOST {
            pause();
            continue;
        }
        let one = |w: &AtomicU32, v: u32| Waiter { value: v as u64, address: w.as_ptr() as u64, flags: FUTEX_32, reserved: 0 };
        let mut all = vec![one(&LIST, list)];
        all.extend(pages.iter().map(|p| one(&p.changes, seen[&(p.0 as usize)])));
        // SAFETY: Die Adressen gehören LIST und den festgehaltenen Seiten; keine Zeitgrenze
        let r = unsafe { libc::syscall(libc::SYS_futex_waitv, all.as_ptr(), all.len(), 0u32, 0usize, 0i32) };
        // Kern ohne futex_waitv (vor 5.16): ebenso
        if r < 0 && !matches!(Error::last_os_error().raw_os_error(), Some(libc::EAGAIN | libc::EINTR)) {
            pause();
        }
    }
}
