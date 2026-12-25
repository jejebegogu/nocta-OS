//! Timer und Pomodoro: ein gemeinsamer Zustand für Insel, Desktop-Widgets und Mitteilungen.
//!
//! Der Zustand liegt in `~/.local/state/nocta/timers.json`, mit Endzeiten als Uhrzeit. So läuft ein
//! Timer nach Standby oder Neustart der Leiste richtig weiter, und Insel und Widget zeigen dasselbe.
//! Nur die Leiste ruft [`Timers::advance`] auf und meldet das Ende (eine Mitteilung, ein Klang).

use nocta_i18n::{pick, tr};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Jetzt in Millisekunden seit 1970
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Eine Zeitspanne, die läuft (`end`) oder angehalten ist (`left`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Countdown {
    pub total: i64,
    pub end: Option<i64>,
    pub left: i64,
}

impl Countdown {
    pub fn start(total: i64, now: i64) -> Self {
        Countdown { total, end: Some(now + total), left: total }
    }
    pub fn paused(total: i64) -> Self {
        Countdown { total, end: None, left: total }
    }
    pub fn left(&self, now: i64) -> i64 {
        self.end.map_or(self.left, |e| e - now).clamp(0, self.total)
    }
    pub fn running(&self) -> bool {
        self.end.is_some()
    }
    /// Verstrichener Anteil 0…1
    pub fn progress(&self, now: i64) -> f32 {
        1.0 - self.left(now) as f32 / self.total.max(1) as f32
    }
    pub fn toggle(&mut self, now: i64) {
        match self.end {
            Some(_) => {
                self.left = self.left(now);
                self.end = None;
            }
            None => self.end = Some(now + self.left),
        }
    }
    pub fn add(&mut self, ms: i64, now: i64) {
        let left = self.left(now) + ms;
        self.total = self.total.max(left);
        self.left = left;
        if self.end.is_some() {
            self.end = Some(now + left);
        }
    }
    fn json(&self) -> Value {
        json!({"total": self.total, "end": self.end, "left": self.left})
    }
    fn from(v: &Value) -> Option<Self> {
        let total = v["total"].as_i64().filter(|t| *t > 0)?;
        Some(Countdown { total, end: v["end"].as_i64(), left: v["left"].as_i64().unwrap_or(total).clamp(0, total) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    Break,
    LongBreak,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Focus => tr("Fokus"),
            Phase::Break => pick("Pause", "Break"),
            Phase::LongBreak => tr("Lange Pause"),
        }
    }
    fn id(self) -> &'static str {
        match self {
            Phase::Focus => "focus",
            Phase::Break => "break",
            Phase::LongBreak => "long",
        }
    }
}

/// Fokusrunden bis zur langen Pause
pub const ROUNDS: u32 = 4;
/// Wählbare Pläne in Minuten: (Fokus, Pause, lange Pause)
pub const PLANS: [(i64, i64, i64); 3] = [(25, 5, 15), (50, 10, 20), (15, 3, 10)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pomodoro {
    pub phase: Phase,
    /// Laufende Fokusrunde, 1…[`ROUNDS`]
    pub round: u32,
    pub count: Countdown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timers {
    pub timer: Option<Countdown>,
    pub pomodoro: Option<Pomodoro>,
    /// Vorgewählte Minuten für den nächsten Timer
    pub minutes: i64,
    /// Gewählter Plan (Index in [`PLANS`])
    pub plan: usize,
    /// Abgelaufener Timer, der noch nicht weggeklickt wurde
    pub ringing: bool,
}

impl Default for Timers {
    fn default() -> Self {
        Timers { timer: None, pomodoro: None, minutes: 5, plan: 0, ringing: false }
    }
}

/// Was gerade zu Ende gegangen ist
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    TimerDone,
    /// Neue Pomodoro-Phase
    Phase(Phase),
}

const MIN: i64 = 60_000;

impl Timers {
    pub fn path() -> Option<PathBuf> {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .map(|d| d.join("nocta/timers.json"))
    }

    pub fn load() -> Self {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Self::parse(&s)).unwrap_or_default()
    }

    pub fn parse(s: &str) -> Self {
        let v: Value = serde_json::from_str(s).unwrap_or(Value::Null);
        let p = &v["pomodoro"];
        Timers {
            timer: Countdown::from(&v["timer"]),
            pomodoro: Countdown::from(&p["count"]).map(|count| Pomodoro {
                phase: match p["phase"].as_str() {
                    Some("break") => Phase::Break,
                    Some("long") => Phase::LongBreak,
                    _ => Phase::Focus,
                },
                round: p["round"].as_u64().unwrap_or(1).clamp(1, ROUNDS as u64) as u32,
                count,
            }),
            minutes: v["minutes"].as_i64().unwrap_or(5).clamp(1, 600),
            plan: (v["plan"].as_u64().unwrap_or(0) as usize).min(PLANS.len() - 1),
            ringing: v["ringing"].as_bool().unwrap_or(false),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "timer": self.timer.map(|t| t.json()),
            "pomodoro": self.pomodoro.map(|p| json!({"phase": p.phase.id(), "round": p.round, "count": p.count.json()})),
            "minutes": self.minutes, "plan": self.plan, "ringing": self.ringing,
        })
    }

    pub fn save(&self) {
        let Some(p) = Self::path() else { return };
        if let Err(e) = crate::write_atomic(&p, &self.to_json().to_string()) {
            eprintln!("Timer nicht gespeichert: {e}");
        }
    }

    pub fn start_timer(&mut self, now: i64) {
        self.ringing = false;
        self.timer = Some(Countdown::start(self.minutes * MIN, now));
    }

    /// Vorwahl ändern: bis 10 Minuten in Einer-, darüber in Fünferschritten
    pub fn step_minutes(&mut self, up: bool) {
        let m = self.minutes;
        self.minutes = match (up, m) {
            (true, m) if m < 10 => m + 1,
            (true, m) => (m / 5 + 1) * 5,
            (false, m) if m <= 10 => m - 1,
            (false, m) => (m - 1) / 5 * 5,
        }
        .clamp(1, 600);
    }

    fn phase_ms(&self, p: Phase) -> i64 {
        let (f, b, l) = PLANS[self.plan];
        MIN * match p {
            Phase::Focus => f,
            Phase::Break => b,
            Phase::LongBreak => l,
        }
    }

    pub fn start_pomodoro(&mut self, now: i64) {
        self.pomodoro = Some(Pomodoro { phase: Phase::Focus, round: 1, count: Countdown::start(self.phase_ms(Phase::Focus), now) });
    }

    /// Nächste Phase; `at`: Zeitpunkt, ab dem sie läuft
    pub fn next_phase(&mut self, at: i64) -> Option<Phase> {
        let p = self.pomodoro?;
        let (phase, round) = match p.phase {
            Phase::Focus if p.round >= ROUNDS => (Phase::LongBreak, p.round),
            Phase::Focus => (Phase::Break, p.round),
            Phase::Break => (Phase::Focus, p.round + 1),
            Phase::LongBreak => (Phase::Focus, 1),
        };
        self.pomodoro = Some(Pomodoro { phase, round, count: Countdown::start(self.phase_ms(phase), at) });
        Some(phase)
    }

    /// Abgelaufenes weiterschalten. Nach langem Standby wird die nächste Phase nicht nachgeholt,
    /// sondern beginnt jetzt.
    pub fn advance(&mut self, now: i64) -> Vec<Event> {
        let mut ev = Vec::new();
        if self.timer.is_some_and(|t| t.end.is_some_and(|e| e <= now)) {
            self.timer = None;
            self.ringing = true;
            ev.push(Event::TimerDone);
        }
        if let Some(e) = self.pomodoro.and_then(|p| p.count.end).filter(|e| *e <= now) {
            let at = if now - e < 2000 { e } else { now };
            if let Some(p) = self.next_phase(at) {
                ev.push(Event::Phase(p));
            }
        }
        ev
    }
}

/// „4:59“, „1:02:03“; angefangene Sekunden zählen voll (ein 5-Minuten-Timer beginnt mit 5:00)
pub fn clock_text(ms: i64) -> String {
    let s = (ms + 999).max(0) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Klang beim Ablaufen: zwei weiche Töne als WAV (16 Bit, mono), einmal erzeugt
fn chime() -> Vec<u8> {
    const RATE: usize = 44_100;
    let mut pcm = vec![0f32; RATE * 2];
    for (start, freq) in [(0.0, 659.26), (0.18, 880.0), (0.36, 1318.5)] {
        let s0 = (start * RATE as f32) as usize;
        for (i, p) in pcm.iter_mut().skip(s0).enumerate() {
            let t = i as f32 / RATE as f32;
            let env = (t / 0.008).min(1.0) * (-t * 3.2).exp();
            let w = std::f32::consts::TAU * freq * t;
            *p += env * (w.sin() + 0.25 * (2.0 * w).sin() + 0.08 * (3.0 * w).sin()) * 0.22;
        }
    }
    let data: Vec<u8> = pcm.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend((RATE as u32).to_le_bytes());
    wav.extend((RATE as u32 * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    wav
}

/// Ende melden: Mitteilung (auch bei „Nicht stören“ im Verlauf) und Klang über PipeWire
pub fn announce(e: &Event) {
    let (title, body) = match e {
        Event::TimerDone => (tr("Timer abgelaufen"), tr("Die Zeit ist um.")),
        Event::Phase(Phase::Focus) => (tr("Weiter geht’s"), tr("Die Pause ist vorbei, neue Fokusrunde.")),
        Event::Phase(Phase::Break) => (tr("Kurze Pause"), tr("Fokusrunde geschafft. Steh kurz auf.")),
        Event::Phase(Phase::LongBreak) => (tr("Lange Pause"), tr("Vier Runden geschafft.")),
    };
    std::thread::spawn(move || {
        if !crate::notify::dnd() {
            let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("nocta");
            let wav = dir.join("timer.wav");
            let ready = wav.exists() || (std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&wav, chime()).is_ok());
            if ready {
                let _ = std::process::Command::new("pw-play")
                    .arg(&wav)
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map(|mut c| std::thread::spawn(move || c.wait()));
            }
        }
        let _ = std::process::Command::new("notify-send").args(["-a", tr("Timer"), title, body]).status();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_pauses_and_resumes_without_losing_time() {
        let mut c = Countdown::start(60_000, 1_000);
        assert_eq!(c.left(11_000), 50_000);
        c.toggle(11_000);
        assert_eq!(c.left(99_000), 50_000, "angehalten");
        c.toggle(100_000);
        assert_eq!(c.left(110_000), 40_000);
        c.add(60_000, 110_000);
        assert_eq!((c.left(110_000), c.total), (100_000, 100_000));
        assert!((0.0..=1.0).contains(&c.progress(999_999_999)));
    }

    #[test]
    fn timer_rings_once() {
        let mut t = Timers { minutes: 1, ..Default::default() };
        t.start_timer(0);
        assert!(t.advance(59_999).is_empty());
        assert_eq!(t.advance(60_000), [Event::TimerDone]);
        assert!(t.ringing && t.timer.is_none());
        assert!(t.advance(60_001).is_empty());
    }

    #[test]
    fn pomodoro_runs_four_rounds_then_long_break() {
        let mut t = Timers::default();
        t.start_pomodoro(0);
        let mut now = 0;
        let mut seen = Vec::new();
        for _ in 0..8 {
            now = t.pomodoro.unwrap().count.end.unwrap();
            for e in t.advance(now) {
                seen.push(e);
            }
        }
        let long = seen.iter().filter(|e| **e == Event::Phase(Phase::LongBreak)).count();
        assert_eq!((seen.len(), long), (8, 1));
        assert_eq!((t.pomodoro.unwrap().phase, t.pomodoro.unwrap().round), (Phase::Focus, 1));
        // Nach langem Standby beginnt die nächste Phase jetzt, statt mehrere zu überspringen
        let late = now + 10 * 3_600_000;
        assert_eq!(t.advance(late).len(), 1);
        assert_eq!(t.pomodoro.unwrap().count.left(late), 5 * MIN);
    }

    #[test]
    fn state_survives_json_and_garbage() {
        let mut t = Timers { minutes: 12, plan: 1, ringing: true, ..Default::default() };
        t.start_pomodoro(5);
        t.timer = Some(Countdown::paused(30_000));
        assert_eq!(Timers::parse(&t.to_json().to_string()), t);
        assert_eq!(Timers::parse("kaputt"), Timers::default());
    }

    #[test]
    fn clock_text_and_steps() {
        assert_eq!(clock_text(300_000), "5:00");
        assert_eq!(clock_text(299_001), "5:00");
        assert_eq!(clock_text(0), "0:00");
        assert_eq!(clock_text(3_723_000), "1:02:03");
        let mut t = Timers { minutes: 9, ..Default::default() };
        let mut v = vec![];
        for up in [true, true, false, false] {
            t.step_minutes(up);
            v.push(t.minutes);
        }
        assert_eq!(v, [10, 15, 10, 9]);
    }
}
