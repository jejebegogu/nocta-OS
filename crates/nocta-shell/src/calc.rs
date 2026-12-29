//! Taschenrechner für Insel und Desktop-Widget: deutsche Eingabe (Komma, × ÷ −), Punkt vor
//! Strich, Klammern und Prozent wie auf einem Tischrechner („100 + 10 %“ = 110). Der ausklappbare
//! Mathe-Teil bringt Hochzahlen, Wurzeln, Fakultät, Winkelfunktionen und Logarithmen.
//!
//! Ganze Zahlen rechnet er genau: 2¹²⁸ hat 39 richtige Stellen statt der 16 einer Gleitkommazahl.

use num_bigint::BigInt;
use num_traits::{One, Signed, ToPrimitive, Zero};

/// Tasten ohne eigenes Schriftzeichen
pub const SIN: char = '\u{E001}';
pub const COS: char = '\u{E002}';
pub const TAN: char = '\u{E003}';
pub const LN: char = '\u{E004}';
pub const LOG: char = '\u{E005}';
/// 1/x: Kehrwert der ganzen Eingabe
pub const INVERSE: char = '\u{E006}';

const NAMES: [(char, &str); 5] = [(SIN, "sin("), (COS, "cos("), (TAN, "tan("), (LN, "ln("), (LOG, "log(")];

/// Eingabe und letztes Ergebnis
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calc {
    pub expr: String,
    /// Nach „=“: Die Eingabe ist ein Ergebnis; eine Ziffer fängt neu an, ein Operator rechnet weiter
    pub done: bool,
    /// Rechnung zum angezeigten Ergebnis („12 × 4“)
    pub last: String,
    pub error: bool,
    /// Winkel im Bogenmaß statt in Grad
    pub rad: bool,
}

/// So viel lässt sich eintippen; ein Ergebnis darf länger sein (siehe [`MAX_BITS`])
const MAX_LEN: usize = 400;
/// Genau gerechnet wird bis hier (gut 300 Stellen, so weit reichen auch Gleitkommazahlen)
const MAX_BITS: u64 = 1023;

impl Calc {
    /// Taste: Ziffern, `,` `.` `+ - * / ^ % ( ) ² ³ √ ∛ ! π`, die Funktionen oben, `=` rechnet,
    /// `<` löscht ein Zeichen, `c` alles
    pub fn key(&mut self, c: char) {
        self.error = false;
        let c = match c {
            '*' | 'x' | 'X' => '×',
            '/' | ':' => '÷',
            '-' => '−',
            '.' => ',',
            '⌫' => '<',
            c => c,
        };
        match c {
            'c' | 'C' => *self = Calc { rad: self.rad, ..Calc::default() },
            '<' => {
                if self.done {
                    *self = Calc { rad: self.rad, ..Calc::default() };
                } else if let Some((_, n)) = NAMES.iter().find(|(_, n)| self.expr.ends_with(n)) {
                    self.expr.truncate(self.expr.len() - n.len());
                } else {
                    self.expr.pop();
                }
            }
            '=' => {
                if self.expr.is_empty() || self.done {
                    return;
                }
                match eval(&self.expr, self.rad) {
                    Some(v) => {
                        self.last = std::mem::replace(&mut self.expr, v.text());
                        self.done = true;
                    }
                    None => self.error = true,
                }
            }
            SIN | COS | TAN | LN | LOG | '√' | '∛' => {
                let name = NAMES.iter().find(|(k, _)| *k == c).map_or(c.to_string(), |(_, n)| n.to_string());
                if self.done {
                    // Auf das Ergebnis angewandt: 4761 → √(4761)
                    let open = if name.ends_with('(') { "" } else { "(" };
                    self.expr = format!("{name}{open}{})", self.expr);
                    self.go_on();
                } else if self.room() {
                    self.expr.push_str(&name);
                }
            }
            INVERSE => {
                let whole = eval(&self.expr, self.rad).is_some();
                self.go_on();
                if whole {
                    self.expr = format!("1÷({})", self.expr);
                } else if self.room() {
                    self.expr.push_str("1÷");
                }
            }
            '0'..='9' | ',' | '(' | ')' | 'π' | '+' | '−' | '×' | '÷' | '^' | '%' | '²' | '³' | '!' => {
                let after = matches!(c, '^' | '²' | '³' | '!');
                if self.done {
                    if !after && !matches!(c, '+' | '−' | '×' | '÷' | '%') {
                        self.expr.clear();
                    } else if after && self.expr.contains(['−', 'e']) {
                        // Sonst gälte die Hochzahl nur dem Betrag: (−5)² statt −5²
                        self.expr = format!("({})", self.expr);
                    }
                    self.go_on();
                }
                if !self.room() {
                    return;
                }
                // Zwei Rechenzeichen hintereinander: das neue ersetzt das alte (außer Vorzeichen)
                if matches!(c, '+' | '×' | '÷') || after || (c == '−' && self.expr.ends_with(['+', '−'])) {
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

    /// Mit dem Ergebnis weiterrechnen
    fn go_on(&mut self) {
        self.done = false;
        self.last.clear();
    }

    fn room(&self) -> bool {
        self.expr.chars().count() < MAX_LEN
    }

    /// Zwischenergebnis während der Eingabe (nur wenn es etwas zu rechnen gibt)
    pub fn preview(&self) -> Option<Value> {
        let e = self.expr.strip_prefix('−').unwrap_or(&self.expr);
        if self.done || !e.chars().any(|c| "+−×÷^%²³√∛!".contains(c) || c.is_alphabetic()) {
            return None;
        }
        eval(&self.expr, self.rad)
    }

    /// Ergebnis zum Kopieren (mit Komma, ohne Tausenderpunkte)
    pub fn result(&self) -> Option<String> {
        if self.done {
            Some(self.expr.clone())
        } else {
            eval(&self.expr, self.rad).map(|v| v.text())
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

/// Eingabe oder Ergebnis, wie man es auf Papier schreibt: `2^128` als 2¹²⁸, `1,5e20` als 1,5·10²⁰
pub fn pretty(s: &str) -> String {
    const UP: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '∛' {
            // Fehlt in Inter; der Malpunkt davor, damit 2∛8 nicht wie 2³ aussieht
            let glued = i > 0 && (c[i - 1].is_alphanumeric() || "²³)!%".contains(c[i - 1]));
            out.push_str(if glued { "·³√" } else { "³√" });
            i += 1;
            continue;
        }
        let sci = c[i] == 'e' && i > 0 && c[i - 1].is_ascii_digit();
        if c[i] != '^' && !sci {
            out.push(if c[i] == ',' && !nocta_i18n::german() { '.' } else { c[i] });
            i += 1;
            continue;
        }
        let from = i + 1 + c.get(i + 1).is_some_and(|x| *x == '−') as usize;
        let to = from + c[from.min(c.len())..].iter().take_while(|x| x.is_ascii_digit()).count();
        out.push_str(if sci { "·10" } else { "" });
        // Kommazahlen, Klammern und noch leere Hochzahlen behalten das Dach
        if to == from || c.get(to).is_some_and(|x| *x == ',') {
            out.push('^');
            i += 1;
            continue;
        }
        if from > i + 1 {
            out.push('⁻');
        }
        out.extend(c[from..to].iter().filter_map(|d| Some(UP[d.to_digit(10)? as usize])));
        i = to;
    }
    out
}

/// Zahl, bei ganzen Zahlen dazu der genaue Wert
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    f: f64,
    int: Option<BigInt>,
}

impl Value {
    fn real(f: f64) -> Value {
        Value { f, int: None }
    }
    fn whole(i: BigInt) -> Value {
        Value { f: i.to_f64().unwrap_or(f64::INFINITY), int: Some(i).filter(|i| i.bits() <= MAX_BITS) }
    }
    /// Genau rechnen, wenn beide ganz sind, sonst mit Gleitkomma
    fn with(&self, o: &Value, exact: impl Fn(&BigInt, &BigInt) -> Option<BigInt>, real: impl Fn(f64, f64) -> f64) -> Value {
        let i = self.int.as_ref().zip(o.int.as_ref()).and_then(|(a, b)| exact(a, b));
        i.map_or_else(|| Value::real(real(self.f, o.f)), Value::whole)
    }

    fn pow(&self, e: &Value) -> Value {
        let exact = |a: &BigInt, e: &BigInt| {
            let e = e.to_u32()?;
            let small = a.abs() <= BigInt::one() || a.bits().saturating_sub(1) * e as u64 <= MAX_BITS;
            small.then(|| a.pow(if a.abs() <= BigInt::one() { e % 2 + 2 * (e > 1) as u32 } else { e }))
        };
        self.with(e, exact, f64::powf)
    }

    fn root(&self, n: u32) -> Option<Value> {
        if n == 2 && self.f < 0.0 {
            return None;
        }
        if let Some(i) = &self.int {
            let r = i.nth_root(n);
            if r.pow(n) == *i {
                return Some(Value::whole(r));
            }
        }
        Some(Value::real(if n == 2 { self.f.sqrt() } else { self.f.cbrt() }))
    }

    fn factorial(&self) -> Option<Value> {
        // 170! ist die letzte, die noch in den Zahlenbereich passt
        let Some(i) = &self.int else {
            let v = gamma(self.f + 1.0);
            return (self.f < 171.0 && v.is_finite()).then(|| Value::real(v));
        };
        let n = i.to_u32().filter(|n| *n <= 170)?;
        Some(Value::whole((1..=n).fold(BigInt::one(), |a, b| a * b)))
    }

    /// Als Text mit allen Stellen, zum Weiterrechnen und Kopieren
    pub fn text(&self) -> String {
        self.int.as_ref().map_or_else(|| format(self.f), |i| i.to_string().replace('-', "−"))
    }
    /// Kurz für schmale Stellen
    pub fn short(&self) -> String {
        format!("{:.8e}", self.f).replace('.', ",").replace('-', "−")
    }
}

/// Γ(x) nach Lanczos (g = 7, neun Glieder), auf etwa 14 Stellen genau
fn gamma(x: f64) -> f64 {
    const C: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    use std::f64::consts::PI;
    if x < 0.5 {
        return PI / ((PI * x).sin() * gamma(1.0 - x));
    }
    let x = x - 1.0;
    let a = C.iter().enumerate().skip(1).fold(C[0], |a, (i, c)| a + c / (x + i as f64));
    let t = x + 7.5;
    // Die Potenz geteilt, sonst läuft sie kurz vor 170! über
    let p = t.powf((x + 0.5) / 2.0);
    (2.0 * PI).sqrt() * p * (-t).exp() * p * a
}

/// Ausdruck ausrechnen; `None` bei Tippfehler, Division durch null oder zu großen Zahlen
pub fn eval(s: &str, rad: bool) -> Option<Value> {
    let mut p = Parser { s: s.chars().filter(|c| !c.is_whitespace()).collect(), i: 0, depth: 0, rad };
    let v = p.sum()?;
    (p.i == p.s.len() && v.f.is_finite()).then_some(v)
}

struct Parser {
    s: Vec<char>,
    i: usize,
    depth: u32,
    rad: bool,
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

    fn sum(&mut self) -> Option<Value> {
        let mut a = self.product()?.0;
        while let Some(op) = self.eat(&['+', '−', '-']) {
            let (b, percent) = self.product()?;
            // „a + b %“ meint b Prozent von a
            let b = if percent { Value::real(a.f * b.f) } else { b };
            a = if op == '+' { a.with(&b, |a, b| Some(a + b), |a, b| a + b) } else { a.with(&b, |a, b| Some(a - b), |a, b| a - b) };
        }
        Some(a)
    }

    /// Wert und ob er nur aus „x %“ besteht
    fn product(&mut self) -> Option<(Value, bool)> {
        let (mut a, mut percent) = self.power()?;
        loop {
            // „2π“, „3(4+1)“ und „2√9“ sind Malnehmen ohne Zeichen
            let bare = self.peek().is_some_and(|c| matches!(c, '(' | '√' | '∛') || c.is_alphanumeric());
            let Some(op) = self.eat(&['×', '*', '÷', '/']).or(bare.then_some('×')) else { break };
            let (b, _) = self.power()?;
            percent = false;
            a = if matches!(op, '×' | '*') {
                a.with(&b, |a, b| Some(a * b), |a, b| a * b)
            } else if b.f == 0.0 {
                return None;
            } else {
                a.with(&b, |a, b| (a % b).is_zero().then(|| a / b), |a, b| a / b)
            };
            if !a.f.is_finite() {
                return None;
            }
        }
        Some((a, percent))
    }

    fn power(&mut self) -> Option<(Value, bool)> {
        self.depth += 1;
        if self.depth > 80 {
            return None;
        }
        let v = self.power_inner();
        self.depth -= 1;
        v
    }

    fn power_inner(&mut self) -> Option<(Value, bool)> {
        if self.eat(&['−', '-']).is_some() {
            return self.power().map(|(v, p)| (Value { f: -v.f, int: v.int.map(|i| -i) }, p));
        }
        let mut a = self.atom()?;
        let mut percent = false;
        while let Some(c) = self.eat(&['%', '²', '³', '!']) {
            percent = c == '%';
            a = match c {
                '%' => Value::real(a.f / 100.0),
                '!' => a.factorial()?,
                _ => a.pow(&Value::whole(if c == '²' { 2 } else { 3 }.into())),
            };
        }
        if self.eat(&['^']).is_some() {
            let v = a.pow(&self.power()?.0);
            return v.f.is_finite().then_some((v, false));
        }
        a.f.is_finite().then_some((a, percent))
    }

    fn atom(&mut self) -> Option<Value> {
        if let Some(c) = self.eat(&['√', '∛']) {
            self.depth += 1;
            let v = (self.depth <= 80).then(|| self.atom())??;
            self.depth -= 1;
            return v.root(if c == '√' { 2 } else { 3 });
        }
        if self.eat(&['π']).is_some() {
            return Some(Value::real(std::f64::consts::PI));
        }
        if self.peek().is_some_and(|c| c.is_ascii_lowercase()) {
            let start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_lowercase()) {
                self.i += 1;
            }
            let name: String = self.s[start..self.i].iter().collect();
            return (self.peek() == Some('(')).then(|| self.atom())?.and_then(|v| function(&name, v.f, self.rad));
        }
        if self.eat(&['(']).is_some() {
            let v = self.sum()?;
            // Offene Klammer am Ende gilt als geschlossen
            if self.eat(&[')']).is_none() && self.i < self.s.len() {
                return None;
            }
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
            return Some(Value::real(t.parse::<f64>().ok()? * 10f64.powi(if neg { -e } else { e })));
        }
        if !t.contains('.') {
            return t.parse().ok().map(Value::whole);
        }
        t.parse().ok().map(Value::real)
    }
}

fn function(name: &str, x: f64, rad: bool) -> Option<Value> {
    let angle = if rad { x } else { (x % 360.0).to_radians() };
    // sin 180° ist null und nicht 0,00000000000000012
    let clean = |v: f64| if v.abs() < 1e-14 { 0.0 } else { v };
    let v = match name {
        "sin" => clean(angle.sin()),
        "cos" => clean(angle.cos()),
        // tan 90° gibt es nicht
        "tan" if clean(angle.cos()) == 0.0 => return None,
        "tan" => clean(angle.tan()),
        "ln" if x > 0.0 => x.ln(),
        "log" if x > 0.0 => x.log10(),
        _ => return None,
    };
    Some(Value::real(v))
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
    fn factorial_of_fractions_uses_gamma() {
        let near = |s: &str, want: f64| {
            let v = eval(s, true).unwrap_or_else(|| panic!("{s}")).f;
            assert!((v / want - 1.0).abs() < 1e-12, "{s} = {v}");
        };
        near("π!", 7.188_082_728_976_031);
        near("0,5!", std::f64::consts::PI.sqrt() / 2.0);
        near("(−0,5)!", std::f64::consts::PI.sqrt());
        near("(−1,5)!", -2.0 * std::f64::consts::PI.sqrt());
        near("170,5!", 9.483_367_566_824_795e307);
        assert_eq!(eval("20!", true).unwrap().text(), "2432902008176640000", "ganze Zahlen bleiben genau");
        assert!(eval("(−3)!", true).is_none() && eval("171!", true).is_none() && eval("171,5!", true).is_none());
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
        assert_eq!(eval(&"(".repeat(500), false), None);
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
        assert_eq!(typed("40+2").preview(), Some(Value::whole(42.into())));
        assert_eq!(typed("40+").preview(), None);
    }

    fn math(s: &str) -> String {
        eval(s, false).map_or("–".into(), |v| v.text())
    }

    #[test]
    fn powers_are_exact_with_all_digits() {
        assert_eq!(typed("2^128=").expr, "340282366920938463463374607431768211456");
        assert_eq!(typed("2^128=-1=").expr, "340282366920938463463374607431768211455");
        assert_eq!(math("2^128÷2^126"), "4");
        assert_eq!(math("√(2^128)"), "18446744073709551616");
        assert_eq!(math("30!÷28!"), "870");
        assert_eq!(math("2^−1"), "0,5");
        assert_eq!(math("9^0,5"), "3");
        assert_eq!((math("(−1)^999999999").as_str(), math("(−1)^4").as_str(), math("0^0").as_str()), ("−1", "1", "1"));
        assert_eq!(math("1^999999999"), "1");
        assert_eq!(math("9^999999999"), "–", "zu groß, und zwar sofort");
        assert_eq!(math("9999999999²"), "99999999980000000001");
        assert_eq!(math("171!"), "–");
    }

    #[test]
    fn squares_roots_and_functions() {
        for (s, v) in [
            ("5²", "25"),
            ("−5²", "−25"),
            ("(−5)²", "25"),
            ("2³+1", "9"),
            ("√4761", "69"),
            ("√2", "1,41421356237"),
            ("∛27", "3"),
            ("∛(−8)", "−2"),
            ("√√16", "2"),
            ("2√9", "6"),
            ("2π", "6,28318530718"),
            ("3(4+1)", "15"),
            ("5!", "120"),
            ("sin(30)", "0,5"),
            ("sin(180)", "0"),
            ("cos(90)", "0"),
            ("tan(45)", "1"),
            ("log(1000)", "3"),
            ("ln(1)", "0"),
            ("2sin(30", "1"),
        ] {
            assert_eq!(math(s), v, "{s}");
        }
        for s in ["√(−1)", "tan(90)", "ln(0)", "1÷ln(0)", "(−3)!", "√", "sin(", "foo(1)", "²"] {
            assert_eq!(math(s), "–", "{s}");
        }
        assert_eq!(eval("sin(π÷2)", true).unwrap().text(), "1");
        assert_eq!(eval(&"√".repeat(400), false), None);
        assert_eq!(eval(&"−".repeat(400), false), None);
    }

    #[test]
    fn math_keys_build_on_the_result() {
        assert_eq!(typed("69*69=√").expr, "√(4761)");
        assert_eq!(typed("69*69=√=").expr, "69");
        assert_eq!(typed("2-7=²=").expr, "25");
        assert_eq!(typed("²").expr, "", "ohne Zahl davor passiert nichts");
        assert_eq!(typed("5+²").expr, "5²");
        assert_eq!(typed(&format!("4{INVERSE}=")).expr, "0,25");
        assert_eq!(typed(&format!("2+{INVERSE}4=")).expr, "2,25");
        assert_eq!(typed(&format!("2+{SIN}<")).expr, "2+", "der Name geht am Stück weg");
        assert_eq!(typed("12⌫").expr, "1", "Rücktaste der Tastatur");
        assert_eq!(typed("√9").preview().unwrap().text(), "3");
    }

    #[test]
    fn written_like_on_paper() {
        assert_eq!(pretty("2^128"), "2¹²⁸");
        assert_eq!(pretty("2^−3+1"), "2⁻³+1");
        assert_eq!(pretty("2^"), "2^");
        assert_eq!(pretty("2^0,5"), "2^0,5");
        assert_eq!(pretty("2^(1+1)"), "2^(1+1)");
        assert_eq!(pretty("1,5e−20×2"), "1,5·10⁻²⁰×2");
        assert_eq!(pretty("2+∛8"), "2+³√8");
        assert_eq!(pretty("2∛8"), "2·³√8");
        assert_eq!(pretty("sin(30)"), "sin(30)");
    }
}
