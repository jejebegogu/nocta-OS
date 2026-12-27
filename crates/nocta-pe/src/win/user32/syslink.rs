//! Text mit Verweisen (`SysLink`) aus comctl32.
//!
//! Quellen: Microsoft-Dokumentation „SysLink Control Reference“ (LM_*-Nachrichten, LITEM,
//! LHITTESTINFO, NMLINK, LWS_*-Stile). Der Fenstertext enthält Verweise in der Form
//! `<a href="ziel" id="name">Text</a>`; beide Angaben dürfen fehlen. Klick und Eingabetaste
//! melden sich beim Elternfenster als NM_CLICK und NM_RETURN, geöffnet wird nichts von selbst.
//! Nicht umgesetzt (KI-PE-093): LWS_USEVISUALSTYLE, LWS_USECUSTOMTEXT und LIS_HOTTRACK.

use super::super::gdi32::api as g;
use super::controls::{common, ctl_color, disabled, font_of, info, invalidate, paint, Info, ACCENT, TEXT, TEXT_DISABLED, WM_GETDLGCODE};
use super::nm::{rd_i32, wr_i32, Buf, HDR};
use super::taskdlg::{flow_runs, Piece};
use super::*;
use std::collections::HashMap;
use std::sync::Mutex;

pub const SYSLINK_ATOM: u16 = 0xC10C;
pub const NM_CLICK: i32 = -2;
pub const NM_RETURN: i32 = -4;

const WM_NOTIFY: u32 = 0x004E;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const LM_HITTEST: u32 = 0x0700;
/// LM_GETIDEALHEIGHT und LM_GETIDEALSIZE sind dieselbe Nachricht, lParam unterscheidet sie.
const LM_GETIDEALSIZE: u32 = 0x0701;
const LM_SETITEM: u32 = 0x0702;
const LM_GETITEM: u32 = 0x0703;

const LWS_IGNORERETURN: u32 = 0x2;
const LWS_RIGHT: u32 = 0x20;

const LIF_ITEMINDEX: u32 = 0x1;
const LIF_STATE: u32 = 0x2;
const LIF_ITEMID: u32 = 0x4;
const LIF_URL: u32 = 0x8;

const LIS_FOCUSED: u32 = 0x1;
const LIS_ENABLED: u32 = 0x2;
const LIS_VISITED: u32 = 0x4;
/// Der Verweis hat die Farbe des übrigen Textes.
const LIS_DEFAULTCOLORS: u32 = 0x10;

// LITEM: mask, iLink, state, stateMask, szID[48], szUrl[2084]
const ID_AT: usize = 16;
const ID_LEN: usize = 48;
const URL_AT: usize = ID_AT + 2 * ID_LEN;
const URL_LEN: usize = 2084;
pub const LITEM: usize = URL_AT + 2 * URL_LEN;

const VK_TAB: usize = 0x09;
const VK_RETURN: usize = 0x0D;
const VISITED: u32 = 0x68217A;

#[derive(Clone, Debug, PartialEq)]
struct Link {
    id: String,
    url: String,
    state: u32,
}
#[derive(Default)]
struct State {
    /// Fenstertext, aus dem die folgenden Angaben stammen
    source: String,
    /// Textstücke, bei Verweisen mit deren Nummer
    runs: Vec<(String, Option<String>)>,
    links: Vec<Link>,
    focus: usize,
    pressed: Option<usize>,
}

static STATES: Mutex<Option<HashMap<usize, State>>> = Mutex::new(None);

/// Zustand zum jetzigen Fenstertext; ein neuer Text setzt alles zurück
fn with<R>(hwnd: usize, i: &Info, f: impl FnOnce(&mut State) -> R) -> R {
    let mut m = STATES.lock().unwrap();
    let s = m.get_or_insert_with(HashMap::new).entry(hwnd).or_default();
    if s.source != i.title {
        let (runs, links) = parse(&i.title);
        *s = State { source: i.title.clone(), runs, links, ..State::default() };
    }
    f(s)
}

/// Wert einer Angabe wie `href="…"`; ohne Anführungszeichen reicht er bis zum Leerraum
fn attribute(mut tag: &str, name: &str) -> Option<String> {
    loop {
        let (key, rest) = tag.split_once('=')?;
        let rest = rest.trim_start();
        let (value, after) = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split_once(q)?,
            _ => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
        };
        if key.trim().eq_ignore_ascii_case(name) {
            return Some(value.to_owned());
        }
        tag = after;
    }
}
/// Fenstertext in Stücke und Verweise zerlegen; was kein vollständiger Verweis ist, bleibt Text
fn parse(text: &str) -> (Vec<(String, Option<String>)>, Vec<Link>) {
    let text = text.replace('\r', "").replace('\t', "    ");
    let lower = text.to_ascii_lowercase();
    let (mut runs, mut links) = (Vec::new(), Vec::new());
    let (mut plain, mut at) = (0, 0);
    while let Some(start) = lower[at..].find("<a").map(|n| at + n) {
        at = start + 2;
        if !lower[at..].starts_with(|c: char| c == '>' || c.is_whitespace()) {
            continue;
        }
        let Some(tag) = lower[at..].find('>').map(|n| at + n) else { break };
        let Some(end) = lower[tag..].find("</a>").map(|n| tag + n) else { break };
        let get = |name| attribute(&text[at..tag], name).unwrap_or_default();
        runs.push((text[plain..start].to_owned(), None));
        runs.push((text[tag + 1..end].to_owned(), Some(links.len().to_string())));
        links.push(Link { id: get("id"), url: get("href"), state: LIS_ENABLED });
        plain = end + 4;
        at = plain;
    }
    runs.push((text[plain..].to_owned(), None));
    runs.retain(|r| !r.0.is_empty());
    (runs, links)
}

fn number(p: &Piece) -> Option<usize> {
    p.href.as_ref().and_then(|h| h.0.parse().ok())
}
/// Umbrochener Text für die Breite `width` samt seiner Breite und Höhe; die Schrift ist danach gewählt
fn layout(dc: usize, hwnd: usize, i: &Info, width: i32) -> (Vec<Piece>, i32, i32) {
    let runs = with(hwnd, i, |s| s.runs.clone());
    let (mut pieces, w, h) = flow_runs(dc, &runs, width.max(1), font_of(hwnd), TEXT);
    if i.style & LWS_RIGHT != 0 {
        let mut from = 0;
        while from < pieces.len() {
            let y = pieces[from].y;
            let to = from + pieces[from..].iter().take_while(|p| p.y == y).count();
            let last = &pieces[to - 1];
            let shift = width - last.x - g::text_size(dc, last.text.trim_end()).0;
            pieces[from..to].iter_mut().for_each(|p| p.x += shift);
            from = to;
        }
    }
    (pieces, w, h)
}
fn hit(hwnd: usize, i: &Info, x: i32, y: i32) -> Option<usize> {
    let pieces = layout(g::memory_dc(), hwnd, i, i.cw).0;
    pieces.iter().find_map(|p| {
        let (_, w, h) = p.href.as_ref()?;
        (x >= p.x && x < p.x + w && y >= p.y && y < p.y + h).then(|| number(p)).flatten()
    })
}
fn usable(s: &State, n: usize) -> bool {
    s.links.get(n).is_some_and(|l| l.state & LIS_ENABLED != 0)
}
/// Nächster bedienbarer Verweis nach (oder vor) dem mit dem Fokus
fn neighbour(s: &State, back: bool) -> Option<usize> {
    if back {
        (0..s.focus.min(s.links.len())).rev().find(|n| usable(s, *n))
    } else {
        (s.focus + 1..s.links.len()).find(|n| usable(s, *n))
    }
}

fn put_text(p: usize, len: usize, text: &str) {
    let units: Vec<u16> = text.encode_utf16().take(len - 1).chain([0]).collect();
    // SAFETY: p zeigt auf ein Textfeld mit len Zeichen einer LITEM
    unsafe { std::ptr::copy_nonoverlapping(units.as_ptr() as *const u8, p as *mut u8, 2 * units.len()) };
}
fn get_text(p: usize, len: usize) -> String {
    // SAFETY: wie put_text
    let units = (0..len).map(|k| unsafe { ((p + 2 * k) as *const u16).read_unaligned() });
    String::from_utf16_lossy(&units.take_while(|c| *c != 0).collect::<Vec<_>>())
}
fn tell(hwnd: usize, i: &Info, code: i32, n: usize) {
    let Some(link) = with(hwnd, i, |s| s.links.get(n).cloned()) else { return };
    if i.parent == 0 {
        return;
    }
    let nm = Buf::notify(hwnd, i.id, code, HDR + LITEM);
    nm.put_i32(HDR, (LIF_ITEMINDEX | LIF_ITEMID | LIF_URL) as i32);
    nm.put_i32(HDR + 4, n as i32);
    put_text(nm.addr() + HDR + ID_AT, ID_LEN, &link.id);
    put_text(nm.addr() + HDR + URL_AT, URL_LEN, &link.url);
    send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize);
}

/// LM_SETITEM und LM_GETITEM: den Verweis mit der Nummer iLink ändern oder lesen
unsafe fn item(hwnd: usize, i: &Info, p: usize, set: bool) -> bool {
    if p == 0 {
        return false;
    }
    let (mask, n, mask2) = (rd_i32(p, 0) as u32, rd_i32(p, 4), rd_i32(p, 12) as u32);
    if mask & LIF_ITEMINDEX == 0 {
        return false;
    }
    let new = set.then(|| (rd_i32(p, 8) as u32, get_text(p + ID_AT, ID_LEN), get_text(p + URL_AT, URL_LEN)));
    let link = with(hwnd, i, |s| {
        let n = usize::try_from(n).ok().filter(|n| *n < s.links.len())?;
        if let Some((state, id, url)) = new {
            let l = &mut s.links[n];
            if mask & LIF_STATE != 0 {
                l.state = l.state & !mask2 | state & mask2 & !LIS_FOCUSED;
            }
            if mask & LIF_ITEMID != 0 {
                l.id = id;
            }
            if mask & LIF_URL != 0 {
                l.url = url;
            }
            if mask & LIF_STATE != 0 && state & mask2 & LIS_FOCUSED != 0 {
                s.focus = n;
            }
        }
        let focus = if i.focused && s.focus == n { LIS_FOCUSED } else { 0 };
        Some((s.links[n].clone(), focus))
    });
    let Some((link, focus)) = link else { return false };
    if set {
        invalidate(hwnd);
        return true;
    }
    if mask & LIF_STATE != 0 {
        wr_i32(p, 8, ((link.state | focus) & mask2) as i32);
    }
    if mask & LIF_ITEMID != 0 {
        put_text(p + ID_AT, ID_LEN, &link.id);
    }
    if mask & LIF_URL != 0 {
        put_text(p + URL_AT, URL_LEN, &link.url);
    }
    true
}

fn draw(dc: usize, hwnd: usize, i: &Info) {
    let back = ctl_color(i, hwnd, WM_CTLCOLORSTATIC, dc);
    g::fill_brush(dc, 0, 0, i.cw, i.ch, back);
    // Die Textfarbe aus WM_CTLCOLORSTATIC gilt für den Text; Verweise haben ihre eigene.
    let own = g::current_text_color(dc);
    let (pieces, ..) = layout(dc, hwnd, i, i.cw);
    let (links, focus) = with(hwnd, i, |s| (s.links.clone(), s.focus));
    for p in &pieces {
        let link = number(p).and_then(|n| links.get(n).map(|l| (n, l.state)));
        let color = match link {
            _ if disabled(i) => TEXT_DISABLED,
            Some((_, s)) if s & LIS_ENABLED == 0 => TEXT_DISABLED,
            Some((_, s)) if s & LIS_DEFAULTCOLORS != 0 => own,
            Some((_, s)) if s & LIS_VISITED != 0 => VISITED,
            Some(_) => ACCENT,
            None => own,
        };
        g::text_color(dc, color);
        g::text(dc, &p.text, p.x, p.y, p.x + i.cw, p.y + i.ch, super::super::gdi32::DT_SINGLELINE);
        if let (Some((n, _)), Some((_, w, h))) = (link, &p.href) {
            g::fill(dc, p.x, p.y + h - 2, p.x + w, p.y + h - 1, color);
            if i.focused && n == focus {
                g::round_rect(dc, p.x - 2, p.y, p.x + w + 2, p.y + h, 3.0, None, Some(ACCENT));
            }
        }
    }
}

pub extern "win64" fn syslink_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_NCDESTROY {
        if let Some(m) = STATES.lock().unwrap().as_mut() {
            m.remove(&hwnd);
        }
    }
    if let Some(r) = common(hwnd, msg, wp, lp) {
        return r;
    }
    let Some(i) = info(hwnd) else { return 0 };
    let point = || ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
    let back = || ui(|u| u.shift);
    match msg {
        WM_PAINT => paint(hwnd, |dc, i| draw(dc, hwnd, i)),
        WM_ERASEBKGND => return 1,
        WM_GETDLGCODE => {
            // Tab geht erst durch die eigenen Verweise, die Eingabetaste löst den mit Fokus aus
            let mine = match wp {
                VK_TAB => with(hwnd, &i, |s| neighbour(s, back()).is_some()),
                VK_RETURN => i.style & LWS_IGNORERETURN == 0 && with(hwnd, &i, |s| usable(s, s.focus)),
                _ => false,
            };
            return if mine { 0x0004 } else { 0 }; // DLGC_WANTMESSAGE
        }
        WM_SETCURSOR if lp & 0xFFFF == 1 && !disabled(&i) => {
            // HTCLIENT: über einem Verweis die Hand (IDC_HAND), sonst der Zeiger der Klasse
            let mut at = [0; 2];
            // SAFETY: lokaler Punkt
            unsafe {
                GetCursorPos(&mut at);
                ScreenToClient(hwnd, &mut at);
            }
            if hit(hwnd, &i, at[0], at[1]).is_none_or(|n| !with(hwnd, &i, |s| usable(s, n))) {
                return def_window_proc(hwnd, msg, wp, lp, true);
            }
            SetCursor(0x5000_0000 | 32649);
            return 1;
        }
        WM_SETFOCUS => {
            // Beim Betreten per Tab beginnt der Fokus am ersten, rückwärts am letzten Verweis
            let back = back();
            with(hwnd, &i, |s| {
                if s.pressed.is_none() {
                    let mut all = 0..s.links.len();
                    let n = if back { all.rfind(|n| usable(s, *n)) } else { all.find(|n| usable(s, *n)) };
                    s.focus = n.unwrap_or(0);
                }
            });
        }
        WM_KEYDOWN if wp == VK_TAB => {
            let back = back();
            with(hwnd, &i, |s| s.focus = neighbour(s, back).unwrap_or(s.focus));
            invalidate(hwnd);
        }
        WM_KEYDOWN if wp == VK_RETURN && !disabled(&i) && i.style & LWS_IGNORERETURN == 0 => {
            if let Some(n) = with(hwnd, &i, |s| Some(s.focus).filter(|n| usable(s, *n))) {
                tell(hwnd, &i, NM_RETURN, n);
            }
        }
        WM_LBUTTONDOWN if !disabled(&i) => {
            let (x, y) = point();
            let Some(n) = hit(hwnd, &i, x, y).filter(|n| with(hwnd, &i, |s| usable(s, *n))) else { return 0 };
            with(hwnd, &i, |s| (s.focus, s.pressed) = (n, Some(n)));
            SetFocus(hwnd);
            SetCapture(hwnd);
            invalidate(hwnd);
        }
        WM_LBUTTONUP => {
            let Some(n) = with(hwnd, &i, |s| s.pressed.take()) else { return 0 };
            ReleaseCapture();
            let (x, y) = point();
            if hit(hwnd, &i, x, y) == Some(n) {
                tell(hwnd, &i, NM_CLICK, n);
            }
        }
        LM_HITTEST if lp != 0 => {
            // SAFETY: LHITTESTINFO des Programms (POINT, LITEM)
            unsafe {
                let p = lp as usize;
                let Some(n) = hit(hwnd, &i, rd_i32(p, 0), rd_i32(p, 4)) else { return 0 };
                let id = with(hwnd, &i, |s| s.links[n].id.clone());
                wr_i32(p, 8, (LIF_ITEMINDEX | LIF_ITEMID) as i32);
                wr_i32(p, 12, n as i32);
                put_text(p + 8 + ID_AT, ID_LEN, &id);
            }
            return 1;
        }
        LM_GETIDEALSIZE => {
            let width = if lp != 0 && wp > 0 { wp.min(i32::MAX as usize / 2) as i32 } else { i.cw };
            let (_, w, h) = layout(g::memory_dc(), hwnd, &i, width);
            if lp != 0 {
                // SAFETY: SIZE des Programms
                unsafe {
                    wr_i32(lp as usize, 0, w);
                    wr_i32(lp as usize, 4, h);
                }
            }
            return h as isize;
        }
        // SAFETY: LITEM des Programms (geprüft auf NULL)
        LM_SETITEM | LM_GETITEM => return unsafe { item(hwnd, &i, lp as usize, msg == LM_SETITEM) } as isize,
        _ => return def_window_proc(hwnd, msg, wp, lp, super::controls::wide()),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verweise_zerlegen() {
        let (runs, links) = parse("Mehr <A HREF=\"https://a.de/?x=1\" ID='eins'>hier</A> oder <a>dort</a>, <abc> <a href=\"x\">offen");
        let texts: Vec<&str> = runs.iter().map(|r| &*r.0).collect();
        assert_eq!(texts, ["Mehr ", "hier", " oder ", "dort", ", <abc> <a href=\"x\">offen"]);
        assert_eq!(runs[3].1.as_deref(), Some("1"));
        assert_eq!((&*links[0].id, &*links[0].url), ("eins", "https://a.de/?x=1"));
        assert_eq!((&*links[1].id, &*links[1].url), ("", ""));
    }
}
