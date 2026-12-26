//! Umwandlungen als COM-Klassen: IXSLTemplate und IXSLProcessor sowie `transformNode` am Knoten.

use super::super::gfx::com::*;
use super::super::oleaut32::{given, put_plain, scalar, Given, Plain, Scalar};
use super::tree::{Id, Kind, ROOT};
use super::xpath::Value;
use super::{both, encode, fill, lock, missing, place, put_bool, put_long, put_text, source, text, words, xslt};
use super::{dom, give_node, NodeObject, Shared, State};
use std::sync::{Arc, Mutex};

const ITEMPLATE: Iid = dom(0x2933_bf93);
const IPROCESSOR: Iid = dom(0x2933_bf92);

/// Vorlage aus einem Knoten laden: das ganze Dokument oder sein `xsl:stylesheet`
unsafe fn style_of(p: usize) -> Result<(Shared, Id, xslt::Style), HResult> {
    let node = ours::<NodeObject>(p).filter(|n| matches!(n.kind, Kind::Document | Kind::Element)).ok_or(E_INVALIDARG)?;
    let (s, id) = node.place.lock().unwrap().clone();
    let style = xslt::load(&lock(&s).tree, id);
    style.map(|x| (s, id, x)).map_err(failed)
}
fn failed(why: String) -> HResult {
    eprintln!("nocta-pe: MSXML: Umwandlung (XSLT) geht nicht: {why}");
    E_FAIL
}
/// Umwandeln und als Text zurückgeben. In einem BSTR steht immer UTF-16, also nennt ihn auch die Erklärung so.
fn run(s: &Shared, id: Id, style: &xslt::Style, encoding: &str, mode: &str, given: &[(String, Value)]) -> Result<String, HResult> {
    let result = xslt::transform(&lock(s).tree, id, style, mode, given).map_err(failed)?;
    Ok(xslt::write(&result, &style.output, encoding))
}
/// Kodierung, in der die Vorlage ihr Ergebnis als Bytes haben will
fn wanted(style: &xslt::Style) -> &str {
    style.output.encoding.as_deref().unwrap_or("UTF-8")
}
/// Ergebnis in ein Dokument oder einen Strom des Programms schreiben
unsafe fn deliver(to: usize, s: &Shared, id: Id, style: &xslt::Style, mode: &str, given: &[(String, Value)]) -> HResult {
    let code = wanted(style);
    let result = match run(s, id, style, code, mode, given) {
        Ok(r) => r,
        Err(e) => return e,
    };
    if ours::<NodeObject>(to).is_some_and(|n| n.kind == Kind::Document) {
        let r = fill(to, Ok(result), String::new(), &mut 0);
        return if r == S_OK { S_OK } else { E_FAIL };
    }
    match encode(&result, Some(code)) {
        Some(bytes) => super::write_stream(to, &bytes),
        None => failed(format!("Kodierung {code} ist nicht bekannt")),
    }
}

pub unsafe extern "win64" fn transform(this: usize, style: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (s, id) = place(this);
    match style_of(style).and_then(|(_, _, x)| run(&s, id, &x, "UTF-16", "", &[])) {
        Ok(r) => put_text(out, &r),
        Err(e) => fail(out, e),
    }
}
pub unsafe extern "win64" fn transform_to(this: usize, style: usize, out: *const u8) -> HResult {
    let Given::Object(to) = given(out) else { return E_INVALIDARG };
    let (s, id) = place(this);
    match style_of(style) {
        Ok((_, _, x)) => deliver(to, &s, id, &x, "", &[]),
        Err(e) => e,
    }
}
words!(pub transform_to86 = transform_to(style: usize, *));

// ---- IXSLTemplate --------------------------------------------------------------------------------

#[derive(Clone)]
struct Loaded {
    from: (Shared, Id),
    style: Arc<xslt::Style>,
}
#[derive(Default)]
pub struct Template(Mutex<Option<Loaded>>);
super::dual!(TEMPLATE, [ITEMPLATE], { set_stylesheet => b"ww", stylesheet => b"ww", create_processor => b"ww" });
impl Class for Template {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&TEMPLATE] }
    }
}
unsafe extern "win64" fn set_stylesheet(this: usize, style: usize) -> HResult {
    match style_of(style) {
        Ok((s, id, x)) => {
            *data::<Template>(this).0.lock().unwrap() = Some(Loaded { from: (s, id), style: Arc::new(x) });
            S_OK
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn stylesheet(this: usize, out: *mut u8) -> HResult {
    let from = data::<Template>(this).0.lock().unwrap().as_ref().map(|l| l.from.clone());
    match from {
        Some((s, id)) => give_node(out, &s, Some(id)),
        None => fail(out, if out.is_null() { E_INVALIDARG } else { S_FALSE }),
    }
}
unsafe extern "win64" fn create_processor(this: usize, out: *mut u8) -> HResult {
    let Some(loaded) = data::<Template>(this).0.lock().unwrap().clone() else { return fail(out, E_FAIL) };
    give(out, Processor { template: Ref::new(this), loaded, run: Mutex::default() })
}

// ---- IXSLProcessor -------------------------------------------------------------------------------

#[derive(Default)]
struct Run {
    input: Option<(Shared, Id)>,
    /// Name und Adresse, wie das Programm sie gesetzt hat
    mode: (String, String),
    given: Vec<(String, Value)>,
    /// Wohin das Ergebnis geht; ohne Ziel sammelt es sich als Text
    output: Option<Ref>,
    result: String,
    done: bool,
}
struct Processor {
    template: Ref,
    /// Die Vorlage von damals, auch wenn das Programm die Klasse inzwischen neu belegt hat
    loaded: Loaded,
    run: Mutex<Run>,
}
both!(PROCESSOR, PROCESSOR86, [IPROCESSOR], {
    set_input => b"ww", set_input86 => b"wwwww"; input => b"ww"; owner_template => b"ww"; set_start_mode => b"www";
    start_mode => b"ww"; start_mode_uri => b"ww"; set_output => b"ww", set_output86 => b"wwwww"; output => b"ww";
    process => b"ww"; reset => b"w"; progress => b"ww"; add_parameter => b"wwww", add_parameter86 => b"wwwwwww";
    add_object => b"www"; own_stylesheet => b"ww";
});
impl Class for Processor {
    fn interfaces(&self) -> &'static [&'static Interface] {
        if crate::wow::active() {
            const { &[&PROCESSOR86] }
        } else {
            const { &[&PROCESSOR] }
        }
    }
}
unsafe fn state(this: usize) -> std::sync::MutexGuard<'static, Run> {
    data::<Processor>(this).run.lock().unwrap()
}
/// `{Adresse}Name`, wie die Umwandlung Namen führt
fn expanded(name: &str, uri: &str) -> String {
    if uri.is_empty() {
        name.into()
    } else {
        format!("{{{uri}}}{name}")
    }
}
unsafe extern "win64" fn set_input(this: usize, v: *const u8) -> HResult {
    let own = match given(v) {
        Given::Object(p) => ours::<NodeObject>(p).map(|n| n.place.lock().unwrap().clone()),
        Given::Nothing => return E_INVALIDARG,
        _ => None,
    };
    let input = match own {
        Some(place) => place,
        None => {
            let Some((text, url)) = source(v) else { return E_INVALIDARG };
            let mut s = State::new();
            s.load(text, url);
            if s.fault.is_some() {
                return E_FAIL;
            }
            (Arc::new(Mutex::new(s)), ROOT)
        }
    };
    let mut run = state(this);
    (run.input, run.done) = (Some(input), false);
    run.result.clear();
    S_OK
}
words!(set_input86 = set_input(*));
unsafe extern "win64" fn input(this: usize, out: *mut u8) -> HResult {
    let from = state(this).input.clone();
    put_plain(out, from.map_or(Plain::Null, |(s, id)| Plain::Object(super::node_object(&s, id))))
}
unsafe extern "win64" fn owner_template(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    data::<Processor>(this).template.put(out);
    S_OK
}
unsafe extern "win64" fn set_start_mode(this: usize, mode: *const u16, uri: *const u16) -> HResult {
    let new = (text(mode), text(uri));
    state(this).mode = new;
    S_OK
}
unsafe extern "win64" fn start_mode(this: usize, out: *mut u8) -> HResult {
    let s = state(this).mode.0.clone();
    put_text(out, &s)
}
unsafe extern "win64" fn start_mode_uri(this: usize, out: *mut u8) -> HResult {
    let s = state(this).mode.1.clone();
    put_text(out, &s)
}
unsafe extern "win64" fn set_output(this: usize, v: *const u8) -> HResult {
    let new = match given(v) {
        Given::Nothing => None,
        Given::Object(p) => Some(Ref::new(p)),
        _ => return E_INVALIDARG,
    };
    // Das alte Ziel erst nach der Sperre loslassen, das kann Code des Programms sein
    let old = std::mem::replace(&mut state(this).output, new);
    drop(old);
    S_OK
}
words!(set_output86 = set_output(*));
unsafe extern "win64" fn output(this: usize, out: *mut u8) -> HResult {
    let (to, s) = {
        let run = state(this);
        (run.output.as_ref().map(|r| r.ptr()), run.result.clone())
    };
    match to {
        Some(p) => put_plain(out, Plain::Object(Ref::new(p).into_raw())),
        None => put_plain(out, Plain::Text(&s)),
    }
}
unsafe extern "win64" fn process(this: usize, done: *mut i16) -> HResult {
    let me = data::<Processor>(this);
    let (from, mode, params, to) = {
        let run = state(this);
        let Some(from) = run.input.clone() else { return E_FAIL };
        (from, expanded(&run.mode.0, &run.mode.1), run.given.clone(), run.output.as_ref().map(|r| Ref::new(r.ptr())))
    };
    let style = &me.loaded.style;
    let r = match to {
        Some(to) => deliver(to.ptr(), &from.0, from.1, style, &mode, &params),
        None => match self::run(&from.0, from.1, style, "UTF-16", &mode, &params) {
            Ok(s) => {
                state(this).result = s;
                S_OK
            }
            Err(e) => e,
        },
    };
    state(this).done = r == S_OK;
    if !done.is_null() {
        put_bool(done, r == S_OK);
    }
    r
}
unsafe extern "win64" fn reset(this: usize) -> HResult {
    let mut run = state(this);
    run.done = false;
    run.result.clear();
    S_OK
}
unsafe extern "win64" fn progress(this: usize, out: *mut i32) -> HResult {
    let run = state(this);
    // READYSTATE_UNINITIALIZED, _LOADED, _COMPLETE
    put_long(out, if run.done { 4 } else { 2 * run.input.is_some() as i32 })
}
unsafe extern "win64" fn add_parameter(this: usize, name: *const u16, v: *const u8, uri: *const u16) -> HResult {
    let name = expanded(&text(name), &text(uri));
    if name.is_empty() {
        return E_INVALIDARG;
    }
    let value = match (scalar(v), given(v)) {
        (Some(Scalar::Bool(b)), _) => Some(Value::Bool(b)),
        (Some(Scalar::Number(n)), _) => Some(Value::Number(n)),
        (_, Given::Nothing) => None,
        (_, Given::Text(s)) => Some(Value::Text(s)),
        (_, Given::Object(_)) => return missing("addParameter mit Knoten"),
        _ => return E_INVALIDARG,
    };
    let mut run = state(this);
    run.given.retain(|p| p.0 != name);
    run.given.extend(value.map(|v| (name, v)));
    S_OK
}
words!(add_parameter86 = add_parameter(name: *const u16, *, uri: *const u16));
unsafe extern "win64" fn add_object(_: usize, _object: usize, _uri: *const u16) -> HResult {
    missing("addObject")
}
unsafe extern "win64" fn own_stylesheet(this: usize, out: *mut u8) -> HResult {
    let (s, id) = &data::<Processor>(this).loaded.from;
    give_node(out, s, Some(*id))
}
