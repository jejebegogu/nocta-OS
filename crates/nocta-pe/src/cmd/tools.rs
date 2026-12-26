//! Kleine Hilfsprogramme aus System32, die Stapeldateien und Installer aufrufen.
//!
//! Quelle: Microsoft-Dokumentation „Windows Commands“ (where, find, findstr, sort, more, timeout,
//! hostname, whoami, chcp, taskkill, xcopy, attrib, choice). Umgesetzt sind die üblichen Schalter;
//! unbekannte melden einen Fehler, statt still ignoriert zu werden.

use super::builtins::{attribute_string, explain, read_key};
use super::{decode, Io, Shell};
use std::path::Path;

/// Namen der Programme (ohne .exe); `C:\Windows\System32\chcp.com` heißt unter Windows so
pub const NAMES: &[&str] = &[
    "attrib", "chcp", "choice", "find", "findstr", "hostname", "more", "schtasks", "sort", "taskkill", "timeout", "where", "whoami",
    "xcopy",
];

type Out = Result<i32, String>;

/// Programm ausführen; `args` ohne den Namen selbst
pub fn main(name: &str, args: &[String]) -> i32 {
    let sh = Shell::new(name);
    let io = Io::std();
    let r = match name {
        "attrib" => attrib(&sh, &io, args),
        "chcp" => chcp(&io, args),
        "choice" => choice(&io, args),
        "find" => find(&sh, &io, args),
        "findstr" => findstr(&sh, &io, args),
        "hostname" => {
            io.line(&sh.lookup("COMPUTERNAME").unwrap_or_default().to_lowercase());
            Ok(0)
        }
        "more" => lines(&sh, &io, args.iter().filter(|a| !a.starts_with('/'))).map(|l| {
            l.iter().for_each(|(_, _, t)| io.line(t));
            0
        }),
        "schtasks" => super::schtasks::main(&sh, &io, args),
        "sort" => sort(&sh, &io, args),
        "taskkill" => taskkill(&io, args),
        "timeout" => timeout(&io, args),
        "where" => locate(&sh, &io, args),
        "whoami" => {
            let v = |n: &str| sh.lookup(n).unwrap_or_default().to_lowercase();
            io.line(&format!("{}\\{}", v("USERDOMAIN"), v("USERNAME")));
            Ok(0)
        }
        "xcopy" => xcopy(&sh, &io, args),
        _ => Err(nocta_i18n::pick("nicht umgesetzt.", "not implemented.").into()),
    };
    r.unwrap_or_else(|e| {
        io.error(&format!("{name}: {e}"));
        // find, findstr und where melden bei falschem Aufruf 2, xcopy 4
        match name {
            "find" | "findstr" | "where" => 2,
            "xcopy" => 4,
            "choice" => 255,
            _ => 1,
        }
    })
}

fn unknown(o: &str) -> String {
    nocta_i18n::tf!("Der Schalter {o} wird nicht unterstützt.", "The switch {o} is not supported.")
}

/// Zeilen aus Dateien (Muster erlaubt) oder der Standardeingabe: (Datei, Nummer, Text)
fn lines<'a>(sh: &Shell, io: &Io, files: impl Iterator<Item = &'a String>) -> Result<Vec<(String, usize, String)>, String> {
    let mut out = vec![];
    let mut add = |name: &str, text: &str| {
        let t = text.strip_suffix('\n').unwrap_or(text);
        if !text.is_empty() {
            out.extend(t.split('\n').enumerate().map(|(i, l)| (name.to_string(), i + 1, l.trim_end_matches('\r').to_string())));
        }
    };
    let mut any = false;
    for f in files {
        any = true;
        for n in expand(sh, f)? {
            add(&n, &decode(&std::fs::read(sh.unix(&n).unwrap_or_default()).map_err(|e| explain(&n, &e))?));
        }
    }
    if !any {
        let mut b = Vec::new();
        if let Some(f) = &io.0[0] {
            std::io::Read::read_to_end(&mut &**f, &mut b).map_err(|e| e.to_string())?;
        }
        add("", &decode(&b));
    }
    Ok(out)
}
fn expand(sh: &Shell, f: &str) -> Result<Vec<String>, String> {
    let v = if f.contains(['*', '?']) {
        sh.glob(f, true, false)
    } else if sh.unix(f).is_some_and(|u| u.is_file()) {
        vec![f.to_string()]
    } else {
        vec![]
    };
    if v.is_empty() {
        return Err(nocta_i18n::tf!("{f}: Datei nicht gefunden.", "{f}: File not found."));
    }
    Ok(v)
}

fn locate(sh: &Shell, io: &Io, args: &[String]) -> Out {
    let (mut quiet, mut root, mut names) = (false, None, vec![]);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.to_ascii_lowercase().as_str() {
            "/q" => quiet = true,
            "/r" => root = it.next().cloned(),
            o if o.starts_with('/') => return Err(unknown(o)),
            _ => names.push(a.clone()),
        }
    }
    let exts = sh.lookup("PATHEXT").unwrap_or_default().to_lowercase();
    let dirs: Vec<String> = match &root {
        Some(r) => sh.tree(&sh.full(r)),
        None => {
            let path = sh.lookup("PATH").unwrap_or_default();
            let mut d = vec![sh.full(".")];
            d.extend(path.split(';').filter(|d| super::is_windows_dir(d)).map(|d| sh.full(d)));
            d
        }
    };
    let mut found: Vec<String> = vec![];
    for n in &names {
        // „$VAR:muster“ sucht in den Ordnern einer Variable
        let (dirs, n) = match n.strip_prefix('$').and_then(|r| r.split_once(':')) {
            Some((v, p)) => (sh.lookup(v).unwrap_or_default().split(';').map(|d| sh.full(d)).collect(), p),
            None => (dirs.clone(), n.as_str()),
        };
        let masks = std::iter::once(n.to_string()).chain(exts.split(';').filter(|e| !e.is_empty()).map(|e| format!("{n}{e}")));
        let masks: Vec<String> = masks.collect();
        for d in dirs {
            for m in &masks {
                for hit in sh.glob(&format!("{}\\{m}", d.trim_end_matches('\\')), true, false) {
                    if !found.iter().any(|f| f.eq_ignore_ascii_case(&hit)) {
                        found.push(hit);
                    }
                }
            }
        }
    }
    if found.is_empty() {
        if !quiet {
            io.error(nocta_i18n::pick(
                "INFORMATION: Es konnten keine Dateien mit dem angegebenen Muster gefunden werden.",
                "INFO: Could not find files for the given pattern(s).",
            ));
        }
        return Ok(1);
    }
    if !quiet {
        found.iter().for_each(|f| io.line(f));
    }
    Ok(0)
}

fn find(sh: &Shell, io: &Io, args: &[String]) -> Out {
    let (mut not, mut count, mut number, mut icase) = (false, false, false, false);
    let mut words = vec![];
    for a in args {
        match a.to_ascii_lowercase().as_str() {
            "/v" => not = true,
            "/c" => count = true,
            "/n" => number = true,
            "/i" => icase = true,
            o if o.starts_with('/') && o.len() == 2 => return Err(unknown(o)),
            _ => words.push(a.clone()),
        }
    }
    let Some((text, files)) = words.split_first() else {
        return Err(nocta_i18n::pick("Es fehlt der Suchtext.", "The search text is missing.").into());
    };
    let low = |s: &str| if icase { s.to_lowercase() } else { s.to_string() };
    let want = low(text);
    let mut hits = 0;
    let mut sources: Vec<Option<&String>> = files.iter().map(Some).collect();
    if sources.is_empty() {
        sources.push(None);
    }
    for f in sources {
        // find "" findet nichts, find /v "" jede Zeile
        let l: Vec<_> =
            lines(sh, io, f.into_iter())?.into_iter().filter(|(_, _, t)| (!want.is_empty() && low(t).contains(&want)) != not).collect();
        hits += l.len();
        match f {
            Some(f) if count => io.line(&format!("\r\n---------- {}: {}", f.to_uppercase(), l.len())),
            Some(f) => io.line(&format!("\r\n---------- {}", f.to_uppercase())),
            None if count => io.line(&l.len().to_string()),
            None => {}
        }
        if !count {
            for (_, n, t) in l {
                io.line(&if number { format!("[{n}]{t}") } else { t });
            }
        }
    }
    Ok(i32::from(hits == 0))
}

fn findstr(sh: &Shell, io: &Io, args: &[String]) -> Out {
    let on = |c: char, s: &str| s.contains(c);
    let mut flags = String::new();
    let (mut pats, mut files): (Vec<String>, Vec<String>) = (vec![], vec![]);
    let mut explicit = false;
    for a in args {
        let l = a.to_ascii_lowercase();
        if let Some(o) = l.strip_prefix('/').or_else(|| l.strip_prefix('-')) {
            if o.starts_with("c:") {
                explicit = true;
                pats.push(a[3..].to_string());
                continue;
            }
            if let Some(g) = o.strip_prefix("g:") {
                explicit = true;
                let _ = g;
                pats.extend(lines(sh, io, std::iter::once(&a[3..].to_string()))?.into_iter().map(|x| x.2));
                continue;
            }
            // Mehrere Schalter dürfen zusammenstehen (/ibe)
            let o = o.replace('/', "");
            if let Some(bad) = o.chars().find(|c| !"belrsixvnmop".contains(*c)) {
                return Err(unknown(&format!("/{bad}")));
            }
            flags.push_str(&o);
        } else if !explicit && pats.is_empty() {
            // Ohne /c: sind durch Leerzeichen getrennte Wörter einzelne Suchtexte
            pats = a.split(' ').filter(|w| !w.is_empty()).map(String::from).collect();
            if pats.is_empty() {
                return Err(nocta_i18n::pick("Es fehlt der Suchtext.", "The search text is missing.").into());
            }
        } else {
            files.push(a.clone());
        }
    }
    let icase = on('i', &flags);
    let regex = |p: &str| !on('l', &flags) && (on('r', &flags) || !explicit) && p.contains(['.', '*', '^', '$', '[', '\\']);
    let low = |s: &str| if icase { s.to_lowercase() } else { s.to_string() };
    let compiled: Vec<Pattern> = pats
        .iter()
        .map(|p| {
            let p = low(p);
            let mut c = if regex(&p) { Pattern::new(&p) } else { Pattern::literal(&p) };
            c.start |= on('b', &flags) || on('x', &flags);
            c.end |= on('e', &flags) || on('x', &flags);
            c
        })
        .collect();
    let mut list = vec![];
    if on('s', &flags) {
        for f in &files {
            let cut = f.rfind(['\\', '/']).map_or(0, |i| i + 1);
            let (d, m) = f.split_at(cut);
            for t in sh.tree(&sh.full(if d.is_empty() { "." } else { d })) {
                list.extend(sh.glob(&format!("{}\\{m}", t.trim_end_matches('\\')), true, false));
            }
        }
    }
    let files = if on('s', &flags) { list } else { files };
    let named = files.len() > 1 || files.iter().any(|f| f.contains(['*', '?'])) || on('s', &flags);
    let mut hits = 0;
    let mut last = String::new();
    if files.is_empty() && on('s', &flags) {
        return Ok(1);
    }
    for (f, n, t) in lines(sh, io, files.iter())? {
        if compiled.iter().any(|p| p.matches(&low(&t))) == on('v', &flags) {
            continue;
        }
        hits += 1;
        if on('m', &flags) {
            if f != last {
                io.line(&f);
                last = f;
            }
            continue;
        }
        let mut pre = String::new();
        if named {
            pre = format!("{f}:");
        }
        if on('n', &flags) {
            pre += &format!("{n}:");
        }
        io.line(&format!("{pre}{t}"));
    }
    Ok(i32::from(hits == 0))
}

/// Suchmuster von findstr: `.` `*` `^` `$` `[a-z]` `[^x]` `\x` `\<` `\>`
struct Pattern {
    items: Vec<(Item, bool)>,
    start: bool,
    end: bool,
}
enum Item {
    Char(char),
    Any,
    Class(Vec<(char, char)>, bool),
    WordStart,
    WordEnd,
}
impl Pattern {
    fn literal(p: &str) -> Pattern {
        Pattern { items: p.chars().map(|c| (Item::Char(c), false)).collect(), start: false, end: false }
    }
    fn new(p: &str) -> Pattern {
        let c: Vec<char> = p.chars().collect();
        let mut out = Pattern { items: vec![], start: false, end: false };
        let mut i = 0;
        while i < c.len() {
            let item = match c[i] {
                '^' if i == 0 => {
                    out.start = true;
                    i += 1;
                    continue;
                }
                '$' if i + 1 == c.len() => {
                    out.end = true;
                    break;
                }
                '.' => Item::Any,
                '\\' if i + 1 < c.len() => {
                    i += 1;
                    match c[i] {
                        '<' => Item::WordStart,
                        '>' => Item::WordEnd,
                        x => Item::Char(x),
                    }
                }
                '[' if c[i + 1..].iter().skip(1).any(|x| *x == ']') => {
                    i += 1;
                    let neg = c[i] == '^';
                    i += usize::from(neg);
                    let mut set = vec![];
                    while i < c.len() && c[i] != ']' {
                        if c.get(i + 1) == Some(&'-') && c.get(i + 2).is_some_and(|x| *x != ']') {
                            set.push((c[i], c[i + 2]));
                            i += 3;
                        } else {
                            set.push((c[i], c[i]));
                            i += 1;
                        }
                    }
                    Item::Class(set, neg)
                }
                x => Item::Char(x),
            };
            i += 1;
            let star = c.get(i) == Some(&'*');
            i += usize::from(star);
            out.items.push((item, star));
        }
        out
    }
    fn matches(&self, s: &str) -> bool {
        let t: Vec<char> = s.chars().collect();
        let last = if self.start { 0 } else { t.len() };
        (0..=last).any(|i| self.at(&t, i, 0))
    }
    fn at(&self, t: &[char], i: usize, k: usize) -> bool {
        let Some((item, star)) = self.items.get(k) else { return !self.end || i == t.len() };
        let word = |j: usize| t.get(j).is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let one = |j: usize| match (item, t.get(j)) {
            (Item::Char(c), Some(x)) => c == x,
            (Item::Any, Some(_)) => true,
            (Item::Class(set, neg), Some(x)) => set.iter().any(|(a, b)| a <= x && x <= b) != *neg,
            _ => false,
        };
        match item {
            Item::WordStart => word(i) && (i == 0 || !word(i - 1)) && self.at(t, i, k + 1),
            Item::WordEnd => i > 0 && word(i - 1) && !word(i) && self.at(t, i, k + 1),
            _ if *star => {
                let mut j = i;
                while one(j) {
                    j += 1;
                }
                (i..=j).rev().any(|j| self.at(t, j, k + 1))
            }
            _ => one(i) && self.at(t, i + 1, k + 1),
        }
    }
}

fn sort(sh: &Shell, io: &Io, args: &[String]) -> Out {
    let (mut rev, mut unique, mut col, mut out, mut files) = (false, false, 0, None, vec![]);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.to_ascii_lowercase().as_str() {
            "/r" | "/reverse" => rev = true,
            "/unique" | "/u" => unique = true,
            "/o" => out = it.next().cloned(),
            o if o.starts_with("/+") => col = o[2..].parse::<usize>().map_err(|_| unknown(o))?.saturating_sub(1),
            o if o.starts_with('/') => return Err(unknown(o)),
            _ => files.push(a.clone()),
        }
    }
    let mut l: Vec<String> = lines(sh, io, files.iter())?.into_iter().map(|x| x.2).collect();
    l.sort_by_cached_key(|s| s.to_lowercase().chars().skip(col).collect::<String>());
    if unique {
        l.dedup_by_key(|s| s.to_lowercase());
    }
    if rev {
        l.reverse();
    }
    match out {
        Some(f) => {
            let t: String = l.iter().map(|s| format!("{s}\r\n")).collect();
            std::fs::write(sh.unix(&f).ok_or(nocta_i18n::pick("Das Laufwerk gibt es nicht.", "The drive does not exist."))?, t)
                .map_err(|e| explain(&f, &e))?;
        }
        None => l.iter().for_each(|s| io.line(s)),
    }
    Ok(0)
}

fn chcp(io: &Io, args: &[String]) -> Out {
    // Die Konsole arbeitet immer mit UTF-8 (KI-PE-003); andere übliche Codepages werden nur
    // angenommen, damit Stapeldateien weiterlaufen
    match args.first() {
        None => io.line(nocta_i18n::pick("Aktive Codepage: 65001.", "Active code page: 65001")),
        Some(n) if matches!(n.as_str(), "65001" | "1252" | "850" | "437") => {
            io.line(&nocta_i18n::tf!("Aktive Codepage: {n}.", "Active code page: {n}"));
            if n != "65001" {
                io.error(nocta_i18n::pick("chcp: Nocta gibt weiterhin UTF-8 aus.", "chcp: Nocta still prints UTF-8."));
            }
        }
        Some(_) => return Err(nocta_i18n::pick("Unzulässige Codepage.", "Invalid code page").into()),
    }
    Ok(0)
}

fn timeout(io: &Io, args: &[String]) -> Out {
    let mut nobreak = false;
    let mut secs = None;
    for a in args {
        match a.to_ascii_lowercase().as_str() {
            "/t" => {}
            "/nobreak" => nobreak = true,
            n => {
                secs = Some(
                    n.parse::<i64>().map_err(|_| nocta_i18n::pick("Es fehlt die Zeit in Sekunden.", "The time in seconds is missing."))?,
                )
            }
        }
    }
    let secs = secs.ok_or(nocta_i18n::pick("Es fehlt die Zeit in Sekunden.", "The time in seconds is missing."))?;
    if !(-1..=99999).contains(&secs) {
        return Err(nocta_i18n::pick("Die Zeit muss zwischen -1 und 99999 liegen.", "The time must be between -1 and 99999.").into());
    }
    if nobreak || !io.is_tty(0) {
        std::thread::sleep(std::time::Duration::from_secs(secs.max(0) as u64));
        return Ok(0);
    }
    io.line(&nocta_i18n::tf!(
        "Gewartet wird {secs} Sekunden, weiter mit einer beliebigen Taste ...",
        "Waiting for {secs} seconds, press a key to continue ..."
    ));
    let (tx, rx) = std::sync::mpsc::channel();
    let io2 = io.clone();
    std::thread::spawn(move || {
        read_key(&io2);
        let _ = tx.send(());
    });
    if secs < 0 {
        let _ = rx.recv();
    } else {
        let _ = rx.recv_timeout(std::time::Duration::from_secs(secs as u64));
    }
    Ok(0)
}

fn choice(io: &Io, args: &[String]) -> Out {
    let (mut keys, mut text, mut hide, mut case, mut default, mut secs) =
        (nocta_i18n::pick("JN", "YN").to_string(), String::new(), false, false, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        // /c JN und /c:JN sind beide üblich
        let (o, v) = a.split_once(':').map_or((a.as_str(), None), |(o, v)| (o, Some(v.to_string())));
        let mut value =
            || v.clone().or_else(|| it.next().cloned()).ok_or_else(|| nocta_i18n::tf!("Nach {o} fehlt ein Wert.", "{o} needs a value."));
        match o.to_ascii_lowercase().as_str() {
            "/c" => keys = value()?,
            "/m" => text = value()?,
            "/d" => default = value()?.chars().next(),
            "/t" => secs = value()?.parse::<u64>().ok(),
            "/n" => hide = true,
            "/cs" => case = true,
            o => return Err(unknown(o)),
        }
    }
    let norm = |c: char| if case { c } else { c.to_ascii_uppercase() };
    let index = |c: char| keys.chars().position(|k| norm(k) == norm(c)).map(|i| i as i32 + 1);
    if !text.is_empty() {
        io.print(&format!("{text} "));
    }
    if !hide {
        io.print(&format!("[{}]?", keys.chars().map(|c| norm(c).to_string()).collect::<Vec<_>>().join(",")));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let io2 = io.clone();
    std::thread::spawn(move || {
        while let Some(k) = read_key(&io2) {
            if tx.send(k).is_err() {
                return;
            }
        }
    });
    let end = secs.map(|s| std::time::Instant::now() + std::time::Duration::from_secs(s));
    loop {
        let k = match end {
            Some(e) => rx.recv_timeout(e.saturating_duration_since(std::time::Instant::now())).map_err(|_| true),
            None => rx.recv().map_err(|_| false),
        };
        let (c, given) = match k {
            Ok(k) => (Some(k as char), true),
            Err(_) => (default, false),
        };
        if let Some(i) = c.and_then(index) {
            io.line(&c.map(|c| norm(c).to_string()).unwrap_or_default());
            return Ok(i);
        }
        if !given {
            return Err(nocta_i18n::pick("Keine Auswahl getroffen.", "No choice was made.").into());
        }
    }
}

fn attrib(sh: &Shell, io: &Io, args: &[String]) -> Out {
    use std::os::unix::fs::PermissionsExt;
    let (mut set, mut names, mut sub) = (vec![], vec![], false);
    for a in args {
        match a.as_bytes() {
            [s @ (b'+' | b'-'), c] => set.push((*s == b'+', c.to_ascii_lowercase())),
            [b'/', b's' | b'S'] => sub = true,
            [b'/', b'd' | b'D'] => {}
            [b'/', ..] => return Err(unknown(a)),
            _ => names.push(a.clone()),
        }
    }
    if names.is_empty() {
        names.push("*".into());
    }
    for n in names {
        let cut = n.rfind(['\\', '/']).map_or(0, |i| i + 1);
        let list: Vec<String> = if sub {
            let d = sh.tree(&sh.full(if cut == 0 { "." } else { &n[..cut] }));
            d.iter().flat_map(|d| sh.glob(&format!("{}\\{}", d.trim_end_matches('\\'), &n[cut..]), true, false)).collect()
        } else if n.contains(['*', '?']) {
            sh.glob(&n, true, false)
        } else {
            vec![n.clone()]
        };
        for f in list {
            let u = sh.unix(&f).unwrap_or_default();
            let m = std::fs::metadata(&u).map_err(|e| explain(&f, &e))?;
            if set.is_empty() {
                let a = attribute_string(&u, &m);
                let c = |x: char| if a.contains(x) { x.to_ascii_uppercase() } else { ' ' };
                io.line(&format!("{}  {}{}{}       {}", c('a'), c('s'), c('h'), c('r'), sh.full(&f)));
            }
            for (on, k) in &set {
                // Linux kennt nur den Schreibschutz; a, s und h haben kein Gegenstück
                if *k == b'r' && !m.is_dir() {
                    let mode = m.permissions().mode();
                    let mode = if *on { mode & !0o222 } else { mode | 0o200 };
                    std::fs::set_permissions(&u, std::fs::Permissions::from_mode(mode)).map_err(|e| explain(&f, &e))?;
                }
            }
        }
    }
    Ok(0)
}

/// Beendet nur Programme, die in nocta-pe laufen, nie andere Linux-Prozesse
fn taskkill(io: &Io, args: &[String]) -> Out {
    let (mut pids, mut names, mut tree, mut force): (Vec<u32>, Vec<String>, bool, bool) = (vec![], vec![], false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.to_ascii_lowercase().replacen('-', "/", 1).as_str() {
            "/pid" => pids.push(
                it.next().and_then(|p| p.parse().ok()).ok_or(nocta_i18n::pick("Nach /pid fehlt die Nummer.", "/pid needs a number."))?,
            ),
            "/im" => names.push(it.next().ok_or(nocta_i18n::pick("Nach /im fehlt der Name.", "/im needs a name."))?.to_lowercase()),
            "/t" => tree = true,
            "/f" => force = true,
            o => return Err(unknown(o)),
        }
    }
    let all = windows_processes();
    let mut hit: Vec<u32> = vec![];
    for n in &names {
        hit.extend(all.iter().filter(|p| crate::win::paths::wildcard_match(n, &p.2)).map(|p| p.0));
    }
    let mut code = 0;
    for p in &pids {
        if all.iter().any(|x| x.0 == *p) {
            hit.push(*p);
        } else {
            io.error(&nocta_i18n::tf!("Der Prozess „{p}“ wurde nicht gefunden.", "The process “{p}” was not found."));
            code = 128;
        }
    }
    if hit.is_empty() && code == 0 {
        io.error(nocta_i18n::pick("Es wurde kein passender Prozess gefunden.", "No matching process was found."));
        return Ok(128);
    }
    if tree {
        let mut i = 0;
        while i < hit.len() {
            let kids: Vec<u32> = all.iter().filter(|p| p.1 == hit[i] && !hit.contains(&p.0)).map(|p| p.0).collect();
            hit.extend(kids);
            i += 1;
        }
    }
    for p in hit.into_iter().filter(|p| *p != std::process::id()) {
        // SAFETY: Signal an einen eben als nocta-run-Programm erkannten Prozess
        unsafe { libc::kill(p as i32, if force { libc::SIGKILL } else { libc::SIGTERM }) };
        io.line(&nocta_i18n::tf!(
            "ERFOLGREICH: Der Prozess mit PID {p} wurde beendet.",
            "SUCCESS: The process with PID {p} has been terminated."
        ));
    }
    Ok(code)
}
/// (PID, Eltern-PID, Name der EXE klein) aller Prozesse, die dieses nocta-run ausführt
fn windows_processes() -> Vec<(u32, u32, String)> {
    let me = std::fs::read_link("/proc/self/exe").ok();
    let mut out = vec![];
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if std::fs::read_link(e.path().join("exe")).ok() != me {
            continue;
        }
        let args = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
        let mut a = args.split(|b| *b == 0).skip(1).map(String::from_utf8_lossy).filter(|a| !a.starts_with("--"));
        let name = a.next().map(|a| a.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase()).unwrap_or_default();
        let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
        let ppid = stat.rsplit(')').next().and_then(|s| s.split_whitespace().nth(1)).and_then(|p| p.parse().ok()).unwrap_or(0);
        out.push((pid, ppid, name));
    }
    out
}

fn xcopy(sh: &Shell, io: &Io, args: &[String]) -> Out {
    let (mut sub, mut empty, mut isdir, mut quiet, mut newer) = (false, false, false, false, false);
    let mut words = vec![];
    for a in args {
        let l = a.to_ascii_lowercase();
        if !l.starts_with('/') {
            words.push(a.clone());
            continue;
        }
        for o in l.split('/').filter(|o| !o.is_empty()) {
            match o {
                "s" => sub = true,
                "e" => (sub, empty) = (true, true),
                "i" => isdir = true,
                "q" => quiet = true,
                "d" => newer = true,
                // y überschreibt ohne Frage (hier immer); c weiter bei Fehlern; h, r, k, x: ohne
                // Bedeutung unter Linux
                "y" | "-y" | "c" | "h" | "r" | "k" | "f" | "g" | "o" | "v" | "z" | "j" => {}
                _ => return Err(unknown(&format!("/{o}"))),
            }
        }
    }
    let [src, rest @ ..] = words.as_slice() else {
        return Err(nocta_i18n::pick("Es fehlen Quelle und Ziel.", "Source and destination are missing.").into());
    };
    let dst = rest.first().cloned().unwrap_or_else(|| ".".into());
    let su = sh.unix(src).unwrap_or_default();
    let (root, mask) = if su.is_dir() {
        (sh.full(src), "*".to_string())
    } else {
        let cut = src.rfind(['\\', '/']).map_or(0, |i| i + 1);
        (sh.full(if cut == 0 { "." } else { &src[..cut] }), src[cut..].to_string())
    };
    let du = sh.unix(&dst).ok_or(nocta_i18n::pick("Das Laufwerk gibt es nicht.", "The drive does not exist."))?;
    let single = su.is_file() && !du.is_dir() && !isdir && !dst.ends_with('\\');
    let mut n = 0;
    let base = root.trim_end_matches('\\').to_string();
    for d in if sub { sh.tree(&root) } else { vec![root.clone()] } {
        let rel = d.get(base.len()..).unwrap_or("").trim_start_matches('\\').replace('\\', "/");
        let to = if rel.is_empty() { du.clone() } else { du.join(&rel) };
        // Ein Ziel innerhalb der Quelle würde sich endlos selbst kopieren
        if sh.unix(&d).is_some_and(|u| u.starts_with(&du) && du != Path::new("/")) && !single {
            return Err(nocta_i18n::pick("Zyklisches Kopieren nicht möglich.", "Cannot perform a cyclic copy").into());
        }
        let files = sh.glob(&format!("{}\\{mask}", d.trim_end_matches('\\')), true, false);
        if !single && (empty || !files.is_empty()) {
            std::fs::create_dir_all(&to).map_err(|e| explain(&dst, &e))?;
        }
        for f in files {
            let from = sh.unix(&f).unwrap_or_default();
            let target = if single { to.clone() } else { to.join(from.file_name().unwrap_or_default()) };
            let time = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
            if newer && target.exists() && time(&target) >= time(&from) {
                continue;
            }
            std::fs::copy(&from, &target).map_err(|e| explain(&f, &e))?;
            if let (Some(t), Ok(h)) = (time(&from), std::fs::File::options().write(true).open(&target)) {
                let _ = h.set_modified(t);
            }
            n += 1;
            if !quiet {
                io.line(&f);
            }
        }
    }
    io.line(&nocta_i18n::tf!("{n} Datei(en) kopiert", "{n} File(s) copied"));
    if n == 0 && !newer && !empty {
        return Ok(1);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findstr_patterns() {
        let m = |p: &str, s: &str| Pattern::new(p).matches(s);
        assert!(m("^ab*c$", "abbbc"));
        assert!(!m("^ab*c$", "xabbbc"));
        assert!(m("[0-9][0-9]*\\.x", "v12.x"));
        assert!(m("[^a]b", "xb"));
        assert!(!m("[^a]b", "ab"));
        assert!(m("\\<wort\\>", "ein wort hier"));
        assert!(!m("\\<wort\\>", "antworten"));
        assert!(Pattern::literal("a.b").matches("xa.by"));
        assert!(!Pattern::literal("a.b").matches("axb"));
    }
}
