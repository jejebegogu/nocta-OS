//! Geprüfte Windows-Programme (D-185): eine kleine, gepflegte Liste statt des WinGet-Katalogs.
//!
//! Aufgenommen wird nur, was in Nocta wirklich installiert, benutzt und wieder entfernt wurde.
//! Jeder Eintrag nennt genau die geprüfte Version, ihre Adresse beim Hersteller und die
//! Prüfsumme der Datei. Die Liste steckt im Programm, sie braucht weder Netz noch WinGet-Index.
//! Die Kennungen sind dieselben wie in WinGet, damit beide Wege denselben Stand sehen.

use crate::installed::{Record, Store};
use crate::{Installer, Manifest, Result};
use nocta_i18n::tf;
use serde_json::{json, Value};

const LIST: &str = include_str!("../verified.yaml");

/// Geprüftes Programm samt Nachweis
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub manifest: Manifest,
    /// Was ausprobiert wurde (in der Sprache der Oberfläche)
    pub tested: String,
    /// Tag der Prüfung, JJJJ-MM-TT
    pub date: String,
    pub size: u64,
    /// Was noch nicht geht oder nicht geprüft ist, sonst leer
    pub limits: String,
}

fn text(v: &serde_yaml::Value, k: &str) -> Option<String> {
    v.get(k)?.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Zweisprachiges Feld `{de: …, en: …}`
fn local(v: &serde_yaml::Value, k: &str) -> Option<String> {
    let f = v.get(k)?;
    let (de, en) = (text(f, "de")?, text(f, "en")?);
    Some(if nocta_i18n::german() { de } else { en })
}

/// Alle geprüften Programme in der Reihenfolge der Liste
pub fn apps() -> Result<Vec<App>> {
    parse(LIST)
}

pub fn parse(yaml: &str) -> Result<Vec<App>> {
    let list: Vec<serde_yaml::Value> = serde_yaml::from_str(yaml)
        .map_err(|e| tf!("Liste der geprüften Programme unlesbar: {e}", "List of tested programs not readable: {e}"))?;
    list.iter()
        .map(|v| {
            let id = text(v, "id").unwrap_or_default();
            let need = |x: Option<String>, k: &str| {
                x.ok_or_else(|| tf!("Geprüftes Programm „{id}“: Feld „{k}“ fehlt", "Tested program “{id}”: field “{k}” is missing"))
            };
            let installer = Installer {
                arch: text(v, "arch").unwrap_or_else(|| "x64".into()),
                kind: need(text(v, "kind"), "kind")?,
                scope: None,
                url: need(text(v, "url"), "url")?,
                sha256: need(text(v, "sha256"), "sha256")?,
                silent: text(v, "silent"),
                custom: text(v, "custom"),
                success_codes: Vec::new(),
            };
            Ok(App {
                tested: need(local(v, "tested"), "tested")?,
                date: need(text(v, "date"), "date")?,
                size: v.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
                limits: local(v, "limits").unwrap_or_default(),
                manifest: Manifest {
                    version: need(text(v, "version"), "version")?,
                    name: Some(need(text(v, "name"), "name")?),
                    publisher: Some(need(text(v, "publisher"), "publisher")?),
                    description: Some(need(local(v, "summary"), "summary")?),
                    license: text(v, "license"),
                    homepage: Some(need(text(v, "homepage"), "homepage")?),
                    installers: vec![installer],
                    id: need(Some(id.clone()).filter(|i| !i.is_empty()), "id")?,
                },
            })
        })
        .collect()
}

pub fn find(id: &str) -> Result<App> {
    apps()?
        .into_iter()
        .find(|a| a.manifest.id.eq_ignore_ascii_case(id))
        .ok_or_else(|| tf!("{id} steht nicht in der Liste der geprüften Programme", "{id} isn't in the list of tested programs"))
}

/// Eintrag fürs App-Center, Felder wie bei `search` und `show` plus Nachweis und Installationsstand
pub fn to_json(a: &App, installed: Option<&Record>) -> Value {
    let m = &a.manifest;
    let i = &m.installers[0];
    json!({
        "id": m.id, "name": m.name, "publisher": m.publisher, "version": m.version,
        "summary": m.description, "description": m.description, "homepage": m.homepage, "icon_url": "",
        "license": m.license, "installer_type": i.kind, "architecture": i.arch, "size": a.size,
        "source": i.url, "installable": true, "tested": a.tested, "tested_on": a.date, "limits": a.limits,
        "installed": installed.is_some(),
        "installed_version": installed.map(|r| r.version.clone()),
        "desktop": installed.and_then(|r| r.desktop.clone()),
    })
}

/// Liste für die Ausgabe; `query` filtert Name, Herausgeber und Beschreibung
pub fn list(query: Option<&str>, store: &Store) -> Result<Vec<(App, Option<Record>)>> {
    let q = query.unwrap_or("").trim().to_lowercase();
    let hit = |a: &App| {
        let m = &a.manifest;
        [Some(&m.id), m.name.as_ref(), m.publisher.as_ref(), m.description.as_ref()].iter().flatten().any(|t| t.to_lowercase().contains(&q))
    };
    Ok(apps()?
        .into_iter()
        .filter(hit)
        .map(|a| {
            let r = store.find(&a.manifest.id).ok();
            (a, r)
        })
        .collect())
}
