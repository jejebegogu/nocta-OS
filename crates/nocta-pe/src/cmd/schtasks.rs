//! `schtasks`: Aufgaben der Aufgabenplanung anlegen, ändern, zeigen, starten und löschen.
//!
//! Quelle: Microsoft-Dokumentation „schtasks“ (create, change, delete, query, run, end). Andere
//! Rechner und fremde Konten lehnt es ab; Kennwörter nimmt es entgegen und speichert sie nicht.

use super::{Io, Shell};
use crate::tasks::{self, Task};
use nocta_i18n::{pick, tf};
use std::collections::HashMap;

type Out = Result<i32, String>;

/// Schalter mit einem Wert
const VALUES: &[&str] = &[
    "s", "u", "p", "tn", "tr", "sc", "mo", "d", "m", "i", "st", "ri", "et", "du", "sd", "ed", "ru", "rp", "xml", "rl", "delay", "ec", "fo",
];
/// Schalter ohne Wert
const FLAGS: &[&str] = &["f", "it", "np", "z", "v1", "k", "enable", "disable", "nh", "v", "hresult"];
const WEEKDAYS: [(&str, &str); 7] = [
    ("SUN", "Sunday"),
    ("MON", "Monday"),
    ("TUE", "Tuesday"),
    ("WED", "Wednesday"),
    ("THU", "Thursday"),
    ("FRI", "Friday"),
    ("SAT", "Saturday"),
];

struct Options(HashMap<&'static str, String>);
impl Options {
    fn get(&self, n: &str) -> Option<&str> {
        self.0.get(n).map(String::as_str)
    }
    fn has(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
    fn parse(args: &[String], query: bool) -> Result<Options, String> {
        let mut o = HashMap::new();
        let mut it = args.iter().peekable();
        while let Some(a) = it.next() {
            let n = a.strip_prefix(['/', '-']).unwrap_or("").to_ascii_lowercase();
            // Bei der Abfrage steht /xml meist allein, ONE verlangt ein einziges Dokument
            if query && n == "xml" {
                o.insert("xml", it.next_if(|v| !v.starts_with('/')).cloned().unwrap_or_default());
            } else if let Some(k) = VALUES.iter().find(|k| **k == n) {
                o.insert(*k, it.next().ok_or_else(|| tf!("Nach {a} fehlt ein Wert.", "{a} needs a value."))?.clone());
            } else if let Some(k) = FLAGS.iter().find(|k| **k == n) {
                o.insert(*k, String::new());
            } else {
                return Err(tf!("Der Schalter {a} wird nicht unterstützt.", "The switch {a} is not supported."));
            }
        }
        Ok(Options(o))
    }
    fn name(&self) -> Result<String, String> {
        let n = self.get("tn").ok_or(pick("Der Aufgabenname (/tn) fehlt.", "The task name (/tn) is missing."))?;
        tasks::full_name(n).ok_or_else(|| tf!("Der Aufgabenname „{n}“ ist ungültig.", "The task name “{n}” is not valid."))
    }
    fn number(&self, n: &str, min: i64, max: i64) -> Result<Option<i64>, String> {
        let Some(v) = self.get(n) else { return Ok(None) };
        let ok = v.parse::<i64>().ok().filter(|v| (min..=max).contains(v));
        ok.map(Some).ok_or_else(|| tf!("/{n} erlaubt Werte von {min} bis {max}.", "/{n} takes values from {min} to {max}."))
    }
    /// `HH:mm` in Sekunden, bei Dauern auch `HHHH:mm`
    fn clock(&self, n: &str) -> Result<Option<i64>, String> {
        let Some(v) = self.get(n) else { return Ok(None) };
        let hours = if n == "du" { 9999 } else { 23 };
        let t = v.split_once(':').and_then(|(h, m)| Some((h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)));
        t.filter(|(h, m)| (0..=hours).contains(h) && (0..60).contains(m))
            .map(|(h, m)| Some(h * 3600 + m * 60))
            .ok_or_else(|| tf!("/{n}: „{v}“ ist keine Zeit (HH:mm).", "/{n}: “{v}” is not a time (HH:mm)."))
    }
    /// Datum in der Schreibweise der Systemsprache; `yyyy/mm/dd` geht immer
    fn date(&self, n: &str) -> Result<Option<(i32, u32, u32)>, String> {
        let Some(v) = self.get(n) else { return Ok(None) };
        let p: Vec<u32> = v.split(['/', '.', '-']).filter_map(|x| x.parse().ok()).collect();
        let d = match p[..] {
            [y, m, d] if y > 999 => Some((y, m, d)),
            [d, m, y] if v.contains('.') => Some((y, m, d)),
            [a, b, y] => Some(if nocta_i18n::german() { (y, b, a) } else { (y, a, b) }),
            _ => None,
        };
        d.filter(|(y, m, d)| *y > 999 && (1..=12).contains(m) && (1..=31).contains(d))
            .map(|(y, m, d)| Some((y as i32, m, d)))
            .ok_or_else(|| tf!("/{n}: „{v}“ ist kein Datum.", "/{n}: “{v}” is not a date."))
    }
}

pub fn main(sh: &Shell, io: &Io, args: &[String]) -> Out {
    let verb = args.first().map(|a| a.to_ascii_lowercase().replacen('-', "/", 1)).unwrap_or("/query".into());
    let rest = args.get(1..).unwrap_or(&[]);
    // „schtasks /fo list“ ist eine Abfrage ohne das Wort
    let known = matches!(verb.as_str(), "/create" | "/change" | "/delete" | "/query" | "/run" | "/end");
    let (verb, rest) = if known { (verb.as_str(), rest) } else { ("/query", args) };
    let done = Options::parse(rest, verb == "/query").and_then(|o| {
        let here = sh.lookup("COMPUTERNAME").unwrap_or_default();
        if o.get("s").is_some_and(|s| !s.trim_matches('\\').eq_ignore_ascii_case(&here)) {
            return Err(pick("Andere Rechner werden nicht unterstützt.", "Other computers are not supported.").into());
        }
        match verb {
            "/create" => create(sh, io, &o),
            "/change" => change(sh, io, &o),
            "/delete" => delete(io, &o),
            "/run" => run(io, &o),
            "/end" => end(io, &o),
            _ => query(sh, io, &o),
        }
    });
    Ok(done.unwrap_or_else(|e| {
        io.error(&tf!("FEHLER: {e}", "ERROR: {e}"));
        1
    }))
}

fn load(o: &Options) -> Result<(String, Task), String> {
    let n = o.name()?;
    tasks::load(&n).ok_or_else(|| {
        tf!(
            "Der angegebene Aufgabenname „{n}“ ist im System nicht vorhanden.",
            "The specified task name “{n}” does not exist in the system."
        )
    })
}
fn save(name: &str, task: &Task) -> Result<(), String> {
    tasks::save(name, task).map_err(|e| tf!("{name} lässt sich nicht speichern: {e}", "{name} could not be saved: {e}"))
}
fn sure(io: &Io, o: &Options, question: &str) -> bool {
    o.has("f") || super::builtins::ask(io, question)
}
/// Konto aus /ru: SYSTEM und Dienstkonten oder der eigene Name. Laufen wird alles als Benutzer.
fn account(sh: &Shell, name: &str) -> Result<String, String> {
    let short = name.rsplit('\\').next().unwrap_or("");
    let me = sh.lookup("USERNAME").unwrap_or_default();
    if short.eq_ignore_ascii_case(&me) {
        return Ok(format!("{}\\{me}", sh.lookup("USERDOMAIN").unwrap_or_default()));
    }
    match short.to_ascii_uppercase().as_str() {
        "" | "SYSTEM" => Ok("S-1-5-18".into()),
        "LOCAL SERVICE" | "LOCALSERVICE" => Ok("S-1-5-19".into()),
        "NETWORK SERVICE" | "NETWORKSERVICE" => Ok("S-1-5-20".into()),
        _ => Err(tf!("Das Konto „{name}“ gibt es nicht.", "There is no account “{name}”.")),
    }
}

// ---- Anlegen -----------------------------------------------------------------------------------------------

fn create(sh: &Shell, io: &Io, o: &Options) -> Out {
    let name = o.name()?;
    let mut task = match o.get("xml") {
        Some(f) => {
            let path = sh.unix(f).unwrap_or_default();
            let bytes = std::fs::read(&path).map_err(|e| super::builtins::explain(f, &e))?;
            Task::parse(&bytes)?
        }
        None => Task::parse(compose(sh, o)?.as_bytes())?,
    };
    if let Some(u) = o.get("ru") {
        task.set("Principals/Principal/UserId", &account(sh, u)?);
    }
    task.set("RegistrationInfo/URI", &name);
    if tasks::load(&name).is_some()
        && !sure(io, o, &tf!("Die Aufgabe {name} gibt es schon. Ersetzen (J/N)? ", "The task {name} already exists. Replace it (Y/N)? "))
    {
        return Ok(1);
    }
    save(&name, &task)?;
    tasks::registered(&name);
    for kind in task.deaf() {
        io.error(&tf!(
            "WARNUNG: Den Auslöser {kind} kennt Nocta nicht, er startet die Aufgabe nie.",
            "WARNING: Nocta does not support the trigger {kind}, it will never start the task."
        ));
    }
    io.line(&tf!(
        "ERFOLGREICH: Die geplante Aufgabe „{name}“ wurde erstellt.",
        "SUCCESS: The scheduled task “{name}” has successfully been created."
    ));
    Ok(0)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
/// `/tr` in Programm und Argumente teilen; ohne Pfad gilt System32
fn split_run(line: &str) -> (String, String) {
    let line = line.trim();
    let (program, args) = match line.strip_prefix(['"', '\'']) {
        Some(r) => r.split_once(['"', '\'']).unwrap_or((r, "")),
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    let program = if program.contains(['\\', '/', ':', '%']) { program.to_string() } else { format!("C:\\Windows\\System32\\{program}") };
    (program, args.trim().to_string())
}

/// Aufgabe aus den Schaltern als XML, mit den Vorgaben von Windows
fn compose(sh: &Shell, o: &Options) -> Result<String, String> {
    let run = o.get("tr").ok_or(pick("Der Befehl (/tr) fehlt.", "The command (/tr) is missing."))?;
    let kind = o.get("sc").ok_or(pick("Der Zeitplan (/sc) fehlt.", "The schedule (/sc) is missing."))?.to_ascii_uppercase();
    let now = tasks::now();
    let l = tasks::local(now);
    let (y, m, d) = o.date("sd")?.unwrap_or((l.year, l.month, l.day));
    let clock = o.clock("st")?;
    let start = tasks::moment(y, m, d as i64, clock.unwrap_or((l.hour * 3600 + l.minute * 60) as i64));
    let end = o.date("ed")?.map(|(y, m, d)| tasks::moment(y, m, d as i64, DAY - 1));
    let modifier = |max| o.number("mo", 1, max).map(|n| n.unwrap_or(1));

    let span = match (o.clock("du")?, o.clock("et")?) {
        (Some(d), _) => Some(d),
        (None, Some(e)) => Some((e - clock.unwrap_or(0)).rem_euclid(DAY)),
        _ => None,
    };
    let repetition = |every: i64| {
        let mut s = format!("<Repetition><Interval>PT{every}M</Interval>");
        if let Some(d) = span {
            s += &format!("<Duration>PT{}M</Duration><StopAtDurationEnd>{}</StopAtDurationEnd>", d / 60, o.has("k"));
        }
        s + "</Repetition>"
    };
    let repeat = match o.number("ri", 1, 599_940)? {
        Some(n) => repetition(n),
        None if span.is_some() => repetition(10),
        None => String::new(),
    };
    let bounds = format!(
        "<StartBoundary>{}</StartBoundary>{}",
        tasks::write_time(start),
        end.map(|e| format!("<EndBoundary>{}</EndBoundary>", tasks::write_time(e))).unwrap_or_default()
    );
    let calendar = |repeat: &str, days: String| format!("<CalendarTrigger>{repeat}{bounds}{days}</CalendarTrigger>");
    let daily = |n: i64| format!("<ScheduleByDay><DaysInterval>{n}</DaysInterval></ScheduleByDay>");
    let trigger = match kind.as_str() {
        "MINUTE" | "HOURLY" => {
            let every = if kind == "MINUTE" { modifier(1439)? } else { modifier(23)? * 60 };
            match span {
                // Mit Ende gilt der Zeitraum jeden Tag aufs Neue
                Some(_) => calendar(&repetition(every), daily(1)),
                None => format!("<TimeTrigger>{}{bounds}</TimeTrigger>", repetition(every)),
            }
        }
        "DAILY" => calendar(&repeat, daily(modifier(365)?)),
        "WEEKLY" => {
            let days = weekdays(o.get("d"), l.weekday)?;
            let every = modifier(52)?;
            calendar(&repeat, format!("<ScheduleByWeek><WeeksInterval>{every}</WeeksInterval>{days}</ScheduleByWeek>"))
        }
        "MONTHLY" => calendar(&repeat, monthly(o, m, l.weekday)?),
        "ONCE" if clock.is_none() => return Err(pick("Bei ONCE fehlt die Startzeit (/st).", "ONCE needs a start time (/st).").into()),
        "ONCE" => format!("<TimeTrigger>{repeat}{bounds}</TimeTrigger>"),
        "ONSTART" | "ONLOGON" => {
            let name = if kind == "ONLOGON" { "LogonTrigger" } else { "BootTrigger" };
            // /delay steht als mmmm:ss
            let delay =
                match o.get("delay").map(|v| v.split_once(':').and_then(|(m, s)| Some((m.parse::<u32>().ok()?, s.parse::<u32>().ok()?)))) {
                    None => String::new(),
                    Some(Some((m, s))) => format!("<Delay>PT{m}M{s}S</Delay>"),
                    Some(None) => return Err(pick("/delay erwartet mmmm:ss.", "/delay expects mmmm:ss.").into()),
                };
            format!("<{name}>{delay}</{name}>")
        }
        k => return Err(tf!("Der Zeitplan {k} wird nicht unterstützt.", "The schedule {k} is not supported.")),
    };
    // „Nach Ablauf löschen“ braucht ein Ende
    let expire = match (o.has("z"), trigger.contains("<EndBoundary>")) {
        (true, false) => return Err(pick("/z braucht ein Enddatum (/ed).", "/z needs an end date (/ed).").into()),
        (true, true) => "<DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter>",
        _ => "",
    };
    let level = match o.get("rl").map(str::to_ascii_uppercase).as_deref() {
        None | Some("LIMITED") => "LeastPrivilege",
        Some("HIGHEST") => "HighestAvailable",
        Some(_) => return Err(pick("/rl erlaubt LIMITED und HIGHEST.", "/rl takes LIMITED or HIGHEST.").into()),
    };
    let me = account(sh, &sh.lookup("USERNAME").unwrap_or_default())?;
    let (program, args) = split_run(run);
    let args = if args.is_empty() { String::new() } else { format!("<Arguments>{}</Arguments>", escape(&args)) };
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n<Task version=\"1.2\" xmlns=\"{}\"><RegistrationInfo><Date>{}</Date><Author>{me}</Author></RegistrationInfo>\
         <Triggers>{trigger}</Triggers><Principals><Principal id=\"Author\"><UserId>{me}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>{level}</RunLevel></Principal></Principals>\
         <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>{expire}</Settings>\
         <Actions Context=\"Author\"><Exec><Command>{}</Command>{args}</Exec></Actions></Task>",
        tasks::NAMESPACE,
        tasks::write_time(now),
        escape(&program),
        me = escape(&me),
    ))
}
const DAY: i64 = 86_400;

fn weekdays(list: Option<&str>, today: u32) -> Result<String, String> {
    let names: Vec<&str> = match list {
        None => vec![WEEKDAYS[today as usize].1],
        Some("*") => WEEKDAYS.iter().map(|d| d.1).collect(),
        Some(l) => l
            .split(',')
            .map(|d| WEEKDAYS.iter().find(|w| w.0.eq_ignore_ascii_case(d.trim())).map(|w| w.1))
            .collect::<Option<_>>()
            .ok_or_else(|| tf!("/d: „{l}“ sind keine Wochentage (MON, TUE …).", "/d: “{l}” are not weekdays (MON, TUE …)."))?,
    };
    Ok(format!("<DaysOfWeek>{}</DaysOfWeek>", names.iter().map(|n| format!("<{n} />")).collect::<String>()))
}
fn monthly(o: &Options, start: u32, today: u32) -> Result<String, String> {
    let bad = || {
        pick("Die Angaben zu MONTHLY (/mo, /d, /m) passen nicht zusammen.", "The options for MONTHLY (/mo, /d, /m) do not fit together.")
            .to_string()
    };
    let which = o.get("mo").unwrap_or("1").to_ascii_uppercase();
    let step = which.parse::<u32>().ok();
    let months: Vec<&str> = match (o.get("m"), step) {
        (None | Some("*"), Some(n)) if (1..=12).contains(&n) => {
            (0..12).filter(|i| (i + 13 - start) % 12 % n == 0).map(|i| tasks::MONTHS[i as usize]).collect()
        }
        (None | Some("*"), None) => tasks::MONTHS.to_vec(),
        (Some(l), _) => l
            .split(',')
            .map(|m| tasks::MONTHS.iter().copied().find(|n| n[..3].eq_ignore_ascii_case(m.trim())))
            .collect::<Option<_>>()
            .ok_or_else(bad)?,
        _ => return Err(bad()),
    };
    let months = format!("<Months>{}</Months>", months.iter().map(|m| format!("<{m} />")).collect::<String>());
    let day = |d: &str| format!("<ScheduleByMonth><DaysOfMonth><Day>{d}</Day></DaysOfMonth>{months}</ScheduleByMonth>");
    if let Some(w) = ["FIRST", "SECOND", "THIRD", "FOURTH", "LAST"].iter().position(|w| *w == which) {
        let week = if w == 4 { "Last".into() } else { (w + 1).to_string() };
        let days = weekdays(o.get("d"), today)?;
        return Ok(format!("<ScheduleByMonthDayOfWeek><Weeks><Week>{week}</Week></Weeks>{days}{months}</ScheduleByMonthDayOfWeek>"));
    }
    match (which.as_str(), step) {
        ("LASTDAY", _) => Ok(day("Last")),
        (_, Some(_)) => Ok(day(&o.number("d", 1, 31)?.unwrap_or(1).to_string())),
        _ => Err(bad()),
    }
}

// ---- Ändern, Löschen, Starten ------------------------------------------------------------------------------

fn change(sh: &Shell, io: &Io, o: &Options) -> Out {
    // Zeitplan und Rechte ändert nur ein neues Anlegen; still übergehen wäre falsch
    if let Some(k) = o.0.keys().find(|k| !matches!(**k, "s" | "tn" | "tr" | "ru" | "rp" | "enable" | "disable" | "hresult")) {
        return Err(tf!("Der Schalter /{k} wird bei /change nicht unterstützt.", "The switch /{k} is not supported with /change."));
    }
    let (name, mut task) = load(o)?;
    if o.has("enable") || o.has("disable") {
        task.set("Settings/Enabled", if o.has("enable") { "true" } else { "false" });
    }
    if let Some(u) = o.get("ru") {
        task.set("Principals/Principal/UserId", &account(sh, u)?);
    }
    if let Some(r) = o.get("tr") {
        let (program, args) = split_run(r);
        task.set("Actions/Exec/Command", &program);
        task.set("Actions/Exec/Arguments", &args);
    }
    save(&name, &task)?;
    tasks::wake();
    io.line(&tf!(
        "ERFOLGREICH: Die Parameter der geplanten Aufgabe „{name}“ wurden geändert.",
        "SUCCESS: The parameters of scheduled task “{name}” have been changed."
    ));
    Ok(0)
}
fn delete(io: &Io, o: &Options) -> Out {
    let all = o.get("tn") == Some("*");
    let names = if all { tasks::names() } else { vec![load(o)?.0] };
    let what = if all { "*" } else { &names[0] };
    if !sure(
        io,
        o,
        &tf!("Soll die Aufgabe {what} wirklich gelöscht werden (J/N)? ", "Are you sure you want to remove the task {what} (Y/N)? "),
    ) {
        return Ok(1);
    }
    for name in names {
        tasks::delete(&name).map_err(|e| super::builtins::explain(&name, &e))?;
        io.line(&tf!(
            "ERFOLGREICH: Die geplante Aufgabe „{name}“ wurde gelöscht.",
            "SUCCESS: The scheduled task “{name}” was successfully deleted."
        ));
    }
    Ok(0)
}
fn run(io: &Io, o: &Options) -> Out {
    let (name, _) = load(o)?;
    if !tasks::start(&name) {
        return Err(tf!("{name} lässt sich nicht starten.", "{name} could not be started."));
    }
    io.line(&tf!("ERFOLGREICH: Die geplante Aufgabe „{name}“ wird gestartet.", "SUCCESS: Attempted to run the scheduled task “{name}”."));
    Ok(0)
}
fn end(io: &Io, o: &Options) -> Out {
    let (name, _) = load(o)?;
    if !tasks::stop(&name) {
        return Err(tf!("Die Aufgabe „{name}“ läuft gerade nicht.", "The task “{name}” is not running."));
    }
    io.line(&tf!("ERFOLGREICH: Die geplante Aufgabe „{name}“ wurde beendet.", "SUCCESS: The scheduled task “{name}” has been terminated."));
    Ok(0)
}

// ---- Abfragen ----------------------------------------------------------------------------------------------

fn query(sh: &Shell, io: &Io, o: &Options) -> Out {
    let list: Vec<(String, Task)> = match o.get("tn") {
        Some(_) => vec![load(o)?],
        None => tasks::names().iter().filter_map(|n| tasks::load(n)).collect(),
    };
    if o.has("xml") {
        for (_, t) in &list {
            io.line(&t.xml());
        }
        return Ok(0);
    }
    let format = o.get("fo").unwrap_or("TABLE").to_ascii_uppercase();
    if list.is_empty() {
        io.line(pick(
            "INFORMATION: Es sind keine geplanten Aufgaben vorhanden.",
            "INFO: There are no scheduled tasks presently available.",
        ));
        return Ok(0);
    }
    let none = || pick("Nicht zutreffend", "N/A").to_string();
    let time = |t: Option<i64>| t.map_or_else(none, |t| tasks::write_time(t).replace('T', " "));
    let mut head = vec![pick("Aufgabenname", "TaskName"), pick("Nächste Laufzeit", "Next Run Time"), "Status"];
    if o.has("v") {
        head.extend([
            pick("Letzte Laufzeit", "Last Run Time"),
            pick("Letztes Ergebnis", "Last Result"),
            pick("Autor", "Author"),
            pick("Auszuführende Aufgabe", "Task To Run"),
            pick("Starten in", "Start In"),
            pick("Kommentar", "Comment"),
            pick("Status der geplanten Aufgabe", "Scheduled Task State"),
            pick("Als Benutzer ausführen", "Run As User"),
        ]);
    }
    let rows = list.iter().map(|(name, t)| {
        let last = tasks::last(name);
        let status = match (t.enabled(), last.running) {
            (_, Some(_)) => pick("Wird ausgeführt", "Running"),
            (false, _) => pick("Deaktiviert", "Disabled"),
            _ => pick("Bereit", "Ready"),
        };
        let mut row = vec![name.clone(), time(t.next(name, tasks::now(), &tasks::events(name))), status.into()];
        if o.has("v") {
            let (line, dir) = t.actions().into_iter().flatten().next().unwrap_or_default();
            row.extend([
                time(last.at),
                last.result.unwrap_or(tasks::NEVER_RUN).to_string(),
                t.text("RegistrationInfo/Author").unwrap_or_else(none),
                line,
                dir.unwrap_or_else(none),
                t.text("RegistrationInfo/Description").unwrap_or_else(none),
                if t.enabled() { pick("Aktiviert", "Enabled") } else { pick("Deaktiviert", "Disabled") }.into(),
                sh.lookup("USERNAME").unwrap_or_default(),
            ]);
        }
        row
    });
    match format.as_str() {
        "LIST" => {
            let width = head.iter().map(|h| h.chars().count()).max().unwrap_or(0) + 1;
            for row in rows {
                io.line("");
                head.iter().zip(row).for_each(|(h, v)| io.line(&format!("{:width$} {v}", format!("{h}:"))));
            }
        }
        "CSV" => {
            let line = |v: Vec<String>| io.line(&v.iter().map(|v| format!("\"{}\"", v.replace('"', "\"\""))).collect::<Vec<_>>().join(","));
            if !o.has("nh") {
                line(head.iter().map(|h| h.to_string()).collect());
            }
            rows.for_each(line);
        }
        "TABLE" if o.has("v") => {
            return Err(pick("/v braucht /fo LIST oder /fo CSV.", "/v needs /fo LIST or /fo CSV.").into());
        }
        "TABLE" => {
            let line = |v: &[&str]| io.line(format!("{:<40} {:<22} {}", v[0], v[1], v[2]).trim_end());
            let mut folder = None;
            for row in rows {
                let (dir, name) = row[0].rsplit_once('\\').unwrap_or(("", &row[0]));
                if folder.as_deref() != Some(dir) {
                    io.line("");
                    io.line(&format!("{}: {}", pick("Ordner", "Folder"), if dir.is_empty() { "\\" } else { dir }));
                    if !o.has("nh") {
                        line(&head);
                        line(&[&"=".repeat(40), &"=".repeat(22), &"=".repeat(15)]);
                    }
                    folder = Some(dir.to_string());
                }
                line(&[name, &row[1], &row[2]]);
            }
        }
        _ => return Err(pick("/fo erlaubt TABLE, LIST und CSV.", "/fo takes TABLE, LIST or CSV.").into()),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::{Days, Events, When};

    fn task(args: &str) -> Result<Task, String> {
        let args: Vec<String> = crate::win::process::split_command_line(args);
        Task::parse(compose(&Shell::new("schtasks"), &Options::parse(&args, false)?)?.as_bytes())
    }
    fn when(args: &str) -> When {
        task(&format!("/tn a /tr a.exe {args}")).unwrap().triggers().remove(0).when
    }

    #[test]
    fn switches_become_triggers() {
        assert_eq!(when("/sc daily /mo 3"), When::Calendar(Days::Every(3)));
        assert_eq!(when("/sc weekly /mo 2 /d MON,FRI"), When::Calendar(Days::Weeks { every: 2, on: 0b100010 }));
        assert_eq!(when("/sc monthly /mo LASTDAY /m FEB"), When::Calendar(Days::Month { days: 1, months: 1 << 2 }));
        assert_eq!(when("/sc monthly /mo 3 /d 15 /sd 2026/02/01"), When::Calendar(Days::Month { days: 1 << 15, months: 0b1001_0010_0100 }));
        assert_eq!(when("/sc monthly /mo second /d SUN /m MAY"), When::Calendar(Days::MonthWeek { weeks: 1 << 2, on: 1, months: 1 << 5 }));
        assert_eq!(when("/sc onlogon /delay 0002:30"), When::Logon(150));
        assert!(task("/tn a /tr a.exe /sc once").is_err());
        assert!(task("/tn a /tr a.exe /sc onidle /i 10").is_err());
        assert!(task("/tn a /tr a.exe /sc daily /z").is_err());
    }
    #[test]
    fn command_and_repetition() {
        let t = task(r#"/tn a /tr "\"C:\Pro & Co\a.exe\" /x 1" /sc minute /mo 20 /sd 2026/03/02 /st 10:00"#).unwrap();
        assert_eq!(t.actions(), [Ok((r#""C:\Pro & Co\a.exe" /x 1"#.to_string(), None))]);
        let start = tasks::moment(2026, 3, 2, 36_000);
        let e = Events::default();
        assert_eq!(t.next("a", start - 5, &e), Some(start));
        assert_eq!(t.next("a", start + 1201, &e), Some(start + 2400));
        // Mit Ende gilt der Zeitraum jeden Tag neu
        let t = task("/tn a /tr a.exe /sc hourly /sd 2026/03/02 /st 10:00 /du 02:00").unwrap();
        assert_eq!(t.next("a", start + 7200, &e), Some(start + 86_400));
        assert_eq!(t.actions()[0].as_ref().unwrap().0, "\"C:\\Windows\\System32\\a.exe\"");
    }
}
