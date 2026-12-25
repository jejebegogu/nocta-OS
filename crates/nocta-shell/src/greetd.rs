//! Client für das greetd-IPC (Login-Daemon). Rahmen: Länge als u32 in nativer Bytefolge, dann
//! JSON. greetd führt PAM selbst aus; der Greeter beantwortet nur dessen Fragen.
//! Protokoll: greetd-ipc(7).

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

fn send(s: &mut UnixStream, v: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(v)?;
    s.write_all(&(body.len() as u32).to_ne_bytes())?;
    s.write_all(&body)
}

fn recv(s: &mut UnixStream) -> std::io::Result<Value> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len)?;
    let mut body = vec![0u8; u32::from_ne_bytes(len) as usize];
    s.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoginError {
    /// Falsches Passwort (greetd: auth_error)
    Denied,
    /// greetd meldet einen anderen Fehler oder ist nicht erreichbar
    System(String),
}

/// Anmelden und Sitzung starten. Geheime Fragen (Passwort) werden mit `password` beantwortet,
/// sichtbare Fragen mit dem Benutzernamen, Infos/Fehler ohne Antwort quittiert. Bei Erfolg hat
/// greetd die Sitzung vorgemerkt; sie startet, sobald der Greeter (bzw. sein Compositor) endet.
pub fn login(sock: &Path, user: &str, password: &str, cmd: &[String]) -> Result<(), LoginError> {
    let sys = |e: std::io::Error| LoginError::System(format!("greetd: {e}"));
    let mut s = UnixStream::connect(sock).map_err(sys)?;
    send(&mut s, &json!({"type": "create_session", "username": user})).map_err(sys)?;
    let mut answered_secret = false;
    loop {
        let r = recv(&mut s).map_err(sys)?;
        match r["type"].as_str() {
            Some("success") => break,
            Some("auth_message") => {
                let response = match r["auth_message_type"].as_str() {
                    Some("secret") if !answered_secret => {
                        answered_secret = true;
                        Value::from(password)
                    }
                    // Zweite Passwortfrage (z. B. abgelaufenes Passwort) kann diese Oberfläche
                    // noch nicht beantworten – ehrlich abbrechen statt raten.
                    Some("secret") => {
                        let _ = send(&mut s, &json!({"type": "cancel_session"}));
                        return Err(LoginError::System(tf!(
                            "weitere Abfrage nicht unterstützt: {}",
                            "further prompt not supported: {}",
                            r["auth_message"].as_str().unwrap_or("")
                        )));
                    }
                    Some("visible") => Value::from(user),
                    _ => Value::Null,
                };
                send(&mut s, &json!({"type": "post_auth_message_response", "response": response})).map_err(sys)?;
            }
            Some("error") => {
                let _ = send(&mut s, &json!({"type": "cancel_session"}));
                let _ = recv(&mut s);
                return Err(if r["error_type"] == "auth_error" {
                    LoginError::Denied
                } else {
                    LoginError::System(r["description"].as_str().unwrap_or(tr("unbekannter Fehler")).to_string())
                });
            }
            other => return Err(LoginError::System(tf!("unerwartete Antwort: {other:?}", "unexpected answer: {other:?}"))),
        }
    }
    send(&mut s, &json!({"type": "start_session", "cmd": cmd, "env": []})).map_err(sys)?;
    let r = recv(&mut s).map_err(sys)?;
    if r["type"] == "success" {
        Ok(())
    } else {
        Err(LoginError::System(r["description"].as_str().unwrap_or(tr("Sitzung startet nicht")).to_string()))
    }
}

/// Anmeldbare Benutzer aus einer passwd-Datei: UID 1000–59999, keine nologin/false-Shell.
pub fn users(passwd: &str) -> Vec<String> {
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let uid: u32 = f.get(2)?.parse().ok()?;
            let shell = f.get(6).copied().unwrap_or("");
            ((1000..60000).contains(&uid) && !shell.ends_with("nologin") && !shell.ends_with("/false")).then(|| f[0].to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// Kleiner greetd-Ersatz: fragt nach dem Passwort und akzeptiert nur `richtig`.
    fn fake_greetd(dir: &Path) -> (std::path::PathBuf, std::thread::JoinHandle<Vec<Value>>) {
        let path = dir.join("greetd.sock");
        let l = UnixListener::bind(&path).unwrap();
        let h = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..2 {
                let (mut s, _) = l.accept().unwrap();
                let m = recv(&mut s).unwrap();
                seen.push(m);
                send(&mut s, &json!({"type":"auth_message","auth_message_type":"info","auth_message":"Hallo"})).unwrap();
                seen.push(recv(&mut s).unwrap());
                send(&mut s, &json!({"type":"auth_message","auth_message_type":"secret","auth_message":"Password:"})).unwrap();
                let r = recv(&mut s).unwrap();
                let ok = r["response"] == "richtig";
                seen.push(r);
                if ok {
                    send(&mut s, &json!({"type":"success"})).unwrap();
                    seen.push(recv(&mut s).unwrap());
                    send(&mut s, &json!({"type":"success"})).unwrap();
                } else {
                    send(&mut s, &json!({"type":"error","error_type":"auth_error","description":"pam"})).unwrap();
                    seen.push(recv(&mut s).unwrap());
                    send(&mut s, &json!({"type":"success"})).unwrap();
                }
            }
            seen
        });
        (path, h)
    }

    #[test]
    fn login_answers_prompts_and_starts_session() {
        let dir = std::env::temp_dir().join(format!("nocta-greetd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (sock, h) = fake_greetd(&dir);
        let cmd = vec!["nocta-session".to_string()];
        assert_eq!(login(&sock, "nocta", "falsch", &cmd), Err(LoginError::Denied));
        assert_eq!(login(&sock, "nocta", "richtig", &cmd), Ok(()));
        let seen = h.join().unwrap();
        assert_eq!(seen[0], json!({"type":"create_session","username":"nocta"}));
        assert_eq!(seen[1], json!({"type":"post_auth_message_response","response":null}));
        assert_eq!(seen[3]["type"], "cancel_session");
        assert_eq!(seen[7], json!({"type":"start_session","cmd":["nocta-session"],"env":[]}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_real_login_users() {
        let p = "root:x:0:0:root:/root:/bin/bash\n_greeter:x:110:120::/var/lib/greetd:/bin/bash\n\
                 nocta:x:1000:1000:Nocta:/home/nocta:/usr/bin/fish\nsvc:x:1001:1001::/:/usr/sbin/nologin\n\
                 nobody:x:65534:65534::/nonexistent:/usr/sbin/nologin\nlea:x:1002:1002::/home/lea:/bin/false\n";
        assert_eq!(users(p), vec!["nocta"]);
    }
}
