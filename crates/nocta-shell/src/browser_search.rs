//! Suchmaschine von Umbra (Einstellungen → Browser, `nocta-ctl browser search`, D-154).
//!
//! Einzige Wahrheit ist Umbras eigenes Profil (`~/.config/umbra/Default/Preferences`): Was der Nutzer
//! im Browser selbst umstellt, steht auch hier. Chromium überschreibt die Datei beim Beenden, deshalb
//! wird nur bei geschlossenem Browser geschrieben; auf Wunsch startet Umbra dafür kurz neu.

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Sichtbarer Name der eigenen Suche, einzige Stelle: packaging/umbra-suche/name
const OWN_NAME: &str = include_str!("../../../packaging/umbra-suche/name");
/// Kennung der eigenen Suche in Umbra; steht auch in system/overlay/usr/bin/umbra
const OWN_GUID: &str = "6e6f6374-6100-4000-8000-756d77686174";
/// Nummer der eigenen Suche. In Umbras Auswahl stehen nur Suchmaschinen mit Nummer; Chromiums eigene gehen
/// bis in die Hunderte.
const OWN_NUMBER: u32 = 9001;
/// Port wie in umbra-suche.socket
const OWN_BASE: &str = "http://127.0.0.1:8377";
const SERVER: &str = "/usr/lib/nocta/umbra-suche/server.py";
const DEFAULTS: &str = "/usr/share/nocta/umbra/preferences.json";

struct Engine {
    id: &'static str,
    name: &'static str,
    keyword: &'static str,
    url: String,
    suggest: String,
    icon: String,
    /// Nummer in Chromiums eingebauter Liste oder `OWN_NUMBER`
    prepopulate: u32,
}

impl Engine {
    fn guid(&self) -> String {
        match self.prepopulate {
            OWN_NUMBER => OWN_GUID.into(),
            n => format!("485bf7d3-0215-45af-87dc-538868{n:06}"),
        }
    }

    fn data(&self) -> Value {
        json!({
            "short_name": self.name,
            "keyword": self.keyword,
            "url": self.url,
            "suggestions_url": self.suggest,
            "favicon_url": self.icon,
            "input_encodings": ["UTF-8"],
            "prepopulate_id": self.prepopulate,
            "synced_guid": self.guid(),
            "safe_for_autoreplace": self.prepopulate != OWN_NUMBER,
        })
    }
}

fn engines() -> Vec<Engine> {
    let web = |id, name, keyword, prepopulate, url: &str, suggest: &str, icon: &str| Engine {
        id,
        name,
        keyword,
        url: url.into(),
        suggest: suggest.into(),
        icon: icon.into(),
        prepopulate,
    };
    vec![
        // Kürzel nicht „um“: Das ist ein deutsches Wort, und „um …“ würde in der Adressleiste umschalten
        web(
            "own",
            OWN_NAME.trim(),
            "umwhat",
            OWN_NUMBER,
            &format!("{OWN_BASE}/search?q={{searchTerms}}"),
            &format!("{OWN_BASE}/autocompleter?q={{searchTerms}}"),
            &format!("{OWN_BASE}/favicon.ico"),
        ),
        web(
            "duckduckgo",
            "DuckDuckGo",
            "duckduckgo.com",
            92,
            "https://duckduckgo.com/?q={searchTerms}",
            "https://duckduckgo.com/ac/?q={searchTerms}&type=list",
            "https://duckduckgo.com/favicon.ico",
        ),
        web("google", "Google", "google.com", 1, "https://www.google.com/search?q={searchTerms}", "", "https://www.google.com/favicon.ico"),
        web("bing", "Microsoft Bing", "bing.com", 3, "https://www.bing.com/search?q={searchTerms}", "", "https://www.bing.com/favicon.ico"),
    ]
}

pub(crate) fn profile() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("umbra")
}

fn server() -> PathBuf {
    std::env::var_os("UMBRA_SUCHE_SERVER").map_or_else(|| SERVER.into(), PathBuf::from)
}

fn prefs_path(profile: &Path) -> PathBuf {
    profile.join("Default/Preferences")
}

/// Einstellungen des Profils; gibt es noch keins, die Vorgaben für den ersten Start
fn read(profile: &Path) -> Result<Value, String> {
    let path = prefs_path(profile);
    let source = if path.exists() { path } else { std::env::var_os("UMBRA_VORGABEN").map_or_else(|| DEFAULTS.into(), PathBuf::from) };
    let text = std::fs::read_to_string(&source).map_err(|e| format!("{}: {e}", source.display()))?;
    serde_json::from_str::<Value>(&text)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| tr("Die Einstellungen von Umbra sind nicht lesbar").to_string())
}

/// Prozess, der das Profil offen hält. Chromium legt dafür den Verweis `SingletonLock` → „rechner-pid“ an.
fn running(profile: &Path) -> Option<u32> {
    let target = std::fs::read_link(profile.join("SingletonLock")).ok()?;
    let pid: u32 = target.to_str()?.rsplit('-').next()?.parse().ok()?;
    // Nach einem Absturz bleibt der Verweis liegen, und die Nummer kann inzwischen jemand anderem gehören
    let args = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let dir = profile.to_str()?.as_bytes();
    args.windows(dir.len()).any(|w| w == dir).then_some(pid)
}

fn state(profile: &Path) -> Result<Value, String> {
    let prefs = read(profile)?;
    let data = &prefs["default_search_provider_data"]["template_url_data"];
    let guid = data["synced_guid"].as_str().unwrap_or_default();
    let own = server().exists();
    let list = engines();
    let current = list.iter().find(|e| e.guid() == guid);
    Ok(json!({
        "ok": true,
        "current": current.map_or("other", |e| e.id),
        "current_name": current.map(|e| e.name).or(data["short_name"].as_str()).unwrap_or_default(),
        "own_name": OWN_NAME.trim(),
        "running": running(profile).is_some(),
        "options": list.iter().filter(|e| own || e.id != "own").map(|e| json!({"value": e.id, "label": e.name})).collect::<Vec<_>>(),
        "settings_url": if own { format!("{OWN_BASE}/preferences") } else { String::new() },
    }))
}

/// Suchmaschine ins Profil schreiben; der Browser muss dafür zu sein
fn write(profile: &Path, engine: &Engine) -> Result<(), String> {
    let mut prefs = read(profile)?;
    prefs["default_search_provider_data"] = json!({"template_url_data": engine.data()});
    save(profile, &prefs)
}

fn save(profile: &Path, prefs: &Value) -> Result<(), String> {
    let path = prefs_path(profile);
    let dir = path.parent().unwrap_or(profile);
    let private = |p: &Path, mode| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode))
    };
    let tmp = path.with_extension("nocta");
    std::fs::create_dir_all(dir)
        .and_then(|()| private(profile, 0o700))
        .and_then(|()| std::fs::write(&tmp, prefs.to_string()))
        .and_then(|()| private(&tmp, 0o600))
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Profile von vor D-198: Laufende Videos dürfen beim Tabwechsel ohne Nachfrage herausspringen. Steht dort schon
/// etwas, hat der Nutzer in Umbra selbst gewählt.
fn allow_floating_videos(profile: &Path) -> Result<(), String> {
    const NAME: &str = "auto_picture_in_picture";
    if !prefs_path(profile).exists() || running(profile).is_some() {
        return Ok(());
    }
    let mut prefs = read(profile)?;
    if !prefs["profile"]["default_content_setting_values"][NAME].is_null() {
        return Ok(());
    }
    prefs["profile"]["default_content_setting_values"][NAME] = json!(1);
    save(profile, &prefs)
}

/// Umbra beenden, ohne Tabs zu verlieren: Chromium schreibt Änderungen an der Sitzung erst nach
/// 2,5 Sekunden auf die Platte und holt das bei SIGTERM nicht nach.
fn close(profile: &Path, pid: u32) -> Result<(), String> {
    std::thread::sleep(Duration::from_secs(3));
    let _ = Command::new("kill").arg(pid.to_string()).status();
    let end = Instant::now() + Duration::from_secs(15);
    while running(profile).is_some() {
        if Instant::now() > end {
            return Err(tr("Umbra lässt sich gerade nicht schließen. Schließ es bitte selbst und versuch es nochmal.").into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn set(profile: &Path, id: &str, restart: bool) -> Result<Value, String> {
    let list = engines();
    let engine = list.iter().find(|e| e.id == id).ok_or_else(|| tf!("Unbekannte Suchmaschine: {id}", "Unknown search engine: {id}"))?;
    if id == "own" && !server().exists() {
        return Err(tr("Die eigene Suche ist nicht installiert. Sie kommt mit dem nächsten Update.").into());
    }
    let pid = running(profile);
    if pid.is_some() && !restart {
        return Ok(json!({"ok": false, "needs_restart": true, "error": tr("Umbra ist offen und muss dafür kurz neu starten")}));
    }
    if let Some(pid) = pid {
        close(profile, pid)?;
    }
    let written = write(profile, engine);
    // Auch nach einem Schreibfehler: Der Nutzer soll seine Tabs zurückbekommen
    if pid.is_some() {
        use std::os::unix::process::CommandExt;
        Command::new("umbra")
            .arg("--restore-last-session")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| tf!("Umbra startet nicht: {e}", "Umbra doesn't start: {e}"))?;
    }
    written?;
    Ok(json!({"ok": true}))
}

/// Eigene Suche in Umbras Auswahl eintragen (Umbras Einstellungen → Suchmaschine → Ändern). Der Aufruf kommt vor
/// jedem Start von /usr/bin/umbra. Eingetragen wird nur einmal je Fassung: Wer sie dort entfernt, wird sie los.
/// Vor dem allerersten Start gibt es Umbras Liste noch nicht, dann klappt es beim zweiten.
fn offer(profile: &Path) -> Result<Value, String> {
    let list = engines();
    let own = list.iter().find(|e| e.id == "own").ok_or("Die eigene Suche fehlt")?;
    let engine = own.data().to_string();
    let (table, done) = (profile.join("Default/Web Data"), profile.join("nocta-suche"));
    if !server().exists() || !table.exists() || std::fs::read_to_string(&done).is_ok_and(|t| t == engine) {
        return Ok(json!({"ok": true, "changed": false}));
    }
    if running(profile).is_some() {
        return Ok(json!({"ok": false, "error": tr("Umbra ist offen")}));
    }
    let out = Command::new("python3")
        .args(["-I", "-c", include_str!("browser_search.py")])
        .args([table.as_os_str(), engine.as_ref()])
        .output()
        .map_err(|e| format!("python3: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or(tr("Eintragen fehlgeschlagen")).to_string());
    }
    // Ist sie gerade gewählt, gilt der Eintrag im Profil und würde den in der Liste beim Start überschreiben
    if read(profile)?["default_search_provider_data"]["template_url_data"]["synced_guid"] == OWN_GUID {
        write(profile, own)?;
    }
    std::fs::write(&done, engine).map_err(|e| format!("{}: {e}", done.display()))?;
    Ok(json!({"ok": true, "changed": true}))
}

/// `nocta-ctl browser search [offer | set ID [restart]]`
pub fn command(args: &[&str]) -> Value {
    let profile = profile();
    let r = match args {
        [] => state(&profile),
        ["offer"] => allow_floating_videos(&profile).and_then(|()| offer(&profile)),
        ["set", id] => set(&profile, id, false),
        ["set", id, "restart"] => set(&profile, id, true),
        _ => Err(tr("Aufruf: nocta-ctl browser search [offer | set own|duckduckgo|google|bing [restart]]").into()),
    };
    r.unwrap_or_else(|e| json!({"ok": false, "error": e}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, prefs: &Value) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nocta-suche-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Default")).unwrap();
        std::fs::write(prefs_path(&dir), prefs.to_string()).unwrap();
        dir
    }

    #[test]
    fn switching_keeps_everything_else() {
        let dir = profile("wechsel", &json!({"bookmark_bar": {"show": true}, "extensions": {"x": 1.5}}));
        assert_eq!(state(&dir).unwrap()["current"], "other");
        for e in engines() {
            write(&dir, &e).unwrap();
            let s = state(&dir).unwrap();
            assert_eq!((s["current"].as_str(), s["current_name"].as_str()), (Some(e.id), Some(e.name)));
        }
        let prefs = read(&dir).unwrap();
        assert_eq!((&prefs["bookmark_bar"]["show"], &prefs["extensions"]["x"]), (&json!(true), &json!(1.5)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn broken_profile_is_left_alone() {
        let dir = profile("kaputt", &json!({}));
        std::fs::write(prefs_path(&dir), "{ halb").unwrap();
        assert!(write(&dir, &engines()[1]).is_err());
        assert_eq!(std::fs::read_to_string(prefs_path(&dir)).unwrap(), "{ halb");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn floating_videos_are_allowed_unless_chosen_otherwise() {
        for (old, new) in [(json!({}), 1), (json!({"auto_picture_in_picture": 2}), 2)] {
            let dir = profile("videos", &json!({"profile": {"name": "Ich", "default_content_setting_values": old}}));
            allow_floating_videos(&dir).unwrap();
            let p = &read(&dir).unwrap()["profile"];
            assert_eq!((&p["name"], &p["default_content_setting_values"]["auto_picture_in_picture"]), (&json!("Ich"), &json!(new)));
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn stale_lock_does_not_count_as_running() {
        let dir = profile("verweis", &json!({}));
        assert_eq!(running(&dir), None);
        // Eigener Prozess: Nummer gibt es, das Profil hat er aber nicht offen
        std::os::unix::fs::symlink(format!("pc-mit-strich-{}", std::process::id()), dir.join("SingletonLock")).unwrap();
        assert_eq!(running(&dir), None);
        let mut child =
            Command::new("sh").args(["-c", "echo; read x"]).arg(&dir).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        // Direkt nach dem Start ist /proc/PID/cmdline noch einen Moment leer: warten, bis sh wirklich läuft
        std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut [0]).unwrap();
        std::fs::remove_file(dir.join("SingletonLock")).unwrap();
        std::os::unix::fs::symlink(format!("pc-{}", child.id()), dir.join("SingletonLock")).unwrap();
        assert_eq!(running(&dir), Some(child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(running(&dir), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Kennung und Port stehen auch außerhalb von Rust
    #[test]
    fn matches_wrapper_socket_and_defaults() {
        assert!(include_str!("../../../system/overlay/usr/bin/umbra").contains(OWN_GUID));
        let port = OWN_BASE.rsplit(':').next().unwrap();
        assert!(include_str!("../../../system/overlay/usr/lib/systemd/user/umbra-suche.socket").contains(&format!("127.0.0.1:{port}\n")));
        let defaults: Value = serde_json::from_str(include_str!("../../../system/overlay/usr/share/nocta/umbra/preferences.json")).unwrap();
        let ddg = &engines()[1];
        assert_eq!(defaults["default_search_provider_data"]["template_url_data"], ddg.data());
    }
}
