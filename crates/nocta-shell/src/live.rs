//! Lebendiger Zustand hinter Insel und Desktop-Widgets: Wiedergabe, Timer, Rechner, Wetter,
//! Termine, Auslastung. Leiste und Widgets halten je ein [`Live`]; was beide zeigen (Timer), steht
//! in einer gemeinsamen Datei.

use crate::agenda::Agenda;
use crate::build_vm::{self, Vm};
use crate::calc::Calc;
use crate::canvas::Rect;
use crate::pages::{Hit, Page};
use crate::player::{self, Cmd, Cover, Track};
use crate::timers::{self, now_ms, Timers};
use crate::weather::{Place, Weather};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Was ein Hintergrundfaden langsam nachlädt (Netz)
#[derive(Clone, Default, PartialEq)]
pub struct Slow {
    pub place: bool,
    pub weather: Option<Weather>,
    pub agenda: Agenda,
}

pub struct Live {
    pub player: player::Handle,
    pub track: Option<Track>,
    /// Cover des vorigen Lieds, solange umgeblättert wird
    pub last_cover: Option<Arc<Cover>>,
    /// Gezogene, noch nicht losgelassene Stelle im Lied (0…1)
    pub seek: Option<f32>,
    pub timers: Timers,
    timers_seen: Option<SystemTime>,
    pub calc: Calc,
    /// Mathe-Teil des Rechners ausgeklappt
    pub math: bool,
    /// Hier merkt sich der Rechner Mathe-Teil und Winkelmaß
    calc_file: Option<std::path::PathBuf>,
    pub copied: Option<Instant>,
    pub slow: Arc<Mutex<Slow>>,
    /// Bau-VM dieses PCs (Widget „Nocta-Bau“)
    pub build: Arc<Mutex<build_vm::State>>,
    /// Verlauf der Auslastung (CPU, RAM) in Prozent, neueste zuletzt
    pub load: Vec<(f32, f32)>,
    last_stat: Option<(u64, u64)>,
    /// Monatsblatt: Abstand zum aktuellen Monat
    pub month: i32,
    /// Fensterfläche statt Browser für Google Kalender
    pub calendar_window: bool,
    /// Kreise und Balken der Zeiten füllen sich (sonst leeren sie sich)
    pub fill: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Drag,
    Up,
}

fn mtime() -> Option<SystemTime> {
    Timers::path().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())
}

impl Live {
    pub fn new(player: player::Handle) -> Live {
        Live {
            track: player.get(),
            player,
            last_cover: None,
            seek: None,
            timers: Timers::load(),
            timers_seen: mtime(),
            calc: Calc::default(),
            math: false,
            calc_file: None,
            copied: None,
            slow: Arc::default(),
            build: Arc::default(),
            load: Vec::new(),
            last_stat: None,
            month: 0,
            calendar_window: false,
            fill: true,
        }
    }

    /// Netzdaten laden: Wetter und Termine, nur wenn `want` sie braucht und sie eingerichtet sind
    pub fn spawn_slow(&self, want: impl Fn() -> (bool, bool) + Send + 'static, wake: impl Fn() + Send + 'static) {
        let slow = self.slow.clone();
        std::thread::spawn(move || {
            let mut reader = crate::agenda::Reader::default();
            loop {
                let (weather, agenda) = want();
                let place = Place::load();
                let next = Slow {
                    place: place.is_some(),
                    weather: place.filter(|_| weather).and_then(|p| crate::weather::load(&p, now_ms() / 1000)),
                    agenda: if agenda { reader.read() } else { Agenda { configured: crate::agenda::configured(), ..Default::default() } },
                };
                let changed = {
                    let mut s = slow.lock().unwrap();
                    let c = *s != next;
                    *s = next;
                    c
                };
                if changed {
                    wake();
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        });
    }

    /// Stand der Bau-VM verfolgen, solange `want` ihn braucht
    pub fn spawn_build(&self, want: impl Fn() -> bool + Send + 'static, wake: impl Fn() + Send + 'static) {
        let build = self.build.clone();
        std::thread::spawn(move || loop {
            if want() {
                let next = build_vm::State::read();
                let old = std::mem::replace(&mut *build.lock().unwrap(), next.clone());
                if old != next {
                    wake();
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        });
    }

    pub fn build(&self) -> build_vm::State {
        self.build.lock().unwrap().clone()
    }

    pub fn apply(&mut self, c: &crate::island::Config) {
        (self.calendar_window, self.fill) = (c.calendar_window, c.fill);
    }

    /// Gefüllter Anteil einer Zeit, von der `p` schon um ist
    pub fn filled(&self, p: f32) -> f32 {
        if self.fill {
            p
        } else {
            1.0 - p
        }
    }

    pub fn slow(&self) -> Slow {
        self.slow.lock().unwrap().clone()
    }

    /// Player und Timer-Datei nachlesen
    pub fn refresh(&mut self) {
        let next = self.player.get();
        let url = |t: &Option<Track>| t.as_ref().and_then(|t| t.cover.as_ref()).map(|c| c.url.clone());
        if url(&next) != url(&self.track) {
            self.last_cover = self.track.as_ref().and_then(|t| t.cover.clone());
        }
        if next.as_ref().map(Track::key) != self.track.as_ref().map(Track::key) {
            self.seek = None;
        }
        self.track = next;
        let m = mtime();
        if m != self.timers_seen {
            self.timers_seen = m;
            self.timers = Timers::load();
        }
    }

    fn save_timers(&mut self) {
        self.timers.save();
        self.timers_seen = mtime();
    }

    /// Nur in der Leiste: Abgelaufenes weiterschalten und melden
    pub fn advance_timers(&mut self) -> Vec<timers::Event> {
        let ev = self.timers.advance(now_ms());
        if !ev.is_empty() {
            self.save_timers();
            ev.iter().for_each(timers::announce);
        }
        ev
    }

    /// Auslastung messen (einmal je Sekunde aufrufen)
    pub fn sample_load(&mut self) {
        let read = |p: &str| std::fs::read_to_string(p).ok();
        let now = read("/proc/stat").as_deref().and_then(crate::bar::parse_stat);
        let cpu = match (self.last_stat, now) {
            (Some((a0, t0)), Some((a1, t1))) if t1 > t0 => a1.saturating_sub(a0) as f32 * 100.0 / (t1 - t0) as f32,
            _ => 0.0,
        };
        self.last_stat = now;
        let mem = read("/proc/meminfo").as_deref().and_then(crate::bar::parse_mem);
        let ram = mem.map_or(0.0, |(u, t)| u as f32 * 100.0 / t.max(1) as f32);
        self.load.push((cpu, ram));
        if self.load.len() > 60 {
            self.load.remove(0);
        }
    }

    /// Klickfläche ausführen. Regler wirken beim Ziehen, alles andere beim Loslassen.
    pub fn act(&mut self, h: Hit, r: Rect, x: f32, phase: Phase) {
        let frac = ((x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
        match h {
            Hit::Seek => {
                let len = self.track.as_ref().map_or(0, |t| t.length);
                if len > 0 && self.track.as_ref().is_some_and(|t| t.can_seek) {
                    self.seek = Some(frac);
                    if phase == Phase::Up {
                        self.player.send(Cmd::SeekTo((frac as f64 * len as f64) as i64));
                        self.seek = None;
                        self.refresh();
                    }
                }
                return;
            }
            Hit::Volume => {
                if let Some(v) = self.track.as_ref().and_then(|t| t.volume.clone()) {
                    self.player.send(Cmd::Volume(crate::control::snap_full(frac * v.max).min(v.max)));
                    self.refresh();
                }
                return;
            }
            _ if phase != Phase::Up => return,
            _ => {}
        }
        let now = now_ms();
        let before = self.timers.clone();
        match h {
            Hit::PlayPause => self.player.send(Cmd::PlayPause),
            Hit::Next => self.player.send(Cmd::Next),
            Hit::Previous => self.player.send(Cmd::Previous),
            Hit::Back => self.player.send(Cmd::SeekBy(-10_000)),
            Hit::Forward => self.player.send(Cmd::SeekBy(10_000)),
            Hit::Mute => self.player.send(Cmd::Mute),
            Hit::Shuffle => {
                if let Some(on) = self.player.get().and_then(|t| t.shuffle) {
                    self.player.send(Cmd::Shuffle(!on));
                }
            }
            Hit::Repeat => {
                if let Some(r) = self.player.get().and_then(|t| t.repeat) {
                    self.player.send(Cmd::Repeat(r.next()));
                }
            }
            Hit::Minutes(m) => self.timers.minutes = m as i64,
            Hit::Fewer => self.timers.step_minutes(false),
            Hit::More => self.timers.step_minutes(true),
            Hit::TimerStart => self.timers.start_timer(now),
            Hit::TimerPause => {
                if let Some(t) = &mut self.timers.timer {
                    t.toggle(now)
                }
            }
            Hit::TimerAdd => match &mut self.timers.timer {
                Some(t) => t.add(60_000, now),
                None => {
                    // Nach dem Klingeln: eine Minute Aufschub
                    self.timers.ringing = false;
                    self.timers.timer = Some(timers::Countdown::start(60_000, now));
                }
            },
            Hit::TimerStop => (self.timers.timer, self.timers.ringing) = (None, false),
            Hit::Plan(i) => self.timers.plan = i as usize % timers::PLANS.len(),
            Hit::PomoStart => self.timers.start_pomodoro(now),
            Hit::PomoPause => {
                if let Some(p) = &mut self.timers.pomodoro {
                    p.count.toggle(now)
                }
            }
            Hit::PomoSkip => {
                self.timers.next_phase(now);
            }
            Hit::PomoStop => self.timers.pomodoro = None,
            Hit::Key(c) => self.key(c),
            Hit::Math | Hit::Angle => {
                if h == Hit::Math {
                    self.math = !self.math;
                } else {
                    self.calc.rad = !self.calc.rad;
                }
                if let Some(p) = &self.calc_file {
                    let s = format!("mathe={}\nbogenmass={}\n", self.math as u8, self.calc.rad as u8);
                    if let Err(e) = crate::write_atomic(p, &s) {
                        eprintln!("nocta: Rechner merkt sich die Ansicht nicht: {e}");
                    }
                }
            }
            Hit::Copy => self.copy(),
            Hit::Month(d) => self.month = if d == 0 { 0 } else { self.month + d as i32 },
            Hit::Setup => settings("Widgets"),
            Hit::Calendar => {
                if self.slow().agenda.configured {
                    crate::agenda::open_calendar(self.calendar_window)
                } else {
                    settings("Widgets")
                }
            }
            Hit::System => {
                spawn("nocta-tasks", &[]);
            }
            Hit::BuildStart | Hit::BuildPause => {
                let on = h == Hit::BuildStart;
                if build_vm::switch(on) {
                    // Gleich zeigen, der Hintergrundfaden liest den echten Stand nach
                    self.build.lock().unwrap().vm = if on { Vm::Starting } else { Vm::Stopping };
                }
            }
            Hit::BuildView => {
                // Schon offen: das Fenster holen statt eines zweiten
                let open = crate::ipc(&serde_json::json!({"cmd": "activate_app", "app_id": "nocta-build-view"}));
                if !open.is_some_and(|v| v["ok"] == true) {
                    spawn("nocta-build-view", &[]);
                }
            }
            Hit::Seek | Hit::Volume | Hit::Tab(_) | Hit::Open(_) | Hit::Text => {}
        }
        if self.timers != before {
            self.save_timers();
        }
        self.refresh();
    }

    /// Alles, was eine Seite gerade zeigt, als Vergleichstext: Ändert er sich, wird neu gezeichnet.
    /// `open`: ganze Seite (mit Spielzeit und Uhr), sonst nur die Kurzform der Insel.
    pub fn page_key(&self, p: Page, open: bool) -> String {
        let now = now_ms();
        match p {
            Page::Media => {
                let t = self.track.as_ref().map(|t| {
                    let at = if open { t.position() / 250 } else { 0 };
                    let v = t.volume.as_ref().map(|v| ((v.level * 100.0) as i32, v.muted));
                    (&t.title, &t.artist, t.playing, t.cover.as_ref().map(|c| &c.url), at, v)
                });
                format!("{t:?}")
            }
            Page::Timer => {
                let t = &self.timers;
                let c = t.timer.map(|c| (timers::clock_text(c.left(now)), c.running()));
                format!("{c:?}{}{}{}", t.minutes, t.ringing, self.fill)
            }
            Page::Pomodoro => {
                let p = self.timers.pomodoro.map(|p| (timers::clock_text(p.count.left(now)), p.phase, p.count.running()));
                format!("{p:?}{}{}", self.timers.plan, self.fill)
            }
            Page::Calc => format!("{:?}{}{}", self.calc, self.math, self.copied.is_some_and(|c| c.elapsed() < Duration::from_secs(2))),
            Page::Weather => {
                let s = self.slow();
                format!("{}{:?}", s.place, s.weather.map(|w| (w.place, w.temp, w.code, w.day)))
            }
            Page::Agenda => {
                let s = self.slow();
                format!("{:?}{}", s.agenda, if open { now / 60_000 } else { 0 })
            }
        }
    }

    /// Ansicht des Rechners laden und künftig merken; `place` trennt Insel und Schreibtisch
    pub fn remember_calc(&mut self, place: &str) {
        self.calc_file = Timers::path().map(|p| p.with_file_name(format!("rechner-{place}")));
        let s = self.calc_file.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        self.math = s.lines().any(|l| l == "mathe=1");
        self.calc.rad = s.lines().any(|l| l == "bogenmass=1");
    }

    pub fn key(&mut self, c: char) {
        self.copied = None;
        self.calc.key(c);
    }

    /// Ergebnis in die Zwischenablage
    pub fn copy(&mut self) {
        let Some(s) = self.calc.result() else { return };
        // wl-copy bleibt im Hintergrund, bis etwas anderes kopiert wird
        if spawn("wl-copy", &["--", &s.replace('−', "-")]) {
            self.copied = Some(Instant::now());
        }
    }
}

pub fn settings(page: &str) {
    spawn("nocta-settings", &["--page", page]);
}

pub fn spawn(prog: &str, args: &[&str]) -> bool {
    match std::process::Command::new(prog).args(args).spawn() {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait());
            true
        }
        Err(e) => {
            eprintln!("{prog} nicht startbar: {e}");
            false
        }
    }
}
