#![allow(non_snake_case)]
//! WS_XML_WRITER: schreibt XML vorwärts, als Text (UTF-8, UTF-16), MTOM oder rohe Bytes, in einen Puffer oder an einen Rückruf.

use super::reader::{encoding, Encoding, Name, XML_NS};
use super::*;
use crate::wow;

struct Pending {
    prefix: Name,
    local: Name,
    /// Präfix und Namensraum, die dieses Element selbst angibt
    declares: Vec<(Name, Name)>,
    attributes: Vec<(Name, Name, Vec<u8>, bool)>,
}
struct OpenAttribute {
    prefix: Name,
    local: Name,
    value: Vec<u8>,
    single: bool,
}
pub struct Writer {
    out: Vec<u8>,
    /// Start-Tag, dem noch Attribute folgen können
    pending: Option<Pending>,
    attribute: Option<OpenAttribute>,
    open: Vec<(Name, Name, usize)>,
    scope: Vec<(Name, Name)>,
    /// Bytes, die noch keine volle Base64-Gruppe ergeben
    carry: Vec<u8>,
    ready: bool,
    raw: bool,
    mtom: Option<String>,
    /// Art des SOAP-Umschlags innerhalb von MTOM
    pub media: &'static str,
    charset: u32,
    declaration: bool,
    fragment: bool,
    seen_root: bool,
    /// WS_WRITE_CALLBACK und sein Zustand
    stream: Option<(usize, usize)>,
    /// umgewandelte Ausgabe für das Programm, mit der Beschreibung davor
    encoded: Vec<u8>,
    given: Vec<u8>,
    closed: bool,
}

fn escape(b: &[u8], quote: Option<u8>, out: &mut Vec<u8>) {
    for c in b {
        match c {
            b'&' => out.extend(b"&amp;"),
            b'<' => out.extend(b"&lt;"),
            b'>' => out.extend(b"&gt;"),
            b'\r' => out.extend(b"&#xD;"),
            b'\t' if quote.is_some() => out.extend(b"&#x9;"),
            b'\n' if quote.is_some() => out.extend(b"&#xA;"),
            b'"' if quote == Some(b'"') => out.extend(b"&quot;"),
            b'\'' if quote == Some(b'\'') => out.extend(b"&apos;"),
            _ => out.push(*c),
        }
    }
}

impl Writer {
    pub fn new() -> Writer {
        Writer {
            out: Vec::new(),
            pending: None,
            attribute: None,
            open: Vec::new(),
            scope: vec![(b"xml"[..].into(), XML_NS.into()), (b""[..].into(), b""[..].into())],
            carry: Vec::new(),
            ready: false,
            raw: false,
            mtom: None,
            media: "text/xml",
            charset: 1,
            declaration: false,
            fragment: false,
            seen_root: false,
            stream: None,
            encoded: Vec::new(),
            given: Vec::new(),
            closed: false,
        }
    }
    /// Schreiber für ein Stück XML im Speicher
    pub fn to_memory() -> Writer {
        Writer { ready: true, fragment: true, ..Writer::new() }
    }
    pub fn encoded_as(e: Encoding) -> Writer {
        let mut w = Writer { ready: true, ..Writer::new() };
        w.set_encoding(e);
        w
    }
    fn set_encoding(&mut self, e: Encoding) {
        match e {
            Encoding::Text(c) => self.charset = c.max(1),
            Encoding::Mtom => self.mtom = Some(format!("uuid:{}+id=1", values::new_guid_text())),
            Encoding::Raw => self.raw = true,
        }
    }
    /// Trennzeile für den Kopf Content-Type, nur bei MTOM
    pub fn boundary(&self) -> Option<&str> {
        self.mtom.as_deref()
    }
    /// Das fertige XML (UTF-8); es darf kein Element mehr offen sein
    pub fn finish(mut self) -> Res<Vec<u8>> {
        self.content()?;
        if !self.open.is_empty() {
            return fault(INVALID_OPERATION, "There are open elements.");
        }
        Ok(self.out)
    }
    /// Das fertige Dokument, wie es verschickt wird
    pub fn document(&mut self) -> Res<Vec<u8>> {
        self.encode()?;
        Ok(self.encoded.clone())
    }

    fn check(&self) -> Res<()> {
        match () {
            _ if !self.ready => fault(INVALID_OPERATION, "The writer has no output."),
            _ if self.closed => fault(INVALID_OPERATION, "The document is already finished."),
            _ => Ok(()),
        }
    }
    fn prefix_of(&self, ns: &[u8], attribute: bool) -> Option<Name> {
        let mut seen: Vec<&[u8]> = Vec::new();
        for (p, u) in self.scope.iter().rev() {
            // Innen neu vergebene Präfixe verdecken die äußeren
            if seen.contains(&&**p) {
                continue;
            }
            seen.push(p);
            if **u == *ns && !(attribute && p.is_empty()) {
                return Some(p.clone());
            }
        }
        None
    }
    fn uri_of(&self, prefix: &[u8]) -> Option<&[u8]> {
        self.scope.iter().rev().find(|s| *s.0 == *prefix).map(|s| &*s.1)
    }
    /// Offenes Start-Tag und angefangenes Base64 abschließen
    fn content(&mut self) -> Res<()> {
        self.start_tag(false);
        if !self.carry.is_empty() {
            let rest = std::mem::take(&mut self.carry);
            self.out.extend(super::super::crypt32::b64_encode(&rest).bytes());
        }
        Ok(())
    }
    fn start_tag(&mut self, empty: bool) {
        let Some(p) = self.pending.take() else { return };
        let o = &mut self.out;
        let qname = |o: &mut Vec<u8>, prefix: &[u8], local: &[u8]| {
            if !prefix.is_empty() {
                o.extend(prefix);
                o.push(b':');
            }
            o.extend(local);
        };
        o.push(b'<');
        qname(o, &p.prefix, &p.local);
        for (prefix, value, single) in p.attributes.iter().map(|a| ((&a.0, &a.1), &a.2, a.3)) {
            let q = if single { b'\'' } else { b'"' };
            o.push(b' ');
            qname(o, prefix.0, prefix.1);
            o.extend([b'=', q]);
            escape(value, Some(q), o);
            o.push(q);
        }
        for (prefix, uri) in &p.declares {
            o.extend(if prefix.is_empty() { &b" xmlns"[..] } else { b" xmlns:" });
            o.extend(&**prefix);
            o.extend(b"=\"");
            escape(uri, Some(b'"'), o);
            o.push(b'"');
        }
        o.extend(if empty { &b"/>"[..] } else { b">" });
    }
    pub fn start_element(&mut self, prefix: Option<&[u8]>, local: &[u8], ns: &[u8]) -> Res<()> {
        self.check()?;
        if self.raw {
            return fault(INVALID_OPERATION, "Raw content has no elements.");
        }
        if self.attribute.is_some() {
            return fault(INVALID_OPERATION, "An attribute is still open.");
        }
        if self.open.is_empty() && self.seen_root && !self.fragment {
            return fault(INVALID_OPERATION, "There is already a root element.");
        }
        self.content()?;
        self.seen_root = true;
        let prefix: Name = match prefix {
            Some(p) => p.into(),
            None => self.prefix_of(ns, false).unwrap_or_else(|| b""[..].into()),
        };
        self.open.push((prefix.clone(), local.into(), self.scope.len()));
        self.pending = Some(Pending { prefix: prefix.clone(), local: local.into(), declares: Vec::new(), attributes: Vec::new() });
        self.bind(&prefix, ns)
    }
    /// Dafür sorgen, dass `prefix` hier `ns` bedeutet
    fn bind(&mut self, prefix: &[u8], ns: &[u8]) -> Res<()> {
        if self.uri_of(prefix) == Some(ns) {
            return Ok(());
        }
        if ns.is_empty() && !prefix.is_empty() {
            return bad("A prefix cannot stand for the empty namespace.");
        }
        self.declare(prefix, ns)
    }
    /// Namensraum am offenen Start-Tag angeben; schon Gültiges wird nicht wiederholt
    pub fn declare(&mut self, prefix: &[u8], ns: &[u8]) -> Res<()> {
        if self.uri_of(prefix) == Some(ns) || (ns.is_empty() && self.uri_of(prefix).is_none()) {
            return Ok(());
        }
        let own = self.open.last().map_or(0, |o| o.2);
        let Some(p) = &mut self.pending else { return fault(INVALID_OPERATION, "There is no open start tag.") };
        if p.declares.iter().any(|d| *d.0 == *prefix) || self.scope[own..].iter().any(|s| *s.0 == *prefix) {
            return bad("The prefix already stands for another namespace.");
        }
        p.declares.push((prefix.into(), ns.into()));
        self.scope.push((prefix.into(), ns.into()));
        Ok(())
    }
    pub fn start_attribute(&mut self, prefix: Option<&[u8]>, local: &[u8], ns: &[u8], single: bool) -> Res<()> {
        self.check()?;
        if self.pending.is_none() || self.attribute.is_some() {
            return fault(INVALID_OPERATION, "Attributes can only follow a start tag.");
        }
        let prefix: Name = match prefix.filter(|p| !p.is_empty() || ns.is_empty()) {
            Some(p) => p.into(),
            None if ns.is_empty() => b""[..].into(),
            None => self.prefix_of(ns, true).unwrap_or_else(|| {
                (0..).map(|i| format!("a{i}")).find(|p| self.uri_of(p.as_bytes()).is_none()).expect("unendlich").as_bytes().into()
            }),
        };
        if !prefix.is_empty() {
            self.bind(&prefix, ns)?;
        }
        if self.pending.as_ref().is_some_and(|p| p.attributes.iter().any(|a| a.0 == prefix && *a.1 == *local)) {
            return bad("The attribute was already written.");
        }
        self.attribute = Some(OpenAttribute { prefix, local: local.into(), value: Vec::new(), single });
        Ok(())
    }
    pub fn end_attribute(&mut self) -> Res<()> {
        if !self.carry.is_empty() {
            let rest = std::mem::take(&mut self.carry);
            self.raw_text(super::super::crypt32::b64_encode(&rest).as_bytes());
        }
        match (self.attribute.take(), &mut self.pending) {
            (Some(a), Some(p)) => {
                p.attributes.push((a.prefix, a.local, a.value, a.single));
                Ok(())
            }
            _ => fault(INVALID_OPERATION, "There is no open attribute."),
        }
    }
    pub fn attribute(&mut self, prefix: Option<&[u8]>, local: &[u8], ns: &[u8], value: &[u8]) -> Res<()> {
        self.start_attribute(prefix, local, ns, false)?;
        self.text(value)?;
        self.end_attribute()
    }
    /// Präfix für einen QName im Inhalt, notfalls neu angegeben
    pub fn prefix_for(&mut self, ns: &[u8]) -> Res<Name> {
        if let Some(p) = self.prefix_of(ns, false) {
            return Ok(p);
        }
        let p = (0..).map(|i| format!("q{i}")).find(|p| self.uri_of(p.as_bytes()).is_none()).expect("unendlich");
        self.declare(p.as_bytes(), ns)?;
        Ok(p.as_bytes().into())
    }
    fn raw_text(&mut self, b: &[u8]) {
        match &mut self.attribute {
            Some(a) => a.value.extend(b),
            None => self.out.extend(b),
        }
    }
    pub fn text(&mut self, b: &[u8]) -> Res<()> {
        self.check()?;
        if self.raw {
            return fault(INVALID_OPERATION, "Raw content can only be written as bytes.");
        }
        if let Some(a) = &mut self.attribute {
            a.value.extend(b);
            return Ok(());
        }
        if self.open.is_empty() && !self.fragment && !b.iter().all(u8::is_ascii_whitespace) {
            return fault(INVALID_OPERATION, "Text needs an element around it.");
        }
        if b.is_empty() {
            return Ok(());
        }
        self.content()?;
        escape(b, None, &mut self.out);
        Ok(())
    }
    /// Bytes als Base64, über mehrere Aufrufe hinweg zusammenhängend; bei RAW so, wie sie sind
    pub fn bytes(&mut self, b: &[u8]) -> Res<()> {
        self.check()?;
        if self.raw {
            self.out.extend(b);
            return Ok(());
        }
        if self.attribute.is_none() {
            if self.open.is_empty() {
                return fault(INVALID_OPERATION, "Text needs an element around it.");
            }
            self.start_tag(false);
        }
        let mut all = std::mem::take(&mut self.carry);
        all.extend(b);
        self.carry = all.split_off(all.len() / 3 * 3);
        self.raw_text(super::super::crypt32::b64_encode(&all).as_bytes());
        Ok(())
    }
    pub fn comment(&mut self, b: &[u8]) -> Res<()> {
        self.check()?;
        self.content()?;
        self.out.extend(b"<!--");
        self.out.extend(b);
        self.out.extend(b"-->");
        Ok(())
    }
    pub fn end_element(&mut self) -> Res<()> {
        self.check()?;
        if self.attribute.is_some() {
            return fault(INVALID_OPERATION, "An attribute is still open.");
        }
        let empty = self.pending.is_some() && self.carry.is_empty();
        self.start_tag(empty);
        self.content()?;
        let Some((prefix, local, n)) = self.open.pop() else { return fault(INVALID_OPERATION, "There is no open element.") };
        self.scope.truncate(n);
        if !empty {
            self.out.extend(b"</");
            if !prefix.is_empty() {
                self.out.extend(&*prefix);
                self.out.push(b':');
            }
            self.out.extend(&*local);
            self.out.push(b'>');
        }
        Ok(())
    }
    /// Ausgabe in den Zeichensatz bringen, mit Beschreibung und MIME-Rahmen
    fn encode(&mut self) -> Res<()> {
        self.content()?;
        if self.raw {
            self.encoded.clone_from(&self.out);
            return Ok(());
        }
        let name = if self.charset == 1 { "utf-8" } else { "utf-16" };
        let head = if self.declaration { format!("<?xml version=\"1.0\" encoding=\"{name}\"?>") } else { String::new() };
        let mut v = head.into_bytes();
        v.extend(&self.out);
        if self.charset > 1 {
            let text = String::from_utf8_lossy(&v).into_owned();
            let order = if self.charset == 3 { u16::to_be_bytes } else { u16::to_le_bytes };
            v = text.encode_utf16().flat_map(order).collect();
        }
        if let Some(b) = &self.mtom {
            if !self.open.is_empty() {
                return fault(INVALID_OPERATION, "There are open elements.");
            }
            // Alle Bytes stehen als Base64 im XML; Anhänge sind in MTOM erlaubt, aber nicht nötig
            let mut all = format!(
                "\r\n--{b}\r\nContent-ID: <http://tempuri.org/0>\r\nContent-Transfer-Encoding: 8bit\r\n\
                 Content-Type: application/xop+xml;charset={name};type=\"{}\"\r\n\r\n",
                self.media
            )
            .into_bytes();
            all.extend(&v);
            all.extend(format!("\r\n--{b}--\r\n").bytes());
            v = all;
            self.closed = true;
        }
        self.encoded = v;
        Ok(())
    }
    fn flush(&mut self) -> Res<()> {
        let Some((f, state)) = self.stream else { return Ok(()) };
        self.encode()?;
        self.out.clear();
        self.declaration = false;
        let b = sized_bytes(self.encoded.as_ptr() as usize, self.encoded.len());
        // SAFETY: WS_WRITE_CALLBACK des Programms; WS_BYTES und Inhalt leben, bis er zurückkehrt
        let hr = unsafe { wow::call_app(f, &[state, b.as_ptr() as usize, 1, 0, 0]) } as i32;
        if hr < 0 {
            fault(hr, "The write callback failed.")
        } else {
            Ok(())
        }
    }
}

// ---- Funktionen ---------------------------------------------------------------------------------------------

/// Der Schreiber steht vorn: Rückrufe eigener Typen bekommen ihn als WS_XML_WRITER
#[repr(C)]
pub struct WriterObject {
    pub writer: Writer,
    defaults: Vec<(u32, u64)>,
}
impl WriterObject {
    pub fn with(writer: Writer) -> WriterObject {
        WriterObject { writer, defaults: Vec::new() }
    }
}
unsafe fn settings(props: usize, count: u32) -> Res<Vec<(u32, u64)>> {
    let all = properties(props, count).into_iter().filter(|p| p.0 != 12); // INITIAL_BUFFER: Nocta legt selbst Speicher an
    all.map(|(id, v, n)| Ok((id, property_number(v, n)?))).collect()
}
fn apply(w: &mut Writer, all: &[(u32, u64)]) {
    for (id, v) in all {
        match id {
            1 => w.fragment = *v != 0,
            3 => w.declaration = *v != 0,
            _ => {} // Einrückung und Obergrenzen ändern den Inhalt nicht
        }
    }
}
/// # Safety
/// `p` ist ein lebender WS_XML_WRITER.
pub unsafe fn of<'a>(p: usize) -> Res<&'a mut Writer> {
    Ok(&mut object::<WriterObject>(p)?.writer)
}
unsafe extern "win64" fn WsCreateWriter(props: usize, count: u32, out: *mut u8, error: usize) -> i32 {
    create(out, error, || Ok(WriterObject { writer: Writer::new(), defaults: settings(props, count)? }))
}
unsafe extern "win64" fn WsFreeWriter(writer: usize) {
    free::<WriterObject>(writer);
}
unsafe extern "win64" fn WsSetOutput(writer: usize, enc: usize, output: usize, props: usize, count: u32, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let o = object::<WriterObject>(writer)?;
            let mut w = Writer::new();
            apply(&mut w, &o.defaults);
            apply(&mut w, &settings(props, count)?);
            if let Some(e) = encoding(enc)? {
                w.set_encoding(e);
                if output == 0 {
                    return fault(E_INVALIDARG, "The output is NULL.");
                }
                let mut l = Look(output);
                match l.num::<u32>() {
                    1 => {}
                    2 => w.stream = Some((l.ptr(), l.ptr())),
                    _ => return fault(E_INVALIDARG, "Unknown output type."),
                }
                w.ready = true;
            }
            o.writer = w;
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsFlushWriter(writer: usize, _min: u32, _context: usize, error: usize) -> i32 {
    answer(error, of(writer).and_then(|w| w.flush()).map(|_| 0))
}
unsafe extern "win64" fn WsGetWriterProperty(writer: usize, id: u32, value: usize, size: u32, error: usize) -> i32 {
    answer(
        error,
        of(writer).and_then(|w| {
            let v: u32 = match id {
                1 => w.fragment as u32,
                3 => w.declaration as u32,
                6 => w.charset,
                7 | 9 => {
                    w.encode()?;
                    let bytes = sized_bytes(w.encoded.as_ptr() as usize, w.encoded.len());
                    if id == 9 {
                        return give(&bytes, value, size);
                    }
                    w.given = bytes; // WS_BUFFERS mit einem einzigen Stück
                    return give(&sized_bytes(w.given.as_ptr() as usize, 1), value, size);
                }
                10 => w.attribute.is_some() as u32,
                15 => w.out.len() as u32,
                16 => w.open.iter().map(|o| o.0.len() + o.1.len() + 4).sum::<usize>() as u32,
                _ => return fault(E_INVALIDARG, "Unknown writer property."),
            };
            give(&v.to_le_bytes(), value, size)
        }),
    )
}
unsafe fn names(local: usize, ns: usize) -> Res<(Vec<u8>, Vec<u8>)> {
    match (xml_string(local), xml_string(ns)) {
        (Some(l), Some(n)) if !l.is_empty() => Ok((l, n)),
        _ => fault(E_INVALIDARG, "A name is missing."),
    }
}
unsafe extern "win64" fn WsWriteStartElement(writer: usize, prefix: usize, local: usize, ns: usize, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let (local, ns) = names(local, ns)?;
            of(writer)?.start_element(xml_string(prefix).as_deref(), &local, &ns).map(|_| 0)
        })(),
    )
}
unsafe extern "win64" fn WsWriteEndElement(writer: usize, error: usize) -> i32 {
    answer(error, of(writer).and_then(|w| w.end_element()).map(|_| 0))
}
unsafe extern "win64" fn WsWriteStartAttribute(writer: usize, prefix: usize, local: usize, ns: usize, single: i32, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let (local, ns) = names(local, ns)?;
            of(writer)?.start_attribute(xml_string(prefix).as_deref(), &local, &ns, single != 0).map(|_| 0)
        })(),
    )
}
unsafe extern "win64" fn WsWriteEndAttribute(writer: usize, error: usize) -> i32 {
    answer(error, of(writer).and_then(|w| w.end_attribute()).map(|_| 0))
}
unsafe extern "win64" fn WsWriteChars(writer: usize, chars: *const u16, count: u32, error: usize) -> i32 {
    answer(
        error,
        of(writer).and_then(|w| match String::from_utf16(&units(chars as usize, count as usize)) {
            Ok(s) => w.text(s.as_bytes()).map(|_| 0),
            Err(_) => bad("The text is not valid UTF-16."),
        }),
    )
}
unsafe extern "win64" fn WsWriteBytes(writer: usize, bytes: *const u8, count: u32, error: usize) -> i32 {
    answer(error, of(writer).and_then(|w| w.bytes(&bytes_at(bytes as usize, count as usize))).map(|_| 0))
}
/// Holt sich die Bytes gleich; das erlaubt die Doku für Kodierungen, die nichts davon haben
unsafe extern "win64" fn WsPullBytes(writer: usize, callback: usize, state: usize, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let w = of(writer)?;
            w.check()?;
            if callback == 0 {
                return fault(E_INVALIDARG, "The callback is NULL.");
            }
            let mut buf = vec![0u8; 1 << 14];
            loop {
                let mut n = 0u32;
                let hr =
                    wow::call_app(callback, &[state, buf.as_mut_ptr() as usize, buf.len(), &mut n as *mut u32 as usize, 0, error]) as i32;
                if hr < 0 {
                    return fault(hr, "The callback failed.");
                }
                if n == 0 {
                    return Ok(0);
                }
                w.bytes(&buf[..(n as usize).min(buf.len())])?;
            }
        })(),
    )
}

pub fn exports() -> super::super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WsCreateWriter,
        WsFlushWriter,
        WsFreeWriter,
        WsGetWriterProperty,
        WsPullBytes,
        WsSetOutput,
        WsWriteBytes,
        WsWriteChars,
        WsWriteEndAttribute,
        WsWriteEndElement,
        WsWriteStartAttribute,
        WsWriteStartElement,
    ]
}
