#![allow(non_snake_case)]
//! Werte des Programms nach XML und zurück, nach den Beschreibungen, die das Programm mitgibt (WS_TYPE, WS_STRUCT_DESCRIPTION,
//! WS_FIELD_DESCRIPTION). Quelle: Microsoft-Dokumentation „Serialization“ in Windows Web Services.

use super::reader::{Element, Node, Reader, ReaderObject, XML_NS};
use super::writer::Writer;
use super::*;
use crate::wow;

pub const XSI: &[u8] = b"http://www.w3.org/2001/XMLSchema-instance";
pub const SOAP11: &[u8] = b"http://schemas.xmlsoap.org/soap/envelope/";
pub const SOAP12: &[u8] = b"http://www.w3.org/2003/05/soap-envelope";
pub const ADDRESSING_0_9: &[u8] = b"http://schemas.xmlsoap.org/ws/2004/08/addressing";
pub const ADDRESSING_1_0: &[u8] = b"http://www.w3.org/2005/08/addressing";

// WS_TYPE
const BOOL: u32 = 0;
const INT8: u32 = 1;
const INT16: u32 = 2;
const INT32: u32 = 3;
const INT64: u32 = 4;
const UINT8: u32 = 5;
const UINT16: u32 = 6;
const UINT32: u32 = 7;
const UINT64: u32 = 8;
const FLOAT: u32 = 9;
const DOUBLE: u32 = 10;
const DECIMAL: u32 = 11;
const DATETIME: u32 = 12;
const TIMESPAN: u32 = 13;
const GUID: u32 = 14;
const UNIQUE_ID: u32 = 15;
const STRING: u32 = 16;
const WSZ: u32 = 17;
const BYTES: u32 = 18;
const XML_STRING: u32 = 19;
const QNAME: u32 = 20;
const XML_BUFFER: u32 = 21;
const CHAR_ARRAY: u32 = 22;
const UTF8_ARRAY: u32 = 23;
const BYTE_ARRAY: u32 = 24;
const DESCRIPTION: u32 = 25;
const STRUCT: u32 = 26;
const CUSTOM: u32 = 27;
const ENDPOINT_ADDRESS: u32 = 28;
const FAULT: u32 = 29;
const VOID: u32 = 30;
const ENUM: u32 = 31;
const DURATION: u32 = 32;
const UNION: u32 = 33;
const ANY_ATTRIBUTES: u32 = 34;

// WS_TYPE_MAPPING
const AS_ELEMENT: u32 = 1;
const AS_CONTENT: u32 = 3;
const AS_ANY_ELEMENT: u32 = 4;

// WS_FIELD_MAPPING
const F_TYPE_ATTRIBUTE: u32 = 0;
const F_ATTRIBUTE: u32 = 1;
const F_ELEMENT: u32 = 2;
const F_REPEATING: u32 = 3;
const F_TEXT: u32 = 4;
const F_NONE: u32 = 5;
const F_XML_ATTRIBUTE: u32 = 6;
const F_CHOICE: u32 = 7;
const F_REPEATING_CHOICE: u32 = 8;
const F_ANY_ELEMENT: u32 = 9;
const F_REPEATING_ANY: u32 = 10;
const F_ANY_CONTENT: u32 = 11;
const F_ANY_ATTRIBUTES: u32 = 12;

// WS_FIELD_OPTIONS
const POINTER: u32 = 1;
const OPTIONAL: u32 = 2;
const NILLABLE: u32 = 4;
const NILLABLE_ITEM: u32 = 8;
const OTHER_NAMESPACE: u32 = 16;

// WS_STRUCT_OPTIONS
const ABSTRACT: u32 = 1;
const IGNORE_TRAILING: u32 = 2;
const IGNORE_ATTRIBUTES: u32 = 4;

// WS_READ_OPTION
const READ_REQUIRED_VALUE: u32 = 1;
pub const READ_REQUIRED_POINTER: u32 = 2;
pub const READ_OPTIONAL_POINTER: u32 = 3;
const READ_NILLABLE_POINTER: u32 = 4;
const READ_NILLABLE_VALUE: u32 = 5;
// WS_WRITE_OPTION
const WRITE_REQUIRED_VALUE: u32 = 1;
const WRITE_REQUIRED_POINTER: u32 = 2;
const WRITE_NILLABLE_VALUE: u32 = 3;
const WRITE_NILLABLE_POINTER: u32 = 4;

fn show(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}
/// Typen, deren Wert selbst ein Zeiger ist
fn is_pointer(ty: u32) -> bool {
    matches!(ty, WSZ | XML_BUFFER)
}
fn is_array(ty: u32) -> bool {
    matches!(ty, CHAR_ARRAY | UTF8_ARRAY | BYTE_ARRAY)
}

/// WS_FIELD_DESCRIPTION
pub struct Field {
    mapping: u32,
    local: Option<Vec<u8>>,
    ns: Vec<u8>,
    pub ty: u32,
    pub desc: usize,
    pub offset: usize,
    pub options: u32,
    default: Option<(usize, usize)>,
    pub count_offset: usize,
    item_local: Option<Vec<u8>>,
    item_ns: Vec<u8>,
    range: (usize, usize),
}
impl Field {
    /// # Safety
    /// `p` zeigt auf eine WS_FIELD_DESCRIPTION.
    pub unsafe fn at(p: usize) -> Field {
        let mut l = Look(p);
        let mapping = l.num();
        let (local, ns) = (xml_string(l.ptr()), xml_string(l.ptr()).unwrap_or_default());
        let (ty, desc) = (l.num(), l.ptr());
        let (offset, options) = (l.num::<u32>() as usize, l.num());
        let default = l.ptr();
        let default = (default != 0).then(|| {
            let mut d = Look(default);
            (d.ptr(), d.num::<u32>() as usize)
        });
        let count_offset = l.num::<u32>() as usize;
        let (item_local, item_ns) = (xml_string(l.ptr()), xml_string(l.ptr()).unwrap_or_default());
        let range = l.ptr();
        let range = if range == 0 {
            (0, usize::MAX)
        } else {
            let mut r = Look(range);
            (r.num::<u32>() as usize, r.num::<u32>() as usize)
        };
        Field { mapping, local, ns, ty, desc, offset, options, default, count_offset, item_local, item_ns, range }
    }
    fn has(&self, o: u32) -> bool {
        self.options & o != 0
    }
    /// Platz des Feldes in der Struktur; bei Listen steht dort der Zeiger auf sie
    pub unsafe fn size(&self) -> Res<usize> {
        let list = matches!(self.mapping, F_REPEATING | F_REPEATING_CHOICE | F_REPEATING_ANY);
        if self.has(POINTER) || is_array(self.ty) || (list && self.ty != VOID) {
            return Ok(ptr_size());
        }
        Ok(size_of_type(self.ty, self.desc)?)
    }
    fn is_attribute(&self) -> bool {
        matches!(self.mapping, F_TYPE_ATTRIBUTE | F_ATTRIBUTE | F_XML_ATTRIBUTE | F_ANY_ATTRIBUTES)
    }
    /// Auf fehlende XML-Teile hin: Vorgabewert, sonst Nullen
    unsafe fn put_default(&self, base: usize) -> Res<()> {
        let n = self.size()?;
        let at = base + self.offset;
        if n == 0 {
            return Ok(());
        }
        std::ptr::write_bytes(at as *mut u8, 0, n);
        match self.default {
            Some((v, len)) if v != 0 && !self.has(POINTER) => std::ptr::copy_nonoverlapping(v as *const u8, at as *mut u8, len.min(n)),
            _ => {}
        }
        if matches!(self.mapping, F_REPEATING | F_REPEATING_CHOICE | F_REPEATING_ANY) || is_array(self.ty) {
            ((base + self.count_offset) as *mut u32).write_unaligned(0);
        }
        Ok(())
    }
}
/// WS_STRUCT_DESCRIPTION
pub struct Struct {
    pub fields: Vec<usize>,
    name: Option<Vec<u8>>,
    ns: Vec<u8>,
    subs: Vec<usize>,
    options: u32,
}
unsafe fn pointers(p: usize, n: usize) -> Vec<usize> {
    let n = if p == 0 { 0 } else { n };
    (0..n).map(|i| get_ptr((p + i * ptr_size()) as *const u8)).collect()
}
impl Struct {
    /// # Safety
    /// `p` zeigt auf eine WS_STRUCT_DESCRIPTION.
    pub unsafe fn at(p: usize) -> Res<Struct> {
        if p == 0 {
            return fault(E_INVALIDARG, "A struct description is missing.");
        }
        let mut l = Look(p);
        let (_size, _align) = (l.num::<u32>(), l.num::<u32>());
        let fields = pointers(l.ptr(), l.num::<u32>() as usize);
        let (name, ns) = (xml_string(l.ptr()), xml_string(l.ptr()).unwrap_or_default());
        l.ptr(); // Elterntyp
        let subs = pointers(l.ptr(), l.num::<u32>() as usize);
        Ok(Struct { fields, name, ns, subs, options: l.num() })
    }
}
/// WS_UNION_DESCRIPTION
struct Union {
    size: usize,
    /// Wert der Auswahl und Beschreibung des Feldes
    fields: Vec<(i32, Field)>,
    selector: usize,
    none: i32,
}
impl Union {
    unsafe fn at(p: usize) -> Res<Union> {
        if p == 0 {
            return fault(E_INVALIDARG, "A union description is missing.");
        }
        let mut l = Look(p);
        let (size, _align) = (l.num::<u32>() as usize, l.num::<u32>());
        let list = pointers(l.ptr(), l.num::<u32>() as usize);
        let fields = list.into_iter().map(|f| {
            let mut l = Look(f);
            let v = l.num();
            (v, Field::at(l.0.next_multiple_of(ptr_size())))
        });
        Ok(Union { size, fields: fields.collect(), selector: l.num::<u32>() as usize, none: l.num() })
    }
}
/// Größe eines Werts im Speicher des Programms
///
/// # Safety
/// `desc` passt zum Typ.
pub unsafe fn size_of_type(ty: u32, desc: usize) -> Res<usize> {
    let ps = ptr_size();
    let described = || if desc == 0 { fault(E_INVALIDARG, "A type description is missing.") } else { Ok(Look(desc).num::<u32>() as usize) };
    Ok(match ty {
        INT8 | UINT8 => 1,
        INT16 | UINT16 => 2,
        BOOL | INT32 | UINT32 | FLOAT | ENUM => 4,
        INT64 | UINT64 | DOUBLE | TIMESPAN => 8,
        DECIMAL | DATETIME | GUID => 16,
        UNIQUE_ID => 2 * ps + 16,
        STRING | BYTES | ANY_ATTRIBUTES => 2 * ps,
        WSZ | XML_BUFFER | CHAR_ARRAY | UTF8_ARRAY | BYTE_ARRAY | DESCRIPTION => ps,
        XML_STRING => 4 * ps,
        QNAME => 8 * ps,
        ENDPOINT_ADDRESS => 5 * ps,
        FAULT => 8 * ps,
        DURATION => 36,
        STRUCT | CUSTOM | UNION => described()?,
        VOID if desc == 0 => 0,
        VOID => described()?,
        _ => return fault(E_INVALIDARG, "Unknown type."),
    })
}

// ---- Lesen --------------------------------------------------------------------------------------------------

fn is_nil(e: &Element) -> bool {
    e.attributes.iter().any(|a| !a.declares && &*a.local == b"nil" && *a.ns == *XSI && matches!(&*a.value, b"true" | b"1"))
}
fn in_range<T: PartialOrd + Copy>(v: T, desc: usize) -> Res<T> {
    if desc != 0 {
        // SAFETY: Beschreibungen der Zahlentypen sind kleinster und größter Wert hintereinander
        let (min, max) = unsafe { ((desc as *const T).read_unaligned(), (desc as *const T).add(1).read_unaligned()) };
        if v < min || v > max {
            return bad("A value is outside of the allowed range.");
        }
    }
    Ok(v)
}
/// Längengrenzen der Text- und Bytetypen
fn check_length(n: usize, desc: usize) -> Res<()> {
    in_range(n as u32, desc).map(|_| ())
}
/// Text eines einfachen Typs in den Speicher des Programms schreiben
unsafe fn read_simple(r: &Reader, text: &[u8], ty: u32, desc: usize, h: &mut Heap, at: usize) -> Res<()> {
    let s = std::str::from_utf8(text).unwrap_or("");
    let t = s.trim_matches([' ', '\t', '\r', '\n']);
    let wrong = || bad::<()>(format!("'{}' is not a valid value of this type.", t.chars().take(60).collect::<String>()));
    macro_rules! whole {
        ($t:ty) => {{
            // Eine Zahl, die nur zu groß ist, ist ein eigener Fehler
            match t.strip_prefix('+').unwrap_or(t).parse::<$t>() {
                Ok(v) => {
                    Put(at).num(in_range(v, desc)?);
                }
                Err(_) if !t.is_empty() && t.trim_start_matches(['+', '-']).bytes().all(|c| c.is_ascii_digit()) => {
                    return fault(NUMERIC_OVERFLOW, format!("The number '{t}' is too large."));
                }
                Err(_) => return wrong(),
            }
        }};
    }
    match ty {
        BOOL => match t {
            "true" | "1" => _ = Put(at).num(1u32),
            "false" | "0" => _ = Put(at).num(0u32),
            _ => return wrong(),
        },
        INT8 => whole!(i8),
        INT16 => whole!(i16),
        INT32 => whole!(i32),
        INT64 => whole!(i64),
        UINT8 => whole!(u8),
        UINT16 => whole!(u16),
        UINT32 => whole!(u32),
        UINT64 => whole!(u64),
        FLOAT => match values::float(t) {
            Some(v) => _ = Put(at).num(in_range(v as f32, desc)?),
            None => return wrong(),
        },
        DOUBLE => match values::float(t) {
            Some(v) => _ = Put(at).num(in_range(v, desc)?),
            None => return wrong(),
        },
        DECIMAL => match values::decimal(t) {
            Some(v) => std::ptr::copy_nonoverlapping(v.as_ptr(), at as *mut u8, 16),
            None => return wrong(),
        },
        DATETIME => match values::datetime(t) {
            Some((ticks, format)) => _ = Put(at).num(ticks).num(format),
            None => return wrong(),
        },
        TIMESPAN => match values::timespan(t) {
            Some(v) => _ = Put(at).num(in_range(v, desc)?),
            None => return wrong(),
        },
        DURATION => match values::duration(t) {
            Some(v) => _ = Put(at).num(v),
            None => return wrong(),
        },
        GUID => match values::guid(t) {
            Some(v) => std::ptr::copy_nonoverlapping(v.as_ptr(), at as *mut u8, 16),
            None => return wrong(),
        },
        UNIQUE_ID => {
            let g = t.strip_prefix("urn:uuid:").and_then(values::guid);
            let uri = if g.is_some() { (0, 0) } else { h.copy_text(t)? };
            Put(at).sized(uri);
            let g = g.unwrap_or_default();
            std::ptr::copy_nonoverlapping(g.as_ptr(), (at + 2 * ptr_size()) as *mut u8, 16);
        }
        STRING | WSZ => {
            let u: Vec<u16> = s.encode_utf16().collect();
            check_length(u.len(), desc)?;
            let p = h.copy_units(&u)?;
            if ty == STRING {
                Put(at).sized(p);
            } else if u.contains(&0) {
                return bad("The string contains a zero character.");
            } else {
                Put(at).ptr(p.0);
            }
        }
        XML_STRING => {
            check_length(text.len(), desc)?;
            Put(at).xml(h.copy(text)?);
        }
        BYTES => {
            let b = values::base64(text)?;
            check_length(b.len(), desc)?;
            Put(at).sized(h.copy(&b)?);
        }
        QNAME => {
            let (p, l) = t.split_once(':').unwrap_or(("", t));
            if l.is_empty() {
                return wrong();
            }
            let ns = r.lookup(p.as_bytes())?;
            Put(at).xml(h.copy(l.as_bytes())?).xml(h.copy(&ns)?);
        }
        ENUM => {
            if desc == 0 {
                return fault(E_INVALIDARG, "An enum description is missing.");
            }
            match enum_values(desc).into_iter().find(|v| v.1 == t.as_bytes()) {
                Some((v, _)) => _ = Put(at).num(v),
                None => return wrong(),
            }
        }
        _ => return fault(E_INVALIDARG, "This type cannot be read from text."),
    }
    Ok(())
}
unsafe fn enum_values(desc: usize) -> Vec<(i32, Vec<u8>)> {
    let mut l = Look(desc);
    let (list, n) = (l.ptr(), l.num::<u32>() as usize);
    let mut v = Look(list);
    (0..n)
        .map(|_| {
            v.align(ptr_size());
            (v.num(), xml_string(v.ptr()).unwrap_or_default())
        })
        .collect()
}
/// Vor dem Inhalt eines Elements stehen; bei Attributen und reinem Inhalt ist nichts zu tun
fn enter(r: &mut Reader, map: u32) -> Res<()> {
    if map == AS_ELEMENT {
        r.start_element()
    } else {
        Ok(())
    }
}
fn leave(r: &mut Reader, map: u32) -> Res<()> {
    if map == AS_ELEMENT {
        r.end_element()
    } else {
        Ok(())
    }
}
/// Beschreibung, die zu xsi:type passt (oder die gegebene)
unsafe fn actual_struct(r: &Reader, desc: usize) -> Res<usize> {
    let d = Struct::at(desc)?;
    let e = r.element().ok();
    let ty = e.as_ref().and_then(|e| e.attributes.iter().find(|a| !a.declares && &*a.local == b"type" && *a.ns == *XSI));
    let first = d.fields.first().map(|f| Field::at(*f).mapping);
    let Some(ty) = ty.filter(|_| first == Some(F_TYPE_ATTRIBUTE)) else {
        return if d.options & ABSTRACT != 0 { bad("An abstract type needs an xsi:type attribute.") } else { Ok(desc) };
    };
    let text = show(&ty.value);
    let (prefix, local) = text.trim().split_once(':').unwrap_or(("", text.trim()));
    let ns = r.lookup(prefix.as_bytes())?;
    unsafe fn search(desc: usize, local: &[u8], ns: &[u8]) -> Res<Option<usize>> {
        let d = Struct::at(desc)?;
        if d.name.as_deref() == Some(local) && d.ns == ns {
            return Ok(Some(desc));
        }
        for s in d.subs {
            if let Some(f) = search(s, local, ns)? {
                return Ok(Some(f));
            }
        }
        Ok(None)
    }
    match search(desc, local.as_bytes(), &ns)? {
        Some(d) => Ok(d),
        None => bad(format!("The type '{text}' is not known here.")),
    }
}
/// Einen Wert lesen; `at` hat Platz dafür (bei Strukturen nach [`actual_struct`])
unsafe fn read_value(r: &mut Reader, map: u32, ty: u32, desc: usize, h: &mut Heap, at: usize) -> Res<()> {
    match ty {
        STRUCT => {
            let desc = if map == AS_ELEMENT { actual_struct(r, desc)? } else { desc };
            return read_struct(r, map, desc, h, at);
        }
        XML_BUFFER => {
            let xml = if map == AS_CONTENT { r.take_content()? } else { r.take_buffer()? };
            put_ptr(at as *mut u8, h.buffer(xml)?);
            return Ok(());
        }
        CUSTOM => {
            let mut l = Look(desc);
            let (size, _align, read) = (l.num::<u32>(), l.num::<u32>(), l.ptr());
            l.ptr();
            let data = l.ptr();
            let a = [r as *mut Reader as usize, map as usize, data, h as *mut Heap as usize, at, size as usize, 0];
            let hr = wow::call_app(read, &a) as i32;
            return if hr < 0 { fault(hr, "A custom type could not be read.") } else { Ok(()) };
        }
        VOID => return if map == AS_CONTENT { r.take_content().map(|_| ()) } else { r.skip() },
        ENDPOINT_ADDRESS => return read_address(r, h, at),
        FAULT => {
            let xml = r.take_buffer()?;
            let p = fault_struct(&xml, h)?;
            std::ptr::copy_nonoverlapping(p as *const u8, at as *mut u8, 8 * ptr_size());
            return Ok(());
        }
        UNION | ANY_ATTRIBUTES | DESCRIPTION | CHAR_ARRAY | UTF8_ARRAY | BYTE_ARRAY => {
            return fault(E_INVALIDARG, "This type can only be used inside of a structure.");
        }
        _ => {}
    }
    enter(r, map)?;
    if ty == BYTES && matches!(r.current(), Node::Bytes(_) | Node::Start | Node::End) {
        let b = r.all_bytes()?; // Kodierung RAW
        Put(at).sized(h.copy(&b)?);
        return Ok(());
    }
    let text = r.text()?;
    read_simple(r, &text, ty, desc, h, at)?;
    leave(r, map)
}
/// Wert auf dem WS_HEAP anlegen und lesen
unsafe fn read_new(r: &mut Reader, map: u32, ty: u32, desc: usize, h: &mut Heap) -> Res<usize> {
    let desc = if ty == STRUCT && map == AS_ELEMENT { actual_struct(r, desc)? } else { desc };
    let p = h.alloc(size_of_type(ty, desc)?)?;
    read_value(r, map, ty, desc, h, p)?;
    Ok(p)
}
/// Zeichen- und Bytefolgen, die aus Zeiger und getrennter Länge bestehen
unsafe fn read_array(text: &[u8], f: &Field, h: &mut Heap, base: usize) -> Res<()> {
    let (p, n) = match f.ty {
        CHAR_ARRAY => h.copy_text(&show(text))?,
        UTF8_ARRAY => h.copy(text)?,
        _ => h.copy(&values::base64(text)?)?,
    };
    check_length(n, f.desc)?;
    put_ptr((base + f.offset) as *mut u8, p);
    ((base + f.count_offset) as *mut u32).write_unaligned(n as u32);
    Ok(())
}
/// Feld aus dem Element, Attribut oder Text an dieser Stelle füllen
unsafe fn read_field(r: &mut Reader, map: u32, f: &Field, h: &mut Heap, base: usize) -> Res<()> {
    let at = base + f.offset;
    if map == AS_ELEMENT && f.has(NILLABLE) && is_nil(&*r.element()?) {
        std::ptr::write_bytes(at as *mut u8, 0, f.size()?);
        if is_array(f.ty) {
            ((base + f.count_offset) as *mut u32).write_unaligned(0);
        }
        return r.skip();
    }
    if is_array(f.ty) {
        enter(r, map)?;
        let text = r.text()?;
        read_array(&text, f, h, base)?;
        return leave(r, map);
    }
    if f.has(POINTER) && !is_pointer(f.ty) && f.ty != VOID {
        let p = read_new(r, map, f.ty, f.desc, h)?;
        put_ptr(at as *mut u8, p);
        return Ok(());
    }
    read_value(r, map, f.ty, f.desc, h, at)
}
unsafe fn read_struct(r: &mut Reader, map: u32, desc: usize, h: &mut Heap, base: usize) -> Res<()> {
    let d = Struct::at(desc)?;
    let fields: Vec<Field> = d.fields.iter().map(|f| Field::at(*f)).collect();
    let (attributes, content): (Vec<Field>, Vec<Field>) = fields.into_iter().partition(Field::is_attribute);
    if map == AS_ELEMENT || map == AS_ANY_ELEMENT {
        let e = r.element()?;
        let mut used = vec![false; e.attributes.len()];
        for f in &attributes {
            let at = base + f.offset;
            match f.mapping {
                F_TYPE_ATTRIBUTE => put_ptr(at as *mut u8, desc),
                F_ANY_ATTRIBUTES => {
                    let fits = |ns: &[u8]| f.ns.is_empty() || (ns == f.ns) != f.has(OTHER_NAMESPACE);
                    let rest: Vec<usize> =
                        (0..used.len()).filter(|i| !used[*i] && !e.attributes[*i].declares && fits(&e.attributes[*i].ns)).collect();
                    rest.iter().for_each(|i| used[*i] = true);
                    if f.ty != VOID {
                        read_any_attributes(&e, &rest, h, at)?;
                    }
                }
                _ => {
                    let ns = if f.mapping == F_XML_ATTRIBUTE { XML_NS } else { &f.ns };
                    let i = e.attributes.iter().position(|a| !a.declares && Some(&*a.local) == f.local.as_deref() && *a.ns == *ns);
                    match i {
                        Some(i) => {
                            used[i] = true;
                            if f.ty != VOID {
                                r.start_attribute(i)?;
                                read_field(r, 2, f, h, base)?;
                                r.end_attribute()?;
                            }
                        }
                        None if f.has(OPTIONAL) => f.put_default(base)?,
                        None => return bad(format!("The attribute '{}' is missing.", show(f.local.as_deref().unwrap_or(b"")))),
                    }
                }
            }
        }
        let left = e.attributes.iter().zip(&used).find(|(a, u)| !a.declares && !**u && *a.ns != *XSI);
        if let Some((a, _)) = left.filter(|_| d.options & IGNORE_ATTRIBUTES == 0) {
            return bad(format!("The attribute '{}' was not expected.", show(&a.local)));
        }
        r.start_element()?;
    }
    for f in &content {
        read_content(r, f, h, base)?;
    }
    if map == AS_ELEMENT || map == AS_ANY_ELEMENT {
        if d.options & IGNORE_TRAILING != 0 {
            while !matches!(r.current(), Node::EndElement | Node::End) {
                r.skip()?;
            }
        }
        r.end_element()?;
    }
    Ok(())
}
unsafe fn read_any_attributes(e: &Element, which: &[usize], h: &mut Heap, at: usize) -> Res<()> {
    let ps = ptr_size();
    let list = h.alloc(which.len() * 9 * ps)?;
    for (n, i) in which.iter().enumerate() {
        let a = &e.attributes[*i];
        let value = h.alloc(5 * ps)?;
        Put(value).num(1u32).xml(h.copy(&a.value)?); // WS_XML_UTF8_TEXT
        Put(list + n * 9 * ps).xml(h.copy(&a.local)?).xml(h.copy(&a.ns)?).ptr(value);
    }
    Put(at).ptr(list).num(which.len() as u32);
    Ok(())
}
/// Steht hier ein Element mit dem Namen des Feldes?
fn matches_field(r: &mut Reader, local: Option<&[u8]>, ns: &[u8]) -> Res<bool> {
    match local {
        Some(l) => r.to_element(Some(l), Some(ns)),
        None => r.to_element(None, None),
    }
}
/// Feld einer Auswahl, dessen Element hier steht
fn choice<'a>(r: &mut Reader, u: &'a Union) -> Res<Option<&'a (i32, Field)>> {
    if !r.to_element(None, None)? {
        return Ok(None);
    }
    let e = r.element()?;
    let named = u.fields.iter().find(|f| f.1.mapping != F_ANY_ELEMENT && f.1.local.as_deref() == Some(&*e.local) && f.1.ns == *e.ns);
    Ok(named.or_else(|| u.fields.iter().find(|f| f.1.mapping == F_ANY_ELEMENT)))
}
unsafe fn read_choice(r: &mut Reader, u: &Union, h: &mut Heap, base: usize) -> Res<bool> {
    let Some((value, f)) = choice(r, u)? else { return Ok(false) };
    ((base + u.selector) as *mut i32).write_unaligned(*value);
    if f.mapping == F_ELEMENT {
        read_field(r, AS_ELEMENT, f, h, base)?
    } else {
        read_content(r, f, h, base)?
    }
    Ok(true)
}
unsafe fn read_content(r: &mut Reader, f: &Field, h: &mut Heap, base: usize) -> Res<()> {
    let at = base + f.offset;
    match f.mapping {
        F_NONE => f.put_default(base),
        F_TEXT => read_field(r, AS_CONTENT, f, h, base),
        F_ANY_CONTENT => {
            let xml = r.take_content()?;
            if f.ty != VOID {
                put_ptr(at as *mut u8, h.buffer(xml)?);
            }
            Ok(())
        }
        F_ELEMENT | F_ANY_ELEMENT => {
            let local = f.local.as_deref().filter(|_| f.mapping == F_ELEMENT);
            if !matches_field(r, local, &f.ns)? {
                if f.has(OPTIONAL) {
                    return f.put_default(base);
                }
                return bad(format!("The element '{}' was expected.", show(local.unwrap_or(b"*"))));
            }
            if f.ty == VOID {
                return r.skip();
            }
            read_field(r, AS_ELEMENT, f, h, base)
        }
        F_CHOICE => {
            let u = Union::at(f.desc)?;
            let to = if f.has(POINTER) { h.alloc(u.size)? } else { at };
            if read_choice(r, &u, h, to)? {
                if f.has(POINTER) {
                    put_ptr(at as *mut u8, to);
                }
                return Ok(());
            }
            if !f.has(OPTIONAL) {
                return bad("One of several elements was expected.");
            }
            if f.has(POINTER) {
                put_ptr(at as *mut u8, 0);
            } else {
                ((at + u.selector) as *mut i32).write_unaligned(u.none);
            }
            Ok(())
        }
        F_REPEATING | F_REPEATING_CHOICE | F_REPEATING_ANY => {
            let wrapped = f.mapping != F_REPEATING_ANY && f.local.is_some();
            if wrapped {
                if !matches_field(r, f.local.as_deref(), &f.ns)? {
                    if f.has(OPTIONAL) || f.range.0 == 0 {
                        return f.put_default(base);
                    }
                    return bad(format!("The element '{}' was expected.", show(f.local.as_deref().unwrap_or(b""))));
                }
                if f.has(NILLABLE) && is_nil(&*r.element()?) {
                    f.put_default(base)?;
                    return r.skip();
                }
                r.start_element()?;
            }
            read_items(r, f, h, base)?;
            if wrapped {
                r.end_element()
            } else {
                Ok(())
            }
        }
        _ => fault(E_INVALIDARG, "Unknown field mapping."),
    }
}
unsafe fn read_items(r: &mut Reader, f: &Field, h: &mut Heap, base: usize) -> Res<()> {
    let ps = ptr_size();
    let u = if f.mapping == F_REPEATING_CHOICE { Some(Union::at(f.desc)?) } else { None };
    let through = f.has(POINTER) && !is_pointer(f.ty);
    let size = if through { ps } else { size_of_type(f.ty, f.desc)? };
    let local = f.item_local.as_deref().filter(|_| f.mapping == F_REPEATING);
    let mut all: Vec<u8> = Vec::new();
    let mut n = 0;
    while n < f.range.1 && r.to_element(None, None)? {
        // Jeder Eintrag entsteht für sich, denn die Liste wächst noch
        let mut one = vec![0u128; size.div_ceil(16).max(1)];
        let p = one.as_mut_ptr() as usize;
        if let Some(u) = &u {
            let to = if through { h.alloc(u.size)? } else { p };
            if !read_choice(r, u, h, to)? {
                break;
            }
            if through {
                put_ptr(p as *mut u8, to);
            }
        } else {
            if !matches_field(r, local, &f.item_ns)? {
                break;
            }
            if f.ty == VOID {
                r.skip()?;
                n += 1;
                continue;
            }
            if f.has(NILLABLE_ITEM) && is_nil(&*r.element()?) {
                r.skip()?;
            } else if through {
                let v = read_new(r, AS_ELEMENT, f.ty, f.desc, h)?;
                put_ptr(p as *mut u8, v);
            } else {
                read_value(r, AS_ELEMENT, f.ty, f.desc, h, p)?;
            }
        }
        all.extend_from_slice(std::slice::from_raw_parts(p as *const u8, size));
        n += 1;
    }
    if n < f.range.0 {
        return bad("There are too few elements.");
    }
    if f.ty != VOID {
        put_ptr((base + f.offset) as *mut u8, if n == 0 { 0 } else { h.copy(&all)?.0 });
        ((base + f.count_offset) as *mut u32).write_unaligned(n as u32);
    }
    Ok(())
}
/// WS_ENDPOINT_ADDRESS; außer der Adresse selbst wird nichts übernommen
unsafe fn read_address(r: &mut Reader, h: &mut Heap, at: usize) -> Res<()> {
    r.start_element()?;
    if !r.to_element(Some(b"Address"), None)? {
        return bad("The element 'Address' was expected.");
    }
    r.start_element()?;
    let url = show(&r.text()?);
    r.end_element()?;
    Put(at).sized(h.copy_text(url.trim())?).ptr(0).ptr(0).ptr(0);
    while !matches!(r.current(), Node::EndElement | Node::End) {
        r.skip()?;
    }
    r.end_element()
}
/// WsReadType und alles, was darauf aufbaut
///
/// # Safety
/// Beschreibung, WS_HEAP und Zielspeicher stammen vom Programm und passen zum Typ.
#[allow(clippy::too_many_arguments)]
pub unsafe fn read_type(r: &mut Reader, map: u32, ty: u32, desc: usize, option: u32, heap: usize, value: usize, size: u32) -> Res<()> {
    if value == 0 {
        return fault(E_INVALIDARG, "The value pointer is NULL.");
    }
    // Ohne WS_HEAP gelingt nur, was keinen Speicher braucht
    let mut none = Heap::new(0);
    let h = if heap == 0 { &mut none } else { object::<Heap>(heap)? };
    match option {
        READ_REQUIRED_VALUE | READ_NILLABLE_VALUE => {
            if is_pointer(ty) || (size as usize) < size_of_type(ty, desc)? {
                return fault(E_INVALIDARG, "The value does not fit its type.");
            }
            read_value(r, map, ty, desc, h, value)
        }
        READ_REQUIRED_POINTER..=READ_NILLABLE_POINTER => {
            if (size as usize) < ptr_size() {
                return fault(E_INVALIDARG, "The value size is too small for a pointer.");
            }
            if is_pointer(ty) {
                return read_value(r, map, ty, desc, h, value);
            }
            let p = read_new(r, map, ty, desc, h)?;
            put_ptr(value as *mut u8, p);
            Ok(())
        }
        _ => fault(E_INVALIDARG, "Unknown read option."),
    }
}
/// Ein Element nach WS_ELEMENT_DESCRIPTION lesen; ohne Namen den ganzen Inhalt an dieser Stelle
///
/// # Safety
/// Wie [`read_type`].
pub unsafe fn read_element(r: &mut Reader, element: usize, option: u32, heap: usize, value: usize, size: u32) -> Res<()> {
    if element == 0 || value == 0 {
        return fault(E_INVALIDARG, "A pointer is NULL.");
    }
    let mut l = Look(element);
    let (local, ns, ty, desc) = (xml_string(l.ptr()), xml_string(l.ptr()), l.num(), l.ptr());
    if local.is_none() && ns.is_none() {
        return read_type(r, AS_CONTENT, ty, desc, option, heap, value, size);
    }
    let found = r.to_element(local.as_deref(), ns.as_deref())?;
    let nil = found && matches!(option, READ_NILLABLE_POINTER | READ_NILLABLE_VALUE) && is_nil(&*r.element()?);
    if !found || nil {
        match option {
            READ_OPTIONAL_POINTER | READ_NILLABLE_POINTER if size as usize >= ptr_size() => put_ptr(value as *mut u8, 0),
            READ_NILLABLE_VALUE => std::ptr::write_bytes(value as *mut u8, 0, size as usize),
            _ => return bad(format!("The element '{}' was expected.", show(&local.unwrap_or_default()))),
        }
        return if nil { r.skip() } else { Ok(()) };
    }
    read_type(r, AS_ELEMENT, ty, desc, option, heap, value, size)
}

// ---- SOAP-Fehler --------------------------------------------------------------------------------------------

/// Die Kinder eines Elements der Reihe nach
fn children(r: &mut Reader, mut f: impl FnMut(&mut Reader, &Element) -> Res<()>) -> Res<()> {
    r.start_element()?;
    while r.to_element(None, None)? {
        let e = r.element()?;
        f(r, &e)?;
    }
    r.end_element()
}
fn element_text(r: &mut Reader) -> Res<Vec<u8>> {
    r.start_element()?;
    let t = r.text()?;
    while !matches!(r.current(), Node::EndElement | Node::End) {
        r.skip()?;
    }
    r.end_element()?;
    Ok(t)
}
#[derive(Default)]
struct FaultParts {
    /// Name und Namensraum, äußerer Code zuerst
    codes: Vec<(Vec<u8>, Vec<u8>)>,
    reasons: Vec<(String, String)>,
    actor: Option<String>,
    node: Option<String>,
    detail: Option<Vec<u8>>,
}
fn parse_fault(xml: &[u8]) -> Res<FaultParts> {
    let mut p = FaultParts::default();
    let mut r = Reader::from_buffer(xml);
    r.skip_space()?;
    fn qname(r: &mut Reader) -> Res<(Vec<u8>, Vec<u8>)> {
        r.start_element()?;
        let t = r.text()?;
        let t = t.trim_ascii();
        let (prefix, local) = t.iter().position(|c| *c == b':').map_or((&b""[..], t), |i| (&t[..i], &t[i + 1..]));
        // Manche Server schicken einen Code ohne gültigen Präfix; der Name allein hilft trotzdem
        let ns = r.lookup(prefix).map(|n| n.to_vec()).unwrap_or_default();
        let v = (local.to_vec(), ns);
        r.end_element()?;
        Ok(v)
    }
    fn code(r: &mut Reader, all: &mut Vec<(Vec<u8>, Vec<u8>)>) -> Res<()> {
        children(r, |r, e| match &*e.local {
            b"Value" => {
                all.push(qname(r)?);
                Ok(())
            }
            b"Subcode" => code(r, all),
            _ => r.skip(),
        })
    }
    children(&mut r, |r, e| {
        match &*e.local {
            b"faultcode" => p.codes.push(qname(r)?),
            b"Code" => code(r, &mut p.codes)?,
            b"faultstring" => {
                let lang = e.attributes.iter().find(|a| &*a.local == b"lang").map(|a| show(&a.value)).unwrap_or_default();
                p.reasons.push((show(&element_text(r)?), lang));
            }
            b"Reason" => children(r, |r, e| {
                let lang = e.attributes.iter().find(|a| &*a.local == b"lang").map(|a| show(&a.value)).unwrap_or_default();
                p.reasons.push((show(&element_text(r)?), lang));
                Ok(())
            })?,
            b"faultactor" | b"Role" => p.actor = Some(show(&element_text(r)?)),
            b"Node" => p.node = Some(show(&element_text(r)?)),
            b"detail" | b"Detail" => p.detail = Some(r.take_buffer()?),
            _ => r.skip()?,
        }
        Ok(())
    })?;
    Ok(p)
}
/// Text im Element, aus dem `xml` besteht
pub fn text_of(xml: &[u8]) -> Res<Vec<u8>> {
    let mut r = Reader::from_buffer(xml);
    r.skip_space()?;
    element_text(&mut r)
}
/// WS_FAULT auf dem Speicher `h` anlegen
pub fn fault_struct(xml: &[u8], h: &mut Heap) -> Res<usize> {
    let p = parse_fault(xml)?;
    let ps = ptr_size();
    let mut code = 0;
    for (local, ns) in p.codes.iter().rev() {
        let c = h.alloc(9 * ps)?;
        // SAFETY: WS_FAULT_CODE ist ein WS_XML_QNAME (acht Zeiger groß) und ein Zeiger
        unsafe { Put(c).xml(h.copy(local)?).xml(h.copy(ns)?).ptr(code) };
        code = c;
    }
    let reasons = h.alloc(p.reasons.len() * 4 * ps)?;
    for (i, (text, lang)) in p.reasons.iter().enumerate() {
        // SAFETY: WS_FAULT_REASON sind zwei WS_STRING, zusammen vier Zeiger groß
        unsafe { Put(reasons + i * 4 * ps).sized(h.copy_text(text)?).sized(h.copy_text(lang)?) };
    }
    let mut string = |s: &Option<String>| s.as_ref().map_or(Ok((0, 0)), |s| h.copy_text(s));
    let (actor, node) = (string(&p.actor)?, string(&p.node)?);
    let detail = match p.detail {
        Some(d) => h.buffer(d)?,
        None => 0,
    };
    let f = h.alloc(8 * ps)?;
    // SAFETY: WS_FAULT ist acht Zeiger groß
    unsafe { Put(f).ptr(code).ptr(reasons).num(p.reasons.len() as u32).sized(actor).sized(node).ptr(detail) };
    Ok(f)
}
pub fn fault_detail(xml: &[u8]) -> Res<Option<Vec<u8>>> {
    Ok(parse_fault(xml)?.detail)
}
/// Begründung des Servers für das Fehlerobjekt
pub fn fault_reason(xml: &[u8]) -> String {
    parse_fault(xml).ok().and_then(|p| p.reasons.into_iter().next()).map(|r| r.0).unwrap_or_default()
}

// ---- Schreiben ----------------------------------------------------------------------------------------------

unsafe fn write_simple(w: &mut Writer, ty: u32, desc: usize, at: usize) -> Res<()> {
    let mut l = Look(at);
    let text = match ty {
        BOOL => String::from(if l.num::<u32>() != 0 { "true" } else { "false" }),
        INT8 => in_range(l.num::<i8>(), desc)?.to_string(),
        INT16 => in_range(l.num::<i16>(), desc)?.to_string(),
        INT32 => in_range(l.num::<i32>(), desc)?.to_string(),
        INT64 => in_range(l.num::<i64>(), desc)?.to_string(),
        UINT8 => in_range(l.num::<u8>(), desc)?.to_string(),
        UINT16 => in_range(l.num::<u16>(), desc)?.to_string(),
        UINT32 => in_range(l.num::<u32>(), desc)?.to_string(),
        UINT64 => in_range(l.num::<u64>(), desc)?.to_string(),
        FLOAT => values::float_text(in_range(l.num::<f32>(), desc)?),
        DOUBLE => values::float_text(in_range(l.num::<f64>(), desc)?),
        DECIMAL => values::decimal_text(&(at as *const [u8; 16]).read_unaligned()),
        DATETIME => match values::datetime_text(l.num(), l.num()) {
            Some(t) => t,
            None => return bad("The date is not valid."),
        },
        TIMESPAN => values::timespan_text(in_range(l.num(), desc)?),
        DURATION => values::duration_text(&l.num()),
        GUID => values::guid_text(&(at as *const [u8; 16]).read_unaligned()),
        UNIQUE_ID => {
            let (p, n) = l.sized();
            if p == 0 || n == 0 {
                format!("urn:uuid:{}", values::guid_text(&((at + 2 * ptr_size()) as *const [u8; 16]).read_unaligned()))
            } else {
                String::from_utf16_lossy(&units(p, n))
            }
        }
        STRING | WSZ => {
            let u = if ty == STRING {
                l.string()
            } else {
                let p = l.ptr();
                let n = if p == 0 { 0 } else { (0..).take_while(|i| (p as *const u16).add(*i).read_unaligned() != 0).count() };
                units(p, n)
            };
            check_length(u.len(), desc)?;
            match String::from_utf16(&u) {
                Ok(s) => s,
                Err(_) => return bad("The text is not valid UTF-16."),
            }
        }
        XML_STRING => {
            let b = l.xml();
            check_length(b.len(), desc)?;
            return w.text(&b);
        }
        BYTES => {
            let (p, n) = l.sized();
            check_length(n, desc)?;
            return w.bytes(&bytes_at(p, n));
        }
        QNAME => {
            let (local, ns) = (l.xml(), l.xml());
            let prefix = w.prefix_for(&ns)?;
            format!("{}{}{}", show(&prefix), if prefix.is_empty() { "" } else { ":" }, show(&local))
        }
        ENUM => {
            if desc == 0 {
                return fault(E_INVALIDARG, "An enum description is missing.");
            }
            let v = l.num::<i32>();
            match enum_values(desc).into_iter().find(|e| e.0 == v) {
                Some((_, name)) => return w.text(&name),
                None => return bad(format!("{v} is not a value of the enumeration.")),
            }
        }
        _ => return fault(E_INVALIDARG, "This type cannot be written as text."),
    };
    w.text(text.as_bytes())
}
unsafe fn write_value(w: &mut Writer, map: u32, ty: u32, desc: usize, at: usize) -> Res<()> {
    match ty {
        STRUCT => write_struct(w, map, desc, at),
        XML_BUFFER => {
            let b = object::<XmlBuffer>(get_ptr(at as *const u8))?;
            let mut r = Reader::from_buffer(&b.xml);
            r.advance()?;
            if map != AS_ELEMENT {
                while r.node != Node::End {
                    r.copy_to(w)?;
                }
                return Ok(());
            }
            // Name und Namensraum gibt das Feld vor; aus dem Puffer kommen Attribute und Inhalt
            r.skip_space()?;
            let e = r.element()?;
            for a in e.attributes.iter().filter(|a| !a.declares) {
                w.attribute(None, &a.local, &a.ns, &a.value)?;
            }
            r.start_element()?;
            while r.current() != Node::EndElement {
                r.copy_to(w)?;
            }
            Ok(())
        }
        CUSTOM => {
            let mut l = Look(desc);
            let (size, _align) = (l.num::<u32>(), l.num::<u32>());
            l.ptr();
            let (write, data) = (l.ptr(), l.ptr());
            let hr = wow::call_app(write, &[w as *mut Writer as usize, map as usize, data, at, size as usize, 0]) as i32;
            if hr < 0 {
                fault(hr, "A custom type could not be written.")
            } else {
                Ok(())
            }
        }
        VOID => Ok(()),
        ENDPOINT_ADDRESS => {
            let mut l = Look(at);
            let url = String::from_utf16_lossy(&l.string());
            let ns = if desc != 0 && Look(desc).num::<u32>() == 1 { ADDRESSING_0_9 } else { ADDRESSING_1_0 };
            w.start_element(None, b"Address", ns)?;
            w.text(url.as_bytes())?;
            w.end_element()
        }
        FAULT => unsupported("Writing a fault"),
        _ => write_simple(w, ty, desc, at),
    }
}
/// Hat der Wert die Form, die „nichts“ bedeutet (NULL)?
unsafe fn value_is_nil(ty: u32, at: usize) -> bool {
    match ty {
        WSZ | XML_BUFFER | CHAR_ARRAY | UTF8_ARRAY | BYTE_ARRAY => get_ptr(at as *const u8) == 0,
        STRING | BYTES | XML_STRING => Look(at).sized() == (0, 0),
        _ => false,
    }
}
/// Attribut `xsi:nil="true"` am offenen Start-Tag
pub fn write_nil(w: &mut Writer) -> Res<()> {
    w.attribute(None, b"nil", XSI, b"true")
}
/// Soll ein Feld mit WS_FIELD_OPTIONAL wegbleiben?
unsafe fn omitted(f: &Field, at: usize) -> Res<bool> {
    if !f.has(OPTIONAL) {
        return Ok(false);
    }
    if f.has(POINTER) {
        return Ok(get_ptr(at as *const u8) == 0);
    }
    if is_array(f.ty) || matches!(f.ty, WSZ | XML_BUFFER | STRING | BYTES | XML_STRING) {
        return Ok(value_is_nil(f.ty, at));
    }
    let n = f.size()?;
    let v = std::slice::from_raw_parts(at as *const u8, n);
    Ok(match f.default {
        Some((d, len)) if d != 0 => v[..len.min(n)] == *std::slice::from_raw_parts(d as *const u8, len.min(n)),
        _ => v.iter().all(|b| *b == 0),
    })
}
/// Inhalt eines Feldes schreiben; das Element oder Attribut darum ist schon offen
unsafe fn write_field(w: &mut Writer, map: u32, f: &Field, base: usize) -> Res<()> {
    let mut at = base + f.offset;
    let through = f.has(POINTER) && !is_pointer(f.ty) && !is_array(f.ty);
    if through {
        at = get_ptr(at as *const u8);
    }
    if at == 0 || value_is_nil(f.ty, at) {
        return match () {
            _ if map == AS_ELEMENT && f.has(NILLABLE) => write_nil(w),
            _ if at == 0 || is_pointer(f.ty) => fault(E_INVALIDARG, "A required value is NULL."),
            _ => Ok(()), // leerer Text
        };
    }
    if !is_array(f.ty) {
        return write_value(w, map, f.ty, f.desc, at);
    }
    let p = get_ptr(at as *const u8);
    let n = ((base + f.count_offset) as *const u32).read_unaligned() as usize;
    check_length(n, f.desc)?;
    match f.ty {
        CHAR_ARRAY => w.text(String::from_utf16_lossy(&units(p, n)).as_bytes()),
        UTF8_ARRAY => w.text(&bytes_at(p, n)),
        _ => w.bytes(&bytes_at(p, n)),
    }
}
unsafe fn write_struct(w: &mut Writer, map: u32, desc: usize, base: usize) -> Res<()> {
    let mut d = Struct::at(desc)?;
    let first = d.fields.first().map(|f| Field::at(*f)).filter(|f| f.mapping == F_TYPE_ATTRIBUTE);
    if let (Some(f), AS_ELEMENT) = (first, map) {
        let actual = get_ptr((base + f.offset) as *const u8);
        if actual != 0 && actual != desc {
            d = Struct::at(actual)?;
            let prefix = w.prefix_for(&d.ns)?;
            let name = format!("{}{}{}", show(&prefix), if prefix.is_empty() { "" } else { ":" }, show(d.name.as_deref().unwrap_or(b"")));
            w.attribute(None, b"type", XSI, name.as_bytes())?;
        }
    }
    for f in d.fields.iter().map(|f| Field::at(*f)) {
        let at = base + f.offset;
        match f.mapping {
            F_TYPE_ATTRIBUTE | F_NONE => {}
            F_ATTRIBUTE | F_XML_ATTRIBUTE => {
                if f.ty == VOID || omitted(&f, at)? {
                    continue;
                }
                let (prefix, ns) = if f.mapping == F_XML_ATTRIBUTE { (Some(&b"xml"[..]), XML_NS) } else { (None, &f.ns[..]) };
                w.start_attribute(prefix, f.local.as_deref().unwrap_or(b""), ns, false)?;
                write_field(w, 2, &f, base)?;
                w.end_attribute()?;
            }
            F_ANY_ATTRIBUTES if f.ty != VOID => {
                let mut l = Look(at);
                let (list, n) = (l.ptr(), l.num::<u32>() as usize);
                for i in 0..n {
                    let mut l = Look(list + i * 9 * ptr_size());
                    let (local, ns, value) = (l.xml(), l.xml(), l.ptr());
                    let mut t = Look(value);
                    let text = match t.num::<u32>() {
                        1 => {
                            t.align(ptr_size());
                            t.xml()
                        }
                        2 => {
                            let (p, n) = (t.ptr(), t.num::<u32>() as usize);
                            String::from_utf16_lossy(&units(p, n / 2)).into_bytes()
                        }
                        _ => return unsupported("This kind of attribute text"),
                    };
                    w.attribute(None, &local, &ns, &text)?;
                }
            }
            F_ANY_ATTRIBUTES => {}
            _ => write_content(w, &f, base)?,
        }
    }
    Ok(())
}
unsafe fn write_choice(w: &mut Writer, u: &Union, base: usize) -> Res<bool> {
    let v = ((base + u.selector) as *const i32).read_unaligned();
    match u.fields.iter().find(|f| f.0 == v) {
        Some((_, f)) => write_content(w, f, base).map(|_| true),
        None if v == u.none => Ok(false),
        None => fault(E_INVALIDARG, "The selector of a union has an unknown value."),
    }
}
unsafe fn write_content(w: &mut Writer, f: &Field, base: usize) -> Res<()> {
    let at = base + f.offset;
    match f.mapping {
        _ if f.ty == VOID => Ok(()),
        F_TEXT => write_field(w, AS_CONTENT, f, base),
        F_ANY_CONTENT | F_ANY_ELEMENT => {
            if get_ptr(at as *const u8) == 0 && (f.has(OPTIONAL) || f.mapping == F_ANY_CONTENT) {
                return Ok(());
            }
            write_value(w, AS_ANY_ELEMENT, f.ty, f.desc, at)
        }
        F_ELEMENT => {
            if omitted(f, at)? {
                return Ok(());
            }
            w.start_element(None, f.local.as_deref().unwrap_or(b""), &f.ns)?;
            write_field(w, AS_ELEMENT, f, base)?;
            w.end_element()
        }
        F_CHOICE => {
            let u = Union::at(f.desc)?;
            let from = if f.has(POINTER) { get_ptr(at as *const u8) } else { at };
            if (from == 0 || !write_choice(w, &u, from)?) && !f.has(OPTIONAL) {
                return fault(E_INVALIDARG, "A union has no value.");
            }
            Ok(())
        }
        F_REPEATING | F_REPEATING_CHOICE | F_REPEATING_ANY => {
            let n = ((base + f.count_offset) as *const u32).read_unaligned() as usize;
            let list = get_ptr(at as *const u8);
            if n > 0 && list == 0 {
                return fault(E_INVALIDARG, "A list is NULL.");
            }
            if n < f.range.0 || n > f.range.1 {
                return bad("The number of elements is outside of the allowed range.");
            }
            let wrapped = f.mapping != F_REPEATING_ANY && f.local.is_some();
            if n == 0 && f.has(OPTIONAL) {
                return Ok(());
            }
            if wrapped {
                w.start_element(None, f.local.as_deref().unwrap_or(b""), &f.ns)?;
                if n == 0 && list == 0 && f.has(NILLABLE) {
                    write_nil(w)?;
                }
            }
            let u = if f.mapping == F_REPEATING_CHOICE { Some(Union::at(f.desc)?) } else { None };
            let through = f.has(POINTER) && !is_pointer(f.ty);
            let size = if through { ptr_size() } else { size_of_type(f.ty, f.desc)? };
            for i in 0..n {
                let slot = list + i * size;
                let one = if through { get_ptr(slot as *const u8) } else { slot };
                if let Some(u) = &u {
                    if one == 0 || !write_choice(w, u, one)? {
                        return fault(E_INVALIDARG, "A union has no value.");
                    }
                    continue;
                }
                if f.mapping == F_REPEATING_ANY {
                    write_value(w, AS_ANY_ELEMENT, f.ty, f.desc, one)?;
                    continue;
                }
                w.start_element(None, f.item_local.as_deref().unwrap_or(b""), &f.item_ns)?;
                match one == 0 || value_is_nil(f.ty, one) {
                    true if f.has(NILLABLE_ITEM) => write_nil(w)?,
                    true if one == 0 || is_pointer(f.ty) => return fault(E_INVALIDARG, "A list contains NULL."),
                    _ => write_value(w, AS_ELEMENT, f.ty, f.desc, one)?,
                }
                w.end_element()?;
            }
            if wrapped {
                w.end_element()
            } else {
                Ok(())
            }
        }
        _ => fault(E_INVALIDARG, "Unknown field mapping."),
    }
}
/// WsWriteType und alles, was darauf aufbaut
///
/// # Safety
/// Beschreibung und Wert stammen vom Programm und passen zum Typ.
pub unsafe fn write_type(w: &mut Writer, map: u32, ty: u32, desc: usize, option: u32, value: usize, size: u32) -> Res<()> {
    if value == 0 && !(ty == VOID && size == 0) {
        return fault(E_INVALIDARG, "The value pointer is NULL.");
    }
    let through = matches!(option, WRITE_REQUIRED_POINTER | WRITE_NILLABLE_POINTER);
    let need = if through { ptr_size() } else { size_of_type(ty, desc)? };
    if !(WRITE_REQUIRED_VALUE..=WRITE_NILLABLE_POINTER).contains(&option) || (size as usize) < need {
        return fault(E_INVALIDARG, "The value does not fit its type.");
    }
    let at = if through && !is_pointer(ty) { get_ptr(value as *const u8) } else { value };
    let nil = at == 0 || (value_is_nil(ty, at) && (is_pointer(ty) || option == WRITE_NILLABLE_VALUE));
    match option {
        WRITE_NILLABLE_VALUE | WRITE_NILLABLE_POINTER if nil => write_nil(w),
        _ if nil && ty != VOID => fault(E_INVALIDARG, "A required value is NULL."),
        _ => write_value(w, map, ty, desc, at),
    }
}
/// Ein Element nach WS_ELEMENT_DESCRIPTION schreiben; ohne Namen nur den Inhalt
///
/// # Safety
/// Wie [`write_type`].
pub unsafe fn write_element(w: &mut Writer, element: usize, option: u32, value: usize, size: u32) -> Res<()> {
    if element == 0 {
        return fault(E_INVALIDARG, "The description is NULL.");
    }
    let mut l = Look(element);
    let (local, ns, ty, desc) = (xml_string(l.ptr()), xml_string(l.ptr()), l.num(), l.ptr());
    let Some(local) = local else { return write_type(w, AS_CONTENT, ty, desc, option, value, size) };
    w.start_element(None, &local, &ns.unwrap_or_default())?;
    write_type(w, AS_ELEMENT, ty, desc, option, value, size)?;
    w.end_element()
}

// ---- Funktionen ---------------------------------------------------------------------------------------------

unsafe extern "win64" fn WsReadType(
    reader: usize,
    map: u32,
    ty: u32,
    desc: usize,
    option: u32,
    heap: usize,
    value: usize,
    size: u32,
    error: usize,
) -> i32 {
    answer(error, reader::of(reader).and_then(|r| read_type(r, map, ty, desc, option, heap, value, size)).map(|_| 0))
}
unsafe extern "win64" fn WsReadElement(
    reader: usize,
    element: usize,
    option: u32,
    heap: usize,
    value: usize,
    size: u32,
    error: usize,
) -> i32 {
    answer(error, reader::of(reader).and_then(|r| read_element(r, element, option, heap, value, size)).map(|_| 0))
}
unsafe extern "win64" fn WsWriteType(
    writer: usize,
    map: u32,
    ty: u32,
    desc: usize,
    option: u32,
    value: usize,
    size: u32,
    error: usize,
) -> i32 {
    answer(error, writer::of(writer).and_then(|w| write_type(w, map, ty, desc, option, value, size)).map(|_| 0))
}
unsafe extern "win64" fn WsWriteElement(writer: usize, element: usize, option: u32, value: usize, size: u32, error: usize) -> i32 {
    answer(error, writer::of(writer).and_then(|w| write_element(w, element, option, value, size)).map(|_| 0))
}
/// Eigenständiger Leser über `xml` für Funktionen, deren Rückrufe einen WS_XML_READER sehen
pub fn reader_over(xml: &[u8]) -> Box<ReaderObject> {
    Box::new(ReaderObject::with(Reader::from_buffer(xml)))
}

pub fn exports() -> super::super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![WsReadElement, WsReadType, WsWriteElement, WsWriteType]
}
