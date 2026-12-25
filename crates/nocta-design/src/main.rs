//! `nocta-design-gen qml` – gibt das QML-Theme-Singleton aus.
//! `nocta-design-gen gtk3-css` / `firefox-css` – Menü-Stile für GTK 3 und Firefox (menus.rs).
//! `nocta-design-gen check [datei]` – validiert eine Token-Datei.

use nocta_design::{tokens, Tokens};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("qml") => {
            print!("{}", tokens().to_qml());
            ExitCode::SUCCESS
        }
        Some("gtk3-css") => {
            print!("{}", nocta_design::menus::gtk3_css(tokens()));
            ExitCode::SUCCESS
        }
        Some("firefox-css") => {
            print!("{}", nocta_design::menus::firefox_css(tokens()));
            ExitCode::SUCCESS
        }
        Some("check") => {
            let src = match args.get(1) {
                Some(p) => match std::fs::read_to_string(p) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("{p}: {e}");
                        return ExitCode::FAILURE;
                    }
                },
                None => nocta_design::TOKENS_TOML.to_string(),
            };
            match Tokens::parse(&src) {
                Ok(_) => {
                    println!("Tokens gültig.");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Fehler: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("Benutzung: nocta-design-gen qml | gtk3-css | firefox-css | check [datei]");
            ExitCode::from(2)
        }
    }
}
