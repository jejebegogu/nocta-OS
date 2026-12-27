//! msxml6.dll: XML-Dokumente als Baum (IXMLDOMDocument3) mit XPath.
#![allow(non_snake_case)]
//!
//! Quellen: Microsoft-Dokumentation „MSXML“ (DOM-Referenz, `setProperty`, „XML Error Messages“), W3C „Document Object
//! Model (Core) Level 1“; Reihenfolge der Methoden, Kennungen und Fehlerzahlen aus den Windows-Metadaten von Microsoft.
//!
//! Der Baum steht in [`tree`], die Suche in [`xpath`], Umwandlungen in [`xslt`] und [`processor`], Schemas in [`xsd`] und
//! [`schemas`]. Laden geschieht immer sofort, auch mit `async`. Entitäten, Adressen im Netz, SAX und Aufrufe über Namen
//! fehlen (KI-PE-084).

mod processor;
mod schemas;
pub(crate) mod tree;
mod xpath;
mod xsd;
mod xslt;

use super::crypt32::{b64_decode, b64_encode};
use super::dispatch::dual;
use super::gfx::com::*;
use super::oleaut32::{self, given, put_plain, Given, Plain};
use super::wstr_len;
use super::{comrest, heap, xmllite};
use crate::wow;
use std::sync::{Arc, Mutex, MutexGuard};
use tree::{Fault, Id, Kind, Rules, Tree, ROOT};

/// Fassung für x86: Ein VARIANT als Wert sind dort vier Worte auf dem Stapel, bei x64 ein Zeiger.
macro_rules! words {
    ($v:vis $name:ident = $f:ident($($a:ident: $t:ty,)* * $(, $b:ident: $u:ty)*)) => {
        $v unsafe extern "win64" fn $name(this: usize, $($a: $t,)* w0: u32, w1: u32, w2: u32, w3: u32 $(, $b: $u)*) -> HResult {
            $f(this, $($a,)* [w0, w1, w2, w3].as_ptr() as *const u8 $(, $b)*)
        }
    };
}
use words;
/// Schnittstelle auf IDispatch mit eigenen Fassungen mancher Methoden für x86
macro_rules! both {
    ($x64:ident, $x86:ident, [$($iid:expr),*], { $($f:expr => $a:literal $(, $g:expr => $b:literal)?;)* }) => {
        super::dual!($x64, [$($iid),*], { $($f => $a,)* });
        super::both!(@x86 $x86, [$($iid),*], [] $($f => $a $(, $g => $b)?;)*);
    };
    (@x86 $x86:ident, [$($iid:expr),*], [$($done:tt)*]) => { super::dual!($x86, [$($iid),*], { $($done)* }); };
    (@x86 $x86:ident, $iids:tt, [$($done:tt)*] $f:expr => $a:literal; $($rest:tt)*) => {
        super::both!(@x86 $x86, $iids, [$($done)* $f => $a,] $($rest)*);
    };
    (@x86 $x86:ident, $iids:tt, [$($done:tt)*] $f:expr => $a:literal, $g:expr => $b:literal; $($rest:tt)*) => {
        super::both!(@x86 $x86, $iids, [$($done)* $g => $b,] $($rest)*);
    };
}
use both;

const CLSID_DOCUMENT: Iid = guid(0x88d9_6a05, 0xf192, 0x11d4, 0xa65f_0040_9632_51e5);
const CLSID_FREE_DOCUMENT: Iid = guid(0x88d9_6a06, 0xf192, 0x11d4, 0xa65f_0040_9632_51e5);
const CLSID_SCHEMAS: Iid = guid(0x88d9_6a07, 0xf192, 0x11d4, 0xa65f_0040_9632_51e5);
const CLSID_TEMPLATE: Iid = guid(0x88d9_6a08, 0xf192, 0x11d4, 0xa65f_0040_9632_51e5);
/// Klassen mit ihren Namen, wie sie auch in der Registry stehen
pub const CLASSES: [(Iid, &str); 4] = [
    (CLSID_DOCUMENT, "Msxml2.DOMDocument.6.0"),
    (CLSID_FREE_DOCUMENT, "Msxml2.FreeThreadedDOMDocument.6.0"),
    (CLSID_SCHEMAS, "Msxml2.XMLSchemaCache.6.0"),
    (CLSID_TEMPLATE, "Msxml2.XSLTemplate.6.0"),
];

const fn dom(first: u32) -> Iid {
    guid(first, 0x7b36, 0x11d2, 0xb20e_00c0_4f98_3e60)
}
const INODE: Iid = dom(0x2933_bf80);
const IDOCUMENT: Iid = dom(0x2933_bf81);
const ILIST: Iid = dom(0x2933_bf82);
const IMAP: Iid = dom(0x2933_bf83);
const ICHARACTERS: Iid = dom(0x2933_bf84);
const IATTRIBUTE: Iid = dom(0x2933_bf85);
const IELEMENT: Iid = dom(0x2933_bf86);
const ITEXT: Iid = dom(0x2933_bf87);
const ICOMMENT: Iid = dom(0x2933_bf88);
const IINSTRUCTION: Iid = dom(0x2933_bf89);
const ICDATA: Iid = dom(0x2933_bf8a);
const IDOCUMENTTYPE: Iid = dom(0x2933_bf8b);
const IIMPLEMENTATION: Iid = dom(0x2933_bf8f);
const IDOCUMENT2: Iid = dom(0x2933_bf95);
const IDOCUMENT3: Iid = dom(0x2933_bf96);
const IFRAGMENT: Iid = guid(0x3efa_a413, 0x272f, 0x11d2, 0x836f_0000_f87a_7782);
const IPARSEERROR: Iid = guid(0x3efa_a426, 0x272f, 0x11d2, 0x836f_0000_f87a_7782);

const ICLASSFACTORY: Iid = guid(1, 0, 0, 0xc000_0000_0000_0046);

const E_ACCESSDENIED: HResult = 0x8007_0005_u32 as i32;
const INET_E_OBJECT_NOT_FOUND: HResult = 0x800C_0006_u32 as i32;
const XML_E_UNDECLARED_PREFIX: HResult = 0xC00C_E01D_u32 as i32;
const DATATYPES: &str = "urn:schemas-microsoft-com:datatypes";
/// So tief dürfen Elemente höchstens stehen, auch wenn das Programm mehr oder „beliebig“ verlangt
const DEEPEST: u32 = 4096;

// ---- Inhalt ------------------------------------------------------------------------------------------------

struct State {
    tree: Tree,
    asynchronous: bool,
    validate: bool,
    resolve: bool,
    keep_space: bool,
    /// Woher das Dokument kommt; leer nach loadXML
    url: String,
    fault: Option<Fault>,
    /// Text der Eigenschaft SelectionNamespaces und was darin steht
    selection: (String, Vec<(String, String)>),
    prohibit_dtd: bool,
    max_depth: u32,
    schemas: Option<schemas::Schemas>,
}
type Shared = Arc<Mutex<State>>;

/// Ein Knoten, wie ihn das Programm hält. Das Dokument selbst ist der Knoten [`ROOT`].
struct NodeObject {
    /// Zieht der Knoten in ein anderes Dokument um, zeigt dieses Objekt danach dorthin
    place: Mutex<(Shared, Id)>,
    kind: Kind,
}
unsafe fn place(this: usize) -> (Shared, Id) {
    data::<NodeObject>(this).place.lock().unwrap().clone()
}
fn lock(s: &Shared) -> MutexGuard<'_, State> {
    s.lock().unwrap()
}
/// Mit dem Baum arbeiten. Darin darf nichts aufgerufen werden, was dem Programm gehört.
unsafe fn with<R>(this: usize, f: impl FnOnce(&mut State, Id) -> R) -> R {
    let (s, id) = place(this);
    let r = f(&mut lock(&s), id);
    r
}
fn node_object(s: &Shared, id: Id) -> usize {
    let kind = lock(s).tree[id].kind;
    new(NodeObject { place: Mutex::new((s.clone(), id)), kind })
}
/// Knoten herausgeben; ohne einen S_FALSE und NULL
unsafe fn give_node(out: *mut u8, s: &Shared, id: Option<Id>) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let Some(id) = id else { return fail(out, S_FALSE) };
    wow::put_ptr(out, node_object(s, id));
    S_OK
}
/// Knoten nach einer Suche im Baum herausgeben
unsafe fn give_found(this: usize, out: *mut u8, f: impl FnOnce(&Tree, Id) -> Option<Id>) -> HResult {
    let (s, id) = place(this);
    let found = f(&lock(&s).tree, id);
    give_node(out, &s, found)
}

impl State {
    fn new() -> State {
        State {
            tree: Tree::new(),
            asynchronous: true,
            validate: true,
            resolve: false,
            keep_space: false,
            url: String::new(),
            fault: None,
            selection: Default::default(),
            prohibit_dtd: true,
            max_depth: 256,
            schemas: None,
        }
    }
    /// Neuen Inhalt übernehmen; ob es ging, steht danach in `fault`
    fn load(&mut self, source: Result<String, i32>, url: String) {
        let max_depth = if self.max_depth == 0 { DEEPEST } else { self.max_depth.min(DEEPEST) };
        let rules = Rules { keep_space: self.keep_space, dtd: !self.prohibit_dtd, max_depth };
        let place = |code| Fault { code, line: 0, column: 0, position: 0, source: String::new(), reason: None };
        let r = match source {
            Ok(text) => self.tree.parse(&text, &rules).map_err(|mut f| {
                let first = f.code as u32;
                f.code = msxml_error(f.code);
                // XmlLite nennt beides „Wurzelelement“ und Text außerhalb nur „Syntax“
                if first == 0xC00C_EE3A && !f.source.trim().is_empty() {
                    f.code = 0xC00C_E555_u32 as i32;
                } else if first == 0xC00C_EE2D {
                    f.code = 0xC00C_E556_u32 as i32;
                }
                f
            }),
            Err(code) => self.tree.parse("", &rules).or(Err(place(msxml_error(code)))),
        };
        self.url = url;
        self.fault = r.err();
        // validateOnParse: gilt nur für Dokumente, zu denen es ein Schema gibt
        if let (None, true, Some(set)) = (&self.fault, self.validate, &self.schemas) {
            match schemas::check(&self.tree, ROOT, set) {
                Ok(f) => self.fault = f.filter(|f| f.code != xsd::NO_SCHEMA as i32),
                Err(code) => self.fault = Some(place(code)),
            }
            if self.fault.is_some() {
                self.tree.parse("", &rules).ok();
            }
        }
        if let Some(f) = &self.fault {
            let part: String = f.source.trim().chars().take(120).collect();
            eprintln!("nocta-pe: MSXML: {} ({:#010x}, Zeile {}, Spalte {}): {part}", reason(f).trim(), f.code, f.line, f.column);
        }
    }
}

pub unsafe fn create(class: &Iid, iid: *const Iid, out: *mut u8) -> HResult {
    match *class {
        CLSID_SCHEMAS => give_as(iid, out, schemas::Cache::new()),
        CLSID_TEMPLATE => give_as(iid, out, processor::Template::default()),
        _ => {
            let doc = Ref::adopt(node_object(&Arc::new(Mutex::new(State::new())), ROOT));
            qi(doc.ptr(), iid, out)
        }
    }
}

// ---- Argumente ---------------------------------------------------------------------------------------------

unsafe fn put_bool(out: *mut i16, v: bool) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(-(v as i16)); // VARIANT_TRUE ist -1
    S_OK
}
unsafe fn put_long(out: *mut i32, v: i32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(v);
    S_OK
}
unsafe fn put_text(out: *mut u8, s: &str) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    wow::put_ptr(out, oleaut32::bstr(s));
    S_OK
}
/// Text, den es nicht geben muss: ohne ihn S_FALSE und NULL
unsafe fn put_optional(out: *mut u8, s: Option<String>) -> HResult {
    match s.filter(|s| !s.is_empty()) {
        Some(s) => put_text(out, &s),
        None => fail(out, if out.is_null() { E_INVALIDARG } else { S_FALSE }),
    }
}
/// Eingehender Text bis zur Null. Erlaubt wäre nur ein BSTR, viele Programme (auch der Installer von Office)
/// übergeben aber gewöhnlichen Text ohne Längenfeld davor.
unsafe fn text(p: *const u16) -> String {
    let n = if p.is_null() { 0 } else { wstr_len(p) };
    String::from_utf16_lossy(if n == 0 { &[] } else { std::slice::from_raw_parts(p, n) })
}
fn missing(what: &'static str) -> HResult {
    if first_time(what) {
        eprintln!("nocta-pe: MSXML: {what} gibt es noch nicht (KI-PE-084)");
    }
    E_NOTIMPL
}
/// Schnittstelle, die auf IXMLDOMNode aufbaut, für x64 und x86
macro_rules! node_interface {
    ($x64:ident, $x86:ident, [$($iid:expr),*], { $($f:expr => $a:literal $(, $g:expr => $b:literal)?;)* }) => {
        node_interface!(@all $x64, [$($iid),*], { $($f => $a,)* }, set_value => b"ww", insert_before => b"wwww",
            set_typed => b"ww", processor::transform_to => b"www");
        node_interface!(@all $x86, [$($iid),*], { $(node_interface!(@f $f $(, $g)?) => (node_interface!(@s $a $(, $b)?)),)* },
            set_value86 => b"wwwww", insert_before86 => b"wwwwwww", set_typed86 => b"wwwww", processor::transform_to86 => b"wwwwww");
    };
    (@f $f:expr) => { $f };
    (@f $f:expr, $g:expr) => { $g };
    (@s $a:expr) => { $a };
    (@s $a:expr, $b:expr) => { $b };
    (@all $name:ident, [$($iid:expr),*], { $($f:expr => $a:expr,)* }, $v:expr => $vs:expr, $i:expr => $is:expr,
        $t:expr => $ts:expr, $o:expr => $os:expr) => {
        static $name: Interface = Interface {
            methods: &[
                qi as *const (), add as *const (), rel as *const (),
                super::dispatch::type_info_count as *const (), super::dispatch::type_info as *const (),
                super::dispatch::ids_of_names as *const (), super::dispatch::invoke as *const (),
                node_name as *const (), value as *const (), $v as *const (), node_type as *const (), parent as *const (),
                child_nodes as *const (), first_child as *const (), last_child as *const (), previous as *const (),
                following as *const (), attributes as *const (), $i as *const (), replace_child as *const (),
                remove_child as *const (), append_child as *const (), has_children as *const (), owner as *const (),
                clone_node as *const (), type_name as *const (), get_text as *const (), set_text as *const (),
                specified as *const (), definition as *const (), typed as *const (), $t as *const (),
                data_type as *const (), set_data_type as *const (), xml as *const (), processor::transform as *const (),
                select_nodes as *const (), select_single as *const (), parsed as *const (), namespace_uri as *const (),
                prefix as *const (), base_name as *const (), $o as *const (),
                $($f as *const (),)*
            ],
            sigs: &[
                b"www", b"w", b"w", b"ww", b"wwww", b"wwwwww", b"wwwwwwwww",
                b"ww", b"ww", $vs, b"ww", b"ww", b"ww", b"ww", b"ww", b"ww", b"ww", b"ww", $is, b"wwww", b"www", b"www", b"ww", b"ww",
                b"www", b"ww", b"ww", b"ww", b"ww", b"ww", b"ww", $ts, b"ww", b"ww", b"ww", b"www", b"www", b"www", b"ww", b"ww",
                b"ww", b"ww", $os, $($a,)*
            ],
            iids: &[INODE, $($iid,)* super::dispatch::IDISPATCH],
        };
    };
}

node_interface!(FRAGMENT, FRAGMENT86, [IFRAGMENT], {});
node_interface!(ATTRIBUTE, ATTRIBUTE86, [IATTRIBUTE], {
    node_name => b"ww"; value => b"ww"; set_value => b"ww", set_value86 => b"wwwww";
});
node_interface!(ELEMENT, ELEMENT86, [IELEMENT], {
    node_name => b"ww"; get_attribute => b"www"; set_attribute => b"www", set_attribute86 => b"wwwwww"; remove_attribute => b"ww";
    attribute_node => b"www"; set_attribute_node => b"www"; remove_attribute_node => b"www"; by_tag => b"www"; normalize => b"w";
});
node_interface!(TEXT, TEXT86, [ICHARACTERS, ITEXT], {
    characters => b"ww"; set_characters => b"ww"; length => b"ww"; substring => b"wwww"; append_data => b"ww";
    insert_data => b"www"; delete_data => b"www"; replace_data => b"wwww"; split => b"www";
});
node_interface!(CDATA, CDATA86, [ICHARACTERS, ITEXT, ICDATA], {
    characters => b"ww"; set_characters => b"ww"; length => b"ww"; substring => b"wwww"; append_data => b"ww";
    insert_data => b"www"; delete_data => b"www"; replace_data => b"wwww"; split => b"www";
});
node_interface!(COMMENT, COMMENT86, [ICHARACTERS, ICOMMENT], {
    characters => b"ww"; set_characters => b"ww"; length => b"ww"; substring => b"wwww"; append_data => b"ww";
    insert_data => b"www"; delete_data => b"www"; replace_data => b"wwww";
});
node_interface!(INSTRUCTION, INSTRUCTION86, [IINSTRUCTION], { node_name => b"ww"; characters => b"ww"; set_characters => b"ww"; });
node_interface!(DOCUMENTTYPE, DOCUMENTTYPE86, [IDOCUMENTTYPE], { node_name => b"ww"; nothing => b"ww"; nothing => b"ww"; });
node_interface!(DOCUMENT, DOCUMENT86, [IDOCUMENT, IDOCUMENT2, IDOCUMENT3], {
    document_type => b"ww"; implementation => b"ww"; document_element => b"ww"; set_document_element => b"ww";
    create_element => b"www"; create_fragment => b"ww"; create_text => b"www"; create_comment => b"www"; create_cdata => b"www";
    create_instruction => b"wwww"; create_attribute => b"www"; create_reference => b"www"; by_tag => b"www";
    create_node => b"wwwww", create_node86 => b"wwwwwwww"; node_from_id => b"www"; load => b"www", load86 => b"wwwwww";
    ready_state => b"ww"; parse_error => b"ww"; url => b"ww"; get_async => b"ww"; set_async => b"ww"; abort => b"w";
    load_xml => b"www"; save => b"ww", save86 => b"wwwww"; get_validate => b"ww"; set_validate => b"ww"; get_resolve => b"ww";
    set_resolve => b"ww"; get_space => b"ww"; set_space => b"ww"; on_ready => b"ww", on_ready86 => b"wwwww";
    on_data => b"ww", on_data86 => b"wwwww"; on_transform => b"ww", on_transform86 => b"wwwww";
    namespaces => b"ww"; schemas::schemas => b"ww"; schemas::set_schemas => b"ww", schemas::set_schemas86 => b"wwwww"; schemas::validate => b"ww";
    set_property => b"www", set_property86 => b"wwwwww"; get_property => b"www"; schemas::validate_node => b"www"; import_node => b"wwww";
});

impl Class for NodeObject {
    fn interfaces(&self) -> &'static [&'static Interface] {
        macro_rules! pick {
            ($x64:ident, $x86:ident) => {
                if wow::active() {
                    const { &[&$x86] }
                } else {
                    const { &[&$x64] }
                }
            };
        }
        match self.kind {
            Kind::Element => pick!(ELEMENT, ELEMENT86),
            Kind::Attribute => pick!(ATTRIBUTE, ATTRIBUTE86),
            Kind::Text => pick!(TEXT, TEXT86),
            Kind::CData => pick!(CDATA, CDATA86),
            Kind::Instruction => pick!(INSTRUCTION, INSTRUCTION86),
            Kind::Comment => pick!(COMMENT, COMMENT86),
            Kind::Document => pick!(DOCUMENT, DOCUMENT86),
            Kind::DocumentType => pick!(DOCUMENTTYPE, DOCUMENTTYPE86),
            Kind::Fragment => pick!(FRAGMENT, FRAGMENT86),
        }
    }
}

// ---- IXMLDOMNode -------------------------------------------------------------------------------------------

unsafe extern "win64" fn node_name(this: usize, out: *mut u8) -> HResult {
    let name = with(this, |s, id| match s.tree[id].kind {
        Kind::Text => "#text".into(),
        Kind::CData => "#cdata-section".into(),
        Kind::Comment => "#comment".into(),
        Kind::Document => "#document".into(),
        Kind::Fragment => "#document-fragment".into(),
        _ => s.tree[id].name.clone(),
    });
    put_text(out, &name)
}
/// Hat diese Art einen eigenen Wert?
fn valued(kind: Kind) -> bool {
    matches!(kind, Kind::Attribute | Kind::Text | Kind::CData | Kind::Comment | Kind::Instruction)
}
unsafe extern "win64" fn value(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    match with(this, |s, id| valued(s.tree[id].kind).then(|| s.tree[id].value.clone())) {
        Some(v) => put_plain(out, Plain::Text(&v)),
        None => {
            put_plain(out, Plain::Null);
            S_FALSE
        }
    }
}
unsafe extern "win64" fn set_value(this: usize, v: *const u8) -> HResult {
    let v = match given(v) {
        Given::Text(v) => v,
        Given::Nothing => String::new(),
        _ => return E_INVALIDARG,
    };
    with(this, |s, id| {
        if !valued(s.tree[id].kind) {
            return E_FAIL;
        }
        s.tree[id].value = v;
        S_OK
    })
}
words!(set_value86 = set_value(*));
unsafe extern "win64" fn node_type(this: usize, out: *mut i32) -> HResult {
    put_long(out, data::<NodeObject>(this).kind as i32)
}
unsafe extern "win64" fn type_name(this: usize, out: *mut u8) -> HResult {
    let name = match data::<NodeObject>(this).kind {
        Kind::Element => "element",
        Kind::Attribute => "attribute",
        Kind::Text => "text",
        Kind::CData => "cdatasection",
        Kind::Instruction => "processinginstruction",
        Kind::Comment => "comment",
        Kind::Document => "document",
        Kind::DocumentType => "documenttype",
        Kind::Fragment => "documentfragment",
    };
    put_text(out, name)
}
unsafe extern "win64" fn parent(this: usize, out: *mut u8) -> HResult {
    // Ein Attribut hat im DOM keinen Elternknoten
    give_found(this, out, |t, id| t[id].parent.filter(|_| t[id].kind != Kind::Attribute))
}
unsafe extern "win64" fn child_nodes(this: usize, out: *mut u8) -> HResult {
    let (s, id) = place(this);
    give(out, List { doc: s, of: Of::Children(id), at: Mutex::new(0) })
}
unsafe extern "win64" fn first_child(this: usize, out: *mut u8) -> HResult {
    give_found(this, out, |t, id| t[id].children.first().copied())
}
unsafe extern "win64" fn last_child(this: usize, out: *mut u8) -> HResult {
    give_found(this, out, |t, id| t[id].children.last().copied())
}
unsafe extern "win64" fn previous(this: usize, out: *mut u8) -> HResult {
    give_found(this, out, |t, id| t.sibling(id, -1))
}
unsafe extern "win64" fn following(this: usize, out: *mut u8) -> HResult {
    give_found(this, out, |t, id| t.sibling(id, 1))
}
unsafe extern "win64" fn attributes(this: usize, out: *mut u8) -> HResult {
    let (s, id) = place(this);
    if out.is_null() {
        return E_INVALIDARG;
    }
    if data::<NodeObject>(this).kind != Kind::Element {
        return fail(out, S_FALSE);
    }
    give(out, Map { doc: s, element: id, at: Mutex::new(0) })
}
unsafe extern "win64" fn has_children(this: usize, out: *mut i16) -> HResult {
    let any = with(this, |s, id| !s.tree[id].children.is_empty());
    let r = put_bool(out, any);
    if r == S_OK && !any {
        S_FALSE
    } else {
        r
    }
}
unsafe extern "win64" fn owner(this: usize, out: *mut u8) -> HResult {
    let (s, id) = place(this);
    give_node(out, &s, (id != ROOT).then_some(ROOT))
}

/// Fremden Knoten in das Dokument von `s` holen: ein eigener bleibt, einer aus einem anderen Dokument zieht um.
unsafe fn adopt(p: usize, s: &Shared) -> Result<Id, HResult> {
    let node = ours::<NodeObject>(p).ok_or(E_INVALIDARG)?;
    let mut place = node.place.lock().unwrap();
    if Arc::ptr_eq(&place.0, s) {
        return Ok(place.1);
    }
    if node.kind == Kind::Document {
        return Err(E_INVALIDARG);
    }
    let list = {
        let mut from = lock(&place.0);
        let list = from.tree.export(place.1, true);
        from.tree.detach(place.1);
        list
    };
    let id = lock(s).tree.import(&list);
    *place = (s.clone(), id);
    Ok(id)
}
/// Auf ein Ergebnis hin den übergebenen Knoten mit einem Verweis mehr zurückgeben
unsafe fn echo(out: *mut u8, p: usize, done: bool) -> HResult {
    if !done {
        return fail(out, E_FAIL);
    }
    if !out.is_null() {
        wow::put_ptr(out, Ref::new(p).into_raw());
    }
    S_OK
}
unsafe fn put_in(this: usize, child: usize, before: Option<Id>, out: *mut u8) -> HResult {
    let (s, id) = place(this);
    match adopt(child, &s) {
        Ok(c) => {
            let done = lock(&s).tree.insert(id, c, before);
            echo(out, child, done)
        }
        Err(e) => fail(out, e),
    }
}
/// Knoten desselben Dokuments
unsafe fn same_document(p: usize, s: &Shared) -> Option<Id> {
    let (other, id) = ours::<NodeObject>(p)?.place.lock().unwrap().clone();
    Arc::ptr_eq(&other, s).then_some(id)
}
unsafe extern "win64" fn insert_before(this: usize, child: usize, before: *const u8, out: *mut u8) -> HResult {
    let before = match given(before) {
        Given::Nothing => None,
        Given::Object(p) => {
            // Im VARIANT steht meist IDispatch, manchmal IUnknown; beides ist bei Nocta derselbe Zeiger
            let Some(id) = same_document(p, &place(this).0) else { return fail(out, E_INVALIDARG) };
            Some(id)
        }
        _ => return fail(out, E_INVALIDARG),
    };
    put_in(this, child, before, out)
}
words!(insert_before86 = insert_before(child: usize, *, out: *mut u8));
unsafe extern "win64" fn append_child(this: usize, child: usize, out: *mut u8) -> HResult {
    put_in(this, child, None, out)
}
unsafe extern "win64" fn replace_child(this: usize, new: usize, old: usize, out: *mut u8) -> HResult {
    let (s, id) = place(this);
    let Some(o) = same_document(old, &s) else { return fail(out, E_INVALIDARG) };
    if new == 0 {
        return remove_child(this, old, out);
    }
    match adopt(new, &s) {
        Ok(n) => {
            let done = lock(&s).tree.replace(id, n, o);
            echo(out, old, done)
        }
        Err(e) => fail(out, e),
    }
}
unsafe extern "win64" fn remove_child(this: usize, child: usize, out: *mut u8) -> HResult {
    let (s, id) = place(this);
    let Some(c) = same_document(child, &s) else { return fail(out, E_INVALIDARG) };
    let is_child = {
        let t = &mut lock(&s).tree;
        let is_child = t[id].children.contains(&c);
        if is_child {
            t.detach(c);
        }
        is_child
    };
    if is_child {
        echo(out, child, true)
    } else {
        fail(out, E_INVALIDARG)
    }
}
unsafe extern "win64" fn clone_node(this: usize, deep: i16, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (s, id) = place(this);
    if id != ROOT {
        let copy = lock(&s).tree.copy(id, deep != 0);
        return give_node(out, &s, Some(copy));
    }
    // Die Kopie eines Dokuments ist ein eigenes Dokument
    let state = {
        let s = lock(&s);
        let mut tree = Tree::new();
        if deep != 0 {
            for &c in &s.tree[ROOT].children {
                let c = tree.import(&s.tree.export(c, true));
                tree.insert(ROOT, c, None);
            }
        }
        State { tree, url: s.url.clone(), fault: None, selection: s.selection.clone(), schemas: s.schemas.clone(), ..*s }
    };
    wow::put_ptr(out, node_object(&Arc::new(Mutex::new(state)), ROOT));
    S_OK
}
unsafe extern "win64" fn get_text(this: usize, out: *mut u8) -> HResult {
    let s = with(this, |s, id| {
        let all = s.tree.string(id);
        let whole = s.keep_space || valued(s.tree[id].kind);
        if whole {
            all
        } else {
            all.trim_matches([' ', '\t', '\n', '\r']).to_string()
        }
    });
    put_text(out, &s)
}
unsafe extern "win64" fn set_text(this: usize, v: *const u16) -> HResult {
    let v = text(v);
    with(this, |s, id| {
        match s.tree[id].kind {
            Kind::Element | Kind::Fragment => s.tree.set_text(id, &v),
            k if valued(k) => s.tree[id].value = v,
            _ => return E_FAIL,
        }
        S_OK
    })
}
unsafe extern "win64" fn specified(_: usize, out: *mut i16) -> HResult {
    put_bool(out, true) // Vorgaben aus einer Dokumentbeschreibung gibt es nicht
}
unsafe extern "win64" fn definition(_: usize, out: *mut u8) -> HResult {
    fail(out, if out.is_null() { E_INVALIDARG } else { S_FALSE })
}
unsafe extern "win64" fn parsed(_: usize, out: *mut i16) -> HResult {
    put_bool(out, true)
}
unsafe extern "win64" fn xml(this: usize, out: *mut u8) -> HResult {
    let s = with(this, |s, id| s.tree.xml(id, false));
    put_text(out, &s)
}
unsafe extern "win64" fn namespace_uri(this: usize, out: *mut u8) -> HResult {
    put_optional(out, with(this, |s, id| Some(s.tree[id].uri.clone())))
}
unsafe extern "win64" fn prefix(this: usize, out: *mut u8) -> HResult {
    put_optional(out, with(this, |s, id| Some(s.tree[id].prefix().to_string())))
}
unsafe extern "win64" fn base_name(this: usize, out: *mut u8) -> HResult {
    put_optional(out, with(this, |s, id| Some(s.tree[id].local().to_string())))
}

unsafe fn select(this: usize, query: *const u16) -> Result<(Shared, Vec<Id>), HResult> {
    let (s, id) = place(this);
    let query = text(query);
    let found = {
        let s = lock(&s);
        xpath::select(&s.tree, id, &query, &s.selection.1)
    };
    if found.is_none() && std::env::var_os("NOCTA_PE_TRACE").is_some() {
        eprintln!("nocta-pe: MSXML: XPath nicht verstanden: {query}");
    }
    found.map(|f| (s, f)).ok_or(E_FAIL)
}
unsafe extern "win64" fn select_nodes(this: usize, query: *const u16, out: *mut u8) -> HResult {
    if query.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    match select(this, query) {
        Ok((doc, list)) => give(out, List { doc, of: Of::Fixed(list), at: Mutex::new(0) }),
        Err(e) => fail(out, e),
    }
}
unsafe extern "win64" fn select_single(this: usize, query: *const u16, out: *mut u8) -> HResult {
    if query.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    match select(this, query) {
        Ok((s, list)) => give_node(out, &s, list.first().copied()),
        Err(e) => fail(out, e),
    }
}

// Datentypen: dt:dt am Element nennt die Form, in der ein Wert als Text dasteht
fn type_of(t: &Tree, id: Id) -> Option<String> {
    (t[id].kind == Kind::Element).then(|| t.attribute(id, "dt", DATATYPES)).flatten().map(|a| t[a].value.clone())
}
unsafe extern "win64" fn data_type(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    match with(this, |s, id| type_of(&s.tree, id)) {
        Some(t) => put_plain(out, Plain::Text(&t)),
        None => {
            put_plain(out, Plain::Null);
            S_FALSE
        }
    }
}
unsafe extern "win64" fn set_data_type(this: usize, name: *const u16) -> HResult {
    let name = text(name);
    if !matches!(name.as_str(), "bin.base64" | "bin.hex" | "string") {
        return missing("dataType außer bin.base64, bin.hex und string");
    }
    with(this, |s, id| {
        if s.tree[id].kind != Kind::Element {
            return E_FAIL;
        }
        s.tree.set_attribute(id, "xmlns:dt", xmllite::XMLNS_NS, DATATYPES);
        s.tree.set_attribute(id, "dt:dt", DATATYPES, &name);
        S_OK
    })
}
unsafe extern "win64" fn typed(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (kind, all) = with(this, |s, id| (type_of(&s.tree, id), s.tree.string(id)));
    let bytes = match kind.as_deref() {
        None => return if data::<NodeObject>(this).kind == Kind::Element { put_plain(out, Plain::Text(&all)) } else { value(this, out) },
        Some("bin.base64") => b64_decode(&all),
        Some("bin.hex") => {
            let digits: Option<Vec<u8>> = all.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_digit(16).map(|d| d as u8)).collect();
            digits.filter(|d| d.len() % 2 == 0).map(|d| d.chunks(2).map(|p| p[0] << 4 | p[1]).collect())
        }
        Some("string") => return put_plain(out, Plain::Text(&all)),
        Some(_) => return missing("nodeTypedValue außer bin.base64, bin.hex und string"),
    };
    bytes.map_or(E_FAIL, |b| oleaut32::put_bytes(out, &b))
}
unsafe extern "win64" fn set_typed(this: usize, v: *const u8) -> HResult {
    let kind = with(this, |s, id| type_of(&s.tree, id));
    let text = match (kind.as_deref(), given(v)) {
        (Some("bin.base64"), Given::Bytes(b)) => b64_encode(&b),
        (Some("bin.hex"), Given::Bytes(b)) => b.iter().map(|b| format!("{b:02x}")).collect(),
        (None | Some("string"), Given::Text(t)) => t,
        _ => return E_FAIL,
    };
    with(this, |s, id| {
        match s.tree[id].kind {
            Kind::Element => s.tree.set_text(id, &text),
            k if valued(k) => s.tree[id].value = text,
            _ => return E_FAIL,
        }
        S_OK
    })
}
words!(set_typed86 = set_typed(*));

// ---- Element -----------------------------------------------------------------------------------------------

unsafe extern "win64" fn get_attribute(this: usize, name: *const u16, out: *mut u8) -> HResult {
    if name.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let name = text(name);
    match with(this, |s, id| s.tree.attribute_named(id, &name).map(|a| s.tree[a].value.clone())) {
        Some(v) => put_plain(out, Plain::Text(&v)),
        None => {
            put_plain(out, Plain::Null);
            S_FALSE
        }
    }
}
/// Namensraum für ein Attribut dieses Namens an diesem Element
fn attribute_space(t: &Tree, element: Id, name: &str) -> Option<String> {
    match name.split_once(':') {
        _ if name == "xmlns" => Some(xmllite::XMLNS_NS.into()),
        Some(("xmlns", _)) => Some(xmllite::XMLNS_NS.into()),
        Some((p, _)) => t.namespace(element, p),
        None => Some(String::new()),
    }
}
unsafe extern "win64" fn set_attribute(this: usize, name: *const u16, v: *const u8) -> HResult {
    let name = text(name);
    let v = match given(v) {
        Given::Text(v) => v,
        Given::Nothing => String::new(),
        _ => return E_INVALIDARG,
    };
    if !tree::is_name(&name) {
        return E_FAIL;
    }
    with(this, |s, id| {
        let Some(uri) = attribute_space(&s.tree, id, &name) else { return XML_E_UNDECLARED_PREFIX };
        s.tree.set_attribute(id, &name, &uri, &v);
        S_OK
    })
}
words!(set_attribute86 = set_attribute(name: *const u16, *));
unsafe extern "win64" fn remove_attribute(this: usize, name: *const u16) -> HResult {
    let name = text(name);
    with(this, |s, id| match s.tree.attribute_named(id, &name) {
        Some(a) => {
            s.tree.detach(a);
            S_OK
        }
        None => S_FALSE,
    })
}
unsafe extern "win64" fn attribute_node(this: usize, name: *const u16, out: *mut u8) -> HResult {
    let name = text(name);
    give_found(this, out, |t, id| t.attribute_named(id, &name))
}
/// Attributknoten einsetzen; ein verdrängter gleichen Namens geht an den Aufrufer (nur bei `setAttributeNode`)
unsafe fn insert_attribute(s: &Shared, element: Id, attr: usize) -> Result<Option<Id>, HResult> {
    let a = adopt(attr, s)?;
    let t = &mut lock(s).tree;
    if t[a].kind != Kind::Attribute || t[a].parent.is_some_and(|p| p != element) {
        return Err(E_FAIL);
    }
    let name = t[a].name.clone();
    let old = t.attribute_named(element, &name).filter(|&o| o != a);
    if let Some(o) = old {
        t.detach(o);
    }
    if t[a].parent.is_none() {
        t[a].parent = Some(element);
        t[element].attrs.push(a);
    }
    Ok(old)
}
unsafe extern "win64" fn set_attribute_node(this: usize, attr: usize, out: *mut u8) -> HResult {
    let (s, id) = place(this);
    match insert_attribute(&s, id, attr) {
        Ok(Some(old)) if !out.is_null() => give_node(out, &s, Some(old)),
        Ok(_) => fail(out, S_OK),
        Err(e) => fail(out, e),
    }
}
unsafe extern "win64" fn remove_attribute_node(this: usize, attr: usize, out: *mut u8) -> HResult {
    let (s, id) = place(this);
    let Some(a) = same_document(attr, &s) else { return fail(out, E_INVALIDARG) };
    let mine = {
        let t = &mut lock(&s).tree;
        let mine = t[id].attrs.contains(&a);
        if mine {
            t.detach(a);
        }
        mine
    };
    if mine {
        echo(out, attr, true)
    } else {
        fail(out, E_INVALIDARG)
    }
}
unsafe extern "win64" fn by_tag(this: usize, name: *const u16, out: *mut u8) -> HResult {
    if name.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let (doc, id) = place(this);
    give(out, List { doc, of: Of::Named(id, text(name)), at: Mutex::new(0) })
}
unsafe extern "win64" fn normalize(this: usize) -> HResult {
    with(this, |s, id| s.tree.normalize(id));
    S_OK
}

// ---- Text, Kommentar, Verarbeitungsanweisung ---------------------------------------------------------------

unsafe extern "win64" fn characters(this: usize, out: *mut u8) -> HResult {
    let s = with(this, |s, id| s.tree[id].value.clone());
    put_text(out, &s)
}
unsafe extern "win64" fn set_characters(this: usize, v: *const u16) -> HResult {
    let v = text(v);
    with(this, |s, id| s.tree[id].value = v);
    S_OK
}
/// Stellen und Längen zählen in UTF-16
unsafe fn units(this: usize) -> Vec<u16> {
    with(this, |s, id| s.tree[id].value.encode_utf16().collect())
}
unsafe extern "win64" fn length(this: usize, out: *mut i32) -> HResult {
    put_long(out, units(this).len() as i32)
}
unsafe extern "win64" fn substring(this: usize, from: i32, count: i32, out: *mut u8) -> HResult {
    let all = units(this);
    if out.is_null() || from < 0 || count < 0 || from as usize > all.len() {
        return fail(out, E_INVALIDARG);
    }
    let end = all.len().min(from as usize + count as usize);
    put_text(out, &String::from_utf16_lossy(&all[from as usize..end]))
}
unsafe fn splice(this: usize, from: i32, count: i32, new: &str) -> HResult {
    let mut all = units(this);
    if from < 0 || count < 0 || from as usize > all.len() {
        return E_INVALIDARG;
    }
    let end = all.len().min(from as usize + count as usize);
    all.splice(from as usize..end, new.encode_utf16());
    let s = String::from_utf16_lossy(&all);
    with(this, |state, id| state.tree[id].value = s);
    S_OK
}
unsafe extern "win64" fn append_data(this: usize, v: *const u16) -> HResult {
    let v = text(v);
    with(this, |s, id| s.tree[id].value.push_str(&v));
    S_OK
}
unsafe extern "win64" fn insert_data(this: usize, at: i32, v: *const u16) -> HResult {
    splice(this, at, 0, &text(v))
}
unsafe extern "win64" fn delete_data(this: usize, at: i32, count: i32) -> HResult {
    splice(this, at, count, "")
}
unsafe extern "win64" fn replace_data(this: usize, at: i32, count: i32, v: *const u16) -> HResult {
    splice(this, at, count, &text(v))
}
unsafe extern "win64" fn split(this: usize, at: i32, out: *mut u8) -> HResult {
    let all = units(this);
    if out.is_null() || at < 0 || at as usize > all.len() {
        return fail(out, E_INVALIDARG);
    }
    let (s, id) = place(this);
    let (left, right) = all.split_at(at as usize);
    let new = {
        let t = &mut lock(&s).tree;
        let new = t.add(t[id].kind, "", "", &String::from_utf16_lossy(right));
        t[id].value = String::from_utf16_lossy(left);
        if let Some(p) = t[id].parent {
            let next = t.sibling(id, 1);
            t.insert(p, new, next);
        }
        new
    };
    give_node(out, &s, Some(new))
}
/// entities, notations und Ähnliches: gibt es nicht
unsafe extern "win64" fn nothing(_: usize, out: *mut u8) -> HResult {
    fail(out, if out.is_null() { E_INVALIDARG } else { S_FALSE })
}

// ---- Dokument ----------------------------------------------------------------------------------------------

unsafe extern "win64" fn document_type(this: usize, out: *mut u8) -> HResult {
    give_found(this, out, |t, _| t[ROOT].children.iter().copied().find(|&c| t[c].kind == Kind::DocumentType))
}
unsafe extern "win64" fn document_element(this: usize, out: *mut u8) -> HResult {
    give_found(this, out, |t, _| t.document_element())
}
unsafe extern "win64" fn set_document_element(this: usize, new: usize) -> HResult {
    let (s, _) = place(this);
    let new = match adopt(new, &s) {
        Ok(n) => n,
        Err(e) => return e,
    };
    let t = &mut lock(&s).tree;
    let done = match t.document_element() {
        _ if t[new].kind != Kind::Element => false,
        Some(old) => t.replace(ROOT, new, old),
        None => t.insert(ROOT, new, None),
    };
    if done {
        S_OK
    } else {
        E_FAIL
    }
}
unsafe fn make(this: usize, out: *mut u8, kind: Kind, name: &str, uri: &str, value: &str) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if matches!(kind, Kind::Element | Kind::Attribute | Kind::Instruction) && !tree::is_name(name) {
        return fail(out, E_FAIL);
    }
    let (s, _) = place(this);
    let id = lock(&s).tree.add(kind, name, uri, value);
    give_node(out, &s, Some(id))
}
/// createElement und createAttribute kennen keinen Namensraum; ein Präfix wäre nicht erklärt
fn plain_space(name: &str) -> Result<&'static str, HResult> {
    match name.split_once(':') {
        _ if name == "xmlns" => Ok(xmllite::XMLNS_NS),
        Some(("xmlns", _)) => Ok(xmllite::XMLNS_NS),
        Some(("xml", _)) => Ok(xmllite::XML_NS),
        Some(_) => Err(XML_E_UNDECLARED_PREFIX),
        None => Ok(""),
    }
}
unsafe fn make_plain(this: usize, out: *mut u8, kind: Kind, name: *const u16) -> HResult {
    let name = text(name);
    match plain_space(&name) {
        Ok(uri) => make(this, out, kind, &name, uri, ""),
        Err(e) => fail(out, e),
    }
}
unsafe extern "win64" fn create_element(this: usize, name: *const u16, out: *mut u8) -> HResult {
    make_plain(this, out, Kind::Element, name)
}
unsafe extern "win64" fn create_attribute(this: usize, name: *const u16, out: *mut u8) -> HResult {
    make_plain(this, out, Kind::Attribute, name)
}
unsafe extern "win64" fn create_fragment(this: usize, out: *mut u8) -> HResult {
    make(this, out, Kind::Fragment, "", "", "")
}
unsafe extern "win64" fn create_text(this: usize, v: *const u16, out: *mut u8) -> HResult {
    make(this, out, Kind::Text, "", "", &text(v))
}
unsafe extern "win64" fn create_comment(this: usize, v: *const u16, out: *mut u8) -> HResult {
    let v = text(v);
    if v.contains("--") || v.ends_with('-') {
        return fail(out, E_FAIL);
    }
    make(this, out, Kind::Comment, "", "", &v)
}
unsafe extern "win64" fn create_cdata(this: usize, v: *const u16, out: *mut u8) -> HResult {
    make(this, out, Kind::CData, "", "", &text(v))
}
unsafe extern "win64" fn create_instruction(this: usize, target: *const u16, v: *const u16, out: *mut u8) -> HResult {
    let v = text(v);
    if v.contains("?>") {
        return fail(out, E_FAIL);
    }
    make(this, out, Kind::Instruction, &text(target), "", &v)
}
unsafe extern "win64" fn create_reference(_: usize, _name: *const u16, out: *mut u8) -> HResult {
    fail(out, missing("createEntityReference"))
}
unsafe extern "win64" fn create_node(this: usize, kind: *const u8, name: *const u16, uri: *const u16, out: *mut u8) -> HResult {
    let Given::Text(kind) = given(kind) else { return fail(out, E_INVALIDARG) };
    let kind = match kind.to_ascii_lowercase().as_str() {
        "1" | "element" => Kind::Element,
        "2" | "attribute" => Kind::Attribute,
        "3" | "text" => Kind::Text,
        "4" | "cdatasection" => Kind::CData,
        "7" | "processinginstruction" => Kind::Instruction,
        "8" | "comment" => Kind::Comment,
        "11" | "documentfragment" => Kind::Fragment,
        _ => return fail(out, E_INVALIDARG),
    };
    let (name, uri) = (text(name), text(uri));
    match kind {
        Kind::Element | Kind::Attribute if !uri.is_empty() => {
            // Ein Attribut in einem Namensraum braucht ein Präfix
            if kind == Kind::Attribute && !name.contains(':') && name != "xmlns" {
                return fail(out, E_FAIL);
            }
            make(this, out, kind, &name, &uri, "")
        }
        Kind::Element | Kind::Attribute => match plain_space(&name) {
            Ok(uri) => make(this, out, kind, &name, uri, ""),
            Err(e) => fail(out, e),
        },
        Kind::Instruction => make(this, out, kind, &name, "", ""),
        _ => make(this, out, kind, "", "", ""),
    }
}
words!(create_node86 = create_node(*, name: *const u16, uri: *const u16, out: *mut u8));
unsafe extern "win64" fn node_from_id(_: usize, _id: *const u16, out: *mut u8) -> HResult {
    fail(out, if out.is_null() { E_INVALIDARG } else { S_FALSE })
}
unsafe extern "win64" fn import_node(this: usize, node: usize, deep: i16, out: *mut u8) -> HResult {
    let Some(n) = ours::<NodeObject>(node).filter(|n| n.kind != Kind::Document) else { return fail(out, E_INVALIDARG) };
    let (from, id) = n.place.lock().unwrap().clone();
    let list = lock(&from).tree.export(id, deep != 0);
    let (s, _) = place(this);
    let copy = lock(&s).tree.import(&list);
    give_node(out, &s, Some(copy))
}

/// Fehlerzahl von MSXML zu der von XmlLite, soweit beide dasselbe meinen (Abstand zu 0xC00CE500)
fn msxml_error(code: i32) -> i32 {
    let at = match code as u32 & 0xFFFF {
        0xEE01 => 0x59, // MX_E_INPUTEND: unerwartetes Ende
        0xEE02 => 0x6E, // MX_E_ENCODING
        0xEE21 => 0x09,
        0xEE22 => 0x0D,
        0xEE23 => 0x0A,
        0xEE24 => 0x02,
        0xEE25 => 0x01,
        0xEE26 => 0x06,
        0xEE28 => 0x1D,
        0xEE2B => 0x08,
        0xEE2C => 0x04,
        0xEE2F => 0x03,
        0xEE3A => 0x58, // Wurzelelement; ein zweites hat eine eigene Zahl, siehe unten
        0xEE3B => 0x6D,
        0xEE3C => 0x54,
        0xEE3E | 0xEE40 => 0x07,
        0xEE62 => 0x1C,
        0xEE65 => return XML_E_UNDECLARED_PREFIX,
        _ => return code,
    };
    (0xC00C_E500_u32 + at) as i32
}
fn reason(fault: &Fault) -> String {
    if let Some(r) = &fault.reason {
        return format!("{r}\r\n");
    }
    let s = match fault.code as u32 {
        0xC00C_E559 => nocta_i18n::pick("Das Dokument endet zu früh.", "Unexpected end of file."),
        0xC00C_E56D => nocta_i18n::pick("Anfang und Ende eines Elements passen nicht zusammen.", "End tag does not match the start tag."),
        0xC00C_E555 => {
            nocta_i18n::pick("Es ist nur ein oberstes Element erlaubt.", "Only one top level element is allowed in an XML document.")
        }
        0xC00C_E556 => nocta_i18n::pick("Auf der obersten Ebene ungültig.", "Invalid at the top level of the document."),
        0xC00C_E558 => nocta_i18n::pick("Ein Dokument braucht ein oberstes Element.", "XML document must have a top level element."),
        0xC00C_E554 => nocta_i18n::pick("Doppeltes Attribut.", "Duplicate attribute."),
        0xC00C_E01D => nocta_i18n::pick("Das Präfix eines Namensraums ist nicht erklärt.", "Reference to undeclared namespace prefix."),
        0xC00C_E56E => {
            nocta_i18n::pick("Diese Zeichenkodierung wird nicht unterstützt.", "System does not support the specified encoding.")
        }
        0xC00C_EE4F => nocta_i18n::pick("Eine Dokumentbeschreibung (DTD) ist nicht erlaubt.", "DTD is prohibited."),
        0x800C_0006 => nocta_i18n::pick("Die Datei wurde nicht gefunden.", "The system cannot locate the object specified."),
        _ => nocta_i18n::pick("Das XML ist fehlerhaft.", "The XML is not well formed."),
    };
    format!("{s}\r\n")
}

/// Neuen Inhalt übernehmen. Ergebnis wie bei MSXML: Erfolg im Ausgabewert, Einzelheiten in `parseError`.
unsafe fn fill(this: usize, source: Result<String, i32>, url: String, out: *mut i16) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let ok = with(this, |s, _| {
        s.load(source, url);
        s.fault.is_none()
    });
    put_bool(out, ok);
    if ok {
        S_OK
    } else {
        S_FALSE
    }
}
/// Adresse einer Datei: Pfad oder `file://`
fn file_path(s: &str) -> Option<String> {
    match s.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("file") => {
            Some(super::weburl::unescape(rest.trim_start_matches('/')).replace('/', "\\"))
        }
        Some(_) => None,
        None => Some(s.into()),
    }
}
/// Text eines Dokuments, das ein Programm als Adresse, Bytes, Strom oder anderes Dokument übergibt, und woher er kommt
unsafe fn source(from: *const u8) -> Option<(Result<String, i32>, String)> {
    let (bytes, url) = match given(from) {
        Given::Text(name) => {
            let data = match file_path(&name) {
                Some(p) => super::paths::to_unix(&p).ok().and_then(|p| std::fs::read(p).ok()).ok_or(INET_E_OBJECT_NOT_FOUND),
                None => {
                    missing("load von einer Adresse im Netz");
                    Err(INET_E_OBJECT_NOT_FOUND)
                }
            };
            (data, name)
        }
        Given::Bytes(b) => (Ok(b), String::new()),
        Given::Object(p) => match ours::<NodeObject>(p).filter(|n| matches!(n.kind, Kind::Document | Kind::Element)) {
            Some(n) => {
                let (other, id) = n.place.lock().unwrap().clone();
                let text = lock(&other).tree.xml(id, false);
                return Some((Ok(text), String::new()));
            }
            None => (xmllite::drain(p), String::new()),
        },
        _ => return None,
    };
    Some((bytes.and_then(|b| xmllite::decode(&b, None)), url))
}
unsafe extern "win64" fn load(this: usize, from: *const u8, out: *mut i16) -> HResult {
    match source(from) {
        Some((text, url)) => fill(this, text, url, out),
        None => E_INVALIDARG,
    }
}
words!(load86 = load(*, out: *mut i16));
unsafe extern "win64" fn load_xml(this: usize, v: *const u16, out: *mut i16) -> HResult {
    let s = text(v);
    fill(this, Ok(s.strip_prefix('\u{FEFF}').unwrap_or(&s).to_string()), String::new(), out)
}
/// Text in die Kodierung aus der Deklaration bringen; was sie nicht kennt, wird eine Zeichennummer
fn encode(s: &str, name: Option<&str>) -> Option<Vec<u8>> {
    let limited = |most: u32| {
        let mut out = Vec::new();
        for c in s.chars() {
            match c as u32 {
                n if n < most => out.push(n as u8),
                n => out.extend(format!("&#{n};").bytes()),
            }
        }
        out
    };
    Some(match name.unwrap_or("utf-8").to_ascii_lowercase().as_str() {
        "utf-8" => s.as_bytes().to_vec(),
        "utf-16" => std::iter::once(0xFEFF).chain(s.encode_utf16()).flat_map(u16::to_le_bytes).collect(),
        "us-ascii" => limited(0x80),
        "iso-8859-1" => limited(0x100),
        _ => return None,
    })
}
unsafe extern "win64" fn save(this: usize, to: *const u8) -> HResult {
    let (s, encoding) = with(this, |s, _| (s.tree.xml(ROOT, true), s.tree.encoding()));
    let Some(bytes) = encode(&s, encoding.as_deref()) else { return E_FAIL };
    match given(to) {
        Given::Text(name) => {
            let Some(path) = file_path(&name).and_then(|p| super::paths::to_unix(&p).ok()) else { return E_INVALIDARG };
            match std::fs::write(&path, bytes) {
                Ok(()) => S_OK,
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => E_ACCESSDENIED,
                Err(e) => (0x8007_0000 | super::fs::errno_to_win(e.raw_os_error().unwrap_or(0), Some(&path))) as i32,
            }
        }
        Given::Object(p) => {
            if ours::<NodeObject>(p).is_some_and(|n| n.kind == Kind::Document) {
                return fill(p, Ok(s), String::new(), &mut 0).min(S_OK);
            }
            write_stream(p, &bytes)
        }
        _ => E_INVALIDARG,
    }
}
words!(save86 = save(*));
/// In einen Strom des Programms schreiben (ISequentialStream::Write)
pub(super) unsafe fn write_stream(p: usize, bytes: &[u8]) -> HResult {
    const ISEQUENTIALSTREAM: Iid = guid(0x0c73_3a30, 0x2a1c, 0x11ce, 0xade5_00aa_0044_773d);
    const WRITE: usize = 4;
    const PIECE: usize = 0x1_0000;
    let Some(stream) = Ref::new(p).query(&ISEQUENTIALSTREAM) else { return E_INVALIDARG };
    // Puffer auf der Halde, damit auch 32-Bit-Programme ihn erreichen
    let b = heap::malloc(PIECE);
    if b.is_null() {
        return 0x8007_000E_u32 as i32; // E_OUTOFMEMORY
    }
    let mut r = S_OK;
    for part in bytes.chunks(PIECE) {
        std::ptr::copy_nonoverlapping(part.as_ptr(), b, part.len());
        r = comrest::method(stream.ptr(), WRITE, &[b as usize, part.len(), 0]) as i32;
        if r < 0 {
            break;
        }
    }
    heap::free(b);
    r.min(S_OK)
}

unsafe extern "win64" fn ready_state(_: usize, out: *mut i32) -> HResult {
    put_long(out, 4) // READYSTATE_COMPLETE
}
unsafe extern "win64" fn parse_error(this: usize, out: *mut u8) -> HResult {
    let (fault, url) = with(this, |s, _| (s.fault.clone(), s.url.clone()));
    give(out, ParseError { fault, url })
}
unsafe extern "win64" fn url(this: usize, out: *mut u8) -> HResult {
    put_optional(out, with(this, |s, _| Some(s.url.clone())))
}
macro_rules! switch {
    ($($get:ident, $set:ident: $field:ident;)*) => {$(
        unsafe extern "win64" fn $get(this: usize, out: *mut i16) -> HResult {
            put_bool(out, with(this, |s, _| s.$field))
        }
        unsafe extern "win64" fn $set(this: usize, v: i16) -> HResult {
            with(this, |s, _| s.$field = v != 0);
            S_OK
        }
    )*};
}
switch! {
    get_async, set_async: asynchronous;
    get_validate, set_validate: validate;
    get_resolve, set_resolve: resolve;
    get_space, set_space: keep_space;
}
unsafe extern "win64" fn abort(_: usize) -> HResult {
    S_OK // Laden ist immer schon fertig
}
/// Benachrichtigungen: Abmelden geht, anmelden nicht
unsafe fn handler(v: *const u8, what: &'static str) -> HResult {
    match given(v) {
        Given::Nothing => S_OK,
        _ => missing(what),
    }
}
unsafe extern "win64" fn on_ready(_: usize, v: *const u8) -> HResult {
    handler(v, "onreadystatechange")
}
unsafe extern "win64" fn on_data(_: usize, v: *const u8) -> HResult {
    handler(v, "ondataavailable")
}
unsafe extern "win64" fn on_transform(_: usize, v: *const u8) -> HResult {
    handler(v, "ontransformnode")
}
words!(on_ready86 = on_ready(*));
words!(on_data86 = on_data(*));
words!(on_transform86 = on_transform(*));
unsafe extern "win64" fn namespaces(_: usize, out: *mut u8) -> HResult {
    fail(out, missing("namespaces"))
}
unsafe extern "win64" fn set_property(this: usize, name: *const u16, v: *const u8) -> HResult {
    let name = text(name);
    let Given::Text(v) = given(v) else { return E_INVALIDARG };
    let flag = match v.as_str() {
        "true" | "-1" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    };
    with(this, |s, _| {
        match (name.as_str(), flag) {
            ("SelectionLanguage", _) if v == "XPath" => {}
            ("SelectionNamespaces", _) => match xpath::namespaces(&v) {
                Some(list) => s.selection = (v, list),
                None => return E_FAIL,
            },
            ("ProhibitDTD", Some(f)) => s.prohibit_dtd = f,
            ("MaxElementDepth", _) => match v.parse() {
                Ok(n) => s.max_depth = n,
                Err(_) => return E_INVALIDARG,
            },
            // Nur Werte, die ohnehin gelten
            ("NewParser" | "AllowXsltScript" | "AllowDocumentFunction" | "UseInlineSchema", Some(false)) => {}
            ("ServerHTTPRequest" | "ForcedResync" | "NormalizeAttributeValues" | "MultipleErrorMessages", Some(_)) => {}
            ("MaxXMLSize", _) if v == "0" => {}
            _ => return E_FAIL,
        }
        S_OK
    })
}
words!(set_property86 = set_property(name: *const u16, *));
unsafe extern "win64" fn get_property(this: usize, name: *const u16, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (spaces, dtd, depth) = with(this, |s, _| (s.selection.0.clone(), s.prohibit_dtd, s.max_depth));
    put_plain(
        out,
        match text(name).as_str() {
            "SelectionLanguage" => Plain::Text("XPath"),
            "SelectionNamespaces" => Plain::Text(&spaces),
            "ProhibitDTD" => Plain::Bool(dtd),
            "MaxElementDepth" => Plain::Int(depth as i32),
            "MaxXMLSize" => Plain::Int(0),
            "NewParser" | "AllowXsltScript" | "AllowDocumentFunction" | "UseInlineSchema" => Plain::Bool(false),
            _ => return E_FAIL,
        },
    )
}

// ---- Listen ------------------------------------------------------------------------------------------------

enum Of {
    /// Ändert sich mit dem Dokument
    Children(Id),
    Named(Id, String),
    /// Ergebnis einer Suche
    Fixed(Vec<Id>),
}
struct List {
    doc: Shared,
    of: Of,
    at: Mutex<usize>,
}
impl List {
    fn ids(&self) -> Vec<Id> {
        let t = &lock(&self.doc).tree;
        match &self.of {
            Of::Children(id) => t[*id].children.clone(),
            Of::Named(id, name) => t.elements_named(*id, name),
            Of::Fixed(v) => v.clone(),
        }
    }
}
/// Attribute eines Elements
struct Map {
    doc: Shared,
    element: Id,
    at: Mutex<usize>,
}
impl Map {
    fn ids(&self) -> Vec<Id> {
        lock(&self.doc).tree[self.element].attrs.clone()
    }
}
/// Gemeinsames von IXMLDOMNodeList und IXMLDOMNamedNodeMap
macro_rules! listing {
    ($class:ident, $item:ident, $count:ident, $next:ident, $reset:ident, $enumerate:ident) => {
        unsafe extern "win64" fn $item(this: usize, i: i32, out: *mut u8) -> HResult {
            let me = data::<$class>(this);
            let id = usize::try_from(i).ok().and_then(|i| me.ids().get(i).copied());
            give_node(out, &me.doc, id)
        }
        unsafe extern "win64" fn $count(this: usize, out: *mut i32) -> HResult {
            put_long(out, data::<$class>(this).ids().len() as i32)
        }
        unsafe extern "win64" fn $next(this: usize, out: *mut u8) -> HResult {
            let me = data::<$class>(this);
            let mut at = me.at.lock().unwrap();
            let id = me.ids().get(*at).copied();
            *at += id.is_some() as usize;
            give_node(out, &me.doc, id)
        }
        unsafe extern "win64" fn $reset(this: usize) -> HResult {
            *data::<$class>(this).at.lock().unwrap() = 0;
            S_OK
        }
        unsafe extern "win64" fn $enumerate(this: usize, out: *mut u8) -> HResult {
            let me = data::<$class>(this);
            let list = me.ids().into_iter().map(|id| Ref::adopt(node_object(&me.doc, id))).collect();
            super::ink::give_enumerator(out, list)
        }
    };
}
listing!(List, list_item, list_length, list_next, list_reset, list_enumerate);
listing!(Map, map_item, map_length, map_next, map_reset, map_enumerate);
dual!(LIST, [ILIST], {
    list_item => b"www", list_length => b"ww", list_next => b"ww", list_reset => b"w", list_enumerate => b"ww",
});
dual!(MAP, [IMAP], {
    named => b"www", set_named => b"www", remove_named => b"www", map_item => b"www", map_length => b"ww", qualified => b"wwww",
    remove_qualified => b"wwww", map_next => b"ww", map_reset => b"w", map_enumerate => b"ww",
});
impl Class for List {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&LIST] }
    }
}
impl Class for Map {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&MAP] }
    }
}
unsafe fn find_attribute(this: usize, out: *mut u8, remove: bool, f: impl FnOnce(&Tree, Id) -> Option<Id>) -> HResult {
    let me = data::<Map>(this);
    let found = {
        let t = &mut lock(&me.doc).tree;
        let found = f(t, me.element);
        if let (Some(a), true) = (found, remove) {
            t.detach(a);
        }
        found
    };
    if remove && out.is_null() {
        return if found.is_some() { S_OK } else { S_FALSE };
    }
    give_node(out, &me.doc, found)
}
unsafe extern "win64" fn named(this: usize, name: *const u16, out: *mut u8) -> HResult {
    let name = text(name);
    find_attribute(this, out, false, |t, e| t.attribute_named(e, &name))
}
unsafe extern "win64" fn remove_named(this: usize, name: *const u16, out: *mut u8) -> HResult {
    let name = text(name);
    find_attribute(this, out, true, |t, e| t.attribute_named(e, &name))
}
unsafe extern "win64" fn qualified(this: usize, local: *const u16, uri: *const u16, out: *mut u8) -> HResult {
    let (local, uri) = (text(local), text(uri));
    find_attribute(this, out, false, |t, e| t.attribute(e, &local, &uri))
}
unsafe extern "win64" fn remove_qualified(this: usize, local: *const u16, uri: *const u16, out: *mut u8) -> HResult {
    let (local, uri) = (text(local), text(uri));
    find_attribute(this, out, true, |t, e| t.attribute(e, &local, &uri))
}
unsafe extern "win64" fn set_named(this: usize, attr: usize, out: *mut u8) -> HResult {
    let me = data::<Map>(this);
    match insert_attribute(&me.doc, me.element, attr) {
        Ok(_) => echo(out, attr, true),
        Err(e) => fail(out, e),
    }
}

// ---- Fehler und Fähigkeiten --------------------------------------------------------------------------------

struct ParseError {
    fault: Option<Fault>,
    url: String,
}
dual!(PARSEERROR, [IPARSEERROR], {
    error_code => b"ww", error_url => b"ww", error_reason => b"ww", error_source => b"ww", error_line => b"ww",
    error_column => b"ww", error_position => b"ww",
});
impl Class for ParseError {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&PARSEERROR] }
    }
}
unsafe fn fault_number(this: usize, out: *mut i32, f: impl FnOnce(&Fault) -> i32) -> HResult {
    let fault = data::<ParseError>(this).fault.as_ref();
    let r = put_long(out, fault.map_or(0, f));
    if r == S_OK && fault.is_none() {
        S_FALSE
    } else {
        r
    }
}
unsafe extern "win64" fn error_code(this: usize, out: *mut i32) -> HResult {
    fault_number(this, out, |f| f.code)
}
unsafe extern "win64" fn error_line(this: usize, out: *mut i32) -> HResult {
    fault_number(this, out, |f| f.line as i32)
}
unsafe extern "win64" fn error_column(this: usize, out: *mut i32) -> HResult {
    fault_number(this, out, |f| f.column as i32)
}
unsafe extern "win64" fn error_position(this: usize, out: *mut i32) -> HResult {
    fault_number(this, out, |f| f.position as i32)
}
unsafe extern "win64" fn error_url(this: usize, out: *mut u8) -> HResult {
    let me = data::<ParseError>(this);
    put_optional(out, me.fault.as_ref().map(|_| me.url.clone()))
}
unsafe extern "win64" fn error_reason(this: usize, out: *mut u8) -> HResult {
    put_optional(out, data::<ParseError>(this).fault.as_ref().map(reason))
}
unsafe extern "win64" fn error_source(this: usize, out: *mut u8) -> HResult {
    put_optional(out, data::<ParseError>(this).fault.as_ref().map(|f| f.source.clone()))
}

struct Implementation;
dual!(IMPLEMENTATION, [IIMPLEMENTATION], { has_feature => b"wwww" });
impl Class for Implementation {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&IMPLEMENTATION] }
    }
}
unsafe extern "win64" fn implementation(_: usize, out: *mut u8) -> HResult {
    give(out, Implementation)
}
unsafe extern "win64" fn has_feature(_: usize, feature: *const u16, version: *const u16, out: *mut i16) -> HResult {
    if feature.is_null() {
        return E_INVALIDARG;
    }
    let (feature, version) = (text(feature).to_ascii_uppercase(), text(version));
    let known = matches!(feature.as_str(), "XML" | "DOM" | "MS-DOM");
    put_bool(out, known && matches!(version.as_str(), "" | "1.0" | "2.0" | "3.0" | "6.0"))
}

/// IClassFactory für Programme, die msxml6.dll selbst laden
struct Factory(Iid);
interface!(FACTORY, [ICLASSFACTORY], { create_instance => b"wwww", lock_server => b"ww" });
impl Class for Factory {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&FACTORY] }
    }
}
unsafe extern "win64" fn create_instance(this: usize, outer: usize, iid: *const Iid, out: *mut u8) -> HResult {
    if outer != 0 {
        return fail(out, 0x8004_0110_u32 as i32); // CLASS_E_NOAGGREGATION
    }
    create(&data::<Factory>(this).0, iid, out)
}
extern "win64" fn lock_server(_: usize, _on: i32) -> HResult {
    S_OK
}
unsafe extern "win64" fn DllGetClassObject(class: *const Iid, iid: *const Iid, out: *mut u8) -> HResult {
    if class.is_null() || !CLASSES.iter().any(|c| c.0 == class.read_unaligned()) {
        return fail(out, 0x8004_0111_u32 as i32); // CLASS_E_CLASSNOTAVAILABLE
    }
    give_as(iid, out, Factory(class.read_unaligned()))
}
extern "win64" fn DllCanUnloadNow() -> HResult {
    S_FALSE
}
pub fn exports() -> super::ExportTable {
    vec![("DllGetClassObject", DllGetClassObject as *const () as usize), ("DllCanUnloadNow", DllCanUnloadNow as *const () as usize)]
}
