//! Bedingungen und formatierte Texte in MSI-Paketen.
//!
//! Quellen: Microsoft-Dokumentation „Conditional Statement Syntax“ und „Formatted“.

/// Womit Bedingungen und Texte rechnen: Eigenschaften, Umgebung, Zustand von Features/Komponenten
pub trait Context {
    /// Wert einer Eigenschaft, leer wenn es sie nicht gibt
    fn property(&self, name: &str) -> String;
    fn env(&self, name: &str) -> String;
    /// Zustand für `&Feature`, `!Feature`, `$Komponente`, `?Komponente` (INSTALLSTATE-Zahl)
    fn state(&self, kind: char, name: &str) -> Option<i32>;
    /// Zielpfad einer Datei (`[#Datei]`)
    fn file_path(&self, key: &str) -> Option<String>;
    /// Zielordner einer Komponente (`[$Komponente]`)
    fn component_dir(&self, key: &str) -> Option<String>;
}

// ---- Bedingungen ----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Int(i64),
    Str(String),
    /// Name mit Vorzeichen: ' ' Eigenschaft, '%' Umgebung, '&' '!' '$' '?' Zustände
    Name(char, String),
    Op(String),
    Open,
    Close,
}

fn lex(s: &str) -> Option<Vec<Tok>> {
    let c: Vec<char> = s.chars().collect();
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() {
        let ch = c[i];
        match ch {
            _ if ch.is_whitespace() => i += 1,
            '(' => {
                out.push(Tok::Open);
                i += 1;
            }
            ')' => {
                out.push(Tok::Close);
                i += 1;
            }
            '"' => {
                let end = (i + 1..c.len()).find(|&k| c[k] == '"')?;
                out.push(Tok::Str(c[i + 1..end].iter().collect()));
                i = end + 1;
            }
            '~' | '=' | '<' | '>' => {
                let mut op = String::new();
                if ch == '~' {
                    op.push('~');
                    i += 1;
                }
                let two: String = c[i..(i + 2).min(c.len())].iter().collect();
                let cmp = ["<>", "<=", ">=", "><", "<<", ">>", "=", "<", ">"].into_iter().find(|o| two.starts_with(o))?;
                i += cmp.len();
                out.push(Tok::Op(op + cmp));
            }
            '%' | '&' | '!' | '$' | '?' => {
                let end = (i + 1..c.len()).find(|&k| !ident(c[k])).unwrap_or(c.len());
                if end == i + 1 {
                    return None;
                }
                out.push(Tok::Name(ch, c[i + 1..end].iter().collect()));
                i = end;
            }
            _ if ch.is_ascii_digit() || ch == '-' => {
                let end = (i + 1..c.len()).find(|&k| !c[k].is_ascii_digit()).unwrap_or(c.len());
                out.push(Tok::Int(c[i..end].iter().collect::<String>().parse().ok()?));
                i = end;
            }
            _ if ident(ch) => {
                let end = (i + 1..c.len()).find(|&k| !ident(c[k])).unwrap_or(c.len());
                out.push(Tok::Name(' ', c[i..end].iter().collect()));
                i = end;
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Operand eines Vergleichs
#[derive(Clone)]
enum Operand {
    Int(i64),
    /// Text in Anführungszeichen: nie als Zahl verglichen
    Quoted(String),
    Text(String),
}

struct Eval<'a> {
    toks: Vec<Tok>,
    at: usize,
    ctx: &'a dyn Context,
}

/// Verknüpfungen nach steigendem Vorrang
const LEVELS: [&str; 5] = ["IMP", "EQV", "XOR", "OR", "AND"];

impl Eval<'_> {
    fn word(&mut self, w: &str) -> bool {
        let hit = matches!(self.toks.get(self.at), Some(Tok::Name(' ', n)) if n.eq_ignore_ascii_case(w));
        self.at += hit as usize;
        hit
    }
    fn level(&mut self, l: usize) -> Option<bool> {
        let Some(op) = LEVELS.get(l) else { return self.not() };
        let mut a = self.level(l + 1)?;
        while self.word(op) {
            let b = self.level(l + 1)?;
            a = match *op {
                "IMP" => !a || b,
                "EQV" => a == b,
                "XOR" => a != b,
                "OR" => a || b,
                _ => a && b,
            };
        }
        Some(a)
    }
    fn not(&mut self) -> Option<bool> {
        if self.word("NOT") {
            return self.not().map(|b| !b);
        }
        if self.toks.get(self.at) == Some(&Tok::Open) {
            self.at += 1;
            let v = self.level(0)?;
            let closed = self.toks.get(self.at) == Some(&Tok::Close);
            self.at += 1;
            return closed.then_some(v);
        }
        let a = self.operand()?;
        let Some(Tok::Op(op)) = self.toks.get(self.at).cloned() else {
            return Some(match a {
                Operand::Int(i) => i != 0,
                Operand::Quoted(s) | Operand::Text(s) => !s.is_empty(),
            });
        };
        self.at += 1;
        let b = self.operand()?;
        Some(compare(&a, &op, &b))
    }
    fn operand(&mut self) -> Option<Operand> {
        let t = self.toks.get(self.at)?.clone();
        self.at += 1;
        Some(match t {
            Tok::Int(i) => Operand::Int(i),
            Tok::Str(s) => Operand::Quoted(s),
            Tok::Name(' ', n) => Operand::Text(self.ctx.property(&n)),
            Tok::Name('%', n) => Operand::Text(self.ctx.env(&n)),
            Tok::Name(k, n) => Operand::Int(self.ctx.state(k, &n)? as i64),
            _ => return None,
        })
    }
}

fn compare(a: &Operand, op: &str, b: &Operand) -> bool {
    let number = |o: &Operand| match o {
        Operand::Int(i) => Some(*i),
        Operand::Text(s) => s.trim().parse::<i64>().ok(),
        Operand::Quoted(_) => None,
    };
    let (fold, op) = op.strip_prefix('~').map_or((false, op), |o| (true, o));
    if let (Some(x), Some(y)) = (number(a), number(b)) {
        return match op {
            "=" => x == y,
            "<>" => x != y,
            "<" => x < y,
            ">" => x > y,
            "<=" => x <= y,
            ">=" => x >= y,
            "><" => x & y != 0,
            "<<" => (x >> 16) & 0xFFFF == y,
            _ => x & 0xFFFF == y,
        };
    }
    // Zahl gegen Text, der keine ist: nur „ungleich“ stimmt
    if matches!(a, Operand::Int(_)) || matches!(b, Operand::Int(_)) {
        return op == "<>";
    }
    let text = |o: &Operand| match o {
        Operand::Int(i) => i.to_string(),
        Operand::Quoted(s) | Operand::Text(s) if fold => s.to_lowercase(),
        Operand::Quoted(s) | Operand::Text(s) => s.clone(),
    };
    let (x, y) = (text(a), text(b));
    match op {
        "=" => x == y,
        "<>" => x != y,
        "<" => x < y,
        ">" => x > y,
        "<=" => x <= y,
        ">=" => x >= y,
        "><" => x.contains(&y),
        "<<" => x.starts_with(&y),
        _ => x.ends_with(&y),
    }
}

/// Bedingung auswerten. Leer gilt als erfüllt; `None` bei einem Syntaxfehler.
pub fn condition(text: &str, ctx: &dyn Context) -> Option<bool> {
    let toks = lex(text)?;
    if toks.is_empty() {
        return Some(true);
    }
    let mut e = Eval { toks, at: 0, ctx };
    let v = e.level(0)?;
    (e.at == e.toks.len()).then_some(v)
}

// ---- Formatierte Texte -----------------------------------------------------------------------

/// `[Eigenschaft]`, `[#Datei]`, `[$Komponente]`, `[%Umgebung]`, `[\x]`, `[~]` und `{…}` einsetzen.
/// `[~]` wird zum Nullzeichen (Trenner in REG_MULTI_SZ).
pub fn format(text: &str, ctx: &dyn Context) -> String {
    let c: Vec<char> = text.chars().collect();
    let mut at = 0;
    render(&c, &mut at, None, ctx).0
}

/// Liefert den Text, ob Verweise vorkamen und ob mindestens einer davon nicht leer war.
fn render(c: &[char], at: &mut usize, until: Option<char>, ctx: &dyn Context) -> (String, bool, bool) {
    let (mut out, mut refs, mut filled) = (String::new(), false, true);
    while *at < c.len() {
        let ch = c[*at];
        if Some(ch) == until {
            break;
        }
        *at += 1;
        match ch {
            '[' => {
                let start = *at;
                if c.get(start) == Some(&'\\') && c.get(start + 2) == Some(&']') {
                    out.push(c[start + 1]);
                    *at += 3;
                    continue;
                }
                let (name, _, _) = render(c, at, Some(']'), ctx);
                if *at >= c.len() {
                    // Klammer ohne Ende: unverändert übernehmen
                    out.push('[');
                    out.push_str(&name);
                    break;
                }
                *at += 1;
                match value(&name, ctx) {
                    Some(v) => {
                        refs = true;
                        filled &= !v.is_empty();
                        out.push_str(&v);
                    }
                    None => {
                        out.push('[');
                        out.push_str(&name);
                        out.push(']');
                    }
                }
            }
            '{' => {
                let (inner, r, f) = render(c, at, Some('}'), ctx);
                let closed = *at < c.len();
                *at += closed as usize;
                // Ein Abschnitt mit leerem Verweis entfällt; ohne Verweis bleiben die Klammern
                if r && !f {
                    continue;
                }
                if !r {
                    out.push('{');
                }
                out.push_str(&inner);
                if !r && closed {
                    out.push('}');
                }
            }
            _ => out.push(ch),
        }
    }
    (out, refs, filled)
}

fn value(name: &str, ctx: &dyn Context) -> Option<String> {
    let mut chars = name.chars();
    let first = chars.next()?;
    let rest = chars.as_str();
    match first {
        '~' if rest.is_empty() => Some("\0".into()),
        '%' => Some(ctx.env(rest)),
        // `[!Datei]` wäre der kurze 8.3-Pfad; Nocta vergibt keine kurzen Namen
        '#' | '!' => Some(ctx.file_path(rest).unwrap_or_default()),
        '$' => Some(ctx.component_dir(rest).unwrap_or_default()),
        _ if name.contains(char::is_whitespace) => None,
        _ => Some(ctx.property(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ctx;
    impl Context for Ctx {
        fn property(&self, n: &str) -> String {
            match n {
                "VersionNT" => "603",
                "REMOVE" => "ALL",
                "Name" => "Fischers Fritz",
                "Zeiger" => "Name",
                _ => "",
            }
            .into()
        }
        fn env(&self, n: &str) -> String {
            if n == "TEMP" {
                "C:\\Temp".into()
            } else {
                String::new()
            }
        }
        fn state(&self, k: char, _: &str) -> Option<i32> {
            Some(if k == '&' { 3 } else { 2 })
        }
        fn file_path(&self, k: &str) -> Option<String> {
            (k == "exe").then(|| "C:\\P\\a.exe".into())
        }
        fn component_dir(&self, _: &str) -> Option<String> {
            Some("C:\\P\\".into())
        }
    }

    #[test]
    fn conditions() {
        let t = |s: &str| condition(s, &Ctx).unwrap_or_else(|| panic!("Syntax: {s}"));
        assert!(t(""));
        assert!(t("VersionNT >= 601 AND NOT Installed"));
        assert!(t("VersionNT > 400 OR (VersionNT = 400 AND ServicePackLevel > 3)"));
        assert!(t("REMOVE=\"ALL\""));
        assert!(t("REMOVE ~= \"all\" AND REMOVE><\"L\""));
        assert!(!t("NOT (REMOVE~=\"ALL\")"));
        assert!(t("Name << \"Fischers\" AND Name >> \"Fritz\""));
        assert!(t("&Main = 3 AND !Main = 2 AND $K<>3"));
        assert!(t("Installed OR REMOVE"));
        // AND bindet stärker als OR
        assert!(t("1 OR 0 AND 0"));
        assert!(t("0 IMP 1") && !t("1 XOR 1"));
        // Zahl gegen Text
        assert!(!t("Name = 5") && t("Name <> 5") && !t("Fehlt > 3"));
        assert!(t("%TEMP"));
        assert_eq!(condition("A AND", &Ctx), None);
        assert_eq!(condition("(A", &Ctx), None);
        assert_eq!(condition("A = \"x", &Ctx), None);
    }

    #[test]
    fn formatted_text() {
        let f = |s: &str| format(s, &Ctx);
        assert_eq!(f("\"[#exe]\" \"%1\""), "\"C:\\P\\a.exe\" \"%1\"");
        assert_eq!(f("[[Zeiger]]!"), "Fischers Fritz!");
        assert_eq!(f("a{ und [Fehlt]}b{ mit [Name]}"), "ab mit Fischers Fritz");
        assert_eq!(f("{nur Klammern}"), "{nur Klammern}");
        assert_eq!(f("[\\[]x[\\]]"), "[x]");
        assert_eq!(f("a[~]b"), "a\0b");
        assert_eq!(f("[%TEMP]\\[$k]"), "C:\\Temp\\C:\\P\\");
        assert_eq!(f("[offen"), "[offen");
        assert_eq!(f("[nicht so]"), "[nicht so]");
    }
}
