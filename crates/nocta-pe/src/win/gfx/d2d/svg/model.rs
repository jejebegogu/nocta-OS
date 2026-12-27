//! Baum eines SVG-Dokuments: lesen, ändern, als XML ausgeben und malen.
//!
//! Quellen: W3C „Scalable Vector Graphics (SVG) 1.1“, vor allem „Coordinate Systems, Transformations and
//! Units“ (Größe des äußersten `svg`); Microsoft-Dokumentation „SVG Support“ (Direct2D). Gemalt wird mit resvg,
//! das auch der Rest von Nocta für seine Symbole benutzt.

use super::super::path::Matrix;
use resvg::{tiny_skia, usvg};
use std::fmt::Write;
use std::str::FromStr;
use std::sync::Arc;

const NAMESPACE: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";

pub enum Content {
    Element { tag: String, attributes: Vec<(String, String)>, children: Vec<usize> },
    Text(String),
}
pub struct Node {
    pub parent: Option<usize>,
    pub content: Content,
}
/// Alle Knoten, auch entfernte: Programme dürfen ein Element behalten und woanders wieder einhängen.
pub struct Model {
    nodes: Vec<Node>,
    pub root: Option<usize>,
    pub viewport: [f32; 2],
    /// Zuletzt berechnetes Bild; jede Änderung verwirft es
    ready: Option<Option<Arc<usvg::Tree>>>,
}
impl Model {
    pub fn new(viewport: [f32; 2]) -> Model {
        let mut m = Model { nodes: Vec::new(), root: None, viewport, ready: None };
        m.root = Some(m.element("svg"));
        m
    }
    pub fn parse(xml: &[u8], viewport: [f32; 2]) -> Option<Model> {
        let mut m = Model { nodes: Vec::new(), root: None, viewport, ready: None };
        m.root = Some(m.add(xml)?);
        Some(m)
    }
    /// XML lesen; Ergebnis ist sein äußerstes Element, noch nirgends eingehängt.
    pub fn add(&mut self, xml: &[u8]) -> Option<usize> {
        let text = match xml {
            [0xFF, 0xFE, rest @ ..] => {
                String::from_utf16(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).ok()?
            }
            _ => std::str::from_utf8(xml.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(xml)).ok()?.to_string(),
        };
        let options = usvg::roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let doc = usvg::roxmltree::Document::parse_with_options(&text, options).ok()?;
        let top = doc.root_element();
        (top.tag_name().name() == "svg" || self.root.is_some()).then(|| self.take(top, None))
    }
    fn take(&mut self, from: usvg::roxmltree::Node, parent: Option<usize>) -> usize {
        let at = self.nodes.len();
        let attributes = from
            .attributes()
            .map(|a| {
                let front = if a.namespace() == Some(XLINK) { "xlink:" } else { "" };
                (format!("{front}{}", a.name()), a.value().to_string())
            })
            .collect();
        let tag = from.tag_name().name().to_string();
        self.nodes.push(Node { parent, content: Content::Element { tag, attributes, children: Vec::new() } });
        for c in from.children() {
            let id = if c.is_element() && c.tag_name().namespace().is_none_or(|n| n == NAMESPACE) {
                self.take(c, Some(at))
            } else if let Some(t) = c.text().filter(|t| c.is_text() && !t.trim().is_empty()) {
                self.nodes.push(Node { parent: Some(at), content: Content::Text(t.into()) });
                self.nodes.len() - 1
            } else {
                continue;
            };
            self.children_mut(at).push(id);
        }
        at
    }
    pub fn element(&mut self, tag: &str) -> usize {
        self.nodes.push(Node { parent: None, content: Content::Element { tag: tag.into(), attributes: Vec::new(), children: Vec::new() } });
        self.nodes.len() - 1
    }
    pub fn node(&self, id: usize) -> &Node {
        &self.nodes[id]
    }
    pub fn touch(&mut self) {
        self.ready = None;
    }
    pub fn children(&self, id: usize) -> &[usize] {
        match &self.nodes[id].content {
            Content::Element { children, .. } => children,
            Content::Text(_) => &[],
        }
    }
    fn children_mut(&mut self, id: usize) -> &mut Vec<usize> {
        self.touch();
        match &mut self.nodes[id].content {
            Content::Element { children, .. } => children,
            Content::Text(_) => unreachable!("Text hat keine Kinder"),
        }
    }
    pub fn is_text(&self, id: usize) -> bool {
        matches!(self.nodes[id].content, Content::Text(_))
    }
    pub fn set_text(&mut self, id: usize, s: String) -> bool {
        self.touch();
        match &mut self.nodes[id].content {
            Content::Text(t) => *t = s,
            _ => return false,
        }
        true
    }
    pub fn attributes(&self, id: usize) -> &[(String, String)] {
        match &self.nodes[id].content {
            Content::Element { attributes, .. } => attributes,
            Content::Text(_) => &[],
        }
    }
    pub fn attribute(&self, id: usize, name: &str) -> Option<&str> {
        self.attributes(id).iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    /// Setzen oder (ohne Wert) entfernen; falsch, wenn es nichts zu tun gab
    pub fn set_attribute(&mut self, id: usize, name: &str, value: Option<String>) -> bool {
        self.touch();
        let Content::Element { attributes, .. } = &mut self.nodes[id].content else { return false };
        let at = attributes.iter().position(|(n, _)| n == name);
        match (at, value) {
            (Some(i), Some(v)) => attributes[i].1 = v,
            (Some(i), None) => drop(attributes.remove(i)),
            (None, Some(v)) => attributes.push((name.into(), v)),
            (None, None) => return false,
        }
        true
    }
    /// Liegt `id` im Teilbaum von `top`?
    fn within(&self, top: usize, id: usize) -> bool {
        std::iter::successors(Some(id), |i| self.nodes[*i].parent).any(|i| i == top)
    }
    pub fn position(&self, parent: usize, child: usize) -> Option<usize> {
        self.children(parent).iter().position(|c| *c == child)
    }
    /// Kind an Stelle `at` einhängen; vorher verlässt es seinen alten Platz.
    pub fn insert(&mut self, parent: usize, child: usize, before: Option<usize>) -> bool {
        if self.is_text(parent) || self.within(child, parent) || before == Some(child) {
            return false;
        }
        if before.is_some_and(|b| self.position(parent, b).is_none()) {
            return false;
        }
        self.detach(child);
        let at = before.and_then(|b| self.position(parent, b)).unwrap_or(self.children(parent).len());
        self.children_mut(parent).insert(at, child);
        self.nodes[child].parent = Some(parent);
        true
    }
    pub fn detach(&mut self, child: usize) {
        self.touch();
        if self.root == Some(child) {
            self.root = None;
        }
        if let Some(p) = self.nodes[child].parent.take() {
            self.children_mut(p).retain(|c| *c != child);
        }
    }
    pub fn find(&self, id: &str) -> Option<usize> {
        let mut open = vec![self.root?];
        while let Some(n) = open.pop() {
            if self.attribute(n, "id") == Some(id) {
                return Some(n);
            }
            open.extend(self.children(n).iter().rev());
        }
        None
    }

    // ---- Ausgeben und malen --------------------------------------------------------------------------------

    pub fn to_xml(&self, top: usize) -> String {
        let mut out = String::new();
        self.write(top, true, &[], &mut out);
        out
    }
    /// `own`: Eigenschaften, die am äußersten Element die eigenen ersetzen
    fn write(&self, id: usize, first: bool, own: &[(&str, String)], out: &mut String) {
        let (tag, attributes, children) = match &self.nodes[id].content {
            Content::Text(t) => return escape(t, out),
            Content::Element { tag, attributes, children } => (tag, attributes, children),
        };
        let _ = write!(out, "<{tag}");
        if first {
            let _ = write!(out, " xmlns=\"{NAMESPACE}\" xmlns:xlink=\"{XLINK}\"");
        }
        let kept = attributes.iter().filter(|(n, _)| own.iter().all(|o| o.0 != n)).map(|(n, v)| (n.as_str(), v));
        for (n, v) in kept.chain(own.iter().map(|(n, v)| (*n, v))) {
            let _ = write!(out, " {n}=\"");
            escape(v, out);
            out.push('"');
        }
        if children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        children.iter().for_each(|c| self.write(*c, false, &[], out));
        let _ = write!(out, "</{tag}>");
    }
    /// Breite und Höhe des äußersten `svg`: ohne Angabe und in Prozent richten sie sich nach dem Sichtfenster.
    fn size(&self, root: usize) -> [f32; 2] {
        let one = |name: &str, whole: f32| {
            use svgtypes::LengthUnit::*;
            let Some(l) = self.attribute(root, name).and_then(|v| svgtypes::Length::from_str(v).ok()) else { return whole };
            let n = l.number as f32;
            match l.unit {
                None | Px => n,
                Percent => n * whole / 100.0,
                In => n * 96.0,
                Cm => n * 96.0 / 2.54,
                Mm => n * 96.0 / 25.4,
                Pt => n * 96.0 / 72.0,
                Pc => n * 16.0,
                Em => n * 12.0,
                Ex => n * 6.0,
            }
        };
        [one("width", self.viewport[0]), one("height", self.viewport[1])]
    }
    /// Fertig zerlegtes Bild; `None`, wenn es nichts zu malen gibt oder etwas darin nicht stimmt
    pub fn picture(&mut self) -> Option<Arc<usvg::Tree>> {
        if self.ready.is_none() {
            self.ready = Some(self.build());
        }
        self.ready.clone().flatten()
    }
    fn build(&self) -> Option<Arc<usvg::Tree>> {
        let root = self.root?;
        let [w, h] = self.size(root);
        let mut xml = String::new();
        self.write(root, true, &[("width", w.to_string()), ("height", h.to_string())], &mut xml);
        let mut o = usvg::Options::default();
        // Ein SVG darf keine Dateien vom Rechner nachladen; eingebettete Bilder gehen.
        o.image_href_resolver.resolve_string = Box::new(|_, _| None);
        usvg::Tree::from_str(&xml, &o).ok().map(Arc::new)
    }
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// Bild in ein Feld vorverrechneter Bildpunkte (R, G, B, A) malen; `m` führt dorthin.
pub fn render(tree: &usvg::Tree, m: &Matrix, w: u32, h: u32) -> Option<tiny_skia::Pixmap> {
    let mut map = tiny_skia::Pixmap::new(w, h)?;
    let [a, b, c, d, e, f] = m.0;
    resvg::render(tree, tiny_skia::Transform::from_row(a, b, c, d, e, f), &mut map.as_mut());
    Some(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    const RED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><g id="a"><path d="M0 0h1v2H0z" fill="red"/></g></svg>"#;
    #[test]
    fn viewport_and_changes() {
        let mut m = Model::parse(RED.as_bytes(), [8.0, 8.0]).unwrap();
        let at = |m: &mut Model, x| {
            let p = m.picture().unwrap();
            assert_eq!([p.size().width(), p.size().height()], [8.0, 8.0]);
            let c = render(&p, &Matrix::IDENTITY, 8, 8).unwrap().pixel(x, 4).unwrap();
            [c.red(), c.green(), c.blue(), c.alpha()]
        };
        assert_eq!((at(&mut m, 1), at(&mut m, 6)), ([255, 0, 0, 255], [0; 4]));
        let g = m.find("a").unwrap();
        let path = m.children(g)[0];
        assert!(m.set_attribute(path, "fill", Some("#0000ff".into())));
        assert_eq!(at(&mut m, 1), [0, 0, 255, 255]);
        assert!(!m.insert(path, g, None), "Kreis im Baum");
        m.detach(g);
        assert_eq!(m.find("a"), None);
        assert_eq!(m.to_xml(g).matches("path").count(), 1);
        assert!(m.insert(m.root.unwrap(), g, None));
        assert_eq!(m.find("a"), Some(g));
    }
    #[test]
    fn refuses_nonsense() {
        assert!(Model::parse(b"<svg><g></svg>", [1.0; 2]).is_none());
        assert!(Model::parse(b"<html/>", [1.0; 2]).is_none());
        // Ohne Namensraum nehmen Programme SVG trotzdem
        assert!(Model::parse(b"<svg><g/></svg>", [1.0; 2]).unwrap().picture().is_some());
    }
}
