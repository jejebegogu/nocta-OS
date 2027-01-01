//! Strom sparen (D-235): Energiemodus über power-profiles-daemon, Verbrauch und Zustand des Akkus.
//!
//! Im Modus „Ausgeglichen“ taktet der Dienst im Akkubetrieb von selbst sparsamer. Darunter, bei wenig Akku oder auf
//! Wunsch immer im Akkubetrieb, hält Nocta „Sparsam“ fest, solange das Netzteil fehlt. Wer selbst
//! einen Modus wählt, hebt das auf. Einstellung in `~/.config/nocta/power`: `saver_below=20` (Prozent, 0 = nie, 100 = immer),
//! dazu die Akkuwarnungen `warn_low=1` und `warn_critical=1` (D-253).

use std::path::Path;
use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

/// „Sparsam“ von Haus aus unter so viel Prozent
pub const SAVER_BELOW: u32 = 20;
pub const PROFILES: [&str; 3] = ["power-saver", "balanced", "performance"];

const NAME: &str = "org.freedesktop.UPower.PowerProfiles";
const PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

/// Bis hier ist der Akku gelb bzw. rot, und hier kommt die Warnung (D-253)
pub const LOW: u32 = 25;
pub const CRITICAL: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub saver_below: u32,
    pub warn_low: bool,
    pub warn_critical: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { saver_below: SAVER_BELOW, warn_low: true, warn_critical: true }
    }
}

impl Config {
    fn parse(text: &str) -> Config {
        let mut c = Config::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            c.set(k.trim(), v.trim());
        }
        c
    }

    /// Einen Wert setzen; false bei unbekanntem Namen oder Wert
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let on = match value {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        match (key, on, value.parse::<u32>()) {
            ("warn_low", Some(on), _) => self.warn_low = on,
            ("warn_critical", Some(on), _) => self.warn_critical = on,
            ("saver_below", _, Ok(n)) if n <= 100 => self.saver_below = n,
            _ => return false,
        }
        true
    }

    pub fn load() -> Config {
        let f = crate::config_dir().map(|d| d.join("power"));
        Config::parse(&f.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default())
    }

    pub fn save(&self) -> std::io::Result<()> {
        let d = crate::config_dir().ok_or_else(|| std::io::Error::other("kein Konfigurationsordner"))?;
        std::fs::create_dir_all(&d)?;
        let (low, critical) = (self.warn_low as u8, self.warn_critical as u8);
        std::fs::write(d.join("power"), format!("saver_below={}\nwarn_low={low}\nwarn_critical={critical}\n", self.saver_below))
    }
}

/// Wann gewarnt wird: je Schwelle einmal, bis das Netzteil steckt oder der Akku wieder deutlich darüber liegt
#[derive(Default)]
pub struct Warner {
    low: bool,
    critical: bool,
}

impl Warner {
    /// Überschrittene Schwelle, für die jetzt eine Warnung fällig ist
    pub fn check(&mut self, plugged: bool, percent: u32, c: &Config) -> Option<u32> {
        let crossed = |done: &mut bool, at: u32| {
            if plugged || percent > at + 3 {
                *done = false;
            }
            !plugged && percent <= at && !std::mem::replace(done, true)
        };
        // Beide merken, auch ausgeschaltete: Einschalten warnt nicht nachträglich
        let (low, critical) = (crossed(&mut self.low, LOW), crossed(&mut self.critical, CRITICAL));
        if critical && c.warn_critical {
            Some(CRITICAL)
        } else {
            (low && c.warn_low).then_some(LOW)
        }
    }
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
    pub fn update(&mut self, on_battery: bool, percent: u32, below: u32) {
        let want = wants_saver(on_battery, percent, below, self.on);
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
    out += &format!("Modus: {:?}, sparsam unter {} %\n", profile(), Config::load().saver_below);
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
        let below = |t| Config::parse(t).saver_below;
        assert_eq!((below(""), below("saver_below=0\n"), below("saver_below=700")), (SAVER_BELOW, 0, SAVER_BELOW));
        let c = Config::parse("saver_below=50\nwarn_critical=0\nwarn_low=x\n");
        assert_eq!(c, Config { saver_below: 50, warn_low: true, warn_critical: false });
        assert!(wants_saver(true, 19, 20, false) && !wants_saver(true, 20, 20, false));
        assert!(wants_saver(true, 22, 20, true) && !wants_saver(true, 23, 20, true), "Abstand beim Steigen");
        assert!(!wants_saver(false, 5, 100, true), "am Netzteil nie");
        assert!(wants_saver(true, 100, 100, false) && !wants_saver(true, 1, 0, false));
    }

    #[test]
    fn each_threshold_warns_once_and_can_be_turned_off() {
        let run = |c: &Config, steps: &[(bool, u32)]| {
            let mut w = Warner::default();
            steps.iter().filter_map(|(plugged, p)| w.check(*plugged, *p, c)).collect::<Vec<_>>()
        };
        let both = Config::default();
        let down = [30, 26, 25, 24, 26, 25, 11, 10, 9, 11, 10, 3].map(|p| (false, p));
        assert_eq!(run(&both, &down), [25, 10]);
        assert_eq!(run(&Config { warn_critical: false, ..both }, &down), [25]);
        assert_eq!(run(&Config { warn_low: false, ..both }, &down), [10]);
        assert_eq!(run(&Config { warn_low: false, warn_critical: false, ..both }, &down), [0; 0]);
        assert_eq!(run(&both, &[(false, 8)]), [10], "beim Start schon leer: nur eine Meldung");
        assert_eq!(run(&both, &[(false, 25), (true, 25), (false, 25)]), [25, 25], "nach dem Laden wieder scharf");
        assert_eq!(run(&both, &[(true, 5)]), [0; 0]);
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
