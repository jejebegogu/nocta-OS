//! XML-Schema 1.0 (XSD): prüfen, ob ein Dokument den Regeln seiner Schemas folgt.
//!
//! Quellen: W3C „XML Schema Part 1: Structures“ und „Part 2: Datatypes“, für die Fehlerzahlen die MSXML-Dokumentation von
//! Microsoft. Nicht verstandene Regeln (`xs:redefine`, `xs:include`, Grenzen für Zeitangaben, unbekannte Schriftblöcke) sind
//! ein Fehler des Schemas; ein Dokument gilt nie als geprüft, wenn es das nicht ist. Vorgabewerte trägt die Prüfung nicht ein.

use super::super::xmllite::{is_name, is_name_start};
use super::tree::{Id, Kind, Node, Tree, ROOT};
use super::xpath::{self, Expr, Place, Value, World};
use regex::Regex;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

const XS: &str = "http://www.w3.org/2001/XMLSchema";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

pub const NO_SCHEMA: u32 = 0xC00C_E224;
const UNDECLARED: u32 = 0xC00C_E00D;
const INCOMPLETE: u32 = 0xC00C_E011;
const UNEXPECTED: u32 = 0xC00C_E014;
const UNKNOWN_ATTRIBUTE: u32 = 0xC00C_E015;
const MISSING_ATTRIBUTE: u32 = 0xC00C_E020;
const BAD_VALUE: u32 = 0xC00C_E169;
const INVALID: u32 = 0xC00C_E225;

/// Adresse und Name
type Name = (String, String);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Type {
    Simple(usize),
    Complex(usize),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum White {
    Keep,
    Replace,
    Collapse,
}
enum Variety {
    /// Eingebauter Typ
    Builtin(&'static str),
    Restriction(usize),
    List(usize),
    Union(Vec<usize>),
}
#[derive(Default)]
struct Facets {
    patterns: Vec<Regex>,
    values: Vec<String>,
    length: Option<usize>,
    least: Option<usize>,
    most: Option<usize>,
    /// Grenzen: Wert, gewünschte Seite, ob die Grenze selbst dazugehört
    bounds: Vec<(String, Ordering, bool)>,
    digits: Option<usize>,
    fraction: Option<usize>,
}
struct Simple {
    variety: Variety,
    white: Option<White>,
    facets: Facets,
}
#[derive(Clone)]
struct Use {
    name: Name,
    ty: usize,
    required: bool,
    fixed: Option<String>,
}
#[derive(Clone)]
enum Spaces {
    Any,
    /// Jede Adresse außer dieser und der leeren
    Other(String),
    Listed(Vec<String>),
}
#[derive(Clone)]
struct Wild {
    spaces: Spaces,
    strict: bool,
    skip: bool,
}
impl Wild {
    fn allows(&self, uri: &str) -> bool {
        match &self.spaces {
            Spaces::Any => true,
            Spaces::Other(own) => !uri.is_empty() && uri != own,
            Spaces::Listed(l) => l.iter().any(|u| u == uri),
        }
    }
}
#[derive(Clone)]
enum Term {
    Element(usize),
    Sequence(Vec<Particle>),
    Choice(Vec<Particle>),
    All(Vec<Particle>),
    Any(Wild),
}
#[derive(Clone)]
struct Particle {
    least: u32,
    most: u32,
    term: Term,
}
#[derive(Clone)]
enum Content {
    Empty,
    Simple(usize),
    Model(Particle),
}
#[derive(Clone)]
struct Complex {
    uses: Vec<Use>,
    any: Option<Wild>,
    content: Content,
    mixed: bool,
    is_abstract: bool,
    base: Option<Type>,
}
struct Key {
    name: Name,
    /// Bei `xs:keyref` der Schlüssel, auf den er zeigt
    refer: Option<Name>,
    all_needed: bool,
    selector: Expr,
    fields: Vec<Expr>,
}
struct Element {
    name: Name,
    ty: Type,
    fixed: Option<String>,
    nillable: bool,
    is_abstract: bool,
    keys: Vec<Key>,
    /// Kopf der Gruppe, für den dieses Element stehen darf
    instead_of: Option<Name>,
}

/// Regeln aus einem oder mehreren Schemas
pub struct Rules {
    simples: Vec<Simple>,
    complexes: Vec<Option<Complex>>,
    elements: Vec<Option<Element>>,
    globals: HashMap<Name, usize>,
    types: HashMap<Name, Type>,
    attributes: HashMap<Name, Use>,
    targets: HashSet<String>,
}
#[derive(Debug, PartialEq)]
pub struct Invalid {
    pub code: u32,
    pub node: Id,
    pub reason: String,
}

// ---- Eingebaute Typen ----------------------------------------------------------------------------

const BUILTIN: [&str; 45] = [
    "anySimpleType",
    "string",
    "normalizedString",
    "token",
    "language",
    "Name",
    "NCName",
    "ID",
    "IDREF",
    "IDREFS",
    "ENTITY",
    "ENTITIES",
    "NMTOKEN",
    "NMTOKENS",
    "boolean",
    "decimal",
    "integer",
    "nonPositiveInteger",
    "negativeInteger",
    "long",
    "int",
    "short",
    "byte",
    "nonNegativeInteger",
    "unsignedLong",
    "unsignedInt",
    "unsignedShort",
    "unsignedByte",
    "positiveInteger",
    "float",
    "double",
    "duration",
    "dateTime",
    "time",
    "date",
    "gYearMonth",
    "gYear",
    "gMonthDay",
    "gDay",
    "gMonth",
    "hexBinary",
    "base64Binary",
    "anyURI",
    "QName",
    "NOTATION",
];
fn is_number(kind: &str) -> bool {
    let at = BUILTIN.iter().position(|b| *b == kind).unwrap_or(0);
    (15..=28).contains(&at)
}
/// Grenzen der ganzzahligen Typen
fn range(kind: &str) -> Option<(Option<&'static str>, Option<&'static str>)> {
    Some(match kind {
        "integer" => (None, None),
        "nonPositiveInteger" => (None, Some("0")),
        "negativeInteger" => (None, Some("-1")),
        "long" => (Some("-9223372036854775808"), Some("9223372036854775807")),
        "int" => (Some("-2147483648"), Some("2147483647")),
        "short" => (Some("-32768"), Some("32767")),
        "byte" => (Some("-128"), Some("127")),
        "nonNegativeInteger" => (Some("0"), None),
        "unsignedLong" => (Some("0"), Some("18446744073709551615")),
        "unsignedInt" => (Some("0"), Some("4294967295")),
        "unsignedShort" => (Some("0"), Some("65535")),
        "unsignedByte" => (Some("0"), Some("255")),
        "positiveInteger" => (Some("1"), None),
        _ => return None,
    })
}
/// Dezimalzahl beliebiger Länge: negativ, Stellen vor und nach dem Punkt ohne überflüssige Nullen
fn decimal(s: &str) -> Option<(bool, &str, &str)> {
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (a, b) = rest.split_once('.').unwrap_or((rest, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if a.is_empty() && b.is_empty() || !digits(a) || !digits(b) {
        return None;
    }
    let (a, b) = (a.trim_start_matches('0'), b.trim_end_matches('0'));
    Some((neg && !(a.is_empty() && b.is_empty()), a, b))
}
fn compare(a: &str, b: &str) -> Option<Ordering> {
    let (x, y) = (decimal(a)?, decimal(b)?);
    let size =
        |x: &(bool, &str, &str), y: &(bool, &str, &str)| x.1.len().cmp(&y.1.len()).then_with(|| x.1.cmp(y.1)).then_with(|| x.2.cmp(y.2));
    Some(match (x.0, y.0) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => size(&x, &y),
        (true, true) => size(&y, &x),
    })
}
fn days(month: &str) -> u32 {
    match month {
        "02" => 29,
        "04" | "06" | "09" | "11" => 30,
        _ => 31,
    }
}
fn builtin_fits(kind: &str, s: &str) -> bool {
    let name = |s: &str, colon: bool| {
        s.starts_with(is_name_start) && s.chars().all(|c| is_name(c) && (colon || c != ':')) && (colon || !s.starts_with(':'))
    };
    let token = |s: &str| !s.is_empty() && s.chars().all(is_name);
    let all = |f: &dyn Fn(&str) -> bool| !s.is_empty() && s.split(' ').all(f);
    // Datum und Zeit: erst die Form, dann der Tag im Monat
    let moment = |form: &str| {
        thread_local!(static FORMS: RefCell<HashMap<String, Regex>> = RefCell::default());
        let zone = "(Z|[+-]((0[0-9]|1[0-3]):[0-5][0-9]|14:00))?";
        let form = format!("^{form}{zone}$");
        FORMS.with_borrow_mut(|f| {
            let r = f.entry(form.clone()).or_insert_with(|| Regex::new(&form).unwrap());
            let Some(c) = r.captures(s) else { return false };
            let part = |n| c.name(n).map_or("", |m| m.as_str());
            part("d").parse().map_or(true, |d: u32| d <= days(part("m")))
        })
    };
    let (year, month, day) = ("-?([1-9][0-9]{3,}|0[0-9]{3})", "(?P<m>0[1-9]|1[0-2])", "(?P<d>0[1-9]|[12][0-9]|3[01])");
    let time = r"(([01][0-9]|2[0-3]):[0-5][0-9]:[0-5][0-9](\.[0-9]+)?|24:00:00(\.0+)?)";
    match kind {
        "language" => s
            .split('-')
            .enumerate()
            .all(|(i, p)| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphabetic() || i > 0 && b.is_ascii_digit())),
        "Name" => name(s, true),
        "NCName" | "ID" | "IDREF" | "ENTITY" => name(s, false),
        "IDREFS" | "ENTITIES" => all(&|w| name(w, false)),
        "NMTOKEN" => token(s),
        "NMTOKENS" => all(&token),
        "QName" | "NOTATION" => s.split_once(':').map_or_else(|| name(s, false), |(p, l)| name(p, false) && name(l, false)),
        "boolean" => matches!(s, "true" | "false" | "1" | "0"),
        "decimal" => decimal(s).is_some(),
        "float" | "double" => {
            let plain = s.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'));
            matches!(s, "INF" | "-INF" | "NaN") || plain && s.parse::<f64>().is_ok()
        }
        "duration" => {
            let (date, clock) = match s
                .strip_prefix('-')
                .unwrap_or(s)
                .strip_prefix('P')
                .map(|r| r.split_once('T').map_or((r, None), |(d, t)| (d, Some(t))))
            {
                Some(p) => p,
                None => return false,
            };
            let units = |mut s: &str, marks: &str| {
                let mut left = marks.chars();
                while !s.is_empty() {
                    let n = s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len());
                    let Some(unit) = s[n..].chars().next() else { return false };
                    let number = &s[..n];
                    let good = !number.is_empty() && (unit == 'S' && decimal(number).is_some() || !number.contains('.'));
                    if !good || !left.any(|m| m == unit) {
                        return false;
                    }
                    s = &s[n + 1..];
                }
                true
            };
            units(date, "YMD") && clock.is_none_or(|c| !c.is_empty() && units(c, "HMS")) && !(date.is_empty() && clock.is_none())
        }
        "dateTime" => moment(&format!("{year}-{month}-{day}T{time}")),
        "time" => moment(time),
        "date" => moment(&format!("{year}-{month}-{day}")),
        "gYearMonth" => moment(&format!("{year}-{month}")),
        "gYear" => moment(year),
        "gMonthDay" => moment(&format!("--{month}-{day}")),
        "gDay" => moment(&format!("---{day}")),
        "gMonth" => moment(&format!("--{month}")),
        "hexBinary" => s.len() % 2 == 0 && s.bytes().all(|b| b.is_ascii_hexdigit()),
        "base64Binary" => {
            let s: String = s.split(' ').collect();
            let data = s.trim_end_matches('=');
            s.len() % 4 == 0 && s.len() - data.len() <= 2 && data.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        }
        _ => match range(kind) {
            Some((least, most)) => {
                let above = |l: &str| compare(s, l).is_some_and(|o| o != Ordering::Less);
                let below = |m: &str| compare(s, m).is_some_and(|o| o != Ordering::Greater);
                decimal(s).is_some() && !s.contains('.') && least.is_none_or(above) && most.is_none_or(below)
            }
            None => true, // Texte und Adressen
        },
    }
}

// ---- Muster --------------------------------------------------------------------------------------

/// Reguläre Ausdrücke von XML-Schema (Teil 2, Anhang F) für die Bibliothek `regex` umschreiben. `\uXXXX` steht nicht im
/// Standard, Microsofts eigene Schemas benutzen es aber.
fn pattern(s: &str) -> Result<Regex, String> {
    fn block(name: &str) -> Option<&'static str> {
        Some(match name {
            "BasicLatin" => r"\x{0}-\x{7F}",
            "Latin-1Supplement" => r"\x{80}-\x{FF}",
            "LatinExtended-A" => r"\x{100}-\x{17F}",
            "LatinExtended-B" => r"\x{180}-\x{24F}",
            "Greek" | "GreekandCoptic" => r"\x{370}-\x{3FF}",
            "Cyrillic" => r"\x{400}-\x{4FF}",
            "Hebrew" => r"\x{590}-\x{5FF}",
            "Arabic" => r"\x{600}-\x{6FF}",
            "GeneralPunctuation" => r"\x{2000}-\x{206F}",
            "Hiragana" => r"\x{3040}-\x{309F}",
            "Katakana" => r"\x{30A0}-\x{30FF}",
            "CJKUnifiedIdeographs" => r"\x{4E00}-\x{9FFF}",
            "HangulSyllables" => r"\x{AC00}-\x{D7A3}",
            "PrivateUse" => r"\x{E000}-\x{F8FF}",
            _ => return None,
        })
    }
    /// Kürzel hinter einem Gegenschrägstrich; der Zähler steht auf dem Buchstaben
    fn escape(c: &[char], i: &mut usize) -> Option<String> {
        let x = *c.get(*i)?;
        *i += 1;
        Some(match x {
            's' => r"[ \t\n\r]".into(),
            'S' => r"[^ \t\n\r]".into(),
            'd' => r"\p{Nd}".into(),
            'D' => r"\P{Nd}".into(),
            'w' => r"[^\p{P}\p{Z}\p{C}]".into(),
            'W' => r"[\p{P}\p{Z}\p{C}]".into(),
            'i' => r"[\p{L}\p{Nl}_:]".into(),
            'I' => r"[^\p{L}\p{Nl}_:]".into(),
            'c' => r"[\p{L}\p{N}\p{M}\x{B7}._:\-]".into(),
            'C' => r"[^\p{L}\p{N}\p{M}\x{B7}._:\-]".into(),
            'n' | 'r' | 't' => format!("\\{x}"),
            'u' => {
                let hex: String = c.get(*i..*i + 4)?.iter().collect();
                *i += 4;
                // Halbe Zeichen (Ersatzpaare) gibt es hier nicht; die Grenze rückt auf das nächste ganze
                format!(
                    "\\x{{{:X}}}",
                    match u32::from_str_radix(&hex, 16).ok()? {
                        n @ 0xD800..=0xDBFF => n.min(0xD7FF),
                        n @ 0xDC00..=0xDFFF => n.max(0xE000),
                        n => n,
                    }
                )
            }
            'p' | 'P' => {
                let end = *i + c.get(*i..)?.iter().position(|&x| x == '}')?;
                let name: String = c.get(*i + 1..end)?.iter().collect();
                *i = end + 1;
                match name.strip_prefix("Is") {
                    Some(b) => format!("[{}{}]", if x == 'P' { "^" } else { "" }, block(b)?),
                    None => format!("\\{x}{{{name}}}"),
                }
            }
            x if x.is_ascii_punctuation() => regex::escape(&x.to_string()).replace('-', "\\-"),
            _ => return None,
        })
    }
    /// Zeichenklasse ab der öffnenden Klammer, auch mit Abzug: `[a-z-[aeiou]]`
    fn class(c: &[char], i: &mut usize) -> Option<String> {
        let mut out = String::from("[");
        *i += 1;
        if c.get(*i) == Some(&'^') {
            out.push('^');
            *i += 1;
        }
        let first = *i;
        loop {
            match *c.get(*i)? {
                ']' if *i > first => {
                    *i += 1;
                    out.push(']');
                    return Some(out);
                }
                '\\' => {
                    *i += 1;
                    out += &escape(c, i)?;
                }
                '-' if c.get(*i + 1) == Some(&'[') => {
                    *i += 1;
                    let without = class(c, i)?;
                    (c.get(*i) == Some(&']')).then_some(())?;
                    *i += 1;
                    // Das Verneinen gilt nur für den ersten Teil, deshalb eine eigene Klammer
                    return Some(format!("[{out}]--{without}]"));
                }
                '-' => {
                    let edge =
                        *i == first || c.get(*i + 1) == Some(&']') || out.ends_with(']') || out.ends_with('}') && !out.contains("\\x");
                    out += if edge { "\\-" } else { "-" };
                    *i += 1;
                }
                '[' => return None,
                x => {
                    if matches!(x, '&' | '~' | '^') {
                        out.push('\\');
                    }
                    out.push(x);
                    *i += 1;
                }
            }
        }
    }
    let c: Vec<char> = s.chars().collect();
    let make = || {
        let (mut i, mut out) = (0, String::from(r"\A(?:"));
        while i < c.len() {
            match c[i] {
                '[' => out += &class(&c, &mut i)?,
                '\\' => {
                    i += 1;
                    out += &escape(&c, &mut i)?;
                }
                '(' if c.get(i + 1) == Some(&'?') => return None,
                x => {
                    i += 1;
                    match x {
                        '.' => out += r"[^\n\r]",
                        '^' | '$' => {
                            out.push('\\');
                            out.push(x);
                        }
                        x => out.push(x),
                    }
                }
            }
        }
        Regex::new(&(out + r")\z")).ok()
    };
    make().ok_or_else(|| format!("Muster nicht verstanden: {s}"))
}

/// Wurzel eines Schemas
fn root(t: &Tree) -> Option<Id> {
    t.document_element().filter(|&r| t[r].uri == XS && t[r].local() == "schema")
}
/// Namensraum, den ein Schema beschreibt; `None`, wenn das Dokument keines ist
pub fn target(t: &Tree) -> Option<String> {
    let a = t.attribute(root(t)?, "targetNamespace", "");
    Some(a.map_or(String::new(), |a| t[a].value.trim().into()))
}
/// Namensräume, auf die sich ein Schema mit `xs:import` bezieht
pub fn imports(t: &Tree) -> Vec<String> {
    let children = root(t).map_or(&[][..], |r| &t[r].children);
    let imports = children.iter().filter(|&&c| t[c].uri == XS && t[c].local() == "import");
    imports
        .filter_map(|&c| t.attribute(c, "namespace", ""))
        .map(|a| t[a].value.trim().into())
        .filter(|u| u != XS && u != super::super::xmllite::XML_NS)
        .collect()
}

// ---- Schemas lesen -------------------------------------------------------------------------------

struct Doc<'a> {
    t: &'a Tree,
    target: String,
    /// Gehören lokale Elemente und Attribute zum Namensraum des Schemas?
    elements: bool,
    attributes: bool,
}
/// Stelle einer benannten Regel: welches Schema, welcher Knoten
type Spot = (usize, Id);

struct Loader<'a> {
    docs: Vec<Doc<'a>>,
    rules: Rules,
    /// Benannte Regeln nach Art („element“, „type“, „group“, „attributeGroup“, „attribute“)
    named: HashMap<(&'static str, Name), Spot>,
    /// Was gerade gelesen wird, gegen Regeln, die sich selbst enthalten
    busy: HashSet<Spot>,
    /// Reservierte Plätze für noch nicht gelesene zusammengesetzte Typen
    pending: HashMap<usize, Spot>,
}
type Made<T> = Result<T, String>;

impl<'a> Loader<'a> {
    fn node(&self, at: Spot) -> &'a Node {
        &self.docs[at.0].t[at.1]
    }
    fn error<T>(&self, at: Spot, what: &str) -> Made<T> {
        let t = self.docs[at.0].t;
        let name = self.attr(at, "name").map(|n| format!(" name=\"{n}\"")).unwrap_or_default();
        Err(format!("Schema {}: <{}{name}>: {what}", self.docs[at.0].target, t[at.1].name))
    }
    fn attr(&self, at: Spot, name: &str) -> Option<&'a str> {
        let t = self.docs[at.0].t;
        t.attribute(at.1, name, "").map(|a| t[a].value.trim())
    }
    /// Kinder aus dem Namensraum von XML-Schema, ohne Anmerkungen
    fn inside(&self, at: Spot) -> Vec<(Spot, &'a str)> {
        let t = self.docs[at.0].t;
        let children = t[at.1].children.iter().copied().filter(|&c| t[c].kind == Kind::Element && t[c].uri == XS);
        children.filter(|&c| t[c].local() != "annotation").map(|c| ((at.0, c), t[c].local())).collect()
    }
    fn name(&self, at: Spot, s: &str) -> Made<Name> {
        let (p, local) = s.split_once(':').unwrap_or(("", s));
        match self.docs[at.0].t.namespace(at.1, p) {
            Some(uri) => Ok((uri, local.into())),
            None => self.error(at, &format!("Präfix nicht erklärt: {s}")),
        }
    }
    fn number(&self, at: Spot, name: &str, or: u32) -> Made<u32> {
        match self.attr(at, name) {
            None => Ok(or),
            Some("unbounded") if name == "maxOccurs" => Ok(u32::MAX),
            Some(s) => s.parse().or_else(|_| self.error(at, &format!("{name} ist keine Zahl"))),
        }
    }
    fn builtin(&self, name: &str) -> usize {
        BUILTIN.iter().position(|b| *b == name).unwrap_or(0)
    }
    fn type_named(&mut self, at: Spot, s: &str) -> Made<Type> {
        let name = self.name(at, s)?;
        if let Some(&t) = self.rules.types.get(&name) {
            return Ok(t);
        }
        let Some(&spot) = self.named.get(&("type", name.clone())) else {
            return self.error(at, &format!("Typ {{{}}}{} ist nicht bekannt", name.0, name.1));
        };
        if self.node(spot).local() == "complexType" {
            // Der Platz steht schon vor dem Inhalt fest, denn ein Typ darf sich selbst enthalten
            let id = self.rules.complexes.len();
            self.rules.complexes.push(None);
            self.rules.types.insert(name, Type::Complex(id));
            self.pending.insert(id, spot);
            return Ok(Type::Complex(id));
        }
        if !self.busy.insert(spot) {
            return self.error(spot, "leitet sich von sich selbst ab");
        }
        let t = Type::Simple(self.simple(spot)?);
        self.rules.types.insert(name, t);
        Ok(t)
    }
    fn simple_named(&mut self, at: Spot, s: &str) -> Made<usize> {
        match self.type_named(at, s)? {
            Type::Simple(i) => Ok(i),
            Type::Complex(_) => self.error(at, &format!("{s} ist kein einfacher Typ")),
        }
    }
    fn add_simple(&mut self, variety: Variety, white: Option<White>, facets: Facets) -> usize {
        self.rules.simples.push(Simple { variety, white, facets });
        self.rules.simples.len() - 1
    }
    fn simple(&mut self, at: Spot) -> Made<usize> {
        let [(how, kind)] = self.inside(at)[..] else { return self.error(at, "braucht genau eine Ableitung") };
        match kind {
            "restriction" => {
                let base = match self.attr(how, "base") {
                    Some(b) => self.simple_named(how, b)?,
                    None => match self.inside(how).first() {
                        Some(&(s, "simpleType")) => self.simple(s)?,
                        _ => return self.error(how, "ohne Grundtyp"),
                    },
                };
                self.restrict(how, base)
            }
            "list" => {
                let item = match self.attr(how, "itemType") {
                    Some(b) => self.simple_named(how, b)?,
                    None => match self.inside(how).first() {
                        Some(&(s, "simpleType")) => self.simple(s)?,
                        _ => return self.error(how, "ohne Typ der Einträge"),
                    },
                };
                Ok(self.add_simple(Variety::List(item), Some(White::Collapse), Facets::default()))
            }
            "union" => {
                let mut all = Vec::new();
                for m in self.attr(how, "memberTypes").unwrap_or("").split_whitespace() {
                    all.push(self.simple_named(how, m)?);
                }
                for (s, _) in self.inside(how) {
                    all.push(self.simple(s)?);
                }
                Ok(self.add_simple(Variety::Union(all), None, Facets::default()))
            }
            _ => self.error(how, "gehört nicht hierher"),
        }
    }
    fn restrict(&mut self, at: Spot, base: usize) -> Made<usize> {
        let (mut f, mut white) = (Facets::default(), None);
        for (s, kind) in self.inside(at) {
            // Der Wert zählt, wie er dasteht: Ein Leerzeichen kann Teil des Musters sein
            let t = self.docs[s.0].t;
            let raw = t.attribute(s.1, "value", "").map_or("", |a| t[a].value.as_str());
            let count = || raw.trim().parse().or_else(|_| self.error(s, "ist keine Zahl"));
            let bound = |side, own| (raw.trim().to_string(), side, own);
            match kind {
                "enumeration" => f.values.push(raw.into()),
                "pattern" => f.patterns.push(pattern(raw).or_else(|e| self.error(s, &e))?),
                "length" => f.length = Some(count()?),
                "minLength" => f.least = Some(count()?),
                "maxLength" => f.most = Some(count()?),
                "totalDigits" => f.digits = Some(count()?),
                "fractionDigits" => f.fraction = Some(count()?),
                "minInclusive" => f.bounds.push(bound(Ordering::Greater, true)),
                "minExclusive" => f.bounds.push(bound(Ordering::Greater, false)),
                "maxInclusive" => f.bounds.push(bound(Ordering::Less, true)),
                "maxExclusive" => f.bounds.push(bound(Ordering::Less, false)),
                "whiteSpace" => {
                    white = Some(match raw.trim() {
                        "preserve" => White::Keep,
                        "replace" => White::Replace,
                        "collapse" => White::Collapse,
                        _ => return self.error(s, "kennt diesen Wert nicht"),
                    })
                }
                "simpleType" | "attribute" | "attributeGroup" | "anyAttribute" => {}
                _ => return self.error(s, "gibt es noch nicht"),
            }
        }
        let kind = self.rules.builtin(base);
        if !f.bounds.is_empty() && !is_number(kind) && !matches!(kind, "float" | "double") {
            return self.error(at, &format!("Grenzen für {kind} gibt es noch nicht"));
        }
        Ok(self.add_simple(Variety::Restriction(base), white, f))
    }

    fn wild(&self, at: Spot) -> Made<Wild> {
        let target = &self.docs[at.0].target;
        let spaces = match self.attr(at, "namespace").unwrap_or("##any") {
            "##any" => Spaces::Any,
            "##other" => Spaces::Other(target.clone()),
            list => Spaces::Listed(
                list.split_whitespace()
                    .map(|u| match u {
                        "##targetNamespace" => target.clone(),
                        "##local" => String::new(),
                        u => u.into(),
                    })
                    .collect(),
            ),
        };
        let how = self.attr(at, "processContents").unwrap_or("strict");
        Ok(Wild { spaces, strict: how == "strict", skip: how == "skip" })
    }
    fn attribute(&mut self, at: Spot, global: bool) -> Made<Use> {
        let required = self.attr(at, "use") == Some("required");
        let fixed = self.attr(at, "fixed").map(String::from);
        if let Some(r) = self.attr(at, "ref") {
            let name = self.name(at, r)?;
            if name.0 == super::super::xmllite::XML_NS {
                return Ok(Use { name, ty: 0, required, fixed });
            }
            let Some(&spot) = self.named.get(&("attribute", name.clone())) else {
                return self.error(at, &format!("Attribut {r} ist nicht bekannt"));
            };
            let known = self.attribute(spot, true)?;
            return Ok(Use { required, fixed: fixed.or(known.fixed), ..known });
        }
        let Some(local) = self.attr(at, "name") else { return self.error(at, "ohne Namen") };
        let d = &self.docs[at.0];
        let inside = global || self.attr(at, "form").map_or(d.attributes, |f| f == "qualified");
        let name = (if inside { d.target.clone() } else { String::new() }, local.to_string());
        let ty = match (self.attr(at, "type"), self.inside(at).first()) {
            (Some(t), _) => self.simple_named(at, t)?,
            (None, Some(&(s, "simpleType"))) => self.simple(s)?,
            _ => 0,
        };
        Ok(Use { name, ty, required, fixed })
    }
    /// Attribute eines Typs oder einer Gruppe; `use="prohibited"` nimmt ein geerbtes weg
    fn uses(&mut self, at: Spot, uses: &mut Vec<Use>, any: &mut Option<Wild>) -> Made<()> {
        for (s, kind) in self.inside(at) {
            match kind {
                "attribute" => {
                    let u = self.attribute(s, false)?;
                    uses.retain(|o| o.name != u.name);
                    if self.attr(s, "use") != Some("prohibited") {
                        uses.push(u);
                    }
                }
                "attributeGroup" => {
                    let spot = self.group(s, "attributeGroup")?;
                    self.uses(spot, uses, any)?;
                    self.busy.remove(&spot);
                }
                "anyAttribute" => *any = Some(self.wild(s)?),
                _ => {}
            }
        }
        Ok(())
    }
    /// Benannte Gruppe hinter `ref`; danach aus `busy` nehmen
    fn group(&mut self, at: Spot, kind: &'static str) -> Made<Spot> {
        let Some(r) = self.attr(at, "ref") else { return self.error(at, "ohne ref") };
        let name = self.name(at, r)?;
        let Some(&spot) = self.named.get(&(kind, name)) else { return self.error(at, &format!("Gruppe {r} ist nicht bekannt")) };
        if !self.busy.insert(spot) {
            return self.error(spot, "enthält sich selbst");
        }
        Ok(spot)
    }
    fn particle(&mut self, at: Spot, kind: &str) -> Made<Option<Particle>> {
        let (least, most) = (self.number(at, "minOccurs", 1)?, self.number(at, "maxOccurs", 1)?);
        let list = |me: &mut Self| -> Made<Vec<Particle>> {
            let mut all = Vec::new();
            for (s, kind) in me.inside(at) {
                all.extend(me.particle(s, kind)?);
            }
            Ok(all)
        };
        let term = match kind {
            "sequence" => Term::Sequence(list(self)?),
            "choice" => Term::Choice(list(self)?),
            "all" => {
                let all = list(self)?;
                if all.iter().any(|p| !matches!(p.term, Term::Element(_)) || p.most > 1) {
                    return self.error(at, "darf nur einzelne Elemente enthalten");
                }
                Term::All(all)
            }
            "any" => Term::Any(self.wild(at)?),
            "group" => {
                let spot = self.group(at, "group")?;
                let mut inner = None;
                if let Some(&(s, kind)) = self.inside(spot).first() {
                    inner = self.particle(s, kind)?;
                }
                self.busy.remove(&spot);
                Term::Sequence(inner.into_iter().collect())
            }
            "element" => match self.attr(at, "ref") {
                Some(r) => {
                    let name = self.name(at, r)?;
                    match self.rules.globals.get(&name) {
                        Some(&id) => Term::Element(id),
                        None => return self.error(at, &format!("Element {r} ist nicht bekannt")),
                    }
                }
                None => {
                    let id = self.rules.elements.len();
                    self.rules.elements.push(None);
                    let e = self.element(at, false)?;
                    self.rules.elements[id] = Some(e);
                    Term::Element(id)
                }
            },
            _ => return self.error(at, "gibt es noch nicht"),
        };
        Ok((most > 0).then_some(Particle { least, most, term }))
    }
    fn element(&mut self, at: Spot, global: bool) -> Made<Element> {
        let Some(local) = self.attr(at, "name") else { return self.error(at, "ohne Namen") };
        let d = &self.docs[at.0];
        let inside = global || self.attr(at, "form").map_or(d.elements, |f| f == "qualified");
        let name = (if inside { d.target.clone() } else { String::new() }, local.to_string());
        let own = self.inside(at).into_iter().find(|s| matches!(s.1, "simpleType" | "complexType"));
        let instead_of = self.attr(at, "substitutionGroup").map(|s| self.name(at, s)).transpose()?;
        let ty = match (self.attr(at, "type"), own, &instead_of) {
            (Some(t), ..) => self.type_named(at, t)?,
            (None, Some((s, "simpleType")), _) => Type::Simple(self.simple(s)?),
            (None, Some((s, _)), _) => {
                let id = self.rules.complexes.len();
                self.rules.complexes.push(None);
                self.pending.insert(id, s);
                Type::Complex(id)
            }
            // Ohne eigene Angabe gilt der Typ des Kopfes der Gruppe
            (None, None, Some(head)) => {
                let Some(&spot) = self.named.get(&("element", head.clone())) else { return self.error(at, "Kopf der Gruppe fehlt") };
                if !self.busy.insert(spot) {
                    return self.error(spot, "steht für sich selbst");
                }
                let ty = self.element(spot, true)?.ty;
                self.busy.remove(&spot);
                ty
            }
            _ => Type::Complex(0),
        };
        let mut keys = Vec::new();
        for (s, kind) in self.inside(at).into_iter().filter(|s| matches!(s.1, "unique" | "key" | "keyref")) {
            let (mut selector, mut fields) = (None, Vec::new());
            for (part, what) in self.inside(s) {
                let path = self.attr(part, "xpath").unwrap_or("");
                let spaces = self.scope(part);
                let Some(e) = xpath::compile(path, &spaces, false) else {
                    return self.error(part, &format!("XPath nicht verstanden: {path}"));
                };
                match what {
                    "selector" => selector = Some(e),
                    _ => fields.push(e),
                }
            }
            let Some(selector) = selector else { return self.error(s, "ohne selector") };
            let refer = match self.attr(s, "refer") {
                Some(r) => Some(self.name(s, r)?),
                None => None,
            };
            let name = (self.docs[s.0].target.clone(), self.attr(s, "name").unwrap_or("").to_string());
            keys.push(Key { name, refer, all_needed: kind == "key", selector, fields });
        }
        let yes = |n| matches!(self.attr(at, n), Some("true" | "1"));
        let fixed = self.attr(at, "fixed").map(String::from);
        Ok(Element { name, ty, fixed, nillable: yes("nillable"), is_abstract: yes("abstract"), keys, instead_of })
    }
    fn scope(&self, at: Spot) -> Vec<(String, String)> {
        let t = self.docs[at.0].t;
        let up = std::iter::successors(Some(at.1), |&n| t[n].parent);
        let mut all: Vec<_> = up
            .flat_map(|n| t[n].attrs.iter().map(|&a| &t[a]).filter(|a| a.declares()))
            .filter_map(|a| a.name.strip_prefix("xmlns:").map(|p| (p.to_string(), a.value.clone())))
            .collect();
        all.reverse(); // die nächste Erklärung steht hinten und gewinnt
        all
    }
    /// Zusammengesetzten Typ auf seinem reservierten Platz ausfüllen
    fn fill(&mut self, id: usize) -> Made<()> {
        let Some(at) = self.pending.remove(&id) else {
            return match self.rules.complexes[id] {
                Some(_) => Ok(()),
                None => Err("Schema: Ein Typ leitet sich von sich selbst ab".into()),
            };
        };
        let yes = |at, n| matches!(self.attr(at, n), Some("true" | "1"));
        let mut c = Complex {
            uses: Vec::new(),
            any: None,
            content: Content::Empty,
            mixed: yes(at, "mixed"),
            is_abstract: yes(at, "abstract"),
            base: None,
        };
        let model = |me: &mut Self, at: Spot| -> Made<Content> {
            let found = me.inside(at).into_iter().find(|s| matches!(s.1, "sequence" | "choice" | "all" | "group"));
            let p = found.map(|(s, kind)| me.particle(s, kind)).transpose()?.flatten();
            Ok(p.map_or(Content::Empty, Content::Model))
        };
        let derived = self.inside(at).into_iter().find(|s| matches!(s.1, "simpleContent" | "complexContent"));
        let Some((outer, kind)) = derived else {
            c.content = model(self, at)?;
            self.uses(at, &mut c.uses, &mut c.any)?;
            self.rules.complexes[id] = Some(c);
            return Ok(());
        };
        c.mixed |= yes(outer, "mixed");
        let [(how, way)] = self.inside(outer)[..] else { return self.error(outer, "braucht genau eine Ableitung") };
        let Some(b) = self.attr(how, "base") else { return self.error(how, "ohne Grundtyp") };
        let base = self.type_named(how, b)?;
        c.base = Some(base);
        let mut before = Content::Empty;
        if let Type::Complex(b) = base {
            self.fill(b)?;
            let old = self.rules.complexes[b].clone().unwrap();
            before = old.content;
            if b != 0 {
                (c.uses, c.any) = (old.uses, if way == "extension" { old.any } else { None });
            }
        }
        c.content = if kind == "simpleContent" {
            let own = match (base, &before) {
                (Type::Simple(s), _) => s,
                (_, Content::Simple(s)) => *s,
                _ => return self.error(how, "der Grundtyp hat keinen einfachen Inhalt"),
            };
            match (way, self.inside(how).first()) {
                ("restriction", Some(&(s, "simpleType"))) => {
                    let inner = self.simple(s)?;
                    Content::Simple(self.restrict(how, inner)?)
                }
                ("restriction", _) => Content::Simple(self.restrict(how, own)?),
                _ => Content::Simple(own),
            }
        } else {
            match (before, model(self, how)?) {
                (Content::Model(a), Content::Model(b)) if way == "extension" => {
                    Content::Model(Particle { least: 1, most: 1, term: Term::Sequence(vec![a, b]) })
                }
                (before, Content::Empty) if way == "extension" => before,
                (_, own) => own,
            }
        };
        self.uses(how, &mut c.uses, &mut c.any)?;
        self.rules.complexes[id] = Some(c);
        Ok(())
    }
}

impl Rules {
    /// Schemas zusammen lesen; sie dürfen sich aufeinander beziehen
    pub fn load(schemas: &[&Tree]) -> Made<Rules> {
        let any = || Wild { spaces: Spaces::Any, strict: false, skip: false };
        let anything = Complex {
            uses: Vec::new(),
            any: Some(any()),
            content: Content::Model(Particle { least: 0, most: u32::MAX, term: Term::Any(any()) }),
            mixed: true,
            is_abstract: false,
            base: None,
        };
        let white = |k: &str| match k {
            "string" | "anySimpleType" => White::Keep,
            "normalizedString" => White::Replace,
            _ => White::Collapse,
        };
        let simple = |b: &'static str| Simple { variety: Variety::Builtin(b), white: Some(white(b)), facets: Facets::default() };
        let mut l = Loader {
            docs: Vec::new(),
            rules: Rules {
                simples: BUILTIN.iter().map(|b| simple(b)).collect(),
                complexes: vec![Some(anything)],
                elements: Vec::new(),
                globals: HashMap::new(),
                types: HashMap::new(),
                attributes: HashMap::new(),
                targets: HashSet::new(),
            },
            named: HashMap::new(),
            busy: HashSet::new(),
            pending: HashMap::new(),
        };
        let xs = |n: &str| (XS.to_string(), n.to_string());
        for b in BUILTIN {
            let id = l.builtin(b);
            l.rules.types.insert(xs(b), Type::Simple(id));
        }
        l.rules.types.insert(xs("anyType"), Type::Complex(0));
        let mut globals = Vec::new();
        for (i, t) in schemas.iter().enumerate() {
            let root = root(t).ok_or("das Dokument ist kein XML-Schema")?;
            let get = |n| t.attribute(root, n, "").map(|a| t[a].value.trim());
            let target = target(t).unwrap_or_default();
            let qualified = |n| get(n) == Some("qualified");
            l.rules.targets.insert(target.clone());
            l.docs.push(Doc {
                t,
                target: target.clone(),
                elements: qualified("elementFormDefault"),
                attributes: qualified("attributeFormDefault"),
            });
            for (at, kind) in l.inside((i, root)) {
                let kind = match kind {
                    "import" | "notation" => continue,
                    "simpleType" | "complexType" => "type",
                    "element" => "element",
                    "attribute" => "attribute",
                    "group" => "group",
                    "attributeGroup" => "attributeGroup",
                    _ => return l.error(at, "gibt es noch nicht"),
                };
                let Some(name) = l.attr(at, "name") else { return l.error(at, "ohne Namen") };
                let name = (target.clone(), name.to_string());
                if l.named.insert((kind, name.clone()), at).is_some() {
                    return l.error(at, "gibt es zweimal");
                }
                if kind == "element" {
                    l.rules.globals.insert(name, l.rules.elements.len());
                    globals.push((l.rules.elements.len(), at));
                    l.rules.elements.push(None);
                }
            }
        }
        for (id, at) in globals {
            let e = l.element(at, true)?;
            l.rules.elements[id] = Some(e);
        }
        let mut rest: Vec<_> = l.named.iter().map(|(k, &at)| (k.clone(), at)).collect();
        rest.sort_by_key(|r| r.1); // damit ein Fehler immer derselbe ist
        for ((kind, name), at) in rest {
            match kind {
                "attribute" => {
                    let u = l.attribute(at, true)?;
                    l.rules.attributes.insert(name, u);
                }
                // Auch Typen, die nur über xsi:type vorkommen
                "type" if !l.rules.types.contains_key(&name) => {
                    if l.node(at).local() == "complexType" {
                        let id = l.rules.complexes.len();
                        l.rules.complexes.push(None);
                        l.pending.insert(id, at);
                        l.rules.types.insert(name, Type::Complex(id));
                    } else {
                        l.busy.insert(at);
                        let id = l.simple(at)?;
                        l.rules.types.insert(name, Type::Simple(id));
                    }
                }
                _ => {}
            }
        }
        while let Some(&id) = l.pending.keys().min() {
            l.fill(id)?;
        }
        Ok(l.rules)
    }
    fn element(&self, id: usize) -> &Element {
        self.elements[id].as_ref().unwrap()
    }
    fn complex(&self, id: usize) -> &Complex {
        self.complexes[id].as_ref().unwrap()
    }
    /// Eingebauter Typ, von dem ein einfacher Typ abstammt
    fn builtin(&self, mut id: usize) -> &'static str {
        loop {
            match &self.simples[id].variety {
                Variety::Builtin(b) => return b,
                Variety::Restriction(b) => id = *b,
                Variety::List(_) => return "list",
                Variety::Union(_) => return "union",
            }
        }
    }
    fn normal(&self, mut id: usize, s: &str) -> String {
        let white = loop {
            match (&self.simples[id].white, &self.simples[id].variety) {
                (Some(w), _) => break *w,
                (None, Variety::Restriction(b)) => id = *b,
                _ => break White::Keep,
            }
        };
        match white {
            White::Keep => s.into(),
            White::Replace => s.replace(['\t', '\n', '\r'], " "),
            White::Collapse => s.split([' ', '\t', '\n', '\r']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "),
        }
    }
    /// Gleicher Wert, auch bei anderer Schreibweise (`1` und `true`, `1.0` und `1`)
    fn same(&self, kind: &str, a: &str, b: &str) -> bool {
        match kind {
            k if is_number(k) => compare(a, b) == Some(Ordering::Equal),
            "boolean" => matches!(a, "true" | "1") == matches!(b, "true" | "1"),
            "float" | "double" => a == b || a.parse::<f64>().ok().is_some_and(|a| b.parse() == Ok(a)),
            "hexBinary" => a.eq_ignore_ascii_case(b),
            _ => a == b,
        }
    }
    fn value(&self, id: usize, raw: &str) -> bool {
        let s = &self.normal(id, raw);
        let me = &self.simples[id];
        let kind = self.builtin(id);
        let fits = match &me.variety {
            Variety::Builtin(b) => return builtin_fits(b, s),
            Variety::Restriction(b) => self.value(*b, s),
            Variety::List(item) => s.split(' ').filter(|w| !w.is_empty()).all(|w| self.value(*item, w)),
            Variety::Union(all) => all.iter().any(|t| self.value(*t, raw)),
        };
        let f = &me.facets;
        let length = match kind {
            "list" | "IDREFS" | "ENTITIES" | "NMTOKENS" => s.split(' ').filter(|w| !w.is_empty()).count(),
            "hexBinary" => s.len() / 2,
            "base64Binary" => {
                let s: String = s.split(' ').collect();
                (s.len() / 4 * 3).saturating_sub(s.len() - s.trim_end_matches('=').len())
            }
            _ => s.encode_utf16().count(),
        };
        let bound = |(v, side, own): &(String, Ordering, bool)| {
            let o = if is_number(kind) {
                compare(s, v)
            } else {
                s.replace("INF", "inf").parse::<f64>().ok().zip(v.replace("INF", "inf").parse().ok()).and_then(|(a, b)| a.partial_cmp(&b))
            };
            o == Some(*side) || *own && o == Some(Ordering::Equal)
        };
        let digits = decimal(s).map_or((0, 0), |d| (d.1.len() + d.2.len(), d.2.len()));
        fits && (f.patterns.is_empty() || f.patterns.iter().any(|p| p.is_match(s)))
            && (f.values.is_empty() || f.values.iter().any(|v| self.same(kind, s, &self.normal(id, v))))
            && f.length.is_none_or(|n| length == n)
            && f.least.is_none_or(|n| length >= n)
            && f.most.is_none_or(|n| length <= n)
            && f.bounds.iter().all(bound)
            && f.digits.is_none_or(|n| digits.0 <= n)
            && f.fraction.is_none_or(|n| digits.1 <= n)
    }
    /// Stammt `t` von `from` ab oder ist es derselbe Typ?
    fn derives(&self, mut t: Type, from: Type) -> bool {
        loop {
            if t == from || from == Type::Complex(0) {
                return true;
            }
            t = match t {
                Type::Complex(c) => match self.complex(c).base {
                    Some(b) => b,
                    None => return false,
                },
                Type::Simple(s) => match &self.simples[s].variety {
                    Variety::Restriction(b) => Type::Simple(*b),
                    _ => return from == Type::Simple(0),
                },
            };
        }
    }
    /// Kennt eines der Schemas diesen Namensraum?
    pub fn covers(&self, uri: &str) -> bool {
        self.targets.contains(uri)
    }
}

// ---- Prüfen --------------------------------------------------------------------------------------

struct Check<'a> {
    t: &'a Tree,
    r: &'a Rules,
    order: Vec<u32>,
    ids: RefCell<HashSet<String>>,
    pointers: RefCell<Vec<(String, Id)>>,
}
type Checked = Result<(), Invalid>;

fn bad<T>(code: u32, node: Id, reason: String) -> Result<T, Invalid> {
    Err(Invalid { code, node, reason })
}
impl Check<'_> {
    fn name(&self, n: Id) -> Name {
        (self.t[n].uri.clone(), self.t[n].local().to_string())
    }
    fn label(&self, n: Id) -> String {
        let n = &self.t[n];
        if n.uri.is_empty() {
            format!("'{}'", n.local())
        } else {
            format!("'{{{}}}{}'", n.uri, n.local())
        }
    }
    fn value(&self, ty: usize, s: &str, at: Id) -> Checked {
        if !self.r.value(ty, s) {
            let short: String = s.chars().take(80).collect();
            let what = nocta_i18n::pick("hat keinen erlaubten Wert", "has an invalid value");
            return bad(BAD_VALUE, at, format!("{} {what}: '{short}'", self.label(at)));
        }
        let s = self.r.normal(ty, s);
        match self.r.builtin(ty) {
            "ID" if !self.ids.borrow_mut().insert(s.clone()) => {
                return bad(INVALID, at, format!("{}: '{s}'", nocta_i18n::pick("Kennung doppelt vergeben", "Duplicate ID")))
            }
            "IDREF" | "IDREFS" => self.pointers.borrow_mut().extend(s.split(' ').map(|w| (w.to_string(), at))),
            _ => {}
        }
        Ok(())
    }
    fn fixed(&self, ty: usize, fixed: &Option<String>, s: &str, at: Id) -> Checked {
        let r = self.r;
        match fixed {
            Some(f) if !r.same(r.builtin(ty), &r.normal(ty, f), &r.normal(ty, s)) => {
                let what = nocta_i18n::pick("muss diesen Wert haben", "must have the fixed value");
                bad(BAD_VALUE, at, format!("{} {what}: '{f}'", self.label(at)))
            }
            _ => Ok(()),
        }
    }
    fn attributes(&self, n: Id, uses: &[Use], any: &Option<Wild>) -> Checked {
        for &a in &self.t[n].attrs {
            let x = &self.t[a];
            if x.declares() || x.uri == XSI {
                continue;
            }
            let one = |u: &Use| self.value(u.ty, &x.value, a).and_then(|_| self.fixed(u.ty, &u.fixed, &x.value, a));
            if let Some(u) = uses.iter().find(|u| u.name.1 == x.local() && u.name.0 == x.uri) {
                one(u)?;
                continue;
            }
            match any {
                Some(w) if w.allows(&x.uri) => match self.r.attributes.get(&self.name(a)) {
                    _ if w.skip => {}
                    Some(u) => one(u)?,
                    None if !w.strict => {}
                    None => return bad(UNKNOWN_ATTRIBUTE, a, self.unknown_attribute(a, n)),
                },
                _ => return bad(UNKNOWN_ATTRIBUTE, a, self.unknown_attribute(a, n)),
            }
        }
        match uses.iter().find(|u| u.required && self.t.attribute(n, &u.name.1, &u.name.0).is_none()) {
            Some(u) => {
                let what = nocta_i18n::pick("fehlt an", "is missing on");
                bad(
                    MISSING_ATTRIBUTE,
                    n,
                    format!("{} '{}' {what} {}", nocta_i18n::pick("Attribut", "Required attribute"), u.name.1, self.label(n)),
                )
            }
            None => Ok(()),
        }
    }
    fn unknown_attribute(&self, a: Id, n: Id) -> String {
        let what = nocta_i18n::pick("ist hier nicht vorgesehen, an", "is not defined on");
        format!("{} {} {what} {}", nocta_i18n::pick("Attribut", "The attribute"), self.label(a), self.label(n))
    }

    /// Darf das Element `n` hier für die Regel `id` stehen? Auch als Vertreter seiner Gruppe.
    fn stands_for(&self, n: Id, id: usize) -> Option<usize> {
        let (x, want) = (&self.t[n], &self.r.element(id).name);
        if x.local() == want.1 && x.uri == want.0 {
            return Some(id);
        }
        if self.r.globals.get(want) != Some(&id) {
            return None;
        }
        let own = *self.r.globals.get(&self.name(n))?;
        let mut head = self.r.element(own).instead_of.as_ref();
        for _ in 0..100 {
            let h = head?;
            if h == want {
                return Some(own);
            }
            head = self.r.element(*self.r.globals.get(h)?).instead_of.as_ref();
        }
        None
    }
    /// Wo ein Bestandteil enden kann, der bei `from` beginnt. `far` merkt sich, wie weit überhaupt etwas passte.
    fn ends(&self, p: &Particle, kids: &[Id], from: usize, far: &Cell<usize>) -> BTreeSet<usize> {
        let (mut done, mut now) = (BTreeSet::new(), BTreeSet::from([from]));
        if p.least == 0 {
            done.insert(from);
        }
        let mut count = 0;
        while count < p.most && !now.is_empty() {
            let mut next = BTreeSet::new();
            for &at in &now {
                next.extend(self.once(&p.term, kids, at, far));
            }
            count += 1;
            // Ohne Fortschritt ist jede weitere Runde gleich: Die nötige Anzahl ist damit auch erreicht
            let stuck = next == now;
            if count >= p.least || stuck {
                next.retain(|e| done.insert(*e));
            }
            if stuck {
                break;
            }
            now = next;
        }
        done
    }
    fn once(&self, term: &Term, kids: &[Id], from: usize, far: &Cell<usize>) -> BTreeSet<usize> {
        let step = |hit: bool| {
            if !hit {
                return BTreeSet::new();
            }
            far.set(far.get().max(from + 1));
            BTreeSet::from([from + 1])
        };
        match term {
            Term::Element(id) => step(kids.get(from).is_some_and(|&n| self.stands_for(n, *id).is_some())),
            Term::Any(w) => step(kids.get(from).is_some_and(|&n| w.allows(&self.t[n].uri))),
            Term::Choice(all) => all.iter().flat_map(|p| self.ends(p, kids, from, far)).collect(),
            Term::Sequence(all) => {
                all.iter().fold(BTreeSet::from([from]), |now, p| now.into_iter().flat_map(|at| self.ends(p, kids, at, far)).collect())
            }
            Term::All(all) => {
                let mut open: Vec<&Particle> = all.iter().collect();
                let mut at = from;
                while let Some(&n) = kids.get(at) {
                    let fits = |p: &&Particle| matches!(p.term, Term::Element(id) if self.stands_for(n, id).is_some());
                    let Some(i) = open.iter().position(fits) else { break };
                    open.remove(i);
                    at += 1;
                }
                far.set(far.get().max(at));
                if open.iter().any(|p| p.least > 0) {
                    BTreeSet::new()
                } else {
                    BTreeSet::from([at])
                }
            }
        }
    }
    /// Regel, die in diesem Inhalt für ein Kind gilt. Gleichnamige Elemente haben dort immer denselben Typ.
    fn rule(&self, p: &Particle, n: Id) -> Option<Result<usize, Wild>> {
        match &p.term {
            Term::Element(id) => self.stands_for(n, *id).map(Ok),
            Term::Any(w) => w.allows(&self.t[n].uri).then(|| Err(w.clone())),
            Term::Sequence(all) | Term::Choice(all) | Term::All(all) => {
                let mut wild = None;
                for p in all {
                    match self.rule(p, n) {
                        Some(Ok(id)) => return Some(Ok(id)),
                        w => wild = wild.or(w),
                    }
                }
                wild
            }
        }
    }
    fn element(&self, n: Id, rule: usize) -> Checked {
        let e = self.r.element(rule);
        if e.is_abstract {
            let what = nocta_i18n::pick("ist nur ein Platzhalter und darf nicht selbst vorkommen", "is abstract and cannot be used");
            return bad(INVALID, n, format!("{} {what}", self.label(n)));
        }
        let mut ty = e.ty;
        if let Some(a) = self.t.attribute(n, "type", XSI) {
            let s = self.t[a].value.trim();
            let (p, local) = s.split_once(':').unwrap_or(("", s));
            let known = self.t.namespace(n, p).and_then(|u| self.r.types.get(&(u, local.to_string()))).copied();
            match known.filter(|&t| self.r.derives(t, ty)) {
                Some(t) => ty = t,
                None => {
                    return bad(
                        BAD_VALUE,
                        a,
                        format!("{}: '{s}'", nocta_i18n::pick("Unbekannter oder unpassender Typ", "Unknown or unsuitable type")),
                    )
                }
            }
        }
        let nil = self.t.attribute(n, "nil", XSI).is_some_and(|a| matches!(self.t[a].value.trim(), "true" | "1"));
        if nil {
            if !e.nillable || !self.t[n].children.is_empty() {
                return bad(
                    INVALID,
                    n,
                    format!("{} {}", self.label(n), nocta_i18n::pick("darf nicht leer erklärt sein (nil)", "cannot be nil")),
                );
            }
            return match ty {
                Type::Complex(c) => self.attributes(n, &self.r.complex(c).uses, &self.r.complex(c).any),
                Type::Simple(_) => self.attributes(n, &[], &None),
            };
        }
        let children = &self.t[n].children;
        let kids: Vec<Id> = children.iter().copied().filter(|&c| self.t[c].kind == Kind::Element).collect();
        let unexpected = |k: Id| {
            let what = nocta_i18n::pick("ist an dieser Stelle nicht erlaubt, in", "is unexpected according to the content model of");
            bad(UNEXPECTED, k, format!("{} {} {what} {}", nocta_i18n::pick("Element", "Element"), self.label(k), self.label(n)))
        };
        let text = |s: usize| {
            if let Some(&k) = kids.first() {
                return unexpected(k);
            }
            let v = self.t.string(n);
            self.value(s, &v, n)?;
            self.fixed(s, &e.fixed, &v, n)
        };
        match ty {
            Type::Simple(s) => {
                self.attributes(n, &[], &None)?;
                text(s)?;
            }
            Type::Complex(c) => {
                let c = self.r.complex(c);
                if c.is_abstract {
                    let what = nocta_i18n::pick("hat einen Typ, der nur ein Platzhalter ist", "has an abstract type");
                    return bad(INVALID, n, format!("{} {what}", self.label(n)));
                }
                self.attributes(n, &c.uses, &c.any)?;
                let loose = |&&x: &&Id| self.t[x].has_text() && !self.t[x].value.trim_matches([' ', '\t', '\r', '\n']).is_empty();
                if let (false, false, Some(&x)) = (c.mixed, matches!(c.content, Content::Simple(_)), children.iter().find(loose)) {
                    let what = nocta_i18n::pick("darf keinen Text enthalten", "cannot contain text");
                    return bad(UNEXPECTED, x, format!("{} {what}", self.label(n)));
                }
                match &c.content {
                    Content::Simple(s) => text(*s)?,
                    Content::Empty => {
                        if let Some(&k) = kids.first() {
                            return unexpected(k);
                        }
                    }
                    Content::Model(p) => {
                        let far = Cell::new(0);
                        if !self.ends(p, &kids, 0, &far).contains(&kids.len()) {
                            if let Some(&k) = kids.get(far.get()) {
                                return unexpected(k);
                            }
                            let what = nocta_i18n::pick("ist unvollständig, es fehlt ein Element", "has incomplete content");
                            return bad(INCOMPLETE, n, format!("{} {what}", self.label(n)));
                        }
                        for &k in &kids {
                            match self.rule(p, k) {
                                Some(Ok(id)) => self.element(k, id)?,
                                Some(Err(w)) if !w.skip => self.free(k, w.strict)?,
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        self.keys(n, &e.keys)
    }
    /// Element unter einem Platzhalter (`xs:any`)
    fn free(&self, n: Id, strict: bool) -> Checked {
        match self.r.globals.get(&self.name(n)) {
            Some(&id) => self.element(n, id),
            None if strict => bad(
                UNDECLARED,
                n,
                format!("{} {}", self.label(n), nocta_i18n::pick("ist in keinem Schema erklärt", "is used but not declared")),
            ),
            None => self.t[n].children.iter().filter(|&&c| self.t[c].kind == Kind::Element).try_for_each(|&c| self.free(c, false)),
        }
    }
    fn find(&self, e: &Expr, at: Id) -> Vec<Id> {
        let (keys, spaces) = (HashMap::new(), HashMap::new());
        let w = World { variable: &|_| None, keys: &keys, spaces: &spaces, order: &self.order, current: at };
        match xpath::evaluate_in(self.t, e, Place { node: at, position: 1, size: 1 }, w) {
            Some(Value::Nodes(n)) => n,
            _ => Vec::new(),
        }
    }
    fn keys(&self, n: Id, keys: &[Key]) -> Checked {
        let mut known: HashMap<&Name, HashSet<Vec<String>>> = HashMap::new();
        for late in [false, true] {
            for k in keys.iter().filter(|k| k.refer.is_some() == late) {
                let mut seen = HashSet::new();
                for x in self.find(&k.selector, n) {
                    let row: Vec<Option<String>> = k.fields.iter().map(|f| self.find(f, x).first().map(|&v| self.t.string(v))).collect();
                    let whole: Option<Vec<String>> = row.into_iter().collect();
                    let wrong = |de, en| bad(INVALID, x, format!("{} ({}): {}", self.label(x), k.name.1, nocta_i18n::pick(de, en)));
                    match (whole, &k.refer) {
                        (None, None) if k.all_needed => return wrong("ein Feld des Schlüssels fehlt", "a key field is missing"),
                        (None, _) => {}
                        (Some(v), Some(r)) => {
                            if !known.get(r).is_some_and(|s| s.contains(&v)) {
                                return wrong("der Verweis führt ins Leere", "the key reference does not match any key");
                            }
                        }
                        (Some(v), None) => {
                            if !seen.insert(v) {
                                return wrong("der Schlüssel kommt doppelt vor", "duplicate key sequence");
                            }
                        }
                    }
                }
                known.insert(&k.name, seen);
            }
        }
        Ok(())
    }
}

/// Dokument oder einzelnes Element prüfen
pub fn validate(t: &Tree, at: Id, rules: &Rules) -> Checked {
    let root = if t[at].kind == Kind::Element { Some(at) } else { t.document_element() };
    let Some(root) = root else { return bad(INVALID, ROOT, nocta_i18n::pick("Das Dokument ist leer", "The document is empty").into()) };
    let c = Check { t, r: rules, order: xpath::order(t, root), ids: RefCell::default(), pointers: RefCell::default() };
    if !rules.covers(&t[root].uri) {
        return bad(
            NO_SCHEMA,
            root,
            format!("{} {}", c.label(root), nocta_i18n::pick("gehört zu keinem der Schemas", "has no matching schema")),
        );
    }
    c.free(root, true)?;
    let (ids, pointers) = (c.ids.take(), c.pointers.take());
    match pointers.iter().find(|p| !ids.contains(&p.0)) {
        Some((id, node)) if at == ROOT => {
            bad(INVALID, *node, format!("{}: '{id}'", nocta_i18n::pick("Verweis auf eine fehlende Kennung", "Reference to undeclared ID")))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tree::tests::tree;
    use super::*;

    fn rules(body: &str) -> Made<Rules> {
        let head =
            "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns='u:t' targetNamespace='u:t' elementFormDefault='qualified'>";
        Rules::load(&[&tree(&format!("{head}{body}</xs:schema>"))])
    }
    /// 0 bei einem gültigen Dokument, sonst die Fehlerzahl
    fn check(r: &Rules, doc: &str) -> u32 {
        validate(&tree(doc), ROOT, r).err().map_or(0, |e| e.code)
    }

    #[test]
    fn structure_and_attributes() {
        let r = rules(
            "<xs:element name='list'><xs:complexType><xs:sequence><xs:element name='head' type='xs:string' minOccurs='0'/>\
             <xs:choice maxOccurs='unbounded'><xs:element name='a' type='A'/><xs:element ref='b'/></xs:choice></xs:sequence>\
             <xs:attribute name='n' type='xs:unsignedByte' use='required'/><xs:attribute name='f' fixed='1' type='xs:boolean'/></xs:complexType></xs:element>\
             <xs:element name='b'><xs:complexType><xs:all><xs:element name='x' type='xs:int'/><xs:element name='y' minOccurs='0'/></xs:all></xs:complexType></xs:element>\
             <xs:complexType name='A'><xs:simpleContent><xs:extension base='xs:token'><xs:attribute name='k' type='xs:ID'/></xs:extension></xs:simpleContent></xs:complexType>\
             <xs:complexType name='A2'><xs:simpleContent><xs:extension base='A'><xs:attribute name='l'/></xs:extension></xs:simpleContent></xs:complexType>",
        )
        .unwrap();
        let doc = |attrs: &str, body: &str| check(&r, &format!("<list xmlns='u:t' xmlns:i='{XSI}' {attrs}>{body}</list>"));
        assert_eq!(doc("n='7' f='true'", "<head/><a k='q'>t</a><b><y><z xmlns='u:z'/></y><x> 5 </x></b><a k='r'/>"), 0);
        assert_eq!(doc("n='7'", "<a i:type='A2' l='1'/>"), 0);
        assert_eq!(doc("n='7'", "<a l='1'/>"), UNKNOWN_ATTRIBUTE);
        assert_eq!(doc("n='7'", "<a/><head/>"), UNEXPECTED);
        assert_eq!(doc("n='7'", "<head/>"), INCOMPLETE);
        assert_eq!(doc("n='7'", "<b><y/></b>"), INCOMPLETE);
        assert_eq!(doc("n='7'", "text<a/>"), UNEXPECTED);
        assert_eq!(doc("n='256'", "<a/>"), BAD_VALUE);
        assert_eq!(doc("n='7' f='0'", "<a/>"), BAD_VALUE);
        assert_eq!(doc("", "<a/>"), MISSING_ATTRIBUTE);
        assert_eq!(doc("n='7'", "<a k='q'/><a k='q'/>"), INVALID);
        assert_eq!(check(&r, "<other xmlns='u:t'/>"), UNDECLARED);
        assert_eq!(check(&r, "<list/>"), NO_SCHEMA);
        // Viele gleiche Kinder dürfen nicht quadratisch dauern
        assert_eq!(doc("n='7'", &"<a/>".repeat(20_000)), 0);
    }

    #[test]
    fn values_keys_and_groups() {
        let r = rules(
            "<xs:element name='r'><xs:complexType><xs:sequence><xs:group ref='G' maxOccurs='unbounded'/></xs:sequence></xs:complexType>\
             <xs:unique name='U'><xs:selector xpath='t:v' xmlns:t='u:t'/><xs:field xpath='@id'/></xs:unique></xs:element>\
             <xs:group name='G'><xs:choice><xs:element name='v'><xs:complexType><xs:simpleContent><xs:restriction base='V'><xs:maxLength value='4'/>\
             </xs:restriction></xs:simpleContent></xs:complexType></xs:element><xs:element ref='head'/><xs:any namespace='##other' processContents='lax'/></xs:choice></xs:group>\
             <xs:complexType name='V'><xs:simpleContent><xs:extension base='P'><xs:attribute name='id'/></xs:extension></xs:simpleContent></xs:complexType>\
             <xs:simpleType name='P'><xs:restriction base='xs:string'><xs:pattern value='[a-z-[aeiou]]+\\d*'/><xs:pattern value='#'/></xs:restriction></xs:simpleType>\
             <xs:element name='head' type='N' abstract='true'/><xs:element name='num' substitutionGroup='head'/>\
             <xs:simpleType name='N'><xs:restriction base='xs:decimal'><xs:minExclusive value='-1.5'/><xs:maxInclusive value='100'/></xs:restriction></xs:simpleType>",
        )
        .unwrap();
        let doc = |body: &str| check(&r, &format!("<r xmlns='u:t'>{body}</r>"));
        assert_eq!(doc("<v id='1'>bcd1</v><v id='2'>#</v><num>-1.49</num><num>1e2</num>"), BAD_VALUE);
        assert_eq!(doc("<v id='1'>bcd1</v><v id='2'>#</v><v>#</v><v>#</v><num>-1.49</num><num>100.0</num><q xmlns='u:q'><w/></q>"), 0);
        for wrong in ["<v>bcdf1</v>", "<v>bad</v>", "<num>-1.5</num>", "<num>100.01</num>"] {
            assert_eq!(doc(wrong), BAD_VALUE, "{wrong}");
        }
        assert_eq!(doc("<v id='1'>#</v><v id='1'>b</v>"), INVALID);
        assert_eq!(doc("<head>1</head>"), INVALID);
        for wrong in
            ["<xs:include/>", "<xs:element name='a' type='nix'/>", "<xs:simpleType name='s'><xs:restriction base='s'/></xs:simpleType>"]
        {
            assert!(rules(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn builtin_types_and_patterns() {
        for (kind, good, wrong) in [
            ("dateTime", "2026-12-26T12:00:00.5Z", "2026-02-30T12:00:00"),
            ("duration", "-P1Y2M3DT4H5M6.7S", "P1H"),
            ("gMonthDay", "--02-29", "--02-30"),
            ("language", "de-AT-1901", "deutschland1"),
            ("float", "-1.5E3", "1,5"),
            ("hexBinary", "0aFF", "0aF"),
            ("base64Binary", "TWE=", "TWE"),
            ("unsignedLong", "18446744073709551615", "18446744073709551616"),
            ("NCName", "a-b.c", "a:b"),
        ] {
            assert!(builtin_fits(kind, good) && !builtin_fits(kind, wrong), "{kind}");
        }
        let fits = |p: &str, s: &str| pattern(p).unwrap().is_match(s);
        assert!(fits(r"[^\uFDD0-\uFDEF\uFFF9-\uFFFF\p{IsPrivateUse}]+", "äb") && !fits(r"[^\p{IsPrivateUse}]+", "\u{E000}"));
        assert!(fits("[-_. A-Za-z0-9]+", "a-b. _9") && !fits("[-_. A-Za-z0-9]+", "a+b"));
        assert!(fits(r"[^!#$%'\(\)\*\+,/:;=\?@\[\\\]^_`\|]+", "Name mit ä") && !fits(r"[^!#$%'\(\)\*\+,/:;=\?@\[\\\]^_`\|]+", "a^b"));
        assert!(fits("a^$", "a^$") && !fits("a|b", "ab"));
        assert!(pattern("(?i)a").is_err() && pattern(r"\p{IsKlingon}").is_err());
    }
}
