#![allow(non_snake_case)]
//! msi.dll: Schnittstelle des Windows Installers für Programme und für DLL-Aktionen in Paketen.
//!
//! Quellen: Microsoft-Dokumentation „Installer Functions“ und „Database Functions“. Die Arbeit
//! machen die Module unter `crate::msi`; hier liegen Handles, Datensätze und Textpuffer. Abfragen
//! können nur lesen (`SELECT`); Pakete schreiben kann Nocta nicht (KI-PE-039).
//!
//! `T` steht in den gemeinsamen Fassungen für `u8` (A-Funktionen, UTF-8) oder `u16` (W-Funktionen).

use crate::msi::action::{Outcome, Session};
use crate::msi::db::{Column, Db, Query, Val};
use crate::msi::expr::{self, Context};
use crate::msi::registered;
use crate::msi::state::{normal_code, Product, Published};
use crate::msi::{self, Job, Request, Ui};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

const ERROR_SUCCESS: u32 = 0;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_OPEN_FAILED: u32 = 110;
const ERROR_MORE_DATA: u32 = 234;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const ERROR_UNKNOWN_PRODUCT: u32 = 1605;
const ERROR_INDEX_ABSENT: u32 = 1611;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_UNKNOWN_FEATURE: u32 = 1606;
const ERROR_UNKNOWN_COMPONENT: u32 = 1607;
const ERROR_UNKNOWN_PROPERTY: u32 = 1608;
const ERROR_BAD_QUERY_SYNTAX: u32 = 1615;
const ERROR_INVALID_FIELD: u32 = 1616;
const ERROR_FUNCTION_FAILED: u32 = 1627;

const INSTALLSTATE_INVALIDARG: i32 = -2;
const INSTALLSTATE_UNKNOWN: i32 = -1;
const INSTALLSTATE_ABSENT: i32 = 2;
const INSTALLSTATE_LOCAL: i32 = 3;
const INSTALLSTATE_DEFAULT: i32 = 5;
/// MSI_NULL_INTEGER
const NULL_INTEGER: i32 = i32::MIN;

// ---- Texte ----------------------------------------------------------------------------------

/// Zeichen der A- (`u8`) und W-Funktionen (`u16`)
trait Unit: Copy {
    unsafe fn read(p: *const Self) -> Option<String>;
    fn encode(s: &str) -> Vec<Self>;
    const ZERO: Self;
}
impl Unit for u8 {
    unsafe fn read(p: *const u8) -> Option<String> {
        super::fs::str_a(p)
    }
    fn encode(s: &str) -> Vec<u8> {
        s.as_bytes().to_vec()
    }
    const ZERO: u8 = 0;
}
impl Unit for u16 {
    unsafe fn read(p: *const u16) -> Option<String> {
        super::fs::str_w(p)
    }
    fn encode(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }
    const ZERO: u16 = 0;
}

/// Text in Puffer mit Längenangabe: `cch` nennt danach die Länge ohne Nullzeichen; passt der Text
/// nicht, steht der Anfang im Puffer und die Rückgabe ist ERROR_MORE_DATA.
unsafe fn give<T: Unit>(s: &str, buf: *mut T, cch: *mut u32) -> u32 {
    if cch.is_null() {
        return if buf.is_null() { ERROR_SUCCESS } else { ERROR_INVALID_PARAMETER };
    }
    let t = T::encode(s);
    let room = *cch as usize;
    *cch = t.len() as u32;
    if buf.is_null() {
        return ERROR_SUCCESS;
    }
    if room > 0 {
        let n = t.len().min(room - 1);
        std::ptr::copy_nonoverlapping(t.as_ptr(), buf, n);
        *buf.add(n) = T::ZERO;
    }
    if t.len() < room {
        ERROR_SUCCESS
    } else {
        ERROR_MORE_DATA
    }
}

/// GUID in einen Puffer für 39 Zeichen
unsafe fn give_guid<T: Unit>(s: &str, buf: *mut T) -> u32 {
    let mut n = 39;
    give(s, buf, &mut n)
}

// ---- Handles --------------------------------------------------------------------------------

#[derive(Clone)]
struct Record {
    /// Feld 0 (Formatvorlage) und Felder 1…n
    fields: Vec<Val>,
    /// Datenbank, aus der Datenströme gelesen werden
    db: Option<Arc<Db>>,
    /// Leseposition je Datenstrom
    streams: BTreeMap<u32, (Arc<Vec<u8>>, usize)>,
}

struct View {
    db: Arc<Db>,
    query: Query,
    rows: Vec<Vec<Val>>,
    at: usize,
    columns: Vec<Column>,
}

enum Object {
    Database(Arc<Db>),
    View(View),
    Record(Record),
    Summary(Arc<Db>),
    Session,
}

static HANDLES: Mutex<(u32, BTreeMap<u32, Object>)> = Mutex::new((1, BTreeMap::new()));

fn insert(o: Object) -> u32 {
    let mut h = HANDLES.lock().unwrap();
    let n = h.0;
    h.0 += 1;
    h.1.insert(n, o);
    n
}
unsafe fn give_handle(out: *mut u32, o: Object) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    *out = insert(o);
    ERROR_SUCCESS
}
fn record_of(h: u32) -> Option<Record> {
    match HANDLES.lock().unwrap().1.get(&h) {
        Some(Object::Record(r)) => Some(r.clone()),
        _ => None,
    }
}
fn with_record<R>(h: u32, f: impl FnOnce(&mut Record) -> R) -> Option<R> {
    match HANDLES.lock().unwrap().1.get_mut(&h) {
        Some(Object::Record(r)) => Some(f(r)),
        _ => None,
    }
}
fn is_session(h: u32) -> bool {
    matches!(HANDLES.lock().unwrap().1.get(&h), Some(Object::Session))
}

extern "win64" fn MsiCloseHandle(h: u32) -> u32 {
    if h == 0 || HANDLES.lock().unwrap().1.remove(&h).is_some() {
        ERROR_SUCCESS
    } else {
        ERROR_INVALID_HANDLE
    }
}
extern "win64" fn MsiCloseAllHandles() -> u32 {
    let mut h = HANDLES.lock().unwrap();
    let n = h.1.len();
    h.1.clear();
    n as u32
}

// ---- Laufende Installation (Kindprozess einer DLL-Aktion) --------------------------------------

struct State {
    session: Session,
    db: Option<Arc<Db>>,
    out: Outcome,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Sitzung einrichten; Rückgabe ist das Handle für die DLL
pub(crate) fn open_session(session: Session) -> u32 {
    // Aufgeschobene Aktionen haben unter Windows keinen Zugriff auf die Datenbank
    let db = if session.deferred { None } else { Db::open(&session.package).ok().map(Arc::new) };
    *STATE.lock().unwrap() = Some(State { session, db, out: Outcome::default() });
    insert(Object::Session)
}
pub(crate) fn close_session(code: u32) -> Outcome {
    let mut out = STATE.lock().unwrap().take().map(|s| s.out).unwrap_or_default();
    out.code = code;
    out
}
fn with_session<R>(h: u32, f: impl FnOnce(&mut State) -> R) -> Result<R, u32> {
    if !is_session(h) {
        return Err(ERROR_INVALID_HANDLE);
    }
    STATE.lock().unwrap().as_mut().map(f).ok_or(ERROR_INVALID_HANDLE)
}

impl Context for State {
    fn property(&self, name: &str) -> String {
        self.session.props.get(name).cloned().unwrap_or_default()
    }
    fn env(&self, name: &str) -> String {
        super::sysinfo::windows_env(name).or_else(|| std::env::var(name).ok()).unwrap_or_default()
    }
    fn state(&self, kind: char, name: &str) -> Option<i32> {
        let list = if matches!(kind, '&' | '!') { &self.session.features } else { &self.session.components };
        let (old, new) = list.get(name).copied().unwrap_or((INSTALLSTATE_UNKNOWN, INSTALLSTATE_UNKNOWN));
        Some(match kind {
            '!' | '?' => old,
            _ if old == new => INSTALLSTATE_UNKNOWN,
            _ => new,
        })
    }
    fn file_path(&self, key: &str) -> Option<String> {
        let f = self.db.as_ref()?.find("File", "File", key)?;
        let name = f.s("FileName");
        Some(self.component_dir(&f.s("Component_"))? + name.rsplit('|').next().unwrap_or(&name))
    }
    fn component_dir(&self, key: &str) -> Option<String> {
        let dir = self.db.as_ref()?.find("Component", "Component", key)?.s("Directory_");
        self.session.props.get(&dir).cloned()
    }
}

/// Datensatz als Text: `[n]` in Feld 0 durch Feld n ersetzen
fn format_record(r: &Record) -> String {
    let field = |i: usize| r.fields.get(i).map(Val::text).unwrap_or_default();
    let mut text = field(0);
    if text.is_empty() {
        // Ohne Vorlage: „1: Wert 2: Wert“
        return (1..r.fields.len()).map(|i| format!("{i}: {} ", field(i))).collect();
    }
    for i in (1..r.fields.len()).rev() {
        text = text.replace(&format!("[{i}]"), &field(i));
    }
    text
}

unsafe fn get_property<T: Unit>(h: u32, name: *const T, buf: *mut T, cch: *mut u32) -> u32 {
    let Some(name) = T::read(name) else { return ERROR_INVALID_PARAMETER };
    match with_session(h, |s| s.property(&name)) {
        Ok(v) => give(&v, buf, cch),
        Err(e) => e,
    }
}
unsafe fn set_property<T: Unit>(h: u32, name: *const T, value: *const T) -> u32 {
    let Some(name) = T::read(name).filter(|n| !n.is_empty()) else { return ERROR_INVALID_PARAMETER };
    let value = T::read(value).unwrap_or_default();
    let done = with_session(h, |s| {
        if s.session.deferred {
            return ERROR_FUNCTION_FAILED;
        }
        s.session.props.insert(name.clone(), value.clone());
        s.out.changed.push((name, value));
        ERROR_SUCCESS
    });
    done.unwrap_or_else(|e| e)
}
unsafe fn do_action<T: Unit>(h: u32, action: *const T) -> u32 {
    let Some(action) = T::read(action) else { return ERROR_INVALID_PARAMETER };
    let done = with_session(h, |s| {
        if s.session.deferred {
            return ERROR_FUNCTION_FAILED;
        }
        // Läuft, sobald die DLL zurückkehrt; der Wert der gleichnamigen Eigenschaft wird jetzt
        // festgehalten, wie es aufgeschobene Aktionen erwarten
        let value = s.property(&action);
        s.out.actions.push((action, value));
        ERROR_SUCCESS
    });
    done.unwrap_or_else(|e| e)
}
unsafe fn evaluate<T: Unit>(h: u32, text: *const T) -> i32 {
    const FALSE: i32 = 0;
    const TRUE: i32 = 1;
    const NONE: i32 = 2;
    const ERROR: i32 = 3;
    let text = T::read(text).unwrap_or_default();
    if text.trim().is_empty() {
        return NONE;
    }
    match with_session(h, |s| expr::condition(&text, s)) {
        Ok(Some(true)) => TRUE,
        Ok(Some(false)) => FALSE,
        _ => ERROR,
    }
}
unsafe fn target_path<T: Unit>(h: u32, folder: *const T, buf: *mut T, cch: *mut u32) -> u32 {
    let Some(folder) = T::read(folder) else { return ERROR_INVALID_PARAMETER };
    match with_session(h, |s| s.session.props.get(&folder).cloned().filter(|_| !s.session.deferred)) {
        Ok(Some(v)) => give(&v, buf, cch),
        Ok(None) => 267, // ERROR_DIRECTORY
        Err(e) => e,
    }
}
unsafe fn states<T: Unit>(h: u32, name: *const T, installed: *mut i32, action: *mut i32, feature: bool) -> u32 {
    let Some(name) = T::read(name) else { return ERROR_INVALID_PARAMETER };
    let found = with_session(h, |s| if feature { &s.session.features } else { &s.session.components }.get(&name).copied());
    match found {
        Ok(Some((old, new))) => {
            if !installed.is_null() {
                *installed = old;
            }
            if !action.is_null() {
                *action = if old == new { INSTALLSTATE_UNKNOWN } else { new };
            }
            ERROR_SUCCESS
        }
        Ok(None) if feature => ERROR_UNKNOWN_FEATURE,
        Ok(None) => ERROR_UNKNOWN_COMPONENT,
        Err(e) => e,
    }
}
unsafe fn set_feature_state<T: Unit>(h: u32, name: *const T, state: i32) -> u32 {
    let Some(name) = T::read(name) else { return ERROR_INVALID_PARAMETER };
    let done = with_session(h, |s| match s.session.features.get_mut(&name) {
        Some(f) => {
            f.1 = state;
            s.out.requests.push((name, state));
            ERROR_SUCCESS
        }
        None => ERROR_UNKNOWN_FEATURE,
    });
    done.unwrap_or_else(|e| e)
}
unsafe fn format_api<T: Unit>(h: u32, record: u32, buf: *mut T, cch: *mut u32) -> u32 {
    let Some(r) = record_of(record) else { return ERROR_INVALID_HANDLE };
    let text = format_record(&r);
    let text = with_session(h, |s| expr::format(&text, s)).unwrap_or(text);
    give(&text, buf, cch)
}
extern "win64" fn MsiGetActiveDatabase(h: u32) -> u32 {
    match with_session(h, |s| s.db.clone()) {
        Ok(Some(db)) => insert(Object::Database(db)),
        _ => 0,
    }
}
extern "win64" fn MsiGetLanguage(h: u32) -> u16 {
    with_session(h, |s| s.property("ProductLanguage").parse().unwrap_or(0)).unwrap_or(ERROR_INVALID_HANDLE as u16)
}
/// MSIRUNMODE: nur die Zustände, die eine Aktion hier wirklich antreffen kann
extern "win64" fn MsiGetMode(h: u32, mode: i32) -> i32 {
    let yes = with_session(h, |s| match mode {
        2 => s.session.props.get("REINSTALL").is_some_and(|v| !v.is_empty()), // MAINTENANCE (Reparatur)
        5 => true,                                                            // LOGENABLED
        15 | 16 => mode == 16 && s.session.deferred,                          // WINDOWS9X, SCHEDULED
        _ => false,
    });
    yes.unwrap_or(false) as i32
}
extern "win64" fn MsiProcessMessage(h: u32, kind: u32, record: u32) -> i32 {
    const IDOK: i32 = 1;
    let Some(r) = record_of(record) else { return -1 };
    let raw = format_record(&r);
    let Ok((text, ui)) = with_session(h, |s| {
        let t = expr::format(&raw, s);
        s.out.messages.push(t.clone());
        (t, s.session.ui)
    }) else {
        return -1;
    };
    match kind & 0xFF00_0000 {
        // INSTALLMESSAGE_ERROR, _WARNING, _USER: Fenster mit den gewünschten Knöpfen
        0x0100_0000 | 0x0200_0000 | 0x0300_0000 if ui != Ui::None => super::user32::message(&text, "Windows Installer", kind & 0xFFFF),
        _ => IDOK,
    }
}

// ---- Datenbank ------------------------------------------------------------------------------

unsafe fn open_database<T: Unit>(path: *const T, persist: usize, out: *mut u32) -> u32 {
    let Some(path) = T::read(path) else { return ERROR_INVALID_PARAMETER };
    // MSIDBOPEN_READONLY ist 0; alles andere würde schreiben
    if persist != 0 {
        eprintln!("nocta-pe: MsiOpenDatabase: Pakete lassen sich nur lesen (KI-PE-039)");
        return ERROR_OPEN_FAILED;
    }
    match super::paths::to_unix(&path).ok().and_then(|p| Db::open(&p).ok()) {
        Some(db) => give_handle(out, Object::Database(Arc::new(db))),
        None => ERROR_OPEN_FAILED,
    }
}
fn database(h: u32) -> Option<Arc<Db>> {
    match HANDLES.lock().unwrap().1.get(&h) {
        Some(Object::Database(d) | Object::Summary(d)) => Some(d.clone()),
        _ => None,
    }
}
unsafe fn open_view<T: Unit>(h: u32, sql: *const T, out: *mut u32) -> u32 {
    let (Some(db), Some(sql)) = (database(h), T::read(sql)) else { return ERROR_INVALID_HANDLE };
    match db.prepare(&sql) {
        Some(query) => {
            let columns = query.columns();
            give_handle(out, Object::View(View { db, query, rows: vec![], at: 0, columns }))
        }
        None => ERROR_BAD_QUERY_SYNTAX,
    }
}
extern "win64" fn MsiViewExecute(h: u32, record: u32) -> u32 {
    let params = record_of(record).map(|r| r.fields[1..].to_vec()).unwrap_or_default();
    match HANDLES.lock().unwrap().1.get_mut(&h) {
        Some(Object::View(v)) => {
            v.rows = v.db.run(&v.query, &params).rows;
            v.at = 0;
            ERROR_SUCCESS
        }
        _ => ERROR_INVALID_HANDLE,
    }
}
unsafe extern "win64" fn MsiViewFetch(h: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    *out = 0;
    let next = match HANDLES.lock().unwrap().1.get_mut(&h) {
        Some(Object::View(v)) => {
            let row = v.rows.get(v.at).cloned();
            v.at += row.is_some() as usize;
            row.map(|r| (r, v.db.clone()))
        }
        _ => return ERROR_INVALID_HANDLE,
    };
    match next {
        Some((row, db)) => {
            let fields = std::iter::once(Val::Null).chain(row).collect();
            give_handle(out, Object::Record(Record { fields, db: Some(db), streams: BTreeMap::new() }))
        }
        None => ERROR_NO_MORE_ITEMS,
    }
}
extern "win64" fn MsiViewClose(h: u32) -> u32 {
    match HANDLES.lock().unwrap().1.get_mut(&h) {
        Some(Object::View(v)) => {
            v.rows.clear();
            v.at = 0;
            ERROR_SUCCESS
        }
        _ => ERROR_INVALID_HANDLE,
    }
}
/// MSICOLINFO_NAMES (0) oder _TYPES (1) als Datensatz
unsafe extern "win64" fn MsiViewGetColumnInfo(h: u32, info: i32, out: *mut u32) -> u32 {
    let columns = match HANDLES.lock().unwrap().1.get(&h) {
        Some(Object::View(v)) => v.columns.clone(),
        _ => return ERROR_INVALID_HANDLE,
    };
    let text = columns.into_iter().map(|c| Val::Str(if info == 0 { c.name } else { c.kind }));
    give_handle(
        out,
        Object::Record(Record { fields: std::iter::once(Val::Null).chain(text).collect(), db: None, streams: BTreeMap::new() }),
    )
}
unsafe fn table_persistent<T: Unit>(h: u32, table: *const T) -> i32 {
    match (database(h), T::read(table)) {
        // MSICONDITION_TRUE, _NONE (Tabelle fehlt), _ERROR
        (Some(db), Some(t)) => {
            if db.tables.contains_key(&t) {
                1
            } else {
                2
            }
        }
        _ => 3,
    }
}
unsafe fn primary_keys<T: Unit>(h: u32, table: *const T, out: *mut u32) -> u32 {
    let (Some(db), Some(name)) = (database(h), T::read(table)) else { return ERROR_INVALID_HANDLE };
    let Some(t) = db.tables.get(&name) else { return 1628 }; // ERROR_INVALID_TABLE
    let keys = t.columns.iter().filter(|c| c.key).map(|c| Val::Str(c.name.clone()));
    let fields = std::iter::once(Val::Str(name)).chain(keys).collect();
    give_handle(out, Object::Record(Record { fields, db: None, streams: BTreeMap::new() }))
}

// ---- Datensätze -----------------------------------------------------------------------------

extern "win64" fn MsiCreateRecord(n: u32) -> u32 {
    if n > 65535 {
        return 0;
    }
    insert(Object::Record(Record { fields: vec![Val::Null; n as usize + 1], db: None, streams: BTreeMap::new() }))
}
extern "win64" fn MsiRecordGetFieldCount(h: u32) -> u32 {
    record_of(h).map_or(u32::MAX, |r| r.fields.len() as u32 - 1)
}
extern "win64" fn MsiRecordIsNull(h: u32, field: u32) -> i32 {
    record_of(h).is_some_and(|r| r.fields.get(field as usize).is_none_or(Val::is_null)) as i32
}
extern "win64" fn MsiRecordGetInteger(h: u32, field: u32) -> i32 {
    record_of(h).and_then(|r| r.fields.get(field as usize)?.int()).unwrap_or(NULL_INTEGER)
}
unsafe fn record_string<T: Unit>(h: u32, field: u32, buf: *mut T, cch: *mut u32) -> u32 {
    match record_of(h) {
        Some(r) => give(&r.fields.get(field as usize).map(Val::text).unwrap_or_default(), buf, cch),
        None => ERROR_INVALID_HANDLE,
    }
}
fn set_field(h: u32, field: u32, v: Val) -> u32 {
    let done = with_record(h, |r| match r.fields.get_mut(field as usize) {
        Some(f) => {
            *f = v;
            r.streams.remove(&field);
            ERROR_SUCCESS
        }
        None => ERROR_INVALID_FIELD,
    });
    done.unwrap_or(ERROR_INVALID_HANDLE)
}
unsafe fn set_record_string<T: Unit>(h: u32, field: u32, value: *const T) -> u32 {
    set_field(h, field, T::read(value).filter(|s| !s.is_empty()).map_or(Val::Null, Val::Str))
}
extern "win64" fn MsiRecordSetInteger(h: u32, field: u32, value: i32) -> u32 {
    set_field(h, field, if value == NULL_INTEGER { Val::Null } else { Val::Int(value) })
}
extern "win64" fn MsiRecordClearData(h: u32) -> u32 {
    with_record(h, |r| r.fields.fill(Val::Null)).map_or(ERROR_INVALID_HANDLE, |_| ERROR_SUCCESS)
}
/// Datenstrom eines Felds laden (einmal je Datensatz)
fn stream(h: u32, field: u32) -> Option<Arc<Vec<u8>>> {
    let r = record_of(h)?;
    if let Some((d, _)) = r.streams.get(&field) {
        return Some(d.clone());
    }
    let Val::Stream(name) = r.fields.get(field as usize)? else { return None };
    let data = Arc::new(r.db.as_ref()?.stream(name).ok()?);
    with_record(h, |r| r.streams.insert(field, (data.clone(), 0)));
    Some(data)
}
extern "win64" fn MsiRecordDataSize(h: u32, field: u32) -> u32 {
    match record_of(h).and_then(|r| r.fields.get(field as usize).cloned()) {
        Some(Val::Stream(_)) => stream(h, field).map_or(0, |d| d.len() as u32),
        Some(Val::Int(_)) => 4,
        Some(v) => v.text().encode_utf16().count() as u32,
        None => 0,
    }
}
unsafe extern "win64" fn MsiRecordReadStream(h: u32, field: u32, buf: *mut u8, len: *mut u32) -> u32 {
    if len.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(data) = stream(h, field) else {
        return if record_of(h).is_some() { 1629 } else { ERROR_INVALID_HANDLE };
        // ERROR_DATATYPE_MISMATCH
    };
    let at = record_of(h).and_then(|r| r.streams.get(&field).map(|s| s.1)).unwrap_or(0);
    let left = data.len() - at;
    if buf.is_null() {
        *len = left as u32;
        return ERROR_SUCCESS;
    }
    let n = left.min(*len as usize);
    std::ptr::copy_nonoverlapping(data.as_ptr().add(at), buf, n);
    *len = n as u32;
    with_record(h, |r| r.streams.insert(field, (data.clone(), at + n)));
    ERROR_SUCCESS
}
/// Fehlerdatensätze führt Nocta nicht; 0 heißt „keiner vorhanden“
extern "win64" fn MsiGetLastErrorRecord() -> u32 {
    0
}

// ---- Zusammenfassung ------------------------------------------------------------------------

unsafe fn summary<T: Unit>(db: u32, path: *const T, updates: u32, out: *mut u32) -> u32 {
    if updates != 0 {
        return ERROR_FUNCTION_FAILED;
    }
    let found = match database(db) {
        Some(d) => Some(d),
        None => T::read(path).and_then(|p| super::paths::to_unix(&p).ok()).and_then(|p| Db::open(&p).ok()).map(Arc::new),
    };
    found.map_or(ERROR_OPEN_FAILED, |d| give_handle(out, Object::Summary(d)))
}
unsafe fn summary_property<T: Unit>(h: u32, id: u32, kind: *mut u32, int: *mut i32, _time: usize, buf: *mut T, cch: *mut u32) -> u32 {
    const VT_EMPTY: u32 = 0;
    const VT_I4: u32 = 3;
    const VT_LPSTR: u32 = 30;
    let Some(db) = database(h) else { return ERROR_INVALID_HANDLE };
    let s = &db.summary;
    let languages = || s.languages.iter().map(|l| l.to_string()).collect::<Vec<_>>().join(",");
    let text = match id {
        2 => s.title.clone(),
        3 => s.subject.clone(),
        4 => s.author.clone(),
        6 => s.comments.clone(),
        7 => format!("{};{}", s.arch, languages()),
        9 => s.package_code.clone(),
        _ => String::new(),
    };
    let number = match id {
        14 => Some(s.page_count),
        15 => Some(s.word_count),
        _ => None,
    };
    if !kind.is_null() {
        *kind = match number {
            Some(_) => VT_I4,
            None if text.is_empty() => VT_EMPTY,
            None => VT_LPSTR,
        };
    }
    if let Some(n) = number {
        if !int.is_null() {
            *int = n;
        }
        return ERROR_SUCCESS;
    }
    give(&text, buf, cch)
}

// ---- Installierte Produkte ------------------------------------------------------------------

unsafe fn enum_products<T: Unit>(index: u32, buf: *mut T) -> u32 {
    if buf.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    registered::all().get(index as usize).map_or(ERROR_NO_MORE_ITEMS, |p| give_guid(&p.code, buf))
}
unsafe fn enum_related<T: Unit>(code: *const T, reserved: u32, index: u32, buf: *mut T) -> u32 {
    let Some(code) = T::read(code).and_then(|c| normal_code(&c)).filter(|_| reserved == 0 && !buf.is_null()) else {
        return ERROR_INVALID_PARAMETER;
    };
    let list: Vec<Product> = registered::all().into_iter().filter(|p| p.upgrade == code).collect();
    list.get(index as usize).map_or(ERROR_NO_MORE_ITEMS, |p| give_guid(&p.code, buf))
}
/// Kontexte: 2 dieser Benutzer, 4 Maschine (1 = verwaltet gibt es nicht)
fn context(p: &Product) -> u32 {
    if p.machine {
        4
    } else {
        2
    }
}
#[allow(clippy::too_many_arguments)]
unsafe fn enum_products_ex<T: Unit>(
    code: *const T,
    contexts: u32,
    index: u32,
    buf: *mut T,
    ctx: *mut u32,
    sid: *mut T,
    cch: *mut u32,
) -> u32 {
    let code = T::read(code).and_then(|c| normal_code(&c));
    let list = registered::all().into_iter().filter(|p| code.as_ref().is_none_or(|c| *c == p.code) && contexts & context(p) != 0);
    let Some(p) = list.collect::<Vec<_>>().into_iter().nth(index as usize) else { return ERROR_NO_MORE_ITEMS };
    if !buf.is_null() {
        give_guid(&p.code, buf);
    }
    if !ctx.is_null() {
        *ctx = context(&p);
    }
    give(&if p.machine { String::new() } else { super::security::user_sid_text() }, sid, cch)
}
unsafe fn product<T: Unit>(code: *const T) -> Result<Product, u32> {
    let code = T::read(code).and_then(|c| normal_code(&c)).ok_or(ERROR_INVALID_PARAMETER)?;
    registered::load(&code).ok_or(ERROR_UNKNOWN_PRODUCT)
}
unsafe fn product_state<T: Unit>(code: *const T) -> i32 {
    match product(code) {
        Ok(_) => INSTALLSTATE_DEFAULT,
        Err(ERROR_UNKNOWN_PRODUCT) => INSTALLSTATE_UNKNOWN,
        Err(_) => INSTALLSTATE_INVALIDARG,
    }
}
/// Attribut eines Produkts (INSTALLPROPERTY_…)
fn product_info(p: &Product, name: &str) -> Option<String> {
    Some(match name {
        "InstalledProductName" | "ProductName" => p.name.clone(),
        "VersionString" => p.version.clone(),
        "Version" => crate::msi::state::version_number(&p.version).to_string(),
        "VersionMajor" => (crate::msi::state::version_number(&p.version) >> 24).to_string(),
        "VersionMinor" => (crate::msi::state::version_number(&p.version) >> 16 & 0xFF).to_string(),
        "Publisher" => p.publisher.clone(),
        "Language" => p.language.clone(),
        "PackageCode" => p.package_code.clone(),
        "PackageName" => p.source.rsplit('\\').next().unwrap_or("").to_string(),
        "InstallDate" => p.date.clone(),
        "LocalPackage" => p.package(),
        "AssignmentType" => if p.machine { "1" } else { "0" }.into(),
        "State" => "5".into(),
        "RegOwner" => super::sysinfo::user_name(),
        "InstallSource" | "InstallLocation" | "HelpLink" | "HelpTelephone" | "URLInfoAbout" | "URLUpdateInfo" => {
            p.arp(name).unwrap_or_default()
        }
        "ProductIcon" => p.arp("DisplayIcon").unwrap_or_default(),
        "Transforms" | "RegCompany" | "ProductID" | "InstanceType" | "AuthorizedLUAApp" => String::new(),
        _ => return None,
    })
}
unsafe fn get_info<T: Unit>(code: *const T, name: *const T, buf: *mut T, cch: *mut u32) -> u32 {
    let (p, name) = match (product(code), T::read(name)) {
        (Ok(p), Some(n)) => (p, n),
        (Err(e), _) => return e,
        _ => return ERROR_INVALID_PARAMETER,
    };
    product_info(&p, &name).map_or(ERROR_UNKNOWN_PROPERTY, |v| give(&v, buf, cch))
}
unsafe fn get_info_ex<T: Unit>(code: *const T, ctx: u32, name: *const T, buf: *mut T, cch: *mut u32) -> u32 {
    match product(code) {
        Ok(p) if context(&p) == ctx => get_info(code, name, buf, cch),
        Ok(_) => ERROR_UNKNOWN_PRODUCT,
        Err(e) => e,
    }
}
/// Angemeldeter Benutzer, Firma und Seriennummer eines Produkts; Rückgabe ist ein USERINFOSTATE. Eine
/// Seriennummer merkt sich Nocta nicht, sie ist deshalb leer.
unsafe fn user_info<T: Unit>(code: *const T, wanted: [(&str, *mut T, *mut u32); 3]) -> i32 {
    const MORE_DATA: i32 = -3;
    const INVALID_ARG: i32 = -2;
    const UNKNOWN: i32 = -1;
    const PRESENT: i32 = 1;
    let p = match product(code) {
        Ok(p) => p,
        Err(ERROR_UNKNOWN_PRODUCT) => return UNKNOWN,
        Err(_) => return INVALID_ARG,
    };
    if wanted.iter().any(|(_, buf, cch)| !buf.is_null() && cch.is_null()) {
        return INVALID_ARG;
    }
    // Erst alle füllen, damit auch bei zu kleinem Puffer jede Länge stimmt
    let done = wanted.map(|(name, buf, cch)| give(&product_info(&p, name).unwrap_or_default(), buf, cch));
    if done.iter().all(|r| *r == ERROR_SUCCESS) {
        PRESENT
    } else {
        MORE_DATA
    }
}
unsafe fn feature_state<T: Unit>(code: *const T, feature: *const T) -> i32 {
    match (product(code), T::read(feature)) {
        (Ok(p), Some(f)) => p.features.get(&f).copied().unwrap_or(INSTALLSTATE_UNKNOWN),
        (Err(ERROR_UNKNOWN_PRODUCT), _) => INSTALLSTATE_UNKNOWN,
        _ => INSTALLSTATE_INVALIDARG,
    }
}
unsafe fn enum_features<T: Unit>(code: *const T, index: u32, buf: *mut T, parent: *mut T) -> u32 {
    let p = match product(code) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let Some(name) = p.features.keys().nth(index as usize) else { return ERROR_NO_MORE_ITEMS };
    if !parent.is_null() {
        let db = super::paths::to_unix(&p.package()).ok().and_then(|f| Db::open(&f).ok());
        let up = db.and_then(|d| d.find("Feature", "Feature", name).and_then(|r| r.opt("Feature_Parent")));
        let up = up.or_else(|| registered::parent(&p.code, name));
        give_guid(&up.unwrap_or_default(), parent);
    }
    give_guid(name, buf)
}
/// Pfad der Schlüsseldatei einer Komponente; Rückgabe ist ein INSTALLSTATE
unsafe fn component_path<T: Unit>(code: Option<Result<Product, u32>>, component: *const T, buf: *mut T, cch: *mut u32) -> i32 {
    let Some(guid) = T::read(component).and_then(|c| normal_code(&c)) else { return INSTALLSTATE_INVALIDARG };
    let products = match code {
        Some(Ok(p)) => vec![p],
        Some(Err(_)) => return INSTALLSTATE_UNKNOWN,
        None => registered::all(),
    };
    let Some(path) = products.iter().find_map(|p| p.components.get(&guid)) else { return INSTALLSTATE_UNKNOWN };
    // „02:\Software\…“: Der Schlüsselpfad ist ein Registry-Schlüssel, keine Datei
    let in_registry = path.as_bytes().get(2) == Some(&b':');
    if !in_registry && !super::paths::to_unix(path).is_ok_and(|p| p.exists()) {
        return INSTALLSTATE_ABSENT;
    }
    match give(path, buf, cch) {
        ERROR_SUCCESS => INSTALLSTATE_LOCAL,
        _ => -3, // INSTALLSTATE_MOREDATA
    }
}
unsafe fn product_of_component<T: Unit>(component: *const T, buf: *mut T) -> u32 {
    let Some(guid) = T::read(component).and_then(|c| normal_code(&c)).filter(|_| !buf.is_null()) else { return ERROR_INVALID_PARAMETER };
    let owner = registered::all().into_iter().find(|p| p.components.contains_key(&guid));
    owner.map_or(ERROR_UNKNOWN_COMPONENT, |p| give_guid(&p.code, buf))
}
/// Produkte, die eine Komponente benutzen, der Reihe nach
unsafe fn enum_clients<T: Unit>(component: *const T, index: u32, buf: *mut T) -> u32 {
    let Some(guid) = T::read(component).and_then(|c| normal_code(&c)).filter(|_| !buf.is_null()) else { return ERROR_INVALID_PARAMETER };
    let owners: Vec<Product> = registered::all().into_iter().filter(|p| p.components.contains_key(&guid)).collect();
    match owners.get(index as usize) {
        Some(p) => give_guid(&p.code, buf),
        None if owners.is_empty() => ERROR_UNKNOWN_COMPONENT,
        None => ERROR_NO_MORE_ITEMS,
    }
}
/// Zu einer Gruppe veröffentlichte Komponenten, mit dem Produkt, dem sie gehören
unsafe fn published<T: Unit>(category: *const T) -> Result<Vec<(Product, Published)>, u32> {
    let id = T::read(category).and_then(|c| normal_code(&c)).ok_or(ERROR_INVALID_PARAMETER)?;
    let of = |p: Product| p.published.clone().into_iter().filter(|q| q.category == id).map(move |q| (p.clone(), q)).collect::<Vec<_>>();
    let list: Vec<_> = registered::all().into_iter().flat_map(of).collect();
    if list.is_empty() {
        Err(ERROR_UNKNOWN_COMPONENT)
    } else {
        Ok(list)
    }
}
unsafe fn enum_qualifiers<T: Unit>(
    category: *const T,
    index: u32,
    (qualifier, qualifier_len): (*mut T, *mut u32),
    (data, data_len): (*mut T, *mut u32),
) -> u32 {
    let list = match published(category) {
        Ok(l) => l,
        Err(e) => return e,
    };
    let Some((_, p)) = list.get(index as usize) else { return ERROR_NO_MORE_ITEMS };
    match (give(&p.qualifier, qualifier, qualifier_len), give(&p.data, data, data_len)) {
        (ERROR_SUCCESS, r) => r,
        (e, _) => e,
    }
}
/// Pfad einer veröffentlichten Komponente. Nachinstallieren (`mode`) kann Nocta nicht: Fehlt die
/// Datei, meldet die Funktion das.
unsafe fn provide_qualified<T: Unit>(category: *const T, qualifier: *const T, code: *const T, buf: *mut T, cch: *mut u32) -> u32 {
    let list = match published(category) {
        Ok(l) => l,
        Err(e) => return e,
    };
    let Some(qualifier) = T::read(qualifier) else { return ERROR_INVALID_PARAMETER };
    let code = T::read(code).and_then(|c| normal_code(&c));
    let wanted =
        |(p, q): &&(Product, Published)| q.qualifier.eq_ignore_ascii_case(&qualifier) && code.as_ref().is_none_or(|c| *c == p.code);
    let Some((product, entry)) = list.iter().find(wanted) else { return ERROR_INDEX_ABSENT };
    match product.components.get(&entry.component) {
        Some(path) if super::paths::to_unix(path).is_ok_and(|p| p.exists()) => give(path, buf, cch),
        _ => ERROR_FILE_NOT_FOUND,
    }
}
unsafe fn verify_package<T: Unit>(path: *const T) -> u32 {
    match T::read(path).and_then(|p| super::paths::to_unix(&p).ok()) {
        Some(p) if !p.exists() => 1619, // ERROR_INSTALL_PACKAGE_OPEN_FAILED
        Some(p) if msi::db::is_package(&p) => ERROR_SUCCESS,
        Some(_) => 1620, // ERROR_INSTALL_PACKAGE_INVALID
        None => ERROR_INVALID_PARAMETER,
    }
}

// ---- Installieren aus Programmen heraus -------------------------------------------------------

/// MsiSetInternalUI; Vorgabe von Windows ist INSTALLUILEVEL_BASIC
static UI_LEVEL: AtomicI32 = AtomicI32::new(3);
static LOG: Mutex<Option<(String, bool)>> = Mutex::new(None);

extern "win64" fn MsiSetInternalUI(level: i32, _hwnd: usize) -> i32 {
    let old = UI_LEVEL.load(Ordering::Relaxed);
    // INSTALLUILEVEL_NOCHANGE (0) fragt nur ab
    if level != 0 {
        UI_LEVEL.store(if level & 7 == 1 { 3 } else { level }, Ordering::Relaxed);
    }
    old
}
/// Eigene Oberfläche des Programms für Installationen: (Handler, Filter, Kontext), je einmal für A
/// und W. Nocta meldet Installationen in einem eigenen Prozess und ruft den Handler nie auf
/// (KI-PE-075).
static EXTERNAL_UI: Mutex<[(usize, u32, usize); 2]> = Mutex::new([(0, 0, 0); 2]);
fn set_external_ui(wide: bool, handler: usize, filter: u32, context: usize) -> usize {
    std::mem::replace(&mut EXTERNAL_UI.lock().unwrap()[wide as usize], (handler, filter, context)).0
}
unsafe fn enable_log<T: Unit>(mode: u32, path: *const T, attributes: u32) -> u32 {
    *LOG.lock().unwrap() = T::read(path).filter(|p| mode != 0 && !p.is_empty()).map(|p| (p, attributes & 1 != 0));
    ERROR_SUCCESS
}
/// `EIGENSCHAFT=Wert "MIT LEERZEICHEN=a b"`
fn command_props(line: &str) -> Result<Vec<(String, String)>, u32> {
    let args = super::process::split_command_line(&format!("x {line}"));
    let pairs = args[1..].iter().filter(|a| !a.trim().is_empty());
    pairs.map(|a| a.split_once('=').map(|(k, v)| (k.to_uppercase(), v.to_string())).ok_or(1639)).collect()
}
fn perform(job: Job, line: &str) -> u32 {
    let props = match command_props(line) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let req = Request { job, props, ui: Ui::from_level(UI_LEVEL.load(Ordering::Relaxed)), log: LOG.lock().unwrap().clone() };
    match msi::run(&req) {
        Ok(c) => c,
        Err(f) => {
            eprintln!("nocta-pe: Windows Installer: {}", f.text);
            f.code
        }
    }
}
unsafe fn install_product<T: Unit>(path: *const T, line: *const T) -> u32 {
    let Some(path) = T::read(path) else { return ERROR_INVALID_PARAMETER };
    perform(Job::Install(path), &T::read(line).unwrap_or_default())
}
unsafe fn configure<T: Unit>(code: *const T, state: i32, line: *const T) -> u32 {
    let p = match product(code) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let line = T::read(line).unwrap_or_default();
    match state {
        INSTALLSTATE_ABSENT => perform(Job::Remove(p.code), &line),
        INSTALLSTATE_LOCAL | INSTALLSTATE_DEFAULT => perform(Job::Install(p.code), &line),
        _ => ERROR_INVALID_PARAMETER,
    }
}
unsafe fn reinstall<T: Unit>(code: *const T) -> u32 {
    match product(code) {
        Ok(p) => perform(Job::Repair(p.code), ""),
        Err(e) => e,
    }
}

// ---- A- und W-Fassungen -----------------------------------------------------------------------

unsafe extern "win64" fn MsiGetPropertyW(h: u32, name: *const u16, buf: *mut u16, cch: *mut u32) -> u32 {
    get_property(h, name, buf, cch)
}
unsafe extern "win64" fn MsiGetPropertyA(h: u32, name: *const u8, buf: *mut u8, cch: *mut u32) -> u32 {
    get_property(h, name, buf, cch)
}
unsafe extern "win64" fn MsiSetPropertyW(h: u32, name: *const u16, value: *const u16) -> u32 {
    set_property(h, name, value)
}
unsafe extern "win64" fn MsiSetPropertyA(h: u32, name: *const u8, value: *const u8) -> u32 {
    set_property(h, name, value)
}
unsafe extern "win64" fn MsiDoActionW(h: u32, action: *const u16) -> u32 {
    do_action(h, action)
}
unsafe extern "win64" fn MsiDoActionA(h: u32, action: *const u8) -> u32 {
    do_action(h, action)
}
unsafe extern "win64" fn MsiEvaluateConditionW(h: u32, text: *const u16) -> i32 {
    evaluate(h, text)
}
unsafe extern "win64" fn MsiEvaluateConditionA(h: u32, text: *const u8) -> i32 {
    evaluate(h, text)
}
unsafe extern "win64" fn MsiGetTargetPathW(h: u32, folder: *const u16, buf: *mut u16, cch: *mut u32) -> u32 {
    target_path(h, folder, buf, cch)
}
unsafe extern "win64" fn MsiGetTargetPathA(h: u32, folder: *const u8, buf: *mut u8, cch: *mut u32) -> u32 {
    target_path(h, folder, buf, cch)
}
unsafe extern "win64" fn MsiSetTargetPathW(h: u32, folder: *const u16, path: *const u16) -> u32 {
    set_property(h, folder, path)
}
unsafe extern "win64" fn MsiSetTargetPathA(h: u32, folder: *const u8, path: *const u8) -> u32 {
    set_property(h, folder, path)
}
unsafe extern "win64" fn MsiGetFeatureStateW(h: u32, name: *const u16, installed: *mut i32, action: *mut i32) -> u32 {
    states(h, name, installed, action, true)
}
unsafe extern "win64" fn MsiGetFeatureStateA(h: u32, name: *const u8, installed: *mut i32, action: *mut i32) -> u32 {
    states(h, name, installed, action, true)
}
unsafe extern "win64" fn MsiGetComponentStateW(h: u32, name: *const u16, installed: *mut i32, action: *mut i32) -> u32 {
    states(h, name, installed, action, false)
}
unsafe extern "win64" fn MsiGetComponentStateA(h: u32, name: *const u8, installed: *mut i32, action: *mut i32) -> u32 {
    states(h, name, installed, action, false)
}
unsafe extern "win64" fn MsiSetFeatureStateW(h: u32, name: *const u16, state: i32) -> u32 {
    set_feature_state(h, name, state)
}
unsafe extern "win64" fn MsiSetFeatureStateA(h: u32, name: *const u8, state: i32) -> u32 {
    set_feature_state(h, name, state)
}
unsafe extern "win64" fn MsiFormatRecordW(h: u32, record: u32, buf: *mut u16, cch: *mut u32) -> u32 {
    format_api(h, record, buf, cch)
}
unsafe extern "win64" fn MsiFormatRecordA(h: u32, record: u32, buf: *mut u8, cch: *mut u32) -> u32 {
    format_api(h, record, buf, cch)
}
unsafe extern "win64" fn MsiOpenDatabaseW(path: *const u16, persist: usize, out: *mut u32) -> u32 {
    open_database(path, persist, out)
}
unsafe extern "win64" fn MsiOpenDatabaseA(path: *const u8, persist: usize, out: *mut u32) -> u32 {
    open_database(path, persist, out)
}
unsafe extern "win64" fn MsiDatabaseOpenViewW(h: u32, sql: *const u16, out: *mut u32) -> u32 {
    open_view(h, sql, out)
}
unsafe extern "win64" fn MsiDatabaseOpenViewA(h: u32, sql: *const u8, out: *mut u32) -> u32 {
    open_view(h, sql, out)
}
unsafe extern "win64" fn MsiDatabaseIsTablePersistentW(h: u32, table: *const u16) -> i32 {
    table_persistent(h, table)
}
unsafe extern "win64" fn MsiDatabaseIsTablePersistentA(h: u32, table: *const u8) -> i32 {
    table_persistent(h, table)
}
unsafe extern "win64" fn MsiDatabaseGetPrimaryKeysW(h: u32, table: *const u16, out: *mut u32) -> u32 {
    primary_keys(h, table, out)
}
unsafe extern "win64" fn MsiDatabaseGetPrimaryKeysA(h: u32, table: *const u8, out: *mut u32) -> u32 {
    primary_keys(h, table, out)
}
unsafe extern "win64" fn MsiRecordGetStringW(h: u32, field: u32, buf: *mut u16, cch: *mut u32) -> u32 {
    record_string(h, field, buf, cch)
}
unsafe extern "win64" fn MsiRecordGetStringA(h: u32, field: u32, buf: *mut u8, cch: *mut u32) -> u32 {
    record_string(h, field, buf, cch)
}
unsafe extern "win64" fn MsiRecordSetStringW(h: u32, field: u32, value: *const u16) -> u32 {
    set_record_string(h, field, value)
}
unsafe extern "win64" fn MsiRecordSetStringA(h: u32, field: u32, value: *const u8) -> u32 {
    set_record_string(h, field, value)
}
unsafe extern "win64" fn MsiGetSummaryInformationW(db: u32, path: *const u16, updates: u32, out: *mut u32) -> u32 {
    summary(db, path, updates, out)
}
unsafe extern "win64" fn MsiGetSummaryInformationA(db: u32, path: *const u8, updates: u32, out: *mut u32) -> u32 {
    summary(db, path, updates, out)
}
unsafe extern "win64" fn MsiSummaryInfoGetPropertyW(
    h: u32,
    id: u32,
    kind: *mut u32,
    int: *mut i32,
    time: usize,
    buf: *mut u16,
    cch: *mut u32,
) -> u32 {
    summary_property(h, id, kind, int, time, buf, cch)
}
unsafe extern "win64" fn MsiSummaryInfoGetPropertyA(
    h: u32,
    id: u32,
    kind: *mut u32,
    int: *mut i32,
    time: usize,
    buf: *mut u8,
    cch: *mut u32,
) -> u32 {
    summary_property(h, id, kind, int, time, buf, cch)
}
unsafe extern "win64" fn MsiEnumProductsW(index: u32, buf: *mut u16) -> u32 {
    enum_products(index, buf)
}
unsafe extern "win64" fn MsiEnumProductsA(index: u32, buf: *mut u8) -> u32 {
    enum_products(index, buf)
}
unsafe extern "win64" fn MsiEnumRelatedProductsW(code: *const u16, reserved: u32, index: u32, buf: *mut u16) -> u32 {
    enum_related(code, reserved, index, buf)
}
unsafe extern "win64" fn MsiEnumRelatedProductsA(code: *const u8, reserved: u32, index: u32, buf: *mut u8) -> u32 {
    enum_related(code, reserved, index, buf)
}
unsafe extern "win64" fn MsiEnumProductsExW(
    code: *const u16,
    _sid: *const u16,
    contexts: u32,
    index: u32,
    buf: *mut u16,
    ctx: *mut u32,
    sid: *mut u16,
    cch: *mut u32,
) -> u32 {
    enum_products_ex(code, contexts, index, buf, ctx, sid, cch)
}
unsafe extern "win64" fn MsiEnumProductsExA(
    code: *const u8,
    _sid: *const u8,
    contexts: u32,
    index: u32,
    buf: *mut u8,
    ctx: *mut u32,
    sid: *mut u8,
    cch: *mut u32,
) -> u32 {
    enum_products_ex(code, contexts, index, buf, ctx, sid, cch)
}
unsafe extern "win64" fn MsiQueryProductStateW(code: *const u16) -> i32 {
    product_state(code)
}
unsafe extern "win64" fn MsiQueryProductStateA(code: *const u8) -> i32 {
    product_state(code)
}
unsafe extern "win64" fn MsiGetProductInfoW(code: *const u16, name: *const u16, buf: *mut u16, cch: *mut u32) -> u32 {
    get_info(code, name, buf, cch)
}
unsafe extern "win64" fn MsiGetProductInfoA(code: *const u8, name: *const u8, buf: *mut u8, cch: *mut u32) -> u32 {
    get_info(code, name, buf, cch)
}
unsafe extern "win64" fn MsiGetUserInfoW(
    code: *const u16,
    user: *mut u16,
    user_len: *mut u32,
    firm: *mut u16,
    firm_len: *mut u32,
    serial: *mut u16,
    serial_len: *mut u32,
) -> i32 {
    user_info(code, [("RegOwner", user, user_len), ("RegCompany", firm, firm_len), ("ProductID", serial, serial_len)])
}
unsafe extern "win64" fn MsiGetUserInfoA(
    code: *const u8,
    user: *mut u8,
    user_len: *mut u32,
    firm: *mut u8,
    firm_len: *mut u32,
    serial: *mut u8,
    serial_len: *mut u32,
) -> i32 {
    user_info(code, [("RegOwner", user, user_len), ("RegCompany", firm, firm_len), ("ProductID", serial, serial_len)])
}
unsafe extern "win64" fn MsiGetProductInfoExW(
    code: *const u16,
    _sid: *const u16,
    ctx: u32,
    name: *const u16,
    buf: *mut u16,
    cch: *mut u32,
) -> u32 {
    get_info_ex(code, ctx, name, buf, cch)
}
unsafe extern "win64" fn MsiGetProductInfoExA(
    code: *const u8,
    _sid: *const u8,
    ctx: u32,
    name: *const u8,
    buf: *mut u8,
    cch: *mut u32,
) -> u32 {
    get_info_ex(code, ctx, name, buf, cch)
}
unsafe extern "win64" fn MsiQueryFeatureStateW(code: *const u16, feature: *const u16) -> i32 {
    feature_state(code, feature)
}
unsafe extern "win64" fn MsiQueryFeatureStateA(code: *const u8, feature: *const u8) -> i32 {
    feature_state(code, feature)
}
unsafe extern "win64" fn MsiEnumFeaturesW(code: *const u16, index: u32, buf: *mut u16, parent: *mut u16) -> u32 {
    enum_features(code, index, buf, parent)
}
unsafe extern "win64" fn MsiEnumFeaturesA(code: *const u8, index: u32, buf: *mut u8, parent: *mut u8) -> u32 {
    enum_features(code, index, buf, parent)
}
unsafe extern "win64" fn MsiGetComponentPathW(code: *const u16, component: *const u16, buf: *mut u16, cch: *mut u32) -> i32 {
    component_path(Some(product(code)), component, buf, cch)
}
unsafe extern "win64" fn MsiGetComponentPathA(code: *const u8, component: *const u8, buf: *mut u8, cch: *mut u32) -> i32 {
    component_path(Some(product(code)), component, buf, cch)
}
unsafe extern "win64" fn MsiLocateComponentW(component: *const u16, buf: *mut u16, cch: *mut u32) -> i32 {
    component_path(None, component, buf, cch)
}
unsafe extern "win64" fn MsiLocateComponentA(component: *const u8, buf: *mut u8, cch: *mut u32) -> i32 {
    component_path(None, component, buf, cch)
}
unsafe extern "win64" fn MsiGetProductCodeW(component: *const u16, buf: *mut u16) -> u32 {
    product_of_component(component, buf)
}
unsafe extern "win64" fn MsiGetProductCodeA(component: *const u8, buf: *mut u8) -> u32 {
    product_of_component(component, buf)
}
unsafe extern "win64" fn MsiEnumClientsW(component: *const u16, index: u32, buf: *mut u16) -> u32 {
    enum_clients(component, index, buf)
}
unsafe extern "win64" fn MsiEnumComponentQualifiersW(
    category: *const u16,
    index: u32,
    qualifier: *mut u16,
    qualifier_len: *mut u32,
    data: *mut u16,
    data_len: *mut u32,
) -> u32 {
    enum_qualifiers(category, index, (qualifier, qualifier_len), (data, data_len))
}
unsafe extern "win64" fn MsiProvideQualifiedComponentW(
    category: *const u16,
    qualifier: *const u16,
    _mode: u32,
    path: *mut u16,
    path_len: *mut u32,
) -> u32 {
    provide_qualified(category, qualifier, std::ptr::null(), path, path_len)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn MsiProvideQualifiedComponentExW(
    category: *const u16,
    qualifier: *const u16,
    _mode: u32,
    product: *const u16,
    _unused1: u32,
    _unused2: u32,
    path: *mut u16,
    path_len: *mut u32,
) -> u32 {
    provide_qualified(category, qualifier, product, path, path_len)
}
/// Windows zählt mit, wie oft ein Feature benutzt wird; Nocta meldet nur seinen Stand
unsafe extern "win64" fn MsiUseFeatureW(code: *const u16, feature: *const u16) -> i32 {
    feature_state(code, feature)
}
unsafe extern "win64" fn MsiUseFeatureExW(code: *const u16, feature: *const u16, _mode: u32, reserved: u32) -> i32 {
    if reserved != 0 {
        return INSTALLSTATE_INVALIDARG;
    }
    feature_state(code, feature)
}
extern "win64" fn MsiSetExternalUIW(handler: usize, filter: u32, context: usize) -> usize {
    set_external_ui(true, handler, filter, context)
}
unsafe extern "win64" fn MsiEnumClientsA(component: *const u8, index: u32, buf: *mut u8) -> u32 {
    enum_clients(component, index, buf)
}
unsafe extern "win64" fn MsiEnumComponentQualifiersA(
    category: *const u8,
    index: u32,
    qualifier: *mut u8,
    qualifier_len: *mut u32,
    data: *mut u8,
    data_len: *mut u32,
) -> u32 {
    enum_qualifiers(category, index, (qualifier, qualifier_len), (data, data_len))
}
unsafe extern "win64" fn MsiProvideQualifiedComponentA(
    category: *const u8,
    qualifier: *const u8,
    _mode: u32,
    path: *mut u8,
    path_len: *mut u32,
) -> u32 {
    provide_qualified(category, qualifier, std::ptr::null(), path, path_len)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn MsiProvideQualifiedComponentExA(
    category: *const u8,
    qualifier: *const u8,
    _mode: u32,
    product: *const u8,
    _unused1: u32,
    _unused2: u32,
    path: *mut u8,
    path_len: *mut u32,
) -> u32 {
    provide_qualified(category, qualifier, product, path, path_len)
}
/// Windows zählt mit, wie oft ein Feature benutzt wird; Nocta meldet nur seinen Stand
unsafe extern "win64" fn MsiUseFeatureA(code: *const u8, feature: *const u8) -> i32 {
    feature_state(code, feature)
}
unsafe extern "win64" fn MsiUseFeatureExA(code: *const u8, feature: *const u8, _mode: u32, reserved: u32) -> i32 {
    if reserved != 0 {
        return INSTALLSTATE_INVALIDARG;
    }
    feature_state(code, feature)
}
extern "win64" fn MsiSetExternalUIA(handler: usize, filter: u32, context: usize) -> usize {
    set_external_ui(false, handler, filter, context)
}
unsafe extern "win64" fn MsiVerifyPackageW(path: *const u16) -> u32 {
    verify_package(path)
}
unsafe extern "win64" fn MsiVerifyPackageA(path: *const u8) -> u32 {
    verify_package(path)
}
unsafe extern "win64" fn MsiEnableLogW(mode: u32, path: *const u16, attributes: u32) -> u32 {
    enable_log(mode, path, attributes)
}
unsafe extern "win64" fn MsiEnableLogA(mode: u32, path: *const u8, attributes: u32) -> u32 {
    enable_log(mode, path, attributes)
}
unsafe extern "win64" fn MsiInstallProductW(path: *const u16, line: *const u16) -> u32 {
    install_product(path, line)
}
unsafe extern "win64" fn MsiInstallProductA(path: *const u8, line: *const u8) -> u32 {
    install_product(path, line)
}
unsafe extern "win64" fn MsiConfigureProductW(code: *const u16, _level: i32, state: i32) -> u32 {
    configure(code, state, std::ptr::null::<u16>())
}
unsafe extern "win64" fn MsiConfigureProductA(code: *const u8, _level: i32, state: i32) -> u32 {
    configure(code, state, std::ptr::null::<u8>())
}
unsafe extern "win64" fn MsiConfigureProductExW(code: *const u16, _level: i32, state: i32, line: *const u16) -> u32 {
    configure(code, state, line)
}
unsafe extern "win64" fn MsiConfigureProductExA(code: *const u8, _level: i32, state: i32, line: *const u8) -> u32 {
    configure(code, state, line)
}
unsafe extern "win64" fn MsiReinstallProductW(code: *const u16, _mode: u32) -> u32 {
    reinstall(code)
}
unsafe extern "win64" fn MsiReinstallProductA(code: *const u8, _mode: u32) -> u32 {
    reinstall(code)
}

/// Namen zu den Ordinalzahlen der msi.dll ab 5, aus Microsofts Importbibliothek `Msi.Lib`
/// (NuGet-Paket Microsoft.Windows.SDK.CPP.x64 10.0.26100.1).
const ORDINALS: &[&str] = &[
    "MsiAdvertiseProductA",
    "MsiAdvertiseProductW",
    "MsiCloseAllHandles",
    "MsiCloseHandle",
    "MsiCollectUserInfoA",
    "MsiCollectUserInfoW",
    "MsiConfigureFeatureA",
    "MsiConfigureFeatureFromDescriptorA",
    "MsiConfigureFeatureFromDescriptorW",
    "MsiConfigureFeatureW",
    "MsiConfigureProductA",
    "MsiConfigureProductW",
    "MsiCreateRecord",
    "MsiDatabaseApplyTransformA",
    "MsiDatabaseApplyTransformW",
    "MsiDatabaseCommit",
    "MsiDatabaseExportA",
    "MsiDatabaseExportW",
    "MsiDatabaseGenerateTransformA",
    "MsiDatabaseGenerateTransformW",
    "MsiDatabaseGetPrimaryKeysA",
    "MsiDatabaseGetPrimaryKeysW",
    "MsiDatabaseImportA",
    "MsiDatabaseImportW",
    "MsiDatabaseMergeA",
    "MsiDatabaseMergeW",
    "MsiDatabaseOpenViewA",
    "MsiDatabaseOpenViewW",
    "MsiDoActionA",
    "MsiDoActionW",
    "MsiEnableUIPreview",
    "MsiEnumClientsA",
    "MsiEnumClientsW",
    "MsiEnumComponentQualifiersA",
    "MsiEnumComponentQualifiersW",
    "MsiEnumComponentsA",
    "MsiEnumComponentsW",
    "MsiEnumFeaturesA",
    "MsiEnumFeaturesW",
    "MsiEnumProductsA",
    "MsiEnumProductsW",
    "MsiEvaluateConditionA",
    "MsiEvaluateConditionW",
    "MsiGetLastErrorRecord",
    "MsiGetActiveDatabase",
    "MsiGetComponentStateA",
    "MsiGetComponentStateW",
    "MsiGetDatabaseState",
    "MsiGetFeatureCostA",
    "MsiGetFeatureCostW",
    "MsiGetFeatureInfoA",
    "MsiGetFeatureInfoW",
    "MsiGetFeatureStateA",
    "MsiGetFeatureStateW",
    "MsiGetFeatureUsageA",
    "MsiGetFeatureUsageW",
    "MsiGetFeatureValidStatesA",
    "MsiGetFeatureValidStatesW",
    "MsiGetLanguage",
    "MsiGetMode",
    "MsiGetProductCodeA",
    "MsiGetProductCodeW",
    "MsiGetProductInfoA",
    "MsiGetProductInfoFromScriptA",
    "MsiGetProductInfoFromScriptW",
    "MsiGetProductInfoW",
    "MsiGetProductPropertyA",
    "MsiGetProductPropertyW",
    "MsiGetPropertyA",
    "MsiGetPropertyW",
    "MsiGetSourcePathA",
    "MsiGetSourcePathW",
    "MsiGetSummaryInformationA",
    "MsiGetSummaryInformationW",
    "MsiGetTargetPathA",
    "MsiGetTargetPathW",
    "MsiGetUserInfoA",
    "MsiGetUserInfoW",
    "MsiInstallMissingComponentA",
    "MsiInstallMissingComponentW",
    "MsiInstallMissingFileA",
    "MsiInstallMissingFileW",
    "MsiInstallProductA",
    "MsiInstallProductW",
    "MsiLocateComponentA",
    "MsiLocateComponentW",
    "MsiOpenDatabaseA",
    "MsiOpenDatabaseW",
    "MsiOpenPackageA",
    "MsiOpenPackageW",
    "MsiOpenProductA",
    "MsiOpenProductW",
    "MsiPreviewBillboardA",
    "MsiPreviewBillboardW",
    "MsiPreviewDialogA",
    "MsiPreviewDialogW",
    "MsiProcessAdvertiseScriptA",
    "MsiProcessAdvertiseScriptW",
    "MsiProcessMessage",
    "MsiProvideComponentA",
    "MsiProvideComponentFromDescriptorA",
    "MsiProvideComponentFromDescriptorW",
    "MsiProvideComponentW",
    "MsiProvideQualifiedComponentA",
    "MsiProvideQualifiedComponentW",
    "MsiQueryFeatureStateA",
    "MsiQueryFeatureStateW",
    "MsiQueryProductStateA",
    "MsiQueryProductStateW",
    "MsiRecordDataSize",
    "MsiRecordGetFieldCount",
    "MsiRecordGetInteger",
    "MsiRecordGetStringA",
    "MsiRecordGetStringW",
    "MsiRecordIsNull",
    "MsiRecordReadStream",
    "MsiRecordSetInteger",
    "MsiRecordSetStreamA",
    "MsiRecordSetStreamW",
    "MsiRecordSetStringA",
    "MsiRecordSetStringW",
    "MsiReinstallFeatureA",
    "MsiReinstallFeatureFromDescriptorA",
    "MsiReinstallFeatureFromDescriptorW",
    "MsiReinstallFeatureW",
    "MsiReinstallProductA",
    "MsiReinstallProductW",
    "MsiSequenceA",
    "MsiSequenceW",
    "MsiSetComponentStateA",
    "MsiSetComponentStateW",
    "MsiSetExternalUIA",
    "MsiSetExternalUIW",
    "MsiSetFeatureStateA",
    "MsiSetFeatureStateW",
    "MsiSetInstallLevel",
    "MsiSetInternalUI",
    "MsiVerifyDiskSpace",
    "MsiSetMode",
    "MsiSetPropertyA",
    "MsiSetPropertyW",
    "MsiSetTargetPathA",
    "MsiSetTargetPathW",
    "MsiSummaryInfoGetPropertyA",
    "MsiSummaryInfoGetPropertyCount",
    "MsiSummaryInfoGetPropertyW",
    "MsiSummaryInfoPersist",
    "MsiSummaryInfoSetPropertyA",
    "MsiSummaryInfoSetPropertyW",
    "MsiUseFeatureA",
    "MsiUseFeatureW",
    "MsiVerifyPackageA",
    "MsiVerifyPackageW",
    "MsiViewClose",
    "MsiViewExecute",
    "MsiViewFetch",
    "MsiViewGetErrorA",
    "MsiViewGetErrorW",
    "MsiViewModify",
    "MsiDatabaseIsTablePersistentA",
    "MsiDatabaseIsTablePersistentW",
    "MsiViewGetColumnInfo",
    "MsiRecordClearData",
    "MsiEnableLogA",
    "MsiEnableLogW",
    "MsiFormatRecordA",
    "MsiFormatRecordW",
    "MsiGetComponentPathA",
    "MsiGetComponentPathW",
    "MsiApplyPatchA",
    "MsiApplyPatchW",
    "MsiAdvertiseScriptA",
    "MsiAdvertiseScriptW",
    "MsiGetPatchInfoA",
    "MsiGetPatchInfoW",
    "MsiEnumPatchesA",
    "MsiEnumPatchesW",
    "DllGetVersion",
    "MsiGetProductCodeFromPackageCodeA",
    "MsiGetProductCodeFromPackageCodeW",
    "MsiCreateTransformSummaryInfoA",
    "MsiCreateTransformSummaryInfoW",
    "MsiQueryFeatureStateFromDescriptorA",
    "MsiQueryFeatureStateFromDescriptorW",
    "MsiConfigureProductExA",
    "MsiConfigureProductExW",
    "MsiInvalidateFeatureCache",
    "MsiUseFeatureExA",
    "MsiUseFeatureExW",
    "MsiGetFileVersionA",
    "MsiGetFileVersionW",
    "MsiLoadStringA",
    "MsiLoadStringW",
    "MsiMessageBoxA",
    "MsiMessageBoxW",
    "MsiDecomposeDescriptorA",
    "MsiDecomposeDescriptorW",
    "MsiProvideQualifiedComponentExA",
    "MsiProvideQualifiedComponentExW",
    "MsiEnumRelatedProductsA",
    "MsiEnumRelatedProductsW",
    "MsiSetFeatureAttributesA",
    "MsiSetFeatureAttributesW",
    "MsiSourceListClearAllA",
    "MsiSourceListClearAllW",
    "MsiSourceListAddSourceA",
    "MsiSourceListAddSourceW",
    "MsiSourceListForceResolutionA",
    "MsiSourceListForceResolutionW",
    "MsiIsProductElevatedA",
    "MsiIsProductElevatedW",
    "MsiGetShortcutTargetA",
    "MsiGetShortcutTargetW",
    "MsiGetFileHashA",
    "MsiGetFileHashW",
    "MsiEnumComponentCostsA",
    "MsiEnumComponentCostsW",
    "MsiCreateAndVerifyInstallerDirectory",
    "MsiGetFileSignatureInformationA",
    "MsiGetFileSignatureInformationW",
    "MsiProvideAssemblyA",
    "MsiProvideAssemblyW",
    "MsiAdvertiseProductExA",
    "MsiAdvertiseProductExW",
    "MsiNotifySidChangeA",
    "MsiNotifySidChangeW",
    "MsiOpenPackageExA",
    "MsiOpenPackageExW",
    "MsiDeleteUserDataA",
    "MsiDeleteUserDataW",
    "Migrate10CachedPackagesA",
    "Migrate10CachedPackagesW",
    "MsiRemovePatchesA",
    "MsiRemovePatchesW",
    "MsiApplyMultiplePatchesA",
    "MsiApplyMultiplePatchesW",
    "MsiExtractPatchXMLDataA",
    "MsiExtractPatchXMLDataW",
    "MsiGetPatchInfoExA",
    "MsiGetPatchInfoExW",
    "MsiEnumProductsExA",
    "MsiEnumProductsExW",
    "MsiGetProductInfoExA",
    "MsiGetProductInfoExW",
    "MsiQueryComponentStateA",
    "MsiQueryComponentStateW",
    "MsiQueryFeatureStateExA",
    "MsiQueryFeatureStateExW",
    "MsiDeterminePatchSequenceA",
    "MsiDeterminePatchSequenceW",
    "MsiSourceListAddSourceExA",
    "MsiSourceListAddSourceExW",
    "MsiSourceListClearSourceA",
    "MsiSourceListClearSourceW",
    "MsiSourceListClearAllExA",
    "MsiSourceListClearAllExW",
    "MsiSourceListForceResolutionExA",
    "MsiSourceListForceResolutionExW",
    "MsiSourceListEnumSourcesA",
    "MsiSourceListEnumSourcesW",
    "MsiSourceListGetInfoA",
    "MsiSourceListGetInfoW",
    "MsiSourceListSetInfoA",
    "MsiSourceListSetInfoW",
    "MsiEnumPatchesExA",
    "MsiEnumPatchesExW",
    "MsiSourceListEnumMediaDisksA",
    "MsiSourceListEnumMediaDisksW",
    "MsiSourceListAddMediaDiskA",
    "MsiSourceListAddMediaDiskW",
    "MsiSourceListClearMediaDiskA",
    "MsiSourceListClearMediaDiskW",
    "MsiDetermineApplicablePatchesA",
    "MsiDetermineApplicablePatchesW",
    "MsiMessageBoxExA",
    "MsiMessageBoxExW",
    "MsiSetExternalUIRecord",
    "MsiGetPatchFileListA",
    "MsiGetPatchFileListW",
    "MsiBeginTransactionA",
    "MsiBeginTransactionW",
    "MsiEndTransaction",
    "MsiJoinTransaction",
    "MsiSetOfflineContextW",
    "MsiEnumComponentsExA",
    "MsiEnumComponentsExW",
    "MsiEnumClientsExA",
    "MsiEnumClientsExW",
    "MsiGetComponentPathExA",
    "MsiGetComponentPathExW",
];
pub fn ordinal_name(n: u16) -> Option<&'static str> {
    ORDINALS.get(n.checked_sub(5)? as usize).copied()
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        MsiGetPropertyW,
        MsiGetPropertyA,
        MsiSetPropertyW,
        MsiSetPropertyA,
        MsiDoActionW,
        MsiDoActionA,
        MsiEvaluateConditionW,
        MsiEvaluateConditionA,
        MsiGetTargetPathW,
        MsiGetTargetPathA,
        MsiSetTargetPathW,
        MsiSetTargetPathA,
        MsiGetFeatureStateW,
        MsiGetFeatureStateA,
        MsiGetComponentStateW,
        MsiGetComponentStateA,
        MsiSetFeatureStateW,
        MsiSetFeatureStateA,
        MsiFormatRecordW,
        MsiFormatRecordA,
        MsiOpenDatabaseW,
        MsiOpenDatabaseA,
        MsiDatabaseOpenViewW,
        MsiDatabaseOpenViewA,
        MsiDatabaseIsTablePersistentW,
        MsiDatabaseIsTablePersistentA,
        MsiDatabaseGetPrimaryKeysW,
        MsiDatabaseGetPrimaryKeysA,
        MsiRecordGetStringW,
        MsiRecordGetStringA,
        MsiRecordSetStringW,
        MsiRecordSetStringA,
        MsiGetSummaryInformationW,
        MsiGetSummaryInformationA,
        MsiSummaryInfoGetPropertyW,
        MsiSummaryInfoGetPropertyA,
        MsiEnumProductsW,
        MsiEnumProductsA,
        MsiEnumRelatedProductsW,
        MsiEnumRelatedProductsA,
        MsiEnumProductsExW,
        MsiEnumProductsExA,
        MsiQueryProductStateW,
        MsiQueryProductStateA,
        MsiGetProductInfoW,
        MsiGetUserInfoW,
        MsiGetUserInfoA,
        MsiGetProductInfoA,
        MsiGetProductInfoExW,
        MsiGetProductInfoExA,
        MsiQueryFeatureStateW,
        MsiQueryFeatureStateA,
        MsiEnumFeaturesW,
        MsiEnumFeaturesA,
        MsiGetComponentPathW,
        MsiGetComponentPathA,
        MsiLocateComponentW,
        MsiLocateComponentA,
        MsiGetProductCodeW,
        MsiGetProductCodeA,
        MsiEnumClientsW,
        MsiEnumClientsA,
        MsiEnumComponentQualifiersW,
        MsiEnumComponentQualifiersA,
        MsiProvideQualifiedComponentW,
        MsiProvideQualifiedComponentA,
        MsiProvideQualifiedComponentExW,
        MsiProvideQualifiedComponentExA,
        MsiUseFeatureW,
        MsiUseFeatureA,
        MsiUseFeatureExW,
        MsiUseFeatureExA,
        MsiSetExternalUIW,
        MsiSetExternalUIA,
        MsiVerifyPackageW,
        MsiVerifyPackageA,
        MsiEnableLogW,
        MsiEnableLogA,
        MsiInstallProductW,
        MsiInstallProductA,
        MsiConfigureProductW,
        MsiConfigureProductA,
        MsiConfigureProductExW,
        MsiConfigureProductExA,
        MsiReinstallProductW,
        MsiReinstallProductA,
        MsiCloseHandle,
        MsiCloseAllHandles,
        MsiGetActiveDatabase,
        MsiGetLanguage,
        MsiGetMode,
        MsiProcessMessage,
        MsiViewExecute,
        MsiViewFetch,
        MsiViewClose,
        MsiViewGetColumnInfo,
        MsiCreateRecord,
        MsiRecordGetFieldCount,
        MsiRecordIsNull,
        MsiRecordGetInteger,
        MsiRecordSetInteger,
        MsiRecordClearData,
        MsiRecordDataSize,
        MsiRecordReadStream,
        MsiGetLastErrorRecord,
        MsiSetInternalUI
    ]
}
