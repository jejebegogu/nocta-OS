//! XML-Dokument als Baum: einlesen, ändern, ausgeben. Das Zerlegen übernimmt [`super::super::xmllite`].
//!
//! Quellen: W3C „XML 1.0“, „Namespaces in XML 1.0“, „Document Object Model (Core) Level 1“; Microsoft-Dokumentation
//! „MSXML“ (Eigenschaften `text`, `xml`, `preserveWhiteSpace`).

use super::super::xmllite::{self, Options, Parser, XMLNS_NS, XML_NS};
use std::fmt::Write;

pub type Id = usize;
/// Das Dokument selbst
pub const ROOT: Id = 0;

/// DOMNodeType
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Kind {
    Element = 1,
    Attribute = 2,
    Text = 3,
    CData = 4,
    Instruction = 7,
    Comment = 8,
    Document = 9,
    DocumentType = 10,
    Fragment = 11,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    /// Name mit Präfix; leer bei Knoten ohne eigenen Namen
    pub name: String,
    pub uri: String,
    pub value: String,
    /// Bei einem Attribut das Element, zu dem es gehört
    pub parent: Option<Id>,
    pub children: Vec<Id>,
    pub attrs: Vec<Id>,
}
impl Node {
    pub fn local(&self) -> &str {
        self.name.split_once(':').map_or(&self.name, |(_, l)| l)
    }
    pub fn prefix(&self) -> &str {
        self.name.split_once(':').map_or("", |(p, _)| p)
    }
    /// Erklärt dieses Attribut einen Namensraum?
    pub fn declares(&self) -> bool {
        self.uri == XMLNS_NS
    }
    pub fn has_text(&self) -> bool {
        matches!(self.kind, Kind::Text | Kind::CData)
    }
}

/// Warum ein Text kein Dokument ist
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub code: i32,
    pub line: u32,
    pub column: u32,
    pub position: u32,
    pub source: String,
    /// Eigener Wortlaut; ohne ihn gilt der übliche zur Fehlerzahl
    pub reason: Option<String>,
}

/// Alle Knoten eines Dokuments. Gelöst heißt nicht gelöscht: Das Programm kann einen Knoten noch halten und wieder
/// einhängen, deshalb bleibt er bis zum Ende des Dokuments bestehen.
pub struct Tree {
    nodes: Vec<Node>,
}
impl std::ops::Index<Id> for Tree {
    type Output = Node;
    fn index(&self, id: Id) -> &Node {
        &self.nodes[id]
    }
}
impl std::ops::IndexMut<Id> for Tree {
    fn index_mut(&mut self, id: Id) -> &mut Node {
        &mut self.nodes[id]
    }
}

pub struct Rules {
    pub keep_space: bool,
    pub dtd: bool,
    pub max_depth: u32,
}

impl Tree {
    pub fn new() -> Tree {
        let mut t = Tree { nodes: Vec::new() };
        t.add(Kind::Document, "", "", "");
        t
    }
    pub fn add(&mut self, kind: Kind, name: &str, uri: &str, value: &str) -> Id {
        let (name, uri, value) = (name.into(), uri.into(), value.into());
        self.nodes.push(Node { kind, name, uri, value, parent: None, children: Vec::new(), attrs: Vec::new() });
        self.nodes.len() - 1
    }
    /// Abschrift, in der jeder Knoten seine Nummer behält
    pub fn duplicate(&self) -> Tree {
        Tree { nodes: self.nodes.clone() }
    }
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Inhalt durch den eines Textes ersetzen; bei einem Fehler ist das Dokument danach leer
    pub fn parse(&mut self, text: &str, rules: &Rules) -> Result<(), Fault> {
        self.clear();
        let mut p = Parser::new(text, Options { document: true, dtd: rules.dtd, max_depth: rules.max_depth });
        let r = self.read(&mut p, rules);
        r.map_err(|code| {
            self.clear();
            let (line, column, position, source) = p.place();
            Fault { code, line, column, position, source, reason: None }
        })
    }
    fn clear(&mut self) {
        for c in std::mem::take(&mut self[ROOT].children) {
            self[c].parent = None;
        }
    }
    fn read(&mut self, p: &mut Parser, rules: &Rules) -> Result<(), i32> {
        use xmllite::Kind as K;
        let mut open = vec![ROOT];
        while let Some(n) = p.read()? {
            let (name, value) = (xmllite::text(&n.name.qualified), xmllite::text(&n.value));
            let uri = xmllite::text(&n.name.uri);
            let at = *open.last().unwrap();
            let id = match n.kind {
                K::EndElement => {
                    open.pop();
                    continue;
                }
                K::Whitespace if at == ROOT || !(rules.keep_space || self.keeps_space(at)) => continue,
                K::Whitespace | K::Text => self.add(Kind::Text, "", "", &value),
                K::CData => self.add(Kind::CData, "", "", &value),
                K::Comment => self.add(Kind::Comment, "", "", &value),
                K::Instruction => self.add(Kind::Instruction, &name, "", &value),
                K::DocumentType => self.add(Kind::DocumentType, &name, "", ""),
                K::Declaration => {
                    let one = |a: &xmllite::Attr| format!("{}=\"{}\"", xmllite::text(&a.name.qualified), xmllite::text(&a.value));
                    let all: Vec<String> = n.attrs.iter().map(one).collect();
                    self.add(Kind::Instruction, "xml", "", &all.join(" "))
                }
                K::Element => self.add(Kind::Element, &name, &uri, ""),
                K::None | K::Attribute => continue,
            };
            if n.kind == K::Element {
                for a in &n.attrs {
                    let (name, uri) = (xmllite::text(&a.name.qualified), xmllite::text(&a.name.uri));
                    let a = self.add(Kind::Attribute, &name, &uri, &xmllite::text(&a.value));
                    self[a].parent = Some(id);
                    self[id].attrs.push(a);
                }
                if !n.empty {
                    open.push(id);
                }
            }
            self[id].parent = Some(at);
            self[at].children.push(id);
        }
        Ok(())
    }
    /// xml:space am Element oder am nächsten Vorfahren, der es angibt
    fn keeps_space(&self, mut at: Id) -> bool {
        loop {
            if let Some(a) = self.attribute(at, "space", XML_NS) {
                return self[a].value == "preserve";
            }
            match self[at].parent {
                Some(p) => at = p,
                None => return false,
            }
        }
    }

    // ---- Nachsehen ---------------------------------------------------------------------------------------

    pub fn attribute(&self, element: Id, local: &str, uri: &str) -> Option<Id> {
        self[element].attrs.iter().copied().find(|&a| self[a].local() == local && self[a].uri == uri)
    }
    pub fn attribute_named(&self, element: Id, name: &str) -> Option<Id> {
        self[element].attrs.iter().copied().find(|&a| self[a].name == name)
    }
    pub fn document_element(&self) -> Option<Id> {
        self[ROOT].children.iter().copied().find(|&c| self[c].kind == Kind::Element)
    }
    pub fn sibling(&self, id: Id, step: isize) -> Option<Id> {
        if self[id].kind == Kind::Attribute {
            return None;
        }
        let list = &self[self[id].parent?].children;
        let at = list.iter().position(|&c| c == id)?;
        list.get(at.checked_add_signed(step)?).copied()
    }
    /// Der Knoten und alles darunter in der Reihenfolge des Dokuments, ohne Attribute
    pub fn walk(&self, from: Id) -> Vec<Id> {
        let (mut out, mut todo) = (Vec::new(), vec![from]);
        while let Some(id) = todo.pop() {
            out.push(id);
            todo.extend(self[id].children.iter().rev());
        }
        out
    }
    /// Elemente dieses Namens unterhalb; `*` steht für alle
    pub fn elements_named(&self, below: Id, name: &str) -> Vec<Id> {
        let fits = |&id: &Id| id != below && self[id].kind == Kind::Element && (name == "*" || self[id].name == name);
        self.walk(below).into_iter().filter(fits).collect()
    }
    /// Zeichenwert nach XPath: der ganze Text darunter, unverändert
    pub fn string(&self, id: Id) -> String {
        match self[id].kind {
            Kind::Element | Kind::Document | Kind::Fragment => {
                self.walk(id).into_iter().filter(|&n| self[n].has_text()).map(|n| self[n].value.as_str()).collect()
            }
            _ => self[id].value.clone(),
        }
    }
    /// Adresse zu einem Präfix an dieser Stelle
    pub fn namespace(&self, mut at: Id, prefix: &str) -> Option<String> {
        if prefix == "xml" {
            return Some(XML_NS.into());
        }
        loop {
            let n = &self[at];
            let declared =
                n.attrs.iter().map(|&a| &self[a]).find(|a| {
                    a.declares() && if prefix.is_empty() { a.name == "xmlns" } else { a.prefix() == "xmlns" && a.local() == prefix }
                });
            if let Some(a) = declared {
                return Some(a.value.clone());
            }
            if n.kind == Kind::Element && n.prefix() == prefix && !n.uri.is_empty() {
                return Some(n.uri.clone());
            }
            match n.parent {
                Some(p) => at = p,
                None => return prefix.is_empty().then(String::new),
            }
        }
    }

    // ---- Ändern ------------------------------------------------------------------------------------------

    pub fn detach(&mut self, id: Id) {
        if let Some(p) = self[id].parent.take() {
            self[p].children.retain(|&c| c != id);
            self[p].attrs.retain(|&c| c != id);
        }
    }
    /// Darf `child` unter `parent` stehen? `replaced` fällt dabei weg.
    fn allowed(&self, parent: Id, child: Id, replaced: Option<Id>) -> bool {
        let mut up = Some(parent);
        while let Some(p) = up {
            if p == child {
                return false;
            }
            up = self[p].parent;
        }
        let list = if self[child].kind == Kind::Fragment { self[child].children.clone() } else { vec![child] };
        let fits = |&c: &Id| match (self[parent].kind, self[c].kind) {
            (Kind::Document, k) => matches!(k, Kind::Element | Kind::Comment | Kind::Instruction | Kind::DocumentType),
            (Kind::Element | Kind::Fragment, k) => !matches!(k, Kind::Attribute | Kind::Document | Kind::DocumentType | Kind::Fragment),
            _ => false,
        };
        let is_element = |&&c: &&Id| self[c].kind == Kind::Element;
        let roots = || {
            let stay = self[ROOT].children.iter().filter(|c| Some(**c) != replaced && !list.contains(c)).filter(is_element).count();
            stay + list.iter().filter(is_element).count()
        };
        list.iter().all(fits) && (parent != ROOT || roots() <= 1)
    }
    /// Einhängen vor `before` (ohne: ans Ende). Von einem Fragment wandern die Kinder.
    pub fn insert(&mut self, parent: Id, child: Id, before: Option<Id>) -> bool {
        if before.is_some_and(|b| self[b].parent != Some(parent) || self[b].kind == Kind::Attribute) {
            return false;
        }
        if before == Some(child) {
            return true;
        }
        if !self.allowed(parent, child, None) {
            return false;
        }
        let list = if self[child].kind == Kind::Fragment { std::mem::take(&mut self[child].children) } else { vec![child] };
        for c in list {
            if self[child].kind == Kind::Fragment {
                self[c].parent = None;
            }
            self.detach(c);
            let all = &self[parent].children;
            let at = before.and_then(|b| all.iter().position(|&x| x == b)).unwrap_or(all.len());
            self[parent].children.insert(at, c);
            self[c].parent = Some(parent);
        }
        true
    }
    pub fn replace(&mut self, parent: Id, new: Id, old: Id) -> bool {
        if new == old {
            return self[old].parent == Some(parent);
        }
        if self[old].parent != Some(parent) || self[old].kind == Kind::Attribute || !self.allowed(parent, new, Some(old)) {
            return false;
        }
        let next = self.sibling(old, 1).filter(|&n| n != new).or_else(|| self.sibling(old, 1).and_then(|n| self.sibling(n, 1)));
        self.detach(old);
        self.insert(parent, new, next)
    }
    /// Attribut setzen; ein vorhandenes gleichen Namens behält seinen Platz
    pub fn set_attribute(&mut self, element: Id, name: &str, uri: &str, value: &str) -> Id {
        if let Some(a) = self.attribute_named(element, name) {
            self[a].value = value.into();
            return a;
        }
        let a = self.add(Kind::Attribute, name, uri, value);
        self[a].parent = Some(element);
        self[element].attrs.push(a);
        a
    }
    /// Kinder durch einen Text ersetzen
    pub fn set_text(&mut self, id: Id, text: &str) {
        for c in std::mem::take(&mut self[id].children) {
            self[c].parent = None;
        }
        if !text.is_empty() {
            let t = self.add(Kind::Text, "", "", text);
            self[t].parent = Some(id);
            self[id].children.push(t);
        }
    }
    /// Benachbarte Textknoten unterhalb zusammenfassen, leere entfernen
    pub fn normalize(&mut self, id: Id) {
        for e in self.walk(id) {
            let mut kept: Vec<Id> = Vec::new();
            for c in std::mem::take(&mut self[e].children) {
                let joins = kept.last().copied().filter(|&l| self[l].kind == Kind::Text && self[c].kind == Kind::Text);
                if let Some(l) = joins {
                    let more = std::mem::take(&mut self[c].value);
                    self[l].value.push_str(&more);
                    self[c].parent = None;
                } else if self[c].kind == Kind::Text && self[c].value.is_empty() {
                    self[c].parent = None;
                } else {
                    kept.push(c);
                }
            }
            self[e].children = kept;
        }
    }
    /// Kopie eines Knotens aus diesem Baum, mit `deep` samt Inhalt; Attribute gehören immer dazu
    pub fn copy(&mut self, id: Id, deep: bool) -> Id {
        let list = self.export(id, deep);
        self.import(&list)
    }
    /// Teilbaum als Liste: Nummern darin zählen innerhalb der Liste
    pub fn export(&self, id: Id, deep: bool) -> Vec<Node> {
        fn go(t: &Tree, id: Id, deep: bool, parent: Option<Id>, out: &mut Vec<Node>) -> Id {
            let at = out.len();
            out.push(Node { parent, children: Vec::new(), attrs: Vec::new(), ..t[id].clone() });
            let attrs = t[id].attrs.iter().map(|&a| go(t, a, false, Some(at), out)).collect();
            out[at].attrs = attrs;
            if deep {
                let children = t[id].children.iter().map(|&c| go(t, c, true, Some(at), out)).collect();
                out[at].children = children;
            }
            at
        }
        let mut out = Vec::new();
        go(self, id, deep, None, &mut out);
        out
    }
    pub fn import(&mut self, list: &[Node]) -> Id {
        let base = self.nodes.len();
        let move_all = |v: &[Id]| v.iter().map(|i| i + base).collect::<Vec<_>>();
        self.nodes.extend(list.iter().map(|n| Node {
            parent: n.parent.map(|p| p + base),
            children: move_all(&n.children),
            attrs: move_all(&n.attrs),
            ..n.clone()
        }));
        base
    }

    // ---- Ausgeben ----------------------------------------------------------------------------------------

    /// Text eines Knotens. `keep_encoding`: In der Deklaration bleibt die Kodierung stehen (Speichern); in der
    /// Eigenschaft `xml` hat sie keinen Sinn, weil dort immer UTF-16 herauskommt.
    pub fn xml(&self, id: Id, keep_encoding: bool) -> String {
        let mut s = String::new();
        self.write(id, keep_encoding, &mut Vec::new(), &mut s);
        s
    }
    /// `scope`: Namensräume (Präfix, Adresse), die im bisher Geschriebenen an dieser Stelle gelten. Wer nur einen Teil des
    /// Dokuments abfragt, bekommt so die weiter oben erklärten Namensräume mit und kann den Text für sich wieder einlesen.
    fn write(&self, id: Id, keep: bool, scope: &mut Vec<(String, String)>, s: &mut String) {
        let n = &self[id];
        match n.kind {
            Kind::Document => {
                for &c in &n.children {
                    self.write(c, keep, scope, s);
                    s.push_str("\r\n");
                }
            }
            Kind::Fragment => n.children.iter().for_each(|&c| self.write(c, keep, scope, s)),
            Kind::Element => {
                let _ = write!(s, "<{}", n.name);
                for a in &n.attrs {
                    s.push(' ');
                    self.write(*a, keep, scope, s);
                }
                let outside = scope.len();
                for a in n.attrs.iter().map(|&a| &self[a]).filter(|a| a.declares()) {
                    scope.push((if a.name == "xmlns" { "" } else { a.local() }.into(), a.value.clone()));
                }
                for (prefix, uri) in self.undeclared(id, scope) {
                    let name = if prefix.is_empty() { "xmlns".to_string() } else { format!("xmlns:{prefix}") };
                    let _ = write!(s, " {name}=\"{}\"", escape(&uri, true));
                    scope.push((prefix, uri));
                }
                if n.children.is_empty() {
                    s.push_str("/>");
                } else {
                    s.push('>');
                    n.children.iter().for_each(|&c| self.write(c, keep, scope, s));
                    let _ = write!(s, "</{}>", n.name);
                }
                scope.truncate(outside);
            }
            Kind::Attribute => {
                let _ = write!(s, "{}=\"{}\"", n.name, escape(&n.value, true));
            }
            Kind::Text => s.push_str(&escape(&n.value, false)),
            // Das Ende eines Abschnitts darf darin nicht vorkommen; auf zwei verteilt bleibt der Inhalt gleich
            Kind::CData => {
                let _ = write!(s, "<![CDATA[{}]]>", n.value.replace("]]>", "]]]]><![CDATA[>"));
            }
            Kind::Comment => {
                let _ = write!(s, "<!--{}-->", n.value);
            }
            Kind::Instruction if n.name == "xml" && !keep => {
                let rest: Vec<String> =
                    declaration(&n.value).into_iter().filter(|a| a.0 != "encoding").map(|(n, v)| format!("{n}=\"{v}\"")).collect();
                let _ = write!(s, "<?xml {}?>", rest.join(" "));
            }
            Kind::Instruction if n.value.is_empty() => {
                let _ = write!(s, "<?{}?>", n.name);
            }
            Kind::Instruction => {
                let _ = write!(s, "<?{} {}?>", n.name, n.value);
            }
            Kind::DocumentType => {
                let _ = write!(s, "<!DOCTYPE {}>", n.name);
            }
        }
    }
    /// Namensräume, die Element und Attribute brauchen, aber an dieser Stelle niemand erklärt
    fn undeclared(&self, id: Id, scope: &[(String, String)]) -> Vec<(String, String)> {
        let n = &self[id];
        let used = std::iter::once(n).chain(n.attrs.iter().map(|&a| &self[a]).filter(|a| !a.declares() && !a.prefix().is_empty()));
        let mut out: Vec<(String, String)> = Vec::new();
        for x in used {
            let prefix = x.prefix();
            let here = n
                .attrs
                .iter()
                .map(|&a| &self[a])
                .any(|a| a.declares() && if prefix.is_empty() { a.name == "xmlns" } else { a.local() == prefix && a.name != "xmlns" });
            let known = || scope.iter().rev().find(|k| k.0 == prefix).map_or("", |k| &k.1);
            if prefix != "xml" && !here && known() != x.uri && !out.iter().any(|o| o.0 == prefix) {
                out.push((prefix.into(), x.uri.clone()));
            }
        }
        out
    }
    /// Kodierung aus der XML-Deklaration
    pub fn encoding(&self) -> Option<String> {
        let first = &self[*self[ROOT].children.first()?];
        (first.kind == Kind::Instruction && first.name == "xml").then_some(())?;
        declaration(&first.value).into_iter().find(|a| a.0 == "encoding").map(|a| a.1)
    }
}

/// Angaben einer XML-Deklaration: `version="1.0" encoding='UTF-8'`
fn declaration(mut s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    while let Some((name, rest)) = s.split_once('=') {
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else { break };
        let Some((value, more)) = rest[1..].split_once(quote) else { break };
        out.push((name.trim().to_string(), value.to_string()));
        s = more;
    }
    out
}

fn escape(s: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            // Sonst käme beim Wiedereinlesen ein Leerzeichen heraus (XML 1.0, 3.3.3)
            '\n' | '\r' | '\t' if attribute => {
                let _ = write!(out, "&#{};", c as u32);
            }
            '\r' => out.push_str("&#13;"),
            '\n' => out.push_str("\r\n"),
            c => out.push(c),
        }
    }
    out
}

/// Ist das ein erlaubter Name, höchstens mit einem Präfix?
pub fn is_name(s: &str) -> bool {
    let part = |p: &str| {
        p.chars().enumerate().all(|(i, c)| c != ':' && if i == 0 { xmllite::is_name_start(c) } else { xmllite::is_name(c) })
            && !p.is_empty()
    };
    match s.split_once(':') {
        Some((p, l)) => part(p) && part(l),
        None => part(s),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn tree(s: &str) -> Tree {
        let mut t = Tree::new();
        t.parse(s, &Rules { keep_space: false, dtd: false, max_depth: 0 }).unwrap();
        t
    }
    #[test]
    fn reads_and_writes_the_same_document() {
        let s = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<!--k-->\r\n<a x=\"1 &amp; &quot;2&quot;\"><b/>Text &lt;<![CDATA[<roh>]]><?pi da ten?></a>\r\n";
        let t = tree(s);
        assert_eq!(t.xml(ROOT, true), s);
        assert_eq!(t.xml(ROOT, false), s.replace(" encoding=\"UTF-8\"", ""));
        assert_eq!(t.encoding().as_deref(), Some("UTF-8"));
        assert_eq!(t.string(t.document_element().unwrap()), "Text <<roh>");
    }
    #[test]
    fn white_space_counts_only_on_request() {
        let count = |s: &str, keep| {
            let mut t = Tree::new();
            t.parse(s, &Rules { keep_space: keep, dtd: false, max_depth: 0 }).unwrap();
            let e = t.document_element().unwrap();
            t[e].children.len()
        };
        assert_eq!([count("<a> <b/> </a>", false), count("<a> <b/> </a>", true)], [1, 3]);
        assert_eq!(count("<a xml:space='preserve'> <b/> </a>", false), 3);
    }
    #[test]
    fn faults_name_their_place() {
        let mut t = Tree::new();
        let f = t.parse("<a>\n  <b></a>", &Rules { keep_space: false, dtd: false, max_depth: 0 }).unwrap_err();
        assert_eq!((f.line, f.source.as_str()), (2, "  <b></a>"));
        assert!(t[ROOT].children.is_empty());
    }
    #[test]
    fn moving_nodes_keeps_the_tree_sound() {
        let mut t = tree("<a><b/><c/><d/></a>");
        let a = t.document_element().unwrap();
        let [b, c, d] = t[a].children[..] else { panic!() };
        assert!(t.insert(a, d, Some(b)));
        assert!(t.insert(c, b, None));
        assert_eq!(t.xml(a, false), "<a><d/><c><b/></c></a>");
        assert!(!t.insert(b, a, None), "Schleife");
        assert!(!t.insert(ROOT, d, None), "zweites Wurzelelement");
        assert!(t.replace(a, b, d));
        assert_eq!(t.xml(a, false), "<a><b/><c/></a>");
        assert!(t.replace(a, c, b), "der Nachbar rückt auf");
        assert_eq!(t.xml(a, false), "<a><c/></a>");
        let f = t.add(Kind::Fragment, "", "", "");
        let (x, y) = (t.add(Kind::Element, "x", "", ""), t.add(Kind::Text, "", "", "y"));
        assert!(t.insert(f, x, None) && t.insert(f, y, None) && t.insert(a, f, Some(c)));
        assert_eq!(t.xml(a, false), "<a><x/>y<c/></a>");
        let copy = t.copy(a, true);
        t.set_text(x, "neu");
        assert_eq!((t.xml(copy, false), t.xml(x, false)), ("<a><x/>y<c/></a>".into(), "<x>neu</x>".into()));
    }
    #[test]
    fn missing_namespace_declarations_are_added_once() {
        let mut t = tree("<a xmlns='u:1'/>");
        let a = t.document_element().unwrap();
        let (b, c) = (t.add(Kind::Element, "p:b", "u:2", ""), t.add(Kind::Element, "c", "", ""));
        assert!(t.insert(a, b, None) && t.insert(b, c, None));
        let d = t.add(Kind::Element, "p:d", "u:2", "");
        assert!(t.insert(c, d, None));
        assert_eq!(t.xml(a, false), "<a xmlns=\"u:1\"><p:b xmlns:p=\"u:2\"><c xmlns=\"\"><p:d/></c></p:b></a>");
        // Ein Teil für sich bringt mit, was weiter oben erklärt ist, auch wenn es erst tiefer gebraucht wird
        let t = tree("<a xmlns:p='u:2' xmlns:q='u:3'><p:b><c q:x='1'/><q:d/></p:b></a>");
        let b = t[t[ROOT].children[0]].children[0];
        assert_eq!(t.xml(b, false), "<p:b xmlns:p=\"u:2\"><c q:x=\"1\" xmlns:q=\"u:3\"/><q:d xmlns:q=\"u:3\"/></p:b>");
        assert_eq!(t.namespace(d, "p").as_deref(), Some("u:2"));
    }
}
