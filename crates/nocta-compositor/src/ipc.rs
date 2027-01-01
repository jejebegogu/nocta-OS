//! IPC: JSON-Zeilen über einen Unix-Socket (eine Anfrage, eine Antwort pro Verbindung).
//!
//! Befehle: `{"cmd":"version"}`, `{"cmd":"windows"}`, `{"cmd":"outputs"}`, `{"cmd":"backend"}`,
//! `{"cmd":"screenshot","path":"/tmp/x.png"}`, `{"cmd":"restore"}` (zuletzt minimiertes Fenster),
//! `{"cmd":"pointer_fx"}` (Zeiger finden lesen; mit `"shake"`/`"ripple"`: setzen),
//! Bildschirme (outputs.rs): `{"cmd":"outputs"}` mit Modi, Drehung, Hauptbildschirm, Nummer;
//! `{"cmd":"apply_outputs","outputs":[{"name","mode":{"width","height","refresh"},"x","y",
//! "transform","primary"}],"trial":true}` (Probe, setzt sich nach 15 s ohne Bestätigung zurück),
//! `{"cmd":"set_scale","scale":1.25,"output":"DP-1"}` (Zoom, ohne `output` für alle Bildschirme),
//! `{"cmd":"confirm_outputs"}`, `{"cmd":"revert_outputs"}`,
//! `{"cmd":"identify_outputs","on":true,"app_id":"nocta-settings"}`.
//! `{"cmd":"projection"}` (Super+P, projection.rs: lesen; mit `"mode"`: internal, mirror, extend,
//! external setzen),
//! `{"cmd":"hang"}` (Nachfrage zu einem hängenden Programm, hang.rs: lesen; mit `"answer"`: wait,
//! restart, close beantworten),
//! `{"cmd":"freeze","area":true,"pid":123}` (Standbild fürs Bildschirmfoto, freeze.rs),
//! `{"cmd":"touchpad"}` (Scrollrichtung und -tempo lesen; mit `"natural_scroll"`, `"speed"`,
//! `"gestures"`, `"tap"`: setzen),
//! `{"cmd":"leds"}` (Lämpchen der Tastatur lesen),
//! `{"cmd":"wallpaper"}` (Hintergrundbild neu lesen),
//! `{"cmd":"freeze_windows"}` (Fenster darauf, oberstes zuerst), `{"cmd":"unfreeze"}` (verwerfen),
//! `{"cmd":"activate_window","id":3}`, `{"cmd":"close_window","id":3}` (Kennung aus `windows`),
//! `{"cmd":"dock_preview","output":"DP-1","size":[b,h],"thumbs":[{"id":3,"rect":[x,y,b,h]}]}`
//! (Miniaturen über der Vorschaufläche des Docks, dock_preview.rs),
//! `{"cmd":"stats"}` (Zähler, z. B. Glas-Aufnahmen), `{"cmd":"quit"}`.
//! Genutzt von Tests und später von der Shell/den Einstellungen.

use crate::decorations::WindowData;
use crate::state::Nocta;
use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode, PostAction};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

pub fn init(event_loop: &mut EventLoop<Nocta>, path: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    listener.set_nonblocking(true)?;
    event_loop
        .handle()
        .insert_source(Generic::new(listener, Interest::READ, Mode::Level), |_, listener, state| {
            while let Ok((stream, _)) = listener.accept() {
                if let Err(e) = serve(stream, state) {
                    tracing::warn!("IPC-Fehler: {e}");
                }
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(())
}

fn serve(stream: UnixStream, state: &mut Nocta) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    let reply = match serde_json::from_str::<Value>(&line) {
        Ok(req) => handle(&req, state),
        Err(e) => json!({"ok": false, "error": format!("ungültiges JSON: {e}")}),
    };
    let mut s = &stream;
    writeln!(s, "{reply}")?;
    Ok(())
}

pub fn handle(req: &Value, state: &mut Nocta) -> Value {
    let _w = crate::watchdog::enter(crate::watchdog::Stage::Ipc);
    match req.get("cmd").and_then(Value::as_str) {
        Some("keymap") => match crate::keymap::current() {
            Some(l) => json!({"ok": true, "layout": l.layout, "variant": l.variant, "model": l.model, "options": l.options}),
            None => json!({"ok": true, "layout": null}),
        },
        Some("leds") => {
            let l = state.leds.current;
            let on = |v: Option<bool>| v.unwrap_or(false);
            json!({"ok": true, "caps": on(l.caps), "num": on(l.num), "scroll": on(l.scroll)})
        }
        Some("pointer_fx") => {
            // Ohne Felder: lesen; mit "shake"/"ripple" (bool): setzen und speichern
            let mut c = state.pointer_fx.config.clone();
            let shake = req.get("shake").and_then(Value::as_bool);
            let ripple = req.get("ripple").and_then(Value::as_bool);
            let wiggles = req
                .get("shake_wiggles")
                .and_then(Value::as_u64)
                .map(|n| (n.min(255) as u8).clamp(*crate::pointer_fx::WIGGLES.start(), *crate::pointer_fx::WIGGLES.end()));
            // "theme": Ordnername eines XCursor-Themes, "" oder "nocta-zeiger" = Nocta
            let theme = req.get("theme").and_then(Value::as_str);
            // "role" + "source": Zeiger einer Rolle einzeln wählen (cursor_source), "" = zurück;
            // "role": "all" mit "" setzt alle zurück
            let role = req.get("role").and_then(Value::as_str);
            let source = req.get("source").and_then(Value::as_str).unwrap_or_default();
            // "reload": Zeigerbilder neu lesen; "forget": alles aus diesem Theme abwählen (gelöscht)
            let forget = req.get("forget").and_then(Value::as_str);
            if req.get("reload").is_some() {
                state.pointer_fx.files_changed();
                state.needs_redraw = true;
            }
            // "color": nocta | white | black | contrast | #rrggbb
            let color = req.get("color").and_then(Value::as_str).map(crate::cursor::Style::parse);
            let mut err = None;
            if let Some(t) = theme.filter(|t| !t.is_empty() && *t != "nocta-zeiger") {
                if !crate::cursor::installed_themes().iter().any(|i| i == t) {
                    err = Some(tf!("Zeiger-Theme „{t}“ ist nicht installiert", "Pointer theme “{t}” is not installed"));
                }
            }
            match role {
                Some("all") if source.is_empty() => c.roles.clear(),
                Some(r) if crate::cursor::Shape::from_name(r).is_none() => {
                    err = Some(tf!("Die Zeigerrolle „{r}“ gibt es nicht", "There is no pointer role “{r}”"));
                }
                Some(r) if source.is_empty() => drop(c.roles.remove(r)),
                Some(r) if crate::cursor_source::load(source).is_some() => drop(c.roles.insert(r.into(), source.into())),
                Some(_) => err = Some(tf!("Der Zeiger „{source}“ ist nicht lesbar", "The pointer “{source}” cannot be read")),
                None => {}
            }
            if let Some(f) = forget {
                c.roles.retain(|_, s| s.split('/').next() != Some(f));
                c.theme = c.theme.filter(|t| t != f);
            }
            if err.is_none()
                && (shake.is_some()
                    || ripple.is_some()
                    || theme.is_some()
                    || wiggles.is_some()
                    || color.is_some()
                    || role.is_some()
                    || forget.is_some())
            {
                c.shake = shake.unwrap_or(c.shake);
                c.ripple = ripple.unwrap_or(c.ripple);
                c.shake_wiggles = wiggles.unwrap_or(c.shake_wiggles);
                c.color = color.unwrap_or(c.color);
                if let Some(t) = theme {
                    c.theme = Some(t.to_string()).filter(|t| !t.is_empty() && t != "nocta-zeiger");
                }
                err = state.pointer_fx.set_config(c.clone()).err();
                state.needs_redraw = true;
            }
            match err {
                None => json!({"ok": true, "shake": c.shake, "shake_wiggles": c.shake_wiggles, "color": c.color.name(), "ripple": c.ripple,
                    "theme": c.theme.clone().unwrap_or_else(|| "nocta-zeiger".into()), "themes": crate::cursor::installed_themes(),
                    "roles": c.roles,
                    "ripples": state.pointer_fx.ripple_count(), "drops": state.pointer_fx.drops(), "cursor_scale": state.pointer_fx.cursor_scale()}),
                Some(e) => json!({"ok": false, "error": e, "shake": c.shake, "ripple": c.ripple}),
            }
        }
        // Hintergrundbild-Einstellung neu lesen (background.rs); Antwort: Stand je Bildschirm
        Some("wallpaper") => {
            let names: Vec<String> = state.space.outputs().map(|o| o.name()).collect();
            let mut b = state.wallpaper.borrow_mut();
            b.reload(&names);
            let list: Vec<Value> =
                b.status().into_iter().map(|(name, choice, ready)| json!({"name": name, "choice": choice, "ready": ready})).collect();
            drop(b);
            state.needs_redraw = true;
            json!({"ok": true, "outputs": list})
        }
        Some("stats") => {
            let graphics = match &mut state.backend {
                crate::state::Backend::Drm(b) => Some(crate::drm::graphics(b)),
                _ => None,
            };
            json!({
                "ok": true,
                "glass_captures": crate::render::GLASS_CAPTURES.load(std::sync::atomic::Ordering::Relaxed),
                "snapshot_reads": crate::render::SNAPSHOT_READS.load(std::sync::atomic::Ordering::Relaxed),
                "frames": state.screencopy.total_renders(),
                "stalls": crate::watchdog::stats(),
                "fullscreen_on": fullscreen_on(state),
                "driver": graphics.as_ref().map(|g| g.0.clone()),
                "renderer": graphics.as_ref().map(|g| g.1.clone()),
            })
        }
        // Bildschirm an-/abstecken simulieren (headless, Tests von hotplug.rs)
        Some("hotplug") => {
            let name = req.get("name").and_then(Value::as_str).unwrap_or("");
            let r = match req.get("action").and_then(Value::as_str) {
                Some("add") => {
                    let w = req.get("width").and_then(Value::as_i64).unwrap_or(1280) as i32;
                    let h = req.get("height").and_then(Value::as_i64).unwrap_or(800) as i32;
                    crate::headless::plug(state, name, (w, h), req.get("dead").and_then(Value::as_bool).unwrap_or(false))
                }
                Some("remove") => crate::headless::unplug(state, name),
                _ => Err("action: add oder remove".into()),
            };
            match r {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        // Leerlauf (idle.rs): lesen; mit "screen_off"/"lock" (Sekunden, 0 = nie) setzen und speichern
        Some("idle") => {
            let mut c = state.idle.config;
            let mut changed = false;
            for (key, slot) in [
                ("screen_off", &mut c.screen_off),
                ("lock", &mut c.lock),
                ("suspend", &mut c.suspend),
                ("battery_screen_off", &mut c.battery_screen_off),
                ("battery_suspend", &mut c.battery_suspend),
            ] {
                if let Some(v) = req.get(key) {
                    match v.as_u64() {
                        Some(n) => {
                            *slot = n;
                            changed = true;
                        }
                        None => return json!({"ok": false, "error": format!("{key}: Sekunden als Zahl erwartet")}),
                    }
                }
            }
            if changed {
                state.idle.config = c;
                if req.get("save").and_then(Value::as_bool).unwrap_or(true) {
                    if let Err(e) = crate::idle::save(c) {
                        return json!({"ok": false, "error": tf!("Speichern: {e}", "Saving: {e}")});
                    }
                }
            }
            json!({
                "ok": true,
                "screen_off": c.screen_off, "lock": c.lock, "suspend": c.suspend,
                "battery_screen_off": c.battery_screen_off, "battery_suspend": c.battery_suspend,
                "on_battery": state.sleep.on_battery(),
                "idle_seconds": state.idle.last_activity.elapsed().as_secs_f64(),
                "inhibited": state.idle.inhibited(),
                "screen_is_off": state.idle.screen_off,
            })
        }
        Some("version") => {
            json!({"ok": true, "version": env!("CARGO_PKG_VERSION"), "xdisplay": state.xdisplay, "xwm": state.xwm.is_some()})
        }
        Some("windows") => {
            let focused = state.seat.get_keyboard().and_then(|k| k.current_focus());
            let shown = state
                .space
                .elements()
                .filter(|w| WindowData::get(w).placed.get())
                .filter_map(|w| Some((w, state.space.element_location(w)?, false)));
            let hidden = state.minimized.iter().map(|(w, l)| (w, *l, true));
            let list: Vec<Value> = shown
                .chain(hidden)
                .filter_map(|(w, loc, minimized)| {
                    if let Some(x) = w.x11_surface() {
                        if x.is_override_redirect() {
                            return None;
                        }
                        let size = x.geometry().size;
                        return Some(json!({
                            "id": WindowData::get(w).id,
                            "title": x.title(), "app_id": x.class(), "x11": true,
                            "x": loc.x, "y": loc.y, "width": size.w, "height": size.h,
                            "focused": x.wl_surface().is_some() && x.wl_surface() == focused,
                            "pinned": WindowData::get(w).pinned.get(),
                            "maximized": x.is_maximized(),
                            "fullscreen": x.is_fullscreen(),
                            "minimized": minimized,
                        }));
                    }
                    let t = w.toplevel()?;
                    let size = w.geometry().size;
                    let (title, app_id) = (crate::decorations::window_title(w), Nocta::app_id_of(w));
                    let maximized = t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized));
                    Some(json!({
                        "id": WindowData::get(w).id,
                        "title": title, "app_id": app_id,
                        "x": loc.x, "y": loc.y, "width": size.w, "height": size.h,
                        "focused": focused.as_ref() == Some(t.wl_surface()),
                        "pinned": WindowData::get(w).pinned.get(),
                        "maximized": maximized,
                        "frame": crate::decorations::has_frame(w),
                        "minimized": minimized,
                    }))
                })
                .collect();
            // Hauptbildschirm gleich mit: Das Dock fragt ohnehin regelmäßig nach den Fenstern
            json!({"ok": true, "windows": list, "primary": state.primary_output().map(|o| o.name()), "fullscreen_on": fullscreen_on(state)})
        }
        Some("osd") => {
            let kind = req["kind"].as_str().unwrap_or("volume");
            let level = req["level"].as_f64().map(|l| l as f32);
            state.show_osd(kind, level, req["muted"].as_bool().unwrap_or(false), req["max"].as_f64().unwrap_or(1.0) as f32);
            json!({"ok": true})
        }
        // Stufen des schwebenden Videos (nocta-umbra-video); die Wahl geht als Datagramm an `reply`
        Some("zoom") => {
            state.show_zoom(
                req["app"].as_str().unwrap_or_default(),
                req["percent"].as_f64().unwrap_or(100.0).round().clamp(1.0, 9999.0) as u32,
            );
            json!({"ok": true})
        }
        Some("video_quality") => {
            let text = |v: &Value, k: &str| v[k].as_str().map(|s| s.chars().take(24).collect::<String>()).unwrap_or_default();
            let levels = req["levels"].as_array().into_iter().flatten().take(16);
            let levels = levels.map(|l| (text(l, "id"), text(l, "label"))).filter(|(id, _)| !id.is_empty());
            let levels = levels.map(|(id, label)| match (id.as_str(), label.is_empty()) {
                ("auto", _) => (id, tr("Automatisch").to_string()),
                (_, true) => (id.clone(), id),
                _ => (id, label),
            });
            state.set_video_quality(levels.collect(), text(req, "current"), req["reply"].as_str().unwrap_or_default().into());
            json!({"ok": true})
        }
        Some("switcher") => match state.switch_state() {
            Some((list, sel)) => json!({
                "ok": true, "active": true, "selected": sel,
                "windows": list.into_iter().map(|(w, m)| {
                    let titles: Vec<&String> = w.iter().map(|(t, _)| t).collect();
                    json!({"title": w[0].0, "app_id": w[0].1, "minimized": m, "group": if w.len() > 1 { json!(titles) } else { Value::Null }})
                }).collect::<Vec<_>>(),
            }),
            None => json!({"ok": true, "active": false}),
        },
        // Dia-Karussell (carousel.rs): lesen; "action": "open" oder "close"
        Some("carousel") => {
            match req.get("action").and_then(Value::as_str) {
                Some("open") => {
                    if let Some(o) = state.builtin_output() {
                        if state.carousel_begin(&o) {
                            state.carousel_open();
                        }
                    }
                }
                Some("close") => state.carousel_cancel(),
                _ => {}
            }
            state.carousel_state()
        }
        Some("layers") => {
            let mut list = Vec::new();
            for o in state.space.outputs() {
                let map = smithay::desktop::layer_map_for_output(o);
                for l in map.layers() {
                    let Some(g) = map.layer_geometry(l) else { continue };
                    list.push(json!({
                        "output": o.name(), "namespace": l.namespace(), "layer": format!("{:?}", l.layer()),
                        "x": g.loc.x, "y": g.loc.y, "width": g.size.w, "height": g.size.h,
                    }));
                }
            }
            json!({"ok": true, "layers": list})
        }
        Some("outputs") => {
            let numbers = crate::outputs::numbers(state);
            let list: Vec<Value> = state
                .space
                .outputs()
                .enumerate()
                .filter_map(|(i, o)| {
                    let g = state.space.output_geometry(o)?;
                    let usable = state.usable_area(o).unwrap_or(g);
                    let mode = o.current_mode();
                    let phys = o.physical_properties();
                    let modes: Vec<Value> = crate::outputs::modes(state, o)
                        .iter()
                        .map(|m| json!({"width": m.size.w, "height": m.size.h, "refresh": m.refresh, "preferred": o.preferred_mode() == Some(*m)}))
                        .collect();
                    Some(json!({"name": o.name(), "x": g.loc.x, "y": g.loc.y, "width": g.size.w, "height": g.size.h, "scale": o.current_scale().fractional_scale(), "scales": crate::display::STEPS,
                        "ui": crate::display::ui_of(state, &o.name()), "ui_steps": crate::display::UI_STEPS,
                        "usable": {"x": usable.loc.x, "y": usable.loc.y, "width": usable.size.w, "height": usable.size.h},
                        "mode": mode.map(|m| json!({"width": m.size.w, "height": m.size.h, "refresh": m.refresh})),
                        "modes": modes, "transform": crate::outputs::transform_name(o.current_transform()), "primary": i == 0,
                        "pointer": g.to_f64().contains(state.pointer_location),
                        "number": numbers.iter().find(|(x, _)| x == o).map(|(_, n)| *n),
                        "vrr": crate::outputs::vrr_enabled(state, o), "vrr_support": crate::outputs::vrr_support(state, o),
                        "make": phys.make, "model": phys.model, "size_mm": [phys.size.w, phys.size.h]}))
                })
                .collect();
            json!({"ok": true, "outputs": list, "trial": crate::outputs::trial_left(state), "trial_secs": crate::outputs::trial_secs(), "span": state.outputs_ui.span.id(),
                "identify": crate::outputs::identifying(state)})
        }
        Some("apply_outputs") => match parse_output_confs(&req) {
            Err(e) => json!({"ok": false, "error": e}),
            Ok(confs) => {
                let r = if req.get("trial").and_then(Value::as_bool).unwrap_or(true) {
                    crate::outputs::apply_trial(state, &confs).map(Some)
                } else {
                    crate::outputs::apply(state, &confs).and_then(|_| crate::outputs::confirm(state)).map(|_| None)
                };
                match r {
                    Ok(t) => json!({"ok": true, "trial": t}),
                    Err(e) => json!({"ok": false, "error": e}),
                }
            }
        },
        Some("confirm_outputs") => match crate::outputs::confirm(state) {
            Ok(()) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        Some("revert_outputs") => match crate::outputs::revert(state) {
            Ok(()) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        Some("projection") => {
            let r = match req.get("mode") {
                None => Ok(()),
                Some(m) => match m.as_str().and_then(crate::projection::Mode::parse) {
                    Some(m) => crate::projection::set(state, m),
                    None => Err("mode: internal, mirror, extend oder external".into()),
                },
            };
            match r {
                Ok(()) => state.projection_state(),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        // Nachfrage zu einem hängenden Programm; mit `"answer"`: beantworten
        Some("hang") => match req.get("answer").map(|a| a.as_str().and_then(crate::hang::Answer::parse)) {
            None => state.hang_state(),
            Some(Some(a)) if state.hang_answer(a) => json!({"ok": true}),
            Some(Some(_)) => json!({"ok": false, "error": tr("Gerade wartet keine solche Nachfrage")}),
            Some(None) => json!({"ok": false, "error": "answer: wait, restart, close"}),
        },
        Some("night_light") => {
            // Ohne Felder: lesen; mit "on"/"temperature"/"from"+"to" (oder "schedule": null): setzen
            let mut c = state.night.conf.clone();
            let mut change = false;
            if let Some(v) = req.get("on").and_then(Value::as_bool) {
                c.on = v;
                change = true;
            }
            if let Some(v) = req.get("temperature").and_then(Value::as_u64) {
                c.temperature = v as u32;
                change = true;
            }
            if req.get("schedule").is_some_and(Value::is_null) {
                c.schedule = None;
                change = true;
            }
            let hm = |k: &str| {
                req.get(k).and_then(Value::as_str).and_then(|v| {
                    let (h, m) = v.split_once(':')?;
                    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
                    (h < 24 && m < 60).then_some(h * 60 + m)
                })
            };
            if let (Some(f), Some(t)) = (hm("from"), hm("to")) {
                c.schedule = Some((f, t));
                change = true;
            }
            let res = if change { crate::night::set(state, c) } else { Ok(()) };
            let c = &state.night.conf;
            match res {
                Ok(()) => json!({"ok": true, "on": c.on, "temperature": c.temperature,
                    "from": c.schedule.map(|s| crate::night::fmt_hhmm(s.0)), "to": c.schedule.map(|s| crate::night::fmt_hhmm(s.1)),
                    "active": crate::night::active(state), "supported": crate::night::supported(state),
                    "min": crate::night::MIN_K, "max": crate::night::NEUTRAL}),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        Some("identify_outputs") => {
            let on = req.get("on").and_then(Value::as_bool).unwrap_or(true);
            let app = req.get("app_id").and_then(Value::as_str).map(str::to_string);
            crate::outputs::set_identify(state, on, app);
            json!({"ok": true, "identify": on})
        }
        Some("set_scale") => match req.get("scale").and_then(Value::as_f64) {
            None => json!({"ok": false, "error": "scale fehlt"}),
            Some(s) => match state.set_scale(s, req.get("output").and_then(Value::as_str)) {
                Ok(()) => json!({"ok": true, "scale": s}),
                Err(e) => json!({"ok": false, "error": e}),
            },
        },
        // Größe von Leiste und Dock auf einem Bildschirm
        Some("set_ui") => match (req.get("output").and_then(Value::as_str), req.get("size").and_then(Value::as_f64)) {
            (Some(o), Some(v)) => match crate::display::set_ui(state, o, v) {
                Ok(()) => json!({"ok": true, "size": v}),
                Err(e) => json!({"ok": false, "error": e}),
            },
            _ => json!({"ok": false, "error": "output oder size fehlt"}),
        },
        // Wie der Zeiger zwischen den Bildschirmen wechselt: size, equal, pixels
        Some("set_span") => match crate::display::set_span(state, req.get("span").and_then(Value::as_str).unwrap_or("")) {
            Ok(()) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        Some("backend") => {
            use crate::state::Backend;
            match &state.backend {
                Backend::Headless(_) => json!({"ok": true, "backend": "headless"}),
                Backend::Winit => json!({"ok": true, "backend": "winit"}),
                Backend::Drm(b) => json!({"ok": true, "backend": "drm", "screens": crate::drm::describe(b)}),
                Backend::HeadlessGles(_) => json!({"ok": true, "backend": "headless-gles"}),
                Backend::None => json!({"ok": false, "error": tr("Backend gerade beschäftigt")}),
            }
        }
        Some("screenshot") => {
            let Some(path) = req.get("path").and_then(Value::as_str) else {
                return json!({"ok": false, "error": "path fehlt"});
            };
            let shot = match &state.backend {
                crate::state::Backend::Drm(_) => crate::drm::capture(state),
                crate::state::Backend::HeadlessGles(_) => crate::headless_gles::capture(state),
                _ => crate::headless::capture(state),
            };
            match shot.and_then(|(w, h, px)| crate::screenshot::write_png(Path::new(path), w, h, &px).map(|_| (w, h))) {
                Ok((w, h)) => json!({"ok": true, "path": path, "width": w, "height": h}),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        // Standbild fürs Bildschirmfoto (freeze.rs), solange Prozess `pid` läuft
        Some("freeze") => {
            let Some(pid) = req.get("pid").and_then(Value::as_u64) else {
                return json!({"ok": false, "error": "pid fehlt"});
            };
            json!({"ok": state.freeze_screens(req.get("area").and_then(Value::as_bool).unwrap_or(false), Some(pid as u32))})
        }
        // Ein GIF zeigt, was ab jetzt geschieht: Aufnahme verwerfen, obwohl das Programm noch läuft
        Some("unfreeze") => {
            state.end_freeze();
            json!({"ok": true})
        }
        Some("freeze_windows") => json!({"ok": true, "windows": state.frozen_windows()}),
        // Eingabe-Injektion für automatisierte UI-Tests (headless): Zeiger bewegen/klicken.
        Some("pointer") => {
            use smithay::backend::input::ButtonState;
            let time = state.start_time.elapsed().as_millis() as u32;
            state.note_activity();
            state.mouse_used();
            if let (Some(x), Some(y)) = (req.get("x").and_then(Value::as_f64), req.get("y").and_then(Value::as_f64)) {
                state.pointer_moved((x, y).into(), time);
            }
            // Relative Bewegung wie von einer echten Maus (Spiele: Festhalten/Einsperren)
            if let (Some(dx), Some(dy)) = (req.get("dx").and_then(Value::as_f64), req.get("dy").and_then(Value::as_f64)) {
                let d = (dx, dy).into();
                state.pointer_relative(d, d, time as u64 * 1000, time);
            }
            // evdev: BTN_LEFT 0x110, BTN_RIGHT 0x111, BTN_MIDDLE 0x112
            let btn = match req.get("which").and_then(Value::as_str) {
                None | Some("left") => 0x110,
                Some("right") => 0x111,
                Some("middle") => 0x112,
                Some(other) => return json!({"ok": false, "error": format!("unbekannte Maustaste: {other}")}),
            };
            match req.get("button").and_then(Value::as_str) {
                Some("press") => state.pointer_button(btn, ButtonState::Pressed, time),
                Some("release") => state.pointer_button(btn, ButtonState::Released, time),
                Some(other) => return json!({"ok": false, "error": format!("unbekannte Taste: {other}")}),
                None => {}
            }
            // Zwei Finger am Touchpad, Werte wie von libinput (positiv: nach unten scrollen)
            if let Some(v) = req.get("scroll").and_then(Value::as_f64) {
                use smithay::backend::input::{Axis, AxisSource};
                use smithay::input::pointer::AxisFrame;
                state.send_axis(AxisFrame::new(time).source(AxisSource::Finger).value(Axis::Vertical, v));
            }
            // Mausrad in Rasten
            if let Some(n) = req.get("wheel").and_then(Value::as_f64) {
                use smithay::backend::input::{Axis, AxisSource};
                use smithay::input::pointer::AxisFrame;
                let frame = AxisFrame::new(time).source(AxisSource::Wheel);
                state.send_axis(frame.value(Axis::Vertical, n * 15.0).v120(Axis::Vertical, (n * 120.0) as i32));
            }
            let _ = state.display_handle.flush_clients();
            json!({"ok": true, "x": state.pointer_location.x, "y": state.pointer_location.y, "held": state.pointer_held()})
        }
        // Testhilfe wie `pointer`: Touchpad-Geste, Werte wie von libinput. Mit "begin" (Finger),
        // "dx"/"dy"/"scale"/"rotation" bewegen, mit "end" (true = abgebrochen) aufhören.
        Some("gesture") => {
            let time = state.start_time.elapsed().as_millis() as u32;
            let num = |k: &str| req.get(k).and_then(Value::as_f64);
            let begin = req.get("begin").and_then(Value::as_u64).map(|n| n as u32);
            let end = req.get("end").and_then(Value::as_bool);
            let delta = (num("dx").unwrap_or(0.0), num("dy").unwrap_or(0.0)).into();
            let moved = ["dx", "dy", "scale", "rotation"].iter().any(|k| num(k).is_some());
            match req.get("kind").and_then(Value::as_str) {
                Some("swipe") => {
                    if let Some(n) = begin {
                        state.swipe_begin(n, time);
                    }
                    if moved {
                        state.swipe_update(delta, time);
                    }
                    if let Some(cancelled) = end {
                        state.swipe_end(cancelled, time);
                    }
                }
                Some("pinch") => {
                    if let Some(n) = begin {
                        state.pinch_begin(n, time);
                    }
                    if moved {
                        state.pinch_update(delta, num("scale").unwrap_or(1.0), num("rotation").unwrap_or(0.0), time);
                    }
                    if let Some(cancelled) = end {
                        state.pinch_end(cancelled, time);
                    }
                }
                _ => return json!({"ok": false, "error": "kind: swipe oder pinch"}),
            }
            let _ = state.display_handle.flush_clients();
            json!({"ok": true})
        }
        // Testhilfe wie `pointer`: Finger `id` auf/bewegen/ab. Mit "panel": true sind x/y Anteile
        // (0…1) der ungedrehten Panelfläche, wie sie der Touchscreen meldet.
        Some("touch") => {
            // "time" (ms) legt den Zeitpunkt fest, damit Tests nicht vom Tempo des Rechners abhängen
            let now = state.start_time.elapsed().as_millis() as u32;
            let time = req.get("time").and_then(Value::as_u64).map_or(now, |t| t as u32);
            let slot = Some(req.get("id").and_then(Value::as_u64).unwrap_or(0) as u32).into();
            let pos = match (req.get("x").and_then(Value::as_f64), req.get("y").and_then(Value::as_f64)) {
                (Some(x), Some(y)) if req.get("panel").and_then(Value::as_bool) == Some(true) => state.map_builtin((x, y)),
                (Some(x), Some(y)) => Some((x, y).into()),
                _ => None,
            };
            state.note_activity();
            if req.get("action").and_then(Value::as_str) == Some("down") {
                state.lid_touch();
            }
            match (req.get("action").and_then(Value::as_str), pos) {
                (Some("down"), Some(p)) => state.touch_down(slot, p, time),
                (Some("move"), Some(p)) => state.touch_motion(slot, p, time),
                (Some("up"), _) => state.touch_up(slot, time),
                (Some("cancel"), _) => state.touch_cancel(time),
                _ => return json!({"ok": false, "error": "action: down, move (mit x, y), up oder cancel"}),
            }
            state.touch_frame();
            let _ = state.display_handle.flush_clients();
            json!({"ok": true, "x": pos.map(|p| p.x), "y": pos.map(|p| p.y)})
        }
        // Testhilfe: Stift. "near": false = weg; "tip": true/false = aufsetzen/abheben;
        // "eraser": true = Radierende, "button": "press"/"release" = obere Stifttaste
        Some("pen") => {
            use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};
            let time = state.start_time.elapsed().as_millis() as u32;
            let tablet = smithay::wayland::tablet_manager::TabletDescriptor { name: "Teststift".into(), usb_id: None, syspath: None };
            let eraser = req.get("eraser").and_then(Value::as_bool) == Some(true);
            let tool = TabletToolDescriptor {
                tool_type: if eraser { TabletToolType::Eraser } else { TabletToolType::Pen },
                hardware_serial: 1,
                hardware_id_wacom: 0,
                capabilities: TabletToolCapabilities::PRESSURE | TabletToolCapabilities::TILT,
            };
            state.add_pen_device(&tablet);
            if let (Some(x), Some(y)) = (req.get("x").and_then(Value::as_f64), req.get("y").and_then(Value::as_f64)) {
                let axes = crate::pen::Axes { pressure: req.get("pressure").and_then(Value::as_f64), ..Default::default() };
                state.pen_motion(&tablet, &tool, (x, y).into(), axes, time);
            }
            if let Some(tip) = req.get("tip").and_then(Value::as_bool) {
                state.pen_tip(&tool, tip, time);
            }
            if let Some(b) = req.get("button").and_then(Value::as_str) {
                use smithay::backend::input::ButtonState;
                state.pen_button(&tool, 0x14b, if b == "press" { ButtonState::Pressed } else { ButtonState::Released }, time);
            }
            if req.get("near").and_then(Value::as_bool) == Some(false) {
                state.pen_leave(&tool, time);
            }
            let _ = state.display_handle.flush_clients();
            json!({"ok": true})
        }
        // Touch und Tablet-Modus (Einstellungen): lesen; mit "rotate"/"osk"/"dots" setzen und speichern.
        // "folded" und "orientation" stellen Schalter und Sensor nach (Tests).
        Some("tablet") => {
            let mut c = state.tablet.config;
            let rotate = req.get("rotate").and_then(Value::as_bool);
            let osk = match req.get("osk").and_then(Value::as_str) {
                Some(v) => match crate::tablet::OskMode::parse(v) {
                    Some(m) => Some(m),
                    None => return json!({"ok": false, "error": "osk: auto, always oder off"}),
                },
                None => None,
            };
            let dots = req.get("dots").and_then(Value::as_bool);
            if rotate.is_some() || osk.is_some() || dots.is_some() {
                c.dots = dots.unwrap_or(c.dots);
                c.rotate = rotate.unwrap_or(c.rotate);
                c.osk = osk.unwrap_or(c.osk);
                if let Err(e) = state.set_touch_config(c) {
                    return json!({"ok": false, "error": e});
                }
            }
            if let Some(on) = req.get("folded").and_then(Value::as_bool) {
                state.set_folded(on);
            }
            if let Some(t) = req.get("orientation").and_then(Value::as_str) {
                match crate::tablet::parse_orientation(t) {
                    Some(t) => state.set_orientation(t),
                    None => return json!({"ok": false, "error": "orientation: normal, left-up, right-up oder bottom-up"}),
                }
            }
            json!({"ok": true, "touch": state.touch.present, "folded": state.tablet.folded, "tablet_mode": state.tablet_like(),
                "rotate": c.rotate, "osk": c.osk.name(), "dots": c.dots, "dots_visible": state.touch.dots.count(),
                "orientation": state.tablet.orientation.map(crate::outputs::transform_name)})
        }
        // Laptopdeckel (lid.rs): lesen; "closed" stellt den Schalter nach (Tests)
        Some("lid") => {
            if let Some(closed) = req.get("closed").and_then(Value::as_bool) {
                state.set_lid(closed);
            }
            json!({"ok": true, "closed": state.lid_closed, "dark": state.idle.lid_dark})
        }
        // Scrollen (Einstellungen): lesen; mit "natural_scroll", "gestures", "tap" (bool) oder "speed" (0,25 … 3)
        // setzen und speichern
        Some("touchpad") => {
            let mut c = state.touchpad.config;
            c.natural_scroll = req.get("natural_scroll").and_then(Value::as_bool).unwrap_or(c.natural_scroll);
            c.gestures = req.get("gestures").and_then(Value::as_bool).unwrap_or(c.gestures);
            c.tap = req.get("tap").and_then(Value::as_bool).unwrap_or(c.tap);
            c.speed = req.get("speed").and_then(Value::as_f64).and_then(crate::touchpad::valid_speed).unwrap_or(c.speed);
            if c != state.touchpad.config {
                if let Err(e) = state.set_touchpad_config(c) {
                    return json!({"ok": false, "error": e});
                }
            }
            json!({"ok": true, "present": state.touchpad.present(), "natural_scroll": c.natural_scroll,
                "speed": c.speed, "gestures": c.gestures, "tap": c.tap})
        }
        // Bildschirmtastatur: "show": true/false, "lock": true/false (Schloss); Antwort mit Lage und Tasten
        Some("osk") => {
            if let Some(on) = req.get("lock").and_then(Value::as_bool) {
                state.osk_set_lock(on);
            }
            match req.get("show").and_then(Value::as_bool) {
                Some(true) => state.osk_show(true),
                Some(false) => state.osk_dismiss(),
                None => {}
            }
            let rect = |r: smithay::utils::Rectangle<i32, smithay::utils::Logical>| json!([r.loc.x, r.loc.y, r.size.w, r.size.h]);
            let o = state.osk_rect();
            let keys: Vec<Value> = state
                .osk_keys()
                .into_iter()
                .filter_map(|k| {
                    let r = o?;
                    Some(json!({"code": k.code, "label": k.label, "on": k.on,
                        "x": r.loc.x as f32 + k.rect.0 + k.rect.2 / 2.0, "y": r.loc.y as f32 + k.rect.1 + k.rect.3 / 2.0}))
                })
                .collect();
            json!({"ok": true, "visible": state.osk.visible, "locked": state.tablet.config.lock, "rect": o.map(rect), "button": state.osk_button_rect().map(rect),
                "switch": state.osk_switch_rect().map(rect), "unlocking": state.osk_unlocking(), "keys": keys})
        }
        Some("activate_app") => match req.get("app_id").and_then(Value::as_str) {
            None => json!({"ok": false, "error": "app_id fehlt"}),
            Some(id) => match state.activate_app(id) {
                Some(action) => json!({"ok": true, "action": action}),
                None => json!({"ok": false, "error": "kein Fenster mit dieser app_id"}),
            },
        },
        Some("close_app") => match req.get("app_id").and_then(Value::as_str) {
            None => json!({"ok": false, "error": "app_id fehlt"}),
            Some(id) => {
                // Alle Fenster der App (auch minimierte) höflich schließen; die App darf nachfragen
                let list: Vec<_> = state
                    .space
                    .elements()
                    .chain(state.minimized.iter().map(|(w, _)| w))
                    .filter(|w| Nocta::app_id_of(w) == id)
                    .cloned()
                    .collect();
                for w in &list {
                    state.request_close(w);
                }
                json!({"ok": !list.is_empty(), "closed": list.len()})
            }
        },
        // Ein bestimmtes Fenster (Kennung aus `windows`) nach vorn holen bzw. schließen
        Some(cmd @ ("activate_window" | "close_window")) => {
            match req.get("id").and_then(Value::as_u64).and_then(|id| state.window_by_id(id)) {
                None => json!({"ok": false, "error": "kein Fenster mit dieser id"}),
                Some(_) if state.is_locked() => json!({"ok": false, "error": "gesperrt"}),
                Some(w) => {
                    if cmd == "close_window" {
                        state.request_close(&w);
                    } else {
                        state.unminimize(&w);
                        state.focus_window(&w, smithay::utils::SERIAL_COUNTER.next_serial());
                    }
                    json!({"ok": true})
                }
            }
        }
        // Vom Dock: Felder der Fenstervorschau (dock_preview.rs); leere Liste = zu
        Some("dock_preview") => match crate::dock_preview::DockPreview::parse(req) {
            Ok(p) => {
                state.dock_preview = p;
                state.needs_redraw = true;
                json!({"ok": true})
            }
            Err(e) => json!({"ok": false, "error": e}),
        },
        Some("launcher") => {
            state.toggle_launcher();
            json!({"ok": true})
        }
        // Shell-Fläche umschalten, z. B. {"cmd":"toggle","name":"nocta-control"}
        Some("toggle") => match req.get("name").and_then(Value::as_str) {
            Some(n) if matches!(n, "nocta-launcher" | "nocta-control" | "nocta-notifications") => {
                state.toggle_shell(n);
                json!({"ok": true})
            }
            _ => json!({"ok": false, "error": "unbekannte Shell-Fläche"}),
        },
        Some("key") => {
            // Testhilfe wie `pointer`: evdev-Tastencode drücken/loslassen (geht durch dieselben
            // Filter wie echte Tasten, gesperrt also nur an die Lock-Surface)
            use smithay::backend::input::KeyState;
            let Some(code) = req.get("code").and_then(Value::as_u64) else {
                return json!({"ok": false, "error": "code fehlt"});
            };
            let time = state.start_time.elapsed().as_millis() as u32;
            let kc = smithay::input::keyboard::Keycode::new(code as u32 + 8);
            state.note_activity();
            if req.get("state").and_then(Value::as_str) == Some("press") {
                state.lid_key();
            }
            match req.get("state").and_then(Value::as_str) {
                Some("press") => state.keyboard_key(kc, KeyState::Pressed, time),
                Some("release") => state.keyboard_key(kc, KeyState::Released, time),
                None => {
                    state.keyboard_key(kc, KeyState::Pressed, time);
                    state.keyboard_key(kc, KeyState::Released, time);
                }
                Some(other) => return json!({"ok": false, "error": format!("unbekannter Zustand: {other}")}),
            }
            json!({"ok": true})
        }
        Some("dock_icons") => {
            // Vom Dock: Symbole je app_id als [x, y, b, h] relativ zur Dock-Fläche auf `output`
            // (ohne `output`: Hauptbildschirm)
            let Some(icons) = req.get("icons").and_then(Value::as_object) else {
                return json!({"ok": false, "error": "icons fehlt"});
            };
            let name = req.get("output").and_then(Value::as_str).map(String::from).or_else(|| state.primary_output().map(|o| o.name()));
            let mut map = crate::layers::DockIcons::new();
            for (id, r) in icons {
                let v: Vec<f64> = r.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                if v.len() == 4 {
                    map.insert(id.clone(), smithay::utils::Rectangle::new((v[0], v[1]).into(), (v[2], v[3]).into()));
                }
            }
            let count = map.len();
            state.dock_icons.insert(name.unwrap_or_default(), map);
            json!({"ok": true, "count": count})
        }
        Some("restore") => json!({"ok": !state.is_locked() && state.restore_minimized()}),
        Some("lock_state") => json!({
            "ok": true,
            "locked": state.is_locked(),
            "confirmed": matches!(state.lock.status, crate::lock::LockStatus::Locked),
            "surfaces": state.lock.surfaces.iter().filter(|(_, s)| s.alive()).count(),
        }),
        Some("lock") => {
            state.spawn_locker();
            json!({"ok": true})
        }
        Some("quit") => {
            state.loop_signal.stop();
            json!({"ok": true})
        }
        Some(other) => json!({"ok": false, "error": format!("unbekannter Befehl: {other}")}),
        None => json!({"ok": false, "error": "cmd fehlt"}),
    }
}

/// `outputs`-Liste einer `apply_outputs`-Anfrage lesen
fn parse_output_confs(req: &Value) -> Result<Vec<crate::outputs::OutputConf>, String> {
    let list = req.get("outputs").and_then(Value::as_array).ok_or("outputs fehlt")?;
    list.iter()
        .map(|o| {
            let name = o.get("name").and_then(Value::as_str).ok_or("name fehlt")?.to_string();
            let mode = match o.get("mode") {
                None | Some(Value::Null) => None,
                Some(m) => {
                    let g = |k: &str| m.get(k).and_then(Value::as_i64).map(|v| v as i32).ok_or(format!("mode.{k} fehlt"));
                    Some((g("width")?, g("height")?, g("refresh")?))
                }
            };
            let pos =
                (o.get("x").and_then(Value::as_i64).ok_or("x fehlt")? as i32, o.get("y").and_then(Value::as_i64).ok_or("y fehlt")? as i32);
            let transform = match o.get("transform").and_then(Value::as_str) {
                None => smithay::utils::Transform::Normal,
                Some(t) => crate::outputs::parse_transform(t).ok_or(format!("Drehung {t} unbekannt"))?,
            };
            let primary = o.get("primary").and_then(Value::as_bool).unwrap_or(false);
            let vrr = o.get("vrr").and_then(Value::as_bool).unwrap_or(false);
            Ok(crate::outputs::OutputConf { name, mode, pos, transform, scale: None, primary, vrr })
        })
        .collect()
}

/// Bildschirme, auf denen ein Vollbild Leiste und Dock verdrängt
fn fullscreen_on(state: &Nocta) -> Vec<String> {
    state.space.outputs().filter(|o| state.fullscreen_on(o).is_some()).map(|o| o.name()).collect()
}
