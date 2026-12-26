//! Das Dokument der Browser-Komponente und `window.external`, über das eine Seite mit dem Programm spricht.
//!
//! Quellen: Microsoft-Dokumentation „ICustomDoc“, „IDocHostUIHandler::GetExternal“, „IDispatch“.

use super::super::oleaut32::{scalar, variant_bytes, Scalar};
use super::*;
use serde_json::json;

const ICUSTOM_DOC: Iid = guid(0x3050_f3f0, 0x98b5, 0x11cf, 0xbb82_00aa_00bd_ce0b);

const IHTML_DOCUMENT: Iid = guid(0x626f_c520, 0xa41e, 0x11cf, 0xa731_00a0_c908_2637);
const IHTML_DOCUMENT2: Iid = guid(0x332c_4425, 0x26cb, 0x11d0, 0xb483_00c0_4fd9_0119);

pub struct Document {
    control: Ref,
}
/// Methoden, die es noch nicht gibt, in der Reihenfolge von IHTMLDocument2 (nur für die Meldung bei der Fehlersuche)
const NAMES: [&str; 109] = [
    "get_Script",
    "get_all",
    "get_body",
    "get_activeElement",
    "get_images",
    "get_applets",
    "get_links",
    "get_forms",
    "get_anchors",
    "put_title",
    "get_title",
    "get_scripts",
    "put_designMode",
    "get_designMode",
    "get_selection",
    "get_readyState",
    "get_frames",
    "get_embeds",
    "get_plugins",
    "put_alinkColor",
    "get_alinkColor",
    "put_bgColor",
    "get_bgColor",
    "put_fgColor",
    "get_fgColor",
    "put_linkColor",
    "get_linkColor",
    "put_vlinkColor",
    "get_vlinkColor",
    "get_referrer",
    "get_location",
    "get_lastModified",
    "put_URL",
    "get_URL",
    "put_domain",
    "get_domain",
    "put_cookie",
    "get_cookie",
    "put_expando",
    "get_expando",
    "put_charset",
    "get_charset",
    "put_defaultCharset",
    "get_defaultCharset",
    "get_mimeType",
    "get_fileSize",
    "get_fileCreatedDate",
    "get_fileModifiedDate",
    "get_fileUpdatedDate",
    "get_security",
    "get_protocol",
    "get_nameProp",
    "write",
    "writeln",
    "open",
    "close",
    "clear",
    "queryCommandSupported",
    "queryCommandEnabled",
    "queryCommandState",
    "queryCommandIndeterm",
    "queryCommandText",
    "queryCommandValue",
    "execCommand",
    "execCommandShowHelp",
    "createElement",
    "put_onhelp",
    "get_onhelp",
    "put_onclick",
    "get_onclick",
    "put_ondblclick",
    "get_ondblclick",
    "put_onkeyup",
    "get_onkeyup",
    "put_onkeydown",
    "get_onkeydown",
    "put_onkeypress",
    "get_onkeypress",
    "put_onmouseup",
    "get_onmouseup",
    "put_onmousedown",
    "get_onmousedown",
    "put_onmousemove",
    "get_onmousemove",
    "put_onmouseout",
    "get_onmouseout",
    "put_onmouseover",
    "get_onmouseover",
    "put_onreadystatechange",
    "get_onreadystatechange",
    "put_onafterupdate",
    "get_onafterupdate",
    "put_onrowexit",
    "get_onrowexit",
    "put_onrowenter",
    "get_onrowenter",
    "put_ondragstart",
    "get_ondragstart",
    "put_onselectstart",
    "get_onselectstart",
    "elementFromPoint",
    "get_parentWindow",
    "get_styleSheets",
    "put_onbeforeupdate",
    "get_onbeforeupdate",
    "put_onerrorupdate",
    "get_onerrorupdate",
    "toString",
    "createStyleSheet",
];
macro_rules! html_document {
    ($name:ident, $variant:literal, $open:literal, $exec:literal) => {
        dual!($name, [IHTML_DOCUMENT2, IHTML_DOCUMENT], { script_object => b"ww", missing::<1> => b"ww", missing::<2> => b"ww", missing::<3> => b"ww", missing::<4> => b"ww", missing::<5> => b"ww", missing::<6> => b"ww", missing::<7> => b"ww", missing::<8> => b"ww", set_title => b"ww", title => b"ww", missing::<11> => b"ww", missing::<12> => b"ww", missing::<13> => b"ww", missing::<14> => b"ww", ready_state => b"ww", missing::<16> => b"ww", missing::<17> => b"ww", missing::<18> => b"ww", missing::<19> => $variant, missing::<20> => b"ww", missing::<21> => $variant, missing::<22> => b"ww", missing::<23> => $variant, missing::<24> => b"ww", missing::<25> => $variant, missing::<26> => b"ww", missing::<27> => $variant, missing::<28> => b"ww", missing::<29> => b"ww", missing::<30> => b"ww", missing::<31> => b"ww", set_url => b"ww", url => b"ww", missing::<34> => b"ww", missing::<35> => b"ww", missing::<36> => b"ww", missing::<37> => b"ww", missing::<38> => b"ww", missing::<39> => b"ww", missing::<40> => b"ww", charset => b"ww", missing::<42> => b"ww", charset => b"ww", mime_type => b"ww", missing::<45> => b"ww", missing::<46> => b"ww", missing::<47> => b"ww", missing::<48> => b"ww", missing::<49> => b"ww", missing::<50> => b"ww", missing::<51> => b"ww", write => b"ww", writeln => b"ww", missing::<54> => $open, fine => b"w", fine => b"w", missing::<57> => b"www", missing::<58> => b"www", missing::<59> => b"www", missing::<60> => b"www", missing::<61> => b"www", missing::<62> => b"www", missing::<63> => $exec, missing::<64> => b"www", missing::<65> => b"www", missing::<66> => $variant, missing::<67> => b"ww", missing::<68> => $variant, missing::<69> => b"ww", missing::<70> => $variant, missing::<71> => b"ww", missing::<72> => $variant, missing::<73> => b"ww", missing::<74> => $variant, missing::<75> => b"ww", missing::<76> => $variant, missing::<77> => b"ww", missing::<78> => $variant, missing::<79> => b"ww", missing::<80> => $variant, missing::<81> => b"ww", missing::<82> => $variant, missing::<83> => b"ww", missing::<84> => $variant, missing::<85> => b"ww", missing::<86> => $variant, missing::<87> => b"ww", missing::<88> => $variant, missing::<89> => b"ww", missing::<90> => $variant, missing::<91> => b"ww", missing::<92> => $variant, missing::<93> => b"ww", missing::<94> => $variant, missing::<95> => b"ww", missing::<96> => $variant, missing::<97> => b"ww", missing::<98> => $variant, missing::<99> => b"ww", missing::<100> => b"wwww", missing::<101> => b"ww", missing::<102> => b"ww", missing::<103> => $variant, missing::<104> => b"ww", missing::<105> => $variant, missing::<106> => b"ww", missing::<107> => b"ww", missing::<108> => b"wwww" });
    };
}
html_document!(HTML, b"ww", b"wwwwww", b"wwwww");
html_document!(HTML_X86, b"wwwww", b"wwwwwwwwwwwwwww", b"wwwwwwww"); // VARIANT als Wert: vier Worte
interface!(CUSTOM, [ICUSTOM_DOC], { set_handler => b"ww" });
impl Class for Document {
    fn interfaces(&self) -> &'static [&'static Interface] {
        if wow::active() {
            const { &[&HTML_X86, &CUSTOM] }
        } else {
            const { &[&HTML, &CUSTOM] }
        }
    }
}
pub unsafe fn give(c: &Control, to: *mut u8) -> HResult {
    super::super::gfx::com::give(to, Document { control: Ref::new(c.me()) })
}
unsafe extern "win64" fn set_handler(this: usize, handler: usize) -> HResult {
    let new = (handler != 0).then(|| Ref::new(handler));
    let old = std::mem::replace(&mut control(data::<Document>(this).control.ptr()).s().handler, new);
    drop(old);
    S_OK
}

/// Noch nicht gebaut; die Fehlersuche nennt jede Methode einmal
extern "win64" fn missing<const I: usize>() -> HResult {
    if std::env::var_os("NOCTA_PE_TRACE").is_some() && first_time(NAMES[I]) {
        eprintln!("nocta-pe: IHTMLDocument2::{} gibt es noch nicht (KI-PE-091)", NAMES[I]);
    }
    E_NOTIMPL
}
unsafe fn page<'a>(this: usize) -> &'a Control {
    control(data::<Document>(this).control.ptr())
}
unsafe extern "win64" fn title(this: usize, to: *mut u8) -> HResult {
    location_name(page(this).me(), to)
}
unsafe extern "win64" fn set_title(this: usize, t: *const u16) -> HResult {
    let t = oleaut32::text(t);
    let e = script(page(this).me(), &format!("document.title = {}", json!(t)));
    page(this).s().title = t;
    e
}
unsafe extern "win64" fn url(this: usize, to: *mut u8) -> HResult {
    location_url(page(this).me(), to)
}
unsafe extern "win64" fn set_url(this: usize, t: *const u16) -> HResult {
    go(page(this), Go { url: address(&oleaut32::text(t)), headers: vec![], body: vec![] })
}
unsafe extern "win64" fn ready_state(this: usize, to: *mut u8) -> HResult {
    let r = page(this).s().ready;
    out_text(to, ["uninitialized", "loading", "loaded", "interactive", "complete"][r.clamp(0, 4) as usize])
}
unsafe extern "win64" fn charset(_: usize, to: *mut u8) -> HResult {
    out_text(to, "utf-8")
}
unsafe extern "win64" fn mime_type(_: usize, to: *mut u8) -> HResult {
    out_text(to, "HTML Document")
}
unsafe extern "win64" fn script_object(_: usize, to: *mut u8) -> HResult {
    missing::<0>();
    fail(to, E_NOTIMPL)
}
/// Die Teile stehen als Feld von VARIANT-Werten bereit und gehören hintereinander in die Seite
unsafe extern "win64" fn write(this: usize, parts: usize) -> HResult {
    append(this, parts, "")
}
unsafe extern "win64" fn writeln(this: usize, parts: usize) -> HResult {
    append(this, parts, "\r\n")
}
unsafe fn append(this: usize, parts: usize, end: &str) -> HResult {
    let Some(t) = oleaut32::texts(parts) else { return E_INVALIDARG };
    script(page(this).me(), &format!("document.write({})", json!(t.concat() + end)))
}

/// Das Objekt, das das Programm seinen Seiten als `window.external` anbietet
unsafe fn external_object(c: &Control) -> Option<Ref> {
    let (own, site) = {
        let s = c.s();
        (s.handler.clone(), s.site.clone())
    };
    let handler = own.or_else(|| site?.query(&IUI_HANDLER))?;
    let b = Block::new(8);
    let e = comrest::method(handler.ptr(), 15, &[b.at(0) as usize]) as i32; // GetExternal
    let p = wow::get_ptr(b.at(0));
    (e >= 0 && p != 0).then(|| Ref::adopt(p))
}
/// Nummer eines Namens (IDispatch::GetIDsOfNames)
unsafe fn id_of(obj: &Ref, name: &str) -> Option<i32> {
    let b = Block::new(32 + 2 * (name.encode_utf16().count() + 1));
    let text = b.at(32) as *mut u16;
    name.encode_utf16().enumerate().for_each(|(i, c)| text.add(i).write_unaligned(c));
    wow::put_ptr(b.at(16), text as usize);
    let e = comrest::method(obj.ptr(), 5, &[b.at(0) as usize, b.at(16) as usize, 1, 0x409, b.at(24) as usize]) as i32;
    (e >= 0).then(|| (b.at(24) as *const i32).read_unaligned())
}

/// Ein Aufruf aus der Seite: `{what: has|get|set|call, name, args}`; die Antwort trägt `value` oder `error`
pub unsafe fn external(c: &Control, call: &Value) -> Value {
    let (what, name) = (call["what"].as_str().unwrap_or_default(), call["name"].as_str().unwrap_or_default());
    trace("window.external", &format!("{what} {name}"));
    let target = external_object(c).and_then(|o| id_of(&o, name).map(|id| (o, id)));
    if what == "has" {
        return json!({ "value": target.is_some() });
    }
    let Some((obj, id)) = target else { return json!({ "error": format!("{name} is not available") }) };
    let none = vec![];
    let args = call["args"].as_array().unwrap_or(&none);
    let size = variant_bytes();
    let b = Block::new((args.len() + 1) * size);
    let result = b.at(args.len() * size);
    for (i, a) in args.iter().rev().enumerate() {
        put_json(b.at(i * size), a);
    }
    let (how, named) = match what {
        "get" => (events::PROPERTY_GET, 0),
        "set" => (events::PROPERTY_PUT, 1),
        _ => (events::METHOD, 0),
    };
    let e = events::invoke(obj.ptr(), id, how, b.at(0), args.len(), named, (what != "set").then_some(result));
    let value = to_json(result);
    for i in 0..=args.len() {
        oleaut32::VariantClear(b.at(i * size));
    }
    if e < 0 {
        return json!({ "error": format!("{name}: 0x{:08X}", e as u32) });
    }
    json!({ "value": value })
}
unsafe fn put_json(v: *mut u8, j: &Value) {
    let text;
    let p = match j {
        Value::Null => Plain::Null,
        Value::Bool(b) => Plain::Bool(*b),
        Value::Number(n) => match n.as_i64().and_then(|i| i32::try_from(i).ok()) {
            Some(i) => Plain::Int(i),
            None => Plain::Real(n.as_f64().unwrap_or_default()),
        },
        Value::String(s) => Plain::Text(s),
        // Felder und Objekte bräuchten IDispatchEx: als JSON-Text übergeben
        _ => {
            text = j.to_string();
            Plain::Text(&text)
        }
    };
    put_plain(v, p);
}
unsafe fn to_json(v: *const u8) -> Value {
    match scalar(v) {
        Some(Scalar::Bool(b)) => json!(b),
        Some(Scalar::Number(n)) if n.fract() == 0.0 && n.abs() < 9e15 => json!(n as i64),
        Some(Scalar::Number(n)) => json!(n),
        None => match given(v) {
            Given::Text(t) => json!(t),
            _ => Value::Null,
        },
    }
}
