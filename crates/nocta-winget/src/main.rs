//! nocta-winget: WinGet-Pakete suchen, anzeigen und über nocta-pe installieren.
//!
//! nocta-winget update               Index holen bzw. aktualisieren (inkl. Paketnamen)
//! nocta-winget search <Begriff>     Pakete suchen (Kennung und Name)
//! nocta-winget show <Kennung> [--version V]
//! nocta-winget install <Kennung> [--version V] [--download-only]
//! nocta-winget uninstall <Kennung>  Installiertes Paket still entfernen
//! nocta-winget list                 Über nocta-winget installierte Pakete
//! nocta-winget verified [search <Begriff>] | show <Kennung> | install <Kennung>
//!                                   Geprüfte Programme direkt vom Hersteller, ohne WinGet (D-185)
//!
//! `--json`: maschinenlesbar für das Software-Center. search: Liste
//! [{id, name, publisher, version, summary, homepage, icon_url, installed, desktop}] (unbekannt: ""); show: Objekt; update/install: eine JSON-Zeile je Schritt
//! ({"stage": "index|names|download|verify|install|remove|done", "progress": 0..1, "message": …}),
//! Fehler als {"error": …}. Die done-Zeile von install trägt zusätzlich "desktop" (Pfad des
//! Starter-Eintrags) und "exec" (Startbefehl), jeweils null, wenn das Programm keinen anlegt.
//! list: [{id, name, version, desktop, exec}]
//!
//! Umgebung: NOCTA_WINGET_INDEX (Indexordner), NOCTA_WINGET_REPO (Quelle),
//! NOCTA_RUN (Pfad zu nocta-run).

use nocta_i18n::{tf, tr};
use nocta_winget::*;
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!("Aufruf: nocta-winget [--json] update | search <Begriff> | show <Kennung> [--version V] | install <Kennung> [--version V] [--download-only] | uninstall <Kennung> | list | verified [search <Begriff>] | verified show|install <Kennung>");
    ExitCode::from(2)
}

/// Ausgabe als Text oder JSON-Zeilen
struct Out {
    json: bool,
    /// Nichts ausgeben (Index wird vor einer anderen Aufgabe still nachgeholt)
    quiet: bool,
}
impl Out {
    fn step(&self, stage: &str, progress: f64, message: &str) {
        if self.quiet {
        } else if self.json {
            println!("{}", json!({"stage": stage, "progress": (progress * 1000.0).round() / 1000.0, "message": message}));
            let _ = std::io::stdout().flush();
        } else if !message.is_empty() {
            println!("{message}");
        }
    }
}

/// Installer laden, Prüfsumme vergleichen, still ausführen und merken, was dabei entstanden ist
fn install(
    out: &Out,
    store: &installed::Store,
    run: &Path,
    index: &Index,
    m: &Manifest,
    inst: &Installer,
    download_only: bool,
) -> Result<()> {
    let cache = index.dir.parent().unwrap_or(&index.dir).join("installer").join(&m.id).join(&m.version);
    out.step("download", 0.0, &tf!("Lade {} {} ({} {}) …", "Downloading {} {} ({} {}) …", m.id, m.version, inst.arch, inst.kind));
    let exe = download_with(inst, &cache, |p| out.step("download", p, ""))?;
    out.step("verify", 1.0, &tf!("Prüfsumme stimmt: {}", "Checksum matches: {}", exe.display()));
    if download_only {
        out.step("done", 1.0, tr("Nur heruntergeladen."));
        return Ok(());
    }
    out.step(
        "install",
        0.0,
        &tf!("Installiere still über nocta-pe: {}", "Installing silently through nocta-pe: {}", silent_args(inst).join(" ")),
    );
    let before = installed::Snapshot::take(run)?;
    let code = run_installer(run, &exe, inst)?;
    let after = installed::Snapshot::take(run)?;
    let record = installed::record(m, &inst.kind, &before, &after).or_known(store.find(&m.id).ok(), &after);
    store.save(&record)?;
    let message = tf!("Fertig: {} {} installiert (Code {code}).", "Done: {} {} installed (code {code}).", m.id, m.version);
    if out.json {
        let done = json!({"stage": "done", "progress": 1.0, "message": message, "desktop": record.desktop, "exec": record.exec()});
        println!("{done}");
    } else {
        println!("{message}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let json_mode = args.iter().any(|a| a == "--json");
    args.retain(|a| a != "--json");
    let out = Out { json: json_mode, quiet: false };
    let Some(cmd) = args.first().cloned() else { return usage() };
    let index = Index { dir: std::env::var_os("NOCTA_WINGET_INDEX").map(PathBuf::from).unwrap_or_else(Index::default_dir) };
    let repo = std::env::var("NOCTA_WINGET_REPO").unwrap_or_else(|_| REPO_URL.to_string());
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let update = |out: &Out| -> Result<()> {
        out.step("index", 0.0, tr("Index wird geholt …"));
        index.update(&repo)?;
        out.step("names", 0.2, tr("Paketnamen werden gelesen …"));
        let n = index.build_names(|p| out.step("names", 0.2 + 0.8 * p, ""))?;
        out.step("done", 1.0, &tf!("Index aktuell: {n} Pakete", "Index up to date: {n} packages"));
        Ok(())
    };
    let r = (|| -> Result<()> {
        let store = installed::Store::default();
        let run = std::env::var_os("NOCTA_RUN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("nocta-run"));
        if !matches!(cmd.as_str(), "update" | "uninstall" | "list" | "verified") && !index.exists() {
            eprintln!("Index fehlt – wird geholt (einmalig) …");
            update(&Out { json: false, quiet: true })?;
        }
        match cmd.as_str() {
            "update" => update(&out)?,
            "search" => {
                let q = args.get(1).ok_or(tr("Suchbegriff fehlt"))?;
                let all = index.entries()?;
                let names = index.names();
                let hits = search_with_names(&all, &names, q);
                let n_of = |e: &Entry| names.get(&e.id.to_lowercase()).cloned().unwrap_or_default();
                if out.json {
                    let v: Vec<_> = hits
                        .iter()
                        .take(200)
                        .map(|e| {
                            let n = n_of(e);
                            let have = store.find(&e.id).ok();
                            json!({"id": e.id, "name": n.name, "publisher": n.publisher, "version": e.versions.last(), "summary": n.summary, "homepage": n.homepage, "icon_url": n.icon_url,
                                "installed": have.is_some(), "desktop": have.and_then(|r| r.desktop)})
                        })
                        .collect();
                    println!("{}", serde_json::Value::Array(v));
                    return Ok(());
                }
                if hits.is_empty() {
                    println!("{}", tf!("Keine Treffer für „{q}“.", "No results for “{q}”."));
                }
                for e in hits.iter().take(50) {
                    println!("{:<45} {:<12} {}", e.id, e.versions.last().map(String::as_str).unwrap_or(""), n_of(e).name);
                }
                if hits.len() > 50 {
                    println!("{}", tf!("… und {} weitere", "… and {} more", hits.len() - 50));
                }
            }
            "show" | "install" => {
                let id = args.get(1).ok_or(tr("Kennung fehlt"))?;
                let e = index.find(id)?;
                let m = index.manifest(&e, flag("--version").as_deref())?;
                let chosen = choose(&m);
                if cmd == "show" {
                    if out.json {
                        let have = store.find(&m.id).ok();
                        let size = chosen.as_ref().ok().and_then(|i| remote_size(&i.url));
                        println!(
                            "{}",
                            json!({
                                "id": m.id, "name": m.name, "publisher": m.publisher, "version": m.version,
                                "versions": e.versions, "description": m.description, "homepage": m.homepage,
                                "license": m.license,
                                "installer_type": chosen.as_ref().ok().map(|i| i.kind.clone()),
                                "architecture": chosen.as_ref().ok().map(|i| i.arch.clone()),
                                "size": size,
                                "installable": chosen.is_ok(),
                                "reason": chosen.as_ref().err(),
                                "installed": have.is_some(),
                                "desktop": have.and_then(|r| r.desktop),
                            })
                        );
                        return Ok(());
                    }
                    println!("{} {}", m.id, m.version);
                    for (k, v) in [
                        (tr("Name"), &m.name),
                        (tr("Herausgeber"), &m.publisher),
                        (tr("Lizenz"), &m.license),
                        (tr("Webseite"), &m.homepage),
                        (tr("Beschreibung"), &m.description),
                    ] {
                        if let Some(v) = v {
                            println!("{k}: {}", v.replace('\n', " "));
                        }
                    }
                    for i in &m.installers {
                        let mark = if supported_kind(i) { "✓" } else { "–" };
                        println!("  {mark} {} {} {} {}", i.arch, i.kind, i.scope.as_deref().unwrap_or("-"), i.url);
                    }
                    match chosen {
                        Ok(i) => println!(
                            "{}",
                            tf!("Würde installieren: {} {} ({})", "Would install: {} {} ({})", i.arch, i.kind, silent_args(i).join(" "))
                        ),
                        Err(e) => println!("{e}"),
                    }
                    return Ok(());
                }
                let inst = chosen?;
                install(&out, &store, &run, &index, &m, inst, args.iter().any(|a| a == "--download-only"))?;
            }
            "uninstall" => {
                let id = args.get(1).ok_or(tr("Kennung fehlt"))?;
                let r = store.find(id)?;
                out.step("remove", 0.1, &tf!("{} wird entfernt …", "Removing {} …", r.name));
                installed::uninstall(&run, &r, |p| out.step("remove", p, ""))?;
                store.remove(&r)?;
                out.step("done", 1.0, &tf!("{} ist entfernt.", "{} has been removed.", r.name));
            }
            "list" => {
                let all = store.all();
                if out.json {
                    let v: Vec<_> = all
                        .iter()
                        .map(|r| json!({"id": r.id, "name": r.name, "version": r.version, "desktop": r.desktop, "exec": r.exec()}))
                        .collect();
                    println!("{}", serde_json::Value::Array(v));
                    return Ok(());
                }
                for r in all {
                    println!("{:<45} {:<12} {}", r.id, r.version, r.name);
                }
            }
            "verified" => {
                let id = || args.get(2).ok_or(tr("Kennung fehlt"));
                match args.get(1).map(String::as_str) {
                    None | Some("search") => {
                        let found = verified::list(args.get(2).map(String::as_str), &store)?;
                        if out.json {
                            let v: Vec<_> = found.iter().map(|(a, r)| verified::to_json(a, r.as_ref())).collect();
                            println!("{}", serde_json::Value::Array(v));
                            return Ok(());
                        }
                        for (a, _) in found {
                            println!("{:<30} {:<12} {}", a.manifest.id, a.manifest.version, a.manifest.name.unwrap_or_default());
                        }
                    }
                    Some("show") => {
                        let a = verified::find(id()?)?;
                        let v = verified::to_json(&a, store.find(&a.manifest.id).ok().as_ref());
                        println!("{}", if out.json { v.to_string() } else { format!("{v:#}") });
                    }
                    Some("install") => {
                        let m = verified::find(id()?)?.manifest;
                        install(&out, &store, &run, &index, &m, choose(&m)?, args.iter().any(|a| a == "--download-only"))?;
                    }
                    Some(other) => return Err(tf!("unbekannter Befehl „{other}“", "unknown command “{other}”")),
                }
            }
            _ => return Err(tf!("unbekannter Befehl „{cmd}“", "unknown command “{cmd}”")),
        }
        Ok(())
    })();
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if out.json {
                println!("{}", json!({"error": e}));
            } else {
                eprintln!("nocta-winget: {e}");
            }
            ExitCode::FAILURE
        }
    }
}
