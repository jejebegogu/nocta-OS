//! Tanzende Balken: echte Pegel des laufenden Tons, nicht ausgedacht. `pw-record` liest die
//! Standard-Ausgabe mit, eine kleine Fourier-Auswertung macht daraus fünf Bänder. Nichts davon wird
//! gespeichert; ohne `pw-record` oder PipeWire bleiben die Balken still.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const BANDS: usize = 5;
const RATE: usize = 16_000;
/// Fenster 32 ms, alle 16 ms neu
const WINDOW: usize = 512;
/// Mittenfrequenzen je Band in Hz
const FREQS: [&[f32]; BANDS] =
    [&[62.0, 94.0, 125.0], &[187.0, 250.0, 344.0], &[500.0, 687.0, 906.0], &[1250.0, 1700.0, 2300.0], &[3200.0, 4400.0, 6000.0]];

struct Shared {
    levels: [f32; BANDS],
    at: Option<Instant>,
}

/// Mitlauscher; läuft nur, solange [`Levels::run`] mit `true` aufgerufen wird
pub struct Levels {
    shared: Arc<Mutex<Shared>>,
    child: Option<Child>,
    retry: Option<Instant>,
}

impl Default for Levels {
    fn default() -> Self {
        Levels { shared: Arc::new(Mutex::new(Shared { levels: [0.0; BANDS], at: None })), child: None, retry: None }
    }
}

impl Levels {
    /// An- oder ausschalten (mehrfach aufrufen ist erlaubt)
    pub fn run(&mut self, on: bool) {
        if !on {
            if let Some(mut c) = self.child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            return;
        }
        if let Some(c) = &mut self.child {
            if matches!(c.try_wait(), Ok(None)) {
                return;
            }
            self.child = None; // PipeWire neu gestartet oder kein Gerät: später noch einmal
            self.retry = Some(Instant::now() + Duration::from_secs(5));
        }
        if self.retry.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let rate = RATE.to_string();
        let props = "{ stream.capture.sink=true node.name=nocta-insel-pegel media.name=\"Pegel der Insel\" }";
        let spawned = Command::new("pw-record")
            .args(["-P", props, "--rate", &rate, "--channels", "1", "--format", "s16", "--latency", "16ms", "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut c) = spawned else {
            self.retry = Some(Instant::now() + Duration::from_secs(60));
            return;
        };
        let out = c.stdout.take();
        self.child = Some(c);
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let Some(out) = out else { return };
            listen(out, &shared);
        });
    }

    /// Aktuelle Pegel 0…1; alt gewordene Werte gelten als Stille
    pub fn get(&self) -> [f32; BANDS] {
        let s = self.shared.lock().unwrap();
        if s.at.is_some_and(|t| t.elapsed() < Duration::from_millis(250)) {
            s.levels
        } else {
            [0.0; BANDS]
        }
    }
}

impl Drop for Levels {
    fn drop(&mut self) {
        self.run(false);
    }
}

fn listen(mut out: impl Read, shared: &Mutex<Shared>) {
    // Ältere pw-record-Versionen schreiben auf die Standardausgabe einen Dateikopf davor
    let mut head = [0u8; 4];
    if out.read_exact(&mut head).is_err() {
        return;
    }
    let mut big_endian = false;
    let mut window = vec![0f32; WINDOW];
    let mut pending: Vec<u8> = Vec::new();
    if &head == b".snd" {
        // Sun-AU: Länge des Kopfs an Stelle 4, Werte in umgekehrter Bytefolge
        big_endian = true;
        let mut len = [0u8; 4];
        if out.read_exact(&mut len).is_err() {
            return;
        }
        let skip = (u32::from_be_bytes(len) as usize).clamp(8, 4096) - 8;
        if out.read_exact(&mut vec![0; skip]).is_err() {
            return;
        }
    } else {
        pending.extend(head);
    }
    let mut peak = 0.02f32;
    let mut own = [0f32; BANDS];
    let mut buf = vec![0u8; WINDOW];
    while out.read_exact(&mut buf).is_ok() {
        pending.extend_from_slice(&buf);
        for p in pending.chunks_exact(2) {
            let v = if big_endian { i16::from_be_bytes([p[0], p[1]]) } else { i16::from_le_bytes([p[0], p[1]]) };
            window.push(v as f32 / 32768.0);
        }
        pending.clear();
        let cut = window.len() - WINDOW;
        window.drain(..cut);
        let raw = bands(&window);
        // Selbst einpegeln: leise Lieder tanzen genauso, Rauschen und Stille bleiben unten
        let loud = raw.iter().fold(0f32, |a, b| a.max(*b));
        peak = if loud > peak { loud } else { (peak * 0.997).max(0.02) };
        let mut s = shared.lock().unwrap();
        // Jedes Band misst sich auch an sich selbst, sonst tanzt bei Bass nur der Bass
        s.levels = std::array::from_fn(|i| {
            own[i] = raw[i].max(own[i] * 0.995);
            (raw[i] / own[i].max(peak * 0.12)).clamp(0.0, 1.0).powf(0.8)
        });
        s.at = Some(Instant::now());
    }
}

/// Stärke je Band (Hann-Fenster, einzelne Frequenzen nach Goertzel), Höhen angehoben
fn bands(x: &[f32]) -> [f32; BANDS] {
    use std::f32::consts::TAU;
    let n = x.len() as f32;
    let w: Vec<f32> = x.iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (TAU * i as f32 / n).cos())).collect();
    std::array::from_fn(|b| {
        let sum: f32 = FREQS[b]
            .iter()
            .map(|f| {
                let c = 2.0 * (TAU * f / RATE as f32).cos();
                let (mut s1, mut s2) = (0f32, 0f32);
                for v in &w {
                    (s1, s2) = (v + c * s1 - s2, s1);
                }
                (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() * 4.0 / n
            })
            .sum();
        sum / FREQS[b].len() as f32 * [1.0, 1.15, 1.6, 2.4, 3.6][b]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (std::f32::consts::TAU * f * i as f32 / RATE as f32).sin()).collect()
    }

    #[test]
    fn tones_land_in_their_band() {
        for (i, f) in [94.0, 250.0, 687.0, 1700.0, 4400.0].into_iter().enumerate() {
            let b = bands(&tone(f, 0.5, WINDOW));
            let top = (0..BANDS).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
            assert_eq!(top, i, "{f} Hz: {b:?}");
        }
        assert_eq!(bands(&vec![0.0; WINDOW]), [0.0; BANDS]);
    }

    #[test]
    fn reads_raw_and_au_streams() {
        let pcm: Vec<i16> = tone(94.0, 0.4, 4096).iter().map(|v| (v * 32767.0) as i16).collect();
        let raw: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut au = b".snd".to_vec();
        for v in [28u32, u32::MAX, 3, RATE as u32, 1, 0] {
            au.extend(v.to_be_bytes());
        }
        au.extend(pcm.iter().flat_map(|v| v.to_be_bytes()));
        for (name, data) in [("roh", raw), ("au", au)] {
            let l = Levels::default();
            listen(&data[..], &l.shared);
            let v = l.get();
            assert!(v[0] > 0.9 && v[4] < 0.4, "{name}: {v:?}");
        }
    }
}
