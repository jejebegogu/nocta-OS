//! nocta-ctl: Systemzustand lesen und setzen – gemeinsames Backend für Kontrollzentrum und
//! Einstellungen (die Qt-App ruft es auf, damit es nur eine Umsetzung gibt).
//!
//! nocta-ctl state                      → JSON mit allen vorhandenen Backends (fehlend = null)
//! nocta-ctl set volume 0.0–1.0 | mute toggle | brightness 0.0–1.0 | wifi on|off | dnd on|off
//!                | update_check on|off (Hintergrundsuche nach Updates)
//!                | scale 1|1.25|1.5|1.75|2|2.5|3 (Bildschirmskalierung, über die Compositor-IPC)
//!                | shake_to_find on|off | ctrl_ripple on|off (Zeiger finden, über die Compositor-IPC)
//!                | cursor_theme NAME (Zeiger-Theme, „nocta-zeiger“ = Nocta)

use nocta_shell::{control, notify, sysinfo};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let ok = match a.as_slice() {
        ["state"] => {
            let s = control::read();
            let i = sysinfo::read();
            let v = json!({
                "volume": s.volume.as_ref().map(|v| json!({"level": v.level, "muted": v.muted})),
                "brightness": s.brightness,
                "wifi": s.wifi.as_ref().map(|w| json!({"enabled": w.enabled, "ssid": w.ssid})),
                "battery": s.battery.as_ref().map(|b| json!({"percent": b.percent, "charging": b.charging})),
                "dnd": notify::dnd(),
                "update_check": nocta_shell::updates::load().check,
                // Skalierung des ersten Ausgangs (alle Ausgänge teilen sie); null ohne Compositor
                "scale": nocta_shell::ipc_timeout(&json!({"cmd": "outputs"}), 2000)
                    .and_then(|v| v["outputs"].get(0).and_then(|o| o["scale"].as_f64())),
                // Zeiger finden (Schütteln, Strg-Tropfen); null ohne Compositor
                "pointer_fx": nocta_shell::ipc_timeout(&json!({"cmd": "pointer_fx"}), 2000)
                    .filter(|r| r["ok"].as_bool() == Some(true))
                    .map(|r| json!({"shake": r["shake"], "ripple": r["ripple"], "theme": r["theme"], "themes": r["themes"]})),
                "system": {
                    "os": i.os, "kernel": i.kernel, "host": i.host, "cpu": i.cpu, "cores": i.cores,
                    "memory_bytes": i.memory_bytes, "disk_total_bytes": i.disk_total_bytes, "disk_free_bytes": i.disk_free_bytes,
                },
            });
            println!("{v}");
            true
        }
        ["set", "volume", v] => v.parse().map(control::set_volume).unwrap_or(false),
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
        ["set", "cursor_theme", name] => {
            nocta_shell::ipc_timeout(&json!({"cmd": "pointer_fx", "theme": name}), 3000).is_some_and(|r| r["ok"].as_bool() == Some(true))
        }
        ["set", "wifi", on @ ("on" | "off")] => control::set_wifi(*on == "on"),
        ["set", "dnd", on @ ("on" | "off")] => {
            notify::set_dnd(*on == "on");
            true
        }
        _ => {
            eprintln!(
                "Aufruf: nocta-ctl state | set (volume N|mute toggle|brightness N|wifi on|off|dnd on|off|scale 1-3|update_check on|off|shake_to_find on|off|ctrl_ripple on|off|cursor_theme NAME)"
            );
            std::process::exit(2);
        }
    };
    std::process::exit(if ok { 0 } else { 1 });
}
