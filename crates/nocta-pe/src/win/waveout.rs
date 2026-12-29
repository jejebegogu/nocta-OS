#![allow(non_snake_case)]
//! winmm.dll: waveOut-Schnittstelle, Multimedia-Zeitgeber.
//!
//! Quellen: Microsoft-Dokumentation „waveOutOpen“, „waveOutWrite“, „WAVEHDR“, „waveOutProc“,
//! „waveOutGetPosition“/„MMTIME“, „WAVEOUTCAPS“, „timeSetEvent“.
//!
//! Je geöffnetem Gerät spielt ein Thread die eingereihten Blöcke nacheinander (`audio.rs`). Aufnahme
//! (waveIn), MIDI und Mischpult melden null Geräte (KI-PE-042).

use super::audio::{self, Clock, Conn, Direction, Format};
use super::fs::{put_a, put_w};
use super::sync;
use crate::wow;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const OK: u32 = 0;
const BADDEVICEID: u32 = 2;
const INVALHANDLE: u32 = 5;
const NODRIVER: u32 = 6;
const NOTSUPPORTED: u32 = 8;
const INVALPARAM: u32 = 11;
const BADFORMAT: u32 = 32;
const STILLPLAYING: u32 = 33;
const UNPREPARED: u32 = 34;

const WAVE_MAPPER: usize = 0xFFFF_FFFF;
const WAVE_FORMAT_QUERY: u32 = 1;

const DONE: u32 = 1;
const PREPARED: u32 = 2;
const BEGINLOOP: u32 = 4;
const ENDLOOP: u32 = 8;
const INQUEUE: u32 = 0x10;

const WOM_OPEN: u32 = 0x3BB;
const WOM_CLOSE: u32 = 0x3BC;
const WOM_DONE: u32 = 0x3BD;

/// WAVEHDR: lpData, dwBufferLength, dwBytesRecorded, dwUser, dwFlags, dwLoops, lpNext, reserved
#[derive(Clone, Copy)]
struct Hdr(usize);
impl Hdr {
    fn flags_at(self) -> *mut u32 {
        (self.0 + 2 * wow::ptr_size() + 8) as *mut u32
    }
    unsafe fn flags(self) -> u32 {
        self.flags_at().read_unaligned()
    }
    unsafe fn set(self, on: u32, off: u32) {
        self.flags_at().write_unaligned(self.flags() & !off | on);
    }
    unsafe fn data(self) -> (usize, usize) {
        let len = ((self.0 + wow::ptr_size()) as *const u32).read_unaligned();
        (wow::get_ptr(self.0 as *const u8), len as usize)
    }
    unsafe fn loops(self) -> u32 {
        let both = BEGINLOOP | ENDLOOP;
        if self.flags() & both == both {
            self.flags_at().add(1).read_unaligned().max(1)
        } else {
            1
        }
    }
}

struct State {
    queue: VecDeque<Hdr>,
    paused: bool,
    closing: bool,
    /// steigt mit waveOutReset: der gerade gespielte Block gilt dann nicht mehr
    generation: u32,
    /// geschriebene Zeitschritte seit dem letzten Reset
    written: u64,
    clock: Clock,
    volume: u32,
    failed: bool,
}
struct Wave {
    handle: usize,
    format: Format,
    callback: usize,
    instance: usize,
    kind: u32,
    st: Mutex<State>,
    cv: Condvar,
}

static OPEN: Mutex<Option<HashMap<usize, Arc<Wave>>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

fn get(h: usize) -> Option<Arc<Wave>> {
    OPEN.lock().unwrap().as_ref()?.get(&h).cloned()
}

impl Wave {
    /// Meldung an das Programm; ohne eigene Sperre aufrufen
    fn notify(&self, msg: u32, hdr: usize) {
        match self.kind {
            0x1_0000 => {
                super::user32::post(self.callback, msg, self.handle, hdr as isize);
            }
            0x2_0000 => {
                super::user32::post_thread(self.callback as u32, msg, self.handle, hdr as isize);
            }
            // SAFETY: waveOutProc des Programms
            0x3_0000 => unsafe {
                wow::call_app(self.callback, &[self.handle, msg as usize, self.instance, hdr, 0]);
            },
            0x5_0000 => {
                sync::set_event(self.callback, true);
            }
            _ => {}
        }
    }
    fn done(&self, h: Hdr) {
        // SAFETY: der Block gehört bis WHDR_DONE uns
        unsafe { h.set(DONE, INQUEUE) };
        self.notify(WOM_DONE, h.0);
    }
    fn play(&self, conn: &Conn) {
        // Gespielte Blöcke mit dem Zeitpunkt, zu dem sie verklungen sind: Erst dann gelten sie als
        // fertig, sonst schneiden Programme das Ende ab
        let mut fading: VecDeque<(Hdr, Instant, u32)> = VecDeque::new();
        loop {
            let mut g = self.st.lock().unwrap();
            let mut ripe = Vec::new();
            while fading.front().is_some_and(|f| f.2 != g.generation || f.1 <= Instant::now()) {
                let (h, _, gen) = fading.pop_front().unwrap();
                if gen == g.generation {
                    ripe.push(h);
                    g.queue.pop_front();
                }
            }
            if !ripe.is_empty() {
                drop(g);
                ripe.into_iter().for_each(|h| self.done(h));
                continue;
            }
            if g.closing {
                return;
            }
            // Vorne in der Schlange stehen die verklingenden Blöcke, dahinter der nächste
            let next = g.queue.get(fading.len()).copied().filter(|_| !g.paused);
            let Some(h) = next else {
                let wait = fading.front().map_or(Duration::from_secs(1), |f| f.1.saturating_duration_since(Instant::now()));
                drop(self.cv.wait_timeout(g, wait.max(Duration::from_millis(1))).unwrap());
                continue;
            };
            let gen = g.generation;
            drop(g);
            // SAFETY: vorbereiteter Block, den das Programm bis WHDR_DONE nicht anfasst
            let ((ptr, len), loops) = unsafe { (h.data(), h.loops()) };
            let mut valid = true;
            'block: for _ in 0..loops {
                let step = self.format.period() * self.format.frame();
                let mut at = 0;
                while at < len {
                    let n = step.min(len - at);
                    // SAFETY: innerhalb des Blocks
                    let mut part = unsafe { std::slice::from_raw_parts((ptr + at) as *const u8, n) }.to_vec();
                    at += n;
                    let mut g = self.st.lock().unwrap();
                    while g.paused && g.generation == gen && !g.closing {
                        g = self.cv.wait(g).unwrap();
                    }
                    if g.generation != gen || g.closing {
                        valid = false;
                        break 'block;
                    }
                    let v = [(g.volume & 0xFFFF) as f32 / 65535.0, (g.volume >> 16) as f32 / 65535.0];
                    drop(g);
                    self.format.scale(&mut part, if self.format.channels == 1 { &v[..1] } else { &v });
                    let ok = conn.write(&part);
                    let latency = conn.latency();
                    let mut g = self.st.lock().unwrap();
                    if !ok && !g.failed {
                        g.failed = true;
                        eprintln!("nocta-pe: Verbindung zum Audio-Server verloren");
                    }
                    if g.generation == gen {
                        g.written += (n / self.format.frame()) as u64;
                        let w = g.written;
                        g.clock.update(w, latency);
                    }
                    if !ok {
                        // Ohne Server im Takt weiterlaufen, damit das Programm nicht stehen bleibt
                        drop(g);
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
            if valid {
                fading.push_back((h, Instant::now() + conn.latency(), gen));
            } else {
                conn.flush();
            }
        }
    }
}

unsafe extern "win64" fn waveOutOpen(out: *mut u8, dev: u32, format: *const u8, callback: usize, inst: usize, flags: u32) -> u32 {
    if dev != 0 && dev as usize != WAVE_MAPPER {
        return BADDEVICEID;
    }
    if !audio::available() {
        return if dev == 0 { BADDEVICEID } else { NODRIVER };
    }
    let Some(f) = Format::parse(format) else { return BADFORMAT };
    if flags & WAVE_FORMAT_QUERY != 0 {
        return OK;
    }
    let kind = flags & 0x7_0000;
    if out.is_null() || kind != 0 && callback == 0 {
        return INVALPARAM;
    }
    let Some(conn) = Conn::open(f, Direction::Play, 60) else { return NODRIVER };
    let handle = 0x5756_0000 + 4 * NEXT.fetch_add(1, Ordering::SeqCst) as usize;
    let st = State {
        queue: VecDeque::new(),
        paused: false,
        closing: false,
        generation: 0,
        written: 0,
        clock: Clock::new(f.rate),
        volume: u32::MAX,
        failed: false,
    };
    let w = Arc::new(Wave { handle, format: f, callback, instance: inst, kind, st: Mutex::new(st), cv: Condvar::new() });
    OPEN.lock().unwrap().get_or_insert_with(HashMap::new).insert(handle, w.clone());
    wow::put_ptr(out, handle);
    w.notify(WOM_OPEN, 0);
    sync::spawn_app_thread(move || w.play(&conn));
    OK
}
extern "win64" fn waveOutClose(h: usize) -> u32 {
    let Some(w) = get(h) else { return INVALHANDLE };
    {
        let mut g = w.st.lock().unwrap();
        if !g.queue.is_empty() {
            return STILLPLAYING;
        }
        g.closing = true;
    }
    w.cv.notify_all();
    if let Some(m) = OPEN.lock().unwrap().as_mut() {
        m.remove(&h);
    }
    w.notify(WOM_CLOSE, 0);
    OK
}
unsafe extern "win64" fn waveOutPrepareHeader(h: usize, hdr: usize, size: u32) -> u32 {
    if get(h).is_none() {
        return INVALHANDLE;
    }
    if hdr == 0 || (size as usize) < 4 * wow::ptr_size() + 16 {
        return INVALPARAM;
    }
    Hdr(hdr).set(PREPARED, DONE);
    OK
}
unsafe extern "win64" fn waveOutUnprepareHeader(h: usize, hdr: usize, _size: u32) -> u32 {
    if get(h).is_none() {
        return INVALHANDLE;
    }
    if hdr == 0 {
        return INVALPARAM;
    }
    if Hdr(hdr).flags() & INQUEUE != 0 {
        return STILLPLAYING;
    }
    Hdr(hdr).set(0, PREPARED);
    OK
}
unsafe extern "win64" fn waveOutWrite(h: usize, hdr: usize, _size: u32) -> u32 {
    let Some(w) = get(h) else { return INVALHANDLE };
    if hdr == 0 {
        return INVALPARAM;
    }
    let hdr = Hdr(hdr);
    if hdr.flags() & PREPARED == 0 {
        return UNPREPARED;
    }
    if hdr.flags() & INQUEUE != 0 {
        return STILLPLAYING;
    }
    hdr.set(INQUEUE, DONE);
    w.st.lock().unwrap().queue.push_back(hdr);
    w.cv.notify_all();
    OK
}
extern "win64" fn waveOutPause(h: usize) -> u32 {
    let Some(w) = get(h) else { return INVALHANDLE };
    let mut g = w.st.lock().unwrap();
    g.paused = true;
    OK
}
extern "win64" fn waveOutRestart(h: usize) -> u32 {
    let Some(w) = get(h) else { return INVALHANDLE };
    w.st.lock().unwrap().paused = false;
    w.cv.notify_all();
    OK
}
/// Alles abbrechen; alle Blöcke gelten als fertig, die Position beginnt wieder bei 0
extern "win64" fn waveOutReset(h: usize) -> u32 {
    let Some(w) = get(h) else { return INVALHANDLE };
    let all: Vec<Hdr> = {
        let mut g = w.st.lock().unwrap();
        g.generation += 1;
        g.paused = false;
        g.written = 0;
        g.clock = Clock::new(w.format.rate);
        g.queue.drain(..).collect()
    };
    w.cv.notify_all();
    all.into_iter().for_each(|h| w.done(h));
    OK
}
extern "win64" fn waveOutBreakLoop(h: usize) -> u32 {
    if get(h).is_none() {
        INVALHANDLE
    } else {
        NOTSUPPORTED
    }
}
/// MMTIME { wType, u }: Byte (4), Zeitschritte (2) oder Millisekunden (1); anderes wird zu Byte
unsafe extern "win64" fn waveOutGetPosition(h: usize, t: *mut u32, _size: u32) -> u32 {
    let Some(w) = get(h) else { return INVALHANDLE };
    if t.is_null() {
        return INVALPARAM;
    }
    let pos = w.st.lock().unwrap().clock.now();
    let v = match t.read_unaligned() {
        1 => pos * 1000 / w.format.rate as u64,
        2 => pos,
        _ => {
            t.write_unaligned(4);
            pos * w.format.frame() as u64
        }
    };
    t.add(1).write_unaligned(v as u32);
    OK
}
/// Lautstärke eines geöffneten Geräts: links im unteren, rechts im oberen Wort. Die des Systems
/// (Gerätenummer statt Handle) ändern Programme nicht.
extern "win64" fn waveOutSetVolume(h: usize, v: u32) -> u32 {
    let Some(w) = get(h) else { return if h == 0 || h == WAVE_MAPPER { NOTSUPPORTED } else { INVALHANDLE } };
    w.st.lock().unwrap().volume = v;
    OK
}
unsafe extern "win64" fn waveOutGetVolume(h: usize, v: *mut u32) -> u32 {
    if v.is_null() {
        return INVALPARAM;
    }
    let vol = match get(h) {
        Some(w) => w.st.lock().unwrap().volume,
        None if h == 0 || h == WAVE_MAPPER => u32::MAX,
        None => return INVALHANDLE,
    };
    v.write_unaligned(vol);
    OK
}
unsafe extern "win64" fn waveOutGetID(h: usize, id: *mut u32) -> u32 {
    if get(h).is_none() {
        return INVALHANDLE;
    }
    if id.is_null() {
        return INVALPARAM;
    }
    id.write_unaligned(0);
    OK
}
extern "win64" fn waveOutGetNumDevs() -> u32 {
    audio::available() as u32
}
/// WAVEOUTCAPS: Hersteller, Produkt, Version, Name (32 Zeichen), Formate, Kanäle, Fähigkeiten
unsafe fn caps(dev: usize, out: *mut u8, size: u32, wide: bool) -> u32 {
    if dev != 0 && dev & WAVE_MAPPER != WAVE_MAPPER || !audio::available() {
        return BADDEVICEID;
    }
    if out.is_null() {
        return INVALPARAM;
    }
    let mut b = [0u8; 84];
    let name = if wide { 64 } else { 32 };
    if wide {
        put_w("Nocta Audio", b.as_mut_ptr().add(8) as *mut u16, 32);
    } else {
        put_a("Nocta Audio", b.as_mut_ptr().add(8), 32);
    }
    b[8 + name..12 + name].copy_from_slice(&0xF_FFFFu32.to_le_bytes()); // 11 bis 96 kHz, 8 und 16 Bit
    b[12 + name] = 2;
    b[16 + name..20 + name].copy_from_slice(&0x2Cu32.to_le_bytes()); // VOLUME, LRVOLUME, SAMPLEACCURATE
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, (size as usize).min(20 + name));
    OK
}
unsafe extern "win64" fn waveOutGetDevCapsW(dev: usize, out: *mut u8, size: u32) -> u32 {
    caps(dev, out, size, true)
}
unsafe extern "win64" fn waveOutGetDevCapsA(dev: usize, out: *mut u8, size: u32) -> u32 {
    caps(dev, out, size, false)
}
fn error_text(e: u32) -> Option<&'static str> {
    Some(match e {
        OK => nocta_i18n::pick("Der Vorgang wurde erfolgreich beendet.", "The operation completed successfully."),
        BADDEVICEID => nocta_i18n::pick("Das angegebene Gerät gibt es nicht.", "The specified device does not exist."),
        INVALHANDLE => nocta_i18n::pick("Das Handle ist ungültig.", "The handle is invalid."),
        NODRIVER => nocta_i18n::pick("Der Audio-Server ist nicht erreichbar.", "The audio server cannot be reached."),
        NOTSUPPORTED => nocta_i18n::pick("Diese Funktion wird nicht unterstützt.", "This function is not supported."),
        INVALPARAM => nocta_i18n::pick("Ein Parameter ist ungültig.", "A parameter is invalid."),
        BADFORMAT => nocta_i18n::pick("Dieses Audioformat wird nicht unterstützt.", "This audio format is not supported."),
        STILLPLAYING => nocta_i18n::pick("Die Wiedergabe läuft noch.", "Playback is still running."),
        UNPREPARED => nocta_i18n::pick("Der Block wurde nicht vorbereitet.", "The block was not prepared."),
        _ => return None,
    })
}
unsafe extern "win64" fn waveOutGetErrorTextW(e: u32, out: *mut u16, size: u32) -> u32 {
    let Some(t) = error_text(e).filter(|_| !out.is_null()) else { return INVALPARAM };
    put_w(t, out, size);
    OK
}
unsafe extern "win64" fn waveOutGetErrorTextA(e: u32, out: *mut u8, size: u32) -> u32 {
    let Some(t) = error_text(e).filter(|_| !out.is_null()) else { return INVALPARAM };
    put_a(t, out, size);
    OK
}

extern "win64" fn waveInGetNumDevs() -> u32 {
    0
}
extern "win64" fn midiOutGetNumDevs() -> u32 {
    0
}
extern "win64" fn midiInGetNumDevs() -> u32 {
    0
}
extern "win64" fn mixerGetNumDevs() -> u32 {
    0
}
extern "win64" fn auxGetNumDevs() -> u32 {
    0
}

const MMSYSERR_NOTSUPPORTED: u32 = 8;
const MMSYSERR_INVALHANDLE: u32 = 5;
const MMSYSERR_BADDEVICEID: u32 = 2;
// Ohne Geräte gibt es keine gültige Gerätenummer und kein gültiges Handle; Treibernachrichten
// (`…Message`) kennt Nocta nicht.
extern "win64" fn waveInGetDevCapsW(_dev: usize, _out: usize, _size: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn waveInGetDevCapsA(_dev: usize, _out: usize, _size: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn waveInClose(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn waveInStart(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn waveInStop(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn waveInReset(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn waveInPrepareHeader(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn waveInUnprepareHeader(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn waveInAddBuffer(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn waveInMessage(_h: usize, _message: u32, _a: usize, _b: usize) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn waveOutMessage(_h: usize, _message: u32, _a: usize, _b: usize) -> u32 {
    MMSYSERR_NOTSUPPORTED
}
extern "win64" fn midiInGetDevCapsW(_dev: usize, _out: usize, _size: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn midiOutGetDevCapsW(_dev: usize, _out: usize, _size: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn midiInOpen(_out: usize, _dev: u32, _cb: usize, _inst: usize, _flags: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn midiOutOpen(_out: usize, _dev: u32, _cb: usize, _inst: usize, _flags: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn midiInClose(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiInStart(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiInReset(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiInPrepareHeader(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiInUnprepareHeader(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiInAddBuffer(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiOutClose(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiOutReset(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiOutShortMsg(_h: usize, _message: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiOutLongMsg(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiOutPrepareHeader(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn midiOutUnprepareHeader(_h: usize, _header: usize, _size: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn mixerOpen(_out: usize, _dev: u32, _cb: usize, _inst: usize, _flags: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn mixerClose(_h: usize) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn mixerGetID(_h: usize, _id: usize, _flags: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn mixerGetDevCapsA(_dev: usize, _out: usize, _size: u32) -> u32 {
    MMSYSERR_BADDEVICEID
}
extern "win64" fn mixerGetLineInfoA(_h: usize, _line: usize, _flags: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn mixerGetLineControlsA(_h: usize, _controls: usize, _flags: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn mixerGetControlDetailsA(_h: usize, _details: usize, _flags: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}
extern "win64" fn mixerSetControlDetails(_h: usize, _details: usize, _flags: u32) -> u32 {
    MMSYSERR_INVALHANDLE
}

extern "win64" fn waveInOpen(_out: usize, _dev: u32, _format: usize, _cb: usize, _inst: usize, _flags: u32) -> u32 {
    BADDEVICEID
}

// ---- Zeitgeber -----------------------------------------------------------------------------------------

/// timeKillEvent kehrt erst zurück, wenn kein Aufruf mehr läuft
const TIME_KILL_SYNCHRONOUS: u32 = 0x100;

struct Timer {
    alive: AtomicBool,
    /// Gehalten, solange das Programm aufgerufen wird
    calling: Mutex<()>,
    thread: AtomicU32,
    flags: u32,
}

/// laufende Zeitgeber nach Kennung
static TIMERS: Mutex<Option<HashMap<u32, Arc<Timer>>>> = Mutex::new(None);

/// TIME_PERIODIC (1), TIME_CALLBACK_EVENT_SET (0x10), TIME_CALLBACK_EVENT_PULSE (0x20)
extern "win64" fn timeSetEvent(delay: u32, _resolution: u32, f: usize, user: usize, flags: u32) -> u32 {
    if f == 0 || delay == 0 || delay > 1_000_000 {
        return 0;
    }
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let timer = Arc::new(Timer { alive: AtomicBool::new(true), calling: Mutex::new(()), thread: AtomicU32::new(0), flags });
    TIMERS.lock().unwrap().get_or_insert_with(HashMap::new).insert(id, timer.clone());
    sync::spawn_app_thread(move || {
        timer.thread.store(sync::tid(), Ordering::SeqCst);
        let mut next = Instant::now();
        loop {
            // Am Soll-Zeitpunkt entlang, damit sich Verspätungen nicht summieren
            next += Duration::from_millis(delay as u64);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
            let calling = timer.calling.lock().unwrap();
            if !timer.alive.load(Ordering::SeqCst) {
                return;
            }
            match flags & 0x30 {
                // SAFETY: TimeProc des Programms
                0 => unsafe {
                    wow::call_app(f, &[id as usize, 0, user, 0, 0]);
                },
                kind => {
                    sync::set_event(f, true);
                    if kind == 0x20 {
                        sync::set_event(f, false);
                    }
                }
            }
            drop(calling);
            if flags & 1 == 0 {
                if let Some(m) = TIMERS.lock().unwrap().as_mut() {
                    m.remove(&id);
                }
                return;
            }
        }
    });
    id
}
extern "win64" fn timeKillEvent(id: u32) -> u32 {
    let timer = TIMERS.lock().unwrap().as_mut().and_then(|m| m.remove(&id));
    match timer {
        Some(t) => {
            t.alive.store(false, Ordering::SeqCst);
            // Einen laufenden Aufruf abwarten, außer das Programm beendet den Takt aus diesem Aufruf heraus
            if t.flags & TIME_KILL_SYNCHRONOUS != 0 && t.thread.load(Ordering::SeqCst) != sync::tid() {
                drop(t.calling.lock().unwrap());
            }
            OK
        }
        None => INVALPARAM,
    }
}
unsafe extern "win64" fn timeGetDevCaps(out: *mut [u32; 2], size: u32) -> u32 {
    if out.is_null() || size < 8 {
        return 97; // TIMERR_NOCANDO
    }
    out.write_unaligned([1, 1_000_000]);
    OK
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        waveOutOpen,
        waveOutClose,
        waveOutPrepareHeader,
        waveOutUnprepareHeader,
        waveOutWrite,
        waveOutPause,
        waveOutRestart,
        waveOutReset,
        waveOutBreakLoop,
        waveOutGetPosition,
        waveOutSetVolume,
        waveOutGetVolume,
        waveOutGetID,
        waveOutGetNumDevs,
        waveOutGetDevCapsW,
        waveOutGetDevCapsA,
        waveOutGetErrorTextW,
        waveOutGetErrorTextA,
        waveInGetNumDevs,
        waveInOpen,
        waveInGetDevCapsW,
        waveInGetDevCapsA,
        waveInClose,
        waveInStart,
        waveInStop,
        waveInReset,
        waveInPrepareHeader,
        waveInUnprepareHeader,
        waveInAddBuffer,
        waveInMessage,
        waveOutMessage,
        midiInGetDevCapsW,
        midiOutGetDevCapsW,
        midiInOpen,
        midiOutOpen,
        midiInClose,
        midiInStart,
        midiInReset,
        midiInPrepareHeader,
        midiInUnprepareHeader,
        midiInAddBuffer,
        midiOutClose,
        midiOutReset,
        midiOutShortMsg,
        midiOutLongMsg,
        midiOutPrepareHeader,
        midiOutUnprepareHeader,
        mixerOpen,
        mixerClose,
        mixerGetID,
        mixerGetDevCapsA,
        mixerGetLineInfoA,
        mixerGetLineControlsA,
        mixerGetControlDetailsA,
        mixerSetControlDetails,
        midiOutGetNumDevs,
        midiInGetNumDevs,
        mixerGetNumDevs,
        auxGetNumDevs,
        timeSetEvent,
        timeKillEvent,
        timeGetDevCaps,
    ]
}
