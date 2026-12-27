#![allow(non_snake_case)]
//! xmllite.dll: XML lesen (IXmlReader), schreiben in [`writer`] (IXmlWriter).
//!
//! Quellen: Microsoft-Dokumentation zu XmlLite (IXmlReader, CreateXmlReader,
//! CreateXmlReaderInputWithEncodingName, XmlReaderProperty, Fehlercodes aus xmllite.h);
//! W3C „Extensible Markup Language (XML) 1.0“ und „Namespaces in XML 1.0“.
//!
//! Der Strom wird beim ersten Read ganz gelesen und zerlegt; ein Fehler mitten im Text kommt trotzdem
//! erst an seiner Stelle. Eigene Entitäten und Auflöser fehlen (KI-PE-076).

mod writer;

use crate::wow;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const fn hr(v: u32) -> i32 {
    v as i32
}
const E_NOTIMPL: i32 = hr(0x8000_4001);
const E_NOINTERFACE: i32 = hr(0x8000_4002);
const E_POINTER: i32 = hr(0x8000_4003);
const E_INVALIDARG: i32 = hr(0x8007_0057);
const E_UNEXPECTED: i32 = hr(0x8000_FFFF);
const MX_E_INPUTEND: i32 = hr(0xC00C_EE01);
const MX_E_ENCODING: i32 = hr(0xC00C_EE02);
const WC_E_WHITESPACE: i32 = hr(0xC00C_EE21);
const WC_E_SEMICOLON: i32 = hr(0xC00C_EE22);
const WC_E_GREATERTHAN: i32 = hr(0xC00C_EE23);
const WC_E_QUOTE: i32 = hr(0xC00C_EE24);
const WC_E_EQUAL: i32 = hr(0xC00C_EE25);
const WC_E_LESSTHAN: i32 = hr(0xC00C_EE26);
const WC_E_DIGIT: i32 = hr(0xC00C_EE28);
const WC_E_XMLCHARACTER: i32 = hr(0xC00C_EE2B);
const WC_E_NAMECHARACTER: i32 = hr(0xC00C_EE2C);
const WC_E_SYNTAX: i32 = hr(0xC00C_EE2D);
const WC_E_COMMENT: i32 = hr(0xC00C_EE2F);
const WC_E_ROOTELEMENT: i32 = hr(0xC00C_EE3A);
const WC_E_ELEMENTMATCH: i32 = hr(0xC00C_EE3B);
const WC_E_UNIQUEATTRIBUTE: i32 = hr(0xC00C_EE3C);
const WC_E_LEADINGXML: i32 = hr(0xC00C_EE3E);
const WC_E_XMLDECL: i32 = hr(0xC00C_EE40);
const WC_E_UNDECLAREDENTITY: i32 = hr(0xC00C_EE47);
const WC_E_CDSECTEND: i32 = hr(0xC00C_EE4D);
const WC_E_DTDPROHIBITED: i32 = hr(0xC00C_EE4F);
const NC_E_QNAMECOLON: i32 = hr(0xC00C_EE62);
const NC_E_UNDECLAREDPREFIX: i32 = hr(0xC00C_EE65);
const SC_E_MAXELEMENTDEPTH: i32 = hr(0xC00C_EE81);

pub(super) const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
pub(super) const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";

/// XmlNodeType
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u32)]
pub(super) enum Kind {
    None = 0,
    Element = 1,
    Attribute = 2,
    Text = 3,
    CData = 4,
    Instruction = 7,
    Comment = 8,
    DocumentType = 10,
    Whitespace = 13,
    EndElement = 15,
    Declaration = 17,
}

// ---- Zerlegen ------------------------------------------------------------------------------------

/// Text für das Programm: UTF-16 mit Nullzeichen
pub(super) type Wide = Box<[u16]>;
fn wide(s: &str) -> Wide {
    s.encode_utf16().chain([0]).collect()
}
pub(super) fn text(w: &Wide) -> String {
    String::from_utf16_lossy(&w[..w.len() - 1])
}
pub(super) struct Name {
    pub qualified: Wide,
    prefix: Wide,
    local: Wide,
    pub uri: Wide,
}
impl Name {
    fn new(qualified: &str, uri: &str) -> Name {
        let (prefix, local) = qualified.split_once(':').unwrap_or(("", qualified));
        Name { qualified: wide(qualified), prefix: wide(prefix), local: wide(local), uri: wide(uri) }
    }
}
pub(super) struct Attr {
    pub name: Name,
    pub value: Wide,
    at: (u32, u32),
}
pub(super) struct Node {
    pub kind: Kind,
    pub name: Name,
    pub value: Wide,
    pub attrs: Vec<Attr>,
    pub empty: bool,
    depth: u32,
    /// Zeile und Spalte, ab 1
    at: (u32, u32),
}

#[derive(Clone, Copy)]
pub(super) struct Options {
    /// Genau ein Wurzelelement, außen kein Text (XmlConformanceLevel_Document)
    pub document: bool,
    pub dtd: bool,
    pub max_depth: u32,
}

pub(super) struct Parser {
    text: Vec<char>,
    pos: usize,
    line: u32,
    column: u32,
    options: Options,
    /// Offene Elemente: Name, Namensraum, Zahl der Namensräume davor
    open: Vec<(String, String, usize)>,
    /// Gültige Namensräume: Präfix, Adresse
    spaces: Vec<(String, String)>,
    root_seen: bool,
}
pub(super) type Parsed<T> = Result<T, i32>;

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}
pub(super) fn is_name_start(c: char) -> bool {
    matches!(c, ':' | '_' | 'A'..='Z' | 'a'..='z' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}'
        | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}'
        | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
        | '\u{10000}'..='\u{EFFFF}')
}
pub(super) fn is_name(c: char) -> bool {
    is_name_start(c) || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}
fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

impl Parser {
    pub fn new(text: &str, options: Options) -> Parser {
        // Zeilenenden vereinheitlichen (XML 1.0, 2.11)
        let text = text.replace("\r\n", "\n").replace('\r', "\n").chars().collect();
        let spaces = vec![(String::new(), String::new()), ("xml".into(), XML_NS.into()), ("xmlns".into(), XMLNS_NS.into())];
        Parser { text, pos: 0, line: 1, column: 1, options, open: Vec::new(), spaces, root_seen: false }
    }
    /// Wo es gerade steht: Zeile, Spalte, Zahl der Zeichen davor und die ganze Zeile
    pub fn place(&self) -> (u32, u32, u32, String) {
        let start = self.text[..self.pos].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let line = self.text[start..].iter().take_while(|&&c| c != '\n').collect();
        (self.line, self.column, self.pos as u32, line)
    }
    fn peek(&self) -> Option<char> {
        self.text.get(self.pos).copied()
    }
    fn next(&mut self) -> Parsed<char> {
        let c = self.peek().ok_or(MX_E_INPUTEND)?;
        if !is_xml_char(c) {
            return Err(WC_E_XMLCHARACTER);
        }
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Ok(c)
    }
    fn starts(&self, s: &str) -> bool {
        s.chars().enumerate().all(|(i, c)| self.text.get(self.pos + i) == Some(&c))
    }
    fn take(&mut self, s: &str) -> bool {
        let hit = self.starts(s);
        if hit {
            for _ in s.chars() {
                self.pos += 1;
                self.column += 1; // die Marken enthalten keine Zeilenumbrüche
            }
        }
        hit
    }
    fn spaces(&mut self) -> Parsed<bool> {
        let start = self.pos;
        while self.peek().is_some_and(is_space) {
            self.next()?;
        }
        Ok(self.pos > start)
    }
    fn name(&mut self) -> Parsed<String> {
        match self.peek() {
            None => return Err(MX_E_INPUTEND),
            Some(c) if !is_name_start(c) => return Err(WC_E_NAMECHARACTER),
            _ => {}
        }
        let mut s = String::new();
        while self.peek().is_some_and(is_name) {
            s.push(self.next()?);
        }
        if s.starts_with(':') || s.ends_with(':') || s.matches(':').count() > 1 {
            return Err(NC_E_QNAMECOLON);
        }
        Ok(s)
    }
    /// Text bis zur Marke; sie wird mitgelesen
    fn until(&mut self, end: &str) -> Parsed<String> {
        let mut s = String::new();
        while !self.take(end) {
            s.push(self.next()?);
        }
        Ok(s)
    }
    /// Nach „&“
    fn reference(&mut self) -> Parsed<char> {
        let mut s = String::new();
        loop {
            match self.next()? {
                ';' => break,
                c if is_name(c) || c == '#' => s.push(c),
                _ => return Err(WC_E_SEMICOLON),
            }
        }
        if let Some(n) = s.strip_prefix('#') {
            let n = n.strip_prefix('x').map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok());
            let c = n.ok_or(WC_E_DIGIT)?;
            return char::from_u32(c).filter(|&c| is_xml_char(c)).ok_or(WC_E_XMLCHARACTER);
        }
        match s.as_str() {
            "amp" => Ok('&'),
            "lt" => Ok('<'),
            "gt" => Ok('>'),
            "quot" => Ok('"'),
            "apos" => Ok('\''),
            _ => Err(WC_E_UNDECLAREDENTITY),
        }
    }
    fn attributes(&mut self) -> Parsed<Vec<(String, String, (u32, u32))>> {
        let mut found: Vec<(String, String, (u32, u32))> = Vec::new();
        loop {
            let gap = self.spaces()?;
            if matches!(self.peek(), None | Some('>' | '/' | '?')) {
                return Ok(found);
            }
            if !gap {
                return Err(WC_E_WHITESPACE);
            }
            let at = (self.line, self.column);
            let name = self.name()?;
            self.spaces()?;
            if self.next()? != '=' {
                return Err(WC_E_EQUAL);
            }
            self.spaces()?;
            let quote = self.next()?;
            if !matches!(quote, '"' | '\'') {
                return Err(WC_E_QUOTE);
            }
            let mut value = String::new();
            loop {
                match self.next()? {
                    c if c == quote => break,
                    '<' => return Err(WC_E_LESSTHAN),
                    '&' => value.push(self.reference()?),
                    c if is_space(c) => value.push(' '),
                    c => value.push(c),
                }
            }
            if found.iter().any(|a| a.0 == name) {
                return Err(WC_E_UNIQUEATTRIBUTE);
            }
            found.push((name, value, at));
        }
    }
    fn uri(&self, name: &str) -> Parsed<String> {
        let prefix = name.split_once(':').map_or("", |(p, _)| p);
        self.spaces.iter().rev().find(|s| s.0 == prefix).map(|s| s.1.clone()).ok_or(NC_E_UNDECLAREDPREFIX)
    }
    fn node(&self, kind: Kind, name: Name, value: &str, at: (u32, u32)) -> Node {
        Node { kind, name, value: wide(value), attrs: Vec::new(), empty: false, depth: self.open.len() as u32, at }
    }
    fn element(&mut self, at: (u32, u32)) -> Parsed<Node> {
        if self.open.is_empty() {
            if self.root_seen && self.options.document {
                return Err(WC_E_ROOTELEMENT);
            }
            self.root_seen = true;
        }
        if self.options.max_depth != 0 && self.open.len() as u32 >= self.options.max_depth {
            return Err(SC_E_MAXELEMENTDEPTH);
        }
        let name = self.name()?;
        let raw = self.attributes()?;
        let empty = self.take("/");
        if self.next()? != '>' {
            return Err(WC_E_GREATERTHAN);
        }
        let before = self.spaces.len();
        for (n, v, _) in &raw {
            if n == "xmlns" {
                self.spaces.push((String::new(), v.clone()));
            } else if let Some(p) = n.strip_prefix("xmlns:") {
                self.spaces.push((p.to_string(), v.clone()));
            }
        }
        let uri = self.uri(&name)?;
        let mut attrs: Vec<Attr> = Vec::new();
        for (n, v, at) in &raw {
            // Ohne Präfix gehört ein Attribut zu keinem Namensraum, außer es erklärt selbst einen
            let space = match n.as_str() {
                "xmlns" => XMLNS_NS.to_string(),
                n if n.contains(':') => self.uri(n)?,
                _ => String::new(),
            };
            let name = Name::new(n, &space);
            if attrs.iter().any(|a| a.name.local == name.local && a.name.uri == name.uri) {
                return Err(WC_E_UNIQUEATTRIBUTE);
            }
            attrs.push(Attr { name, value: wide(v), at: *at });
        }
        let mut node = self.node(Kind::Element, Name::new(&name, &uri), "", at);
        node.attrs = attrs;
        node.empty = empty;
        if empty {
            self.spaces.truncate(before);
        } else {
            self.open.push((name, uri, before));
        }
        Ok(node)
    }
    /// Nächster Knoten; `None` am Ende
    pub fn read(&mut self) -> Parsed<Option<Node>> {
        let at = (self.line, self.column);
        let none = || Name::new("", "");
        if self.peek().is_none() {
            return match (self.open.is_empty(), self.root_seen || !self.options.document) {
                (true, true) => Ok(None),
                (true, false) => Err(WC_E_ROOTELEMENT),
                _ => Err(MX_E_INPUTEND),
            };
        }
        if !self.starts("<") {
            return self.text_node(at).map(Some);
        }
        if self.take("<!--") {
            let s = self.until("--")?;
            if self.next()? != '>' {
                return Err(WC_E_COMMENT);
            }
            return Ok(Some(self.node(Kind::Comment, none(), &s, at)));
        }
        if self.starts("<![CDATA[") {
            if self.open.is_empty() && self.options.document {
                return Err(WC_E_SYNTAX);
            }
            self.take("<![CDATA[");
            let s = self.until("]]>")?;
            return Ok(Some(self.node(Kind::CData, none(), &s, at)));
        }
        if self.take("<!DOCTYPE") {
            return self.doctype(at).map(Some);
        }
        if self.take("<?") {
            return self.instruction(at).map(Some);
        }
        if self.take("</") {
            let name = self.name()?;
            self.spaces()?;
            if self.next()? != '>' {
                return Err(WC_E_GREATERTHAN);
            }
            let Some((_, uri, before)) = self.open.pop_if(|o| o.0 == name) else { return Err(WC_E_ELEMENTMATCH) };
            self.spaces.truncate(before);
            return Ok(Some(self.node(Kind::EndElement, Name::new(&name, &uri), "", at)));
        }
        self.take("<");
        self.element(at).map(Some)
    }
    fn text_node(&mut self, at: (u32, u32)) -> Parsed<Node> {
        let (mut s, mut blank) = (String::new(), true);
        while let Some(c) = self.peek().filter(|&c| c != '<') {
            if self.starts("]]>") {
                return Err(WC_E_CDSECTEND);
            }
            self.next()?;
            if c == '&' {
                blank = false;
                s.push(self.reference()?);
            } else {
                blank &= is_space(c);
                s.push(c);
            }
        }
        if !blank && self.open.is_empty() && self.options.document {
            return Err(WC_E_SYNTAX);
        }
        Ok(self.node(if blank { Kind::Whitespace } else { Kind::Text }, Name::new("", ""), &s, at))
    }
    fn instruction(&mut self, at: (u32, u32)) -> Parsed<Node> {
        let first = self.pos == 2;
        let target = self.name()?;
        if target != "xml" {
            if target.eq_ignore_ascii_case("xml") {
                return Err(WC_E_LEADINGXML);
            }
            let gap = self.spaces()?;
            let s = self.until("?>")?;
            if !gap && !s.is_empty() {
                return Err(WC_E_WHITESPACE);
            }
            return Ok(self.node(Kind::Instruction, Name::new(&target, ""), &s, at));
        }
        if !first {
            return Err(WC_E_LEADINGXML);
        }
        let raw = self.attributes()?;
        let known = raw.iter().all(|a| matches!(a.0.as_str(), "version" | "encoding" | "standalone"));
        if !known || raw.first().is_none_or(|a| a.0 != "version") || !self.take("?>") {
            return Err(WC_E_XMLDECL);
        }
        let mut node = self.node(Kind::Declaration, Name::new("xml", ""), "", at);
        node.attrs = raw.iter().map(|(n, v, at)| Attr { name: Name::new(n, ""), value: wide(v), at: *at }).collect();
        Ok(node)
    }
    /// Dokumenttyp überlesen; Entitäten daraus gelten nicht (KI-PE-076)
    fn doctype(&mut self, at: (u32, u32)) -> Parsed<Node> {
        if !self.options.dtd {
            return Err(WC_E_DTDPROHIBITED);
        }
        if self.root_seen {
            return Err(WC_E_SYNTAX);
        }
        if !self.spaces()? {
            return Err(WC_E_WHITESPACE);
        }
        let name = self.name()?;
        let (mut inner, mut quote) = (false, None);
        loop {
            match (self.next()?, quote) {
                (c, Some(q)) if c == q => quote = None,
                (_, Some(_)) => {}
                (c @ ('"' | '\''), None) => quote = Some(c),
                ('[', None) => inner = true,
                (']', None) => inner = false,
                ('<', None) if self.take("!--") => {
                    self.until("-->")?;
                }
                ('>', None) if !inner => break,
                _ => {}
            }
        }
        Ok(self.node(Kind::DocumentType, Name::new(&name, ""), "", at))
    }
}

/// Bytes nach BOM, Angabe des Programms oder XML-Deklaration in Text umwandeln
pub(super) fn decode(data: &[u8], given: Option<&str>) -> Parsed<String> {
    let utf16 = |d: &[u8], big: bool| {
        let unit = |c: &[u8]| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) };
        String::from_utf16(&d.chunks_exact(2).map(unit).collect::<Vec<_>>()).map_err(|_| WC_E_XMLCHARACTER)
    };
    match data {
        [0xEF, 0xBB, 0xBF, rest @ ..] => return String::from_utf8(rest.to_vec()).map_err(|_| WC_E_XMLCHARACTER),
        [0xFF, 0xFE, rest @ ..] => return utf16(rest, false),
        [0xFE, 0xFF, rest @ ..] => return utf16(rest, true),
        [b'<', 0, ..] => return utf16(data, false),
        [0, b'<', ..] => return utf16(data, true),
        _ => {}
    }
    let declared = || {
        let head = String::from_utf8_lossy(&data[..data.len().min(256)]).into_owned();
        let decl = head.strip_prefix("<?xml")?.split_once("?>")?.0.to_string();
        let value = decl.split_once("encoding")?.1.trim_start().strip_prefix('=')?.trim_start().to_string();
        let quote = value.chars().next()?;
        value[1..].split_once(quote).map(|(v, _)| v.to_string())
    };
    let name = given.map(String::from).or_else(declared).unwrap_or_else(|| "utf-8".into()).to_lowercase();
    match name.as_str() {
        "utf-8" | "us-ascii" => String::from_utf8(data.to_vec()).map_err(|_| WC_E_XMLCHARACTER),
        "utf-16" | "utf-16le" => utf16(data, false),
        "utf-16be" => utf16(data, true),
        "iso-8859-1" => Ok(data.iter().map(|&b| b as char).collect()),
        "windows-1252" => {
            const HIGH: [u16; 32] = [
                0x20AC, 0x81, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039, 0x152, 0x8D, 0x17D, 0x8F, 0x90,
                0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0x9D, 0x17E, 0x178,
            ];
            let char_of = |&b: &u8| if (0x80..0xA0).contains(&b) { HIGH[b as usize - 0x80] as u32 } else { b as u32 };
            Ok(data.iter().map(|b| char::from_u32(char_of(b)).unwrap_or('\u{FFFD}')).collect())
        }
        _ => Err(MX_E_ENCODING),
    }
}

// ---- COM: gemeinsamer Kopf ------------------------------------------------------------------------

struct Vtbl<const N: usize>([*const (); N]);
// SAFETY: unveränderliche Tabellen von Funktionsadressen
unsafe impl<const N: usize> Sync for Vtbl<N> {}

fn table<const N: usize>(t: &'static Vtbl<N>, argc: &'static [u8]) -> *const usize {
    if wow::active() {
        wow::com_vtable(&t.0, argc) as *const usize
    } else {
        t.0.as_ptr() as *const usize
    }
}
const IID_IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
/// {0C733A30-2A1C-11CE-ADE5-00AA0044773D}
static IID_ISEQUENTIALSTREAM: [u8; 16] = [0x30, 0x3A, 0x73, 0x0C, 0x1C, 0x2A, 0xCE, 0x11, 0xAD, 0xE5, 0x00, 0xAA, 0x00, 0x44, 0x77, 0x3D];
/// {0000000C-0000-0000-C000-000000000046}
static IID_ISTREAM: [u8; 16] = [0x0C, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
/// {7279FC81-709D-4095-B63D-69FE4B0D9030}
const IID_IXMLREADER: [u8; 16] = [0x81, 0xFC, 0x79, 0x72, 0x9D, 0x70, 0x95, 0x40, 0xB6, 0x3D, 0x69, 0xFE, 0x4B, 0x0D, 0x90, 0x30];

unsafe fn add_ref(obj: usize) {
    super::comrest::method(obj, 1, &[]);
}
unsafe fn release(obj: usize) {
    if obj != 0 {
        super::comrest::method(obj, 2, &[]);
    }
}
/// Datenstrom eines Programmobjekts nach `out` (im Heap); der Verweis gehört uns. Manche Ströme (Office) nennen auf Nachfrage
/// nur IStream, nicht dessen Grundlage ISequentialStream.
unsafe fn stream_of(obj: usize, out: *mut u8) -> Parsed<usize> {
    let mut r = E_NOINTERFACE;
    for iid in [&IID_ISEQUENTIALSTREAM, &IID_ISTREAM] {
        wow::put_ptr(out, 0);
        r = super::comrest::method(obj, 0, &[wow::low_static(iid) as usize, out as usize]) as i32;
        let stream = wow::get_ptr(out);
        if r >= 0 && stream != 0 {
            return Ok(stream);
        }
    }
    Err(if r < 0 { r } else { E_NOINTERFACE })
}
/// Den ganzen Datenstrom des Programms lesen
pub(super) unsafe fn drain(source: usize) -> Parsed<Vec<u8>> {
    // Austauschpuffer im Heap, den auch 32-Bit-Programme erreichen: Zeiger, Länge, Daten
    const CHUNK: usize = 0x4000;
    let p = super::heap::calloc(1, 16 + CHUNK) as *mut u8;
    if p.is_null() {
        return Err(hr(0x8007_000E)); // E_OUTOFMEMORY
    }
    let found = stream_of(source, p);
    let stream = *found.as_ref().unwrap_or(&0);
    let mut all = found.map(|_| Vec::new());
    while let Ok(data) = &mut all {
        let count = p.add(8) as *mut u32;
        count.write(0);
        let r = super::comrest::method(stream, 3, &[p as usize + 16, CHUNK, count as usize]) as i32;
        let n = (count.read() as usize).min(CHUNK);
        data.extend_from_slice(std::slice::from_raw_parts(p.add(16), n));
        if r < 0 {
            all = Err(r);
        } else if n == 0 {
            break;
        }
    }
    release(stream);
    super::heap::free(p);
    all
}

// ---- IXmlReaderInput --------------------------------------------------------------------------------

/// Eingabe mit Angabe der Zeichenkodierung; nach außen nur IUnknown
#[repr(C)]
struct Input {
    vtbl: *const usize,
    refs: AtomicU32,
    source: usize,
    encoding: Option<String>,
    /// Die Kodierung ist nur ein Hinweis: BOM und Deklaration gehen vor
    hint: bool,
    base: Option<String>,
}
static INPUT: Vtbl<3> = Vtbl([input_qi as *const (), input_add as *const (), input_release as *const ()]);
fn input_vtbl() -> *const usize {
    table(&INPUT, &[3, 1, 1])
}
unsafe extern "win64" fn input_qi(this: usize, iid: *const [u8; 16], out: *mut u8) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    if iid.read_unaligned() != IID_IUNKNOWN {
        wow::put_ptr(out, 0);
        return E_NOINTERFACE;
    }
    input_add(this);
    wow::put_ptr(out, this);
    S_OK
}
unsafe extern "win64" fn input_add(this: usize) -> u32 {
    (*(this as *const Input)).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn input_release(this: usize) -> u32 {
    let n = (*(this as *const Input)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        release(Box::from_raw(this as *mut Input).source);
    }
    n
}
unsafe fn new_input(source: usize, encoding: Option<String>, hint: i32, base: *const u16, out: *mut u8) -> i32 {
    if source == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    add_ref(source);
    let base = super::fs::str_w(base);
    let refs = AtomicU32::new(1);
    let o = Box::new(Input { vtbl: input_vtbl(), refs, source, encoding, hint: hint != 0, base });
    wow::put_ptr(out, Box::into_raw(o) as usize);
    S_OK
}
unsafe extern "win64" fn CreateXmlReaderInputWithEncodingName(
    source: usize,
    _malloc: usize,
    encoding: *const u16,
    hint: i32,
    base: *const u16,
    out: *mut u8,
) -> i32 {
    new_input(source, super::fs::str_w(encoding), hint, base, out)
}
unsafe extern "win64" fn CreateXmlReaderInputWithEncodingCodePage(
    source: usize,
    _malloc: usize,
    page: u32,
    hint: i32,
    base: *const u16,
    out: *mut u8,
) -> i32 {
    let name = match page {
        65001 => "utf-8",
        20127 => "us-ascii",
        1200 => "utf-16",
        1201 => "utf-16be",
        28591 => "iso-8859-1",
        1252 => "windows-1252",
        _ => return MX_E_ENCODING,
    };
    new_input(source, Some(name.into()), hint, base, out)
}

// ---- IXmlReader ---------------------------------------------------------------------------------------

/// XmlReadState
#[derive(Clone, Copy, PartialEq)]
enum State {
    Initial = 0,
    Interactive = 1,
    Error = 2,
    EndOfFile = 3,
    Closed = 4,
}
struct Inner {
    source: usize,
    base: Wide,
    state: State,
    parser: Option<Parser>,
    failed: i32,
    node: Node,
    attr: Option<usize>,
    /// So viel hat ReadValueChunk vom Wert schon geliefert
    chunk: usize,
    /// XmlReaderProperty 0 bis 7
    props: [isize; 8],
}
#[repr(C)]
struct Reader {
    vtbl: *const usize,
    refs: AtomicU32,
    inner: Mutex<Inner>,
}
fn no_node() -> Node {
    let at = (0, 0);
    Node { kind: Kind::None, name: Name::new("", ""), value: wide(""), attrs: Vec::new(), empty: false, depth: 0, at }
}
impl Inner {
    fn name(&self) -> &Name {
        self.attr.map_or(&self.node.name, |i| &self.node.attrs[i].name)
    }
    fn value(&self) -> &Wide {
        self.attr.map_or(&self.node.value, |i| &self.node.attrs[i].value)
    }
    fn kind(&self) -> Kind {
        if self.attr.is_some() {
            Kind::Attribute
        } else {
            self.node.kind
        }
    }
    fn at(&self) -> (u32, u32) {
        self.attr.map_or(self.node.at, |i| self.node.attrs[i].at)
    }
    fn go_to(&mut self, attr: Option<usize>) -> i32 {
        self.attr = attr;
        self.chunk = 0;
        S_OK
    }
}

static READER: Vtbl<26> = Vtbl([
    reader_qi as *const (),
    reader_add as *const (),
    reader_release as *const (),
    set_input as *const (),
    get_property as *const (),
    set_property as *const (),
    read as *const (),
    get_node_type as *const (),
    first_attribute as *const (),
    next_attribute as *const (),
    attribute_by_name as *const (),
    to_element as *const (),
    qualified_name as *const (),
    namespace_uri as *const (),
    local_name as *const (),
    prefix as *const (),
    value as *const (),
    value_chunk as *const (),
    base_uri as *const (),
    is_default as *const (),
    is_empty as *const (),
    line_number as *const (),
    line_position as *const (),
    attribute_count as *const (),
    depth as *const (),
    is_eof as *const (),
]);
const READER_ARGC: [u8; 26] = [3, 1, 1, 2, 3, 3, 2, 2, 1, 1, 3, 1, 3, 3, 3, 3, 3, 4, 3, 1, 1, 2, 2, 2, 2, 1];

unsafe fn with<R>(this: usize, f: impl FnOnce(&mut Inner) -> R) -> R {
    f(&mut (*(this as *const Reader)).inner.lock().unwrap_or_else(|e| e.into_inner()))
}
unsafe extern "win64" fn reader_qi(this: usize, iid: *const [u8; 16], out: *mut u8) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    if ![IID_IUNKNOWN, IID_IXMLREADER].contains(&iid.read_unaligned()) {
        wow::put_ptr(out, 0);
        return E_NOINTERFACE;
    }
    reader_add(this);
    wow::put_ptr(out, this);
    S_OK
}
unsafe extern "win64" fn reader_add(this: usize) -> u32 {
    (*(this as *const Reader)).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn reader_release(this: usize) -> u32 {
    let n = (*(this as *const Reader)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        let source = with(this, |r| r.source);
        drop(Box::from_raw(this as *mut Reader));
        release(source);
    }
    n
}
unsafe extern "win64" fn CreateXmlReader(iid: *const [u8; 16], out: *mut u8, _malloc: usize) -> i32 {
    let inner = Inner {
        source: 0,
        base: wide(""),
        state: State::Closed,
        parser: None,
        failed: 0,
        node: no_node(),
        attr: None,
        chunk: 0,
        // Vorgaben laut Dokumentation: Dokument, kein DTD, Tiefe 256, 100000 Ersetzungen
        props: [0, 2, 0, 0, 0, 0, 256, 100_000],
    };
    let o = Box::new(Reader { vtbl: table(&READER, &READER_ARGC), refs: AtomicU32::new(1), inner: Mutex::new(inner) });
    let this = Box::into_raw(o) as usize;
    let r = reader_qi(this, iid, out);
    reader_release(this);
    r
}

unsafe extern "win64" fn set_input(this: usize, input: usize) -> i32 {
    if input != 0 {
        add_ref(input);
    }
    let old = with(this, |r| {
        r.state = if input == 0 { State::Closed } else { State::Initial };
        r.parser = None;
        r.failed = 0;
        r.node = no_node();
        r.go_to(None);
        std::mem::replace(&mut r.source, input)
    });
    release(old);
    S_OK
}
unsafe extern "win64" fn get_property(this: usize, id: u32, out: *mut u8) -> i32 {
    if out.is_null() || id > 7 {
        return E_INVALIDARG;
    }
    let v = with(this, |r| if id == 5 { r.state as isize } else { r.props[id as usize] });
    wow::put_ptr(out, v as usize);
    S_OK
}
unsafe extern "win64" fn set_property(this: usize, id: u32, v: isize) -> i32 {
    match id {
        3 if v != 0 => return E_NOTIMPL, // eigener Auflöser für äußere Entitäten
        5 | 8.. => return E_INVALIDARG,
        1 if !(0..=2).contains(&v) => return E_INVALIDARG,
        _ => {}
    }
    with(this, |r| r.props[id as usize] = v);
    S_OK
}
/// Eingabe öffnen: eigener IXmlReaderInput oder unmittelbar ein Datenstrom
unsafe fn open(source: usize, options: Options) -> Parsed<(Parser, Wide)> {
    if wow::get_ptr(source as *const u8) != input_vtbl() as usize {
        return Ok((Parser::new(&decode(&drain(source)?, None)?, options), wide("")));
    }
    let i = &*(source as *const Input);
    let data = drain(i.source)?;
    let text = match (&i.encoding, i.hint) {
        (Some(e), false) => decode(&data, Some(e))?,
        (Some(e), true) => decode(&data, None).or_else(|_| decode(&data, Some(e)))?,
        (None, _) => decode(&data, None)?,
    };
    Ok((Parser::new(&text, options), wide(i.base.as_deref().unwrap_or(""))))
}
unsafe extern "win64" fn read(this: usize, kind: *mut u32) -> i32 {
    // Der Strom gehört dem Programm: beim Lesen die Sperre nicht halten
    let (state, source, options) = with(this, |r| {
        let options = Options { document: r.props[1] == 2, dtd: r.props[4] == 1, max_depth: r.props[6] as u32 };
        (r.state, r.source, options)
    });
    let opened = (state == State::Initial).then(|| open(source, options));
    let result = with(this, |r| {
        r.go_to(None);
        match opened {
            Some(Ok((p, base))) => {
                r.parser = Some(p);
                r.base = base;
                r.state = State::Interactive;
            }
            Some(Err(e)) => {
                r.failed = e;
                r.state = State::Error;
            }
            None => {}
        }
        match r.state {
            State::Error => return r.failed,
            State::Interactive => {}
            State::EndOfFile => return S_FALSE,
            _ => return E_UNEXPECTED, // ohne Eingabe
        }
        let Some(p) = &mut r.parser else { return E_UNEXPECTED };
        match p.read() {
            Ok(Some(n)) => {
                r.node = n;
                S_OK
            }
            Ok(None) => {
                r.node = no_node();
                r.state = State::EndOfFile;
                S_FALSE
            }
            Err(e) => {
                r.node = no_node();
                r.node.at = (p.line, p.column);
                r.failed = e;
                r.state = State::Error;
                e
            }
        }
    });
    if !kind.is_null() {
        kind.write_unaligned(with(this, |r| r.kind()) as u32);
    }
    result
}
unsafe extern "win64" fn get_node_type(this: usize, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (kind, state) = with(this, |r| (r.kind(), r.state));
    out.write_unaligned(kind as u32);
    if matches!(state, State::Closed | State::EndOfFile) {
        S_FALSE
    } else {
        S_OK
    }
}
unsafe extern "win64" fn first_attribute(this: usize) -> i32 {
    with(this, |r| if r.node.attrs.is_empty() { S_FALSE } else { r.go_to(Some(0)) })
}
unsafe extern "win64" fn next_attribute(this: usize) -> i32 {
    with(this, |r| {
        let i = r.attr.map_or(0, |i| i + 1);
        if i < r.node.attrs.len() {
            r.go_to(Some(i))
        } else {
            S_FALSE
        }
    })
}
unsafe extern "win64" fn attribute_by_name(this: usize, local: *const u16, uri: *const u16) -> i32 {
    let Some(local) = super::fs::str_w(local) else { return E_INVALIDARG };
    let (local, uri) = (wide(&local), wide(&super::fs::str_w(uri).unwrap_or_default()));
    with(this, |r| match r.node.attrs.iter().position(|a| a.name.local == local && a.name.uri == uri) {
        Some(i) => r.go_to(Some(i)),
        None => S_FALSE,
    })
}
unsafe extern "win64" fn to_element(this: usize) -> i32 {
    with(this, |r| if r.attr.is_some() { r.go_to(None) } else { S_FALSE })
}
/// Text hinausgeben: Er bleibt gültig, bis der Leser weitergeht
unsafe fn give(this: usize, pick: impl FnOnce(&Inner) -> &Wide, out: *mut u8, len: *mut u32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let (p, n) = with(this, |r| {
        let s = pick(r);
        (s.as_ptr() as usize, s.len() as u32 - 1)
    });
    wow::put_ptr(out, p);
    if !len.is_null() {
        len.write_unaligned(n);
    }
    S_OK
}
unsafe extern "win64" fn qualified_name(this: usize, out: *mut u8, len: *mut u32) -> i32 {
    give(this, |r| &r.name().qualified, out, len)
}
unsafe extern "win64" fn namespace_uri(this: usize, out: *mut u8, len: *mut u32) -> i32 {
    give(this, |r| &r.name().uri, out, len)
}
unsafe extern "win64" fn local_name(this: usize, out: *mut u8, len: *mut u32) -> i32 {
    give(this, |r| &r.name().local, out, len)
}
unsafe extern "win64" fn prefix(this: usize, out: *mut u8, len: *mut u32) -> i32 {
    give(this, |r| &r.name().prefix, out, len)
}
unsafe extern "win64" fn value(this: usize, out: *mut u8, len: *mut u32) -> i32 {
    give(this, |r| r.value(), out, len)
}
unsafe extern "win64" fn value_chunk(this: usize, buf: *mut u16, size: u32, done: *mut u32) -> i32 {
    if buf.is_null() && size > 0 {
        return E_INVALIDARG;
    }
    let n = with(this, |r| {
        let v = r.value();
        let rest = &v[r.chunk..v.len() - 1];
        let n = rest.len().min(size as usize);
        std::ptr::copy_nonoverlapping(rest.as_ptr(), buf, n);
        r.chunk += n;
        n as u32
    });
    if !done.is_null() {
        done.write_unaligned(n);
    }
    if n == 0 && size > 0 {
        S_FALSE
    } else {
        S_OK
    }
}
unsafe extern "win64" fn base_uri(this: usize, out: *mut u8, len: *mut u32) -> i32 {
    give(this, |r| &r.base, out, len)
}
/// Vorgabewerte aus einem Dokumenttyp gibt es nicht
extern "win64" fn is_default(_this: usize) -> i32 {
    0
}
unsafe extern "win64" fn is_empty(this: usize) -> i32 {
    with(this, |r| (r.attr.is_none() && r.node.empty) as i32)
}
unsafe fn number(this: usize, out: *mut u32, pick: impl FnOnce(&Inner) -> u32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    out.write_unaligned(with(this, |r| pick(r)));
    S_OK
}
unsafe extern "win64" fn line_number(this: usize, out: *mut u32) -> i32 {
    number(this, out, |r| r.at().0)
}
unsafe extern "win64" fn line_position(this: usize, out: *mut u32) -> i32 {
    number(this, out, |r| r.at().1)
}
unsafe extern "win64" fn attribute_count(this: usize, out: *mut u32) -> i32 {
    number(this, out, |r| r.node.attrs.len() as u32)
}
unsafe extern "win64" fn depth(this: usize, out: *mut u32) -> i32 {
    number(this, out, |r| r.node.depth + r.attr.is_some() as u32)
}
unsafe extern "win64" fn is_eof(this: usize) -> i32 {
    with(this, |r| (r.state == State::EndOfFile) as i32)
}

pub fn exports() -> super::ExportTable {
    use writer::{CreateXmlWriter, CreateXmlWriterOutputWithEncodingCodePage, CreateXmlWriterOutputWithEncodingName};
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CreateXmlReader,
        CreateXmlReaderInputWithEncodingName,
        CreateXmlReaderInputWithEncodingCodePage,
        CreateXmlWriter,
        CreateXmlWriterOutputWithEncodingCodePage,
        CreateXmlWriterOutputWithEncodingName,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: Options = Options { document: true, dtd: false, max_depth: 256 };
    fn all(text: &str) -> (Vec<Node>, i32) {
        let mut p = Parser::new(text, DOCUMENT);
        let mut nodes = Vec::new();
        loop {
            match p.read() {
                Ok(Some(n)) => nodes.push(n),
                Ok(None) => return (nodes, 0),
                Err(e) => return (nodes, e),
            }
        }
    }
    fn text(w: &Wide) -> String {
        String::from_utf16_lossy(&w[..w.len() - 1])
    }

    #[test]
    fn knoten_und_namensraeume() {
        let (n, e) = all("<?xml version=\"1.0\"?>\r\n<a xmlns='u' xmlns:p='v' p:x='1&amp;2'><p:b/>t&#65;<![CDATA[<]]></a>");
        assert_eq!(e, 0);
        let kinds: Vec<Kind> = n.iter().map(|n| n.kind).collect();
        use Kind::*;
        assert_eq!(kinds, [Declaration, Whitespace, Element, Element, Text, CData, EndElement]);
        assert_eq!((text(&n[2].name.uri), n[2].at), ("u".into(), (2, 1)));
        let x = &n[2].attrs[2];
        assert_eq!((text(&x.name.local), text(&x.name.uri), text(&x.value)), ("x".into(), "v".into(), "1&2".into()));
        assert_eq!((text(&n[3].name.prefix), text(&n[3].name.uri), n[3].empty, n[3].depth), ("p".into(), "v".into(), true, 1));
        assert_eq!((text(&n[4].value), text(&n[5].value)), ("tA".into(), "<".into()));
    }

    #[test]
    fn fehler_an_ihrer_stelle() {
        let cases = [
            ("<a><b></a>", 2, WC_E_ELEMENTMATCH),
            ("<a>", 1, MX_E_INPUTEND),
            ("<a x='1' x='2'/>", 0, WC_E_UNIQUEATTRIBUTE),
            ("<a>&nix;</a>", 1, WC_E_UNDECLAREDENTITY),
            ("<p:a/>", 0, NC_E_UNDECLAREDPREFIX),
            ("<!DOCTYPE a><a/>", 0, WC_E_DTDPROHIBITED),
            ("<a/><b/>", 1, WC_E_ROOTELEMENT),
            (" <?xml version='1.0'?><a/>", 1, WC_E_LEADINGXML),
            ("<a x=1/>", 0, WC_E_QUOTE),
        ];
        for (xml, count, error) in cases {
            let (n, e) = all(xml);
            assert_eq!((n.len(), e), (count, error), "{xml}");
        }
    }

    #[test]
    fn kodierungen() {
        assert_eq!(decode(b"\xEF\xBB\xBF<a/>", None).unwrap(), "<a/>");
        assert_eq!(decode(b"\xFF\xFE<\0a\0", None).unwrap(), "<a");
        assert_eq!(decode(b"<?xml version='1.0' encoding=\"iso-8859-1\"?>\xFC", None).unwrap().chars().last(), Some('ü'));
        assert_eq!(decode(b"\x80", Some("Windows-1252")).unwrap(), "€");
        assert_eq!(decode(b"x", Some("klingonisch")), Err(MX_E_ENCODING));
    }
}
