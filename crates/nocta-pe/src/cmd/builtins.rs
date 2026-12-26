//! Die eingebauten Befehle von cmd (cd, copy, dir, set …).

use super::{decode, split_words, unquote, Io, Run, Saved, Shell, Stop};
use crate::win::{paths, sysinfo};
use std::io::ErrorKind;
use std::path::Path;

pub const NAMES: &[&str] = &[
    "assoc", "break", "call", "cd", "chdir", "cls", "color", "copy", "date", "del", "dir", "echo", "endlocal", "erase", "exit", "ftype",
    "goto", "md", "mkdir", "mklink", "move", "path", "pause", "popd", "prompt", "pushd", "rd", "rem", "ren", "rename", "rmdir", "set",
    "setlocal", "shift", "start", "time", "title", "type", "ver", "verify", "vol",
];

/// Verständliche Meldung zu einem Dateifehler
pub fn explain(name: &str, e: &std::io::Error) -> String {
    let why = match e.kind() {
        ErrorKind::NotFound => nocta_i18n::pick("Datei oder Ordner nicht gefunden", "File or folder not found"),
        ErrorKind::PermissionDenied => nocta_i18n::pick("Zugriff verweigert", "Access is denied"),
        ErrorKind::AlreadyExists => nocta_i18n::pick("gibt es schon", "already exists"),
        ErrorKind::DirectoryNotEmpty => nocta_i18n::pick("Der Ordner ist nicht leer", "The folder is not empty"),
        ErrorKind::IsADirectory => nocta_i18n::pick("ist ein Ordner", "is a folder"),
        ErrorKind::NotADirectory => nocta_i18n::pick("ist kein Ordner", "is not a folder"),
        ErrorKind::StorageFull => nocta_i18n::pick("Der Datenträger ist voll", "The disk is full"),
        _ => return format!("{name}: {e}"),
    };
    format!("{name}: {why}.")
}

/// Zahl wie bei IF und SET /A: dezimal, 0x hexadezimal, führende 0 oktal
pub fn number(s: &str) -> Option<i32> {
    let s = s.trim();
    let (neg, d) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let v = if let Some(h) = d.strip_prefix("0x").or_else(|| d.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()?
    } else if d.len() > 1 && d.starts_with('0') {
        i64::from_str_radix(d, 8).ok()?
    } else {
        d.parse().ok()?
    };
    let v = if neg { -v } else { v };
    // 0xFFFFFFFF ist -1
    i32::try_from(v).ok().or_else(|| u32::try_from(v).ok().map(|u| u as i32))
}

fn local(secs: i64) -> libc::tm {
    // SAFETY: localtime_r schreibt nur in die eigene Struktur
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut t);
        t
    }
}
fn now() -> (libc::tm, u32) {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (local(d.as_secs() as i64), d.subsec_millis() / 10)
}
fn german() -> bool {
    sysinfo::lang_id() & 0x3FF == 7
}
/// %DATE% im Format der Sprache (deutsch 24.12.2026, sonst wie in den USA)
pub fn date() -> String {
    let t = now().0;
    if german() {
        return format!("{:02}.{:02}.{}", t.tm_mday, t.tm_mon + 1, t.tm_year + 1900);
    }
    let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][t.tm_wday.rem_euclid(7) as usize];
    format!("{day} {:02}/{:02}/{}", t.tm_mon + 1, t.tm_mday, t.tm_year + 1900)
}
/// %TIME%: Stunden mit Leerzeichen statt führender Null
pub fn time() -> String {
    let (t, cs) = now();
    format!("{:2}:{:02}:{:02}{}{cs:02}", t.tm_hour, t.tm_min, t.tm_sec, if german() { ',' } else { '.' })
}
pub fn file_time(m: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    let t = local(m.mtime());
    let y = t.tm_year + 1900;
    if german() {
        return format!("{:02}.{:02}.{y} {:02}:{:02}", t.tm_mday, t.tm_mon + 1, t.tm_hour, t.tm_min);
    }
    let (h, half) = (t.tm_hour % 12, if t.tm_hour < 12 { "AM" } else { "PM" });
    format!("{:02}/{:02}/{y} {:02}:{:02} {half}", t.tm_mon + 1, t.tm_mday, if h == 0 { 12 } else { h }, t.tm_min)
}
pub fn attribute_string(p: &Path, m: &std::fs::Metadata) -> String {
    use crate::win::fs::{attributes_of, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY};
    let a = attributes_of(p, m);
    [(FILE_ATTRIBUTE_DIRECTORY, 'd'), (FILE_ATTRIBUTE_READONLY, 'r'), (FILE_ATTRIBUTE_ARCHIVE, 'a'), (FILE_ATTRIBUTE_HIDDEN, 'h'), (4, 's')]
        .iter()
        .map(|(f, c)| if a & f != 0 { *c } else { '-' })
        .chain("------".chars())
        .collect()
}
pub fn version() -> String {
    let (a, b, c) = sysinfo::VERSION;
    format!("Microsoft Windows [Version {a}.{b}.{c}] (Nocta)")
}

/// Schalter (klein, ohne „/“) und übrige Wörter ohne Anführungszeichen
fn options(args: &str) -> (Vec<String>, Vec<String>) {
    let (mut opts, mut words) = (vec![], vec![]);
    for w in split_words(args) {
        // „datei/s“: der Schalter hängt am Namen
        let cut = if w.contains('"') {
            if w.starts_with('/') {
                0
            } else {
                w.len()
            }
        } else {
            w.find('/').unwrap_or(w.len())
        };
        let (name, sw) = w.split_at(cut);
        if !name.is_empty() {
            words.push(unquote(name));
        }
        opts.extend(sw.split('/').filter(|s| !s.is_empty()).map(|s| s.to_ascii_lowercase()));
    }
    (opts, words)
}

fn file_name(p: &str) -> &str {
    p.rsplit(['\\', '/', ':']).next().unwrap_or(p)
}
fn has_wildcard(p: &str) -> bool {
    p.contains(['*', '?'])
}

/// Neuer Name nach Muster (`ren *.txt *.bak`): `*` übernimmt den Rest des Teils, `?` ein Zeichen
fn rename_by(mask: &str, old: &str) -> String {
    let split = |s: &str| s.rsplit_once('.').map_or((s.to_string(), None), |(a, b)| (a.to_string(), Some(b.to_string())));
    let part = |m: &str, o: &str| {
        let mut out = String::new();
        let mut it = o.chars();
        for c in m.chars() {
            match c {
                '*' => out.extend(it.by_ref()),
                '?' => out.extend(it.next()),
                c => {
                    it.next();
                    out.push(c);
                }
            }
        }
        out
    };
    let ((mb, me), (ob, oe)) = (split(mask), split(old));
    let base = part(&mb, &ob);
    match me {
        Some(e) => format!("{base}.{}", part(&e, oe.as_deref().unwrap_or(""))),
        None => base,
    }
}

impl Shell {
    pub(super) fn builtin(&mut self, name: &str, args: &str, io: &Io) -> Run {
        let r = match name {
            "echo" => self.echo(args, io),
            "rem" | "break" | "cls" | "color" | "verify" => {
                if name == "cls" && io.is_tty(1) {
                    io.print("\x1b[2J\x1b[H");
                }
                Ok(None)
            }
            "title" => {
                if io.is_tty(1) {
                    io.print(&format!("\x1b]0;{}\x07", args.trim()));
                }
                Ok(None)
            }
            "set" => self.set(args, io),
            "cd" | "chdir" => self.cd(args, io),
            "pushd" => {
                if args.trim().is_empty() {
                    self.dirs.iter().rev().for_each(|d| io.line(d));
                    Ok(None)
                } else {
                    let old = self.cwd.clone();
                    self.cd(&format!(" /d {args}"), io).inspect(|_| self.dirs.push(old))
                }
            }
            "popd" => match self.dirs.pop() {
                Some(d) => {
                    self.chdir(d);
                    Ok(None)
                }
                None => Err(String::new()),
            },
            "call" => return self.call(args, io),
            "goto" => return self.goto(args, io),
            "exit" => {
                let mut w = split_words(args).into_iter().peekable();
                let b = w.next_if(|x| x.eq_ignore_ascii_case("/b")).is_some();
                if let Some(c) = w.next().and_then(|c| number(&c)) {
                    self.errorlevel = c;
                }
                // Außerhalb einer Stapeldatei beendet auch exit /b cmd selbst
                return Err(if b && !self.frames.is_empty() { Stop::Return } else { Stop::Exit });
            }
            "shift" => {
                let from = args.trim().strip_prefix('/').and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
                if let Some(f) = self.frames.last_mut() {
                    if from < f.args.len() {
                        f.args.remove(from);
                    }
                }
                Ok(None)
            }
            "setlocal" => {
                let s = Saved { env: self.env.clone(), cwd: self.cwd.clone(), delayed: self.delayed };
                if let Some(f) = self.frames.last_mut() {
                    f.saved.push(s);
                    for w in split_words(args) {
                        match w.to_ascii_lowercase().as_str() {
                            "enabledelayedexpansion" => self.delayed = true,
                            "disabledelayedexpansion" => self.delayed = false,
                            _ => {}
                        }
                    }
                }
                Ok(None)
            }
            "endlocal" => {
                if let Some(s) = self.frames.last_mut().and_then(|f| f.saved.pop()) {
                    self.restore(s);
                }
                Ok(None)
            }
            "path" => {
                let p = args.trim().trim_start_matches('=');
                match p {
                    "" => io.line(&format!("PATH={}", self.lookup("PATH").unwrap_or_default())),
                    ";" => self.set_var("PATH", None),
                    p => self.set_var("PATH", Some(p)),
                }
                Ok(None)
            }
            "prompt" => {
                let p = args.trim();
                self.set_var("PROMPT", (!p.is_empty()).then_some(p));
                Ok(None)
            }
            "ver" => {
                io.line(&format!("\r\n{}", version()));
                Ok(None)
            }
            "vol" => {
                io.line(&nocta_i18n::tf!(" Datenträger in Laufwerk {}: ist Nocta.", " Volume in drive {} is Nocta.", &self.cwd[..1]));
                Ok(None)
            }
            "date" | "time" => {
                let v = if name == "date" { date() } else { time() };
                if args.to_ascii_lowercase().contains("/t") {
                    io.line(&if name == "time" { v[..5].to_string() } else { v });
                    Ok(None)
                } else {
                    io.line(&nocta_i18n::tf!("Aktuell: {v}", "Current: {v}"));
                    Err(nocta_i18n::pick(
                        "Datum und Uhrzeit stellt Nocta in den Einstellungen.",
                        "Date and time are set in the Nocta settings.",
                    )
                    .into())
                }
            }
            "pause" => {
                if !args.contains("nul") {
                    io.print(nocta_i18n::pick("Drücken Sie eine beliebige Taste . . . ", "Press any key to continue . . . "));
                }
                read_key(io);
                io.line("");
                Ok(None)
            }
            "type" => self.type_files(args, io),
            "copy" => self.copy(args, io),
            "move" => self.move_files(args, io),
            "ren" | "rename" => self.rename(args),
            "del" | "erase" => self.delete(args, io),
            "md" | "mkdir" => self.make_dirs(args, io),
            "rd" | "rmdir" => self.remove_dirs(args, io),
            "dir" => self.dir(args, io),
            "mklink" => self.make_link(args, io),
            "start" => self.start(args, io),
            "assoc" | "ftype" => Err(nocta_i18n::pick(
                "Dateizuordnungen verwaltet Nocta in den Einstellungen.",
                "File associations are managed in the Nocta settings.",
            )
            .into()),
            _ => Err(nocta_i18n::tf!("„{name}“ ist nicht umgesetzt.", "“{name}” is not implemented.")),
        };
        match r {
            // Erfolg ohne eigenen Code: ERRORLEVEL bleibt wie unter Windows unverändert
            Ok(None) => Ok(0),
            Ok(Some(c)) => {
                self.errorlevel = c;
                Ok(c)
            }
            Err(e) => {
                if !e.is_empty() {
                    io.error(&e);
                }
                self.errorlevel = 1;
                Ok(1)
            }
        }
    }

    fn echo(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let spaced = args.starts_with([' ', '\t']);
        match args.trim().to_ascii_lowercase().as_str() {
            "on" if spaced => self.echo = true,
            "off" if spaced => self.echo = false,
            "" if spaced || args.is_empty() => io.line(if self.echo {
                nocta_i18n::pick("ECHO ist eingeschaltet (ON).", "ECHO is on.")
            } else {
                nocta_i18n::pick("ECHO ist ausgeschaltet (OFF).", "ECHO is off.")
            }),
            _ => {
                let mut c = args.chars();
                c.next();
                io.line(c.as_str());
            }
        }
        Ok(None)
    }

    fn set(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let t = args.trim_start();
        let low = t.to_ascii_lowercase();
        if low.starts_with("/a") {
            let v = Arith::run(self, &t[2..])?;
            if self.frames.is_empty() {
                io.print(&v.to_string());
            }
            return Ok(None);
        }
        let ask = low.starts_with("/p");
        let t = if ask { t[2..].trim_start() } else { t };
        // set "NAME=Wert" rest: der Text zwischen dem ersten und dem letzten Anführungszeichen
        let t = match t.strip_prefix('"') {
            Some(r) => r.rfind('"').map_or(r, |i| &r[..i]),
            None => t,
        };
        let Some((name, value)) = t.split_once('=').filter(|(n, _)| !n.is_empty()) else {
            if t.starts_with('=') {
                return Err(nocta_i18n::pick("Syntaxfehler.", "Syntax error.").into());
            }
            let p = t.trim_end().to_lowercase();
            let mut v: Vec<_> = self.env.iter().filter(|(k, _)| k.to_lowercase().starts_with(&p)).collect();
            v.sort_by_key(|(k, _)| k.to_uppercase());
            v.iter().for_each(|(k, x)| io.line(&format!("{k}={x}")));
            return if v.is_empty() {
                Err(nocta_i18n::tf!("Die Umgebungsvariable {} ist nicht definiert.", "Environment variable {} not defined", t.trim()))
            } else {
                Ok(None)
            };
        };
        if ask {
            io.print(&unquote(value));
            return match io.read_line() {
                Some(l) if !l.is_empty() => {
                    self.set_var(name, Some(&l));
                    Ok(None)
                }
                _ => Ok(Some(1)),
            };
        }
        self.set_var(name, (!value.is_empty()).then_some(value));
        Ok(None)
    }

    fn cd(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let mut t = args.trim();
        let mut switch = false;
        if t.get(..2).is_some_and(|s| s.eq_ignore_ascii_case("/d")) {
            switch = true;
            t = t[2..].trim_start();
        }
        let p = unquote(t);
        if p.is_empty() {
            io.line(&self.cwd);
            return Ok(None);
        }
        if p.len() == 2 && p.ends_with(':') && !switch {
            io.line(&self.drive_dir(p.chars().next().unwrap_or('C')));
            return Ok(None);
        }
        let u = self
            .unix(&p)
            .filter(|u| u.is_dir())
            .ok_or(nocta_i18n::pick("Das System kann den angegebenen Pfad nicht finden.", "The system cannot find the path specified."))?;
        // Schreibweise vom Dateisystem übernehmen, „..“ ist schon aufgelöst
        let full = paths::to_windows(&u);
        let full = if full.len() == 2 { full + "\\" } else { full };
        if switch || full[..1].eq_ignore_ascii_case(&self.cwd[..1]) {
            self.chdir(full);
        } else if let Some(d) = full.chars().next() {
            self.drives.insert(d.to_ascii_uppercase(), full);
        }
        Ok(None)
    }

    fn call(&mut self, args: &str, io: &Io) -> Run {
        // call ersetzt Prozent-Variablen ein zweites Mal
        let text = self.expand_percent(args);
        let t = text.trim_start();
        let Some(label) = t.strip_prefix(':') else { return self.command(t, io, true) };
        let (name, rest) = super::split_command(label);
        let Some(mut f) = self.frames.last().cloned() else {
            io.error(nocta_i18n::pick("Marken gibt es nur in Stapeldateien.", "Labels only exist in batch files."));
            self.errorlevel = 1;
            return Ok(1);
        };
        if name.eq_ignore_ascii_case("eof") {
            return Ok(0);
        }
        let Some(pos) = find_label(&f.lines, f.pos, name) else {
            io.error(&nocta_i18n::tf!(
                "Die Sprungmarke {name} wurde nicht gefunden.",
                "The system cannot find the batch label specified - {name}"
            ));
            self.errorlevel = 1;
            return Ok(1);
        };
        f.pos = pos;
        f.args = super::args_of(&format!(":{name}"), rest);
        f.rest = rest.trim().into();
        f.saved.clear();
        self.run_frame(f, io)
    }

    fn goto(&mut self, args: &str, io: &Io) -> Run {
        let t = args.trim_start();
        let label = split_words(t.trim_start_matches(':')).into_iter().next().unwrap_or_default();
        let Some(f) = self.frames.last_mut() else { return Ok(0) };
        if label.eq_ignore_ascii_case("eof") && t.starts_with(':') {
            return Err(Stop::Return);
        }
        if let Some(pos) = find_label(&f.lines, f.pos, &label) {
            f.pos = pos;
            return Err(Stop::Goto);
        }
        // Fehlt die Marke, endet die Stapeldatei (samt setlocal), der Rest der Zeile läuft aber noch.
        // Starter von npm-Programmen nutzen das: `goto #_undefined_# 2>nul || "%prog%" %*`
        f.ended = true;
        if let Some(s) = std::mem::take(&mut f.saved).into_iter().next() {
            self.restore(s);
        }
        io.error(&nocta_i18n::tf!(
            "Die Sprungmarke {label} wurde nicht gefunden.",
            "The system cannot find the batch label specified - {label}"
        ));
        self.errorlevel = 1;
        Ok(1)
    }

    // ---- Dateien ---------------------------------------------------------------------------------

    /// Dateien zu einem Namen, Muster oder Ordner (dann alle darin)
    fn files(&self, p: &str) -> Vec<String> {
        if has_wildcard(p) {
            return self.glob(p, true, false);
        }
        match self.unix(p) {
            Some(u) if u.is_dir() => self.glob(&format!("{}\\*", p.trim_end_matches('\\')), true, false),
            Some(u) if u.exists() || u.is_symlink() => vec![p.to_string()],
            _ => vec![],
        }
    }
    fn missing(p: &str) -> String {
        nocta_i18n::tf!("{p}: Datei oder Ordner nicht gefunden.", "{p}: File or folder not found.")
    }

    fn type_files(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let words = options(args).1;
        if words.is_empty() {
            return Err(nocta_i18n::pick("Syntaxfehler: Es fehlt ein Dateiname.", "Syntax error: a file name is missing.").into());
        }
        let many = words.len() > 1 || has_wildcard(&words[0]);
        for w in &words {
            if w.eq_ignore_ascii_case("nul") {
                continue;
            }
            let l = self.files(w);
            if l.is_empty() {
                return Err(Self::missing(w));
            }
            for f in l {
                if many {
                    io.error(&format!("\r\n{f}\r\n\r\n"));
                }
                let b = std::fs::read(self.unix(&f).unwrap_or_default()).map_err(|e| explain(&f, &e))?;
                // UTF-16 mit Kennung gibt auch das Original als Text aus
                if b.starts_with(&[0xFF, 0xFE]) {
                    let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    io.print(&String::from_utf16_lossy(&u));
                } else if std::str::from_utf8(&b).is_ok() || !io.is_tty(1) {
                    io.write(1, &b);
                } else {
                    io.print(&decode(&b));
                }
            }
        }
        Ok(Some(0))
    }

    fn copy(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        // „a + b“ hängt an; Leerzeichen um das Plus dürfen sein
        let joined = args.contains('+') && !args.contains('"') || args.contains(" + ") || args.contains("\"+\"");
        let args = if joined { args.replace(" + ", "+").replace("\"+\"", "+") } else { args.to_string() };
        let (_, words) = options(&args);
        let (src, dst) = match words.as_slice() {
            [s] => (s.clone(), ".".to_string()),
            [s, d] => (s.clone(), d.clone()),
            _ => return Err(nocta_i18n::pick("Syntaxfehler: copy Quelle Ziel", "Syntax error: copy source destination").into()),
        };
        let parts: Vec<&str> = if joined { src.split('+').collect() } else { vec![&src] };
        let du = self.unix(&dst).ok_or(nocta_i18n::pick("Das Laufwerk gibt es nicht.", "The drive does not exist."))?;
        let nul = dst.eq_ignore_ascii_case("nul");
        if joined || src.eq_ignore_ascii_case("nul") || src.eq_ignore_ascii_case("con") {
            let mut data = Vec::new();
            for p in &parts {
                if p.eq_ignore_ascii_case("con") {
                    while let Some(l) = io.read_line().filter(|l| l != "\x1a") {
                        data.extend(format!("{l}\r\n").bytes());
                    }
                } else if !p.eq_ignore_ascii_case("nul") {
                    let l = self.files(p);
                    if l.is_empty() {
                        return Err(Self::missing(p));
                    }
                    for f in l {
                        data.extend(std::fs::read(self.unix(&f).unwrap_or_default()).map_err(|e| explain(&f, &e))?);
                    }
                }
            }
            let to = if du.is_dir() { du.join(file_name(parts[0])) } else { du };
            if !nul {
                std::fs::write(to, data).map_err(|e| explain(&dst, &e))?;
            }
            io.line(nocta_i18n::pick("        1 Datei(en) kopiert.", "        1 file(s) copied."));
            return Ok(Some(0));
        }
        let files = self.files(&src);
        if files.is_empty() {
            return Err(Self::missing(&src));
        }
        for f in &files {
            if files.len() > 1 {
                io.line(f);
            }
            let from = self.unix(f).unwrap_or_default();
            let to = self.target(&dst, f)?;
            if nul {
                continue;
            }
            if from.canonicalize().ok() == to.canonicalize().ok() && to.exists() {
                return Err(nocta_i18n::pick(
                    "Die Datei kann nicht auf sich selbst kopiert werden.",
                    "The file cannot be copied onto itself.",
                )
                .into());
            }
            std::fs::copy(&from, &to).map_err(|e| explain(&dst, &e))?;
            // Die Kopie behält wie unter Windows die Änderungszeit
            if let (Ok(t), Ok(h)) = (from.metadata().and_then(|m| m.modified()), std::fs::File::options().write(true).open(&to)) {
                let _ = h.set_modified(t);
            }
        }
        io.line(&nocta_i18n::tf!("{:9} Datei(en) kopiert.", "{:9} file(s) copied.", files.len()));
        Ok(Some(0))
    }
    /// Ziel für eine Datei: in den Ordner, nach Muster umbenannt oder genau dieser Name
    fn target(&self, dst: &str, src: &str) -> Result<std::path::PathBuf, String> {
        let name = file_name(src);
        let d = if has_wildcard(dst) {
            let cut = dst.rfind(['\\', '/', ':']).map_or(0, |i| i + 1);
            format!("{}{}", &dst[..cut], rename_by(&dst[cut..], name))
        } else {
            dst.to_string()
        };
        let u = self.unix(&d).ok_or(nocta_i18n::pick("Das Laufwerk gibt es nicht.", "The drive does not exist."))?;
        Ok(if u.is_dir() { paths::resolve_case(&u.join(name)) } else { u })
    }

    fn move_files(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let (_, words) = options(args);
        let (src, dst) = match words.as_slice() {
            [s] => (s, "."),
            [s, d] => (s, d.as_str()),
            _ => return Err(nocta_i18n::pick("Syntaxfehler: move Quelle Ziel", "Syntax error: move source destination").into()),
        };
        let list = if has_wildcard(src) { self.glob(src, true, false) } else { vec![src.clone()] };
        let mut n = 0;
        for f in &list {
            let from = self.unix(f).filter(|u| u.exists()).ok_or_else(|| Self::missing(f))?;
            let to = self.target(dst, f.trim_end_matches('\\'))?;
            move_path(&from, &to).map_err(|e| explain(f, &e))?;
            n += 1;
        }
        if n == 0 {
            return Err(Self::missing(src));
        }
        io.line(&nocta_i18n::tf!("{n:9} Datei(en) verschoben.", "{n:9} file(s) moved."));
        Ok(Some(0))
    }

    fn rename(&mut self, args: &str) -> Result<Option<i32>, String> {
        let (_, words) = options(args);
        let [src, mask] = words.as_slice() else {
            return Err(nocta_i18n::pick("Syntaxfehler: ren Name NeuerName", "Syntax error: ren name newname").into());
        };
        if mask.contains(['\\', '/', ':']) {
            return Err(nocta_i18n::pick(
                "Syntaxfehler: Der neue Name darf keinen Pfad enthalten.",
                "Syntax error: the new name must not contain a path.",
            )
            .into());
        }
        let list = if has_wildcard(src) { self.glob(src, true, true) } else { vec![src.clone()] };
        if list.is_empty() {
            return Err(Self::missing(src));
        }
        for f in list {
            let from = self.unix(&f).filter(|u| u.exists()).ok_or_else(|| Self::missing(&f))?;
            let old = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let to = from.with_file_name(rename_by(mask, &old));
            // Nur eine andere Schreibweise ist erlaubt, eine fremde Datei wird nie überschrieben
            if paths::resolve_case(&to).exists() && !to.to_string_lossy().eq_ignore_ascii_case(&from.to_string_lossy()) {
                return Err(nocta_i18n::tf!("{mask}: gibt es schon.", "{mask}: already exists."));
            }
            std::fs::rename(&from, &to).map_err(|e| explain(&f, &e))?;
        }
        Ok(None)
    }

    fn delete(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let (opts, words) = options(args);
        let on = |o: &str| opts.iter().any(|x| x == o);
        if words.is_empty() {
            return Err(nocta_i18n::pick("Syntaxfehler: Es fehlt ein Dateiname.", "Syntax error: a file name is missing.").into());
        }
        for w in &words {
            let is_dir = !has_wildcard(w) && self.unix(w).is_some_and(|u| u.is_dir());
            let all = is_dir || matches!(file_name(w), "*" | "*.*");
            if all
                && !on("q")
                && self.interactive
                && io.is_tty(0)
                && !ask(io, &nocta_i18n::tf!("{w}, wirklich alles löschen (J/N)? ", "{w}, delete everything, are you sure (Y/N)? "))
            {
                continue;
            }
            let mut list = vec![];
            if on("s") {
                let cut = if is_dir { w.len() } else { w.len() - file_name(w).len() };
                let (dir, mask) = w.split_at(cut);
                let mask = if mask.is_empty() { "*" } else { mask };
                for d in self.tree(&self.full(if dir.is_empty() { "." } else { dir })) {
                    list.extend(self.glob(&format!("{}\\{mask}", d.trim_end_matches('\\')), true, false));
                }
            } else {
                list = self.files(w);
            }
            if list.is_empty() {
                // Wie unter Windows nur eine Meldung, kein Fehlercode
                io.error(&Self::missing(w));
            }
            for f in list {
                let u = self.unix(&f).unwrap_or_default();
                let ro = u.metadata().is_ok_and(|m| m.permissions().readonly());
                let r = if ro && !on("f") { Err(ErrorKind::PermissionDenied.into()) } else { std::fs::remove_file(&u) };
                match r {
                    Ok(()) if on("s") && !on("q") => io.line(&nocta_i18n::tf!("Datei gelöscht - {f}", "Deleted file - {f}")),
                    Ok(()) => {}
                    Err(e) => io.error(&explain(&f, &e)),
                }
            }
        }
        Ok(None)
    }

    fn make_dirs(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let words = options(args).1;
        if words.is_empty() {
            return Err(nocta_i18n::pick("Syntaxfehler: Es fehlt ein Ordnername.", "Syntax error: a folder name is missing.").into());
        }
        let mut code = None;
        for w in words {
            let u = self.unix(&w).ok_or(nocta_i18n::pick("Das Laufwerk gibt es nicht.", "The drive does not exist."))?;
            let r = if u.exists() { Err(ErrorKind::AlreadyExists.into()) } else { std::fs::create_dir_all(&u) };
            if let Err(e) = r {
                io.error(&explain(&w, &e));
                code = Some(1);
            }
        }
        Ok(code)
    }

    fn remove_dirs(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let (opts, words) = options(args);
        let on = |o: &str| opts.iter().any(|x| x == o);
        if words.is_empty() {
            return Err(nocta_i18n::pick("Syntaxfehler: Es fehlt ein Ordnername.", "Syntax error: a folder name is missing.").into());
        }
        let mut code = None;
        for w in words {
            let full = self.full(&w);
            // Ein ganzes Laufwerk (bei Z: das Linux-System) räumt auch /s /q nicht ab
            if full.len() <= 3 {
                return Err(nocta_i18n::tf!("{full}: Zugriff verweigert.", "{full}: Access is denied."));
            }
            let u = self.unix(&w).unwrap_or_default();
            if on("s")
                && !on("q")
                && io.is_tty(0)
                && !ask(io, &nocta_i18n::tf!("{w}, wirklich löschen (J/N)? ", "{w}, are you sure (Y/N)? "))
            {
                continue;
            }
            let r = if u.is_symlink() {
                std::fs::remove_file(&u)
            } else if on("s") {
                std::fs::remove_dir_all(&u)
            } else {
                std::fs::remove_dir(&u)
            };
            if let Err(e) = r {
                io.error(&explain(&w, &e));
                code = Some(if e.kind() == ErrorKind::NotFound { 2 } else { 145 });
            }
        }
        Ok(code)
    }

    fn make_link(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let (opts, words) = options(args);
        let [link, target] = words.as_slice() else {
            return Err(nocta_i18n::pick(
                "Syntaxfehler: mklink [/d | /h | /j] Verknüpfung Ziel",
                "Syntax error: mklink [/d | /h | /j] link target",
            )
            .into());
        };
        let l = self.unix(link).ok_or(nocta_i18n::pick("Das Laufwerk gibt es nicht.", "The drive does not exist."))?;
        let r = if opts.iter().any(|o| o == "h") {
            std::fs::hard_link(self.unix(target).unwrap_or_default(), l)
        } else {
            let absolute = target.contains(':') || target.starts_with(['\\', '/']) || opts.iter().any(|o| o == "j");
            let t = if absolute { self.unix(target).unwrap_or_default() } else { target.replace('\\', "/").into() };
            std::os::unix::fs::symlink(t, l)
        };
        r.map_err(|e| explain(link, &e))?;
        io.line(&nocta_i18n::tf!("Verknüpfung erstellt für {link} <<===>> {target}", "symbolic link created for {link} <<===>> {target}"));
        Ok(None)
    }

    fn dir(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let (opts, words) = options(args);
        let on = |o: &str| opts.iter().any(|x| x == o);
        let attrs = opts.iter().find(|o| o.starts_with('a')).map(|o| o[1..].trim_start_matches(':').to_string());
        let order = opts.iter().find(|o| o.starts_with('o')).map(|o| o[1..].trim_start_matches(':').to_string());
        let show = |sh: &Shell, p: &str| {
            let Some(u) = sh.unix(p) else { return false };
            let Ok(m) = std::fs::metadata(&u) else { return attrs.is_some() };
            let a = attribute_string(&u, &m);
            let Some(want) = &attrs else { return !a.contains('h') };
            let mut neg = false;
            want.chars().all(|c| {
                if c == '-' {
                    neg = true;
                    return true;
                }
                let r = a.contains(c) != neg;
                neg = false;
                r
            })
        };
        let words = if words.is_empty() { vec![".".to_string()] } else { words };
        let mut any = false;
        for w in words {
            let is_dir = !has_wildcard(&w) && self.unix(&w).is_some_and(|u| u.is_dir());
            let (dir, mask) = if is_dir { (w.as_str(), "*") } else { w.split_at(w.len() - file_name(&w).len()) };
            let root = self.full(if dir.is_empty() { "." } else { dir });
            let list = if on("s") { self.tree(&root) } else { vec![root] };
            for d in list {
                let prefix = d.trim_end_matches('\\').to_string();
                let mut v: Vec<String> =
                    self.glob(&format!("{prefix}\\{mask}"), true, true).into_iter().filter(|p| show(self, p)).collect();
                if v.is_empty() && on("s") {
                    continue;
                }
                any |= !v.is_empty();
                self.sort(&mut v, order.as_deref());
                if on("b") {
                    v.iter().for_each(|p| io.line(if on("s") { p } else { file_name(p) }));
                    continue;
                }
                io.line(&nocta_i18n::tf!("\r\n Verzeichnis von {d}\r\n", "\r\n Directory of {d}\r\n"));
                let (mut files, mut dirs, mut size) = (0, 0, 0);
                for p in &v {
                    let Some(m) = self.unix(p).and_then(|u| std::fs::metadata(u).ok()) else { continue };
                    let kind = if m.is_dir() {
                        dirs += 1;
                        "   <DIR>         ".to_string()
                    } else {
                        files += 1;
                        size += m.len();
                        format!("{:>17}", grouped(m.len()))
                    };
                    let t = file_time(&m).replacen(' ', "  ", 1);
                    io.line(&format!("{t} {kind} {}", file_name(p)));
                }
                io.line(&nocta_i18n::tf!("{files:16} Datei(en), {:>14} Bytes", "{files:16} File(s) {:>14} bytes", grouped(size)));
                io.line(&nocta_i18n::tf!("{dirs:16} Verzeichnis(se)", "{dirs:16} Dir(s)"));
            }
        }
        if any {
            Ok(Some(0))
        } else {
            Err(nocta_i18n::pick("Datei nicht gefunden.", "File not found").into())
        }
    }
    /// Reihenfolge von `dir /o`: n Name, s Größe, d Datum, e Endung, g Ordner zuerst, - umgekehrt
    fn sort(&self, v: &mut [String], order: Option<&str>) {
        let Some(o) = order else { return };
        let o = if o.is_empty() { "gn" } else { o };
        let meta = |p: &String| self.unix(p).and_then(|u| std::fs::metadata(u).ok());
        let mut keys: Vec<(char, bool)> = vec![];
        let mut neg = false;
        for c in o.chars() {
            if c == '-' {
                neg = true;
            } else {
                keys.push((c, std::mem::take(&mut neg)));
            }
        }
        // Stabil sortieren: wichtigster Schlüssel zuletzt
        for (k, neg) in keys.into_iter().rev() {
            match k {
                's' => v.sort_by_key(|p| meta(p).map_or(0, |m| m.len())),
                'd' => v.sort_by_key(|p| meta(p).and_then(|m| m.modified().ok())),
                'e' => v.sort_by_key(|p| file_name(p).rsplit_once('.').map(|e| e.1.to_lowercase())),
                'g' => v.sort_by_key(|p| !meta(p).is_some_and(|m| m.is_dir())),
                _ => v.sort_by_key(|p| file_name(p).to_lowercase()),
            }
            if neg {
                v.reverse();
            }
        }
    }

    /// `start ["Titel"] [/d Ordner] [/wait] [/b] Programm …`: Programme ohne zu warten, Adressen
    /// und Dokumente mit der Standard-App
    fn start(&mut self, args: &str, io: &Io) -> Result<Option<i32>, String> {
        let mut r = args.trim_start();
        let (mut waiting, mut dir) = (false, None);
        if r.starts_with('"') {
            let e = r[1..].find('"').map_or(r.len(), |i| i + 2);
            // Ein Name in Anführungszeichen ganz vorn ist immer der Fenstertitel
            r = r[e..].trim_start();
        }
        while r.starts_with('/') {
            let (o, rest) = super::split_command(r);
            r = rest.trim_start();
            let l = o.to_ascii_lowercase();
            if l == "/wait" || l == "/w" {
                waiting = true;
            } else if l.starts_with("/d") {
                let (d, rest) = if l.len() > 2 { (&o[2..], r) } else { super::split_command(r) };
                dir = Some(unquote(d));
                r = rest.trim_start();
            } else if matches!(l.as_str(), "/affinity" | "/node") {
                r = super::split_command(r).1.trim_start();
            }
        }
        if r.is_empty() {
            r = "cmd.exe";
        }
        let mut sh = self.clone();
        if let Some(d) = dir {
            sh.cwd = self.full(&d);
        }
        let (name, rest) = super::split_command(r);
        let plain = unquote(name);
        let is_url = plain.contains("://") || plain.starts_with("mailto:") || plain.starts_with("ms-");
        let found = if is_url { None } else { sh.find_program(name) };
        let mut child = match found {
            Some(p) if p.win.to_ascii_lowercase().ends_with(".exe") || p.win.to_ascii_lowercase().ends_with(".com") => {
                sh.spawn(&p, &format!("{name}{rest}"), io)?
            }
            None if !is_url && !sh.unix(&plain).is_some_and(|u| u.exists()) => {
                // Eingebaute Befehle (start dir) und Stapeldateien laufen in einem neuen cmd
                if sh.internal(r, name).is_none() {
                    return Err(nocta_i18n::tf!("{plain} wurde nicht gefunden.", "{plain} was not found."));
                }
                let p = sh.find_program("cmd.exe").ok_or(nocta_i18n::pick("cmd.exe fehlt.", "cmd.exe is missing."))?;
                sh.spawn(&p, &format!("cmd.exe /k {r}"), io)?
            }
            Some(_) => {
                let p = sh.find_program("cmd.exe").ok_or(nocta_i18n::pick("cmd.exe fehlt.", "cmd.exe is missing."))?;
                sh.spawn(&p, &format!("cmd.exe /c {r}"), io)?
            }
            None => {
                let target = if is_url { plain.clone().into() } else { sh.unix(&plain).unwrap_or_default().into_os_string() };
                let child = crate::win::host_command("xdg-open").arg(target).spawn().map_err(|e| explain(&plain, &e))?;
                super::Running { child, exit: None }
            }
        };
        if waiting {
            return Ok(Some(super::wait(&mut child)));
        }
        // Der Thread holt den Exitcode ab, damit kein Zombie-Prozess bleibt
        std::thread::spawn(move || super::wait(&mut child));
        Ok(None)
    }
}

/// Zeile einer Marke; gesucht wird ab `from`, dann von vorn
fn find_label(lines: &[String], from: usize, name: &str) -> Option<usize> {
    let hit = |l: &String| {
        let t = l.trim_start_matches([' ', '\t', ',', ';', '=']).strip_prefix(':')?;
        let w = t.trim_start().split([' ', '\t', ':', ',', ';', '=', '&', '|', '<', '>', '+']).next()?;
        w.eq_ignore_ascii_case(name).then_some(())
    };
    let n = lines.len();
    (0..n).map(|i| (from + i) % n).find(|i| hit(&lines[*i]).is_some()).map(|i| i + 1)
}

fn move_path(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        // Anderes Dateisystem: kopieren und löschen (Ordner nur über rename, wie unter Windows)
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) && from.is_file() => {
            std::fs::copy(from, to)?;
            std::fs::remove_file(from)
        }
        r => r,
    }
}

/// 1234567 → 1.234.567
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let sep = if german() { '.' } else { ',' };
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

/// Eine Taste ohne Eingabetaste lesen (im Terminal), sonst ein Zeichen
pub fn read_key(io: &Io) -> Option<u8> {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    let f = io.0[0].as_ref()?;
    let fd = f.as_raw_fd();
    // SAFETY: termios-Aufrufe auf dem eigenen Deskriptor mit lokaler Struktur
    let old = unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        (libc::tcgetattr(fd, &mut t) == 0).then(|| {
            let old = t;
            t.c_lflag &= !(libc::ICANON | libc::ECHO);
            libc::tcsetattr(fd, libc::TCSANOW, &t);
            old
        })
    };
    let mut b = [0u8];
    let r = (&**f).read(&mut b);
    if let Some(t) = old {
        // SAFETY: vorher gelesener Zustand
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &t) };
    }
    matches!(r, Ok(1)).then_some(b[0])
}
pub fn ask(io: &Io, q: &str) -> bool {
    io.print(q);
    io.read_line().is_some_and(|l| matches!(l.trim().chars().next(), Some('j' | 'J' | 'y' | 'Y')))
}

// ---- SET /A ------------------------------------------------------------------------------------

/// Rechner mit 32-Bit-Zahlen; Rangfolge wie in C, Zuweisungen von rechts
struct Arith<'a> {
    sh: &'a mut Shell,
    c: Vec<char>,
    i: usize,
}
impl Arith<'_> {
    fn run(sh: &mut Shell, s: &str) -> Result<i32, String> {
        let c = s.chars().filter(|c| !c.is_whitespace() && *c != '"').collect();
        let mut a = Arith { sh, c, i: 0 };
        let mut v = a.assign()?;
        while a.eat(",") {
            v = a.assign()?;
        }
        if a.i < a.c.len() {
            return Err(nocta_i18n::pick("Fehlender Operator.", "Missing operator.").into());
        }
        Ok(v)
    }
    fn at(&self, s: &str) -> bool {
        s.chars().enumerate().all(|(k, ch)| self.c.get(self.i + k) == Some(&ch))
    }
    fn eat(&mut self, s: &str) -> bool {
        let hit = self.at(s);
        if hit {
            self.i += s.len();
        }
        hit
    }
    fn name(&self) -> String {
        let r = &self.c[self.i..];
        if r.first().is_none_or(|c| c.is_ascii_digit()) {
            return String::new();
        }
        r.iter().take_while(|c| !"()!~-*/%+<>&^|=,".contains(**c)).collect()
    }
    fn assign(&mut self) -> Result<i32, String> {
        let n = self.name();
        if !n.is_empty() {
            let start = self.i;
            self.i += n.chars().count();
            for op in ["=", "*=", "/=", "%=", "+=", "-=", "&=", "^=", "|=", "<<=", ">>="] {
                if self.eat(op) {
                    let r = self.assign()?;
                    let old = self.value(&n);
                    let v = if op == "=" { r } else { apply(&op[..op.len() - 1], old, r)? };
                    self.sh.set_var(&n, Some(&v.to_string()));
                    return Ok(v);
                }
            }
            self.i = start;
        }
        self.binary(0)
    }
    fn value(&self, n: &str) -> i32 {
        self.sh.lookup(n).and_then(|v| number(&v)).unwrap_or(0)
    }
    fn binary(&mut self, level: usize) -> Result<i32, String> {
        const LEVELS: [&[&str]; 6] = [&["|"], &["^"], &["&"], &["<<", ">>"], &["+", "-"], &["*", "/", "%"]];
        let Some(ops) = LEVELS.get(level) else { return self.unary() };
        let mut l = self.binary(level + 1)?;
        while let Some(op) = ops.iter().find(|o| self.at(o)) {
            self.i += op.len();
            let r = self.binary(level + 1)?;
            l = apply(op, l, r)?;
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<i32, String> {
        if self.eat("-") {
            return Ok(self.unary()?.wrapping_neg());
        }
        if self.eat("+") {
            return self.unary();
        }
        if self.eat("~") {
            return Ok(!self.unary()?);
        }
        if self.eat("!") {
            return Ok(i32::from(self.unary()? == 0));
        }
        if self.eat("(") {
            let v = self.assign()?;
            return if self.eat(")") {
                Ok(v)
            } else {
                Err(nocta_i18n::pick("Es fehlt eine schließende Klammer.", "A closing parenthesis is missing.").into())
            };
        }
        let n = self.name();
        if !n.is_empty() {
            self.i += n.chars().count();
            return Ok(self.value(&n));
        }
        let d: String = self.c[self.i..].iter().take_while(|c| c.is_ascii_alphanumeric()).collect();
        self.i += d.len();
        if d.is_empty() {
            return Err(nocta_i18n::pick("Fehlender Operand.", "Missing operand.").into());
        }
        number(&d).ok_or_else(|| nocta_i18n::tf!("Ungültige Zahl: {d}", "Invalid number: {d}"))
    }
}
fn apply(op: &str, a: i32, b: i32) -> Result<i32, String> {
    Ok(match op {
        "*" => a.wrapping_mul(b),
        "/" | "%" if b == 0 => return Err(nocta_i18n::pick("Division durch Null.", "Divide by zero error.").into()),
        "/" => a.wrapping_div(b),
        "%" => a.wrapping_rem(b),
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "<<" => a.wrapping_shl(b as u32),
        ">>" => a.wrapping_shr(b as u32),
        "&" => a & b,
        "^" => a ^ b,
        _ => a | b,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic() {
        let mut s = Shell::for_test("Z:\\tmp");
        let mut r = |e: &str| Arith::run(&mut s, e);
        assert_eq!(r("1+2*3-(4-1)"), Ok(4));
        assert_eq!(r("x = 5, y = x << 2, y %= 7"), Ok(6));
        assert_eq!(r("-x * -2 + !0 + ~0"), Ok(10));
        assert_eq!(r("0x10 + 010"), Ok(24));
        assert!(r("1/0").is_err());
        assert!(r("08").is_err());
        assert!(r("(1").is_err());
        assert_eq!(s.lookup("Y").as_deref(), Some("6"));
    }

    #[test]
    fn names() {
        assert_eq!(rename_by("*.bak", "brief.alt.txt"), "brief.alt.bak");
        assert_eq!(rename_by("neu*", "abcdef"), "neudef");
        assert_eq!(options(" /s/q \"a b\" c/f"), (vec!["s".into(), "q".into(), "f".into()], vec!["a b".into(), "c".into()]));
        let l: Vec<String> = ["echo a", ":eins", " :Zwei  text", "x"].map(String::from).into();
        assert_eq!((find_label(&l, 2, "EINS"), find_label(&l, 0, "zwei"), find_label(&l, 0, "drei")), (Some(2), Some(3), None));
        assert_eq!(number("0xFFFFFFFF"), Some(-1));
    }
}
