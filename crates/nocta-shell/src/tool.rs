//! Ausgabe fremder Werkzeuge (`wpctl`, `pw-dump`, `nmcli`) mit Frist: Antwortet der Dienst dahinter
//! nicht, warten sie von sich aus ewig, und wer auf sie wartet, steht mit.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Standardausgabe eines erfolgreichen Aufrufs; `None` bei Fehler oder nach Ablauf von `limit`
pub fn output(cmd: &mut Command, limit: Duration) -> Option<String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = pipe.read_to_end(&mut out);
        let _ = tx.send(out);
    });
    let Ok(out) = rx.recv_timeout(limit) else {
        eprintln!("nocta: {} antwortet nicht, nach {limit:?} beendet", cmd.get_program().to_string_lossy());
        let _ = child.kill();
        // Auch das Beenden kann dauern; aufräumen, ohne darauf zu warten
        std::thread::spawn(move || child.wait());
        return None;
    };
    child.wait().ok()?.success().then(|| String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn sh(script: &str, ms: u64) -> Option<String> {
        output(Command::new("sh").args(["-c", script]), Duration::from_millis(ms))
    }

    #[test]
    fn a_silent_tool_is_given_up_on() {
        let t = Instant::now();
        assert_eq!(sh("exec sleep 30", 200), None);
        assert!(t.elapsed() < Duration::from_secs(5));
        assert_eq!(sh("echo da", 5000).as_deref(), Some("da\n"));
        assert_eq!(sh("echo da; exit 1", 5000), None);
        // Mehr, als in eine Pipe passt
        assert_eq!(sh("head -c 300000 /dev/zero", 5000).map(|s| s.len()), Some(300_000));
    }
}
