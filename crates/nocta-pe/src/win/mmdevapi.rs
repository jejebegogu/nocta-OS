#![allow(non_snake_case)]
//! mmdevapi.dll und avrt.dll: Audiogeräte auflisten, abspielen und aufnehmen (WASAPI).
//!
//! Quellen: Microsoft-Dokumentation zu IMMDeviceEnumerator, IMMDevice, IMMEndpoint, IAudioClient (1 bis
//! 3), IAudioRenderClient, IAudioCaptureClient, IAudioClock(2), ISimpleAudioVolume,
//! IAudioStreamVolume, IAudioSessionControl, ActivateAudioInterfaceAsync.
//!
//! Es gibt je Richtung ein Gerät, die Vorgabe des Audio-Servers; Geräte wählt der Benutzer in Nocta. Nur
//! der gemeinsame Modus wird angeboten, das Umrechnen übernimmt der Server (`audio.rs`). Das Mikrofon
//! wird erst mit IAudioClient::Start geöffnet. Lautstärke des Geräts, Sitzungsverwaltung und
//! Benachrichtigungen über neue Geräte fehlen (KI-PE-056).

use super::audio::{self, Clock, Conn, Direction, Format};
use super::{fs, heap, propstore, sync};
use crate::{teb, wow};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

type HResult = i32;
const S_OK: HResult = 0;
const S_FALSE: HResult = 1;
const E_NOTIMPL: HResult = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: HResult = 0x8000_4002_u32 as i32;
const E_POINTER: HResult = 0x8000_4003_u32 as i32;
const E_ACCESSDENIED: HResult = 0x8007_0005_u32 as i32;
const E_INVALIDARG: HResult = 0x8007_0057_u32 as i32;
const E_NOTFOUND: HResult = 0x8007_0490_u32 as i32;
const NOT_INITIALIZED: HResult = 0x8889_0001_u32 as i32;
const ALREADY_INITIALIZED: HResult = 0x8889_0002_u32 as i32;
const WRONG_ENDPOINT_TYPE: HResult = 0x8889_0003_u32 as i32;
const DEVICE_INVALIDATED: HResult = 0x8889_0004_u32 as i32;
const NOT_STOPPED: HResult = 0x8889_0005_u32 as i32;
const BUFFER_TOO_LARGE: HResult = 0x8889_0006_u32 as i32;
const OUT_OF_ORDER: HResult = 0x8889_0007_u32 as i32;
const UNSUPPORTED_FORMAT: HResult = 0x8889_0008_u32 as i32;
const INVALID_SIZE: HResult = 0x8889_0009_u32 as i32;
const EXCLUSIVE_NOT_ALLOWED: HResult = 0x8889_000E_u32 as i32;
const EVENTHANDLE_NOT_EXPECTED: HResult = 0x8889_0011_u32 as i32;
const EVENTHANDLE_NOT_SET: HResult = 0x8889_0014_u32 as i32;
const BUFFER_EMPTY: HResult = 0x0889_0001;

const FLAG_LOOPBACK: u32 = 0x2_0000;
const FLAG_EVENT: u32 = 0x4_0000;
const BUFFER_SILENT: u32 = 2;
const BUFFER_DISCONTINUITY: u32 = 1;

const RENDER_ID: &str = "{0.0.0.00000000}.{4e6f6374-6100-4175-6469-6f0000000001}";
const CAPTURE_ID: &str = "{0.0.1.00000000}.{4e6f6374-6100-4175-6469-6f0000000002}";

/// Kleinster Puffer in Zeitschritten: drei Perioden
fn min_frames(f: &Format) -> usize {
    3 * f.period()
}

// ---- Strom ------------------------------------------------------------------------------------------------

struct Packet {
    data: Vec<u8>,
    /// Lage im Strom und Uhr bei der Aufnahme (100 ns)
    at: u64,
    time: u64,
    gap: bool,
}

struct Stream {
    format: Format,
    frames: usize,
    flags: u32,
    dir: Direction,
    /// nur Wiedergabe: noch nicht an den Server gegebene Daten
    ring: VecDeque<u8>,
    /// nur Aufnahme
    packets: VecDeque<Packet>,
    gap: bool,
    /// Bereich, den das Programm gerade füllt (GetBuffer): Adresse, Zeitschritte
    lent: usize,
    scratch: Box<[u64]>,
    started: bool,
    quit: bool,
    failed: bool,
    event: usize,
    /// Zeitschritte seit dem letzten Reset
    count: u64,
    clock: Clock,
    generation: u32,
}

/// Was zu einem IAudioClient gehört; die Dienste halten es gemeinsam
struct Client {
    render: bool,
    st: Mutex<Option<Stream>>,
    cv: Condvar,
    volume: Mutex<(f32, bool, Vec<f32>)>,
}
/// Beendet den Thread des Stroms, wenn das letzte COM-Objekt weg ist
struct Owner(Arc<Client>);
impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(s) = self.0.st.lock().unwrap().as_mut() {
            s.quit = true;
        }
        self.0.cv.notify_all();
    }
}

impl Client {
    fn with<R>(&self, f: impl FnOnce(&mut Stream) -> Result<R, HResult>) -> Result<R, HResult> {
        match self.st.lock().unwrap().as_mut() {
            None => Err(NOT_INITIALIZED),
            Some(s) if s.failed => Err(DEVICE_INVALIDATED),
            Some(s) => f(s),
        }
    }
    fn gains(&self, channels: u16) -> Vec<f32> {
        let g = self.volume.lock().unwrap();
        let all = if g.1 { 0.0 } else { g.0 };
        (0..channels as usize).map(|c| all * g.2.get(c).copied().unwrap_or(1.0)).collect()
    }
}

fn signal(event: usize) {
    if event != 0 {
        sync::set_event(event, true);
    }
}

/// Gibt den Puffer im Takt des Servers weiter
fn play(c: &Client, conn: &Conn) {
    let mut latency = Duration::ZERO;
    loop {
        let mut g = c.st.lock().unwrap();
        let s = g.as_mut().unwrap();
        if s.quit {
            return;
        }
        if !s.started {
            drop(c.cv.wait(g).unwrap());
            continue;
        }
        let f = s.format;
        let want = f.period() * f.frame();
        let gen = s.generation;
        let period = Duration::from_millis(10);
        if s.ring.len() < want && latency > period {
            // Der Server hat noch Vorrat: dem Programm Zeit zum Nachfüllen lassen
            signal(s.event);
            latency = latency.saturating_sub(Duration::from_millis(2));
            drop(c.cv.wait_timeout(g, Duration::from_millis(2)).unwrap());
            continue;
        }
        let have = s.ring.len().min(want);
        let mut part: Vec<u8> = s.ring.drain(..have).collect();
        s.count += (have / f.frame()) as u64;
        let event = s.event;
        drop(g);
        signal(event);
        f.scale(&mut part, &c.gains(f.channels));
        part.extend(f.silence((want - have) / f.frame()));
        let ok = conn.write(&part);
        latency = conn.latency();
        let mut g = c.st.lock().unwrap();
        let s = g.as_mut().unwrap();
        if !ok {
            s.failed = true;
            signal(s.event); // sonst wartet das Programm ewig und erfährt nichts
            return;
        }
        if s.generation != gen {
            conn.flush();
            latency = Duration::ZERO;
        } else if s.started {
            // Aufgefüllte Stille gehört nicht zum Strom
            let count = s.count;
            s.clock.update(count, latency.saturating_sub(period.mul_f64((want - have) as f64 / want as f64)));
        }
    }
}

/// Nimmt auf, solange der Strom läuft; dazwischen ist das Mikrofon geschlossen
fn record(c: &Client) {
    let mut conn: Option<Conn> = None;
    loop {
        let mut g = c.st.lock().unwrap();
        let s = g.as_mut().unwrap();
        if s.quit {
            return;
        }
        if !s.started {
            conn = None;
            drop(c.cv.wait(g).unwrap());
            continue;
        }
        let (f, dir) = (s.format, s.dir);
        drop(g);
        if conn.is_none() {
            conn = Conn::open(f, dir, 20);
        }
        let mut data = f.silence(f.period());
        let ok = conn.as_ref().is_some_and(|p| p.read(&mut data));
        let mut g = c.st.lock().unwrap();
        let s = g.as_mut().unwrap();
        if !ok {
            s.failed = true;
            signal(s.event);
            return;
        }
        if !s.started {
            continue;
        }
        let n = f.period();
        if s.packets.len() * n + n > s.frames {
            s.packets.pop_front(); // Programm liest zu langsam
            s.gap = true;
        }
        let gap = std::mem::take(&mut s.gap);
        s.packets.push_back(Packet { data, at: s.count, time: now_100ns(), gap });
        s.count += n as u64;
        let count = s.count;
        s.clock.update(count, Duration::ZERO);
        signal(s.event);
    }
}

/// Wie QueryPerformanceCounter, in 100 ns
fn now_100ns() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: gültiger Zeiger auf timespec
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as u64 * 10_000_000 + t.tv_nsec as u64 / 100
}

// ---- COM-Objekte --------------------------------------------------------------------------------------------

enum Data {
    Enumerator,
    Collection(Vec<bool>),
    /// true: Wiedergabe
    Device(bool),
    Endpoint(bool),
    Props(bool),
    Client(Arc<Owner>),
    Render(Arc<Owner>),
    Capture(Arc<Owner>),
    Clock(Arc<Owner>),
    Clock2(Arc<Owner>),
    Volume(Arc<Owner>),
    Channels(Arc<Owner>),
    Session(Arc<Owner>),
    /// ActivateAudioInterfaceAsync: Ergebnis und Objekt
    Activation(HResult, usize),
}
#[repr(C)]
struct Obj {
    vtbl: usize,
    refs: AtomicU32,
    data: Data,
}

struct Table<const N: usize>([*const (); N]);
// SAFETY: unveränderliche Tabellen von Funktionsadressen
unsafe impl<const N: usize> Sync for Table<N> {}

/// Tabelle einer Schnittstelle: Methoden hinter IUnknown mit den Arten ihrer Argumente nach `this`
/// für 32-Bit-Programme (w: ein Wort, q: 64 Bit, f: float)
macro_rules! vtable {
    ($name:ident, $sigs:ident, $n:literal, [$($f:expr => $a:literal),* $(,)?]) => {
        static $name: Table<$n> = Table([qi as *const (), add as *const (), rel as *const (), $($f as *const ()),*]);
        const $sigs: [&[u8]; $n] = [b"www", b"w", b"w", $(concat!("w", $a).as_bytes()),*];
    };
}
vtable!(ENUMERATOR, ENUMERATOR_S, 8, [
    enum_endpoints => "www",
    default_endpoint => "www",
    device_by_id => "ww",
    ignore_events => "w",
    ignore_events => "w",
]);
vtable!(COLLECTION, COLLECTION_S, 5, [collection_count => "w", collection_item => "ww"]);
vtable!(DEVICE, DEVICE_S, 7, [
    device_activate => "wwww",
    device_props => "ww",
    device_id => "w",
    device_state => "w",
]);
vtable!(ENDPOINT, ENDPOINT_S, 4, [endpoint_flow => "w"]);
vtable!(PROPS, PROPS_S, 8, [
    props_count => "w",
    props_at => "ww",
    props_get => "ww",
    props_set => "ww",
    props_commit => "",
]);
vtable!(CLIENT, CLIENT_S, 21, [
    client_initialize => "wwqqww",
    client_buffer_size => "w",
    client_latency => "w",
    client_padding => "w",
    client_supported => "www",
    client_mix_format => "w",
    client_period => "ww",
    client_start => "",
    client_stop => "",
    client_reset => "",
    client_event => "w",
    client_service => "ww",
    // IAudioClient2
    client_offload => "ww",
    client_properties => "w",
    client_size_limits => "wwww",
    // IAudioClient3
    client_engine_period => "wwwww",
    client_current_period => "ww",
    client_initialize_shared => "wwww",
]);
vtable!(RENDER, RENDER_S, 5, [render_get => "ww", render_release => "ww"]);
vtable!(CAPTURE, CAPTURE_S, 6, [capture_get => "wwwww", capture_release => "w", capture_next => "w"]);
vtable!(CLOCK, CLOCK_S, 6, [clock_frequency => "w", clock_position => "ww", clock_characteristics => "w"]);
vtable!(CLOCK2, CLOCK2_S, 4, [clock2_position => "ww"]);
vtable!(VOLUME, VOLUME_S, 7, [volume_set => "fw", volume_get => "w", mute_set => "ww", mute_get => "w"]);
vtable!(CHANNELS, CHANNELS_S, 8, [
    channels_count => "w",
    channels_set => "wf",
    channels_get => "ww",
    channels_set_all => "ww",
    channels_get_all => "ww",
]);
vtable!(SESSION, SESSION_S, 12, [
    session_state => "w",
    missing1 => "w",
    missing2 => "ww",
    missing1 => "w",
    missing2 => "ww",
    missing1 => "w",
    missing2 => "ww",
    ignore_events => "w",
    ignore_events => "w",
]);
vtable!(ACTIVATION, ACTIVATION_S, 4, [activation_result => "ww"]);

const fn guid(d1: u32, d2: u16, d3: u16, d4: u64) -> [u8; 16] {
    let (a, b, c, d) = (d1.to_le_bytes(), d2.to_le_bytes(), d3.to_le_bytes(), d4.to_be_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}
pub const CLSID_ENUMERATOR: [u8; 16] = guid(0xBCDE_0395, 0xE52F, 0x467C, 0x8E3D_C457_9291_692E);
const IUNKNOWN: [u8; 16] = guid(0, 0, 0, 0xC000_0000_0000_0046);
const IAGILE: [u8; 16] = guid(0x94EA_2B94, 0xE9CC, 0x49E0, 0xC0FF_EE64_CA8F_5B90);
const IENUMERATOR: [u8; 16] = guid(0xA956_64D2, 0x9614, 0x4F35, 0xA746_DE8D_B636_17E6);
const ICOLLECTION: [u8; 16] = guid(0x0BD7_A1BE, 0x7A1A, 0x44DB, 0x8397_CC53_9238_7B5E);
const IDEVICE: [u8; 16] = guid(0xD666_063F, 0x1587, 0x4E43, 0x81F1_B948_E807_363F);
const IENDPOINT: [u8; 16] = guid(0x1BE0_9788, 0x6894, 0x4089, 0x8586_9A2A_6C26_5AC5);
const IPROPS: [u8; 16] = guid(0x886D_8EEB, 0x8CF2, 0x4446, 0x8D02_CDBA_1DBD_CF99);
const ICLIENT: [u8; 16] = guid(0x1CB9_AD4C, 0xDBFA, 0x4C32, 0xB178_C2F5_68A7_03B2);
const ICLIENT2: [u8; 16] = guid(0x726778CD, 0xF60A, 0x4EDA, 0x82DE_E476_10CD_78AA);
const ICLIENT3: [u8; 16] = guid(0x7ED4_EE07, 0x8E67, 0x4CD4, 0x8C1A_2B7A_5987_AD42);
const IRENDER: [u8; 16] = guid(0xF294_ACFC, 0x3146, 0x4483, 0xA7BF_ADDC_A7C2_60E2);
const ICAPTURE: [u8; 16] = guid(0xC8AD_BD64, 0xE71E, 0x48A0, 0xA4DE_185C_395C_D317);
const ICLOCK: [u8; 16] = guid(0xCD63_314F, 0x3FBA, 0x4A1B, 0x812C_EF96_3587_28E7);
const ICLOCK2: [u8; 16] = guid(0x6F49_FF73, 0x6727, 0x49AC, 0xA008_D98C_F5E7_0048);
const IVOLUME: [u8; 16] = guid(0x87CE_5498, 0x68D6, 0x44E5, 0x9215_6DA4_7EF8_83D8);
const ICHANNELS: [u8; 16] = guid(0x9301_4887, 0x242D, 0x4068, 0x8A15_CF5E_93B9_0FE3);
const ISESSION: [u8; 16] = guid(0xF4B1_A599, 0x7266, 0x4319, 0xA8CA_E70A_CB11_E8CD);
const IACTIVATION: [u8; 16] = guid(0x72A2_2D78, 0xCDE4, 0x431D, 0xB8CC_843A_7119_9B6D);

impl Data {
    fn vtable(&self) -> (&'static [*const ()], &'static [&'static [u8]]) {
        match self {
            Data::Enumerator => (&ENUMERATOR.0, &ENUMERATOR_S),
            Data::Collection(_) => (&COLLECTION.0, &COLLECTION_S),
            Data::Device(_) => (&DEVICE.0, &DEVICE_S),
            Data::Endpoint(_) => (&ENDPOINT.0, &ENDPOINT_S),
            Data::Props(_) => (&PROPS.0, &PROPS_S),
            Data::Client(_) => (&CLIENT.0, &CLIENT_S),
            Data::Render(_) => (&RENDER.0, &RENDER_S),
            Data::Capture(_) => (&CAPTURE.0, &CAPTURE_S),
            Data::Clock(_) => (&CLOCK.0, &CLOCK_S),
            Data::Clock2(_) => (&CLOCK2.0, &CLOCK2_S),
            Data::Volume(_) => (&VOLUME.0, &VOLUME_S),
            Data::Channels(_) => (&CHANNELS.0, &CHANNELS_S),
            Data::Session(_) => (&SESSION.0, &SESSION_S),
            Data::Activation(..) => (&ACTIVATION.0, &ACTIVATION_S),
        }
    }
    fn interfaces(&self) -> &'static [[u8; 16]] {
        match self {
            Data::Enumerator => &[IENUMERATOR],
            Data::Collection(_) => &[ICOLLECTION],
            Data::Device(_) => &[IDEVICE],
            Data::Endpoint(_) => &[IENDPOINT],
            Data::Props(_) => &[IPROPS],
            Data::Client(_) => &[ICLIENT, ICLIENT2, ICLIENT3],
            Data::Render(_) => &[IRENDER],
            Data::Capture(_) => &[ICAPTURE],
            Data::Clock(_) => &[ICLOCK],
            Data::Clock2(_) => &[ICLOCK2],
            Data::Volume(_) => &[IVOLUME],
            Data::Channels(_) => &[ICHANNELS],
            Data::Session(_) => &[ISESSION],
            Data::Activation(..) => &[IACTIVATION],
        }
    }
}

fn new(data: Data) -> usize {
    let (methods, sigs) = data.vtable();
    let vtbl = if wow::active() { wow::com_vtable_sig(methods, sigs) } else { methods.as_ptr() as usize };
    Box::into_raw(Box::new(Obj { vtbl, refs: AtomicU32::new(1), data })) as usize
}
unsafe fn give(out: *mut u8, data: Data) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, new(data));
    S_OK
}
unsafe fn fail(out: *mut u8, e: HResult) -> HResult {
    if !out.is_null() {
        wow::put_ptr(out, 0);
    }
    e
}
unsafe fn data<'a>(this: usize) -> &'a Data {
    &(*(this as *const Obj)).data
}

unsafe extern "win64" fn qi(this: usize, iid: *const [u8; 16], out: *mut u8) -> HResult {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let id = iid.read_unaligned();
    if id == IUNKNOWN || id == IAGILE || data(this).interfaces().contains(&id) {
        add(this);
        wow::put_ptr(out, this);
        return S_OK;
    }
    match data(this) {
        Data::Device(r) if id == IENDPOINT => give(out, Data::Endpoint(*r)),
        Data::Clock(c) if id == ICLOCK2 => give(out, Data::Clock2(c.clone())),
        _ => fail(out, E_NOINTERFACE),
    }
}
unsafe extern "win64" fn add(this: usize) -> u32 {
    (*(this as *const Obj)).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn rel(this: usize) -> u32 {
    let left = (*(this as *const Obj)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if left == 0 {
        drop(Box::from_raw(this as *mut Obj));
    }
    left
}
impl Drop for Data {
    fn drop(&mut self) {
        if let Data::Activation(_, p @ 1..) = self {
            // SAFETY: eigenes Objekt, für das die Aktivierung eine Referenz hält
            unsafe { rel(*p) };
        }
    }
}
/// An- und Abmelden von Benachrichtigungen: Es gibt nie eine
extern "win64" fn ignore_events(_this: usize, _p: usize) -> HResult {
    S_OK
}
extern "win64" fn missing1(_this: usize, _a: usize) -> HResult {
    E_NOTIMPL
}
extern "win64" fn missing2(_this: usize, _a: usize, _b: usize) -> HResult {
    E_NOTIMPL
}

/// CoCreateInstance(MMDeviceEnumerator)
///
/// # Safety
/// `iid` und `out` sind gültige Zeiger des Programms.
pub unsafe fn create(iid: *const u8, out: *mut usize) -> HResult {
    let o = new(Data::Enumerator);
    let r = qi(o, iid as *const [u8; 16], out as *mut u8);
    rel(o);
    r
}

// ---- Geräte ----------------------------------------------------------------------------------------------------

/// Datenfluss: 0 Wiedergabe, 1 Aufnahme, 2 beides
unsafe extern "win64" fn enum_endpoints(_this: usize, flow: u32, mask: u32, out: *mut u8) -> HResult {
    if flow > 2 {
        return fail(out, E_INVALIDARG);
    }
    let mut v = Vec::new();
    if mask & 1 != 0 && audio::available() {
        v.extend((flow != 1).then_some(true));
        v.extend((flow != 0).then_some(false));
    }
    give(out, Data::Collection(v))
}
unsafe extern "win64" fn default_endpoint(_this: usize, flow: u32, role: u32, out: *mut u8) -> HResult {
    if flow > 1 || role > 2 {
        return fail(out, E_INVALIDARG);
    }
    if !audio::available() {
        return fail(out, E_NOTFOUND);
    }
    give(out, Data::Device(flow == 0))
}
fn by_id(id: &str) -> Option<bool> {
    let id = id.to_ascii_lowercase();
    match () {
        _ if id == RENDER_ID => Some(true),
        _ if id == CAPTURE_ID => Some(false),
        // DEVINTERFACE_AUDIO_RENDER und _CAPTURE: die jeweilige Vorgabe
        _ if id == "{e6327cad-dcec-4949-ae8a-991e976a79d2}" => Some(true),
        _ if id == "{2eef81be-33fa-4800-9670-1cd474972c3f}" => Some(false),
        _ => None,
    }
}
unsafe extern "win64" fn device_by_id(_this: usize, id: *const u16, out: *mut u8) -> HResult {
    match fs::str_w(id).as_deref().and_then(by_id) {
        Some(r) if audio::available() => give(out, Data::Device(r)),
        _ => fail(out, E_NOTFOUND),
    }
}
unsafe fn devices<'a>(this: usize) -> &'a [bool] {
    match data(this) {
        Data::Collection(v) => v,
        _ => &[],
    }
}
unsafe extern "win64" fn collection_count(this: usize, n: *mut u32) -> HResult {
    if n.is_null() {
        return E_POINTER;
    }
    n.write_unaligned(devices(this).len() as u32);
    S_OK
}
unsafe extern "win64" fn collection_item(this: usize, i: u32, out: *mut u8) -> HResult {
    match devices(this).get(i as usize) {
        Some(&r) => give(out, Data::Device(r)),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe fn renders(this: usize) -> bool {
    matches!(data(this), Data::Device(true) | Data::Endpoint(true) | Data::Props(true))
}
fn new_client(render: bool) -> Data {
    let c = Client { render, st: Mutex::new(None), cv: Condvar::new(), volume: Mutex::new((1.0, false, Vec::new())) };
    Data::Client(Arc::new(Owner(Arc::new(c))))
}
unsafe extern "win64" fn device_activate(this: usize, iid: *const [u8; 16], _ctx: u32, _params: usize, out: *mut u8) -> HResult {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let id = iid.read_unaligned();
    if [ICLIENT, ICLIENT2, ICLIENT3].contains(&id) {
        return give(out, new_client(renders(this)));
    }
    eprintln!("nocta-pe: IMMDevice::Activate: Schnittstelle {} fehlt (KI-PE-056)", super::ole32::guid_string(iid as *const u8));
    fail(out, E_NOINTERFACE)
}
unsafe extern "win64" fn device_props(this: usize, access: u32, out: *mut u8) -> HResult {
    if access != 0 {
        return fail(out, E_ACCESSDENIED); // nur lesen (STGM_READ)
    }
    give(out, Data::Props(renders(this)))
}
unsafe extern "win64" fn device_id(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let w: Vec<u16> = if renders(this) { RENDER_ID } else { CAPTURE_ID }.encode_utf16().chain([0]).collect();
    let p = heap::malloc(2 * w.len());
    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p, 2 * w.len());
    wow::put_ptr(out, p as usize);
    S_OK
}
unsafe extern "win64" fn device_state(_this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(1); // DEVICE_STATE_ACTIVE
    S_OK
}
unsafe extern "win64" fn endpoint_flow(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(!renders(this) as u32);
    S_OK
}

/// PROPERTYKEY aus GUID und Nummer
const fn key(g: [u8; 16], pid: u8) -> propstore::Key {
    let mut k = [0u8; 20];
    let mut i = 0;
    while i < 16 {
        k[i] = g[i];
        i += 1;
    }
    k[16] = pid;
    k
}
const DEVICE_KEYS: [u8; 16] = guid(0xA45C_254E, 0xDF1C, 0x4EFD, 0x8020_67D1_46A8_50E0);
const KEY_FRIENDLY: propstore::Key = key(DEVICE_KEYS, 14);
const KEY_DESC: propstore::Key = key(DEVICE_KEYS, 2);
const KEY_INTERFACE: propstore::Key = key(guid(0x026E_516E, 0xB814, 0x414B, 0x83CD_856D_6FEF_4822), 2);
const KEY_FORMAT: propstore::Key = key(guid(0xF19F_064D, 0x082C, 0x4E27, 0xBC73_6882_A1BB_8E4C), 0);
const KEYS: [propstore::Key; 4] = [KEY_FRIENDLY, KEY_DESC, KEY_INTERFACE, KEY_FORMAT];

unsafe extern "win64" fn props_count(_this: usize, n: *mut u32) -> HResult {
    if n.is_null() {
        return E_POINTER;
    }
    n.write_unaligned(KEYS.len() as u32);
    S_OK
}
unsafe extern "win64" fn props_at(_this: usize, i: u32, out: *mut propstore::Key) -> HResult {
    let Some(k) = KEYS.get(i as usize) else { return E_INVALIDARG };
    out.write_unaligned(*k);
    S_OK
}
unsafe extern "win64" fn props_get(this: usize, k: *const propstore::Key, v: *mut u8) -> HResult {
    if k.is_null() || v.is_null() {
        return E_POINTER;
    }
    let ps = wow::ptr_size();
    std::ptr::write_bytes(v, 0, 8 + 2 * ps);
    let name = if renders(this) { nocta_i18n::pick("Lautsprecher", "Speakers") } else { nocta_i18n::pick("Mikrofon", "Microphone") };
    let text = match k.read_unaligned() {
        KEY_FRIENDLY => format!("{name} (Nocta Audio)"),
        KEY_DESC => name.to_string(),
        KEY_INTERFACE => "Nocta Audio".to_string(),
        KEY_FORMAT => {
            // VT_BLOB: Länge, Zeiger
            (v as *mut u16).write_unaligned(65);
            (v.add(8) as *mut u32).write_unaligned(40);
            wow::put_ptr(v.add(8 + ps), mix_format() as usize);
            return S_OK;
        }
        _ => return S_OK, // VT_EMPTY: nicht vorhanden
    };
    let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let p = heap::malloc(2 * w.len());
    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p, 2 * w.len());
    (v as *mut u16).write_unaligned(31); // VT_LPWSTR
    wow::put_ptr(v.add(8), p as usize);
    S_OK
}
extern "win64" fn props_set(_this: usize, _k: usize, _v: usize) -> HResult {
    E_ACCESSDENIED
}
extern "win64" fn props_commit(_this: usize) -> HResult {
    E_ACCESSDENIED
}

/// Format des Servers: 48 kHz, Stereo, float (WAVEFORMATEXTENSIBLE, 40 Byte, CoTaskMemAlloc)
fn mix_format() -> *mut u8 {
    let mut b = Vec::with_capacity(40);
    for x in [0xFFFEu16, 2] {
        b.extend_from_slice(&x.to_le_bytes());
    }
    for x in [48000u32, 48000 * 8] {
        b.extend_from_slice(&x.to_le_bytes());
    }
    for x in [8u16, 32, 22, 32] {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b.extend_from_slice(&3u32.to_le_bytes()); // vorne links, vorne rechts
    b.extend_from_slice(&guid(3, 0, 0x10, 0x8000_00AA_0038_9B71)); // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT

    // SAFETY: frischer Block dieser Größe
    unsafe {
        let p = heap::malloc(b.len());
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        p
    }
}

// ---- IAudioClient --------------------------------------------------------------------------------------------------

unsafe fn owner<'a>(this: usize) -> &'a Arc<Owner> {
    match data(this) {
        Data::Client(c)
        | Data::Render(c)
        | Data::Capture(c)
        | Data::Clock(c)
        | Data::Clock2(c)
        | Data::Volume(c)
        | Data::Channels(c)
        | Data::Session(c) => c,
        _ => unreachable!("Methode eines anderen Objekts"),
    }
}
unsafe fn client<'a>(this: usize) -> &'a Arc<Client> {
    &owner(this).0
}
fn hr<T>(r: Result<T, HResult>) -> HResult {
    r.err().unwrap_or(S_OK)
}
/// Ergebnis in einen Zeiger des Programms schreiben
unsafe fn put<T>(out: *mut T, r: Result<T, HResult>) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    match r {
        Ok(v) => {
            out.write_unaligned(v);
            S_OK
        }
        Err(e) => e,
    }
}

unsafe fn initialize(this: usize, exclusive: bool, flags: u32, frames: Option<usize>, format: *const u8) -> HResult {
    let c = client(this);
    if exclusive {
        return EXCLUSIVE_NOT_ALLOWED;
    }
    if format.is_null() {
        return E_POINTER;
    }
    let Some(f) = Format::parse(format) else { return UNSUPPORTED_FORMAT };
    let mut g = c.st.lock().unwrap();
    if g.is_some() {
        return ALREADY_INITIALIZED;
    }
    let dir = match (c.render, flags & FLAG_LOOPBACK != 0) {
        (true, false) => Direction::Play,
        (true, true) => Direction::Loopback,
        (false, false) => Direction::Record,
        (false, true) => return WRONG_ENDPOINT_TYPE,
    };
    let conn = if dir == Direction::Play {
        match Conn::open(f, dir, 40) {
            Some(c) => Some(c),
            None => return DEVICE_INVALIDATED,
        }
    } else {
        None
    };
    // Höchstens zwei Sekunden, wie Windows
    let frames = frames.unwrap_or(0).clamp(min_frames(&f), 2 * f.rate as usize);
    *g = Some(Stream {
        format: f,
        frames,
        flags,
        dir,
        ring: VecDeque::new(),
        packets: VecDeque::new(),
        gap: false,
        lent: 0,
        scratch: vec![0u64; (frames * f.frame()).div_ceil(8)].into_boxed_slice(),
        started: false,
        quit: false,
        failed: false,
        event: 0,
        count: 0,
        clock: Clock::new(f.rate),
        generation: 0,
    });
    drop(g);
    let c = c.clone();
    std::thread::Builder::new()
        .name("wasapi".into())
        .spawn(move || match conn {
            Some(p) => play(&c, &p),
            None => record(&c),
        })
        .map_or(DEVICE_INVALIDATED, |_| S_OK)
}
unsafe extern "win64" fn client_initialize(
    this: usize,
    mode: u32,
    flags: u32,
    duration: i64,
    _period: i64,
    format: *const u8,
    _session: usize,
) -> HResult {
    let rate = if format.is_null() { 0 } else { (format.add(4) as *const u32).read_unaligned() } as i64;
    let frames = duration.clamp(0, 100_000_000) * rate / 10_000_000;
    initialize(this, mode != 0, flags, Some(frames as usize), format)
}
unsafe extern "win64" fn client_buffer_size(this: usize, out: *mut u32) -> HResult {
    put(out, client(this).with(|s| Ok(s.frames as u32)))
}
unsafe extern "win64" fn client_latency(this: usize, out: *mut i64) -> HResult {
    put(out, client(this).with(|_| Ok(400_000))) // 40 ms, siehe Conn::open
}
unsafe extern "win64" fn client_padding(this: usize, out: *mut u32) -> HResult {
    put(
        out,
        client(this).with(|s| {
            let waiting = s.packets.iter().map(|p| p.data.len()).sum::<usize>();
            Ok(((s.ring.len() + waiting) / s.format.frame()) as u32)
        }),
    )
}
/// Der Server rechnet um: Was `Format` lesen kann, geht. Sonst wird das Format des Servers vorgeschlagen.
unsafe extern "win64" fn client_supported(_this: usize, mode: u32, format: *const u8, closest: *mut u8) -> HResult {
    if format.is_null() {
        return E_POINTER;
    }
    if !closest.is_null() {
        wow::put_ptr(closest, 0);
    }
    if mode != 0 {
        return UNSUPPORTED_FORMAT;
    }
    if closest.is_null() {
        return if Format::parse(format).is_some() { S_OK } else { E_POINTER };
    }
    if Format::parse(format).is_some() {
        return S_OK;
    }
    wow::put_ptr(closest, mix_format() as usize);
    S_FALSE
}
unsafe extern "win64" fn client_mix_format(_this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, mix_format() as usize);
    S_OK
}
unsafe extern "win64" fn client_period(_this: usize, default: *mut i64, min: *mut i64) -> HResult {
    if default.is_null() && min.is_null() {
        return E_POINTER;
    }
    for p in [default, min].into_iter().filter(|p| !p.is_null()) {
        p.write_unaligned(100_000); // 10 ms
    }
    S_OK
}
unsafe extern "win64" fn client_start(this: usize) -> HResult {
    let c = client(this);
    let r = c.with(|s| {
        if s.started {
            return Err(NOT_STOPPED);
        }
        if s.flags & FLAG_EVENT != 0 && s.event == 0 {
            return Err(EVENTHANDLE_NOT_SET);
        }
        s.started = true;
        Ok(())
    });
    c.cv.notify_all();
    hr(r)
}
unsafe extern "win64" fn client_stop(this: usize) -> HResult {
    let r = client(this).with(|s| {
        let was = std::mem::take(&mut s.started);
        s.clock.pause();
        Ok(was)
    });
    match r {
        Ok(true) => S_OK,
        Ok(false) => S_FALSE,
        Err(e) => e,
    }
}
unsafe extern "win64" fn client_reset(this: usize) -> HResult {
    hr(client(this).with(|s| {
        if s.started {
            return Err(NOT_STOPPED);
        }
        s.ring.clear();
        s.packets.clear();
        s.count = 0;
        s.clock = Clock::new(s.format.rate);
        s.generation += 1;
        Ok(())
    }))
}
unsafe extern "win64" fn client_event(this: usize, event: usize) -> HResult {
    if event == 0 {
        return E_INVALIDARG;
    }
    hr(client(this).with(|s| {
        if s.flags & FLAG_EVENT == 0 {
            return Err(EVENTHANDLE_NOT_EXPECTED);
        }
        s.event = event;
        Ok(())
    }))
}
unsafe extern "win64" fn client_service(this: usize, iid: *const [u8; 16], out: *mut u8) -> HResult {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let o = owner(this).clone();
    let dir = match o.0.with(|s| Ok(s.dir)) {
        Ok(d) => d,
        Err(e) => return fail(out, e),
    };
    let play = dir == Direction::Play;
    let d = match iid.read_unaligned() {
        IRENDER if play => Data::Render(o),
        ICAPTURE if !play => Data::Capture(o),
        IRENDER | ICAPTURE => return fail(out, WRONG_ENDPOINT_TYPE),
        ICLOCK => Data::Clock(o),
        ICLOCK2 => Data::Clock2(o),
        IVOLUME => Data::Volume(o),
        ICHANNELS => Data::Channels(o),
        ISESSION => Data::Session(o),
        _ => {
            eprintln!(
                "nocta-pe: IAudioClient::GetService: Schnittstelle {} fehlt (KI-PE-056)",
                super::ole32::guid_string(iid as *const u8)
            );
            return fail(out, E_NOINTERFACE);
        }
    };
    give(out, d)
}
unsafe extern "win64" fn client_offload(_this: usize, _category: u32, out: *mut i32) -> HResult {
    put(out, Ok(0))
}
/// Kategorie und Optionen sind Hinweise, aus denen der Server hier nichts macht
unsafe extern "win64" fn client_properties(_this: usize, p: usize) -> HResult {
    if p == 0 {
        E_POINTER
    } else {
        S_OK
    }
}
extern "win64" fn client_size_limits(_this: usize, _f: usize, _event: u32, _min: usize, _max: usize) -> HResult {
    0x8889_0022_u32 as i32 // AUDCLNT_E_OFFLOAD_MODE_ONLY
}
unsafe extern "win64" fn client_engine_period(
    _this: usize,
    format: *const u8,
    default: *mut u32,
    fundamental: *mut u32,
    min: *mut u32,
    max: *mut u32,
) -> HResult {
    if format.is_null() {
        return E_POINTER;
    }
    let Some(f) = Format::parse(format) else { return UNSUPPORTED_FORMAT };
    for p in [default, fundamental, min, max].into_iter().filter(|p| !p.is_null()) {
        p.write_unaligned(f.period() as u32);
    }
    S_OK
}
unsafe extern "win64" fn client_current_period(_this: usize, format: *mut u8, frames: *mut u32) -> HResult {
    if format.is_null() || frames.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(format, mix_format() as usize);
    frames.write_unaligned(480);
    S_OK
}
unsafe extern "win64" fn client_initialize_shared(this: usize, flags: u32, _period: u32, format: *const u8, _session: usize) -> HResult {
    initialize(this, false, flags, None, format)
}

// ---- Wiedergabe und Aufnahme -------------------------------------------------------------------------------------------

unsafe extern "win64" fn render_get(this: usize, frames: u32, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, 0);
    hr(client(this).with(|s| {
        if s.lent != 0 {
            return Err(OUT_OF_ORDER);
        }
        if frames as usize > s.frames - (s.ring.len() / s.format.frame()).min(s.frames) {
            return Err(BUFFER_TOO_LARGE);
        }
        s.lent = frames as usize;
        // SAFETY: `out` ist geprüft; der Puffer lebt so lange wie der Strom
        unsafe { wow::put_ptr(out, s.scratch.as_mut_ptr() as usize) };
        Ok(())
    }))
}
unsafe extern "win64" fn render_release(this: usize, frames: u32, flags: u32) -> HResult {
    let c = client(this);
    let r = c.with(|s| {
        let n = frames as usize;
        if n > s.lent {
            return Err(if s.lent == 0 { OUT_OF_ORDER } else { INVALID_SIZE });
        }
        s.lent = 0;
        if flags & BUFFER_SILENT != 0 {
            s.ring.extend(s.format.silence(n));
        } else {
            // SAFETY: n ist höchstens so groß wie der verliehene Bereich in `scratch`
            s.ring.extend(unsafe { std::slice::from_raw_parts(s.scratch.as_ptr() as *const u8, n * s.format.frame()) });
        }
        Ok(())
    });
    c.cv.notify_all();
    hr(r)
}
unsafe extern "win64" fn capture_get(
    this: usize,
    out: *mut u8,
    frames: *mut u32,
    flags: *mut u32,
    at: *mut u64,
    time: *mut u64,
) -> HResult {
    if out.is_null() || frames.is_null() || flags.is_null() {
        return E_POINTER;
    }
    frames.write_unaligned(0);
    let r = client(this).with(|s| {
        if s.lent != 0 {
            return Err(OUT_OF_ORDER);
        }
        let Some(p) = s.packets.front() else { return Ok(false) };
        let n = p.data.len() / s.format.frame();
        // SAFETY: Zeiger des Programms, oben geprüft; ein Paket passt immer in `scratch`
        unsafe {
            std::ptr::copy_nonoverlapping(p.data.as_ptr(), s.scratch.as_mut_ptr() as *mut u8, p.data.len());
            wow::put_ptr(out, s.scratch.as_ptr() as usize);
            frames.write_unaligned(n as u32);
            flags.write_unaligned(if p.gap { BUFFER_DISCONTINUITY } else { 0 });
            if !at.is_null() {
                at.write_unaligned(p.at);
            }
            if !time.is_null() {
                time.write_unaligned(p.time);
            }
        }
        s.lent = n;
        Ok(true)
    });
    match r {
        Ok(true) => S_OK,
        Ok(false) => BUFFER_EMPTY,
        Err(e) => e,
    }
}
/// 0 Zeitschritte: Das Paket bleibt liegen und kommt beim nächsten GetBuffer wieder
unsafe extern "win64" fn capture_release(this: usize, frames: u32) -> HResult {
    hr(client(this).with(|s| {
        if frames as usize != s.lent && frames != 0 {
            return Err(if s.lent == 0 { OUT_OF_ORDER } else { INVALID_SIZE });
        }
        if frames != 0 {
            s.packets.pop_front();
        }
        s.lent = 0;
        Ok(())
    }))
}
unsafe extern "win64" fn capture_next(this: usize, out: *mut u32) -> HResult {
    put(out, client(this).with(|s| Ok(s.packets.front().map_or(0, |p| p.data.len() / s.format.frame()) as u32)))
}

// ---- Uhr, Lautstärke, Sitzung --------------------------------------------------------------------------------------------

/// Einheit der Position: Byte je Sekunde, damit Position / Frequenz Sekunden ergibt
unsafe extern "win64" fn clock_frequency(this: usize, out: *mut u64) -> HResult {
    put(out, client(this).with(|s| Ok(s.format.rate as u64 * s.format.frame() as u64)))
}
unsafe fn position(this: usize, out: *mut u64, time: *mut u64, bytes: bool) -> HResult {
    if !time.is_null() {
        time.write_unaligned(now_100ns());
    }
    put(out, client(this).with(|s| Ok(s.clock.now() * if bytes { s.format.frame() as u64 } else { 1 })))
}
unsafe extern "win64" fn clock_position(this: usize, out: *mut u64, time: *mut u64) -> HResult {
    position(this, out, time, true)
}
unsafe extern "win64" fn clock_characteristics(_this: usize, out: *mut u32) -> HResult {
    put(out, Ok(1)) // AUDIOCLOCK_CHARACTERISTIC_FIXED_FREQ
}
unsafe extern "win64" fn clock2_position(this: usize, out: *mut u64, time: *mut u64) -> HResult {
    position(this, out, time, false)
}

unsafe extern "win64" fn volume_set(this: usize, v: f32, _ctx: usize) -> HResult {
    if !(0.0..=1.0).contains(&v) {
        return E_INVALIDARG;
    }
    client(this).volume.lock().unwrap().0 = v;
    S_OK
}
unsafe extern "win64" fn volume_get(this: usize, out: *mut f32) -> HResult {
    put(out, Ok(client(this).volume.lock().unwrap().0))
}
unsafe extern "win64" fn mute_set(this: usize, m: i32, _ctx: usize) -> HResult {
    client(this).volume.lock().unwrap().1 = m != 0;
    S_OK
}
unsafe extern "win64" fn mute_get(this: usize, out: *mut i32) -> HResult {
    put(out, Ok(client(this).volume.lock().unwrap().1 as i32))
}
unsafe fn channel_count(this: usize) -> Result<u32, HResult> {
    client(this).with(|s| Ok(s.format.channels as u32))
}
unsafe extern "win64" fn channels_count(this: usize, out: *mut u32) -> HResult {
    put(out, channel_count(this))
}
unsafe fn set_channels(this: usize, first: u32, v: &[f32]) -> HResult {
    let n = match channel_count(this) {
        Ok(n) => n,
        Err(e) => return e,
    };
    if first + v.len() as u32 > n || !v.iter().all(|x| (0.0..=1.0).contains(x)) {
        return E_INVALIDARG;
    }
    let mut g = client(this).volume.lock().unwrap();
    g.2.resize(n as usize, 1.0);
    g.2[first as usize..first as usize + v.len()].copy_from_slice(v);
    S_OK
}
unsafe extern "win64" fn channels_set(this: usize, i: u32, v: f32) -> HResult {
    if i > 64 {
        return E_INVALIDARG;
    }
    set_channels(this, i, &[v])
}
unsafe extern "win64" fn channels_get(this: usize, i: u32, out: *mut f32) -> HResult {
    match channel_count(this) {
        Ok(n) if i < n => put(out, Ok(client(this).volume.lock().unwrap().2.get(i as usize).copied().unwrap_or(1.0))),
        Ok(_) => E_INVALIDARG,
        Err(e) => e,
    }
}
unsafe extern "win64" fn channels_set_all(this: usize, n: u32, v: *const f32) -> HResult {
    if v.is_null() {
        return E_POINTER;
    }
    if channel_count(this) != Ok(n) {
        return E_INVALIDARG;
    }
    let v: Vec<f32> = (0..n as usize).map(|i| v.add(i).read_unaligned()).collect();
    set_channels(this, 0, &v)
}
unsafe extern "win64" fn channels_get_all(this: usize, n: u32, out: *mut f32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    (0..n).map(|i| channels_get(this, i, out.add(i as usize))).find(|&r| r != S_OK).unwrap_or(S_OK)
}
unsafe extern "win64" fn session_state(this: usize, out: *mut u32) -> HResult {
    put(out, client(this).with(|s| Ok(s.started as u32))) // AudioSessionStateInactive/Active
}

// ---- ActivateAudioInterfaceAsync ----------------------------------------------------------------------------------------------

unsafe extern "win64" fn activation_result(this: usize, result: *mut i32, out: *mut u8) -> HResult {
    let Data::Activation(r, p) = data(this) else { return E_INVALIDARG };
    if result.is_null() || out.is_null() {
        return E_POINTER;
    }
    result.write_unaligned(*r);
    if *p != 0 {
        add(*p);
    }
    wow::put_ptr(out, *p);
    S_OK
}
/// Das Ergebnis steht sofort fest; der Rückruf kommt trotzdem aus einem anderen Thread, wie Programme
/// es erwarten
unsafe extern "win64" fn ActivateAudioInterfaceAsync(
    path: *const u16,
    iid: *const [u8; 16],
    _params: usize,
    handler: usize,
    out: *mut u8,
) -> HResult {
    if iid.is_null() || handler == 0 || out.is_null() {
        return E_POINTER;
    }
    let device = fs::str_w(path).as_deref().and_then(by_id).filter(|_| audio::available());
    let (result, object) = match device {
        None => (E_NOTFOUND, 0),
        Some(_) if ![ICLIENT, ICLIENT2, ICLIENT3].contains(&iid.read_unaligned()) => (E_NOINTERFACE, 0),
        Some(r) => (S_OK, new(new_client(r))),
    };
    let op = new(Data::Activation(result, object));
    add(op);
    wow::put_ptr(out, op);
    let method = |i: usize| wow::get_ptr((wow::get_ptr(handler as *const u8) + i * wow::ptr_size()) as *const u8);
    wow::call_app(method(1), &[handler]); // AddRef
    let (completed, release) = (method(3), method(2));
    sync::spawn_app_thread(move || {
        // SAFETY: IActivateAudioInterfaceCompletionHandler des Programms, bis zum Release gültig
        unsafe {
            wow::call_app(completed, &[handler, op]);
            wow::call_app(release, &[handler]);
            rel(op);
        }
    });
    S_OK
}

// ---- avrt.dll --------------------------------------------------------------------------------------------------------------------

/// Vorrang für Audio-Threads vergibt unter Linux der Audio-Server für seine eigenen; Programme laufen
/// mit normalem Vorrang weiter
unsafe extern "win64" fn AvSetMmThreadCharacteristicsW(_task: *const u16, _index: *mut u32) -> usize {
    teb::set_last_error(50); // ERROR_NOT_SUPPORTED
    0
}
unsafe extern "win64" fn AvSetMmThreadCharacteristicsA(_task: *const u8, _index: *mut u32) -> usize {
    AvSetMmThreadCharacteristicsW(std::ptr::null(), std::ptr::null_mut())
}
extern "win64" fn AvRevertMmThreadCharacteristics(_h: usize) -> i32 {
    teb::set_last_error(6); // ERROR_INVALID_HANDLE
    0
}
extern "win64" fn AvSetMmThreadPriority(_h: usize, _p: i32) -> i32 {
    teb::set_last_error(6);
    0
}

macro_rules! t {
    ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
}
pub fn exports() -> super::ExportTable {
    t![ActivateAudioInterfaceAsync]
}
pub fn avrt_exports() -> super::ExportTable {
    t![AvSetMmThreadCharacteristicsW, AvSetMmThreadCharacteristicsA, AvRevertMmThreadCharacteristics, AvSetMmThreadPriority]
}
