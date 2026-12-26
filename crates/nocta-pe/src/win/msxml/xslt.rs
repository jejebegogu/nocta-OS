//! XSLT 1.0 über [`Tree`]: ein Dokument nach den Vorlagen eines anderen umformen.
//!
//! Quelle: W3C „XSL Transformations (XSLT) Version 1.0“, für `msxsl:node-set` die MSXML-Dokumentation von Microsoft.
//! Was fehlt (Einbinden anderer Vorlagen, `xsl:number`, Zahlenmuster, Attributgruppen, Ausgabe als HTML, Skripte), ist beim
//! Laden der Vorlage ein Fehler und fällt nie still weg.

use super::super::xmllite::{is_name, is_name_start, XMLNS_NS, XML_NS};
use super::tree::{Id, Kind, Tree, ROOT};
use super::xpath::{self, expanded, Expr, Place, Value, World};
use std::cell::Cell;
use std::collections::HashMap;

const XSL: &str = "http://www.w3.org/1999/XSL/Transform";
/// So tief dürfen Vorlagen sich gegenseitig rufen
const DEEPEST: u32 = 3000;

type Name = (String, String, String); // Präfix, Name, Adresse
type Spaces = Vec<(String, String)>;

/// Text mit Ausdrücken in geschweiften Klammern
enum Piece {
    Text(String),
    Expr(Expr),
}
enum Init {
    Select(Expr),
    Body(Vec<Do>),
}
struct Sort {
    by: Expr,
    number: Vec<Piece>,
    descending: Vec<Piece>,
}
enum Do {
    Text(String),
    ValueOf(Expr),
    CopyOf(Expr),
    Copy(Vec<Do>),
    Apply {
        select: Option<Expr>,
        mode: String,
        sorts: Vec<Sort>,
        with: Vec<(String, Init)>,
    },
    Call {
        name: String,
        with: Vec<(String, Init)>,
    },
    Each {
        select: Expr,
        sorts: Vec<Sort>,
        body: Vec<Do>,
    },
    /// Die erste Bedingung, die zutrifft; ohne Bedingung immer
    Choose(Vec<(Option<Expr>, Vec<Do>)>),
    Variable {
        name: String,
        value: Init,
        parameter: bool,
    },
    Element {
        name: Vec<Piece>,
        uri: Option<Vec<Piece>>,
        spaces: Spaces,
        body: Vec<Do>,
    },
    Attribute {
        name: Vec<Piece>,
        uri: Option<Vec<Piece>>,
        spaces: Spaces,
        body: Vec<Do>,
    },
    Literal {
        name: Name,
        spaces: Spaces,
        attrs: Vec<(Name, Vec<Piece>)>,
        body: Vec<Do>,
    },
    Comment(Vec<Do>),
    Instruction(Vec<Piece>, Vec<Do>),
    Message(Vec<Do>, bool),
}
struct Rule {
    pattern: Expr,
    rank: f64,
    mode: String,
    template: usize,
}
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Output {
    pub text: bool,
    pub omit_declaration: bool,
    pub encoding: Option<String>,
    pub standalone: Option<String>,
}
/// Eine geladene Vorlage
pub struct Style {
    templates: Vec<Vec<Do>>,
    named: HashMap<String, usize>,
    /// Die mit dem höchsten Vorrang zuerst
    rules: Vec<Rule>,
    globals: Vec<(String, Init, bool)>,
    keys: Vec<(String, Expr, Expr)>,
    pub output: Output,
    /// Kommt die Achse `namespace` vor? Nur dann lohnt es sich, ihre Knoten anzulegen.
    spaces: bool,
}

// ---- Laden ---------------------------------------------------------------------------------------

struct Loader<'a> {
    t: &'a Tree,
}
impl Loader<'_> {
    fn error<T>(&self, id: Id, what: &str) -> Result<T, String> {
        Err(format!("<{}>: {what}", self.t[id].name))
    }
    /// Namensräume, die an einem Element der Vorlage gelten
    fn spaces(&self, id: Id) -> Spaces {
        in_scope(self.t, id)
    }
    fn attr(&self, id: Id, name: &str) -> Option<&str> {
        self.t.attribute(id, name, "").map(|a| self.t[a].value.as_str())
    }
    fn need(&self, id: Id, name: &str) -> Result<&str, String> {
        self.attr(id, name).map_or_else(|| self.error(id, &format!("Attribut {name} fehlt")), Ok)
    }
    fn expr(&self, id: Id, text: &str) -> Result<Expr, String> {
        xpath::compile(text, &self.spaces(id), true).map_or_else(|| self.error(id, &format!("XPath nicht verstanden: {text}")), Ok)
    }
    fn maybe(&self, id: Id, name: &str) -> Result<Option<Expr>, String> {
        self.attr(id, name).map(|s| self.expr(id, s)).transpose()
    }
    fn name(&self, id: Id, name: &str) -> Result<String, String> {
        expanded(name.trim(), &self.spaces(id)).map_or_else(|| self.error(id, &format!("Präfix nicht erklärt: {name}")), Ok)
    }
    /// Attribut, in dem Ausdrücke stehen dürfen: `a{b}c`, `{{` steht für eine Klammer
    fn pieces(&self, id: Id, text: &str) -> Result<Vec<Piece>, String> {
        let (mut out, mut plain) = (Vec::new(), String::new());
        let c: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < c.len() {
            match c[i] {
                x @ ('{' | '}') if c.get(i + 1) == Some(&x) => {
                    plain.push(x);
                    i += 2;
                }
                '{' => {
                    let mut quote = None;
                    let mut end = i + 1;
                    while end < c.len() && (quote.is_some() || c[end] != '}') {
                        match quote {
                            None if matches!(c[end], '"' | '\'') => quote = Some(c[end]),
                            Some(q) if q == c[end] => quote = None,
                            _ => {}
                        }
                        end += 1;
                    }
                    if end == c.len() {
                        return self.error(id, &format!("Klammer nicht geschlossen: {text}"));
                    }
                    if !plain.is_empty() {
                        out.push(Piece::Text(std::mem::take(&mut plain)));
                    }
                    out.push(Piece::Expr(self.expr(id, &c[i + 1..end].iter().collect::<String>())?));
                    i = end + 1;
                }
                '}' => return self.error(id, &format!("einzelne Klammer: {text}")),
                x => {
                    plain.push(x);
                    i += 1;
                }
            }
        }
        if !plain.is_empty() {
            out.push(Piece::Text(plain));
        }
        Ok(out)
    }
    fn is(&self, id: Id, local: &str) -> bool {
        let n = &self.t[id];
        n.kind == Kind::Element && n.uri == XSL && n.local() == local
    }
    fn elements(&self, id: Id) -> impl Iterator<Item = Id> + '_ {
        self.t[id].children.iter().copied().filter(|&c| self.t[c].kind == Kind::Element)
    }
    fn init(&self, id: Id) -> Result<Init, String> {
        Ok(match self.maybe(id, "select")? {
            Some(_) if self.t[id].children.iter().any(|&c| !matches!(self.t[c].kind, Kind::Comment | Kind::Instruction)) => {
                return self.error(id, "select und Inhalt zugleich")
            }
            Some(e) => Init::Select(e),
            None => Init::Body(self.body(id)?),
        })
    }
    fn with(&self, id: Id) -> Result<Vec<(String, Init)>, String> {
        self.elements(id).filter(|&c| self.is(c, "with-param")).map(|c| Ok((self.name(c, self.need(c, "name")?)?, self.init(c)?))).collect()
    }
    fn sorts(&self, id: Id) -> Result<Vec<Sort>, String> {
        let one = |c| {
            Ok(Sort {
                by: self.expr(c, self.attr(c, "select").unwrap_or("."))?,
                number: self.pieces(c, self.attr(c, "data-type").unwrap_or("text"))?,
                descending: self.pieces(c, self.attr(c, "order").unwrap_or("ascending"))?,
            })
        };
        self.elements(id).filter(|&c| self.is(c, "sort")).map(one).collect()
    }
    fn mode(&self, id: Id) -> Result<String, String> {
        self.attr(id, "mode").map_or(Ok(String::new()), |m| self.name(id, m))
    }
    fn body(&self, id: Id) -> Result<Vec<Do>, String> {
        let mut out = Vec::new();
        for &c in &self.t[id].children {
            let n = &self.t[c];
            match n.kind {
                Kind::Text | Kind::CData if !n.value.trim_matches([' ', '\t', '\r', '\n']).is_empty() => {
                    out.push(Do::Text(n.value.clone()))
                }
                Kind::Element if n.uri == XSL => out.extend(self.instruction(c)?),
                Kind::Element => out.push(self.literal(c)?),
                _ => {}
            }
        }
        Ok(out)
    }
    fn literal(&self, id: Id) -> Result<Do, String> {
        let n = &self.t[id];
        let name = |x: &super::tree::Node| (x.prefix().to_string(), x.local().to_string(), x.uri.clone());
        let mut attrs = Vec::new();
        for &a in n.attrs.iter().filter(|&&a| !self.t[a].declares()) {
            match (self.t[a].uri == XSL, self.t[a].local()) {
                (true, "use-attribute-sets") => return self.error(id, "xsl:use-attribute-sets gibt es noch nicht"),
                (true, _) => {}
                _ => attrs.push((name(&self.t[a]), self.pieces(id, &self.t[a].value)?)),
            }
        }
        // Namensräume, die nur die Vorlage selbst braucht, gehören nicht ins Ergebnis
        let mut hidden = vec![XSL.to_string()];
        let spaces = self.spaces(id);
        for e in std::iter::successors(Some(id), |&e| self.t[e].parent) {
            let own = if self.t[e].uri == XSL { "" } else { XSL };
            for list in ["exclude-result-prefixes", "extension-element-prefixes"] {
                let given = self.t.attribute(e, list, own).map(|a| self.t[a].value.as_str()).unwrap_or("");
                for p in given.split_whitespace() {
                    let p = if p == "#default" { "" } else { p };
                    hidden.extend(spaces.iter().find(|s| s.0 == p).map(|s| s.1.clone()));
                }
            }
        }
        let spaces = spaces.into_iter().filter(|s| !hidden.contains(&s.1)).collect();
        Ok(Do::Literal { name: name(n), spaces, attrs, body: self.body(id)? })
    }
    fn instruction(&self, id: Id) -> Result<Option<Do>, String> {
        let pieces = |name| self.attr(id, name).map(|s| self.pieces(id, s)).transpose();
        let escaping = self.attr(id, "disable-output-escaping") == Some("yes");
        if escaping || self.attr(id, "use-attribute-sets").is_some() {
            return self.error(id, "disable-output-escaping und Attributgruppen gibt es noch nicht");
        }
        Ok(Some(match self.t[id].local() {
            "text" => Do::Text(self.t.string(id)),
            "value-of" => Do::ValueOf(self.expr(id, self.need(id, "select")?)?),
            "copy-of" => Do::CopyOf(self.expr(id, self.need(id, "select")?)?),
            "copy" => Do::Copy(self.body(id)?),
            "apply-templates" => {
                Do::Apply { select: self.maybe(id, "select")?, mode: self.mode(id)?, sorts: self.sorts(id)?, with: self.with(id)? }
            }
            "call-template" => Do::Call { name: self.name(id, self.need(id, "name")?)?, with: self.with(id)? },
            "for-each" => Do::Each { select: self.expr(id, self.need(id, "select")?)?, sorts: self.sorts(id)?, body: self.body(id)? },
            "if" => Do::Choose(vec![(Some(self.expr(id, self.need(id, "test")?)?), self.body(id)?)]),
            "choose" => {
                let mut all = Vec::new();
                for c in self.elements(id) {
                    if self.is(c, "when") {
                        all.push((Some(self.expr(c, self.need(c, "test")?)?), self.body(c)?));
                    } else if self.is(c, "otherwise") {
                        all.push((None, self.body(c)?));
                    } else {
                        return self.error(c, "gehört nicht in xsl:choose");
                    }
                }
                Do::Choose(all)
            }
            kind @ ("variable" | "param") => {
                Do::Variable { name: self.name(id, self.need(id, "name")?)?, value: self.init(id)?, parameter: kind == "param" }
            }
            kind @ ("element" | "attribute") => {
                let name = self.pieces(id, self.need(id, "name")?)?;
                let (uri, spaces, body) = (pieces("namespace")?, self.spaces(id), self.body(id)?);
                match kind {
                    "element" => Do::Element { name, uri, spaces, body },
                    _ => Do::Attribute { name, uri, spaces, body },
                }
            }
            "comment" => Do::Comment(self.body(id)?),
            "processing-instruction" => Do::Instruction(self.pieces(id, self.need(id, "name")?)?, self.body(id)?),
            "message" => Do::Message(self.body(id)?, self.attr(id, "terminate") == Some("yes")),
            "sort" | "with-param" | "fallback" => return Ok(None), // schon beim Elternelement gelesen
            _ => return self.error(id, "gibt es noch nicht"),
        }))
    }
}

/// Vorlage aus dem Knoten eines Dokuments laden (das Dokument oder `xsl:stylesheet` darin)
pub fn load(t: &Tree, at: Id) -> Result<Style, String> {
    let root = if t[at].kind == Kind::Element { Some(at) } else { t[at].children.iter().copied().find(|&c| t[c].kind == Kind::Element) };
    let root = root.ok_or("die Vorlage ist leer")?;
    let l = Loader { t };
    let mut s = Style {
        templates: Vec::new(),
        named: HashMap::new(),
        rules: Vec::new(),
        globals: Vec::new(),
        keys: Vec::new(),
        output: Output::default(),
        spaces: t.walk(root).iter().flat_map(|&n| &t[n].attrs).any(|&a| t[a].value.contains("namespace::")),
    };
    if !l.is(root, "stylesheet") && !l.is(root, "transform") {
        // Kurzform: Das Dokument ist selbst die einzige Vorlage
        if t.attribute(root, "version", XSL).is_none() {
            return l.error(root, "ist keine Vorlage");
        }
        s.templates.push(vec![l.literal(root)?]);
        s.rules.push(Rule { pattern: l.expr(root, "/")?, rank: 0.5, mode: String::new(), template: 0 });
        return Ok(s);
    }
    for c in l.elements(root).filter(|&c| t[c].uri == XSL) {
        match t[c].local() {
            "template" => {
                let at = s.templates.len();
                s.templates.push(l.body(c)?);
                if let Some(name) = l.attr(c, "name") {
                    if s.named.insert(l.name(c, name)?, at).is_some() {
                        return l.error(c, &format!("{name} gibt es zweimal"));
                    }
                }
                if let Some(m) = l.attr(c, "match") {
                    let Some(all) = xpath::pattern(m, &l.spaces(c)) else { return l.error(c, &format!("Muster nicht verstanden: {m}")) };
                    let rank = match l.attr(c, "priority") {
                        Some(p) => Some(p.trim().parse::<f64>().map_err(|_| format!("Vorrang ist keine Zahl: {p}"))?),
                        None => None,
                    };
                    let mode = l.mode(c)?;
                    s.rules.extend(all.into_iter().map(|(pattern, own)| Rule {
                        pattern,
                        rank: rank.unwrap_or(own),
                        mode: mode.clone(),
                        template: at,
                    }));
                }
            }
            kind @ ("variable" | "param") => s.globals.push((l.name(c, l.need(c, "name")?)?, l.init(c)?, kind == "param")),
            "output" => {
                match l.attr(c, "method") {
                    None | Some("xml") => {}
                    Some("text") => s.output.text = true,
                    Some(m) => return l.error(c, &format!("Ausgabe als {m} gibt es noch nicht")),
                }
                s.output.omit_declaration |= l.attr(c, "omit-xml-declaration") == Some("yes");
                s.output.encoding = l.attr(c, "encoding").map(String::from).or(s.output.encoding.take());
                s.output.standalone = l.attr(c, "standalone").map(String::from).or(s.output.standalone.take());
                if l.attr(c, "doctype-system").is_some() || l.attr(c, "cdata-section-elements").is_some() {
                    return l.error(c, "doctype-system und cdata-section-elements gibt es noch nicht");
                }
            }
            "key" => {
                let m = l.need(c, "match")?;
                let Some(all) = xpath::pattern(m, &l.spaces(c)) else { return l.error(c, &format!("Muster nicht verstanden: {m}")) };
                for (pattern, _) in all {
                    s.keys.push((l.name(c, l.need(c, "name")?)?, pattern, l.expr(c, l.need(c, "use")?)?));
                }
            }
            _ => return l.error(c, "gibt es noch nicht"),
        }
    }
    // Bei gleichem Vorrang gewinnt die zuletzt genannte Vorlage
    s.rules.reverse();
    s.rules.sort_by(|a, b| b.rank.total_cmp(&a.rank));
    Ok(s)
}

/// Namensräume, die an einem Element gelten, ohne `xml`
fn in_scope(t: &Tree, id: Id) -> Spaces {
    let mut all: Spaces = Vec::new();
    for e in std::iter::successors(Some(id), |&e| t[e].parent) {
        add_spaces(t, e, &mut all);
    }
    all.retain(|s| !s.1.is_empty()); // xmlns="" hebt nur auf
    all
}
/// Was ein Element selbst erklärt oder mit seinem Namen stillschweigend voraussetzt; schon Bekanntes geht vor
fn add_spaces(t: &Tree, e: Id, all: &mut Spaces) {
    let attrs = || t[e].attrs.iter().map(|&a| &t[a]);
    let declared = attrs().filter(|a| a.declares()).map(|a| (a.name.strip_prefix("xmlns:").unwrap_or(""), &a.value));
    let used =
        std::iter::once(&t[e]).filter(|e| e.kind == Kind::Element).chain(attrs().filter(|a| !a.declares() && !a.prefix().is_empty()));
    for (p, uri) in declared.chain(used.map(|n| (n.prefix(), &n.uri))) {
        if p != "xml" && !all.iter().any(|s| s.0 == p) {
            all.push((p.into(), uri.clone()));
        }
    }
}

// ---- Ergebnis aufbauen ----------------------------------------------------------------------------

struct Builder {
    t: Tree,
    open: Vec<Id>,
    /// Namensräume, die im Ergebnis an dieser Stelle gelten
    scope: Spaces,
    marks: Vec<usize>,
}
impl Builder {
    fn new() -> Builder {
        Builder { t: Tree::new(), open: vec![ROOT], scope: Vec::new(), marks: Vec::new() }
    }
    fn top(&self) -> Id {
        *self.open.last().unwrap()
    }
    fn put(&mut self, kind: Kind, name: &str, uri: &str, value: &str) -> Id {
        let (id, at) = (self.t.add(kind, name, uri, value), self.top());
        self.t[id].parent = Some(at);
        self.t[at].children.push(id);
        id
    }
    fn text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let last = self.t[self.top()].children.last().copied();
        match last.filter(|&l| self.t[l].kind == Kind::Text) {
            Some(l) => self.t[l].value.push_str(s),
            None => {
                self.put(Kind::Text, "", "", s);
            }
        }
    }
    fn uri(&self, prefix: &str) -> &str {
        match prefix {
            "xml" => XML_NS,
            _ => self.scope.iter().rev().find(|s| s.0 == prefix).map_or("", |s| &s.1),
        }
    }
    /// Präfix, das im Ergebnis schon für diese Adresse steht
    fn prefix_for(&self, uri: &str) -> Option<String> {
        self.scope.iter().rev().find(|s| s.1 == uri && !s.0.is_empty() && self.uri(&s.0) == uri).map(|s| s.0.clone())
    }
    fn start(&mut self, name: &str, uri: &str) {
        let id = self.put(Kind::Element, name, uri, "");
        self.marks.push(self.scope.len());
        self.scope.push((self.t[id].prefix().to_string(), uri.to_string()));
        self.open.push(id);
    }
    fn end(&mut self) {
        self.open.pop();
        self.scope.truncate(self.marks.pop().unwrap_or(0));
    }
    /// Kann das offene Element noch Attribute bekommen?
    fn takes_attributes(&self) -> bool {
        self.t[self.top()].kind == Kind::Element && self.t[self.top()].children.is_empty()
    }
    fn declare(&mut self, prefix: &str, uri: &str) {
        let own = self.t[self.top()].prefix() == prefix;
        if prefix == "xml" || self.uri(prefix) == uri || own || !self.takes_attributes() {
            return;
        }
        let name = if prefix.is_empty() { "xmlns".to_string() } else { format!("xmlns:{prefix}") };
        self.t.set_attribute(*self.open.last().unwrap(), &name, XMLNS_NS, uri);
        self.scope.push((prefix.into(), uri.into()));
    }
    fn attribute(&mut self, (prefix, local, uri): (&str, &str, &str), value: &str) {
        if !self.takes_attributes() {
            return; // zu spät oder ohne Element: laut Empfehlung wegzulassen
        }
        let name = if uri.is_empty() {
            local.to_string()
        } else if !prefix.is_empty() && self.uri(prefix) == uri {
            format!("{prefix}:{local}")
        } else {
            let free = |p: &str| !p.is_empty() && self.uri(p).is_empty() && self.t[self.top()].prefix() != p;
            let p = match self.prefix_for(uri) {
                Some(p) => p,
                None if free(prefix) => prefix.into(),
                None => (0..).map(|i| format!("ns{i}")).find(|p| free(p)).unwrap(),
            };
            self.declare(&p, uri);
            format!("{p}:{local}")
        };
        let e = self.top();
        if let Some(old) = self.t.attribute(e, local, uri) {
            self.t.detach(old);
        }
        self.t.set_attribute(e, &name, uri, value);
    }
    fn copy(&mut self, from: &Tree, id: Id, first: bool) {
        let n = &from[id];
        match n.kind {
            Kind::Document | Kind::Fragment => n.children.iter().for_each(|&c| self.copy(from, c, true)),
            Kind::Element => {
                self.start(&n.name, &n.uri);
                let own = if first {
                    in_scope(from, id)
                } else {
                    let mut own = Vec::new();
                    add_spaces(from, id, &mut own);
                    own
                };
                own.iter().for_each(|(p, u)| self.declare(p, u));
                n.attrs.iter().filter(|&&a| !from[a].declares()).for_each(|&a| self.copy(from, a, false));
                n.children.iter().for_each(|&c| self.copy(from, c, false));
                self.end();
            }
            Kind::Attribute if n.declares() => self.declare(n.name.strip_prefix("xmlns:").unwrap_or(""), &n.value),
            Kind::Attribute => self.attribute((n.prefix(), n.local(), &n.uri), &n.value),
            Kind::Text | Kind::CData => self.text(&n.value),
            Kind::Instruction if n.name == "xml" => {}
            Kind::Comment | Kind::Instruction => {
                self.put(n.kind, &n.name, "", &n.value);
            }
            Kind::DocumentType => {}
        }
    }
}

// ---- Ausführen -----------------------------------------------------------------------------------

struct Machine<'s> {
    style: &'s Style,
    /// Das Dokument und dahinter, was Variablen an Baumstücken enthalten
    t: Tree,
    order: Vec<u32>,
    last: u32,
    spaces: HashMap<Id, Vec<Id>>,
    keys: HashMap<String, HashMap<String, Vec<Id>>>,
    globals: HashMap<String, Value>,
    locals: Vec<(String, Value)>,
    /// Ab hier beginnen die Variablen der laufenden Vorlage
    base: usize,
    out: Builder,
    depth: u32,
    /// Eine globale Variable kam zu früh dran
    early: Cell<bool>,
}
type Done = Result<(), String>;

impl Machine<'_> {
    /// Neue Knoten in der Reihenfolge des Dokuments nummerieren, samt Namensraumknoten
    fn number(&mut self, from: Id) {
        for n in self.t.walk(from) {
            let mut names = Vec::new();
            if self.style.spaces && self.t[n].kind == Kind::Element {
                let mut all = in_scope(&self.t, n);
                all.push(("xml".into(), XML_NS.into()));
                for (p, uri) in all {
                    let name = if p.is_empty() { "xmlns".to_string() } else { format!("xmlns:{p}") };
                    let id = self.t.add(Kind::Attribute, &name, XMLNS_NS, &uri);
                    self.t[id].parent = Some(n);
                    names.push(id);
                }
            }
            self.order.resize(self.t.len(), 0);
            for &x in std::iter::once(&n).chain(&names).chain(&self.t[n].attrs) {
                self.last += 1;
                self.order[x] = self.last;
            }
            if !names.is_empty() {
                self.spaces.insert(n, names);
            }
        }
    }
    fn variable(&self, name: &str) -> Option<Value> {
        let local = self.locals[self.base..].iter().rev().find(|v| v.0 == name).map(|v| &v.1);
        let v = local.or_else(|| self.globals.get(name)).cloned();
        if v.is_none() && self.style.globals.iter().any(|g| g.0 == name) {
            self.early.set(true);
        }
        v
    }
    fn world<R>(&self, current: Id, f: impl FnOnce(World) -> Option<R>) -> Result<R, String> {
        let variable = |n: &str| self.variable(n);
        let w = World { variable: &variable, keys: &self.keys, spaces: &self.spaces, order: &self.order, current };
        f(w).ok_or_else(|| "ein Ausdruck lässt sich nicht auswerten".to_string())
    }
    fn eval(&self, e: &Expr, at: Place) -> Result<Value, String> {
        self.world(at.node, |w| xpath::evaluate_in(&self.t, e, at, w)).map_err(|m| format!("{m}: {e:?}"))
    }
    fn string(&self, e: &Expr, at: Place) -> Result<String, String> {
        Ok(xpath::to_text(&self.t, &self.eval(e, at)?))
    }
    fn nodes(&self, e: &Expr, at: Place) -> Result<Vec<Id>, String> {
        match self.eval(e, at)? {
            Value::Nodes(n) => Ok(n),
            _ => Err("hier braucht es Knoten".into()),
        }
    }
    fn pieces(&self, list: &[Piece], at: Place) -> Result<String, String> {
        list.iter()
            .map(|p| match p {
                Piece::Text(s) => Ok(s.clone()),
                Piece::Expr(e) => self.string(e, at),
            })
            .collect()
    }
    /// Inhalt für sich ausführen und als eigenen Baum behalten
    fn aside(&mut self, body: &[Do], at: Place) -> Result<Tree, String> {
        let outer = std::mem::replace(&mut self.out, Builder::new());
        let r = self.run(body, at);
        let made = std::mem::replace(&mut self.out, outer);
        r.map(|_| made.t)
    }
    fn aside_text(&mut self, body: &[Do], at: Place) -> Result<String, String> {
        Ok(self.aside(body, at)?.string(ROOT))
    }
    fn init(&mut self, value: &Init, at: Place) -> Result<Value, String> {
        match value {
            Init::Select(e) => self.eval(e, at),
            Init::Body(b) if b.is_empty() => Ok(Value::Text(String::new())),
            Init::Body(b) => {
                let made = self.aside(b, at)?;
                let id = self.t.import(&made.export(ROOT, true));
                self.t[id].kind = Kind::Fragment;
                self.number(id);
                Ok(Value::Nodes(vec![id]))
            }
        }
    }
    fn with(&mut self, list: &[(String, Init)], at: Place) -> Result<Vec<(String, Value)>, String> {
        list.iter().map(|(n, v)| Ok((n.clone(), self.init(v, at)?))).collect()
    }
    fn sort(&self, list: Vec<Id>, sorts: &[Sort], at: Place) -> Result<Vec<Id>, String> {
        if sorts.is_empty() {
            return Ok(list);
        }
        let mut how = Vec::new();
        for s in sorts {
            how.push((self.pieces(&s.number, at)? == "number", self.pieces(&s.descending, at)? == "descending"));
        }
        let size = list.len();
        let mut all = Vec::new();
        for (i, node) in list.into_iter().enumerate() {
            let place = Place { node, position: i + 1, size };
            all.push((sorts.iter().map(|s| self.string(&s.by, place)).collect::<Result<Vec<_>, _>>()?, node));
        }
        // Keine Zahl steht vor jeder Zahl
        let number = |s: &str| xpath::to_number(&self.t, &Value::Text(s.into()));
        let key = |s: &str| if number(s).is_nan() { f64::NEG_INFINITY } else { number(s) };
        all.sort_by(|a, b| {
            how.iter().zip(a.0.iter().zip(&b.0)).fold(std::cmp::Ordering::Equal, |o, (&(numeric, down), (x, y))| {
                o.then_with(|| {
                    let o = if numeric {
                        key(x).total_cmp(&key(y))
                    } else {
                        x.to_lowercase().cmp(&y.to_lowercase()).then_with(|| y.cmp(x))
                        // klein vor groß
                    };
                    if down {
                        o.reverse()
                    } else {
                        o
                    }
                })
            })
        });
        Ok(all.into_iter().map(|a| a.1).collect())
    }
    /// Eine Vorlage mit eigenen Variablen ausführen
    fn template(&mut self, at: usize, place: Place, with: Vec<(String, Value)>) -> Done {
        if self.depth >= DEEPEST {
            return Err("die Vorlagen rufen sich endlos gegenseitig".into());
        }
        self.depth += 1;
        let (base, len) = (self.base, self.locals.len());
        self.base = len;
        // Übergebene Werte liegen unter einem Namen, den kein Ausdruck erreicht, bis xsl:param sie abholt
        self.locals.extend(with.into_iter().map(|(n, v)| (format!("\0{n}"), v)));
        let style = self.style;
        let r = self.run(&style.templates[at], place);
        self.locals.truncate(len);
        self.base = base;
        self.depth -= 1;
        r
    }
    fn apply(&mut self, list: Vec<Id>, mode: &str, with: &[(String, Value)]) -> Done {
        let size = list.len();
        for (i, node) in list.into_iter().enumerate() {
            let mut hit = None;
            for r in self.style.rules.iter().filter(|r| r.mode == mode) {
                if self.world(node, |w| xpath::matches_in(&self.t, &r.pattern, node, w))? {
                    hit = Some(r.template);
                    break;
                }
            }
            match (hit, self.t[node].kind) {
                (Some(at), _) => self.template(at, Place { node, position: i + 1, size }, with.to_vec())?,
                // Eingebaute Regeln: durch Elemente hindurchgehen, Text übernehmen
                (None, Kind::Element | Kind::Document | Kind::Fragment) => {
                    if self.depth >= DEEPEST {
                        return Err("das Dokument ist zu tief verschachtelt".into());
                    }
                    self.depth += 1;
                    let children = self.t[node].children.clone();
                    self.apply(children, mode, &[])?;
                    self.depth -= 1;
                }
                (None, Kind::Text | Kind::CData | Kind::Attribute) => self.out.text(&self.t[node].value),
                (None, _) => {}
            }
        }
        Ok(())
    }
    /// Name und Adresse aus `name` und `namespace` von xsl:element und xsl:attribute
    fn made_name(&self, name: &[Piece], uri: &Option<Vec<Piece>>, spaces: &Spaces, element: bool, at: Place) -> Result<Name, String> {
        let name = self.pieces(name, at)?;
        let (p, local) = name.split_once(':').unwrap_or(("", &name));
        let good = |s: &str| !s.contains(':') && s.starts_with(is_name_start) && s.chars().all(is_name);
        if !good(local) || !p.is_empty() && !good(p) || !element && name == "xmlns" {
            return Err(format!("kein gültiger Name: „{name}“"));
        }
        let uri = match uri {
            Some(u) => self.pieces(u, at)?,
            None if p == "xml" => XML_NS.into(),
            None if p.is_empty() && !element => String::new(),
            None => match spaces.iter().find(|s| s.0 == p) {
                Some(s) => s.1.clone(),
                None if p.is_empty() => String::new(),
                None => return Err(format!("Präfix nicht erklärt: {name}")),
            },
        };
        Ok((p.into(), local.into(), uri))
    }
    fn run(&mut self, body: &[Do], at: Place) -> Done {
        let len = self.locals.len();
        for d in body {
            self.step(d, at)?;
        }
        self.locals.truncate(len);
        Ok(())
    }
    fn step(&mut self, d: &Do, at: Place) -> Done {
        match d {
            Do::Text(s) => self.out.text(s),
            Do::ValueOf(e) => {
                let s = self.string(e, at)?;
                self.out.text(&s);
            }
            Do::CopyOf(e) => match self.eval(e, at)? {
                Value::Nodes(n) => n.into_iter().for_each(|n| self.out.copy(&self.t, n, true)),
                v => self.out.text(&xpath::to_text(&self.t, &v)),
            },
            Do::Copy(body) => match self.t[at.node].kind {
                Kind::Element => {
                    let n = &self.t[at.node];
                    self.out.start(&n.name, &n.uri);
                    in_scope(&self.t, at.node).iter().for_each(|(p, u)| self.out.declare(p, u));
                    self.run(body, at)?;
                    self.out.end();
                }
                Kind::Document | Kind::Fragment => self.run(body, at)?,
                _ => self.out.copy(&self.t, at.node, true),
            },
            Do::Apply { select, mode, sorts, with } => {
                let list = match select {
                    Some(e) => self.nodes(e, at)?,
                    None => self.t[at.node].children.clone(),
                };
                let list = self.sort(list, sorts, at)?;
                let with = self.with(with, at)?;
                self.apply(list, mode, &with)?;
            }
            Do::Call { name, with } => {
                let to = *self.style.named.get(name).ok_or_else(|| format!("die Vorlage {name} fehlt"))?;
                let with = self.with(with, at)?;
                self.template(to, at, with)?;
            }
            Do::Each { select, sorts, body } => {
                let list = self.sort(self.nodes(select, at)?, sorts, at)?;
                let size = list.len();
                for (i, node) in list.into_iter().enumerate() {
                    self.run(body, Place { node, position: i + 1, size })?;
                }
            }
            Do::Choose(all) => {
                for (test, body) in all {
                    let hit = match test {
                        Some(e) => xpath::to_bool(&self.t, &self.eval(e, at)?),
                        None => true,
                    };
                    if hit {
                        return self.run(body, at);
                    }
                }
            }
            Do::Variable { name, value, parameter } => {
                let hidden = format!("\0{name}");
                let given = self.locals[self.base..].iter().find(|v| *parameter && v.0 == hidden).map(|v| v.1.clone());
                let v = match given {
                    Some(v) => v,
                    None => self.init(value, at)?,
                };
                self.locals.push((name.clone(), v));
            }
            Do::Element { name, uri, spaces, body } => {
                let (p, local, uri) = self.made_name(name, uri, spaces, true, at)?;
                // Ohne Präfix gilt das, das im Ergebnis schon für die Adresse steht
                let known = if !p.is_empty() || self.out.uri("") == uri { None } else { self.out.prefix_for(&uri) };
                let p = known.unwrap_or(if uri.is_empty() { String::new() } else { p });
                self.out.start(&if p.is_empty() { local } else { format!("{p}:{local}") }, &uri);
                self.run(body, at)?;
                self.out.end();
            }
            Do::Attribute { name, uri, spaces, body } => {
                let (p, local, uri) = self.made_name(name, uri, spaces, false, at)?;
                let value = self.aside_text(body, at)?;
                self.out.attribute((&p, &local, &uri), &value);
            }
            Do::Literal { name: (p, local, uri), spaces, attrs, body } => {
                self.out.start(&if p.is_empty() { local.clone() } else { format!("{p}:{local}") }, uri);
                spaces.iter().for_each(|(p, u)| self.out.declare(p, u));
                for ((p, local, uri), value) in attrs {
                    let value = self.pieces(value, at)?;
                    self.out.attribute((p, local, uri), &value);
                }
                self.run(body, at)?;
                self.out.end();
            }
            Do::Comment(body) => {
                let s = self.aside_text(body, at)?;
                self.out.put(Kind::Comment, "", "", &s);
            }
            Do::Instruction(name, body) => {
                let (name, s) = (self.pieces(name, at)?, self.aside_text(body, at)?);
                self.out.put(Kind::Instruction, &name, "", &s);
            }
            Do::Message(body, stop) => {
                let s = self.aside_text(body, at)?;
                if *stop {
                    return Err(format!("die Vorlage bricht ab: {s}"));
                }
                eprintln!("nocta-pe: MSXML: Meldung einer Vorlage: {s}");
            }
        }
        Ok(())
    }
    fn whole(&mut self, start: Id, mode: &str, given: &[(String, Value)]) -> Done {
        self.number(ROOT);
        let style = self.style;
        for (name, pattern, by) in &style.keys {
            for n in self.t.walk(ROOT).into_iter().flat_map(|n| std::iter::once(n).chain(self.t[n].attrs.clone())).collect::<Vec<_>>() {
                if !self.world(n, |w| xpath::matches_in(&self.t, pattern, n, w))? {
                    continue;
                }
                let values = match self.eval(by, Place { node: n, position: 1, size: 1 })? {
                    Value::Nodes(v) => v.iter().map(|&v| self.t.string(v)).collect(),
                    v => vec![xpath::to_text(&self.t, &v)],
                };
                let all = self.keys.entry(name.clone()).or_default();
                values.into_iter().for_each(|v| all.entry(v).or_default().push(n));
            }
            self.keys.entry(name.clone()).or_default();
        }
        // Globale Variablen dürfen sich in beliebiger Reihenfolge aufeinander beziehen
        let root = Place { node: ROOT, position: 1, size: 1 };
        let mut left: Vec<_> = style.globals.iter().collect();
        while !left.is_empty() {
            let mut again = Vec::new();
            let before = left.len();
            for g in left {
                let passed = given.iter().rev().find(|p| g.2 && p.0 == g.0).map(|p| p.1.clone());
                self.early.set(false);
                let v = match passed {
                    Some(v) => Ok(v),
                    None => self.init(&g.1, root),
                };
                match v {
                    Ok(v) => {
                        self.globals.insert(g.0.clone(), v);
                    }
                    Err(_) if self.early.get() => {
                        self.locals.clear();
                        (self.base, self.depth) = (0, 0);
                        again.push(g);
                    }
                    Err(e) => return Err(e),
                }
            }
            if again.len() == before {
                return Err(format!("Variable {} hängt von sich selbst ab", again[0].0));
            }
            left = again;
        }
        self.apply(vec![start], mode, &[])
    }
}

/// Das Dokument `t` ab `start` umformen. Das Ergebnis ist ein neuer Baum.
pub fn transform(t: &Tree, start: Id, style: &Style, mode: &str, given: &[(String, Value)]) -> Result<Tree, String> {
    // Eigene Kopie, weil Namensraumknoten und Baumstücke dazukommen. Die Nummern der Knoten bleiben dabei gleich.
    let m = Machine {
        style,
        t: t.duplicate(),
        order: Vec::new(),
        last: 0,
        spaces: HashMap::new(),
        keys: HashMap::new(),
        globals: HashMap::new(),
        locals: Vec::new(),
        base: 0,
        out: Builder::new(),
        depth: 0,
        early: Cell::new(false),
    };
    // Vorlagen rufen sich gern selbst auf; dafür reicht der Stapel eines Programms nicht
    std::thread::scope(|s| {
        let run = move || {
            let mut m = m;
            m.whole(start, mode, given).map(|_| m.out.t)
        };
        let big = std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(s, run);
        big.map_err(|e| e.to_string())?.join().unwrap_or_else(|_| Err("die Umwandlung ist abgestürzt".into()))
    })
}
/// Ergebnis als Text. `encoding` steht in der Erklärung am Anfang, falls die Vorlage eine will.
pub fn write(t: &Tree, out: &Output, encoding: &str) -> String {
    if out.text {
        return t.string(ROOT);
    }
    let mut s = String::new();
    if !out.omit_declaration {
        s = format!("<?xml version=\"1.0\" encoding=\"{encoding}\"");
        if let Some(x) = &out.standalone {
            s += &format!(" standalone=\"{x}\"");
        }
        s += "?>";
    }
    t[ROOT].children.iter().for_each(|&c| s += &t.xml(c, true));
    s
}

#[cfg(test)]
mod tests {
    use super::super::tree::tests::tree;
    use super::*;

    fn run(doc: &str, style: &str, given: &[(&str, &str)]) -> Result<String, String> {
        let head = "<xsl:stylesheet version='1.0' xmlns:xsl='http://www.w3.org/1999/XSL/Transform'>";
        let s = load(&tree(&format!("{head}<xsl:output omit-xml-declaration='yes'/>{style}</xsl:stylesheet>")), ROOT)?;
        let given: Vec<_> = given.iter().map(|(n, v)| (n.to_string(), Value::Text(v.to_string()))).collect();
        transform(&tree(doc), ROOT, &s, "", &given).map(|t| write(&t, &s.output, "UTF-8"))
    }

    #[test]
    fn rules_pick_the_most_specific_template() {
        let doc = "<a><b n='1'>x</b><c>y</c><b>z</b></a>";
        let s = "<xsl:template match='a'><r><xsl:apply-templates/></r></xsl:template><xsl:template match='b'>[<xsl:value-of select='.'/>]\
                 </xsl:template><xsl:template match='b[@n]'><m p='{@n}{{}}'/></xsl:template><xsl:template match='a/c'/>";
        assert_eq!(run(doc, s, &[]).unwrap(), "<r><m p=\"1{}\"/>[z]</r>");
        // Ohne Vorlagen bleibt der Text
        assert_eq!(run(doc, "", &[]).unwrap(), "xyz");
        let s = "<xsl:template match='/'><xsl:for-each select='//b'><xsl:sort select='.' order='descending'/>\
                 <xsl:value-of select='concat(position(), .)'/></xsl:for-each></xsl:template>";
        assert_eq!(run(doc, s, &[]).unwrap(), "1z2x");
        assert_eq!(run("<a><b>10</b><b>9</b></a>", &s.replace("order", "data-type='number' order"), &[]).unwrap(), "11029");
    }

    #[test]
    fn variables_parameters_and_recursion() {
        let s = "<xsl:variable name='two' select='concat($one, 2)'/><xsl:param name='one' select=\"'d'\"/>\
                 <xsl:template match='/'><xsl:call-template name='count'><xsl:with-param name='n' select='3'/></xsl:call-template>\
                 <xsl:value-of select='$two'/></xsl:template>\
                 <xsl:template name='count'><xsl:param name='n'/><xsl:param name='end' select=\"';'\"/><xsl:choose>\
                 <xsl:when test='$n &gt; 0'><xsl:value-of select='$n'/><xsl:call-template name='count'><xsl:with-param name='n' select='$n - 1'/>\
                 </xsl:call-template></xsl:when><xsl:otherwise><xsl:value-of select='$end'/></xsl:otherwise></xsl:choose></xsl:template>";
        assert_eq!(run("<a/>", s, &[]).unwrap(), "321;d2");
        assert_eq!(run("<a/>", s, &[("one", "x")]).unwrap(), "321;x2");
        let endless = "<xsl:template match='/'><xsl:apply-templates select='.'/></xsl:template>";
        assert!(run("<a/>", endless, &[]).unwrap_err().contains("endlos"));
        let circle = "<xsl:variable name='a' select='$b'/><xsl:variable name='b' select='$a'/>";
        assert!(run("<a/>", circle, &[]).is_err());
        // Was fehlt, ist ein Fehler und nicht einfach weg
        for bad in
            ["<xsl:import href='x'/>", "<xsl:template match='/'><xsl:number/></xsl:template>", "<xsl:template match='following::a'/>"]
        {
            assert!(run("<a/>", bad, &[]).is_err(), "{bad}");
        }
    }

    #[test]
    fn namespaces_follow_the_copied_nodes() {
        let doc = "<a xmlns='u:1' xmlns:p='u:2' p:x='1' y='2'><p:b><c/></p:b></a>";
        let copy = "<xsl:template match='@*|node()'><xsl:copy><xsl:apply-templates select='@*|node()'/></xsl:copy></xsl:template>";
        assert_eq!(run(doc, copy, &[]).unwrap(), "<a xmlns:p=\"u:2\" p:x=\"1\" y=\"2\" xmlns=\"u:1\"><p:b><c/></p:b></a>");
        let names =
            "<xsl:template match='/'><xsl:for-each select=\"/*/namespace::*[name() = 'p']\"><xsl:value-of select='.'/></xsl:for-each>\
                     <xsl:value-of select='count(/*/namespace::*)'/></xsl:template>";
        assert_eq!(run(doc, names, &[]).unwrap(), "u:23");
        // Der übliche Umweg über ein Hilfselement, um einen Namensraum samt Präfix ins Ergebnis zu bekommen
        let trick = "<xsl:variable name='d'><xsl:element name='q:d' namespace='u:2'/></xsl:variable>\
                     <xsl:template match='/*'><xsl:element name='r' namespace='u:1'>\
                     <xsl:copy-of xmlns:m='urn:schemas-microsoft-com:xslt' select='m:node-set($d)//namespace::*'/>\
                     <xsl:attribute name='k' namespace='u:2'>v</xsl:attribute><xsl:element name='i' namespace='u:2'/></xsl:element></xsl:template>";
        assert_eq!(run(doc, trick, &[]).unwrap(), "<r xmlns:q=\"u:2\" q:k=\"v\" xmlns=\"u:1\"><q:i/></r>");
        let literal = "<xsl:template match='/'><z xmlns='u:9' xmlns:e='u:e' xsl:exclude-result-prefixes='e'>1 &lt; 2</z></xsl:template>";
        assert_eq!(run(doc, literal, &[]).unwrap(), "<z xmlns=\"u:9\">1 &lt; 2</z>");
    }
}
