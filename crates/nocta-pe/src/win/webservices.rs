#![allow(non_snake_case)]
//! webservices.dll (Windows Web Services API): XML lesen und schreiben, Strukturen in XML und zurück, SOAP über HTTP.
//!
//! Hier liegen Fehler- und Speicherobjekte und die Zugriffe auf Strukturen des Programms, in den Unterdateien der Leser, der
//! Schreiber, die Umwandlung der Werte, Nachrichten und Kanäle. Strukturen werden Feld für Feld mit der Zeigerbreite des
//! Programms gelesen ([`Look`], [`Put`]), deshalb gilt derselbe Code für 32 und 64 Bit.
//!
//! Nur die Seite des Aufrufers (Client) über HTTP(S); Dienste, TCP, Pipes, binäres XML und Sicherheit auf Nachrichtenebene
//! melden WS_E_NOT_SUPPORTED (KI-PE-090). Quelle: Microsoft-Dokumentation „Windows Web Services“, SOAP 1.1/1.2, WS-Addressing.

mod call;
mod channel;
mod message;
mod reader;
#[cfg(test)]
mod tests;
mod types;
mod values;
mod writer;

use crate::wow::{get_ptr, ptr_size, put_ptr};

pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
pub const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const WS: u32 = 0x803D_0000;
pub const INVALID_FORMAT: i32 = WS as i32;
pub const NUMERIC_OVERFLOW: i32 = (WS + 2) as i32;
pub const INVALID_OPERATION: i32 = (WS + 3) as i32;
pub const OPERATION_ABORTED: i32 = (WS + 4) as i32;
pub const ACCESS_DENIED: i32 = (WS + 5) as i32;
pub const TIMED_OUT: i32 = (WS + 6) as i32;
pub const QUOTA_EXCEEDED: i32 = (WS + 8) as i32;
pub const VERIFICATION_FAILURE: i32 = (WS + 0xA) as i32;
pub const NOT_FOUND: i32 = (WS + 0xD) as i32;
pub const ENDPOINT_FAILURE: i32 = (WS + 0xF) as i32;
pub const UNREACHABLE: i32 = (WS + 0x10) as i32;
pub const TOO_BUSY: i32 = (WS + 0x12) as i32;
pub const FAULT_RECEIVED: i32 = (WS + 0x13) as i32;
pub const DISCONNECTED: i32 = (WS + 0x14) as i32;
pub const PROXY_FAILURE: i32 = (WS + 0x15) as i32;
pub const PROXY_DENIED: i32 = (WS + 0x16) as i32;
pub const NOT_SUPPORTED: i32 = (WS + 0x17) as i32;
pub const INVALID_URL: i32 = (WS + 0x20) as i32;
pub const S_FALSE: i32 = 1;
pub const WS_S_ASYNC: i32 = 0x3D_0000;

/// Fehler einer Funktion: Rückgabewert und Text für das WS_ERROR-Objekt des Aufrufers
#[derive(Debug)]
pub struct Fault {
    pub hr: i32,
    pub text: String,
    /// Fehlernummer der Schicht darunter, falls es eine gibt
    pub origin: i32,
    /// SOAP-Fehler des Servers
    pub soap: Option<Box<SoapFault>>,
}
/// Fehlerantwort eines Servers: das `Fault`-Element und die Aktion der Nachricht
#[derive(Clone, Debug)]
pub struct SoapFault {
    pub xml: Vec<u8>,
    pub action: Vec<u8>,
}
pub type Res<T> = Result<T, Fault>;

pub fn fault<T>(hr: i32, text: impl Into<String>) -> Res<T> {
    Err(Fault { hr, text: text.into(), origin: 0, soap: None })
}
/// Der Inhalt passt nicht zu dem, was verlangt war
pub fn bad<T>(text: impl Into<String>) -> Res<T> {
    fault(INVALID_FORMAT, text)
}
pub fn unsupported<T>(what: &str) -> Res<T> {
    if std::env::var_os("NOCTA_PE_TRACE").is_some() {
        eprintln!("nocta-pe: webservices: {what} gibt es noch nicht");
    }
    fault(NOT_SUPPORTED, format!("{what} is not supported."))
}

// ---- Strukturen des Programms -------------------------------------------------------------------------------

/// Liest die Felder einer Struktur nacheinander, mit deren natürlicher Ausrichtung
pub struct Look(pub usize);
impl Look {
    fn align(&mut self, n: usize) {
        self.0 = self.0.next_multiple_of(n);
    }
    /// # Safety
    /// An der Stelle liegt eine Struktur des Programms mit diesem Feld.
    pub unsafe fn num<T: Copy>(&mut self) -> T {
        self.align(size_of::<T>());
        let v = (self.0 as *const T).read_unaligned();
        self.0 += size_of::<T>();
        v
    }
    /// # Safety
    /// Wie [`Look::num`].
    pub unsafe fn ptr(&mut self) -> usize {
        self.align(ptr_size());
        let v = get_ptr(self.0 as *const u8);
        self.0 += ptr_size();
        v
    }
    /// WS_STRING oder WS_BYTES: Länge und Zeiger
    ///
    /// # Safety
    /// Wie [`Look::num`].
    pub unsafe fn sized(&mut self) -> (usize, usize) {
        self.align(ptr_size());
        let n: u32 = self.num();
        (self.ptr(), n as usize)
    }
    /// # Safety
    /// Wie [`Look::num`].
    pub unsafe fn string(&mut self) -> Vec<u16> {
        let (p, n) = self.sized();
        units(p, n)
    }
    /// WS_XML_STRING
    ///
    /// # Safety
    /// Wie [`Look::num`].
    pub unsafe fn xml(&mut self) -> Vec<u8> {
        let (p, n) = self.sized();
        self.ptr(); // Wörterbuch, nur für binäres XML
        let _id: u32 = self.num();
        self.align(ptr_size());
        bytes_at(p, n)
    }
}
/// # Safety
/// `p` ist null oder zeigt auf `n` Zeichen.
pub unsafe fn units(p: usize, n: usize) -> Vec<u16> {
    if p == 0 {
        return Vec::new();
    }
    (0..n).map(|i| (p as *const u16).add(i).read_unaligned()).collect()
}
/// # Safety
/// `p` ist null oder zeigt auf `n` Bytes.
pub unsafe fn bytes_at(p: usize, n: usize) -> Vec<u8> {
    if p == 0 {
        return Vec::new();
    }
    std::slice::from_raw_parts(p as *const u8, n).to_vec()
}
/// WS_XML_STRING hinter einem Zeiger; `None` bei NULL
///
/// # Safety
/// `p` ist null oder zeigt auf einen WS_XML_STRING.
pub unsafe fn xml_string(p: usize) -> Option<Vec<u8>> {
    (p != 0).then(|| Look(p).xml())
}
/// Liste von Eigenschaften (Kennung, Zeiger auf den Wert, Größe); so sind alle Eigenschaften dieser API aufgebaut
///
/// # Safety
/// `p` ist null oder zeigt auf `n` solche Strukturen.
pub unsafe fn properties(p: usize, n: u32) -> Vec<(u32, usize, u32)> {
    let mut l = Look(p);
    let n = if p == 0 { 0 } else { n };
    (0..n)
        .map(|_| {
            l.align(ptr_size());
            let one = (l.num(), l.ptr(), l.num());
            l.align(ptr_size());
            one
        })
        .collect()
}
/// Zahlwert einer Eigenschaft
///
/// # Safety
/// `value` zeigt auf `size` lesbare Bytes.
pub unsafe fn property_number(value: usize, size: u32) -> Res<u64> {
    match size {
        _ if value == 0 => fault(E_INVALIDARG, "A property value is missing."),
        4 => Ok((value as *const u32).read_unaligned() as u64),
        8 => Ok((value as *const u64).read_unaligned()),
        _ => fault(E_INVALIDARG, "A property value has the wrong size."),
    }
}
/// Antwort einer WsGet…Property-Funktion: `v` muss genau so groß sein wie der Platz dafür
///
/// # Safety
/// `value` zeigt auf `size` beschreibbare Bytes.
pub unsafe fn give(v: &[u8], value: usize, size: u32) -> Res<i32> {
    if value == 0 || (size as usize) < v.len() {
        return fault(E_INVALIDARG, "The buffer for the property value is too small.");
    }
    std::ptr::copy_nonoverlapping(v.as_ptr(), value as *mut u8, v.len());
    Ok(0)
}
pub fn pointer_bytes(p: usize) -> Vec<u8> {
    p.to_le_bytes()[..ptr_size()].to_vec()
}
/// WS_STRING oder WS_BYTES als Bytes
pub fn sized_bytes(p: usize, n: usize) -> Vec<u8> {
    let mut v = (n as u32).to_le_bytes().to_vec();
    v.resize(ptr_size(), 0);
    v.extend(pointer_bytes(p));
    v
}

/// Schreibt die Felder einer Struktur nacheinander
pub struct Put(pub usize);
impl Put {
    fn align(&mut self, n: usize) {
        self.0 = self.0.next_multiple_of(n);
    }
    /// # Safety
    /// An der Stelle ist Platz für das Feld.
    pub unsafe fn num<T: Copy>(&mut self, v: T) -> &mut Put {
        self.align(size_of::<T>());
        (self.0 as *mut T).write_unaligned(v);
        self.0 += size_of::<T>();
        self
    }
    /// # Safety
    /// Wie [`Put::num`].
    pub unsafe fn ptr(&mut self, v: usize) -> &mut Put {
        self.align(ptr_size());
        put_ptr(self.0 as *mut u8, v);
        self.0 += ptr_size();
        self
    }
    /// # Safety
    /// Wie [`Put::num`].
    pub unsafe fn sized(&mut self, (p, n): (usize, usize)) -> &mut Put {
        self.align(ptr_size());
        self.num(n as u32).ptr(p)
    }
    /// # Safety
    /// Wie [`Put::num`].
    pub unsafe fn xml(&mut self, s: (usize, usize)) -> &mut Put {
        self.sized(s).ptr(0).num(0u32);
        self.align(ptr_size());
        self
    }
}

// ---- Speicher (WS_HEAP) -------------------------------------------------------------------------------------

/// Speicher, der erst mit dem ganzen Objekt frei wird
pub struct Heap {
    blocks: Vec<Vec<u128>>,
    pub buffers: Vec<Box<XmlBuffer>>,
    used: usize,
    pub max: usize,
    trim: usize,
}
/// WS_XML_BUFFER: XML als UTF-8, mit allen Namensräumen, die es braucht
pub struct XmlBuffer {
    pub xml: Vec<u8>,
}
impl Heap {
    pub fn new(max: usize) -> Heap {
        Heap { blocks: Vec::new(), buffers: Vec::new(), used: 0, max, trim: 0 }
    }
    /// Genullter Speicher, auf 16 Byte ausgerichtet
    pub fn alloc(&mut self, size: usize) -> Res<usize> {
        // Microsoft rechnet jeden Wert auf 16 Byte gerundet an (WS_READ_OPTION)
        let units = size.div_ceil(16).max(1);
        let used = self.used.saturating_add(units.saturating_mul(16));
        if used > self.max {
            return fault(QUOTA_EXCEEDED, format!("The heap quota of {} bytes was exceeded.", self.max));
        }
        let mut v: Vec<u128> = Vec::new();
        if v.try_reserve_exact(units).is_err() {
            return fault(E_OUTOFMEMORY, "Out of memory.");
        }
        v.resize(units, 0);
        self.used = used;
        self.blocks.push(v);
        Ok(self.blocks.last().expect("eben angehängt").as_ptr() as usize)
    }
    pub fn copy(&mut self, b: &[u8]) -> Res<(usize, usize)> {
        let p = self.alloc(b.len())?;
        // SAFETY: gerade so groß angelegt
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), p as *mut u8, b.len()) };
        Ok((p, b.len()))
    }
    /// Zeichen mit abschließender Null; die Länge zählt sie nicht mit
    pub fn copy_units(&mut self, s: &[u16]) -> Res<(usize, usize)> {
        let p = self.alloc(s.len() * 2 + 2)?;
        // SAFETY: gerade so groß angelegt
        unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), p as *mut u16, s.len()) };
        Ok((p, s.len()))
    }
    pub fn copy_text(&mut self, s: &str) -> Res<(usize, usize)> {
        self.copy_units(&s.encode_utf16().collect::<Vec<_>>())
    }
    /// Zeiger auf einen neuen WS_XML_STRING
    pub fn xml_string(&mut self, s: &[u8]) -> Res<usize> {
        let text = self.copy(s)?;
        let p = self.alloc(4 * ptr_size())?;
        // SAFETY: ein WS_XML_STRING ist vier Zeiger groß
        unsafe { Put(p).xml(text) };
        Ok(p)
    }
    pub fn buffer(&mut self, xml: Vec<u8>) -> Res<usize> {
        let used = self.used.saturating_add(xml.len());
        if used > self.max {
            return fault(QUOTA_EXCEEDED, format!("The heap quota of {} bytes was exceeded.", self.max));
        }
        self.used = used;
        self.buffers.push(Box::new(XmlBuffer { xml }));
        Ok(&**self.buffers.last().expect("eben angehängt") as *const XmlBuffer as usize)
    }
    pub fn reset(&mut self) {
        self.blocks.clear();
        self.buffers.clear();
        self.used = 0;
    }
}

/// Objekt hinter einem Handle des Programms
///
/// # Safety
/// `p` ist null oder ein lebendes Objekt dieser Art. Dieselben Objekte darf ein Programm nicht gleichzeitig aus mehreren
/// Threads benutzen (Microsoft-Dokumentation, „Threading“), deshalb ist der Zugriff ohne Sperre erlaubt.
pub unsafe fn object<'a, T>(p: usize) -> Res<&'a mut T> {
    match (p as *mut T).as_mut() {
        Some(o) => Ok(o),
        None => fault(E_INVALIDARG, "A required object is NULL."),
    }
}
pub fn handle<T>(o: T) -> usize {
    Box::into_raw(Box::new(o)) as usize
}
/// # Safety
/// `p` ist null oder kommt aus [`handle`] mit derselben Art und wird danach nicht mehr benutzt.
pub unsafe fn free<T>(p: usize) {
    if p != 0 {
        drop(Box::from_raw(p as *mut T));
    }
}
/// Neues Objekt über einen Ausgabezeiger zurückgeben
///
/// # Safety
/// `out` ist null oder beschreibbar.
pub unsafe fn create<T>(out: *mut u8, error: usize, make: impl FnOnce() -> Res<T>) -> i32 {
    answer(
        error,
        (|| {
            if out.is_null() {
                return fault(E_INVALIDARG, "The output pointer is NULL.");
            }
            put_ptr(out, 0);
            put_ptr(out, handle(make()?));
            Ok(0)
        })(),
    )
}

unsafe extern "win64" fn WsCreateHeap(max: usize, trim: usize, _props: usize, _count: u32, out: *mut u8, error: usize) -> i32 {
    create(out, error, || {
        let mut h = Heap::new(max);
        h.trim = trim;
        Ok(h)
    })
}
unsafe extern "win64" fn WsFreeHeap(heap: usize) {
    free::<Heap>(heap);
}
unsafe extern "win64" fn WsResetHeap(heap: usize, error: usize) -> i32 {
    answer(
        error,
        object::<Heap>(heap).map(|h| {
            h.reset();
            0
        }),
    )
}
unsafe extern "win64" fn WsAlloc(heap: usize, size: usize, out: *mut u8, error: usize) -> i32 {
    answer(error, object::<Heap>(heap).and_then(|h| h.alloc(size)).and_then(|p| give(&pointer_bytes(p), out as usize, ptr_size() as u32)))
}
unsafe extern "win64" fn WsGetHeapProperty(heap: usize, id: u32, value: usize, size: u32, error: usize) -> i32 {
    answer(
        error,
        object::<Heap>(heap).and_then(|h| {
            let v = match id {
                0 => h.max,
                1 => h.trim,
                2 | 3 => h.used,
                _ => return fault(E_INVALIDARG, "Unknown heap property."),
            };
            give(&pointer_bytes(v), value, size)
        }),
    )
}

// ---- Fehlerobjekt (WS_ERROR) --------------------------------------------------------------------------------

pub struct ErrorObject {
    /// neueste Meldung zuerst
    strings: Vec<Vec<u16>>,
    origin: i32,
    language: u16,
    pub soap: Option<Box<SoapFault>>,
    /// Speicher für das, was WsGetFaultErrorProperty herausgibt
    heap: Heap,
}
/// Ergebnis einer Funktion an das Programm: Zahl zurück, Texte in das Fehlerobjekt
///
/// # Safety
/// `error` ist null oder ein lebendes WS_ERROR.
pub unsafe fn answer(error: usize, r: Res<i32>) -> i32 {
    match r {
        Ok(v) => v,
        Err(f) => {
            if std::env::var_os("NOCTA_PE_TRACE").is_some() {
                eprintln!("nocta-pe: webservices: 0x{:08X} {}", f.hr, f.text);
            }
            if let Some(e) = (error as *mut ErrorObject).as_mut() {
                e.strings.insert(0, f.text.encode_utf16().collect());
                e.origin = f.origin;
                if f.soap.is_some() {
                    e.soap = f.soap;
                }
            }
            f.hr
        }
    }
}
unsafe extern "win64" fn WsCreateError(props: usize, count: u32, out: *mut u8) -> i32 {
    create(out, 0, || {
        let mut language = 0x409;
        for (id, value, size) in properties(props, count) {
            match id {
                2 if value != 0 && size == 2 => language = (value as *const u16).read_unaligned(),
                _ => return fault(E_INVALIDARG, "This error property cannot be set."),
            }
        }
        Ok(ErrorObject { strings: Vec::new(), origin: 0, language, soap: None, heap: Heap::new(usize::MAX) })
    })
}
unsafe extern "win64" fn WsFreeError(error: usize) {
    free::<ErrorObject>(error);
}
unsafe extern "win64" fn WsResetError(error: usize) -> i32 {
    answer(
        0,
        object::<ErrorObject>(error).map(|e| {
            e.strings.clear();
            e.origin = 0;
            e.soap = None;
            e.heap.reset();
            0
        }),
    )
}
unsafe extern "win64" fn WsAddErrorString(error: usize, string: usize) -> i32 {
    answer(
        0,
        object::<ErrorObject>(error).and_then(|e| {
            if string == 0 {
                return fault(E_INVALIDARG, "The string is NULL.");
            }
            e.strings.insert(0, Look(string).string());
            Ok(0)
        }),
    )
}
unsafe extern "win64" fn WsGetErrorProperty(error: usize, id: u32, value: usize, size: u32) -> i32 {
    answer(
        0,
        object::<ErrorObject>(error).and_then(|e| match id {
            0 => give(&(e.strings.len() as u32).to_le_bytes(), value, size),
            1 => give(&e.origin.to_le_bytes(), value, size),
            2 => give(&e.language.to_le_bytes(), value, size),
            _ => fault(E_INVALIDARG, "Unknown error property."),
        }),
    )
}
unsafe extern "win64" fn WsGetErrorString(error: usize, index: u32, string: usize) -> i32 {
    answer(
        0,
        object::<ErrorObject>(error).and_then(|e| match e.strings.get(index as usize) {
            Some(s) => give(&sized_bytes(s.as_ptr() as usize, s.len()), string, 2 * ptr_size() as u32),
            None => fault(E_INVALIDARG, "There is no error string with this index."),
        }),
    )
}
unsafe extern "win64" fn WsGetFaultErrorProperty(error: usize, id: u32, value: usize, size: u32) -> i32 {
    answer(
        0,
        object::<ErrorObject>(error).and_then(|e| {
            let Some(s) = e.soap.clone() else {
                // Ohne SOAP-Fehler: NULL statt einer Struktur, eine leere Aktion
                return match id {
                    0 | 2 => give(&pointer_bytes(0), value, size),
                    1 => give(&vec![0; 4 * ptr_size()], value, size),
                    _ => fault(E_INVALIDARG, "Unknown fault property."),
                };
            };
            match id {
                0 => {
                    let p = types::fault_struct(&s.xml, &mut e.heap)?;
                    give(&pointer_bytes(p), value, size)
                }
                1 if value != 0 && size as usize >= 4 * ptr_size() => {
                    let text = e.heap.copy(&s.action)?;
                    Put(value).xml(text);
                    Ok(0)
                }
                2 => give(&pointer_bytes(0), value, size),
                _ => fault(E_INVALIDARG, "Unknown fault property."),
            }
        }),
    )
}
unsafe extern "win64" fn WsGetFaultErrorDetail(error: usize, description: usize, option: u32, heap: usize, value: usize, size: u32) -> i32 {
    answer(
        0,
        object::<ErrorObject>(error).and_then(|e| {
            if description == 0 {
                return fault(E_INVALIDARG, "The description is NULL.");
            }
            let mut d = Look(description);
            let (action, element) = (xml_string(d.ptr()), d.ptr());
            let absent = |text: &str| {
                if option == types::READ_OPTIONAL_POINTER {
                    give(&pointer_bytes(0), value, size)
                } else {
                    bad(text)
                }
            };
            let Some(s) = &e.soap else { return absent("The error object holds no fault.") };
            if action.is_some_and(|a| !a.is_empty() && !s.action.is_empty() && a != s.action) {
                return absent("The fault has a different action.");
            }
            let Some(detail) = types::fault_detail(&s.xml)? else { return absent("The fault has no detail.") };
            let mut o = types::reader_over(&detail);
            let r = &mut o.reader;
            r.start_element()?; // das Detail-Element selbst
            types::read_element(r, element, option, heap, value, size)?;
            Ok(0)
        }),
    )
}

// ---- Zeit und Vergleich --------------------------------------------------------------------------------------

/// 100-ns-Schritte von 0001-01-01 bis 1601-01-01
const TICKS_1601: u64 = 504_911_232_000_000_000;
unsafe extern "win64" fn WsDateTimeToFileTime(datetime: usize, filetime: usize, error: usize) -> i32 {
    answer(
        error,
        (|| {
            if datetime == 0 || filetime == 0 {
                return fault(E_INVALIDARG, "A pointer is NULL.");
            }
            match Look(datetime).num::<u64>().checked_sub(TICKS_1601) {
                Some(t) => give(&t.to_le_bytes(), filetime, 8),
                None => bad("The date is before 1601."),
            }
        })(),
    )
}
unsafe extern "win64" fn WsFileTimeToDateTime(filetime: usize, datetime: usize, error: usize) -> i32 {
    answer(
        error,
        (|| {
            if datetime == 0 || filetime == 0 {
                return fault(E_INVALIDARG, "A pointer is NULL.");
            }
            match (filetime as *const u64).read_unaligned().checked_add(TICKS_1601) {
                Some(t) if t <= values::MAX_TICKS => {
                    Put(datetime).num(t).num(0u32); // WS_DATETIME_FORMAT_UTC
                    Ok(0)
                }
                _ => bad("The date is after 9999."),
            }
        })(),
    )
}
unsafe extern "win64" fn WsXmlStringEquals(a: usize, b: usize, error: usize) -> i32 {
    answer(
        error,
        match (xml_string(a), xml_string(b)) {
            (Some(a), Some(b)) => Ok(if a == b { 0 } else { S_FALSE }),
            _ => fault(E_INVALIDARG, "A string is NULL."),
        },
    )
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut t = t![
        WsAddErrorString,
        WsAlloc,
        WsCreateError,
        WsCreateHeap,
        WsDateTimeToFileTime,
        WsFileTimeToDateTime,
        WsFreeError,
        WsFreeHeap,
        WsGetErrorProperty,
        WsGetErrorString,
        WsGetFaultErrorDetail,
        WsGetFaultErrorProperty,
        WsGetHeapProperty,
        WsResetError,
        WsResetHeap,
        WsXmlStringEquals,
    ];
    t.extend(reader::exports());
    t.extend(writer::exports());
    t.extend(types::exports());
    t.extend(message::exports());
    t.extend(channel::exports());
    t.extend(call::exports());
    t
}
