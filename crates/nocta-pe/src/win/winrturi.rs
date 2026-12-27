//! Internetadressen der Windows-Laufzeit: `Windows.Foundation.Uri`.
//!
//! Quellen: Microsoft-Dokumentation „Uri Class (Windows.Foundation)“ samt ihren Eigenschaften, „IStringable“;
//! RFC 3986 (Aufbau, relative Verweise); Reihenfolge der Methoden und Kennungen aus den Windows-Metadaten.
//!
//! Domain braucht die Liste öffentlicher Endungen, QueryParsed eine Aufzählung der Paare; beide fehlen (KI-PE-083).

use super::gfx::com::*;
use super::hstring;
use super::http::clean;
use super::weburl::{escape, known, split, unescape};
use super::winrtclass::{iids, trust, IAGILE, IFACTORY, IINSPECTABLE};

const IURI: Iid = guid(0x9e36_5e57, 0x48b2, 0x4160, 0x956f_c738_5120_bbfc);
const ICANONICAL: Iid = guid(0x758d_9661, 0x221c, 0x480f, 0xa339_5065_6673_f46f);
const ISTRINGABLE: Iid = guid(0x9636_9f54, 0x8eb6, 0x48f0, 0xabce_c1b2_11e6_27c3);
const IURIS: Iid = guid(0x44a9_796f, 0x723e, 0x4fdf, 0xa218_033e_75b0_c084);
const IESCAPE: Iid = guid(0xc1d4_32ba, 0xc824, 0x4452, 0xa7fd_512b_c3bb_e9a1);
pub(super) const NAME: &str = "Windows.Foundation.Uri";

// ---- Zerlegen und verbinden --------------------------------------------------------------------------------

#[derive(Clone, Default, PartialEq, Debug)]
struct Uri {
    /// So, wie das Programm sie angegeben hat
    raw: String,
    scheme: String,
    /// Steht hinter dem Protokoll `//`?
    slashes: bool,
    user: String,
    password: String,
    host: String,
    port: u16,
    path: String,
    /// samt `?` und `#`
    query: String,
    fragment: String,
}
impl Uri {
    fn parse(raw: &str) -> Option<Uri> {
        let units: Vec<u16> = raw.trim().encode_utf16().collect();
        let p = split(&units).ok()?;
        let part = |r: (usize, usize)| String::from_utf16_lossy(&units[r.0..r.1]);
        let scheme = part(p.scheme).to_ascii_lowercase();
        // Ein einzelner Buchstabe ist ein Laufwerk, kein Protokoll
        let legal =
            scheme.starts_with(|c: char| c.is_ascii_lowercase()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
        if !legal || scheme.len() < 2 {
            return None;
        }
        let slashes = units[p.scheme.1 + 1..].starts_with(&[b'/' as u16; 2]);
        let web = matches!(&scheme[..], "http" | "https" | "ftp");
        let host = part(p.host).to_ascii_lowercase();
        if web && host.is_empty() {
            return None;
        }
        let mut path = part(p.path);
        if web || scheme == "file" {
            path = path.replace('\\', "/");
        }
        if slashes {
            path = if path.is_empty() && web { "/".into() } else { path };
            path = if path.is_empty() { path } else { clean(&path) };
        }
        let extra = part(p.extra);
        let (query, fragment) = extra.split_at(extra.find('#').unwrap_or(extra.len()));
        Some(Uri {
            raw: raw.into(),
            slashes,
            user: part(p.user),
            password: part(p.password),
            host,
            port: p.port,
            path: escape(&path),
            query: escape(query),
            fragment: escape(fragment),
            scheme,
        })
    }
    /// Verweis auflösen (RFC 3986, Abschnitt 5.2)
    fn join(&self, link: &str) -> Option<Uri> {
        let link = link.trim();
        if link.find(':').is_some_and(|c| c > 0 && link.find(['/', '?', '#']).is_none_or(|s| c < s)) {
            return Uri::parse(link);
        }
        if link.starts_with("//") {
            return Uri::parse(&format!("{}:{link}", self.scheme));
        }
        if !self.slashes && !link.starts_with('#') {
            return None; // „mailto:“ und „data:“ haben keinen Pfad, in dem man sich bewegen könnte
        }
        let (rest, mark) = link.split_at(link.find('#').unwrap_or(link.len()));
        let front = self.front(true);
        let whole = match rest.chars().next() {
            None => format!("{front}{}{}{mark}", self.path, self.query),
            Some('/') => format!("{front}{rest}{mark}"),
            Some('?') => format!("{front}{}{rest}{mark}", self.path),
            _ => {
                let folder = &self.path[..self.path.rfind('/').map_or(0, |i| i + 1)];
                format!("{front}{}{rest}{mark}", if folder.is_empty() { "/" } else { folder })
            }
        };
        Uri::parse(&whole)
    }
    /// Alles vor dem Pfad; `secrets`: mit Name und Passwort
    fn front(&self, secrets: bool) -> String {
        let mut s = format!("{}:", self.scheme);
        if self.slashes {
            s += "//";
            if secrets && !(self.user.is_empty() && self.password.is_empty()) {
                s += &self.user;
                if !self.password.is_empty() {
                    s += &format!(":{}", self.password);
                }
                s += "@";
            }
            s += &self.host;
            if self.port != known(&self.scheme).map_or(0, |k| k.1) {
                s += &format!(":{}", self.port);
            }
        }
        s
    }
    fn whole(&self, secrets: bool) -> String {
        format!("{}{}{}{}", self.front(secrets), self.path, self.query, self.fragment)
    }
    /// Endung des letzten Pfadteils samt Punkt
    fn extension(&self) -> &str {
        let last = &self.path[self.path.rfind('/').map_or(0, |i| i + 1)..];
        last.rfind('.').map_or("", |i| &last[i..])
    }
}

// ---- Objekte -----------------------------------------------------------------------------------------------

impl Class for Uri {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static ALL: [&Interface; 3] = [&URI, &CANONICAL, &STRINGABLE];
        &ALL
    }
}
interface!(URI, [IURI, IINSPECTABLE, IAGILE], {
    iids => b"www", uri_name => b"ww", trust => b"ww",
    text::<ABSOLUTE> => b"ww", text::<DISPLAY> => b"ww", missing => b"ww", text::<EXTENSION> => b"ww",
    text::<FRAGMENT> => b"ww", text::<HOST> => b"ww", text::<PASSWORD> => b"ww", text::<PATH> => b"ww",
    text::<QUERY> => b"ww", missing => b"ww", text::<RAW> => b"ww", text::<SCHEME> => b"ww",
    text::<USER> => b"ww", port => b"ww", suspicious => b"ww", equals => b"www", combine_uri => b"www",
});
interface!(CANONICAL, [ICANONICAL], {
    iids => b"www", uri_name => b"ww", trust => b"ww", text::<ABSOLUTE> => b"ww", text::<IRI> => b"ww",
});
interface!(STRINGABLE, [ISTRINGABLE], { iids => b"www", uri_name => b"ww", trust => b"ww", text::<ABSOLUTE> => b"ww" });

const ABSOLUTE: u8 = 0;
const DISPLAY: u8 = 1;
const EXTENSION: u8 = 2;
const FRAGMENT: u8 = 3;
const HOST: u8 = 4;
const PASSWORD: u8 = 5;
const PATH: u8 = 6;
const QUERY: u8 = 7;
const RAW: u8 = 8;
const SCHEME: u8 = 9;
const USER: u8 = 10;
const IRI: u8 = 11;

unsafe extern "win64" fn uri_name(_: usize, out: *mut u8) -> HResult {
    hstring::give(NAME, out)
}
unsafe extern "win64" fn text<const PART: u8>(this: usize, out: *mut u8) -> HResult {
    let u = data::<Uri>(this);
    let whole;
    let s = match PART {
        EXTENSION => u.extension(),
        FRAGMENT => &u.fragment,
        HOST => u.host.trim_matches(['[', ']']),
        PASSWORD => &u.password,
        PATH => &u.path,
        QUERY => &u.query,
        RAW => &u.raw,
        SCHEME => &u.scheme,
        USER => &u.user,
        _ => {
            whole = match PART {
                ABSOLUTE => u.whole(true),
                IRI => unescape(&u.whole(false)),
                _ => u.whole(false),
            };
            &whole
        }
    };
    hstring::give(s, out)
}
/// Domain und QueryParsed
unsafe extern "win64" fn missing(_: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}
unsafe extern "win64" fn port(this: usize, out: *mut i32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(data::<Uri>(this).port as i32);
    S_OK
}
/// Verdächtig heißt: Die Adresse ist falsch gebaut. Solche legt [`create_uri`] gar nicht erst an.
unsafe extern "win64" fn suspicious(_: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write(0);
    S_OK
}
unsafe extern "win64" fn equals(this: usize, other: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write(ours::<Uri>(other).is_some_and(|o| o.whole(true) == data::<Uri>(this).whole(true)) as u8);
    S_OK
}
unsafe fn give_uri(u: Option<Uri>, out: *mut u8) -> HResult {
    match u {
        Some(u) => give(out, u),
        None => fail(out, E_INVALIDARG),
    }
}
unsafe extern "win64" fn combine_uri(this: usize, link: usize, out: *mut u8) -> HResult {
    give_uri(data::<Uri>(this).join(&hstring::to_string(link)), out)
}

pub(super) struct Uris;
impl Class for Uris {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static ALL: [&Interface; 3] = [&URI_FACTORY, &URIS, &ESCAPE];
        &ALL
    }
}
interface!(URI_FACTORY, [IFACTORY, IINSPECTABLE, IAGILE], {
    iids => b"www", uri_name => b"ww", trust => b"ww", missing => b"ww",
});
interface!(URIS, [IURIS], {
    iids => b"www", uri_name => b"ww", trust => b"ww", create_uri => b"www", create_relative => b"wwww",
});
interface!(ESCAPE, [IESCAPE], {
    iids => b"www", uri_name => b"ww", trust => b"ww", unescape_part => b"www", escape_part => b"www",
});
unsafe extern "win64" fn create_uri(_: usize, s: usize, out: *mut u8) -> HResult {
    give_uri(Uri::parse(&hstring::to_string(s)), out)
}
unsafe extern "win64" fn create_relative(_: usize, base: usize, link: usize, out: *mut u8) -> HResult {
    give_uri(Uri::parse(&hstring::to_string(base)).and_then(|b| b.join(&hstring::to_string(link))), out)
}
unsafe extern "win64" fn unescape_part(_: usize, s: usize, out: *mut u8) -> HResult {
    hstring::give(&unescape(&hstring::to_string(s)), out)
}
/// Alles außer den „unreserved characters“ aus RFC 3986 ersetzen
unsafe extern "win64" fn escape_part(_: usize, s: usize, out: *mut u8) -> HResult {
    let mut t = String::new();
    for b in hstring::to_string(s).bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            t.push(b as char);
        } else {
            t += &format!("%{b:02X}");
        }
    }
    hstring::give(&t, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parts_and_links() {
        let u = Uri::parse("HTTPS://me:pw@Host.Example:443/a/./b c.png?x=1#y").unwrap();
        assert_eq!(u.whole(true), "https://me:pw@host.example/a/b%20c.png?x=1#y");
        assert_eq!(u.whole(false), "https://host.example/a/b%20c.png?x=1#y");
        assert_eq!((u.extension(), &u.query[..], &u.fragment[..], u.port), (".png", "?x=1", "#y", 443));
        let to = |b: &str, l: &str| Uri::parse(b).and_then(|b| b.join(l)).map(|u| u.whole(true));
        // Beispiele aus RFC 3986, Abschnitt 5.4
        let base = "http://a/b/c/d?q";
        for (link, want) in [
            ("g", "http://a/b/c/g"),
            ("./g/", "http://a/b/c/g/"),
            ("/g", "http://a/g"),
            ("//g", "http://g/"),
            ("?y", "http://a/b/c/d?y"),
            ("#s", "http://a/b/c/d?q#s"),
            ("../../g", "http://a/g"),
            ("g:h", "g:h"),
        ] {
            assert_eq!(to(base, link).as_deref(), if link == "g:h" { None } else { Some(want) }, "{link}");
        }
        assert_eq!(to("ms-appx:///Assets/a.svg", "b.svg").unwrap(), "ms-appx:///Assets/b.svg");
        assert_eq!(to("data:image/png;base64,AA+/=", "x"), None);
        assert_eq!(Uri::parse("data:image/png;base64,AA+/=").unwrap().whole(true), "data:image/png;base64,AA+/=");
        for bad in ["", "ohne", "C:\\x", "http://", "1a:b"] {
            assert_eq!(Uri::parse(bad), None, "{bad}");
        }
    }
}
