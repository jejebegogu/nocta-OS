//! Medienwiedergabe über MPRIS (D-Bus, Sitzungsbus): Titel, Interpret, Status, Play/Pause.
//! Fehlt der Sitzungsbus oder läuft kein Player, gibt es nichts anzuzeigen.

use crate::bar::Media;
use std::collections::HashMap;
use zbus::zvariant::OwnedValue;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
pub(crate) const PATH: &str = "/org/mpris/MediaPlayer2";
pub(crate) const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

/// Verbindung zum Sitzungsbus (einmal öffnen, dann wiederverwenden)
pub fn connect() -> Option<zbus::blocking::Connection> {
    // Ein hängender Player darf Leiste und Insel nicht länger als eine Sekunde aufhalten
    zbus::blocking::connection::Builder::session().ok()?.method_timeout(std::time::Duration::from_secs(1)).build().ok()
}

/// „org.mpris.MediaPlayer2.firefox.instance_1_42“ → „firefox“
pub(crate) fn short_name(bus: &str) -> String {
    bus.trim_start_matches(PREFIX).split('.').next().unwrap_or("").to_string()
}

pub(crate) fn players(c: &zbus::blocking::Connection) -> Vec<String> {
    let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(c) else { return Vec::new() };
    let mut v: Vec<String> =
        dbus.list_names().unwrap_or_default().into_iter().map(|n| n.to_string()).filter(|n| n.starts_with(PREFIX)).collect();
    v.sort();
    v
}

/// Proxy ohne Eigenschafts-Cache. Mit ihm wartet `get_property` ohne jede Frist, wenn die Gegenseite schweigt:
/// zbus füllt den Cache an `method_timeout` vorbei.
pub(crate) fn uncached<'a>(
    c: &zbus::blocking::Connection,
    dest: &str,
    path: &'a str,
    iface: &'a str,
) -> zbus::Result<zbus::blocking::Proxy<'a>> {
    zbus::blocking::proxy::Builder::new(c)
        .destination(dest.to_string())?
        .path(path)?
        .interface(iface)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
}

fn proxy<'a>(c: &'a zbus::blocking::Connection, name: &'a str) -> Option<zbus::blocking::Proxy<'a>> {
    uncached(c, name, PATH, PLAYER).ok()
}

/// Titel und Interpret aus den MPRIS-Metadaten
pub fn from_metadata(meta: &HashMap<String, OwnedValue>) -> (String, String) {
    let title = meta.get("xesam:title").and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok()).unwrap_or_default();
    let artist = meta
        .get("xesam:artist")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .map(|a| a.join(", "))
        .unwrap_or_default();
    (title, artist)
}

/// Aktueller Player: der erste, der spielt, sonst der erste pausierte (gestoppte zählen nicht)
pub fn current(c: &zbus::blocking::Connection) -> Option<(String, Media)> {
    let mut paused = None;
    for name in players(c) {
        let Some(p) = proxy(c, &name) else { continue };
        let status: String = p.get_property("PlaybackStatus").unwrap_or_default();
        if status != "Playing" && status != "Paused" {
            continue;
        }
        let meta: HashMap<String, OwnedValue> = p.get_property("Metadata").unwrap_or_default();
        let (title, artist) = from_metadata(&meta);
        let title = if title.is_empty() { short_name(&name) } else { title };
        let m = Media { title, artist, playing: status == "Playing" };
        if m.playing {
            return Some((name.clone(), m));
        }
        paused.get_or_insert((name.clone(), m));
    }
    paused
}

/// Wiedergabe umschalten
pub fn play_pause(c: &zbus::blocking::Connection, name: &str) -> bool {
    proxy(c, name).is_some_and(|p| p.call_method("PlayPause", &()).is_ok())
}

/// Nächster (`"Next"`) bzw. vorheriger (`"Previous"`) Titel
pub fn skip(c: &zbus::blocking::Connection, name: &str, method: &str) -> bool {
    proxy(c, name).is_some_and(|p| p.call_method(method, &()).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Player, der nie antwortet, hält nur bis zur Frist auf, und der nächste kommt zum Zug
    #[test]
    fn a_silent_player_does_not_block() {
        use std::time::{Duration, Instant};
        struct Player(bool);
        #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
        impl Player {
            #[zbus(property)]
            async fn playback_status(&self) -> String {
                if self.0 {
                    std::future::pending::<()>().await;
                }
                "Playing".into()
            }
        }
        let Some(bus) = crate::tray::tests::TestBus::start() else { return };
        let serve = |name: &str, hangs| {
            bus.builder().serve_at(PATH, Player(hangs)).and_then(|b| b.name(format!("{PREFIX}{name}"))).and_then(|b| b.build()).unwrap()
        };
        let _a = serve("a_stumm", true);
        let _b = serve("b_munter", false);
        let c = bus.builder().method_timeout(Duration::from_secs(1)).build().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let t = Instant::now();
        std::thread::spawn(move || tx.send(current(&c)));
        let found = rx.recv_timeout(Duration::from_secs(15)).expect("hängt am stummen Player");
        assert_eq!(found.map(|f| f.1.title).as_deref(), Some("b_munter"), "nach {:?}", t.elapsed());
    }
}
