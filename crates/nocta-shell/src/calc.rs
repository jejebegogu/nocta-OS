//! Taschenrechner für Insel und Desktop-Widget: deutsche Eingabe (Komma, × ÷ −), Punkt vor
//! Strich, Klammern, Potenz und Prozent wie auf einem Tischrechner („100 + 10 %“ = 110).

/// Eingabe und letztes Ergebnis
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calc {
    pub expr: String,
    /// Nach „=“: Die Eingabe ist ein Ergebnis; eine Ziffer fängt neu an, ein Operator rechnet weiter
    pub done: bool,
    /// Rechnung zum angezeigten Ergebnis („12 × 4“)
    pub last: String,
    pub error: bool,
}

const MAX_LEN: usize = 48;

impl Calc {
    /// Taste: Ziffern, `,` `.` `+ - * / ^ % ( )`, `=` rechnet, `<` löscht ein Zeichen, `c` alles
    pub fn key(&mut self, c: char) {
        self.error = false;
        let c = match c {
            '*' | 'x' | 'X' => '×',
            '/' | ':' => '÷',
            '-' => '−',
            '.' => ',',
            c => c,
        };
        match c {
            'c' | 'C' => *self = Calc::default(),
            '<' => {
                if self.done {
                    *self = Calc::default();
                } else {
                    self.expr.pop();
                }
            }
            '=' => {
                if self.expr.is_empty() || self.done {
                    return;
                }
                match eval(&self.expr) {
                    Some(v) => {
                        self.last = std::mem::replace(&mut self.expr, format(v));
                        self.done = true;
                    }
                    None => self.error = true,
                }
            }
            '0'..='9' | ',' | '(' | ')' | '+' | '−' | '×' | '÷' | '^' | '%' => {
                let operator = matches!(c, '+' | '−' | '×' | '÷' | '^' | '%');
                if self.done {
                    if !operator {
                        self.expr.clear();
                    }
                    self.done = false;
                    self.last.clear();
                }
                if self.expr.chars().count() >= MAX_LEN {
                    return;
                }
                // Zwei Rechenzeichen hintereinander: das neue ersetzt das alte (außer Vorzeichen)
                if matches!(c, '+' | '×' | '÷' | '^') || (c == '−' && self.expr.ends_with(['+', '−'])) {
                    while self.expr.ends_with(['+', '−', '×', '÷', '^']) {
                        self.expr.pop();
                    }
                    if self.expr.is_empty() && c != '−' {
                        return;
                    }
                }
                self.expr.push(c);
            }
            _ => {}
        }
    }

    /// Zwischenergebnis während der Eingabe (nur wenn es etwas zu rechnen gibt)
    pub fn preview(&self) -> Option<String> {
        if self.done || !self.expr.chars().skip(1).any(|c| "+−×÷^%".contains(c)) {
            return None;
        }
        eval(&self.expr).map(format)
    }

    /// Ergebnis zum Kopieren (mit Komma, ohne Tausenderpunkte)
    pub fn result(&self) -> Option<String> {
        if self.done {
            Some(self.expr.clone())
        } else {
            eval(&self.expr).map(format)
        }
    }
}

/// Zahl deutsch schreiben: höchstens 10 geltende Nachkommastellen, sehr große/kleine wissenschaftlich
pub fn format(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    let s = if !(1e-9..1e15).contains(&a) {
        format!("{v:.8e}")
    } else {
        // 12 geltende Stellen: 0,1 + 0,2 ergibt 0,3
        let digits = (11 - a.log10().floor() as i32).clamp(0, 12) as usize;
        let s = format!("{v:.digits$}");
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        }
    };
    s.replace('.', ",").replace('-', "−")
}

/// Ausdruck ausrechnen; `None` bei Tippfehler oder Division durch null
pub fn eval(s: &str) -> Option<f64> {
    let mut p = Parser { s: s.chars().filter(|c| !c.is_whitespace()).collect(), i: 0, depth: 0 };
    let v = p.sum()?;
    (p.i == p.s.len() && v.is_finite()).then_some(v)
}

struct Parser {
    s: Vec<char>,
    i: usize,
    depth: u32,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, set: &[char]) -> Option<char> {
        let c = self.peek().filter(|c| set.contains(c))?;
        self.i += 1;
        Some(c)
    }

    fn sum(&mut self) -> Option<f64> {
        let mut a = self.product()?.0;
        while let Some(op) = self.eat(&['+', '−', '-']) {
            let (b, percent) = self.product()?;
            // „a + b %“ meint b Prozent von a
            let b = if percent { a * b } else { b };
            a = if op == '+' { a + b } else { a - b };
        }
        Some(a)
    }

    /// Wert und ob er nur aus „x %“ besteht
    fn product(&mut self) -> Option<(f64, bool)> {
        let (mut a, mut percent) = self.power()?;
        while let Some(op) = self.eat(&['×', '*', '÷', '/']) {
            let (b, _) = self.power()?;
            percent = false;
            a = if matches!(op, '×' | '*') {
                a * b
            } else if b == 0.0 {
                return None;
            } else {
                a / b
            };
        }
        Some((a, percent))
    }

    fn power(&mut self) -> Option<(f64, bool)> {
        if self.eat(&['−', '-']).is_some() {
            return self.power().map(|(v, p)| (-v, p));
        }
        let mut a = self.atom()?;
        let mut percent = false;
        while self.eat(&['%']).is_some() {
            a /= 100.0;
            percent = true;
        }
        if self.eat(&['^']).is_some() {
            return Some((a.powf(self.power()?.0), false));
        }
        Some((a, percent))
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat(&['(']).is_some() {
            self.depth += 1;
            if self.depth > 40 {
                return None;
            }
            let v = self.sum()?;
            // Offene Klammer am Ende gilt als geschlossen
            if self.eat(&[')']).is_none() && self.i < self.s.len() {
                return None;
            }
            self.depth -= 1;
            return Some(v);
        }
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == ',' || c == '.') {
            self.i += 1;
        }
        let t: String = self.s[start..self.i].iter().map(|c| if *c == ',' { '.' } else { *c }).collect();
        // Ergebnis in wissenschaftlicher Schreibweise weiterverwenden („1,5e20“)
        if self.peek() == Some('e') {
            let mut j = self.i + 1;
            let neg = self.s.get(j).is_some_and(|c| matches!(c, '−' | '-'));
            j += neg as usize;
            let k = j;
            while self.s.get(j).is_some_and(|c| c.is_ascii_digit()) {
                j += 1;
            }
            let e: i32 = self.s[k..j].iter().collect::<String>().parse().ok()?;
            self.i = j;
            return Some(t.parse::<f64>().ok()? * 10f64.powi(if neg { -e } else { e }));
        }
        t.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> Calc {
        let mut c = Calc::default();
        s.chars().for_each(|k| c.key(k));
        c
    }

    #[test]
    fn precedence_decimals_and_percent() {
        assert_eq!(typed("2+3*4=").expr, "14");
        assert_eq!(typed("(2+3)*4=").expr, "20");
        assert_eq!(typed("0,1+0,2=").expr, "0,3");
        assert_eq!(typed("100+10%=").expr, "110");
        assert_eq!(typed("200*10%=").expr, "20");
        assert_eq!(typed("2^3^2=").expr, "512");
        assert_eq!(typed("10/4=").expr, "2,5");
        assert_eq!(typed("2*-3=").expr, "−6");
        assert_eq!(typed("1/3=").expr, "0,333333333333");
        assert_eq!(typed("123456789012*1=").expr, "123456789012");
    }

    #[test]
    fn errors_do_not_crash_and_keep_input() {
        for s in ["1/0=", "(=", "5+=", ",=", "1,2,3=", "()="] {
            let c = typed(s);
            assert!(c.error, "{s}");
            assert!(!c.done && !c.expr.is_empty(), "{s}");
        }
        assert_eq!(eval(&"(".repeat(500)), None);
    }

    #[test]
    fn continues_from_result_or_starts_over() {
        assert_eq!(typed("6*7=+8=").expr, "50");
        assert_eq!(typed("6*7=5").expr, "5");
        assert_eq!(typed("5+*3").expr, "5×3");
        assert_eq!(typed("5--3").expr, "5−3");
        assert_eq!(typed("12<3").expr, "13");
        assert_eq!(typed("9999999999*9999999999*9999999999=*1=").expr, typed("9999999999*9999999999*9999999999=").expr);
    }

    #[test]
    fn preview_only_with_an_operator() {
        assert_eq!(typed("42").preview(), None);
        assert_eq!(typed("-42").preview(), None);
        assert_eq!(typed("40+2").preview(), Some("42".into()));
        assert_eq!(typed("40+").preview(), None);
    }
}
