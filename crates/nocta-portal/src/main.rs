//! nocta-portal: Bildschirm oder Fenster in anderen Apps teilen (D-134).
//!
//! Ohne Argument: Dienst `org.freedesktop.impl.portal.desktop.nocta`, von D-Bus gestartet, sobald
//! Discord, OBS, ein Browser oder Teams über xdg-desktop-portal eine Freigabe anfragt
//! (service.rs). Er fragt mit `nocta-portal auswahl` (chooser.rs), was geteilt werden soll, nimmt
//! es über den Compositor auf (wl.rs) und reicht es als PipeWire-Strom weiter (cast.rs).
//! Außerdem Öffnen- und Speichern-Dialoge anderer Apps (files.rs, D-135) über die Dateiauswahl von
//! Dateien (nocta-files --pick).

use nocta_i18n::tr;

mod cast;
mod chooser;
mod files;
mod service;
mod wl;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => service::run(),
        Some("auswahl") => {
            let types = args.get(1).and_then(|t| t.parse().ok()).unwrap_or(wl::SCREEN | wl::WINDOW);
            if let Some(p) = chooser::run(types, args.get(2).map_or("", String::as_str))? {
                println!("{}", serde_json::to_string(&p)?);
            }
            Ok(())
        }
        Some(_) => Err(tr("Aufruf: nocta-portal [auswahl ARTEN [APP]]").into()),
    }
}
