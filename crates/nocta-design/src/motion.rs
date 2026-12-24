//! Bewegung: kubische Bézier-Kurven aus den Tokens auswerten und einfache Animationen
//! (Start, Dauer, Kurve) – gemeinsam für Compositor und Shell-Clients.

use std::time::{Duration, Instant};

/// y-Wert der Kurve (x1, y1, x2, y2) an der Stelle x ∈ [0,1] (wie CSS cubic-bezier).
pub fn ease(c: [f32; 4], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.0 || x >= 1.0 {
        return x;
    }
    let [x1, y1, x2, y2] = c;
    let bez = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let dbez = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    // Newton, Rückfall auf Bisektion
    let mut t = x;
    for _ in 0..8 {
        let d = dbez(x1, x2, t);
        if d.abs() < 1e-6 {
            break;
        }
        t = (t - (bez(x1, x2, t) - x) / d).clamp(0.0, 1.0);
    }
    if (bez(x1, x2, t) - x).abs() > 1e-4 {
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..30 {
            t = (lo + hi) / 2.0;
            if bez(x1, x2, t) < x {
                lo = t
            } else {
                hi = t
            }
        }
    }
    bez(y1, y2, t)
}

/// Zeitlupe für Aufnahmen und Fehlersuche: NOCTA_ANIM_SLOW=6 macht alle Animationen der
/// Shell-Clients sechsmal langsamer (der Compositor liest dieselbe Variable).
pub fn slowdown() -> f32 {
    static F: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("NOCTA_ANIM_SLOW").ok().and_then(|v| v.parse().ok()).filter(|f: &f32| *f >= 1.0).unwrap_or(1.0))
}

/// Bereiche, die sich einzeln abschalten lassen (Schlüssel, Name in den Einstellungen).
/// Die Qt-Apps lesen dieselbe Datei (apps/shared/motion.h).
pub const AREAS: &[(&str, &str)] = &[
    ("open", "Fenster öffnen"),
    ("close", "Fenster schließen"),
    ("minimize", "Minimieren und Zurückholen"),
    ("maximize", "Maximieren und Andocken"),
    ("switcher", "Fensterwechsel (Alt+Tab)"),
    ("shell", "Dock, Leiste, Starter und Kontrollzentrum"),
    ("island", "Insel und Desktop-Widgets"),
    ("files", "Dateien (Ordner öffnen)"),
    ("appcenter", "App-Center"),
    ("apps", "Andere Nocta-Apps"),
];

/// Bewegungseinstellungen des Benutzers aus `~/.config/nocta/motion`:
/// `speed=1.5` (Tempo, 0,5–3; 2 = doppelt so schnell), `all=off` (Bewegung reduzieren: alles
/// aus), `off=open,close` (einzelne Bereiche aus).
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub speed: f32,
    pub all_off: bool,
    pub off: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { speed: 1.0, all_off: false, off: Vec::new() }
    }
}

impl Prefs {
    pub fn parse(src: &str) -> Prefs {
        let mut p = Prefs::default();
        for line in src.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k.trim() {
                "speed" => {
                    if let Ok(f) = v.trim().replace(',', ".").parse::<f32>() {
                        p.speed = f.clamp(0.5, 3.0);
                    }
                }
                "all" => p.all_off = v.trim() == "off",
                "off" => p.off = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                _ => {}
            }
        }
        p
    }
    pub fn to_file(&self) -> String {
        format!(
            "# Bewegung in Nocta (Einstellungen → Animationen)\nspeed={}\nall={}\noff={}\n",
            self.speed,
            if self.all_off { "off" } else { "on" },
            self.off.join(",")
        )
    }
    /// Läuft der Bereich überhaupt?
    pub fn enabled(&self, area: &str) -> bool {
        !self.all_off && !self.off.iter().any(|a| a == area)
    }
    /// Faktor auf die Dauer im Bereich; 0 = ohne Bewegung
    pub fn factor(&self, area: &str) -> f32 {
        if self.enabled(area) {
            1.0 / self.speed
        } else {
            0.0
        }
    }
}

pub fn prefs_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(base.join("nocta/motion"))
}

/// Aktuelle Einstellungen. Zwischengespeichert; die Datei wird höchstens einmal pro Sekunde
/// erneut geprüft (Änderungsdatum), damit Änderungen ohne Neustart greifen.
pub fn prefs() -> Prefs {
    use std::sync::Mutex;
    type Cache = Option<(Instant, Option<std::time::SystemTime>, Prefs)>;
    static C: Mutex<Cache> = Mutex::new(None);
    let mut c = C.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some((checked, _, p)) = c.as_ref() {
        if now.duration_since(*checked) < Duration::from_secs(1) {
            return p.clone();
        }
    }
    let path = prefs_path();
    let mtime = path.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
    let p = match c.as_ref() {
        Some((_, old, p)) if *old == mtime => p.clone(),
        _ => path.and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Prefs::parse(&s)).unwrap_or_default(),
    };
    *c = Some((now, mtime, p.clone()));
    p
}

/// Einstellungen speichern (nocta-ctl, Einstellungen-App)
pub fn save_prefs(p: &Prefs) -> std::io::Result<()> {
    let path = prefs_path().ok_or_else(|| std::io::Error::other("kein HOME"))?;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, p.to_file())
}

/// Bereich dieses Prozesses für [`Anim::new`] (z. B. "shell" in Dock und Leiste, "island" in der
/// Insel). Ohne Aufruf zählt nur Tempo und „alles aus“.
pub fn set_area(area: &'static str) {
    let _ = AREA.set(area);
}
static AREA: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

thread_local!(static INNER: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) });

/// `f` ausführen, wobei neue Animationen zum Bereich `area` gehören – für Flächen, die in einem
/// anderen Bereich stecken (die Insel läuft im Prozess der Leiste).
pub fn in_area<T>(area: &'static str, f: impl FnOnce() -> T) -> T {
    let old = INNER.replace(Some(area));
    let r = f();
    INNER.set(old);
    r
}

fn current_area() -> &'static str {
    INNER.get().or(AREA.get().copied()).unwrap_or("")
}

/// Dauer einer Animation von `ms` Millisekunden im Bereich `area` nach Tempo, Abschaltung
/// und Zeitlupe (NOCTA_ANIM_SLOW). Null heißt: sofort am Ziel.
pub fn scaled(area: &str, ms: u32) -> Duration {
    Duration::from_secs_f32(ms as f32 / 1000.0 * prefs().factor(area) * slowdown())
}

/// Eine laufende Animation von `from` nach `to`.
#[derive(Clone, Copy, Debug)]
pub struct Anim {
    pub from: f32,
    pub to: f32,
    pub start: Instant,
    pub dur: Duration,
    pub curve: [f32; 4],
    /// Bereich für Tempo/Abschaltung (Einstellungen → Animationen); leer = nur Tempo und „alles aus“
    pub area: &'static str,
}

impl Anim {
    pub fn new(from: f32, to: f32, ms: u32, curve: [f32; 4]) -> Self {
        Self::new_in(current_area(), from, to, ms, curve)
    }
    /// Wie `new`, aber im angegebenen Bereich (z. B. "switcher" im Compositor)
    pub fn new_in(area: &'static str, from: f32, to: f32, ms: u32, curve: [f32; 4]) -> Self {
        Anim { from, to, start: Instant::now(), dur: scaled(area, ms), curve, area }
    }
    /// Fester Wert (keine Bewegung)
    pub fn still(v: f32) -> Self {
        Anim { from: v, to: v, start: Instant::now(), dur: Duration::ZERO, curve: [0.0, 0.0, 1.0, 1.0], area: current_area() }
    }
    pub fn progress_at(&self, now: Instant) -> f32 {
        if self.dur.is_zero() {
            return 1.0;
        }
        (now.saturating_duration_since(self.start).as_secs_f32() / self.dur.as_secs_f32()).min(1.0)
    }
    pub fn value_at(&self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * ease(self.curve, self.progress_at(now))
    }
    pub fn value(&self) -> f32 {
        self.value_at(Instant::now())
    }
    pub fn done_at(&self, now: Instant) -> bool {
        self.progress_at(now) >= 1.0
    }
    pub fn done(&self) -> bool {
        self.done_at(Instant::now())
    }
    /// Neues Ziel ab dem aktuellen Wert (unterbrechbar, ohne Sprung)
    pub fn retarget(&mut self, to: f32, ms: u32, curve: [f32; 4]) {
        if (self.to - to).abs() < f32::EPSILON {
            return;
        }
        *self = Anim::new_in(self.area, self.value(), to, ms, curve);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_parse_scale_and_switch_off() {
        let p = Prefs::parse("speed=2\nall=on\noff=close, island\n");
        assert_eq!(p.speed, 2.0);
        assert!(p.enabled("open") && !p.enabled("close") && !p.enabled("island"));
        assert_eq!(p.factor("open"), 0.5);
        assert_eq!(p.factor("close"), 0.0);
        assert_eq!(Prefs::parse(&p.to_file()), p);
        // Grenzen und „alles aus“
        assert_eq!(Prefs::parse("speed=9").speed, 3.0);
        assert_eq!(Prefs::parse("speed=0,5").speed, 0.5);
        assert!(!Prefs::parse("all=off").enabled("open"));
        assert_eq!(Prefs::parse("").factor("x"), 1.0);
    }

    #[test]
    fn inner_area_ends_with_its_block() {
        assert_eq!(in_area("island", || (current_area(), in_area("apps", current_area), current_area())), ("island", "apps", "island"));
        assert_eq!(current_area(), "");
    }

    #[test]
    fn curves_hit_ends_and_shape() {
        let out = [0.16, 1.0, 0.3, 1.0];
        assert_eq!(ease(out, 0.0), 0.0);
        assert_eq!(ease(out, 1.0), 1.0);
        // ease-out: nach einem Viertel der Zeit schon deutlich mehr als die Hälfte gefüllt
        assert!(ease(out, 0.25) > 0.6, "{}", ease(out, 0.25));
        let linear = [0.0, 0.0, 1.0, 1.0];
        assert!((ease(linear, 0.37) - 0.37).abs() < 1e-3);
        // Feder schießt über 1 hinaus und kommt zurück
        let spring = [0.34, 1.32, 0.64, 1.0];
        let peak = (1..100).map(|i| ease(spring, i as f32 / 100.0)).fold(0.0, f32::max);
        assert!(peak > 1.02 && peak < 1.1, "{peak}");
    }

    #[test]
    fn anim_interpolates_and_retargets_without_jump() {
        let mut a = Anim::new(0.0, 10.0, 100, [0.0, 0.0, 1.0, 1.0]);
        let mid = a.start + Duration::from_millis(50);
        assert!((a.value_at(mid) - 5.0).abs() < 0.1);
        assert!(a.done_at(a.start + Duration::from_millis(100)));
        let before = a.value();
        a.retarget(0.0, 100, [0.0, 0.0, 1.0, 1.0]);
        assert!((a.value_at(a.start) - before).abs() < 0.5);
        assert_eq!(Anim::still(3.0).value(), 3.0);
    }
}
