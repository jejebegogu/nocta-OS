//! Zeichenzustand eines Direct3D-10-Geräts: Binden, Abfragen und die Zeichenaufrufe.
//!
//! Quellen: Microsoft-Dokumentation „ID3D10Device“ (IA…, VS…, PS…, RS…, OM…, Draw…).
//! Gebundene Objekte hält das Gerät am Leben, und sie halten das Gerät: Wer es loswerden will, löst wie
//! unter Windows empfohlen zuerst alles mit ClearState.

use super::objects::*;
use super::*;
use crate::win::gfx::raster::{Draw, Mix, Sampler, Stage, Stream, View};
use crate::win::gfx::shader::Bindings;

const CONSTANTS: usize = 14;
const VIEWS: usize = 128;
const SAMPLERS: usize = 16;
const STREAMS: usize = 16;
const TARGETS: usize = 8;

#[derive(Default)]
pub struct Bound {
    program: Option<Ref>,
    constants: Vec<Option<Ref>>,
    views: Vec<Option<Ref>>,
    samplers: Vec<Option<Ref>>,
}
#[derive(Default)]
pub struct Pipeline {
    vertex: Bound,
    pixel: Bound,
    geometry: Bound,
    layout: Option<Ref>,
    streams: Vec<(Option<Ref>, u32, u32)>,
    index: (Option<Ref>, u32, u32),
    topology: u32,
    targets: Vec<Option<Ref>>,
    blend: (Option<Ref>, Option<[f32; 4]>, Option<u32>),
    depth: (Option<Ref>, u32),
    raster: Option<Ref>,
    viewports: Vec<[u32; 6]>,
    scissors: Vec<[i32; 4]>,
}

unsafe fn pipeline<'a>(this: usize) -> std::sync::MutexGuard<'a, Pipeline> {
    data::<Device>(this).pipeline.lock().unwrap()
}
unsafe fn hold(p: usize) -> Option<Ref> {
    (p != 0).then(|| Ref::new(p))
}
/// Zeiger aus einer Liste des Programms, die auch fehlen darf
unsafe fn listed(list: *const u8, i: usize) -> Option<Ref> {
    if list.is_null() {
        return None;
    }
    hold(wow::get_ptr(list.add(i * wow::ptr_size())))
}
unsafe fn set_slots(to: &mut Vec<Option<Ref>>, max: usize, first: u32, n: u32, list: *const u8) {
    let (first, n) = (first as usize, n as usize);
    if first + n > max {
        return;
    }
    if to.len() < first + n {
        to.resize_with(first + n, || None);
    }
    for i in 0..n {
        to[first + i] = listed(list, i);
    }
}
unsafe fn get_slots(from: &[Option<Ref>], first: u32, n: u32, out: *mut u8) {
    if out.is_null() {
        return;
    }
    for i in 0..n as usize {
        put(from.get(first as usize + i).and_then(Option::as_ref), out.add(i * wow::ptr_size()));
    }
}
unsafe fn put(r: Option<&Ref>, out: *mut u8) {
    match r {
        Some(r) => r.put(out),
        None => zero(out, 1),
    }
}

/// Setzen und Abfragen der Plätze eines Shaders
macro_rules! slots {
    ($($set:ident, $get:ident: $stage:ident.$field:ident[$max:expr];)*) => {$(
        pub unsafe extern "win64" fn $set(this: usize, first: u32, n: u32, list: *const u8) {
            set_slots(&mut pipeline(this).$stage.$field, $max, first, n, list);
        }
        pub unsafe extern "win64" fn $get(this: usize, first: u32, n: u32, out: *mut u8) {
            get_slots(&pipeline(this).$stage.$field, first, n, out);
        }
    )*};
}
slots! {
    vs_set_constants, vs_get_constants: vertex.constants[CONSTANTS];
    ps_set_constants, ps_get_constants: pixel.constants[CONSTANTS];
    gs_set_constants, gs_get_constants: geometry.constants[CONSTANTS];
    vs_set_views, vs_get_views: vertex.views[VIEWS];
    ps_set_views, ps_get_views: pixel.views[VIEWS];
    gs_set_views, gs_get_views: geometry.views[VIEWS];
    vs_set_samplers, vs_get_samplers: vertex.samplers[SAMPLERS];
    ps_set_samplers, ps_get_samplers: pixel.samplers[SAMPLERS];
    gs_set_samplers, gs_get_samplers: geometry.samplers[SAMPLERS];
}
macro_rules! single {
    ($($set:ident, $get:ident: $($field:ident).+;)*) => {$(
        pub unsafe extern "win64" fn $set(this: usize, p: usize) {
            pipeline(this).$($field).+ = hold(p);
        }
        pub unsafe extern "win64" fn $get(this: usize, out: *mut u8) {
            put(pipeline(this).$($field).+.as_ref(), out);
        }
    )*};
}
single! {
    vs_set, vs_get: vertex.program;
    ps_set, ps_get: pixel.program;
    set_layout, get_layout: layout;
    set_raster, get_raster: raster;
}
pub unsafe extern "win64" fn set_topology(this: usize, t: u32) {
    pipeline(this).topology = t;
}
pub unsafe extern "win64" fn get_topology(this: usize, out: *mut u32) {
    word(out, pipeline(this).topology);
}
pub unsafe extern "win64" fn set_streams(this: usize, first: u32, n: u32, list: *const u8, strides: *const u32, offsets: *const u32) {
    let (first, n) = (first as usize, n as usize);
    if first + n > STREAMS {
        return;
    }
    let mut p = pipeline(this);
    if p.streams.len() < first + n {
        p.streams.resize_with(first + n, Default::default);
    }
    let at = |l: *const u32, i: usize| if l.is_null() { 0 } else { l.add(i).read_unaligned() };
    for i in 0..n {
        p.streams[first + i] = (listed(list, i), at(strides, i), at(offsets, i));
    }
}
pub unsafe extern "win64" fn get_streams(this: usize, first: u32, n: u32, out: *mut u8, strides: *mut u32, offsets: *mut u32) {
    let p = pipeline(this);
    for i in 0..n as usize {
        let s = p.streams.get(first as usize + i);
        if !out.is_null() {
            put(s.and_then(|s| s.0.as_ref()), out.add(i * wow::ptr_size()));
        }
        if !strides.is_null() {
            word(strides.add(i), s.map_or(0, |s| s.1));
        }
        if !offsets.is_null() {
            word(offsets.add(i), s.map_or(0, |s| s.2));
        }
    }
}
pub unsafe extern "win64" fn set_index(this: usize, buffer: usize, format: u32, offset: u32) {
    pipeline(this).index = (hold(buffer), format, offset);
}
pub unsafe extern "win64" fn get_index(this: usize, out: *mut u8, format: *mut u32, offset: *mut u32) {
    let p = pipeline(this);
    put(p.index.0.as_ref(), out);
    word(format, p.index.1);
    word(offset, p.index.2);
}
pub unsafe extern "win64" fn set_targets(this: usize, n: u32, list: *const u8, _depth: usize) {
    if n as usize > TARGETS {
        return;
    }
    let new = (0..n as usize).map(|i| listed(list, i)).collect();
    pipeline(this).targets = new;
}
pub unsafe extern "win64" fn get_targets(this: usize, n: u32, out: *mut u8, depth: *mut u8) {
    get_slots(&pipeline(this).targets, 0, n, out);
    zero(depth, 1);
}
pub unsafe extern "win64" fn set_blend(this: usize, state: usize, factor: *const [f32; 4], mask: u32) {
    pipeline(this).blend = (hold(state), (!factor.is_null()).then(|| factor.read_unaligned()), Some(mask));
}
pub unsafe extern "win64" fn get_blend(this: usize, out: *mut u8, factor: *mut [f32; 4], mask: *mut u32) {
    let p = pipeline(this);
    put(p.blend.0.as_ref(), out);
    if !factor.is_null() {
        factor.write_unaligned(p.blend.1.unwrap_or([1.0; 4]));
    }
    word(mask, p.blend.2.unwrap_or(u32::MAX));
}
pub unsafe extern "win64" fn set_depth(this: usize, state: usize, reference: u32) {
    pipeline(this).depth = (hold(state), reference);
}
pub unsafe extern "win64" fn get_depth(this: usize, out: *mut u8, reference: *mut u32) {
    let p = pipeline(this);
    put(p.depth.0.as_ref(), out);
    word(reference, p.depth.1);
}
/// D3D10_VIEWPORT { INT x, y; UINT Breite, Höhe; FLOAT MinDepth, MaxDepth }
pub unsafe extern "win64" fn set_viewports(this: usize, n: u32, list: *const [u32; 6]) {
    let new = if list.is_null() { Vec::new() } else { (0..n.min(16) as usize).map(|i| list.add(i).read_unaligned()).collect() };
    pipeline(this).viewports = new;
}
pub unsafe extern "win64" fn set_scissors(this: usize, n: u32, list: *const [i32; 4]) {
    let new = if list.is_null() { Vec::new() } else { (0..n.min(16) as usize).map(|i| list.add(i).read_unaligned()).collect() };
    pipeline(this).scissors = new;
}
/// Ohne Ausgabeplatz nur die Anzahl; sonst füllt der Rest sich mit Nullen.
unsafe fn copy_list<T: Copy + Default>(from: &[T], n: *mut u32, out: *mut T) {
    if n.is_null() {
        return;
    }
    if !out.is_null() {
        for i in 0..n.read_unaligned() as usize {
            out.add(i).write_unaligned(from.get(i).copied().unwrap_or_default());
        }
    }
    n.write_unaligned(from.len() as u32);
}
pub unsafe extern "win64" fn get_viewports(this: usize, n: *mut u32, out: *mut [u32; 6]) {
    copy_list(&pipeline(this).viewports, n, out);
}
pub unsafe extern "win64" fn get_scissors(this: usize, n: *mut u32, out: *mut [i32; 4]) {
    copy_list(&pipeline(this).scissors, n, out);
}
pub unsafe extern "win64" fn clear_state(this: usize) {
    let old = std::mem::take(&mut *pipeline(this));
    drop(old); // erst ohne die Sperre: das kann Objekte freigeben
}

// ---- Zeichnen --------------------------------------------------------------------------------------------

enum Indices {
    Plain,
    Buffer { base: i32 },
}
unsafe fn object<T: Class>(r: &Option<Ref>) -> Option<&T> {
    r.as_ref().and_then(|r| ours::<T>(r.ptr()))
}
/// Gebundene Puffer, Ansichten und Filter eines Shaders
unsafe fn constants(b: &Bound) -> Vec<Option<&[u32]>> {
    b.constants.iter().map(|c| object::<Buffer>(c).map(|b| &*b.words())).collect()
}
unsafe fn views(b: &Bound) -> Vec<Option<View<'_>>> {
    let view = |v: &ResourceView| View { surface: &data::<Texture>(v.texture.ptr()).surface };
    b.views.iter().map(|v| object::<ResourceView>(v).map(view)).collect()
}
unsafe fn samplers(b: &Bound) -> Vec<Sampler> {
    b.samplers.iter().map(|s| object::<SamplerState>(s).map_or(Sampler::default(), |s| s.sampler)).collect()
}
unsafe fn run(this: usize, first: u32, n: u32, how: Indices, instances: u32, first_instance: u32) {
    const TRIANGLE_LIST: u32 = 4;
    const TRIANGLE_STRIP: u32 = 5;
    let p = pipeline(this);
    let Some(vertex) = object::<Program>(&p.vertex.program) else { return };
    if !matches!(p.topology, TRIANGLE_LIST | TRIANGLE_STRIP) {
        return gap("Punkte und Linien in Direct3D 10");
    }
    let indices: Vec<u32> = match how {
        Indices::Plain => (first..first.saturating_add(n)).collect(),
        Indices::Buffer { base } => {
            let Some(b) = object::<Buffer>(&p.index.0) else { return };
            let wide = p.index.1 == 42; // R32_UINT, sonst R16_UINT
            let at = |i: u32| {
                let k = p.index.2 as usize + (first + i) as usize * if wide { 4 } else { 2 };
                let w = b.words().get(k / 4).copied().unwrap_or(0);
                if wide {
                    w
                } else {
                    w >> (8 * (k & 2)) & 0xFFFF
                }
            };
            (0..n).map(|i| at(i).wrapping_add_signed(base)).collect()
        }
    };
    let (vc, vv, vs) = (constants(&p.vertex), views(&p.vertex), samplers(&p.vertex));
    let (pc, pv, ps) = (constants(&p.pixel), views(&p.pixel), samplers(&p.pixel));
    let pixel = object::<Program>(&p.pixel.program);
    let streams: Vec<_> = p
        .streams
        .iter()
        .map(|(b, stride, offset)| {
            object::<Buffer>(b).map(|b| Stream { data: b.words(), stride: *stride as usize, offset: *offset as usize })
        })
        .collect();
    let targets: Vec<_> =
        p.targets.iter().map(|t| object::<TargetView>(t).map(|t| data::<Texture>(t.texture.ptr()).surface.clone())).collect();
    let raster = object::<RasterState>(&p.raster).map(|r| r.desc);
    let Some(v) = p.viewports.first() else { return };
    let sized = [v[0] as i32 as f32, v[1] as i32 as f32, v[2] as f32, v[3] as f32, f32::from_bits(v[4]), f32::from_bits(v[5])];
    let draw = Draw {
        vertex: Stage { shader: &vertex.shader, bindings: Bindings { constants: &vc, views: &vv, samplers: &vs } },
        pixel: pixel.map(|x| Stage { shader: &x.shader, bindings: Bindings { constants: &pc, views: &pv, samplers: &ps } }),
        elements: object::<Layout>(&p.layout).map_or(&[], |l| &l.elements),
        streams: &streams,
        targets,
        mix: object::<BlendState>(&p.blend.0).map_or([Mix::default(); 8], |b| b.mix),
        factor: p.blend.1.unwrap_or([1.0; 4]),
        strip: p.topology == TRIANGLE_STRIP,
        cull: raster.map_or(3, |r| r[1]),
        front_ccw: raster.is_some_and(|r| r[2] != 0),
        viewport: sized,
        // Eingeschalteter Ausschnitt ohne Rechteck lässt nichts durch.
        scissor: raster.filter(|r| r[7] != 0).map(|_| p.scissors.first().copied().unwrap_or([0; 4])),
    };
    draw.run(&indices, 0..instances, first_instance);
}
pub unsafe extern "win64" fn draw(this: usize, n: u32, first: u32) {
    run(this, first, n, Indices::Plain, 1, 0);
}
pub unsafe extern "win64" fn draw_indexed(this: usize, n: u32, first: u32, base: i32) {
    run(this, first, n, Indices::Buffer { base }, 1, 0);
}
pub unsafe extern "win64" fn draw_instanced(this: usize, n: u32, instances: u32, first: u32, first_instance: u32) {
    run(this, first, n, Indices::Plain, instances, first_instance);
}
pub unsafe extern "win64" fn draw_indexed_instanced(this: usize, n: u32, instances: u32, first: u32, base: i32, first_instance: u32) {
    run(this, first, n, Indices::Buffer { base }, instances, first_instance);
}
