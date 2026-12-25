//! Helligkeit über logind (D-147): richtiger Pfad, Gerätename und Rohwert; Ablehnung → Rückfall.
use nocta_shell::control::{read_backlight, set_backlight};
use std::io::BufRead;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;

struct Session(Mutex<Sender<(String, String, u32)>>);

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl Session {
    fn set_brightness(&self, subsystem: String, name: String, value: u32) -> zbus::fdo::Result<()> {
        self.0.lock().unwrap().send((subsystem, name, value)).unwrap();
        // 100 % lehnt dieses logind ab, wie bei einer nicht aktiven Sitzung
        if value == 1200 {
            return Err(zbus::fdo::Error::AccessDenied("Sitzung nicht aktiv".into()));
        }
        Ok(())
    }
}

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn brightness_goes_through_logind_and_falls_back() {
    let Ok(mut daemon) = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map(Daemon)
    else {
        eprintln!("ÜBERSPRUNGEN: kein dbus-daemon");
        return;
    };
    let mut addr = String::new();
    std::io::BufReader::new(daemon.0.stdout.take().unwrap()).read_line(&mut addr).unwrap();
    let builder = || zbus::blocking::connection::Builder::address(addr.trim()).unwrap();
    let (tx, rx) = channel();
    let _logind = builder()
        .name("org.freedesktop.login1")
        .unwrap()
        .serve_at("/org/freedesktop/login1/session/auto", Session(Mutex::new(tx)))
        .unwrap()
        .build()
        .unwrap();
    let bus = builder().build().unwrap();

    let root = std::env::temp_dir().join(format!("nocta-helligkeit-{}", std::process::id()));
    let dev = root.join("sys/class/backlight/intel_backlight");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::write(dev.join("brightness"), "600\n").unwrap();
    std::fs::write(dev.join("max_brightness"), "1200\n").unwrap();

    assert!(set_backlight(&root, Some(&bus), 0.25));
    assert_eq!(rx.try_recv().unwrap(), ("backlight".into(), "intel_backlight".into(), 300));
    assert_eq!(read_backlight(&root), Some(0.5), "logind schreibt, nicht wir");

    assert!(set_backlight(&root, Some(&bus), 1.0));
    assert_eq!(rx.try_recv().unwrap().2, 1200);
    assert_eq!(read_backlight(&root), Some(1.0), "abgelehnt: direkt geschrieben");
    let _ = std::fs::remove_dir_all(root);
}
