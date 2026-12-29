//! Akkus am Logi-Bolt-Empfänger. Der Kernel gibt sie noch nicht weiter (hid-logitech-dj kennt nur ältere
//! Empfänger), deshalb fehlen sie in UPower. Nocta fragt die Geräte selbst über HID++ 2.0 auf `/dev/hidrawN`;
//! die Zugriffsrechte setzt die udev-Regel aus dem Paket `solaar`, Solaar selbst muss nicht laufen.
//!
//! Gelesen wird nur (Name, Art, Akkustand), alle zwei Minuten. Schläft ein Gerät, bleibt sein letzter Wert.

use crate::devices::{Device, Kind};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(120);
/// Solange noch nichts gefunden ist (Empfänger gerade angesteckt, Maus schläft)
const RETRY: Duration = Duration::from_secs(15);
const TIMEOUT: Duration = Duration::from_millis(700);
/// So viele Geräte koppelt ein Bolt-Empfänger
const SLOTS: u8 = 6;
/// Kennung in unseren Anfragen; Solaar (0x0B), Kernel (0x01) und andere benutzen eigene
const SOFTWARE: u8 = 0x0C;

const DEVICE_NAME: u16 = 0x0005;
const BATTERY_STATUS: u16 = 0x1000;
const UNIFIED_BATTERY: u16 = 0x1004;

/// Messfaden
#[derive(Clone, Default)]
pub struct Watch {
    found: Arc<Mutex<Vec<Device>>>,
    wanted: Arc<AtomicBool>,
}

impl Watch {
    pub fn spawn() -> Watch {
        let w = Watch::default();
        let own = w.clone();
        std::thread::spawn(move || {
            let mut slots: Vec<(PathBuf, u8, Device)> = Vec::new();
            let mut next = Instant::now();
            loop {
                if own.wanted.load(Ordering::Relaxed) && Instant::now() >= next {
                    slots = round(&receivers(Path::new("/sys/class/hidraw")), slots);
                    *own.found.lock().unwrap() = slots.iter().map(|s| s.2.clone()).collect();
                    next = Instant::now() + if slots.is_empty() { RETRY } else { EVERY };
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        w
    }

    /// Zuletzt gelesene Geräte; `wanted` schaltet das Abfragen ein und aus
    pub fn devices(&self, wanted: bool) -> Vec<Device> {
        self.wanted.store(wanted, Ordering::Relaxed);
        if wanted {
            self.found.lock().unwrap().clone()
        } else {
            Vec::new()
        }
    }
}

/// `/dev/hidrawN` der Bolt-Empfänger (046d:c548), und zwar der Anschluss, der HID++ spricht
fn receivers(sys: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(sys)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let d = e.path().join("device");
            let id = std::fs::read_to_string(d.join("uevent")).unwrap_or_default().to_uppercase();
            let desc = std::fs::read(d.join("report_descriptor")).unwrap_or_default();
            // Herstellerseite 0xFF00 mit der langen HID++-Nachricht 0x11
            let has = |pat: &[u8]| desc.windows(pat.len()).any(|w| w == pat);
            id.contains("0000046D:0000C548") && has(&[0x06, 0x00, 0xFF]) && has(&[0x85, 0x11])
        })
        .map(|e| Path::new("/dev").join(e.file_name()))
        .collect();
    v.sort();
    v
}

/// Eine Runde über alle Empfänger. Wer nicht antwortet, behält den alten Wert, wer entkoppelt ist, fällt weg.
fn round(receivers: &[PathBuf], before: Vec<(PathBuf, u8, Device)>) -> Vec<(PathBuf, u8, Device)> {
    let mut out = Vec::new();
    for r in receivers {
        // O_NONBLOCK
        let Ok(mut link) = std::fs::OpenOptions::new().read(true).write(true).custom_flags(0o4000).open(r) else { continue };
        for n in 1..=SLOTS {
            let d = match ask(&mut link, n) {
                Ok(d) => Some(d),
                Err(Fail::Gone) => None,
                Err(Fail::Silent) => before.iter().find(|(p, m, _)| (p, *m) == (r, n)).map(|b| b.2.clone()),
            };
            out.extend(d.map(|d| (r.clone(), n, d)));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fail {
    /// Auf diesem Platz ist nichts gekoppelt
    Gone,
    /// Schläft, außer Reichweite oder ohne diese Funktion
    Silent,
}

/// Name, Art und Akkustand des Geräts `n`
fn ask<L: Read + Write>(link: &mut L, n: u8) -> Result<Device, Fail> {
    let (percent, charging) = match feature(link, n, UNIFIED_BATTERY)? {
        // get_status: Prozent, grobe Stufe, Ladezustand
        Some(f) => {
            let r = request(link, n, f, 1, [0; 3])?;
            let rough = [(8, 90), (4, 50), (2, 20), (1, 5)].iter().find(|(bit, _)| r[1] & bit != 0).map_or(0, |x| x.1);
            (if r[0] > 0 { r[0] } else { rough }, matches!(r[2], 1..=3))
        }
        None => {
            let f = feature(link, n, BATTERY_STATUS)?.ok_or(Fail::Silent)?;
            let r = request(link, n, f, 0, [0; 3])?;
            (r[0], matches!(r[2], 1..=4))
        }
    };
    if percent == 0 {
        return Err(Fail::Silent);
    }
    let f = feature(link, n, DEVICE_NAME)?.ok_or(Fail::Silent)?;
    let len = request(link, n, f, 0, [0; 3])?[0] as usize;
    let mut name = Vec::new();
    while name.len() < len {
        name.extend(request(link, n, f, 1, [name.len() as u8, 0, 0])?);
    }
    name.truncate(len);
    let kind = match request(link, n, f, 2, [0; 3])?[0] {
        0 | 2 => Kind::Keyboard,
        // Maus, Touchpad, Trackball
        3..=5 => Kind::Mouse,
        8 => Kind::Headphones,
        _ => Kind::Other,
    };
    Ok(Device { name: String::from_utf8_lossy(&name).trim().into(), kind, percent: percent.min(100) as u32, charging })
}

/// Platz einer Funktion in der Tabelle des Geräts; `None`: kennt es nicht
fn feature<L: Read + Write>(link: &mut L, n: u8, id: u16) -> Result<Option<u8>, Fail> {
    let [hi, lo] = id.to_be_bytes();
    let r = request(link, n, 0, 0, [hi, lo, 0])?;
    Ok(Some(r[0]).filter(|f| *f != 0))
}

/// Eine Anfrage (lange HID++-Nachricht) und die Antwort darauf; Fremdes dazwischen wird überlesen
fn request<L: Read + Write>(link: &mut L, n: u8, feature: u8, function: u8, params: [u8; 3]) -> Result<[u8; 16], Fail> {
    let head = [feature, function << 4 | SOFTWARE];
    let mut msg = [0u8; 20];
    msg[..4].copy_from_slice(&[0x11, n, head[0], head[1]]);
    msg[4..7].copy_from_slice(&params);
    link.write_all(&msg).map_err(|_| Fail::Silent)?;
    let end = Instant::now() + TIMEOUT;
    let mut buf = [0u8; 64];
    while Instant::now() < end {
        let len = match link.read(&mut buf) {
            Ok(len) => len,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(4));
                continue;
            }
            Err(_) => return Err(Fail::Silent),
        };
        let r = &buf[..len];
        if len < 7 || r[1] != n {
            continue;
        }
        // Fehler vom Empfänger (0x8F, 8 = unbekanntes Gerät) oder vom Gerät (0xFF)
        if matches!(r[2], 0x8F | 0xFF) && r[3..5] == head {
            return Err(if r[2] == 0x8F && r[5] == 0x08 { Fail::Gone } else { Fail::Silent });
        }
        if r[0] == 0x11 && len >= 20 && r[2..4] == head {
            return Ok(r[4..20].try_into().unwrap());
        }
    }
    Err(Fail::Silent)
}

/// Bolt-Geräte zu denen von UPower stellen. Meldet ein späterer Kernel sie selbst, zählen sie nur einmal.
pub fn merge(mut known: Vec<Device>, bolt: Vec<Device>) -> Vec<Device> {
    let plain = |s: &str| s.to_lowercase().replace("logitech", "").chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    for b in bolt {
        if !known.iter().any(|k| plain(&k.name) == plain(&b.name)) {
            known.push(b);
        }
    }
    known.sort_by(|a, b| (a.kind as u8, &a.name).cmp(&(b.kind as u8, &b.name)));
    known
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Empfänger mit einer MX Master 4 auf Platz 2, einem schlafenden Gerät auf 3, sonst leer
    #[derive(Default)]
    struct Fake {
        out: VecDeque<Vec<u8>>,
        percent: u8,
    }

    impl Write for Fake {
        fn write(&mut self, m: &[u8]) -> std::io::Result<usize> {
            assert_eq!((m.len(), m[0]), (20, 0x11));
            let mut long = |body: &[u8]| {
                let mut r = vec![0x11, m[1], m[2], m[3]];
                r.extend(body);
                r.resize(20, 0);
                self.out.push_back(r);
            };
            const NAME: &[u8] = b"MX Master 4 for Business";
            match (m[1], m[2], m[3] >> 4) {
                (2, 0, 0) => long(&[match u16::from_be_bytes([m[4], m[5]]) {
                    DEVICE_NAME => 3,
                    UNIFIED_BATTERY => 8,
                    _ => 0,
                }]),
                (2, 8, 1) => long(&[self.percent, 4, 1]),
                (2, 3, 0) => long(&[NAME.len() as u8]),
                (2, 3, 1) => long(&NAME[m[4] as usize..(m[4] as usize + 16).min(NAME.len())]),
                (2, 3, 2) => long(&[3]),
                (n, a, b) => {
                    let b = b << 4 | SOFTWARE;
                    self.out.push_back(vec![0x10, n, 0x8F, a, b, if n == 3 { 0x09 } else { 0x08 }, 0]);
                }
            }
            // Dazwischen: Antwort an Solaar und eine Meldung des Mausrads
            self.out.push_front([&[0x11, m[1], m[2], m[3] & 0xF0 | 0x0B][..], &[99; 16]].concat());
            self.out.push_front(vec![0x11, 2, 9, 0, 1, 2, 3]);
            Ok(m.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Read for Fake {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let m = self.out.pop_front().ok_or(std::io::ErrorKind::WouldBlock)?;
            b[..m.len()].copy_from_slice(&m);
            Ok(m.len())
        }
    }

    #[test]
    fn asks_the_mouse_and_tells_empty_from_asleep() {
        let mut f = Fake { percent: 55, ..Fake::default() };
        let d = ask(&mut f, 2).unwrap();
        assert_eq!(d, Device { name: "MX Master 4 for Business".into(), kind: Kind::Mouse, percent: 55, charging: true });
        assert_eq!(ask(&mut f, 1), Err(Fail::Gone));
        assert_eq!(ask(&mut f, 3), Err(Fail::Silent));
        f.percent = 0;
        assert_eq!(ask(&mut f, 2).unwrap().percent, 50, "nur die grobe Stufe „gut“");
    }

    #[test]
    fn finds_only_the_hidpp_port_of_a_bolt_receiver() {
        let d = std::env::temp_dir().join(format!("nocta-bolt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let long = [0x06, 0x00, 0xFF, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x11];
        for (n, id, desc) in [
            ("hidraw0", "046D:0000C548", &[0x05, 0x01, 0x09, 0x06][..]),
            ("hidraw1", "046D:0000C548", &long[..]),
            ("hidraw2", "046D:0000C52B", &long[..]),
        ] {
            let p = d.join(n).join("device");
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("uevent"), format!("DRIVER=hid-generic\nHID_ID=0003:0000{id}\n")).unwrap();
            std::fs::write(p.join("report_descriptor"), desc).unwrap();
        }
        assert_eq!(receivers(&d), [PathBuf::from("/dev/hidraw1")]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_device_known_to_upower_counts_once() {
        let d = |name: &str, percent| Device { name: name.into(), kind: Kind::Mouse, percent, charging: false };
        let v = merge(vec![d("Logitech MX Master 4", 60)], vec![d("MX Master 4", 55), d("MX Anywhere 3S", 70)]);
        assert_eq!(v, [d("Logitech MX Master 4", 60), d("MX Anywhere 3S", 70)]);
    }
}
