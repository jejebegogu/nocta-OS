//! Fensternachrichten zwischen Prozessen (KI-PE-018).
//!
//! Jeder nocta-pe-Prozess mit Fenstern belegt einen von 4096 Plätzen im Laufzeitordner des
//! Benutzers (`$XDG_RUNTIME_DIR/nocta-pe` bzw. `/tmp/nocta-pe-<uid>`, Modus 0700): Sperrdatei
//! `slot-<n>.lock` (flock, fällt mit dem Prozess) und Socket `win-<n>.sock`. Der Platz steckt im
//! HWND (`0x0100_0000 + n · 0x10000 + lokal`), sodass jeder Prozess aus einem fremden HWND den
//! Besitzer kennt – HWNDs sind damit wie unter Windows systemweit eindeutig.
//!
//! Über den Socket gehen PostMessage, SendMessage(Timeout) (der Absender wartet, der Besitzer
//! führt die Nachricht im Thread des Fensters aus), Abfragen für IsWindow/
//! GetWindowThreadProcessId und FindWindow über alle Prozesse. Zeiger in wParam/lParam lassen
//! sich nicht übertragen; wie Windows wird WM_COPYDATA umkopiert, andere Nachrichten gehen als
//! reine Zahlen.
//!
//! Auch zeichnen darf unter Windows jeder in jedes Fenster; Browser tun das, wenn die Grafikkarte
//! fehlt: Der Anzeigeprozess kopiert fertige Bilder in das Fenster des Hauptprozesses. GetDC auf
//! ein fremdes Fenster liefert deshalb ein leeres Blatt in dessen Größe; ReleaseDC schickt die
//! bemalten Pixel zum Besitzer, der sie einträgt und anzeigt. Lesen lässt sich der Inhalt eines
//! fremden Fensters nicht (KI-PE-018).

use super::*;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub(super) const HWND_BASE: usize = 0x0100_0000;
const SLOTS: usize = 4096;
const WM_COPYDATA: u32 = 0x004A;

/// Laufzeitordner des Benutzers, nur für ihn lesbar
pub(in crate::win) fn dir() -> PathBuf {
    let base = match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) => PathBuf::from(d).join("nocta-pe"),
        // SAFETY: getuid hat keine Vorbedingungen
        None => PathBuf::from(format!("/tmp/nocta-pe-{}", unsafe { libc::getuid() })),
    };
    let _ = std::fs::create_dir_all(&base);
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700));
    base
}

static SLOT: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();

/// Eigener Platz (belegt ihn beim ersten Aufruf und startet den Empfänger); None = ohne IPC
pub(super) fn my_slot() -> Option<usize> {
    *SLOT.get_or_init(claim)
}

fn claim() -> Option<usize> {
    let d = dir();
    let start = std::process::id() as usize % SLOTS;
    for k in 0..SLOTS {
        let n = (start + k) % SLOTS;
        let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(d.join(format!("slot-{n}.lock"))) else {
            return None;
        };
        use std::os::unix::io::IntoRawFd;
        let fd = f.into_raw_fd();
        // SAFETY: eigener Deskriptor; bleibt offen, solange der Prozess lebt (hält die Sperre)
        if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            let sock = d.join(format!("win-{n}.sock"));
            let _ = std::fs::remove_file(&sock);
            let Ok(l) = UnixListener::bind(&sock) else { return None };
            std::thread::spawn(move || serve(l));
            return Some(n);
        }
        // SAFETY: wie oben
        unsafe { libc::close(fd) };
    }
    None
}

/// Erstes HWND dieses Prozesses
pub(super) fn first_hwnd() -> usize {
    match my_slot() {
        Some(n) => HWND_BASE + n * 0x10000 + 0x10,
        None => 0x10010,
    }
}

/// Gehört das HWND einem anderen nocta-pe-Prozess? Dann dessen Platz.
pub(super) fn foreign_slot(hwnd: usize) -> Option<usize> {
    if !(HWND_BASE..HWND_BASE + SLOTS * 0x10000).contains(&hwnd) {
        return None;
    }
    let n = (hwnd - HWND_BASE) >> 16;
    (Some(n) != my_slot()).then_some(n)
}

// ---- Leitungsformat -----------------------------------------------------------------------------

#[derive(Default)]
struct W(Vec<u8>);
impl W {
    fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn u64(mut self, v: u64) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn bytes(self, b: &[u8]) -> Self {
        let mut s = self.u32(b.len() as u32);
        s.0.extend_from_slice(b);
        s
    }
    fn opt(self, s: &Option<String>) -> Self {
        match s {
            None => self.u8(0),
            Some(t) => self.u8(1).bytes(t.as_bytes()),
        }
    }
}
struct R<'a>(&'a [u8]);
impl R<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8).map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    }
    fn bytes(&mut self) -> Option<Vec<u8>> {
        let n = self.u32()? as usize;
        self.take(n).map(|b| b.to_vec())
    }
    fn opt(&mut self) -> Option<Option<String>> {
        Some(match self.u8()? {
            0 => None,
            _ => Some(String::from_utf8_lossy(&self.bytes()?).into_owned()),
        })
    }
}

fn frame(s: &mut UnixStream, body: &[u8]) -> std::io::Result<()> {
    s.write_all(&(body.len() as u32).to_le_bytes())?;
    s.write_all(body)
}
fn read_frame(s: &mut UnixStream) -> std::io::Result<Vec<u8>> {
    let mut n = [0u8; 4];
    s.read_exact(&mut n)?;
    let mut v = vec![0u8; u32::from_le_bytes(n) as usize];
    s.read_exact(&mut v)?;
    Ok(v)
}

/// Anfrage an den Platz `n` schicken und die Antwort lesen
fn call(n: usize, req: Vec<u8>, timeout: Option<Duration>) -> Option<Vec<u8>> {
    let mut s = UnixStream::connect(dir().join(format!("win-{n}.sock"))).ok()?;
    s.set_read_timeout(timeout).ok()?;
    frame(&mut s, &req).ok()?;
    read_frame(&mut s).ok()
}

const POST: u8 = 1;
const SEND: u8 = 2;
const INFO: u8 = 3;
const FIND: u8 = 4;
const STATE: u8 = 5;
const PAINT: u8 = 6;

// ---- Absenderseite -----------------------------------------------------------------------------

fn trace(what: &str, hwnd: usize, msg: u32, wp: usize, lp: isize) {
    if std::env::var_os("NOCTA_PE_TRACE").is_some() {
        eprintln!("nocta-pe: {what} an fremdes Fenster {hwnd:#x}: Nachricht {msg:#x} ({wp:#x}, {lp:#x})");
    }
}

pub(super) fn post(n: usize, hwnd: usize, msg: u32, wp: usize, lp: isize) -> bool {
    trace("PostMessage", hwnd, msg, wp, lp);
    let req = W::default().u8(POST).u64(hwnd as u64).u32(msg).u64(wp as u64).u64(lp as u64);
    call(n, req.0, Some(Duration::from_secs(5))).is_some_and(|r| r.first() == Some(&1))
}

/// SendMessage an einen fremden Prozess; None = Zeitüberschreitung oder Fenster weg
pub(super) fn send(n: usize, hwnd: usize, msg: u32, wp: usize, lp: isize, wide: bool, timeout: Option<Duration>) -> Option<isize> {
    trace("SendMessage", hwnd, msg, wp, lp);
    let mut data = Vec::new();
    let mut dw = 0u64;
    if msg == WM_COPYDATA && lp != 0 {
        // COPYDATASTRUCT in Programmbreite: dwData, cbData, lpData
        let ps = crate::wow::ptr_size();
        // SAFETY: Struktur und Daten des Programms (Windows-Vertrag von WM_COPYDATA)
        unsafe {
            dw = crate::wow::get_ptr(lp as *const u8) as u64;
            let cb = *((lp as usize + ps) as *const u32) as usize;
            let p = crate::wow::get_ptr((lp as usize + 2 * ps) as *const u8);
            if cb > 0 && p != 0 {
                data = std::slice::from_raw_parts(p as *const u8, cb).to_vec();
            }
        }
    }
    let ms = timeout.map_or(0, |t| t.as_millis().clamp(1, u32::MAX as u128) as u32);
    let req = W::default().u8(SEND).u64(hwnd as u64).u32(msg).u64(wp as u64).u64(lp as u64).u8(wide as u8).u32(ms).u64(dw).bytes(&data);
    let r = call(n, req.0, timeout.map(|t| t + Duration::from_millis(500)))?;
    let mut rd = R(&r);
    match rd.u8()? {
        1 => Some(rd.u64()? as isize),
        _ => None,
    }
}

/// (pid, tid) eines fremden Fensters, falls es existiert
pub(super) fn info(n: usize, hwnd: usize) -> Option<(u32, u32)> {
    trace("Abfrage", hwnd, 0, 0, 0);
    let r = call(n, W::default().u8(INFO).u64(hwnd as u64).0, Some(Duration::from_secs(2)))?;
    let mut rd = R(&r);
    (rd.u8()? == 1).then(|| Some((rd.u32()?, rd.u32()?))).flatten()
}

/// Was andere Prozesse über ein Fenster erfragen können
pub(super) struct State {
    pub client: (i32, i32),
    /// Außenmaße auf dem Bildschirm (l, t, r, b)
    pub outer: (i32, i32, i32, i32),
    pub visible: bool,
    pub style: u32,
    pub exstyle: u32,
    pub parent: usize,
    pub class: String,
    pub title: String,
}

/// Eigenschaften eines fremden Fensters; None bei eigenen und verschwundenen. Der Schreibtisch gehört keinem Programm,
/// ist aber ein gültiges Fenster: so groß wie der Hauptbildschirm, sichtbar, Klasse „#32769“.
pub(super) fn state(hwnd: usize) -> Option<State> {
    if hwnd == super::DESKTOP {
        let (w, h) = super::screen_size();
        return Some(State {
            client: (w, h),
            outer: (0, 0, w, h),
            visible: true,
            style: 0x9600_0000, // WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN
            exstyle: 0,
            parent: 0,
            class: "#32769".into(),
            title: String::new(),
        });
    }
    let n = foreign_slot(hwnd)?;
    let r = call(n, W::default().u8(STATE).u64(hwnd as u64).0, Some(Duration::from_secs(2)))?;
    let mut rd = R(&r);
    if rd.u8()? != 1 {
        return None;
    }
    let mut v = || rd.u32().map(|v| v as i32);
    Some(State {
        client: (v()?, v()?),
        outer: (v()?, v()?, v()?, v()?),
        visible: v()? != 0,
        style: v()? as u32,
        exstyle: v()? as u32,
        parent: rd.u64()? as usize,
        class: rd.opt()??,
        title: rd.opt()??,
    })
}

// ---- Zeichnen in fremde Fenster ------------------------------------------------------------------

/// Pixel, die niemand bemalt hat. GDI schreibt das oberste Byte als 0 oder 255, nie als 1.
const BLANK: u32 = 0x01A5_5A3C;

struct Sheet {
    w: i32,
    h: i32,
    px: Vec<u32>,
}
/// Begonnene Blätter: je fremdem Fenster höchstens eines
static SHEETS: Mutex<BTreeMap<usize, Sheet>> = Mutex::new(BTreeMap::new());

pub(super) fn with_sheet<R>(hwnd: usize, f: impl FnOnce(&mut [u32], i32, i32) -> R) -> Option<R> {
    if !SHEETS.lock().unwrap().contains_key(&hwnd) {
        let (w, h) = state(hwnd)?.client;
        let px = vec![BLANK; (w * h) as usize];
        SHEETS.lock().unwrap().entry(hwnd).or_insert(Sheet { w, h, px });
    }
    SHEETS.lock().unwrap().get_mut(&hwnd).map(|s| f(&mut s.px, s.w, s.h))
}

/// Bemalte Pixel an den Besitzer schicken und das Blatt wegwerfen
pub(super) fn send_sheet(hwnd: usize) {
    let sheet = SHEETS.lock().unwrap().remove(&hwnd);
    let (Some(s), Some(n)) = (sheet, foreign_slot(hwnd)) else { return };
    let row = |y: i32| &s.px[(y * s.w) as usize..((y + 1) * s.w) as usize];
    let used = |y: &i32| row(*y).iter().any(|p| *p != BLANK);
    let (Some(top), Some(bottom)) = ((0..s.h).find(used), (0..s.h).rev().find(used)) else { return };
    let mut data = Vec::with_capacity(((bottom - top + 1) * s.w * 4) as usize);
    for p in &s.px[(top * s.w) as usize..((bottom + 1) * s.w) as usize] {
        data.extend_from_slice(&p.to_le_bytes());
    }
    let req = W::default().u8(PAINT).u64(hwnd as u64).u32(s.w as u32).u32(top as u32).bytes(&data);
    call(n, req.0, Some(Duration::from_secs(2)));
}

/// Oberstes Fenster mit Klasse/Titel in anderen nocta-pe-Prozessen (FindWindow)
pub(super) fn find(class: &Option<Result<String, u16>>, title: &Option<String>) -> Option<usize> {
    let class = match class {
        None => None,
        Some(Ok(s)) => Some(s.to_lowercase()),
        Some(Err(_)) => return None, // Atome gelten nur im eigenen Prozess
    };
    let me = my_slot();
    let entries = std::fs::read_dir(dir()).ok()?;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(n) = name.strip_prefix("win-").and_then(|x| x.strip_suffix(".sock")).and_then(|x| x.parse::<usize>().ok()) else {
            continue;
        };
        if Some(n) == me {
            continue;
        }
        let req = W::default().u8(FIND).opt(&class).opt(title);
        if let Some(r) = call(n, req.0, Some(Duration::from_secs(2))) {
            let h = R(&r).u64().unwrap_or(0) as usize;
            if h != 0 {
                return Some(h);
            }
        }
    }
    None
}

// ---- Empfängerseite ----------------------------------------------------------------------------

fn serve(l: UnixListener) {
    for s in l.incoming().flatten() {
        // Jede Verbindung in eigenem Thread: SendMessage wartet auf den Fensterthread
        std::thread::spawn(move || handle(s));
    }
}

fn handle(mut s: UnixStream) {
    let Ok(req) = read_frame(&mut s) else { return };
    let reply = answer(&req).unwrap_or_else(|| vec![0]);
    let _ = frame(&mut s, &reply);
}

fn answer(req: &[u8]) -> Option<Vec<u8>> {
    let mut r = R(req);
    match r.u8()? {
        POST => {
            let (hwnd, msg, wp, lp) = (r.u64()? as usize, r.u32()?, r.u64()? as usize, r.u64()? as isize);
            Some(vec![super::post(hwnd, msg, wp, lp) as u8])
        }
        SEND => {
            let (hwnd, msg, wp, mut lp) = (r.u64()? as usize, r.u32()?, r.u64()? as usize, r.u64()? as isize);
            let wide = r.u8()? != 0;
            let ms = r.u32()?;
            let dw = r.u64()?;
            let data = r.bytes()?;
            let owner = ui(|u| u.wnds.get(&hwnd).map(|w| w.tid))?;
            // WM_COPYDATA: Kopie im eigenen Speicher (bei 32-Bit-Programmen unter 2 GiB)
            let mut blocks = Vec::new();
            if msg == WM_COPYDATA {
                let ps = crate::wow::ptr_size();
                // SAFETY: neue Blöcke passender Größe; nach dem Aufruf freigegeben
                unsafe {
                    let buf = super::super::heap::malloc(data.len().max(1));
                    std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
                    let cds = super::super::heap::calloc(3, ps);
                    crate::wow::put_ptr(cds, dw as usize);
                    *(cds.add(ps) as *mut u32) = data.len() as u32;
                    crate::wow::put_ptr(cds.add(2 * ps), if data.is_empty() { 0 } else { buf as usize });
                    blocks.push(buf);
                    blocks.push(cds);
                    lp = cds as isize;
                }
            }
            let timeout = (ms != 0).then(|| Duration::from_millis(ms as u64));
            let res = super::send_to_thread(owner, hwnd, msg, wp, lp, wide, timeout);
            for b in blocks {
                // SAFETY: oben angelegt
                unsafe { super::super::heap::free(b) };
            }
            Some(match res {
                Some(v) => W::default().u8(1).u64(v as u64).0,
                None => vec![0],
            })
        }
        INFO => {
            let hwnd = r.u64()? as usize;
            Some(match ui(|u| u.wnds.get(&hwnd).map(|w| w.tid)) {
                Some(t) => W::default().u8(1).u32(std::process::id()).u32(t).0,
                None => vec![0],
            })
        }
        STATE => {
            let hwnd = r.u64()? as usize;
            let mut o = Rect::default();
            // SAFETY: lokales RECT; bei einem unbekannten Fenster bleibt es leer
            unsafe { GetWindowRect(hwnd, &mut o) };
            ui(|u| {
                let w = u.wnds.get(&hwnd)?;
                let class = u.classes.iter().find(|c| c.atom == w.class_atom).map(|c| c.name.clone()).unwrap_or_default();
                let style = w.style | if w.visible { WS_VISIBLE } else { 0 };
                let mut out = W::default().u8(1);
                for v in [w.cw, w.ch, o.l, o.t, o.r, o.b, w.visible as i32, style as i32, w.exstyle as i32] {
                    out = out.u32(v as u32);
                }
                Some(out.u64(w.parent as u64).opt(&Some(class)).opt(&Some(w.title.clone())).0)
            })
        }
        PAINT => {
            let (hwnd, w, top) = (r.u64()? as usize, r.u32()? as usize, r.u32()? as usize);
            let data = r.bytes()?;
            if w == 0 {
                return None;
            }
            super::with_buffer(hwnd, |buf, cw, ch| {
                let cw = cw as usize;
                for (y, row) in data.chunks_exact(4 * w).enumerate().take((ch as usize).saturating_sub(top)) {
                    let at = (top + y) * cw;
                    for (d, s) in buf[at..at + cw].iter_mut().zip(row.chunks_exact(4)) {
                        let p = u32::from_le_bytes(s.try_into().unwrap());
                        if p != BLANK {
                            *d = p;
                        }
                    }
                }
            })?;
            super::flush_window(hwnd);
            Some(vec![1])
        }
        FIND => {
            let class = r.opt()?;
            let title = r.opt()?;
            let h = ui(|u| {
                // auch Fenster mit Besitzer und reine Nachrichtenfenster (HWND_MESSAGE)
                wndmisc::siblings(u, None).into_iter().find(|h| {
                    let w = &u.wnds[h];
                    let class_ok = class.as_ref().is_none_or(|c| u.classes.iter().any(|k| k.atom == w.class_atom && k.name == *c));
                    class_ok && title.as_ref().is_none_or(|t| *t == w.title)
                })
            });
            Some(W::default().u64(h.unwrap_or(0) as u64).0)
        }
        _ => None,
    }
}
