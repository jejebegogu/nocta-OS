//! Tonausgabe und -aufnahme für winmm (waveOut) und WASAPI über den Audio-Server des Systems.
//!
//! Quellen: Microsoft-Dokumentation „WAVEFORMATEX“, „WAVEFORMATEXTENSIBLE“; PulseAudio „Simple API“
//! (pulse/simple.h, pulse/sample.h, pulse/channelmap.h, pulse/def.h).
//!
//! `libpulse-simple` wird erst zur Laufzeit geladen (PipeWire spricht dasselbe Protokoll, D-068). Der
//! Server rechnet Rate und Kanäle um und mischt. Schreiben blockiert, solange sein Puffer voll ist;
//! das ist zugleich der Takt der Wiedergabe.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    U8,
    S16,
    S24,
    S32,
    F32,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
    pub kind: Kind,
}

/// KSDATAFORMAT_SUBTYPE_PCM ohne die ersten vier Byte (dort steht das alte Format-Kennzeichen)
const SUBTYPE_TAIL: [u8; 12] = [0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];

impl Format {
    /// WAVEFORMATEX oder WAVEFORMATEXTENSIBLE lesen; `None`: nicht unterstützt oder widersprüchlich
    ///
    /// # Safety
    /// `p` zeigt auf ein vollständiges Format (Länge laut `cbSize`).
    pub unsafe fn parse(p: *const u8) -> Option<Format> {
        if p.is_null() {
            return None;
        }
        let u16_at = |o: usize| (p.add(o) as *const u16).read_unaligned();
        let (mut tag, channels, bits) = (u16_at(0) as u32, u16_at(2), u16_at(14));
        let rate = (p.add(4) as *const u32).read_unaligned();
        if tag == 0xFFFE {
            if u16_at(16) < 22 || (p.add(28) as *const [u8; 12]).read_unaligned() != SUBTYPE_TAIL {
                return None;
            }
            tag = (p.add(24) as *const u32).read_unaligned();
        }
        let kind = match (tag, bits) {
            (1, 8) => Kind::U8,
            (1, 16) => Kind::S16,
            (1, 24) => Kind::S24,
            (1, 32) => Kind::S32,
            (3, 32) => Kind::F32,
            _ => return None,
        };
        let f = Format { rate, channels, kind };
        let sane = (1..=8).contains(&channels) && (1000..=384_000).contains(&rate) && u16_at(12) as usize == f.frame();
        sane.then_some(f)
    }
    fn sample(&self) -> usize {
        match self.kind {
            Kind::U8 => 1,
            Kind::S16 => 2,
            Kind::S24 => 3,
            Kind::S32 | Kind::F32 => 4,
        }
    }
    /// Byte je Zeitschritt über alle Kanäle
    pub fn frame(&self) -> usize {
        self.sample() * self.channels as usize
    }
    /// Byte für `n` Zeitschritte Stille
    pub fn silence(&self, n: usize) -> Vec<u8> {
        vec![if self.kind == Kind::U8 { 0x80 } else { 0 }; n * self.frame()]
    }
    /// Zeitschritte in zehn Millisekunden
    pub fn period(&self) -> usize {
        (self.rate as usize / 100).max(1)
    }
    /// Lautstärke je Kanal anwenden
    pub fn scale(&self, data: &mut [u8], volume: &[f32]) {
        if volume.iter().all(|&v| v == 1.0) {
            return;
        }
        for (i, s) in data.chunks_exact_mut(self.sample()).enumerate() {
            let v = volume[i % self.channels as usize % volume.len()];
            match self.kind {
                Kind::U8 => s[0] = ((s[0] as f32 - 128.0) * v + 128.0) as u8,
                Kind::S16 => s.copy_from_slice(&((i16::from_le_bytes([s[0], s[1]]) as f32 * v) as i16).to_le_bytes()),
                Kind::S24 => {
                    let x = i32::from_le_bytes([0, s[0], s[1], s[2]]) as f64 * v as f64;
                    s.copy_from_slice(&(x as i32).to_le_bytes()[1..]);
                }
                Kind::S32 => {
                    let x = i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64 * v as f64;
                    s.copy_from_slice(&(x as i32).to_le_bytes());
                }
                Kind::F32 => s.copy_from_slice(&(f32::from_le_bytes([s[0], s[1], s[2], s[3]]) * v).to_le_bytes()),
            }
        }
    }
}

// ---- libpulse-simple ------------------------------------------------------------------------------

#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}
#[repr(C)]
struct ChannelMap {
    channels: u8,
    map: [c_int; 32],
}
#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}
type New = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    c_int,
    *const c_char,
    *const c_char,
    *const SampleSpec,
    *const ChannelMap,
    *const BufferAttr,
    *mut c_int,
) -> *mut c_void;
type Rw<P> = unsafe extern "C" fn(*mut c_void, P, usize, *mut c_int) -> c_int;
type Op = unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int;

struct Lib {
    new: New,
    free: unsafe extern "C" fn(*mut c_void),
    write: Rw<*const c_void>,
    read: Rw<*mut c_void>,
    latency: unsafe extern "C" fn(*mut c_void, *mut c_int) -> u64,
    flush: Op,
    map_auto: unsafe extern "C" fn(*mut ChannelMap, u32, c_int) -> *mut ChannelMap,
}

fn lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| {
        // SAFETY: feste Namen; die Signaturen stehen in den Kopfdateien von PulseAudio
        unsafe {
            let simple = libc::dlopen(c"libpulse-simple.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            let pulse = libc::dlopen(c"libpulse.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if simple.is_null() || pulse.is_null() {
                eprintln!("nocta-pe: libpulse fehlt – Windows-Programme sehen kein Audiogerät");
                return None;
            }
            let sym = |h: *mut c_void, n: &CStr| Some(libc::dlsym(h, n.as_ptr())).filter(|p| !p.is_null());
            Some(Lib {
                new: std::mem::transmute::<*mut c_void, New>(sym(simple, c"pa_simple_new")?),
                free: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void)>(sym(simple, c"pa_simple_free")?),
                write: std::mem::transmute::<*mut c_void, Rw<*const c_void>>(sym(simple, c"pa_simple_write")?),
                read: std::mem::transmute::<*mut c_void, Rw<*mut c_void>>(sym(simple, c"pa_simple_read")?),
                latency: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut c_int) -> u64>(sym(
                    simple,
                    c"pa_simple_get_latency",
                )?),
                flush: std::mem::transmute::<*mut c_void, Op>(sym(simple, c"pa_simple_flush")?),
                map_auto: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut ChannelMap, u32, c_int) -> *mut ChannelMap>(sym(
                    pulse,
                    c"pa_channel_map_init_auto",
                )?),
            })
        }
    })
    .as_ref()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Direction {
    Play,
    Record,
    /// Aufnehmen, was gerade ausgegeben wird
    Loopback,
}

/// Verbindung zum Audio-Server. Wird immer nur von einem Thread benutzt.
pub struct Conn {
    p: *mut c_void,
    lib: &'static Lib,
}
// SAFETY: libpulse-simple hat eine eigene Sperre und bindet sich an keinen Thread
unsafe impl Send for Conn {}

impl Conn {
    pub fn open(f: Format, dir: Direction, latency_ms: u32) -> Option<Conn> {
        let lib = lib()?;
        let format = match f.kind {
            Kind::U8 => 0,
            Kind::S16 => 3,
            Kind::F32 => 5,
            Kind::S32 => 7,
            Kind::S24 => 9,
        };
        let spec = SampleSpec { format, rate: f.rate, channels: f.channels as u8 };
        let mut map = ChannelMap { channels: 0, map: [0; 32] };
        let bytes = (f.rate as usize * latency_ms as usize / 1000 * f.frame()) as u32;
        let unset = u32::MAX;
        let attr = BufferAttr { maxlength: unset, tlength: bytes, prebuf: unset, minreq: unset, fragsize: bytes / 2 };
        // Unter diesem Namen steht das Programm im Lautstärkeregler je App
        let name = CString::new(super::user32::app_id()).unwrap_or_default();
        let device = if dir == Direction::Loopback { c"@DEFAULT_MONITOR@".as_ptr() } else { std::ptr::null() };
        let mut err = 0;
        // SAFETY: alle Zeiger gelten für die Dauer des Aufrufs; NULL heißt jeweils „Vorgabe“
        let p = unsafe {
            let map = (lib.map_auto)(&mut map, f.channels as u32, 3); // PA_CHANNEL_MAP_WAVEEX
            let pa_dir = if dir == Direction::Play { 1 } else { 2 };
            (lib.new)(std::ptr::null(), name.as_ptr(), pa_dir, device, name.as_ptr(), &spec, map, &attr, &mut err)
        };
        (!p.is_null()).then(|| Conn { p, lib }) // nicht then_some: das gäbe auch die leere Verbindung frei
    }
    pub fn write(&self, data: &[u8]) -> bool {
        // SAFETY: gültige Verbindung, `data` gilt während des Aufrufs
        data.is_empty() || unsafe { (self.lib.write)(self.p, data.as_ptr() as *const c_void, data.len(), std::ptr::null_mut()) >= 0 }
    }
    pub fn read(&self, data: &mut [u8]) -> bool {
        // SAFETY: wie oben, `data` ist beschreibbar
        unsafe { (self.lib.read)(self.p, data.as_mut_ptr() as *mut c_void, data.len(), std::ptr::null_mut()) >= 0 }
    }
    /// Zeit, bis zuletzt Geschriebenes zu hören ist
    pub fn latency(&self) -> Duration {
        let mut err = 0;
        // SAFETY: gültige Verbindung
        let us = unsafe { (self.lib.latency)(self.p, &mut err) };
        Duration::from_micros(if err != 0 || us > 5_000_000 { 0 } else { us })
    }
    /// Verwirft, was noch nicht zu hören war
    pub fn flush(&self) {
        // SAFETY: gültige Verbindung
        unsafe { (self.lib.flush)(self.p, std::ptr::null_mut()) };
    }
}
impl Drop for Conn {
    fn drop(&mut self) {
        // SAFETY: gültige Verbindung, danach nicht mehr benutzt
        unsafe { (self.lib.free)(self.p) };
    }
}

/// Gibt es ein Ausgabegerät? Die Antwort gilt fünf Sekunden.
pub fn available() -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut g = LAST.lock().unwrap();
    if let Some((t, r)) = *g {
        if t.elapsed() < Duration::from_secs(5) {
            return r;
        }
    }
    let r = Conn::open(Format { rate: 48000, channels: 2, kind: Kind::F32 }, Direction::Play, 40).is_some();
    *g = Some((Instant::now(), r));
    r
}

/// Echtzeit seit einem gemessenen Stand: So weit ist die Wiedergabe hörbar gekommen.
pub struct Clock {
    rate: u32,
    base: u64,
    at: Instant,
    /// so weit wurde geschrieben, weiter kann nichts zu hören sein
    limit: u64,
    last: u64,
    running: bool,
}
impl Clock {
    pub fn new(rate: u32) -> Clock {
        Clock { rate, base: 0, at: Instant::now(), limit: 0, last: 0, running: false }
    }
    /// `written` Zeitschritte sind geschrieben, die letzten davon erst nach `latency` zu hören
    pub fn update(&mut self, written: u64, latency: Duration) {
        self.base = written.saturating_sub((latency.as_secs_f64() * self.rate as f64) as u64);
        self.at = Instant::now();
        self.limit = written;
        self.running = true;
    }
    pub fn pause(&mut self) {
        self.base = self.now();
        self.running = false;
    }
    pub fn now(&mut self) -> u64 {
        let more = if self.running { (self.at.elapsed().as_secs_f64() * self.rate as f64) as u64 } else { 0 };
        self.last = self.last.max((self.base + more).min(self.limit));
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let align = channels * bits / 8;
        let mut v = Vec::new();
        v.extend_from_slice(&tag.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * align as u32).to_le_bytes());
        v.extend_from_slice(&align.to_le_bytes());
        v.extend_from_slice(&bits.to_le_bytes());
        v.extend_from_slice(&0u16.to_le_bytes());
        v
    }

    #[test]
    fn formate() {
        // SAFETY: vollständige Formate
        let p = |v: &[u8]| unsafe { Format::parse(v.as_ptr()) };
        assert_eq!(p(&wave(1, 2, 44100, 16)), Some(Format { rate: 44100, channels: 2, kind: Kind::S16 }));
        assert_eq!(p(&wave(3, 1, 48000, 32)).map(|f| f.kind), Some(Kind::F32));
        assert_eq!(p(&wave(1, 0, 44100, 16)), None);
        assert_eq!(p(&wave(2, 2, 44100, 4)), None); // ADPCM
        assert_eq!(p(&wave(0xFFFE, 2, 48000, 32)), None); // Erweiterung fehlt
        let mut x = wave(0xFFFE, 2, 48000, 32);
        x[16] = 22;
        x.extend_from_slice(&[32, 0, 3, 0, 0, 0, 3, 0, 0, 0]);
        x.extend_from_slice(&SUBTYPE_TAIL);
        assert_eq!(p(&x).map(|f| (f.kind, f.frame())), Some((Kind::F32, 8)));
    }

    #[test]
    fn lautstaerke() {
        let f = Format { rate: 8000, channels: 2, kind: Kind::S16 };
        let mut d: Vec<u8> = [1000i16, -1000].iter().flat_map(|x| x.to_le_bytes()).collect();
        f.scale(&mut d, &[0.5, 1.0]);
        assert_eq!(d, [500i16, -1000].iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
        let f = Format { kind: Kind::S24, channels: 1, ..f };
        let mut d = vec![0x00, 0x00, 0xC0]; // -4194304
        f.scale(&mut d, &[0.5]);
        assert_eq!(d, [0x00, 0x00, 0xE0]);
    }

    #[test]
    fn uhr_laeuft_nie_zurueck() {
        let mut c = Clock::new(48000);
        c.update(4800, Duration::from_millis(50));
        let a = c.now();
        assert!((2400..=4800).contains(&a));
        c.update(4800, Duration::from_millis(100));
        assert!(c.now() >= a);
        c.pause();
        let b = c.now();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(c.now(), b);
    }
}
