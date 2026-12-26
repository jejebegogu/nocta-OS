//! Einfache Werte (Zahlen, Zeiten, GUIDs, Texte) in der Schreibweise von XML Schema und zurück.

use super::*;

/// 9999-12-31T23:59:59.9999999 in 100-ns-Schritten seit dem Jahr 1
pub const MAX_TICKS: u64 = 3_155_378_975_999_999_999;
const SECOND: u64 = 10_000_000;
const DAY: u64 = 86_400 * SECOND;

pub fn base64(b: &[u8]) -> Res<Vec<u8>> {
    match super::super::crypt32::b64_decode(&String::from_utf8_lossy(b)) {
        Some(v) => Ok(v),
        None => bad("The text is not valid base64."),
    }
}
pub fn guid(s: &str) -> Option<[u8; 16]> {
    s.is_ascii().then(|| super::super::ole32::parse_guid(&format!("{{{s}}}"))).flatten()
}
pub fn guid_text(g: &[u8; 16]) -> String {
    super::super::ole32::guid_string(g.as_ptr()).trim_matches(['{', '}']).to_ascii_lowercase()
}
pub fn new_guid_text() -> String {
    let mut g = [0u8; 16];
    // SAFETY: 16 Bytes Platz
    unsafe { super::super::rpcrt4::UuidCreate(g.as_mut_ptr()) };
    guid_text(&g)
}

/// Tage seit 0001-01-01 im gregorianischen Kalender
fn days(y: u64, m: u64, d: u64) -> Option<u64> {
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let length = [31, 28 + leap as u64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > length[m as usize - 1] {
        return None;
    }
    let before = y - 1;
    Some(before * 365 + before / 4 - before / 100 + before / 400 + length[..m as usize - 1].iter().sum::<u64>() + d - 1)
}
/// Ziffern nach dem Komma als 100-ns-Schritte
fn fraction(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    format!("{:0<7}", &s[..s.len().min(7)]).parse().ok()
}
fn number(s: &str, digits: usize) -> Option<u64> {
    (s.len() == digits && s.bytes().all(|c| c.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}
/// `hh:mm:ss[.fffffff]`
fn clock(s: &str) -> Option<u64> {
    let (whole, part) = s.split_once('.').map_or((s, None), |(w, p)| (w, Some(p)));
    let p: Vec<&str> = whole.split(':').collect();
    let [h, m, sec] = p[..] else { return None };
    let (h, m, sec) = (number(h, 2)?, number(m, 2)?, number(sec, 2)?);
    if h > 24 || m > 59 || sec > 59 || (h == 24 && m + sec > 0) {
        return None;
    }
    Some((h * 3600 + m * 60 + sec) * SECOND + part.map_or(Some(0), fraction)?)
}
fn clock_text(t: u64) -> String {
    let s = t / SECOND;
    let f = t % SECOND;
    let part = if f == 0 { String::new() } else { format!(".{f:07}").trim_end_matches('0').to_string() };
    format!("{:02}:{:02}:{:02}{part}", s / 3600, s / 60 % 60, s % 60)
}
/// WS_DATETIME: Ticks (UTC) und Format (0 UTC, 1 mit Zeitverschiebung, 2 ohne Angabe)
pub fn datetime(s: &str) -> Option<(u64, u32)> {
    if !s.is_ascii() {
        return None;
    }
    let (date, time) = s.split_once('T')?;
    let d: Vec<&str> = date.split('-').collect();
    let [y, m, d] = d[..] else { return None };
    let day = days(number(y, 4)?, number(m, 2)?, number(d, 2)?)? * DAY;
    if let Some(t) = time.strip_suffix('Z') {
        return Some((day + clock(t)?, 0));
    }
    if let Some(i) = time.rfind(['+', '-']) {
        let (h, m) = time[i + 1..].split_once(':')?;
        let shift = (number(h, 2)? * 60 + number(m, 2)?) * 60 * SECOND;
        let local = day + clock(&time[..i])?;
        let utc = if time.as_bytes()[i] == b'+' { local.checked_sub(shift)? } else { local + shift };
        return Some((utc, 1));
    }
    Some((day + clock(time)?, 2))
}
pub fn datetime_text(ticks: u64, format: u32) -> Option<String> {
    if ticks > MAX_TICKS || format > 2 {
        return None;
    }
    let mut left = ticks / DAY;
    let (mut y, mut m) = (left / 366 + 1, 1);
    while days(y + 1, 1, 1).is_some_and(|d| d <= left) {
        y += 1;
    }
    while m < 12 && days(y, m + 1, 1).is_some_and(|d| d <= left) {
        m += 1;
    }
    left -= days(y, m, 1)?;
    // Mit Verschiebung schreibt Nocta die Weltzeit, das ist derselbe Zeitpunkt
    let end = ["Z", "+00:00", ""][format as usize];
    Some(format!("{y:04}-{m:02}-{:02}T{}{end}", left + 1, clock_text(ticks % DAY)))
}
/// WS_TIMESPAN: `[-][d.]hh:mm:ss[.fffffff]`
pub fn timespan(s: &str) -> Option<i64> {
    let (negative, s) = s.strip_prefix('-').map_or((false, s), |s| (true, s));
    let colon = s.find(':')?;
    let (d, rest) = match s[..colon].split_once('.') {
        Some((d, _)) => (d.parse::<u64>().ok()?, &s[d.len() + 1..]),
        None => (0, s),
    };
    let t = i64::try_from(d.checked_mul(DAY)?.checked_add(clock(rest)?)?).ok()?;
    Some(if negative { -t } else { t })
}
pub fn timespan_text(t: i64) -> String {
    let u = t.unsigned_abs();
    let d = if u >= DAY { format!("{}.", u / DAY) } else { String::new() };
    format!("{}{d}{}", if t < 0 { "-" } else { "" }, clock_text(u % DAY))
}
/// WS_DURATION: negativ, Jahre, Monate, Tage, Stunden, Minuten, Sekunden, Millisekunden, Ticks (100 ns)
pub fn duration(s: &str) -> Option<[u32; 9]> {
    let (negative, s) = s.strip_prefix('-').map_or((0, s), |s| (1, s));
    let s = s.strip_prefix('P')?;
    let (date, time) = s.split_once('T').map_or((s, None), |(d, t)| (d, Some(t)));
    let mut v = [negative, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut any = false;
    let mut part = |text: &str, units: &str, first: usize| -> Option<()> {
        let (mut rest, mut from) = (text, 0);
        while !rest.is_empty() {
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
            let unit = rest[end..].chars().next()?;
            let at = from + units[from..].find(unit)?;
            match rest[..end].split_once('.') {
                Some((w, f)) if unit == 'S' => {
                    let t = fraction(f)? as u32;
                    (v[6], v[7], v[8]) = (w.parse().ok()?, t / 10_000, t % 10_000);
                }
                Some(_) => return None,
                None => v[first + at] = rest[..end].parse().ok()?,
            }
            any = true;
            from = at + 1;
            rest = &rest[end + 1..];
        }
        Some(())
    };
    part(date, "YMD", 1)?;
    if let Some(t) = time {
        if t.is_empty() {
            return None;
        }
        part(t, "HMS", 4)?;
    }
    any.then_some(v)
}
pub fn duration_text(v: &[u32; 9]) -> String {
    let mut s = String::from(if v[0] != 0 { "-P" } else { "P" });
    for (n, u) in [(v[1], 'Y'), (v[2], 'M'), (v[3], 'D')] {
        if n != 0 {
            s.push_str(&format!("{n}{u}"));
        }
    }
    let part = v[7] * 10_000 + v[8];
    let nothing = v[1..].iter().all(|n| *n == 0);
    if v[4] | v[5] | v[6] | part != 0 || nothing {
        s.push('T');
        for (n, u) in [(v[4], 'H'), (v[5], 'M')] {
            if n != 0 {
                s.push_str(&format!("{n}{u}"));
            }
        }
        if v[6] | part != 0 || nothing {
            let f = if part == 0 { String::new() } else { format!(".{part:07}").trim_end_matches('0').to_string() };
            s.push_str(&format!("{}{f}S", v[6]));
        }
    }
    s
}
/// DECIMAL: reserviert, Nachkommastellen, Vorzeichen, obere 32 Bit, untere 64 Bit
pub fn decimal(s: &str) -> Option<[u8; 16]> {
    let (negative, s) = match s.strip_prefix('-') {
        Some(s) => (true, s),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (whole, part) = s.split_once('.').unwrap_or((s, ""));
    let digits = format!("{whole}{part}");
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) || part.len() > 28 {
        return None;
    }
    let v: u128 = digits.parse().ok().filter(|v: &u128| v >> 96 == 0)?;
    let mut d = [0u8; 16];
    d[2] = part.len() as u8;
    d[3] = if negative { 0x80 } else { 0 };
    d[4..8].copy_from_slice(&((v >> 64) as u32).to_le_bytes());
    d[8..].copy_from_slice(&(v as u64).to_le_bytes());
    Some(d)
}
pub fn decimal_text(d: &[u8; 16]) -> String {
    let high = u32::from_le_bytes([d[4], d[5], d[6], d[7]]) as u128;
    let low = u64::from_le_bytes(d[8..].try_into().expect("acht Bytes")) as u128;
    let scale = d[2] as usize;
    let digits = format!("{:0>1$}", high << 64 | low, scale + 1);
    let (whole, part) = digits.split_at(digits.len() - scale);
    format!("{}{whole}{}{part}", if d[3] & 0x80 != 0 { "-" } else { "" }, if scale > 0 { "." } else { "" })
}
pub fn float(s: &str) -> Option<f64> {
    match s {
        "INF" => Some(f64::INFINITY),
        "-INF" => Some(f64::NEG_INFINITY),
        "NaN" => Some(f64::NAN),
        // „inf“ und „nan“ kennt Rust, XML Schema aber nicht
        _ if s.bytes().any(|c| c.is_ascii_alphabetic() && !matches!(c, b'e' | b'E')) => None,
        _ => s.parse().ok(),
    }
}
pub fn float_text<T: std::fmt::Display + Into<f64> + Copy>(v: T) -> String {
    let f: f64 = v.into();
    match () {
        _ if f.is_nan() => "NaN".into(),
        _ if f.is_infinite() => if f > 0.0 { "INF" } else { "-INF" }.into(),
        _ => v.to_string(),
    }
}
