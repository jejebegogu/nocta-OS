//! XPath 1.0 über [`Tree`].
//!
//! Quelle: W3C „XML Path Language (XPath) Version 1.0“. Variablen, die Achse `namespace` und
//! die Funktionen aus „XSL Transformations (XSLT) Version 1.0“ gibt es nur innerhalb einer Umwandlung ([`World`]);
//! sonst sind sie ein Fehler, nie ein leeres Ergebnis.

use super::super::xmllite::{is_name, is_name_start};
use super::tree::{Id, Kind, Tree, ROOT};
use std::borrow::Cow;
use std::collections::HashMap;

/// Präfix und Adresse aus der Eigenschaft SelectionNamespaces
pub type Spaces = [(String, String)];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Union,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Axis {
    Child,
    Descendant,
    DescendantOrSelf,
    Parent,
    Ancestor,
    AncestorOrSelf,
    Following,
    Preceding,
    FollowingSibling,
    PrecedingSibling,
    Attribute,
    Namespace,
    This,
}
impl Axis {
    /// Zählt `position()` hier rückwärts?
    fn backwards(self) -> bool {
        matches!(self, Axis::Ancestor | Axis::AncestorOrSelf | Axis::Preceding | Axis::PrecedingSibling)
    }
}
#[derive(Debug)]
pub enum Test {
    /// `*`
    Any,
    /// `p:*`
    Space(String),
    Name(String, String),
    Node,
    Text,
    Comment,
    Instruction(Option<String>),
}
#[derive(Debug)]
pub struct Step {
    axis: Axis,
    test: Test,
    conditions: Vec<Expr>,
}
#[derive(Debug)]
pub enum Expr {
    Variable(String),
    Number(f64),
    Text(String),
    Negative(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Filter(Box<Expr>, Vec<Expr>),
    /// Beginn: die Wurzel, ein anderer Ausdruck oder der Knoten, von dem es ausgeht
    Path(Start, Vec<Step>),
}
#[derive(Debug)]
pub enum Start {
    Root,
    Here,
    Of(Box<Expr>),
}

// ---- Zerlegen ------------------------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug)]
enum Token {
    Number(f64),
    Text(String),
    /// Name, auch mit Präfix, `*` oder `p:*`
    Name(String),
    Sign(&'static str),
}
fn tokens(s: &str) -> Option<Vec<Token>> {
    const SIGNS: [&str; 22] =
        ["//", "::", "..", "!=", "<=", ">=", "/", "(", ")", "[", "]", ".", "@", ",", "|", "+", "-", "=", "<", ">", "*", "$"];
    let c: Vec<char> = s.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    while i < c.len() {
        let rest = &c[i..];
        let run = |from: usize, f: fn(char) -> bool| from + rest[from..].iter().take_while(|&&c| f(c)).count();
        let digit = |k: usize| rest.get(k).is_some_and(char::is_ascii_digit);
        if rest[0].is_whitespace() {
            i += 1;
        } else if digit(0) || rest[0] == '.' && digit(1) {
            let mut n = run(0, |c| c.is_ascii_digit());
            if rest.get(n) == Some(&'.') {
                n = run(n + 1, |c| c.is_ascii_digit());
            }
            out.push(Token::Number(rest[..n].iter().collect::<String>().parse().ok()?));
            i += n;
        } else if matches!(rest[0], '"' | '\'') {
            let n = rest[1..].iter().position(|c| *c == rest[0])?;
            out.push(Token::Text(rest[1..=n].iter().collect()));
            i += n + 2;
        } else if is_name_start(rest[0]) && rest[0] != ':' {
            let part = |c: char| is_name(c) && c != ':';
            let mut n = run(0, part);
            // „p:name“ und „p:*“, aber nicht „achse::“
            if rest.get(n) == Some(&':') {
                match rest.get(n + 1) {
                    Some('*') => n += 2,
                    Some(&c) if is_name_start(c) && c != ':' => n = run(n + 1, part),
                    _ => {}
                }
            }
            out.push(Token::Name(rest[..n].iter().collect()));
            i += n;
        } else {
            let sign = SIGNS.iter().find(|s| s.chars().enumerate().all(|(k, x)| rest.get(k) == Some(&x)))?;
            out.push(Token::Sign(sign));
            i += sign.len();
        }
    }
    Some(out)
}

struct Reader<'a> {
    all: Vec<Token>,
    at: usize,
    spaces: &'a Spaces,
    depth: u32,
    /// Teil einer Umwandlung: Variablen und Funktionen von XSLT sind erlaubt
    style: bool,
}
impl Reader<'_> {
    fn peek(&self) -> Option<&Token> {
        self.all.get(self.at)
    }
    fn is(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Token::Sign(x)) if *x == s)
    }
    fn after(&self, s: &str) -> bool {
        matches!(self.all.get(self.at + 1), Some(Token::Sign(x)) if *x == s)
    }
    fn take(&mut self, s: &str) -> bool {
        let hit = self.is(s);
        self.at += hit as usize;
        hit
    }
    fn need(&mut self, s: &str) -> Option<()> {
        self.take(s).then_some(())
    }
    /// Verknüpfung an dieser Stelle samt Rang. Wo sie stehen darf, sind `and`, `or`, `div`, `mod` und `*` keine Namen
    /// (XPath 1.0, 3.7); gerufen wird nur dort.
    fn operator(&self) -> Option<(Op, u8)> {
        Some(match self.peek()? {
            Token::Name(n) => match n.as_str() {
                "or" => (Op::Or, 1),
                "and" => (Op::And, 2),
                "div" => (Op::Div, 6),
                "mod" => (Op::Mod, 6),
                _ => return None,
            },
            Token::Sign(s) => match *s {
                "=" => (Op::Eq, 3),
                "!=" => (Op::Ne, 3),
                "<" => (Op::Lt, 4),
                "<=" => (Op::Le, 4),
                ">" => (Op::Gt, 4),
                ">=" => (Op::Ge, 4),
                "+" => (Op::Add, 5),
                "-" => (Op::Sub, 5),
                "*" => (Op::Mul, 6),
                "|" => (Op::Union, 8),
                _ => return None,
            },
            _ => return None,
        })
    }
    fn expr(&mut self, least: u8) -> Option<Expr> {
        self.depth += 1;
        if self.depth > 200 {
            return None; // Schutz vor tausendfach verschachtelten Klammern
        }
        let mut left = if self.take("-") { Expr::Negative(Box::new(self.expr(7)?)) } else { self.path()? };
        while let Some((op, rank)) = self.operator().filter(|o| o.1 >= least) {
            self.at += 1;
            let right = self.expr(rank + 1)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        self.depth -= 1;
        Some(left)
    }
    fn conditions(&mut self) -> Option<Vec<Expr>> {
        let mut all = Vec::new();
        while self.take("[") {
            all.push(self.expr(0)?);
            self.need("]")?;
        }
        Some(all)
    }
    fn path(&mut self) -> Option<Expr> {
        const KINDS: [&str; 4] = ["node", "text", "comment", "processing-instruction"];
        let call = matches!(self.peek(), Some(Token::Name(n)) if !KINDS.contains(&n.as_str())) && self.after("(");
        let mut steps = Vec::new();
        let start = if call || self.is("(") || matches!(self.peek(), Some(Token::Number(_) | Token::Text(_) | Token::Sign("$"))) {
            let first = self.primary()?;
            let conditions = self.conditions()?;
            let first = if conditions.is_empty() { first } else { Expr::Filter(Box::new(first), conditions) };
            if !self.is("/") && !self.is("//") {
                return Some(first);
            }
            Start::Of(Box::new(first))
        } else if self.is("/") || self.is("//") {
            let alone = self.is("/") && !self.step_follows(self.at + 1);
            if alone {
                self.at += 1;
                return Some(Expr::Path(Start::Root, steps));
            }
            Start::Root
        } else {
            steps.push(self.step()?);
            Start::Here
        };
        loop {
            if self.take("//") {
                steps.push(Step { axis: Axis::DescendantOrSelf, test: Test::Node, conditions: Vec::new() });
            } else if !self.take("/") {
                return Some(Expr::Path(start, steps));
            }
            steps.push(self.step()?);
        }
    }
    fn step_follows(&self, at: usize) -> bool {
        matches!(self.all.get(at), Some(Token::Name(_) | Token::Sign("." | ".." | "@" | "*")))
    }
    fn primary(&mut self) -> Option<Expr> {
        let t = self.peek()?.clone();
        self.at += 1;
        Some(match t {
            Token::Number(n) => Expr::Number(n),
            Token::Text(s) => Expr::Text(s),
            Token::Sign("$") if self.style => {
                let Some(Token::Name(name)) = self.peek().cloned() else { return None };
                self.at += 1;
                Expr::Variable(expanded(&name, self.spaces)?)
            }
            Token::Sign("(") => {
                let e = self.expr(0)?;
                self.need(")")?;
                e
            }
            Token::Name(name) => {
                self.need("(")?;
                let mut args = Vec::new();
                if !self.take(")") {
                    loop {
                        args.push(self.expr(0)?);
                        if self.take(")") {
                            break;
                        }
                        self.need(",")?;
                    }
                }
                // Anzahl gleich prüfen: Der Fehler gehört zum Ausdruck, nicht zu einem bestimmten Knoten
                let name = expanded(&name, self.spaces)?;
                let (least, most) = arity(&name).or_else(|| style_arity(&name).filter(|_| self.style))?;
                (least..=most).contains(&args.len()).then_some(())?;
                Expr::Call(name, args)
            }
            _ => return None,
        })
    }
    fn step(&mut self) -> Option<Step> {
        let plain = |axis| Some(Step { axis, test: Test::Node, conditions: Vec::new() });
        if self.take(".") {
            return plain(Axis::This);
        }
        if self.take("..") {
            return plain(Axis::Parent);
        }
        let mut axis = if self.take("@") { Axis::Attribute } else { Axis::Child };
        if self.after("::") {
            let Some(Token::Name(n)) = self.peek().cloned() else { return None };
            axis = match n.as_str() {
                "child" => Axis::Child,
                "descendant" => Axis::Descendant,
                "descendant-or-self" => Axis::DescendantOrSelf,
                "parent" => Axis::Parent,
                "ancestor" => Axis::Ancestor,
                "ancestor-or-self" => Axis::AncestorOrSelf,
                "following" => Axis::Following,
                "preceding" => Axis::Preceding,
                "following-sibling" => Axis::FollowingSibling,
                "preceding-sibling" => Axis::PrecedingSibling,
                "attribute" => Axis::Attribute,
                "namespace" if self.style => Axis::Namespace,
                "self" => Axis::This,
                _ => return None,
            };
            self.at += 2;
        }
        let test = if self.take("*") {
            Test::Any
        } else {
            let Some(Token::Name(n)) = self.peek().cloned() else { return None };
            self.at += 1;
            if self.take("(") {
                let test = match n.as_str() {
                    "node" => Test::Node,
                    "text" => Test::Text,
                    "comment" => Test::Comment,
                    "processing-instruction" => {
                        let name = if let Some(Token::Text(t)) = self.peek().cloned() { Some(t) } else { None };
                        self.at += name.is_some() as usize;
                        Test::Instruction(name)
                    }
                    _ => return None,
                };
                self.need(")")?;
                test
            } else {
                let uri = |p: &str| match p {
                    "xml" => Some(super::super::xmllite::XML_NS.to_string()),
                    _ => self.spaces.iter().rev().find(|s| s.0 == p).map(|s| s.1.clone()),
                };
                match n.split_once(':') {
                    Some((p, "*")) => Test::Space(uri(p)?),
                    Some((p, l)) => Test::Name(uri(p)?, l.into()),
                    None => Test::Name(String::new(), n),
                }
            }
        };
        Some(Step { axis, test, conditions: self.conditions()? })
    }
}

/// Name mit Präfix als `{Adresse}Name`; ohne Präfix unverändert
pub fn expanded(name: &str, spaces: &Spaces) -> Option<String> {
    match name.split_once(':') {
        Some((p, local)) => spaces.iter().rev().find(|s| s.0 == p).map(|s| format!("{{{}}}{local}", s.1)),
        None => Some(name.into()),
    }
}
/// Funktionen, die es nur in Umwandlungen gibt
fn style_arity(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "current" => (0, 0),
        "generate-id" => (0, 1),
        "system-property" | NODE_SET => (1, 1),
        "key" => (2, 2),
        _ => return None,
    })
}
const NODE_SET: &str = "{urn:schemas-microsoft-com:xslt}node-set";
/// Microsofts Erweiterung `ms:string-compare(a, b, Sprache, Schalter)`, auch außerhalb von Umwandlungen
const COMPARE: &str = "{urn:schemas-microsoft-com:xslt}string-compare";
/// Zulässige Zahl der Argumente; `None` für unbekannte Funktionen
fn arity(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "last" | "position" | "true" | "false" => (0, 0),
        "local-name" | "namespace-uri" | "name" | "string" | "string-length" | "normalize-space" | "number" => (0, 1),
        "count" | "id" | "boolean" | "not" | "lang" | "sum" | "floor" | "ceiling" | "round" => (1, 1),
        "starts-with" | "contains" | "substring-before" | "substring-after" => (2, 2),
        "substring" => (2, 3),
        "translate" => (3, 3),
        COMPARE => (2, 4),
        "concat" => (2, usize::MAX),
        _ => return None,
    })
}

// ---- Auswerten -----------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// In der Reihenfolge des Dokuments, ohne Doppelte
    Nodes(Vec<Id>),
    Number(f64),
    Text(String),
    Bool(bool),
}

struct Eval<'a> {
    t: &'a Tree,
    /// Stelle jedes Knotens im Dokument
    order: Cow<'a, [u32]>,
    world: Option<World<'a>>,
}
#[derive(Clone, Copy)]
pub struct Place {
    pub node: Id,
    pub position: usize,
    pub size: usize,
}
/// Was eine Umwandlung zum Auswerten beisteuert
#[derive(Clone, Copy)]
pub struct World<'a> {
    pub variable: &'a dyn Fn(&str) -> Option<Value>,
    /// Schlüssel (`xsl:key`): Name, Wert, Knoten
    pub keys: &'a HashMap<String, HashMap<String, Vec<Id>>>,
    /// Namensräume, die an einem Element gelten, als Knoten: Attribute mit dem Namen der Erklärung
    pub spaces: &'a HashMap<Id, Vec<Id>>,
    pub order: &'a [u32],
    /// Knoten, um den es in der Umwandlung gerade geht
    pub current: Id,
}

fn number_of(s: &str) -> f64 {
    let s = s.trim_matches([' ', '\t', '\n', '\r']);
    let plain = !s.is_empty() && s.strip_prefix('-').unwrap_or(s).chars().all(|c| c.is_ascii_digit() || c == '.');
    if plain {
        s.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}
fn text_of(n: f64) -> String {
    match n {
        n if n.is_nan() => "NaN".into(),
        n if n.is_infinite() => if n > 0.0 { "Infinity" } else { "-Infinity" }.into(),
        0.0 => "0".into(), // auch -0
        n => n.to_string(),
    }
}
/// Zur nächsten ganzen Zahl, bei Gleichstand nach oben
fn round(n: f64) -> f64 {
    if n.is_finite() {
        (n + 0.5).floor()
    } else {
        n
    }
}

impl Eval<'_> {
    fn sorted(&self, mut v: Vec<Id>) -> Vec<Id> {
        v.sort_by_key(|&i| self.order[i]);
        v.dedup();
        v
    }
    fn text(&self, v: &Value) -> String {
        match v {
            Value::Nodes(n) => n.first().map(|&n| self.t.string(n)).unwrap_or_default(),
            Value::Number(n) => text_of(*n),
            Value::Text(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
        }
    }
    fn number(&self, v: &Value) -> f64 {
        match v {
            Value::Number(n) => *n,
            Value::Bool(b) => *b as u8 as f64,
            v => number_of(&self.text(v)),
        }
    }
    fn truth(&self, v: &Value) -> bool {
        match v {
            Value::Nodes(n) => !n.is_empty(),
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::Text(s) => !s.is_empty(),
            Value::Bool(b) => *b,
        }
    }
    /// Vergleich nach XPath 1.0, 3.4: Bei Knotenmengen genügt es, wenn er für einen Knoten zutrifft
    fn compare(&self, op: Op, a: &Value, b: &Value) -> bool {
        let numbers = |x: f64, y: f64| match op {
            Op::Eq => x == y,
            Op::Ne => x != y,
            Op::Lt => x < y,
            Op::Le => x <= y,
            Op::Gt => x > y,
            _ => x >= y,
        };
        let equality = matches!(op, Op::Eq | Op::Ne);
        match (a, b) {
            (Value::Nodes(_), Value::Bool(_)) | (Value::Bool(_), Value::Nodes(_)) => {
                numbers(self.truth(a) as u8 as f64, self.truth(b) as u8 as f64)
            }
            (Value::Nodes(n), _) => n.iter().any(|&n| {
                let s = self.t.string(n);
                let one = if matches!(b, Value::Number(_)) { Value::Number(number_of(&s)) } else { Value::Text(s) };
                self.compare(op, &one, b)
            }),
            (_, Value::Nodes(n)) => n.iter().any(|&n| {
                let s = self.t.string(n);
                let one = if matches!(a, Value::Number(_)) { Value::Number(number_of(&s)) } else { Value::Text(s) };
                self.compare(op, a, &one)
            }),
            _ if !equality => numbers(self.number(a), self.number(b)),
            (Value::Bool(_), _) | (_, Value::Bool(_)) => (self.truth(a) == self.truth(b)) == (op == Op::Eq),
            (Value::Number(_), _) | (_, Value::Number(_)) => numbers(self.number(a), self.number(b)),
            _ => (self.text(a) == self.text(b)) == (op == Op::Eq),
        }
    }
    /// Knoten auf einer Achse, die nächsten zuerst
    fn along(&self, axis: Axis, n: Id) -> Vec<Id> {
        let t = self.t;
        let up = |n: Id| std::iter::successors(t[n].parent, |&p| t[p].parent);
        let side = |n: Id, step: isize| std::iter::successors(t.sibling(n, step), move |&s| t.sibling(s, step));
        match axis {
            Axis::This => vec![n],
            Axis::Child => t[n].children.clone(),
            Axis::Descendant => t.walk(n)[1..].to_vec(),
            Axis::DescendantOrSelf => t.walk(n),
            Axis::Parent => t[n].parent.into_iter().collect(),
            Axis::Ancestor => up(n).collect(),
            Axis::AncestorOrSelf => std::iter::once(n).chain(up(n)).collect(),
            Axis::FollowingSibling => side(n, 1).collect(),
            Axis::PrecedingSibling => side(n, -1).collect(),
            Axis::Following => {
                // Von einem Attribut aus folgt auch der Inhalt seines Elements
                let inside = t[n].parent.filter(|_| t[n].kind == Kind::Attribute).map(|p| t.walk(p)[1..].to_vec());
                let after = std::iter::once(n).chain(up(n)).flat_map(|a| side(a, 1)).flat_map(|s| t.walk(s));
                inside.into_iter().flatten().chain(after).collect()
            }
            Axis::Preceding => {
                let before = std::iter::once(n).chain(up(n)).flat_map(|a| side(a, -1));
                before.flat_map(|s| t.walk(s).into_iter().rev()).collect()
            }
            Axis::Namespace => self.world.and_then(|w| w.spaces.get(&n)).cloned().unwrap_or_default(),
            Axis::Attribute => t[n].attrs.iter().copied().filter(|&a| !t[a].declares()).collect(),
        }
    }
    fn fits(&self, axis: Axis, test: &Test, n: Id) -> bool {
        let x = &self.t[n];
        let main = if matches!(axis, Axis::Attribute | Axis::Namespace) { Kind::Attribute } else { Kind::Element };
        // Die XML-Deklaration ist für XPath kein Knoten
        let declaration = x.kind == Kind::Instruction && x.name == "xml";
        match test {
            Test::Any => x.kind == main,
            // Ein Namensraum heißt wie sein Präfix und gehört selbst zu keinem
            Test::Name(uri, local) if x.declares() => axis == Axis::Namespace && uri.is_empty() && space_name(x) == local,
            Test::Space(uri) => x.kind == main && x.uri == *uri,
            Test::Name(uri, local) => x.kind == main && x.local() == local && x.uri == *uri,
            Test::Node => !declaration && x.kind != Kind::DocumentType,
            Test::Text => x.has_text(),
            Test::Comment => x.kind == Kind::Comment,
            Test::Instruction(name) => x.kind == Kind::Instruction && !declaration && name.as_ref().is_none_or(|n| *n == x.name),
        }
    }
    fn filter(&self, mut list: Vec<Id>, conditions: &[Expr]) -> Option<Vec<Id>> {
        for c in conditions {
            let size = list.len();
            let mut kept = Vec::new();
            for (i, &node) in list.iter().enumerate() {
                let hit = match self.run(c, Place { node, position: i + 1, size })? {
                    Value::Number(n) => n == (i + 1) as f64,
                    v => self.truth(&v),
                };
                if hit {
                    kept.push(node);
                }
            }
            list = kept;
        }
        Some(list)
    }
    fn nodes(&self, e: &Expr, at: Place) -> Option<Vec<Id>> {
        match self.run(e, at)? {
            Value::Nodes(n) => Some(n),
            _ => None,
        }
    }
    fn run(&self, e: &Expr, at: Place) -> Option<Value> {
        Some(match e {
            Expr::Number(n) => Value::Number(*n),
            Expr::Text(s) => Value::Text(s.clone()),
            Expr::Variable(name) => (self.world?.variable)(name)?,
            Expr::Negative(e) => Value::Number(-self.number(&self.run(e, at)?)),
            Expr::Filter(e, conditions) => Value::Nodes(self.filter(self.nodes(e, at)?, conditions)?),
            Expr::Path(start, steps) => {
                let mut list = match start {
                    Start::Root => vec![ROOT],
                    Start::Here => vec![at.node],
                    Start::Of(e) => self.nodes(e, at)?,
                };
                if matches!(start, Start::Root) {
                    // Ein gelöster Knoten hat eine eigene Wurzel
                    let top = std::iter::successors(Some(at.node), |&n| self.t[n].parent).last();
                    list = top.into_iter().collect();
                }
                for s in steps {
                    let mut next = Vec::new();
                    for &n in &list {
                        let mut found = self.along(s.axis, n);
                        found.retain(|&n| self.fits(s.axis, &s.test, n));
                        next.extend(self.filter(found, &s.conditions)?);
                    }
                    list = if list.len() > 1 || s.axis.backwards() || s.axis == Axis::Following { self.sorted(next) } else { next };
                }
                Value::Nodes(list)
            }
            Expr::Binary(op, a, b) => {
                let left = self.run(a, at)?;
                match op {
                    Op::Or => return Some(Value::Bool(self.truth(&left) || self.truth(&self.run(b, at)?))),
                    Op::And => return Some(Value::Bool(self.truth(&left) && self.truth(&self.run(b, at)?))),
                    _ => {}
                }
                let right = self.run(b, at)?;
                let (x, y) = (self.number(&left), self.number(&right));
                match op {
                    Op::Add => Value::Number(x + y),
                    Op::Sub => Value::Number(x - y),
                    Op::Mul => Value::Number(x * y),
                    Op::Div => Value::Number(x / y),
                    Op::Mod => Value::Number(x % y),
                    Op::Union => {
                        let (Value::Nodes(a), Value::Nodes(b)) = (left, right) else { return None };
                        Value::Nodes(self.sorted([a, b].concat()))
                    }
                    op => Value::Bool(self.compare(*op, &left, &right)),
                }
            }
            Expr::Call(name, args) => self.call(name, args, at)?,
        })
    }
    fn call(&self, name: &str, args: &[Expr], at: Place) -> Option<Value> {
        let arg = |i: usize| self.run(&args[i], at);
        // Ohne Argument gilt der Knoten, um den es gerade geht
        let own = || args.first().map_or(Some(Value::Nodes(vec![at.node])), |e| self.run(e, at));
        let s = |i: usize| arg(i).map(|v| self.text(&v));
        let node = || match own()? {
            Value::Nodes(n) => Some(n.first().map(|&n| &self.t[n])),
            _ => None,
        };
        Some(match name {
            "last" => Value::Number(at.size as f64),
            "position" => Value::Number(at.position as f64),
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "count" => Value::Number(self.nodes(&args[0], at)?.len() as f64),
            // Kennungen vom Typ ID entstehen nur durch eine Dokumentbeschreibung, und die wertet Nocta nicht aus
            "id" => {
                arg(0)?;
                Value::Nodes(Vec::new())
            }
            "local-name" => {
                Value::Text(node()?.map(|n| if n.declares() { space_name(n) } else { n.local() }.to_string()).unwrap_or_default())
            }
            "name" => Value::Text(node()?.map(|n| if n.declares() { space_name(n).into() } else { n.name.clone() }).unwrap_or_default()),
            "namespace-uri" => Value::Text(node()?.filter(|n| !n.declares()).map(|n| n.uri.clone()).unwrap_or_default()),
            "string" => Value::Text(self.text(&own()?)),
            "number" => Value::Number(self.number(&own()?)),
            "boolean" => Value::Bool(self.truth(&arg(0)?)),
            "not" => Value::Bool(!self.truth(&arg(0)?)),
            "concat" => Value::Text((0..args.len()).map(s).collect::<Option<Vec<_>>>()?.concat()),
            "starts-with" => Value::Bool(s(0)?.starts_with(&s(1)?)),
            "contains" => Value::Bool(s(0)?.contains(&s(1)?)),
            "substring-before" => Value::Text(s(0)?.split_once(&s(1)?).map(|p| p.0.to_string()).unwrap_or_default()),
            "substring-after" => Value::Text(s(0)?.split_once(&s(1)?).map(|p| p.1.to_string()).unwrap_or_default()),
            "substring" => {
                let from = round(self.number(&arg(1)?));
                let to = if args.len() > 2 { from + round(self.number(&arg(2)?)) } else { f64::INFINITY };
                let inside = |i: usize| (i + 1) as f64 >= from && ((i + 1) as f64) < to;
                Value::Text(s(0)?.chars().enumerate().filter(|(i, _)| inside(*i)).map(|c| c.1).collect())
            }
            "string-length" => Value::Number(self.text(&own()?).chars().count() as f64),
            "normalize-space" => {
                let all = self.text(&own()?);
                Value::Text(all.split([' ', '\t', '\n', '\r']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
            }
            "translate" => {
                let (from, to): (Vec<char>, Vec<char>) = (s(1)?.chars().collect(), s(2)?.chars().collect());
                let one = |c: char| from.iter().position(|&f| f == c).map_or(Some(c), |i| to.get(i).copied());
                Value::Text(s(0)?.chars().filter_map(one).collect())
            }
            "lang" => {
                let want = s(0)?.to_lowercase();
                let up = std::iter::successors(Some(at.node), |&n| self.t[n].parent);
                let mut given = up.filter_map(|n| self.t.attribute(n, "lang", super::super::xmllite::XML_NS));
                let have = given.next().map(|a| self.t[a].value.to_lowercase());
                Value::Bool(have.is_some_and(|h| h == want || h.strip_prefix(&want[..]).is_some_and(|r| r.starts_with('-'))))
            }
            "sum" => Value::Number(self.nodes(&args[0], at)?.iter().map(|&n| number_of(&self.t.string(n))).sum()),
            "floor" => Value::Number(self.number(&arg(0)?).floor()),
            "ceiling" => Value::Number(self.number(&arg(0)?).ceil()),
            "round" => Value::Number(round(self.number(&arg(0)?))),
            "current" => Value::Nodes(vec![self.world?.current]),
            "generate-id" => match own()? {
                Value::Nodes(n) => Value::Text(n.first().map(|n| format!("id{n}")).unwrap_or_default()),
                _ => return None,
            },
            "system-property" => {
                let name = s(0)?;
                Value::Text(match name.split_once(':').map_or(&*name, |n| n.1) {
                    "version" => "1".into(),
                    "vendor" => "Nocta".into(),
                    "vendor-url" => String::new(),
                    _ => String::new(),
                })
            }
            COMPARE => {
                let (a, b) = (s(0)?, s(1)?);
                // „i“: ohne Groß und Klein, „u“: Großbuchstaben zuerst
                let options = if args.len() > 3 { s(3)? } else { String::new() };
                options.chars().all(|c| matches!(c, 'i' | 'u')).then_some(())?;
                let relaxed = super::super::nls::compare(&a, &b, true);
                let order = match (options.contains('i'), options.contains('u')) {
                    (true, _) => relaxed,
                    (_, true) if relaxed.is_eq() => super::super::nls::compare(&b, &a, false),
                    _ => super::super::nls::compare(&a, &b, false),
                };
                Value::Number(order as i8 as f64)
            }
            NODE_SET => Value::Nodes(self.nodes(&args[0], at)?),
            "key" => {
                let keys = self.world?.keys.get(&s(0)?)?;
                let wanted = match arg(1)? {
                    Value::Nodes(n) => n.iter().map(|&n| self.t.string(n)).collect(),
                    v => vec![self.text(&v)],
                };
                Value::Nodes(self.sorted(wanted.iter().filter_map(|w| keys.get(w)).flatten().copied().collect()))
            }
            _ => return None,
        })
    }
    /// Passt der Knoten auf ein Muster (XSLT 1.0, 5.2)? Gelesen wird es von hinten: erst der Knoten, dann sein Elternknoten.
    fn matches(&self, pattern: &Expr, node: Id) -> Option<bool> {
        match pattern {
            Expr::Binary(Op::Union, a, b) => Some(self.matches(a, node)? || self.matches(b, node)?),
            Expr::Path(start, steps) => self.backwards(matches!(start, Start::Root), steps, node),
            _ => None,
        }
    }
    fn backwards(&self, root: bool, steps: &[Step], node: Id) -> Option<bool> {
        let top = |n: Id| matches!(self.t[n].kind, Kind::Document | Kind::Fragment) && self.t[n].parent.is_none();
        let Some((last, before)) = steps.split_last() else { return Some(!root || top(node)) };
        if last.axis == Axis::DescendantOrSelf {
            // „//“: irgendein Vorfahr oder der Knoten selbst
            let mut up = std::iter::successors(Some(node), |&n| self.t[n].parent);
            return up.try_fold(false, |hit, n| Some(hit || self.backwards(root, before, n)?));
        }
        let x = &self.t[node];
        let kind = (x.kind == Kind::Attribute) == (last.axis == Axis::Attribute) && !x.declares();
        let Some(parent) = x.parent.filter(|_| kind && self.fits(last.axis, &last.test, node)) else { return Some(false) };
        if !last.conditions.is_empty() {
            let mut all = self.along(last.axis, parent);
            all.retain(|&n| self.fits(last.axis, &last.test, n));
            if !self.filter(all, &last.conditions)?.contains(&node) {
                return Some(false);
            }
        }
        self.backwards(root, before, parent)
    }
}
fn space_name(n: &super::tree::Node) -> &str {
    n.name.strip_prefix("xmlns:").unwrap_or("")
}

/// Zerlegter Ausdruck; `style` erlaubt, was nur in Umwandlungen gilt
pub fn compile(text: &str, spaces: &Spaces, style: bool) -> Option<Expr> {
    const MOST: usize = 5000; // jede Verknüpfung kostet beim Auswerten Stapel
    let mut r = Reader { all: tokens(text).filter(|t| t.len() <= MOST)?, at: 0, spaces, depth: 0, style };
    let e = r.expr(0)?;
    (r.at == r.all.len()).then_some(e)
}
/// Muster samt Vorrang (XSLT 1.0, 5.5), je Möglichkeit eines
pub fn pattern(text: &str, spaces: &Spaces) -> Option<Vec<(Expr, f64)>> {
    fn split(e: Expr, out: &mut Vec<(Expr, f64)>) -> Option<()> {
        let rank = match e {
            Expr::Binary(Op::Union, a, b) => return split(*a, out).and_then(|_| split(*b, out)),
            Expr::Path(Start::Of(_), _) => return None,
            Expr::Path(ref start, ref steps) => {
                let slash = |s: &Step| s.axis == Axis::DescendantOrSelf && matches!(s.test, Test::Node) && s.conditions.is_empty();
                steps.iter().all(|s| matches!(s.axis, Axis::Child | Axis::Attribute) || slash(s)).then_some(())?;
                match &steps[..] {
                    [s] if matches!(start, Start::Here) && s.conditions.is_empty() => match s.test {
                        Test::Name(..) | Test::Instruction(Some(_)) => 0.0,
                        Test::Space(_) => -0.25,
                        _ => -0.5,
                    },
                    _ => 0.5,
                }
            }
            _ => return None,
        };
        out.push((e, rank));
        Some(())
    }
    let mut out = Vec::new();
    split(compile(text, spaces, true)?, &mut out)?;
    Some(out)
}
/// Innerhalb einer Umwandlung auswerten
pub fn evaluate_in(t: &Tree, e: &Expr, at: Place, world: World) -> Option<Value> {
    Eval { t, order: Cow::Borrowed(world.order), world: Some(world) }.run(e, at)
}
pub fn matches_in(t: &Tree, pattern: &Expr, node: Id, world: World) -> Option<bool> {
    Eval { t, order: Cow::Borrowed(world.order), world: Some(world) }.matches(pattern, node)
}
/// Werte umwandeln, wie es die Funktionen string, number und boolean tun
pub fn to_text(t: &Tree, v: &Value) -> String {
    Eval { t, order: Cow::Borrowed(&[]), world: None }.text(v)
}
pub fn to_number(t: &Tree, v: &Value) -> f64 {
    Eval { t, order: Cow::Borrowed(&[]), world: None }.number(v)
}
pub fn to_bool(t: &Tree, v: &Value) -> bool {
    Eval { t, order: Cow::Borrowed(&[]), world: None }.truth(v)
}

/// Stelle jedes Knotens in dem Dokument, zu dem `at` gehört
pub fn order(t: &Tree, at: Id) -> Vec<u32> {
    let mut order = vec![0; t.len()];
    let mut next = 0;
    let top = std::iter::successors(Some(at), |&n| t[n].parent).last().unwrap_or(ROOT);
    for n in t.walk(top) {
        for &x in std::iter::once(&n).chain(&t[n].attrs) {
            next += 1;
            order[x] = next;
        }
    }
    order
}
/// Ausdruck vom Knoten `at` aus auswerten; `None` bei einem fehlerhaften Ausdruck
pub fn evaluate(t: &Tree, at: Id, text: &str, spaces: &Spaces) -> Option<Value> {
    let e = compile(text, spaces, false)?;
    let order = order(t, at);
    Eval { t, order: Cow::Owned(order), world: None }.run(&e, Place { node: at, position: 1, size: 1 })
}
/// Knoten zu einem Ausdruck; auch `None`, wenn er etwas anderes als Knoten ergibt
pub fn select(t: &Tree, at: Id, text: &str, spaces: &Spaces) -> Option<Vec<Id>> {
    match evaluate(t, at, text, spaces)? {
        Value::Nodes(n) => Some(n),
        _ => None,
    }
}
/// `xmlns:a='…' xmlns:b="…"` → Präfixe und Adressen
pub fn namespaces(s: &str) -> Option<Vec<(String, String)>> {
    let (mut rest, mut out) = (s.trim_start(), Vec::new());
    while !rest.is_empty() {
        let (name, more) = rest.split_once('=')?;
        let more = more.trim_start();
        let quote = more.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (uri, more) = more[1..].split_once(quote)?;
        match name.trim().split_once(':') {
            Some(("xmlns", p)) if !p.is_empty() => out.push((p.to_string(), uri.to_string())),
            None if name.trim() == "xmlns" => {} // gilt in XPath nicht für Namen ohne Präfix
            _ => return None,
        }
        rest = more.trim_start();
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::super::tree::Rules;
    use super::*;

    const DOC: &str = "<r xmlns:n='u:n' lang='de'><a id='1' v='3'>eins</a><a id='2' v='4'>zwei <b>drei</b></a>\
        <n:c id='4'><a id='3'/></n:c><!--k--><?p x?><a id='5' v='x'/></r>";
    fn run(s: &str) -> Option<String> {
        let mut t = Tree::new();
        t.parse(DOC, &Rules { keep_space: false, dtd: false, max_depth: 0 }).unwrap();
        let spaces = namespaces("xmlns:m='u:n' xmlns:q=\"u:q\" xmlns:ms='urn:schemas-microsoft-com:xslt'").unwrap();
        let at = t.document_element().unwrap();
        Some(match evaluate(&t, at, s, &spaces)? {
            Value::Nodes(n) => {
                let one = |&n: &Id| t.attribute_named(n, "id").map_or_else(|| t.xml(n, false), |a| t[a].value.clone());
                n.iter().map(one).collect::<Vec<_>>().join(",")
            }
            Value::Number(n) => text_of(n),
            Value::Text(s) => format!("'{s}'"),
            Value::Bool(b) => b.to_string(),
        })
    }
    #[test]
    fn paths_find_nodes_in_document_order() {
        for (path, want) in [
            ("a", "1,2,5"),
            ("//a", "1,2,3,5"),
            ("/r/a[2]", "2"),
            ("a[last()]", "5"),
            ("(//a)[3]", "3"),
            ("//a[1]", "1,3"),
            ("*[3]/a/ancestor::*[1]", "4"),
            ("m:c | a[@id='1']", "1,4"),
            ("m:*/@id", "id=\"4\""),
            ("q:c", ""),
            ("a[@v>3]", "2"),
            ("a[@v=3 or @v='x']", "1,5"),
            ("a[b]/b/..", "2"),
            ("a[2]/preceding-sibling::a[1]", "1"),
            ("a[1]/following::a", "2,3,5"),
            ("m:c/a/preceding::*[1]", "<b>drei</b>"),
            ("a[2]/text()", "zwei "),
            ("comment()", "<!--k-->"),
            ("processing-instruction('p')", "<?p x?>"),
            ("descendant::b/ancestor-or-self::*[position()=2]", "2"),
            ("a[not(@v mod 2 = 0) and @v]", "1,5"),
            ("a[contains(., 'dr')]", "2"),
            ("@lang", "lang=\"de\""),
        ] {
            assert_eq!(run(path).as_deref(), Some(want), "{path}");
        }
        assert!(run("/").unwrap().starts_with("<r"));
    }
    #[test]
    fn values_follow_the_recommendation() {
        for (e, want) in [
            ("1 + 2 * 3 - -4", "11"),
            ("7 div 2", "3.5"),
            ("-7 mod 3", "-1"),
            ("1 div 0", "Infinity"),
            ("count(//a) = 4", "true"),
            ("sum(a[@v<5]/@v)", "7"),
            ("string(a[2])", "'zwei drei'"),
            ("substring('12345', 1.5, 2.6)", "'234'"),
            ("substring('12345', 2)", "'2345'"),
            ("translate('bar','abc','AB')", "'BAr'"),
            ("ms:string-compare('Root', 'rOOT', '', 'i')", "0"),
            ("ms:string-compare('a', 'B')", "-1"),
            ("ms:string-compare('a', 'A')", "-1"),
            ("ms:string-compare('a', 'A', 'en-US', 'u')", "1"),
            ("normalize-space('  a  b ')", "'a b'"),
            ("concat('a', 1, true())", "'a1true'"),
            ("substring-after('1999/04','/')", "'04'"),
            ("round(-2.5)", "-2"),
            ("a != a", "true"),
            ("name(m:c)", "'n:c'"),
            ("local-name(m:c)", "'c'"),
            ("namespace-uri(m:c)", "'u:n'"),
            ("'a' = 'a' and 2 > 1", "true"),
            ("number('1e3')", "NaN"),
        ] {
            assert_eq!(run(e).as_deref(), Some(want), "{e}");
        }
    }
    #[test]
    fn mistakes_are_errors_not_empty_results() {
        for e in ["", "a[", "a]", "x:a", "foo()", "count()", "a/", "$v", "namespace::x", "'a", "a b", "1/a", "//"] {
            assert_eq!(run(e), None, "{e}");
        }
        assert_eq!(run(&"(".repeat(100_000)), None);
        assert_eq!(namespaces("foo='x'"), None);
    }
}
