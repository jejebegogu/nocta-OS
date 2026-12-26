//! Sammlung von XML-Schemas als COM-Klasse (IXMLDOMSchemaCollection2) und das Prüfen von Dokumenten damit.

use super::super::gfx::com::*;
use super::super::oleaut32::{given, put_plain, Given, Plain};
use super::tree::{Fault, Id, Kind, Tree, ROOT};
use super::{both, lock, missing, place, put_bool, put_long, put_text, source, text, words, xsd};
use super::{NodeObject, ParseError, State};
use std::sync::{Arc, Mutex, MutexGuard};

const ICOLLECTION: Iid = guid(0x3739_84c8, 0xb845, 0x449b, 0x91e7_45ac_8303_6ade);
const ICOLLECTION2: Iid = guid(0x50ea_08b0, 0xdd1b, 0x4664, 0x9a50_c2f4_0f4b_d79a);

struct Entry {
    uri: String,
    tree: Tree,
}
pub struct Set {
    entries: Vec<Arc<Entry>>,
    /// Beim Hinzufügen gleich lesen, damit ein Fehler sofort auffällt
    eager: bool,
    /// Gelesene Regeln, bis sich an der Sammlung etwas ändert
    rules: Option<Arc<xsd::Rules>>,
}
impl Set {
    fn rules(&mut self) -> Result<Arc<xsd::Rules>, String> {
        if self.rules.is_none() {
            let all: Vec<&Tree> = self.entries.iter().map(|e| &e.tree).collect();
            self.rules = Some(Arc::new(xsd::Rules::load(&all)?));
        }
        Ok(self.rules.clone().unwrap())
    }
    /// Verweist ein Schema auf einen Namensraum, der noch nicht in der Sammlung ist?
    fn waiting(&self) -> bool {
        let known = |uri: &str| self.entries.iter().any(|e| e.uri == uri);
        self.entries.iter().any(|e| xsd::imports(&e.tree).iter().any(|uri| !known(uri)))
    }
}
pub type Schemas = Arc<Mutex<Set>>;
fn open(s: &Schemas) -> MutexGuard<'_, Set> {
    s.lock().unwrap()
}
fn failed(why: String) -> HResult {
    eprintln!("nocta-pe: MSXML: Schema geht nicht: {why}");
    E_FAIL
}

pub struct Cache(Schemas);
impl Cache {
    pub fn new() -> Cache {
        Cache(Arc::new(Mutex::new(Set { entries: Vec::new(), eager: true, rules: None })))
    }
}
// Microsofts Installationsdienst verlangt die Sammlung unter der Kennung ihrer Klasse und verlässt sich darauf
both!(CACHE, CACHE86, [ICOLLECTION2, ICOLLECTION, super::CLSID_SCHEMAS], {
    add_schema => b"www", add_schema86 => b"wwwwww"; get_node => b"www"; remove_schema => b"ww"; count => b"ww";
    uri_at => b"www"; add_collection => b"ww"; enumerate => b"ww"; check_all => b"w"; set_eager => b"ww"; eager => b"ww";
    get_schema => b"www"; get_declaration => b"www";
});
impl Class for Cache {
    fn interfaces(&self) -> &'static [&'static Interface] {
        if crate::wow::active() {
            const { &[&CACHE86] }
        } else {
            const { &[&CACHE] }
        }
    }
}
unsafe fn set<'a>(this: usize) -> MutexGuard<'a, Set> {
    open(&data::<Cache>(this).0)
}
unsafe extern "win64" fn add_schema(this: usize, uri: *const u16, v: *const u8) -> HResult {
    let uri = text(uri);
    if matches!(given(v), Given::Nothing) {
        return drop_schema(this, &uri);
    }
    let Some((content, url)) = source(v) else { return E_INVALIDARG };
    let mut s = State::new();
    s.load(content, url);
    if s.fault.is_some() {
        return E_FAIL;
    }
    match xsd::target(&s.tree) {
        Some(t) if t == uri => {}
        Some(t) => return failed(format!("angemeldet für „{uri}“, beschreibt aber „{t}“")),
        None => return failed(format!("das Dokument für „{uri}“ ist kein XML-Schema")),
    }
    let mut set = set(this);
    let before = set.entries.clone();
    set.entries.retain(|e| e.uri != uri);
    set.entries.push(Arc::new(Entry { uri, tree: s.tree }));
    set.rules = None;
    if set.eager && !set.waiting() {
        if let Err(e) = set.rules() {
            set.entries = before;
            return failed(e);
        }
    }
    S_OK
}
words!(add_schema86 = add_schema(uri: *const u16, *));
unsafe fn drop_schema(this: usize, uri: &str) -> HResult {
    let mut set = set(this);
    set.entries.retain(|e| e.uri != uri);
    set.rules = None;
    S_OK
}
unsafe extern "win64" fn remove_schema(this: usize, uri: *const u16) -> HResult {
    drop_schema(this, &text(uri))
}
unsafe extern "win64" fn get_node(_: usize, _uri: *const u16, out: *mut u8) -> HResult {
    // Fassung 6.0 verweist dafür selbst auf getSchema
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn count(this: usize, out: *mut i32) -> HResult {
    put_long(out, set(this).entries.len() as i32)
}
unsafe extern "win64" fn uri_at(this: usize, i: i32, out: *mut u8) -> HResult {
    let uri = usize::try_from(i).ok().and_then(|i| set(this).entries.get(i).map(|e| e.uri.clone()));
    match uri {
        Some(u) => put_text(out, &u),
        None => fail(out, E_FAIL),
    }
}
unsafe extern "win64" fn add_collection(this: usize, other: usize) -> HResult {
    let Some(other) = ours::<Cache>(other) else { return E_INVALIDARG };
    if Arc::ptr_eq(&other.0, &data::<Cache>(this).0) {
        return S_OK;
    }
    let new = open(&other.0).entries.clone();
    let mut set = set(this);
    set.entries.retain(|e| new.iter().all(|n| n.uri != e.uri));
    set.entries.extend(new);
    set.rules = None;
    S_OK
}
unsafe extern "win64" fn enumerate(_: usize, out: *mut u8) -> HResult {
    fail(out, missing("Aufzählen der Schemas"))
}
unsafe extern "win64" fn check_all(this: usize) -> HResult {
    set(this).rules().map_or_else(failed, |_| S_OK)
}
unsafe extern "win64" fn set_eager(this: usize, v: i16) -> HResult {
    set(this).eager = v != 0;
    S_OK
}
unsafe extern "win64" fn eager(this: usize, out: *mut i16) -> HResult {
    put_bool(out, set(this).eager)
}
unsafe extern "win64" fn get_schema(_: usize, _uri: *const u16, out: *mut u8) -> HResult {
    fail(out, missing("getSchema"))
}
unsafe extern "win64" fn get_declaration(_: usize, _node: usize, out: *mut u8) -> HResult {
    fail(out, missing("getDeclaration"))
}

// ---- Am Dokument ---------------------------------------------------------------------------------

/// `Ok(None)`, wenn alles stimmt
pub fn check(t: &Tree, at: Id, set: &Schemas) -> Result<Option<Fault>, HResult> {
    let rules = open(set).rules().map_err(failed)?;
    Ok(xsd::validate(t, at, &rules).err().map(|e| Fault {
        code: e.code as i32,
        line: 0,
        column: 0,
        position: 0,
        source: String::new(),
        reason: Some(e.reason),
    }))
}
pub unsafe extern "win64" fn schemas(this: usize, out: *mut u8) -> HResult {
    let own = lock(&place(this).0).schemas.clone();
    match own {
        Some(s) => put_plain(out, Plain::Object(new(Cache(s)))),
        None if out.is_null() => E_INVALIDARG,
        None => {
            put_plain(out, Plain::Null);
            S_FALSE
        }
    }
}
pub unsafe extern "win64" fn set_schemas(this: usize, v: *const u8) -> HResult {
    let new = match given(v) {
        Given::Nothing => None,
        Given::Object(p) => match ours::<Cache>(p) {
            Some(c) => Some(c.0.clone()),
            None => return E_INVALIDARG,
        },
        _ => return E_INVALIDARG,
    };
    lock(&place(this).0).schemas = new;
    S_OK
}
words!(pub set_schemas86 = set_schemas(*));
/// Prüfen auf Wunsch. Das Ergebnis steht nur im zurückgegebenen Objekt, `parseError` am Dokument bleibt, wie es ist.
unsafe fn judge(doc: usize, at: Id, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let shared = place(doc).0;
    let (found, url) = {
        let s = lock(&shared);
        let found = match &s.schemas {
            Some(set) => check(&s.tree, at, set),
            None => Ok(Some(Fault {
                code: xsd::NO_SCHEMA as i32,
                line: 0,
                column: 0,
                position: 0,
                source: String::new(),
                reason: Some(nocta_i18n::pick("Es ist kein Schema angegeben.", "Validate failed because no schema was given.").into()),
            })),
        };
        (found, s.url.clone())
    };
    let fault = match found {
        Ok(f) => f,
        Err(e) => return fail(out, e),
    };
    if let Some(f) = &fault {
        eprintln!("nocta-pe: MSXML: Dokument passt nicht zum Schema: {} ({:#010x})", f.reason.as_deref().unwrap_or(""), f.code);
    }
    let r = if fault.is_some() { S_FALSE } else { S_OK };
    give(out, ParseError { fault, url });
    r
}
pub unsafe extern "win64" fn validate(this: usize, out: *mut u8) -> HResult {
    judge(this, ROOT, out)
}
pub unsafe extern "win64" fn validate_node(this: usize, node: usize, out: *mut u8) -> HResult {
    let kind = ours::<NodeObject>(node).map(|n| n.kind);
    match (kind, super::same_document(node, &place(this).0)) {
        (Some(Kind::Document | Kind::Element), Some(id)) => judge(this, id, out),
        _ => fail(out, E_INVALIDARG),
    }
}
