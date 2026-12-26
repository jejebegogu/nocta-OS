//! Direct3D 10.1 als Software-Gerät (WARP): Texturen, Puffer, Shader und Dreiecke, alles auf dem Prozessor.
//!
//! Quellen: Microsoft-Dokumentation „D3D10CreateDevice1“, „D3D10_DRIVER_TYPE“, „ID3D10Device1“,
//! „ID3D10Texture2D“, „D3D10_TEXTURE2D_DESC“, „D3D10_FORMAT_SUPPORT“, „ID3D10Query“; Reihenfolge der
//! Methoden aus den Windows-Metadaten.
//! Grenzen (KI-PE-077): keine Tiefenpuffer, keine Geometrie-Shader, nur zweidimensionale Texturen mit
//! einer Ebene in 32 Bit je Pixel, A8 oder R8. Wer anderes anlegen will, bekommt E_NOTIMPL. Ein Gerät für die
//! Grafikkarte (D3D10_DRIVER_TYPE_HARDWARE) gibt es nicht: DXGI_ERROR_UNSUPPORTED.

#![allow(non_snake_case)] // D3D10CreateDevice1 heißt so

use super::com::*;
use super::dxgi;
use super::surface::{is_bgr, Surface, A8_UNORM};
use crate::wow;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

mod objects;
mod pipeline;
use objects::*;
use pipeline::*;

pub const IDEVICE: Iid = guid(0x9b7e_4c0f, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
pub const IDEVICE1: Iid = guid(0x9b7e_4c8f, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const ICHILD: Iid = guid(0x9b7e_4c00, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IRESOURCE: Iid = guid(0x9b7e_4c01, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const ITEXTURE2D: Iid = guid(0x9b7e_4c04, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IVIEW: Iid = guid(0xc902_b03f, 0x60a7, 0x49ba, 0x9936_2a3a_b37a_7e33);
const ITARGETVIEW: Iid = guid(0x9b7e_4c08, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IASYNC: Iid = guid(0x9b7e_4c0d, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IQUERY: Iid = guid(0x9b7e_4c0e, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IMULTITHREAD: Iid = guid(0x9b7e_4e00, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);

// ---- Gerät ---------------------------------------------------------------------------------------------

pub struct Device {
    pub dxgi: dxgi::DeviceState,
    flags: u32,
    level: u32,
    protected: AtomicI32,
    exceptions: AtomicU32,
    filter: [AtomicU32; 2],
    pipeline: Mutex<Pipeline>,
}
impl Class for Device {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&DEVICE, &dxgi::DEVICE, &MULTITHREAD] }
    }
}

interface!(DEVICE, [IDEVICE, IDEVICE1], {
    vs_set_constants => b"wwww",
    ps_set_views => b"wwww",
    ps_set => b"ww",
    ps_set_samplers => b"wwww",
    vs_set => b"ww",
    draw_indexed => b"wwww",
    draw => b"www",
    ps_set_constants => b"wwww",
    set_layout => b"ww",
    set_streams => b"wwwwww",
    set_index => b"wwww",
    draw_indexed_instanced => b"wwwwww",
    draw_instanced => b"wwwww",
    gs_set_constants => b"wwww",
    no_op => b"ww", // GSSetShader: solche Shader lassen sich nicht anlegen
    set_topology => b"ww",
    vs_set_views => b"wwww",
    vs_set_samplers => b"wwww",
    no_op => b"www", // SetPredication: Bedingungen lassen sich nicht anlegen
    gs_set_views => b"wwww",
    gs_set_samplers => b"wwww",
    set_targets => b"wwww",
    set_blend => b"wwww",
    set_depth => b"www",
    no_op => b"wwww", // SOSetTargets
    no_op => b"w", // DrawAuto: setzt SOSetTargets voraus
    set_raster => b"ww",
    set_viewports => b"www",
    set_scissors => b"www",
    copy_region => b"wwwwwwwww",
    copy_resource => b"www",
    update => b"wwwwwww",
    clear_target => b"www",
    no_op => b"wwwfw", // ClearDepthStencilView: solche Ansichten gibt es nicht
    no_op => b"ww", // GenerateMips: Texturen haben nur eine Ebene
    resolve => b"wwwwww",
    vs_get_constants => b"wwww",
    ps_get_views => b"wwww",
    ps_get => b"ww",
    ps_get_samplers => b"wwww",
    vs_get => b"ww",
    ps_get_constants => b"wwww",
    get_layout => b"ww",
    get_streams => b"wwwwww",
    get_index => b"wwww",
    gs_get_constants => b"wwww",
    get_none => b"ww", // GSGetShader
    get_topology => b"ww",
    vs_get_views => b"wwww",
    vs_get_samplers => b"wwww",
    get_predication => b"www",
    gs_get_views => b"wwww",
    gs_get_samplers => b"wwww",
    get_targets => b"wwww",
    get_blend => b"wwww",
    get_depth => b"www",
    get_stream => b"wwww", // SOGetTargets
    get_raster => b"ww",
    get_viewports => b"www",
    get_scissors => b"www",
    fine => b"w", // GetDeviceRemovedReason
    set_exceptions => b"ww",
    get_exceptions => b"w",
    get_private_data => b"wwww",
    set_private_data => b"wwww",
    set_private_interface => b"www",
    clear_state => b"w",
    no_op => b"w", // Flush: alles ist sofort gezeichnet
    create_buffer => b"wwww",
    no_texture => b"wwww", // CreateTexture1D
    create_texture => b"wwww",
    no_texture => b"wwww", // CreateTexture3D
    create_resource_view => b"wwww",
    create_target_view => b"wwww",
    no_depth => b"wwww",
    create_layout => b"wwwwww",
    create_vertex_shader => b"wwww",
    no_geometry => b"wwww",
    no_stream => b"wwwwwww",
    create_pixel_shader => b"wwww",
    create_blend => b"www",
    create_depth => b"www",
    create_raster => b"www",
    create_sampler => b"www",
    create_query => b"www",
    no_predicate => b"www",
    no_predicate => b"www", // CreateCounter
    format_support => b"www",
    multisample => b"wwww",
    counter_info => b"ww",
    no_counter => b"wwwwwwwww",
    creation_flags => b"w",
    open_shared => b"wwww",
    set_filter => b"www",
    get_filter => b"www",
    create_resource_view => b"wwww", // CreateShaderResourceView1
    create_blend1 => b"www",
    feature_level => b"w",
});

/// D3D10CreateDevice1 (d3d10_1.dll)
unsafe extern "win64" fn D3D10CreateDevice1(
    _adapter: usize,
    driver: u32,
    _software: usize,
    flags: u32,
    level: u32,
    sdk: u32,
    out: *mut u8,
) -> HResult {
    const D3D10_DRIVER_TYPE_WARP: u32 = 5;
    const D3D10_1_SDK_VERSION: u32 = 0x20;
    // FEATURE_LEVEL_9_1, 9_2, 9_3, 10_0, 10_1
    if sdk != D3D10_1_SDK_VERSION || !matches!(level, 0x9100 | 0x9200 | 0x9300 | 0xA000 | 0xA100) {
        return fail(out, E_INVALIDARG);
    }
    create(driver == D3D10_DRIVER_TYPE_WARP, flags, level, out)
}
/// D3D10CreateDevice (d3d10.dll)
unsafe extern "win64" fn D3D10CreateDevice(_adapter: usize, driver: u32, _software: usize, flags: u32, _sdk: u32, out: *mut u8) -> HResult {
    create(driver == 5, flags, 0xA000, out)
}
unsafe fn create(warp: bool, flags: u32, level: u32, out: *mut u8) -> HResult {
    if !warp {
        return fail(out, DXGI_ERROR_UNSUPPORTED);
    }
    if out.is_null() {
        return S_FALSE; // so meldet Windows, dass das Gerät möglich wäre
    }
    let d = Device {
        dxgi: Default::default(),
        flags,
        level,
        protected: AtomicI32::new(0),
        exceptions: AtomicU32::new(0),
        filter: [const { AtomicU32::new(0) }; 2],
        pipeline: Mutex::default(),
    };
    give(out, d)
}

extern "win64" fn no_op(_this: usize) {}
unsafe fn zero(out: *mut u8, n: usize) {
    if !out.is_null() {
        for i in 0..n {
            wow::put_ptr(out.add(i * wow::ptr_size()), 0);
        }
    }
}
unsafe fn word(out: *mut u32, v: u32) {
    if !out.is_null() {
        out.write_unaligned(v);
    }
}
unsafe extern "win64" fn get_none(_this: usize, out: *mut u8) {
    zero(out, 1);
}
unsafe extern "win64" fn get_predication(_this: usize, out: *mut u8, value: *mut u32) {
    zero(out, 1);
    word(value, 0);
}
unsafe extern "win64" fn get_stream(_this: usize, n: u32, out: *mut u8, offsets: *mut u32) {
    zero(out, n as usize);
    if !offsets.is_null() {
        (0..n as usize).for_each(|i| word(offsets.add(i), 0));
    }
}
extern "win64" fn fine(_this: usize) -> HResult {
    S_OK
}
unsafe extern "win64" fn set_exceptions(this: usize, flags: u32) -> HResult {
    data::<Device>(this).exceptions.store(flags, Ordering::Relaxed);
    S_OK
}
unsafe extern "win64" fn get_exceptions(this: usize) -> u32 {
    data::<Device>(this).exceptions.load(Ordering::Relaxed)
}
unsafe extern "win64" fn creation_flags(this: usize) -> u32 {
    data::<Device>(this).flags
}
unsafe extern "win64" fn feature_level(this: usize) -> u32 {
    data::<Device>(this).level
}
unsafe extern "win64" fn set_filter(this: usize, w: u32, h: u32) {
    let f = &data::<Device>(this).filter;
    f[0].store(w, Ordering::Relaxed);
    f[1].store(h, Ordering::Relaxed);
}
unsafe extern "win64" fn get_filter(this: usize, w: *mut u32, h: *mut u32) {
    let f = &data::<Device>(this).filter;
    word(w, f[0].load(Ordering::Relaxed));
    word(h, f[1].load(Ordering::Relaxed));
}

// Was das Gerät nicht kann

macro_rules! refuse {
    ($($name:ident($($a:ident),*): $what:literal;)*) => {$(
        unsafe extern "win64" fn $name(_this: usize, $($a: usize,)* out: *mut u8) -> HResult {
            gap($what);
            fail(out, E_NOTIMPL)
        }
    )*};
}
refuse! {
    no_texture(_desc, _data): "Texturen mit einer oder drei Dimensionen";
    no_geometry(_code, _size): "Geometrie-Shader";
    no_stream(_code, _size, _entries, _n, _stride): "Geometrie-Shader";
    no_depth(_resource, _desc): "Tiefenpuffer in Direct3D 10";
    no_predicate(_desc): "bedingtes Zeichnen und Zähler";
    open_shared(_handle, _iid): "Teilen von Flächen";
}
extern "win64" fn no_counter() -> HResult {
    E_INVALIDARG // kein Zähler bekannt, siehe counter_info
}
/// D3D10_COUNTER_INFO { LastDeviceDependentCounter, NumSimultaneousCounters, NumDetectableParallelUnits }
unsafe extern "win64" fn counter_info(_this: usize, out: *mut [u32; 3]) {
    if !out.is_null() {
        out.write_unaligned([0, 0, 1]);
    }
}

unsafe extern "win64" fn format_support(_this: usize, format: u32, out: *mut u32) -> HResult {
    const TEXTURE2D: u32 = 0x20;
    const RENDER_TARGET: u32 = 0x4000;
    const CPU_LOCKABLE: u32 = 0x2_0000;
    const DISPLAY: u32 = 0x8_0000;
    if out.is_null() {
        return E_INVALIDARG;
    }
    if super::surface::pixel_bytes(format).is_none() {
        out.write_unaligned(0);
        return E_FAIL;
    }
    out.write_unaligned(TEXTURE2D | RENDER_TARGET | CPU_LOCKABLE | if is_bgr(format) { DISPLAY } else { 0 });
    S_OK
}
unsafe extern "win64" fn multisample(_this: usize, format: u32, samples: u32, out: *mut u32) -> HResult {
    if out.is_null() || samples == 0 {
        return E_INVALIDARG;
    }
    out.write_unaligned((samples == 1 && super::surface::pixel_bytes(format).is_some()) as u32);
    S_OK
}

// ---- Texturen ------------------------------------------------------------------------------------------

pub struct Texture {
    pub device: Ref,
    pub surface: Arc<Surface>,
    /// D3D10_TEXTURE2D_DESC
    desc: [u32; 11],
    eviction: AtomicU32,
}
impl Class for Texture {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&TEXTURE, &dxgi::SURFACE, &dxgi::RESOURCE] }
    }
}
const USAGE_DEFAULT: u32 = 0;
const USAGE_IMMUTABLE: u32 = 1;
const BIND_TARGET_AND_RESOURCE: u32 = 0x20 | 0x8;
impl Texture {
    /// Fläche als Zeichenziel, wie DXGI sie anlegt
    pub unsafe fn new(device: usize, w: u32, h: u32, format: u32) -> Option<Texture> {
        let desc = [w, h, 1, 1, format, 1, 0, USAGE_DEFAULT, BIND_TARGET_AND_RESOURCE, 0, 0];
        Some(Texture {
            device: Ref::new(device),
            surface: Arc::new(Surface::new(w, h, format)?),
            desc,
            eviction: AtomicU32::new(0x7800_0000),
        })
    }
}
interface!(TEXTURE, [ICHILD, IRESOURCE, ITEXTURE2D], {
    child_device => b"ww",
    get_private_data => b"wwww",
    set_private_data => b"wwww",
    set_private_interface => b"www",
    texture_type => b"ww",
    texture_set_eviction => b"ww",
    texture_eviction => b"w",
    texture_map => b"wwwww",
    no_op => b"ww", // Unmap
    texture_desc => b"ww",
});
unsafe extern "win64" fn create_texture(this: usize, desc: *const [u32; 11], init: *const u8, out: *mut u8) -> HResult {
    if desc.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let mut d = desc.read_unaligned();
    let [w, h, mips, array, format, samples, _, usage, _, _, misc] = d;
    // Teilbare Texturen (D3D10_RESOURCE_MISC_SHARED, _SHARED_KEYEDMUTEX) brauchen andere Geräte als Gegenüber.
    if misc & 0x12 != 0 {
        gap("Teilen von Flächen");
        return fail(out, E_NOTIMPL);
    }
    if samples > 1 || array > 1 || !(mips == 1 || (mips == 0 && w.max(h) == 1)) {
        gap("Texturen mit mehreren Ebenen oder Mehrfachabtastung");
        return fail(out, E_NOTIMPL);
    }
    if array == 0 || samples == 0 || (usage == USAGE_IMMUTABLE && init.is_null()) {
        return fail(out, E_INVALIDARG);
    }
    d[2] = 1;
    let Some(s) = Surface::new(w, h, format) else {
        if super::surface::pixel_bytes(format).is_none() {
            eprintln!("nocta-pe: Direct3D 10: Texturformat {format} gibt es noch nicht (KI-PE-077)");
        }
        return fail(out, E_INVALIDARG);
    };
    if out.is_null() {
        return S_FALSE;
    }
    if !init.is_null() {
        // D3D10_SUBRESOURCE_DATA { pSysMem, SysMemPitch, SysMemSlicePitch }
        let pitch = (init.add(wow::ptr_size()) as *const u32).read_unaligned();
        s.write([0, 0, w, h], wow::get_ptr(init) as *const u8, pitch as usize);
    }
    give(out, Texture { device: Ref::new(this), surface: Arc::new(s), desc: d, eviction: AtomicU32::new(0x7800_0000) })
}
/// Gerät eines Kindobjekts als ID3D10Device
unsafe extern "win64" fn child_device(this: usize, out: *mut u8) {
    if out.is_null() {
        return;
    }
    let device = match () {
        _ if ours::<Texture>(this).is_some() => &data::<Texture>(this).device,
        _ if ours::<TargetView>(this).is_some() => &data::<Texture>(data::<TargetView>(this).texture.ptr()).device,
        _ => &data::<Query>(this).device,
    };
    qi(device.ptr(), &IDEVICE, out);
}
unsafe extern "win64" fn texture_type(_this: usize, out: *mut u32) {
    word(out, 3); // D3D10_RESOURCE_DIMENSION_TEXTURE2D
}
unsafe extern "win64" fn texture_set_eviction(this: usize, priority: u32) {
    data::<Texture>(this).eviction.store(priority, Ordering::Relaxed);
}
unsafe extern "win64" fn texture_eviction(this: usize) -> u32 {
    data::<Texture>(this).eviction.load(Ordering::Relaxed)
}
/// D3D10_MAPPED_TEXTURE2D { void *pData; UINT RowPitch }. Nur Texturen mit Zugriff für den Prozessor.
unsafe extern "win64" fn texture_map(this: usize, sub: u32, _kind: u32, _flags: u32, out: *mut u8) -> HResult {
    let t = data::<Texture>(this);
    if sub != 0 || out.is_null() || t.desc[9] == 0 {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, t.surface.ptr() as usize);
    (out.add(wow::ptr_size()) as *mut u32).write_unaligned(t.surface.pitch as u32);
    S_OK
}
unsafe extern "win64" fn texture_desc(this: usize, out: *mut [u32; 11]) {
    if !out.is_null() {
        out.write_unaligned(data::<Texture>(this).desc);
    }
}

/// D3D10_BOX { left, top, front, right, bottom, back } als Rechteck; `None`: leer
unsafe fn rect_of(b: *const [u32; 6], s: &Surface) -> Option<[u32; 4]> {
    if b.is_null() {
        return Some([0, 0, s.w, s.h]);
    }
    let [l, t, front, r, bottom, back] = b.read_unaligned();
    (l < r && t < bottom && front < back).then_some([l, t, r.min(s.w), bottom.min(s.h)])
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn copy_region(
    _this: usize,
    dst: usize,
    dsub: u32,
    x: u32,
    y: u32,
    _z: u32,
    src: usize,
    ssub: u32,
    area: *const [u32; 6],
) {
    let (Some(d), Some(s)) = (ours::<Texture>(dst), ours::<Texture>(src)) else { return };
    if dsub != 0 || ssub != 0 {
        return;
    }
    if let Some(r) = rect_of(area, &s.surface) {
        d.surface.copy(x, y, &s.surface, Some(r));
    }
}
unsafe extern "win64" fn copy_resource(this: usize, dst: usize, src: usize) {
    if let (Some(d), Some(s)) = (ours::<Buffer>(dst), ours::<Buffer>(src)) {
        return d.copy(s);
    }
    copy_region(this, dst, 0, 0, 0, 0, src, 0, std::ptr::null());
}
/// Ohne Mehrfachabtastung ist Auflösen eine Kopie.
unsafe extern "win64" fn resolve(this: usize, dst: usize, dsub: u32, src: usize, ssub: u32, _format: u32) {
    copy_region(this, dst, dsub, 0, 0, 0, src, ssub, std::ptr::null());
}
unsafe extern "win64" fn update(_this: usize, dst: usize, sub: u32, area: *const [u32; 6], src: *const u8, pitch: u32, _slice: u32) {
    if let Some(b) = ours::<Buffer>(dst).filter(|_| !src.is_null()) {
        // Bei Puffern zählt nur links/rechts, in Byte.
        let (from, to) = if area.is_null() { (0, u32::MAX) } else { ((*area)[0], (*area)[3]) };
        return b.write(from as usize, src, to.saturating_sub(from) as usize);
    }
    let Some(d) = ours::<Texture>(dst) else { return };
    if sub != 0 || src.is_null() {
        return;
    }
    if let Some(r) = rect_of(area, &d.surface).filter(|r| r[0] < r[2] && r[1] < r[3]) {
        d.surface.write(r, src, pitch as usize);
    }
}

// ---- Zielansicht ---------------------------------------------------------------------------------------

struct TargetView {
    texture: Ref,
}
interface!(TARGETVIEW, [ICHILD, IVIEW, ITARGETVIEW], {
    child_device => b"ww",
    get_private_data => b"wwww",
    set_private_data => b"wwww",
    set_private_interface => b"www",
    view_resource => b"ww",
    view_desc => b"ww",
});
impl Class for TargetView {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&TARGETVIEW] }
    }
}
unsafe extern "win64" fn create_target_view(_this: usize, texture: usize, _desc: usize, out: *mut u8) -> HResult {
    if ours::<Texture>(texture).is_none() {
        return fail(out, E_INVALIDARG);
    }
    if out.is_null() {
        return S_FALSE;
    }
    give(out, TargetView { texture: Ref::new(texture) })
}
unsafe extern "win64" fn view_resource(this: usize, out: *mut u8) {
    qi(data::<TargetView>(this).texture.ptr(), &IRESOURCE, out);
}
/// D3D10_RENDER_TARGET_VIEW_DESC: Format, D3D10_RTV_DIMENSION_TEXTURE2D, Ebene 0
unsafe extern "win64" fn view_desc(this: usize, out: *mut [u32; 5]) {
    if !out.is_null() {
        let s = &data::<Texture>(data::<TargetView>(this).texture.ptr()).surface;
        out.write_unaligned([s.format, 4, 0, 0, 0]);
    }
}
unsafe extern "win64" fn clear_target(_this: usize, view: usize, color: *const [f32; 4]) {
    let Some(v) = ours::<TargetView>(view) else { return };
    if color.is_null() {
        return;
    }
    let s = &data::<Texture>(v.texture.ptr()).surface;
    let c = color.read_unaligned().map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    if s.format == A8_UNORM {
        s.bytes().fill(c[3]);
    } else {
        let [r, g, b, a] = c;
        s.words().fill(u32::from_le_bytes(if is_bgr(s.format) { [b, g, r, a] } else { c }));
    }
}

// ---- Abfragen ------------------------------------------------------------------------------------------

/// D3D10_QUERY_EVENT: „Ist alles gezeichnet?“ Beim Software-Gerät immer ja.
struct Query {
    device: Ref,
    desc: [u32; 2],
}
interface!(QUERY, [ICHILD, IASYNC, IQUERY], {
    child_device => b"ww",
    get_private_data => b"wwww",
    set_private_data => b"wwww",
    set_private_interface => b"www",
    no_op => b"w", // Begin
    no_op => b"w", // End
    query_data => b"wwww",
    query_size => b"w",
    query_desc => b"ww",
});
impl Class for Query {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&QUERY] }
    }
}
unsafe extern "win64" fn create_query(this: usize, desc: *const [u32; 2], out: *mut u8) -> HResult {
    if desc.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let d = desc.read_unaligned();
    if d[0] != 0 {
        gap("Abfragen außer D3D10_QUERY_EVENT");
        return fail(out, E_NOTIMPL);
    }
    if out.is_null() {
        return S_FALSE;
    }
    give(out, Query { device: Ref::new(this), desc: d })
}
unsafe extern "win64" fn query_data(_this: usize, out: *mut i32, n: u32, _flags: u32) -> HResult {
    if !out.is_null() {
        if n != 4 {
            return E_INVALIDARG;
        }
        out.write_unaligned(1);
    }
    S_OK
}
extern "win64" fn query_size(_this: usize) -> u32 {
    4
}
unsafe extern "win64" fn query_desc(this: usize, out: *mut [u32; 2]) {
    if !out.is_null() {
        out.write_unaligned(data::<Query>(this).desc);
    }
}

// ---- ID3D10Multithread -----------------------------------------------------------------------------------

interface!(MULTITHREAD, [IMULTITHREAD], {
    // Ein Aufruf des Geräts hält keinen Zustand über sein Ende hinaus, den ein anderer Thread stören könnte.
    no_op => b"w",
    no_op => b"w",
    set_protected => b"ww",
    get_protected => b"w",
});
unsafe extern "win64" fn set_protected(this: usize, on: i32) -> i32 {
    data::<Device>(this).protected.swap(on, Ordering::Relaxed)
}
unsafe extern "win64" fn get_protected(this: usize) -> i32 {
    data::<Device>(this).protected.load(Ordering::Relaxed)
}

macro_rules! t {
    ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
}
pub fn exports() -> crate::win::ExportTable {
    t![D3D10CreateDevice, D3D10CreateDevice1]
}
