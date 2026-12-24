//! nocta-sounds gegen ein nachgestelltes logind auf einem eigenen D-Bus: Der Klang läuft zu Ende,
//! erst dann gibt der Dienst die Verzögerungssperre frei; ohne Klang sofort.

use std::io::{BufRead, BufReader, Read};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

struct Login(std::sync::Mutex<Sender<UnixStream>>);

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Login {
    fn inhibit(&self, what: String, _who: String, _why: String, mode: String) -> zbus::zvariant::OwnedFd {
        assert_eq!((what.as_str(), mode.as_str()), ("shutdown:sleep", "delay"));
        let (ours, theirs) = UnixStream::pair().unwrap();
        self.0.lock().unwrap().send(ours).unwrap();
        OwnedFd::from(theirs).into()
    }
}

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Wie lange, bis die Sperre freigegeben ist (Gegenstelle geschlossen)
fn released(mut lock: UnixStream) -> Duration {
    let t = Instant::now();
    lock.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    assert_eq!(lock.read(&mut [0]).expect("Sperre nicht freigegeben"), 0);
    t.elapsed()
}

#[test]
fn sound_finishes_before_the_system_goes_down() {
    let dir = std::env::temp_dir().join(format!("nocta-sounds-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("nocta")).unwrap();
    let mut bus = match Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn() {
        Ok(b) => Kill(b),
        Err(e) => return eprintln!("übersprungen, kein dbus-daemon: {e}"),
    };
    let mut addr = String::new();
    BufReader::new(bus.0.stdout.take().unwrap()).read_line(&mut addr).unwrap();
    let (tx, locks): (_, Receiver<UnixStream>) = channel();
    let conn = zbus::blocking::connection::Builder::address(addr.trim())
        .unwrap()
        .name("org.freedesktop.login1")
        .unwrap()
        .serve_at("/org/freedesktop/login1", Login(std::sync::Mutex::new(tx)))
        .unwrap()
        .build()
        .unwrap();

    // Ersatz für pw-play: Name der Datei (letztes Argument) aufschreiben, 0,6 s „spielen“
    let (player, log) = (dir.join("player"), dir.join("log"));
    std::fs::write(&player, format!("#!/bin/sh\nfor f; do :; done\nbasename \"$f\" .wav >> '{}'\nsleep 0.6\n", log.display())).unwrap();
    std::fs::set_permissions(&player, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = dir.join("nocta/sounds.json");
    std::fs::write(&config, r#"{"events":{"suspend":{"on":false}}}"#).unwrap();
    let _daemon = Kill(
        Command::new(env!("CARGO_BIN_EXE_nocta-sounds"))
            .env("DBUS_SYSTEM_BUS_ADDRESS", addr.trim())
            .env("XDG_CONFIG_HOME", &dir)
            .env("NOCTA_SOUND_PLAYER", &player)
            .env("NOCTA_SOUND_DIR", concat!(env!("CARGO_MANIFEST_DIR"), "/../../system/overlay/usr/share/nocta/sounds"))
            .spawn()
            .unwrap(),
    );
    let wait = Duration::from_secs(8);
    let emit = |member: &str, start: bool, kind: Option<&str>| {
        let path = "/org/freedesktop/login1";
        let iface = "org.freedesktop.login1.Manager";
        match kind {
            Some(k) => {
                let meta = std::collections::HashMap::from([("type", zbus::zvariant::Value::from(k))]);
                conn.emit_signal(None::<()>, path, iface, member, &(start, meta)).unwrap()
            }
            None => conn.emit_signal(None::<()>, path, iface, member, &start).unwrap(),
        }
    };

    // Ruhemodus ist hier ausgeschaltet: sofort frei, danach neue Sperre und Aufwachklang
    let lock = locks.recv_timeout(wait).expect("keine Verzögerungssperre");
    emit("PrepareForSleep", true, None);
    assert!(released(lock) < Duration::from_millis(400));
    emit("PrepareForSleep", false, None);
    let lock = locks.recv_timeout(wait).expect("nach dem Aufwachen keine neue Sperre");

    // Neustart: erst der Klang, dann frei
    emit("PrepareForShutdownWithMetadata", true, Some("reboot"));
    let held = released(lock);
    assert!(held > Duration::from_millis(500) && held < Duration::from_secs(3), "aufgehalten: {held:?}");
    let mut played: Vec<_> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
    played.sort();
    assert_eq!(played, ["reboot", "wake"]);
    let _ = std::fs::remove_dir_all(&dir);
}
