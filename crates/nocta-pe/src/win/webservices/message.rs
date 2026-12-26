#![allow(non_snake_case)]
//! WS_MESSAGE: SOAP-Umschlag mit Kopfzeilen und Inhalt, dazu Felder, die der Kanal als HTTP-Kopf verschickt („mapped headers“).

use super::reader::{Encoding, Node, Reader, ReaderObject};
use super::types::{self, ADDRESSING_0_9, ADDRESSING_1_0, SOAP11, SOAP12};
use super::writer::{Writer, WriterObject};
use super::*;

// WS_MESSAGE_STATE
pub const EMPTY: u32 = 1;
pub const INITIALIZED: u32 = 2;
pub const READING: u32 = 3;
pub const WRITING: u32 = 4;
pub const DONE: u32 = 5;

pub struct Message {
    /// 1 SOAP 1.1, 2 SOAP 1.2, 3 ohne Umschlag
    pub envelope: u32,
    /// 1 WS-Addressing 0.9, 2 WS-Addressing 1.0, 3 nur im Transport
    pub addressing: u32,
    pub state: u32,
    pub heap: Heap,
    /// Kopfzeilen als eigenständige XML-Elemente
    headers: Vec<Vec<u8>>,
    pub mapped: Vec<(String, String)>,
    pub action: Vec<u8>,
    pub addressed: bool,
    pub is_fault: bool,
    // In Boxen, denn das Programm hält Zeiger auf Leser und Schreiber
    pub reader: Option<Box<ReaderObject>>,
    pub writer: Option<Box<WriterObject>>,
}
impl Message {
    pub fn new(envelope: u32, addressing: u32) -> Message {
        Message {
            envelope,
            addressing,
            state: EMPTY,
            heap: Heap::new(1 << 24),
            headers: Vec::new(),
            mapped: Vec::new(),
            action: Vec::new(),
            addressed: false,
            is_fault: false,
            reader: None,
            writer: None,
        }
    }
    pub fn reset(&mut self) {
        *self = Message::new(self.envelope, self.addressing);
    }
    pub fn need(&self, state: u32) -> Res<()> {
        if self.state == state {
            Ok(())
        } else {
            fault(INVALID_OPERATION, "The message is in the wrong state for this call.")
        }
    }
    fn soap(&self) -> &'static [u8] {
        if self.envelope == 1 {
            SOAP11
        } else {
            SOAP12
        }
    }
    fn addressing_ns(&self) -> Option<&'static [u8]> {
        [None, Some(ADDRESSING_0_9), Some(ADDRESSING_1_0), None][self.addressing.min(3) as usize]
    }
    pub fn initialize_request(&mut self) -> Res<()> {
        self.need(EMPTY)?;
        self.state = INITIALIZED;
        let id = format!("urn:uuid:{}", values::new_guid_text());
        self.address_header(b"MessageID", id.as_bytes(), false)
    }
    /// Kopfzeile von WS-Addressing; ohne Wirkung, wenn die Adressen im Transport stehen
    fn address_header(&mut self, name: &[u8], value: &[u8], understand: bool) -> Res<()> {
        let Some(ns) = self.addressing_ns() else { return Ok(()) };
        let mut w = Writer::to_memory();
        w.start_element(Some(b"a"), name, ns)?;
        if understand && self.envelope != 3 {
            w.attribute(Some(b"s"), b"mustUnderstand", self.soap(), b"1")?;
        }
        if name == b"ReplyTo" {
            w.start_element(Some(b"a"), b"Address", ns)?;
            w.text(value)?;
            w.end_element()?;
        } else {
            w.text(value)?;
        }
        w.end_element()?;
        self.headers.push(w.finish()?);
        Ok(())
    }
    pub fn set_action(&mut self, action: &[u8]) -> Res<()> {
        self.action = action.to_vec();
        self.address_header(b"Action", action, true)
    }
    /// Zieladresse eintragen, wie WsAddressMessage
    pub fn address(&mut self, url: &str) -> Res<()> {
        if self.addressed {
            return Ok(());
        }
        self.addressed = true;
        if self.addressing == 1 {
            self.address_header(b"ReplyTo", &[ADDRESSING_0_9, b"/role/anonymous"].concat(), false)?;
        }
        self.address_header(b"To", url.as_bytes(), true)
    }
    /// Umschlag bis zum offenen Body; danach schreibt das Programm den Inhalt
    pub fn begin_write(&mut self, encoding: Encoding) -> Res<()> {
        self.need(INITIALIZED)?;
        let mut w = Writer::encoded_as(encoding);
        if self.envelope != 3 {
            let soap = self.soap();
            w.media = if self.envelope == 1 { "text/xml" } else { "application/soap+xml" };
            w.start_element(Some(b"s"), b"Envelope", soap)?;
            if let Some(ns) = self.addressing_ns() {
                w.declare(b"a", ns)?;
            }
            if !self.headers.is_empty() {
                w.start_element(Some(b"s"), b"Header", soap)?;
                for h in &self.headers {
                    let mut r = Reader::from_buffer(h);
                    r.advance()?;
                    r.copy_to(&mut w)?;
                }
                w.end_element()?;
            }
            w.start_element(Some(b"s"), b"Body", soap)?;
        }
        self.writer = Some(Box::new(WriterObject::with(w)));
        self.state = WRITING;
        Ok(())
    }
    /// Umschlag schließen; das fertige Dokument und bei MTOM dessen Trennzeile
    pub fn end_write(&mut self) -> Res<(Vec<u8>, Option<String>)> {
        self.need(WRITING)?;
        let Some(o) = &mut self.writer else { return fault(INVALID_OPERATION, "The message has no writer.") };
        let w = &mut o.writer;
        if self.envelope != 3 {
            w.end_element()?;
            w.end_element()?;
        }
        let v = w.document()?;
        self.state = DONE;
        Ok((v, w.boundary().map(str::to_string)))
    }
    /// Empfangenes Dokument; danach steht der Leser am Anfang des Inhalts
    pub fn begin_read(&mut self, body: Vec<u8>, encoding: Encoding) -> Res<()> {
        self.need(EMPTY)?;
        let mut r = Reader::from_bytes(body, encoding)?;
        r.allow_depth(1 << 10);
        if self.envelope != 3 {
            let soap = self.soap();
            if !r.to_element(Some(b"Envelope"), Some(soap))? {
                return bad("The response is not a SOAP envelope of the expected version.");
            }
            r.start_element()?;
            if r.to_element(Some(b"Header"), Some(soap))? {
                r.start_element()?;
                while r.to_element(None, None)? {
                    let e = r.element()?;
                    let xml = r.take_buffer()?;
                    if &*e.local == b"Action" && self.addressing_ns() == Some(&*e.ns) {
                        self.action = types::text_of(&xml)?;
                    }
                    self.headers.push(xml);
                }
                r.end_element()?;
            }
            if !r.to_element(Some(b"Body"), Some(soap))? {
                return bad("The SOAP envelope has no body.");
            }
            r.start_element()?;
            self.is_fault = r.to_element(Some(b"Fault"), Some(soap))?;
        }
        self.addressed = true;
        self.reader = Some(Box::new(ReaderObject::with(r)));
        self.state = READING;
        Ok(())
    }
    /// Fehlerantwort des Servers als Fehler dieser API
    pub fn take_fault(&mut self) -> Res<()> {
        let Some(o) = self.reader.as_mut().filter(|_| self.is_fault) else { return Ok(()) };
        let xml = o.reader.take_buffer()?;
        let text = types::fault_reason(&xml);
        let soap = Some(Box::new(SoapFault { xml, action: self.action.clone() }));
        Err(Fault { hr: FAULT_RECEIVED, text: format!("The server returned a fault: {text}"), origin: 0, soap })
    }
    pub fn end_read(&mut self) -> Res<()> {
        self.need(READING)?;
        self.state = DONE;
        Ok(())
    }
}

/// Wert als Text, so wie er im XML stünde
///
/// # Safety
/// Wie [`types::write_type`].
unsafe fn plain(ty: u32, option: u32, value: usize, size: u32) -> Res<Vec<u8>> {
    let mut w = Writer::to_memory();
    w.start_element(None, b"v", b"")?;
    types::write_type(&mut w, 1, ty, 0, option, value, size)?;
    w.end_element()?;
    types::text_of(&w.finish()?)
}

unsafe extern "win64" fn WsFreeMessage(message: usize) {
    free::<Message>(message);
}
unsafe extern "win64" fn WsResetMessage(message: usize, error: usize) -> i32 {
    answer(
        error,
        object::<Message>(message).map(|m| {
            m.reset();
            0
        }),
    )
}
unsafe extern "win64" fn WsInitializeMessage(message: usize, how: u32, _source: usize, error: usize) -> i32 {
    answer(
        error,
        object::<Message>(message).and_then(|m| match how {
            0 => {
                m.need(EMPTY)?;
                m.state = INITIALIZED;
                Ok(0)
            }
            2 => m.initialize_request().map(|_| 0),
            1 | 3 | 4 => unsupported("A message made from another message"),
            _ => fault(E_INVALIDARG, "Unknown message initialization."),
        }),
    )
}
unsafe extern "win64" fn WsSetHeader(message: usize, header: u32, ty: u32, option: u32, value: usize, size: u32, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let m = object::<Message>(message)?;
            m.need(INITIALIZED)?;
            let name: &[u8] = match header {
                1 => return m.set_action(&plain(ty, option, value, size)?).map(|_| 0),
                2 => b"To",
                3 => b"MessageID",
                4 => b"RelatesTo",
                _ => return unsupported("This message header"),
            };
            let ns = m.addressing_ns().unwrap_or_default();
            let end = |h: &Vec<u8>| Reader::from_buffer(h).to_element_of(name, ns);
            m.headers.retain(|h| !end(h));
            m.addressed |= header == 2;
            m.address_header(name, &plain(ty, option, value, size)?, header == 2).map(|_| 0)
        })(),
    )
}
unsafe extern "win64" fn WsAddCustomHeader(
    message: usize,
    description: usize,
    option: u32,
    value: usize,
    size: u32,
    attributes: u32,
    error: usize,
) -> i32 {
    answer(
        error,
        (|| {
            let m = object::<Message>(message)?;
            m.need(INITIALIZED)?;
            let mut w = Writer::to_memory();
            types::write_element(&mut w, description, option, value, size)?;
            let mut xml = w.finish()?;
            if attributes & 1 != 0 && m.envelope != 3 {
                // mustUnderstand gehört an das Element, das der Typ gerade geschrieben hat
                let mut r = Reader::from_buffer(&xml);
                r.advance()?;
                let e = r.element()?;
                let mut w = Writer::to_memory();
                w.start_element(Some(&e.prefix), &e.local, &e.ns)?;
                for a in &e.attributes {
                    if a.declares {
                        w.declare(&a.prefix, &a.ns)?
                    } else {
                        w.attribute(Some(&a.prefix), &a.local, &a.ns, &a.value)?
                    }
                }
                w.attribute(None, b"mustUnderstand", m.soap(), b"1")?;
                r.start_element()?;
                while r.node != Node::EndElement {
                    r.copy_to(&mut w)?;
                }
                w.end_element()?;
                xml = w.finish()?;
            }
            m.headers.push(xml);
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsAddMappedHeader(
    message: usize,
    name: usize,
    ty: u32,
    option: u32,
    value: usize,
    size: u32,
    error: usize,
) -> i32 {
    answer(
        error,
        (|| {
            let m = object::<Message>(message)?;
            let Some(name) = xml_string(name) else { return fault(E_INVALIDARG, "The header name is NULL.") };
            let text = String::from_utf8_lossy(&plain(ty, option, value, size)?).into_owned();
            // Ein Umbruch im Wert ergäbe eine eigene Kopfzeile
            if text.contains(['\r', '\n']) {
                return fault(E_INVALIDARG, "A header value must not contain line breaks.");
            }
            m.mapped.push((String::from_utf8_lossy(&name).into_owned(), text));
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsGetMappedHeader(
    message: usize,
    name: usize,
    _repeating: u32,
    index: u32,
    ty: u32,
    option: u32,
    heap: usize,
    value: usize,
    size: u32,
    error: usize,
) -> i32 {
    answer(
        error,
        (|| {
            let m = object::<Message>(message)?;
            let Some(name) = xml_string(name) else { return fault(E_INVALIDARG, "The header name is NULL.") };
            let name = String::from_utf8_lossy(&name).into_owned();
            let found = m.mapped.iter().filter(|h| h.0.eq_ignore_ascii_case(&name)).nth(index as usize);
            let Some((_, text)) = found else {
                if option == types::READ_OPTIONAL_POINTER {
                    return give(&pointer_bytes(0), value, size);
                }
                return bad(format!("The message has no header '{name}'."));
            };
            let mut w = Writer::to_memory();
            w.start_element(None, b"v", b"")?;
            w.text(text.as_bytes())?;
            w.end_element()?;
            let mut r = Reader::from_buffer(&w.finish()?);
            r.advance()?;
            let heap = if heap == 0 { &mut m.heap as *mut Heap as usize } else { heap };
            types::read_type(&mut r, 1, ty, 0, option, heap, value, size)?;
            Ok(0)
        })(),
    )
}
unsafe extern "win64" fn WsGetMessageProperty(message: usize, id: u32, value: usize, size: u32, error: usize) -> i32 {
    answer(
        error,
        object::<Message>(message).and_then(|m| {
            if m.state == EMPTY && id != 0 {
                return fault(INVALID_OPERATION, "The message is empty.");
            }
            let p = match id {
                1 => &mut m.heap as *mut Heap as usize,
                4 => {
                    let mut w = Writer::to_memory();
                    w.start_element(Some(b"s"), b"Envelope", m.soap())?;
                    w.start_element(Some(b"s"), b"Header", m.soap())?;
                    for h in &m.headers {
                        let mut r = Reader::from_buffer(h);
                        r.advance()?;
                        r.copy_to(&mut w)?;
                    }
                    w.end_element()?;
                    w.start_element(Some(b"s"), b"Body", m.soap())?;
                    w.end_element()?;
                    w.end_element()?;
                    m.heap.buffer(w.finish()?)?
                }
                6 => {
                    m.need(READING)?;
                    m.reader.as_deref_mut().map_or(0, |r| r as *mut ReaderObject as usize)
                }
                7 => {
                    m.need(WRITING)?;
                    m.writer.as_deref_mut().map_or(0, |w| w as *mut WriterObject as usize)
                }
                _ => {
                    let v = match id {
                        0 => m.state,
                        2 => m.envelope,
                        3 => m.addressing,
                        8 => m.addressed as u32,
                        12 => m.is_fault as u32,
                        _ => return unsupported("This message property"),
                    };
                    return give(&v.to_le_bytes(), value, size);
                }
            };
            give(&pointer_bytes(p), value, size)
        }),
    )
}

pub fn exports() -> super::super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WsAddCustomHeader,
        WsAddMappedHeader,
        WsFreeMessage,
        WsGetMappedHeader,
        WsGetMessageProperty,
        WsInitializeMessage,
        WsResetMessage,
        WsSetHeader,
    ]
}
