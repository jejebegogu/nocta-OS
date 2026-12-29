//! nocta-update-check: sucht im Hintergrund nach Updates und meldet sie über nocta-notifyd.
//!
//!   nocta-update-check          → Dienst der Sitzung (erste Prüfung nach 5 Minuten, dann alle
//!                                  `interval_hours`; Ein/Aus in Einstellungen → System)
//!   nocta-update-check --once   → einmal prüfen, Ergebnis als JSON ausgeben
//!
//! Klick auf die Mitteilung öffnet das App-Center auf der Update-Seite. Installiert wird
//! nichts automatisch.
//!
//! Wird Nocta selbst aktualisiert (auch über apt im Terminal), sagt der Dienst, dass Leiste, Dock und
//! Compositor bis zur nächsten Anmeldung noch die alten sind (D-217).

use nocta_i18n::tr;
use nocta_shell::updates;
use std::time::{Duration, Instant};

fn notify((summary, body): (String, String), app: &str, actions: Vec<&str>, replaces: u32) -> Option<u32> {
    let bus = zbus::blocking::Connection::session().ok()?;
    let hints: std::collections::HashMap<&str, zbus::zvariant::Value> = std::collections::HashMap::new();
    let reply = bus
        .call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(app, replaces, "nocta-store", summary, body, actions, hints, -1i32),
        )
        .map_err(|e| eprintln!("nocta-update-check: Mitteilung nicht gesendet: {e}"))
        .ok()?;
    reply.body().deserialize::<u32>().ok()
}

/// Auf Klicks auf die eigene Mitteilung warten und dann das App-Center öffnen.
fn listen_for_clicks(current: std::sync::Arc<std::sync::atomic::AtomicU32>) {
    std::thread::spawn(move || {
        let Ok(bus) = zbus::blocking::Connection::session() else { return };
        let Ok(rule) = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.Notifications")
            .and_then(|b| b.member("ActionInvoked"))
            .map(|b| b.build())
        else {
            return;
        };
        let Ok(it) = zbus::blocking::MessageIterator::for_match_rule(rule, &bus, Some(16)) else { return };
        for msg in it.flatten() {
            if let Ok((id, _action)) = msg.body().deserialize::<(u32, String)>() {
                if id != 0 && id == current.load(std::sync::atomic::Ordering::SeqCst) {
                    let _ = std::process::Command::new("nocta-store").arg("--updates").spawn();
                }
            }
        }
    });
}

fn main() {
    if std::env::args().any(|a| a == "--once") {
        let refresh = !std::env::args().any(|a| a == "--no-refresh");
        match updates::check(refresh) {
            Ok(f) => println!("{{\"updates\":{},\"security\":{}}}", f.total, f.security),
            Err(e) => {
                eprintln!("nocta-update-check: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    // Erste Prüfung nicht direkt beim Anmelden (Netz, Festplatte); für Tests verkürzbar
    let first = std::env::var("NOCTA_UPDATE_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(300u64);
    let current = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    listen_for_clicks(current.clone());
    let mut next = Instant::now() + Duration::from_secs(first);
    let mut last: Option<updates::Found> = None;
    let mut replaced = 0; // so viele Runden ist das eigene Programm schon ersetzt
    loop {
        std::thread::sleep(Duration::from_secs(5).min(next.saturating_duration_since(Instant::now()).max(Duration::from_millis(200))));
        // Einmal melden, und erst wenn dpkg nach dem Auspacken Zeit zum Fertigwerden hatte
        if replaced < 4 && updates::replaced(std::path::Path::new("/proc/self/exe")) {
            replaced += 1;
            if replaced == 4 {
                notify(updates::restart_message(), "Nocta", Vec::new(), 0);
            }
        }
        if Instant::now() < next {
            continue;
        }
        let cfg = updates::load();
        next = Instant::now() + Duration::from_secs(cfg.interval_hours as u64 * 3600);
        if !cfg.check {
            continue;
        }
        match updates::check(true) {
            // Nur melden, wenn es Updates gibt und sich etwas geändert hat (kein Dauer-Nerven)
            Ok(f) if f.total > 0 && last.as_ref() != Some(&f) => {
                let id = notify(
                    updates::message(&f),
                    tr("App-Center"),
                    vec!["default", tr("Anzeigen")],
                    current.load(std::sync::atomic::Ordering::SeqCst),
                )
                .unwrap_or(0);
                current.store(id, std::sync::atomic::Ordering::SeqCst);
                last = Some(f);
            }
            Ok(f) => last = Some(f),
            Err(e) => eprintln!("nocta-update-check: {e}"),
        }
    }
}
