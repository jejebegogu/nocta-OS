//! Termine von heute aus einem iCal-Kalender (Google Kalender: „Privatadresse im iCal-Format“).
//!
//! Nur lesen, ohne Google-Anmeldung bei Nocta. Die Adresse ist ein Geheimnis: Sie liegt im
//! Schlüsselbund (`secret-tool`), wird curl über die Standardeingabe gegeben (nicht als Argument,
//! sonst stünde sie in der Prozessliste) und taucht in keiner Meldung auf.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use nocta_i18n::{tf, tr};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Ein Termin an einem Tag
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Event {
    /// Beginn (Ortszeit); ganztägig: Mitternacht
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
    pub title: String,
}

impl Event {
    /// „14:00 Zahnarzt“, „Geburtstag Oma“, laufend: „bis 15:00 Zahnarzt“
    pub fn label(&self, now: NaiveDateTime) -> String {
        if self.all_day {
            self.title.clone()
        } else if self.start <= now && self.end > now {
            tf!("bis {} {}", "until {} {}", self.end.format("%H:%M"), self.title)
        } else {
            format!("{} {}", self.start.format("%H:%M"), self.title)
        }
    }
}

// ---- Adresse ------------------------------------------------------------------------------------

const ATTR: [&str; 4] = ["app", "nocta", "typ", "kalender-ical"];

/// Marke, dass eine Adresse hinterlegt ist (ohne die Adresse selbst); ihr Ändern stößt das Neuladen an
pub fn marker() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("calendar"))
}

pub fn configured() -> bool {
    marker().is_some_and(|p| p.exists())
}

/// Nur https; `webcal://` (so kopieren es manche Kalender) wird zu https
pub fn normalize(url: &str) -> Result<String, &'static str> {
    let u = url.trim();
    let u = u.strip_prefix("webcal://").map(|r| format!("https://{r}")).unwrap_or_else(|| u.to_string());
    if !u.starts_with("https://") || u.len() > 2000 || u.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\') {
        return Err(tr("Das ist keine iCal-Adresse. Sie beginnt mit https:// und endet meist auf .ics."));
    }
    if u.starts_with("https://calendar.google.com/calendar/u/") || u.contains("/calendar/embed") {
        return Err(tr("Das ist die normale Kalenderseite. Gebraucht wird die Privatadresse im iCal-Format."));
    }
    Ok(u)
}

pub fn store_url(url: &str) -> Result<(), String> {
    let url = normalize(url)?;
    let mut child = Command::new("secret-tool")
        .args(["store", tr("--label=Nocta Kalender (iCal-Adresse)")])
        .args(ATTR)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| tr("Der Schlüsselbund fehlt (secret-tool).").to_string())?;
    child.stdin.take().unwrap().write_all(url.as_bytes()).map_err(|_| tr("Der Schlüsselbund antwortet nicht.").to_string())?;
    if !child.wait().is_ok_and(|s| s.success()) {
        return Err(tr("Der Schlüsselbund hat die Adresse nicht angenommen.").into());
    }
    let p = marker().ok_or(tr("kein Benutzerordner"))?;
    crate::write_atomic(&p, &format!("{}\n", crate::timers::now_ms())).map_err(|e| e.to_string())
}

pub fn clear_url() {
    let _ = Command::new("secret-tool").arg("clear").args(ATTR).stderr(Stdio::null()).status();
    if let Some(p) = marker() {
        let _ = std::fs::remove_file(p);
    }
}

fn url() -> Option<String> {
    let out = Command::new("secret-tool").arg("lookup").args(ATTR).stderr(Stdio::null()).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?;
    normalize(&s).ok()
}

/// Kalender laden. Fehlermeldungen nennen nie die Adresse.
pub fn fetch() -> Result<String, String> {
    let url = url().ok_or(tr("Die Kalenderadresse ist nicht im Schlüsselbund."))?;
    let mut child = Command::new("curl")
        .args(["-sfL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "20", "--max-filesize", "20000000", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| tr("curl fehlt.").to_string())?;
    let _ = child.stdin.take().unwrap().write_all(format!("url = \"{url}\"\n").as_bytes());
    let out = child.wait_with_output().map_err(|_| tr("Der Kalender antwortet nicht.").to_string())?;
    match out.status.code() {
        Some(0) => {}
        Some(22) => return Err(tr("Der Kalender lehnt die Adresse ab. Wurde sie zurückgesetzt?").into()),
        _ => return Err(tr("Der Kalender ist nicht erreichbar.").into()),
    }
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    if !s.trim_start().starts_with("BEGIN:VCALENDAR") {
        return Err(tr("Unter der Adresse liegt kein iCal-Kalender.").into());
    }
    Ok(s)
}

// ---- iCal ---------------------------------------------------------------------------------------

/// Zeitangabe: ganzer Tag oder Zeitpunkt in Ortszeit samt Zone, in der sich Wiederholungen richten
#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Local,
    Utc,
    Named(chrono_tz::Tz),
}

impl Zone {
    fn to_local<T: TimeZone>(self, t: NaiveDateTime, local: &T) -> NaiveDateTime {
        let utc: DateTime<Utc> = match self {
            Zone::Local => return t,
            Zone::Utc => Utc.from_utc_datetime(&t),
            // Zeit in der Lücke der Zeitumstellung: eine Stunde später
            Zone::Named(z) => {
                match z.from_local_datetime(&t).earliest().or_else(|| z.from_local_datetime(&(t + Duration::hours(1))).earliest()) {
                    Some(d) => d.with_timezone(&Utc),
                    None => return t,
                }
            }
        };
        utc.with_timezone(local).naive_local()
    }
}

#[derive(Clone, Debug)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<u32>,
    until: Option<(NaiveDateTime, bool)>,
    /// Wochentage, bei MONTHLY/YEARLY mit Nummer (−1 = letzter)
    by_day: Vec<(i32, Weekday)>,
    by_month_day: Vec<i32>,
    by_month: Vec<u32>,
    by_set_pos: Vec<i32>,
    week_start: Weekday,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

struct Raw {
    uid: String,
    title: String,
    start: NaiveDateTime,
    zone: Zone,
    all_day: bool,
    length: Duration,
    rule: Option<Rule>,
    except: Vec<NaiveDateTime>,
    extra: Vec<NaiveDateTime>,
    /// Ersetzt diese Wiederholung der Serie (RECURRENCE-ID, Ortszeit)
    replaces: Option<NaiveDateTime>,
    cancelled: bool,
}

/// Zeile → (Name, Parameter, Wert). Doppelpunkte in Anführungszeichen trennen nicht.
fn split_line(l: &str) -> Option<(String, HashMap<String, String>, &str)> {
    let mut quoted = false;
    let colon = l.char_indices().find(|(_, c)| {
        if *c == '"' {
            quoted = !quoted;
        }
        *c == ':' && !quoted
    })?;
    let (head, value) = (&l[..colon.0], &l[colon.0 + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.to_ascii_uppercase();
    let params = parts.filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_string())).collect();
    Some((name, params, value))
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n' | 'N') => out.push(' '),
                Some(c) => out.push(c),
                None => {}
            },
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// `20261224`, `20261224T140000`, `…Z` → (Zeit, ganztägig, UTC)
fn date_time(v: &str) -> Option<(NaiveDateTime, bool, bool)> {
    let v = v.trim();
    if v.len() == 8 {
        return Some((NaiveDate::parse_from_str(v, "%Y%m%d").ok()?.and_time(NaiveTime::MIN), true, false));
    }
    let (v, utc) = v.strip_suffix('Z').map_or((v, false), |x| (x, true));
    Some((NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?, false, utc))
}

fn zone(params: &HashMap<String, String>, utc: bool) -> Zone {
    if utc {
        return Zone::Utc;
    }
    params.get("TZID").and_then(|t| t.parse().ok()).map_or(Zone::Local, Zone::Named)
}

fn duration(v: &str) -> Option<Duration> {
    let v = v.trim().trim_start_matches('+').strip_prefix('P')?;
    let (mut secs, mut n) = (0i64, String::new());
    for c in v.chars() {
        if c.is_ascii_digit() {
            n.push(c);
            continue;
        }
        let k: i64 = std::mem::take(&mut n).parse().unwrap_or(0);
        secs += k * match c {
            'W' => 604_800,
            'D' => 86_400,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => 0,
        };
    }
    Some(Duration::seconds(secs))
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

fn rule(v: &str) -> Option<Rule> {
    let m: HashMap<&str, &str> = v.split(';').filter_map(|p| p.split_once('=')).collect();
    let nums = |k: &str| -> Vec<i32> { m.get(k).into_iter().flat_map(|s| s.split(',')).filter_map(|x| x.parse().ok()).collect() };
    Some(Rule {
        freq: match *m.get("FREQ")? {
            "DAILY" => Freq::Daily,
            "WEEKLY" => Freq::Weekly,
            "MONTHLY" => Freq::Monthly,
            "YEARLY" => Freq::Yearly,
            _ => return None,
        },
        interval: m.get("INTERVAL").and_then(|s| s.parse().ok()).filter(|i| *i > 0).unwrap_or(1),
        count: m.get("COUNT").and_then(|s| s.parse().ok()),
        until: m
            .get("UNTIL")
            .and_then(|s| date_time(s))
            .map(|(t, day, utc)| (if day { t + Duration::days(1) - Duration::seconds(1) } else { t }, utc)),
        by_day: m
            .get("BYDAY")
            .into_iter()
            .flat_map(|s| s.split(','))
            .filter_map(|d| {
                let (n, w) = d.split_at(d.len().checked_sub(2)?);
                Some((if n.is_empty() { 0 } else { n.parse().ok()? }, weekday(w)?))
            })
            .collect(),
        by_month_day: nums("BYMONTHDAY"),
        by_month: nums("BYMONTH").into_iter().filter(|m| *m > 0).map(|m| m as u32).collect(),
        by_set_pos: nums("BYSETPOS"),
        week_start: m.get("WKST").and_then(|s| weekday(s)).unwrap_or(Weekday::Mon),
    })
}

fn parse<T: TimeZone>(ics: &str, local: &T) -> Vec<Raw> {
    // Umbrochene Zeilen (beginnen mit Leerzeichen) wieder zusammensetzen
    let mut lines: Vec<String> = Vec::new();
    for l in ics.lines() {
        match (l.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(l.to_string()),
        }
    }
    let mut out = Vec::new();
    let mut cur: Option<Vec<&str>> = None;
    let mut nested = 0; // Erinnerungen (VALARM) im Termin überspringen
    for l in &lines {
        match l.as_str() {
            "BEGIN:VEVENT" => (cur, nested) = (Some(Vec::new()), 0),
            "END:VEVENT" => out.extend(cur.take().and_then(|v| event(&v, local))),
            l if l.starts_with("BEGIN:") => nested += 1,
            l if l.starts_with("END:") => nested -= 1,
            l if nested <= 0 => {
                if let Some(c) = &mut cur {
                    c.push(l)
                }
            }
            _ => {}
        }
    }
    out
}

fn event<T: TimeZone>(lines: &[&str], local: &T) -> Option<Raw> {
    let mut start = None;
    let (mut end, mut len) = (None, None);
    let (mut uid, mut title) = (String::new(), String::new());
    let (mut rrule, mut replaces, mut cancelled) = (None, None, false);
    let (mut except, mut extra) = (Vec::new(), Vec::new());
    for l in lines {
        let Some((name, params, v)) = split_line(l) else { continue };
        let times = |v: &str| -> Vec<NaiveDateTime> {
            v.split(',').filter_map(date_time).map(|(t, day, utc)| if day { t } else { zone(&params, utc).to_local(t, local) }).collect()
        };
        match name.as_str() {
            "DTSTART" => start = date_time(v).map(|(t, day, utc)| (t, day, zone(&params, utc))),
            "DTEND" => end = date_time(v).map(|(t, _, utc)| (t, zone(&params, utc))),
            "DURATION" => len = duration(v),
            "SUMMARY" => title = unescape(v),
            "UID" => uid = v.into(),
            "RRULE" => rrule = rule(v),
            "EXDATE" => except.extend(times(v)),
            "RDATE" => extra.extend(times(v)),
            "RECURRENCE-ID" => replaces = times(v).first().copied(),
            "STATUS" => cancelled = v == "CANCELLED",
            _ => {}
        }
    }
    let (start, all_day, zone) = start?;
    let default = if all_day { Duration::days(1) } else { Duration::zero() };
    let length = end.map(|(e, z)| z.to_local(e, local) - zone.to_local(start, local)).or(len).unwrap_or(default).max(Duration::zero());
    let title = if title.is_empty() { tr("(ohne Titel)").into() } else { title };
    Some(Raw { uid, title, start, zone, all_day, length, rule: rrule, except, extra, replaces, cancelled })
}

fn month_days(y: i32, m: u32) -> i32 {
    let next = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) };
    next.and_then(|d| d.pred_opt()).map_or(30, |d| d.day() as i32)
}

/// Tage eines Monats nach BYMONTHDAY/BYDAY
fn days_in_month(r: &Rule, y: i32, m: u32, default_day: u32) -> Vec<NaiveDate> {
    let n = month_days(y, m);
    let day = |d: i32| NaiveDate::from_ymd_opt(y, m, d as u32);
    let all = (1..=n).filter_map(day);
    if r.by_day.is_empty() && r.by_month_day.is_empty() {
        return day(default_day as i32).into_iter().collect();
    }
    all.filter(|d| {
        let dn = d.day() as i32;
        let md = r.by_month_day.is_empty() || r.by_month_day.iter().any(|x| *x == dn || (*x < 0 && n + 1 + x == dn));
        let wd = r.by_day.is_empty()
            || r.by_day.iter().any(|(k, w)| *w == d.weekday() && (*k == 0 || (dn - 1) / 7 + 1 == *k || (*k < 0 && (n - dn) / 7 + 1 == -k)));
        md && wd
    })
    .collect()
}

/// Alle Beginnzeiten (in der Zone des Termins) bis `last`, höchstens 20 000
fn starts(e: &Raw, last: NaiveDate) -> Vec<NaiveDateTime> {
    let Some(r) = &e.rule else { return vec![e.start] };
    let first = e.start.date();
    let time = e.start.time();
    let until = r.until.map(|(t, utc)| match (utc, e.zone) {
        // UNTIL steht in UTC: in die Zone des Termins umrechnen
        (true, Zone::Named(z)) => Utc.from_utc_datetime(&t).with_timezone(&z).naive_local(),
        (true, Zone::Local) => Utc.from_utc_datetime(&t).with_timezone(&Local).naive_local(),
        _ => t,
    });
    let mut out: Vec<NaiveDateTime> = Vec::new();
    for step in 0..20_000i64 {
        let k = step * r.interval;
        let (period, mut days): (NaiveDate, Vec<NaiveDate>) = match r.freq {
            Freq::Daily => {
                let Some(d) = first.checked_add_signed(Duration::days(k)) else { break };
                let ok = (r.by_day.is_empty() || r.by_day.iter().any(|(_, w)| *w == d.weekday()))
                    && (r.by_month.is_empty() || r.by_month.contains(&d.month()))
                    && (r.by_month_day.is_empty() || r.by_month_day.contains(&(d.day() as i32)));
                (d, if ok { vec![d] } else { vec![] })
            }
            Freq::Weekly => {
                let back = (first.weekday().num_days_from_monday() + 7 - r.week_start.num_days_from_monday()) % 7;
                let Some(w0) = first.checked_add_signed(Duration::days(k * 7 - back as i64)) else { break };
                let v = (0..7)
                    .map(|i| w0 + Duration::days(i))
                    .filter(|d| {
                        if r.by_day.is_empty() {
                            d.weekday() == first.weekday()
                        } else {
                            r.by_day.iter().any(|(_, w)| *w == d.weekday())
                        }
                    })
                    .filter(|d| r.by_month.is_empty() || r.by_month.contains(&d.month()))
                    .collect();
                (w0, v)
            }
            Freq::Monthly => {
                let m0 = first.year() as i64 * 12 + first.month0() as i64 + k;
                let (y, m) = (m0.div_euclid(12) as i32, m0.rem_euclid(12) as u32 + 1);
                let Some(p) = NaiveDate::from_ymd_opt(y, m, 1) else { break };
                let ok = r.by_month.is_empty() || r.by_month.contains(&m);
                (p, if ok { days_in_month(r, y, m, first.day()) } else { vec![] })
            }
            Freq::Yearly => {
                let y = first.year() + k as i32;
                let Some(p) = NaiveDate::from_ymd_opt(y, 1, 1) else { break };
                let months = if r.by_month.is_empty() { vec![first.month()] } else { r.by_month.clone() };
                (p, months.into_iter().flat_map(|m| days_in_month(r, y, m, first.day())).collect())
            }
        };
        if period > last {
            break;
        }
        days.sort();
        if !r.by_set_pos.is_empty() {
            let n = days.len() as i32;
            days = r.by_set_pos.iter().filter_map(|p| days.get((if *p > 0 { p - 1 } else { n + p }) as usize).copied()).collect();
            days.sort();
        }
        for d in days.into_iter().filter(|d| *d >= first) {
            let t = d.and_time(time);
            if until.is_some_and(|u| t > u) || r.count.is_some_and(|c| out.len() as u32 >= c) || d > last {
                return out;
            }
            out.push(t);
        }
    }
    out
}

/// Termine, die den Tag `day` berühren (Ortszeit), nach Uhrzeit; ganztägige zuerst
pub fn on_day<T: TimeZone>(ics: &str, day: NaiveDate, local: &T) -> Vec<Event> {
    let raw = parse(ics, local);
    // Einzeln verschobene oder abgesagte Wiederholungen ersetzen die der Serie
    let replaced: HashSet<(&str, NaiveDateTime)> = raw.iter().filter_map(|e| Some((e.uid.as_str(), e.replaces?))).collect();
    let (d0, d1) = (day.and_time(NaiveTime::MIN), (day + Duration::days(1)).and_time(NaiveTime::MIN));
    let mut out: Vec<Event> = Vec::new();
    for e in raw.iter().filter(|e| !e.cancelled) {
        let series = e.replaces.is_none();
        let list = starts(e, day + Duration::days(1)).into_iter().map(|s| if e.all_day { s } else { e.zone.to_local(s, local) });
        for s in list.chain(e.extra.iter().copied()) {
            let end = s + e.length;
            let touches = s < d1 && (end > d0 || (e.length.is_zero() && s >= d0));
            if !touches || e.except.contains(&s) || (series && replaced.contains(&(e.uid.as_str(), s))) {
                continue;
            }
            out.push(Event { start: s, end, all_day: e.all_day, title: e.title.clone() });
        }
    }
    out.sort_by(|a, b| b.all_day.cmp(&a.all_day).then_with(|| a.cmp(b)));
    out.dedup();
    out
}

// ---- Zustand für Leiste und Widgets -------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agenda {
    pub configured: bool,
    pub events: Vec<Event>,
    pub error: Option<String>,
}

impl Agenda {
    /// Noch nicht vorbei
    pub fn upcoming(&self, now: NaiveDateTime) -> Vec<&Event> {
        self.events.iter().filter(|e| e.all_day || e.end > now || (e.start == e.end && e.start >= now)).collect()
    }

    /// Lauftext für die Leiste
    pub fn ticker(&self, now: NaiveDateTime) -> String {
        if !self.configured {
            return tr("Kalender verbinden").into();
        }
        let up = self.upcoming(now);
        if let (true, Some(e)) = (self.events.is_empty(), &self.error) {
            return e.clone();
        }
        if up.is_empty() {
            return if self.events.is_empty() { tr("Heute keine Termine") } else { tr("Für heute alles erledigt") }.into();
        }
        up.iter().map(|e| e.label(now)).collect::<Vec<_>>().join("   ·   ")
    }
}

/// Zwischenspeicher eines Prozesses: Datei höchstens alle 10 Minuten laden, Tageswechsel beachten
#[derive(Default)]
pub struct Reader {
    ics: Option<String>,
    error: Option<String>,
    at: Option<std::time::Instant>,
    seen: Option<std::time::SystemTime>,
}

impl Reader {
    /// Blockiert beim Laden, also nur aus einem Hintergrundfaden aufrufen
    pub fn read(&mut self) -> Agenda {
        let mark = marker().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
        if mark.is_none() {
            *self = Reader::default();
            return Agenda::default();
        }
        let wait = if self.error.is_some() { 60 } else { 600 };
        if self.seen != mark || self.at.is_none_or(|t| t.elapsed().as_secs() >= wait) {
            if self.seen != mark {
                self.ics = None; // anderer Kalender
            }
            self.seen = mark;
            self.at = Some(std::time::Instant::now());
            match fetch() {
                Ok(s) => (self.ics, self.error) = (Some(s), None),
                Err(e) => self.error = Some(e), // alte Termine bleiben stehen
            }
        }
        let today = Local::now().date_naive();
        let events = self.ics.as_deref().map(|s| on_day(s, today, &Local)).unwrap_or_default();
        Agenda { configured: true, events, error: self.error.clone() }
    }
}

/// Google Kalender öffnen: als eigenes Fenster (`nocta-webapp`) oder im Browser
pub fn open_calendar(window: bool) {
    let mut cmd = if window { Command::new("nocta-webapp") } else { Command::new("xdg-open") };
    cmd.arg(if window { "google-kalender" } else { "https://calendar.google.com/calendar/r/day" });
    match cmd.spawn() {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait());
        }
        Err(e) => eprintln!("Kalender nicht zu öffnen: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::Berlin;

    fn cal(events: &[&str]) -> String {
        let ev: String = events.iter().map(|e| format!("BEGIN:VEVENT\r\n{}\r\nEND:VEVENT\r\n", e.trim().replace('\n', "\r\n"))).collect();
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{ev}END:VCALENDAR\r\n")
    }
    fn titles(ics: &str, d: &str) -> Vec<String> {
        let day = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
        on_day(ics, day, &Berlin)
            .iter()
            .map(|e| if e.all_day { e.title.clone() } else { format!("{} {}", e.start.format("%H:%M"), e.title) })
            .collect()
    }

    #[test]
    fn single_events_zones_and_folding() {
        let c = cal(&[
            "UID:1\nDTSTART:20261224T130000Z\nDTEND:20261224T140000Z\nSUMMARY:Zahnarzt\\, Dr.\n  Weiß",
            "UID:2\nDTSTART;TZID=America/New_York:20261224T090000\nDTEND;TZID=America/New_York:20261224T100000\nSUMMARY:Call\nBEGIN:VALARM\nSUMMARY:falsch\nEND:VALARM",
            "UID:3\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261225\nSUMMARY:Heiligabend",
            "UID:4\nDTSTART;TZID=\"Europe/Berlin\":20261223T220000\nDURATION:PT4H\nSUMMARY:Nachtschicht",
            "UID:5\nDTSTART:20261224T100000Z\nSUMMARY:Abgesagt\nSTATUS:CANCELLED",
        ]);
        assert_eq!(titles(&c, "2026-12-24"), ["Heiligabend", "22:00 Nachtschicht", "14:00 Zahnarzt, Dr. Weiß", "15:00 Call"]);
        assert_eq!(titles(&c, "2026-12-25"), Vec::<String>::new());
    }

    #[test]
    fn weekly_series_with_exceptions_and_moved_instance() {
        let c = cal(&[
            "UID:a\nDTSTART;TZID=Europe/Berlin:20260903T180000\nDTEND;TZID=Europe/Berlin:20260903T193000\nRRULE:FREQ=WEEKLY;BYDAY=TU,TH\nEXDATE;TZID=Europe/Berlin:20261222T180000\nSUMMARY:Training",
            "UID:a\nRECURRENCE-ID;TZID=Europe/Berlin:20261224T180000\nDTSTART;TZID=Europe/Berlin:20261224T100000\nDTEND;TZID=Europe/Berlin:20261224T110000\nSUMMARY:Training früh",
        ]);
        assert_eq!(titles(&c, "2026-12-17"), ["18:00 Training"], "auch nach der Zeitumstellung 18 Uhr");
        assert!(titles(&c, "2026-12-22").is_empty(), "ausgenommen");
        assert_eq!(titles(&c, "2026-12-24"), ["10:00 Training früh"], "verschoben");
        assert!(titles(&c, "2026-12-25").is_empty());
        assert!(titles(&c, "2026-09-01").is_empty(), "vor dem Beginn der Serie");
    }

    #[test]
    fn other_rules() {
        let one = |rule: &str, start: &str| cal(&[&format!("UID:x\nDTSTART:{start}\nDURATION:PT1H\nRRULE:{rule}\nSUMMARY:T")]);
        let hit = |c: &str, d: &str| !titles(c, d).is_empty();
        let last_fri = one("FREQ=MONTHLY;BYDAY=-1FR", "20260130T080000Z");
        assert!(hit(&last_fri, "2026-12-25") && !hit(&last_fri, "2026-12-18"));
        let day31 = one("FREQ=MONTHLY", "20260131T080000Z");
        assert!(hit(&day31, "2026-03-31") && !hit(&day31, "2026-02-28") && !hit(&day31, "2026-03-03"));
        let year = one("FREQ=YEARLY", "19901224T080000Z");
        assert!(hit(&year, "2026-12-24") && !hit(&year, "2026-12-25"));
        let count = one("FREQ=DAILY;COUNT=3", "20261222T080000Z");
        assert!(hit(&count, "2026-12-24") && !hit(&count, "2026-12-25"));
        let until = one("FREQ=DAILY;INTERVAL=2;UNTIL=20261226T080000Z", "20261222T080000Z");
        assert!(hit(&until, "2026-12-26") && !hit(&until, "2026-12-25") && !hit(&until, "2026-12-28"));
        let workday = one("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "20260130T080000Z");
        assert!(hit(&workday, "2026-12-31") && !hit(&workday, "2026-12-30"));
        let biweekly = one("FREQ=WEEKLY;INTERVAL=2", "20261210T080000Z");
        assert!(hit(&biweekly, "2026-12-24") && !hit(&biweekly, "2026-12-17"));
    }

    #[test]
    fn rubbish_and_endless_rules_are_harmless() {
        for c in ["", "BEGIN:VEVENT\nEND:VEVENT", "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:99999999T999999\nRRULE:FREQ=\nEND:VEVENT"] {
            assert!(titles(c, "2026-12-24").is_empty());
        }
        let c = cal(&["UID:x\nDTSTART:00010101T000000Z\nRRULE:FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=31\nSUMMARY:nie"]);
        assert!(titles(&c, "2026-12-24").is_empty());
    }

    #[test]
    fn ticker_shows_what_is_left_today() {
        let at = |h, m| NaiveDate::from_ymd_opt(2026, 12, 24).unwrap().and_hms_opt(h, m, 0).unwrap();
        let ev = |a: NaiveDateTime, b, t: &str| Event { start: a, end: b, all_day: false, title: t.into() };
        let a =
            Agenda { configured: true, events: vec![ev(at(9, 0), at(10, 0), "Früh"), ev(at(14, 0), at(15, 0), "Zahnarzt")], error: None };
        assert_eq!(a.ticker(at(8, 0)), "09:00 Früh   ·   14:00 Zahnarzt");
        assert_eq!(a.ticker(at(14, 30)), "bis 15:00 Zahnarzt");
        assert_eq!(a.ticker(at(16, 0)), "Für heute alles erledigt");
        assert_eq!(Agenda::default().ticker(at(8, 0)), "Kalender verbinden");
    }

    #[test]
    fn only_ical_addresses_are_accepted() {
        assert_eq!(normalize(" webcal://p.example/x.ics\n").unwrap(), "https://p.example/x.ics");
        assert!(normalize("https://calendar.google.com/calendar/ical/a%40b/private-1/basic.ics").is_ok());
        for bad in
            ["http://x/y.ics", "https://calendar.google.com/calendar/u/0/r", "https://x/\"\noutput = /etc/passwd", "file:///etc/passwd", ""]
        {
            assert!(normalize(bad).is_err(), "{bad}");
        }
    }
}
