//! Netflix und andere geschützte Videos in Umbra (Einstellungen → Browser, `nocta-ctl browser widevine`, D-199).
//!
//! Debians Chromium kennt Googles Kopierschutz Widevine, liefert ihn aber nicht mit. Auf Wunsch des Nutzers lädt
//! `widevine.py` ihn bei Google und legt ihn in Umbras Profil; Chromium findet ihn beim nächsten Start über die
//! Hinweisdatei, die sonst sein eigener Updater schreibt.

use nocta_i18n::tr;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const HINT: &str = "WidevineCdm/latest-component-updated-widevine-cdm";
/// So oft sieht Umbra beim Start nach einer neuen Fassung (Netflix sperrt alte irgendwann aus)
const CHECK: Duration = Duration::from_secs(7 * 24 * 3600);

/// Eingerichtete Fassung
fn installed(profile: &Path) -> Option<String> {
    let hint: Value = serde_json::from_str(&std::fs::read_to_string(profile.join(HINT)).ok()?).ok()?;
    let dir = PathBuf::from(hint["Path"].as_str()?);
    dir.join("manifest.json").exists().then(|| dir.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

fn state(profile: &Path) -> Value {
    let version = installed(profile);
    json!({"ok": true, "available": cfg!(target_arch = "x86_64"), "installed": version.is_some(), "version": version})
}

fn fetch(profile: &Path, action: &str) -> Result<Value, String> {
    let out = Command::new("python3")
        .args(["-I", "-c", include_str!("widevine.py")])
        .arg(profile)
        .arg(action)
        .output()
        .map_err(|e| format!("python3: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or_default().to_string();
        return Err(format!("{} ({why})", tr("Widevine ließ sich nicht laden. Besteht eine Internetverbindung?")));
    }
    let _ = std::fs::write(profile.join("nocta-widevine"), "");
    Ok(state(profile))
}

/// Vor jedem Start von Umbra: höchstens einmal je Woche nachsehen, und nur, wenn Widevine eingerichtet ist
fn update(profile: &Path) -> Result<Value, String> {
    let checked = std::fs::metadata(profile.join("nocta-widevine")).and_then(|m| m.modified()).ok();
    let recent = checked.and_then(|t| t.elapsed().ok()).is_some_and(|age| age < CHECK);
    if installed(profile).is_none() || recent {
        return Ok(state(profile));
    }
    fetch(profile, "update")
}

fn remove(profile: &Path) -> Result<Value, String> {
    match std::fs::remove_dir_all(profile.join("WidevineCdm")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(state(profile)),
    }
}

/// `nocta-ctl browser widevine [install | update | remove]`
pub fn command(args: &[&str]) -> Value {
    let profile = crate::browser_search::profile();
    let r = match args {
        [] => Ok(state(&profile)),
        ["install"] if cfg!(target_arch = "x86_64") => fetch(&profile, "install"),
        ["update"] => update(&profile),
        ["remove"] => remove(&profile),
        _ => Err(tr("Aufruf: nocta-ctl browser widevine [install | update | remove]").into()),
    };
    r.unwrap_or_else(|e| json!({"ok": false, "error": e}))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kleines Archiv statt der echten Datei: CRX-Vorspann, richtige und falsche Prüfsumme
    #[test]
    fn installs_checked_archive_updates_and_removes() {
        let dir = std::env::temp_dir().join(format!("nocta-widevine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let profile = dir.join("profil");
        let run = |version: &str, broken: bool, action: &str| {
            let make = r#"
import hashlib, io, json, sys, zipfile
d, version, broken = sys.argv[1:]
b = io.BytesIO()
with zipfile.ZipFile(b, "w") as z:
    z.writestr("manifest.json", json.dumps({"version": version}))
    z.writestr("_platform_specific/linux_x64/libwidevinecdm.so", "ELF")
    z.writestr("../../boese", "x")
data = b"Cr24" + b"\0" * 20 + b.getvalue()
open(d + "/cdm.crx3", "wb").write(data)
h = hashlib.sha512(data + broken.encode()).hexdigest()
entry = {"fileUrl": "file://" + d + "/fehlt", "mirrorUrls": ["file://" + d + "/cdm.crx3"], "hashValue": h}
json.dump({"hashFunction": "sha512", "vendors": {"gmp-widevinecdm": {"platforms": {"Linux_x86_64-gcc3": entry}}}}, open(d + "/liste.json", "w"))
"#;
            let ok =
                Command::new("python3").args(["-I", "-c", make]).arg(&dir).args([version, if broken { "x" } else { "" }]).status().unwrap();
            assert!(ok.success());
            Command::new("python3")
                .args(["-I", "-c", include_str!("widevine.py")])
                .arg(&profile)
                .arg(action)
                .env("NOCTA_WIDEVINE_LIST", format!("file://{}/liste.json", dir.display()))
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(run("4.1", false, "update"), "ohne Einrichtung passiert nichts");
        assert_eq!(installed(&profile), None);
        assert!(!run("4.1", true, "install"), "falsche Prüfsumme");
        assert_eq!(installed(&profile), None);
        assert!(run("4.1", false, "install"));
        assert_eq!(installed(&profile).as_deref(), Some("4.1"));
        assert!(run("4.2", false, "update") && run("4.3", false, "update"));
        assert_eq!(installed(&profile).as_deref(), Some("4.3"));
        // Nur die laufende und die vorige Fassung bleiben, und nichts landet daneben
        let mut names: Vec<_> =
            std::fs::read_dir(profile.join("WidevineCdm")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["4.2", "4.3", "latest-component-updated-widevine-cdm"]);
        assert!(!dir.join("boese").exists());
        assert_eq!(remove(&profile).unwrap()["installed"], false);
        assert_eq!(remove(&profile).unwrap()["ok"], true);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
