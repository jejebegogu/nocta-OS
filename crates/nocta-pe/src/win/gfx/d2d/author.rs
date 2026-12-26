//! Eigene Effekte von Programmen: Anmeldung, Ablaufplan aus Verarbeitungsschritten, Pixelshader.
//!
//! Das Programm liefert ein Objekt mit ID2D1EffectImpl. Es baut in Initialize einen Plan
//! (ID2D1TransformGraph) aus fertigen Schritten und eigenen (ID2D1DrawTransform), deren Pixelshader hier
//! für jeden Bildpunkt läuft. Quellen: Microsoft-Dokumentation „Custom effects“, „ID2D1EffectContext“,
//! „ID2D1TransformGraph“, „ID2D1Transform“, „ID2D1DrawInfo“, „HLSL Helpers“ (Eingänge der Shader).
//! Grenzen (KI-PE-077): keine Vertex- und Compute-Shader, keine ResourceTexture, keine Farbprofile, keine
//! Anmeldung aus einem IStream.

use super::super::com::*;
use super::super::raster::{self, Mix, Sampler, View};
use super::super::shader::{self, Bindings, Shader, N};
use super::effects::{self, kind, limited, slot, wide, Effect, Scene, Source, INVALID_GRAPH, TOO_LARGE};
use super::filter::{self, Sheet, EVERYWHERE, NOWHERE};
use super::paint::{cut, is_empty, Rect};
use crate::win::{comrest, heap};
use crate::wow;
use std::sync::{Arc, Mutex};

const IIMPL: Iid = guid(0xa248_fd3f, 0x3e6c, 0x4e63, 0x9f03_7f68_ecc9_1db9);
const ICONTEXT: Iid = guid(0x3d9f_916b, 0x27dc, 0x4ad7, 0xb4f1_6494_5340_f563);
const IGRAPH: Iid = guid(0x13d2_9038, 0xc3e6, 0x4034, 0x9081_13b5_3a41_7992);
const INODE: Iid = guid(0xb2ef_e1e7, 0x729f, 0x4102, 0x949f_505f_a21b_f666);
const IDRAW: Iid = guid(0x36bf_dcb6, 0x9739, 0x435d, 0xa30d_a653_beff_6a6f);
const IRENDER_INFO: Iid = guid(0x519a_e1bd, 0xd19a, 0x420d, 0xb849_364f_5947_76b7);
const IDRAW_INFO: Iid = guid(0x693c_e632, 0x7f2f, 0x45de, 0x93fe_18d8_8b37_aa21);
const IBOUNDS: Iid = guid(0x90f7_32e2, 0x5092, 0x4606, 0xa819_8651_970b_accd);
const IOFFSET: Iid = guid(0x3fe6_adea, 0x7643, 0x4f53, 0xbd14_a0ce_63f2_4042);
const ICONCRETE: Iid = guid(0x1a79_9d8a, 0x69f7, 0x4e4c, 0x9fed_437c_cc66_84cc);
const IBORDER: Iid = guid(0x4998_735c, 0x3a19, 0x473c, 0x9781_6568_47e3_a347);
const IBLEND: Iid = guid(0x63ac_0b32, 0xba44, 0x450f, 0x8806_7f4c_a1ff_2f1b);
const INSUFFICIENT_DEVICE: HResult = 0x8899_0026_u32 as i32;

// ---- Anmeldung -------------------------------------------------------------------------------------------

pub struct Property {
    pub name: String,
    pub kind: u32,
    /// Methoden des Programms zum Setzen und Lesen; 0: gibt es nicht
    set: usize,
    get: usize,
}
/// Ein angemeldeter Effekt
pub struct Registration {
    pub id: Iid,
    pub props: Vec<Property>,
    /// Name und Text der Angaben über den Effekt (DisplayName, Author, …)
    pub meta: Vec<(String, String)>,
    pub inputs: [u32; 2],
    factory: usize,
}
/// Ein Element der Beschreibung: Name, Attribute, ob es auf- oder zugeht
struct Tag<'a> {
    name: &'a str,
    attributes: Vec<(&'a str, String)>,
    opens: bool,
    closes: bool,
}
impl Tag<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|a| a.0 == name).map(|a| &*a.1)
    }
}
/// Elemente eines XML-Texts, so viel davon, wie die Beschreibung eines Effekts braucht
fn tags(mut s: &str) -> Option<Vec<Tag<'_>>> {
    let plain = |v: &str| v.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
    let mut out = Vec::new();
    while let Some(i) = s.find('<') {
        s = &s[i + 1..];
        if let Some(rest) = s.strip_prefix("!--") {
            s = &rest[rest.find("-->")? + 3..];
            continue;
        }
        if s.starts_with(['?', '!']) {
            s = &s[s.find('>')? + 1..];
            continue;
        }
        let opens = !s.starts_with('/');
        s = s.trim_start_matches('/');
        let n = s.find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
        let mut tag = Tag { name: &s[..n], attributes: Vec::new(), opens, closes: !opens };
        s = s[n..].trim_start();
        while !s.starts_with('>') {
            if let Some(rest) = s.strip_prefix('/') {
                tag.closes = true;
                s = rest.trim_start();
                continue;
            }
            let (name, rest) = s.split_once('=')?;
            let rest = rest.trim_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, rest) = rest[1..].split_once(quote)?;
            tag.attributes.push((name.trim_end(), plain(value)));
            s = rest.trim_start();
        }
        out.push(tag);
    }
    Some(out)
}
/// D2D1_PROPERTY_TYPE zu den Namen der Beschreibung
fn kind_of(s: &str) -> Option<u32> {
    Some(match s {
        "string" => kind::STRING,
        "bool" => kind::BOOL,
        "uint32" => kind::UINT32,
        "int32" => 4,
        "float" => kind::FLOAT,
        "vector2" => kind::VECTOR2,
        "vector3" => 7,
        "vector4" => kind::VECTOR4,
        "blob" => 9,
        "iunknown" => 10,
        "enum" => kind::ENUM,
        "clsid" => kind::CLSID,
        "matrix3x2" => kind::MATRIX_3X2,
        "matrix4x3" => 15,
        "matrix4x4" => kind::MATRIX_4X4,
        "matrix5x4" => kind::MATRIX_5X4,
        "colorcontext" => 18,
        _ => return None,
    })
}
impl Registration {
    /// `bindings`: Name, Methode zum Setzen und Methode zum Lesen je Eigenschaft
    fn read(id: Iid, xml: &str, bindings: &[(String, usize, usize)], factory: usize) -> Option<Registration> {
        let mut out = Registration { id, props: Vec::new(), meta: Vec::new(), inputs: [0; 2], factory };
        let (mut depth, mut count, mut limits, mut seen) = (0, 0, [None, None], false);
        for t in tags(xml)? {
            if t.opens {
                match (depth, t.name) {
                    (0, "Effect") => seen = true,
                    (1, "Inputs") => limits = ["minimum", "maximum"].map(|n| t.get(n).and_then(|v| v.parse().ok())),
                    (2, "Input") => count += 1,
                    // Angaben über den Effekt tragen ihren Wert bei sich, seine Eigenschaften eine Vorgabe innen.
                    (1, "Property") => {
                        let (name, kind) = (t.get("name")?.to_owned(), kind_of(t.get("type")?)?);
                        match t.get("value") {
                            Some(v) => out.meta.push((name, v.to_owned())),
                            None => {
                                let (set, get) = bindings.iter().find(|b| b.0 == name).map_or((0, 0), |b| (b.1, b.2));
                                out.props.push(Property { name, kind, set, get });
                            }
                        }
                    }
                    _ => {}
                }
            }
            depth += t.opens as i32 - t.closes as i32;
        }
        let bound = |b: &(String, usize, usize)| out.props.iter().any(|p| p.name == b.0);
        if !seen || depth != 0 || !bindings.iter().all(bound) {
            return None;
        }
        out.inputs = [limits[0].unwrap_or(count), limits[1].unwrap_or(count).max(limits[0].unwrap_or(count))];
        (out.inputs[0] <= 4096).then_some(out)
    }
}
/// ID2D1Factory1::RegisterEffectFromString
pub unsafe fn register(id: *const Iid, xml: *const u16, bindings: *const u8, n: u32, factory: usize) -> Result<Registration, HResult> {
    if id.is_null() || xml.is_null() || factory == 0 || (bindings.is_null() && n > 0) {
        return Err(E_INVALIDARG);
    }
    let at = |i: usize| slot(bindings, i);
    let bindings: Vec<_> = (0..n as usize).map(|i| (wide(at(3 * i) as *const u16), at(3 * i + 1), at(3 * i + 2))).collect();
    Registration::read(id.read_unaligned(), &wide(xml), &bindings, factory).ok_or(E_INVALIDARG)
}

// ---- Ein Effekt des Programms ----------------------------------------------------------------------------

/// Speicher, den auch 32-Bit-Programme erreichen
struct Shared(*mut u8);
impl Shared {
    fn new(n: usize) -> Shared {
        // SAFETY: gerade angelegt und gleich geleert
        unsafe {
            let p = heap::malloc(n.max(8));
            std::ptr::write_bytes(p, 0, n.max(8));
            Shared(p)
        }
    }
    fn rects(r: &[Rect]) -> Shared {
        let s = Shared::new(r.len() * 16);
        for (i, r) in r.iter().enumerate() {
            // LONG_MIN und LONG_MAX heißen unbegrenzt.
            let r = std::array::from_fn(|k| if r[k].abs() < EVERYWHERE[2] { r[k] } else { [i32::MIN, i32::MAX][(r[k] > 0) as usize] });
            // SAFETY: Platz für alle Rechtecke, siehe oben
            unsafe { (s.0 as *mut Rect).add(i).write_unaligned(r) };
        }
        s
    }
    unsafe fn rect(&self, i: usize) -> Rect {
        let r = cut((self.0 as *const Rect).add(i).read_unaligned(), EVERYWHERE);
        if is_empty(r) {
            NOWHERE
        } else {
            r
        }
    }
    fn at(&self) -> usize {
        self.0 as usize
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: aus `new`
        unsafe { heap::free(self.0) };
    }
}

pub struct Custom {
    pub about: Arc<Registration>,
    /// ID2D1EffectImpl des Programms
    own: Ref,
    context: Ref,
    graph: Ref,
    /// Was sich seit dem letzten Zeichnen geändert hat (D2D1_CHANGE_TYPE: Eigenschaften 1, Umfeld 2, Plan 3)
    changed: Mutex<Option<u32>>,
}
impl Custom {
    pub unsafe fn new(factory: Ref, about: Arc<Registration>) -> Result<Custom, HResult> {
        let out = Shared::new(8);
        let r = wow::call_app(about.factory, &[out.at()]) as HResult;
        if r < 0 {
            return Err(r);
        }
        let own = Ref::adopt(wow::get_ptr(out.0)).query(&IIMPL).ok_or(E_NOINTERFACE)?;
        let context = Ref::adopt(new(Context { factory, dpi: Mutex::new([96.0; 2]), shaders: Mutex::default() }));
        let graph = Ref::adopt(new(Graph { inputs: Mutex::new(about.inputs[0]), plan: Mutex::default() }));
        let c = Custom { about, own, context, graph, changed: Mutex::new(Some(3)) };
        match comrest::method(c.own.ptr(), 3, &[c.context.ptr(), c.graph.ptr()]) as HResult {
            r if r < 0 => Err(r),
            _ => Ok(c),
        }
    }
    unsafe fn graph(&self) -> &Graph {
        data::<Graph>(self.graph.ptr())
    }
    /// Die Zahl der Eingänge ist neu.
    pub unsafe fn recount(&self, n: u32) -> HResult {
        *self.graph().inputs.lock().unwrap() = n;
        *self.changed.lock().unwrap() = Some(3);
        comrest::method(self.own.ptr(), 5, &[self.graph.ptr()]) as HResult
    }
    pub unsafe fn get(&self, i: usize) -> Result<Vec<u8>, HResult> {
        let p = self.about.props.get(i).filter(|p| p.get != 0).ok_or(effects::INVALID_PROPERTY)?;
        let size = Shared::new(8);
        // Erst nur nach der Größe fragen; manche Methoden melden dabei, dass der Platz nicht reicht.
        wow::call_app(p.get, &[self.own.ptr(), 0, 0, size.at()]);
        let n = (size.0 as *const u32).read();
        let out = Shared::new(n as usize);
        let r = wow::call_app(p.get, &[self.own.ptr(), out.at(), n as usize, size.at()]) as HResult;
        if r < 0 {
            return Err(r);
        }
        Ok(std::slice::from_raw_parts(out.0, n as usize).to_vec())
    }
    pub unsafe fn set(&self, i: usize, p: *const u8, n: u32) -> HResult {
        let Some(f) = self.about.props.get(i).map(|p| p.set).filter(|f| *f != 0) else { return effects::INVALID_PROPERTY };
        let r = wow::call_app(f, &[self.own.ptr(), p as usize, n as usize]) as HResult;
        if r >= 0 {
            self.changed.lock().unwrap().get_or_insert(1);
        }
        r
    }
    /// Dem Programm Gelegenheit geben, sich auf das Zeichnen einzustellen
    unsafe fn prepare(&self, v: Scene) -> Result<(Plan, Vec<(Iid, Arc<Shader>)>), HResult> {
        let context = data::<Context>(self.context.ptr());
        let moved = std::mem::replace(&mut *context.dpi.lock().unwrap(), v.dpi) != v.dpi;
        let change = self.changed.lock().unwrap().take().or(moved.then_some(2));
        if let Some(c) = change {
            let r = comrest::method(self.own.ptr(), 4, &[c as usize]) as HResult;
            if r < 0 {
                *self.changed.lock().unwrap() = Some(c);
                return Err(r);
            }
        }
        Ok((self.graph().plan.lock().unwrap().clone(), context.shaders.lock().unwrap().clone()))
    }
    pub unsafe fn bounds(&self, inputs: &[&dyn Source], v: Scene) -> Result<Rect, HResult> {
        let (plan, shaders) = self.prepare(v)?;
        let run = Run { plan: &plan, inputs, shaders: &shaders, v };
        run.bounds(plan.output.ok_or(INVALID_GRAPH)?, 0)
    }
    pub unsafe fn render(&self, inputs: &[&dyn Source], want: Rect, v: Scene) -> Result<Sheet, HResult> {
        let (plan, shaders) = self.prepare(v)?;
        let run = Run { plan: &plan, inputs, shaders: &shaders, v };
        run.render(plan.output.ok_or(INVALID_GRAPH)?, want, 0)
    }
}
impl Drop for Custom {
    /// Schritte sind oft das Effektobjekt selbst; ohne das Lösen hielten sich beide für immer fest.
    fn drop(&mut self) {
        // SAFETY: eigenes Objekt, solange `self` lebt
        let old = unsafe { std::mem::take(&mut *self.graph().plan.lock().unwrap()) };
        drop(old);
    }
}

// ---- ID2D1TransformGraph ---------------------------------------------------------------------------------

/// Woher ein Eingang sein Bild bekommt: vom Effekt selbst oder von einem Schritt (Zeiger)
#[derive(Clone, Copy, PartialEq)]
enum From {
    Input(u32),
    Node(usize),
}
/// Ein Schritt; bei eigenen des Programms sein ID2D1DrawTransform und die Angaben zum Zeichnen
#[derive(Clone)]
struct Node {
    node: Ref,
    draw: Option<(Ref, Ref)>,
}
#[derive(Clone, Default)]
struct Plan {
    nodes: Vec<Node>,
    /// Schritt, Nummer seines Eingangs, Quelle
    wires: Vec<(usize, u32, From)>,
    output: Option<From>,
}
struct Graph {
    inputs: Mutex<u32>,
    plan: Mutex<Plan>,
}
impl Class for Graph {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&GRAPH] }
    }
}
interface!(GRAPH, [IGRAPH], {
    graph_inputs => b"w",
    graph_single => b"ww",
    graph_add => b"ww",
    graph_remove => b"ww",
    graph_output => b"ww",
    graph_connect => b"wwww",
    graph_connect_input => b"wwww",
    graph_clear => b"w",
    graph_passthrough => b"ww",
});
unsafe fn plan(this: usize) -> std::sync::MutexGuard<'static, Plan> {
    data::<Graph>(this).plan.lock().unwrap()
}
impl Plan {
    fn has(&self, p: usize) -> bool {
        self.nodes.iter().any(|n| n.node.ptr() == p)
    }
    fn wire(&mut self, to: usize, i: u32, from: From) {
        self.wires.retain(|w| (w.0, w.1) != (to, i));
        self.wires.push((to, i, from));
    }
}
unsafe fn count_of(node: usize) -> u32 {
    comrest::method(node, 3, &[]) as u32
}
unsafe extern "win64" fn graph_inputs(this: usize) -> u32 {
    *data::<Graph>(this).inputs.lock().unwrap()
}
unsafe extern "win64" fn graph_single(this: usize, node: usize) -> HResult {
    graph_clear(this);
    let r = graph_add(this, node);
    if r < 0 {
        return r;
    }
    let n = count_of(node);
    if n > graph_inputs(this) {
        return E_INVALIDARG;
    }
    let mut p = plan(this);
    (0..n).for_each(|i| p.wire(node, i, From::Input(i)));
    p.output = Some(From::Node(node));
    S_OK
}
unsafe extern "win64" fn graph_add(this: usize, node: usize) -> HResult {
    if node == 0 || plan(this).has(node) {
        return E_INVALIDARG;
    }
    let held = Ref::new(node);
    let mut draw = None;
    if ours::<Fixed>(node).is_none() {
        let Some(t) = held.query(&IDRAW) else {
            gap("ein Schritt eines Effekts, der kein ID2D1DrawTransform ist");
            return E_NOTIMPL;
        };
        let info = Ref::adopt(new(DrawInfo { state: Mutex::default() }));
        let r = comrest::method(t.ptr(), 7, &[info.ptr()]) as HResult;
        if r < 0 {
            return r;
        }
        draw = Some((t, info));
    }
    plan(this).nodes.push(Node { node: held, draw });
    S_OK
}
unsafe extern "win64" fn graph_remove(this: usize, node: usize) -> HResult {
    let old = {
        let mut p = plan(this);
        let Some(i) = p.nodes.iter().position(|n| n.node.ptr() == node) else { return E_INVALIDARG };
        p.wires.retain(|w| w.0 != node && w.2 != From::Node(node));
        p.output = p.output.filter(|o| *o != From::Node(node));
        p.nodes.remove(i)
    };
    drop(old); // Release des Programms erst ohne die Sperre
    S_OK
}
unsafe extern "win64" fn graph_output(this: usize, node: usize) -> HResult {
    let mut p = plan(this);
    if !p.has(node) {
        return E_INVALIDARG;
    }
    p.output = Some(From::Node(node));
    S_OK
}
unsafe extern "win64" fn graph_connect(this: usize, from: usize, to: usize, i: u32) -> HResult {
    let mut p = plan(this);
    if !p.has(from) || !p.has(to) {
        return E_INVALIDARG;
    }
    p.wire(to, i, From::Node(from));
    S_OK
}
unsafe extern "win64" fn graph_connect_input(this: usize, input: u32, to: usize, i: u32) -> HResult {
    let n = graph_inputs(this);
    let mut p = plan(this);
    if input >= n || !p.has(to) {
        return E_INVALIDARG;
    }
    p.wire(to, i, From::Input(input));
    S_OK
}
unsafe extern "win64" fn graph_clear(this: usize) {
    let old = std::mem::take(&mut *plan(this));
    drop(old);
}
/// Den Eingang unverändert weitergeben
unsafe extern "win64" fn graph_passthrough(this: usize, input: u32) -> HResult {
    if input >= graph_inputs(this) {
        return E_INVALIDARG;
    }
    graph_clear(this);
    plan(this).output = Some(From::Input(input));
    S_OK
}

// ---- Fertige Schritte ------------------------------------------------------------------------------------

enum Fixed {
    Offset(Mutex<[i32; 2]>),
    Bounds(Mutex<Rect>),
    Border(Mutex<[u32; 2]>),
    /// Zahl der Eingänge und D2D1_BLEND_DESCRIPTION
    Blend(u32, Mutex<[u32; 10]>),
    Effect(Ref),
}
impl Class for Fixed {
    fn interfaces(&self) -> &'static [&'static Interface] {
        match self {
            Fixed::Offset(_) => const { &[&OFFSET] },
            Fixed::Bounds(_) => const { &[&BOUNDS] },
            Fixed::Border(_) => const { &[&BORDER] },
            Fixed::Blend(..) => const { &[&BLEND] },
            Fixed::Effect(_) => const { &[&NODE] },
        }
    }
}
interface!(NODE, [INODE], { fixed_inputs => b"w" });
interface!(OFFSET, [INODE, IOFFSET], { fixed_inputs => b"w", set_offset => b"wq", get_offset => b"ww" });
interface!(BOUNDS, [INODE, IBOUNDS], { fixed_inputs => b"w", set_bounds => b"ww", get_bounds => b"ww" });
interface!(BORDER, [INODE, ICONCRETE, IBORDER], {
    fixed_inputs => b"w",
    set_output_buffer => b"www",
    set_cached => b"ww",
    set_mode::<0> => b"ww",
    set_mode::<1> => b"ww",
    get_mode::<0> => b"w",
    get_mode::<1> => b"w",
});
interface!(BLEND, [INODE, ICONCRETE, IBLEND], {
    fixed_inputs => b"w",
    set_output_buffer => b"www",
    set_cached => b"ww",
    set_blend => b"ww",
    get_blend => b"ww",
});
unsafe extern "win64" fn fixed_inputs(this: usize) -> u32 {
    match data::<Fixed>(this) {
        Fixed::Blend(n, _) => *n,
        Fixed::Effect(e) => comrest::method(e.ptr(), 17, &[]) as u32,
        _ => 1,
    }
}
/// POINT als Wert: zwei Zahlen in einem Register
unsafe extern "win64" fn set_offset(this: usize, p: u64) {
    if let Fixed::Offset(o) = data(this) {
        *o.lock().unwrap() = [p as i32, (p >> 32) as i32];
    }
}
unsafe extern "win64" fn get_offset(this: usize, out: *mut [i32; 2]) -> *mut [i32; 2] {
    if let Fixed::Offset(o) = data(this) {
        out.write_unaligned(*o.lock().unwrap());
    }
    out
}
unsafe extern "win64" fn set_bounds(this: usize, r: *const Rect) {
    if let Fixed::Bounds(b) = data(this) {
        *b.lock().unwrap() = r.read_unaligned();
    }
}
unsafe extern "win64" fn get_bounds(this: usize, out: *mut Rect) -> *mut Rect {
    if let Fixed::Bounds(b) = data(this) {
        out.write_unaligned(*b.lock().unwrap());
    }
    out
}
/// Zwischenbilder rechnen immer mit Fließkommazahlen, genauer geht es nicht.
extern "win64" fn set_output_buffer(_this: usize, _precision: u32, _channels: u32) -> HResult {
    S_OK
}
extern "win64" fn set_cached(_this: usize, _cached: i32) {}
unsafe extern "win64" fn set_mode<const I: usize>(this: usize, mode: u32) {
    if let Fixed::Border(m) = data(this) {
        m.lock().unwrap()[I] = mode;
    }
}
unsafe extern "win64" fn get_mode<const I: usize>(this: usize) -> u32 {
    match data(this) {
        Fixed::Border(m) => m.lock().unwrap()[I],
        _ => 0,
    }
}
unsafe extern "win64" fn set_blend(this: usize, d: *const [u32; 10]) {
    if let Fixed::Blend(_, b) = data(this) {
        *b.lock().unwrap() = d.read_unaligned();
    }
}
unsafe extern "win64" fn get_blend(this: usize, out: *mut [u32; 10]) {
    if let Fixed::Blend(_, b) = data(this) {
        out.write_unaligned(*b.lock().unwrap());
    }
}

// ---- ID2D1DrawInfo ---------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Drawing {
    shader: Option<Iid>,
    constants: Vec<u32>,
    /// D2D1_FILTER je Eingang; ohne Angabe linear
    filters: Vec<(u32, u32)>,
}
struct DrawInfo {
    state: Mutex<Drawing>,
}
impl Class for DrawInfo {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&DRAW_INFO] }
    }
}
interface!(DRAW_INFO, [IRENDER_INFO, IDRAW_INFO], {
    set_description => b"wwq",
    set_output_buffer => b"www",
    set_cached => b"ww",
    set_hint => b"ww",
    set_constants => b"www",
    set_texture => b"www",
    set_vertex_constants => b"www",
    set_shader => b"www",
    set_vertices => b"wwwwww",
});
unsafe fn drawing<'a>(this: usize) -> std::sync::MutexGuard<'a, Drawing> {
    data::<DrawInfo>(this).state.lock().unwrap()
}
/// D2D1_INPUT_DESCRIPTION als Wert: Filter und Zahl der verkleinerten Fassungen
unsafe extern "win64" fn set_description(this: usize, input: u32, d: u64) -> HResult {
    let mut s = drawing(this);
    s.filters.retain(|f| f.0 != input);
    s.filters.push((input, d as u32));
    S_OK
}
extern "win64" fn set_hint(_this: usize, _instructions: u32) {}
unsafe extern "win64" fn set_constants(this: usize, p: *const u32, n: u32) -> HResult {
    if p.is_null() && n > 0 {
        return E_INVALIDARG;
    }
    // Ein angebrochenes Wort am Ende zählt mit, gelesen wird nur bis zum Ende der Daten.
    let bytes = std::slice::from_raw_parts(if n == 0 { [0u8; 0].as_ptr() } else { p as *const u8 }, n as usize);
    let word = |c: &[u8]| u32::from_le_bytes(std::array::from_fn(|i| c.get(i).copied().unwrap_or(0)));
    drawing(this).constants = bytes.chunks(4).map(word).collect();
    S_OK
}
unsafe extern "win64" fn set_texture(_this: usize, _i: u32, texture: usize) -> HResult {
    // Es gibt keine ResourceTexture, also kann nur eine leere ankommen.
    if texture == 0 {
        S_OK
    } else {
        E_INVALIDARG
    }
}
unsafe extern "win64" fn set_vertex_constants(_this: usize, _p: usize, _n: u32) -> HResult {
    gap("Vertexshader in Effekten");
    E_NOTIMPL
}
unsafe extern "win64" fn set_shader(this: usize, id: *const Iid, _options: u32) -> HResult {
    if id.is_null() {
        return E_INVALIDARG;
    }
    drawing(this).shader = Some(id.read_unaligned());
    S_OK
}
unsafe extern "win64" fn set_vertices(_this: usize, buffer: usize, options: u32, blend: usize, range: usize, shader: usize) -> HResult {
    if buffer == 0 && options == 0 && blend == 0 && range == 0 && shader == 0 {
        return S_OK;
    }
    gap("Vertexshader in Effekten");
    E_NOTIMPL
}

// ---- ID2D1EffectContext ----------------------------------------------------------------------------------

struct Context {
    factory: Ref,
    dpi: Mutex<[f32; 2]>,
    shaders: Mutex<Vec<(Iid, Arc<Shader>)>>,
}
impl Class for Context {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&CONTEXT] }
    }
}
interface!(CONTEXT, [ICONTEXT], {
    context_dpi => b"www",
    context_effect => b"www",
    context_level => b"wwww",
    context_node => b"www",
    context_blend => b"wwww",
    context_border => b"wwww",
    context_offset => b"wqw",
    context_bounds => b"www",
    load_pixel_shader => b"wwww",
    load_other_shader => b"wwww",
    load_other_shader => b"wwww",
    is_loaded => b"ww",
    create_texture => b"wwwwwww",
    find_resource => b"www",
    create_vertices => b"wwwww",
    find_resource => b"www",
    create_color => b"wwwww",
    create_color_from => b"www",
    create_color_from => b"www",
    check_feature => b"wwww",
    is_precise => b"ww",
});
unsafe extern "win64" fn context_dpi(this: usize, x: *mut f32, y: *mut f32) {
    let d = *data::<Context>(this).dpi.lock().unwrap();
    x.write_unaligned(d[0]);
    y.write_unaligned(d[1]);
}
unsafe extern "win64" fn context_effect(this: usize, id: *const Iid, out: *mut u8) -> HResult {
    if id.is_null() {
        return fail(out, E_INVALIDARG);
    }
    effects::create(data::<Context>(this).factory.clone(), &id.read_unaligned(), out)
}
/// Höchste Stufe der Liste, die das Software-Gerät kann: D3D_FEATURE_LEVEL_10_1
unsafe extern "win64" fn context_level(_this: usize, list: *const u32, n: u32, out: *mut u32) -> HResult {
    if list.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    match (0..n as usize).map(|i| list.add(i).read_unaligned()).filter(|l| *l <= 0xa100).max() {
        Some(l) => {
            out.write_unaligned(l);
            S_OK
        }
        None => INSUFFICIENT_DEVICE,
    }
}
unsafe extern "win64" fn context_node(_this: usize, effect: usize, out: *mut u8) -> HResult {
    match ours::<Effect>(effect) {
        Some(_) => give(out, Fixed::Effect(Ref::new(effect))),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn context_blend(_this: usize, n: u32, d: *const [u32; 10], out: *mut u8) -> HResult {
    if d.is_null() || !(2..=4096).contains(&n) {
        return fail(out, E_INVALIDARG);
    }
    give(out, Fixed::Blend(n, Mutex::new(d.read_unaligned())))
}
unsafe extern "win64" fn context_border(_this: usize, x: u32, y: u32, out: *mut u8) -> HResult {
    give(out, Fixed::Border(Mutex::new([x, y])))
}
unsafe extern "win64" fn context_offset(_this: usize, p: u64, out: *mut u8) -> HResult {
    give(out, Fixed::Offset(Mutex::new([p as i32, (p >> 32) as i32])))
}
unsafe extern "win64" fn context_bounds(_this: usize, r: *const Rect, out: *mut u8) -> HResult {
    if r.is_null() {
        return fail(out, E_INVALIDARG);
    }
    give(out, Fixed::Bounds(Mutex::new(r.read_unaligned())))
}
unsafe extern "win64" fn load_pixel_shader(this: usize, id: *const Iid, p: *const u8, n: u32) -> HResult {
    if id.is_null() {
        return E_INVALIDARG;
    }
    let Some(code) = shader::container(p, n as usize) else { return E_INVALIDARG };
    match Shader::parse(code) {
        Ok(s) if s.stage == shader::Stage::Pixel => {
            let (id, mut all) = (id.read_unaligned(), data::<Context>(this).shaders.lock().unwrap());
            all.retain(|s| s.0 != id);
            all.push((id, Arc::new(s)));
            S_OK
        }
        Ok(_) => E_INVALIDARG,
        Err(e) => {
            eprintln!("nocta-pe: Grafik: Shader eines Effekts nicht ausführbar: {e} (KI-PE-077)");
            E_INVALIDARG
        }
    }
}
unsafe extern "win64" fn load_other_shader(_this: usize, _id: usize, _p: usize, _n: u32) -> HResult {
    gap("Vertex- und Compute-Shader in Effekten");
    E_NOTIMPL
}
unsafe extern "win64" fn is_loaded(this: usize, id: *const Iid) -> i32 {
    let known = !id.is_null() && data::<Context>(this).shaders.lock().unwrap().iter().any(|s| s.0 == id.read_unaligned());
    known as i32
}
unsafe extern "win64" fn create_texture(_t: usize, _id: usize, _p: usize, _data: usize, _strides: usize, _n: u32, out: *mut u8) -> HResult {
    gap("eigene Texturen in Effekten (CreateResourceTexture)");
    fail(out, E_NOTIMPL)
}
/// HRESULT_FROM_WIN32(ERROR_NOT_FOUND): Unter keiner Kennung liegt etwas.
unsafe extern "win64" fn find_resource(_this: usize, _id: usize, out: *mut u8) -> HResult {
    fail(out, 0x8007_0490_u32 as i32)
}
unsafe extern "win64" fn create_vertices(_this: usize, _p: usize, _id: usize, _custom: usize, out: *mut u8) -> HResult {
    gap("Eckenpuffer in Effekten (CreateVertexBuffer)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn create_color(_this: usize, _space: u32, _p: usize, _n: u32, out: *mut u8) -> HResult {
    gap("Farbprofile in Effekten");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn create_color_from(_this: usize, _p: usize, out: *mut u8) -> HResult {
    gap("Farbprofile in Effekten");
    fail(out, E_NOTIMPL)
}
/// D2D1_FEATURE: weder doppelte Genauigkeit noch Compute-Shader
unsafe extern "win64" fn check_feature(_this: usize, feature: u32, out: *mut u32, n: u32) -> HResult {
    if feature > 1 || out.is_null() || n < 4 {
        return E_INVALIDARG;
    }
    out.write_unaligned(0);
    S_OK
}
/// D2D1_BUFFER_PRECISION: alle bekannten, gerechnet wird mit 32 Bit je Kanal
extern "win64" fn is_precise(_this: usize, p: u32) -> i32 {
    (p <= 5) as i32
}

// ---- Ausführen -------------------------------------------------------------------------------------------

/// Ein Durchlauf durch den Plan
struct Run<'a> {
    plan: &'a Plan,
    inputs: &'a [&'a dyn Source],
    shaders: &'a [(Iid, Arc<Shader>)],
    v: Scene,
}
/// Quelle eines Schritts, als Eingang für einen ganzen Effekt
struct Wire<'a> {
    run: &'a Run<'a>,
    from: From,
    depth: usize,
}
impl Source for Wire<'_> {
    unsafe fn bounds(&self, _v: Scene) -> Result<Rect, HResult> {
        self.run.bounds(self.from, self.depth)
    }
    unsafe fn render(&self, want: Rect, _v: Scene) -> Result<Sheet, HResult> {
        self.run.render(self.from, want, self.depth)
    }
}
impl Run<'_> {
    fn node(&self, p: usize) -> Result<&Node, HResult> {
        self.plan.nodes.iter().find(|n| n.node.ptr() == p).ok_or(INVALID_GRAPH)
    }
    fn image(&self, i: u32) -> Result<&dyn Source, HResult> {
        self.inputs.get(i as usize).copied().ok_or(INVALID_GRAPH)
    }
    /// Quellen eines Schritts der Reihe nach
    unsafe fn sources(&self, node: usize, depth: usize) -> Result<Vec<From>, HResult> {
        // Länger als alle Schritte zusammen ist nur ein Weg, der im Kreis führt.
        if depth > self.plan.nodes.len() {
            return Err(INVALID_GRAPH);
        }
        let find = |i: u32| self.plan.wires.iter().find(|w| (w.0, w.1) == (node, i)).map(|w| w.2).ok_or(INVALID_GRAPH);
        (0..count_of(node)).map(find).collect()
    }
    unsafe fn bounds(&self, from: From, depth: usize) -> Result<Rect, HResult> {
        let p = match from {
            From::Input(i) => return self.image(i)?.bounds(self.v),
            From::Node(p) => p,
        };
        let areas = self.sources(p, depth)?.into_iter().map(|s| self.bounds(s, depth + 1)).collect::<Result<Vec<_>, _>>()?;
        let first = areas.first().copied().unwrap_or(NOWHERE);
        if let Some((t, _)) = &self.node(p)?.draw {
            return map_forward(t, &areas);
        }
        Ok(match ours::<Fixed>(p).ok_or(INVALID_GRAPH)? {
            Fixed::Offset(o) => {
                let [x, y] = *o.lock().unwrap();
                moved(first, x, y)
            }
            Fixed::Bounds(b) => cut(*b.lock().unwrap(), EVERYWHERE),
            Fixed::Border(_) if is_empty(first) => NOWHERE,
            Fixed::Border(_) => EVERYWHERE,
            Fixed::Blend(..) => areas.into_iter().fold(NOWHERE, filter::union),
            Fixed::Effect(e) => {
                let wires = self.wires(p, depth)?;
                let list: Vec<&dyn Source> = wires.iter().map(|w| w as &dyn Source).collect();
                ours::<Effect>(e.ptr()).ok_or(INVALID_GRAPH)?.bounds(&list, self.v)?
            }
        })
    }
    unsafe fn render(&self, from: From, want: Rect, depth: usize) -> Result<Sheet, HResult> {
        let p = match from {
            From::Input(i) => return self.image(i)?.render(want, self.v),
            From::Node(p) => p,
        };
        let want = limited(want, self.bounds(from, depth)?);
        let sources = self.sources(p, depth)?;
        let source = |i: usize, want: Rect| self.render(*sources.get(i).ok_or(INVALID_GRAPH)?, want, depth + 1);
        if let Some((t, info)) = &self.node(p)?.draw {
            let need = map_back(t, want, sources.len())?;
            let sheets = need.iter().enumerate().map(|(i, r)| source(i, *r)).collect::<Result<Vec<_>, _>>()?;
            let d = drawing(info.ptr()).clone();
            let shader = d.shader.and_then(|id| self.shaders.iter().find(|s| s.0 == id)).ok_or(INVALID_GRAPH)?;
            return shade(&d, &shader.1, &sheets, want);
        }
        match ours::<Fixed>(p).ok_or(INVALID_GRAPH)? {
            Fixed::Offset(o) => {
                let [x, y] = *o.lock().unwrap();
                let s = source(0, moved(want, -x, -y))?;
                Sheet::each(want, |u, v| s.get(u - x, v - y))
            }
            Fixed::Bounds(_) => Some(source(0, want)?),
            Fixed::Border(m) => {
                let modes = *m.lock().unwrap();
                filter::border(&source(0, EVERYWHERE)?, modes, want)
            }
            Fixed::Blend(_, d) => {
                let d = *d.lock().unwrap();
                let mix = Mix { on: true, color: [d[0], d[1], d[2]], alpha: [d[3], d[4], d[5]], mask: 15 };
                let factor = [d[6], d[7], d[8], d[9]].map(f32::from_bits);
                // Der erste Eingang ist das Ziel, die anderen kommen der Reihe nach darüber.
                let mut below = source(0, want)?;
                for i in 1..sources.len() {
                    let s = source(i, want)?;
                    below = Sheet::each(want, |x, y| raster::mix(&mix, &s.get(x, y), &below.get(x, y), &factor)).ok_or(TOO_LARGE)?;
                }
                Some(below)
            }
            Fixed::Effect(e) => {
                let wires = self.wires(p, depth)?;
                let list: Vec<&dyn Source> = wires.iter().map(|w| w as &dyn Source).collect();
                Some(ours::<Effect>(e.ptr()).ok_or(INVALID_GRAPH)?.render(&list, want, self.v)?)
            }
        }
        .ok_or(TOO_LARGE)
    }
    unsafe fn wires(&self, node: usize, depth: usize) -> Result<Vec<Wire<'_>>, HResult> {
        Ok(self.sources(node, depth)?.into_iter().map(|from| Wire { run: self, from, depth: depth + 1 }).collect())
    }
}
fn moved(r: Rect, x: i32, y: i32) -> Rect {
    if is_empty(r) {
        return NOWHERE;
    }
    cut([r[0].saturating_add(x), r[1].saturating_add(y), r[2].saturating_add(x), r[3].saturating_add(y)], EVERYWHERE)
}
/// ID2D1Transform::MapInputRectsToOutputRect
unsafe fn map_forward(t: &Ref, inputs: &[Rect]) -> Result<Rect, HResult> {
    let (areas, opaque, out) = (Shared::rects(inputs), Shared::new(inputs.len() * 16), Shared::new(32));
    match comrest::method(t.ptr(), 5, &[areas.at(), opaque.at(), inputs.len(), out.at(), out.at() + 16]) as HResult {
        r if r < 0 => Err(r),
        _ => Ok(out.rect(0)),
    }
}
/// ID2D1Transform::MapOutputRectToInputRects
unsafe fn map_back(t: &Ref, want: Rect, n: usize) -> Result<Vec<Rect>, HResult> {
    let (area, out) = (Shared::rects(&[want]), Shared::new(n * 16));
    match comrest::method(t.ptr(), 4, &[area.at(), out.at(), n]) as HResult {
        r if r < 0 => Err(r),
        _ => Ok((0..n).map(|i| out.rect(i)).collect()),
    }
}
/// Pixelshader über ein Stück laufen lassen. Seine Eingänge: SV_POSITION, SCENE_POSITION und je Bild
/// TEXCOORDn mit der Lage im Bild (xy) und der Größe eines Bildpunkts darin (zw)
fn shade(d: &Drawing, shader: &Shader, sheets: &[Sheet], want: Rect) -> Result<Sheet, HResult> {
    // Ein Rand aus Durchsichtigem, denn neben dem Bild liest ein Shader nichts.
    let padded = |s: &Sheet| {
        let r = if is_empty(s.rect) { [0, 0, 1, 1] } else { filter::grow(s.rect, 1, 1) };
        let s = Sheet::each(r, |x, y| s.get(x, y)).and_then(|s| s.surface())?;
        Some((r, s))
    };
    let images = sheets.iter().map(padded).collect::<Option<Vec<_>>>().ok_or(TOO_LARGE)?;
    let views: Vec<_> = images.iter().map(|(_, s)| Some(View { surface: s })).collect();
    // Bit 2 von D2D1_FILTER: beim Vergrößern linear
    let linear = |i: usize| d.filters.iter().find(|f| f.0 as usize == i).is_none_or(|f| f.1 & 4 != 0);
    let samplers: Vec<_> = (0..images.len()).map(|i| Sampler { linear: linear(i), ..Sampler::default() }).collect();
    let constants = [Some(&d.constants[..])];
    let bindings = Bindings { constants: &constants, views: &views, samplers: &samplers };
    let target = shader.outputs.iter().find(|o| o.name == "SV_TARGET" && o.index == 0).ok_or(E_INVALIDARG)?.register;
    let (w, h) = ((want[2] - want[0]) as usize, (want[3] - want[1]) as usize);
    let mut out = vec![[0.0; 4]; w * h];
    let mut state = shader::State::new(shader);
    // Die Spuren sind zwei Zeilen übereinander, daraus rechnet der Shader seine Ableitungen.
    let row = N / 2;
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(row) {
            for i in &shader.inputs {
                let image = images.get(i.index as usize).map(|m| m.0).unwrap_or([0, 0, 1, 1]);
                let size = [(image[2] - image[0]) as f32, (image[3] - image[1]) as f32];
                let Some(register) = state.inputs.get_mut(i.register) else { continue };
                for l in 0..N {
                    let p = [(want[0] + (x + l % row) as i32) as f32 + 0.5, (want[1] + (y + l / row) as i32) as f32 + 0.5];
                    let v = match i.name.as_str() {
                        "TEXCOORD" => {
                            [(p[0] - image[0] as f32) / size[0], (p[1] - image[1] as f32) / size[1], 1.0 / size[0], 1.0 / size[1]]
                        }
                        "SV_POSITION" | "SCENE_POSITION" => [p[0], p[1], 0.0, 1.0],
                        _ => [0.0; 4],
                    };
                    for c in 0..4 {
                        register[c][l] = v[c].to_bits();
                    }
                }
            }
            let kept = state.run(shader, &bindings, u64::MAX);
            let color = &state.outputs[target];
            for l in (0..N).filter(|l| kept >> l & 1 != 0) {
                let (px, py) = (x + l % row, y + l / row);
                if px < w && py < h {
                    out[py * w + px] = std::array::from_fn(|c| f32::from_bits(color[c][l]));
                }
            }
        }
    }
    let mut out = out.into_iter();
    Sheet::each(want, |_, _| out.next().unwrap_or_default()).ok_or(TOO_LARGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<?xml version='1.0'?><Effect><!-- <Input/> --> <Property name='DisplayName' type='string' value='A &amp; B'/>
        <Inputs><Input name='X'/><Input name=\"Y\"/></Inputs>
        <Property name='Mode' type='enum'><Property name='Default' type='enum' value='0'/><Fields><Field index='0'/></Fields></Property>
        <Property name='Progress' type='float'><Property name='Default' type='float' value='0'/></Property></Effect>";
    fn bound(name: &str) -> (String, usize, usize) {
        (name.to_owned(), 1, 2)
    }
    #[test]
    fn registration_reads_the_description() {
        let r = Registration::read([0; 16], XML, &[bound("Progress")], 1).unwrap();
        assert_eq!(r.inputs, [2, 2]);
        assert_eq!(r.meta, [("DisplayName".to_owned(), "A & B".to_owned())]);
        let props: Vec<_> = r.props.iter().map(|p| (&*p.name, p.kind, p.set)).collect();
        assert_eq!(props, [("Mode", kind::ENUM, 0), ("Progress", kind::FLOAT, 1)]);
    }
    #[test]
    fn broken_descriptions_are_refused() {
        assert!(Registration::read([0; 16], XML, &[bound("Fehlt")], 1).is_none());
        for bad in ["", "<Effect>", "<Effect", "<Effect a=></Effect>", "<Other/>", "<Effect><Property name='a' type='quatsch'/></Effect>"] {
            assert!(Registration::read([0; 16], bad, &[], 1).is_none(), "{bad}");
        }
        let many = "<Effect><Inputs minimum='1' maximum='8'/></Effect>";
        assert_eq!(Registration::read([0; 16], many, &[], 1).unwrap().inputs, [1, 8]);
    }
}
