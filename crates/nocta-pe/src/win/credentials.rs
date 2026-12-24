#![allow(non_snake_case)]
//! advapi32.dll: Anmeldeinformationsverwaltung (gespeicherte Passwörter und Zugangsschlüssel).
//!
//! Quellen: Microsoft-Dokumentation „CredWriteW“, „CredReadW“, „CredDeleteW“, „CredEnumerateW“,
//! „CredFree“, „CREDENTIALW“, „CREDENTIAL_ATTRIBUTEW“.
//!
//! Jeder Eintrag ist eine Datei neben der Registry des Nutzers, verschlüsselt wie bei
//! CryptProtectData (Schutz und Grenzen stehen in `dpapi.rs`, KI-PE-058). Einträge, die nur bis zur
//! Abmeldung gelten sollen (CRED_PERSIST_SESSION), liegen im Laufzeitverzeichnis, das Linux beim
//! Abmelden leert. Windows-Anmeldungen im Netz gibt es nicht, deren Passwörter bekommt ein Programm
//! deshalb wie unter Windows nie zurück.

use super::{dpapi, fs::str_w, heap};
use crate::{teb, wow};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_WRITE_FAULT: u32 = 29;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_FLAGS: u32 = 1004;
const ERROR_NOT_FOUND: u32 = 1168;
const NTE_BAD_KEY_STATE: u32 = 0x8009_000B;

const CRED_TYPE_GENERIC: u32 = 1;
const CRED_TYPE_DOMAIN_PASSWORD: u32 = 2;
/// Größter bekannter Typ (CRED_TYPE_DOMAIN_EXTENDED)
const CRED_TYPE_MAXIMUM: u32 = 6;
const CRED_PERSIST_SESSION: u32 = 1;
const CRED_PERSIST_ENTERPRISE: u32 = 3;
const CRED_PRESERVE_CREDENTIAL_BLOB: u32 = 1;
const CRED_ENUMERATE_ALL_CREDENTIALS: u32 = 1;
const MAX_BLOB: usize = 5 * 512;
const MAX_TARGET: usize = 32767;
const MAX_ATTRIBUTES: usize = 64;
const MAX_ATTRIBUTE_VALUE: usize = 256;

#[derive(Clone, Debug, Default, PartialEq)]
struct Credential {
    flags: u32,
    kind: u32,
    target: String,
    comment: Option<String>,
    written: u64,
    blob: Vec<u8>,
    persist: u32,
    attributes: Vec<(String, u32, Vec<u8>)>,
    alias: Option<String>,
    user: Option<String>,
}

impl Credential {
    fn to_json(&self) -> Value {
        json!({
            "flags": self.flags, "kind": self.kind, "target": self.target, "comment": self.comment,
            "written": self.written, "blob": self.blob, "persist": self.persist,
            "attributes": self.attributes, "alias": self.alias, "user": self.user,
        })
    }
    fn from_json(v: &Value) -> Option<Credential> {
        let text = |k: &str| v[k].as_str().map(str::to_string);
        let num = |k: &str| v[k].as_u64().and_then(|n| u32::try_from(n).ok());
        let bytes = |v: &Value| v.as_array()?.iter().map(|b| u8::try_from(b.as_u64()?).ok()).collect::<Option<Vec<u8>>>();
        let attribute = |a: &Value| Some((a[0].as_str()?.to_string(), u32::try_from(a[1].as_u64()?).ok()?, bytes(&a[2])?));
        Some(Credential {
            flags: num("flags")?,
            kind: num("kind")?,
            target: text("target")?,
            comment: text("comment"),
            written: v["written"].as_u64()?,
            blob: bytes(&v["blob"])?,
            persist: num("persist")?,
            attributes: v["attributes"].as_array()?.iter().map(attribute).collect::<Option<_>>()?,
            alias: text("alias"),
            user: text("user"),
        })
    }
}

// ---- Ablage ------------------------------------------------------------------------------------

/// Verzeichnisse für dauerhafte Einträge und für solche bis zur Abmeldung
fn dirs() -> [Option<PathBuf>; 2] {
    let lasting = super::advapi32::dir().parent().map(|p| p.join("credentials"));
    let session = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
    [lasting, session.map(|p| p.join("nocta-pe-credentials"))]
}
/// Name einer Datei: Art und Ziel, Groß- und Kleinschreibung zählen wie unter Windows nicht
fn file_name(kind: u32, target: &str) -> String {
    Sha256::digest(format!("{kind}:{}", target.to_lowercase())).iter().map(|b| format!("{b:02x}")).collect()
}
fn load(path: &std::path::Path) -> Option<Credential> {
    let sealed = std::fs::read(path).ok()?;
    let plain = dpapi::open_for_user(&sealed)?;
    Credential::from_json(&serde_json::from_slice(&plain).ok()?)
}
fn find(kind: u32, target: &str) -> Option<Credential> {
    let name = file_name(kind, target);
    dirs().into_iter().flatten().find_map(|d| load(&d.join(&name)))
}
fn remove(kind: u32, target: &str) -> bool {
    let name = file_name(kind, target);
    dirs().into_iter().flatten().filter(|d| std::fs::remove_file(d.join(&name)).is_ok()).count() > 0
}
fn save(c: &Credential) -> Result<(), u32> {
    let [lasting, session] = dirs();
    let dir = if c.persist == CRED_PERSIST_SESSION { session } else { lasting }.ok_or(ERROR_WRITE_FAULT)?;
    let sealed = dpapi::seal_for_user(c.to_json().to_string().as_bytes()).ok_or(NTE_BAD_KEY_STATE)?;
    let name = file_name(c.kind, &c.target);
    let part = dir.join(format!(".{name}.{}", std::process::id()));
    let write = || -> std::io::Result<()> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&part)?;
        f.write_all(&sealed)?;
        f.sync_all()?;
        std::fs::rename(&part, dir.join(&name))
    };
    write().map_err(|e| {
        eprintln!("nocta-pe: Zugangsdaten nicht gespeichert: {e}");
        let _ = std::fs::remove_file(&part);
        ERROR_WRITE_FAULT
    })?;
    // Ein Eintrag hat genau einen Ort, auch wenn sich seine Dauer ändert
    for d in dirs().into_iter().flatten().filter(|d| *d != dir) {
        let _ = std::fs::remove_file(d.join(&name));
    }
    Ok(())
}
fn all() -> Vec<Credential> {
    let files = dirs().into_iter().flatten().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten();
    let mut v: Vec<Credential> =
        files.filter(|f| !f.file_name().to_string_lossy().starts_with('.')).filter_map(|f| load(&f.path())).collect();
    v.sort_by_key(|c| c.target.to_lowercase());
    v
}

// ---- Strukturen im Speicher des Programms --------------------------------------------------------

/// Lage der Felder von CREDENTIALW
struct Layout {
    comment: usize,
    written: usize,
    size: usize,
    blob: usize,
    persist: usize,
    count: usize,
    attributes: usize,
    alias: usize,
    user: usize,
    len: usize,
    /// CREDENTIAL_ATTRIBUTEW: Schlüsselwort, Flags, Länge, Wert
    attribute: (usize, usize, usize, usize),
}
fn layout() -> Layout {
    let ps = wow::ptr_size();
    let blob = if ps == 8 { 40 } else { 28 };
    let attributes = blob + ps + 8;
    Layout {
        comment: 8 + ps,
        written: 8 + 2 * ps,
        size: 16 + 2 * ps,
        blob,
        persist: blob + ps,
        count: blob + ps + 4,
        attributes,
        alias: attributes + ps,
        user: attributes + 2 * ps,
        len: attributes + 3 * ps,
        attribute: (ps, ps + 4, ps + 8, 2 * ps + 8),
    }
}

/// # Safety
/// `p` zeigt auf eine gültige CREDENTIALW.
unsafe fn read(p: *const u8) -> Result<Credential, u32> {
    let l = layout();
    let num = |o: usize| (p.add(o) as *const u32).read_unaligned();
    let text = |o: usize| {
        let s = wow::get_ptr(p.add(o)) as *const u16;
        if s.is_null() {
            None
        } else {
            str_w(s)
        }
    };
    let bytes = |p: *const u8, len: usize| match (p.is_null(), len) {
        (_, 0) => Ok(Vec::new()),
        (true, _) => Err(ERROR_INVALID_PARAMETER),
        _ => Ok(std::slice::from_raw_parts(p, len).to_vec()),
    };
    let (size, count) = (num(l.size) as usize, num(l.count) as usize);
    if size > MAX_BLOB || count > MAX_ATTRIBUTES {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let list = wow::get_ptr(p.add(l.attributes)) as *const u8;
    if count > 0 && list.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    let mut attributes = Vec::new();
    for i in 0..count {
        let a = list.add(i * l.attribute.3);
        let word = wow::get_ptr(a) as *const u16;
        let len = (a.add(l.attribute.1) as *const u32).read_unaligned() as usize;
        if word.is_null() || len > MAX_ATTRIBUTE_VALUE {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let value = bytes(wow::get_ptr(a.add(l.attribute.2)) as *const u8, len)?;
        attributes.push((str_w(word).unwrap_or_default(), (a.add(l.attribute.0) as *const u32).read_unaligned(), value));
    }
    let c = Credential {
        flags: num(0),
        kind: num(4),
        target: text(8).unwrap_or_default(),
        comment: text(l.comment),
        written: super::fs::now_filetime(),
        blob: bytes(wow::get_ptr(p.add(l.blob)) as *const u8, size)?,
        persist: num(l.persist),
        attributes,
        alias: text(l.alias),
        user: text(l.user),
    };
    let known =
        (CRED_TYPE_GENERIC..=CRED_TYPE_MAXIMUM).contains(&c.kind) && (CRED_PERSIST_SESSION..=CRED_PERSIST_ENTERPRISE).contains(&c.persist);
    if !known || c.target.is_empty() || c.target.len() > MAX_TARGET {
        return Err(ERROR_INVALID_PARAMETER);
    }
    Ok(c)
}

/// Ein Block für CredFree: vorn `head` Bytes, dahinter Strukturen und Texte
struct Block {
    head: usize,
    data: Vec<u8>,
    /// Stellen, an denen ein Zeiger steht, und wohin er im Block zeigt
    links: Vec<(usize, usize)>,
}
impl Block {
    fn put(&mut self, bytes: &[u8]) -> usize {
        let at = self.head + self.data.len().next_multiple_of(8);
        self.data.resize(at - self.head, 0);
        self.data.extend(bytes);
        at
    }
    fn text(&mut self, slot: usize, s: Option<&str>) {
        if let Some(s) = s {
            let raw: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            let at = self.put(&raw);
            self.links.push((slot, at));
        }
    }
    fn number(&mut self, at: usize, n: u32) {
        self.data[at - self.head..][..4].copy_from_slice(&n.to_le_bytes());
    }
    fn add(&mut self, c: &Credential) -> usize {
        let l = layout();
        // Passwörter für Windows-Anmeldungen bekommt nur Windows selbst zu sehen
        let blob: &[u8] = if c.kind == CRED_TYPE_DOMAIN_PASSWORD { &[] } else { &c.blob };
        let at = self.put(&vec![0; l.len]);
        for (o, n) in [
            (0, c.flags),
            (4, c.kind),
            (l.written, c.written as u32),
            (l.written + 4, (c.written >> 32) as u32),
            (l.size, blob.len() as u32),
            (l.persist, c.persist),
            (l.count, c.attributes.len() as u32),
        ] {
            self.number(at + o, n);
        }
        self.text(at + 8, Some(&c.target));
        self.text(at + l.comment, c.comment.as_deref());
        self.text(at + l.alias, c.alias.as_deref());
        self.text(at + l.user, c.user.as_deref());
        if !blob.is_empty() {
            let b = self.put(blob);
            self.links.push((at + l.blob, b));
        }
        if !c.attributes.is_empty() {
            let list = self.put(&vec![0; c.attributes.len() * l.attribute.3]);
            self.links.push((at + l.attributes, list));
            for (i, (word, flags, value)) in c.attributes.iter().enumerate() {
                let a = list + i * l.attribute.3;
                self.number(a + l.attribute.0, *flags);
                self.number(a + l.attribute.1, value.len() as u32);
                self.text(a, Some(word));
                let v = self.put(value);
                self.links.push((a + l.attribute.2, v));
            }
        }
        at
    }
    /// Speicher des Programms, freizugeben mit CredFree; 0 ohne Speicher
    fn finish(self) -> usize {
        // SAFETY: Der Block ist so groß wie Kopf und Daten; alle Verweise liegen darin.
        unsafe {
            let p = heap::calloc(1, (self.head + self.data.len()).max(1));
            if p.is_null() {
                return 0;
            }
            std::ptr::copy_nonoverlapping(self.data.as_ptr(), p.add(self.head), self.data.len());
            for (slot, to) in self.links {
                wow::put_ptr(p.add(slot), p as usize + to);
            }
            p as usize
        }
    }
}

// ---- Funktionen --------------------------------------------------------------------------------

fn fail(code: u32) -> i32 {
    teb::set_last_error(code);
    0
}

unsafe extern "win64" fn CredWriteW(credential: *const u8, flags: u32) -> i32 {
    if credential.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if flags & !CRED_PRESERVE_CREDENTIAL_BLOB != 0 {
        return fail(ERROR_INVALID_FLAGS);
    }
    let mut c = match read(credential) {
        Ok(c) => c,
        Err(e) => return fail(e),
    };
    if flags & CRED_PRESERVE_CREDENTIAL_BLOB != 0 {
        match find(c.kind, &c.target) {
            Some(old) if c.blob.is_empty() => c.blob = old.blob,
            Some(_) => return fail(ERROR_INVALID_PARAMETER),
            None => return fail(ERROR_NOT_FOUND),
        }
    }
    match save(&c) {
        Ok(()) => 1,
        Err(e) => fail(e),
    }
}

unsafe extern "win64" fn CredReadW(target: *const u16, kind: u32, flags: u32, out: *mut u8) -> i32 {
    if target.is_null() || out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if flags != 0 {
        return fail(ERROR_INVALID_FLAGS);
    }
    let Some(c) = find(kind, &str_w(target).unwrap_or_default()) else { return fail(ERROR_NOT_FOUND) };
    let mut b = Block { head: 0, data: Vec::new(), links: Vec::new() };
    b.add(&c);
    let p = b.finish();
    if p == 0 {
        return fail(ERROR_NOT_ENOUGH_MEMORY);
    }
    wow::put_ptr(out, p);
    1
}

unsafe extern "win64" fn CredDeleteW(target: *const u16, kind: u32, flags: u32) -> i32 {
    if target.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if flags != 0 {
        return fail(ERROR_INVALID_FLAGS);
    }
    if remove(kind, &str_w(target).unwrap_or_default()) {
        1
    } else {
        fail(ERROR_NOT_FOUND)
    }
}

/// Filter: ganzer Name oder Anfang mit Stern dahinter
fn matches(filter: Option<&str>, target: &str) -> bool {
    let target = target.to_lowercase();
    match filter.map(str::to_lowercase) {
        None => true,
        Some(f) => match f.strip_suffix('*') {
            Some(start) => target.starts_with(start),
            None => target == f,
        },
    }
}

unsafe extern "win64" fn CredEnumerateW(filter: *const u16, flags: u32, count: *mut u32, out: *mut u8) -> i32 {
    if count.is_null() || out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let filter = if filter.is_null() { None } else { str_w(filter) };
    if flags & !CRED_ENUMERATE_ALL_CREDENTIALS != 0 || (flags != 0 && filter.is_some()) {
        return fail(ERROR_INVALID_FLAGS);
    }
    let list: Vec<Credential> = all().into_iter().filter(|c| matches(filter.as_deref(), &c.target)).collect();
    if list.is_empty() {
        return fail(ERROR_NOT_FOUND);
    }
    let ps = wow::ptr_size();
    let mut b = Block { head: (list.len() * ps).next_multiple_of(8), data: Vec::new(), links: Vec::new() };
    for (i, c) in list.iter().enumerate() {
        let at = b.add(c);
        b.links.push((i * ps, at));
    }
    let p = b.finish();
    if p == 0 {
        return fail(ERROR_NOT_ENOUGH_MEMORY);
    }
    count.write_unaligned(list.len() as u32);
    wow::put_ptr(out, p);
    1
}

unsafe extern "win64" fn CredFree(p: *mut u8) {
    if !p.is_null() {
        heap::free(p);
    }
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![CredWriteW, CredReadW, CredDeleteW, CredEnumerateW, CredFree]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eintrag_bleibt_gleich() {
        let c = Credential {
            flags: 0,
            kind: CRED_TYPE_GENERIC,
            target: "Nocta/Prüfung".into(),
            written: u64::MAX,
            blob: vec![0, 255, 7],
            persist: 2,
            attributes: vec![("wort".into(), 1, vec![9])],
            user: Some("ich".into()),
            ..Default::default()
        };
        let text = c.to_json().to_string();
        assert_eq!(Credential::from_json(&serde_json::from_str(&text).unwrap()), Some(c));
        assert_eq!(Credential::from_json(&json!({"flags": 0})), None);
    }
    #[test]
    fn filter() {
        assert!(matches(None, "a") && matches(Some("ab*"), "ABC") && matches(Some("abc"), "ABC"));
        assert!(!matches(Some("ab"), "ABC") && !matches(Some("b*"), "ABC"));
        assert_eq!(file_name(1, "ABC"), file_name(1, "abc"));
        assert_ne!(file_name(1, "abc"), file_name(2, "abc"));
    }
}
