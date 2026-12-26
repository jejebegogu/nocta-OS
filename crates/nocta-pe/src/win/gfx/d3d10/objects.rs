//! Was ein Programm an ein Direct3D-10-Gerät binden kann: Puffer, Shader, Eckenbeschreibungen,
//! Ansichten und Zeichenzustände.
//!
//! Quellen: Microsoft-Dokumentation zu D3D10_BUFFER_DESC, D3D10_BLEND_DESC1, D3D10_RASTERIZER_DESC,
//! D3D10_SAMPLER_DESC, D3D10_DEPTH_STENCIL_DESC, D3D10_INPUT_ELEMENT_DESC, D3D10_SHADER_RESOURCE_VIEW_DESC.

use super::*;
use crate::win::gfx::raster::{attribute_size, Element, Mix, Sampler};
use crate::win::gfx::shader::{self, Shader, Stage};

const IBUFFER: Iid = guid(0x9b7e_4c02, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IRESOURCEVIEW: Iid = guid(0x9b7e_4c07, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IRESOURCEVIEW1: Iid = guid(0x9b7e_4c87, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IBLEND: Iid = guid(0xedad_8d19, 0x8a35, 0x4d6d, 0x8566_2ea2_76cd_e161);
const IBLEND1: Iid = guid(0xedad_8d99, 0x8a35, 0x4d6d, 0x8566_2ea2_76cd_e161);
const IDEPTH: Iid = guid(0x2b4b_1cc8, 0xa4ad, 0x41f8, 0x8322_ca86_fc3e_c675);
const IRASTER: Iid = guid(0xa2a0_7292, 0x89af, 0x4345, 0xbe2e_c53d_9fbb_6e9f);
const ISAMPLER: Iid = guid(0x9b7e_4c0c, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const ILAYOUT: Iid = guid(0x9b7e_4c0b, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IVERTEXSHADER: Iid = guid(0x9b7e_4c0a, 0x342c, 0x4106, 0xa19f_4f27_04f6_89f0);
const IPIXELSHADER: Iid = guid(0x4968_b601, 0x9d00, 0x4cde, 0x8346_8e7f_6758_19b6);

/// Schnittstelle eines Kindobjekts: ID3D10DeviceChild und das Eigene
macro_rules! child {
    ($name:ident, [$($iid:expr),*], $device:ident, { $($f:expr => $a:literal),* $(,)? }) => {
        interface!(pub $name, [ICHILD, $($iid),*], {
            $device => b"ww",
            get_private_data => b"wwww",
            set_private_data => b"wwww",
            set_private_interface => b"www",
            $($f => $a,)*
        });
    };
}
macro_rules! device_of {
    ($name:ident, $t:ty) => {
        unsafe extern "win64" fn $name(this: usize, out: *mut u8) {
            if !out.is_null() {
                qi(data::<$t>(this).device.ptr(), &IDEVICE, out);
            }
        }
    };
}

// ---- Puffer --------------------------------------------------------------------------------------------

pub struct Buffer {
    device: Ref,
    /// D3D10_BUFFER_DESC { ByteWidth, Usage, BindFlags, CPUAccessFlags, MiscFlags }
    desc: [u32; 5],
    bits: *mut u32,
    words: usize,
}
impl Buffer {
    #[allow(clippy::mut_from_ref)] // Speicher, den auch das Programm über Map beschreibt
    pub fn words(&self) -> &mut [u32] {
        // SAFETY: eigener Speicher dieser Länge, lebt so lange wie der Puffer
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.words) }
    }
    /// `src` ab Byte `at` übernehmen, auf den Puffer beschnitten
    pub unsafe fn write(&self, at: usize, src: *const u8, n: usize) {
        let size = self.desc[0] as usize;
        if at < size {
            std::ptr::copy(src, (self.bits as *mut u8).add(at), n.min(size - at));
        }
    }
    pub fn copy(&self, from: &Buffer) {
        // SAFETY: `write` beschneidet auf das Ziel, das Minimum auf die Quelle
        unsafe { self.write(0, from.bits as *const u8, from.desc[0].min(self.desc[0]) as usize) };
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: genau so in `create_buffer` angelegt
        unsafe { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(self.bits, self.words))) };
    }
}
impl Class for Buffer {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&BUFFER] }
    }
}
device_of!(buffer_device, Buffer);
child!(BUFFER, [IRESOURCE, IBUFFER], buffer_device, {
    buffer_type => b"ww",
    no_op => b"ww", // SetEvictionPriority: ohne Grafikspeicher ohne Wirkung
    buffer_eviction => b"w",
    buffer_map => b"wwww",
    no_op => b"w", // Unmap
    buffer_desc => b"ww",
});
pub unsafe extern "win64" fn create_buffer(this: usize, desc: *const [u32; 5], init: *const u8, out: *mut u8) -> HResult {
    if desc.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let d = desc.read_unaligned();
    if d[0] == 0 || d[0] > 128 << 20 || (d[1] == USAGE_IMMUTABLE && init.is_null()) {
        return fail(out, E_INVALIDARG);
    }
    if out.is_null() {
        return S_FALSE;
    }
    let words = d[0].div_ceil(4) as usize;
    let b = Buffer { device: Ref::new(this), desc: d, bits: Box::into_raw(vec![0u32; words].into_boxed_slice()) as *mut u32, words };
    if !init.is_null() {
        b.write(0, wow::get_ptr(init) as *const u8, d[0] as usize);
    }
    give(out, b)
}
unsafe extern "win64" fn buffer_type(_this: usize, out: *mut u32) {
    word(out, 1); // D3D10_RESOURCE_DIMENSION_BUFFER
}
extern "win64" fn buffer_eviction(_this: usize) -> u32 {
    0x7800_0000
}
unsafe extern "win64" fn buffer_map(this: usize, _kind: u32, _flags: u32, out: *mut u8) -> HResult {
    let b = data::<Buffer>(this);
    if out.is_null() || b.desc[3] == 0 {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, b.bits as usize);
    S_OK
}
unsafe extern "win64" fn buffer_desc(this: usize, out: *mut [u32; 5]) {
    if !out.is_null() {
        out.write_unaligned(data::<Buffer>(this).desc);
    }
}

// ---- Ansicht einer Textur für Shader ---------------------------------------------------------------------

pub struct ResourceView {
    device: Ref,
    pub texture: Ref,
}
impl Class for ResourceView {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&RESOURCEVIEW] }
    }
}
device_of!(resource_view_device, ResourceView);
child!(RESOURCEVIEW, [IVIEW, IRESOURCEVIEW, IRESOURCEVIEW1], resource_view_device, {
    resource_view_resource => b"ww",
    resource_view_desc => b"ww",
    resource_view_desc => b"ww",
});
pub unsafe extern "win64" fn create_resource_view(this: usize, resource: usize, _desc: usize, out: *mut u8) -> HResult {
    if ours::<Texture>(resource).is_none() {
        gap("Ansichten von Puffern in Direct3D 10");
        return fail(out, E_INVALIDARG);
    }
    if out.is_null() {
        return S_FALSE;
    }
    give(out, ResourceView { device: Ref::new(this), texture: Ref::new(resource) })
}
unsafe extern "win64" fn resource_view_resource(this: usize, out: *mut u8) {
    qi(data::<ResourceView>(this).texture.ptr(), &IRESOURCE, out);
}
/// Format, D3D10_SRV_DIMENSION_TEXTURE2D, erste Ebene 0, eine Ebene
unsafe extern "win64" fn resource_view_desc(this: usize, out: *mut [u32; 6]) {
    if !out.is_null() {
        let s = &data::<Texture>(data::<ResourceView>(this).texture.ptr()).surface;
        out.write_unaligned([s.format, 4, 0, 1, 0, 0]);
    }
}

// ---- Shader --------------------------------------------------------------------------------------------

pub struct Program {
    device: Ref,
    pub shader: Shader,
}
impl Class for Program {
    fn interfaces(&self) -> &'static [&'static Interface] {
        match self.shader.stage {
            Stage::Vertex => const { &[&VERTEXSHADER] },
            Stage::Pixel => const { &[&PIXELSHADER] },
        }
    }
}
device_of!(program_device, Program);
child!(VERTEXSHADER, [IVERTEXSHADER], program_device, {});
child!(PIXELSHADER, [IPIXELSHADER], program_device, {});
unsafe fn create_program(this: usize, code: *const u8, size: usize, out: *mut u8, stage: Stage) -> HResult {
    let Some(b) = shader::container(code, size) else { return fail(out, E_INVALIDARG) };
    match Shader::parse(b) {
        Ok(s) if s.stage != stage => fail(out, E_INVALIDARG),
        Ok(_) if out.is_null() => S_FALSE,
        Ok(shader) => give(out, Program { device: Ref::new(this), shader }),
        Err(e) => {
            eprintln!("nocta-pe: Direct3D 10: Shader nicht unterstützt: {e} (KI-PE-077)");
            fail(out, E_NOTIMPL)
        }
    }
}
pub unsafe extern "win64" fn create_vertex_shader(this: usize, code: *const u8, size: usize, out: *mut u8) -> HResult {
    create_program(this, code, size, out, Stage::Vertex)
}
pub unsafe extern "win64" fn create_pixel_shader(this: usize, code: *const u8, size: usize, out: *mut u8) -> HResult {
    create_program(this, code, size, out, Stage::Pixel)
}

// ---- Eckenbeschreibung -----------------------------------------------------------------------------------

pub struct Layout {
    device: Ref,
    pub elements: Vec<Element>,
}
impl Class for Layout {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&LAYOUT] }
    }
}
device_of!(layout_device, Layout);
child!(LAYOUT, [ILAYOUT], layout_device, {});
/// Verbindet die Eigenschaften im Puffer über Namen und Nummer mit den Eingängen des Shaders.
pub unsafe extern "win64" fn create_layout(this: usize, list: *const u8, n: u32, code: *const u8, size: usize, out: *mut u8) -> HResult {
    let Some(inputs) = shader::container(code, size).and_then(shader::input_semantics) else { return fail(out, E_INVALIDARG) };
    if list.is_null() || n > 32 {
        return fail(out, E_INVALIDARG);
    }
    const APPEND_ALIGNED: u32 = u32::MAX;
    let (ps, mut elements) = (wow::ptr_size(), Vec::new());
    // Nächster freier Versatz je Puffer
    let mut next = [0usize; 32];
    for i in 0..n as usize {
        // D3D10_INPUT_ELEMENT_DESC { Name, Index, Format, Slot, Versatz, je Instanz, Schrittweite }
        let e = list.add(i * (ps + 24));
        let Some(name) = crate::win::fs::str_a(wow::get_ptr(e) as *const u8) else { return fail(out, E_INVALIDARG) };
        let [index, format, slot, offset, instance, step] = (e.add(ps) as *const [u32; 6]).read_unaligned();
        let Some(bytes) = attribute_size(format) else {
            eprintln!("nocta-pe: Direct3D 10: Eckenformat {format} gibt es noch nicht (KI-PE-077)");
            return fail(out, E_NOTIMPL);
        };
        let Some(next) = next.get_mut(slot as usize) else { return fail(out, E_INVALIDARG) };
        let offset = if offset == APPEND_ALIGNED { *next } else { offset as usize };
        *next = offset + bytes;
        if let Some(s) = inputs.iter().find(|s| s.name.eq_ignore_ascii_case(&name) && s.index == index) {
            let step = (instance == 1).then_some(step);
            elements.push(Element { register: s.register, slot: slot as usize, offset, format, step });
        }
    }
    // Jeder Eingang, den nicht das System füllt, braucht eine Eigenschaft.
    if inputs.iter().any(|s| !matches!(s.system, 6..=8) && !elements.iter().any(|e| e.register == s.register)) {
        return fail(out, E_INVALIDARG);
    }
    if out.is_null() {
        return S_FALSE;
    }
    give(out, Layout { device: Ref::new(this), elements })
}

// ---- Zeichenzustände ---------------------------------------------------------------------------------------

/// D3D10_BLEND_DESC1 als acht Ziele
pub struct BlendState {
    device: Ref,
    coverage: u32,
    independent: bool,
    pub mix: [Mix; 8],
}
/// D3D10_DEPTH_STENCIL_DESC. Tiefenpuffer gibt es nicht, der Zustand bleibt ohne Wirkung wie ohne Tiefenansicht.
pub struct DepthState {
    device: Ref,
    desc: [u32; 13],
}
/// D3D10_RASTERIZER_DESC
pub struct RasterState {
    device: Ref,
    pub desc: [u32; 10],
}
/// D3D10_SAMPLER_DESC
pub struct SamplerState {
    device: Ref,
    desc: [u32; 13],
    pub sampler: Sampler,
}
macro_rules! class {
    ($t:ident, $i:ident) => {
        impl Class for $t {
            fn interfaces(&self) -> &'static [&'static Interface] {
                const { &[&$i] }
            }
        }
    };
}
class!(BlendState, BLEND);
class!(DepthState, DEPTH);
class!(RasterState, RASTER);
class!(SamplerState, SAMPLER);
device_of!(blend_device, BlendState);
device_of!(depth_device, DepthState);
device_of!(raster_device, RasterState);
device_of!(sampler_device, SamplerState);
child!(BLEND, [IBLEND, IBLEND1], blend_device, { blend_desc => b"ww", blend_desc1 => b"ww" });
child!(DEPTH, [IDEPTH], depth_device, { depth_desc => b"ww" });
child!(RASTER, [IRASTER], raster_device, { raster_desc => b"ww" });
child!(SAMPLER, [ISAMPLER], sampler_device, { sampler_desc => b"ww" });

/// D3D10_BLEND 1–11, 14, 15 (Mischen mit einem zweiten Ausgang gibt es nicht) und D3D10_BLEND_OP 1–5
fn known(m: &Mix) -> bool {
    let fine = |[a, b, op]: [u32; 3]| [a, b].iter().all(|v| matches!(v, 1..=11 | 14 | 15)) && matches!(op, 1..=5);
    !m.on || (fine(m.color) && fine(m.alpha))
}
unsafe fn give_blend(this: usize, coverage: u32, independent: bool, mix: [Mix; 8], out: *mut u8) -> HResult {
    if !mix.iter().all(known) {
        gap("Mischen mit zwei Farben aus einem Shader");
        return fail(out, E_NOTIMPL);
    }
    if out.is_null() {
        return S_FALSE;
    }
    give(out, BlendState { device: Ref::new(this), coverage, independent, mix })
}
/// D3D10_BLEND_DESC: ein Satz Faktoren für alle Ziele, An/Aus und Maske je Ziel
pub unsafe extern "win64" fn create_blend(this: usize, desc: *const u8, out: *mut u8) -> HResult {
    if desc.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let w = (desc as *const [u32; 15]).read_unaligned();
    let mix = std::array::from_fn(|i| Mix {
        on: w[1 + i] != 0,
        color: [w[9], w[10], w[11]],
        alpha: [w[12], w[13], w[14]],
        mask: desc.add(60 + i).read(),
    });
    give_blend(this, w[0], true, mix, out)
}
pub unsafe extern "win64" fn create_blend1(this: usize, desc: *const [u32; 66], out: *mut u8) -> HResult {
    if desc.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let w = desc.read_unaligned();
    let mix = std::array::from_fn(|i| {
        // Ohne IndependentBlendEnable gilt der erste Satz für alle Ziele.
        let t = 2 + 8 * if w[1] != 0 { i } else { 0 };
        Mix { on: w[t] != 0, color: [w[t + 1], w[t + 2], w[t + 3]], alpha: [w[t + 4], w[t + 5], w[t + 6]], mask: w[t + 7] as u8 }
    });
    give_blend(this, w[0], w[1] != 0, mix, out)
}
unsafe extern "win64" fn blend_desc(this: usize, out: *mut u8) {
    if out.is_null() {
        return;
    }
    let b = data::<BlendState>(this);
    let mut w = [0u32; 15];
    w[0] = b.coverage;
    for (i, m) in b.mix.iter().enumerate() {
        w[1 + i] = m.on as u32;
        out.add(60 + i).write(m.mask);
    }
    w[9..12].copy_from_slice(&b.mix[0].color);
    w[12..].copy_from_slice(&b.mix[0].alpha);
    (out as *mut [u32; 15]).write_unaligned(w);
}
unsafe extern "win64" fn blend_desc1(this: usize, out: *mut [u32; 66]) {
    if out.is_null() {
        return;
    }
    let b = data::<BlendState>(this);
    let mut w = [0u32; 66];
    w[0] = b.coverage;
    w[1] = b.independent as u32;
    for (t, m) in w[2..].chunks_exact_mut(8).zip(&b.mix) {
        t[0] = m.on as u32;
        t[1..4].copy_from_slice(&m.color);
        t[4..7].copy_from_slice(&m.alpha);
        t[7] = m.mask as u32;
    }
    out.write_unaligned(w);
}

pub unsafe extern "win64" fn create_depth(this: usize, desc: *const [u32; 13], out: *mut u8) -> HResult {
    if desc.is_null() {
        return fail(out, E_INVALIDARG);
    }
    if out.is_null() {
        return S_FALSE;
    }
    give(out, DepthState { device: Ref::new(this), desc: desc.read_unaligned() })
}
unsafe extern "win64" fn depth_desc(this: usize, out: *mut [u32; 13]) {
    if !out.is_null() {
        out.write_unaligned(data::<DepthState>(this).desc);
    }
}

pub unsafe extern "win64" fn create_raster(this: usize, desc: *const [u32; 10], out: *mut u8) -> HResult {
    if desc.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let d = desc.read_unaligned();
    // FillMode WIREFRAME 2, SOLID 3; CullMode NONE 1, FRONT 2, BACK 3
    if !matches!(d[0], 2 | 3) || !matches!(d[1], 1..=3) {
        return fail(out, E_INVALIDARG);
    }
    if d[0] == 2 {
        gap("Drahtgitter in Direct3D 10");
        return fail(out, E_NOTIMPL);
    }
    if out.is_null() {
        return S_FALSE;
    }
    give(out, RasterState { device: Ref::new(this), desc: d })
}
unsafe extern "win64" fn raster_desc(this: usize, out: *mut [u32; 10]) {
    if !out.is_null() {
        out.write_unaligned(data::<RasterState>(this).desc);
    }
}

pub unsafe extern "win64" fn create_sampler(this: usize, desc: *const [u32; 13], out: *mut u8) -> HResult {
    if desc.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let d = desc.read_unaligned();
    if d[1..4].iter().any(|a| !matches!(a, 1..=5)) {
        return fail(out, E_INVALIDARG);
    }
    if out.is_null() {
        return S_FALSE;
    }
    // D3D10_FILTER: Bit 2 linear beim Vergrößern, Bit 4 beim Verkleinern (gerichtet: beide)
    let sampler = Sampler { linear: d[0] & 0x14 != 0, address: [d[1], d[2]], border: std::array::from_fn(|i| f32::from_bits(d[7 + i])) };
    give(out, SamplerState { device: Ref::new(this), desc: d, sampler })
}
unsafe extern "win64" fn sampler_desc(this: usize, out: *mut [u32; 13]) {
    if !out.is_null() {
        out.write_unaligned(data::<SamplerState>(this).desc);
    }
}
