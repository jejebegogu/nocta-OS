//! SVG-Bilder: ID2D1SvgDocument, ID2D1SvgElement und ID2D1SvgPaint.
//!
//! Quellen: Microsoft-Dokumentation „SVG Support“ (Direct2D), „ID2D1SvgDocument“, „ID2D1SvgElement“,
//! „ID2D1SvgPaint“, „D2D1_SVG_ATTRIBUTE_POD_TYPE“; Reihenfolge der Methoden, Kennungen und Zahlenwerte aus den
//! Windows-Metadaten von Microsoft.
//!
//! Strichmuster, Punktlisten und Pfaddaten gibt es nur als Text, nicht als eigene Objekte (KI-PE-077).

mod model;

use super::super::com::*;
use super::resources::IRESOURCE;
use super::{get_factory, point};
use crate::win::{comrest, heap, xmllite};
pub use model::render;
use model::{Content, Model};
use std::fmt::Write;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};

const IDOCUMENT: Iid = guid(0x86b8_8e4d, 0xafa4, 0x4d7b, 0x88e4_68a5_1c4a_0aec);
const IELEMENT: Iid = guid(0xac7b_67a6, 0x183e, 0x49c1, 0xa823_0ebe_40b0_db29);
const IATTRIBUTE: Iid = guid(0xc9cd_b0dd, 0xf8c9, 0x4e70, 0xb7c2_301c_8029_2c5e);
const IPAINT: Iid = guid(0xd59b_ab0a, 0x68a2, 0x455b, 0xa5dc_9eb2_854e_2490);
const E_NOT_SUFFICIENT_BUFFER: HResult = 0x8007_007A_u32 as i32;

type Tree = Arc<Mutex<Model>>;

// ---- Dokument ------------------------------------------------------------------------------------------

pub struct Document {
    factory: Ref,
    tree: Tree,
}
impl Class for Document {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&DOCUMENT] }
    }
}
interface!(DOCUMENT, [IDOCUMENT, IRESOURCE], {
    document_factory => b"ww", set_viewport => b"wq", get_viewport => b"ww", set_root => b"ww", get_root => b"ww",
    find_element => b"www", serialize => b"www", deserialize => b"www", create_paint => b"wwwww",
    create_dashes => b"wwww", create_points => b"wwww", create_path_data => b"wwwwww",
});
impl Document {
    /// `stream` 0: leeres Dokument
    pub unsafe fn new(factory: Ref, stream: usize, viewport: u64) -> Result<Document, HResult> {
        let (w, h) = point(viewport);
        let model = if stream == 0 { Model::new([w, h]) } else { Model::parse(&xmllite::drain(stream)?, [w, h]).ok_or(E_INVALIDARG)? };
        Ok(Document { factory, tree: Arc::new(Mutex::new(model)) })
    }
    pub fn picture(&self) -> Option<Arc<resvg::usvg::Tree>> {
        self.tree.lock().unwrap().picture()
    }
}
unsafe fn model<'a>(this: usize) -> MutexGuard<'a, Model> {
    data::<Document>(this).tree.lock().unwrap()
}
unsafe extern "win64" fn document_factory(this: usize, out: *mut u8) {
    get_factory(&data::<Document>(this).factory, out);
}
unsafe extern "win64" fn set_viewport(this: usize, size: u64) -> HResult {
    let (w, h) = point(size);
    if !(w >= 0.0 && h >= 0.0) {
        return E_INVALIDARG;
    }
    let mut m = model(this);
    m.viewport = [w, h];
    m.touch();
    S_OK
}
unsafe extern "win64" fn get_viewport(this: usize, out: *mut [f32; 2]) {
    out.write_unaligned(model(this).viewport);
}
unsafe extern "win64" fn set_root(this: usize, element: usize) -> HResult {
    let mut m = model(this);
    let new = match element {
        0 => None,
        e => match ours::<Element>(e).filter(|e| Arc::ptr_eq(&e.tree, &data::<Document>(this).tree)) {
            Some(e) => Some(e.node),
            None => return E_INVALIDARG,
        },
    };
    if let Some(n) = new {
        if !matches!(&m.node(n).content, Content::Element { tag, .. } if tag == "svg") || m.node(n).parent.is_some() {
            return E_INVALIDARG;
        }
    }
    m.root = new;
    m.touch();
    S_OK
}
unsafe extern "win64" fn get_root(this: usize, out: *mut u8) {
    let root = model(this).root;
    put_element(Ref::new(this), root, out);
}
unsafe extern "win64" fn find_element(this: usize, id: *const u16, out: *mut u8) -> HResult {
    if id.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let found = model(this).find(&wide(id));
    match found {
        Some(n) => put_element(Ref::new(this), Some(n), out),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn serialize(this: usize, stream: usize, element: usize) -> HResult {
    let text = {
        let m = model(this);
        let top = match element {
            0 => m.root,
            e => ours::<Element>(e).filter(|e| Arc::ptr_eq(&e.tree, &data::<Document>(this).tree)).map(|e| e.node),
        };
        match top {
            Some(t) => m.to_xml(t),
            None => return E_INVALIDARG,
        }
    };
    if stream == 0 {
        return E_INVALIDARG;
    }
    // Austausch im Heap, den auch 32-Bit-Programme erreichen: Länge, dann der Text
    let p = heap::calloc(1, 8 + text.len()) as *mut u8;
    if p.is_null() {
        return 0x8007_000E_u32 as i32; // E_OUTOFMEMORY
    }
    std::ptr::copy_nonoverlapping(text.as_ptr(), p.add(8), text.len());
    let r = comrest::method(stream, 4, &[p as usize + 8, text.len(), p as usize]) as i32;
    heap::free(p);
    r.min(0)
}
unsafe extern "win64" fn deserialize(this: usize, stream: usize, out: *mut u8) -> HResult {
    if stream == 0 {
        return fail(out, E_INVALIDARG);
    }
    let bytes = match xmllite::drain(stream) {
        Ok(b) => b,
        Err(e) => return fail(out, e),
    };
    let top = model(this).add(&bytes);
    match top {
        Some(n) => put_element(Ref::new(this), Some(n), out),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn create_paint(this: usize, kind: i32, color: *const [f32; 4], id: *const u16, out: *mut u8) -> HResult {
    if !(0..=6).contains(&kind) {
        return fail(out, E_INVALIDARG);
    }
    let value = PaintValue {
        kind,
        color: if color.is_null() { [0.0, 0.0, 0.0, 1.0] } else { color.read_unaligned() },
        id: if id.is_null() { String::new() } else { wide(id) },
    };
    give(out, SvgPaint { document: Ref::new(this), value: Mutex::new(value), place: Mutex::new(None) })
}
unsafe extern "win64" fn create_dashes(_: usize, _dashes: usize, _n: u32, out: *mut u8) -> HResult {
    gap("Strichmuster als Objekt (CreateStrokeDashArray)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn create_points(_: usize, _points: usize, _n: u32, out: *mut u8) -> HResult {
    gap("Punktlisten als Objekt (CreatePointCollection)");
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn create_path_data(_: usize, _data: usize, _n: u32, _commands: usize, _m: u32, out: *mut u8) -> HResult {
    gap("Pfaddaten als Objekt (CreatePathData)");
    fail(out, E_NOTIMPL)
}

// ---- Texte des Programms -------------------------------------------------------------------------------

unsafe fn wide(p: *const u16) -> String {
    let n = (0..).take_while(|i| p.add(*i).read_unaligned() != 0).count();
    String::from_utf16_lossy(&(0..n).map(|i| p.add(i).read_unaligned()).collect::<Vec<_>>())
}
fn length(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}
/// Text samt Ende in einen Puffer für `room` Zeichen
unsafe fn put_text(s: &str, out: *mut u16, room: u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if room <= length(s) {
        return E_NOT_SUFFICIENT_BUFFER;
    }
    s.encode_utf16().chain([0]).enumerate().for_each(|(i, c)| out.add(i).write_unaligned(c));
    S_OK
}

// ---- Elemente ------------------------------------------------------------------------------------------

/// Verweis auf einen Knoten; das Dokument lebt mindestens so lange wie seine Elemente.
struct Element {
    document: Ref,
    tree: Tree,
    node: usize,
}
impl Class for Element {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&ELEMENT] }
    }
}
interface!(ELEMENT, [IELEMENT, IRESOURCE], {
    element_factory => b"ww", get_document => b"ww", get_tag => b"www", tag_length => b"w", is_text => b"w",
    get_parent => b"ww", has_children => b"w", first_child => b"ww", last_child => b"ww",
    sibling::<false> => b"www", sibling::<true> => b"www", insert_before => b"www", append_child => b"ww",
    replace_child => b"www", remove_child => b"ww", create_child => b"www", is_specified => b"www",
    attribute_count => b"w", attribute_name => b"wwwww", attribute_name_length => b"wwww",
    remove_attribute => b"ww", set_text => b"www", get_text => b"www", text_length => b"w",
    set_object => b"www", set_pod => b"wwwww", set_string => b"wwww",
    get_object => b"wwww", get_pod => b"wwwww", get_string => b"wwwww", string_length => b"wwww",
});
unsafe fn put_element(document: Ref, node: Option<usize>, out: *mut u8) -> HResult {
    let Some(node) = node else { return fail(out, S_OK) };
    let tree = data::<Document>(document.ptr()).tree.clone();
    give(out, Element { document, tree, node })
}
unsafe fn element<'a>(this: usize) -> (&'a Element, MutexGuard<'a, Model>) {
    let e = data::<Element>(this);
    (e, e.tree.lock().unwrap())
}
/// Knoten eines anderen Elements aus demselben Dokument
unsafe fn relative(e: &Element, other: usize) -> Option<usize> {
    ours::<Element>(other).filter(|o| Arc::ptr_eq(&o.tree, &e.tree)).map(|o| o.node)
}
unsafe extern "win64" fn element_factory(this: usize, out: *mut u8) {
    document_factory(data::<Element>(this).document.ptr(), out);
}
unsafe extern "win64" fn get_document(this: usize, out: *mut u8) {
    data::<Element>(this).document.put(out);
}
unsafe fn tag(this: usize) -> String {
    let (e, m) = element(this);
    match &m.node(e.node).content {
        Content::Element { tag, .. } => tag.clone(),
        Content::Text(_) => String::new(),
    }
}
unsafe extern "win64" fn get_tag(this: usize, out: *mut u16, n: u32) -> HResult {
    put_text(&tag(this), out, n)
}
unsafe extern "win64" fn tag_length(this: usize) -> u32 {
    length(&tag(this))
}
unsafe extern "win64" fn is_text(this: usize) -> i32 {
    let (e, m) = element(this);
    m.is_text(e.node) as i32
}
unsafe fn put_near(this: usize, out: *mut u8, f: impl FnOnce(&Model, usize) -> Option<usize>) {
    let (e, m) = element(this);
    let node = f(&m, e.node);
    drop(m);
    put_element(e.document.clone(), node, out);
}
unsafe extern "win64" fn get_parent(this: usize, out: *mut u8) {
    put_near(this, out, |m, n| m.node(n).parent);
}
unsafe extern "win64" fn has_children(this: usize) -> i32 {
    let (e, m) = element(this);
    !m.children(e.node).is_empty() as i32
}
unsafe extern "win64" fn first_child(this: usize, out: *mut u8) {
    put_near(this, out, |m, n| m.children(n).first().copied());
}
unsafe extern "win64" fn last_child(this: usize, out: *mut u8) {
    put_near(this, out, |m, n| m.children(n).last().copied());
}
unsafe extern "win64" fn sibling<const NEXT: bool>(this: usize, child: usize, out: *mut u8) -> HResult {
    let (e, m) = element(this);
    let Some(at) = relative(e, child).and_then(|c| m.position(e.node, c)) else { return fail(out, E_INVALIDARG) };
    let to = if NEXT { Some(at + 1) } else { at.checked_sub(1) };
    let node = to.and_then(|i| m.children(e.node).get(i)).copied();
    drop(m);
    put_element(e.document.clone(), node, out)
}
unsafe extern "win64" fn insert_before(this: usize, new: usize, before: usize) -> HResult {
    let (e, mut m) = element(this);
    let (Some(new), old) = (relative(e, new), relative(e, before)) else { return E_INVALIDARG };
    if before != 0 && old.is_none() || !m.insert(e.node, new, old) {
        return E_INVALIDARG;
    }
    S_OK
}
unsafe extern "win64" fn append_child(this: usize, new: usize) -> HResult {
    insert_before(this, new, 0)
}
unsafe extern "win64" fn replace_child(this: usize, new: usize, old: usize) -> HResult {
    if old == 0 {
        return E_INVALIDARG;
    }
    let r = insert_before(this, new, old);
    if r < 0 {
        return r;
    }
    remove_child(this, old)
}
unsafe extern "win64" fn remove_child(this: usize, old: usize) -> HResult {
    let (e, mut m) = element(this);
    match relative(e, old).filter(|c| m.position(e.node, *c).is_some()) {
        Some(c) => m.detach(c),
        None => return E_INVALIDARG,
    }
    S_OK
}
unsafe extern "win64" fn create_child(this: usize, name: *const u16, out: *mut u8) -> HResult {
    let name = if name.is_null() { String::new() } else { wide(name) };
    if !is_name(&name) {
        return fail(out, E_INVALIDARG);
    }
    let (e, mut m) = element(this);
    let new = m.element(&name);
    if !m.insert(e.node, new, None) {
        return fail(out, E_INVALIDARG);
    }
    drop(m);
    put_element(e.document.clone(), Some(new), out)
}
/// Taugt der Text als Name in XML? Sonst ließe sich das Dokument nicht mehr ausgeben.
fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_alphabetic() || c == '_') && s.chars().all(|c| c.is_alphanumeric() || "_-.:".contains(c))
}

// ---- Eigenschaften -------------------------------------------------------------------------------------

/// Eigenschaften, die Kinder von ihren Eltern übernehmen (SVG 1.1, „Property Index“)
const INHERITED: [&str; 15] = [
    "clip-rule",
    "color",
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "visibility",
    "shape-rendering",
];
unsafe extern "win64" fn is_specified(this: usize, name: *const u16, inherited: *mut i32) -> i32 {
    let name = if name.is_null() { return 0 } else { wide(name) };
    let (e, m) = element(this);
    let own = m.attribute(e.node, &name).is_some();
    let above = !own
        && INHERITED.contains(&&name[..])
        && std::iter::successors(m.node(e.node).parent, |n| m.node(*n).parent).any(|n| m.attribute(n, &name).is_some());
    if !inherited.is_null() {
        inherited.write_unaligned(above as i32);
    }
    (own || above) as i32
}
unsafe extern "win64" fn attribute_count(this: usize) -> u32 {
    let (e, m) = element(this);
    m.attributes(e.node).len() as u32
}
unsafe extern "win64" fn attribute_name(this: usize, i: u32, out: *mut u16, n: u32, inherited: *mut i32) -> HResult {
    let (e, m) = element(this);
    let Some((name, _)) = m.attributes(e.node).get(i as usize) else { return E_INVALIDARG };
    if !inherited.is_null() {
        inherited.write_unaligned(0);
    }
    put_text(name, out, n)
}
unsafe extern "win64" fn attribute_name_length(this: usize, i: u32, out: *mut u32, inherited: *mut i32) -> HResult {
    let (e, m) = element(this);
    let Some((name, _)) = m.attributes(e.node).get(i as usize) else { return E_INVALIDARG };
    if out.is_null() {
        return E_INVALIDARG;
    }
    if !inherited.is_null() {
        inherited.write_unaligned(0);
    }
    out.write_unaligned(length(name));
    S_OK
}
unsafe extern "win64" fn remove_attribute(this: usize, name: *const u16) -> HResult {
    if name.is_null() {
        return E_INVALIDARG;
    }
    let (e, mut m) = element(this);
    if m.set_attribute(e.node, &wide(name), None) {
        S_OK
    } else {
        E_INVALIDARG
    }
}
unsafe extern "win64" fn set_text(this: usize, s: *const u16, n: u32) -> HResult {
    if s.is_null() && n != 0 {
        return E_INVALIDARG;
    }
    let units: Vec<u16> = (0..n as usize).map(|i| s.add(i).read_unaligned()).collect();
    let (e, mut m) = element(this);
    if m.set_text(e.node, String::from_utf16_lossy(&units)) {
        S_OK
    } else {
        E_INVALIDARG
    }
}
unsafe fn text_of(this: usize) -> String {
    let (e, m) = element(this);
    match &m.node(e.node).content {
        Content::Text(t) => t.clone(),
        Content::Element { .. } => String::new(),
    }
}
unsafe extern "win64" fn get_text(this: usize, out: *mut u16, n: u32) -> HResult {
    put_text(&text_of(this), out, n)
}
unsafe extern "win64" fn text_length(this: usize) -> u32 {
    length(&text_of(this))
}
unsafe fn set_value(this: usize, name: *const u16, value: Option<String>) -> HResult {
    let (Some(value), false) = (value, name.is_null()) else { return E_INVALIDARG };
    let name = wide(name);
    let (e, mut m) = element(this);
    if is_name(&name) && m.set_attribute(e.node, &name, Some(value)) {
        S_OK
    } else {
        E_INVALIDARG
    }
}
unsafe extern "win64" fn set_object(this: usize, name: *const u16, object: usize) -> HResult {
    let Some(p) = ours::<SvgPaint>(object) else { return E_INVALIDARG };
    let e = data::<Element>(this);
    let r = set_value(this, name, Some(p.value.lock().unwrap().text()));
    if r >= 0 {
        *p.place.lock().unwrap() = Some((e.tree.clone(), e.node, wide(name)));
    }
    r
}
unsafe extern "win64" fn set_pod(this: usize, name: *const u16, kind: i32, value: *const u8, size: u32) -> HResult {
    set_value(this, name, pod_text(kind, value, size as usize))
}
/// D2D1_SVG_ATTRIBUTE_STRING_TYPE: SVG 0 (wie in der Datei), ID 1 (Name eines Elements)
unsafe extern "win64" fn set_string(this: usize, name: *const u16, kind: i32, value: *const u16) -> HResult {
    let value = (!value.is_null()).then(|| wide(value));
    set_value(this, name, value.map(|v| if kind == 1 && refers(name) { format!("#{v}") } else { v }))
}
/// Verweise stehen in der Datei mit `#`, für Direct2D ohne.
unsafe fn refers(name: *const u16) -> bool {
    !name.is_null() && matches!(&wide(name)[..], "href" | "xlink:href")
}
unsafe fn value_of(this: usize, name: *const u16) -> Option<String> {
    if name.is_null() {
        return None;
    }
    let (e, m) = element(this);
    m.attribute(e.node, &wide(name)).map(String::from)
}
unsafe extern "win64" fn get_object(this: usize, name: *const u16, iid: *const Iid, out: *mut u8) -> HResult {
    if iid.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let Some(value) = value_of(this, name).and_then(|v| PaintValue::parse(&v)) else { return fail(out, E_INVALIDARG) };
    let e = data::<Element>(this);
    let place = Mutex::new(Some((e.tree.clone(), e.node, wide(name))));
    give_as(iid, out, SvgPaint { document: e.document.clone(), value: Mutex::new(value), place })
}
unsafe extern "win64" fn get_pod(this: usize, name: *const u16, kind: i32, out: *mut u8, size: u32) -> HResult {
    let Some(bytes) = value_of(this, name).and_then(|v| pod_bytes(kind, &v)) else { return E_INVALIDARG };
    if out.is_null() || bytes.len() != size as usize {
        return E_INVALIDARG;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
    S_OK
}
unsafe fn string_of(this: usize, name: *const u16, kind: i32) -> Option<String> {
    let v = value_of(this, name)?;
    Some(if kind == 1 { v.trim_start_matches('#').into() } else { v })
}
unsafe extern "win64" fn get_string(this: usize, name: *const u16, kind: i32, out: *mut u16, n: u32) -> HResult {
    string_of(this, name, kind).map_or(E_INVALIDARG, |s| put_text(&s, out, n))
}
unsafe extern "win64" fn string_length(this: usize, name: *const u16, kind: i32, out: *mut u32) -> HResult {
    let (Some(s), false) = (string_of(this, name, kind), out.is_null()) else { return E_INVALIDARG };
    out.write_unaligned(length(&s));
    S_OK
}

/// Wörter der Aufzählungen, die Stelle ist der Zahlenwert; ein leeres Wort gibt es in SVG nicht.
fn words(kind: i32) -> &'static [&'static str] {
    match kind {
        2 => &["evenodd", "nonzero"],                  // D2D1_FILL_MODE
        3 => &["inline", "none"],                      // D2D1_SVG_DISPLAY
        4 => &["visible", "hidden"],                   // D2D1_SVG_OVERFLOW
        5 => &["butt", "square", "round"],             // D2D1_SVG_LINE_CAP
        6 => &["", "bevel", "round", "miter"],         // D2D1_SVG_LINE_JOIN
        7 => &["visible", "hidden"],                   // D2D1_SVG_VISIBILITY
        9 => &["userSpaceOnUse", "objectBoundingBox"], // D2D1_SVG_UNIT_TYPE
        10 => &["pad", "repeat", "reflect"],           // D2D1_EXTEND_MODE
        _ => &[],
    }
}
/// D2D1_SVG_ASPECT_ALIGN
const ALIGN: [&str; 10] =
    ["none", "xMinYMin", "xMidYMin", "xMaxYMin", "xMinYMid", "xMidYMid", "xMaxYMid", "xMinYMax", "xMidYMax", "xMaxYMax"];

/// Wert des Programms als Text der Datei; `None` bei falscher Größe oder Art
unsafe fn pod_text(kind: i32, p: *const u8, size: usize) -> Option<String> {
    let count = match kind {
        0 | 2..=7 | 9 | 10 => 1,
        1 | 12 => 4,
        8 => 6,
        11 => 3,
        13 => 2,
        _ => return None,
    };
    if p.is_null() || size != count * 4 {
        return None;
    }
    let raw: Vec<u32> = (0..count).map(|i| (p as *const u32).add(i).read_unaligned()).collect();
    let real: Vec<f32> = raw.iter().map(|v| f32::from_bits(*v)).collect();
    let list = || real.iter().map(f32::to_string).collect::<Vec<_>>().join(" ");
    Some(match kind {
        0 => list(),
        1 => color_text([real[0], real[1], real[2], real[3]]),
        8 => format!("matrix({})", list()),
        11 => {
            let front = if raw[0] != 0 { "defer " } else { "" };
            let cut = *["meet", "slice"].get(raw[2] as usize)?;
            format!("{front}{} {cut}", ALIGN.get(raw[1] as usize)?)
        }
        12 => list(),
        13 if raw[1] == 1 => format!("{}%", real[0]),
        13 if raw[1] == 0 => real[0].to_string(),
        13 => return None,
        _ => words(kind).get(raw[0] as usize).filter(|w| !w.is_empty())?.to_string(),
    })
}
/// Text der Datei als Wert für das Programm
fn pod_bytes(kind: i32, text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    let reals = |v: &[f32]| Some(v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
    match kind {
        0 => reals(&[svgtypes::Number::from_str(text).ok()?.0 as f32]),
        1 => reals(&color_of(text)?),
        8 => {
            let t = svgtypes::Transform::from_str(text).ok()?;
            reals(&[t.a, t.b, t.c, t.d, t.e, t.f].map(|v| v as f32))
        }
        11 => {
            let mut parts = text.split_whitespace().peekable();
            let defer = parts.next_if_eq(&"defer").is_some() as u32;
            let align = parts.next().and_then(|a| ALIGN.iter().position(|w| *w == a))? as u32;
            let slice = (parts.next() == Some("slice")) as u32;
            Some([defer, align, slice].iter().flat_map(|v| v.to_le_bytes()).collect())
        }
        12 => {
            let b = svgtypes::ViewBox::from_str(text).ok()?;
            reals(&[b.x, b.y, b.w, b.h].map(|v| v as f32))
        }
        13 => {
            let l = svgtypes::Length::from_str(text).ok()?;
            let unit = (l.unit == svgtypes::LengthUnit::Percent) as u32;
            Some([(l.number as f32).to_bits(), unit].iter().flat_map(|v| v.to_le_bytes()).collect())
        }
        _ => Some((words(kind).iter().position(|w| *w == text)? as u32).to_le_bytes().to_vec()),
    }
}

// ---- Farben --------------------------------------------------------------------------------------------

fn color_text(c: [f32; 4]) -> String {
    let [r, g, b, a] = c.map(|v| v.clamp(0.0, 1.0));
    let mut s = String::from("#");
    for v in [r, g, b, a].iter().take(if a < 1.0 { 4 } else { 3 }) {
        let _ = write!(s, "{:02x}", (v * 255.0).round() as u8);
    }
    s
}
fn color_of(s: &str) -> Option<[f32; 4]> {
    let c = svgtypes::Color::from_str(s).ok()?;
    Some([c.red, c.green, c.blue, c.alpha].map(|v| v as f32 / 255.0))
}
/// Inhalt von ID2D1SvgPaint; D2D1_SVG_PAINT_TYPE: NONE 0, COLOR 1, CURRENT_COLOR 2, URI 3, URI_NONE 4,
/// URI_COLOR 5, URI_CURRENT_COLOR 6
#[derive(Clone, PartialEq, Debug)]
struct PaintValue {
    kind: i32,
    color: [f32; 4],
    id: String,
}
impl PaintValue {
    fn text(&self) -> String {
        let plain = |k| match k {
            0 => "none".to_string(),
            1 => color_text(self.color),
            _ => "currentColor".to_string(),
        };
        match self.kind {
            k @ 0..=2 => plain(k),
            3 => format!("url(#{})", self.id),
            k => format!("url(#{}) {}", self.id, plain(k - 4)),
        }
    }
    fn parse(s: &str) -> Option<PaintValue> {
        let s = s.trim();
        let plain = |s: &str| match s {
            "none" => Some((0, [0.0, 0.0, 0.0, 1.0])),
            "currentColor" => Some((2, [0.0, 0.0, 0.0, 1.0])),
            s => color_of(s).map(|c| (1, c)),
        };
        let Some(rest) = s.strip_prefix("url(") else {
            return plain(s).map(|(kind, color)| PaintValue { kind, color, id: String::new() });
        };
        let (id, rest) = rest.split_once(')')?;
        let id = id.trim_matches(['"', '\'', ' ']).trim_start_matches('#').to_string();
        let (kind, color) = match rest.trim() {
            "" => (3, [0.0, 0.0, 0.0, 1.0]),
            r => plain(r).map(|(k, c)| (k + 4, c))?,
        };
        Some(PaintValue { kind, color, id })
    }
}
struct SvgPaint {
    document: Ref,
    value: Mutex<PaintValue>,
    /// Eigenschaft, an der die Farbe hängt; Änderungen wirken dort sofort.
    place: Mutex<Option<(Tree, usize, String)>>,
}
impl Class for SvgPaint {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&PAINT] }
    }
}
interface!(PAINT, [IPAINT, IATTRIBUTE, IRESOURCE], {
    paint_factory => b"ww", paint_element => b"ww", paint_clone => b"ww", set_paint_type => b"ww", get_paint_type => b"w",
    set_color => b"ww", get_color => b"ww", set_id => b"ww", get_id => b"www", id_length => b"w",
});
unsafe extern "win64" fn paint_factory(this: usize, out: *mut u8) {
    document_factory(data::<SvgPaint>(this).document.ptr(), out);
}
unsafe extern "win64" fn paint_element(this: usize, out: *mut u8) {
    let p = data::<SvgPaint>(this);
    let node = p.place.lock().unwrap().as_ref().map(|l| l.1);
    put_element(p.document.clone(), node, out);
}
unsafe extern "win64" fn paint_clone(this: usize, out: *mut u8) -> HResult {
    let p = data::<SvgPaint>(this);
    let value = Mutex::new(p.value.lock().unwrap().clone());
    give(out, SvgPaint { document: p.document.clone(), value, place: Mutex::new(None) })
}
unsafe fn change(this: usize, f: impl FnOnce(&mut PaintValue)) -> HResult {
    let p = data::<SvgPaint>(this);
    let text = {
        let mut v = p.value.lock().unwrap();
        f(&mut v);
        v.text()
    };
    if let Some((tree, node, name)) = &*p.place.lock().unwrap() {
        tree.lock().unwrap().set_attribute(*node, name, Some(text));
    }
    S_OK
}
unsafe extern "win64" fn set_paint_type(this: usize, kind: i32) -> HResult {
    if !(0..=6).contains(&kind) {
        return E_INVALIDARG;
    }
    change(this, |v| v.kind = kind)
}
unsafe extern "win64" fn get_paint_type(this: usize) -> i32 {
    data::<SvgPaint>(this).value.lock().unwrap().kind
}
unsafe extern "win64" fn set_color(this: usize, c: *const [f32; 4]) -> HResult {
    if c.is_null() {
        return E_INVALIDARG;
    }
    let c = c.read_unaligned();
    change(this, |v| v.color = c)
}
unsafe extern "win64" fn get_color(this: usize, out: *mut [f32; 4]) {
    out.write_unaligned(data::<SvgPaint>(this).value.lock().unwrap().color);
}
unsafe extern "win64" fn set_id(this: usize, id: *const u16) -> HResult {
    if id.is_null() {
        return E_INVALIDARG;
    }
    let id = wide(id);
    change(this, |v| v.id = id)
}
unsafe extern "win64" fn get_id(this: usize, out: *mut u16, n: u32) -> HResult {
    put_text(&data::<SvgPaint>(this).value.lock().unwrap().id, out, n)
}
unsafe extern "win64" fn id_length(this: usize) -> u32 {
    length(&data::<SvgPaint>(this).value.lock().unwrap().id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn values() {
        for (kind, text) in [
            (0, "1.5"),
            (1, "#ff8000"),
            (1, "#ff800080"),
            (2, "evenodd"),
            (6, "miter"),
            (8, "matrix(1 0 0 1 2 3)"),
            (11, "defer xMidYMax slice"),
            (12, "0 0 24 24"),
            (13, "50%"),
        ] {
            let b = pod_bytes(kind, text).unwrap();
            // SAFETY: eigener Puffer mit seiner Länge
            assert_eq!(unsafe { pod_text(kind, b.as_ptr(), b.len()) }.as_deref(), Some(text));
        }
        assert_eq!((pod_bytes(2, "rund"), pod_bytes(99, "1")), (None, None));
        for text in ["none", "#102030", "currentColor", "url(#a)", "url(#a) none", "url(#a) #102030", "url(#a) currentColor"] {
            assert_eq!(PaintValue::parse(text).unwrap().text(), text);
        }
        assert_eq!(PaintValue::parse("red").unwrap().text(), "#ff0000");
    }
}
