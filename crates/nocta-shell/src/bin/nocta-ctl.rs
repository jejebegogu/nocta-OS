//! nocta-ctl: Systemzustand lesen und setzen – gemeinsames Backend für Kontrollzentrum und
//! Einstellungen (die Qt-App ruft es auf, damit es nur eine Umsetzung gibt).
//!
//! nocta-ctl wifi [now | rescan]         → WLAN-Netze, Zustand, Kabel (JSON); now = ohne Suche, sofort
//! nocta-ctl wifi connect SSID           → verbinden; Passwort (falls nötig) als erste Zeile auf stdin
//! nocta-ctl wifi disconnect | forget SSID
//! nocta-ctl wifi info SSID | secret SSID → Adressen, Lease, Sicherheit | Passwort und QR-Code
//! nocta-ctl wifi auto SSID on|off        → mit diesem Netz von selbst verbinden?
//! nocta-ctl wifi prefer last|best        → welches Netz dabei gewinnt
//! nocta-ctl wifi link wired|wifi         → Vorrang, wenn Kabel und WLAN verbunden sind
//! nocta-ctl wifi nat                     → NAT-Typ, fragt zwei öffentliche STUN-Server
//! nocta-ctl audio                      → Ausgabe-/Eingabegeräte und App-Ströme mit Lautstärke (JSON)
//! nocta-ctl set node_volume ID 0.0–1.5 | node_mute ID on|off|toggle | default ID (Mixer, Geräte)
//! nocta-ctl media volume-up|volume-down|mute|mic-mute|play-pause|next|previous|brightness-up|
//!                 brightness-down  → Medientaste ausführen, Einblendung über die Compositor-IPC
//! nocta-ctl state                      → JSON mit allen vorhandenen Backends (fehlend = null)
//! nocta-ctl state settings             → dasselbe ohne Ton und WLAN (startet dafür keine Hilfsprogramme)
//! nocta-ctl set volume 0.0–1.0 | mute toggle | brightness 0.0–1.0 | wifi on|off | dnd on|off
//!                | update_check on|off (Hintergrundsuche nach Updates)
//!                | scale 0.5…3 (Zoom aller Bildschirme, über die Compositor-IPC)
//!                | shake_to_find on|off | shake_wiggles 2-6 | ctrl_ripple on|off (Zeiger finden, über die Compositor-IPC)
//!                | cursor_theme NAME (Zeiger-Theme, „nocta-zeiger“ = Nocta)
//!                | cursor_color nocta|white|black|contrast|#rrggbb (Farbe der Nocta-Zeiger)
//!                | touchpad_natural_scroll on|off (Touchpad: Inhalt folgt den Fingern)
//!                | touchpad_gestures on|off (Touchpad: Gesten mit mehreren Fingern)
//!                | touchpad_tap on|off (Touchpad: Tippen klickt)
//!                | scroll_speed 0.25-3 (Scrolltempo Touchpad und Mausrad, 1 = 100 %)
//! nocta-ctl outputs                    → Bildschirme mit Modi, Drehung, Anordnung (JSON)
//! nocta-ctl outputs apply JSON          → Probe anwenden (Liste wie IPC apply_outputs; nach 15 s
//!                                         ohne confirm zurück), Antwort als JSON
//! nocta-ctl outputs zoom DP-1 1.25      → Zoom eines Bildschirms, gilt sofort
//! nocta-ctl outputs ui DP-1 0.75        → Größe von Leiste und Dock dort, gilt sofort
//! nocta-ctl outputs span size           → Maus zwischen Bildschirmen: size (echte Größe), equal, pixels
//! nocta-ctl outputs confirm | revert | identify on|off
//! nocta-ctl project [internal|mirror|extend|external] → Bildschirme umschalten wie Super+P (JSON)
//! nocta-ctl panel [JSON]               → Belegung der oberen Leiste ({"left":[…],"center":[…],"right":[…],
//!                                         "autohide":true|false})
//! nocta-ctl dock [list | pin ID | unpin ID] → angeheftete Apps
//! nocta-ctl dock config | save JSON     → Aussehen, Verhalten und Inhalt der Docks (dock.rs)
//! nocta-ctl start [position dock|left|right|center] → Startmenü: wo es aufgeht (JSON)
//! nocta-ctl island media|timer|pomodoro|calc|weather|agenda|toggle|close → Seite der Insel auf-/zuklappen
//! nocta-ctl widgets [add ART | remove NUMMER | island JSON] → Desktop-Widgets und Inselseiten (JSON)
//! nocta-ctl weather search NAME | set JSON | off → Ort fürs Wetter
//! nocta-ctl calendar set | clear        → iCal-Adresse von stdin in den Schlüsselbund legen bzw. löschen
//! nocta-ctl sound                      → Systemklänge: Aktionen, Lautstärken, eigene Klänge (JSON)
//! nocta-ctl sound play AKTION          → Klang einer Aktion spielen (still, wenn ausgeschaltet)
//! nocta-ctl sound preview AKTION | try DATEI → probehören (auch wenn ausgeschaltet)
//! nocta-ctl sound set all on|off | all volume N | all style stadion|flach|mix | all mix REGLER N | all mix preset NAME | all pitch tief|tiefer|hoch | all reset
//! nocta-ctl sound set AKTION on|off | volume N | source builtin:AKTION|own:NAME | reset
//! nocta-ctl sound import DATEI | remove NAME → eigenen Klang hinzufügen (jedes Format, das ffmpeg liest) bzw. löschen
//! nocta-ctl wallpaper [list]           → Hintergrundbilder und Auswahl je Bildschirm (JSON)
//! nocta-ctl wallpaper set all|BILDSCHIRM QUELLE [fill|fit] [0-100] → Hintergrund setzen
//!                                         (QUELLE: builtin:NAME oder own:KENNUNG aus der Liste)
//! nocta-ctl cursor-import DATEI           → Windows-Zeigerpaket (.zip, .cur, .ani) als Zeiger-Theme ablegen
//! nocta-ctl cursor-remove NAME | cursor-list → Paket löschen; Rollen und alle Zeiger mit Vorschau (JSON)
//! nocta-ctl cursor-role ROLLE|all QUELLE|"" → einzelner Zeiger, Quelle aus cursor-list, "" = zurück (JSON)
//! nocta-ctl wallpaper import DATEI | use all|BILDSCHIRM DATEI | remove QUELLE → eigenes Bild
//! nocta-ctl terminal                   → Einstellungen des Nocta-Terminals und Aliase der Shell (JSON)
//! nocta-ctl terminal set tabs open|folded | set font 8–40 | key AKTION default|off|TASTE
//! nocta-ctl terminal alias set | remove NAME | file | defaults → Alias (JSON über stdin), Datei zum Öffnen
//! nocta-ctl clipboard watch            → Zwischenablage-Verlauf sammeln, bis die Sitzung endet
//! nocta-ctl clipboard store            → aktuellen Inhalt ablegen (ruft wl-paste --watch auf)
//! nocta-ctl report                     → Fehlerbericht schreiben (Pfad als JSON), Ordner: folders
//! nocta-ctl folders                    → wohin Bildschirmfotos und Fehlerberichte kommen (JSON)
//! nocta-ctl folders path screenshots|reports → nur der Pfad, der Ordner ist dann da (ensure: als JSON)
//! nocta-ctl folders set screenshots|reports ORDNER | reset screenshots|reports
//! nocta-ctl report status              → zeichnet die Grafikkarte oder der Prozessor? (JSON)
//! nocta-ctl idle [screen_off|lock|suspend|battery_screen_off|battery_suspend=SEK …] → Leerlauf lesen bzw. setzen (0 = nie)
//! nocta-ctl power [profile=power-saver|balanced|performance] [saver_below=PROZENT] [warn_low|warn_critical=0|1] → Energiemodus (D-235), Akkuwarnung (D-253), Antwort als JSON
//! nocta-ctl night [JSON]                 → Nachtlicht lesen bzw. setzen ({"on","temperature",
//!                                         "from","to"} oder "schedule": null), Antwort als JSON

use nocta_design::look::{Look, Tint};
use nocta_i18n::{tf, tr};
use nocta_shell::shotfile::Prefs;
use nocta_shell::{audio, control, notify, sysinfo};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let ok = match a.as_slice() {
        // `settings`: was das Fenster der Einstellungen alle paar Sekunden braucht. Ton, WLAN und
        // Bluetooth fragen dort die eigenen Seiten ab, hier kosteten sie nur Hilfsprogramme (D-237)
        ["state"] | ["state", "settings"] => {
            let s = if args.len() == 1 { control::read_basic() } else { control::read_files() };
            let i = sysinfo::read();
            let m = nocta_design::motion::prefs();
            let areas: Vec<_> = nocta_design::motion::AREAS.iter().map(|(k, n)| json!({"key": k, "name": tr(n)})).collect();
            let motion = json!({"speed": m.speed, "all_off": m.all_off, "off": m.off, "areas": areas});
            // Farbschema, das das Desktop-Portal anderen Apps meldet (GSettings)
            let color_scheme = std::process::Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "color-scheme"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| match String::from_utf8_lossy(&o.stdout).trim().trim_matches('\'') {
                    "prefer-dark" => "dark",
                    "prefer-light" => "light",
                    _ => "default",
                });
            let l = nocta_design::look::look();
            let look = json!({
                "grain": (l.grain * 100.0).round() as i32,
                "browser_glass": (l.browser_glass * 100.0).round() as i32,
                "browser_grain": l.browser_grain,
                "browser_tint": l.browser_tint.id(),
                "browser_tabs": if l.browser_floating { "floating" } else { "attached" },
            });
            let v = json!({
                "volume": s.volume.as_ref().map(|v| json!({"level": v.level, "muted": v.muted})),
                "brightness": s.brightness,
                "wifi": s.wifi.as_ref().map(|w| json!({"enabled": w.enabled, "ssid": w.ssid})),
                "battery": s.battery.as_ref().map(|b| {
                    let d = nocta_shell::power::draw(&control::sys_root()).unwrap_or_default();
                    json!({"percent": b.percent, "charging": b.charging, "watts": d.watts, "minutes": d.minutes, "health": d.health})
                }),
                "dnd": notify::dnd(),
                "update_check": nocta_shell::updates::load().check,
                // Skalierung des Hauptbildschirms; null ohne Compositor
                "scale": nocta_shell::ipc_timeout(&json!({"cmd": "outputs"}), 2000)
                    .and_then(|v| v["outputs"].get(0).and_then(|o| o["scale"].as_f64())),
                // Zeiger finden (Schütteln, Strg-Tropfen); null ohne Compositor
                "motion": motion,
                "look": look,
                "color_scheme": color_scheme,
                "pointer_fx": nocta_shell::ipc_timeout(&json!({"cmd": "pointer_fx"}), 2000)
                    .filter(|r| r["ok"].as_bool() == Some(true))
                    .map(|r| json!({"shake": r["shake"], "shake_wiggles": r["shake_wiggles"], "color": r["color"], "ripple": r["ripple"], "theme": r["theme"], "themes": r["themes"], "roles": r["roles"]})),
                // Touch und Stift; null ohne Compositor
                "touch": nocta_shell::ipc_timeout(&json!({"cmd": "tablet"}), 2000)
                    .filter(|r| r["ok"].as_bool() == Some(true))
                    .map(|r| json!({"present": r["touch"], "rotate": r["rotate"], "osk": r["osk"], "dots": r["dots"]})),
                // Touchpad; null ohne Compositor
                "touchpad": nocta_shell::ipc_timeout(&json!({"cmd": "touchpad"}), 2000)
                    .filter(|r| r["ok"].as_bool() == Some(true))
                    .map(|r| json!({"present": r["present"], "natural_scroll": r["natural_scroll"], "speed": r["speed"], "gestures": r["gestures"], "tap": r["tap"]})),
                "system": {
                    "os": i.os, "kernel": i.kernel, "host": i.host, "cpu": i.cpu, "cores": i.cores,
                    "memory_bytes": i.memory_bytes, "disk_total_bytes": i.disk_total_bytes, "disk_free_bytes": i.disk_free_bytes,
                },
            });
            println!("{v}");
            true
        }
        // Aussehen, Verhalten und Inhalt aller Docks (Einstellungen → Dock)
        ["dock", "config"] => {
            println!("{}", dock_json());
            true
        }
        ["dock", "save", text] => match serde_json::from_str::<serde_json::Value>(text) {
            Ok(v) if v["look"].is_object() => {
                report(nocta_shell::dock::save_json(&v).map_err(|e| tf!("nicht gespeichert: {e}", "not saved: {e}")))
            }
            _ => report(Err(tr("ungültige Dock-Einstellung").into())),
        },
        ["start", rest @ ..] => {
            use nocta_shell::start::{Config, Position};
            let mut cfg = Config::load();
            let saved = match rest {
                [] => Ok(()),
                ["position", p] if Position::from_id(p).is_some() => {
                    cfg.position = Position::from_id(p).unwrap_or_default();
                    cfg.save()
                }
                _ => {
                    eprintln!("Aufruf: nocta-ctl start [position dock|left|right|center]");
                    std::process::exit(2);
                }
            };
            println!(
                "{}",
                json!({"ok": saved.is_ok(), "position": cfg.position.id(), "error": saved.as_ref().err().map(|e| tf!("nicht gespeichert: {e}", "not saved: {e}"))})
            );
            saved.is_ok()
        }
        ["dock", rest @ ..] => {
            // Angeheftete Apps im Dock: auflisten, anheften, lösen (das Dock liest die Datei neu)
            use nocta_shell::{desktop, dock};
            let apps = desktop::load_all();
            let res = match rest {
                [] | ["list"] => Ok(dock::pinned(&apps)),
                ["pin", id] => dock::set_pinned(&apps, id, true),
                ["unpin", id] => dock::set_pinned(&apps, id, false),
                _ => {
                    eprintln!("Aufruf: nocta-ctl dock [list | pin ID | unpin ID | config | save JSON]");
                    std::process::exit(2);
                }
            };
            match res {
                Ok(list) => {
                    println!("{}", json!({"ok": true, "pinned": list}));
                    true
                }
                Err(e) => {
                    println!("{}", json!({"ok": false, "error": tf!("Dock-Liste nicht schreibbar: {e}", "Dock list not writable: {e}")}));
                    false
                }
            }
        }
        ["icons", rest @ ..] => {
            // Echte Symbole der beliebten Apps (D-057): zwischengespeicherte zeigen bzw. laden
            use nocta_shell::brand;
            let fetch = match rest {
                [] => false,
                ["fetch"] => true,
                // Symbole beliebiger Startseiten bzw. Bildadressen (App-Center, Windows-Treffer):
                // {"URL": Pfad|null}, parallel geladen
                [mode @ ("site" | "url"), urls @ ..] => {
                    let direct = *mode == "url";
                    let handles: Vec<_> = urls
                        .iter()
                        .take(40)
                        .map(|u| {
                            let u = u.to_string();
                            std::thread::spawn(move || (u.clone(), brand::icon_for_url(&u, direct)))
                        })
                        .collect();
                    let mut m = serde_json::Map::new();
                    for h in handles {
                        if let Ok((u, p)) = h.join() {
                            m.insert(u, p.map(|p| json!(p.to_string_lossy())).unwrap_or(serde_json::Value::Null));
                        }
                    }
                    println!("{}", serde_json::Value::Object(m));
                    std::process::exit(0);
                }
                _ => {
                    eprintln!("Aufruf: nocta-ctl icons [fetch | site URL… | url BILDADRESSE…]");
                    std::process::exit(2);
                }
            };
            let mut m = serde_json::Map::new();
            for b in brand::BRANDS {
                let p = if fetch { brand::fetch(b) } else { brand::cached(b.id) };
                m.insert(b.id.into(), p.map(|p| json!(p.to_string_lossy())).unwrap_or(serde_json::Value::Null));
            }
            println!("{}", serde_json::Value::Object(m));
            true
        }
        ["panel", rest @ ..] => {
            // Belegung der oberen Leiste lesen oder setzen (die Leiste liest die Datei neu)
            use nocta_shell::bar::{Config, Section, Widget};
            let mut cfg = Config::load();
            if let [arg] = rest {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(arg) else {
                    eprintln!("Aufruf: nocta-ctl panel [JSON]");
                    std::process::exit(2);
                };
                // Ohne Angabe bleibt es beim Verstecken wie eingestellt
                let autohide = v["autohide"].as_bool().unwrap_or(cfg.autohide);
                let mut next = Config { left: Vec::new(), center: Vec::new(), right: Vec::new(), autohide };
                for sec in Section::ALL {
                    for id in v[sec.id()].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
                        if let Some(w) = Widget::from_id(id) {
                            let n = next.section(sec).len();
                            next.place(w, sec, n);
                        }
                    }
                }
                if let Err(e) = next.save() {
                    println!("{}", json!({"ok": false, "error": tf!("nicht gespeichert: {e}", "not saved: {e}")}));
                    std::process::exit(1);
                }
                cfg = next;
            }
            let ids = |s: Section| cfg.section(s).iter().map(|w| w.id()).collect::<Vec<_>>();
            // Einmaliges (die Insel) fehlt im Vorrat, solange es auf der Leiste liegt
            let offers = cfg.offers();
            let widgets: Vec<_> =
                Widget::ALL.into_iter().map(|w| json!({"id": w.id(), "name": w.name(), "offer": offers.contains(&w)})).collect();
            println!(
                "{}",
                json!({"ok": true, "left": ids(Section::Left), "center": ids(Section::Center), "right": ids(Section::Right), "widgets": widgets, "autohide": cfg.autohide})
            );
            true
        }
        ["widgets", rest @ ..] => {
            // Desktop-Widgets und Seiten der Insel (nocta-widgets und die Leiste lesen die Dateien neu)
            use nocta_shell::island;
            use nocta_shell::pages::Page;
            use nocta_shell::widgets::{Kind, Layout, Note};
            let (mut l, mut c) = (Layout::load(), island::Config::load());
            let saved = match rest {
                [] => Ok(()),
                ["add", kind] if Kind::from_id(kind).is_some() => {
                    // Bildschirm mit dem Zeiger, sonst der erste
                    let outs = nocta_shell::ipc_timeout(&json!({"cmd": "outputs"}), 2000).and_then(|v| v["outputs"].as_array().cloned());
                    let outs = outs.unwrap_or_default();
                    let o = outs.iter().find(|o| o["pointer"] == true).or(outs.first()).cloned().unwrap_or_default();
                    let n = |k: &str, d: i64| o[k].as_i64().unwrap_or(d) as i32;
                    let used = |id: u32| Note::path(id).is_some_and(|p| p.exists());
                    if let Some(k) = Kind::from_id(kind) {
                        l.add(k, o["name"].as_str().unwrap_or(""), (n("width", 1920), n("height", 1080)), None, used);
                    }
                    l.save()
                }
                ["remove", id] if id.parse::<u32>().is_ok() => {
                    l.remove(id.parse().unwrap_or(0));
                    l.save()
                }
                ["island", cfg] if serde_json::from_str::<serde_json::Value>(cfg).is_ok_and(|v| v.is_object()) => {
                    c = island::Config::parse(cfg);
                    c.save()
                }
                _ => {
                    eprintln!("Aufruf: nocta-ctl widgets [add ART | remove NUMMER | island JSON]");
                    std::process::exit(2);
                }
            };
            let place = nocta_shell::weather::Place::load();
            println!(
                "{}",
                json!({
                    "ok": saved.is_ok(),
                    "error": saved.as_ref().err().map(|e| tf!("nicht gespeichert: {e}", "not saved: {e}")),
                    "kinds": Kind::offered().map(|k| json!({"id": k.id(), "name": k.name()})).collect::<Vec<_>>(),
                    "items": l.items.iter().map(|i| json!({"id": i.id, "kind": i.kind.id(), "name": i.kind.name()})).collect::<Vec<_>>(),
                    "pages": Page::ALL.iter().map(|p| json!({"id": p.id(), "name": p.name(), "on": c.pages.contains(p), "quick": c.quick.contains(p)})).collect::<Vec<_>>(),
                    "fill": c.fill,
                    "calendar_window": c.calendar_window,
                    "calendar": nocta_shell::agenda::configured(),
                    "weather": place.map(|p| p.name),
                })
            );
            saved.is_ok()
        }
        ["weather", rest @ ..] => {
            use nocta_shell::weather::{self, Place};
            let r = match rest {
                ["search", name] => match weather::search(name) {
                    Some(l) => {
                        json!({"ok": true, "places": l.iter().map(|(label, p)| json!({"label": label, "place": p.json()})).collect::<Vec<_>>()})
                    }
                    None => json!({"ok": false, "error": tr("Die Ortssuche ist nicht erreichbar.")}),
                },
                ["set", place] => match serde_json::from_str(place).ok().and_then(|v| Place::from_json(&v)).map(|p| p.save()) {
                    Some(Ok(())) => json!({"ok": true}),
                    Some(Err(e)) => json!({"ok": false, "error": tf!("nicht gespeichert: {e}", "not saved: {e}")}),
                    None => json!({"ok": false, "error": tr("ungültiger Ort")}),
                },
                ["off"] => {
                    Place::clear();
                    json!({"ok": true})
                }
                _ => {
                    eprintln!("Aufruf: nocta-ctl weather search NAME | set JSON | off");
                    std::process::exit(2);
                }
            };
            println!("{r}");
            r["ok"] == true
        }
        ["calendar", cmd @ ("set" | "clear")] => {
            // Die iCal-Adresse ist ein Geheimnis: nur über stdin, nie in Argumenten oder Ausgaben
            use nocta_shell::{agenda, bar};
            let r = if *cmd == "set" {
                let mut url = String::new();
                let _ = std::io::stdin().read_line(&mut url);
                agenda::store_url(&url).and_then(|_| agenda::fetch().map(|_| ()).inspect_err(|_| agenda::clear_url()))
            } else {
                agenda::clear_url();
                Ok(())
            };
            if r.is_ok() && *cmd == "set" {
                // Der Lauftext erscheint gleich in der Leiste, falls er dort noch nicht liegt
                let mut cfg = bar::Config::load();
                if cfg.find(bar::Widget::Agenda).is_none() {
                    cfg.place(bar::Widget::Agenda, bar::Section::Left, usize::MAX);
                    let _ = cfg.save();
                }
            }
            println!("{}", json!({"ok": r.is_ok(), "error": r.as_ref().err()}));
            r.is_ok()
        }
        ["island", page] => {
            // Seite der Insel auf- oder zuklappen (Super+C öffnet so den Rechner)
            let sent = nocta_shell::island_command(page);
            if !sent {
                eprintln!("Leiste nicht erreichbar (läuft nocta-panel?)");
            }
            sent
        }
        ["idle", rest @ ..] => {
            // Leerlauf: Bildschirm aus / Sperre nach Sekunden (0 = nie), Compositor speichert
            let mut req = json!({"cmd": "idle"});
            for kv in rest {
                let parsed = kv.split_once('=').and_then(|(k, v)| v.parse::<u64>().ok().map(|n| (k, n)));
                match parsed {
                    Some((k @ ("screen_off" | "lock" | "suspend" | "battery_screen_off" | "battery_suspend"), n)) => req[k] = json!(n),
                    _ => {
                        eprintln!("Aufruf: nocta-ctl idle [screen_off|lock|suspend|battery_screen_off|battery_suspend=SEK …]");
                        std::process::exit(2);
                    }
                }
            }
            match nocta_shell::ipc_timeout(&req, 4000) {
                Some(r) => {
                    println!("{r}");
                    r["ok"].as_bool() == Some(true)
                }
                None => {
                    println!("{}", json!({"ok": false, "error": tr("Compositor nicht erreichbar")}));
                    false
                }
            }
        }
        ["power", rest @ ..] => {
            use nocta_shell::power;
            let mut cfg = power::Config::load();
            let mut error = None;
            for kv in rest {
                let r = match kv.split_once('=') {
                    Some(("profile", p)) if power::PROFILES.contains(&p) => power::set_profile(p),
                    Some((k, v)) if cfg.set(k, v) => cfg.save().map_err(|e| e.to_string()),
                    _ => {
                        eprintln!("Aufruf: nocta-ctl power [profile=power-saver|balanced|performance] [saver_below=0…100] [warn_low|warn_critical=0|1]");
                        std::process::exit(2);
                    }
                };
                error = error.or(r.err());
            }
            let now = power::profile();
            println!(
                "{}",
                json!({
                    "ok": error.is_none(), "error": error,
                    "profile": now.as_ref().map(|p| &p.0), "profiles": now.as_ref().map(|p| &p.1),
                    "saver_below": cfg.saver_below, "warn_low": cfg.warn_low, "warn_critical": cfg.warn_critical,
                })
            );
            error.is_none()
        }
        ["night", rest @ ..] => {
            let mut req = json!({"cmd": "night_light"});
            if let [arg] = rest {
                match serde_json::from_str::<serde_json::Value>(arg) {
                    Ok(serde_json::Value::Object(m)) => {
                        for (k, v) in m {
                            req[k] = v;
                        }
                    }
                    _ => {
                        eprintln!("Aufruf: nocta-ctl night [JSON]");
                        std::process::exit(2);
                    }
                }
            }
            match nocta_shell::ipc_timeout(&req, 4000) {
                Some(r) => {
                    println!("{r}");
                    r["ok"].as_bool() == Some(true)
                }
                None => {
                    println!("{}", json!({"ok": false, "error": tr("Compositor nicht erreichbar")}));
                    false
                }
            }
        }
        ["project", rest @ ..] if rest.len() < 2 => {
            let mut req = json!({"cmd": "projection"});
            if let [mode] = rest {
                req["mode"] = json!(mode);
            }
            let r =
                nocta_shell::ipc_timeout(&req, 8000).unwrap_or_else(|| json!({"ok": false, "error": tr("Compositor nicht erreichbar")}));
            println!("{r}");
            r["ok"].as_bool() == Some(true)
        }
        ["outputs", rest @ ..] => {
            let req = match rest {
                [] => Some(json!({"cmd": "outputs"})),
                ["apply", list] => serde_json::from_str::<serde_json::Value>(list)
                    .ok()
                    .map(|l| json!({"cmd": "apply_outputs", "outputs": l, "trial": true})),
                ["zoom", name, v] => {
                    v.replace(',', ".").parse::<f64>().ok().map(|s| json!({"cmd": "set_scale", "scale": s, "output": name}))
                }
                ["ui", name, v] => v.replace(',', ".").parse::<f64>().ok().map(|s| json!({"cmd": "set_ui", "size": s, "output": name})),
                ["span", v] => Some(json!({"cmd": "set_span", "span": v})),
                ["confirm"] => Some(json!({"cmd": "confirm_outputs"})),
                ["revert"] => Some(json!({"cmd": "revert_outputs"})),
                ["identify", on @ ("on" | "off")] => {
                    Some(json!({"cmd": "identify_outputs", "on": *on == "on", "app_id": "nocta-settings"}))
                }
                _ => None,
            };
            let Some(req) = req else {
                eprintln!("Aufruf: nocta-ctl outputs [apply JSON | zoom BILDSCHIRM 1-3 | ui BILDSCHIRM 0.5-1.5 | span size|equal|pixels | confirm | revert | identify on|off]");
                std::process::exit(2);
            };
            match nocta_shell::ipc_timeout(&req, 8000) {
                Some(r) => {
                    println!("{r}");
                    r["ok"].as_bool() == Some(true)
                }
                None => {
                    println!("{}", json!({"ok": false, "error": tr("Compositor nicht erreichbar")}));
                    false
                }
            }
        }
        ["set", "volume", v] => v.parse().map(control::set_volume).unwrap_or(false),
        ["audio"] => {
            println!("{}", audio::state_json());
            true
        }
        ["set", "node_volume", id, v] => id.parse::<u32>().is_ok() && v.parse().is_ok_and(|l| audio::set_volume(id, l)),
        ["set", "node_mute", id, m @ ("on" | "off" | "toggle")] => {
            id.parse::<u32>().is_ok() && audio::set_mute(id, if *m == "toggle" { None } else { Some(*m == "on") })
        }
        ["set", "default", id] => id.parse().is_ok_and(audio::set_default),
        ["media", key] => media(key),
        ["sound", rest @ ..] => sound(rest),
        ["wifi", rest @ ..] => wifi(rest),
        ["bluetooth", rest @ ..] => bluetooth(rest),
        // Logitech-Geräte über Solaar (D-059): Geräte, Akku, Einstellungen; setzen per Seriennummer
        ["logi"] => {
            println!("{}", nocta_shell::logi::state_json());
            true
        }
        ["logi", "set", serial, name, value] => match nocta_shell::logi::set(serial, name, value) {
            Ok(()) => {
                println!("{}", json!({"ok": true}));
                true
            }
            Err(e) => {
                println!("{}", json!({"ok": false, "error": e}));
                false
            }
        },
        // Eigenes Konto: Name und Passwort; Passwörter kommen zeilenweise über stdin
        ["account"] => {
            println!("{}", nocta_shell::account::info_json());
            true
        }
        ["account", "password"] => {
            let l = stdin_lines(2);
            report(nocta_shell::account::set_password(&l[0], &l[1]))
        }
        ["account", "name", name] => {
            let l = stdin_lines(1);
            report(nocta_shell::account::set_name(&l[0], name))
        }
        // Willkommen-Rundgang (D-083): erledigt markieren, damit er nicht mehr von selbst startet
        // Fehlerbericht (Einstellungen → System)
        ["report"] => match nocta_shell::report::create() {
            Ok(p) => {
                println!("{}", json!({"ok": true, "path": p}));
                true
            }
            Err(e) => report(Err(e)),
        },
        ["folders"] => {
            println!("{}", nocta_shell::savedirs::state());
            true
        }
        ["folders", "path", key] if nocta_shell::savedirs::KEYS.contains(key) => match nocta_shell::savedirs::dir(key) {
            Ok(p) => {
                println!("{}", p.display());
                true
            }
            Err(e) => {
                eprintln!("nocta-ctl: {e}");
                false
            }
        },
        ["folders", "ensure", key] if nocta_shell::savedirs::KEYS.contains(key) => match nocta_shell::savedirs::dir(key) {
            Ok(p) => {
                println!("{}", json!({"ok": true, "path": p}));
                true
            }
            Err(e) => report(Err(e)),
        },
        ["folders", "set", key, path] => report(nocta_shell::savedirs::set(key, Some(path))),
        ["folders", "reset", key] => report(nocta_shell::savedirs::set(key, None)),
        // Format und Dauer von Bildschirmfotos (Einstellungen → System, D-210)
        ["screenshot"] => {
            println!("{}", Prefs::state());
            true
        }
        ["screenshot", "default"] => {
            let p = Prefs::load();
            println!("{} {}", p.format.key(), p.seconds);
            true
        }
        ["screenshot", "set", key, value] => report(Prefs::set(key, value)),
        // Datei als Verweis für die Zwischenablage
        ["screenshot", "uri", path] => {
            println!("file://{}\r", nocta_shell::deskfiles::encode(std::path::Path::new(path)));
            true
        }
        ["report", "status"] => {
            println!("{}", nocta_shell::report::status());
            true
        }
        ["welcome", "done"] => report(welcome_done()),
        // Tastenkürzel (D-085): lesen; speichern liest die ganze Datei als JSON von stdin
        ["shortcuts"] => {
            println!("{}", nocta_shell::shortcuts::state_json());
            true
        }
        ["shortcuts", "save"] => {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text);
            report(nocta_shell::shortcuts::save(&text))
        }
        // Nocta-Terminal: Tasten, Schrift, Tab-Leiste und Aliase der Shell (D-197)
        ["terminal"] => {
            println!("{}", nocta_shell::terminal::state_json());
            true
        }
        ["terminal", "set", key, value] => report(nocta_shell::terminal::set(key, value)),
        ["terminal", "key", id, value] => report(nocta_shell::terminal::set_key(id, value)),
        ["terminal", "alias", "set"] => {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text);
            report(nocta_shell::terminal::set_alias(&text))
        }
        ["terminal", "alias", "remove", name] => report(nocta_shell::terminal::remove_alias(name)),
        // Beim ersten Start des Terminals: mitgelieferte Aliase einmalig eintragen
        ["terminal", "alias", "defaults"] => report(nocta_shell::terminal::add_defaults()),
        ["terminal", "alias", "file"] => match nocta_shell::terminal::alias_file() {
            Ok(p) => {
                println!("{}", json!({"ok": true, "path": p}));
                true
            }
            Err(e) => report(Err(e)),
        },
        // App per Desktop-ID starten (Tastenkürzel „App öffnen“), wie der Starter
        ["launch", id] => {
            let id = id.trim_end_matches(".desktop");
            match nocta_shell::desktop::load_all().into_iter().find(|a| a.id == id) {
                Some(app) => report(nocta_shell::desktop::launch(&app).map_err(|e| e.to_string())),
                None => report(Err(tf!("App nicht gefunden: {id}", "App not found: {id}"))),
            }
        }
        // Standard-Apps und Autostart (Einstellungen → Apps)
        ["apps", "defaults"] => {
            println!("{}", nocta_shell::apps::defaults_json());
            true
        }
        ["apps", "default", cat, app] => report(nocta_shell::apps::set_default(cat, app)),
        // Suchmaschine von Umbra (Einstellungen → Browser, D-154)
        ["browser", "search", rest @ ..] => {
            let r = nocta_shell::browser_search::command(rest);
            println!("{r}");
            r["ok"].as_bool() == Some(true)
        }
        // Kopierschutz für Netflix in Umbra (Einstellungen → Browser, D-199)
        ["browser", "widevine", rest @ ..] => {
            let r = nocta_shell::widevine::command(rest);
            println!("{r}");
            r["ok"].as_bool() == Some(true)
        }
        ["autostart"] => {
            println!("{}", nocta_shell::apps::autostart_json());
            true
        }
        ["clipboard", what @ ("watch" | "store")] => {
            let r = if *what == "watch" { nocta_shell::clipboard::watch() } else { nocta_shell::clipboard::store() };
            if let Err(e) = &r {
                eprintln!("nocta-ctl: {e}");
            }
            r.is_ok()
        }
        ["wallpaper", rest @ ..] => {
            let r = nocta_shell::wallpaper::command(rest);
            println!("{}", r.as_ref().cloned().unwrap_or_else(|e| json!({"ok": false, "error": e})));
            r.is_ok()
        }
        ["autostart", "on", id] => report(nocta_shell::apps::autostart_set(id, true)),
        ["autostart", "off", id] => report(nocta_shell::apps::autostart_set(id, false)),
        ["autostart", "add", app] => report(nocta_shell::apps::autostart_add(app)),
        ["autostart", "remove", id] => report(nocta_shell::apps::autostart_remove(id)),
        ["autostart", "run"] => {
            println!("{}", json!({"ok": true, "started": nocta_shell::apps::autostart_run()}));
            true
        }
        ["set", "mute", "toggle"] => control::toggle_mute(),
        ["set", "brightness", v] => v.parse().map(control::set_brightness).unwrap_or(false),
        ["set", "scale", v] => v
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .and_then(|s| nocta_shell::ipc_timeout(&json!({"cmd": "set_scale", "scale": s}), 5000))
            .is_some_and(|r| r["ok"].as_bool() == Some(true)),
        ["set", "update_check", on @ ("on" | "off")] => {
            let mut c = nocta_shell::updates::load();
            c.check = *on == "on";
            nocta_shell::updates::save(&c).is_ok()
        }
        ["set", key @ ("shake_to_find" | "ctrl_ripple"), on @ ("on" | "off")] => {
            let field = if *key == "shake_to_find" { "shake" } else { "ripple" };
            nocta_shell::ipc_timeout(&json!({"cmd": "pointer_fx", field: *on == "on"}), 3000)
                .is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        ["set", "auto_rotate", on @ ("on" | "off")] => nocta_shell::ipc_timeout(&json!({"cmd": "tablet", "rotate": *on == "on"}), 3000)
            .is_some_and(|r| r["ok"].as_bool() == Some(true)),
        // Kreis unter jedem Finger auf dem Touchscreen
        ["set", "touch_dots", on @ ("on" | "off")] => {
            nocta_shell::ipc_timeout(&json!({"cmd": "tablet", "dots": *on == "on"}), 3000).is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        ["set", "osk", mode @ ("auto" | "always" | "off")] => {
            nocta_shell::ipc_timeout(&json!({"cmd": "tablet", "osk": mode}), 3000).is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        // Scrollrichtung am Touchpad: on = Inhalt folgt den Fingern
        ["set", "touchpad_natural_scroll", on @ ("on" | "off")] => {
            nocta_shell::ipc_timeout(&json!({"cmd": "touchpad", "natural_scroll": *on == "on"}), 3000)
                .is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        // Drei Finger zur Seite/hoch, Zoomen mit zwei (Compositor, gestures.rs)
        ["set", "touchpad_gestures", on @ ("on" | "off")] => {
            nocta_shell::ipc_timeout(&json!({"cmd": "touchpad", "gestures": *on == "on"}), 3000)
                .is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        // Tippen aufs Touchpad als Mausklick
        ["set", "touchpad_tap", on @ ("on" | "off")] => {
            nocta_shell::ipc_timeout(&json!({"cmd": "touchpad", "tap": *on == "on"}), 3000).is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        // Scrolltempo in allen Programmen: 1 = 100 %
        ["set", "scroll_speed", v] => v.replace(',', ".").parse::<f64>().is_ok_and(|v| {
            nocta_shell::ipc_timeout(&json!({"cmd": "touchpad", "speed": v}), 3000).is_some_and(|r| r["ok"].as_bool() == Some(true))
        }),
        // Ab dem wievielten Hin und Her „Zum Finden schütteln“ auslöst (2–6)
        ["set", "shake_wiggles", n] => n.parse::<u64>().is_ok_and(|n| {
            nocta_shell::ipc_timeout(&json!({"cmd": "pointer_fx", "shake_wiggles": n}), 3000)
                .is_some_and(|r| r["ok"].as_bool() == Some(true))
        }),
        // Zeigerfarbe: nocta | white | black | contrast | #rrggbb
        ["set", "cursor_color", v] => {
            nocta_shell::ipc_timeout(&json!({"cmd": "pointer_fx", "color": v}), 3000).is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        // Zeigerpakete: einlesen, löschen, auflisten (JSON). Eigener Prozess, damit ein kaputtes Paket
        // nichts mitreißt; danach liest der Compositor die Bilder neu.
        ["cursor-import" | "cursor-remove", _] | ["cursor-list"] => {
            match std::process::Command::new("nocta-compositor").args(&a).output() {
                Ok(o) => {
                    if o.status.success() && a.len() == 2 {
                        let mut req = json!({"cmd": "pointer_fx", "reload": true});
                        if a[0] == "cursor-remove" {
                            req["forget"] = json!(a[1]);
                        }
                        nocta_shell::ipc_timeout(&req, 3000);
                    }
                    print!("{}", String::from_utf8_lossy(&o.stdout));
                    o.status.success()
                }
                Err(e) => report(Err(e.to_string())),
            }
        }
        // Zeiger einer Rolle einzeln wählen; QUELLE aus cursor-list, "" = zurücksetzen
        ["cursor-role", role, source] => {
            let r = nocta_shell::ipc_timeout(&json!({"cmd": "pointer_fx", "role": role, "source": source}), 3000)
                .unwrap_or_else(|| json!({"ok": false, "error": tr("Nur in einer Nocta-Sitzung verfügbar")}));
            println!("{r}");
            r["ok"].as_bool() == Some(true)
        }
        ["set", "cursor_theme", name] => {
            nocta_shell::ipc_timeout(&json!({"cmd": "pointer_fx", "theme": name}), 3000).is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        // Einstellungen → Animationen (~/.config/nocta/motion, gilt für Compositor, Shell, Apps)
        ["set", "motion_speed", v] => v.replace(',', ".").parse::<f32>().is_ok_and(|f| {
            let mut m = nocta_design::motion::prefs();
            m.speed = f.clamp(0.5, 3.0);
            nocta_design::motion::save_prefs(&m).is_ok()
        }),
        // Farbschema für andere Apps (Portal org.freedesktop.appearance): dark | light | default
        ["set", "color_scheme", v @ ("dark" | "light" | "default")] => {
            let val = match *v {
                "dark" => "prefer-dark",
                "light" => "prefer-light",
                _ => "default",
            };
            std::process::Command::new("gsettings")
                .args(["set", "org.gnome.desktop.interface", "color-scheme", val])
                .status()
                .is_ok_and(|s| s.success())
        }
        // Körnung des Glases in Prozent (Einstellungen → Aussehen)
        ["set", "grain", v] => v
            .parse::<f32>()
            .is_ok_and(|p| nocta_design::look::save(&Look { grain: (p / 100.0).clamp(0.0, 1.0), ..nocta_design::look::look() }).is_ok()),
        // Glas im Browser (Einstellungen → Browser, D-145)
        ["set", "browser_glass", v] => v.parse::<f32>().is_ok_and(|p| {
            nocta_design::look::save(&Look { browser_glass: (p / 100.0).clamp(0.0, 1.0), ..nocta_design::look::look() }).is_ok()
        }),
        ["set", "browser_grain", on @ ("on" | "off")] => {
            nocta_design::look::save(&Look { browser_grain: *on == "on", ..nocta_design::look::look() }).is_ok()
        }
        ["set", "browser_tabs", v @ ("floating" | "attached")] => {
            nocta_design::look::save(&Look { browser_floating: *v == "floating", ..nocta_design::look::look() }).is_ok()
        }
        ["set", "browser_tint", v] => {
            Tint::from_id(v).is_some_and(|t| nocta_design::look::save(&Look { browser_tint: t, ..nocta_design::look::look() }).is_ok())
        }
        ["set", "motion_all", on @ ("on" | "off")] => {
            let mut m = nocta_design::motion::prefs();
            m.all_off = *on == "off";
            nocta_design::motion::save_prefs(&m).is_ok()
        }
        ["set", "motion_area", key, on @ ("on" | "off")] if nocta_design::motion::AREAS.iter().any(|(k, _)| k == key) => {
            let mut m = nocta_design::motion::prefs();
            m.off.retain(|a| a != key);
            if *on == "off" {
                m.off.push(key.to_string());
            }
            nocta_design::motion::save_prefs(&m).is_ok()
        }
        ["set", "wifi", on @ ("on" | "off")] => control::set_wifi(*on == "on"),
        ["set", "bluetooth", on @ ("on" | "off")] => match nocta_shell::bluetooth::set_power(*on == "on") {
            Ok(()) => true,
            Err(e) => {
                eprintln!("nocta-ctl: {e}");
                false
            }
        },
        ["set", "dnd", on @ ("on" | "off")] => {
            notify::set_dnd(*on == "on");
            true
        }
        _ => {
            eprintln!(
                "Aufruf: nocta-ctl state | set (volume N|mute toggle|brightness N|wifi on|off|bluetooth on|off|dnd on|off|scale 0.5-3|update_check on|off|shake_to_find on|off|shake_wiggles 2-6|ctrl_ripple on|off|touchpad_natural_scroll on|off|touchpad_gestures on|off|touchpad_tap on|off|scroll_speed 0.25-3|cursor_theme NAME|cursor_color nocta|white|black|contrast|#rrggbb|color_scheme dark|light|default|grain 0-100|browser_glass 0-100|browser_grain on|off|browser_tint none|lagoon|coral|sun|browser_tabs floating|attached|motion_speed 0.5-3|motion_all on|off|motion_area BEREICH on|off)"
            );
            std::process::exit(2);
        }
    };
    std::process::exit(if ok { 0 } else { 1 });
}

/// Alles für die Einstellungsseite „Dock“: Einstellungen, Bildschirme, wählbare Apps und Widgets
fn dock_json() -> serde_json::Value {
    use nocta_shell::{desktop, dock, dock_widgets};
    let apps = desktop::load_all();
    let outs = nocta_shell::ipc_timeout(&json!({"cmd": "outputs"}), 2000).and_then(|v| v["outputs"].as_array().cloned());
    let screens: Vec<_> = outs
        .unwrap_or_default()
        .iter()
        .map(|o| {
            let s = |k: &str| o[k].as_str().unwrap_or("").trim().to_string();
            json!({"name": s("name"), "label": format!("{} {}", s("make"), s("model")).trim(), "primary": o["primary"], "number": o["number"]})
        })
        .collect();
    let mut v = dock::Settings::load().json();
    v["ok"] = json!(true);
    v["items"] = json!(dock::items(&apps));
    v["outputs"] = json!(screens);
    v["widgets"] =
        json!(dock_widgets::Kind::ALL.iter().map(|k| json!({"id": format!("widget:{}", k.id()), "name": k.name()})).collect::<Vec<_>>());
    v["spacers"] = json!(dock::SPACERS.iter().map(|(id, name)| json!({"id": id, "name": tr(name)})).collect::<Vec<_>>());
    v["sizes"] = json!([dock::MIN_SIZE, dock::MAX_SIZE]);
    let mut list: Vec<_> = apps.iter().filter(|a| !a.no_display).collect();
    list.sort_by_key(|a| a.name.to_lowercase());
    v["apps"] = json!(list.iter().map(|a| json!({"id": a.id, "name": a.name, "icon": a.icon})).collect::<Vec<_>>());
    v
}

/// Zeitpunkt des letzten Lautstärkeschritts (für die Raste bei 100 %)
fn last_step_file() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into())).join("nocta-volume-step")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Medientaste ausführen (vom Compositor gestartet) und die Einblendung zeigen lassen.
fn media(key: &str) -> bool {
    const SINK: &str = "@DEFAULT_AUDIO_SINK@";
    const SOURCE: &str = "@DEFAULT_AUDIO_SOURCE@";
    let osd = |kind: &str, level: Option<f32>, muted: bool| {
        nocta_shell::ipc(&json!({"cmd": "osd", "kind": kind, "level": level, "muted": muted, "max": audio::MAX_VOLUME}));
    };
    match key {
        "volume-up" | "volume-down" => {
            let Some(v) = audio::volume(SINK) else { return false };
            let up = key == "volume-up";
            let last = std::fs::read_to_string(last_step_file()).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
            let now = now_ms();
            let _ = std::fs::write(last_step_file(), now.to_string());
            let next = if up && audio::hold_at_full(v.level, last, now, 450) { v.level } else { audio::step_level(v.level, up) };
            let ok = audio::set_volume(SINK, next) && (!up || audio::set_mute(SINK, Some(false)));
            osd("volume", Some(next), !up && v.muted);
            // Gehaltene Taste: nicht für jeden Schritt ein Klang
            if ok && now.saturating_sub(last) > 90 && (up || !v.muted) {
                nocta_shell::sounds::play("volume");
            }
            ok
        }
        "mute" => {
            let ok = audio::set_mute(SINK, None);
            let v = audio::volume(SINK);
            osd("volume", v.as_ref().map(|v| v.level), v.is_some_and(|v| v.muted));
            ok
        }
        "mic-mute" => {
            let ok = audio::set_mute(SOURCE, None);
            let v = audio::volume(SOURCE);
            osd("mic", v.as_ref().map(|v| v.level), v.is_some_and(|v| v.muted));
            ok
        }
        "brightness-up" | "brightness-down" => {
            let Some(b) = control::read_backlight(std::path::Path::new("/")) else { return false };
            let next = if key == "brightness-up" { (b + 0.05).min(1.0) } else { (b - 0.05).max(0.02) };
            let ok = control::set_brightness(next);
            osd("brightness", Some(if ok { next } else { b }), false);
            ok
        }
        "play-pause" | "next" | "previous" => {
            let Some(c) = nocta_shell::mpris::connect() else { return false };
            let Some((name, _)) = nocta_shell::mpris::current(&c) else { return false };
            match key {
                "play-pause" => nocta_shell::mpris::play_pause(&c, &name),
                "next" => nocta_shell::mpris::skip(&c, &name, "Next"),
                _ => nocta_shell::mpris::skip(&c, &name, "Previous"),
            }
        }
        _ => false,
    }
}

/// Systemklänge (D-062); Antworten als JSON auf stdout
fn sound(args: &[&str]) -> bool {
    use nocta_shell::sounds;
    use std::os::unix::process::CommandExt;
    let answer = |r: Result<serde_json::Value, String>| {
        let ok = r.is_ok();
        println!("{}", r.unwrap_or_else(|e| json!({"ok": false, "error": e})));
        ok
    };
    // Dieser Prozess wird zum Abspieler: kein zweiter Prozess, der warten müsste
    let become_player = |mut p: sounds::Player| {
        eprintln!("nocta-ctl: Klang nicht abspielbar: {}", p.cmd.exec());
        false
    };
    match args {
        [] => answer(Ok(sounds::state_json())),
        ["play", id] => match sounds::player_for(id) {
            Some(p) => become_player(p),
            None => sounds::event(id).is_some(),
        },
        ["preview", id] => sounds::preview(id).is_some_and(become_player),
        ["try", file] => match sounds::preview_file(std::path::Path::new(file)) {
            Ok(p) => become_player(p),
            Err(e) => answer(Err(e)),
        },
        ["set", rest @ ..] => answer(sounds::change(rest).map(|_| sounds::state_json())),
        ["import", file] => answer(
            sounds::import(std::path::Path::new(file))
                .map(|(name, cut)| json!({"ok": true, "source": format!("own:{name}"), "name": name, "cut": cut})),
        ),
        ["remove", name] => answer(sounds::remove(name).map(|_| sounds::state_json())),
        _ => answer(Err(
            tr("Aufruf: nocta-ctl sound [play AKTION | preview AKTION | try DATEI | set … | import DATEI | remove NAME]").into()
        )),
    }
}

/// WLAN-Befehle; Antworten als JSON auf stdout
fn wifi(args: &[&str]) -> bool {
    use nocta_shell::network;
    let joined = |o: network::Outcome| {
        println!("{}", json!({"ok": o.ok, "message": o.message, "password": o.password}));
        o.ok
    };
    match args {
        [] | ["now"] | ["rescan"] => {
            let v = network::state_json(match args {
                ["now"] => network::Scan::No,
                ["rescan"] => network::Scan::Yes,
                _ => network::Scan::Auto,
            });
            println!("{v}");
            v["error"].is_null()
        }
        ["connect", ssid] => {
            // Passwort aus der Standardeingabe (leer = offenes oder gespeichertes Netz)
            let mut pw = String::new();
            let _ = std::io::stdin().read_line(&mut pw);
            let pw = pw.trim_end_matches(['\r', '\n']);
            joined(network::connect(ssid, (!pw.is_empty()).then_some(pw)))
        }
        // Von Hand: verstecktes Netz oder Anmeldung mit Benutzername. Angaben samt Passwort als eine
        // JSON-Zeile auf der Standardeingabe (network::Join)
        ["join"] => {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            let v = serde_json::from_str(&line).unwrap_or_default();
            match network::Join::from_json(&v) {
                Ok(j) => joined(network::join(&j)),
                Err(message) => joined(network::Outcome { ok: false, message, password: false }),
            }
        }
        // Verlangt das Netz eine Anmeldung im Browser? Frisch geprüft
        ["portal"] => {
            println!("{}", json!({"ok": true, "portal": network::portal(true)}));
            true
        }
        ["portal", "open"] => {
            let ok = network::open_portal();
            println!("{}", json!({"ok": ok}));
            ok
        }
        ["disconnect"] => {
            let ok = network::disconnect();
            println!("{}", json!({"ok": ok}));
            ok
        }
        // Angaben zu einem Netz, Passwort mit QR-Code, NAT-Typ, automatisch verbinden (D-183)
        ["info", ssid] => {
            println!("{}", nocta_shell::wifi::info(ssid));
            true
        }
        ["secret", ssid] => {
            let v = nocta_shell::wifi::secret(ssid);
            println!("{v}");
            v["ok"] == true
        }
        ["nat"] => {
            println!("{}", nocta_shell::wifi::nat());
            true
        }
        ["auto", ssid, on @ ("on" | "off")] => {
            let ok = nocta_shell::wifi::set_autoconnect(ssid, *on == "on");
            println!("{}", json!({"ok": ok, "message": if ok { "" } else { tr("Keine Berechtigung, das Netzwerk zu ändern.") }}));
            ok
        }
        ["prefer", which] => match nocta_shell::wifi::Prefer::parse(which) {
            Some(p) => report(nocta_shell::wifi::set_prefer(p)),
            None => false,
        },
        // Kabel oder WLAN, wenn beides verbunden ist (D-212)
        ["link", which] => match nocta_shell::wifi::Link::parse(which) {
            Some(l) => report(nocta_shell::wifi::set_link(l)),
            None => false,
        },
        ["forget", ssid] => report(network::forget(ssid)),
        // Fehlende IPv4-Adresse sofort neu anfragen (D-252)
        ["renew"] => report(nocta_shell::wifi::renew()),
        _ => false,
    }
}

/// Bluetooth-Befehle; Antworten als JSON auf stdout. `pair` schreibt mehrere Zeilen: zuerst Codes
/// zum Vergleichen oder Eintippen, zuletzt das Ergebnis; „yes“ oder „no“ kommt über stdin.
fn bluetooth(args: &[&str]) -> bool {
    use nocta_shell::bluetooth as bt;
    let answer = |r: Result<String, String>| {
        let ok = r.is_ok();
        println!("{}", json!({"ok": ok, "message": r.unwrap_or_else(|e| e)}));
        ok
    };
    match args {
        [] => {
            println!("{}", bt::state_json());
            true
        }
        ["scan"] => {
            let r = bt::scan(std::time::Duration::from_secs(12));
            let mut v = bt::state_json();
            v["error"] = json!(r.as_ref().err());
            println!("{v}");
            r.is_ok()
        }
        ["on"] => answer(bt::set_power(true).map(|_| tr("Bluetooth ist an").into())),
        ["off"] => answer(bt::set_power(false).map(|_| tr("Bluetooth ist aus").into())),
        ["pair", address] => answer(bt::pair(address)),
        ["connect", address] => answer(bt::connect(address)),
        ["disconnect", address] => answer(bt::disconnect(address)),
        ["forget", address] => answer(bt::forget(address)),
        _ => false,
    }
}

/// Gibt `{"ok":true}` oder `{"ok":false,"error":…}` aus.
fn report(r: Result<(), String>) -> bool {
    match r {
        Ok(()) => {
            println!("{}", json!({"ok": true}));
            true
        }
        Err(e) => {
            println!("{}", json!({"ok": false, "error": e}));
            false
        }
    }
}

/// Liest `n` Zeilen von stdin (fehlende als leer), ohne Zeilenende.
fn stdin_lines(n: usize) -> Vec<String> {
    let mut out: Vec<String> = std::io::stdin().lines().take(n).map(|l| l.unwrap_or_default()).collect();
    out.resize(n, String::new());
    out
}

fn welcome_done() -> Result<(), String> {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("nocta");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("welcome-done"), "").map_err(|e| e.to_string())
}
