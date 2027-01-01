//! Tempo und Hitze für den Fehlerbericht (D-237): Wie schnell laufen Prozessor und Grafik gerade, wie warm
//! ist es, bremst sich der Rechner selbst, und wer arbeitet am meisten? „100 %“ in der Leiste sagt nichts
//! über das Tempo: Ein Prozessor, der bei 400 MHz festhängt, ist mit Kleinkram voll ausgelastet.

use std::path::{Path, PathBuf};
use std::process::Command;

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.sort();
    v
}

fn read(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Temperatur des Prozessors in °C. Nur Fühler, die sicher im Prozessor sitzen: AMD `k10temp`/`zenpower`, Intel
/// `coretemp`, sonst die Zone `x86_pkg_temp`. Ohne einen davon kein Wert statt der Temperatur irgendeines Bauteils.
pub fn cpu_celsius(root: &Path) -> Option<i32> {
    let milli = |p: &Path| read(p)?.parse::<i32>().ok();
    for chip in children(&root.join("sys/class/hwmon")) {
        // Der Gesamtwert des Chips; Tdie ist bei AMD der echte, Tctl trägt bei manchen Modellen einen Aufschlag
        let wanted: &[&str] = match read(&chip.join("name")).as_deref() {
            Some("k10temp" | "zenpower") => &["Tdie", "Tctl"],
            Some("coretemp") => &["Package id 0"],
            _ => continue,
        };
        let inputs: Vec<(String, PathBuf)> = children(&chip)
            .into_iter()
            .filter_map(|f| {
                let stem = name(&f).strip_prefix("temp")?.strip_suffix("_label")?.to_string();
                Some((read(&f)?, chip.join(format!("temp{stem}_input"))))
            })
            .collect();
        let whole = wanted.iter().find_map(|w| inputs.iter().find(|(l, _)| l == w).and_then(|(_, p)| milli(p)));
        // Ältere Modelle nennen nur einzelne Kerne oder gar keine Namen
        let hottest = || inputs.iter().filter(|(l, _)| l.starts_with("Core")).filter_map(|(_, p)| milli(p)).max();
        if let Some(t) = whole.or_else(hottest).or_else(|| milli(&chip.join("temp1_input"))) {
            return Some((t as f32 / 1000.0).round() as i32);
        }
    }
    let zones = children(&root.join("sys/class/thermal"));
    let zone = zones.iter().find(|z| read(&z.join("type")).as_deref() == Some("x86_pkg_temp"))?;
    Some((milli(&zone.join("temp"))? as f32 / 1000.0).round() as i32)
}

pub fn report() -> String {
    // Erst die Werte lesen: top braucht selbst eine Sekunde und weckt den Prozessor
    let out = sensors(Path::new("/"));
    let top = Command::new("top").args(["-b", "-n", "2", "-d", "1", "-w", "200"]).env("LC_ALL", "C").output();
    out + &busiest(&top.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default())
}

fn sensors(root: &Path) -> String {
    let mut out = String::new();
    let cpus = children(&root.join("sys/devices/system/cpu"));
    let cores: Vec<_> = cpus.iter().filter(|p| name(p).strip_prefix("cpu").is_some_and(|n| n.parse::<u32>().is_ok())).collect();
    for f in ["scaling_cur_freq", "scaling_max_freq", "cpuinfo_max_freq"] {
        let mhz: Vec<u64> =
            cores.iter().filter_map(|p| read(&p.join("cpufreq").join(f))?.parse::<u64>().ok()).map(|khz| khz / 1000).collect();
        if let (Some(min), Some(max)) = (mhz.iter().min(), mhz.iter().max()) {
            out += &format!("cpu {f}: {min}-{max} MHz\n");
        }
    }
    // Wie oft und wie lange hat die Hitze den Prozessor seit dem Start gebremst?
    for f in ["core_throttle_count", "core_throttle_total_time_ms", "package_throttle_count", "package_throttle_total_time_ms"] {
        if let Some(n) = cores.iter().filter_map(|p| read(&p.join("thermal_throttle").join(f))?.parse::<u64>().ok()).max() {
            out += &format!("cpu {f}: {n}\n");
        }
    }
    for f in ["no_turbo", "max_perf_pct"] {
        if let Some(v) = read(&root.join("sys/devices/system/cpu/intel_pstate").join(f)) {
            out += &format!("intel_pstate {f}: {v}\n");
        }
    }
    for zone in children(&root.join("sys/class/thermal")) {
        let Some(t) = read(&zone.join("temp")).and_then(|t| t.parse::<i64>().ok()) else { continue };
        out += &format!("{}: {} °C\n", read(&zone.join("type")).unwrap_or_else(|| name(&zone)), t / 1000);
    }
    for fan in children(&root.join("sys/class/hwmon")).iter().flat_map(|d| children(d)) {
        let f = name(&fan);
        if f.starts_with("fan") && f.ends_with("_input") {
            out += &format!("{f}: {} rpm\n", read(&fan).unwrap_or_default());
        }
    }
    // Intel-Grafik (i915); bei „throttle_reason_status: 1“ nennen die übrigen mit 1 den Grund
    for card in children(&root.join("sys/class/drm")) {
        for gt in children(&card.join("gt")) {
            for f in children(&gt) {
                let n = name(&f);
                if n.starts_with("throttle_reason_") || ["rps_act_freq_mhz", "rps_cur_freq_mhz", "rps_max_freq_mhz"].contains(&n.as_str()) {
                    out += &format!("{} {} {n}: {}\n", name(&card), name(&gt), read(&f).unwrap_or_default());
                }
            }
        }
    }
    out
}

/// Zweites Bild von `top -b` (das erste zählt seit dem Start): Kopfzeilen und die zwölf fleißigsten
/// Programme, nur Anteil und Name, ohne Benutzer und Aufrufzeile.
fn busiest(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().rposition(|l| l.starts_with("top - ")).unwrap_or(0);
    let mut out = String::new();
    let mut rows = lines[start..].iter();
    for l in rows.by_ref().take_while(|l| !l.trim_start().starts_with("PID ")) {
        if l.starts_with("%Cpu") || l.starts_with("MiB") {
            out += &format!("{l}\n");
        }
    }
    for l in rows.take(12) {
        // PID USER PR NI VIRT RES SHR S %CPU %MEM TIME+ COMMAND
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() >= 12 {
            out += &format!("{:>6} % CPU {:>5} % RAM  {}\n", f[8], f[9], f[11..].join(" "));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_throttled_laptop_shows_up_in_the_report() {
        let root = std::env::temp_dir().join(format!("nocta-heat-{}", std::process::id()));
        let put = |f: &str, v: &str| {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("{v}\n")).unwrap();
        };
        put("sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", "400000");
        put("sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq", "412000");
        put("sys/devices/system/cpu/cpu1/thermal_throttle/package_throttle_count", "73");
        put("sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq", "9900000");
        put("sys/class/thermal/thermal_zone0/type", "x86_pkg_temp");
        put("sys/class/thermal/thermal_zone0/temp", "97500");
        put("sys/class/drm/card1/gt/gt0/throttle_reason_prochot", "1");
        put("sys/class/drm/card1/gt/gt0/rps_act_freq_mhz", "100");
        let t = sensors(&root);
        for want in ["cpu scaling_cur_freq: 400-412 MHz", "package_throttle_count: 73", "x86_pkg_temp: 97 °C"] {
            assert!(t.contains(want), "{want} fehlt in {t}");
        }
        assert!(t.contains("card1 gt0 throttle_reason_prochot: 1") && t.contains("card1 gt0 rps_act_freq_mhz: 100"), "{t}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn processor_temperature_comes_from_the_processor() {
        let root = std::env::temp_dir().join(format!("nocta-cputemp-{}", std::process::id()));
        let put = |f: &str, v: &str| {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, format!("{v}\n")).unwrap();
        };
        // SSD und Mainboard zählen nicht
        put("sys/class/hwmon/hwmon0/name", "nvme");
        put("sys/class/hwmon/hwmon0/temp1_input", "41000");
        put("sys/class/thermal/thermal_zone0/type", "acpitz");
        put("sys/class/thermal/thermal_zone0/temp", "16800");
        assert_eq!(cpu_celsius(&root), None);
        put("sys/class/thermal/thermal_zone1/type", "x86_pkg_temp");
        put("sys/class/thermal/thermal_zone1/temp", "50000");
        assert_eq!(cpu_celsius(&root), Some(50));
        // Framework 12: Intel
        put("sys/class/hwmon/hwmon3/name", "coretemp");
        put("sys/class/hwmon/hwmon3/temp2_label", "Core 0");
        put("sys/class/hwmon/hwmon3/temp2_input", "71000");
        assert_eq!(cpu_celsius(&root), Some(71));
        put("sys/class/hwmon/hwmon3/temp1_label", "Package id 0");
        put("sys/class/hwmon/hwmon3/temp1_input", "73000");
        assert_eq!(cpu_celsius(&root), Some(73));
        // Ryzen: Tctl, einzelne Chiplets (Tccd) nicht
        put("sys/class/hwmon/hwmon2/name", "k10temp");
        put("sys/class/hwmon/hwmon2/temp1_label", "Tctl");
        put("sys/class/hwmon/hwmon2/temp1_input", "62625");
        put("sys/class/hwmon/hwmon2/temp3_label", "Tccd1");
        put("sys/class/hwmon/hwmon2/temp3_input", "48000");
        assert_eq!(cpu_celsius(&root), Some(63));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn busiest_takes_the_second_picture_without_user_names() {
        let frame = |cpu: &str, cmd: &str| {
            format!(
                "top - 15:53:35 up 1 min, 1 user\nTasks: 2 total\n%Cpu(s): {cpu} us\nMiB Mem : 1 total\n\n    PID USER      PR  NI    VIRT    RES    SHR S  %CPU  %MEM     TIME+ COMMAND\n    812 nutzer    20   0   10000   2000   1000 R  {cpu}   1.2   0:01.00 {cmd}\n"
            )
        };
        let t = busiest(&(frame("3.0", "alt") + "\n" + &frame("98.5", "Web Content")));
        assert!(t.contains("98.5 % CPU") && t.contains("Web Content"), "{t}");
        assert!(!t.contains("alt") && !t.contains("nutzer"), "{t}");
    }
}
