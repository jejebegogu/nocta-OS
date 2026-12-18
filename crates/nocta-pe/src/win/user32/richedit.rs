//! RichEdit (Klassen RICHEDIT50W, RichEdit20W/A, RICHEDIT) auf Grundlage des EDIT-Steuerelements.
//!
//! Text kommt per WM_SETTEXT, EM_SETTEXTEX oder EM_STREAMIN, auch als RTF. RTF wird in reinen
//! Text übersetzt (Absätze, Tabulatoren, Sonderzeichen, \u- und \'hh-Zeichen); Formatierung
//! (Schriften, Farben, Fettdruck, Absatzformate) wird noch nicht dargestellt: EM_SETCHARFORMAT und
//! EM_SETPARAFORMAT melden Misserfolg (KNOWN_ISSUES KI-PE-017).

use super::controls::{edit_proc, info, with_charset};
use super::*;

const EM_EXGETSEL: u32 = 0x0434;
const EM_EXLIMITTEXT: u32 = 0x0435;
const EM_EXSETSEL: u32 = 0x0437;
const EM_GETEVENTMASK: u32 = 0x043B;
const EM_SETBKGNDCOLOR: u32 = 0x0443;
const EM_SETCHARFORMAT: u32 = 0x0444;
const EM_SETEVENTMASK: u32 = 0x0445;
const EM_SETPARAFORMAT: u32 = 0x0447;
const EM_SETTARGETDEVICE: u32 = 0x0448;
const EM_STREAMIN: u32 = 0x0449;
const EM_STREAMOUT: u32 = 0x044A;
const EM_GETCHARFORMAT: u32 = 0x043A;
const EM_GETPARAFORMAT: u32 = 0x043D;
const EM_SETOPTIONS: u32 = 0x044D;
const EM_GETOPTIONS: u32 = 0x044E;
const EM_AUTOURLDETECT: u32 = 0x045B;
const EM_GETTEXTEX: u32 = 0x045E;
const EM_GETTEXTLENGTHEX: u32 = 0x045F;
const EM_SETTEXTEX: u32 = 0x0461;
const EM_SETUNDOLIMIT: u32 = 0x0452;
const EM_SETLANGOPTIONS: u32 = 0x0478;
const EM_GETLANGOPTIONS: u32 = 0x0479;
const EM_SETTYPOGRAPHYOPTIONS: u32 = 0x04CA;

const SF_RTF: usize = 2;
const SF_UNICODE: usize = 0x10;
const SFF_SELECTION: usize = 0x8000;

#[derive(Default, Clone, Copy)]
struct State {
    events: u32,
    options: u32,
    bk: u32,
    lang: u32,
}
static STATE: Mutex<Option<HashMap<usize, State>>> = Mutex::new(None);
fn state<R>(hwnd: usize, f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

// ---- RTF → Text ------------------------------------------------------------------------------

/// Windows-1252 für \'hh (0x80…0x9F weichen von Latin-1 ab)
fn cp1252(b: u8) -> char {
    const HI: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90,
        0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    if (0x80..0xA0).contains(&b) {
        char::from_u32(HI[(b - 0x80) as usize] as u32).unwrap_or('?')
    } else {
        b as char
    }
}

/// Ziele, deren Inhalt kein Fließtext ist
const SKIP: [&str; 22] = [
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "header",
    "footer",
    "headerl",
    "headerr",
    "footerl",
    "footerr",
    "generator",
    "listtable",
    "listoverridetable",
    "rsidtbl",
    "themedata",
    "colorschememapping",
    "latentstyles",
    "datastore",
    "xmlnstbl",
    "filetbl",
];

/// Übersetzt RTF in reinen Text (Zeilenenden \r\n wie im EDIT-Steuerelement)
pub(crate) fn rtf_to_text(src: &[u8]) -> String {
    let mut out = String::new();
    // Je Gruppe: (überspringen, \uc-Wert)
    let mut stack: Vec<(bool, usize)> = vec![(false, 1)];
    let mut skip_next = 0usize; // Ersatzzeichen nach \uN
    let mut i = 0;
    let n = src.len();
    let top = |s: &Vec<(bool, usize)>| *s.last().unwrap_or(&(false, 1));
    while i < n {
        let c = src[i];
        match c {
            b'{' => {
                let t = top(&stack);
                stack.push(t);
                // „{\*\ziel …}“: unbekanntes optionales Ziel überspringen
                if src.get(i + 1..i + 3) == Some(b"\\*") {
                    stack.last_mut().unwrap().0 = true;
                }
                i += 1;
            }
            b'}' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&d) = src.get(i) else { break };
                if d.is_ascii_alphabetic() {
                    let s = i;
                    while i < n && src[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = std::str::from_utf8(&src[s..i]).unwrap_or("");
                    let ns = i;
                    if i < n && (src[i] == b'-' || src[i].is_ascii_digit()) {
                        i += 1;
                        while i < n && src[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    let param: Option<i32> = std::str::from_utf8(&src[ns..i]).ok().and_then(|p| p.parse().ok());
                    if i < n && src[i] == b' ' {
                        i += 1;
                    }
                    let (skipping, uc) = top(&stack);
                    if SKIP.contains(&word) {
                        stack.last_mut().unwrap().0 = true;
                        continue;
                    }
                    if word == "uc" {
                        stack.last_mut().unwrap().1 = param.unwrap_or(1).max(0) as usize;
                        continue;
                    }
                    if skipping {
                        continue;
                    }
                    let ch: Option<&str> = match word {
                        "par" | "line" | "sect" | "page" => Some("\r\n"),
                        "tab" => Some("\t"),
                        "emdash" => Some("\u{2014}"),
                        "endash" => Some("\u{2013}"),
                        "bullet" => Some("\u{2022}"),
                        "lquote" => Some("\u{2018}"),
                        "rquote" => Some("\u{2019}"),
                        "ldblquote" => Some("\u{201C}"),
                        "rdblquote" => Some("\u{201D}"),
                        "emspace" | "enspace" | "qmspace" => Some(" "),
                        _ => None,
                    };
                    if let Some(t) = ch {
                        out.push_str(t);
                    } else if word == "u" {
                        if let Some(v) = param {
                            let v = if v < 0 { v + 65536 } else { v } as u32;
                            out.push(char::from_u32(v).unwrap_or('\u{FFFD}'));
                            skip_next = uc;
                        }
                    }
                } else {
                    i += 1;
                    let skipping = top(&stack).0;
                    match d {
                        b'\'' => {
                            let h =
                                src.get(i..i + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                            i += 2;
                            if let Some(b) = h {
                                if skip_next > 0 {
                                    skip_next -= 1;
                                } else if !skipping {
                                    out.push(cp1252(b));
                                }
                            }
                        }
                        b'\\' | b'{' | b'}' if !skipping => {
                            if skip_next > 0 {
                                skip_next -= 1;
                            } else {
                                out.push(d as char);
                            }
                        }
                        b'~' if !skipping => out.push('\u{A0}'),
                        b'_' if !skipping => out.push('\u{2011}'),
                        b'\r' | b'\n' if !skipping => out.push_str("\r\n"), // „\“ + Zeilenende = \par
                        _ => {}
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                if skip_next > 0 {
                    skip_next -= 1;
                } else if !top(&stack).0 {
                    out.push(cp1252(c));
                }
                i += 1;
            }
        }
    }
    out
}

/// Reiner Text als einfaches RTF (für EM_STREAMOUT mit SF_RTF)
fn text_to_rtf(t: &str) -> String {
    let mut s = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0 ");
    for ch in t.chars() {
        match ch {
            '\\' | '{' | '}' => {
                s.push('\\');
                s.push(ch);
            }
            '\r' => {}
            '\n' => s.push_str("\\par\r\n"),
            '\t' => s.push_str("\\tab "),
            c if (c as u32) < 0x80 => s.push(c),
            c => {
                for u in c.encode_utf16(&mut [0; 2]) {
                    s.push_str(&format!("\\u{}?", *u as i16));
                }
            }
        }
    }
    s.push('}');
    s
}

fn is_rtf(b: &[u8]) -> bool {
    b.starts_with(b"{\\rtf")
}
fn set_plain(hwnd: usize, t: &str) {
    let w: Vec<u16> = t.encode_utf16().chain(std::iter::once(0)).collect();
    with_charset(true, || edit_proc(hwnd, WM_SETTEXT, 0, w.as_ptr() as isize));
}
fn replace_sel(hwnd: usize, t: &str) {
    let w: Vec<u16> = t.encode_utf16().chain(std::iter::once(0)).collect();
    with_charset(true, || edit_proc(hwnd, 0x00C2, 1, w.as_ptr() as isize)); // EM_REPLACESEL
}
/// Text aus Bytes: RTF, UTF-16 oder ANSI (Codepage des Systems: UTF-8)
fn decode(bytes: &[u8], unicode: bool) -> String {
    if is_rtf(bytes) {
        rtf_to_text(bytes)
    } else if unicode {
        let w: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&w)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// EDITSTREAM: dwCookie (DWORD_PTR), dwError (DWORD), pfnCallback – in Programmbreite.
/// richedit.h packt seine Strukturen auf 4 Byte: pfnCallback liegt direkt hinter dwError.
unsafe fn editstream(es: *mut u8) -> (usize, *mut u32, usize) {
    let ps = crate::wow::ptr_size();
    let cookie = crate::wow::get_ptr(es);
    let err = es.add(ps) as *mut u32;
    let cb = crate::wow::get_ptr(es.add(ps + 4));
    (cookie, err, cb)
}
unsafe fn stream_in(hwnd: usize, flags: usize, es: *mut u8) -> isize {
    let (cookie, err, cb) = editstream(es);
    if cb == 0 {
        return 0;
    }
    let mut data = Vec::new();
    let mut buf = vec![0u8; 4096];
    let mut got = Box::new(0i32);
    loop {
        *got = 0;
        let r = crate::wow::call_app(cb, &[cookie, buf.as_mut_ptr() as usize, buf.len(), &mut *got as *mut i32 as usize]) as u32;
        if r != 0 {
            *err = r;
            break;
        }
        if *got <= 0 {
            break;
        }
        data.extend_from_slice(&buf[..(*got as usize).min(buf.len())]);
    }
    let text = if flags & SF_RTF != 0 && is_rtf(&data) { rtf_to_text(&data) } else { decode(&data, flags & SF_UNICODE != 0) };
    // Zeilenenden vereinheitlichen
    let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
    if flags & SFF_SELECTION != 0 {
        replace_sel(hwnd, &text);
    } else {
        set_plain(hwnd, &text);
    }
    text.chars().count() as isize
}
unsafe fn stream_out(hwnd: usize, flags: usize, es: *mut u8) -> isize {
    let (cookie, err, cb) = editstream(es);
    if cb == 0 {
        return 0;
    }
    let t = info(hwnd).map(|i| i.title).unwrap_or_default();
    let bytes: Vec<u8> = if flags & SF_RTF != 0 {
        text_to_rtf(&t).into_bytes()
    } else if flags & SF_UNICODE != 0 {
        t.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
    } else {
        t.into_bytes()
    };
    let mut done = Box::new(0i32);
    let mut off = 0;
    while off < bytes.len() {
        let mut chunk = bytes[off..(off + 4096).min(bytes.len())].to_vec();
        *done = 0;
        let r = crate::wow::call_app(cb, &[cookie, chunk.as_mut_ptr() as usize, chunk.len(), &mut *done as *mut i32 as usize]) as u32;
        if r != 0 {
            *err = r;
            break;
        }
        if *done <= 0 {
            break;
        }
        off += *done as usize;
    }
    off as isize
}

pub extern "win64" fn richedit_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_SETTEXT if lp != 0 => {
            // SAFETY: Zeichenkette des Programms (A oder W je nach Aufruf)
            let t = unsafe {
                if controls::wide() {
                    str_w(lp as *const u16)
                } else {
                    str_a(lp as *const u8)
                }
            };
            if t.starts_with("{\\rtf") {
                set_plain(hwnd, &rtf_to_text(t.as_bytes()));
                return 1;
            }
            edit_proc(hwnd, msg, wp, lp)
        }
        // SAFETY (alle folgenden): Strukturen und Zeichenketten des Programms laut Nachricht
        EM_STREAMIN => unsafe { stream_in(hwnd, wp, lp as *mut u8) },
        EM_STREAMOUT => unsafe { stream_out(hwnd, wp, lp as *mut u8) },
        EM_SETTEXTEX => unsafe {
            // SETTEXTEX: flags (ST_SELECTION = 2), codepage (1200 = UTF-16)
            let (flags, cp) = if wp != 0 { (*(wp as *const u32), *(wp as *const u32).add(1)) } else { (0, 1200) };
            let t = if lp == 0 {
                String::new()
            } else if cp == 1200 {
                str_w(lp as *const u16)
            } else {
                str_a(lp as *const u8)
            };
            let t = if t.starts_with("{\\rtf") { rtf_to_text(t.as_bytes()) } else { t };
            if flags & 2 != 0 {
                replace_sel(hwnd, &t);
            } else {
                set_plain(hwnd, &t);
            }
            1
        },
        EM_GETTEXTEX => unsafe {
            // GETTEXTEX: cb, flags, codepage, lpDefaultChar, lpUsedDefChar
            if wp == 0 || lp == 0 {
                return 0;
            }
            let cb = *(wp as *const u32) as usize;
            let cp = *(wp as *const u32).add(2);
            let t = info(hwnd).map(|i| i.title).unwrap_or_default();
            if cp == 1200 {
                let w: Vec<u16> = t.encode_utf16().take((cb / 2).saturating_sub(1)).collect();
                std::ptr::copy_nonoverlapping(w.as_ptr(), lp as *mut u16, w.len());
                *(lp as *mut u16).add(w.len()) = 0;
                w.len() as isize
            } else {
                let b: Vec<u8> = t.into_bytes().into_iter().take(cb.saturating_sub(1)).collect();
                std::ptr::copy_nonoverlapping(b.as_ptr(), lp as *mut u8, b.len());
                *(lp as *mut u8).add(b.len()) = 0;
                b.len() as isize
            }
        },
        EM_GETTEXTLENGTHEX => {
            let t = info(hwnd).map(|i| i.title).unwrap_or_default();
            // GETTEXTLENGTHEX: flags, codepage – Länge in Zeichen bzw. Bytes
            let cp = if wp != 0 { unsafe { *(wp as *const u32).add(1) } } else { 1200 };
            if cp == 1200 {
                t.encode_utf16().count() as isize
            } else {
                t.len() as isize
            }
        }
        EM_EXGETSEL => unsafe {
            let (mut s, mut e) = (0u32, 0u32);
            edit_proc(hwnd, 0x00B0, &mut s as *mut u32 as usize, &mut e as *mut u32 as isize);
            if lp != 0 {
                *(lp as *mut [i32; 2]) = [s as i32, e as i32];
            }
            0
        },
        EM_EXSETSEL => unsafe {
            if lp == 0 {
                return 0;
            }
            let [s, e] = *(lp as *const [i32; 2]);
            edit_proc(hwnd, 0x00B1, s as isize as usize, e as isize);
            e as isize
        },
        EM_EXLIMITTEXT => edit_proc(hwnd, 0x00C5, lp as usize, 0),
        EM_SETEVENTMASK => state(hwnd, |s| std::mem::replace(&mut s.events, lp as u32)) as isize,
        EM_GETEVENTMASK => state(hwnd, |s| s.events) as isize,
        EM_SETOPTIONS => state(hwnd, |s| {
            // ECOOP_SET 1, OR 2, AND 3, XOR 4
            s.options = match wp {
                1 => lp as u32,
                2 => s.options | lp as u32,
                3 => s.options & lp as u32,
                4 => s.options ^ lp as u32,
                _ => s.options,
            };
            s.options
        }) as isize,
        EM_GETOPTIONS => state(hwnd, |s| s.options) as isize,
        EM_SETLANGOPTIONS => {
            state(hwnd, |s| s.lang = lp as u32);
            1
        }
        EM_GETLANGOPTIONS => state(hwnd, |s| s.lang) as isize,
        // Hintergrundfarbe: gemerkt; gezeichnet wird mit der Farbe aus WM_CTLCOLOR* (KI-PE-017)
        EM_SETBKGNDCOLOR => state(hwnd, |s| std::mem::replace(&mut s.bk, lp as u32)) as isize,
        // Zeichen- und Absatzformate gibt es noch nicht: Misserfolg melden
        EM_SETCHARFORMAT | EM_SETPARAFORMAT | EM_GETCHARFORMAT | EM_GETPARAFORMAT => 0,
        // Automatische Verweiserkennung fehlt: E_NOTIMPL
        EM_AUTOURLDETECT => 0x8000_4001u32 as i32 as isize,
        // Umbruch am Fensterrand (hdc = 0) ist das Verhalten des mehrzeiligen Textfelds
        EM_SETTARGETDEVICE => (wp == 0) as isize,
        EM_SETUNDOLIMIT => 0, // kein Rückgängig-Speicher
        EM_SETTYPOGRAPHYOPTIONS => 0,
        WM_DESTROY => {
            STATE.lock().unwrap().get_or_insert_with(HashMap::new).remove(&hwnd);
            edit_proc(hwnd, msg, wp, lp)
        }
        _ => edit_proc(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtf_in_text() {
        let rtf = br"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fnil Tahoma;}}{\colortbl ;\red255\green0\blue0;}
{\*\generator Riched20 10.0;}\viewkind4\uc1\pard\f0\fs16 Lizenz f\'fcr \b Nocta\b0\par
Zeile 2\tab Ende \{x\}\par
\u8364?uro \emdash  fertig}";
        assert_eq!(rtf_to_text(rtf), "Lizenz f\u{fc}r Nocta\r\nZeile 2\tEnde {x}\r\n\u{20AC}uro \u{2014} fertig");
        assert!(text_to_rtf("a{b}\r\nc\u{20AC}").contains("a\\{b\\}\\par\r\nc\\u8364?"));
    }
}
