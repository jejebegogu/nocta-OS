//! Änderungen an Dateien und Registry mit Rückweg.
//!
//! Scheitert eine Installation, stellt `rollback` den alten Stand wieder her. Ersetzte und
//! gelöschte Dateien liegen bis `commit` in `C:\Config.Msi`, wie unter Windows.

use super::state::{unix, Product, RegItem};
use crate::win::advapi32::{self, Edit};
use crate::win::paths;
use std::io;
use std::path::{Path, PathBuf};

enum Undo {
    Created(PathBuf),
    /// Verschobene Vorgängerdatei: (Original, Ablage)
    Moved(PathBuf, PathBuf),
    MadeDir(PathBuf),
    RemovedDir(PathBuf),
    /// Früherer Wert (`None`: es gab keinen)
    Value(RegItem, Option<(u32, Vec<u8>)>),
    MadeKey(bool, String),
    RemovedKey(bool, String),
}

#[derive(Default)]
pub struct Journal {
    undo: Vec<Undo>,
    backups: u32,
}

fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Anderes Dateisystem
    std::fs::copy(from, to)?;
    std::fs::remove_file(from)
}

fn backup_dir() -> io::Result<PathBuf> {
    let d = unix("C:\\Config.Msi").ok_or_else(|| io::Error::other("Laufwerk C: fehlt"))?;
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

impl Journal {
    /// Platz für eine neue Datei schaffen: Ordner anlegen, eine vorhandene Datei beiseitelegen.
    /// Neu angelegte Ordner werden in `product` vermerkt.
    pub fn prepare_file(&mut self, win: &str, product: &mut Product) -> io::Result<PathBuf> {
        if let Some((dir, _)) = win.rsplit_once('\\') {
            self.make_dir(dir, product)?;
        }
        let p = unix(win).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{win}: Laufwerk fehlt")))?;
        if p.symlink_metadata().is_ok() {
            self.set_aside(&p)?;
        } else {
            self.undo.push(Undo::Created(p.clone()));
        }
        Ok(p)
    }

    fn set_aside(&mut self, p: &Path) -> io::Result<()> {
        let to = backup_dir()?.join(format!("{}-{}.rbf", std::process::id(), self.backups));
        self.backups += 1;
        move_file(p, &to)?;
        self.undo.push(Undo::Moved(p.to_path_buf(), to));
        Ok(())
    }

    /// Datei löschen; eine fehlende Datei ist kein Fehler
    pub fn remove_file(&mut self, win: &str) -> io::Result<()> {
        match unix(win) {
            Some(p) if p.symlink_metadata().is_ok_and(|m| !m.is_dir()) => self.set_aside(&p),
            _ => Ok(()),
        }
    }

    /// Ordner samt Eltern anlegen
    pub fn make_dir(&mut self, win: &str, product: &mut Product) -> io::Result<()> {
        let win = win.trim_end_matches('\\');
        let Some(p) = unix(win) else { return Err(io::Error::new(io::ErrorKind::NotFound, format!("{win}: Laufwerk fehlt"))) };
        if p.is_dir() {
            return Ok(());
        }
        if let Some((parent, _)) = win.rsplit_once('\\') {
            self.make_dir(parent, product)?;
        }
        // Erneut auflösen: der Elternordner kann jetzt in anderer Schreibweise bestehen
        let p = unix(win).unwrap_or(p);
        std::fs::create_dir(&p)?;
        self.undo.push(Undo::MadeDir(p));
        // Ordner, die zu Windows gehören, bleiben nach der Deinstallation stehen
        if !is_system_dir(win) {
            product.dirs.push(win.to_string());
        }
        Ok(())
    }

    /// Ordner entfernen, wenn er leer ist
    pub fn remove_dir(&mut self, win: &str) {
        if let Some(p) = unix(win.trim_end_matches('\\')) {
            if std::fs::remove_dir(&p).is_ok() {
                self.undo.push(Undo::RemovedDir(p));
            }
        }
    }

    /// Mehrere Änderungen an der Registry in einem Zug
    pub fn registry<R>(&mut self, f: impl FnOnce(&mut Registry) -> R) -> Result<R, i32> {
        advapi32::edit(|edit| f(&mut Registry { edit, undo: &mut self.undo }))
    }

    pub fn commit(&mut self) {
        for u in self.undo.drain(..) {
            if let Undo::Moved(_, backup) = u {
                let _ = std::fs::remove_file(backup);
            }
        }
        if let Some(d) = unix("C:\\Config.Msi") {
            let _ = std::fs::remove_dir(d);
        }
    }

    pub fn rollback(&mut self) {
        let undo: Vec<Undo> = self.undo.drain(..).rev().collect();
        let _ = advapi32::edit(|e| {
            for u in &undo {
                match u {
                    Undo::Value(r, Some((t, d))) => e.set(r.machine, &r.key, &r.name, *t, d.clone()),
                    Undo::Value(r, None) => e.remove_value(r.machine, &r.key, &r.name),
                    Undo::MadeKey(m, k) => {
                        e.remove_if_empty(*m, k);
                    }
                    Undo::RemovedKey(m, k) => e.create_key(*m, k),
                    _ => {}
                }
            }
        });
        for u in undo {
            let r = match &u {
                Undo::Created(p) => std::fs::remove_file(p).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
                Undo::Moved(p, backup) => {
                    let _ = std::fs::remove_file(p);
                    move_file(backup, p)
                }
                // Nicht leer heißt: jemand anderes hat dort inzwischen etwas abgelegt
                Undo::MadeDir(p) => std::fs::remove_dir(p).or(Ok(())),
                Undo::RemovedDir(p) => std::fs::create_dir_all(p),
                _ => Ok(()),
            };
            if let Err(e) = r {
                eprintln!("msiexec (nocta-pe): Zurücknehmen unvollständig: {e}");
            }
        }
        if let Some(d) = unix("C:\\Config.Msi") {
            let _ = std::fs::remove_dir(d);
        }
    }
}

/// Gehört der Ordner (oder ein Ordner darunter) zur Grundausstattung, z. B. „C:\\Program Files“?
fn is_system_dir(win: &str) -> bool {
    // CSIDL: Startmenü, Desktop, Autostart, AppData, Schriften, Windows, Programme, gemeinsame Dateien
    const KNOWN: [u32; 19] =
        [0x00, 0x02, 0x05, 0x07, 0x0B, 0x14, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1C, 0x23, 0x25, 0x26, 0x29, 0x2A, 0x2B, 0x2C];
    let inside = format!("{}\\", win.to_lowercase());
    KNOWN
        .iter()
        .filter_map(|id| crate::win::shell32::csidl_path(*id))
        .chain(crate::win::shell32::csidl_path(0x1C).map(|local| format!("{local}\\Programs\\Common")))
        .any(|known| format!("{}\\", known.trim_end_matches('\\').to_lowercase()).starts_with(&inside))
}

/// Registry innerhalb eines Zugs, jede Änderung wird für den Rückweg vermerkt
pub struct Registry<'a, 'b> {
    pub(super) edit: &'a mut Edit<'b>,
    undo: &'a mut Vec<Undo>,
}

impl Registry<'_, '_> {
    pub fn create_key(&mut self, machine: bool, key: &str, product: &mut Product) {
        let parts: Vec<&str> = key.split('\\').filter(|p| !p.is_empty()).collect();
        for n in 1..=parts.len() {
            let k = parts[..n].join("\\");
            if !self.edit.has_key(machine, &k) {
                self.edit.create_key(machine, &k);
                self.undo.push(Undo::MadeKey(machine, k.clone()));
                product.keys.push((machine, k));
            }
        }
    }
    pub fn set(&mut self, r: &RegItem, t: u32, d: Vec<u8>, product: &mut Product) {
        self.create_key(r.machine, &r.key, product);
        self.undo.push(Undo::Value(r.clone(), self.edit.get(r.machine, &r.key, &r.name)));
        self.edit.set(r.machine, &r.key, &r.name, t, d);
    }
    pub fn remove(&mut self, r: &RegItem) {
        if let Some(old) = self.edit.get(r.machine, &r.key, &r.name) {
            self.undo.push(Undo::Value(r.clone(), Some(old)));
            self.edit.remove_value(r.machine, &r.key, &r.name);
        }
    }
    pub fn remove_key_if_empty(&mut self, machine: bool, key: &str) {
        if self.edit.has_key(machine, key) && self.edit.remove_if_empty(machine, key) {
            self.undo.push(Undo::RemovedKey(machine, key.to_string()));
        }
    }
    /// Schlüssel mit allem darunter entfernen
    pub fn remove_tree(&mut self, machine: bool, key: &str) {
        for k in self.edit.subkeys(machine, key) {
            self.remove_tree(machine, &format!("{key}\\{k}"));
        }
        for (name, _, _) in self.edit.values(machine, key) {
            self.remove(&RegItem { machine, key: key.to_string(), name });
        }
        self.remove_key_if_empty(machine, key);
    }
}

/// Version aus der Versionsressource einer Datei (VS_FIXEDFILEINFO.dwFileVersion)
pub fn file_version(win: &str) -> Option<[u16; 4]> {
    let bytes = std::fs::read(paths::to_unix(win).ok()?).ok()?;
    let res = crate::win::version::version_resource(&bytes).ok()?;
    let at = res.windows(4).position(|w| w == 0xFEEF_04BDu32.to_le_bytes())?;
    let d = |o: usize| res.get(at + o..at + o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (ms, ls) = (d(8)?, d(12)?);
    Some([(ms >> 16) as u16, ms as u16, (ls >> 16) as u16, ls as u16])
}
