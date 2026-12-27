#![allow(non_snake_case)]
//! mlang: Text zwischen Codepages umsetzen und die Codepage eines Textes erraten. Als COM-Klasse
//! CMultiLanguage (IMultiLanguage, IMultiLanguage2, IMultiLanguage3) und als Funktionen von mlang.dll.
//!
//! Quellen: Microsoft-Dokumentation „MLang“ (Abschnitte „IMultiLanguage2“, „MIMECPINFO“, „MLCONVCHAR“,
//! „Language Identifiers“); Reihenfolge der Methoden, IIDs und CLSID aus den Windows-Metadaten von Microsoft.
//!
//! Es gibt genau die Codepages, die Nocta auch sonst umsetzt (KI-PE-094): UTF-8, UTF-16 in beiden
//! Byte-Reihenfolgen, US-ASCII, Windows-1252 und ISO 8859-1.

use super::gfx::com::*;
use super::kernel32::{sbcs_decode, sbcs_encode};
use super::{comrest, fs, heap, msxml, nls, oleaut32, wic, wstr_len};
use std::sync::{Arc, Mutex};

pub const CLASS: Iid = guid(0x275c_23e2, 0x3747, 0x11d0, 0x9fea_00aa_003f_8646);
const IMULTILANGUAGE: Iid = guid(0x275c_23e1, 0x3747, 0x11d0, 0x9fea_00aa_003f_8646);
const IMULTILANGUAGE2: Iid = guid(0xdccf_c164, 0x2b38, 0x11d2, 0xb7ec_00c0_4f8f_5d9a);
const IMULTILANGUAGE3: Iid = guid(0x4e58_68ab, 0xb157, 0x4623, 0x9acc_6a1d_9cae_be04);
const IENUMCODEPAGE: Iid = guid(0x275c_23e3, 0x3747, 0x11d0, 0x9fea_00aa_003f_8646);
const IENUMRFC1766: Iid = guid(0x3dc3_9d1d, 0xc030, 0x11d0, 0xb81b_00c0_4fc9_b31f);
const ICONVERTCHARSET: Iid = guid(0xd66d_6f98, 0xcdaa, 0x11d0, 0xb822_00c0_4fc9_b31f);

interface!(LANG, [IMULTILANGUAGE], {
    page_count => b"ww", page_info1 => b"www", family => b"www", enum_pages1 => b"www", charset_info => b"www",
    convertible => b"www", convert => b"wwwwwwww", to_unicode => b"wwwwwww", from_unicode => b"wwwwwww", convert_reset => b"w",
    tag_from_lcid => b"www", lcid_from_tag => b"www", enum_tags1 => b"ww", tag_info1 => b"www", create_converter => b"wwwww",
});
interface!(LANG3, [IMULTILANGUAGE2, IMULTILANGUAGE3], {
    page_count => b"ww", page_info => b"wwww", family => b"www", enum_pages => b"wwww", charset_info => b"www",
    convertible => b"www", convert => b"wwwwwwww", to_unicode => b"wwwwwww", from_unicode => b"wwwwwww", convert_reset => b"w",
    tag_from_lcid => b"www", lcid_from_tag => b"www", enum_tags => b"www", tag_info => b"wwww", create_converter => b"wwwww",
    convert_stream => b"wwwwwwww", to_unicode_ex => b"wwwwwwwww", from_unicode_ex => b"wwwwwwwww",
    detect_stream => b"wwwwww", detect_input => b"wwwwwww", validate_page => b"www", page_description => b"wwwww",
    installable => b"ww", mime_source => b"ww", script_count => b"ww", enum_scripts => b"wwww", validate_page_ex => b"wwww",
    detect_outbound => b"wwwwwwwww", detect_outbound_stream => b"wwwwwwww",
});
interface!(PAGES, [IENUMCODEPAGE], { rows_clone => b"ww", rows_next => b"wwww", rows_reset => b"w", rows_skip => b"ww" });
interface!(TAGS, [IENUMRFC1766], { rows_clone => b"ww", rows_next => b"wwww", rows_reset => b"w", rows_skip => b"ww" });
interface!(CONVERTER, [ICONVERTCHARSET], {
    conv_init => b"wwww", conv_source => b"ww", conv_target => b"ww", conv_property => b"ww",
    conv_bytes => b"wwwww", conv_to_unicode => b"wwwww", conv_from_unicode => b"wwwww",
});

struct Lang;
impl Class for Lang {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&LANG3, &LANG] }
    }
}
/// # Safety
/// `iid` und `out` wie bei CoCreateInstance.
pub unsafe fn create(iid: *const Iid, out: *mut u8) -> HResult {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    give_as(iid, out, Lang)
}

// ---- Codepages -------------------------------------------------------------------------------------------

const UTF16: u32 = 1200;
const UTF16_BE: u32 = 1201;
const ASCII: u32 = 20127;
const LATIN: u32 = 1252;
const UTF8: u32 = 65001;
/// Quelle „automatisch erkennen“ (_autodetect_all)
const DETECT: u32 = 50001;

struct Page {
    id: u32,
    family: u32,
    names: [&'static str; 2],
    charset: &'static str,
}
const fn page(id: u32, family: u32, names: [&'static str; 2], charset: &'static str) -> Page {
    Page { id, family, names, charset }
}
/// Englischer und deutscher Name
static ALL: [Page; 6] = [
    page(UTF16, UTF16, ["Unicode", "Unicode"], "unicode"),
    page(UTF16_BE, UTF16, ["Unicode (Big-Endian)", "Unicode (Big-Endian)"], "unicodeFFFE"),
    page(LATIN, LATIN, ["Western European (Windows)", "Westeuropäisch (Windows)"], "windows-1252"),
    page(ASCII, LATIN, ["US-ASCII", "US-ASCII"], "us-ascii"),
    page(28591, LATIN, ["Western European (ISO)", "Westeuropäisch (ISO)"], "iso-8859-1"),
    page(UTF8, UTF16, ["Unicode (UTF-8)", "Unicode (UTF-8)"], "utf-8"),
];
/// Weitere Namen aus dem IANA-Verzeichnis
const ALIASES: [(&str, u32); 9] = [
    ("utf-16", UTF16),
    ("utf-16le", UTF16),
    ("utf-16be", UTF16_BE),
    ("utf8", UTF8),
    ("ascii", ASCII),
    ("ansi_x3.4-1968", ASCII),
    ("latin1", 28591),
    ("iso_8859-1", 28591),
    ("cp1252", LATIN),
];
fn find(cp: u32) -> Option<&'static Page> {
    // CP_ACP und CP_OEMCP sind in Nocta UTF-8
    let cp = if cp <= 3 { UTF8 } else { cp };
    ALL.iter().find(|p| p.id == cp)
}
fn by_charset(name: &str) -> Option<&'static Page> {
    let alias = ALIASES.iter().find(|a| a.0.eq_ignore_ascii_case(name)).map(|a| a.1);
    ALL.iter().find(|p| p.charset.eq_ignore_ascii_case(name) || Some(p.id) == alias)
}

/// Nächstes Zeichen als UTF-16 und die Zahl der gelesenen Byte; `None`: am Ende fehlt noch etwas
fn decode_one(cp: u32, b: &[u8]) -> Option<(Vec<u16>, usize)> {
    match cp {
        UTF16 | UTF16_BE => {
            let pair = [*b.first()?, *b.get(1)?];
            Some((vec![if cp == UTF16 { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) }], 2))
        }
        UTF8 => {
            let some = &b[..b.len().min(4)];
            let good = match std::str::from_utf8(some) {
                Ok(s) => s,
                Err(e) if e.valid_up_to() > 0 => std::str::from_utf8(&some[..e.valid_up_to()]).unwrap_or(""),
                Err(e) => return e.error_len().map(|n| (vec![0xFFFD], n)),
            };
            let c = good.chars().next()?;
            Some((c.encode_utf16(&mut [0; 2]).to_vec(), c.len_utf8()))
        }
        ASCII => b.first().map(|b| (vec![if *b < 0x80 { *b as u16 } else { 0xFFFD }], 1)),
        _ => Some((vec![sbcs_decode(cp)?(*b.first()?)], 1)),
    }
}
/// Was mit Zeichen geschieht, die es im Ziel nicht gibt
#[derive(Clone, Default)]
struct Fallback {
    /// MLCONVCHARF_NCR_ENTITIZE oder NAME_ENTITIZE: als `&#Nummer;`
    entity: bool,
    /// MLCONVCHARF_USEDEFCHAR: dieser Text
    text: Option<String>,
}
impl Fallback {
    unsafe fn new(flags: u32, text: *const u16) -> Fallback {
        Fallback { entity: flags & 6 != 0, text: if flags & 8 != 0 { fs::str_w(text) } else { None } }
    }
}
/// Ein Zeichen (eine Einheit oder ein Ersatzpaar) in der Codepage; `false`, wenn es dort fehlt
fn encode_one(cp: u32, c: &[u16], out: &mut Vec<u8>) -> bool {
    match cp {
        UTF16 => out.extend(c.iter().flat_map(|u| u.to_le_bytes())),
        UTF16_BE => out.extend(c.iter().flat_map(|u| u.to_be_bytes())),
        UTF8 => out.extend(String::from_utf16_lossy(c).bytes()),
        ASCII if c[0] < 0x80 => out.push(c[0] as u8),
        ASCII => return false,
        _ => match sbcs_encode(cp, c[0]).filter(|_| c.len() == 1) {
            Some(b) => out.push(b),
            None => return false,
        },
    }
    true
}
/// Umsetzen, bis der Platz (in Byte) voll ist; Ergebnis: gelesene Byte und Ausgabe
fn run(from: u32, to: u32, src: &[u8], room: usize, other: &Fallback) -> (usize, Vec<u8>) {
    let (mut at, mut out) = (0, Vec::new());
    while at < src.len() {
        let Some((mut units, mut n)) = decode_one(from, &src[at..]) else { break };
        if units.len() == 1 && (0xD800..0xDC00).contains(&units[0]) {
            if let Some((next, more)) = decode_one(from, &src[at + n..]).filter(|x| (0xDC00..0xE000).contains(&x.0[0])) {
                units.extend(next);
                n += more;
            }
        }
        let mut one = Vec::new();
        if !encode_one(to, &units, &mut one) {
            let text = match (&other.text, other.entity) {
                (_, true) => String::from_utf16_lossy(&units).chars().map(|c| format!("&#{};", c as u32)).collect(),
                (Some(t), _) => t.clone(),
                _ => "?".to_owned(),
            };
            for u in text.encode_utf16() {
                if !encode_one(to, &[u], &mut one) {
                    one.push(b'?');
                }
            }
        }
        if out.len() + one.len() > room {
            break;
        }
        out.extend(one);
        at += n;
    }
    (at, out)
}
/// Codepage eines Textes: Kennung am Anfang, sonst nach dem Inhalt; dazu die Sicherheit in Prozent
fn guess(b: &[u8]) -> (u32, i32) {
    let zeros = |odd: usize| b.iter().skip(odd).step_by(2).filter(|b| **b == 0).count() * 2 > b.len() / 2;
    match b {
        [0xEF, 0xBB, 0xBF, ..] => (UTF8, 100),
        [0xFF, 0xFE, ..] => (UTF16, 100),
        [0xFE, 0xFF, ..] => (UTF16_BE, 100),
        _ if b.len() > 1 && zeros(1) => (UTF16, 80),
        _ if b.len() > 1 && zeros(0) => (UTF16_BE, 80),
        _ if b.is_ascii() => (ASCII, 100),
        // Ein am Ende abgeschnittenes Zeichen spricht nicht gegen UTF-8
        _ if std::str::from_utf8(b).map_or_else(|e| e.error_len().is_none(), |_| true) => (UTF8, 95),
        _ => (LATIN, 60),
    }
}

/// Text des Programms: `size` nennt die Einheiten zu `unit` Byte, NULL oder -1 heißt „bis zum Nullzeichen“
unsafe fn input<'a>(p: *const u8, size: *const u32, unit: usize) -> &'a [u8] {
    if p.is_null() {
        return &[];
    }
    let n = match size.is_null().then_some(u32::MAX).unwrap_or_else(|| size.read_unaligned()) {
        u32::MAX if unit == 2 => wstr_len(p as *const u16),
        u32::MAX => (0..).take_while(|i| *p.add(*i) != 0).count(),
        n => n as usize,
    };
    std::slice::from_raw_parts(p, n * unit)
}
/// Gemeinsamer Teil aller Umsetzungen. `units`: Byte je Einheit von Quelle und Ziel.
/// S_FALSE, wenn es eine der Codepages nicht gibt; ohne Zielpuffer nur die nötige Größe.
#[allow(clippy::too_many_arguments)]
unsafe fn turn(
    (from, to): (u32, u32),
    units: (usize, usize),
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
    other: &Fallback,
) -> HResult {
    if dst_size.is_null() && !dst.is_null() {
        return E_INVALIDARG;
    }
    let text = input(src, src_size, units.0);
    let from = if from == DETECT { guess(text).0 } else { from };
    let (Some(from), Some(to)) = (find(from), find(to)) else {
        if !dst_size.is_null() {
            dst_size.write_unaligned(0);
        }
        return S_FALSE;
    };
    let room = if dst.is_null() { usize::MAX } else { dst_size.read_unaligned() as usize * units.1 };
    let (read, out) = run(from.id, to.id, text, room, other);
    if !dst.is_null() {
        std::ptr::copy_nonoverlapping(out.as_ptr(), dst, out.len());
        // Nur beim wirklichen Umsetzen melden, wie viel gelesen ist: Der Aufruf für die Größe lässt es stehen
        if !src_size.is_null() {
            src_size.write_unaligned((read / units.0) as u32);
        }
    }
    if !dst_size.is_null() {
        dst_size.write_unaligned((out.len() / units.1) as u32);
    }
    S_OK
}
/// Byte je Einheit, in denen IMultiLanguage::ConvertString zählt: immer eins
const BYTES: (usize, usize) = (1, 1);

unsafe extern "win64" fn convertible(_: usize, from: u32, to: u32) -> HResult {
    IsConvertINetStringAvailable(from, to)
}
unsafe extern "win64" fn convert(
    _: usize,
    mode: *mut u32,
    from: u32,
    to: u32,
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
) -> HResult {
    ConvertINetString(mode, from, to, src, src_size, dst, dst_size)
}
unsafe extern "win64" fn to_unicode(
    _: usize,
    mode: *mut u32,
    from: u32,
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
) -> HResult {
    ConvertINetMultiByteToUnicode(mode, from, src, src_size, dst, dst_size)
}
unsafe extern "win64" fn from_unicode(
    _: usize,
    mode: *mut u32,
    to: u32,
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
) -> HResult {
    ConvertINetUnicodeToMultiByte(mode, to, src, src_size, dst, dst_size)
}
/// Zwischen zwei Aufrufen bleibt nichts liegen, also gibt es nichts zurückzusetzen
extern "win64" fn convert_reset(_: usize) -> HResult {
    S_OK
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn to_unicode_ex(
    _: usize,
    _mode: *mut u32,
    from: u32,
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
    flags: u32,
    other: *const u16,
) -> HResult {
    turn((from, UTF16), (1, 2), src, src_size, dst, dst_size, &Fallback::new(flags, other))
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn from_unicode_ex(
    _: usize,
    _mode: *mut u32,
    to: u32,
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
    flags: u32,
    other: *const u16,
) -> HResult {
    turn((UTF16, to), (2, 1), src, src_size, dst, dst_size, &Fallback::new(flags, other))
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn convert_stream(
    _: usize,
    _mode: *mut u32,
    flags: u32,
    other: *const u16,
    from: u32,
    to: u32,
    input: usize,
    output: usize,
) -> HResult {
    if input == 0 || output == 0 {
        return E_INVALIDARG;
    }
    let text = wic::drain(input);
    let from = if from == DETECT { guess(&text).0 } else { from };
    let (Some(from), Some(to)) = (find(from), find(to)) else { return S_FALSE };
    let out = run(from.id, to.id, &text, usize::MAX, &Fallback::new(flags, other)).1;
    msxml::write_stream(output, &out)
}

// ---- Codepage erkennen -----------------------------------------------------------------------------------

/// DetectEncodingInfo: Sprache (0: unbekannt), Codepage, Anteil und Sicherheit in Prozent
unsafe fn put_guess(text: &[u8], out: *mut i32, count: *mut i32) -> HResult {
    if out.is_null() || count.is_null() || count.read_unaligned() < 1 {
        return E_INVALIDARG;
    }
    if text.is_empty() {
        count.write_unaligned(0);
        return E_FAIL;
    }
    let (cp, sure) = guess(text);
    for (i, v) in [0, cp as i32, 100, sure].into_iter().enumerate() {
        out.add(i).write_unaligned(v);
    }
    count.write_unaligned(1);
    S_OK
}
unsafe extern "win64" fn detect_input(
    _: usize,
    _flags: u32,
    _wish: u32,
    src: *const u8,
    size: *mut u32,
    out: *mut i32,
    count: *mut i32,
) -> HResult {
    if src.is_null() {
        return E_INVALIDARG;
    }
    put_guess(input(src, size, 1), out, count)
}
/// Den Strom des Programms ganz lesen und an die Stelle von vorher zurückgehen
unsafe fn peek_stream(stream: usize) -> Vec<u8> {
    const SEEK: usize = 5;
    let at = heap::malloc(8) as *mut u64;
    at.write_unaligned(0);
    let seek = |to: u64, origin: usize, out: usize| {
        if crate::wow::active() {
            comrest::method(stream, SEEK, &[to as u32 as usize, (to >> 32) as usize, origin, out])
        } else {
            comrest::method(stream, SEEK, &[to as usize, origin, out])
        }
    };
    let known = seek(0, 1, at as usize) as i32 >= 0; // STREAM_SEEK_CUR
    let text = wic::drain(stream);
    if known {
        seek(at.read_unaligned(), 0, 0); // STREAM_SEEK_SET
    }
    heap::free(at as *mut u8);
    text
}
unsafe extern "win64" fn detect_stream(_: usize, _flags: u32, _wish: u32, stream: usize, out: *mut i32, count: *mut i32) -> HResult {
    if stream == 0 {
        return E_INVALIDARG;
    }
    put_guess(&peek_stream(stream), out, count)
}
/// Codepages, in denen der ganze Text Platz hat: erst die gewünschten, dann die übrigen
unsafe fn outbound(flags: u32, text: &[u8], wish: *const u32, wishes: u32, out: *mut u32, count: *mut u32) -> HResult {
    const PREFERRED_ONLY: u32 = 0x20;
    if out.is_null() || count.is_null() {
        return E_INVALIDARG;
    }
    let mut order: Vec<u32> =
        if wish.is_null() { Vec::new() } else { (0..wishes as usize).map(|i| wish.add(i).read_unaligned()).collect() };
    if flags & PREFERRED_ONLY == 0 || order.is_empty() {
        for cp in [ASCII, LATIN, 28591, UTF8, UTF16, UTF16_BE] {
            if !order.contains(&cp) {
                order.push(cp);
            }
        }
    }
    let units: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let fits = |cp: u32| {
        find(cp).is_some_and(|p| {
            char::decode_utf16(units.iter().copied())
                .all(|c| c.is_ok_and(|c| encode_one(p.id, c.encode_utf16(&mut [0; 2]), &mut Vec::new())))
        })
    };
    let found: Vec<u32> = order.into_iter().filter(|cp| fits(*cp)).take(count.read_unaligned() as usize).collect();
    found.iter().enumerate().for_each(|(i, cp)| out.add(i).write_unaligned(*cp));
    count.write_unaligned(found.len() as u32);
    if found.is_empty() {
        E_FAIL
    } else {
        S_OK
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn detect_outbound(
    _: usize,
    flags: u32,
    text: *const u8,
    len: u32,
    wish: *const u32,
    wishes: u32,
    out: *mut u32,
    count: *mut u32,
    _special: *const u16,
) -> HResult {
    if text.is_null() {
        return E_INVALIDARG;
    }
    outbound(flags, input(text, &len, 2), wish, wishes, out, count)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn detect_outbound_stream(
    _: usize,
    flags: u32,
    stream: usize,
    wish: *const u32,
    wishes: u32,
    out: *mut u32,
    count: *mut u32,
    _special: *const u16,
) -> HResult {
    if stream == 0 {
        return E_INVALIDARG;
    }
    outbound(flags, &peek_stream(stream), wish, wishes, out, count)
}

// ---- Angaben zu Codepages --------------------------------------------------------------------------------

/// Text mit fester Länge für eine Struktur, mit Nullen aufgefüllt
fn field(text: &str, len: usize) -> impl Iterator<Item = u8> {
    let units: Vec<u16> = text.encode_utf16().take(len - 1).collect();
    (0..len).flat_map(move |i| units.get(i).copied().unwrap_or(0).to_le_bytes())
}
fn name(p: &Page, lang: u32) -> &'static str {
    p.names[nls::german(lang) as usize]
}
/// MIMECPINFO
fn page_bytes(p: &Page, lang: u32) -> Vec<u8> {
    // Lesen, Schreiben und Anzeigen in Post und Browser, vorhanden: MIMECONTF_MAILNEWS, BROWSER, MINIMAL, IMPORT,
    // SAVABLE_MAILNEWS, SAVABLE_BROWSER, EXPORT, VALID, VALID_NLS, MIME_LATEST
    const FLAGS: u32 = 0x2006_070F;
    let mut b: Vec<u8> = [FLAGS, p.id, p.family].iter().flat_map(|n| n.to_le_bytes()).collect();
    b.extend(field(name(p, lang), 64));
    (0..3).for_each(|_| b.extend(field(p.charset, 50)));
    b.extend(field("Courier New", 32));
    b.extend(field("Times New Roman", 32));
    b.extend([0; 4]); // ANSI_CHARSET, aufgefüllt
    b
}
unsafe fn put_bytes(out: *mut u8, b: &[u8]) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
    S_OK
}
unsafe fn put_number(out: *mut u32, n: u32) -> HResult {
    put_bytes(out as *mut u8, &n.to_le_bytes())
}
unsafe extern "win64" fn page_count(_: usize, out: *mut u32) -> HResult {
    put_number(out, ALL.len() as u32)
}
unsafe extern "win64" fn page_info1(this: usize, cp: u32, out: *mut u8) -> HResult {
    page_info(this, cp, 0, out)
}
unsafe extern "win64" fn page_info(_: usize, cp: u32, lang: u32, out: *mut u8) -> HResult {
    find(cp).map_or(E_FAIL, |p| put_bytes(out, &page_bytes(p, lang & 0xFFFF)))
}
unsafe extern "win64" fn family(_: usize, cp: u32, out: *mut u32) -> HResult {
    find(cp).map_or(E_FAIL, |p| put_number(out, p.family))
}
/// MIMECSETINFO: Windows-Codepage, Codepage im Netz, Name
unsafe extern "win64" fn charset_info(_: usize, name: *const u16, out: *mut u8) -> HResult {
    let Some(name) = fs::str_w(name) else { return E_INVALIDARG };
    let Some(p) = by_charset(&name) else { return E_FAIL };
    let mut b: Vec<u8> = [p.family, p.id].iter().flat_map(|n| n.to_le_bytes()).collect();
    b.extend(field(&name, 50));
    put_bytes(out, &b)
}
extern "win64" fn validate_page(_: usize, cp: u32, _hwnd: usize) -> HResult {
    find(cp).map_or(E_FAIL, |_| S_OK)
}
extern "win64" fn validate_page_ex(this: usize, cp: u32, hwnd: usize, _flags: u32) -> HResult {
    validate_page(this, cp, hwnd)
}
unsafe extern "win64" fn page_description(_: usize, cp: u32, lang: u32, out: *mut u16, room: i32) -> HResult {
    let Some(p) = find(cp) else { return E_FAIL };
    if out.is_null() || room < 1 {
        return E_INVALIDARG;
    }
    put_bytes(out as *mut u8, &field(name(p, lang), room as usize).collect::<Vec<_>>())
}
extern "win64" fn installable(_: usize, cp: u32) -> HResult {
    find(cp).map_or(S_FALSE, |_| S_OK)
}
extern "win64" fn mime_source(_: usize, _source: u32) -> HResult {
    S_OK // es gibt nur die eingebaute Liste
}
extern "win64" fn script_count(_: usize, _out: *mut u32) -> HResult {
    E_NOTIMPL
}
unsafe extern "win64" fn enum_scripts(_: usize, _flags: u32, _lang: u32, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}

// ---- Sprachkennungen nach RFC 1766 -----------------------------------------------------------------------

/// Kennung wie in Microsofts Tabelle: Die Hauptregion steht ohne Land, außer bei Englisch
fn tag(locale: &str) -> String {
    let low = locale.to_ascii_lowercase();
    match low.split_once('-') {
        Some((lang, land)) if lang == land => lang.to_owned(),
        _ => low,
    }
}
fn tag_of(lcid: u32) -> Option<String> {
    nls::locale_of(lcid).map(|l| tag(&l))
}
fn lcid_of(text: &str) -> Option<u32> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: mit Nullzeichen abgeschlossen; NULL und "" (eigene Bedeutung) kommen nicht vor
    unsafe { (!text.is_empty()).then(|| nls::lcid_of(wide.as_ptr())).flatten() }
}
/// RFC1766INFO: LCID, Kennung, Name
fn tag_bytes(lcid: u32) -> Option<Vec<u8>> {
    const LOCALE_SLANGUAGE: u32 = 2;
    let mut b = lcid.to_le_bytes().to_vec();
    b.extend(field(&tag_of(lcid)?, 6));
    b.extend(field(&nls::locale_value(lcid, LOCALE_SLANGUAGE).or_else(|| nls::locale_of(lcid))?, 32));
    Some(b)
}
unsafe extern "win64" fn tag_from_lcid(_: usize, lcid: u32, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let Some(t) = tag_of(lcid) else { return fail(out, E_FAIL) };
    crate::wow::put_ptr(out, oleaut32::bstr(&t));
    S_OK
}
unsafe extern "win64" fn lcid_from_tag(_: usize, out: *mut u32, text: *const u16) -> HResult {
    Rfc1766ToLcidW(out, text)
}
unsafe extern "win64" fn tag_info1(this: usize, lcid: u32, out: *mut u8) -> HResult {
    tag_info(this, lcid, 0, out)
}
unsafe extern "win64" fn tag_info(_: usize, lcid: u32, _lang: u32, out: *mut u8) -> HResult {
    tag_bytes(lcid).map_or(E_FAIL, |b| put_bytes(out, &b))
}

// ---- Aufzählungen ----------------------------------------------------------------------------------------

/// Aufzählung fertiger Strukturen
struct Rows {
    table: &'static [&'static Interface],
    list: Arc<Vec<Vec<u8>>>,
    at: Mutex<usize>,
}
impl Class for Rows {
    fn interfaces(&self) -> &'static [&'static Interface] {
        self.table
    }
}
unsafe extern "win64" fn enum_pages1(this: usize, flags: u32, out: *mut u8) -> HResult {
    enum_pages(this, flags, 0, out)
}
unsafe extern "win64" fn enum_pages(_: usize, _flags: u32, lang: u32, out: *mut u8) -> HResult {
    let list = ALL.iter().map(|p| page_bytes(p, lang & 0xFFFF)).collect();
    give(out, Rows { table: const { &[&PAGES] }, list: Arc::new(list), at: Mutex::new(0) })
}
unsafe extern "win64" fn enum_tags1(this: usize, out: *mut u8) -> HResult {
    enum_tags(this, 0, out)
}
unsafe extern "win64" fn enum_tags(_: usize, _lang: u32, out: *mut u8) -> HResult {
    let list = nls::locale_names().filter_map(|n| tag_bytes(lcid_of(n)?)).collect();
    give(out, Rows { table: const { &[&TAGS] }, list: Arc::new(list), at: Mutex::new(0) })
}
unsafe extern "win64" fn rows_clone(this: usize, out: *mut u8) -> HResult {
    let r = data::<Rows>(this);
    let at = *r.at.lock().unwrap();
    give(out, Rows { table: r.table, list: r.list.clone(), at: Mutex::new(at) })
}
unsafe extern "win64" fn rows_next(this: usize, n: u32, out: *mut u8, got: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let r = data::<Rows>(this);
    let mut at = r.at.lock().unwrap();
    let some = &r.list[*at..r.list.len().min(*at + n as usize)];
    some.iter().enumerate().for_each(|(i, b)| std::ptr::copy_nonoverlapping(b.as_ptr(), out.add(i * b.len()), b.len()));
    *at += some.len();
    if !got.is_null() {
        got.write_unaligned(some.len() as u32);
    }
    if some.len() == n as usize {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn rows_reset(this: usize) -> HResult {
    *data::<Rows>(this).at.lock().unwrap() = 0;
    S_OK
}
unsafe extern "win64" fn rows_skip(this: usize, n: u32) -> HResult {
    let r = data::<Rows>(this);
    skip_of(r.list.len(), &r.at, n)
}

// ---- IMLangConvertCharset --------------------------------------------------------------------------------

/// Quelle, Ziel, Eigenschaften (MLCONVCHAR)
struct Converter(Mutex<[u32; 3]>);
impl Class for Converter {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&CONVERTER] }
    }
}
unsafe extern "win64" fn create_converter(_: usize, from: u32, to: u32, property: u32, out: *mut u8) -> HResult {
    if IsConvertINetStringAvailable(from, to) != S_OK {
        return fail(out, S_FALSE);
    }
    give(out, Converter(Mutex::new([from, to, property])))
}
unsafe fn setup(this: usize) -> [u32; 3] {
    *data::<Converter>(this).0.lock().unwrap()
}
unsafe extern "win64" fn conv_init(this: usize, from: u32, to: u32, property: u32) -> HResult {
    if IsConvertINetStringAvailable(from, to) != S_OK {
        return S_FALSE;
    }
    *data::<Converter>(this).0.lock().unwrap() = [from, to, property];
    S_OK
}
unsafe extern "win64" fn conv_source(this: usize, out: *mut u32) -> HResult {
    put_number(out, setup(this)[0])
}
unsafe extern "win64" fn conv_target(this: usize, out: *mut u32) -> HResult {
    put_number(out, setup(this)[1])
}
unsafe extern "win64" fn conv_property(this: usize, out: *mut u32) -> HResult {
    put_number(out, setup(this)[2])
}
unsafe extern "win64" fn conv_bytes(this: usize, src: *const u8, src_size: *mut u32, dst: *mut u8, dst_size: *mut u32) -> HResult {
    let [from, to, flags] = setup(this);
    turn((from, to), BYTES, src, src_size, dst, dst_size, &Fallback::new(flags & !8, std::ptr::null()))
}
unsafe extern "win64" fn conv_to_unicode(this: usize, src: *const u8, src_size: *mut u32, dst: *mut u8, dst_size: *mut u32) -> HResult {
    turn((setup(this)[0], UTF16), (1, 2), src, src_size, dst, dst_size, &Fallback::default())
}
unsafe extern "win64" fn conv_from_unicode(this: usize, src: *const u8, src_size: *mut u32, dst: *mut u8, dst_size: *mut u32) -> HResult {
    let [_, to, flags] = setup(this);
    turn((UTF16, to), (2, 1), src, src_size, dst, dst_size, &Fallback::new(flags & !8, std::ptr::null()))
}

// ---- Funktionen von mlang.dll ----------------------------------------------------------------------------

unsafe extern "win64" fn ConvertINetString(
    _mode: *mut u32,
    from: u32,
    to: u32,
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
) -> HResult {
    turn((from, to), BYTES, src, src_size, dst, dst_size, &Fallback::default())
}
unsafe extern "win64" fn ConvertINetMultiByteToUnicode(
    _mode: *mut u32,
    from: u32,
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
) -> HResult {
    turn((from, UTF16), (1, 2), src, src_size, dst, dst_size, &Fallback::default())
}
unsafe extern "win64" fn ConvertINetUnicodeToMultiByte(
    _mode: *mut u32,
    to: u32,
    src: *const u8,
    src_size: *mut u32,
    dst: *mut u8,
    dst_size: *mut u32,
) -> HResult {
    turn((UTF16, to), (2, 1), src, src_size, dst, dst_size, &Fallback::default())
}
extern "win64" fn IsConvertINetStringAvailable(from: u32, to: u32) -> HResult {
    if (from == DETECT || find(from).is_some()) && find(to).is_some() {
        S_OK
    } else {
        S_FALSE
    }
}
unsafe extern "win64" fn LcidToRfc1766W(lcid: u32, out: *mut u16, room: i32) -> HResult {
    let Some(t) = tag_of(lcid) else { return E_FAIL };
    if out.is_null() || room as usize <= t.len() || room < 1 {
        return E_INVALIDARG;
    }
    put_bytes(out as *mut u8, &field(&t, t.len() + 1).collect::<Vec<_>>())
}
unsafe extern "win64" fn LcidToRfc1766A(lcid: u32, out: *mut u8, room: i32) -> HResult {
    let Some(t) = tag_of(lcid) else { return E_FAIL };
    if out.is_null() || room as usize <= t.len() || room < 1 {
        return E_INVALIDARG;
    }
    put_bytes(out, &[t.as_bytes(), &[0]].concat())
}
unsafe extern "win64" fn Rfc1766ToLcidW(out: *mut u32, text: *const u16) -> HResult {
    let Some(text) = fs::str_w(text) else { return E_INVALIDARG };
    lcid_of(&text).map_or(E_FAIL, |l| put_number(out, l))
}
unsafe extern "win64" fn Rfc1766ToLcidA(out: *mut u32, text: *const u8) -> HResult {
    let Some(text) = fs::str_a(text) else { return E_INVALIDARG };
    lcid_of(&text).map_or(E_FAIL, |l| put_number(out, l))
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        ConvertINetString,
        ConvertINetMultiByteToUnicode,
        ConvertINetUnicodeToMultiByte,
        IsConvertINetStringAvailable,
        LcidToRfc1766A,
        LcidToRfc1766W,
        Rfc1766ToLcidA,
        Rfc1766ToLcidW,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn umsetzen_und_erkennen() {
        let none = Fallback::default();
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        assert_eq!(run(UTF8, UTF16, "ä€😀".as_bytes(), usize::MAX, &none), (9, wide("ä€😀")));
        assert_eq!(run(UTF16, LATIN, &wide("ä€😀"), usize::MAX, &none), (8, b"\xE4\x80?".to_vec()));
        let entity = Fallback { entity: true, text: None };
        assert_eq!(run(UTF16, ASCII, &wide("a😀"), usize::MAX, &entity).1, b"a&#128512;");
        // Halbes Zeichen am Ende bleibt liegen, voller Puffer hält an
        assert_eq!(run(UTF8, UTF16, b"a\xC3", usize::MAX, &none).0, 1);
        assert_eq!(run(UTF8, UTF16, "äb".as_bytes(), 2, &none), (2, wide("ä")));
        assert_eq!(guess(b"abc").0, ASCII);
        assert_eq!(guess("größer".as_bytes()).0, UTF8);
        assert_eq!(guess(b"gr\xF6\xDFer").0, LATIN);
        assert_eq!(guess(&wide("Text")).0, UTF16);
    }
    #[test]
    fn sprachkennungen() {
        assert_eq!(["de-DE", "en-US", "de-AT"].map(tag), ["de", "en-us", "de-at"]);
        assert_eq!([lcid_of("de"), lcid_of("en-us"), lcid_of("")], [Some(0x407), Some(0x409), None]);
    }
}
