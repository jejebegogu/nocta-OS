//! Ablage der Registry auf der Platte (D-179): je Wurzel eine JSON-Datei und daneben ein Protokoll der Änderungen.
//!
//! Eine kleine Registry schreibt Nocta bei jeder Änderung ganz neu, dann steht alles lesbar in der JSON-Datei. Ab
//! [`SMALL`] kommt jede Änderung nur noch als Zeile ins Protokoll (`hklm.log`), sonst bräuchte ein großer Installer mit
//! tausenden Einträgen Minuten. Wird das Protokoll lang, wandert sein Inhalt in die JSON-Datei. Eine Sperre
//! (`registry/lock`) sorgt dafür, dass immer nur ein Prozess liest und ändert, so geht keine Änderung verloren.

use super::{built_in_classes, dir, ensure, hardware, lower, norm, seed, Hive, Key, ERROR_WRITE_FAULT};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

/// Bis zu dieser Größe wird die JSON-Datei einfach neu geschrieben
const SMALL: u64 = 32 << 10;

#[derive(Default)]
pub struct Store {
    /// Kleingeschriebener Pfad → Schlüssel; "" ist die Wurzel
    pub keys: BTreeMap<String, Key>,
    /// Welcher Stand der JSON-Datei gelesen ist
    stamp: Stamp,
    /// Die gelesene Datei bleibt offen: Solange vergibt das Dateisystem ihre Inode-Nummer nicht neu, und eine gleich große
    /// Fassung aus demselben Augenblick ist immer als neu zu erkennen.
    held: Option<File>,
    /// So viel vom Protokoll ist schon eingearbeitet
    log: u64,
    /// Das Protokoll endet mitten in einer Zeile (Absturz): beim nächsten Speichern alles neu schreiben
    torn: bool,
}
/// Erkennungszeichen einer Datei: Inode, Größe, Änderungszeit; `None`, wenn es sie nicht gibt
type Stamp = Option<(u64, u64, i64, i64)>;
fn stamp(m: std::io::Result<Metadata>) -> Stamp {
    m.ok().map(|m| (m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
}

/// Eine Änderung. Mehrmals hintereinander angewandt ergibt dieselbe Folge immer denselben Stand.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Schlüssel samt Eltern anlegen
    Create(String),
    Set(String, String, u32, Vec<u8>),
    Unset(String, String),
    /// Alle Werte weg, der Schlüssel bleibt
    Clear(String),
    /// Schlüssel mit allem darunter weg
    Delete(String),
}
impl Change {
    fn line(&self) -> String {
        let v = match self {
            Change::Create(k) => json!({ "key": k }),
            Change::Set(k, n, t, d) => json!({ "key": k, "set": n, "type": t, "data": hex_enc(d) }),
            Change::Unset(k, n) => json!({ "key": k, "unset": n }),
            Change::Clear(k) => json!({ "key": k, "clear": true }),
            Change::Delete(k) => json!({ "key": k, "delete": true }),
        };
        format!("{v}\n")
    }
    fn parse(line: &str) -> Option<Change> {
        let v: Value = serde_json::from_str(line).ok()?;
        let text = |n: &str| v[n].as_str().map(String::from);
        let k = text("key")?;
        Some(if let Some(n) = text("set") {
            Change::Set(k, n, v["type"].as_u64()? as u32, hex_dec(v["data"].as_str()?))
        } else if let Some(n) = text("unset") {
            Change::Unset(k, n)
        } else if v["clear"] == true {
            Change::Clear(k)
        } else if v["delete"] == true {
            Change::Delete(k)
        } else {
            Change::Create(k)
        })
    }
}

fn file(h: Hive) -> PathBuf {
    dir().join(match h {
        Hive::User => "hkcu.json",
        Hive::Machine => "hklm.json",
        Hive::Users => "hkusers.json",
    })
}
fn log_file(h: Hive) -> PathBuf {
    file(h).with_extension("log")
}

/// Hält die Registry für diesen Prozess, bis der Wert verschwindet. Legt das Verzeichnis an, sonst schrieben Prozesse, die
/// gleichzeitig mit einer leeren Registry beginnen, ohne Sperre. `None` nur, wenn sich dort nichts schreiben lässt.
pub struct Lock(#[allow(dead_code)] File);
pub fn lock() -> Option<Lock> {
    std::fs::create_dir_all(dir()).ok()?;
    let f = OpenOptions::new().create(true).truncate(false).write(true).open(dir().join("lock")).ok()?;
    // SAFETY: gültiger Deskriptor. Ein Signal kann das Warten unterbrechen, dann noch einmal.
    while unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } != 0 {
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return None;
        }
    }
    Some(Lock(f))
}

pub fn hex_dec(s: &str) -> Vec<u8> {
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    s.as_bytes().chunks_exact(2).filter_map(|p| Some(digit(p[0])? << 4 | digit(p[1])?)).collect()
}
pub fn hex_enc(d: &[u8]) -> String {
    let digit = |n: u8| char::from_digit(n as u32, 16).unwrap_or('0');
    d.iter().flat_map(|b| [digit(b >> 4), digit(b & 15)]).collect()
}

impl Store {
    pub fn load(h: Hive) -> Store {
        let mut s = Store::default();
        let f = file(h);
        s.hold(h);
        let text = std::fs::read_to_string(&f).ok();
        let v: Option<Value> = text.as_deref().and_then(|t| serde_json::from_str(t).ok());
        match v.as_ref().and_then(|v| v["keys"].as_object()) {
            Some(keys) => {
                for (path, k) in keys {
                    let key = ensure(&mut s, path);
                    if let Some(vals) = k["values"].as_object() {
                        for (name, val) in vals {
                            let t = val["type"].as_u64().unwrap_or(0) as u32;
                            let d = hex_dec(val["data"].as_str().unwrap_or(""));
                            key.values.insert(lower(name), (name.to_string(), t, d));
                        }
                    }
                }
            }
            None => {
                if text.is_some() {
                    eprintln!("nocta-pe: Registry-Datei {} ist beschädigt, beginne leer", f.display());
                }
                s.keys.entry(String::new()).or_default();
                match h {
                    Hive::Machine => seed(&mut s),
                    Hive::User => {}
                    // Standardprofil und die Konten SYSTEM, Lokaler Dienst, Netzwerkdienst
                    Hive::Users => [".DEFAULT", "S-1-5-18", "S-1-5-19", "S-1-5-20"].iter().for_each(|k| {
                        ensure(&mut s, k);
                    }),
                }
            }
        }
        s.catch_up(h);
        match h {
            Hive::Machine => {
                hardware(&mut s);
                built_in_classes(&mut s);
            }
            Hive::User => {}
            // Taucht beim Aufzählen auf; Zugriffe darauf leitet `locate` nach HKEY_CURRENT_USER um
            Hive::Users => {
                ensure(&mut s, &crate::win::security::user_sid_text());
            }
        }
        s
    }
    /// Änderungen anderer Prozesse übernehmen: nur den neuen Teil des Protokolls oder, wenn nötig, alles neu lesen
    pub fn refresh(&mut self, h: Hive) {
        let size = std::fs::metadata(log_file(h)).map_or(0, |m| m.len());
        if stamp(std::fs::metadata(file(h))) != self.stamp || size < self.log {
            *self = Store::load(h);
        } else if size > self.log {
            self.catch_up(h);
        }
    }
    fn catch_up(&mut self, h: Hive) {
        let mut new = Vec::new();
        let read = File::open(log_file(h)).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.log))?;
            f.read_to_end(&mut new)
        });
        if read.is_err() {
            return;
        }
        self.log += new.len() as u64;
        self.torn = !new.is_empty() && !new.ends_with(b"\n");
        for line in String::from_utf8_lossy(&new).lines() {
            match Change::parse(line) {
                Some(c) => self.apply(c),
                None => {
                    eprintln!("nocta-pe: Registry-Protokoll {}: unlesbare Zeile übergangen", log_file(h).display());
                    self.torn = true;
                }
            }
        }
    }
    pub fn apply(&mut self, c: Change) {
        let at = |k: &str| lower(&norm(k));
        match c {
            Change::Create(k) => {
                ensure(self, &k);
            }
            Change::Set(k, n, t, d) => {
                ensure(self, &k).values.insert(lower(&n), (n, t, d));
            }
            Change::Unset(k, n) => {
                if let Some(k) = self.keys.get_mut(&at(&k)) {
                    k.values.remove(&lower(&n));
                }
            }
            Change::Clear(k) => {
                if let Some(k) = self.keys.get_mut(&at(&k)) {
                    k.values.clear();
                }
            }
            Change::Delete(k) => {
                let k = at(&k);
                let below: Vec<String> = self.below(&k).map(|(k, _)| k.clone()).collect();
                below.iter().for_each(|k| {
                    self.keys.remove(k);
                });
                // Die Wurzel selbst gibt es immer
                if !k.is_empty() {
                    self.keys.remove(&k);
                }
            }
        }
    }
    /// Alle Schlüssel unter einem anderen (kleingeschrieben), ohne ihn selbst
    pub fn below<'a>(&'a self, path: &str) -> impl Iterator<Item = (&'a String, &'a Key)> {
        let prefix = if path.is_empty() { String::new() } else { format!("{path}\\") };
        let from = self.keys.range(prefix.clone()..);
        from.take_while(move |(k, _)| k.starts_with(&prefix)).filter(|(k, _)| !k.is_empty())
    }
    /// Änderungen anwenden und sichern. Der Aufrufer hält die Sperre und hat vorher [`Store::refresh`] gerufen.
    pub fn commit(&mut self, h: Hive, changes: Vec<Change>) -> Result<(), i32> {
        let mut lines = String::new();
        for c in changes {
            lines += &c.line();
            self.apply(c);
        }
        let size = self.stamp.map_or(0, |s| s.1);
        let long = self.log + lines.len() as u64 > 2 * size + (256 << 10);
        let r = if size < SMALL || long || self.torn { self.write_whole(h) } else { self.append(h, &lines) };
        r.map_err(|e| {
            eprintln!("nocta-pe: Registry {} nicht schreibbar: {e}", file(h).display());
            ERROR_WRITE_FAULT
        })
    }
    /// Den jetzigen Stand der JSON-Datei merken; der Aufrufer hält die Sperre
    fn hold(&mut self, h: Hive) {
        self.held = File::open(file(h)).ok();
        self.stamp = self.held.as_ref().and_then(|f| stamp(f.metadata()));
    }
    fn append(&mut self, h: Hive, lines: &str) -> std::io::Result<()> {
        OpenOptions::new().create(true).append(true).open(log_file(h))?.write_all(lines.as_bytes())?;
        self.log += lines.len() as u64;
        Ok(())
    }
    fn write_whole(&mut self, h: Hive) -> std::io::Result<()> {
        let mut keys = Map::new();
        for k in self.keys.values() {
            let values = k.values.values().map(|(name, t, d)| (name.clone(), json!({"type": t, "data": hex_enc(d)})));
            let key = Map::from_iter([("values".to_string(), Value::Object(values.collect()))]);
            keys.insert(k.name.clone(), Value::Object(key));
        }
        let all = Map::from_iter([("nocta-registry".to_string(), 1.into()), ("keys".to_string(), Value::Object(keys))]);
        let text = serde_json::to_string_pretty(&all)?;
        let f = file(h);
        let tmp = f.with_extension(format!("json.{}", std::process::id()));
        std::fs::create_dir_all(dir())?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &f)?;
        // Stirbt der Prozess hier, steht im Protokoll nur noch einmal, was schon in der Datei ist
        match std::fs::remove_file(log_file(h)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        self.hold(h);
        (self.log, self.torn) = (0, false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_survive_the_log() {
        let all = [
            Change::Create("A\\B".into()),
            Change::Set("A\\B".into(), "Wert \"1\"".into(), 3, vec![0, 255, 16]),
            Change::Unset("A".into(), String::new()),
            Change::Clear("A".into()),
            Change::Delete("A\\b".into()),
        ];
        for c in &all {
            assert_eq!(Change::parse(c.line().trim_end()).as_ref(), Some(c));
        }
        let mut s = Store::default();
        all[..2].iter().cloned().for_each(|c| s.apply(c));
        s.apply(Change::Create("A\\B-2\\C".into()));
        s.apply(Change::Create("A\\B\\C".into()));
        assert_eq!(s.below("a\\b").map(|k| k.0.as_str()).collect::<Vec<_>>(), ["a\\b\\c"]);
        s.apply(all[4].clone());
        assert_eq!(s.keys.keys().collect::<Vec<_>>(), ["", "a", "a\\b-2", "a\\b-2\\c"]);
        assert_eq!(hex_dec(&hex_enc(&[0, 1, 0xAB])), [0, 1, 0xAB]);
    }
}
