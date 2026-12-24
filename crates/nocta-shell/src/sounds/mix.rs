//! Klangstil „Selbst gemischt“ (D-062): Jeder Klang besteht aus bis zu vier Spuren (Kick, Wusch, warmer
//! und glatter Ton, erzeugt von `design/sounds/generate.py`). Regler für Filter, Tonhöhe, Spuren,
//! Einsatz und Länge mischen sie beim Abspielen; das dauert wenige Millisekunden.

use super::read_wav;
use serde_json::{json, Value};
use std::path::Path;

/// Ein Regler: Kennung, Name, Bereich, Schritt, Einheit
pub struct Knob {
    pub id: &'static str,
    pub name: &'static str,
    pub min: u16,
    pub max: u16,
    pub step: u16,
    pub unit: &'static str,
}

const fn knob(id: &'static str, name: &'static str, min: u16, max: u16, step: u16, unit: &'static str) -> Knob {
    Knob { id, name, min, max, step, unit }
}

pub const KNOBS: [Knob; 8] = [
    knob("filter", "Höhen-Filter", 90, 1500, 10, "Hz"),
    knob("tonhoehe", "Tonhöhe", 50, 150, 5, "%"),
    knob("kick", "Kick", 0, 150, 5, "%"),
    knob("wusch", "Wusch", 0, 150, 5, "%"),
    knob("ton", "Warmer Ton", 0, 150, 5, "%"),
    knob("glatt", "Glatter Ton", 0, 150, 5, "%"),
    knob("einsatz", "Weicher Einsatz", 0, 120, 5, "ms"),
    knob("laenge", "Länge", 30, 100, 5, "%"),
];

/// Reglerstellungen in der Reihenfolge von [`KNOBS`]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mix(pub [u16; 8]);

pub const PRESETS: [(&str, &str, Mix); 5] = [
    ("dumpf", "Dumpf mit Kick", Mix([200, 100, 100, 20, 60, 0, 10, 80])),
    ("kick", "Nur Kick", Mix([160, 100, 120, 0, 0, 0, 5, 70])),
    ("glatt", "Nur glatter Ton", Mix([260, 85, 0, 0, 0, 100, 30, 100])),
    ("beides", "Kick und glatter Ton", Mix([220, 85, 80, 0, 0, 90, 10, 90])),
    ("tief", "Ganz tief", Mix([130, 70, 70, 0, 40, 60, 25, 90])),
];

/// Spuren und der Platz ihres Reglers in [`KNOBS`]
const STEMS: [(&str, usize); 4] = [("kick", 2), ("wusch", 3), ("ton", 4), ("glatt", 5)];
const RATE: usize = 16000;

impl Default for Mix {
    fn default() -> Self {
        PRESETS[0].2
    }
}

impl Mix {
    pub fn parse(v: &Value) -> Mix {
        let mut m = Mix::default();
        for (i, k) in KNOBS.iter().enumerate() {
            if let Some(x) = v[k.id].as_f64() {
                m.0[i] = (x.clamp(0.0, 9999.0) as u16).clamp(k.min, k.max);
            }
        }
        m
    }

    pub fn to_json(self) -> Value {
        KNOBS.iter().zip(self.0).map(|(k, v)| (k.id.to_string(), json!(v))).collect::<serde_json::Map<_, _>>().into()
    }

    /// Regler `id` stellen; false, wenn es ihn nicht gibt oder der Wert keine Zahl ist
    pub fn set(&mut self, id: &str, value: &str) -> bool {
        let Some(i) = KNOBS.iter().position(|k| k.id == id) else { return false };
        let Some(v) = value.parse::<f64>().ok().filter(|v| v.is_finite()) else { return false };
        self.0[i] = (v.round().clamp(0.0, 9999.0) as u16).clamp(KNOBS[i].min, KNOBS[i].max);
        true
    }

    /// Kurzform für den Dateinamen des fertigen Klangs
    pub fn code(self) -> String {
        self.0.map(|v| v.to_string()).join("-")
    }
}

/// Tiefpass zweiter Ordnung (RBJ), Güte in dB wie im Web-Audio-Standard: So klingt es wie auf der Probehörseite.
fn lowpass(x: &mut [f32], hz: f32, q_db: f32) {
    let w = std::f32::consts::TAU * hz / RATE as f32;
    let (sin, cos) = w.sin_cos();
    let alpha = sin / (2.0 * 10f32.powf(q_db / 20.0));
    let a0 = 1.0 + alpha;
    let (b1, a1, a2) = ((1.0 - cos) / a0, -2.0 * cos / a0, (1.0 - alpha) / a0);
    let b0 = b1 / 2.0;
    let (mut s1, mut s2) = (0.0, 0.0);
    for v in x {
        let y = b0 * *v + s1;
        s1 = b1 * *v - a1 * y + s2;
        s2 = b0 * *v - a2 * y;
        *v = y;
    }
}

/// Spuren einer Aktion mischen. `loud`: Lautheit gegenüber Meldungen in dB. Liefert Stereo-Samples.
pub fn render(stems: &[(Vec<f32>, f32)], mix: Mix, loud: f32) -> (Vec<i16>, usize) {
    let [filter, pitch, _, _, _, _, attack, length] = mix.0.map(f32::from);
    let (speed, length, rate) = (pitch / 100.0, length / 100.0, RATE as f32);
    let longest = stems.iter().map(|s| s.0.len()).max().unwrap_or(0) as f32 / rate;
    let dur = longest / speed * length + 0.15;
    let mut x = vec![0f32; (dur * rate) as usize];
    for (data, g) in stems {
        for (i, v) in x.iter_mut().enumerate() {
            let p = i as f32 * speed;
            let k = p as usize;
            let Some(b) = data.get(k + 1) else { break };
            *v += g * (data[k] + (b - data[k]) * p.fract());
        }
    }
    for q in [-5.8, -4.4, -0.6, 5.2] {
        lowpass(&mut x, filter, q);
    }
    // Einsatz; kürzer als 100 % klingt früher aus
    let attack = (attack / 1000.0).max(0.003);
    let hold = attack.max(dur * 0.25);
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f32 / rate;
        let fall = if length < 1.0 && t > hold { (-(t - hold) / (dur * 0.22)).exp() } else { 1.0 };
        *v *= (t / attack).min(1.0) * fall * ((dur - t) / 0.03).clamp(0.0, 1.0);
    }
    // Jede Einstellung gleich laut: lauteste 50 ms auf den Zielwert, ohne zu übersteuern
    let w = RATE / 20;
    let (mut sum, mut best, mut peak) = (0f64, 0f64, 1e-6f32);
    for i in 0..x.len() {
        sum += (x[i] as f64).powi(2) - if i >= w { (x[i - w] as f64).powi(2) } else { 0.0 };
        best = best.max(sum / w as f64);
        peak = peak.max(x[i].abs());
    }
    let rms = best.sqrt() as f32;
    let g = if rms > 1e-5 { (0.17 * 10f32.powf(loud / 40.0) / rms).min(0.5 / peak) } else { 0.0 };
    (x.iter().flat_map(|v| [(v * g * 32767.0) as i16; 2]).collect(), RATE)
}

/// Spuren einer Aktion aus `dir` laden und mischen
pub fn load(dir: &Path, id: &str, mix: Mix) -> Option<(Vec<i16>, usize)> {
    let levels: Value = serde_json::from_slice(&std::fs::read(dir.join("pegel.json")).ok()?).ok()?;
    let loud = levels[id].as_f64()? as f32;
    let mut stems = Vec::new();
    for (name, knob) in STEMS {
        let g = mix.0[knob] as f32 / 100.0;
        // Nicht jeder Klang hat jede Spur
        let Ok(data) = std::fs::read(dir.join(format!("{id}.{name}.wav"))) else { continue };
        let (pcm, _) = read_wav(&data)?;
        stems.push((pcm.chunks_exact(2).map(|s| s[0] as f32 / 32768.0).collect(), g));
    }
    // Manche Klänge haben die gewählten Spuren nicht (Ruhemodus hat keinen Kick): dann der glatte Ton statt Stille
    let wanted = STEMS.iter().any(|(_, knob)| mix.0[*knob] > 0);
    if wanted && stems.iter().all(|s: &(Vec<f32>, f32)| s.1 == 0.0) {
        stems.last_mut()?.1 = 1.0;
    }
    stems.retain(|s| s.1 > 0.0); // stumme Spuren sollen den Klang nicht verlängern
    Some(render(&stems, mix, loud))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::EVENTS;

    fn dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../system/overlay/usr/share/nocta/sounds/mix")
    }

    /// Lautstärke bei `hz` (Goertzel)
    fn at(x: &[i16], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in x.chunks_exact(2).enumerate() {
            let (sin, cos) = (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin_cos();
            re += s[0] as f32 * cos;
            im += s[0] as f32 * sin;
        }
        re.hypot(im)
    }

    #[test]
    fn every_event_mixes_in_every_preset() {
        for e in &EVENTS {
            for (name, _, m) in PRESETS {
                let (x, rate) = load(&dir(), e.id, m).expect(e.id);
                let peak = x.iter().map(|s| s.unsigned_abs()).max().unwrap();
                assert!(peak > 1000 && peak < 17000, "{}/{name}: Spitze {peak}", e.id);
                assert!(x.len() / 2 < rate * 3, "{}/{name}: zu lang", e.id);
            }
        }
    }

    #[test]
    fn filter_removes_highs_and_pitch_shifts() {
        let tone = |hz: f32| (0..RATE).map(|i| (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin() * 0.3).collect::<Vec<_>>();
        let both: Vec<f32> = tone(100.0).iter().zip(tone(800.0)).map(|(a, b)| a + b).collect();
        let mut m = Mix([200, 100, 100, 0, 0, 0, 5, 100]);
        let (x, _) = render(&[(both.clone(), 1.0)], m, 0.0);
        assert!(at(&x, 800.0) < at(&x, 100.0) / 3000.0, "800 Hz sind weg");
        m.0[0] = 1500;
        let (x, _) = render(&[(both, 1.0)], m, 0.0);
        assert!(at(&x, 800.0) > at(&x, 100.0) / 2.0, "offener Filter lässt sie durch");
        m.0[1] = 50;
        let (x, _) = render(&[(tone(400.0), 1.0)], m, 0.0);
        assert!(at(&x, 200.0) > at(&x, 400.0) * 20.0);
    }

    #[test]
    fn all_knobs_down_is_silent_and_values_are_clamped() {
        let (x, _) = load(&dir(), "error", Mix([200, 100, 0, 0, 0, 0, 0, 30])).unwrap();
        assert!(x.iter().all(|s| *s == 0));
        let mut m = Mix::default();
        assert!(m.set("filter", "99999") && m.0[0] == 1500);
        assert!(!m.set("filter", "NaN") && !m.set("quatsch", "1"));
        assert_eq!(Mix::parse(&m.to_json()), m);
        assert_eq!(Mix::parse(&json!({"kick": -5})).0[2], 0);
    }
}
