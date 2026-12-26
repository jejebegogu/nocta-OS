//! Windows-Aufgabenplanung: Aufgaben ablegen, ihre Zeiten berechnen und sie starten.
//!
//! Quelle: Microsoft-Dokumentation „Task Scheduler Schema“ (TaskSettings, Trigger, Exec) und
//! „schtasks“. Jede Aufgabe ist wie unter Windows eine XML-Datei in `C:\Windows\System32\Tasks`.
//! Der Planer (`nocta-run --tasks`) läuft in der Sitzung, solange es Aufgaben gibt. Alle Aufgaben
//! laufen als angemeldeter Benutzer, auch wenn sie SYSTEM verlangen; ein anderes Konto hat Nocta
//! für Windows-Programme nicht. „Beim Start“ heißt deshalb: beim Anmelden. Auslöser, die Nocta
//! nicht bemerken kann (Leerlauf, Ereignisprotokoll, Sperren), starten nichts; `schtasks` sagt das
//! beim Anlegen (KI-PE-088).

use crate::win::msxml::tree::{Id, Kind, Rules, Tree};
use crate::win::{advapi32, paths, process, sysinfo};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const NAMESPACE: &str = "http://schemas.microsoft.com/windows/2004/02/mit/task";
const FOLDER: &str = "C:\\Windows\\System32\\Tasks";
/// So oft sieht der Planer nach; Windows verspricht für Aufgaben auch nur die Minute
const ROUND: i64 = 60;
/// Später als das gilt ein Termin als verpasst (nur mit StartWhenAvailable nachgeholt)
const LATE: i64 = 5 * 60;
const DAY: i64 = 86_400;
/// Rückgabewerte des Planers aus `winerror.h`
pub const STILL_RUNNING: u32 = 0x0004_1301;
pub const NEVER_RUN: u32 = 0x0004_1303;
const TERMINATED: u32 = 0x0004_1306;

// ---- Zeiten ------------------------------------------------------------------------------------------------

/// Ortszeit als Bestandteile (Monat 1–12, Wochentag 0 = Sonntag)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub weekday: u32,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
pub fn local(t: i64) -> Local {
    // SAFETY: localtime_r liest die Zeit und schreibt in die eigene Struktur
    let t = unsafe {
        let mut out: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut out);
        out
    };
    Local {
        year: t.tm_year + 1900,
        month: t.tm_mon as u32 + 1,
        day: t.tm_mday as u32,
        hour: t.tm_hour as u32,
        minute: t.tm_min as u32,
        second: t.tm_sec as u32,
        weekday: t.tm_wday as u32,
    }
}
/// Zeitpunkt zu einer Ortszeit; Tage außerhalb des Monats rechnet `mktime` um
pub fn moment(year: i32, month: u32, day: i64, second_of_day: i64) -> i64 {
    // SAFETY: mktime liest und schreibt nur die eigene Struktur
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        t.tm_year = year - 1900;
        t.tm_mon = month as i32 - 1;
        t.tm_mday = day as i32;
        t.tm_hour = (second_of_day / 3600) as i32;
        t.tm_min = (second_of_day / 60 % 60) as i32;
        t.tm_sec = (second_of_day % 60) as i32;
        t.tm_isdst = -1;
        libc::mktime(&mut t)
    }
}
/// `2026-12-26T13:30:00`, wahlweise mit Bruchteilen und `Z` oder `+01:00`
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, rest) = s.split_once('T').unwrap_or((s, "00:00:00"));
    let mut d = date.split('-').map(|p| p.parse::<u32>().ok());
    let (year, month, day) = (d.next()??, d.next()??, d.next()??);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let cut = rest.find(['Z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(cut);
    let mut c = clock.split(':').map(|p| p.split('.').next()?.parse::<i64>().ok());
    let second = c.next()?? * 3600 + c.next()?? * 60 + c.next().flatten().unwrap_or(0);
    if zone.is_empty() {
        return Some(moment(year as i32, month, day as i64, second));
    }
    let offset = match zone.strip_prefix('Z') {
        Some(_) => 0,
        None => {
            let (h, m) = zone[1..].split_once(':')?;
            let v = h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60;
            if zone.starts_with('-') {
                -v
            } else {
                v
            }
        }
    };
    Some(day_number(year as i64, month as i64, day as i64) * DAY + second - offset)
}
/// Tage seit dem 1.1.1970 (gregorianisch)
fn day_number(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}
pub fn write_time(t: i64) -> String {
    let l = local(t);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", l.year, l.month, l.day, l.hour, l.minute, l.second)
}
/// Dauer nach XML-Schema (`P1DT2H30M`) in Sekunden; Monat und Jahr zählen 30 und 365 Tage
pub fn parse_duration(s: &str) -> Option<i64> {
    let (mut total, mut number, mut time) = (0i64, String::new(), false);
    for c in s.trim().strip_prefix('P')?.chars() {
        match c {
            'T' => time = true,
            '0'..='9' => number.push(c),
            _ => {
                let unit = match (c, time) {
                    ('Y', false) => 365 * DAY,
                    ('M', false) => 30 * DAY,
                    ('D', false) => DAY,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
                total = total.checked_add(number.parse::<i64>().ok()?.checked_mul(unit)?)?;
                number.clear();
            }
        }
    }
    number.is_empty().then_some(total)
}

// ---- Auslöser ----------------------------------------------------------------------------------------------

/// Tage eines Kalenders; Monate als Bits 1–12, Wochentage als Bits 0–6 (Sonntag = 0)
#[derive(Clone, Debug, PartialEq)]
pub enum Days {
    Every(i64),
    Weeks {
        every: i64,
        on: u32,
    },
    /// Tage als Bits 1–31, Bit 0 steht für den letzten Tag
    Month {
        days: u32,
        months: u32,
    },
    /// Wochen als Bits 1–4, Bit 5 steht für die letzte
    MonthWeek {
        weeks: u32,
        on: u32,
        months: u32,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub enum When {
    Once,
    Calendar(Days),
    /// Beim Anmelden (auch BootTrigger) beziehungsweise beim Anlegen, um diese Dauer verzögert
    Logon(i64),
    Registration(i64),
    /// Name eines Auslösers, den Nocta nicht bemerken kann
    Unknown(String),
}
#[derive(Clone, Debug)]
pub struct Trigger {
    pub when: When,
    pub enabled: bool,
    pub start: Option<i64>,
    pub end: Option<i64>,
    /// Wiederholung: Abstand und Dauer (`None` = ohne Ende)
    pub repeat: Option<(i64, Option<i64>)>,
    pub random: i64,
}
/// Ereignisse, die der Planer kennt
#[derive(Clone, Copy, Default)]
pub struct Events {
    pub logon: Option<i64>,
    pub registered: Option<i64>,
}

impl Days {
    fn fits(&self, l: &Local, start: &Local) -> bool {
        let number = |l: &Local| day_number(l.year as i64, l.month as i64, l.day as i64);
        let last = || {
            let (y, m) = if l.month == 12 { (l.year + 1, 1) } else { (l.year, l.month + 1) };
            (day_number(y as i64, m as i64, 1) - day_number(l.year as i64, l.month as i64, 1)) as u32
        };
        match self {
            Days::Every(n) => (number(l) - number(start)) % (*n).max(1) == 0,
            Days::Weeks { every, on } => {
                let week = |l: &Local| (number(l) - l.weekday as i64) / 7;
                on >> l.weekday & 1 == 1 && (week(l) - week(start)) % (*every).max(1) == 0
            }
            Days::Month { days, months } => months >> l.month & 1 == 1 && (days >> l.day & 1 == 1 || days & 1 == 1 && l.day == last()),
            Days::MonthWeek { weeks, on, months } => {
                let nth = weeks >> ((l.day - 1) / 7 + 1) & 1 == 1 && l.day <= 28;
                months >> l.month & 1 == 1 && on >> l.weekday & 1 == 1 && (nth || weeks >> 5 & 1 == 1 && l.day + 7 > last())
            }
        }
    }
}

impl Trigger {
    /// Erster Termin nach `after`, ohne die zufällige Verzögerung
    pub fn next(&self, after: i64, events: &Events) -> Option<i64> {
        if !self.enabled {
            return None;
        }
        let begin = self.start.unwrap_or(i64::MIN);
        let found = match &self.when {
            When::Unknown(_) => None,
            When::Once => self.after(self.start?, None, after),
            When::Logon(delay) => {
                let t = events.logon? + delay;
                (t >= begin).then(|| self.after(t, None, after)).flatten()
            }
            When::Registration(delay) => self.after(events.registered? + delay, None, after),
            When::Calendar(days) => {
                let start = self.start?;
                let first = local(start);
                let clock = (first.hour * 3600 + first.minute * 60 + first.second) as i64;
                // Eine Wiederholung vom Vortag (oder früher) kann noch laufen
                let back = self.repeat.map_or(0, |(_, d)| d.unwrap_or(31 * DAY)).min(366 * DAY);
                let from = local(start.max(after - back - DAY));
                let mut open: Option<i64> = None;
                (0..4 * 366 + 400).find_map(|n| {
                    let t = moment(from.year, from.month, from.day as i64 + n, clock);
                    if t < start || !days.fits(&local(t), &first) {
                        return None;
                    }
                    let hit = open.and_then(|o| self.after(o, Some(t), after));
                    open = Some(t);
                    hit.or((t > after).then_some(t))
                })
            }
        }?;
        (self.end.is_none_or(|e| found <= e)).then_some(found)
    }
    /// Termin oder Wiederholung nach `after`; `limit` ist der nächste reguläre Termin
    fn after(&self, first: i64, limit: Option<i64>, after: i64) -> Option<i64> {
        if first > after {
            return Some(first);
        }
        let (step, duration) = self.repeat.filter(|r| r.0 > 0)?;
        let t = first + ((after - first) / step + 1) * step;
        (duration.is_none_or(|d| t <= first + d) && limit.is_none_or(|l| t < l)).then_some(t)
    }
    /// Erster Start nach `after` samt zufälliger Verzögerung; sie ist je Termin fest, damit alle
    /// Rechnungen dasselbe ergeben
    pub fn due(&self, name: &str, after: i64, events: &Events) -> Option<i64> {
        let mut at = after - self.random;
        for _ in 0..20_000 {
            at = self.next(at, events)?;
            let fire = at + if self.random > 0 { (hash(name, at) % self.random as u64) as i64 } else { 0 };
            if fire > after {
                return Some(fire);
            }
        }
        None
    }
}
/// FNV-1a über Name und Termin
fn hash(name: &str, at: i64) -> u64 {
    name.bytes().chain(at.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

// ---- Aufgabe -----------------------------------------------------------------------------------------------

pub struct Task {
    pub tree: Tree,
}

impl Task {
    pub fn parse(bytes: &[u8]) -> Result<Task, String> {
        let text = match bytes {
            [0xFF, 0xFE, r @ ..] => {
                String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
            }
            [0xEF, 0xBB, 0xBF, r @ ..] => String::from_utf8_lossy(r).into_owned(),
            b => String::from_utf8_lossy(b).into_owned(),
        };
        let mut tree = Tree::new();
        let fault = |s: &str| nocta_i18n::tf!("Die XML-Datei der Aufgabe ist fehlerhaft: {s}", "The task XML is malformed: {s}");
        tree.parse(&text, &Rules { keep_space: false, dtd: false, max_depth: 256 })
            .map_err(|f| fault(f.reason.as_deref().unwrap_or("XML")))?;
        let task = Task { tree };
        let top = task.root().ok_or_else(|| fault("Task"))?;
        if task.tree[top].local() != "Task" || task.tree.namespace(top, task.tree[top].prefix()).as_deref() != Some(NAMESPACE) {
            return Err(fault(&task.tree[top].name));
        }
        if task.find(top, "Actions").is_none_or(|a| task.children(a).is_empty()) {
            return Err(fault("Actions"));
        }
        Ok(task)
    }
    fn root(&self) -> Option<Id> {
        self.tree.document_element()
    }
    fn children(&self, id: Id) -> Vec<Id> {
        self.tree[id].children.iter().copied().filter(|&c| self.tree[c].kind == Kind::Element).collect()
    }
    fn find(&self, id: Id, name: &str) -> Option<Id> {
        self.children(id).into_iter().find(|&c| self.tree[c].local() == name)
    }
    /// Text an einem Weg wie `Settings/Enabled`
    pub fn text(&self, path: &str) -> Option<String> {
        self.text_at(self.root()?, path)
    }
    fn text_at(&self, from: Id, path: &str) -> Option<String> {
        let id = path.split('/').try_fold(from, |id, n| self.find(id, n))?;
        Some(self.tree.string(id).trim().to_string())
    }
    pub fn flag(&self, path: &str, default: bool) -> bool {
        self.text(path).map_or(default, |v| matches!(v.as_str(), "true" | "1"))
    }
    /// Text setzen, fehlende Elemente am Ende anlegen
    pub fn set(&mut self, path: &str, value: &str) {
        let Some(mut id) = self.root() else { return };
        for n in path.split('/') {
            id = match self.find(id, n) {
                Some(i) => i,
                None => {
                    let new = self.tree.add(Kind::Element, n, NAMESPACE, "");
                    self.tree.insert(id, new, None);
                    new
                }
            };
        }
        self.tree.set_text(id, value);
    }
    pub fn xml(&self) -> String {
        self.tree.xml(crate::win::msxml::tree::ROOT, false)
    }
    pub fn enabled(&self) -> bool {
        self.flag("Settings/Enabled", true)
    }

    pub fn triggers(&self) -> Vec<Trigger> {
        let Some(all) = self.root().and_then(|r| self.find(r, "Triggers")) else { return vec![] };
        self.children(all).into_iter().map(|t| self.trigger(t)).collect()
    }
    fn trigger(&self, id: Id) -> Trigger {
        let time = |p| self.text_at(id, p).and_then(|s| parse_time(&s));
        let span = |p| self.text_at(id, p).and_then(|s| parse_duration(&s));
        let delay = span("Delay").unwrap_or(0);
        let kind = self.tree[id].local().to_string();
        let when = match kind.as_str() {
            "TimeTrigger" => When::Once,
            "LogonTrigger" | "BootTrigger" => When::Logon(delay),
            "RegistrationTrigger" => When::Registration(delay),
            "CalendarTrigger" => self.days(id).map_or(When::Unknown(kind), When::Calendar),
            _ => When::Unknown(kind),
        };
        Trigger {
            when,
            enabled: self.text_at(id, "Enabled").is_none_or(|v| matches!(v.as_str(), "true" | "1")),
            start: time("StartBoundary"),
            end: time("EndBoundary"),
            repeat: span("Repetition/Interval").map(|i| (i, span("Repetition/Duration").filter(|d| *d > 0))),
            random: span("RandomDelay").unwrap_or(0),
        }
    }
    fn days(&self, id: Id) -> Option<Days> {
        const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        let number = |s: Id, p| self.text_at(s, p).and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).max(1);
        let names = |s: Id, p: &str, all: &[&str], first: u32| {
            self.find(s, p).map(|g| {
                self.children(g)
                    .into_iter()
                    .filter_map(|c| all.iter().position(|n| *n == self.tree[c].local()))
                    .fold(0u32, |m, i| m | 1 << (i as u32 + first))
            })
        };
        // Ohne Angabe gelten alle Monate
        let months = |s: Id| names(s, "Months", &MONTHS, 1).unwrap_or(0x1FFE);
        let numbers = |s: Id, p: &str, item: &str, last: u32| {
            let g = self.find(s, p)?;
            let values = self.children(g).into_iter().filter(|c| self.tree[*c].local() == item);
            Some(values.fold(0u32, |m, c| {
                m | match self.tree.string(c).trim() {
                    "Last" => 1 << last,
                    v => v.parse::<u32>().ok().filter(|n| (1..32).contains(n)).map_or(0, |n| 1 << n),
                }
            }))
        };
        self.children(id).into_iter().find_map(|s| match self.tree[s].local() {
            "ScheduleByDay" => Some(Days::Every(number(s, "DaysInterval"))),
            "ScheduleByWeek" => Some(Days::Weeks { every: number(s, "WeeksInterval"), on: names(s, "DaysOfWeek", &DAYS, 0).unwrap_or(0) }),
            "ScheduleByMonth" => Some(Days::Month { days: numbers(s, "DaysOfMonth", "Day", 0)?, months: months(s) }),
            "ScheduleByMonthDayOfWeek" => Some(Days::MonthWeek {
                weeks: numbers(s, "Weeks", "Week", 5).unwrap_or(1 << 1),
                on: names(s, "DaysOfWeek", &DAYS, 0)?,
                months: months(s),
            }),
            _ => None,
        })
    }
    /// Befehlszeile und Ordner jeder Aktion; `Err` nennt eine Aktion, die Nocta nicht ausführen kann
    pub fn actions(&self) -> Vec<Result<(String, Option<String>), String>> {
        let Some(all) = self.root().and_then(|r| self.find(r, "Actions")) else { return vec![] };
        let one = |a: Id| {
            let kind = self.tree[a].local();
            let command = (kind == "Exec").then(|| self.text_at(a, "Command")).flatten().ok_or(kind)?;
            let command = sysinfo::expand_env(command.trim_matches('"'));
            let args = self.text_at(a, "Arguments").map(|s| format!(" {}", sysinfo::expand_env(&s))).unwrap_or_default();
            let folder = self.text_at(a, "WorkingDirectory").map(|s| sysinfo::expand_env(s.trim_matches('"')));
            Ok((format!("\"{command}\"{args}"), folder.filter(|f| !f.is_empty())))
        };
        self.children(all).into_iter().map(one).collect()
    }
    /// Nächster Start, wenn die Aufgabe eingeschaltet ist
    pub fn next(&self, name: &str, after: i64, events: &Events) -> Option<i64> {
        if !self.enabled() {
            return None;
        }
        self.triggers().iter().filter_map(|t| t.due(name, after, events)).min()
    }
    /// Auslöser, die nie etwas starten werden
    pub fn deaf(&self) -> Vec<String> {
        let name = |t: Trigger| match t.when {
            When::Unknown(n) => Some(n),
            _ => None,
        };
        self.triggers().into_iter().filter_map(name).collect()
    }
}
pub const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

// ---- Ablage ------------------------------------------------------------------------------------------------

/// Voller Name `\Ordner\Aufgabe`; `None` bei Zeichen, die Windows nicht erlaubt
pub fn full_name(name: &str) -> Option<String> {
    let name = name.trim().trim_matches('\\');
    let good = |p: &str| {
        !p.is_empty() && p != "." && p != ".." && !p.contains(['/', ':', '*', '?', '"', '<', '>', '|']) && !p.contains(char::is_control)
    };
    (name.len() <= 238 && name.split('\\').all(good)).then(|| format!("\\{name}"))
}
fn folder() -> Option<PathBuf> {
    paths::to_unix(FOLDER).ok()
}
fn file(name: &str) -> Option<PathBuf> {
    paths::to_unix(&format!("{FOLDER}{name}")).ok()
}
/// Namen aller Aufgaben, sortiert
pub fn names() -> Vec<String> {
    fn collect(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = format!("{prefix}\\{}", e.file_name().to_string_lossy());
            match e.file_type() {
                Ok(t) if t.is_dir() => collect(&e.path(), &name, out),
                Ok(t) if t.is_file() && !name.ends_with(".nocta-neu") => out.push(name),
                _ => {}
            }
        }
    }
    let mut out = vec![];
    if let Some(d) = folder() {
        collect(&d, "", &mut out);
    }
    out.sort_by_key(|n| n.to_lowercase());
    out
}
/// Aufgabe lesen; der zurückgegebene Name hat die Schreibweise der Ablage
pub fn load(name: &str) -> Option<(String, Task)> {
    let path = file(name)?;
    let task = Task::parse(&std::fs::read(&path).ok()?).map_err(|e| eprintln!("nocta-pe: Aufgabe {name}: {e}")).ok()?;
    let real = path.strip_prefix(folder()?).ok()?.to_string_lossy().replace('/', "\\");
    Some((format!("\\{real}"), task))
}
/// Wie Windows als UTF-16 mit Kennung ablegen, nie als halbe Datei
pub fn save(name: &str, task: &Task) -> std::io::Result<()> {
    let path = file(name).ok_or(std::io::ErrorKind::InvalidInput)?;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let bytes: Vec<u8> = std::iter::once(0xFEFF).chain(task.xml().encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let mut tmp = path.clone().into_os_string();
    tmp.push(".nocta-neu");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &path)
}
/// Aufgabe entfernen; leere Ordner verschwinden mit, sonst liefe der Planer weiter
pub fn delete(name: &str) -> std::io::Result<()> {
    let path = file(name).ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::remove_file(&path)?;
    let top = folder();
    let mut dir = path.parent();
    while let Some(d) = dir.filter(|d| Some(*d) != top.as_deref()) {
        if std::fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
    state(|s| s.remove(&key(name)));
    Ok(())
}

// ---- Zustand -----------------------------------------------------------------------------------------------

fn key(name: &str) -> String {
    name.to_lowercase()
}
fn state_file() -> PathBuf {
    advapi32::dir().join("tasks.json")
}
/// Zustand unter einer Dateisperre lesen und ändern
fn state<R>(f: impl FnOnce(&mut Map<String, Value>) -> R) -> R {
    let path = state_file();
    let _lock = lock(&path.with_extension("lock"), true);
    let old = std::fs::read(&path).unwrap_or_default();
    let mut all = serde_json::from_slice::<Map<String, Value>>(&old).unwrap_or_default();
    let r = f(&mut all);
    let new = Value::Object(all).to_string();
    if new.as_bytes() != old {
        let tmp = path.with_extension("neu");
        if let Err(e) = std::fs::write(&tmp, new).and_then(|_| std::fs::rename(&tmp, &path)) {
            eprintln!("nocta-pe: {}: {e}", path.display());
        }
    }
    r
}
/// Sperre, die mit dem Prozess oder dem Schließen der Datei endet
fn lock(path: &Path, wait: bool) -> Option<std::fs::File> {
    use std::os::fd::AsRawFd;
    let _ = std::fs::create_dir_all(path.parent()?);
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path).ok()?;
    // SAFETY: Aufruf auf dem eigenen, offenen Deskriptor
    let ok = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | if wait { 0 } else { libc::LOCK_NB }) } == 0;
    ok.then_some(f)
}
/// Letzter Lauf: Beginn, Ergebnis und die laufende Prozessgruppe
#[derive(Default)]
pub struct Last {
    pub at: Option<i64>,
    pub result: Option<u32>,
    pub running: Option<i32>,
}
pub fn last(name: &str) -> Last {
    state(|s| {
        let e = &s.get(&key(name)).cloned().unwrap_or(Value::Null);
        Last {
            at: e["last"].as_i64(),
            result: e["result"].as_u64().map(|r| r as u32),
            running: e["pid"].as_i64().map(|p| p as i32).filter(|p| is_runner(*p)),
        }
    })
}
fn note(name: &str, values: Value) {
    state(|s| {
        let e = s.entry(key(name)).or_insert_with(|| json!({}));
        for (k, v) in values.as_object().into_iter().flatten() {
            e[k] = v.clone();
        }
    });
}
/// Gehört diese Nummer noch zu einem Lauf? Nummern werden wiederverwendet.
fn is_runner(pid: i32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| c.split(|b| *b == 0).nth(1) == Some(b"--task"))
}
/// Zeitpunkte, auf die sich Auslöser beziehen
pub fn events(name: &str) -> Events {
    state(|s| Events {
        logon: s.get("").and_then(|e| e["logon"].as_i64()),
        registered: s.get(&key(name)).and_then(|e| e["registered"].as_i64()),
    })
}

// ---- Starten und Beenden -----------------------------------------------------------------------------------

/// Neue Aufgabe bekannt machen und den Planer starten, falls keiner läuft
pub fn registered(name: &str) {
    note(name, json!({"registered": now()}));
    wake();
}
/// Planer starten, falls keiner läuft
pub fn wake() {
    if planner_lock(false).is_some() {
        // Der neue Planer soll auch das sehen, was seit eben fällig wurde
        note("", json!({"checked": now() - 1}));
        spawn(&["--tasks"]);
    }
}
fn planner_lock(wait: bool) -> Option<std::fs::File> {
    lock(&state_file().with_file_name("tasks.run"), wait)
}
/// Dieses nocta-run noch einmal, losgelöst von Terminal und Elternprozess
fn spawn(args: &[&str]) -> bool {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut c = Command::new("/proc/self/exe");
    c.args(args).current_dir("/").stdin(Stdio::null()).stdout(Stdio::null());
    if std::env::var_os("NOCTA_PE_TRACE").is_none() {
        c.stderr(Stdio::null());
    }
    // SAFETY: Zwischen fork und exec läuft nur setsid, das ist dort erlaubt
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    };
    match c.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            true
        }
        Err(e) => {
            eprintln!("nocta-pe: Aufgabenplanung: {e}");
            false
        }
    }
}
/// Aufgabe jetzt starten (ohne auf das Ende zu warten)
pub fn start(name: &str) -> bool {
    spawn(&["--task", name])
}
/// Laufende Aufgabe beenden, samt allem, was sie gestartet hat und in ihrer Gruppe blieb
pub fn stop(name: &str) -> bool {
    let Some(pid) = last(name).running else { return false };
    // Zuerst vermerken: Bei Zeitüberschreitung beendet sich der Lauf hier selbst mit
    note(name, json!({"pid": null, "result": TERMINATED}));
    // SAFETY: Signal an eine Gruppe, die `spawn` mit setsid für genau diesen Lauf angelegt hat
    unsafe { libc::kill(-pid, libc::SIGKILL) == 0 }
}
/// `nocta-run --task Name`: die Aktionen der Aufgabe nacheinander ausführen
pub fn run(name: &str) -> i32 {
    let Some((name, task)) = load(name) else { return 1 };
    let running = last(&name).running;
    match task.text("Settings/MultipleInstancesPolicy").as_deref() {
        Some("Parallel") => {}
        Some("StopExisting") if running.is_some() => {
            stop(&name);
        }
        // Auch „Queue“: Der Lauf fällt aus, statt zu warten
        _ if running.is_some() => return 0,
        _ => {}
    }
    note(&name, json!({"pid": std::process::id(), "last": now(), "result": STILL_RUNNING}));
    // Ohne Angabe gelten 72 Stunden, PT0S heißt unbegrenzt
    let limit = task.text("Settings/ExecutionTimeLimit").map_or(Some(3 * DAY), |s| parse_duration(&s)).filter(|s| *s > 0);
    if let Some(s) = limit {
        let name = name.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(s as u64));
            stop(&name);
        });
    }
    let mut code = 0;
    for action in task.actions() {
        code = match action {
            Ok((line, dir)) => process::run(&line, dir.as_deref(), true).unwrap_or(2),
            Err(kind) => {
                eprintln!("nocta-pe: Aufgabe {name}: Aktion {kind} wird nicht unterstützt");
                1
            }
        };
    }
    note(&name, json!({"pid": null, "result": code}));
    0
}

// ---- Planer ------------------------------------------------------------------------------------------------

/// Bedingungen der Aufgabe; `Err` nennt die, die gerade nicht erfüllt ist
fn allowed(task: &Task) -> Result<(), &'static str> {
    if task.flag("Settings/DisallowStartIfOnBatteries", true) && on_battery() {
        return Err("Akkubetrieb");
    }
    if task.flag("Settings/RunOnlyIfNetworkAvailable", false) && !online() {
        return Err("kein Netz");
    }
    if task.flag("Settings/RunOnlyIfIdle", false) {
        return Err("Leerlauf kennt Nocta nicht");
    }
    Ok(())
}
fn on_battery() -> bool {
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
    let all: Vec<PathBuf> = std::fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten().map(|e| e.path()).collect();
    let battery = all.iter().any(|p| read(p.join("type")) == "Battery" && read(p.join("scope")) != "Device");
    battery && !all.iter().any(|p| read(p.join("online")) == "1")
}
/// Gibt es eine Standardroute (IPv4 oder IPv6)?
fn online() -> bool {
    let v4 = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    v4.lines().skip(1).any(|l| l.split_whitespace().nth(1) == Some("00000000"))
        || v6.lines().any(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            f.get(1) == Some(&"00") && f.get(9) != Some(&"lo")
        })
}
/// Alles starten, was in `(from, to]` fällig war; Rückgabe: Zeit bis zum nächsten Nachsehen
fn round(from: i64, to: i64) -> i64 {
    let mut wait = ROUND;
    for name in names() {
        let Some((name, task)) = load(&name) else { continue };
        let events = events(&name);
        // Nach einer langen Pause zählt nur der letzte verpasste Termin
        let recent = from.max(to - LATE);
        let due = task
            .next(&name, recent, &events)
            .filter(|t| *t <= to)
            .or_else(|| task.next(&name, from, &events).filter(|t| *t <= to && task.flag("Settings/StartWhenAvailable", false)));
        if due.is_some() {
            match allowed(&task) {
                Ok(()) => {
                    start(&name);
                }
                Err(why) => eprintln!("nocta-pe: Aufgabe {name} startet nicht: {why}"),
            }
        }
        match task.next(&name, to, &events) {
            Some(t) => wait = wait.min(t - to),
            None if expired(&task, to) => {
                let _ = delete(&name);
            }
            None => {}
        }
    }
    wait.max(1)
}
/// „Nach Ablauf löschen“: Alle Auslöser haben ein Ende, und es ist so lange her wie verlangt
fn expired(task: &Task, now: i64) -> bool {
    let Some(rest) = task.text("Settings/DeleteExpiredTaskAfter").and_then(|s| parse_duration(&s)) else { return false };
    let ends: Option<Vec<i64>> = task.triggers().iter().map(|t| t.end).collect();
    ends.and_then(|e| e.into_iter().max()).is_some_and(|e| e + rest < now)
}
/// `nocta-run --tasks [logon]`: läuft, solange es Aufgaben und die Sitzung gibt
pub fn planner(logon: bool) -> i32 {
    // Beim Anmelden endet der Planer der vorigen Sitzung erst binnen einer Minute
    let Some(_lock) = planner_lock(logon) else { return 0 };
    if logon {
        note("", json!({"logon": now()}));
    }
    let mut checked = state(|s| s.get("").and_then(|e| e["checked"].as_i64())).unwrap_or(now()).min(now());
    let socket = std::env::var_os("WAYLAND_DISPLAY")
        .map(|d| PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default()).join(d))
        .filter(|p| p.exists());
    while !names().is_empty() && socket.as_ref().is_none_or(|s| s.exists()) {
        let t = now();
        let wait = round(checked, t);
        checked = t;
        note("", json!({"checked": t}));
        std::thread::sleep(Duration::from_secs(wait as u64));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger(xml: &str) -> Trigger {
        let doc = format!(
            "<Task xmlns=\"{NAMESPACE}\"><Triggers>{xml}</Triggers><Actions><Exec><Command>a.exe</Command></Exec></Actions></Task>"
        );
        Task::parse(doc.as_bytes()).unwrap().triggers().remove(0)
    }
    fn at(s: &str) -> i64 {
        parse_time(s).unwrap()
    }

    #[test]
    fn times_and_durations() {
        assert_eq!(parse_time("1970-01-02T00:00:01Z"), Some(86_401));
        assert_eq!(parse_time("2026-12-26T14:00:00.123+01:00"), parse_time("2026-12-26T13:00:00Z"));
        assert_eq!(write_time(at("2026-02-03T04:05:06")), "2026-02-03T04:05:06");
        assert_eq!(parse_time("2026-13-01T00:00:00"), None);
        assert_eq!(parse_duration("P1DT2H3M4S"), Some(93_784));
        assert_eq!(parse_duration("PT0S"), Some(0));
        assert_eq!([parse_duration("1H"), parse_duration("P1H"), parse_duration("PT5")], [None; 3]);
    }
    #[test]
    fn calendars_find_their_days() {
        let e = Events::default();
        let start = "<StartBoundary>2026-01-07T03:00:00</StartBoundary>"; // ein Mittwoch
        let next = |x: &str, after: &str| {
            trigger(&format!("<CalendarTrigger>{start}{x}</CalendarTrigger>")).next(at(after), &e).map(write_time).unwrap_or_default()
        };
        let days = "<ScheduleByDay><DaysInterval>3</DaysInterval></ScheduleByDay>";
        assert_eq!(next(days, "2026-01-07T03:00:00"), "2026-01-10T03:00:00");
        assert_eq!(next(days, "2025-01-07T03:00:00"), "2026-01-07T03:00:00");
        // Alle zwei Wochen: Die Woche des Beginns zählt mit
        let weeks = "<ScheduleByWeek><WeeksInterval>2</WeeksInterval><DaysOfWeek><Monday/><Friday/></DaysOfWeek></ScheduleByWeek>";
        assert_eq!(next(weeks, "2026-01-08T00:00:00"), "2026-01-09T03:00:00");
        assert_eq!(next(weeks, "2026-01-09T03:00:00"), "2026-01-19T03:00:00");
        let last = "<ScheduleByMonth><DaysOfMonth><Day>Last</Day></DaysOfMonth><Months><February/></Months></ScheduleByMonth>";
        assert_eq!(next(last, "2027-03-01T00:00:00"), "2028-02-29T03:00:00");
        let week = |w| {
            format!(
                "<ScheduleByMonthDayOfWeek><Weeks><Week>{w}</Week></Weeks><DaysOfWeek><Tuesday/></DaysOfWeek></ScheduleByMonthDayOfWeek>"
            )
        };
        assert_eq!(next(&week("2"), "2026-02-01T00:00:00"), "2026-02-10T03:00:00");
        assert_eq!(next(&week("Last"), "2026-06-01T00:00:00"), "2026-06-30T03:00:00");
    }
    #[test]
    fn repetition_end_and_logon() {
        let t = trigger(
            "<CalendarTrigger><Repetition><Interval>PT4H</Interval></Repetition><StartBoundary>2026-01-01T01:00:00</StartBoundary>\
             <EndBoundary>2026-01-03T00:00:00</EndBoundary><ScheduleByDay/></CalendarTrigger>",
        );
        let e = Events::default();
        assert_eq!(t.next(at("2026-01-01T22:00:00"), &e).map(write_time).as_deref(), Some("2026-01-02T01:00:00"));
        assert_eq!(t.next(at("2026-01-02T10:00:00"), &e).map(write_time).as_deref(), Some("2026-01-02T13:00:00"));
        assert_eq!(t.next(at("2026-01-02T21:30:00"), &e), None);
        let t = trigger("<LogonTrigger><Delay>PT5M</Delay></LogonTrigger>");
        assert_eq!(t.next(0, &e), None);
        let on = Events { logon: Some(1000), registered: None };
        assert_eq!([t.next(1200, &on), t.next(1300, &on)], [Some(1300), None]);
    }
    #[test]
    fn random_delay_is_stable() {
        let t = trigger("<TimeTrigger><RandomDelay>PT1H</RandomDelay><StartBoundary>2026-01-01T01:00:00</StartBoundary></TimeTrigger>");
        let (e, start) = (Events::default(), at("2026-01-01T01:00:00"));
        let fire = t.due("\\a", 0, &e).unwrap();
        assert!((start..start + 3600).contains(&fire));
        assert_eq!(t.due("\\a", fire - 1, &e), Some(fire));
        assert_eq!(t.due("\\a", fire, &e), None);
    }
    #[test]
    fn names_stay_inside_the_folder() {
        assert_eq!(full_name("Microsoft\\Office\\X").as_deref(), Some("\\Microsoft\\Office\\X"));
        assert_eq!([full_name("..\\x"), full_name("a/b"), full_name(""), full_name("a\\\\b")], [None, None, None, None]);
    }
}
