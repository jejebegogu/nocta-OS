//! DXGI für das Software-Gerät: Gerät, Adapter, Fabrik, Flächen und Bildketten.
//!
//! Quellen: Microsoft-Dokumentation „DXGI“ (IDXGIDevice1, IDXGIAdapter1, IDXGIFactory2, IDXGISurface1,
//! IDXGISwapChain1, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_CHAIN_DESC1, DXGI_PRESENT); Reihenfolge der Methoden
//! aus den Windows-Metadaten.
//! Grenzen (KI-PE-077): Bildketten zeigen immer im Fenster, nie im Vollbild; Present wartet nicht auf
//! den Bildwechsel; Flächen lassen sich nicht zwischen Prozessen teilen.

use super::com::*;
use super::d3d10::{self, Texture};
use super::surface::{pixel_bytes, Surface};
use crate::win::user32;
use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub const IOBJECT: Iid = guid(0xaec2_2fb8, 0x76f3, 0x4639, 0x9be0_28eb_43a6_7a2e);
pub const ISUBOBJECT: Iid = guid(0x3d3e_0379, 0xf9de, 0x4d58, 0xbb6c_18d6_2992_f1a6);
const IRESOURCE: Iid = guid(0x035f_3ab4, 0x482e, 0x4e50, 0xb41f_8a7f_8bd8_960b);
const ISURFACE: Iid = guid(0xcafc_b56c, 0x6ac3, 0x4889, 0xbf47_9e23_bbd2_60ec);
const ISURFACE1: Iid = guid(0x4ae6_3092, 0x6327, 0x4c1b, 0x80ae_bfe1_2ea3_2b86);
const IADAPTER: Iid = guid(0x2411_e7e1, 0x12ac, 0x4ccf, 0xbd14_9798_e853_4dc0);
const IADAPTER1: Iid = guid(0x2903_8f61, 0x3839, 0x4626, 0x91fd_0868_7901_1a05);
const ISWAPCHAIN: Iid = guid(0x310d_36a0, 0xd2e7, 0x4c0a, 0xaa04_6a9d_23b8_886a);
const ISWAPCHAIN1: Iid = guid(0x790a_45f7, 0x0d42, 0x4876, 0x983a_0a55_cfe6_f4aa);
const IFACTORY: Iid = guid(0x7b71_66ec, 0x21c7, 0x44ae, 0xb21a_c9ae_321a_e369);
const IFACTORY1: Iid = guid(0x770a_ae78, 0xf26f, 0x4dba, 0xa829_253c_83d1_b387);
const IFACTORY2: Iid = guid(0x50c8_3a1c, 0xe072, 0x4c48, 0x87b0_3630_fa36_a6d0);
pub const IDEVICE: Iid = guid(0x54ec_77fa, 0x1377, 0x44e6, 0x8c32_88fd_5f44_c84c);
const IDEVICE1: Iid = guid(0x77db_970f, 0x6276, 0x48ba, 0xba28_0701_43b4_392c);

// ---- Gerät (zweite Schnittstelle des Direct3D-Geräts) --------------------------------------------------

interface!(pub DEVICE, [IOBJECT, IDEVICE, IDEVICE1], {
    set_private_data => b"wwww",
    set_private_interface => b"www",
    get_private_data => b"wwww",
    device_parent => b"www",
    device_adapter => b"ww",
    device_create_surface => b"wwwwww",
    device_residency => b"wwww",
    device_set_priority => b"ww",
    device_get_priority => b"ww",
    device_set_latency => b"ww",
    device_get_latency => b"ww",
});

/// Was ein Gerät für DXGI merkt
pub struct DeviceState {
    latency: AtomicU32,
    priority: AtomicU32,
}
impl Default for DeviceState {
    fn default() -> DeviceState {
        DeviceState { latency: AtomicU32::new(3), priority: AtomicU32::new(0) }
    }
}
unsafe fn state<'a>(this: usize) -> &'a DeviceState {
    &data::<d3d10::Device>(this).dxgi
}
/// Übergeordnetes Objekt des Geräts ist der Adapter
unsafe extern "win64" fn device_parent(_this: usize, iid: *const Iid, out: *mut u8) -> HResult {
    give_as(iid, out, Adapter)
}
unsafe extern "win64" fn device_adapter(_this: usize, out: *mut u8) -> HResult {
    give(out, Adapter)
}
unsafe extern "win64" fn device_create_surface(
    this: usize,
    desc: *const [u32; 5],
    n: u32,
    _usage: u32,
    _shared: usize,
    out: *mut u8,
) -> HResult {
    if desc.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let [w, h, format, samples, _] = desc.read_unaligned();
    if samples > 1 {
        gap("Kantenglättung über Mehrfachabtastung");
        return fail(out, DXGI_ERROR_UNSUPPORTED);
    }
    for i in 0..n as usize {
        let Some(t) = Texture::new(this, w, h, format) else { return fail(out, E_INVALIDARG) };
        let t = Ref::adopt(new(t));
        let r = qi(t.ptr(), &ISURFACE, out.add(i * wow::ptr_size()));
        if r != S_OK {
            return r;
        }
    }
    S_OK
}
unsafe extern "win64" fn device_residency(_this: usize, _list: usize, out: *mut u32, n: u32) -> HResult {
    for i in 0..n as usize {
        out.add(i).write_unaligned(1); // DXGI_RESIDENCY_FULLY_RESIDENT
    }
    S_OK
}
unsafe extern "win64" fn device_set_priority(this: usize, priority: i32) -> HResult {
    if !(-7..=7).contains(&priority) {
        return E_INVALIDARG;
    }
    state(this).priority.store(priority as u32, Ordering::Relaxed);
    S_OK
}
unsafe extern "win64" fn device_get_priority(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(state(this).priority.load(Ordering::Relaxed));
    S_OK
}
/// 0 stellt die Vorgabe (3) wieder her, erlaubt sind höchstens 16 Bilder.
unsafe extern "win64" fn device_set_latency(this: usize, n: u32) -> HResult {
    if n > 16 {
        return DXGI_ERROR_INVALID_CALL;
    }
    state(this).latency.store(if n == 0 { 3 } else { n }, Ordering::Relaxed);
    S_OK
}
unsafe extern "win64" fn device_get_latency(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return DXGI_ERROR_INVALID_CALL;
    }
    out.write_unaligned(state(this).latency.load(Ordering::Relaxed));
    S_OK
}

// ---- Adapter und Fabrik --------------------------------------------------------------------------------

struct Adapter;
interface!(ADAPTER, [IOBJECT, IADAPTER, IADAPTER1], {
    set_private_data => b"wwww",
    set_private_interface => b"www",
    get_private_data => b"wwww",
    adapter_parent => b"www",
    adapter_outputs => b"www",
    adapter_desc => b"ww",
    adapter_supports => b"www",
    adapter_desc1 => b"ww",
});
impl Class for Adapter {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&ADAPTER] }
    }
}
unsafe extern "win64" fn adapter_parent(_this: usize, iid: *const Iid, out: *mut u8) -> HResult {
    give_as(iid, out, Factory::default())
}
/// Am Software-Gerät hängt auch unter Windows kein Bildschirm.
unsafe extern "win64" fn adapter_outputs(_this: usize, _i: u32, out: *mut u8) -> HResult {
    fail(out, DXGI_ERROR_NOT_FOUND)
}
/// DXGI_ADAPTER_DESC; Hersteller und Gerät sind die Nummern, an denen Programme das
/// Software-Gerät erkennen (Dokumentation „Windows Advanced Rasterization Platform“).
unsafe fn put_adapter(out: *mut u8) -> usize {
    let mut name = [0u16; 128];
    for (to, c) in name.iter_mut().zip("Nocta Software-Grafik".encode_utf16()) {
        *to = c;
    }
    (out as *mut [u16; 128]).write_unaligned(name);
    let ids = out.add(256) as *mut u32;
    for (i, v) in [0x1414u32, 0x8C, 0, 0].into_iter().enumerate() {
        ids.add(i).write_unaligned(v);
    }
    let ps = wow::ptr_size();
    let mut at = 256 + 16;
    // Eigener Bildspeicher keiner, gemeinsamer: 1 GiB des Hauptspeichers
    for v in [0usize, 0, 1 << 30] {
        wow::put_ptr(out.add(at), v);
        at += ps;
    }
    (out.add(at) as *mut u64).write_unaligned(1); // AdapterLuid
    at + 8
}
unsafe extern "win64" fn adapter_desc(_this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    put_adapter(out);
    S_OK
}
unsafe extern "win64" fn adapter_desc1(_this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;
    let at = put_adapter(out);
    (out.add(at) as *mut u32).write_unaligned(DXGI_ADAPTER_FLAG_SOFTWARE);
    S_OK
}
unsafe extern "win64" fn adapter_supports(_this: usize, iid: *const Iid, version: *mut i64) -> HResult {
    if iid.is_null() {
        return E_INVALIDARG;
    }
    let known = [d3d10::IDEVICE, d3d10::IDEVICE1].contains(&iid.read_unaligned());
    if !known {
        return DXGI_ERROR_UNSUPPORTED;
    }
    if !version.is_null() {
        version.write_unaligned(1 << 48);
    }
    S_OK
}

#[derive(Default)]
struct Factory {
    window: Mutex<usize>,
}
interface!(FACTORY, [IOBJECT, IFACTORY, IFACTORY1, IFACTORY2], {
    set_private_data => b"wwww",
    set_private_interface => b"www",
    get_private_data => b"wwww",
    no_parent => b"www",
    factory_adapters => b"www",
    factory_associate => b"www",
    factory_association => b"ww",
    factory_swap_chain => b"wwww",
    factory_software => b"www",
    factory_adapters => b"www",
    yes => b"w",
    no => b"w",
    factory_for_hwnd => b"wwwwwww",
    factory_for_core => b"wwwwww",
    factory_shared_luid => b"www",
    factory_register => b"wwww",
    factory_register_event => b"www",
    nothing => b"ww",
    factory_register => b"wwww",
    factory_register_event => b"www",
    nothing => b"ww",
    factory_for_composition => b"wwwww",
});
impl Class for Factory {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&FACTORY] }
    }
}
unsafe extern "win64" fn no_parent(_this: usize, _iid: usize, out: *mut u8) -> HResult {
    fail(out, E_NOINTERFACE)
}
extern "win64" fn yes(_this: usize) -> i32 {
    1
}
extern "win64" fn no(_this: usize) -> i32 {
    0
}
extern "win64" fn nothing(_this: usize, _a: usize) {}
unsafe extern "win64" fn factory_adapters(_this: usize, i: u32, out: *mut u8) -> HResult {
    if i == 0 {
        give(out, Adapter)
    } else {
        fail(out, DXGI_ERROR_NOT_FOUND)
    }
}
/// Die Fahnen betreffen Alt+Eingabe und Vollbild, beides gibt es hier nicht.
unsafe extern "win64" fn factory_associate(this: usize, hwnd: usize, _flags: u32) -> HResult {
    *data::<Factory>(this).window.lock().unwrap() = hwnd;
    S_OK
}
unsafe extern "win64" fn factory_association(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return DXGI_ERROR_INVALID_CALL;
    }
    wow::put_ptr(out, *data::<Factory>(this).window.lock().unwrap());
    S_OK
}
unsafe extern "win64" fn factory_software(_this: usize, _module: usize, out: *mut u8) -> HResult {
    fail(out, DXGI_ERROR_UNSUPPORTED)
}
unsafe extern "win64" fn factory_shared_luid(_this: usize, _handle: usize, _out: usize) -> HResult {
    gap("Teilen von Flächen");
    E_NOTIMPL
}
/// Das Programm will hören, wenn sein Fenster verdeckt ist oder die 3D-Darstellung wechselt.
/// Beides meldet Nocta nie; die Anmeldung bekommt eine Kennung.
unsafe extern "win64" fn factory_register(_this: usize, _hwnd: usize, _message: u32, cookie: *mut u32) -> HResult {
    factory_register_event(0, 0, cookie)
}
unsafe extern "win64" fn factory_register_event(_this: usize, _event: usize, cookie: *mut u32) -> HResult {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if cookie.is_null() {
        return E_INVALIDARG;
    }
    cookie.write_unaligned(NEXT.fetch_add(1, Ordering::Relaxed));
    S_OK
}
unsafe extern "win64" fn factory_for_core(
    _this: usize,
    _dev: usize,
    _window: usize,
    _desc: usize,
    _output: usize,
    out: *mut u8,
) -> HResult {
    gap("Bildkette für ein CoreWindow");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn factory_for_composition(_this: usize, _dev: usize, _desc: usize, _output: usize, out: *mut u8) -> HResult {
    gap("Bildkette für DirectComposition");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn factory_swap_chain(this: usize, device: usize, desc: *const u8, out: *mut u8) -> HResult {
    if desc.is_null() || out.is_null() {
        return DXGI_ERROR_INVALID_CALL;
    }
    // DXGI_SWAP_CHAIN_DESC: ModeDesc (28 Byte), SampleDesc, Usage, Count, Fenster, Windowed, SwapEffect, Flags
    let word = |at: usize| (desc.add(at) as *const u32).read_unaligned();
    let ps = wow::ptr_size();
    let tail = 44usize.next_multiple_of(ps);
    let hwnd = wow::get_ptr(desc.add(tail));
    let after = tail + ps;
    let d = ChainDesc {
        w: word(0),
        h: word(4),
        format: word(16),
        samples: word(28),
        usage: word(36),
        count: word(40),
        effect: word(after + 4),
        flags: word(after + 8),
        ..ChainDesc::default()
    };
    let r = create_chain(this, device, hwnd, d, out);
    if r == S_OK {
        // Ausgelassene Maße schreibt Windows in die Beschreibung des Programms nicht zurück.
        return r;
    }
    fail(out, r)
}
unsafe extern "win64" fn factory_for_hwnd(
    this: usize,
    device: usize,
    hwnd: usize,
    desc: *const [u32; 12],
    _full: usize,
    _output: usize,
    out: *mut u8,
) -> HResult {
    if desc.is_null() || out.is_null() {
        return DXGI_ERROR_INVALID_CALL;
    }
    let [w, h, format, _stereo, samples, _, usage, count, scaling, effect, alpha, flags] = desc.read_unaligned();
    let r = create_chain(this, device, hwnd, ChainDesc { w, h, format, samples, usage, count, scaling, effect, alpha, flags }, out);
    if r == S_OK {
        r
    } else {
        fail(out, r)
    }
}

// ---- Bildkette -----------------------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct ChainDesc {
    w: u32,
    h: u32,
    format: u32,
    samples: u32,
    usage: u32,
    count: u32,
    scaling: u32,
    effect: u32,
    alpha: u32,
    flags: u32,
}
struct Chain {
    device: Ref,
    factory: Ref,
    hwnd: usize,
    desc: Mutex<ChainDesc>,
    /// Alle Puffer sind derselbe: Sein Inhalt bleibt nach Present stehen, was jede Betriebsart erlaubt.
    buffer: Mutex<Ref>,
    presents: AtomicU32,
    background: Mutex<[f32; 4]>,
}
interface!(CHAIN, [IOBJECT, ISUBOBJECT, ISWAPCHAIN, ISWAPCHAIN1], {
    set_private_data => b"wwww",
    set_private_interface => b"www",
    get_private_data => b"wwww",
    chain_parent => b"www",
    chain_device => b"www",
    chain_present => b"www",
    chain_buffer => b"wwww",
    chain_set_full => b"www",
    chain_get_full => b"www",
    chain_desc => b"ww",
    chain_resize => b"wwwwww",
    chain_resize_target => b"ww",
    chain_output => b"ww",
    chain_statistics => b"ww",
    chain_count => b"ww",
    chain_desc1 => b"ww",
    chain_full_desc => b"ww",
    chain_hwnd => b"ww",
    chain_core => b"www",
    chain_present1 => b"wwww",
    no => b"w",
    chain_restrict => b"ww",
    chain_set_background => b"ww",
    chain_get_background => b"ww",
    chain_set_rotation => b"ww",
    chain_get_rotation => b"ww",
});
impl Class for Chain {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&CHAIN] }
    }
}
unsafe fn create_chain(factory: usize, device: usize, hwnd: usize, mut d: ChainDesc, out: *mut u8) -> HResult {
    if hwnd == 0 || d.count > 16 || ours::<d3d10::Device>(device).is_none() {
        return DXGI_ERROR_INVALID_CALL;
    }
    if d.samples > 1 || pixel_bytes(d.format) != Some(4) || !super::surface::is_bgr(d.format) {
        gap("Bildkette in diesem Format");
        return DXGI_ERROR_UNSUPPORTED;
    }
    d.samples = 1;
    if d.w == 0 || d.h == 0 {
        let Some((w, h)) = user32::client_size(hwnd) else { return DXGI_ERROR_INVALID_CALL };
        d.w = if d.w == 0 { w.max(1) as u32 } else { d.w };
        d.h = if d.h == 0 { h.max(1) as u32 } else { d.h };
    }
    let Some(t) = Texture::new(device, d.w, d.h, d.format) else { return E_INVALIDARG };
    let chain = Chain {
        device: Ref::new(device),
        factory: Ref::new(factory),
        hwnd,
        desc: Mutex::new(d),
        buffer: Mutex::new(Ref::adopt(new(t))),
        presents: AtomicU32::new(0),
        background: Mutex::new([0.0, 0.0, 0.0, 1.0]),
    };
    give(out, chain)
}
unsafe extern "win64" fn chain_parent(this: usize, iid: *const Iid, out: *mut u8) -> HResult {
    pass(&data::<Chain>(this).factory, iid, out)
}
unsafe extern "win64" fn chain_device(this: usize, iid: *const Iid, out: *mut u8) -> HResult {
    pass(&data::<Chain>(this).device, iid, out)
}
/// Ein gehaltenes Objekt unter der verlangten Schnittstelle herausgeben
unsafe fn pass(r: &Ref, iid: *const Iid, out: *mut u8) -> HResult {
    qi(r.ptr(), iid, out)
}
const DXGI_PRESENT_TEST: u32 = 1;
unsafe extern "win64" fn chain_present(this: usize, _interval: u32, flags: u32) -> HResult {
    let c = data::<Chain>(this);
    if flags & DXGI_PRESENT_TEST != 0 {
        return S_OK;
    }
    let s = {
        let b = c.buffer.lock().unwrap();
        data::<Texture>(b.ptr()).surface.clone()
    };
    s.show(c.hwnd);
    c.presents.fetch_add(1, Ordering::Relaxed);
    S_OK
}
/// Geänderte Rechtecke sind nur ein Hinweis; das ganze Bild stimmt immer.
unsafe extern "win64" fn chain_present1(this: usize, interval: u32, flags: u32, _params: usize) -> HResult {
    chain_present(this, interval, flags)
}
unsafe extern "win64" fn chain_buffer(this: usize, i: u32, iid: *const Iid, out: *mut u8) -> HResult {
    let c = data::<Chain>(this);
    if i >= c.desc.lock().unwrap().count.max(1) {
        return fail(out, DXGI_ERROR_INVALID_CALL);
    }
    let b = c.buffer.lock().unwrap().clone();
    pass(&b, iid, out)
}
const DXGI_ERROR_NOT_CURRENTLY_AVAILABLE: HResult = 0x887A_0022_u32 as i32;
unsafe extern "win64" fn chain_set_full(_this: usize, full: i32, _output: usize) -> HResult {
    if full == 0 {
        return S_OK;
    }
    gap("Vollbild über DXGI");
    DXGI_ERROR_NOT_CURRENTLY_AVAILABLE
}
unsafe extern "win64" fn chain_get_full(_this: usize, full: *mut i32, output: *mut u8) -> HResult {
    if !full.is_null() {
        full.write_unaligned(0);
    }
    fail(output, S_OK)
}
unsafe extern "win64" fn chain_desc(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let c = data::<Chain>(this);
    let d = *c.desc.lock().unwrap();
    let ps = wow::ptr_size();
    let tail = 44usize.next_multiple_of(ps);
    let put = |at: usize, v: u32| (out.add(at) as *mut u32).write_unaligned(v);
    for (i, v) in [d.w, d.h, 0, 1, d.format, 0, 0, d.samples, 0, d.usage, d.count].into_iter().enumerate() {
        put(i * 4, v);
    }
    wow::put_ptr(out.add(tail), c.hwnd);
    for (i, v) in [1, d.effect, d.flags].into_iter().enumerate() {
        put(tail + ps + i * 4, v);
    }
    S_OK
}
unsafe extern "win64" fn chain_desc1(this: usize, out: *mut [u32; 12]) -> HResult {
    if out.is_null() {
        return DXGI_ERROR_INVALID_CALL;
    }
    let d = *data::<Chain>(this).desc.lock().unwrap();
    out.write_unaligned([d.w, d.h, d.format, 0, d.samples, 0, d.usage, d.count, d.scaling, d.effect, d.alpha, d.flags]);
    S_OK
}
unsafe extern "win64" fn chain_full_desc(_this: usize, out: *mut [u32; 5]) -> HResult {
    if out.is_null() {
        return DXGI_ERROR_INVALID_CALL;
    }
    out.write_unaligned([0, 1, 0, 0, 1]); // Bildrate 0/1, Reihenfolge und Skalierung offen, im Fenster
    S_OK
}
/// 0 behält Anzahl, Maße (Fenstergröße) und Format bei.
unsafe extern "win64" fn chain_resize(this: usize, count: u32, w: u32, h: u32, format: u32, flags: u32) -> HResult {
    let c = data::<Chain>(this);
    let mut d = *c.desc.lock().unwrap();
    let client = user32::client_size(c.hwnd).unwrap_or((1, 1));
    d.w = if w == 0 { client.0.max(1) as u32 } else { w };
    d.h = if h == 0 { client.1.max(1) as u32 } else { h };
    d.count = if count == 0 { d.count } else { count };
    d.format = if format == 0 { d.format } else { format };
    d.flags = flags;
    if !super::surface::is_bgr(d.format) {
        return DXGI_ERROR_INVALID_CALL;
    }
    let Some(t) = Texture::new(c.device.ptr(), d.w, d.h, d.format) else { return DXGI_ERROR_INVALID_CALL };
    *c.desc.lock().unwrap() = d;
    let old = std::mem::replace(&mut *c.buffer.lock().unwrap(), Ref::adopt(new(t)));
    drop(old);
    S_OK
}
unsafe extern "win64" fn chain_resize_target(_this: usize, _mode: usize) -> HResult {
    gap("Vollbild über DXGI");
    E_NOTIMPL
}
unsafe extern "win64" fn chain_output(_this: usize, out: *mut u8) -> HResult {
    fail(out, DXGI_ERROR_UNSUPPORTED)
}
const DXGI_ERROR_FRAME_STATISTICS_DISJOINT: HResult = 0x887A_000B_u32 as i32;
extern "win64" fn chain_statistics(_this: usize, _out: usize) -> HResult {
    DXGI_ERROR_FRAME_STATISTICS_DISJOINT
}
unsafe extern "win64" fn chain_count(this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(data::<Chain>(this).presents.load(Ordering::Relaxed));
    S_OK
}
unsafe extern "win64" fn chain_hwnd(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return DXGI_ERROR_INVALID_CALL;
    }
    wow::put_ptr(out, data::<Chain>(this).hwnd);
    S_OK
}
unsafe extern "win64" fn chain_core(_this: usize, _iid: usize, out: *mut u8) -> HResult {
    fail(out, DXGI_ERROR_INVALID_CALL)
}
unsafe extern "win64" fn chain_restrict(_this: usize, out: *mut u8) -> HResult {
    fail(out, S_OK)
}
unsafe extern "win64" fn chain_set_background(this: usize, c: *const [f32; 4]) -> HResult {
    if c.is_null() {
        return E_INVALIDARG;
    }
    *data::<Chain>(this).background.lock().unwrap() = c.read_unaligned();
    S_OK
}
unsafe extern "win64" fn chain_get_background(this: usize, c: *mut [f32; 4]) -> HResult {
    if c.is_null() {
        return E_INVALIDARG;
    }
    c.write_unaligned(*data::<Chain>(this).background.lock().unwrap());
    S_OK
}
/// Nur die ungedrehte Ausgabe (DXGI_MODE_ROTATION_IDENTITY)
extern "win64" fn chain_set_rotation(_this: usize, rotation: u32) -> HResult {
    if rotation == 1 {
        S_OK
    } else {
        DXGI_ERROR_INVALID_CALL
    }
}
unsafe extern "win64" fn chain_get_rotation(_this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(1);
    S_OK
}

// ---- Fläche (zweite Schnittstelle einer Textur) und IDXGIResource ----------------------------------------

interface!(pub SURFACE, [IOBJECT, ISUBOBJECT, ISURFACE, ISURFACE1], {
    set_private_data => b"wwww",
    set_private_interface => b"www",
    get_private_data => b"wwww",
    surface_device => b"www",
    surface_device => b"www",
    surface_desc => b"ww",
    surface_map => b"www",
    surface_unmap => b"w",
    surface_get_dc => b"www",
    surface_release_dc => b"ww",
});
interface!(pub RESOURCE, [IRESOURCE], {
    set_private_data => b"wwww",
    set_private_interface => b"www",
    get_private_data => b"wwww",
    surface_device => b"www",
    surface_device => b"www",
    resource_shared => b"ww",
    resource_usage => b"ww",
    resource_set_eviction => b"ww",
    resource_eviction => b"ww",
});

/// Bild hinter einer DXGI-Fläche, einer Textur oder einer anderen Schnittstelle davon
pub unsafe fn surface_of(p: usize) -> Option<Arc<Surface>> {
    ours::<Texture>(p).map(|t| t.surface.clone())
}
unsafe extern "win64" fn surface_device(this: usize, iid: *const Iid, out: *mut u8) -> HResult {
    pass(&data::<Texture>(this).device, iid, out)
}
unsafe extern "win64" fn surface_desc(this: usize, out: *mut [u32; 5]) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let s = &data::<Texture>(this).surface;
    out.write_unaligned([s.w, s.h, s.format, 1, 0]);
    S_OK
}
/// DXGI_MAPPED_RECT { INT Pitch; BYTE *pBits }
unsafe extern "win64" fn surface_map(this: usize, out: *mut u8, flags: u32) -> HResult {
    if out.is_null() || flags & 7 == 0 {
        return E_INVALIDARG;
    }
    let s = &data::<Texture>(this).surface;
    (out as *mut u32).write_unaligned(s.pitch as u32);
    wow::put_ptr(out.add(wow::ptr_size()), s.ptr() as usize);
    S_OK
}
extern "win64" fn surface_unmap(_this: usize) -> HResult {
    S_OK
}
unsafe extern "win64" fn surface_get_dc(this: usize, discard: i32, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    match data::<Texture>(this).surface.get_dc(discard != 0) {
        Some(hdc) => {
            wow::put_ptr(out, hdc);
            S_OK
        }
        None => fail(out, DXGI_ERROR_INVALID_CALL),
    }
}
unsafe extern "win64" fn surface_release_dc(this: usize, _dirty: usize) -> HResult {
    if data::<Texture>(this).surface.release_dc() {
        S_OK
    } else {
        DXGI_ERROR_INVALID_CALL
    }
}
unsafe extern "win64" fn resource_shared(_this: usize, out: *mut u8) -> HResult {
    gap("Teilen von Flächen");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn resource_usage(_this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(0x20 | 0x10); // RENDER_TARGET_OUTPUT, SHADER_INPUT
    S_OK
}
/// Der Vorrang beim Auslagern hat ohne Grafikspeicher keine Wirkung (DXGI_RESOURCE_PRIORITY_NORMAL).
extern "win64" fn resource_set_eviction(_this: usize, _priority: u32) -> HResult {
    S_OK
}
unsafe extern "win64" fn resource_eviction(_this: usize, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(0x7800_0000);
    S_OK
}
