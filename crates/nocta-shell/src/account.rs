//! Eigenes Benutzerkonto: angezeigter Name und Passwort (Einstellungen → System → Konto).
//!
//! Geändert wird über die Systemprogramme `passwd` und `chfn` (setuid, PAM), nicht durch eigenes
//! Schreiben von /etc/shadow: so gelten die PAM-Regeln des Systems (Passwortqualität, Prüfung
//! des aktuellen Passworts), und die Einstellungen brauchen keine Root-Rechte. Die Passwörter
//! gehen über stdin an PAM (misc_conv liest auch ohne Terminal), nie über die Befehlszeile.
//! Für Tests: `NOCTA_PASSWD_BIN`, `NOCTA_CHFN_BIN`, `NOCTA_PASSWD_FILE`.

use nocta_i18n::{tf, tr};
use std::io::Write;
use std::process::{Command, Stdio};

fn bin(var: &str, default: &str) -> String {
    std::env::var(var).unwrap_or_else(|_| default.to_string())
}

/// Benutzername, voller Name (erstes GECOS-Feld) und UID aus der passwd-Datei.
pub fn info() -> Option<(String, String, u32)> {
    let user = crate::pam::current_user()?;
    let passwd = std::fs::read_to_string(bin("NOCTA_PASSWD_FILE", "/etc/passwd")).ok()?;
    parse_entry(&passwd, &user)
}

fn parse_entry(passwd: &str, user: &str) -> Option<(String, String, u32)> {
    passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 5 && f[0] == user)
            .then(|| (f[0].to_string(), f[4].split(',').next().unwrap_or("").to_string(), f[2].parse().unwrap_or(0)))
    })
}

pub fn info_json() -> String {
    match info() {
        Some((user, full, uid)) => serde_json::json!({"ok": true, "user": user, "name": full, "uid": uid}).to_string(),
        None => serde_json::json!({"ok": false, "error": tr("Benutzerkonto nicht gefunden")}).to_string(),
    }
}

/// Startet `prog args`, schreibt `input` auf stdin, gibt bei Fehlern die letzte sinnvolle
/// Zeile der Ausgabe zurück.
fn run_with_input(prog: &str, args: &[&str], input: &str) -> Result<(), String> {
    let mut child = Command::new(prog)
        .args(args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tf!("{prog} lässt sich nicht starten: {e}", "{prog} could not be started: {e}"))?;
    // Schreibfehler (Programm hat stdin schon geschlossen) zeigt der Rückgabewert
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Err(explain(&text))
}

/// Übersetzt die üblichen PAM-/passwd-Meldungen.
fn explain(text: &str) -> String {
    let t = text.to_lowercase();
    if t.contains("authentication token manipulation error") || t.contains("authentication failure") || t.contains("incorrect password") {
        tr("Das aktuelle Passwort stimmt nicht.").into()
    } else if t.contains("too short") || t.contains("shorter than") {
        tr("Das neue Passwort ist zu kurz.").into()
    } else if t.contains("too simple")
        || t.contains("palindrome")
        || t.contains("dictionary")
        || t.contains("too similar")
        || t.contains("bad password")
    {
        tr("Das neue Passwort ist zu einfach oder dem alten zu ähnlich.").into()
    } else if t.contains("do not match") {
        tr("Die neuen Passwörter stimmen nicht überein.").into()
    } else if t.contains("no password has been supplied") || t.contains("have exhausted") {
        tr("Das neue Passwort wurde abgelehnt (zu einfach?).").into()
    } else {
        let last = text.lines().map(str::trim).rfind(|l| !l.is_empty() && !l.ends_with(':')).unwrap_or(tr("unbekannter Fehler"));
        tf!("Nicht geändert: {last}", "Not changed: {last}")
    }
}

/// Ändert das eigene Passwort (aktuelles, neues).
pub fn set_password(current: &str, new: &str) -> Result<(), String> {
    if new.is_empty() {
        return Err(tr("Das neue Passwort ist leer.").into());
    }
    if [current, new].iter().any(|s| s.contains('\n')) {
        return Err(tr("Passwörter dürfen keinen Zeilenumbruch enthalten.").into());
    }
    run_with_input(&bin("NOCTA_PASSWD_BIN", "passwd"), &[], &format!("{current}\n{new}\n{new}\n"))
}

/// Ändert den angezeigten Namen (GECOS); `chfn` fragt über PAM nach dem Passwort.
pub fn set_name(password: &str, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(tr("Der Name ist leer.").into());
    }
    if name.chars().any(|c| matches!(c, ':' | ',' | '=' | '\n') || c.is_control()) {
        return Err(tr("Der Name darf keine Zeichen wie : , = enthalten.").into());
    }
    if password.contains('\n') {
        return Err(tr("Passwörter dürfen keinen Zeilenumbruch enthalten.").into());
    }
    run_with_input(&bin("NOCTA_CHFN_BIN", "chfn"), &["-f", name], &format!("{password}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_name_from_gecos() {
        let p = "root:x:0:0:root:/root:/bin/bash\nnocta:x:1000:1000:Khalid Beispiel,,,:/home/nocta:/usr/bin/fish\n";
        assert_eq!(parse_entry(p, "nocta"), Some(("nocta".into(), "Khalid Beispiel".into(), 1000)));
        assert_eq!(parse_entry(p, "fehlt"), None);
    }

    #[test]
    fn explains_common_pam_messages() {
        assert_eq!(explain("passwd: Authentication token manipulation error"), "Das aktuelle Passwort stimmt nicht.");
        assert!(explain("BAD PASSWORD: The password is shorter than 8 characters").contains("zu kurz"));
        assert!(explain("irgendwas anderes\n").starts_with("Nicht geändert: irgendwas anderes"));
    }

    #[test]
    fn rejects_names_that_would_break_passwd() {
        assert!(set_name("x", "a:b").is_err());
        assert!(set_name("x", "  ").is_err());
        assert!(set_password("a", "").is_err());
    }
}
