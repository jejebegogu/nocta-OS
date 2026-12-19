//! nocta-winget: WinGet-Pakete suchen, anzeigen und über nocta-pe installieren.
//!
//! nocta-winget update               Index holen bzw. aktualisieren
//! nocta-winget search <Begriff>     Pakete suchen (Kennungen)
//! nocta-winget show <Kennung> [--version V]
//! nocta-winget install <Kennung> [--version V] [--download-only]
//!
//! Umgebung: NOCTA_WINGET_INDEX (Indexordner), NOCTA_WINGET_REPO (Quelle),
//! NOCTA_RUN (Pfad zu nocta-run).

use nocta_winget::*;
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "Aufruf: nocta-winget update | search <Begriff> | show <Kennung> [--version V] | install <Kennung> [--version V] [--download-only]"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else { return usage() };
    let index = Index { dir: std::env::var_os("NOCTA_WINGET_INDEX").map(PathBuf::from).unwrap_or_else(Index::default_dir) };
    let repo = std::env::var("NOCTA_WINGET_REPO").unwrap_or_else(|_| REPO_URL.to_string());
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str);
    let r = (|| -> Result<()> {
        if cmd != "update" && !index.exists() {
            eprintln!("Index fehlt – wird geholt (einmalig, einige Minuten) …");
            index.update(&repo)?;
        }
        match cmd {
            "update" => {
                index.update(&repo)?;
                println!("Index aktuell: {} Pakete", index.entries()?.len());
            }
            "search" => {
                let q = args.get(1).ok_or("Suchbegriff fehlt")?;
                let all = index.entries()?;
                let hits = search(&all, q);
                if hits.is_empty() {
                    println!("Keine Treffer für „{q}“.");
                }
                for e in hits.iter().take(50) {
                    println!("{:<50} {}", e.id, e.versions.last().map(String::as_str).unwrap_or(""));
                }
                if hits.len() > 50 {
                    println!("… und {} weitere", hits.len() - 50);
                }
            }
            "show" | "install" => {
                let id = args.get(1).ok_or("Kennung fehlt")?;
                let e = index.find(id)?;
                let m = index.manifest(&e, flag("--version"))?;
                if cmd == "show" {
                    println!("{} {}", m.id, m.version);
                    for (k, v) in
                        [("Name", &m.name), ("Herausgeber", &m.publisher), ("Lizenz", &m.license), ("Beschreibung", &m.description)]
                    {
                        if let Some(v) = v {
                            println!("{k}: {}", v.replace('\n', " "));
                        }
                    }
                    for i in &m.installers {
                        let mark = if supported_kind(i) { "✓" } else { "–" };
                        println!("  {mark} {} {} {} {}", i.arch, i.kind, i.scope.as_deref().unwrap_or("-"), i.url);
                    }
                    match choose(&m) {
                        Ok(i) => println!("Würde installieren: {} {} ({})", i.arch, i.kind, silent_args(i).join(" ")),
                        Err(e) => println!("{e}"),
                    }
                    return Ok(());
                }
                let inst = choose(&m)?;
                let cache = index.dir.parent().unwrap_or(&index.dir).join("installer").join(&m.id).join(&m.version);
                println!("Lade {} {} ({} {}) …", m.id, m.version, inst.arch, inst.kind);
                let exe = download(inst, &cache)?;
                println!("Prüfsumme stimmt: {}", exe.display());
                if args.iter().any(|a| a == "--download-only") {
                    return Ok(());
                }
                let run = std::env::var_os("NOCTA_RUN").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("nocta-run"));
                println!("Installiere still über nocta-pe: {}", silent_args(inst).join(" "));
                let code = run_installer(&run, &exe, inst)?;
                println!("Fertig: {} {} installiert (Code {code}).", m.id, m.version);
            }
            _ => return Err(format!("unbekannter Befehl „{cmd}“")),
        }
        Ok(())
    })();
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nocta-winget: {e}");
            ExitCode::FAILURE
        }
    }
}
