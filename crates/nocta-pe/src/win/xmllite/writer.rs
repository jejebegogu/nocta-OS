//! XML schreiben (IXmlWriter). Quelle: Microsoft-Dokumentation zu XmlLite („IXmlWriter Methods“, „IXmlWriter Properties“).

use super::*;

const WR_E_NONWHITESPACE: i32 = hr(0xC00C_EF01);
const WR_E_NSPREFIXDECLARED: i32 = hr(0xC00C_EF02);
const WR_E_NSPREFIXWITHEMPTYNSURI: i32 = hr(0xC00C_EF03);
const WR_E_DUPLICATEATTRIBUTE: i32 = hr(0xC00C_EF04);
const WR_E_XMLNSPREFIXDECLARATION: i32 = hr(0xC00C_EF05);
const WR_E_XMLPREFIXDECLARATION: i32 = hr(0xC00C_EF06);
const WR_E_NAMESPACEUNDECLARED: i32 = hr(0xC00C_EF09);
const WR_E_INVALIDACTION: i32 = hr(0xC00C_EF0B);
const WR_E_INVALIDSURROGATEPAIR: i32 = hr(0xC00C_EF0C);
/// {7279FC88-709D-4095-B63D-69FE4B0D9030}
const IID_IXMLWRITER: [u8; 16] = [0x88, 0xFC, 0x79, 0x72, 0x9D, 0x70, 0x95, 0x40, 0xB6, 0x3D, 0x69, 0xFE, 0x4B, 0x0D, 0x90, 0x30];

// XmlWriterProperty
const INDENT: usize = 1;
const BYTE_ORDER_MARK: usize = 2;
const OMIT_DECLARATION: usize = 3;
const CONFORMANCE: usize = 4;
const COMPACT: usize = 5;

type Done = Parsed<()>;

/// Start-Tag, zu dem noch Attribute kommen können
struct Tag {
    prefix: String,
    local: String,
    /// Präfix, Name, Wert
    attrs: Vec<(String, String, String)>,
    /// Präfix und Adresse; schon in `spaces` eingetragen
    declares: Vec<(String, String)>,
}
struct Open {
    name: String,
    spaces: usize,
    /// hat Elemente, Kommentare oder Anweisungen in sich
    children: bool,
    /// hat Text in sich: Einrücken würde den Inhalt ändern
    mixed: bool,
}
struct Core {
    props: [isize; 6],
    text: String,
    tag: Option<Tag>,
    open: Vec<Open>,
    spaces: Vec<(String, String)>,
    root_seen: bool,
    started: bool,
    /// Name in der Deklaration
    encoding: String,
}

fn qualified(prefix: &str, local: &str) -> String {
    if prefix.is_empty() {
        local.into()
    } else {
        format!("{prefix}:{local}")
    }
}
fn check_name(s: &str) -> Done {
    let mut c = s.chars();
    let first = c.next().ok_or(E_INVALIDARG)?;
    if is_name_start(first) && c.all(is_name) {
        Ok(())
    } else {
        Err(WC_E_NAMECHARACTER)
    }
}
/// Teil eines Namens ohne Doppelpunkt
fn check_part(s: &str) -> Done {
    if s.contains(':') {
        Err(WC_E_NAMECHARACTER)
    } else {
        check_name(s)
    }
}
fn check_text(s: &str) -> Done {
    if s.chars().all(is_xml_char) {
        Ok(())
    } else {
        Err(WC_E_XMLCHARACTER)
    }
}
fn escaped(s: &str, attribute: bool) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' if attribute => o.push_str("&quot;"),
            // Sonst macht ein Leser daraus ein Leerzeichen oder ein anderes Zeilenende
            '\r' => o.push_str("&#xD;"),
            '\n' if attribute => o.push_str("&#xA;"),
            '\t' if attribute => o.push_str("&#x9;"),
            c => o.push(c),
        }
    }
    o
}

impl Core {
    fn new() -> Core {
        Core {
            props: [0, 0, 1, 0, 2, 1],
            text: String::new(),
            tag: None,
            open: Vec::new(),
            spaces: vec![("xml".into(), XML_NS.into()), ("xmlns".into(), XMLNS_NS.into())],
            root_seen: false,
            started: false,
            encoding: "UTF-8".into(),
        }
    }
    fn document(&self) -> bool {
        self.props[CONFORMANCE] == 2
    }
    fn uri(&self, prefix: &str) -> Option<&str> {
        self.spaces.iter().rev().find(|s| s.0 == prefix).map(|s| &s.1[..])
    }
    /// Präfix, das hier für `uri` gilt
    fn prefix(&self, uri: &str) -> Option<String> {
        self.spaces.iter().rev().filter(|s| s.1 == uri).find(|s| self.uri(&s.0) == Some(uri)).map(|s| s.0.clone())
    }
    fn declare(&mut self, prefix: &str, uri: &str) {
        self.spaces.push((prefix.into(), uri.into()));
        if let Some(t) = &mut self.tag {
            t.declares.push((prefix.into(), uri.into()));
        }
    }
    fn close_tag(&mut self, end: &str) {
        let Some(t) = self.tag.take() else { return };
        let o = &mut self.text;
        o.push('<');
        o.push_str(&qualified(&t.prefix, &t.local));
        let declares = t.declares.iter().map(|(p, u)| if p.is_empty() { ("xmlns".into(), u) } else { (format!("xmlns:{p}"), u) });
        for (name, value) in declares.chain(t.attrs.iter().map(|(p, l, v)| (qualified(p, l), v))) {
            o.push_str(&format!(" {name}=\"{}\"", escaped(value, true)));
        }
        o.push_str(end);
    }
    fn new_line(&mut self, depth: usize) {
        if self.props[INDENT] != 0 && !self.text.is_empty() | self.started {
            self.text.push_str("\r\n");
            self.text.push_str(&"  ".repeat(depth));
        }
    }
    /// Platz für ein Element, einen Kommentar oder eine Anweisung
    fn child(&mut self) {
        self.close_tag(">");
        let depth = self.open.len();
        let indent = self.open.last_mut().is_none_or(|o| {
            o.children = true;
            !o.mixed
        });
        if indent {
            self.new_line(depth);
        }
        self.started = true;
    }
    /// Platz für Text; außerhalb des Wurzelelements nur Leerraum
    fn content(&mut self, space: bool) -> Done {
        if self.open.is_empty() && self.document() && !space {
            return Err(WR_E_INVALIDACTION);
        }
        self.close_tag(">");
        if let Some(o) = self.open.last_mut() {
            o.mixed = true;
        }
        self.started = true;
        Ok(())
    }
    fn declaration(&mut self, standalone: u32) -> Done {
        if self.started {
            return Err(WR_E_INVALIDACTION);
        }
        let s = match standalone {
            0 => "",
            1 => " standalone=\"yes\"",
            2 => " standalone=\"no\"",
            _ => return Err(E_INVALIDARG),
        };
        self.started = true;
        if self.props[OMIT_DECLARATION] == 0 {
            self.text.push_str(&format!("<?xml version=\"1.0\" encoding=\"{}\"{s}?>", self.encoding));
        }
        Ok(())
    }
    fn start_element(&mut self, prefix: &str, local: &str, uri: &str) -> Done {
        check_part(local)?;
        if !prefix.is_empty() {
            check_part(prefix)?;
        }
        match prefix {
            "xmlns" => return Err(WR_E_XMLNSPREFIXDECLARATION),
            "xml" if !uri.is_empty() && uri != XML_NS => return Err(WR_E_XMLPREFIXDECLARATION),
            _ => {}
        }
        if self.open.is_empty() && self.root_seen && self.document() {
            return Err(WR_E_INVALIDACTION);
        }
        let known = self.uri(prefix).map(str::to_string);
        let (prefix, declare) = match (prefix, uri) {
            ("", "") => (String::new(), false),
            (p, "") if known.is_some() => (p.into(), false),
            (_, "") => return Err(WR_E_NSPREFIXWITHEMPTYNSURI),
            (p, u) if known.as_deref() == Some(u) => (p.into(), false),
            ("", u) => self.prefix(u).map_or((String::new(), true), |p| (p, false)),
            (p, _) => (p.into(), true),
        };
        self.child();
        self.root_seen = true;
        self.open.push(Open { name: qualified(&prefix, local), spaces: self.spaces.len(), children: false, mixed: false });
        self.tag = Some(Tag { prefix: prefix.clone(), local: local.into(), attrs: Vec::new(), declares: Vec::new() });
        if declare {
            self.declare(&prefix, uri);
        }
        Ok(())
    }
    fn attribute(&mut self, prefix: &str, local: &str, uri: &str, value: &str) -> Done {
        check_text(value)?;
        let Some(tag) = &self.tag else { return Err(WR_E_INVALIDACTION) };
        // xmlns="…" und xmlns:p="…" geben einen Namensraum an
        let declared = match (prefix, local) {
            ("", "xmlns") | ("xmlns", "") => Some(""),
            ("xmlns", p) => Some(p),
            _ => None,
        };
        if let Some(p) = declared {
            if !uri.is_empty() && uri != XMLNS_NS {
                return Err(WR_E_XMLNSPREFIXDECLARATION);
            }
            if p == "xmlns" {
                return Err(WR_E_XMLNSPREFIXDECLARATION);
            }
            if p == "xml" && value != XML_NS {
                return Err(WR_E_XMLPREFIXDECLARATION);
            }
            if !p.is_empty() {
                check_part(p)?;
                if value.is_empty() {
                    return Err(WR_E_NSPREFIXWITHEMPTYNSURI);
                }
            }
            return match tag.declares.iter().find(|d| d.0 == p) {
                Some(d) if d.1 == value => Ok(()),
                Some(_) => Err(WR_E_NSPREFIXDECLARED),
                None => {
                    self.declare(p, value);
                    Ok(())
                }
            };
        }
        check_part(local)?;
        if !prefix.is_empty() {
            check_part(prefix)?;
        }
        if prefix == "xml" && !uri.is_empty() && uri != XML_NS {
            return Err(WR_E_XMLPREFIXDECLARATION);
        }
        let used = match (prefix, uri) {
            ("", "") => String::new(),
            (p, "") if self.uri(p).is_some() => p.into(),
            (_, "") => return Err(WR_E_NSPREFIXWITHEMPTYNSURI),
            (p, u) if !p.is_empty() && self.uri(p) == Some(u) => p.into(),
            // Dasselbe Präfix steht an diesem Element schon für etwas anderes
            (p, _) if tag.declares.iter().any(|d| !p.is_empty() && d.0 == p) => return Err(WR_E_NSPREFIXDECLARED),
            (p, u) => match self.prefix(u).filter(|q| p.is_empty() && !q.is_empty()) {
                Some(q) => q,
                None => {
                    // Attribute ohne Präfix haben nie einen Namensraum, also braucht es eines
                    let free = || (1..).map(|i| format!("p{i}")).find(|q| self.uri(q).is_none()).unwrap_or_default();
                    let q = if p.is_empty() { free() } else { p.to_string() };
                    self.declare(&q, u);
                    q
                }
            },
        };
        let uri = self.uri(&used).filter(|_| !used.is_empty()).unwrap_or("").to_string();
        let same = |a: &(String, String, String)| a.1 == local && (a.0 == used || (!a.0.is_empty() && self.uri(&a.0) == Some(&uri)));
        if self.tag.as_ref().is_some_and(|t| t.attrs.iter().any(same)) {
            return Err(WR_E_DUPLICATEATTRIBUTE);
        }
        if let Some(t) = &mut self.tag {
            t.attrs.push((used, local.into(), value.into()));
        }
        Ok(())
    }
    fn end_element(&mut self, full: bool) -> Done {
        let o = self.open.pop().ok_or(WR_E_INVALIDACTION)?;
        if self.tag.is_some() && !full && self.props[COMPACT] != 0 {
            self.close_tag(" />");
        } else {
            self.close_tag(">");
            if o.children && !o.mixed {
                self.new_line(self.open.len());
            }
            self.text.push_str(&format!("</{}>", o.name));
        }
        self.spaces.truncate(o.spaces);
        Ok(())
    }
    fn end_document(&mut self) -> Done {
        if !self.root_seen && self.document() {
            return Err(WR_E_INVALIDACTION);
        }
        while !self.open.is_empty() {
            self.end_element(false)?;
        }
        self.started = false;
        self.root_seen = false;
        Ok(())
    }
    fn chars(&mut self, s: &str) -> Done {
        check_text(s)?;
        self.content(false)?;
        self.text.push_str(&escaped(s, false));
        Ok(())
    }
    fn cdata(&mut self, s: &str) -> Done {
        check_text(s)?;
        self.content(false)?;
        // Das Ende einer CDATA-Folge darf nicht darin stehen; aufgeteilt bleibt der Text derselbe
        self.text.push_str(&format!("<![CDATA[{}]]>", s.replace("]]>", "]]]]><![CDATA[>")));
        Ok(())
    }
    fn comment(&mut self, s: &str) -> Done {
        check_text(s)?;
        self.child();
        let mut s = s.replace("--", "- -").replace("--", "- -");
        if s.ends_with('-') {
            s.push(' ');
        }
        self.text.push_str(&format!("<!--{s}-->"));
        Ok(())
    }
    fn instruction(&mut self, name: &str, s: &str) -> Done {
        check_name(name)?;
        check_text(s)?;
        if name.eq_ignore_ascii_case("xml") {
            if self.started {
                return Err(WR_E_INVALIDACTION);
            }
        }
        self.child();
        let gap = if s.is_empty() { "" } else { " " };
        self.text.push_str(&format!("<?{name}{gap}{}?>", s.replace("?>", "? >")));
        Ok(())
    }
    fn whitespace(&mut self, s: &str) -> Done {
        if !s.chars().all(is_space) {
            return Err(WR_E_NONWHITESPACE);
        }
        self.content(true)?;
        self.text.push_str(s);
        Ok(())
    }
    fn raw(&mut self, s: &str) -> Done {
        self.close_tag(">");
        if let Some(o) = self.open.last_mut() {
            o.mixed = true;
        }
        self.started = true;
        self.text.push_str(s);
        Ok(())
    }
    fn doctype(&mut self, name: &str, ids: [Option<String>; 3]) -> Done {
        check_name(name)?;
        if self.root_seen || !self.open.is_empty() {
            return Err(WR_E_INVALIDACTION);
        }
        self.child();
        let [public, system, subset] = ids;
        self.text.push_str(&format!("<!DOCTYPE {name}"));
        match (public, system) {
            (Some(p), s) => self.text.push_str(&format!(" PUBLIC \"{p}\" \"{}\"", s.unwrap_or_default())),
            (None, Some(s)) => self.text.push_str(&format!(" SYSTEM \"{s}\"")),
            _ => {}
        }
        if let Some(s) = subset {
            self.text.push_str(&format!(" [{s}]"));
        }
        self.text.push('>');
        Ok(())
    }
    /// Knoten eines Lesers, bei Elementen nur das Start-Tag
    fn node(&mut self, n: &Node) -> Done {
        let value = text(&n.value);
        match n.kind {
            Kind::None | Kind::Attribute | Kind::DocumentType => Ok(()),
            Kind::EndElement => Ok(()),
            Kind::Element => {
                self.start_element(&text(&n.name.prefix), &text(&n.name.local), &text(&n.name.uri))?;
                self.attributes(n)
            }
            Kind::Text => self.chars(&value),
            Kind::CData => self.cdata(&value),
            Kind::Instruction => self.instruction(&text(&n.name.local), &value),
            Kind::Comment => self.comment(&value),
            Kind::Whitespace => self.whitespace(&value),
            Kind::Declaration => {
                let standalone = n.attrs.iter().find(|a| text(&a.name.local) == "standalone").map(|a| text(&a.value));
                self.declaration(standalone.map_or(0, |v| if v == "yes" { 1 } else { 2 }))
            }
        }
    }
    fn attributes(&mut self, n: &Node) -> Done {
        // Erst die Namensräume, damit die übrigen Attribute sie schon kennen
        let is_space = |a: &&Attr| text(&a.name.qualified) == "xmlns" || text(&a.name.prefix) == "xmlns";
        let (spaces, rest): (Vec<_>, Vec<_>) = n.attrs.iter().partition(|a| is_space(a));
        for a in spaces.into_iter().chain(rest) {
            self.attribute(&text(&a.name.prefix), &text(&a.name.local), &text(&a.name.uri), &text(&a.value))?;
        }
        Ok(())
    }
}

// ---- IXmlWriterOutput -----------------------------------------------------------------------------------

/// Ausgabe mit Angabe der Zeichenkodierung; nach außen nur IUnknown
#[repr(C)]
struct Output {
    vtbl: *const usize,
    refs: AtomicU32,
    stream: usize,
    encoding: &'static str,
}
static OUTPUT: Vtbl<3> = Vtbl([output_qi as *const (), output_add as *const (), output_release as *const ()]);
fn output_vtbl() -> *const usize {
    table(&OUTPUT, &[3, 1, 1])
}
unsafe extern "win64" fn output_qi(this: usize, iid: *const [u8; 16], out: *mut u8) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    if iid.read_unaligned() != IID_IUNKNOWN {
        wow::put_ptr(out, 0);
        return E_NOINTERFACE;
    }
    output_add(this);
    wow::put_ptr(out, this);
    S_OK
}
unsafe extern "win64" fn output_add(this: usize) -> u32 {
    (*(this as *const Output)).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn output_release(this: usize) -> u32 {
    let n = (*(this as *const Output)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        release(Box::from_raw(this as *mut Output).stream);
    }
    n
}
unsafe fn new_output(stream: usize, encoding: &str, out: *mut u8) -> i32 {
    if stream == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    let known = ["UTF-8", "UTF-16", "UTF-16BE", "US-ASCII", "ISO-8859-1"];
    let Some(encoding) = known.into_iter().find(|k| k.eq_ignore_ascii_case(encoding)) else {
        wow::put_ptr(out, 0);
        return MX_E_ENCODING;
    };
    add_ref(stream);
    let o = Box::new(Output { vtbl: output_vtbl(), refs: AtomicU32::new(1), stream, encoding });
    wow::put_ptr(out, Box::into_raw(o) as usize);
    S_OK
}
pub(super) unsafe extern "win64" fn CreateXmlWriterOutputWithEncodingName(
    stream: usize,
    _malloc: usize,
    encoding: *const u16,
    out: *mut u8,
) -> i32 {
    new_output(stream, &crate::win::fs::str_w(encoding).unwrap_or("UTF-8".into()), out)
}
pub(super) unsafe extern "win64" fn CreateXmlWriterOutputWithEncodingCodePage(
    stream: usize,
    _malloc: usize,
    page: u32,
    out: *mut u8,
) -> i32 {
    let name = match page {
        65001 => "UTF-8",
        1200 => "UTF-16",
        1201 => "UTF-16BE",
        20127 => "US-ASCII",
        28591 => "ISO-8859-1",
        _ => "",
    };
    new_output(stream, name, out)
}

/// Text in die Kodierung der Ausgabe; was sie nicht kennt, steht als Zeichenverweis da
fn encode(s: &str, encoding: &str) -> Vec<u8> {
    let limit = match encoding {
        "UTF-16" => return s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        "UTF-16BE" => return s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        "US-ASCII" => 0x80,
        "ISO-8859-1" => 0x100,
        _ => return s.into(),
    };
    let mut v = Vec::with_capacity(s.len());
    for c in s.chars() {
        match c as u32 {
            n if n < limit => v.push(n as u8),
            n => v.extend(format!("&#x{n:X};").bytes()),
        }
    }
    v
}

// ---- IXmlWriter ------------------------------------------------------------------------------------------

struct Inner {
    core: Core,
    /// ISequentialStream des Programms
    stream: usize,
    marked: bool,
}
#[repr(C)]
struct Writer {
    vtbl: *const usize,
    refs: AtomicU32,
    inner: Mutex<Inner>,
}
static WRITER: Vtbl<32> = Vtbl([
    writer_qi as *const (),
    writer_add as *const (),
    writer_release as *const (),
    set_output as *const (),
    writer_property as *const (),
    set_writer_property as *const (),
    write_attributes as *const (),
    write_attribute_string as *const (),
    write_cdata as *const (),
    write_char_entity as *const (),
    write_chars as *const (),
    write_comment as *const (),
    write_doc_type as *const (),
    write_element_string as *const (),
    write_end_document as *const (),
    write_end_element as *const (),
    write_entity_ref as *const (),
    write_full_end_element as *const (),
    write_name as *const (),
    write_nm_token as *const (),
    write_node as *const (),
    write_node_shallow as *const (),
    write_instruction as *const (),
    write_qualified_name as *const (),
    write_raw as *const (),
    write_raw_chars as *const (),
    write_start_document as *const (),
    write_start_element as *const (),
    write_string as *const (),
    write_surrogate as *const (),
    write_whitespace as *const (),
    flush_writer as *const (),
]);
const WRITER_ARGC: [u8; 32] = [3, 1, 1, 2, 3, 3, 3, 5, 2, 2, 3, 2, 5, 5, 1, 1, 2, 1, 2, 2, 3, 3, 3, 3, 2, 3, 2, 4, 2, 3, 2, 1];

unsafe fn inner<R>(this: usize, f: impl FnOnce(&mut Inner) -> R) -> R {
    f(&mut (*(this as *const Writer)).inner.lock().unwrap_or_else(|e| e.into_inner()))
}
/// Geschriebenes an den Datenstrom geben. Er gehört dem Programm: dabei die Sperre nicht halten
unsafe fn deliver(this: usize) -> i32 {
    let (stream, data) = inner(this, |w| {
        if w.stream == 0 || w.core.text.is_empty() {
            return (0, Vec::new());
        }
        let text = std::mem::take(&mut w.core.text);
        let mark = !std::mem::replace(&mut w.marked, true) && w.core.props[BYTE_ORDER_MARK] != 0 && w.core.encoding.starts_with("UTF-16");
        let mut data = encode(if mark { "\u{FEFF}" } else { "" }, &w.core.encoding);
        data.extend(encode(&text, &w.core.encoding));
        add_ref(w.stream);
        (w.stream, data)
    });
    if stream == 0 {
        return S_OK;
    }
    // Auch 32-Bit-Programme müssen den Puffer erreichen: zuerst die Zahl der geschriebenen Bytes, dann die Daten
    const CHUNK: usize = 0x4000;
    let p = crate::win::heap::calloc(1, 16 + CHUNK) as *mut u8;
    let mut r = if p.is_null() { hr(0x8007_000E) } else { S_OK };
    let mut rest = &data[..];
    while r >= 0 && !rest.is_empty() {
        let n = rest.len().min(CHUNK);
        std::ptr::copy_nonoverlapping(rest.as_ptr(), p.add(16), n);
        (p as *mut u32).write(0);
        r = crate::win::comrest::method(stream, 4, &[p as usize + 16, n, p as usize]) as i32;
        let written = ((p as *const u32).read() as usize).min(n);
        if r >= 0 && written == 0 {
            r = hr(0x8003_001D); // STG_E_WRITEFAULT
        }
        rest = &rest[written..];
    }
    crate::win::heap::free(p);
    release(stream);
    if r < 0 {
        r
    } else {
        S_OK
    }
}
/// Ein Aufruf des Programms; Fehler lassen alles davor Geschriebene stehen
unsafe fn act(this: usize, f: impl FnOnce(&mut Core) -> Done) -> i32 {
    let (r, full) = inner(this, |w| match w.stream {
        0 => (E_UNEXPECTED, false),
        _ => (f(&mut w.core).err().unwrap_or(S_OK), w.core.text.len() > 0x4000),
    });
    if r != S_OK && std::env::var_os("NOCTA_PE_TRACE").is_some() {
        eprintln!("nocta-pe: IXmlWriter lehnt einen Aufruf ab: 0x{r:08X}");
    }
    if r == S_OK && full {
        return deliver(this);
    }
    r
}
/// Zeichen des Programms; einzelne Ersatzzeichen (Surrogate) sind kein Text
unsafe fn units(p: *const u16, n: Option<u32>) -> Parsed<String> {
    if p.is_null() {
        return Ok(String::new());
    }
    let n = n.map_or_else(|| (0..).take_while(|&i| p.add(i).read_unaligned() != 0).count(), |n| n as usize);
    let v: Vec<u16> = (0..n).map(|i| p.add(i).read_unaligned()).collect();
    String::from_utf16(&v).map_err(|_| WR_E_INVALIDSURROGATEPAIR)
}

unsafe extern "win64" fn writer_qi(this: usize, iid: *const [u8; 16], out: *mut u8) -> i32 {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    if ![IID_IUNKNOWN, IID_IXMLWRITER].contains(&iid.read_unaligned()) {
        wow::put_ptr(out, 0);
        return E_NOINTERFACE;
    }
    writer_add(this);
    wow::put_ptr(out, this);
    S_OK
}
unsafe extern "win64" fn writer_add(this: usize) -> u32 {
    (*(this as *const Writer)).refs.fetch_add(1, Ordering::SeqCst) + 1
}
unsafe extern "win64" fn writer_release(this: usize) -> u32 {
    let n = (*(this as *const Writer)).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        set_output(this, 0);
        drop(Box::from_raw(this as *mut Writer));
    }
    n
}
pub(super) unsafe extern "win64" fn CreateXmlWriter(iid: *const [u8; 16], out: *mut u8, _malloc: usize) -> i32 {
    let inner = Mutex::new(Inner { core: Core::new(), stream: 0, marked: false });
    let this = Box::into_raw(Box::new(Writer { vtbl: table(&WRITER, &WRITER_ARGC), refs: AtomicU32::new(1), inner })) as usize;
    let r = writer_qi(this, iid, out);
    writer_release(this);
    r
}
unsafe extern "win64" fn set_output(this: usize, output: usize) -> i32 {
    // Das alte Dokument schließen und zu Ende schreiben (auch beim letzten Release)
    inner(this, |w| while w.core.end_element(false).is_ok() {});
    let ended = deliver(this);
    let mut stream = 0;
    let mut encoding = "UTF-8";
    if output != 0 {
        if wow::get_ptr(output as *const u8) == output_vtbl() as usize {
            let o = &*(output as *const Output);
            stream = o.stream;
            encoding = o.encoding;
            add_ref(stream);
        } else {
            let p = crate::win::heap::calloc(1, 16) as *mut u8;
            if p.is_null() {
                return hr(0x8007_000E);
            }
            let iid = wow::low_static(&IID_ISEQUENTIALSTREAM) as usize;
            let r = crate::win::comrest::method(output, 0, &[iid, p as usize]) as i32;
            stream = wow::get_ptr(p);
            crate::win::heap::free(p);
            if r < 0 || stream == 0 {
                return if r < 0 { r } else { E_NOINTERFACE };
            }
        }
    }
    let old = inner(this, |w| {
        w.core = Core { props: w.core.props, encoding: encoding.into(), ..Core::new() };
        w.marked = false;
        std::mem::replace(&mut w.stream, stream)
    });
    release(old);
    ended
}
unsafe extern "win64" fn writer_property(this: usize, id: u32, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if id > 5 {
        return E_NOTIMPL;
    }
    wow::put_ptr(out, inner(this, |w| w.core.props[id as usize]) as usize);
    S_OK
}
unsafe extern "win64" fn set_writer_property(this: usize, id: u32, v: isize) -> i32 {
    match id {
        0 if v != 0 => return E_NOTIMPL, // eigene Umwandlung über IMultiLanguage2
        4 if !(0..=2).contains(&v) => return E_INVALIDARG,
        0..=5 => {}
        _ => return E_NOTIMPL,
    }
    inner(this, |w| w.core.props[id as usize] = v);
    S_OK
}
/// Knoten, an dem ein eigener Leser steht; fremde Leser gibt es nur, wenn ein Programm die Schnittstelle selbst baut
unsafe fn is_reader(reader: usize) -> bool {
    reader != 0 && wow::get_ptr(reader as *const u8) == table(&READER, &READER_ARGC) as usize
}
unsafe extern "win64" fn write_attributes(this: usize, reader: usize, _defaults: i32) -> i32 {
    if !is_reader(reader) {
        return E_INVALIDARG;
    }
    with(reader, |r| act(this, |c| c.attributes(&r.node)))
}
unsafe extern "win64" fn write_attribute_string(
    this: usize,
    prefix: *const u16,
    local: *const u16,
    uri: *const u16,
    value: *const u16,
) -> i32 {
    act(this, |c| {
        let (prefix, local) = (units(prefix, None)?, units(local, None)?);
        if local.is_empty() && prefix != "xmlns" {
            return Err(E_INVALIDARG);
        }
        c.attribute(&prefix, &local, &units(uri, None)?, &units(value, None)?)
    })
}
unsafe extern "win64" fn write_cdata(this: usize, text: *const u16) -> i32 {
    act(this, |c| c.cdata(&units(text, None)?))
}
unsafe extern "win64" fn write_char_entity(this: usize, unit: u16) -> i32 {
    act(this, |c| {
        let one = char::from_u32(unit as u32).ok_or(WR_E_INVALIDSURROGATEPAIR)?;
        check_text(&one.to_string())?;
        c.content(false)?;
        c.text.push_str(&format!("&#x{unit:X};"));
        Ok(())
    })
}
unsafe extern "win64" fn write_surrogate(this: usize, low: u16, high: u16) -> i32 {
    act(this, |c| {
        let s = String::from_utf16(&[high, low]).ok().filter(|s| s.chars().count() == 1).ok_or(WR_E_INVALIDSURROGATEPAIR)?;
        c.content(false)?;
        c.text.push_str(&s.chars().map(|c| format!("&#x{:X};", c as u32)).collect::<String>());
        Ok(())
    })
}
unsafe extern "win64" fn write_chars(this: usize, text: *const u16, n: u32) -> i32 {
    act(this, |c| if text.is_null() && n > 0 { Err(E_INVALIDARG) } else { c.chars(&units(text, Some(n))?) })
}
unsafe extern "win64" fn write_comment(this: usize, text: *const u16) -> i32 {
    act(this, |c| c.comment(&units(text, None)?))
}
unsafe extern "win64" fn write_doc_type(this: usize, name: *const u16, public: *const u16, system: *const u16, subset: *const u16) -> i32 {
    act(this, |c| {
        let id = |p: *const u16| if p.is_null() { Ok(None) } else { units(p, None).map(Some) };
        c.doctype(&units(name, None)?, [id(public)?, id(system)?, id(subset)?])
    })
}
unsafe extern "win64" fn write_element_string(
    this: usize,
    prefix: *const u16,
    local: *const u16,
    uri: *const u16,
    value: *const u16,
) -> i32 {
    act(this, |c| {
        let v = units(value, None)?;
        check_text(&v)?;
        c.start_element(&units(prefix, None)?, &units(local, None)?, &units(uri, None)?)?;
        if !v.is_empty() {
            c.chars(&v)?;
        }
        c.end_element(false)
    })
}
unsafe extern "win64" fn write_end_document(this: usize) -> i32 {
    act(this, Core::end_document)
}
unsafe extern "win64" fn write_end_element(this: usize) -> i32 {
    act(this, |c| c.end_element(false))
}
unsafe extern "win64" fn write_full_end_element(this: usize) -> i32 {
    act(this, |c| c.end_element(true))
}
unsafe extern "win64" fn write_entity_ref(this: usize, name: *const u16) -> i32 {
    act(this, |c| {
        let name = units(name, None)?;
        check_name(&name)?;
        c.content(false)?;
        c.text.push_str(&format!("&{name};"));
        Ok(())
    })
}
unsafe extern "win64" fn write_name(this: usize, name: *const u16) -> i32 {
    act(this, |c| {
        let name = units(name, None)?;
        check_name(&name)?;
        c.chars(&name)
    })
}
unsafe extern "win64" fn write_nm_token(this: usize, token: *const u16) -> i32 {
    act(this, |c| {
        let token = units(token, None)?;
        if token.is_empty() || !token.chars().all(is_name) {
            return Err(WC_E_NAMECHARACTER);
        }
        c.chars(&token)
    })
}
unsafe extern "win64" fn write_node(this: usize, reader: usize, _defaults: i32) -> i32 {
    if !is_reader(reader) {
        return E_INVALIDARG;
    }
    // Ganz am Anfang kommt alles, sonst der Knoten mit seinem Inhalt; danach steht der Leser dahinter
    let all = with(reader, |r| r.state == State::Initial);
    if all && read(reader, std::ptr::null_mut()) < 0 {
        return with(reader, |r| r.failed);
    }
    let mut depth = 0;
    loop {
        let (r, kind, empty, more) = with(reader, |r| {
            let r2 = act(this, |c| {
                c.node(&r.node)?;
                match r.node.kind {
                    Kind::Element if r.node.empty => c.end_element(false),
                    Kind::EndElement if depth > 0 => c.end_element(false),
                    _ => Ok(()),
                }
            });
            (r2, r.node.kind, r.node.empty, r.state == State::Interactive)
        });
        if r != S_OK || !more {
            return r;
        }
        match kind {
            Kind::Element if !empty => depth += 1,
            Kind::EndElement if depth > 0 => depth -= 1,
            _ => {}
        }
        let next = read(reader, std::ptr::null_mut());
        if next < 0 {
            return next;
        }
        if next == S_FALSE || (depth == 0 && !all) {
            return S_OK;
        }
    }
}
unsafe extern "win64" fn write_node_shallow(this: usize, reader: usize, _defaults: i32) -> i32 {
    if !is_reader(reader) {
        return E_INVALIDARG;
    }
    with(reader, |r| act(this, |c| c.node(&r.node)))
}
unsafe extern "win64" fn write_instruction(this: usize, name: *const u16, text: *const u16) -> i32 {
    act(this, |c| c.instruction(&units(name, None)?, &units(text, None)?))
}
unsafe extern "win64" fn write_qualified_name(this: usize, local: *const u16, uri: *const u16) -> i32 {
    act(this, |c| {
        let (local, uri) = (units(local, None)?, units(uri, None)?);
        check_part(&local)?;
        let prefix = if uri.is_empty() { String::new() } else { c.prefix(&uri).ok_or(WR_E_NAMESPACEUNDECLARED)? };
        c.chars(&qualified(&prefix, &local))
    })
}
unsafe extern "win64" fn write_raw(this: usize, text: *const u16) -> i32 {
    act(this, |c| c.raw(&units(text, None)?))
}
unsafe extern "win64" fn write_raw_chars(this: usize, text: *const u16, n: u32) -> i32 {
    act(this, |c| if text.is_null() && n > 0 { Err(E_INVALIDARG) } else { c.raw(&units(text, Some(n))?) })
}
unsafe extern "win64" fn write_start_document(this: usize, standalone: u32) -> i32 {
    act(this, |c| c.declaration(standalone))
}
unsafe extern "win64" fn write_start_element(this: usize, prefix: *const u16, local: *const u16, uri: *const u16) -> i32 {
    act(this, |c| c.start_element(&units(prefix, None)?, &units(local, None)?, &units(uri, None)?))
}
unsafe extern "win64" fn write_string(this: usize, text: *const u16) -> i32 {
    if text.is_null() {
        return S_OK;
    }
    act(this, |c| c.chars(&units(text, None)?))
}
unsafe extern "win64" fn write_whitespace(this: usize, text: *const u16) -> i32 {
    act(this, |c| c.whitespace(&units(text, None)?))
}
unsafe extern "win64" fn flush_writer(this: usize) -> i32 {
    inner(this, |w| w.core.close_tag(">"));
    deliver(this)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(set: impl FnOnce(&mut Core), f: impl FnOnce(&mut Core) -> Done) -> Parsed<String> {
        let mut c = Core::new();
        set(&mut c);
        f(&mut c)?;
        Ok(c.text)
    }

    #[test]
    fn names_and_namespaces() {
        let t = build(
            |_| {},
            |c| {
                c.declaration(1)?;
                c.start_element("", "a", "u")?;
                c.attribute("", "x", "", "\"<\n")?;
                c.start_element("", "b", "")?; // erbt den Namensraum
                c.end_element(false)?;
                c.start_element("p", "c", "v")?;
                c.attribute("", "y", "v", "1")?;
                c.start_element("", "d", "v")?;
                c.chars("x & ]]>")?;
                c.end_document()
            },
        );
        let want = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><a xmlns=\"u\" x=\"&quot;&lt;&#xA;\"><b />\
                    <p:c xmlns:p=\"v\" p:y=\"1\"><p:d>x &amp; ]]&gt;</p:d></p:c></a>";
        assert_eq!(t.as_deref(), Ok(want));
    }

    #[test]
    fn mistakes_are_refused() {
        let e = |f: fn(&mut Core) -> Done| build(|_| {}, f).unwrap_err();
        assert_eq!(e(|c| c.start_element("", "1", "")), WC_E_NAMECHARACTER);
        assert_eq!(e(|c| c.start_element("p", "a", "")), WR_E_NSPREFIXWITHEMPTYNSURI);
        assert_eq!(e(|c| c.chars("x")), WR_E_INVALIDACTION);
        assert_eq!(e(|c| c.end_element(false)), WR_E_INVALIDACTION);
        assert_eq!(
            e(|c| c.start_element("", "a", "").and(c.attribute("", "x", "", "")).and(c.attribute("", "x", "", ""))),
            WR_E_DUPLICATEATTRIBUTE
        );
        assert_eq!(e(|c| c.start_element("", "a", "").and(c.end_element(false)).and(c.start_element("", "b", ""))), WR_E_INVALIDACTION);
        assert_eq!(e(|c| c.start_element("", "a", "").and(c.chars("\u{1}"))), WC_E_XMLCHARACTER);
    }

    #[test]
    fn indentation_leaves_text_alone() {
        let t = build(
            |c| c.props[INDENT] = 1,
            |c| {
                c.start_element("", "a", "")?;
                c.start_element("", "b", "")?;
                c.chars("t")?;
                c.start_element("", "i", "")?;
                c.end_element(false)?;
                c.end_element(false)?;
                c.comment("k--")?;
                c.start_element("", "c", "")?;
                c.end_element(true)?;
                c.end_document()
            },
        );
        assert_eq!(t.as_deref(), Ok("<a>\r\n  <b>t<i /></b>\r\n  <!--k- - -->\r\n  <c></c>\r\n</a>"));
    }

    #[test]
    fn unknown_characters_become_references() {
        assert_eq!(encode("ä€", "ISO-8859-1"), b"\xe4&#x20AC;");
        assert_eq!(encode("ä", "UTF-16BE"), [0, 0xE4]);
    }
}
