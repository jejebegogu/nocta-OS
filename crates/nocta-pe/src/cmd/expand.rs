//! Ersetzen von Variablen: `%NAME%`, `%1`, `%~dp0`, `!NAME!` und FOR-Variablen.

use super::Shell;

/// Zustand für die Prozent-Phase: in Stapeldateien gelten andere Regeln als an der Eingabe
impl Shell {
    /// `NAME`, `NAME:~2,3` oder `NAME:alt=neu`; `None`, wenn die Variable nicht gesetzt ist
    fn variable(&self, spec: &str) -> Option<String> {
        if let Some(v) = self.lookup(spec) {
            return Some(v);
        }
        let (name, op) = spec.split_once(':')?;
        let v = self.lookup(name)?;
        if let Some(r) = op.strip_prefix('~') {
            return Some(substring(&v, r));
        }
        let (from, to) = op.split_once('=')?;
        Some(replace(&v, from, to))
    }

    /// Wert einer Variable einschließlich der berechneten (CD, DATE, ERRORLEVEL …)
    pub fn lookup(&self, name: &str) -> Option<String> {
        if let Some((_, v)) = self.env.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
            return Some(v.clone());
        }
        Some(match name.to_ascii_uppercase().as_str() {
            "CD" => self.cwd.clone(),
            "ERRORLEVEL" => self.errorlevel.to_string(),
            "DATE" => super::builtins::date(),
            "TIME" => super::builtins::time(),
            "RANDOM" => (random() % 32768).to_string(),
            "CMDEXTVERSION" => "2".into(),
            "CMDCMDLINE" => self.cmdline.clone(),
            _ => return None,
        })
    }

    pub fn expand_percent(&self, line: &str) -> String {
        let c: Vec<char> = line.chars().collect();
        let frame = self.frames.last();
        let mut out = String::new();
        let mut i = 0;
        while i < c.len() {
            if c[i] != '%' {
                out.push(c[i]);
                i += 1;
                continue;
            }
            if let Some(f) = frame {
                match c.get(i + 1) {
                    Some('%') => {
                        out.push('%');
                        i += 2;
                        continue;
                    }
                    Some('*') => {
                        out.push_str(&f.rest);
                        i += 2;
                        continue;
                    }
                    Some(d) if d.is_ascii_digit() => {
                        out.push_str(f.arg(*d as usize - '0' as usize));
                        i += 2;
                        continue;
                    }
                    Some('~') => {
                        let rest = &c[i + 2..];
                        if let Some((mods, search, n)) = modifiers(rest, |ch| ch.is_ascii_digit()) {
                            let d = rest[n - 1] as usize - '0' as usize;
                            let v = if d == 0 && !mods.is_empty() { &f.path } else { f.arg(d) };
                            out.push_str(&self.modify(v, &mods, search.as_deref()));
                            i += 2 + n;
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            let end = c[i + 1..].iter().position(|x| *x == '%').map(|n| i + 1 + n);
            let name: String = end.map(|e| c[i + 1..e].iter().collect()).unwrap_or_default();
            match end {
                Some(e) if !name.is_empty() => {
                    if let Some(v) = self.variable(&name) {
                        out.push_str(&v);
                        i = e + 1;
                    } else if frame.is_some() {
                        // In Stapeldateien verschwindet Unbekanntes, bei „%x:~1%“ bleibt der Zusatz
                        if let Some((_, op)) = name.split_once(':') {
                            out.push_str(op);
                        }
                        i = e + 1;
                    } else {
                        // An der Eingabe bleibt es stehen; das hintere % kann ein neues Paar beginnen
                        out.push('%');
                        out.push_str(&name);
                        i = e;
                    }
                }
                _ => {
                    if frame.is_none() {
                        out.push('%');
                    }
                    i += 1;
                }
            }
        }
        out
    }

    /// `!NAME!` beim Ausführen (setlocal enabledelayedexpansion bzw. cmd /v:on)
    pub fn expand_delayed(&self, s: &str) -> String {
        if !self.delayed || !s.contains('!') {
            return s.to_string();
        }
        let c: Vec<char> = s.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < c.len() {
            match c[i] {
                '^' if i + 1 < c.len() => {
                    out.push(c[i + 1]);
                    i += 2;
                }
                '!' => {
                    if let Some(n) = c[i + 1..].iter().position(|x| *x == '!') {
                        let name: String = c[i + 1..i + 1 + n].iter().collect();
                        out.push_str(&self.variable(&name).unwrap_or_default());
                        i += n + 2;
                    } else {
                        i += 1;
                    }
                }
                ch => {
                    out.push(ch);
                    i += 1;
                }
            }
        }
        out
    }

    /// FOR-Variablen (`%a`, `%~nxa`) einsetzen
    pub fn expand_for(&self, s: &str) -> String {
        if self.fors.is_empty() || !s.contains('%') {
            return s.to_string();
        }
        let get = |ch: char| self.fors.iter().rev().find(|(n, _)| *n == ch).map(|(_, v)| v.as_str());
        let c: Vec<char> = s.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < c.len() {
            if c[i] == '%' {
                if c.get(i + 1) == Some(&'~') {
                    let rest = &c[i + 2..];
                    if let Some((mods, search, n)) = modifiers(rest, |ch| get(ch).is_some()) {
                        out.push_str(&self.modify(get(rest[n - 1]).unwrap_or(""), &mods, search.as_deref()));
                        i += 2 + n;
                        continue;
                    }
                }
                if let Some(v) = c.get(i + 1).and_then(|ch| get(*ch)) {
                    out.push_str(v);
                    i += 2;
                    continue;
                }
            }
            out.push(c[i]);
            i += 1;
        }
        out
    }

    /// Zusätze von `%~`: Anführungszeichen weg, dann f, d, p, n, x, a, t, z
    fn modify(&self, v: &str, mods: &str, search: Option<&str>) -> String {
        let v = v.strip_prefix('"').unwrap_or(v);
        let v = v.strip_suffix('"').unwrap_or(v);
        if mods.is_empty() && search.is_none() {
            return v.to_string();
        }
        let full = match search {
            Some(var) => {
                let dirs = self.lookup(var).unwrap_or_default();
                let hit = std::iter::once(self.cwd.clone())
                    .chain(dirs.split(';').filter(|d| super::is_windows_dir(d)).map(String::from))
                    .map(|d| self.full(&format!("{}\\{v}", d.trim_end_matches('\\'))))
                    .find(|p| self.unix(p).is_some_and(|u| u.exists()));
                match hit {
                    Some(h) => h,
                    None => return String::new(),
                }
            }
            None => self.full(v),
        };
        let has = |m: char| mods.contains(m);
        let meta = || self.unix(&full).and_then(|p| std::fs::metadata(&p).ok().map(|m| (p, m)));
        let mut out = String::new();
        if has('a') {
            out.push_str(&meta().map(|(p, m)| super::builtins::attribute_string(&p, &m)).unwrap_or_default());
        }
        if has('t') {
            sep(&mut out, &meta().map(|(_, m)| super::builtins::file_time(&m)).unwrap_or_default());
        }
        if has('z') {
            sep(&mut out, &meta().map(|(_, m)| m.len().to_string()).unwrap_or_default());
        }
        let path = if has('f') || (search.is_some() && !"dpnx".chars().any(has)) || (has('s') && !"dpnx".chars().any(has)) {
            full.clone()
        } else {
            let (dir, file) = full.rsplit_once('\\').unwrap_or((&full, ""));
            let dot = file.rfind('.').unwrap_or(file.len());
            let mut s = String::new();
            if has('d') {
                s.push_str(&dir[..2.min(dir.len())]);
            }
            if has('p') {
                s.push_str(dir.get(2..).unwrap_or(""));
                s.push('\\');
            }
            if has('n') {
                s.push_str(&file[..dot]);
            }
            if has('x') {
                s.push_str(&file[dot..]);
            }
            s
        };
        sep(&mut out, &path);
        out
    }
}

fn sep(out: &mut String, s: &str) {
    if !out.is_empty() && !s.is_empty() {
        out.push(' ');
    }
    out.push_str(s);
}

/// Liest `[fdpnxsatz]*[$VAR:]X`, wobei `is_var(X)` gilt; möglichst viele Zusätze.
/// Liefert (Zusätze, Suchvariable, verbrauchte Zeichen).
fn modifiers(c: &[char], is_var: impl Fn(char) -> bool) -> Option<(String, Option<String>, usize)> {
    let mut best = None;
    let mut mods = String::new();
    for (k, ch) in c.iter().enumerate() {
        if is_var(*ch) {
            best = Some((mods.clone(), None, k + 1));
        }
        if *ch == '$' {
            let n = c[k..].iter().position(|x| *x == ':')?;
            let var: String = c[k + 1..k + n].iter().collect();
            if c.get(k + n + 1).is_some_and(|x| is_var(*x)) {
                return Some((mods, Some(var), k + n + 2));
            }
            break;
        }
        let l = ch.to_ascii_lowercase();
        if !"fdpnxsatz".contains(l) {
            break;
        }
        mods.push(l);
    }
    best
}

/// `~start[,länge]`; negative Werte zählen vom Ende
fn substring(v: &str, spec: &str) -> String {
    let c: Vec<char> = v.chars().collect();
    let n = c.len() as i64;
    let mut it = spec.split(',').map(|x| x.trim().parse::<i64>().unwrap_or(0));
    let a = it.next().unwrap_or(0);
    let start = if a < 0 { (n + a).max(0) } else { a.min(n) };
    let end = match it.next() {
        None => n,
        Some(l) if l < 0 => n + l,
        Some(l) => (start + l).min(n),
    };
    if end <= start {
        return String::new();
    }
    c[start as usize..end as usize].iter().collect()
}

/// `alt=neu` ohne Beachtung der Schreibweise; `*alt=neu` ersetzt alles bis zum ersten Treffer
fn replace(v: &str, from: &str, to: &str) -> String {
    let (star, from) = match from.strip_prefix('*') {
        Some(f) => (true, f),
        None => (false, from),
    };
    let pat: Vec<char> = from.chars().flat_map(char::to_lowercase).collect();
    if pat.is_empty() {
        return v.to_string();
    }
    let c: Vec<char> = v.chars().collect();
    let hit = |i: usize| i + pat.len() <= c.len() && (0..pat.len()).all(|k| c[i + k].to_lowercase().eq(std::iter::once(pat[k])));
    if star {
        return match (0..c.len()).find(|i| hit(*i)) {
            Some(i) => to.to_string() + &c[i + pat.len()..].iter().collect::<String>(),
            None => v.to_string(),
        };
    }
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if hit(i) {
            out.push_str(to);
            i += pat.len();
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

fn random() -> u32 {
    let mut b = [0u8; 4];
    // SAFETY: getrandom schreibt höchstens die angegebene Länge in den eigenen Puffer
    unsafe { libc::getrandom(b.as_mut_ptr() as *mut _, 4, 0) };
    u32::from_le_bytes(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmd::Frame;

    fn sh() -> Shell {
        let mut s = Shell::for_test("Z:\\tmp");
        s.set_var("NAME", Some("Hallo Welt"));
        s
    }
    fn batch() -> Shell {
        let mut s = sh();
        s.frames.push(Frame::new(vec![], "Z:\\ord ner\\x.bat", "x", " eins \"zwei drei\""));
        s
    }

    #[test]
    fn percent_variables() {
        let s = batch();
        assert_eq!(
            s.expand_percent("%name:~0,5%|%NAME:~-4%|%name:Hallo=Tschüss%|%name:* =%|%weg%|100%%"),
            "Hallo|Welt|Tschüss Welt|Welt||100%"
        );
        assert_eq!(s.expand_percent("%1|%2|%~2|%3|%*"), "eins|\"zwei drei\"|zwei drei|| eins \"zwei drei\"".replace("| eins", "|eins"));
        assert_eq!(s.expand_percent("%~dp0a %~nx0 %~f0"), "Z:\\ord ner\\a x.bat Z:\\ord ner\\x.bat");
        assert_eq!(sh().expand_percent("%weg% %name%"), "%weg% Hallo Welt");
    }

    #[test]
    fn for_and_delayed() {
        let mut s = sh();
        s.fors.push(('i', "\"Z:\\a b\\c.tar.gz\"".into()));
        assert_eq!(s.expand_for("%i %~i %~ni %~xi %~dpi %x"), "\"Z:\\a b\\c.tar.gz\" Z:\\a b\\c.tar.gz c.tar .gz Z:\\a b\\ %x");
        assert_eq!(s.expand_delayed("!name!"), "!name!");
        s.delayed = true;
        assert_eq!(s.expand_delayed("<!name:~0,1!> ^! x"), "<H> ! x");
    }
}
