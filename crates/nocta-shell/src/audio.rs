//! Ton: Geräte, App-Lautstärken (Mixer) und Medientasten über PipeWire (D-048).
//!
//! Gelesen wird mit `pw-dump` (JSON), Lautstärken mit `wpctl get-volume` (dieselbe kubische Skala,
//! die PipeWire-Oberflächen zeigen). Gesetzt wird mit `wpctl`; über 100 % geht bis
//! [`MAX_VOLUME`]. WirePlumber merkt sich die Lautstärke jeder App selbst (restore-stream),
//! deshalb speichert Nocta dafür nichts eigenes.

use serde_json::{json, Value};

/// Eigener Begrenzer vor dem Ausgabegerät (D-219): kein Gerät und keine App, gehört in keine Liste
const LIMITER: &str = "nocta_limiter";

/// Obergrenze für Verstärkung über 100 % (1,5 = 150 %).
pub const MAX_VOLUME: f32 = 1.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: u32,
    /// Interner Name (node.name), für das Standardgerät
    pub name: String,
    /// Anzeigename: Gerätebeschreibung bzw. App-Name
    pub label: String,
    /// Bei Apps: Symbolname oder Programmname (für Symbole), sonst leer
    pub icon: String,
    /// Bei Apps: woher der Ton kommt; daraus macht [`crate::stream_app`] Name und Symbol
    pub origin: Origin,
}

/// Was PipeWire über das Programm hinter einem Strom weiß
#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub struct Origin {
    /// Prozessnummer, wie das Programm sie selbst sieht (in Flatpaks gilt sie draußen nicht)
    pub pid: Option<u32>,
    /// Dateiname des Programms, z. B. `wine64-preloader`
    pub binary: String,
    /// Kennung bei Flatpaks, z. B. `com.spotify.Client`
    pub flatpak: String,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Graph {
    pub sinks: Vec<Node>,
    pub sources: Vec<Node>,
    pub streams: Vec<Node>,
    pub default_sink: Option<String>,
    pub default_source: Option<String>,
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// pw-dump schreibt Nummern mal als Zahl, mal als Text
fn num(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

/// `pw-dump`-Ausgabe zerlegen: Ausgabegeräte, Eingabegeräte, App-Ströme, Standardgeräte.
/// Monitor-Quellen (Mitschnitt eines Ausgangs) gelten nicht als Mikrofon.
pub fn parse_dump(text: &str) -> Graph {
    let mut g = Graph::default();
    // Ändert sich der Graph während der Ausgabe, schreibt pw-dump mehrere Listen hintereinander;
    // spätere Einträge ersetzen frühere mit derselben Nummer.
    let mut objs: Vec<Value> = Vec::new();
    for list in serde_json::Deserializer::from_str(text).into_iter::<Vec<Value>>().map_while(Result::ok) {
        for o in list {
            match objs.iter_mut().find(|x| x["id"] == o["id"]) {
                Some(x) => *x = o,
                None => objs.push(o),
            }
        }
    }
    for o in &objs {
        let ty = o["type"].as_str().unwrap_or_default();
        if ty.ends_with(":Metadata") && o["props"]["metadata.name"] == "default" {
            for m in o["metadata"].as_array().into_iter().flatten() {
                let name = m["value"]["name"].as_str().map(str::to_string);
                match m["key"].as_str() {
                    Some("default.audio.sink") => g.default_sink = name,
                    Some("default.audio.source") => g.default_source = name,
                    _ => {}
                }
            }
        }
        if !ty.ends_with(":Node") {
            continue;
        }
        let p = &o["info"]["props"];
        let Some(id) = o["id"].as_u64() else { continue };
        let name = s(&p["node.name"]);
        if name.starts_with(LIMITER) {
            continue;
        }
        let desc =
            [&p["node.description"], &p["node.nick"], &p["node.name"]].into_iter().map(s).find(|x| !x.is_empty()).unwrap_or_default();
        match p["media.class"].as_str() {
            Some("Audio/Sink") => g.sinks.push(Node { id: id as u32, name, label: desc, icon: String::new(), origin: Origin::default() }),
            Some("Audio/Source") if !name.ends_with(".monitor") => {
                g.sources.push(Node { id: id as u32, name, label: desc, icon: String::new(), origin: Origin::default() })
            }
            // Systemklänge haben eigene Regler (sounds.rs) und würden hier nur kurz aufblitzen
            Some("Stream/Output/Audio") if p["application.name"] != crate::sounds::STREAM_NAME => {
                let label = [&p["application.name"], &p["media.name"], &p["node.name"]]
                    .into_iter()
                    .map(s)
                    .find(|x| !x.is_empty())
                    .unwrap_or_default();
                let icon = [&p["application.icon-name"], &p["application.process.binary"]]
                    .into_iter()
                    .map(s)
                    .find(|x| !x.is_empty())
                    .unwrap_or_default();
                // Die Flatpak-Kennung hängt am Client, nicht am Strom
                let client = num(&p["client.id"]).and_then(|c| objs.iter().find(|x| x["id"].as_u64() == Some(c)));
                let origin = Origin {
                    pid: num(&p["application.process.id"]).and_then(|n| u32::try_from(n).ok()),
                    binary: s(&p["application.process.binary"]),
                    flatpak: client.map(|c| s(&c["info"]["props"]["pipewire.access.portal.app_id"])).unwrap_or_default(),
                };
                g.streams.push(Node { id: id as u32, name, label, icon, origin });
            }
            _ => {}
        }
    }
    g
}

fn run(prog: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(prog).args(args).stderr(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Lautstärke eines Knotens (`id` oder `@DEFAULT_AUDIO_SINK@`).
pub fn volume(target: &str) -> Option<crate::control::Volume> {
    run("wpctl", &["get-volume", target]).as_deref().and_then(crate::control::parse_wpctl)
}

/// Lautstärke setzen, 0 … [`MAX_VOLUME`].
pub fn set_volume(target: &str, level: f32) -> bool {
    let lim = format!("{MAX_VOLUME}");
    run("wpctl", &["set-volume", "-l", &lim, target, &format!("{:.2}", level.clamp(0.0, MAX_VOLUME))]).is_some()
}

/// Stumm: `on` = Some(true/false) setzen, None = umschalten.
pub fn set_mute(target: &str, on: Option<bool>) -> bool {
    let v = match on {
        Some(true) => "1",
        Some(false) => "0",
        None => "toggle",
    };
    run("wpctl", &["set-mute", target, v]).is_some()
}

pub fn set_default(id: u32) -> bool {
    run("wpctl", &["set-default", &id.to_string()]).is_some()
}

/// Neue Lautstärke nach einem Medientasten-Schritt: in 5-%-Schritten auf das Raster, bis
/// [`MAX_VOLUME`]. Die Raste bei 100 % macht der Aufrufer ([`hold_at_full`]).
pub fn step_level(level: f32, up: bool) -> f32 {
    let pct = (level * 100.0).round() as i32;
    let next = if up { (pct / 5 + 1) * 5 } else { ((pct + 4) / 5 - 1) * 5 };
    (next.clamp(0, (MAX_VOLUME * 100.0).round() as i32) as f32) / 100.0
}

/// Raste bei 100 %: Wer mit gehaltener Taste (Wiederholung) bei genau 100 % ankommt, bleibt dort,
/// bis die Taste einmal losgelassen wurde, also mehr als `gap_ms` seit dem letzten Schritt
/// vergangen sind. `last_ms`: Zeitpunkt des letzten Schritts, `now_ms`: jetzt.
pub fn hold_at_full(level: f32, last_ms: u64, now_ms: u64, gap_ms: u64) -> bool {
    (level - 1.0).abs() < 0.005 && now_ms.saturating_sub(last_ms) < gap_ms
}

pub fn graph() -> Graph {
    run("pw-dump", &[]).as_deref().map(parse_dump).unwrap_or_default()
}

/// Alles für Mixer und Geräteauswahl als JSON (`nocta-ctl audio`); null ohne PipeWire.
pub fn state_json() -> Value {
    let Some(dump) = run("pw-dump", &[]) else { return Value::Null };
    let g = parse_dump(&dump);
    let vol = |id: u32| volume(&id.to_string()).map(|v| json!({"level": v.level, "muted": v.muted})).unwrap_or(Value::Null);
    let dev = |n: &Node, def: &Option<String>| json!({"id": n.id, "label": n.label, "default": def.as_deref() == Some(n.name.as_str()), "volume": vol(n.id)});
    json!({
        "max": MAX_VOLUME,
        "sinks": g.sinks.iter().map(|n| dev(n, &g.default_sink)).collect::<Vec<_>>(),
        "sources": g.sources.iter().map(|n| dev(n, &g.default_source)).collect::<Vec<_>>(),
        "streams": g.streams.iter().map(|n| {
            let shown = crate::stream_app::present(n);
            json!({"id": n.id, "label": shown.label, "icon": shown.icon, "volume": vol(n.id)})
        }).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_lists_in_one_dump_are_joined() {
        let node = |id: u32, app: &str| {
            json!([{"id": id, "type": "PipeWire:Interface:Node",
                "info": {"props": {"media.class": "Stream/Output/Audio", "application.name": app}}}])
        };
        let g = parse_dump(&format!("{}\n{}\n{}\n", node(1, "a"), node(2, "b"), node(1, "c")));
        let got: Vec<_> = g.streams.iter().map(|s| (s.id, s.label.as_str())).collect();
        assert_eq!(got, [(1, "c"), (2, "b")]);
    }

    #[test]
    fn own_limiter_is_not_listed() {
        let n = |id: u32, name: &str, class: &str| json!({"id": id, "type": "PipeWire:Interface:Node", "info": {"props": {"node.name": name, "media.class": class}}});
        let l = json!([
            n(1, "nocta_limiter", "Audio/Sink"),
            n(2, "nocta_limiter_out", "Stream/Output/Audio"),
            n(3, "alsa_output.x", "Audio/Sink")
        ]);
        let g = parse_dump(&l.to_string());
        assert_eq!((g.sinks.len(), g.streams.len()), (1, 0));
        assert_eq!(g.sinks[0].name, "alsa_output.x");
    }

    #[test]
    fn stream_knows_its_process_and_flatpak() {
        // Form wie bei PipeWire 1.0.5 mit einem Programm hinter /.flatpak-info: Die Kennung steht nur am Client
        let dump = json!([
            {"id": 37, "type": "PipeWire:Interface:Client",
                "info": {"props": {"application.name": "Spotify", "pipewire.access.portal.app_id": "com.spotify.Client"}}},
            {"id": 40, "type": "PipeWire:Interface:Node",
                "info": {"props": {"media.class": "Stream/Output/Audio", "application.name": "Spotify", "client.id": 37,
                    "application.process.id": 3, "application.process.binary": "spotify"}}},
            {"id": 41, "type": "PipeWire:Interface:Node",
                "info": {"props": {"media.class": "Stream/Output/Audio", "application.name": "Voyage", "client.id": "35",
                    "application.process.id": "19"}}},
        ]);
        let g = parse_dump(&dump.to_string());
        let spotify = Origin { pid: Some(3), binary: "spotify".into(), flatpak: "com.spotify.Client".into() };
        assert_eq!(g.streams[0].origin, spotify);
        assert_eq!(g.streams[1].origin, Origin { pid: Some(19), ..Default::default() });
    }

    #[test]
    fn parses_real_pw_dump() {
        // Aufgenommen mit PipeWire 1.x: zwei Null-Senken und Firefox als Strom
        let g = parse_dump(include_str!("../tests/data/pw-dump.json"));
        let sinks: Vec<_> = g.sinks.iter().map(|n| n.label.as_str()).collect();
        assert_eq!(sinks, ["Kopfhoerer", "Monitorlautsprecher"]);
        assert_eq!(g.default_sink.as_deref(), Some("Kopfhoerer"));
        assert_eq!(g.streams.len(), 1);
        assert_eq!((g.streams[0].label.as_str(), g.streams[0].icon.as_str()), ("Firefox", "pacat"));
        assert!(g.sources.is_empty(), "Monitor-Quellen sind keine Mikrofone");
    }

    #[test]
    fn full_volume_detent_holds_key_repeat_only() {
        assert!(hold_at_full(1.0, 1000, 1200, 500), "Tastenwiederholung bleibt bei 100 %");
        assert!(!hold_at_full(1.0, 1000, 1800, 500), "neuer Druck geht drüber");
        assert!(!hold_at_full(0.95, 1000, 1200, 500));
    }

    #[test]
    fn garbage_gives_empty_graph() {
        assert_eq!(parse_dump("kein json"), Graph::default());
    }

    #[test]
    fn steps_snap_to_grid_and_stop_at_max() {
        assert_eq!(step_level(0.42, true), 0.45);
        assert_eq!(step_level(0.42, false), 0.40);
        assert_eq!(step_level(0.40, false), 0.35);
        assert_eq!(step_level(0.95, true), 1.0);
        assert_eq!(step_level(1.0, true), 1.05);
        assert_eq!(step_level(1.5, true), 1.5);
        assert_eq!(step_level(0.0, false), 0.0);
    }
}
