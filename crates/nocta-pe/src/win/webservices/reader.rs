#![allow(non_snake_case)]
//! WS_XML_READER: liest XML vorwärts, Knoten für Knoten. Eingabe ist ein Puffer, ein Rückruf des Programms oder ein WS_XML_BUFFER,
//! als Text (UTF-8, UTF-16), MTOM oder rohe Bytes. Binäres XML (MC-NBFX) gibt es nicht (KI-PE-090).

use super::*;
use crate::wow;
use std::sync::Arc;

pub type Name = Arc<[u8]>;
pub const XML_NS: &[u8] = b"http://www.w3.org/XML/1998/namespace";

#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub prefix: Name,
    pub local: Name,
    pub ns: Name,
    pub value: Name,
    /// Namensraum-Angabe; `local` ist dann leer und `prefix` der erklärte Präfix, `ns` sein Namensraum
    pub declares: bool,
    pub single: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub prefix: Name,
    pub local: Name,
    pub ns: Name,
    pub attributes: Vec<Attribute>,
    pub empty: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Start,
    Element(Arc<Element>),
    Text(Name),
    /// rohe Bytes (Kodierung RAW)
    Bytes(Name),
    EndElement,
    Comment(Name),
    CData,
    EndCData,
    End,
}
enum Source {
    Done,
    /// WS_READ_CALLBACK und sein Zustand
    Stream(usize, usize),
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Text,
    Mtom,
    Raw,
}
pub struct Reader {
    source: Source,
    mode: Mode,
    /// 0: noch nicht erkannt, sonst WS_CHARSET
    charset: u32,
    /// noch nicht umgewandelte Bytes der Eingabe (UTF-16, MTOM)
    input: Vec<u8>,
    data: Vec<u8>,
    at: usize,
    pub node: Node,
    open: Vec<(Name, Name, usize)>,
    scope: Vec<(Name, Name)>,
    in_cdata: bool,
    seen_root: bool,
    fragment: bool,
    /// gewähltes Attribut; `true`: sein Wert ist schon gelesen
    attribute: Option<(usize, bool)>,
    /// gelesene Zeichen des Textknotens (UTF-16) und wie viele davon weg sind
    chars: Option<(Vec<u16>, usize)>,
    bytes: Option<(Vec<u8>, usize)>,
    /// Strukturen des Knotens, den WsGetReaderNode herausgibt
    given: Heap,
    chunk: usize,
    max_depth: usize,
}

fn is_space(b: &[u8]) -> bool {
    b.iter().all(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
}
fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    b.windows(what.len()).position(|w| w == what)
}
fn name(b: &[u8]) -> Name {
    b.into()
}
/// Name in Präfix und Rest teilen
fn split(b: &[u8]) -> (&[u8], &[u8]) {
    match b.iter().position(|c| *c == b':') {
        Some(i) => (&b[..i], &b[i + 1..]),
        None => (b"", b),
    }
}
fn valid_name(b: &[u8]) -> bool {
    let first = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c >= 0x80;
    !b.is_empty() && first(b[0]) && b.iter().all(|c| first(*c) || c.is_ascii_digit() || matches!(c, b'-' | b'.'))
}

impl Reader {
    pub fn new() -> Reader {
        Reader {
            source: Source::Done,
            mode: Mode::Text,
            charset: 1,
            input: Vec::new(),
            data: Vec::new(),
            at: 0,
            node: Node::Start,
            open: Vec::new(),
            scope: vec![(name(b"xml"), name(XML_NS)), (name(b""), name(b""))],
            in_cdata: false,
            seen_root: false,
            fragment: false,
            attribute: None,
            chars: None,
            bytes: None,
            given: Heap::new(usize::MAX),
            chunk: 4096,
            max_depth: 32,
        }
    }
    /// Leser über ein Stück XML (UTF-8) ohne feste Wurzel
    pub fn from_buffer(xml: &[u8]) -> Reader {
        Reader { data: xml.to_vec(), fragment: true, max_depth: 1 << 16, ..Reader::new() }
    }
    /// Leser über fertig empfangene Bytes; `charset` 0 erkennt den Zeichensatz
    pub fn from_bytes(b: Vec<u8>, encoding: Encoding) -> Res<Reader> {
        let mut r = Reader { input: b, ..Reader::new() };
        match encoding {
            Encoding::Text(charset) => r.charset = charset,
            Encoding::Mtom => (r.mode, r.charset) = (Mode::Mtom, 0),
            Encoding::Raw => r.mode = Mode::Raw,
        }
        r.convert()?;
        Ok(r)
    }

    // ---- Eingabe ----

    /// Weitere Bytes vom Rückruf holen; `false` am Ende
    fn more(&mut self) -> Res<bool> {
        let Source::Stream(f, state) = self.source else { return Ok(false) };
        let mut buf = vec![0u8; self.chunk];
        let mut n = 0u32;
        // SAFETY: WS_READ_CALLBACK des Programms; Puffer und Zähler leben, bis er zurückkehrt
        let hr = unsafe { wow::call_app(f, &[state, buf.as_mut_ptr() as usize, buf.len(), &mut n as *mut u32 as usize, 0, 0]) } as i32;
        if hr < 0 {
            return fault(hr, "The read callback failed.");
        }
        if n == 0 {
            self.source = Source::Done;
        }
        self.input.extend_from_slice(&buf[..(n as usize).min(buf.len())]);
        self.chunk = (self.chunk * 2).min(1 << 20);
        self.convert()?;
        Ok(n != 0)
    }
    /// Eingabe nach UTF-8 bringen
    fn convert(&mut self) -> Res<()> {
        let last = matches!(self.source, Source::Done);
        match self.mode {
            Mode::Raw => {
                self.data.append(&mut self.input);
                return Ok(());
            }
            Mode::Mtom if !last => return Ok(()), // Teile kommen nach dem XML, also alles abwarten
            Mode::Mtom => {
                let all = std::mem::take(&mut self.input);
                self.input = unpack_mtom(&all)?;
                self.mode = Mode::Text;
            }
            Mode::Text => {}
        }
        if self.charset == 0 {
            if self.input.len() < 4 && !last {
                return Ok(());
            }
            let b = &self.input;
            self.charset = match () {
                _ if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(b"<\0") => 2,
                _ if b.starts_with(&[0xFE, 0xFF]) || b.starts_with(b"\0<") => 3,
                _ => 1,
            };
        }
        if self.charset == 1 {
            self.data.append(&mut self.input);
        } else {
            let big = self.charset == 3;
            let unit = |c: &[u8]| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) };
            let mut u: Vec<u16> = self.input.chunks_exact(2).map(unit).collect();
            // Ein halbes Ersatzpaar wartet auf seine zweite Hälfte
            if !last && u.last().is_some_and(|c| (0xD800..0xDC00).contains(c)) {
                u.pop();
            }
            self.input.drain(..u.len() * 2);
            self.data.extend(String::from_utf16_lossy(&u).bytes());
        }
        if self.at == 0 && self.data.starts_with(b"\xEF\xBB\xBF") && self.node == Node::Start {
            self.data.drain(..3);
        }
        Ok(())
    }
    fn starts(&mut self, s: &[u8]) -> Res<bool> {
        while self.data.len() - self.at < s.len() && s.starts_with(&self.data[self.at..]) {
            if !self.more()? {
                return Ok(false);
            }
        }
        Ok(self.data[self.at..].starts_with(s))
    }
    /// Alles bis `end` (ausschließlich) ab `at`; danach steht `at` hinter `end`
    fn until(&mut self, end: &[u8]) -> Res<Option<Vec<u8>>> {
        let mut from = self.at;
        loop {
            if let Some(i) = find(&self.data[from..], end) {
                let v = self.data[self.at..from + i].to_vec();
                self.at = from + i + end.len();
                return Ok(Some(v));
            }
            from = self.data.len().saturating_sub(end.len() - 1).max(self.at);
            if !self.more()? {
                return Ok(None);
            }
        }
    }
    /// Ein ganzes Start-Tag ohne `<` und `>`; Anführungszeichen schützen `>`
    fn tag(&mut self) -> Res<Vec<u8>> {
        let (mut i, mut quote) = (self.at, 0u8);
        loop {
            while i < self.data.len() {
                let c = self.data[i];
                match c {
                    _ if quote != 0 => quote = if c == quote { 0 } else { quote },
                    b'"' | b'\'' => quote = c,
                    b'>' => {
                        let v = self.data[self.at..i].to_vec();
                        self.at = i + 1;
                        return Ok(v);
                    }
                    b'<' => return bad("A start tag contains '<'."),
                    _ => {}
                }
                i += 1;
            }
            if !self.more()? {
                return bad("The document ends inside a tag.");
            }
        }
    }

    // ---- Knoten ----

    /// Weiter zum nächsten Knoten
    pub fn advance(&mut self) -> Res<()> {
        self.chars = None;
        self.bytes = None;
        if let Some((_, done)) = &mut self.attribute {
            *done = true;
            return Ok(());
        }
        // Schon Gelesenes nicht aufheben, sonst wächst der Puffer bei langen Eingaben mit
        if self.at > 1 << 16 {
            self.data.drain(..self.at);
            self.at = 0;
        }
        if let Node::Element(e) = &self.node {
            if e.empty {
                self.node = Node::EndElement;
                return Ok(());
            }
        }
        if self.node == Node::EndElement {
            if let Some((_, _, n)) = self.open.pop() {
                self.scope.truncate(n);
            }
        }
        if self.node == Node::End {
            return bad("The reader is at the end of the document.");
        }
        self.node = self.next_node()?;
        Ok(())
    }
    fn next_node(&mut self) -> Res<Node> {
        if self.mode == Mode::Raw {
            if self.at == self.data.len() && !self.more()? {
                return Ok(Node::End);
            }
            let b = name(&self.data[self.at..]);
            self.at = self.data.len();
            return Ok(Node::Bytes(b));
        }
        if self.in_cdata {
            if self.starts(b"]]>")? {
                self.at += 3;
                self.in_cdata = false;
                return Ok(Node::EndCData);
            }
            let Some(t) = self.until(b"]]>")? else { return bad("The document ends inside a CDATA section.") };
            self.at -= 3;
            return Ok(Node::Text(utf8(line_ends(&t))?));
        }
        loop {
            if self.at == self.data.len() && !self.more()? {
                return match self.open.last() {
                    Some(o) => bad(format!("The document ends inside the element '{}'.", String::from_utf8_lossy(&o.1))),
                    None if !self.seen_root && !self.fragment && self.at > 0 => bad("The document has no root element."),
                    None => Ok(Node::End),
                };
            }
            if self.data[self.at] != b'<' {
                let text = match self.until(b"<")? {
                    Some(t) => {
                        self.at -= 1;
                        t
                    }
                    None => {
                        let t = self.data[self.at..].to_vec();
                        self.at = self.data.len();
                        t
                    }
                };
                if self.open.is_empty() && !self.fragment {
                    if is_space(&text) {
                        continue;
                    }
                    return bad("There is text outside of the root element.");
                }
                return Ok(Node::Text(utf8(unescape(&line_ends(&text), false)?)?));
            }
            if self.starts(b"<!--")? {
                self.at += 4;
                let Some(t) = self.until(b"-->")? else { return bad("The document ends inside a comment.") };
                return Ok(Node::Comment(utf8(t)?));
            }
            if self.starts(b"<![CDATA[")? {
                if self.open.is_empty() && !self.fragment {
                    return bad("There is a CDATA section outside of the root element.");
                }
                self.at += 9;
                self.in_cdata = true;
                return Ok(Node::CData);
            }
            if self.starts(b"<?")? {
                if self.until(b"?>")?.is_none() {
                    return bad("The document ends inside a declaration.");
                }
                continue;
            }
            if self.starts(b"<!")? {
                return bad("Document type declarations are not allowed.");
            }
            self.at += 1;
            let tag = self.tag()?;
            return match tag.strip_prefix(b"/") {
                Some(end) => self.end_tag(end),
                None => self.start_tag(&tag),
            };
        }
    }
    fn end_tag(&mut self, t: &[u8]) -> Res<Node> {
        let (prefix, local) = split(t.trim_ascii_end());
        match self.open.last() {
            Some(o) if *o.0 == *prefix && *o.1 == *local => Ok(Node::EndElement),
            Some(o) => bad(format!("The end element '{}' was expected.", String::from_utf8_lossy(&o.1))),
            None => bad("There is an end element without a start element."),
        }
    }
    fn start_tag(&mut self, t: &[u8]) -> Res<Node> {
        let (t, empty) = t.strip_suffix(b"/").map_or((t, false), |t| (t, true));
        let end = t.iter().position(|c| c.is_ascii_whitespace()).unwrap_or(t.len());
        let (prefix, local) = split(&t[..end]);
        if !valid_name(local) || !(prefix.is_empty() || valid_name(prefix)) {
            return bad("An element name is not valid.");
        }
        if self.open.is_empty() && self.seen_root && !self.fragment {
            return bad("There is more than one root element.");
        }
        if self.open.len() >= self.max_depth {
            return fault(QUOTA_EXCEEDED, "The elements are nested too deeply.");
        }
        let mut raw = Vec::new();
        let mut rest = t[end..].trim_ascii();
        while !rest.is_empty() {
            let Some(eq) = rest.iter().position(|c| *c == b'=') else { return bad("An attribute has no value.") };
            let (n, after) = (rest[..eq].trim_ascii_end(), rest[eq + 1..].trim_ascii_start());
            let q = match after.first() {
                Some(q @ (b'"' | b'\'')) => *q,
                _ => return bad("An attribute value is not quoted."),
            };
            let Some(close) = after[1..].iter().position(|c| *c == q) else { return bad("An attribute value does not end.") };
            let (p, l) = split(n);
            if !valid_name(l) || !(p.is_empty() || valid_name(p)) {
                return bad("An attribute name is not valid.");
            }
            if after[1..close + 1].contains(&b'<') {
                return bad("An attribute value must not contain '<'.");
            }
            raw.push((n.to_vec(), utf8(unescape(&after[1..close + 1], true)?)?, q == b'\''));
            let next = &after[close + 2..];
            if !next.is_empty() && !next[0].is_ascii_whitespace() {
                return bad("There is no space between two attributes.");
            }
            rest = next.trim_ascii_start();
        }
        let floor = self.scope.len();
        for (n, v, _) in &raw {
            let (p, l) = split(n);
            let declared = if n == b"xmlns" { b"" } else { l };
            if n == b"xmlns" || p == b"xmlns" {
                self.scope.push((name(declared), v.clone()));
            }
        }
        let mut attributes: Vec<Attribute> = Vec::new();
        for (n, value, single) in raw {
            let (p, l) = split(&n);
            let a = if n == b"xmlns" || p == b"xmlns" {
                let declared = if p.is_empty() { name(b"") } else { name(l) };
                Attribute { prefix: declared, local: name(b""), ns: value.clone(), value, declares: true, single }
            } else {
                // Ohne Präfix hat ein Attribut keinen Namensraum
                let ns = if p.is_empty() { name(b"") } else { self.lookup(p)? };
                Attribute { prefix: name(p), local: name(l), ns, value, declares: false, single }
            };
            if attributes
                .iter()
                .any(|o| o.declares == a.declares && o.local == a.local && if a.declares { o.prefix == a.prefix } else { o.ns == a.ns })
            {
                return bad(format!("The attribute '{}' appears twice.", String::from_utf8_lossy(&n)));
            }
            attributes.push(a);
        }
        let ns = self.lookup(prefix)?;
        self.open.push((name(prefix), name(local), floor));
        self.seen_root = true;
        Ok(Node::Element(Arc::new(Element { prefix: name(prefix), local: name(local), ns, attributes, empty })))
    }
    /// Namensraum eines Präfixes an dieser Stelle
    pub fn lookup(&self, prefix: &[u8]) -> Res<Name> {
        match self.scope.iter().rev().find(|s| *s.0 == *prefix) {
            Some(s) if !s.1.is_empty() || prefix.is_empty() => Ok(s.1.clone()),
            _ => bad(format!("The namespace prefix '{}' is not defined.", String::from_utf8_lossy(prefix))),
        }
    }
    /// Alle hier gültigen Präfixe, innere zuerst, jeder einmal
    pub fn in_scope(&self) -> Vec<(Name, Name)> {
        let mut v: Vec<(Name, Name)> = Vec::new();
        for s in self.scope.iter().rev() {
            if *s.0 != *b"xml" && !v.iter().any(|o| o.0 == s.0) {
                v.push(s.clone());
            }
        }
        v
    }

    // ---- Bewegungen ----

    /// Knoten, wie das Programm ihn sieht: innerhalb eines Attributs dessen Wert
    pub fn current(&self) -> Node {
        match (self.attribute, &self.node) {
            (Some((_, true)), _) => Node::End,
            (Some((i, false)), Node::Element(e)) => Node::Text(e.attributes[i].value.clone()),
            _ => self.node.clone(),
        }
    }
    /// Über Leerraum und Kommentare hinweg; ein ganz gelesener Text zählt wie Leerraum
    pub fn skip_space(&mut self) -> Res<()> {
        loop {
            let pass = match self.current() {
                Node::Start | Node::Comment(_) | Node::CData | Node::EndCData => true,
                Node::Text(t) => is_space(&t) || self.chars.as_ref().is_some_and(|c| c.1 == c.0.len()),
                _ => false,
            };
            if !pass {
                return Ok(());
            }
            self.advance()?;
        }
    }
    pub fn element(&self) -> Res<Arc<Element>> {
        match (&self.node, self.attribute) {
            (Node::Element(e), None) => Ok(e.clone()),
            _ => bad("The reader is not on a start element."),
        }
    }
    /// Zum nächsten Start-Element; passt sein Name?
    pub fn to_element(&mut self, local: Option<&[u8]>, ns: Option<&[u8]>) -> Res<bool> {
        self.skip_space()?;
        Ok(self.element().is_ok_and(|e| local.is_none_or(|l| *e.local == *l) && ns.is_none_or(|n| *e.ns == *n)))
    }
    /// Beginnt das XML mit diesem Element?
    pub fn to_element_of(mut self, local: &[u8], ns: &[u8]) -> bool {
        self.to_element(Some(local), Some(ns)).unwrap_or(false)
    }
    pub fn allow_depth(&mut self, n: usize) {
        self.max_depth = n;
    }
    pub fn start_element(&mut self) -> Res<()> {
        self.skip_space()?;
        self.element()?;
        self.advance()
    }
    pub fn end_element(&mut self) -> Res<()> {
        self.skip_space()?;
        if self.current() != Node::EndElement {
            return bad(match self.current() {
                Node::Element(e) => format!("The element '{}' was not expected.", String::from_utf8_lossy(&e.local)),
                _ => "An end element was expected.".into(),
            });
        }
        self.advance()
    }
    /// Den Knoten samt Inhalt überspringen
    pub fn skip(&mut self) -> Res<()> {
        if self.element().is_ok() {
            let depth = self.open.len();
            while !(self.node == Node::EndElement && self.open.len() == depth) {
                self.advance()?;
            }
        }
        self.advance()
    }
    pub fn start_attribute(&mut self, i: usize) -> Res<()> {
        if self.element()?.attributes.len() <= i {
            return fault(E_INVALIDARG, "There is no attribute with this index.");
        }
        self.attribute = Some((i, false));
        self.chars = None;
        self.bytes = None;
        Ok(())
    }
    pub fn end_attribute(&mut self) -> Res<()> {
        self.chars = None;
        self.bytes = None;
        match self.attribute.take() {
            Some(_) => Ok(()),
            None => fault(INVALID_OPERATION, "The reader is not inside an attribute."),
        }
    }
    /// Gesamter Text bis zum nächsten Element oder Ende
    pub fn text(&mut self) -> Res<Vec<u8>> {
        let mut v = Vec::new();
        loop {
            match self.current() {
                Node::Text(t) | Node::Bytes(t) => v.extend_from_slice(&t),
                Node::Start | Node::Comment(_) | Node::CData | Node::EndCData => {}
                _ => return Ok(v),
            }
            self.advance()?;
        }
    }
    fn read_chars(&mut self, max: usize) -> Res<Vec<u16>> {
        loop {
            if let Some((all, at)) = &mut self.chars {
                if *at < all.len() && max > 0 {
                    let mut end = at.saturating_add(max).min(all.len());
                    // Ersatzpaare bleiben zusammen, wenn mehr als ein Zeichen Platz hat
                    if end < all.len() && end - *at > 1 && (0xD800..0xDC00).contains(&all[end - 1]) {
                        end -= 1;
                    }
                    let v = all[*at..end].to_vec();
                    *at = end;
                    return Ok(v);
                }
                if max == 0 {
                    return Ok(Vec::new());
                }
                self.advance()?;
            }
            match self.current() {
                Node::Text(t) => self.chars = Some((String::from_utf8_lossy(&t).encode_utf16().collect(), 0)),
                Node::Start | Node::Comment(_) | Node::CData | Node::EndCData => self.advance()?,
                Node::Bytes(_) => return fault(INVALID_OPERATION, "Raw content can only be read as bytes."),
                _ => return Ok(Vec::new()),
            }
        }
    }
    fn read_bytes(&mut self, max: usize) -> Res<Vec<u8>> {
        loop {
            if let Some((all, at)) = &mut self.bytes {
                let v = all[*at..at.saturating_add(max).min(all.len())].to_vec();
                *at += v.len();
                if !v.is_empty() || max == 0 || self.mode != Mode::Raw {
                    return Ok(v);
                }
                self.advance()?;
            }
            if self.mode == Mode::Raw {
                match self.current() {
                    Node::Bytes(b) => self.bytes = Some((b.to_vec(), 0)),
                    Node::End => return Ok(Vec::new()),
                    _ => self.advance()?,
                }
            } else {
                let text = self.text()?;
                self.bytes = Some((values::base64(&text)?, 0));
            }
        }
    }
    /// Alle Bytes bis zum nächsten Element oder Ende
    pub fn all_bytes(&mut self) -> Res<Vec<u8>> {
        let mut v = Vec::new();
        loop {
            let part = self.read_bytes(usize::MAX)?;
            if part.is_empty() {
                self.bytes = None;
                return Ok(v);
            }
            v.extend(part);
        }
    }
    /// Alles bis zum Ende des Elements als eigenständiges XML
    pub fn take_content(&mut self) -> Res<Vec<u8>> {
        let mut w = writer::Writer::to_memory();
        while !matches!(self.current(), Node::EndElement | Node::End) {
            self.copy_to(&mut w)?;
        }
        w.finish()
    }
    /// Element (oder das ganze Dokument) als eigenständiges XML
    pub fn take_buffer(&mut self) -> Res<Vec<u8>> {
        let mut w = writer::Writer::to_memory();
        if self.node == Node::Start {
            self.advance()?;
            while self.node != Node::End {
                self.copy_to(&mut w)?;
            }
        } else {
            self.copy_to(&mut w)?;
        }
        w.finish()
    }
    /// Den Knoten samt Inhalt nach `w` schreiben und weitergehen
    pub fn copy_to(&mut self, w: &mut writer::Writer) -> Res<()> {
        if self.element().is_err() {
            match self.current() {
                Node::Text(t) => w.text(&t)?,
                Node::Bytes(b) => w.bytes(&b)?,
                Node::Comment(c) => w.comment(&c)?,
                Node::Start | Node::CData | Node::EndCData => {}
                Node::EndElement | Node::End => return fault(INVALID_OPERATION, "There is no node to copy here."),
                Node::Element(_) => {}
            }
            return self.advance();
        }
        // Text und Attribute dürfen Präfixe von weiter außen benutzen (QNames), also kommen alle mit
        let mut outer = self.in_scope();
        let depth = self.open.len();
        loop {
            match self.current() {
                Node::Element(e) => {
                    w.start_element(Some(&e.prefix), &e.local, &e.ns)?;
                    for (p, u) in outer.drain(..) {
                        w.declare(&p, &u)?;
                    }
                    for a in &e.attributes {
                        if a.declares {
                            w.declare(&a.prefix, &a.ns)?;
                        } else {
                            w.attribute(Some(&a.prefix), &a.local, &a.ns, &a.value)?;
                        }
                    }
                }
                Node::Text(t) => w.text(&t)?,
                Node::Comment(c) => w.comment(&c)?,
                Node::EndElement => w.end_element()?,
                _ => {}
            }
            let last = self.node == Node::EndElement && self.open.len() == depth;
            self.advance()?;
            if last {
                return Ok(());
            }
        }
    }

    // ---- WsGetReaderNode ----

    /// Knoten als WS_XML_NODE; gültig bis zum nächsten Aufruf
    fn give_node(&mut self) -> Res<usize> {
        self.given.reset();
        let h = &mut self.given;
        let ps = ptr_size();
        // WS_XML_UTF8_TEXT: Art, dann WS_XML_STRING; WS_XML_BASE64_TEXT: Art, Zeiger, Länge
        fn text(h: &mut Heap, t: &[u8]) -> Res<usize> {
            let s = h.copy(t)?;
            let p = h.alloc(5 * ptr_size())?;
            // SAFETY: WS_XML_UTF8_TEXT ist fünf Zeiger groß
            unsafe { Put(p).num(1u32).xml(s) };
            Ok(p)
        }
        let current = match (self.attribute, &self.node) {
            (Some((_, true)), _) => &Node::End,
            (Some((i, false)), Node::Element(e)) => &Node::Text(e.attributes[i].value.clone()),
            (_, n) => n,
        };
        // SAFETY (alle Put unten): die Stücke sind so groß angelegt wie die Struktur, die hineinkommt
        let node = h.alloc(8 * ps + 8)?;
        let mut p = Put(node);
        match current {
            Node::Element(e) => {
                let list = h.alloc(e.attributes.len() * ps)?;
                for (i, a) in e.attributes.iter().enumerate() {
                    let (prefix, local, ns) = (h.xml_string(&a.prefix)?, h.xml_string(&a.local)?, h.xml_string(&a.ns)?);
                    let value = text(h, &a.value)?;
                    let one = h.alloc(5 * ps)?;
                    unsafe {
                        Put(one).num(a.single as u8).num(a.declares as u8).ptr(prefix).ptr(local).ptr(ns).ptr(value);
                        put_ptr((list + i * ps) as *mut u8, one);
                    }
                }
                let (prefix, local, ns) = (h.xml_string(&e.prefix)?, h.xml_string(&e.local)?, h.xml_string(&e.ns)?);
                unsafe { p.num(1u32).ptr(prefix).ptr(local).ptr(ns).num(e.attributes.len() as u32).ptr(list).num(e.empty as u32) };
            }
            Node::Text(t) => {
                let t = text(h, t)?;
                unsafe { p.num(2u32).ptr(t) };
            }
            Node::Bytes(b) => {
                let (at, n) = h.copy(b)?;
                let t = h.alloc(3 * ps)?;
                unsafe {
                    Put(t).num(3u32).ptr(at).num(n as u32);
                    p.num(2u32).ptr(t);
                }
            }
            Node::Comment(c) => {
                let s = h.copy(c)?;
                unsafe { p.num(4u32).xml(s) };
            }
            n => {
                let kind: u32 = match n {
                    Node::EndElement => 3,
                    Node::CData => 6,
                    Node::EndCData => 7,
                    Node::End => 8,
                    _ => 9,
                };
                unsafe { p.num(kind) };
            }
        }
        Ok(node)
    }
}

fn utf8(b: Vec<u8>) -> Res<Name> {
    match std::str::from_utf8(&b) {
        Ok(_) if b.iter().any(|c| *c < b' ' && !matches!(c, b'\t' | b'\n' | b'\r')) => {
            bad("The text contains a character that XML does not allow.")
        }
        Ok(_) => Ok(b.into()),
        Err(_) => bad("The text is not valid UTF-8."),
    }
}
/// Zeilenenden vereinheitlichen (XML 1.0, Abschnitt 2.11)
fn line_ends(b: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(b.len());
    for (i, c) in b.iter().enumerate() {
        match c {
            b'\r' if b.get(i + 1) == Some(&b'\n') => {}
            b'\r' => v.push(b'\n'),
            _ => v.push(*c),
        }
    }
    v
}
/// Verweise auflösen; in Attributen wird Leerraum außerdem zum Leerzeichen
fn unescape(b: &[u8], attribute: bool) -> Res<Vec<u8>> {
    let mut v = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'&' => {
                let Some(n) = b[i..].iter().position(|c| *c == b';') else { return bad("A character reference does not end.") };
                let word = &b[i + 1..i + n];
                match word {
                    b"lt" => v.push(b'<'),
                    b"gt" => v.push(b'>'),
                    b"amp" => v.push(b'&'),
                    b"quot" => v.push(b'"'),
                    b"apos" => v.push(b'\''),
                    _ => {
                        let s = std::str::from_utf8(word).unwrap_or("");
                        let code = match s.strip_prefix("#x") {
                            Some(h) => u32::from_str_radix(h, 16).ok(),
                            None => s.strip_prefix('#').and_then(|d| d.parse().ok()),
                        };
                        let Some(c) = code.filter(|c| *c >= 0x20 || matches!(c, 9 | 10 | 13)).and_then(char::from_u32) else {
                            return bad(format!("The character reference '&{s};' is not valid."));
                        };
                        v.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                }
                i += n;
            }
            b'\t' | b'\n' | b'\r' if attribute => v.push(b' '),
            c => v.push(c),
        }
        i += 1;
    }
    Ok(v)
}
/// MTOM (multipart/related, XOP): das XML-Stück, mit den Anhängen als Base64 an ihrer Stelle
fn unpack_mtom(b: &[u8]) -> Res<Vec<u8>> {
    let mut parts: Vec<(String, &[u8])> = Vec::new();
    let Some(start) = find(b, b"--") else { return bad("The MIME boundary is missing.") };
    let line = &b[start..start + b[start..].iter().position(|c| matches!(c, b'\r' | b'\n')).unwrap_or(b.len() - start)];
    let boundary = line.trim_ascii_end();
    let mut rest = &b[start + line.len()..];
    let inner = [b"\r\n", boundary].concat();
    while let Some(head) = find(rest, b"\r\n\r\n") {
        let Some(end) = find(&rest[head + 4..], &inner).map(|e| head + 4 + e) else { break };
        let fields = super::super::http::parse_fields(&String::from_utf8_lossy(&rest[..head])).unwrap_or_default();
        let id = super::super::http::field(&fields, "Content-ID").unwrap_or("").trim_matches(['<', '>', ' ']).to_string();
        parts.push((id, &rest[head + 4..end]));
        rest = &rest[end + inner.len()..];
        if rest.starts_with(b"--") {
            break;
        }
    }
    let Some((_, xml)) = parts.first() else { return bad("The MIME document has no parts.") };
    if parts.len() == 1 {
        return Ok(xml.to_vec());
    }
    let mut r = Reader { data: xml.to_vec(), max_depth: 1 << 16, ..Reader::new() };
    let mut w = writer::Writer::to_memory();
    r.advance()?;
    while r.node != Node::End {
        let include = r.element().ok().filter(|e| &*e.local == b"Include" && &*e.ns == b"http://www.w3.org/2004/08/xop/include");
        if let Some(e) = include {
            let href = e.attributes.iter().find(|a| &*a.local == b"href").map(|a| String::from_utf8_lossy(&a.value).into_owned());
            let id = super::super::weburl::unescape(href.as_deref().and_then(|h| h.strip_prefix("cid:")).unwrap_or(""));
            let Some(part) = parts.iter().find(|p| p.0 == id) else { return bad("A MIME part is missing.") };
            w.text(super::super::crypt32::b64_encode(part.1).as_bytes())?;
            r.skip()?;
            continue;
        }
        match r.current() {
            Node::Element(e) => {
                w.start_element(Some(&e.prefix), &e.local, &e.ns)?;
                for a in &e.attributes {
                    if a.declares {
                        w.declare(&a.prefix, &a.ns)?;
                    } else {
                        w.attribute(Some(&a.prefix), &a.local, &a.ns, &a.value)?;
                    }
                }
            }
            Node::Text(t) => w.text(&t)?,
            Node::EndElement => w.end_element()?,
            _ => {}
        }
        r.advance()?;
    }
    w.finish()
}

pub enum Encoding {
    Text(u32),
    Mtom,
    Raw,
}
/// WS_XML_READER_ENCODING und WS_XML_WRITER_ENCODING beginnen gleich: Art, bei Text dann der Zeichensatz
///
/// # Safety
/// `p` ist null oder zeigt auf eine solche Struktur.
pub unsafe fn encoding(p: usize) -> Res<Option<Encoding>> {
    if p == 0 {
        return Ok(None);
    }
    let mut l = Look(p);
    match l.num::<u32>() {
        1 => match l.num::<u32>() {
            c @ 0..=3 => Ok(Some(Encoding::Text(c))),
            _ => fault(E_INVALIDARG, "Unknown character set."),
        },
        2 => unsupported("Binary XML"),
        3 => Ok(Some(Encoding::Mtom)),
        4 => Ok(Some(Encoding::Raw)),
        _ => fault(E_INVALIDARG, "Unknown encoding."),
    }
}

// ---- Funktionen ---------------------------------------------------------------------------------------------

/// WS_XML_READER mit den Eigenschaften, die für jede neue Eingabe gelten
/// Der Leser steht vorn: Rückrufe eigener Typen bekommen ihn als WS_XML_READER
#[repr(C)]
pub struct ReaderObject {
    pub reader: Reader,
    defaults: Vec<(u32, u64)>,
}
impl ReaderObject {
    pub fn with(reader: Reader) -> ReaderObject {
        ReaderObject { reader, defaults: Vec::new() }
    }
}
unsafe fn settings(props: usize, count: u32) -> Res<Vec<(u32, u64)>> {
    properties(props, count).into_iter().map(|(id, v, n)| Ok((id, property_number(v, n)?))).collect()
}
fn apply(r: &mut Reader, all: &[(u32, u64)]) {
    for (id, v) in all {
        match id {
            0 => r.max_depth = *v as usize,
            1 => r.fragment = *v != 0,
            8 => r.chunk = (*v as usize).clamp(256, 1 << 20),
            _ => {} // Obergrenzen, die hier kein Speicherproblem lösen
        }
    }
}
unsafe extern "win64" fn WsCreateReader(props: usize, count: u32, out: *mut u8, error: usize) -> i32 {
    create(out, error, || {
        let defaults = settings(props, count)?;
        let mut reader = Reader::new();
        apply(&mut reader, &defaults);
        Ok(ReaderObject { reader, defaults })
    })
}
unsafe extern "win64" fn WsFreeReader(reader: usize) {
    free::<ReaderObject>(reader);
}
/// # Safety
/// `p` ist ein lebender WS_XML_READER.
pub unsafe fn of<'a>(p: usize) -> Res<&'a mut Reader> {
    Ok(&mut object::<ReaderObject>(p)?.reader)
}
unsafe extern "win64" fn WsSetInput(reader: usize, enc: usize, input: usize, props: usize, count: u32, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let o = object::<ReaderObject>(reader)?;
            let mut r = Reader::new();
            apply(&mut r, &o.defaults);
            apply(&mut r, &settings(props, count)?);
            if let Some(e) = encoding(enc)? {
                match e {
                    Encoding::Text(c) => r.charset = c,
                    Encoding::Mtom => (r.mode, r.charset) = (Mode::Mtom, 0),
                    Encoding::Raw => r.mode = Mode::Raw,
                }
                if input == 0 {
                    return fault(E_INVALIDARG, "The input is NULL.");
                }
                let mut l = Look(input);
                match l.num::<u32>() {
                    1 => {
                        let p = l.ptr();
                        r.input = bytes_at(p, l.num::<u32>() as usize);
                        r.convert()?;
                    }
                    2 => r.source = Source::Stream(l.ptr(), l.ptr()),
                    _ => return fault(E_INVALIDARG, "Unknown input type."),
                }
            }
            o.reader = r;
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsSetInputToBuffer(reader: usize, buffer: usize, props: usize, count: u32, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let o = object::<ReaderObject>(reader)?;
            let mut r = Reader::from_buffer(&object::<XmlBuffer>(buffer)?.xml);
            apply(&mut r, &settings(props, count)?.into_iter().filter(|p| p.0 != 1).collect::<Vec<_>>());
            o.reader = r;
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsFillReader(reader: usize, min: u32, _context: usize, error: usize) -> i32 {
    // Mit WS_ASYNC_CONTEXT darf die Funktion trotzdem gleich fertig werden: Rückgabe ohne WS_S_ASYNC, der Rückruf entfällt
    answer(
        error,
        (|| {
            let r = of(reader)?;
            while r.data.len() - r.at + r.input.len() < min as usize && r.more()? {}
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsGetReaderProperty(reader: usize, id: u32, value: usize, size: u32, error: usize) -> i32 {
    answer(
        error,
        of(reader).and_then(|r| {
            let v: u32 = match id {
                0 => r.max_depth as u32,
                1 => r.fragment as u32,
                3 => 1,
                4 => r.charset,
                5 => 1 + r.data[..r.at].iter().filter(|c| **c == b'\n').count() as u32,
                6 => 1 + r.data[..r.at].iter().rev().take_while(|c| **c != b'\n').count() as u32,
                8 => r.chunk as u32,
                9 => r.attribute.is_some() as u32,
                _ => return fault(E_INVALIDARG, "Unknown reader property."),
            };
            give(&v.to_le_bytes(), value, size)
        }),
    )
}
unsafe extern "win64" fn WsGetReaderNode(reader: usize, node: *mut u8, error: usize) -> i32 {
    answer(error, of(reader).and_then(|r| r.give_node()).and_then(|p| give(&pointer_bytes(p), node as usize, ptr_size() as u32)))
}
unsafe extern "win64" fn WsReadNode(reader: usize, error: usize) -> i32 {
    answer(error, of(reader).and_then(|r| r.advance()).map(|_| 0))
}
unsafe extern "win64" fn WsSkipNode(reader: usize, error: usize) -> i32 {
    answer(error, of(reader).and_then(|r| r.skip()).map(|_| 0))
}
unsafe extern "win64" fn WsReadStartElement(reader: usize, error: usize) -> i32 {
    answer(error, of(reader).and_then(|r| r.start_element()).map(|_| 0))
}
unsafe extern "win64" fn WsReadEndElement(reader: usize, error: usize) -> i32 {
    answer(error, of(reader).and_then(|r| r.end_element()).map(|_| 0))
}
unsafe extern "win64" fn WsReadToStartElement(reader: usize, local: usize, ns: usize, found: *mut i32, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let (local, ns) = (xml_string(local), xml_string(ns));
            let ok = of(reader)?.to_element(local.as_deref(), ns.as_deref())?;
            if !found.is_null() {
                found.write_unaligned(ok as i32);
            } else if !ok {
                return bad(format!("The element '{}' was expected.", String::from_utf8_lossy(&local.unwrap_or_default())));
            }
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsFindAttribute(reader: usize, local: usize, ns: usize, required: i32, index: *mut u32, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let (Some(local), Some(ns)) = (xml_string(local), xml_string(ns)) else { return fault(E_INVALIDARG, "A name is NULL.") };
            let Ok(e) = of(reader)?.element() else { return fault(INVALID_OPERATION, "The reader is not on a start element.") };
            match e.attributes.iter().position(|a| !a.declares && *a.local == *local && *a.ns == *ns) {
                Some(i) => give(&(i as u32).to_le_bytes(), index as usize, 4),
                None if required != 0 => bad(format!("The attribute '{}' is missing.", String::from_utf8_lossy(&local))),
                None => Ok(S_FALSE),
            }
        })(),
    )
}
unsafe extern "win64" fn WsReadStartAttribute(reader: usize, index: u32, error: usize) -> i32 {
    answer(error, of(reader).and_then(|r| r.start_attribute(index as usize)).map(|_| 0))
}
unsafe extern "win64" fn WsReadEndAttribute(reader: usize, error: usize) -> i32 {
    answer(error, of(reader).and_then(|r| r.end_attribute()).map(|_| 0))
}
unsafe extern "win64" fn WsReadChars(reader: usize, chars: *mut u16, max: u32, actual: *mut u32, error: usize) -> i32 {
    answer(
        error,
        of(reader).and_then(|r| r.read_chars(if chars.is_null() { 0 } else { max as usize })).and_then(|v| {
            std::ptr::copy_nonoverlapping(v.as_ptr() as *const u8, chars as *mut u8, v.len() * 2);
            give(&(v.len() as u32).to_le_bytes(), actual as usize, 4)
        }),
    )
}
unsafe extern "win64" fn WsReadBytes(reader: usize, bytes: *mut u8, max: u32, actual: *mut u32, error: usize) -> i32 {
    answer(
        error,
        of(reader).and_then(|r| r.read_bytes(if bytes.is_null() { 0 } else { max as usize })).and_then(|v| {
            std::ptr::copy_nonoverlapping(v.as_ptr(), bytes, v.len());
            give(&(v.len() as u32).to_le_bytes(), actual as usize, 4)
        }),
    )
}
unsafe extern "win64" fn WsReadXmlBuffer(reader: usize, heap: usize, out: *mut u8, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let xml = of(reader)?.take_buffer()?;
            let p = object::<Heap>(heap)?.buffer(xml)?;
            give(&pointer_bytes(p), out as usize, ptr_size() as u32)
        })(),
    )
}

pub fn exports() -> super::super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WsCreateReader,
        WsFillReader,
        WsFindAttribute,
        WsFreeReader,
        WsGetReaderNode,
        WsGetReaderProperty,
        WsReadBytes,
        WsReadChars,
        WsReadEndAttribute,
        WsReadEndElement,
        WsReadNode,
        WsReadStartAttribute,
        WsReadStartElement,
        WsReadToStartElement,
        WsReadXmlBuffer,
        WsSetInput,
        WsSetInputToBuffer,
        WsSkipNode,
    ]
}
