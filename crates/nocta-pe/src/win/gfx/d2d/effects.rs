//! Bildeffekte (ID2D1Effect): eingebaute Effekte, ihre Eigenschaften und das Ausrechnen einer Kette.
//!
//! Ein Effekt rechnet erst, wenn er gezeichnet wird, und nur für das sichtbare Stück; gemerkt wird
//! nichts. Eigene Effekte von Programmen stehen in [`super::author`]. Quellen: Microsoft-Dokumentation
//! „Built-in Effects“, „ID2D1Properties“, „ID2D1Effect“, d2d1effects.h (Kennungen und Nummern).
//! Grenzen (KI-PE-077): nur die Effekte aus [`BUILTIN`], keine Untereigenschaften (GetSubProperties).

use super::super::com::*;
use super::author::{Custom, Registration};
use super::filter::{self, Sheet, Warp, EVERYWHERE, NOWHERE};
use super::paint::{cut, is_empty, Rect};
use super::resources::{Bitmap, IGNORE, IIMAGE, IRESOURCE};
use super::{Factory, UNSUPPORTED_FORMAT};
use crate::wow;
use std::sync::{Arc, Mutex};

const IPROPERTIES: Iid = guid(0x4834_73d7, 0xcd46, 0x4f9d, 0x9d3a_3112_aa80_159d);
const IEFFECT: Iid = guid(0x2821_1a43, 0x7d89, 0x476f, 0x8181_2d61_59b2_20ad);

pub const NOT_REGISTERED: HResult = 0x8899_0028_u32 as i32;
pub const INVALID_PROPERTY: HResult = 0x8899_0029_u32 as i32;
pub const INVALID_GRAPH: HResult = 0x8899_001E_u32 as i32;
const CYCLIC_GRAPH: HResult = 0x8899_0020_u32 as i32;
pub const TOO_LARGE: HResult = 0x8899_001D_u32 as i32;
const BUFFER_TOO_SMALL: HResult = 0x8007_007A_u32 as i32;

// ---- Eingebaute Effekte ----------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum What {
    Affine,
    Space,
    Scale,
    Atlas,
    Crop,
    Border,
    Tile,
    Flood,
    ColorMatrix,
    Composite,
    Blur,
    Shadow,
}
/// D2D1_PROPERTY_TYPE
pub mod kind {
    pub const STRING: u32 = 1;
    pub const BOOL: u32 = 2;
    pub const UINT32: u32 = 3;
    pub const FLOAT: u32 = 5;
    pub const VECTOR2: u32 = 6;
    pub const VECTOR4: u32 = 8;
    pub const ENUM: u32 = 11;
    pub const CLSID: u32 = 13;
    pub const MATRIX_3X2: u32 = 14;
    pub const MATRIX_4X4: u32 = 16;
    pub const MATRIX_5X4: u32 = 17;
}
struct Builtin {
    id: Iid,
    name: &'static str,
    what: What,
    /// Zahl der Eingänge: mindestens, höchstens, zu Beginn
    inputs: [u32; 3],
    /// Name, Art, Vorgabe
    props: &'static [(&'static str, u32, &'static [f32])],
}
const fn builtin(
    id: Iid,
    name: &'static str,
    what: What,
    inputs: [u32; 3],
    props: &'static [(&'static str, u32, &'static [f32])],
) -> Builtin {
    Builtin { id, name, what, inputs, props }
}
/// Kleine ganze Zahlen (BOOL, Aufzählungen) stehen in der Vorgabe als ihre Bits.
const N0: &[f32] = &[f32::from_bits(0)];
const N1: &[f32] = &[f32::from_bits(1)];
const WHOLE: &[f32] = &[-f32::MAX, -f32::MAX, f32::MAX, f32::MAX];
const LINEAR: (&str, u32, &[f32]) = ("InterpolationMode", kind::ENUM, N1);
const SOFT: (&str, u32, &[f32]) = ("BorderMode", kind::ENUM, N0);
const ONE: [u32; 3] = [1, 1, 1];
static BUILTIN: [Builtin; 12] = [
    builtin(
        guid(0x6aa9_7485, 0x6354, 0x4cfc, 0x908c_e4a7_4f62_c96c),
        "2D Affine Transform",
        What::Affine,
        ONE,
        &[LINEAR, SOFT, ("TransformMatrix", kind::MATRIX_3X2, &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), ("Sharpness", kind::FLOAT, &[0.0])],
    ),
    builtin(
        guid(0xe846_7b04, 0xec61, 0x4b8a, 0xb5de_d4d7_3deb_ea5a),
        "3D Transform",
        What::Space,
        ONE,
        &[
            LINEAR,
            SOFT,
            ("TransformMatrix", kind::MATRIX_4X4, &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
        ],
    ),
    builtin(
        guid(0x9daf_9369, 0x3846, 0x4d0e, 0xa44e_0c60_7934_a5d7),
        "Scale",
        What::Scale,
        ONE,
        &[
            ("Scale", kind::VECTOR2, &[1.0, 1.0]),
            ("CenterPoint", kind::VECTOR2, &[0.0, 0.0]),
            LINEAR,
            SOFT,
            ("Sharpness", kind::FLOAT, &[0.0]),
        ],
    ),
    builtin(
        guid(0x913e_2be4, 0xfdcf, 0x4fe2, 0xa5f0_2454_f14f_f408),
        "Atlas",
        What::Atlas,
        ONE,
        &[("InputRect", kind::VECTOR4, WHOLE), ("InputPaddingRect", kind::VECTOR4, WHOLE)],
    ),
    builtin(guid(0xe23f_7110, 0x0e9a, 0x4324, 0xaf47_6a2c_0c46_f35b), "Crop", What::Crop, ONE, &[("Rect", kind::VECTOR4, WHOLE), SOFT]),
    builtin(
        guid(0x2a2d_49c0, 0x4acf, 0x43c7, 0x8c6a_7c4a_2787_4d27),
        "Border",
        What::Border,
        ONE,
        &[("EdgeModeX", kind::ENUM, N0), ("EdgeModeY", kind::ENUM, N0)],
    ),
    builtin(
        guid(0xb078_4138, 0x3b76, 0x4bc5, 0xb13b_0fa2_ad02_659f),
        "Tile",
        What::Tile,
        ONE,
        &[("Rect", kind::VECTOR4, &[0.0, 0.0, 100.0, 100.0])],
    ),
    builtin(
        guid(0x61c2_3c20, 0xae69, 0x4d8e, 0x94cf_5007_8df6_38f2),
        "Flood",
        What::Flood,
        [0, 0, 0],
        &[("Color", kind::VECTOR4, &[0.0, 0.0, 0.0, 1.0])],
    ),
    builtin(
        guid(0x921f_03d6, 0x641c, 0x47df, 0x852d_b4bb_6153_ae11),
        "Color Matrix",
        What::ColorMatrix,
        ONE,
        &[
            (
                "ColorMatrix",
                kind::MATRIX_5X4,
                &[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            ),
            ("AlphaMode", kind::ENUM, N1),
            ("ClampOutput", kind::BOOL, N0),
        ],
    ),
    builtin(
        guid(0x48fc_9f51, 0xf6ac, 0x48f1, 0x8b58_3b28_ac46_f76d),
        "Composite",
        What::Composite,
        [1, u32::MAX, 2],
        &[("Mode", kind::ENUM, N0)],
    ),
    builtin(
        guid(0x1feb_6d69, 0x2fe6, 0x4ac9, 0x8c58_1d7f_93e7_a6a5),
        "Gaussian Blur",
        What::Blur,
        ONE,
        &[("StandardDeviation", kind::FLOAT, &[3.0]), ("Optimization", kind::ENUM, N1), SOFT],
    ),
    builtin(
        guid(0xc67e_a361, 0x1863, 0x4e69, 0x89db_695d_3e9a_5b6b),
        "Shadow",
        What::Shadow,
        ONE,
        &[
            ("BlurStandardDeviation", kind::FLOAT, &[3.0]),
            ("Color", kind::VECTOR4, &[0.0, 0.0, 0.0, 1.0]),
            ("Optimization", kind::ENUM, N1),
        ],
    ),
];

// ---- Objekt ----------------------------------------------------------------------------------------------

enum Recipe {
    Builtin(&'static Builtin),
    Custom(Custom),
}
struct State {
    /// `Ref::NONE`: nichts angeschlossen
    inputs: Vec<Ref>,
    /// Werte eines eingebauten Effekts
    values: Vec<Vec<f32>>,
    cached: u32,
    precision: u32,
}
/// Der Ausgang (ID2D1Image) ist eine zweite Schnittstelle desselben Objekts.
pub struct Effect {
    factory: Ref,
    recipe: Recipe,
    state: Mutex<State>,
}
impl Class for Effect {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&EFFECT, &OUTPUT] }
    }
}
interface!(EFFECT, [IEFFECT, IPROPERTIES], {
    property_count => b"w",
    property_name => b"wwww",
    property_name_length => b"ww",
    property_type => b"ww",
    property_index => b"ww",
    set_by_name => b"wwwww",
    set_value => b"wwwww",
    get_by_name => b"wwwww",
    get_value => b"wwwww",
    value_size => b"ww",
    sub_properties => b"www",
    set_input => b"wwww",
    set_input_count => b"ww",
    get_input => b"www",
    input_count => b"w",
    get_output => b"ww",
});
interface!(OUTPUT, [IRESOURCE, IIMAGE], { output_factory => b"ww" });

/// ID2D1DeviceContext::CreateEffect
pub unsafe fn create(factory: Ref, id: &Iid, out: *mut u8) -> HResult {
    if let Some(b) = BUILTIN.iter().find(|b| b.id == *id) {
        let state = State {
            inputs: vec![Ref::NONE; b.inputs[2] as usize],
            values: b.props.iter().map(|p| p.2.to_vec()).collect(),
            cached: 0,
            precision: 0,
        };
        return give(out, Effect { factory, recipe: Recipe::Builtin(b), state: Mutex::new(state) });
    }
    let found = ours::<Factory>(factory.ptr()).and_then(|f| f.effects.lock().unwrap().iter().find(|r| r.id == *id).cloned());
    let Some(r) = found else {
        gap("ein verlangter Direct2D-Effekt (weder eingebaut noch angemeldet)");
        return fail(out, NOT_REGISTERED);
    };
    let inputs = vec![Ref::NONE; r.inputs[0] as usize];
    match Custom::new(factory.clone(), r) {
        Ok(c) => {
            let state = State { inputs, values: Vec::new(), cached: 0, precision: 0 };
            give(out, Effect { factory, recipe: Recipe::Custom(c), state: Mutex::new(state) })
        }
        Err(e) => fail(out, e),
    }
}
/// Eigene Effekte zeigen dieselben Angaben wie eingebaute.
impl Effect {
    fn count(&self) -> usize {
        match &self.recipe {
            Recipe::Builtin(b) => b.props.len(),
            Recipe::Custom(c) => c.about.props.len(),
        }
    }
    fn property(&self, i: u32) -> Option<(&str, u32)> {
        if let Some((name, kind)) = i.checked_sub(SYSTEM).and_then(|i| SYSTEM_PROPS.get(i as usize)) {
            return Some((name, *kind));
        }
        match &self.recipe {
            Recipe::Builtin(b) => b.props.get(i as usize).map(|p| (p.0, p.1)),
            Recipe::Custom(c) => c.about.props.get(i as usize).map(|p| (&*p.name, p.kind)),
        }
    }
    fn limits(&self) -> [u32; 2] {
        match &self.recipe {
            Recipe::Builtin(b) => [b.inputs[0], b.inputs[1]],
            Recipe::Custom(c) => c.about.inputs,
        }
    }
    unsafe fn value(&self, i: u32) -> Result<Vec<u8>, HResult> {
        let word = |v: u32| Ok(v.to_le_bytes().to_vec());
        let text = |s: &str| Ok(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect());
        if i >= SYSTEM {
            let about = |builtin: &str, tag: &str| match &self.recipe {
                Recipe::Builtin(_) => text(builtin),
                Recipe::Custom(c) => text(c.about.meta.iter().find(|m| m.0 == tag).map_or("", |m| &m.1)),
            };
            return match i - SYSTEM {
                0 => Ok(match &self.recipe {
                    Recipe::Builtin(b) => b.id.to_vec(),
                    Recipe::Custom(c) => c.about.id.to_vec(),
                }),
                1 => match &self.recipe {
                    Recipe::Builtin(b) => text(b.name),
                    Recipe::Custom(_) => about("", "DisplayName"),
                },
                2 => about("Nocta", "Author"),
                3 => about("", "Category"),
                4 => about("", "Description"),
                6 => word(self.state.lock().unwrap().cached),
                7 => word(self.state.lock().unwrap().precision),
                8 => word(self.limits()[0]),
                9 => word(self.limits()[1]),
                _ => Err(INVALID_PROPERTY),
            };
        }
        match &self.recipe {
            Recipe::Builtin(_) => {
                let s = self.state.lock().unwrap();
                let v = s.values.get(i as usize).ok_or(INVALID_PROPERTY)?;
                Ok(v.iter().flat_map(|v| v.to_bits().to_le_bytes()).collect())
            }
            Recipe::Custom(c) => c.get(i as usize),
        }
    }
    unsafe fn set(&self, i: u32, kind: u32, p: *const u8, n: u32) -> HResult {
        let Some((_, own)) = self.property(i) else { return INVALID_PROPERTY };
        if (kind != 0 && kind != own) || (p.is_null() && n > 0) {
            return E_INVALIDARG;
        }
        let words = || -> Vec<u32> { (0..n as usize / 4).map(|i| (p as *const u32).add(i).read_unaligned()).collect() };
        if i >= SYSTEM {
            let mut s = self.state.lock().unwrap();
            match (i - SYSTEM, n) {
                (6, 4) => s.cached = words()[0],
                (7, 4) => s.precision = words()[0],
                (6 | 7, _) => return E_INVALIDARG,
                _ => return 0x8007_0005_u32 as i32, // E_ACCESSDENIED: nur lesbar
            }
            return S_OK;
        }
        match &self.recipe {
            Recipe::Builtin(_) => {
                let v = &mut self.state.lock().unwrap().values[i as usize];
                if n as usize != v.len() * 4 {
                    return E_INVALIDARG;
                }
                *v = words().into_iter().map(f32::from_bits).collect();
                S_OK
            }
            Recipe::Custom(c) => c.set(i as usize, p, n),
        }
    }
}
/// D2D1_PROPERTY: Eigenschaften, die jeder Effekt hat, ab dieser Nummer
const SYSTEM: u32 = 0x8000_0000;
const SYSTEM_PROPS: [(&str, u32); 10] = [
    ("Clsid", kind::CLSID),
    ("DisplayName", kind::STRING),
    ("Author", kind::STRING),
    ("Category", kind::STRING),
    ("Description", kind::STRING),
    ("Inputs", 12),
    ("Cached", kind::BOOL),
    ("Precision", kind::ENUM),
    ("MinInputs", kind::UINT32),
    ("MaxInputs", kind::UINT32),
];

unsafe fn effect<'a>(this: usize) -> &'a Effect {
    data::<Effect>(this)
}
pub unsafe fn wide(p: *const u16) -> String {
    let n = (0..).take_while(|&i| p.add(i).read_unaligned() != 0).count();
    String::from_utf16_lossy(&(0..n).map(|i| p.add(i).read_unaligned()).collect::<Vec<_>>())
}
unsafe extern "win64" fn property_count(this: usize) -> u32 {
    effect(this).count() as u32
}
unsafe extern "win64" fn property_name(this: usize, i: u32, out: *mut u16, room: u32) -> HResult {
    let Some((name, _)) = effect(this).property(i) else { return INVALID_PROPERTY };
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    if out.is_null() || (room as usize) < name.len() {
        return BUFFER_TOO_SMALL;
    }
    std::ptr::copy_nonoverlapping(name.as_ptr(), out, name.len());
    S_OK
}
/// Ohne die abschließende Null
unsafe extern "win64" fn property_name_length(this: usize, i: u32) -> u32 {
    effect(this).property(i).map_or(0, |p| p.0.encode_utf16().count() as u32)
}
unsafe extern "win64" fn property_type(this: usize, i: u32) -> u32 {
    effect(this).property(i).map_or(0, |p| p.1)
}
/// D2D1_INVALID_PROPERTY_INDEX, wenn es sie nicht gibt
unsafe extern "win64" fn property_index(this: usize, name: *const u16) -> u32 {
    if name.is_null() {
        return u32::MAX;
    }
    let (e, name) = (effect(this), wide(name));
    let all = (0..e.count() as u32).chain((0..SYSTEM_PROPS.len() as u32).map(|i| SYSTEM + i));
    all.into_iter().find(|&i| e.property(i).is_some_and(|p| p.0 == name)).unwrap_or(u32::MAX)
}
unsafe extern "win64" fn set_by_name(this: usize, name: *const u16, kind: u32, p: *const u8, n: u32) -> HResult {
    set_value(this, property_index(this, name), kind, p, n)
}
unsafe extern "win64" fn set_value(this: usize, i: u32, kind: u32, p: *const u8, n: u32) -> HResult {
    effect(this).set(i, kind, p, n)
}
unsafe extern "win64" fn get_by_name(this: usize, name: *const u16, kind: u32, out: *mut u8, n: u32) -> HResult {
    get_value(this, property_index(this, name), kind, out, n)
}
unsafe extern "win64" fn get_value(this: usize, i: u32, kind: u32, out: *mut u8, n: u32) -> HResult {
    let e = effect(this);
    let Some((_, own)) = e.property(i) else { return INVALID_PROPERTY };
    if out.is_null() || (kind != 0 && kind != own) {
        return E_INVALIDARG;
    }
    match e.value(i) {
        Ok(v) if v.len() == n as usize || (own == self::kind::STRING && v.len() <= n as usize) => {
            std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len());
            S_OK
        }
        Ok(v) if v.len() > n as usize => BUFFER_TOO_SMALL,
        Ok(_) => E_INVALIDARG,
        Err(r) => r,
    }
}
unsafe extern "win64" fn value_size(this: usize, i: u32) -> u32 {
    effect(this).value(i).map_or(0, |v| v.len() as u32)
}
unsafe extern "win64" fn sub_properties(_this: usize, _i: u32, out: *mut u8) -> HResult {
    gap("Untereigenschaften von Effekten (GetSubProperties)");
    fail(out, E_NOTIMPL)
}
/// Eine falsche Nummer bleibt wie unter Windows ohne Folgen.
unsafe extern "win64" fn set_input(this: usize, i: u32, image: usize, _redraw: i32) {
    let new = Ref::new(image);
    let old = effect(this).state.lock().unwrap().inputs.get_mut(i as usize).map(|s| std::mem::replace(s, new));
    drop(old); // Release des Programms erst ohne die Sperre
}
unsafe extern "win64" fn set_input_count(this: usize, n: u32) -> HResult {
    let e = effect(this);
    let [least, most] = e.limits();
    // Mehr Eingänge braucht kein Programm; so lässt sich mit einer falschen Zahl nicht der Speicher füllen.
    if n < least || n > most.min(4096) {
        return E_INVALIDARG;
    }
    let mut s = e.state.lock().unwrap();
    let was = s.inputs.len();
    let rest = s.inputs.split_off(was.min(n as usize));
    s.inputs.resize(n as usize, Ref::NONE);
    drop(s);
    drop(rest);
    match &e.recipe {
        Recipe::Custom(c) if was != n as usize => c.recount(n),
        _ => S_OK,
    }
}
unsafe extern "win64" fn get_input(this: usize, i: u32, out: *mut u8) {
    let input = effect(this).state.lock().unwrap().inputs.get(i as usize).cloned();
    input.unwrap_or(Ref::NONE).put(out);
}
unsafe extern "win64" fn input_count(this: usize) -> u32 {
    effect(this).inputs() as u32
}
unsafe extern "win64" fn get_output(this: usize, out: *mut u8) {
    qi(this, &IIMAGE, out);
}
unsafe extern "win64" fn output_factory(this: usize, out: *mut u8) {
    effect(this).factory.put(out);
}

// ---- Ausrechnen ------------------------------------------------------------------------------------------

/// Unter welchen Umständen gezeichnet wird
#[derive(Clone, Copy)]
pub struct Scene {
    pub dpi: [f32; 2],
    /// Glieder der Kette bis hierher; eine Kette, die sich in den Schwanz beißt, hört nie auf.
    pub depth: u32,
}
type Outcome<T> = Result<T, HResult>;
const DEEPEST: u32 = 64;

/// Was ein Effekt als Eingang bekommt: ein Bild, ein anderer Effekt oder ein Schritt in einem Plan
pub trait Source {
    /// Grenzen in Bildpunkten
    unsafe fn bounds(&self, v: Scene) -> Outcome<Rect>;
    /// Ein Stück davon; außerhalb der Grenzen ist es durchsichtig.
    unsafe fn render(&self, want: Rect, v: Scene) -> Outcome<Sheet>;
}
impl Source for Ref {
    unsafe fn bounds(&self, v: Scene) -> Outcome<Rect> {
        if let Some(b) = ours::<Bitmap>(self.ptr()) {
            let size = [b.surface.w as f32 * v.dpi[0] / b.dpi[0], b.surface.h as f32 * v.dpi[1] / b.dpi[1]];
            return Ok(filter::pixels([0.0, 0.0, size[0], size[1]]));
        }
        let e = ours::<Effect>(self.ptr()).ok_or(INVALID_GRAPH)?;
        let inputs = e.state.lock().unwrap().inputs.clone();
        e.bounds(&dynamic(&inputs), v)
    }
    unsafe fn render(&self, want: Rect, v: Scene) -> Outcome<Sheet> {
        if let Some(b) = ours::<Bitmap>(self.ptr()) {
            return bitmap(b, limited(want, self.bounds(v)?), v);
        }
        let e = ours::<Effect>(self.ptr()).ok_or(INVALID_GRAPH)?;
        let inputs = e.state.lock().unwrap().inputs.clone();
        e.render(&dynamic(&inputs), want, v)
    }
}
fn dynamic(inputs: &[Ref]) -> Vec<&dyn Source> {
    inputs.iter().map(|i| i as &dyn Source).collect()
}
/// Schnitt zweier Rechtecke; ein leerer ist immer derselbe
pub fn limited(want: Rect, whole: Rect) -> Rect {
    let r = cut(want, whole);
    if is_empty(r) {
        NOWHERE
    } else {
        r
    }
}
impl Effect {
    pub unsafe fn bounds(&self, inputs: &[&dyn Source], v: Scene) -> Outcome<Rect> {
        let v = deeper(v)?;
        match &self.recipe {
            Recipe::Builtin(b) => {
                let areas = inputs.iter().map(|i| i.bounds(v)).collect::<Outcome<Vec<_>>>()?;
                let values = self.state.lock().unwrap().values.clone();
                Ok(Step { what: b.what, values: &values, v }.bounds(&areas))
            }
            Recipe::Custom(c) => c.bounds(inputs, v),
        }
    }
    pub unsafe fn render(&self, inputs: &[&dyn Source], want: Rect, v: Scene) -> Outcome<Sheet> {
        let want = limited(want, self.bounds(inputs, v)?);
        let v = deeper(v)?;
        match &self.recipe {
            Recipe::Builtin(b) => {
                let values = self.state.lock().unwrap().values.clone();
                Step { what: b.what, values: &values, v }.render(inputs, want)
            }
            Recipe::Custom(c) => c.render(inputs, want, v),
        }
    }
    pub fn inputs(&self) -> usize {
        self.state.lock().unwrap().inputs.len()
    }
}
fn deeper(v: Scene) -> Outcome<Scene> {
    if v.depth >= DEEPEST {
        return Err(CYCLIC_GRAPH);
    }
    Ok(Scene { depth: v.depth + 1, ..v })
}
/// Bilder anderer Auflösung bringt Direct2D von selbst auf die des Ziels.
fn bitmap(b: &Bitmap, want: Rect, v: Scene) -> Outcome<Sheet> {
    let s = &*b.surface;
    if !matches!(s.pixel(), 1 | 4) {
        return Err(UNSUPPORTED_FORMAT);
    }
    let bgr = super::super::surface::is_bgr(s.format);
    let get = |x: i32, y: i32| {
        if s.pixel() == 1 {
            return [0.0, 0.0, 0.0, s.bytes()[y as usize * s.pitch + x as usize] as f32 / 255.0];
        }
        let [p, q, r, a] = s.words()[y as usize * s.pitch / 4 + x as usize].to_le_bytes().map(|v| v as f32 / 255.0);
        let a = if b.alpha == IGNORE { 1.0 } else { a };
        if bgr {
            [r, q, p, a]
        } else {
            [p, q, r, a]
        }
    };
    if b.dpi == v.dpi {
        return Sheet::each(want, get).ok_or(TOO_LARGE);
    }
    let all = [0, 0, s.w as i32, s.h as i32];
    let k = [v.dpi[0] / b.dpi[0], v.dpi[1] / b.dpi[1]];
    let w = Warp::new([[k[0], 0.0, 0.0], [0.0, k[1], 0.0], [0.0, 0.0, 1.0]], [1.0; 2], 1, true).ok_or(E_INVALIDARG)?;
    let part = Sheet::each(cut(w.need(want), all), get).ok_or(TOO_LARGE)?;
    w.draw(&part, all, want).ok_or(TOO_LARGE)
}

/// Ein eingebauter Effekt mit seinen Werten
struct Step<'a> {
    what: What,
    values: &'a [Vec<f32>],
    v: Scene,
}
impl Step<'_> {
    fn number(&self, i: usize) -> u32 {
        self.values[i][0].to_bits()
    }
    fn scale(&self) -> [f32; 2] {
        self.v.dpi.map(|d| d / 96.0)
    }
    /// Rechteck (links, oben, rechts, unten) in Bildpunkten
    fn area(&self, i: usize) -> [f32; 4] {
        let (k, r) = (self.scale(), &self.values[i]);
        [r[0] * k[0], r[1] * k[1], r[2] * k[0], r[3] * k[1]].map(|v| v.clamp(-1e9, 1e9))
    }
    fn sigma(&self) -> [f32; 2] {
        self.scale().map(|k| (k * self.values[0][0]).max(0.0))
    }
    fn mirrored(&self) -> bool {
        matches!(self.what, What::Blur) && self.number(2) == 1
    }
    /// `None`: Die Abbildung drückt alles zusammen, es bleibt nichts übrig.
    fn warp(&self) -> Option<Warp> {
        let flat = |m: [f32; 6]| [[m[0], m[1], 0.0], [m[2], m[3], 0.0], [m[4], m[5], 1.0]];
        let (m, quality, border) = match self.what {
            What::Space => {
                // Das Bild liegt in der Ebene z = 0, und z des Ergebnisses zählt nicht.
                let m = &self.values[2];
                ([[m[0], m[1], m[3]], [m[4], m[5], m[7]], [m[12], m[13], m[15]]], 0, 1)
            }
            What::Scale => {
                let ([x, y], [u, v]) = ([self.values[0][0], self.values[0][1]], [self.values[1][0], self.values[1][1]]);
                (flat([x, 0.0, 0.0, y, u - u * x, v - v * y]), 2, 3)
            }
            _ => (flat(std::array::from_fn(|i| self.values[2][i])), 0, 1),
        };
        Warp::new(m, self.scale(), self.number(quality), self.number(border) == 1)
    }
    fn bounds(&self, inputs: &[Rect]) -> Rect {
        let first = inputs.first().copied().unwrap_or(NOWHERE);
        match self.what {
            What::Affine | What::Space | What::Scale => self.warp().map_or(NOWHERE, |w| w.bounds(first)),
            What::Atlas => {
                let r = cut(first, filter::pixels(self.area(0)));
                let at = self.corner();
                filter::grow([r[0] - at.0, r[1] - at.1, r[2] - at.0, r[3] - at.1], 0, 0)
            }
            What::Crop => filter::grow(cut(first, filter::pixels(self.area(0))), 0, 0),
            What::Border | What::Tile if is_empty(first) => NOWHERE,
            What::Border | What::Tile | What::Flood => EVERYWHERE,
            What::ColorMatrix => first,
            What::Composite => {
                let mode = self.number(0);
                inputs.iter().copied().reduce(|d, s| filter::composite_bounds(mode, s, d)).unwrap_or(NOWHERE)
            }
            What::Blur if self.mirrored() => first,
            What::Blur | What::Shadow => {
                let s = self.sigma();
                filter::grow(first, filter::reach(s[0]), filter::reach(s[1]))
            }
        }
    }
    /// Linke obere Ecke des Ausschnitts (Atlas); ohne Angabe die des Bildes
    fn corner(&self) -> (i32, i32) {
        let r = filter::pixels(self.area(0));
        let at = |v: i32| if v <= EVERYWHERE[0] { 0 } else { v };
        (at(r[0]), at(r[1]))
    }
    unsafe fn render(&self, inputs: &[&dyn Source], want: Rect) -> Outcome<Sheet> {
        let first = || inputs.first().copied().ok_or(INVALID_GRAPH);
        let source = |want: Rect| first()?.render(want, self.v);
        match self.what {
            What::Affine | What::Space | What::Scale => {
                let Some(w) = self.warp() else { return Sheet::each(NOWHERE, |_, _| [0.0; 4]).ok_or(TOO_LARGE) };
                w.draw(&source(w.need(want))?, first()?.bounds(self.v)?, want)
            }
            What::Atlas => {
                let (x, y) = self.corner();
                let s = source([want[0] + x, want[1] + y, want[2] + x, want[3] + y])?;
                Sheet::each(want, |u, v| s.get(u + x, v + y))
            }
            What::Crop => Some(filter::crop(source(want)?, self.area(0), self.number(1) == 1)),
            What::Border => filter::border(&source(EVERYWHERE)?, [self.number(0), self.number(1)], want),
            What::Tile => {
                let r = filter::pixels(self.area(0));
                if is_empty(r) {
                    return Err(E_INVALIDARG);
                }
                // Auch was vom Ausschnitt neben dem Bild liegt, gehört durchsichtig zur Kachel.
                let s = source(r)?;
                Sheet::each(want, |x, y| s.get(filter::extend(x, r[0], r[2], 1), filter::extend(y, r[1], r[3], 1)))
            }
            What::Flood => {
                let c = std::array::from_fn(|i| self.values[0][i]);
                Sheet::each(want, |_, _| c)
            }
            What::ColorMatrix => {
                let (premultiply, clamp) = (self.number(1) != 2, self.number(2) != 0);
                Some(source(want)?.recolor(|c| filter::matrix(&self.values[0], c, clamp, premultiply)))
            }
            What::Composite => {
                let mode = self.number(0);
                let mut below = source(want)?;
                for i in inputs.iter().skip(1) {
                    let (s, r) = (i.render(want, self.v)?, i.bounds(self.v)?);
                    let inside = |x: i32, y: i32| x >= r[0] && x < r[2] && y >= r[1] && y < r[3];
                    below =
                        Sheet::each(want, |x, y| filter::composite(mode, s.get(x, y), below.get(x, y), inside(x, y))).ok_or(TOO_LARGE)?;
                }
                Some(below)
            }
            What::Blur | What::Shadow => {
                let s = self.sigma();
                let whole = first()?.bounds(self.v)?;
                let mirror = self.mirrored().then_some(whole);
                let near = if mirror.is_some() { whole } else { filter::grow(want, filter::reach(s[0]), filter::reach(s[1])) };
                let soft = filter::blur(&source(near)?, s, mirror, want).ok_or(TOO_LARGE)?;
                Some(match self.what {
                    What::Shadow => {
                        let c = &self.values[1];
                        soft.recolor(|p| [c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]].map(|v| v * p[3]))
                    }
                    _ => soft,
                })
            }
        }
        .ok_or(TOO_LARGE)
    }
}

// ---- Anmeldung bei der Fabrik ----------------------------------------------------------------------------

/// ID2D1Factory1::GetRegisteredEffects: Kennungen aller Effekte
pub unsafe fn list(custom: &[Arc<Registration>], out: *mut Iid, room: u32, returned: *mut u32, all: *mut u32) -> HResult {
    let ids: Vec<Iid> = BUILTIN.iter().map(|b| b.id).chain(custom.iter().map(|r| r.id)).collect();
    let n = if out.is_null() { 0 } else { ids.len().min(room as usize) };
    for (i, id) in ids.iter().take(n).enumerate() {
        out.add(i).write_unaligned(*id);
    }
    for (p, v) in [(returned, n), (all, ids.len())] {
        if !p.is_null() {
            p.write_unaligned(v as u32);
        }
    }
    if n < ids.len() && !out.is_null() {
        BUFFER_TOO_SMALL
    } else {
        S_OK
    }
}
/// Zeiger aus einem Feld des Programms
pub unsafe fn slot(p: *const u8, i: usize) -> usize {
    wow::get_ptr(p.add(i * wow::ptr_size()))
}
