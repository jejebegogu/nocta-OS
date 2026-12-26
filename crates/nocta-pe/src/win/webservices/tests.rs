use super::reader::{Encoding, Node, Reader};
use super::types::{fault_reason, text_of};
use super::values::*;
use super::writer::Writer;
use super::*;

/// Dokument vollständig lesen und wieder schreiben
fn through(b: impl Into<Vec<u8>>) -> Result<String, i32> {
    let mut r = Reader::from_bytes(b.into(), Encoding::Text(0)).map_err(|f| f.hr)?;
    r.take_buffer().map(|v| String::from_utf8(v).unwrap()).map_err(|f| f.hr)
}

#[test]
fn documents_are_read_and_written() {
    assert_eq!(
        through("<?xml version='1.0'?>\n<a x=\"1\"><b/>&lt;&#xe4;&#65;<![CDATA[<&]]></a>\n").unwrap(),
        "<a x=\"1\"><b/>&lt;äA&lt;&amp;</a>"
    );
    assert_eq!(
        through("<p:a xmlns:p='u' p:x='&quot;'><b xmlns='v'/></p:a>").unwrap(),
        "<p:a p:x=\"&quot;\" xmlns:p=\"u\"><b xmlns=\"v\"/></p:a>"
    );
    let wide = |s: &str, big: bool| -> Vec<u8> {
        ("\u{feff}".to_string() + s).encode_utf16().flat_map(|c| if big { c.to_be_bytes() } else { c.to_le_bytes() }).collect()
    };
    assert_eq!(through(wide("<ä>€</ä>", false)).unwrap(), "<ä>€</ä>");
    assert_eq!(through(wide("<ä>€</ä>", true)).unwrap(), "<ä>€</ä>");
}

#[test]
fn broken_documents_are_refused() {
    for b in [
        " ",
        "<a>",
        "<a></b>",
        "<a/><b/>",
        "<a x='1' x='2'/>",
        "<p:a/>",
        "<a>&nix;</a>",
        "<a>&#0;</a>",
        "<a b=c/>",
        "<a><![CDATA[</a>",
        "x<a/>",
        "<!DOCTYPE a [<!ENTITY e 'x'>]><a>&e;</a>",
        "<a",
        "<a x='<'/>",
        "<1/>",
        "<a>\u{1}</a>",
    ] {
        assert!(through(b).is_err(), "{b:?} ging durch: {:?}", through(b));
    }
    assert!(through(b"<a>\xff</a>".to_vec()).is_err());
    assert_eq!(through("<a>".repeat(40) + &"</a>".repeat(40)), Err(QUOTA_EXCEEDED));
}

#[test]
fn attachments_travel_as_mtom() {
    let mut w = Writer::encoded_as(Encoding::Mtom);
    w.media = "application/soap+xml";
    w.start_element(None, b"a", b"u").unwrap();
    let data: Vec<u8> = (0..5000u32).map(|i| i as u8).collect();
    w.bytes(&data).unwrap();
    w.end_element().unwrap();
    let b = w.document().unwrap();
    let mut r = Reader::from_bytes(b, Encoding::Mtom).unwrap();
    assert!(r.to_element(Some(b"a"), Some(b"u")).unwrap());
    r.start_element().unwrap();
    assert!(r.all_bytes().unwrap() == data);
    r.end_element().unwrap();
    let part = |id: u32| {
        format!(
            "--x\r\nContent-ID: <1>\r\nContent-Type: application/xop+xml\r\n\r\n\
             <a><i:Include href='cid:{id}' xmlns:i='http://www.w3.org/2004/08/xop/include'/></a>\r\n\
             --x\r\nContent-ID: <2>\r\nContent-Transfer-Encoding: binary\r\n\r\n\u{1}<&\r\n--x--\r\n"
        )
    };
    let mut r = Reader::from_bytes(part(2).into(), Encoding::Mtom).unwrap();
    assert!(r.to_element(Some(b"a"), None).unwrap());
    r.start_element().unwrap();
    assert_eq!(r.all_bytes().unwrap(), b"\x01<&");
    // Verweis auf einen Anhang, den es nicht gibt
    let r = Reader::from_bytes(part(3).into(), Encoding::Mtom).and_then(|mut r| r.take_buffer());
    assert!(r.is_err());
}

#[test]
fn a_taken_part_keeps_its_namespaces() {
    let mut r = Reader::from_buffer(b"<a xmlns:q='u'><b t='q:x'/></a>");
    r.advance().unwrap();
    r.start_element().unwrap();
    assert_eq!(r.take_buffer().unwrap(), b"<b t=\"q:x\" xmlns:q=\"u\"/>");
    assert!(r.current() == Node::EndElement);
}

#[test]
fn values_and_text() {
    let ticks = |s: &str| datetime(s).map(|t| t.0);
    assert_eq!(ticks("0001-01-01T00:00:00Z"), Some(0));
    assert_eq!(ticks("1970-01-01T00:00:00Z"), Some(621_355_968_000_000_000));
    assert_eq!(ticks("2024-02-29T12:00:00.5+01:00"), ticks("2024-02-29T11:00:00.5Z"));
    for bad in ["2023-02-29T00:00:00Z", "2024-13-01T00:00:00Z", "2024-01-01", "2024-01-01T25:00:00Z", "ä", ""] {
        assert_eq!(datetime(bad), None, "{bad}");
    }
    let t = datetime("2024-02-29T12:00:00.5Z").unwrap();
    assert_eq!(datetime_text(t.0, t.1).as_deref(), Some("2024-02-29T12:00:00.5Z"));
    assert_eq!(
        guid("00112233-4455-6677-8899-aabbccddeeff").map(|g| guid_text(&g)).as_deref(),
        Some("00112233-4455-6677-8899-aabbccddeeff")
    );
    assert_eq!((guid("ä0112233-4455-6677-8899-aabbccddeef"), guid("")), (None, None));
    for d in ["0", "-1.50", "79228162514264337593543950335"] {
        assert_eq!(decimal(d).map(|v| decimal_text(&v)).as_deref(), Some(d));
    }
    assert_eq!((decimal("79228162514264337593543950336"), decimal("1e5"), decimal(".")), (None, None, None));
    for d in ["P1Y2M3DT4H5M6S", "PT0S", "-P1D"] {
        assert_eq!(duration(d).map(|v| duration_text(&v)).as_deref(), Some(d));
    }
    assert_eq!((duration("P"), duration("P1H"), duration("1D")), (None, None, None));
    assert_eq!(
        (float("INF"), float("-INF"), float("inf"), float("1e3")),
        (Some(f64::INFINITY), Some(f64::NEG_INFINITY), None, Some(1000.0))
    );
    assert_eq!((float_text(0.1f32), float_text(f64::NEG_INFINITY)), ("0.1".into(), "-INF".into()));
}

#[test]
fn faults_of_both_soap_versions() {
    let old = b"<s:Fault xmlns:s='http://schemas.xmlsoap.org/soap/envelope/'><faultcode>s:Client</faultcode><faultstring>alt</faultstring></s:Fault>";
    let new = b"<s:Fault xmlns:s='http://www.w3.org/2003/05/soap-envelope'><s:Code><s:Value>s:Sender</s:Value></s:Code>\
                <s:Reason><s:Text xml:lang='de'>neu</s:Text></s:Reason></s:Fault>";
    assert_eq!((&fault_reason(old)[..], &fault_reason(new)[..]), ("alt", "neu"));
    assert_eq!(text_of(b"<a>x&amp;y</a>").unwrap(), b"x&y");
}

#[test]
fn a_heap_keeps_its_limit() {
    let mut h = Heap::new(64);
    assert!(h.alloc(33).is_ok());
    assert_eq!(h.alloc(17).unwrap_err().hr, QUOTA_EXCEEDED);
    assert!(h.alloc(usize::MAX).is_err());
    h.reset();
    assert!(h.alloc(64).is_ok());
}
