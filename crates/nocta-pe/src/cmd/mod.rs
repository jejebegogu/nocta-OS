//! Eingebaute Eingabeaufforderung: `cmd.exe` mit Stapeldateien (.bat, .cmd).
//!
//! Eigene Umsetzung nach der Microsoft-Dokumentation „Windows Commands“ (cmd, set, for, if, call,
//! goto, setlocal, start …) und der Beschreibung der Umleitungen („Using command redirection
//! operators“). Kein fremder Code. Läuft als eigener Prozess in `nocta-run`; Windows-Programme
//! erreichen ihn über `C:\Windows\System32\cmd.exe` (siehe [`crate::builtin`]).
//!
//! Aufbau: [`parse`] macht aus einer Zeile einen Baum, [`expand`] ersetzt Variablen, [`builtins`]
//! enthält die eingebauten Befehle, dieses Modul führt aus. Das Arbeitsverzeichnis gehört zur
//! [`Shell`] und nicht zum Prozess, damit die Seiten einer Pipe in eigenen Threads laufen können.

mod builtins;
mod expand;
mod parse;
mod schtasks;
pub mod tools;

use crate::win::{paths, process};
use parse::{Cond, ForKind, Node, Redir, RedirKind};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

/// Handles 0 bis 9 einer Anweisung; Umleitungen ersetzen einzelne Einträge
#[derive(Clone)]
pub struct Io(Vec<Option<Arc<File>>>);

impl Io {
    /// Die eigenen Standard-Handles (Duplikate, damit sie beim Aufräumen offen bleiben)
    pub fn std() -> Io {
        let dup = |fd: i32| {
            // SAFETY: fcntl auf einem Standard-Deskriptor; das Ergebnis gehört uns allein
            unsafe {
                let d = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10);
                (d >= 0).then(|| Arc::new(File::from(OwnedFd::from_raw_fd(d))))
            }
        };
        let mut v: Vec<_> = (0..3).map(dup).collect();
        v.resize(10, None);
        Io(v)
    }
    fn write(&self, n: usize, b: &[u8]) {
        if let Some(f) = &self.0[n] {
            let _ = (&**f).write_all(b); // geschlossene Pipe: Ausgabe verfällt wie unter Windows
        }
    }
    pub fn print(&self, s: &str) {
        self.write(1, s.as_bytes());
    }
    pub fn line(&self, s: &str) {
        self.write(1, format!("{s}\r\n").as_bytes());
    }
    pub fn error(&self, s: &str) {
        self.write(2, format!("{s}\r\n").as_bytes());
    }
    fn stdio(&self, n: usize) -> Stdio {
        self.0[n].as_ref().and_then(|f| f.try_clone().ok()).map_or_else(Stdio::null, Stdio::from)
    }
    fn is_tty(&self, n: usize) -> bool {
        // SAFETY: isatty hat keine Vorbedingungen
        self.0[n].as_ref().is_some_and(|f| unsafe { libc::isatty(f.as_raw_fd()) } == 1)
    }
    /// Eine Zeile byteweise lesen, damit für folgende Programme nichts verloren geht
    fn read_line(&self) -> Option<String> {
        let f = self.0[0].as_ref()?;
        let mut v = Vec::new();
        let mut b = [0u8];
        loop {
            match (&**f).read(&mut b) {
                Ok(1) if b[0] == b'\n' => break,
                Ok(1) => v.push(b[0]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                _ if v.is_empty() => return None,
                _ => break,
            }
        }
        if v.last() == Some(&b'\r') {
            v.pop();
        }
        Some(decode(&v))
    }
}

/// Warum eine Anweisung vorzeitig endet
#[derive(Debug, PartialEq)]
pub enum Stop {
    /// `goto` hat die Stelle in der Stapeldatei schon gesetzt
    Goto,
    /// `exit /b`, `goto :eof`: zurück zum Aufrufer
    Return,
    /// `exit`: cmd beenden
    Exit,
}
type Run = Result<i32, Stop>;

#[derive(Clone)]
struct Saved {
    env: Vec<(String, String)>,
    cwd: String,
    delayed: bool,
}

/// Eine laufende Stapeldatei oder ein Unterprogramm darin (`call :marke`)
#[derive(Clone)]
pub struct Frame {
    lines: Arc<Vec<String>>,
    pos: usize,
    args: Vec<String>,
    rest: String,
    path: String,
    ended: bool,
    saved: Vec<Saved>,
}
impl Frame {
    fn new(lines: Vec<String>, path: &str, name: &str, rest: &str) -> Frame {
        Frame {
            lines: Arc::new(lines),
            pos: 0,
            args: args_of(name, rest),
            rest: rest.trim().into(),
            path: path.into(),
            ended: false,
            saved: vec![],
        }
    }
    fn arg(&self, n: usize) -> &str {
        self.args.get(n).map_or("", String::as_str)
    }
}
/// %0 bis %9 und weitere: durch Trennzeichen getrennt, Anführungszeichen bleiben erhalten
fn args_of(name: &str, rest: &str) -> Vec<String> {
    std::iter::once(name.to_string()).chain(split_words(rest)).collect()
}

#[derive(Clone)]
pub struct Shell {
    env: Vec<(String, String)>,
    cwd: String,
    /// Zuletzt benutzter Ordner je Laufwerk
    drives: HashMap<char, String>,
    dirs: Vec<String>,
    echo: bool,
    delayed: bool,
    errorlevel: i32,
    fors: Vec<(char, String)>,
    frames: Vec<Frame>,
    interactive: bool,
    cmdline: String,
    /// Schleifen- und Aufruftiefe, gegen endlose Selbstaufrufe
    depth: u32,
}

/// Stapeldateien sind UTF-8 oder, wenn das nicht passt, Windows-1252
fn decode(b: &[u8]) -> String {
    match std::str::from_utf8(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)) {
        Ok(s) => s.to_string(),
        Err(_) => {
            b.iter().map(|c| char::from_u32(crate::win::kernel32::cp1252_char(*c).into()).unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
        }
    }
}

/// In Wörter zerlegen (Trennzeichen: Leerraum , ; =), Anführungszeichen bleiben erhalten
pub fn split_words(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in s.chars() {
        if c == '"' {
            quoted = !quoted;
        }
        if !quoted && parse::is_delim(c) {
            if !cur.is_empty() {
                v.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        v.push(cur);
    }
    v
}
fn unquote(s: &str) -> String {
    s.replace('"', "")
}
/// PATH kann vom Linux-Aufrufer stammen („/usr/bin:/bin“); solche Einträge meint Windows nicht
fn is_windows_dir(d: &str) -> bool {
    !d.trim().is_empty() && !d.trim_start_matches('"').starts_with('/')
}

/// Regel für `cmd /c "…"`: Anführungszeichen bleiben nur, wenn es genau zwei sind, keine
/// Sonderzeichen, aber Leerraum dazwischen steht und der Inhalt ein vorhandenes Programm nennt.
/// Sonst fallen das erste und das letzte weg.
fn strip_c_quotes(sh: &Shell, s: &str, always: bool) -> String {
    let t = s.trim_start();
    if !t.starts_with('"') {
        return s.to_string();
    }
    let last = t.rfind('"').unwrap_or(0);
    if !always && t.matches('"').count() == 2 {
        let inner = &t[1..last];
        if !inner.contains(['&', '<', '>', '(', ')', '@', '^', '|']) && inner.contains([' ', '\t']) && sh.find_program(inner).is_some() {
            return s.to_string();
        }
    }
    if last == 0 {
        return t[1..].to_string();
    }
    format!("{}{}", &t[1..last], &t[last + 1..])
}

/// Einstieg: `cmdline` ist die vollständige Windows-Befehlszeile samt Programmname
pub fn main(cmdline: &str) -> i32 {
    let mut sh = Shell::new(cmdline);
    let io = Io::std();
    let mut rest = {
        // Programmname überspringen (Anführungszeichen schalten um)
        let mut quoted = false;
        let n = cmdline.char_indices().find(|(_, c)| {
            if *c == '"' {
                quoted = !quoted;
            }
            !quoted && matches!(c, ' ' | '\t' | '/')
        });
        n.map_or("", |(i, _)| &cmdline[i..])
    };
    let (mut always, mut quiet) = (false, false);
    loop {
        rest = rest.trim_start();
        let Some(o) = rest.strip_prefix('/').and_then(|r| r.chars().next()) else { break };
        let end = rest[1..].find([' ', '\t', '/']).map_or(rest.len(), |n| n + 1);
        let sw = rest[1..end].to_ascii_lowercase();
        match o.to_ascii_lowercase() {
            k @ ('c' | 'k' | 'r') => {
                let text = strip_c_quotes(&sh, &rest[2..], always);
                sh.echo = !quiet;
                sh.interactive = false;
                let code = match sh.run_text(&text, &io) {
                    Err(Stop::Exit) => return sh.errorlevel,
                    _ => sh.errorlevel,
                };
                if k != 'k' {
                    return code;
                }
                return sh.prompt_loop(&io);
            }
            's' => always = true,
            'q' => quiet = true,
            'v' => sh.delayed = sw != "v:off",
            // /d (kein Autostart), /a und /u (Zeichensatz), /e (Erweiterungen), /t (Farben): hier
            // ohne Wirkung, die Erweiterungen sind immer an
            'd' | 'a' | 'u' | 'e' | 't' | 'f' => {}
            '?' => {
                io.line("CMD [/A | /U] [/Q] [/D] [/V:ON | /V:OFF] [[/S] [/C | /K] Zeichenfolge]");
                return 1;
            }
            _ => {}
        }
        rest = &rest[end..];
    }
    sh.echo = !quiet;
    io.line(nocta_i18n::pick(
        "Nocta Eingabeaufforderung (kompatibel zu Windows cmd)",
        "Nocta Command Prompt (compatible with Windows cmd)",
    ));
    sh.prompt_loop(&io)
}

struct Program {
    win: String,
    unix: PathBuf,
}

impl Shell {
    pub fn new(cmdline: &str) -> Shell {
        let env = crate::win::fs::env_block().into_iter().filter(|(k, _)| k != process::CMDLINE_ENV).collect();
        let cwd = paths::current_dir_windows();
        Shell {
            env,
            cwd,
            drives: HashMap::new(),
            dirs: vec![],
            echo: true,
            delayed: false,
            errorlevel: 0,
            fors: vec![],
            frames: vec![],
            interactive: true,
            cmdline: cmdline.into(),
            depth: 0,
        }
    }
    #[cfg(test)]
    fn for_test(cwd: &str) -> Shell {
        let mut s = Shell::new("cmd");
        s.cwd = cwd.into();
        s
    }

    pub fn set_var(&mut self, name: &str, value: Option<&str>) {
        let i = self.env.iter().position(|(k, _)| k.eq_ignore_ascii_case(name));
        match (i, value) {
            (Some(i), Some(v)) => self.env[i].1 = v.into(),
            (Some(i), None) => {
                self.env.remove(i);
            }
            (None, Some(v)) => self.env.push((name.into(), v.into())),
            (None, None) => {}
        }
    }

    /// Vollständiger Windows-Pfad, bezogen auf den Ordner dieser Shell
    pub fn full(&self, p: &str) -> String {
        let p = unquote(p).replace('/', "\\");
        let p = p.strip_prefix("\\\\?\\").unwrap_or(&p).to_string();
        let b = p.as_bytes();
        let joined = if b.len() >= 2 && b[1] == b':' {
            if b.get(2) == Some(&b'\\') {
                p
            } else {
                // „X:datei“ meint den zuletzt benutzten Ordner auf X:
                format!("{}\\{}", self.drive_dir(b[0] as char), &p[2..])
            }
        } else if p.starts_with('\\') {
            format!("{}{p}", &self.cwd[..2])
        } else {
            format!("{}\\{p}", self.cwd)
        };
        let mut parts: Vec<&str> = Vec::new();
        for c in joined[2..].split('\\') {
            match c {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                c => parts.push(c),
            }
        }
        format!("{}\\{}", &joined[..2], parts.join("\\"))
    }
    fn drive_dir(&self, d: char) -> String {
        let d = d.to_ascii_uppercase();
        if self.cwd.starts_with(d) {
            return self.cwd.clone();
        }
        self.drives.get(&d).cloned().unwrap_or_else(|| format!("{d}:\\"))
    }
    /// Linux-Pfad zu einem Windows-Pfad (relativ zum Ordner dieser Shell)
    pub fn unix(&self, p: &str) -> Option<PathBuf> {
        paths::to_unix(&self.full(p)).ok()
    }
    fn chdir(&mut self, full: String) {
        if let Some(d) = self.cwd.chars().next() {
            self.drives.insert(d.to_ascii_uppercase(), self.cwd.clone());
        }
        self.cwd = full;
    }

    /// Programm suchen: mit Pfad direkt, sonst im aktuellen Ordner und in PATH; die Endungen aus
    /// PATHEXT werden angehängt
    fn find_program(&self, name: &str) -> Option<Program> {
        let name = unquote(name);
        if name.trim().is_empty() || name.contains(['*', '?']) {
            return None;
        }
        let file = name.rsplit(['\\', '/', ':']).next().unwrap_or("");
        let exts = self.lookup("PATHEXT").unwrap_or_default();
        let mut names = Vec::new();
        if file.contains('.') {
            names.push(name.clone());
        }
        names.extend(exts.split(';').filter(|e| !e.is_empty()).map(|e| format!("{name}{}", e.to_ascii_lowercase())));
        let dirs: Vec<String> = if file.len() != name.len() {
            vec![String::new()]
        } else {
            let path = self.lookup("PATH").unwrap_or_default();
            let fixed = ["C:\\Windows\\System32", "C:\\Windows"].map(String::from);
            std::iter::once(String::new())
                .chain(path.split(';').filter(|d| is_windows_dir(d)).map(|d| format!("{}\\", unquote(d).trim_end_matches('\\'))))
                .chain(fixed.map(|d| d + "\\"))
                .collect()
        };
        for d in &dirs {
            for n in &names {
                let win = self.full(&format!("{d}{n}"));
                if let Some(unix) = self.unix(&win).filter(|p| p.is_file()) {
                    return Some(Program { win, unix });
                }
            }
        }
        None
    }

    // ---- Eingabe und Stapeldateien ---------------------------------------------------------------

    fn prompt(&self) -> String {
        let p = self.lookup("PROMPT").unwrap_or_else(|| "$P$G".into());
        let mut out = String::new();
        let mut it = p.chars();
        while let Some(c) = it.next() {
            if c != '$' {
                out.push(c);
                continue;
            }
            match it.next().map(|c| c.to_ascii_lowercase()) {
                Some('p') => out.push_str(&self.cwd),
                Some('g') => out.push('>'),
                Some('l') => out.push('<'),
                Some('b') => out.push('|'),
                Some('q') => out.push('='),
                Some('a') => out.push('&'),
                Some('c') => out.push('('),
                Some('f') => out.push(')'),
                Some('s') => out.push(' '),
                Some('_') => out.push_str("\r\n"),
                Some('e') => out.push('\x1b'),
                Some('$') => out.push('$'),
                Some('d') => out.push_str(&builtins::date()),
                Some('t') => out.push_str(&builtins::time()),
                Some('v') => out.push_str(&builtins::version()),
                Some('+') => out.push_str(&"+".repeat(self.dirs.len())),
                _ => {}
            }
        }
        out
    }

    /// Befehle von der Standardeingabe, bis `exit` oder Dateiende
    fn prompt_loop(&mut self, io: &Io) -> i32 {
        self.interactive = true;
        loop {
            if self.echo {
                io.print(&format!("\r\n{}", self.prompt()));
            }
            let Some(line) = io.read_line() else { return self.errorlevel };
            if !io.is_tty(0) && self.echo {
                io.line(&line);
            }
            if self.run_text(&line, io) == Err(Stop::Exit) {
                return self.errorlevel;
            }
        }
    }

    /// Eine Zeile außerhalb einer Stapeldatei ausführen
    fn run_text(&mut self, text: &str, io: &Io) -> Run {
        let line = self.expand_percent(text);
        let input = self.interactive.then(|| io.clone());
        let me = &*self;
        let node = parse::parse(&line, &mut || {
            let io = input.as_ref()?;
            io.print("Mehr? ");
            io.read_line().map(|l| me.expand_percent(&l))
        });
        match node {
            Ok(Some(n)) => self.exec(&n, io),
            Ok(None) => Ok(self.errorlevel),
            Err(e) => {
                io.error(&e);
                self.errorlevel = 1;
                Ok(1)
            }
        }
    }

    fn next_line(&mut self) -> Option<String> {
        let f = self.frames.last_mut()?;
        let l = f.lines.get(f.pos)?.clone();
        f.pos += 1;
        Some(self.expand_percent(&l))
    }

    /// Stapeldatei ausführen, bis sie endet
    fn run_batch(&mut self, p: &Program, name: &str, rest: &str, io: &Io) -> Run {
        let data = match std::fs::read(&p.unix) {
            Ok(d) => d,
            Err(e) => {
                io.error(&format!("{}: {e}", p.win));
                self.errorlevel = 1;
                return Ok(1);
            }
        };
        let lines = decode(&data).split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
        self.run_frame(Frame::new(lines, &p.win, name, rest), io)
    }

    fn run_frame(&mut self, f: Frame, io: &Io) -> Run {
        if self.depth >= 200 {
            io.error(nocta_i18n::pick("Zu viele verschachtelte Aufrufe von Stapeldateien.", "Too many nested batch file calls."));
            self.errorlevel = 1;
            return Err(Stop::Exit);
        }
        self.depth += 1;
        self.frames.push(f);
        // FOR-Variablen des Aufrufers gelten im Unterprogramm nicht
        let fors = std::mem::take(&mut self.fors);
        let mut exit = false;
        while !self.frames.last().is_some_and(|f| f.ended) {
            let Some(line) = self.next_line() else { break };
            if line.trim_start().starts_with(':') {
                continue;
            }
            let node = parse::parse(&line, &mut || self.next_line());
            match node {
                Ok(None) => {}
                Ok(Some(n)) => {
                    self.echo_command(&n, io);
                    match self.exec(&n, io) {
                        Ok(_) | Err(Stop::Goto) => {}
                        Err(Stop::Return) => break,
                        Err(Stop::Exit) => {
                            exit = true;
                            break;
                        }
                    }
                }
                Err(e) => {
                    // Wie unter Windows endet die Stapeldatei bei einem Syntaxfehler
                    io.error(&e);
                    self.errorlevel = 255;
                    break;
                }
            }
        }
        self.fors = fors;
        self.depth -= 1;
        // Offene setlocal-Bereiche enden mit der Datei
        if let Some(s) = self.frames.pop().and_then(|f| f.saved.into_iter().next()) {
            self.restore(s);
        }
        if exit {
            Err(Stop::Exit)
        } else {
            Ok(self.errorlevel)
        }
    }
    fn restore(&mut self, s: Saved) {
        self.env = s.env;
        self.cwd = s.cwd;
        self.delayed = s.delayed;
    }

    fn echo_command(&self, n: &Node, io: &Io) {
        if self.echo && !matches!(n, Node::Quiet(_)) {
            let text = self.expand_for(&parse::show(n));
            if !text.trim().is_empty() {
                io.line(&format!("\r\n{}{text}", self.prompt()));
            }
        }
    }

    // ---- Ausführen -------------------------------------------------------------------------------

    fn exec(&mut self, n: &Node, io: &Io) -> Run {
        match n {
            Node::Quiet(n) => self.exec(n, io),
            Node::Simple { text, redirs } => match self.redirect(redirs, io) {
                Some(io) => self.simple(text, &io),
                None => Ok(1),
            },
            Node::Block { body, redirs } => match self.redirect(redirs, io) {
                Some(io) => self.seq(body, &io),
                None => Ok(1),
            },
            Node::Seq(v) => self.seq(v, io),
            Node::And(a, b) => match self.exec(a, io)? {
                0 => self.exec(b, io),
                c => Ok(c),
            },
            Node::Or(a, b) => match self.exec(a, io)? {
                0 => Ok(0),
                _ => self.exec(b, io),
            },
            Node::Pipe(a, b) => self.pipe(a, b, io),
            Node::If { icase, not, cond, then, other } => {
                if self.condition(cond, *icase) != *not {
                    self.exec(then, io)
                } else if let Some(o) = other {
                    self.exec(o, io)
                } else {
                    Ok(0)
                }
            }
            Node::For { kind, var, set, body } => {
                let depth = self.fors.len();
                let r = self.for_loop(kind, *var, set, body, io);
                self.fors.truncate(depth);
                r
            }
        }
    }
    fn seq(&mut self, v: &[Node], io: &Io) -> Run {
        let mut code = 0;
        for n in v {
            code = self.exec(n, io)?;
        }
        Ok(code)
    }

    /// Umleitungen anwenden; `None` nach einer Fehlermeldung
    fn redirect(&mut self, redirs: &[Redir], io: &Io) -> Option<Io> {
        let mut out = io.clone();
        for r in redirs {
            let fd = r.fd as usize;
            if let RedirKind::Dup(n) = r.kind {
                out.0[fd] = out.0[n as usize].clone();
                continue;
            }
            let t = self.expand_delayed(&self.expand_for(&r.target));
            match self.open(&t, &r.kind, io) {
                Ok(f) => out.0[fd] = Some(f),
                Err(e) => {
                    io.error(&e);
                    self.errorlevel = 1;
                    return None;
                }
            }
        }
        Some(out)
    }
    fn open(&self, name: &str, kind: &RedirKind, io: &Io) -> Result<Arc<File>, String> {
        let n = unquote(name);
        let mut o = File::options();
        match kind {
            RedirKind::In => o.read(true),
            RedirKind::Append => o.append(true).create(true),
            _ => o.write(true).create(true).truncate(true),
        };
        let path = match n.trim_end_matches(':').to_ascii_lowercase().as_str() {
            "nul" | "\\\\.\\nul" => PathBuf::from("/dev/null"),
            "con" => {
                let k = usize::from(*kind != RedirKind::In);
                return io.0[k].clone().ok_or_else(|| nocta_i18n::pick("Keine Konsole vorhanden.", "No console available.").into());
            }
            _ => self.unix(&n).ok_or(nocta_i18n::pick("Das Laufwerk gibt es nicht.", "The drive does not exist."))?,
        };
        o.open(&path).map(Arc::new).map_err(|e| builtins::explain(&n, &e))
    }

    /// Beide Seiten laufen gleichzeitig in eigenen Kopien der Shell; es zählt der Code der rechten
    fn pipe(&mut self, a: &Node, b: &Node, io: &Io) -> Run {
        let Some((r, w)) = pipe_files() else {
            io.error(nocta_i18n::pick("Es ließ sich keine Pipe anlegen.", "Could not create a pipe."));
            self.errorlevel = 1;
            return Ok(1);
        };
        let (mut left_io, mut right_io) = (io.clone(), io.clone());
        left_io.0[1] = Some(Arc::new(w));
        right_io.0[0] = Some(Arc::new(r));
        let (mut left, mut right) = (self.clone(), self.clone());
        let a = a.clone();
        let t = std::thread::spawn(move || {
            let _ = left.exec(&a, &left_io);
        });
        let code = right.exec(b, &right_io).unwrap_or(right.errorlevel);
        drop(right_io); // schließt das Leseende, damit die linke Seite nicht hängen bleibt
        let _ = t.join();
        self.errorlevel = code;
        Ok(code)
    }

    /// Befehl in einer Unter-Shell ausführen und seine Ausgabe sammeln (FOR /F)
    fn capture(&mut self, cmd: &str, io: &Io) -> Vec<u8> {
        let Some((mut r, w)) = pipe_files() else { return vec![] };
        let mut sub = self.clone();
        sub.frames.clear();
        sub.fors.clear();
        sub.echo = false;
        sub.interactive = false;
        let cmd = strip_c_quotes(self, cmd, false);
        let mut io = io.clone();
        io.0[1] = Some(Arc::new(w));
        let t = std::thread::spawn(move || {
            let _ = sub.run_text(&cmd, &io);
        });
        let mut out = Vec::new();
        let _ = r.read_to_end(&mut out);
        let _ = t.join();
        out
    }

    fn condition(&self, c: &Cond, icase: bool) -> bool {
        let x = |s: &str| self.expand_delayed(&self.expand_for(s));
        match c {
            Cond::ErrorLevel(n) => self.errorlevel >= unquote(&x(n)).parse().unwrap_or(0),
            Cond::Defined(n) => self.lookup(&unquote(&x(n))).is_some(),
            Cond::ExtVersion(n) => 2 >= x(n).parse().unwrap_or(0),
            Cond::Exist(p) => self.exists(&unquote(&x(p))),
            Cond::Compare(a, op, b) => {
                let (a, b) = (x(a), x(b));
                if op == "==" {
                    return if icase { a.to_lowercase() == b.to_lowercase() } else { a == b };
                }
                let ord = match (builtins::number(&a), builtins::number(&b)) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    _ if icase => a.to_lowercase().cmp(&b.to_lowercase()),
                    _ => a.cmp(&b),
                };
                match op.as_str() {
                    "EQU" => ord.is_eq(),
                    "NEQ" => ord.is_ne(),
                    "LSS" => ord.is_lt(),
                    "LEQ" => ord.is_le(),
                    "GTR" => ord.is_gt(),
                    _ => ord.is_ge(),
                }
            }
        }
    }
    fn exists(&self, p: &str) -> bool {
        if p.contains(['*', '?']) {
            return !self.glob(p, true, true).is_empty();
        }
        // „ordner\nul“ gibt es genau dann, wenn es den Ordner gibt
        let l = p.to_ascii_lowercase();
        if l == "nul" {
            return true;
        }
        if let Some(d) = l.strip_suffix("\\nul") {
            return self.unix(&p[..d.len()]).is_some_and(|u| u.is_dir());
        }
        let Some(u) = self.unix(p) else { return false };
        if p.ends_with('\\') && !p.is_empty() {
            return u.is_dir();
        }
        !p.is_empty() && u.exists()
    }

    /// Dateien und/oder Ordner zu einem Muster; Namen mit dem Ordnerteil des Musters davor
    fn glob(&self, pattern: &str, files: bool, dirs: bool) -> Vec<String> {
        let pattern = unquote(pattern).replace('/', "\\");
        let cut = pattern.rfind(['\\', ':']).map_or(0, |i| i + 1);
        let (dir, mask) = pattern.split_at(cut);
        let Some(u) = self.unix(if dir.is_empty() { "." } else { dir }) else { return vec![] };
        let mut v: Vec<String> = std::fs::read_dir(u)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let d = e.path().is_dir();
                (d && dirs || !d && files) && paths::wildcard_match(mask, &e.file_name().to_string_lossy())
            })
            .map(|e| format!("{dir}{}", e.file_name().to_string_lossy()))
            .collect();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }

    // ---- FOR -------------------------------------------------------------------------------------

    fn for_body(&mut self, body: &Node, io: &Io) -> Run {
        if !self.frames.is_empty() {
            self.echo_command(body, io);
        }
        self.exec(body, io)
    }
    fn for_loop(&mut self, kind: &ForKind, var: char, set: &str, body: &Node, io: &Io) -> Run {
        let set = self.expand_delayed(&self.expand_for(set));
        let at = self.fors.len();
        let mut code = 0;
        if kind.counter {
            let n: Vec<i64> = split_words(&set).iter().map(|w| i64::from(builtins::number(w).unwrap_or(0))).collect();
            let [start, step, end] = [0, 1, 2].map(|i| n.get(i).copied().unwrap_or(0));
            let mut i = start;
            while if step >= 0 { i <= end } else { i >= end } {
                self.fors.truncate(at);
                self.fors.push((var, i.to_string()));
                code = self.for_body(body, io)?;
                i += step;
            }
            return Ok(code);
        }
        if let Some(opts) = &kind.lines {
            let opts =
                LineOptions::parse(&unquote(&self.expand_delayed(&self.expand_for(opts)))).inspect_err(|e| io.error(e)).unwrap_or_default();
            for text in self.line_sources(&set, opts.backquotes, io) {
                for line in text.split('\n').skip(opts.skip) {
                    let Some(values) = opts.split(line.trim_end_matches('\r')) else { continue };
                    self.fors.truncate(at);
                    for (k, v) in values.into_iter().enumerate() {
                        self.fors.push((char::from_u32(var as u32 + k as u32).unwrap_or('?'), v));
                    }
                    code = self.for_body(body, io)?;
                }
            }
            return Ok(code);
        }
        let mut roots = vec![String::new()];
        if let Some(r) = &kind.recurse {
            let r = unquote(&self.expand_delayed(&self.expand_for(r)));
            roots = self.tree(&self.full(if r.is_empty() { "." } else { &r }));
        }
        for root in roots {
            let prefix = if root.is_empty() { root } else { format!("{}\\", root.trim_end_matches('\\')) };
            for item in split_words(&set) {
                let items = if item.contains(['*', '?']) {
                    self.glob(&format!("{prefix}{}", unquote(&item)), !kind.dirs, kind.dirs)
                } else if prefix.is_empty() {
                    vec![item]
                } else {
                    vec![format!("{prefix}{}", unquote(&item))]
                };
                for i in items {
                    self.fors.truncate(at);
                    self.fors.push((var, i));
                    code = self.for_body(body, io)?;
                }
            }
        }
        Ok(code)
    }
    /// Der Ordner und alle Unterordner (Verknüpfungen werden nicht verfolgt)
    fn tree(&self, root: &str) -> Vec<String> {
        let mut out = vec![];
        let mut todo = vec![root.to_string()];
        while let Some(d) = todo.pop() {
            let sub = self.glob(&format!("{}\\*", d.trim_end_matches('\\')), false, true);
            todo.extend(sub.into_iter().rev().filter(|s| self.unix(s).is_some_and(|u| !u.is_symlink())));
            out.push(d);
        }
        out
    }
    /// Text für FOR /F: Zeichenfolge, Ausgabe eines Befehls oder Inhalt von Dateien
    fn line_sources(&mut self, set: &str, backquotes: bool, io: &Io) -> Vec<String> {
        let s = set.trim();
        let inner = |q: char| (s.len() >= 2 && s.starts_with(q) && s.ends_with(q)).then(|| s[1..s.len() - 1].to_string());
        let (cmd, text) = if backquotes { (inner('`'), inner('\'')) } else { (inner('\''), inner('"')) };
        if let Some(c) = cmd {
            return vec![decode(&self.capture(&c, io))];
        }
        if let Some(t) = text {
            return vec![t];
        }
        let mut out = vec![];
        for f in split_words(s) {
            match self.unix(&f).map(std::fs::read) {
                Some(Ok(b)) => out.push(decode(&b)),
                _ => io.error(&nocta_i18n::tf!("Die Datei {} wurde nicht gefunden.", "The file {} was not found.", unquote(&f))),
            }
        }
        out
    }

    // ---- Einfache Befehle ------------------------------------------------------------------------

    fn simple(&mut self, text: &str, io: &Io) -> Run {
        let text = self.expand_delayed(&self.expand_for(text));
        self.command(&text, io, false)
    }

    /// Befehl mit fertig ersetztem Text; `call` heißt: Stapeldateien kehren zurück
    fn command(&mut self, text: &str, io: &Io, call: bool) -> Run {
        let text = text.trim_start_matches(parse::is_delim);
        if text.is_empty() {
            return Ok(0);
        }
        let (name, rest) = split_command(text);
        if name.len() == 2 && name.ends_with(':') && rest.trim().is_empty() {
            let d = name.chars().next().unwrap_or('C');
            let dir = self.drive_dir(d);
            if d.is_ascii_alphabetic() && self.unix(&dir).is_some_and(|u| u.is_dir()) {
                self.chdir(dir);
                return Ok(0);
            }
            io.error(nocta_i18n::pick("Das angegebene Laufwerk gibt es nicht.", "The system cannot find the drive specified."));
            self.errorlevel = 1;
            return Ok(1);
        }
        if let Some((cmd, args)) = self.internal(text, name) {
            return self.builtin(&cmd, args, io);
        }
        let mut found = self.find_program(name).map(|p| (p, name, rest));
        if found.is_none() && !name.contains('"') {
            // „prog/schalter“ ohne Leerzeichen
            if let Some(i) = name.find('/').filter(|i| *i > 0) {
                found = self.find_program(&name[..i]).map(|p| (p, &text[..i], &text[i..]));
            }
        }
        let Some((p, name, rest)) = found else {
            io.error(&nocta_i18n::tf!("Der Befehl „{}“ wurde nicht gefunden.", "The command “{}” was not found.", unquote(name)));
            // Auf oberster Ebene meldet cmd /c 1, in Stapeldateien gilt 9009
            self.errorlevel = if self.frames.is_empty() { 1 } else { 9009 };
            return Ok(self.errorlevel);
        };
        let ext = p.win.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if ext == "bat" || ext == "cmd" {
            let r = self.run_batch(&p, name, rest, io);
            if !call {
                // Ohne call kehrt Windows nicht in die aufrufende Stapeldatei zurück
                if let Some(f) = self.frames.last_mut() {
                    f.ended = true;
                }
            }
            return r;
        }
        self.errorlevel = match self.spawn(&p, &format!("{name}{rest}"), io) {
            Ok(mut c) => wait(&mut c),
            Err(e) => {
                io.error(&e);
                1
            }
        };
        Ok(self.errorlevel)
    }

    /// Eingebauter Befehl? Der Name darf ohne Leerzeichen an `/ \ . : ( [ +` grenzen (`cd..`,
    /// `echo.`, `dir/b`), außer es gibt ein Programm mit dem ganzen Namen.
    fn internal<'t>(&self, text: &'t str, name: &str) -> Option<(String, &'t str)> {
        let n = text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len());
        let word = text[..n].to_ascii_lowercase();
        if !builtins::NAMES.contains(&word.as_str()) {
            return None;
        }
        let next = text[n..].chars().next();
        let ok = match next {
            None => true,
            Some(c) if parse::is_delim(c) => true,
            Some('/' | '(' | '[' | '+' | ':' | '"') => true,
            Some('\\' | '.') => self.find_program(name).is_none(),
            _ => false,
        };
        ok.then(|| (word, &text[n..]))
    }

    /// Windows-Programm mit Umgebung, Ordner und Handles dieser Shell starten
    fn spawn(&self, p: &Program, cmdline: &str, io: &Io) -> Result<Running, String> {
        if !process::is_pe(&p.unix) {
            return Err(nocta_i18n::tf!("{} ist kein Windows-Programm.", "{} is not a Windows program.", p.win));
        }
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut c = Command::new(me);
        c.arg(&p.unix).args(process::split_command_line(cmdline).into_iter().skip(1));
        c.env_clear().envs(self.env.iter().filter(|(k, _)| !k.is_empty() && !k.contains(['=', '\0'])).map(|(k, v)| (k, v)));
        c.env(process::CMDLINE_ENV, cmdline);
        c.current_dir(
            self.unix(".")
                .filter(|d| d.is_dir())
                .ok_or(nocta_i18n::pick("Der aktuelle Ordner ist nicht mehr da.", "The current folder no longer exists."))?,
        );
        c.stdin(io.stdio(0)).stdout(io.stdio(1)).stderr(io.stdio(2));
        let exit = process::exit_channel(&mut c);
        c.spawn().map(|child| Running { child, exit }).map_err(|e| format!("{}: {e}", p.win))
    }
}

/// Gestartetes Programm samt Ablage für seinen vollen Exitcode
struct Running {
    child: std::process::Child,
    exit: Option<File>,
}

fn wait(c: &mut Running) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    match c.child.wait() {
        Ok(s) => match (s.code(), s.signal()) {
            (Some(short), _) => process::full_exit_code(c.exit.as_ref(), short),
            (None, Some(libc::SIGSEGV)) => 0xC000_0005u32 as i32,
            _ => 1,
        },
        Err(_) => 1,
    }
}
fn pipe_files() -> Option<(File, File)> {
    let mut fds = [0i32; 2];
    // SAFETY: pipe2 füllt das eigene Feld; beide Deskriptoren gehören danach allein uns
    unsafe {
        if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return None;
        }
        Some((File::from(OwnedFd::from_raw_fd(fds[0])), File::from(OwnedFd::from_raw_fd(fds[1]))))
    }
}
/// Befehlsname (bis zum ersten Trennzeichen außerhalb von Anführungszeichen) und Rest
fn split_command(text: &str) -> (&str, &str) {
    let mut quoted = false;
    let end = text.char_indices().find(|(_, c)| {
        if *c == '"' {
            quoted = !quoted;
        }
        !quoted && parse::is_delim(*c)
    });
    text.split_at(end.map_or(text.len(), |(i, _)| i))
}

/// Optionen von FOR /F
struct LineOptions {
    eol: Option<char>,
    skip: usize,
    delims: String,
    tokens: Vec<usize>,
    star: bool,
    backquotes: bool,
}
impl Default for LineOptions {
    fn default() -> Self {
        LineOptions { eol: Some(';'), skip: 0, delims: " \t".into(), tokens: vec![1], star: false, backquotes: false }
    }
}
impl LineOptions {
    fn parse(s: &str) -> Result<LineOptions, String> {
        let mut o = LineOptions::default();
        let mut r = s.trim_start();
        while !r.is_empty() {
            let l = r.to_ascii_lowercase();
            let cut = |n: usize| r[n..].find(' ').map_or(r.len(), |i| n + i);
            let end;
            if l.starts_with("usebackq") || l.starts_with("useback") {
                o.backquotes = true;
                end = if l.starts_with("usebackq") { 8 } else { 7 };
            } else if l.starts_with("eol=") {
                o.eol = r[4..].chars().next();
                end = 4 + o.eol.map_or(0, char::len_utf8);
            } else if l.starts_with("skip=") {
                end = cut(5);
                o.skip = r[5..end]
                    .parse()
                    .map_err(|_| nocta_i18n::tf!("FOR /F: ungültige Angabe „{}“.", "FOR /F: invalid option “{}”.", &r[..end]))?;
            } else if l.starts_with("delims=") {
                // Ein Leerzeichen zählt nur ganz am Ende der Optionen als Trennzeichen
                let e = cut(7);
                end = if r[e..].trim().is_empty() { r.len() } else { e };
                o.delims = r[7..end].to_string();
            } else if l.starts_with("tokens=") {
                end = cut(7);
                (o.tokens, o.star) = tokens(&r[7..end])
                    .ok_or_else(|| nocta_i18n::tf!("FOR /F: ungültige Angabe „{}“.", "FOR /F: invalid option “{}”.", &r[..end]))?;
            } else {
                return Err(nocta_i18n::tf!("FOR /F: ungültige Angabe „{r}“.", "FOR /F: invalid option “{r}”."));
            }
            r = r[end..].trim_start();
        }
        Ok(o)
    }
    /// Werte für die Variablen; `None`, wenn die Zeile übergangen wird
    fn split(&self, line: &str) -> Option<Vec<String>> {
        if line.is_empty() || self.eol.is_some_and(|e| line.starts_with(e)) {
            return None;
        }
        let d = |c: char| self.delims.contains(c);
        let mut parts = Vec::new();
        let mut r = line.trim_start_matches(d);
        if r.is_empty() {
            return None;
        }
        let max = self.tokens.last().copied().unwrap_or(0);
        while parts.len() < max && !r.is_empty() {
            let e = r.find(d).unwrap_or(r.len());
            parts.push(&r[..e]);
            r = r[e..].trim_start_matches(d);
        }
        let mut out: Vec<String> = self.tokens.iter().map(|t| parts.get(t - 1).copied().unwrap_or("").to_string()).collect();
        if self.star {
            out.push(r.to_string());
        }
        // Fehlt schon der erste verlangte Teil, läuft der Rumpf für diese Zeile nicht
        if self.tokens.first().is_some_and(|t| parts.len() < *t) {
            return None;
        }
        Some(out)
    }
}
/// `1,3-5*`: Nummern aufsteigend und ob der Rest der Zeile dazukommt
fn tokens(s: &str) -> Option<(Vec<usize>, bool)> {
    let (s, star) = match s.strip_suffix('*') {
        Some(r) => (r, true),
        None => (s, false),
    };
    let mut v = Vec::new();
    for p in s.split(',').filter(|p| !p.is_empty()) {
        let (a, b) = p.split_once('-').unwrap_or((p, p));
        let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
        if a == 0 || b > 31 {
            return None;
        }
        v.extend(a..=b);
    }
    v.sort();
    v.dedup();
    (star || !v.is_empty()).then_some((v, star))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_normalised() {
        let mut s = Shell::for_test("Z:\\tmp\\x");
        s.drives.insert('C', "C:\\Users".into());
        assert_eq!(s.full("..\\a/b\\.\\c"), "Z:\\tmp\\a\\b\\c");
        assert_eq!(s.full("\\etc"), "Z:\\etc");
        assert_eq!(s.full("c:neu"), "c:\\Users\\neu".replace("c:\\", "C:\\"));
        assert_eq!(s.full("\"Z:\\\""), "Z:\\");
    }

    #[test]
    fn for_f_options() {
        let o = LineOptions::parse("eol=# skip=2 tokens=1,3* delims=,").unwrap();
        assert_eq!((o.skip, o.eol), (2, Some('#')));
        assert_eq!(o.split("a,b,c,,d,e").unwrap(), ["a", "c", "d,e"]);
        assert!(o.split("# x").is_none());
        let o = LineOptions::parse("tokens=2 delims== ").unwrap();
        assert_eq!(o.split("a = b c").unwrap(), ["b"]);
        assert!(o.split("a").is_none());
        let o = LineOptions::parse("delims=").unwrap();
        assert_eq!(o.split("  ganze Zeile ").unwrap(), ["  ganze Zeile "]);
        assert_eq!(LineOptions::parse("tokens=*").unwrap().split("  a b ").unwrap(), ["a b "]);
    }

    #[test]
    fn command_names() {
        assert_eq!(split_command("\"a b\\c.exe\" x y"), ("\"a b\\c.exe\"", " x y"));
        let s = Shell::for_test("Z:\\tmp");
        assert_eq!(s.internal("cd..", "cd..").unwrap(), ("cd".into(), ".."));
        assert_eq!(s.internal("echo.", "echo.").unwrap(), ("echo".into(), "."));
        assert!(s.internal("directory", "directory").is_none());
    }
}
