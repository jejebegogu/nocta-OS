//! Strom sparen (D-235): Energiemodus über power-profiles-daemon, Verbrauch und Zustand des Akkus.
//!
//! Im Modus „Ausgeglichen“ taktet der Dienst im Akkubetrieb von selbst sparsamer. Darunter, bei wenig Akku oder auf
//! Wunsch immer im Akkubetrieb, hält Nocta „Sparsam“ fest, solange das Netzteil fehlt. Wer selbst
//! einen Modus wählt, hebt das auf. Einstellung in `~/.config/nocta/power`: `saver_below=20` (Prozent, 0 = nie, 100 = immer).

use std::path::Path;
use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

/// „Sparsam“ von Haus aus unter so viel Prozent
pub const SAVER_BELOW: u32 = 20;
pub const PROFILES: [&str; 3] = ["power-saver", "balanced", "performance"];

const NAME: &str = "org.freedesktop.UPower.PowerProfiles";
const PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

fn parse(text: &str) -> u32 {
    let v = text.lines().find_map(|l| l.trim().strip_prefix("saver_below=")?.trim().parse().ok());
    v.filter(|n| *n <= 100).unwrap_or(SAVER_BELOW)
}

pub fn saver_below() -> u32 {
    let f = crate::config_dir().map(|d| d.join("power"));
    parse(&f.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default())
}

pub fn set_saver_below(percent: u32) -> std::io::Result<()> {
    let d = crate::config_dir().ok_or_else(|| std::io::Error::other("kein Konfigurationsordner"))?;
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join("power"), format!("saver_below={}\n", percent.min(100)))
}

/// Soll „Sparsam“ gelten? Beim Steigen etwas Abstand, damit es an der Grenze nicht hin und her springt.
fn wants_saver(on_battery: bool, percent: u32, below: u32, now: bool) -> bool {
    on_battery && below > 0 && (below >= 100 || percent < below + if now { 3 } else { 0 })
}

fn connect() -> Option<Connection> {
    zbus::blocking::connection::Builder::system().ok()?.method_timeout(std::time::Duration::from_secs(3)).build().ok()
}

fn get(c: &Connection, prop: &str) -> Option<OwnedValue> {
    let r = c.call_method(Some(NAME), PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(NAME, prop)).ok()?;
    r.body().deserialize().ok()
}

/// Gewählter Modus und alle, die dieser Rechner kennt; None ohne den Dienst
pub fn profile() -> Option<(String, Vec<String>)> {
    let c = connect()?;
    let active = String::try_from(get(&c, "ActiveProfile")?).ok()?;
    let list: Vec<std::collections::HashMap<String, OwnedValue>> = get(&c, "Profiles")?.try_into().ok()?;
    let all = list.iter().filter_map(|p| Some(<&str>::try_from(p.get("Profile")?).ok()?.to_string())).collect();
    Some((active, all))
}

pub fn set_profile(p: &str) -> Result<(), String> {
    let c = connect().ok_or("Systembus nicht erreichbar")?;
    let v = zbus::zvariant::Value::from(p);
    c.call_method(Some(NAME), PATH, Some("org.freedesktop.DBus.Properties"), "Set", &(NAME, "ActiveProfile", v))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Hält „Sparsam“ fest, solange es gebraucht wird. Endet das Programm, gibt der Dienst den Modus frei.
#[derive(Default)]
pub struct Saver {
    held: Option<(Connection, u32)>,
    /// Schon erledigt: Hebt der Nutzer den Modus auf, wird nicht dagegen gehalten
    on: bool,
}

impl Saver {
    pub fn update(&mut self, on_battery: bool, percent: u32) {
        let want = wants_saver(on_battery, percent, saver_below(), self.on);
        if want == self.on {
            return;
        }
        if want {
            let hold = |c: Connection| {
                let args = ("power-saver", "Akkubetrieb", "org.nocta.shell");
                let r = c.call_method(Some(NAME), PATH, Some(NAME), "HoldProfile", &args);
                match r.and_then(|r| r.body().deserialize::<u32>()) {
                    Ok(cookie) => Some((c, cookie)),
                    Err(e) => {
                        eprintln!("Stromsparmodus nicht eingeschaltet: {e}");
                        None
                    }
                }
            };
            self.held = connect().and_then(hold);
            self.on = self.held.is_some();
        } else {
            if let Some((c, cookie)) = self.held.take() {
                // Schlägt fehl, wenn der Nutzer selbst gewählt hat: dann ist es schon frei
                let _ = c.call_method(Some(NAME), PATH, Some(NAME), "ReleaseProfile", &(cookie,));
            }
            self.on = false;
        }
    }
}

/// Was der eingebaute Akku gerade hergibt
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Draw {
    /// Leistung in Watt, beim Laden und Entladen
    pub watts: Option<f32>,
    /// Beim Entladen: Minuten bis leer
    pub minutes: Option<u32>,
    /// Was der Akku voll noch fasst, in Prozent vom Neuzustand
    pub health: Option<u32>,
}

/// Aus `/sys/class/power_supply/BAT*`, je nach Akku in Energie (µWh, µW) oder Ladung (µAh, µA)
pub fn draw(root: &Path) -> Option<Draw> {
    let dirs = std::fs::read_dir(root.join("sys/class/power_supply")).ok()?.flatten().map(|e| e.path());
    let line = |d: &Path, f: &str| std::fs::read_to_string(d.join(f)).ok().map(|s| s.trim().to_string());
    let mut bats: Vec<_> =
        dirs.filter(|d| line(d, "type").as_deref() == Some("Battery") && line(d, "scope").as_deref() != Some("Device")).collect();
    bats.sort();
    let d = bats.into_iter().next()?;
    let num = |f: &str| line(&d, f)?.parse::<f64>().ok().map(f64::abs);
    let some = |v: Option<f64>| v.filter(|v| *v > 0.0);
    let by = |energy: &str, charge: &str| some(num(energy)).or_else(|| some(num(charge)));
    let watts = some(num("power_now")).or_else(|| Some(some(num("current_now"))? * num("voltage_now")? / 1e6)).map(|w| (w / 1e6) as f32);
    // Inhalt und Abfluss in derselben Einheit
    let hours = match (some(num("energy_now")), some(num("power_now"))) {
        (Some(e), Some(p)) => Some(e / p),
        _ => some(num("charge_now")).zip(some(num("current_now"))).map(|(q, i)| q / i),
    };
    let discharging = line(&d, "status").as_deref() == Some("Discharging");
    let full = by("energy_full", "charge_full").zip(by("energy_full_design", "charge_full_design"));
    Some(Draw {
        watts,
        minutes: hours.filter(|h| discharging && *h < 100.0).map(|h| (h * 60.0).round() as u32),
        health: full.map(|(f, new)| (f * 100.0 / new).round().min(100.0) as u32),
    })
}

/// Fürs Protokoll im Fehlerbericht: alles, was über den Verbrauch entscheidet
pub fn report() -> String {
    let mut out = format!("{:?}\n", draw(Path::new("/")));
    out += &format!("Modus: {:?}, sparsam unter {} %\n", profile(), saver_below());
    let mut files: Vec<String> = ["energy_performance_preference", "scaling_governor", "scaling_driver"]
        .iter()
        .map(|f| format!("/sys/devices/system/cpu/cpu0/cpufreq/{f}"))
        .collect();
    files.extend(["/sys/firmware/acpi/platform_profile", "/sys/module/pcie_aspm/parameters/policy"].map(String::from));
    // Schläft die SSD in der Bereitschaft nicht, erreicht der Prozessor den tiefsten Schlaf nicht
    files.extend(std::fs::read_dir("/sys/class/nvme").into_iter().flatten().flatten().flat_map(|e| {
        let d = e.path().join("device").display().to_string();
        [format!("{d}/d3cold_allowed"), format!("{d}/power/control")]
    }));
    files.push("/sys/power/suspend_stats/last_hw_sleep".into());
    files.push("/sys/power/suspend_stats/total_hw_sleep".into());
    files.push("/sys/class/dmi/id/bios_version".into());
    for f in files {
        if let Ok(v) = std::fs::read_to_string(&f) {
            out += &format!("{f}: {}\n", v.trim());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saver_follows_battery_and_setting() {
        assert_eq!((parse(""), parse("saver_below=0\n"), parse("saver_below=700")), (SAVER_BELOW, 0, SAVER_BELOW));
        assert!(wants_saver(true, 19, 20, false) && !wants_saver(true, 20, 20, false));
        assert!(wants_saver(true, 22, 20, true) && !wants_saver(true, 23, 20, true), "Abstand beim Steigen");
        assert!(!wants_saver(false, 5, 100, true), "am Netzteil nie");
        assert!(wants_saver(true, 100, 100, false) && !wants_saver(true, 1, 0, false));
    }

    #[test]
    fn draw_reads_energy_and_charge() {
        let root = std::env::temp_dir().join(format!("nocta-power-{}", std::process::id()));
        let bat = root.join("sys/class/power_supply/BAT1");
        std::fs::create_dir_all(&bat).unwrap();
        let put = |v: &[(&str, &str)]| v.iter().for_each(|(f, t)| std::fs::write(bat.join(f), format!("{t}\n")).unwrap());
        assert_eq!(draw(&root), None);
        put(&[("type", "Battery"), ("status", "Discharging"), ("charge_now", "1600000"), ("current_now", "800000")]);
        put(&[("voltage_now", "15000000"), ("charge_full", "2880000"), ("charge_full_design", "3200000")]);
        assert_eq!(draw(&root), Some(Draw { watts: Some(12.0), minutes: Some(120), health: Some(90) }));
        put(&[("status", "Charging")]);
        assert_eq!(draw(&root).unwrap().minutes, None);
        for f in ["charge_now", "current_now", "charge_full", "charge_full_design"] {
            std::fs::remove_file(bat.join(f)).unwrap();
        }
        put(&[("status", "Discharging"), ("energy_now", "25000000"), ("power_now", "5000000")]);
        assert_eq!(draw(&root), Some(Draw { watts: Some(5.0), minutes: Some(300), health: None }));
        std::fs::remove_dir_all(root).unwrap();
    }
}
