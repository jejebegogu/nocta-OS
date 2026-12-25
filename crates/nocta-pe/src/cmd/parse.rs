//! Zerlegt Befehlszeilen von cmd in einen Baum.
//!
//! Rangfolge der Verknüpfungen (schwach nach stark): `&`, `||`, `&&`, `|`, Umleitung. Klammern
//! dürfen über mehrere Zeilen gehen; weitere Zeilen liefert die Quelle `more` (Prozent-Variablen
//! sind dort schon ersetzt). `^` hebt die Bedeutung des nächsten Zeichens auf, außer in
//! Anführungszeichen. FOR- und `!`-Variablen bleiben stehen, sie gelten erst beim Ausführen.

#[derive(Debug, Clone, PartialEq)]
pub enum RedirKind {
    In,
    Out,
    Append,
    Dup(u8),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Redir {
    pub fd: u8,
    pub kind: RedirKind,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cond {
    ErrorLevel(String),
    Exist(String),
    Defined(String),
    ExtVersion(String),
    Compare(String, String, String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ForKind {
    /// `/d`: Ordner statt Dateien
    pub dirs: bool,
    /// `/r [Pfad]`: Unterordner durchlaufen
    pub recurse: Option<String>,
    /// `/l`: Zahlenreihe
    pub counter: bool,
    /// `/f ["Optionen"]`: Textzeilen
    pub lines: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Simple { text: String, redirs: Vec<Redir> },
    Block { body: Vec<Node>, redirs: Vec<Redir> },
    Seq(Vec<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Pipe(Box<Node>, Box<Node>),
    If { icase: bool, not: bool, cond: Cond, then: Box<Node>, other: Option<Box<Node>> },
    For { kind: ForKind, var: char, set: String, body: Box<Node> },
    Quiet(Box<Node>),
}

pub struct Parser<'a> {
    c: Vec<char>,
    i: usize,
    more: &'a mut dyn FnMut() -> Option<String>,
}

type Res<T> = Result<T, String>;

pub fn is_delim(c: char) -> bool {
    matches!(c, ' ' | '\t' | ',' | ';' | '=')
}

/// Eine Anweisung (samt Folgezeilen) lesen; `None` bei einer leeren Zeile
pub fn parse(line: &str, more: &mut dyn FnMut() -> Option<String>) -> Res<Option<Node>> {
    let mut p = Parser { c: line.chars().collect(), i: 0, more };
    let mut v = p.seq(0)?;
    Ok(match v.len() {
        0 => None,
        1 => v.pop(),
        _ => Some(Node::Seq(v)),
    })
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn at(&self, s: &str) -> bool {
        s.chars().enumerate().all(|(k, ch)| self.c.get(self.i + k) == Some(&ch))
    }
    /// Nächste Zeile anhängen (durch „\n“ getrennt)
    fn fill(&mut self) -> bool {
        match (self.more)() {
            Some(l) => {
                self.c.push('\n');
                self.c.extend(l.chars());
                true
            }
            None => false,
        }
    }
    fn skip(&mut self) {
        while self.peek().is_some_and(is_delim) {
            self.i += 1;
        }
    }
    fn blanks(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.i += 1;
        }
    }
    fn to_eol(&mut self) {
        while self.peek().is_some_and(|c| c != '\n') {
            self.i += 1;
        }
    }
    fn unexpected(&self) -> String {
        let rest: String = self.c[self.i.min(self.c.len())..].iter().take_while(|c| **c != '\n').take(20).collect();
        if rest.is_empty() {
            nocta_i18n::pick("Syntaxfehler: Die Befehlszeile ist unvollständig.", "Syntax error: the command line is incomplete.").into()
        } else {
            nocta_i18n::tf!("Syntaxfehler bei „{rest}“.", "Syntax error at “{rest}”.")
        }
    }

    /// Folge von Anweisungen; in Klammern (depth > 0) auch über Zeilen hinweg
    fn seq(&mut self, depth: u32) -> Res<Vec<Node>> {
        let mut v = Vec::new();
        loop {
            self.skip();
            match self.peek() {
                None if depth > 0 => {
                    if !self.fill() {
                        return Err(nocta_i18n::pick(
                            "Syntaxfehler: Es fehlt eine schließende Klammer.",
                            "Syntax error: a closing parenthesis is missing.",
                        )
                        .into());
                    }
                    continue;
                }
                None => break,
                Some('\n') => {
                    self.i += 1;
                    continue;
                }
                Some(')') if depth > 0 => break,
                // Marken und „::“-Kommentare; eine überzählige „)“ übergeht cmd samt Rest der Zeile
                Some(':' | ')') => {
                    self.to_eol();
                    continue;
                }
                _ => {}
            }
            v.push(self.or(depth)?);
            self.blanks();
            match self.peek() {
                None | Some('\n') => {}
                Some(')') if depth > 0 => {}
                Some('&') => self.i += 1,
                _ => return Err(self.unexpected()),
            }
        }
        Ok(v)
    }
    /// Rumpf von IF und FOR: der ganze Rest der Zeile einschließlich `&`
    fn body(&mut self, depth: u32) -> Res<Node> {
        let mut v = Vec::new();
        loop {
            v.push(self.or(depth)?);
            self.blanks();
            if self.peek() != Some('&') {
                break;
            }
            self.i += 1;
            self.skip();
            if matches!(self.peek(), None | Some('\n')) || (depth > 0 && self.peek() == Some(')')) {
                break;
            }
        }
        Ok(if v.len() == 1 { v.pop().unwrap() } else { Node::Seq(v) })
    }
    fn or(&mut self, depth: u32) -> Res<Node> {
        let mut l = self.and(depth)?;
        loop {
            self.blanks();
            if !self.at("||") {
                return Ok(l);
            }
            self.i += 2;
            l = Node::Or(Box::new(l), Box::new(self.and(depth)?));
        }
    }
    fn and(&mut self, depth: u32) -> Res<Node> {
        let mut l = self.pipe(depth)?;
        loop {
            self.blanks();
            if !self.at("&&") {
                return Ok(l);
            }
            self.i += 2;
            l = Node::And(Box::new(l), Box::new(self.pipe(depth)?));
        }
    }
    fn pipe(&mut self, depth: u32) -> Res<Node> {
        let l = self.command(depth)?;
        self.blanks();
        if self.at("|") && !self.at("||") {
            self.i += 1;
            return Ok(Node::Pipe(Box::new(l), Box::new(self.pipe(depth)?)));
        }
        Ok(l)
    }

    /// Schlüsselwort an der aktuellen Stelle, wenn danach ein Trennzeichen (oder `extra`) steht
    fn keyword(&self, w: &str, extra: &str) -> bool {
        let n = w.len();
        self.i + n <= self.c.len()
            && self.c[self.i..self.i + n].iter().collect::<String>().eq_ignore_ascii_case(w)
            && self.c.get(self.i + n).is_none_or(|c| is_delim(*c) || *c == '\n' || extra.contains(*c))
    }

    fn command(&mut self, depth: u32) -> Res<Node> {
        self.skip();
        if self.peek() == Some('@') {
            self.i += 1;
            return Ok(Node::Quiet(Box::new(self.command(depth)?)));
        }
        let mut redirs = Vec::new();
        while let Some(r) = self.redir()? {
            redirs.push(r);
            self.skip();
        }
        if self.peek() == Some('(') {
            self.i += 1;
            let body = self.seq(depth + 1)?;
            self.i += 1; // „)“, sonst wäre seq mit Fehler zurückgekommen
            loop {
                self.blanks();
                match self.redir()? {
                    Some(r) => redirs.push(r),
                    None => return Ok(Node::Block { body, redirs }),
                }
            }
        }
        if self.keyword("if", "(") {
            self.i += 2;
            return self.wrap(redirs, |p| p.parse_if(depth));
        }
        if self.keyword("for", "") {
            self.i += 3;
            return self.wrap(redirs, |p| p.parse_for(depth));
        }
        if self.keyword("rem", "") {
            // Der Rest der Zeile ist Kommentar, auch „&“ und „|“
            self.to_eol();
            return Ok(Node::Simple { text: "rem".into(), redirs });
        }
        let mut text = String::new();
        let mut quoted = false;
        while let Some(ch) = self.peek() {
            match ch {
                '\n' => break,
                '"' => quoted = !quoted,
                _ if quoted => {}
                '^' => {
                    if let Some(l) = self.escaped() {
                        text.push(l);
                    }
                    continue;
                }
                '&' | '|' => break,
                ')' if depth > 0 => break,
                '<' | '>' => {
                    // Eine einzelne Ziffer direkt davor ist die Nummer des Handles
                    let t: Vec<char> = text.chars().rev().take(2).collect();
                    let digit = t.first().filter(|c| c.is_ascii_digit() && t.get(1).is_none_or(|p| is_delim(*p) || *p == '"'));
                    let fd = digit.map(|d| *d as u8 - b'0');
                    if fd.is_some() {
                        text.pop();
                    }
                    let mut r = self.redir()?.ok_or_else(|| self.unexpected())?;
                    if let Some(fd) = fd {
                        r.fd = fd;
                    }
                    redirs.push(r);
                    continue;
                }
                _ => {}
            }
            text.push(ch);
            self.i += 1;
        }
        if text.trim().is_empty() && redirs.is_empty() {
            return Err(self.unexpected());
        }
        Ok(Node::Simple { text, redirs })
    }
    fn wrap(&mut self, redirs: Vec<Redir>, f: impl FnOnce(&mut Self) -> Res<Node>) -> Res<Node> {
        let n = f(self)?;
        Ok(if redirs.is_empty() { n } else { Node::Block { body: vec![n], redirs } })
    }
    /// `^x`: das Zeichen selbst; am Zeilenende geht die Anweisung in der nächsten Zeile weiter
    fn escaped(&mut self) -> Option<char> {
        self.i += 1;
        if self.peek().is_none() && !self.fill() {
            return None;
        }
        if self.peek() == Some('\n') {
            self.i += 1;
            if matches!(self.peek(), None | Some('\n')) {
                return None;
            }
        }
        let c = self.peek();
        self.i += 1;
        c
    }

    /// Umleitung an der aktuellen Stelle (`<`, `>`, `>>`, `2>&1` …)
    fn redir(&mut self) -> Res<Option<Redir>> {
        let mut fd = None;
        if self.peek().is_some_and(|c| c.is_ascii_digit()) && matches!(self.c.get(self.i + 1), Some('<' | '>')) {
            fd = self.peek().map(|c| c as u8 - b'0');
            self.i += 1;
        }
        let (kind, default) = match self.peek() {
            Some('<') => (RedirKind::In, 0),
            Some('>') if self.at(">>") => (RedirKind::Append, 1),
            Some('>') => (RedirKind::Out, 1),
            _ => return Ok(None),
        };
        self.i += if kind == RedirKind::Append { 2 } else { 1 };
        let fd = fd.unwrap_or(default);
        self.blanks();
        if self.peek() == Some('&') {
            self.i += 1;
            let d = self.peek().filter(|c| c.is_ascii_digit()).ok_or_else(|| self.unexpected())?;
            self.i += 1;
            return Ok(Some(Redir { fd, kind: RedirKind::Dup(d as u8 - b'0'), target: String::new() }));
        }
        let target = self.word("");
        if target.is_empty() {
            return Err(self.unexpected());
        }
        Ok(Some(Redir { fd, kind, target }))
    }
    /// Wort bis zum nächsten Trennzeichen (Anführungszeichen bleiben erhalten)
    fn word(&mut self, stop: &str) -> String {
        let mut out = String::new();
        let mut quoted = false;
        while let Some(c) = self.peek() {
            match c {
                '\n' => break,
                '"' => quoted = !quoted,
                _ if quoted => {}
                '^' => {
                    out.extend(self.escaped());
                    continue;
                }
                '&' | '|' | '<' | '>' | ')' => break,
                c if is_delim(c) || stop.contains(c) => break,
                _ => {}
            }
            out.push(c);
            self.i += 1;
        }
        out
    }

    fn parse_if(&mut self, depth: u32) -> Res<Node> {
        let (mut icase, mut not) = (false, false);
        let first = loop {
            self.skip();
            let w = self.word("");
            match w.to_ascii_lowercase().as_str() {
                "/i" => icase = true,
                "not" => not = true,
                _ => break w,
            }
        };
        let arg = |p: &mut Self| {
            p.skip();
            p.word("")
        };
        let cond = match first.to_ascii_lowercase().as_str() {
            "errorlevel" => Cond::ErrorLevel(arg(self)),
            "exist" => Cond::Exist(arg(self)),
            "defined" => Cond::Defined(arg(self)),
            "cmdextversion" => Cond::ExtVersion(arg(self)),
            _ => {
                self.blanks();
                if self.at("==") {
                    self.i += 2;
                    Cond::Compare(first, "==".into(), arg(self))
                } else {
                    let op = arg(self).to_ascii_uppercase();
                    if !matches!(op.as_str(), "EQU" | "NEQ" | "LSS" | "LEQ" | "GTR" | "GEQ") {
                        return Err(nocta_i18n::tf!(
                            "Syntaxfehler: „{op}“ ist hier kein Vergleich.",
                            "Syntax error: “{op}” is not a comparison here."
                        ));
                    }
                    Cond::Compare(first, op, arg(self))
                }
            }
        };
        self.skip();
        let then = Box::new(self.body(depth)?);
        self.skip();
        let mut other = None;
        if self.keyword("else", "(") {
            self.i += 4;
            self.skip();
            other = Some(Box::new(self.body(depth)?));
        }
        Ok(Node::If { icase, not, cond, then, other })
    }

    fn parse_for(&mut self, depth: u32) -> Res<Node> {
        let mut kind = ForKind::default();
        loop {
            self.skip();
            if self.peek() != Some('/') {
                break;
            }
            let o = self.word("").to_ascii_lowercase();
            match o.as_str() {
                "/d" => kind.dirs = true,
                "/l" => kind.counter = true,
                "/r" | "/f" => {
                    self.skip();
                    let arg = if matches!(self.peek(), Some('%' | '/')) { String::new() } else { self.word("") };
                    if o == "/r" {
                        kind.recurse = Some(arg);
                    } else {
                        kind.lines = Some(arg);
                    }
                }
                _ => return Err(nocta_i18n::tf!("Syntaxfehler: FOR kennt „{o}“ nicht.", "Syntax error: FOR does not know “{o}”.")),
            }
        }
        if self.peek() != Some('%') {
            return Err(self.unexpected());
        }
        self.i += 1;
        let var = self.peek().filter(|c| !c.is_whitespace()).ok_or_else(|| self.unexpected())?;
        self.i += 1;
        self.skip();
        if !self.keyword("in", "(") {
            return Err(self.unexpected());
        }
        self.i += 2;
        self.skip();
        if self.peek() != Some('(') {
            return Err(self.unexpected());
        }
        self.i += 1;
        let mut set = String::new();
        let mut quoted = false;
        loop {
            match self.peek() {
                None if self.fill() => continue,
                None => return Err(self.unexpected()),
                Some('\n') => {
                    quoted = false;
                    set.push(' ');
                }
                Some('"') => {
                    quoted = !quoted;
                    set.push('"');
                }
                Some(')') if !quoted => break,
                Some('^') if !quoted => {
                    set.extend(self.escaped());
                    continue;
                }
                Some(c) => set.push(c),
            }
            self.i += 1;
        }
        self.i += 1;
        self.skip();
        if !self.keyword("do", "(@") {
            return Err(self.unexpected());
        }
        self.i += 2;
        self.skip();
        Ok(Node::For { kind, var, set, body: Box::new(self.body(depth)?) })
    }
}

/// Anweisung wieder als Text, für die Anzeige bei `echo on`
pub fn show(n: &Node) -> String {
    let red = |r: &[Redir]| -> String {
        r.iter()
            .map(|r| match &r.kind {
                RedirKind::In => format!(" {}<{}", r.fd, r.target),
                RedirKind::Out => format!(" {}>{}", r.fd, r.target),
                RedirKind::Append => format!(" {}>>{}", r.fd, r.target),
                RedirKind::Dup(d) => format!(" {}>&{d}", r.fd),
            })
            .collect()
    };
    match n {
        Node::Simple { text, redirs } => format!("{text} {}", red(redirs)).trim_end().to_string() + " ",
        Node::Block { body, redirs } => {
            let b: Vec<String> = body.iter().map(show).collect();
            format!("({}) {}", b.join("\r\n"), red(redirs))
        }
        Node::Seq(v) => v.iter().map(show).collect::<Vec<_>>().join(" & "),
        Node::And(a, b) => format!("{} && {}", show(a), show(b)),
        Node::Or(a, b) => format!("{} || {}", show(a), show(b)),
        Node::Pipe(a, b) => format!("{} | {}", show(a), show(b)),
        Node::If { icase, not, cond, then, other } => {
            let c = match cond {
                Cond::ErrorLevel(x) => format!("errorlevel {x}"),
                Cond::Exist(x) => format!("exist {x}"),
                Cond::Defined(x) => format!("defined {x}"),
                Cond::ExtVersion(x) => format!("cmdextversion {x}"),
                Cond::Compare(a, op, b) => format!("{a} {op} {b}"),
            };
            let e = other.as_ref().map(|o| format!(" else {}", show(o))).unwrap_or_default();
            format!("if {}{}{c} {}{e}", if *icase { "/i " } else { "" }, if *not { "not " } else { "" }, show(then))
        }
        Node::For { kind, var, set, body } => {
            let mut o = String::new();
            if kind.dirs {
                o += "/d ";
            }
            if kind.counter {
                o += "/l ";
            }
            if let Some(r) = &kind.recurse {
                o += &format!("/r {r} ");
            }
            if let Some(l) = &kind.lines {
                o += &format!("/f {l} ");
            }
            format!("for {o}%{var} in ({set}) do {}", show(body))
        }
        Node::Quiet(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Node {
        let mut it = s.split('\n').map(String::from).collect::<Vec<_>>().into_iter();
        let first = it.next().unwrap();
        parse(&first, &mut || it.next()).unwrap().unwrap()
    }
    fn simple(t: &str) -> Node {
        Node::Simple { text: t.into(), redirs: vec![] }
    }

    #[test]
    fn precedence_and_quotes() {
        assert_eq!(
            p("a && b || c & d \"x & y\""),
            Node::Seq(vec![
                Node::Or(Box::new(Node::And(Box::new(simple("a ")), Box::new(simple("b ")))), Box::new(simple("c "))),
                simple("d \"x & y\""),
            ])
        );
        assert_eq!(p("echo a^&b ^\nweiter"), simple("echo a&b weiter"));
    }

    #[test]
    fn redirections() {
        let Node::Simple { text, redirs } = p("prog a2>&1 2>nul >>\"x y.txt\" z") else { panic!() };
        // „a2>“: die 2 gehört zum Wort, nicht zur Umleitung
        assert_eq!(text, "prog a2   z");
        assert_eq!(redirs[0], Redir { fd: 1, kind: RedirKind::Dup(1), target: String::new() });
        assert_eq!(redirs[1], Redir { fd: 2, kind: RedirKind::Out, target: "nul".into() });
        assert_eq!(redirs[2], Redir { fd: 1, kind: RedirKind::Append, target: "\"x y.txt\"".into() });
    }

    #[test]
    fn blocks_and_else() {
        let n = p("if not exist x (\n echo a\n echo b)\n");
        let Node::If { not: true, cond: Cond::Exist(x), then, other: None, .. } = n else { panic!("{n:?}") };
        assert_eq!(x, "x");
        assert_eq!(*then, Node::Block { body: vec![simple("echo a"), simple("echo b")], redirs: vec![] });
        let n = p("if /i \"a b\"==\"A B\" (echo 1) else echo 2 & echo 3");
        let Node::If { icase: true, cond: Cond::Compare(a, _, b), other: Some(o), .. } = n else { panic!() };
        assert_eq!((a.as_str(), b.as_str()), ("\"a b\"", "\"A B\""));
        assert_eq!(*o, Node::Seq(vec![simple("echo 2 "), simple("echo 3")]));
    }

    #[test]
    fn for_loops() {
        let Node::For { kind, var, set, .. } = p("for /f \"tokens=1,2 delims=,\" %a in ('type x ^| sort') do (echo %a)") else { panic!() };
        assert_eq!((kind.lines.as_deref(), var, set.as_str()), (Some("\"tokens=1,2 delims=,\""), 'a', "'type x | sort'"));
    }

    #[test]
    fn errors() {
        assert!(parse("(echo a", &mut || None).is_err());
        assert!(parse("echo a && ", &mut || None).is_err());
        assert_eq!(parse("  ", &mut || None), Ok(None));
    }
}
