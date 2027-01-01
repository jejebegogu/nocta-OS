//! Fehlerbericht (Einstellungen → System, `nocta-ctl report`): sammelt in einer Textdatei, was zum
//! Suchen von Rucklern und Grafikfehlern nötig ist. Es wird nichts verschickt.
//!
//! Bewusst sparsam: aus den Protokollen nur Zeilen des Compositors und Kernelzeilen zu Grafik, USB
//! und Eingabe, dazu das WLAN; Benutzername, Rechnername, Seriennummern, Netzadressen, Netznamen und
//! Passwörter bleiben draußen.

use nocta_i18n::{pick, tf, tr};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Kernelzeilen, die bei Rucklern helfen (klein geschrieben verglichen)
const KERNEL: [&str; 21] = [
    "nvrm",
    "nvidia",
    "xid",
    "drm",
    "usb",
    "hid",
    "logitech",
    "input:",
    "hung",
    "lockup",
    "stall",
    "clocksource",
    "tsc",
    "mce",
    "throttl",
    "out of memory",
    // Zuklappen und Bereitschaft (D-159)
    "pm: ",
    "suspend",
    "systemd-logind",
    "systemd-sleep",
    "failed to put system to sleep",
];

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).stdin(std::process::Stdio::null()).output().ok()?;
    let t = String::from_utf8_lossy(&o.stdout).trim_end().to_string();
    (o.status.success() && !t.is_empty()).then_some(t)
}

/// Farbcodes (ESC [ … Buchstabe) entfernen
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Zeilen des Compositors aus dem Sitzungsprotokoll (dort landen auch Ausgaben aller Apps)
fn session_lines(text: &str) -> Vec<String> {
    let lines: Vec<String> = text
        .lines()
        .map(strip_ansi)
        // Kürzel enthalten eigene Befehle des Nutzers
        .filter(|l| {
            ["nocta_compositor", "nocta-compositor", "smithay", "nocta-gpu-wach"].iter().any(|k| l.contains(k)) && !l.contains("Kürzel")
        })
        .collect();
    // Anfang (Treiber, Bildschirme, Geräte) und Ende (jüngste Aussetzer)
    let n = lines.len();
    if n <= 500 {
        return lines;
    }
    let mut v = lines[..200].to_vec();
    v.push(tf!("… {} Zeilen ausgelassen …", "… {} lines left out …", n - 500));
    v.extend_from_slice(&lines[n - 300..]);
    v
}

/// Absturzberichte der Windows-Schicht (nocta-pe, crash.rs), die jüngsten zuerst
fn windows_crashes(dir: &Path) -> String {
    let mut files = children(dir);
    files.retain(|p| p.extension().is_some_and(|x| x == "txt"));
    files.sort();
    files.iter().rev().take(3).filter_map(|p| std::fs::read_to_string(p).ok()).collect::<Vec<_>>().join("\n")
}

fn kernel_lines(text: &str) -> Vec<String> {
    let mut v: Vec<String> = text
        .lines()
        .filter(|l| {
            let l = l.to_lowercase();
            KERNEL.iter().any(|k| l.contains(k)) && !l.contains("serialnumber:") && !l.contains("uuid") && !l.contains("of user")
        })
        .map(str::to_string)
        .collect();
    if v.len() > 600 {
        v.drain(..v.len() - 600);
    }
    v
}

/// Knackender Ton (D-195): Hat PipeWire Echtzeit-Vorrang, wie groß ist der Puffer (QUANT), wer verpasst
/// seinen Einsatz (ERR)? pw-top misst zwischen zwei Bildern, das erste ist immer leer.
fn sound() -> String {
    // Die Tonfäden heißen data-loop (je nach Programm mit Vorsatz); FF oder RR mit Zahl heißt Vorrang
    let threads = run("ps", &["-eLo", "pid=,comm=,cls=,rtprio="]).unwrap_or_default();
    let mut out: String = threads.lines().filter(|l| l.contains("data-loop") || l.contains("pipewire")).map(|l| format!("{l}\n")).collect();
    out += &run("timeout", &["8", "pw-top", "-b", "-n", "3"]).map(|t| last_frame(&t)).unwrap_or_default();
    // Gilt der eigene Puffer schon? Neue Vorgaben liest PipeWire erst beim nächsten Start
    let settings = run("timeout", &["5", "pw-metadata", "-n", "settings"]).unwrap_or_default();
    out += &settings.lines().filter(|l| l.contains("quantum") || l.contains("rate")).map(|l| format!("{l}\n")).collect::<String>();
    let graph = crate::audio::parse_dump(&run("timeout", &["5", "pw-dump"]).unwrap_or_default());
    out + &volume_lines(&graph, |id| crate::audio::volume(&id.to_string()).map(|v| (v.level, v.muted)))
}

/// Lautstärke je Gerät (`*` = Standard) und App. Über 100 % übersteuert laute Musik, und das klingt
/// wie ein Aussetzer, ohne dass jemand seinen Einsatz verpasst. Die Skala ist kubisch.
fn volume_lines(g: &crate::audio::Graph, level: impl Fn(u32) -> Option<(f32, bool)>) -> String {
    let line = |n: &crate::audio::Node, kind: &str| {
        let vol = level(n.id).map_or("?".into(), |(v, muted)| {
            let db = if v > 0.0 { format!("{:+.1} dB", 60.0 * v.log10()) } else { "-inf dB".into() };
            format!("{:.0} % ({db}){}", v * 100.0, if muted { " MUTED" } else { "" })
        });
        format!("{kind} {}: {vol}\n", n.label)
    };
    let sinks = g.sinks.iter().map(|n| line(n, if g.default_sink.as_ref() == Some(&n.name) { "sink *" } else { "sink" }));
    sinks.chain(g.streams.iter().map(|n| line(n, "app"))).collect()
}

/// Letztes Bild von `pw-top -b`; jedes beginnt mit der Kopfzeile
fn last_frame(text: &str) -> String {
    let head = text.lines().enumerate().filter(|(_, l)| l.contains("QUANT")).last().map_or(0, |(i, _)| i);
    text.lines().skip(head).map(|l| format!("{l}\n")).collect()
}

/// Netzadressen der Form aa:bb:cc:dd:ee:ff unkenntlich machen
fn mask_macs(line: &str) -> String {
    let b = line.as_bytes();
    let is_mac = |i: usize| i + 17 <= b.len() && (0..17).all(|k| if k % 3 == 2 { b[i + k] == b':' } else { b[i + k].is_ascii_hexdigit() });
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        if is_mac(i) {
            out.extend_from_slice(b"XX:XX:XX:XX:XX:XX");
            i += 17;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn anonymize(text: &str, home: &str, host: &str) -> String {
    let user = home.rsplit('/').next().unwrap_or("");
    text.lines()
        .map(|l| {
            let mut l = mask_macs(l);
            if home.len() > 1 {
                l = l.replace(home, "~");
            }
            // Sehr kurze Namen würden mitten in Wörtern ersetzt
            for (name, by) in [(user, "NUTZER"), (host, "RECHNER")] {
                if name.len() >= 4 && name != "nocta" {
                    l = l.replace(name, by);
                }
            }
            l + "\n"
        })
        .collect()
}

/// Wer zeichnet das Bild? `stats` ist die Antwort der Compositor-IPC.
pub fn graphics_line(stats: &Value) -> String {
    let r = stats["renderer"].as_str().unwrap_or("");
    let low = r.to_lowercase();
    if stats["frames"].is_null() {
        tr("unbekannt (Compositor antwortet nicht)").into()
    } else if r.is_empty() {
        tr("unbekannt (keine Auskunft von der Grafik)").into()
    } else if low.contains("llvmpipe") || low.contains("softpipe") || low.contains("swrast") {
        tf!(
            "ACHTUNG, ohne Grafikkarte: Der Prozessor zeichnet alles ({r})",
            "WARNING, no graphics card: the processor draws everything ({r})"
        )
    } else {
        tf!("Grafikkarte zeichnet: {r}", "Graphics card draws: {r}")
    }
}

/// Steam-Bibliotheken des Nutzers (auch auf anderen Platten, laut libraryfolders.vdf)
pub(crate) fn steam_libraries(home: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    for root in [".local/share/Steam", ".steam/steam", ".steam/debian-installation", ".var/app/com.valvesoftware.Steam/.local/share/Steam"]
    {
        let root = home.join(root);
        let vdf = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
        let listed = vdf.lines().filter_map(|l| l.trim().strip_prefix("\"path\"")).map(|p| PathBuf::from(p.trim().trim_matches('"')));
        for p in std::iter::once(root.clone()).chain(listed) {
            if let Ok(p) = p.canonicalize() {
                if !v.contains(&p) {
                    v.push(p);
                }
            }
        }
    }
    v
}

/// Zeilen aus Protokollen und Absturzberichten der Unreal Engine, die einen Hänger erklären
fn game_line(l: &str) -> bool {
    let l = l.to_lowercase();
    [
        "error",
        "fatal",
        "hang",
        "hung",
        "timeout",
        "timed out",
        "device",
        "driver",
        "adapter",
        "d3d12",
        "streamline",
        "dlss",
        "crashtype",
        "engineversion",
    ]
    .iter()
    .any(|k| l.contains(k))
        && !["token", "ticket", "password", "account", "steamid", "userid", "loginid", "http"].iter().any(|k| l.contains(k))
}

/// Aufruflisten der Threads, die bei einem Hänger der Unreal Engine zählen: Zeichnen, Spiel und alles, was
/// gerade im Grafiktreiber oder in DLSS steckt. Der Threadname steht im Bericht erst nach der Liste.
fn stuck_threads(xml: &str) -> String {
    let tag = |t: &str, name: &str| -> Option<String> {
        let rest = t.split_once(&format!("<{name}>"))?.1;
        Some(rest.split_once(&format!("</{name}>"))?.0.trim().to_string())
    };
    let mut out = String::new();
    for t in xml.split("<Thread>").skip(1) {
        let t = t.split("</Thread>").next().unwrap_or("");
        let (name, stack) = (tag(t, "ThreadName").unwrap_or_default(), tag(t, "CallStack").unwrap_or_default());
        let known = ["GameThread", "RenderThread", "RHIThread", "RHISubmission", "RHIInterrupt"].iter().any(|k| name.contains(k));
        if known || ["nvngx", "d3d12", "sl.", "winevulkan"].iter().any(|k| stack.contains(k)) {
            out += &format!("Thread {name}\n");
            for l in stack.lines().take(25) {
                out += &format!("  {}\n", l.trim().chars().take(200).collect::<String>());
            }
        }
    }
    out
}

/// Startoptionen eines Spiels aus den Steam-Einstellungen, damit klar ist, womit es lief
fn launch_options(root: &Path, app: &str) -> Option<String> {
    children(&root.join("userdata")).iter().find_map(|u| {
        let vdf = std::fs::read_to_string(u.join("config/localconfig.vdf")).ok()?;
        let mut lines = vdf.lines().map(str::trim);
        let key = format!("\"{app}\"");
        // Die Nummer steht in mehreren Listen; nur im Block des Spiels folgen die Optionen
        while lines.by_ref().any(|l| l == key) {
            let mut depth = 0;
            for l in lines.by_ref() {
                match l {
                    "{" => depth += 1,
                    "}" => depth -= 1,
                    _ => {
                        if let Some(o) = l.strip_prefix("\"LaunchOptions\"").filter(|_| depth == 1) {
                            return Some(o.trim().trim_matches('"').replace("\\\"", "\""));
                        }
                    }
                }
                if depth <= 0 {
                    break;
                }
            }
        }
        None
    })
}

fn children(p: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

/// Proton-Spiele, die in den letzten 24 Stunden etwas protokolliert haben: Proton-Fassung und die
/// jüngsten auffälligen Zeilen
fn games(home: &Path) -> String {
    let fresh = |p: &PathBuf| {
        let t = p.metadata().and_then(|m| m.modified()).ok()?;
        (t.elapsed().unwrap_or_default().as_secs() < 86_400).then_some((t, p.clone()))
    };
    let mut out = String::new();
    for data in steam_libraries(home).iter().flat_map(|l| children(&l.join("steamapps/compatdata"))) {
        let mut files = Vec::new();
        for app in children(&data.join("pfx/drive_c/users/steamuser/AppData/Local")) {
            files.extend(children(&app.join("Saved/Logs")).iter().filter_map(fresh));
            for crash in children(&app.join("Saved/Crashes")) {
                files.extend(
                    children(&crash).iter().filter(|p| p.extension().is_some_and(|e| e == "runtime-xml" || e == "log")).filter_map(fresh),
                );
            }
        }
        if files.is_empty() {
            continue;
        }
        files.sort();
        let version = std::fs::read_to_string(data.join("version")).unwrap_or_default();
        out += &tf!(
            "Steam-App {}, Proton {}\n",
            "Steam app {}, Proton {}\n",
            data.file_name().unwrap_or_default().to_string_lossy(),
            version.trim()
        );
        let app = data.file_name().unwrap_or_default().to_string_lossy();
        let options = steam_libraries(home).iter().find_map(|r| launch_options(r, &app));
        out += &tf!("Startoptionen: {}\n", "Launch options: {}\n", options.as_deref().unwrap_or("-"));
        for (_, p) in files.iter().rev().take(3) {
            let text = std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            let lines: Vec<&str> = text.lines().filter(|l| game_line(l)).collect();
            out += &format!("-- {}\n", p.file_name().unwrap_or_default().to_string_lossy());
            for l in &lines[lines.len().saturating_sub(60)..] {
                out += &l.chars().take(300).collect::<String>();
                out.push('\n');
            }
            out += &stuck_threads(&text);
        }
    }
    out
}

/// Alles, woran die Bereitschaft beim Zuklappen hängen kann: Deckelschalter, logind, Sperren
/// anderer Programme, letzter Fehlschlag des Kernels
fn power() -> String {
    let mut out = String::new();
    for p in children(Path::new("/proc/acpi/button/lid")) {
        out += &tf!(
            "Deckel laut ACPI: {}\n",
            "Lid according to ACPI: {}\n",
            std::fs::read_to_string(p.join("state")).unwrap_or_default().trim()
        );
    }
    let lid = crate::ipc_timeout(&json!({"cmd": "lid"}), 3000).unwrap_or_default();
    out += &tf!("Deckel laut Compositor: {lid}\n", "Lid according to compositor: {lid}\n");
    let mut args = vec!["get-property", "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager"];
    let props = ["HandleLidSwitch", "HandleLidSwitchExternalPower", "HandleLidSwitchDocked", "LidClosed", "Docked", "OnExternalPower"];
    args.extend(props);
    let values = run("busctl", &args).unwrap_or_default();
    for (k, v) in props.iter().zip(values.lines()) {
        out += &format!("logind {k}: {v}\n");
    }
    for f in ["state", "mem_sleep"] {
        out += &format!("/sys/power/{f}: {}\n", std::fs::read_to_string(Path::new("/sys/power").join(f)).unwrap_or_default().trim());
    }
    for f in ["success", "fail", "last_failed_dev", "last_failed_errno", "last_failed_step"] {
        let v = std::fs::read_to_string(Path::new("/sys/power/suspend_stats").join(f)).unwrap_or_default();
        out += &tf!("Bereitschaft {f}: {}\n", "Sleep {f}: {}\n", v.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    out += &run("systemd-inhibit", &["--list", "--no-pager"]).unwrap_or_default();
    out
}

/// IP-Adressen unkenntlich machen (IPv4 und IPv6), Uhrzeiten bleiben
fn mask_ips(line: &str) -> String {
    let word = |c: char| c.is_ascii_hexdigit() || c == ':' || c == '.';
    let (mut out, mut token) = (String::new(), String::new());
    for c in line.chars().map(Some).chain([None]) {
        if let Some(c) = c.filter(|c| word(*c)) {
            token.push(c);
            continue;
        }
        let end = token.trim_end_matches([':', '.']);
        let tail = token[end.len()..].to_string();
        out += if end.parse::<std::net::IpAddr>().is_ok() { "IP" } else { end };
        out += &tail;
        token.clear();
        out.extend(c);
    }
    out
}

/// Protokollzeilen zum WLAN ohne Netznamen und Adressen. `ssids` sind gespeicherte und sichtbare Netze.
fn wifi_lines(text: &str, ssids: &[String]) -> Vec<String> {
    let mut names: Vec<(usize, &String)> = ssids.iter().enumerate().filter(|(_, s)| !s.is_empty()).collect();
    names.sort_by_key(|(_, s)| std::cmp::Reverse(s.len())); // „Heim 5G“ vor „Heim“
    let mut v: Vec<String> = text
        .lines()
        .filter(|l| {
            let l = l.to_lowercase();
            ["wifi", "wlan", "wlp", "wlx", "wpa_supplicant", "supplicant", "iwlwifi", "cfg80211", "mt79", "rtw8", "ath1", "dhcp4", "dhcp6"]
                .iter()
                .any(|k| l.contains(k))
                || ["autoconnect", "auto-activat", "connectivity", "manager: networkmanager state", "sleep"].iter().any(|k| l.contains(k))
        })
        .filter(|l| !["psk", "password", "passphrase", "identity", "secret="].iter().any(|k| l.to_lowercase().contains(k)))
        .map(|l| {
            let mut l = l.to_string();
            for (i, name) in &names {
                // In Anführungszeichen immer; frei im Text nur, wenn der Name lang genug ist
                for q in ["'", "\""] {
                    l = l.replace(&format!("{q}{name}{q}"), &format!("{q}NETZ{}{q}", i + 1));
                }
                if name.chars().count() >= 4 {
                    l = l.replace(name.as_str(), &format!("NETZ{}", i + 1));
                }
            }
            mask_ips(&hide_quoted_ssid(&l))
        })
        .collect();
    let n = v.len();
    if n > 700 {
        v.drain(100..n - 600);
        v.insert(100, tf!("… {} Zeilen ausgelassen …", "… {} lines left out …", n - 700));
    }
    v
}

/// Auch Namen von Netzen, die nicht mehr in der Liste stehen: `SSID='…'`, `ssid '…'`, `ssid="…"`
fn hide_quoted_ssid(line: &str) -> String {
    let low = line.to_ascii_lowercase();
    let Some((start, q)) = ["ssid='", "ssid=\"", "ssid '", "ssid \"", "network '", "point '"]
        .iter()
        .filter_map(|k| low.find(k).map(|i| (i + k.len(), k.chars().last().unwrap())))
        .min()
    else {
        return line.to_string();
    };
    // Letztes Anführungszeichen der Zeile: Ein Name darf selbst eines enthalten
    match line[start..].rfind(q) {
        Some(_) if line[start..].starts_with("NETZ") => line.to_string(),
        Some(end) => format!("{}NETZ{}", &line[..start], &line[start + end..]),
        None => line[..start].to_string(),
    }
}

/// Zustand der WLAN-Karte und der gespeicherten Netze, ohne Namen und Passwörter
fn wifi_state(ssids: &[String]) -> String {
    let nmcli = |args: &[&str]| run("nmcli", args).unwrap_or_default();
    let mut out = nmcli(&["-t", "-f", "RUNNING,STATE,CONNECTIVITY,WIFI-HW,WIFI", "general"]) + "\n";
    out += &nmcli(&["-f", "DEVICE,TYPE,STATE", "device"]);
    // Fehlt IPv4 oder der DNS-Server, sind manche Seiten nicht zu finden, obwohl „verbunden“ dasteht
    let count = |f: &str, key: &str| nmcli(&["-t", "-f", f, "device", "show"]).lines().filter(|l| l.starts_with(key)).count();
    let (v4, v6) = (count("IP4", "IP4.ADDRESS"), count("IP6", "IP6.ADDRESS"));
    let dns = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let dns: Vec<&str> =
        dns.lines().filter_map(|l| l.strip_prefix("nameserver ")).map(|a| if a.contains(':') { "IPv6" } else { "IPv4" }).collect();
    out += &format!("\nIPv4-Adressen: {v4}, IPv6-Adressen: {v6} (mit lo), DNS-Server: {}\n", dns.join(" "));
    out.push('\n');
    out += &nmcli(&["-f", "IN-USE,SIGNAL,FREQ,RATE,SECURITY", "dev", "wifi", "list", "--rescan", "no"]);
    out.push('\n');
    // Gespeicherte Netze: automatisch verbinden, Vorrang, zuletzt benutzt
    for l in nmcli(&["-t", "-e", "no", "-f", "TYPE,AUTOCONNECT,AUTOCONNECT-PRIORITY,TIMESTAMP,NAME", "connection", "show"]).lines() {
        let f: Vec<&str> = l.splitn(5, ':').collect();
        if let ["802-11-wireless", auto, priority, time, name] = f[..] {
            let n = ssids.iter().position(|s| s == name).map_or("?".into(), |i| (i + 1).to_string());
            out += &format!("NETZ{n}: autoconnect={auto} priority={priority} timestamp={time}\n");
        }
    }
    out += &run("lspci", &["-k", "-d", "::0280"]).unwrap_or_default();
    out.push('\n');
    out += &run("rfkill", &["--noheadings", "--output", "TYPE,SOFT,HARD"]).unwrap_or_default();
    out
}

/// Namen aller gespeicherten und sichtbaren Netze, zum Unkenntlichmachen
fn ssids() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let saved = run("nmcli", &["-t", "-e", "no", "-f", "TYPE,NAME", "connection", "show"]).unwrap_or_default();
    v.extend(saved.lines().filter_map(|l| l.strip_prefix("802-11-wireless:")).map(str::to_string));
    v.extend(
        run("nmcli", &["-t", "-e", "no", "-f", "SSID", "dev", "wifi", "list", "--rescan", "no"])
            .unwrap_or_default()
            .lines()
            .map(str::to_string),
    );
    let mut seen = std::collections::HashSet::new();
    v.retain(|s| !s.is_empty() && seen.insert(s.clone()));
    v
}

/// Kurzauskunft für die Einstellungen: {"ok", "graphics", "software"}
pub fn status() -> Value {
    let stats = crate::ipc_timeout(&json!({"cmd": "stats"}), 3000).unwrap_or_default();
    let line = graphics_line(&stats);
    json!({"ok": true, "graphics": line, "software": line.starts_with("ACHTUNG") || line.starts_with("WARNING")})
}

/// Bericht schreiben; liefert den Pfad.
pub fn create() -> Result<PathBuf, String> {
    let stats = crate::ipc_timeout(&json!({"cmd": "stats"}), 3000).unwrap_or_default();
    let screens = crate::ipc_timeout(&json!({"cmd": "backend"}), 3000).unwrap_or_default();
    let now = chrono::Local::now();
    let mut t =
        tf!("Nocta-Fehlerbericht vom {}\n\n", "Nocta error report from {}\n\n", now.format(pick("%d.%m.%Y %H:%M:%S", "%Y-%m-%d %H:%M:%S")));
    t += &tf!("Grafik: {}\n", "Graphics: {}\n", graphics_line(&stats));
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let mut section = |title: &str, body: String| {
        t += &format!("\n== {title} ==\n{}\n", if body.trim().is_empty() { tr("(nichts)") } else { body.trim_end() });
    };
    let stalls = stats["stalls"].as_object().filter(|m| !m.is_empty()).map(|m| {
        m.iter().map(|(k, v)| tf!("{k}: {}×, längster {} ms\n", "{k}: {}×, longest {} ms\n", v["count"], v["worst_ms"])).collect::<String>()
    });
    section(tr("Aussetzer seit der Anmeldung"), stalls.unwrap_or_else(|| tr("keine gemessen").into()));
    section(tr("Bildschirme"), serde_json::to_string_pretty(&screens["screens"]).unwrap_or_default());
    section(
        tr("Vollbild auf"),
        stats["fullscreen_on"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
    );
    let mut sys = String::new();
    for (k, p) in
        [(tr("Kernel"), "/proc/sys/kernel/osrelease"), (tr("Mainboard"), "/sys/class/dmi/id/board_name"), (tr("Last"), "/proc/loadavg")]
    {
        sys += &format!("{k}: {}\n", read(p).trim());
    }
    if let Some(cpu) = read("/proc/cpuinfo").lines().find(|l| l.starts_with("model name")) {
        sys += &tf!("Prozessor: {}\n", "Processor: {}\n", cpu.split(':').nth(1).unwrap_or("").trim());
    }
    sys += &tf!("Paket: {}\n", "Package: {}\n", run("dpkg-query", &["-W", "nocta-desktop"]).unwrap_or_default());
    section(tr("System"), sys);
    section(
        tr("NVIDIA-Treiber"),
        format!(
            "{}\n{}",
            read("/proc/driver/nvidia/version"),
            run("nvidia-smi", &["--query-gpu=name,driver_version,pstate,temperature.gpu,utilization.gpu,memory.used", "--format=csv"])
                .unwrap_or_default()
        ),
    );
    section(tr("Ton"), sound());
    section(tr("Grafikkarten"), run("lspci", &["-k", "-d", "::03xx"]).unwrap_or_default());
    section(tr("USB-Geräte"), run("lsusb", &[]).unwrap_or_default() + "\n" + &run("lsusb", &["-t"]).unwrap_or_default());
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/state")).join("nocta");
    for (title, f) in [(tr("Sitzungsprotokoll"), "session.log"), (tr("Sitzungsprotokoll davor"), "session.log.1")] {
        // Apps schreiben beliebige Bytes hinein
        let text = std::fs::read(state.join(f)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        section(title, session_lines(&text).join("\n"));
    }
    section(tr("Deckel und Bereitschaft"), power());
    section(tr("Stromverbrauch"), crate::power::report());
    section(tr("Tempo und Hitze"), crate::heat::report());
    // Das Kernelprotokoll darf nur der Verwalter lesen: ohne Recht fragt polkit einmal nach dem Passwort
    let j = [
        "-b",
        "--no-pager",
        "--no-hostname",
        "-o",
        "short-precise",
        "_TRANSPORT=kernel",
        "+",
        "_SYSTEMD_UNIT=systemd-logind.service",
        "+",
        "_SYSTEMD_UNIT=systemd-suspend.service",
        "+",
        "_SYSTEMD_UNIT=NetworkManager.service",
        "+",
        "_SYSTEMD_UNIT=wpa_supplicant.service",
    ];
    let kernel = run("journalctl", &j).filter(|t| t.lines().count() > 5).or_else(|| {
        let mut a = vec!["journalctl"];
        a.extend_from_slice(&j);
        run("pkexec", &a)
    });
    section(
        tr("Kernel (Grafik, USB, Eingabe, Bereitschaft)"),
        match &kernel {
            Some(k) => kernel_lines(k).join("\n"),
            None => tr("nicht lesbar (Passwortabfrage abgebrochen?)").into(),
        },
    );
    let names = ssids();
    let log = kernel.map_or_else(|| tr("nicht lesbar (Passwortabfrage abgebrochen?)").into(), |k| wifi_lines(&k, &names).join("\n"));
    section(tr("WLAN"), format!("{}\n\n{log}", wifi_state(&names).trim_end()));
    section(tr("Proton-Spiele (letzte 24 Stunden)"), games(&home()));
    section(tr("Abgestürzte Windows-Programme"), windows_crashes(&state.join("windows")));
    let host = read("/etc/hostname");
    let text = anonymize(&t, &home().to_string_lossy(), host.trim());
    let path = crate::savedirs::dir("reports")?.join(tf!(
        "nocta-fehlerbericht-{}.txt",
        "nocta-error-report-{}.txt",
        now.format("%Y-%m-%d-%H%M%S")
    ));
    write(&path, &text)?;
    Ok(path)
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| tf!("{} nicht schreibbar: {e}", "{} not writable: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_logs_keep_the_hang_and_drop_accounts() {
        let home = std::env::temp_dir().join(format!("nocta-bericht-{}", std::process::id()));
        let lib = home.join("platte");
        let data = lib.join("steamapps/compatdata/1783560");
        let logs = data.join("pfx/drive_c/users/steamuser/AppData/Local/Spiel/Saved/Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let steam = home.join(".local/share/Steam/steamapps");
        std::fs::create_dir_all(&steam).unwrap();
        std::fs::write(steam.join("libraryfolders.vdf"), format!("\"path\"\t\t\"{}\"\n", lib.display())).unwrap();
        std::fs::write(data.join("version"), "10.0-3\n").unwrap();
        std::fs::write(logs.join("Spiel.log"), "Hang detected on RenderThread\nError: steamid 7656\nLogInit: Hallo\n").unwrap();
        let crash = data.join("pfx/drive_c/users/steamuser/AppData/Local/Spiel/Saved/Crashes/UECC-1");
        std::fs::create_dir_all(&crash).unwrap();
        let thread =
            |name: &str, stack: &str| format!("<Thread>\n<CallStack>{stack}</CallStack>\n<ThreadName>{name}</ThreadName>\n</Thread>\n");
        let xml = thread("RenderThread 0", "ntdll 0x1 + 2\nSpiel 0x3 + 4")
            + &thread("Worker 7", "d3d12core 0x5 + 6\nnvngx_dlss 0x7 + 8")
            + &thread("Worker 8", "Spiel 0x9 + a");
        std::fs::write(crash.join("CrashContext.runtime-xml"), xml).unwrap();
        let user = home.join(".local/share/Steam/userdata/7656/config");
        std::fs::create_dir_all(&user).unwrap();
        let vdf = "\"Tools\"\n{\n\"1783560\"\n{\n\"x\" \"1\"\n}\n}\n\"apps\"\n{\n\"5\"\n{\n\"LaunchOptions\"\t\t\"falsch\"\n}\n\"1783560\"\n{\n\"cloud\"\n{\n\"a\" \"b\"\n}\n\"LaunchOptions\"\t\t\"A=1 %command%\"\n}\n}\n";
        std::fs::write(user.join("localconfig.vdf"), vdf).unwrap();
        let g = games(&home);
        std::fs::remove_dir_all(&home).unwrap();
        assert!(g.contains("Steam-App 1783560, Proton 10.0-3") && g.contains("Hang detected on RenderThread"), "{g}");
        assert!(g.contains("Startoptionen: A=1 %command%"), "{g}");
        assert!(g.contains("Thread RenderThread 0\n  ntdll 0x1 + 2") && g.contains("Thread Worker 7\n  d3d12core"), "{g}");
        assert!(!g.contains("Worker 8"), "{g}");
        assert!(!g.contains("7656") && !g.contains("Hallo"), "{g}");
    }

    #[test]
    fn report_takes_the_latest_windows_crashes() {
        let d = std::env::temp_dir().join(format!("nocta-crash-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for (n, t) in [("1-a.exe.txt", "eins"), ("2-a.exe.txt", "zwei"), ("3-a.exe.txt", "drei"), ("4-a.exe.txt", "vier"), ("5.tmp", "x")] {
            std::fs::write(d.join(n), t).unwrap();
        }
        let s = windows_crashes(&d);
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(s, "vier\ndrei\nzwei");
    }

    #[test]
    fn report_keeps_only_compositor_lines_without_colors() {
        let log = "\x1b[2m2026\x1b[0m \x1b[33m WARN\x1b[0m nocta_compositor::watchdog: RUCKLER x\nirgendeine App: geheimer Text\n";
        assert_eq!(session_lines(log), ["2026  WARN nocta_compositor::watchdog: RUCKLER x"]);
        let long: String = (0..900).map(|i| format!("nocta_compositor: {i}\n")).collect();
        let l = session_lines(&long);
        assert_eq!(l.len(), 501);
        assert!(l[0].ends_with(": 0") && l[500].ends_with(": 899"));
    }

    #[test]
    fn report_hides_names_addresses_and_serials() {
        let t = anonymize("/home/erika/x erika büro-pc 0a:1B:2c:3d:4e:5f ä", "/home/erika", "büro-pc");
        assert_eq!(t, "~/x NUTZER RECHNER XX:XX:XX:XX:XX:XX ä\n");
        let k = kernel_lines("usb 1-2: SerialNumber: ABC\nusb 1-2: USB disconnect\nwlan0: verbunden mit Heimnetz\nNVRM: Xid 79");
        assert_eq!(k, ["usb 1-2: USB disconnect", "NVRM: Xid 79"]);
    }

    #[test]
    fn report_shows_wifi_trouble_without_names() {
        let log =
            "Dec 26 16:05:01.5 NetworkManager[7]: <info> device (wlp0s20f3): Activation: (wifi) access point 'Heim 5G' has security\n\
                   Dec 26 16:05:02.1 wpa_supplicant[8]: wlp0s20f3: Trying to associate with SSID 'Max's Handy'\n\
                   Dec 26 16:05:03.1 NetworkManager[7]: <info> dhcp4 (wlp0s20f3): state changed new lease, address=192.168.178.23\n\
                   Dec 26 16:05:04.1 NetworkManager[7]: <info> policy: wifi auto-activating Heim, via fe80::1a2b.\n\
                   Dec 26 16:05:05.1 NetworkManager[7]: wifi psk=geheim\nirgendwas";
        let v = wifi_lines(log, &["Heim".into(), "Heim 5G".into()]);
        assert_eq!(v.len(), 4, "{v:?}");
        assert!(v[0].ends_with("access point 'NETZ2' has security") && v[0].starts_with("Dec 26 16:05:01.5"), "{v:?}");
        assert!(v[1].ends_with("SSID 'NETZ'"), "{v:?}");
        assert!(v[2].ends_with("address=IP"), "{v:?}");
        assert!(v[3].ends_with("auto-activating NETZ1, via IP."), "{v:?}");
    }

    #[test]
    fn report_shows_volumes_above_full() {
        use crate::audio::{Graph, Node};
        let n = |id, name: &str| Node { id, name: name.into(), label: name.into(), icon: String::new(), origin: Default::default() };
        let g = Graph {
            sinks: vec![n(1, "hdmi"), n(2, "kabel")],
            streams: vec![n(3, "Spotify"), n(4, "Spiel")],
            default_sink: Some("kabel".into()),
            ..Default::default()
        };
        let t = volume_lines(&g, |id| [None, Some((0.0, true)), Some((1.0, false)), Some((1.5, false)), None][id as usize]);
        assert_eq!(t, "sink hdmi: 0 % (-inf dB) MUTED\nsink * kabel: 100 % (+0.0 dB)\napp Spotify: 150 % (+10.6 dB)\napp Spiel: ?\n");
    }

    #[test]
    fn report_keeps_the_last_sound_measurement() {
        let t = "S ID QUANT RATE ERR NAME\nS 45 0 0 0 probe\nS ID QUANT RATE ERR NAME\nR 45 256 48000 13 spiel\n";
        assert_eq!(last_frame(t), "S ID QUANT RATE ERR NAME\nR 45 256 48000 13 spiel\n");
        assert_eq!(last_frame(""), "");
    }

    #[test]
    fn report_names_software_rendering() {
        assert!(graphics_line(&json!({"frames": 1, "renderer": "llvmpipe (LLVM 19)"})).starts_with("ACHTUNG"));
        assert!(
            graphics_line(&json!({"frames": 1, "renderer": "NVIDIA GeForce RTX 5070 Ti/PCIe/SSE2"})).starts_with("Grafikkarte zeichnet")
        );
        assert!(graphics_line(&Value::Null).starts_with("unbekannt"));
    }
}
