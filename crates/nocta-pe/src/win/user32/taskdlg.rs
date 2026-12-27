//! comctl32: Aufgabendialoge (TaskDialog, TaskDialogIndirect).
//!
//! Quellen: Microsoft-Dokumentation „TaskDialogIndirect“, „TASKDIALOGCONFIG“, „TaskDialogCallbackProc“
//! sowie die TDM_*-Nachrichten und TDN_*-Mitteilungen. Texte bricht der Dialog selbst um, damit
//! Verweise (`<a href="…">`) anklickbar sind; Knöpfe, Optionsfelder und der Balken sind die
//! gewöhnlichen Steuerelemente. Grenzen: KI-PE-080.

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_CENTER, DT_SINGLELINE, DT_VCENTER};
use super::super::rsrc;
use super::controls::{self, common, ctl, info, invalidate, paint, ACCENT, IDCANCEL, IDOK, TEXT, TEXT_DISABLED, WS_SYSMENU, WS_TABSTOP};
use super::*;
use crate::wow;

pub(super) const DIALOG_ATOM: u16 = 0xBFF1;
pub(super) const LINK_ATOM: u16 = 0xBFF2;

const S_OK: i32 = 0;
const S_FALSE: usize = 1;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

// TASKDIALOG_FLAGS
const ENABLE_HYPERLINKS: u32 = 0x1;
const USE_HICON_MAIN: u32 = 0x2;
const USE_HICON_FOOTER: u32 = 0x4;
const ALLOW_CANCELLATION: u32 = 0x8;
const COMMAND_LINKS: u32 = 0x10;
const COMMAND_LINKS_NO_ICON: u32 = 0x20;
const EXPAND_FOOTER_AREA: u32 = 0x40;
const EXPANDED_BY_DEFAULT: u32 = 0x80;
const VERIFICATION_CHECKED: u32 = 0x100;
const PROGRESS_BAR: u32 = 0x200;
const MARQUEE_BAR: u32 = 0x400;
const CALLBACK_TIMER: u32 = 0x800;
const NO_DEFAULT_RADIO: u32 = 0x4000;
const CAN_BE_MINIMIZED: u32 = 0x8000;

// TASKDIALOG_NOTIFICATIONS
const TDN_CREATED: usize = 0;
const TDN_NAVIGATED: usize = 1;
const TDN_BUTTON_CLICKED: usize = 2;
const TDN_HYPERLINK_CLICKED: usize = 3;
const TDN_TIMER: usize = 4;
const TDN_DESTROYED: usize = 5;
const TDN_RADIO_BUTTON_CLICKED: usize = 6;
const TDN_DIALOG_CONSTRUCTED: usize = 7;
const TDN_VERIFICATION_CLICKED: usize = 8;
const TDN_HELP: usize = 9;
const TDN_EXPANDO_BUTTON_CLICKED: usize = 10;

const VK_F1: usize = 0x70;
const VK_SPACE: usize = 0x20;
const PBS_MARQUEE: u32 = 0x8;
const PBM_SETMARQUEE: u32 = 0x040A;
const BM_SETCHECK: u32 = 0x00F1;
const BM_GETCHECK: u32 = 0x00F0;
const WM_COMMAND: u32 = 0x0111;
const TIMER: usize = 1;

const MARGIN: i32 = 14;
const HEADING: u32 = 0x003399;
const AREA: u32 = 0xF0F0F0;

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    None,
    Error,
    Warning,
    Info,
    Shield,
    /// HICON
    Handle(usize),
}
/// Inhalt eines Dialogs, aus TASKDIALOGCONFIG gelesen
struct Page {
    flags: u32,
    instance: usize,
    title: String,
    main: String,
    content: String,
    expanded: String,
    footer: String,
    verification: String,
    /// Beschriftung des Aufklappers: aufgeklappt, zugeklappt
    expander: [String; 2],
    icon: Icon,
    footer_icon: Icon,
    buttons: Vec<(i32, String)>,
    /// Davon so viele eigene des Programms; die anderen sind Standardknöpfe
    own: usize,
    default: i32,
    radios: Vec<(i32, String)>,
    default_radio: i32,
    callback: usize,
    data: usize,
    /// Breite in Dialogeinheiten, 0 = nach Inhalt
    width: i32,
}
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Button(i32),
    Radio(i32),
    Verification,
    Expander,
    Progress,
}
/// Ein Stück Text in einer Zeile
pub(super) struct Piece {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) text: String,
    font: usize,
    pub(super) color: u32,
    /// Ziel eines Verweises und Breite und Höhe zum Anklicken
    pub(super) href: Option<(String, i32, i32)>,
}
struct State {
    page: Page,
    children: Vec<(Role, usize)>,
    pieces: Vec<Piece>,
    /// Oberkante der grauen Fläche mit den Knöpfen und der Fußzeile (0: keine)
    area: i32,
    foot: i32,
    expanded: bool,
    verified: bool,
    radio: i32,
    result: Option<i32>,
    since: Instant,
    large: usize,
}
static STATES: Mutex<Vec<(usize, State)>> = Mutex::new(Vec::new());

fn with<R>(dlg: usize, f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATES.lock().unwrap().iter_mut().find(|e| e.0 == dlg).map(|e| f(&mut e.1))
}

// ---- Beschreibung lesen ----------------------------------------------------------------------------------

/// Text oder Nummer einer Textressource
unsafe fn text_of(instance: usize, p: usize) -> String {
    match p {
        0 => String::new(),
        1..=0xFFFF => rsrc::string(instance, p as u32).map(|s| String::from_utf16_lossy(&s)).unwrap_or_default(),
        _ => str_w(p as *const u16),
    }
}
unsafe fn icon_of(instance: usize, p: usize, handle: bool, size: i32) -> Icon {
    match (p, p as u16) {
        (0, _) => Icon::None,
        _ if handle => Icon::Handle(p),
        (_, 0xFFFF) => Icon::Warning,
        (_, 0xFFFE) => Icon::Error,
        (_, 0xFFFD) => Icon::Info,
        (_, 0xFFFC) => Icon::Shield,
        // IDI_* des Systems
        (0x7F01, _) if instance == 0 => Icon::Error,
        (0x7F02 | 0x7F04, _) if instance == 0 => Icon::Info,
        (0x7F03, _) if instance == 0 => Icon::Warning,
        _ if instance == 0 => Icon::None,
        _ => match rsrc::LoadImageW(instance, p, 1, size, size, 0) {
            0 => Icon::None,
            h => Icon::Handle(h),
        },
    }
}
/// TASKDIALOG_COMMON_BUTTON_FLAGS in der Reihenfolge von Windows
fn common_buttons(flags: u32) -> Vec<(i32, String)> {
    use nocta_i18n::pick;
    let all = [
        (0x1, IDOK as i32, "OK"),
        (0x2, 6, pick("Ja", "Yes")),
        (0x4, 7, pick("Nein", "No")),
        (0x10, 4, pick("Wiederholen", "Retry")),
        (0x8, IDCANCEL as i32, pick("Abbrechen", "Cancel")),
        (0x20, 8, pick("Schließen", "Close")),
    ];
    all.into_iter().filter(|b| flags & b.0 != 0).map(|b| (b.1, b.2.to_owned())).collect()
}
fn program_name() -> String {
    std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())).unwrap_or_default()
}
/// TASKDIALOGCONFIG und TASKDIALOG_BUTTON sind ohne Fülllücken gepackt.
struct Reader(*const u8);
impl Reader {
    unsafe fn int(&mut self) -> u32 {
        let v = (self.0 as *const u32).read_unaligned();
        self.0 = self.0.add(4);
        v
    }
    unsafe fn ptr(&mut self) -> usize {
        let v = wow::get_ptr(self.0);
        self.0 = self.0.add(wow::ptr_size());
        v
    }
    /// Anzahl und Feld aus TASKDIALOG_BUTTON
    unsafe fn buttons(&mut self, instance: usize) -> Option<Vec<(i32, String)>> {
        let (n, list) = (self.int() as usize, self.ptr());
        if n > 0 && list == 0 {
            return None;
        }
        let mut r = Reader(list as *const u8);
        Some((0..n).map(|_| (r.int() as i32, text_of(instance, r.ptr()))).collect())
    }
}
unsafe fn read_page(p: usize) -> Option<Page> {
    if p == 0 {
        return None;
    }
    let mut r = Reader(p as *const u8);
    if r.int() as usize != 8 * 4 + 16 * wow::ptr_size() {
        return None;
    }
    let _parent = r.ptr();
    let instance = r.ptr();
    let flags = r.int();
    let common = r.int();
    let title = text_of(instance, r.ptr());
    let icon = icon_of(instance, r.ptr(), flags & USE_HICON_MAIN != 0, 32);
    let main = text_of(instance, r.ptr());
    let content = text_of(instance, r.ptr());
    let mut buttons = r.buttons(instance)?;
    let own = buttons.len();
    buttons.extend(common_buttons(common));
    if buttons.is_empty() {
        buttons = common_buttons(1);
    }
    let default = r.int() as i32;
    let radios = r.buttons(instance)?;
    let default_radio = r.int() as i32;
    let verification = text_of(instance, r.ptr());
    let expanded = text_of(instance, r.ptr());
    let (open, closed) = (text_of(instance, r.ptr()), text_of(instance, r.ptr()));
    let expander = match (open.is_empty(), closed.is_empty()) {
        (true, true) => [
            nocta_i18n::pick("Details ausblenden", "Hide details").to_owned(),
            nocta_i18n::pick("Details anzeigen", "See details").to_owned(),
        ],
        (true, false) => [closed.clone(), closed],
        (false, true) => [open.clone(), open],
        _ => [open, closed],
    };
    let footer_icon = icon_of(instance, r.ptr(), flags & USE_HICON_FOOTER != 0, 16);
    let footer = text_of(instance, r.ptr());
    let (callback, data) = (r.ptr(), r.ptr());
    let width = r.int() as i32;
    let title = if title.is_empty() { program_name() } else { title };
    Some(Page {
        flags,
        instance,
        title,
        main,
        content,
        expanded,
        footer,
        verification,
        expander,
        icon,
        footer_icon,
        buttons,
        own,
        default,
        radios,
        default_radio,
        callback,
        data,
        width,
    })
}

// ---- Text umbrechen --------------------------------------------------------------------------------------

/// Text in Stücke mit und ohne Verweis zerlegen: `<a href="ziel">Text</a>`
fn links(text: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut rest = text;
    let lower = |s: &str| s.to_ascii_lowercase();
    while let Some(i) = lower(rest).find("<a ") {
        let parsed = rest[i..].split_once('>').and_then(|(tag, after)| {
            let end = lower(after).find("</a>")?;
            let at = lower(tag).find("href=")? + 5;
            let value = tag[at..].trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (href, _) = value[1..].split_once(quote)?;
            Some((href.to_owned(), &after[..end], &after[end + 4..]))
        });
        let Some((href, label, after)) = parsed else { break };
        out.push((rest[..i].to_owned(), None));
        out.push((label.to_owned(), Some(href)));
        rest = after;
    }
    out.push((rest.to_owned(), None));
    out.retain(|p| !p.0.is_empty());
    out
}
/// Wörter mit dem Leerraum danach; ein Zeilenende steht für sich
fn words(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'\n' {
            if start < i {
                out.push(&s[start..i]);
            }
            out.push("\n");
            start = i + 1;
        } else if bytes[i] == b' ' && bytes.get(i + 1).is_some_and(|b| *b != b' ') {
            out.push(&s[start..=i]);
            start = i + 1;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}
/// Umbrochener Text ab (0, 0), seine Breite und Höhe. Die Schrift ist im DC gewählt.
fn flow(dc: usize, text: &str, hyper: bool, width: i32, font: usize, color: u32) -> (Vec<Piece>, i32, i32) {
    let text = text.replace('\r', "").replace('\t', "    ");
    if text.is_empty() {
        return (Vec::new(), 0, 0);
    }
    let runs = if hyper { links(&text) } else { vec![(text, None)] };
    flow_runs(dc, &runs, width, font, color)
}
/// Wie [`flow`], aber mit schon zerlegtem Text (ohne `\r` und Tabulatoren)
pub(super) fn flow_runs(dc: usize, runs: &[(String, Option<String>)], width: i32, font: usize, color: u32) -> (Vec<Piece>, i32, i32) {
    g::select(dc, font);
    let line = g::text_size(dc, "Ag").1;
    let wide = |s: &str| g::text_size(dc, s).0;
    let mut out: Vec<Piece> = Vec::new();
    let (mut x, mut y, mut most) = (0, 0, 0);
    for (run, href) in runs {
        // Offenes Stück dieser Zeile: Anfang und Text
        let mut open: Option<(i32, String)> = None;
        let mut close = |open: &mut Option<(i32, String)>, y: i32| {
            let Some((x, text)) = open.take() else { return };
            let w = wide(text.trim_end());
            let href = href.clone().map(|h| (h, w, line));
            let color = if href.is_some() { ACCENT } else { color };
            out.push(Piece { x, y, text, font, color, href });
        };
        for word in words(run) {
            if word == "\n" {
                close(&mut open, y);
                (x, y) = (0, y + line);
                continue;
            }
            let mut word = word.to_owned();
            loop {
                let start = open.as_ref().map_or(x, |o| o.0);
                let so_far = open.as_ref().map_or("", |o| &*o.1);
                let end = start + wide(&format!("{so_far}{}", word.trim_end()));
                if end <= width {
                    let joined = format!("{so_far}{word}");
                    x = start + wide(&joined);
                    most = most.max(end);
                    open = Some((start, joined));
                    break;
                }
                if x > 0 {
                    close(&mut open, y);
                    (x, y) = (0, y + line);
                    continue;
                }
                // Ein Wort, das allein zu breit ist, wird mittendrin getrennt.
                let ends = word.char_indices().map(|c| c.0).chain([word.len()]).skip(1);
                let first = word.chars().next().map_or(0, char::len_utf8);
                let n = ends.take_while(|n| wide(&word[..*n]) <= width).last().unwrap_or(first);
                let rest = word.split_off(n);
                open = Some((0, std::mem::replace(&mut word, rest)));
                most = most.max(width.min(wide(&open.as_ref().unwrap().1)));
                close(&mut open, y);
                y += line;
                if word.is_empty() {
                    break;
                }
            }
        }
        close(&mut open, y);
    }
    (out, most, y + line)
}

// ---- Aufbau ----------------------------------------------------------------------------------------------

fn child_of(dlg: usize, role: Role) -> usize {
    with(dlg, |s| s.children.iter().find(|c| c.0 == role).map(|c| c.1)).flatten().unwrap_or(0)
}
fn is_command_link(p: &Page, i: usize) -> bool {
    p.flags & (COMMAND_LINKS | COMMAND_LINKS_NO_ICON) != 0 && i < p.own
}
/// Steuerelemente einer Seite anlegen, noch ohne Lage
fn build(dlg: usize) {
    const RADIO: u32 = 9; // BS_AUTORADIOBUTTON
    const CHECK: u32 = 3; // BS_AUTOCHECKBOX
    const DEFAULT: u32 = 1; // BS_DEFPUSHBUTTON
    const WS_GROUP: u32 = 0x2_0000;
    let old = with(dlg, |s| std::mem::take(&mut s.children)).unwrap_or_default();
    old.into_iter().for_each(|c| {
        destroy(c.1);
    });
    let Some(mut plan) = with(dlg, |s| {
        let p = &s.page;
        let mut plan: Vec<(Role, &str, String, u32, usize)> = Vec::new();
        if p.flags & (PROGRESS_BAR | MARQUEE_BAR) != 0 {
            let style = if p.flags & MARQUEE_BAR != 0 { PBS_MARQUEE } else { 0 };
            plan.push((Role::Progress, "msctls_progress32", String::new(), style, 0xFFFF));
        }
        for (i, (id, text)) in p.radios.iter().enumerate() {
            let group = if i == 0 { WS_GROUP | WS_TABSTOP } else { 0 };
            plan.push((Role::Radio(*id), "button", text.clone(), RADIO | group, 0x1_0000 + i));
        }
        let default = p.buttons.iter().position(|b| b.0 == p.default).unwrap_or(0);
        for (i, (id, text)) in p.buttons.iter().enumerate() {
            let (class, style) = match (is_command_link(p, i), i == default) {
                (true, _) => ("nocta-link", if p.flags & COMMAND_LINKS_NO_ICON != 0 { 1 } else { 0 }),
                (false, true) => ("button", DEFAULT),
                (false, false) => ("button", 0),
            };
            plan.push((Role::Button(*id), class, text.clone(), style | WS_TABSTOP, *id as usize));
        }
        if !p.expanded.is_empty() {
            let text = p.expander[!s.expanded as usize].clone();
            plan.push((Role::Expander, "nocta-link", text, 2 | WS_TABSTOP, 0x2_0000));
        }
        if !p.verification.is_empty() {
            plan.push((Role::Verification, "button", p.verification.clone(), CHECK | WS_TABSTOP, 0x2_0001));
        }
        plan
    }) else {
        return;
    };
    let made: Vec<(Role, usize)> = plan
        .drain(..)
        .map(|(role, class, text, style, id)| {
            let style = WS_CHILD | WS_VISIBLE | style;
            // SAFETY: eingebaute Klassen, Titel als Rust-Zeichenkette
            (role, unsafe { create_window(0, Ok(class.into()), text, style, 0, 0, 1, 1, dlg, id, 0, 0, true, 0, 0) })
        })
        .collect();
    let set = with(dlg, |s| {
        s.children = made;
        let radio = s.page.radios.iter().find(|r| r.0 == s.page.default_radio).or(s.page.radios.first()).map_or(0, |r| r.0);
        s.radio = if s.page.flags & NO_DEFAULT_RADIO != 0 { 0 } else { radio };
        (s.radio, s.verified, s.page.flags)
    });
    let Some((radio, verified, flags)) = set else { return };
    if radio != 0 {
        send(child_of(dlg, Role::Radio(radio)), BM_SETCHECK, 1, 0);
    }
    send(child_of(dlg, Role::Verification), BM_SETCHECK, verified as usize, 0);
    if flags & MARQUEE_BAR != 0 {
        send(child_of(dlg, Role::Progress), PBM_SETMARQUEE, 1, 0);
    }
}
/// Alles nach dem jetzigen Text anordnen und die Fenstergröße danach richten
fn arrange(dlg: usize) {
    const BUTTON_H: i32 = 28;
    const GAP: i32 = 8;
    const LINE_H: i32 = 22;
    let dc = g::memory_dc();
    let font = g::default_font();
    let base = dialogs::base_units(font).0;
    let done = with(dlg, |s| {
        g::select(dc, font);
        let label = |t: &str| g::text_size(dc, &plain(t)).0;
        let p = &s.page;
        let hyper = p.flags & ENABLE_HYPERLINKS != 0;
        let left = MARGIN + if p.icon == Icon::None { 0 } else { 32 + 12 };
        let pushed: Vec<(i32, i32)> = (0..p.buttons.len())
            .filter(|i| !is_command_link(p, *i))
            .map(|i| (p.buttons[i].0, (label(&p.buttons[i].1) + 24).max(80)))
            .collect();
        let row: i32 = pushed.iter().map(|b| b.1 + GAP).sum::<i32>() - GAP;
        let side = [&p.expander[0], &p.expander[1]].map(|t| if p.expanded.is_empty() { 0 } else { label(t) + 30 });
        let side = side[0].max(side[1]).max(if p.verification.is_empty() { 0 } else { label(&p.verification) + 26 });
        // Breite: vorgegeben oder so, dass der Text nicht zu schmal und nicht zu lang läuft
        let least = 2 * MARGIN + row.max(0) + if side > 0 { side + 2 * GAP } else { 0 };
        let cw = if p.width > 0 {
            (p.width * base / 4).max(least.min(1000))
        } else {
            let natural = flow(dc, &p.main, false, i32::MAX / 2, s.large, 0).1.max(flow(dc, &p.content, hyper, i32::MAX / 2, font, 0).1);
            (left + natural + MARGIN).clamp(360, 520).max(least.min(1000))
        };
        let room = cw - left - MARGIN;
        let mut pieces = Vec::new();
        let mut put = |text: &str, hyper: bool, x: i32, y: i32, room: i32, font: usize, color: u32| {
            let (list, _, h) = flow(dc, text, hyper, room, font, color);
            pieces.extend(list.into_iter().map(|q| Piece { x: q.x + x, y: q.y + y, ..q }));
            h
        };
        let mut place: Vec<(Role, [i32; 4])> = Vec::new();
        let mut y = MARGIN;
        let in_foot = p.flags & EXPAND_FOOTER_AREA != 0;
        for (text, font, color) in [(&p.main, s.large, HEADING), (&p.content, font, TEXT)] {
            if !text.is_empty() {
                y += put(text, hyper && color == TEXT, left, y, room, font, color) + GAP;
            }
        }
        if s.expanded && !in_foot {
            y += put(&p.expanded, hyper, left, y, room, font, TEXT) + GAP;
        }
        if p.icon != Icon::None {
            y = y.max(MARGIN + 32 + GAP);
        }
        if s.children.iter().any(|c| c.0 == Role::Progress) {
            place.push((Role::Progress, [left, y + 4, room, 14]));
            y += 14 + 4 + GAP;
        }
        for (id, _) in &p.radios {
            place.push((Role::Radio(*id), [left, y, room, LINE_H]));
            y += LINE_H + 2;
        }
        for i in (0..p.buttons.len()).filter(|i| is_command_link(p, *i)) {
            let h = link_height(dc, &p.buttons[i].1, room, p.flags & COMMAND_LINKS_NO_ICON != 0, font, s.large);
            place.push((Role::Button(p.buttons[i].0), [left, y, room, h]));
            y += h + 2;
        }
        y += 6;
        s.area = y;
        let sides = [(Role::Expander, !p.expanded.is_empty()), (Role::Verification, !p.verification.is_empty())];
        let rows = sides.iter().filter(|r| r.1).count() as i32;
        let high = (if pushed.is_empty() { 0 } else { BUTTON_H }).max(rows * LINE_H);
        if high > 0 {
            let mut side_y = y + 10 + (high - rows * LINE_H) / 2;
            for (role, _) in sides.iter().filter(|r| r.1) {
                place.push((*role, [MARGIN, side_y, side.min(cw - 2 * MARGIN), LINE_H]));
                side_y += LINE_H;
            }
            let mut x = cw - MARGIN - row;
            for (id, w) in pushed {
                place.push((Role::Button(id), [x, y + 10, w, BUTTON_H]));
                x += w + GAP;
            }
            y += high + 20;
        }
        s.foot = 0;
        let more = s.expanded && in_foot;
        if !p.footer.is_empty() || more {
            s.foot = y;
            y += 10;
            if !p.footer.is_empty() {
                let x = MARGIN + if p.footer_icon == Icon::None { 0 } else { 16 + 8 };
                y += put(&p.footer, hyper, x, y, cw - x - MARGIN, font, TEXT).max(16) + 10;
            }
            if more {
                y += put(&p.expanded, hyper, MARGIN, y, cw - 2 * MARGIN, font, TEXT) + 10;
            }
        }
        s.pieces = pieces;
        let place: Vec<_> = place.into_iter().filter_map(|(r, at)| Some((s.children.iter().find(|c| c.0 == r)?.1, at))).collect();
        (cw, y, place)
    });
    g::delete_dc(dc);
    let Some((cw, ch, place)) = done else { return };
    let style = ui(|u| u.wnds.get(&dlg).map_or(0, |w| w.style));
    let (fl, ft, fr, fb) = frame_size(style);
    set_window_pos(dlg, 0, 0, 0, cw + fl + fr, ch + ft + fb, SWP_NOMOVE | SWP_NOZORDER | 0x10); // SWP_NOACTIVATE
    for (h, [x, y, w, hh]) in place {
        MoveWindow(h, x, y, w, hh, 1);
        invalidate(h);
    }
    invalidate(dlg);
}

// ---- Verhalten -------------------------------------------------------------------------------------------

/// Rückruffunktion des Programms; ohne sie gilt alles als erlaubt
fn notify(dlg: usize, what: usize, wp: usize, lp: usize) -> usize {
    match with(dlg, |s| (s.page.callback, s.page.data)) {
        // SAFETY: TaskDialogCallbackProc des Programms (hwnd, msg, wParam, lParam, lpRefData)
        Some((f, data)) if f != 0 => unsafe { wow::call_app(f, &[dlg, what, wp, lp, data]) },
        _ => 0,
    }
}
fn click_button(dlg: usize, id: i32) {
    if notify(dlg, TDN_BUTTON_CLICKED, id as usize, 0) != S_FALSE {
        with(dlg, |s| {
            s.result.get_or_insert(id);
        });
        wake();
    }
}
fn cancel(dlg: usize) {
    let id = IDCANCEL as i32;
    let allowed = with(dlg, |s| s.page.flags & ALLOW_CANCELLATION != 0 || s.page.buttons.iter().any(|b| b.0 == id));
    if allowed == Some(true) {
        click_button(dlg, id);
    }
}
fn choose_radio(dlg: usize, id: i32) {
    if with(dlg, |s| std::mem::replace(&mut s.radio, id)).is_some() {
        notify(dlg, TDN_RADIO_BUTTON_CLICKED, id as usize, 0);
    }
}
fn command(dlg: usize, wp: usize, from: usize) {
    let role = with(dlg, |s| s.children.iter().find(|c| from != 0 && c.1 == from).map(|c| c.0)).flatten();
    match role {
        Some(Role::Button(id)) => click_button(dlg, id),
        Some(Role::Radio(id)) => choose_radio(dlg, id),
        Some(Role::Verification) => {
            let on = send(from, BM_GETCHECK, 0, 0) != 0;
            with(dlg, |s| s.verified = on);
            notify(dlg, TDN_VERIFICATION_CLICKED, on as usize, 0);
        }
        Some(Role::Expander) => {
            let Some((on, text)) = with(dlg, |s| {
                s.expanded = !s.expanded;
                (s.expanded, s.page.expander[!s.expanded as usize].clone())
            }) else {
                return;
            };
            ui(|u| {
                if let Some(w) = u.wnds.get_mut(&from) {
                    w.title = text;
                }
            });
            arrange(dlg);
            notify(dlg, TDN_EXPANDO_BUTTON_CLICKED, on as usize, 0);
        }
        Some(Role::Progress) => {}
        // Eingabetaste ohne Knopf im Fokus, wenn der Standardknopf ein Befehlsverweis ist
        None if wp & 0xFFFF == IDOK => {
            let default = with(dlg, |s| s.page.buttons.iter().find(|b| b.0 == s.page.default).or(s.page.buttons.first()).map(|b| b.0));
            if let Some(id) = default.flatten() {
                click_button(dlg, id);
            }
        }
        None if wp & 0xFFFF == IDCANCEL => cancel(dlg),
        None => {}
    }
}
fn href_at(dlg: usize, lp: isize) -> Option<String> {
    let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
    with(dlg, |s| {
        let hit = |p: &&Piece| p.href.as_ref().is_some_and(|h| x >= p.x && x < p.x + h.1 && y >= p.y && y < p.y + h.2);
        s.pieces.iter().find(hit).and_then(|p| Some(p.href.as_ref()?.0.clone()))
    })
    .flatten()
}
/// Nachrichten TDM_* (ab WM_USER + 101)
unsafe fn control(dlg: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let bar = || child_of(dlg, Role::Progress);
    match msg - 0x400 {
        101 => {
            // TDM_NAVIGATE_PAGE
            let Some(page) = read_page(lp as usize) else { return 0 };
            with(dlg, |s| s.page = page);
            open_page(dlg);
            notify(dlg, TDN_DIALOG_CONSTRUCTED, 0, 0);
            notify(dlg, TDN_NAVIGATED, 0, 0);
        }
        102 => click_button(dlg, wp as i32),
        103 => {
            // TDM_SET_MARQUEE_PROGRESS_BAR: Art des Balkens wechseln
            let h = bar();
            ui(|u| {
                if let Some(w) = u.wnds.get_mut(&h) {
                    w.style = w.style & !PBS_MARQUEE | if wp != 0 { PBS_MARQUEE } else { 0 };
                }
            });
            send(h, PBM_SETMARQUEE, (wp != 0) as usize, 0);
        }
        104 => return (bar() != 0 && send(bar(), 0x0410, wp, 0) != 0) as isize, // PBM_SETSTATE
        105 => return send(bar(), 0x0401, 0, lp),                               // PBM_SETRANGE
        106 => return send(bar(), 0x0402, wp, 0),                               // PBM_SETPOS
        107 => {
            send(bar(), PBM_SETMARQUEE, wp, lp);
        }
        108 | 114 => {
            // TDM_SET_ELEMENT_TEXT und TDM_UPDATE_ELEMENT_TEXT; auch bei der zweiten wächst der Dialog
            // mit, statt den Text abzuschneiden.
            let Some(instance) = with(dlg, |s| s.page.instance) else { return 0 };
            let text = text_of(instance, lp as usize);
            with(dlg, |s| {
                let p = &mut s.page;
                let slot = match wp {
                    0 => &mut p.content,
                    1 => &mut p.expanded,
                    2 => &mut p.footer,
                    3 => &mut p.main,
                    _ => return,
                };
                // Aufklappbereich und Fußzeile kommen nicht nachträglich dazu.
                if !(slot.is_empty() && matches!(wp, 1 | 2)) {
                    *slot = text;
                }
            });
            arrange(dlg);
        }
        110 => {
            let h = child_of(dlg, Role::Radio(wp as i32));
            if h != 0 {
                send(h, 0x00F5, 0, 0); // BM_CLICK
            }
        }
        111 | 112 => {
            let role = if msg - 0x400 == 111 { Role::Button(wp as i32) } else { Role::Radio(wp as i32) };
            EnableWindow(child_of(dlg, role), (lp != 0) as i32);
        }
        113 => {
            // TDM_CLICK_VERIFICATION
            let h = child_of(dlg, Role::Verification);
            if h != 0 {
                send(h, BM_SETCHECK, (wp != 0) as usize, 0);
                if lp != 0 {
                    SetFocus(h);
                }
                command(dlg, 0, h);
            }
        }
        116 => {
            // TDM_UPDATE_ICON
            let Some((instance, flags)) = with(dlg, |s| (s.page.instance, s.page.flags)) else { return 0 };
            let (handle, size) = if wp == 0 { (USE_HICON_MAIN, 32) } else { (USE_HICON_FOOTER, 16) };
            let icon = icon_of(instance, lp as usize, flags & handle != 0, size);
            with(dlg, |s| match wp {
                0 => s.page.icon = icon,
                _ => s.page.footer_icon = icon,
            });
            arrange(dlg);
        }
        _ => {} // TDM_SET_BUTTON_ELEVATION_REQUIRED_STATE: Rechte erhöhen gibt es hier nicht
    }
    0
}
pub extern "win64" fn dialog_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_PAINT => {
            let mut ps = [0usize; 9]; // PAINTSTRUCT, 8-Byte-ausgerichtet (BeginPaint schreibt den HDC als usize)
                                      // SAFETY: lokale PAINTSTRUCT
            unsafe {
                let dc = BeginPaint(hwnd, ps.as_mut_ptr() as *mut u8);
                if let Some(i) = info(hwnd) {
                    with(hwnd, |s| draw(dc, i.cw, i.ch, s));
                }
                EndPaint(hwnd, ps.as_ptr() as *const u8);
            }
            0
        }
        WM_ERASEBKGND => 1,
        controls::WM_CTLCOLORSTATIC | controls::WM_CTLCOLORBTN => {
            g::text_color(wp, TEXT);
            g::transparent(wp);
            let below = with(hwnd, |s| s.area).unwrap_or(0);
            let y = ui(|u| u.wnds.get(&(lp as usize)).map_or(0, |w| w.y));
            if y >= below {
                16 // COLOR_3DFACE + 1
            } else {
                0x0080_0000 // WHITE_BRUSH (Standardobjekt 0)
            }
        }
        WM_COMMAND => {
            command(hwnd, wp, lp as usize);
            0
        }
        WM_LBUTTONUP => {
            if let Some(h) = href_at(hwnd, lp) {
                // Der Rückruf bekommt einen Zeiger, den auch 32-Bit-Programme erreichen.
                let w: Vec<u16> = h.encode_utf16().chain([0]).collect();
                // SAFETY: gerade angelegt, groß genug, danach freigegeben
                unsafe {
                    let p = super::super::heap::malloc(w.len() * 2);
                    std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p, w.len() * 2);
                    notify(hwnd, TDN_HYPERLINK_CLICKED, 0, p as usize);
                    super::super::heap::free(p);
                }
            }
            0
        }
        WM_TIMER if wp == TIMER => {
            let ms = with(hwnd, |s| s.since.elapsed().as_millis() as u32).unwrap_or(0);
            if notify(hwnd, TDN_TIMER, ms as usize, 0) == S_FALSE {
                with(hwnd, |s| s.since = Instant::now());
            }
            0
        }
        WM_CLOSE => {
            cancel(hwnd);
            0
        }
        // SAFETY: Zeiger in lParam gehören laut Beschreibung dem Programm und gelten während des Aufrufs.
        0x465..=0x474 => unsafe { control(hwnd, msg, wp, lp) },
        _ => def_window_proc(hwnd, msg, wp, lp, true),
    }
}

// ---- Zeichnen --------------------------------------------------------------------------------------------

/// Beschriftung ohne das `&` vor dem Tastenbuchstaben
fn plain(s: &str) -> String {
    s.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&")
}
fn draw_icon(dc: usize, x: i32, y: i32, size: i32, icon: Icon) {
    let (color, sign) = match icon {
        Icon::None => return,
        Icon::Handle(h) => {
            super::super::icons::draw(dc, x, y, h, size, size);
            return;
        }
        Icon::Error => (0xC42B1C, "×"),
        Icon::Warning => (0xE8A200, "!"),
        Icon::Info => (0x0F6CBD, "i"),
        Icon::Shield => (0x2E6FB7, "✓"),
    };
    let round = if icon == Icon::Shield { size as f32 / 4.0 } else { size as f32 / 2.0 };
    g::round_rect(dc, x, y, x + size, y + size, round, Some(color), None);
    let font = g::font_pt(size * 9 / 16, 700, "Segoe UI");
    let old = g::select(dc, font);
    g::text_color(dc, 0xFFFFFF);
    g::text(dc, sign, x, y, x + size, y + size, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    g::select(dc, old);
    super::super::gdi32::delete_object(font);
}
fn draw(dc: usize, w: i32, h: i32, s: &State) {
    g::transparent(dc);
    g::fill(dc, 0, 0, w, s.area, 0xFFFFFF);
    g::fill(dc, 0, s.area, w, h, AREA);
    g::fill(dc, 0, s.area, w, s.area + 1, 0xDFDFDF);
    draw_icon(dc, MARGIN, MARGIN, 32, s.page.icon);
    if s.foot > 0 {
        g::fill(dc, 0, s.foot, w, s.foot + 1, 0xDFDFDF);
        if !s.page.footer.is_empty() {
            draw_icon(dc, MARGIN, s.foot + 10, 16, s.page.footer_icon);
        }
    }
    for p in &s.pieces {
        g::select(dc, p.font);
        g::text_color(dc, p.color);
        g::text(dc, &p.text, p.x, p.y, w, p.y + 200, DT_SINGLELINE);
        if let Some((_, pw, ph)) = &p.href {
            g::fill(dc, p.x, p.y + ph - 2, p.x + pw, p.y + ph - 1, p.color);
        }
    }
}
/// Befehlsverweis: erste Zeile groß, der Rest als Erklärung darunter
fn link_parts(text: &str) -> (String, String) {
    let text = plain(text).replace('\r', "");
    let (a, b) = text.split_once('\n').unwrap_or((&text, ""));
    (a.to_owned(), b.to_owned())
}
fn link_left(bare: bool) -> i32 {
    if bare {
        10
    } else {
        32
    }
}
fn link_height(dc: usize, text: &str, w: i32, bare: bool, font: usize, large: usize) -> i32 {
    let (main, note) = link_parts(text);
    let room = w - link_left(bare) - 10;
    let h = flow(dc, &main, false, room, large, 0).2 + flow(dc, &note, false, room, font, 0).2;
    g::select(dc, font);
    h + 16
}
/// Befehlsverweise und der Aufklapper: Knöpfe mit eigenem Aussehen. Art im Stil: 0 mit Pfeil, 1 ohne, 2 Aufklapper
pub extern "win64" fn link_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if let Some(r) = common(hwnd, msg, wp, lp) {
        return r;
    }
    let Some(i) = info(hwnd) else { return 0 };
    let off = controls::disabled(&i);
    let press = |on: bool| {
        let was = ctl(hwnd, |c| std::mem::replace(&mut c.pressed, on));
        invalidate(hwnd);
        was
    };
    match msg {
        WM_PAINT => {
            let pressed = ctl(hwnd, |c| c.pressed);
            let (open, large) = with(i.parent, |s| (s.expanded, s.large)).unwrap_or((false, g::default_font()));
            paint(hwnd, |dc, i| draw_link(dc, i, pressed, open, off, large));
        }
        WM_ERASEBKGND => return 1,
        controls::WM_GETDLGCODE => return 0x2020, // DLGC_BUTTON | DLGC_UNDEFPUSHBUTTON
        WM_LBUTTONDOWN if !off => {
            press(true);
            SetFocus(hwnd);
            SetCapture(hwnd);
        }
        WM_LBUTTONUP => {
            let was = press(false);
            ReleaseCapture();
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            if was && x >= 0 && y >= 0 && x < i.cw && y < i.ch {
                controls::notify(&i, hwnd, 0);
            }
        }
        WM_KEYDOWN if wp == VK_SPACE && !off => {
            press(true);
        }
        WM_KEYUP if wp == VK_SPACE => {
            if press(false) {
                controls::notify(&i, hwnd, 0);
            }
        }
        0x00F5 if !off => controls::notify(&i, hwnd, 0), // BM_CLICK
        _ => return def_window_proc(hwnd, msg, wp, lp, true),
    }
    0
}
fn draw_link(dc: usize, i: &controls::Info, pressed: bool, open: bool, off: bool, large: usize) {
    let (w, h, kind) = (i.cw, i.ch, i.style & 3);
    let font = g::default_font();
    if kind == 2 {
        g::fill(dc, 0, 0, w, h, AREA);
        if i.focused {
            g::round_rect(dc, 0, 0, w, h, 4.0, None, Some(ACCENT));
        }
        let (x, y, d) = (10, h / 2, if open { -2 } else { 2 });
        g::line(dc, x - 4, y - d, x, y + d, 2, TEXT);
        g::line(dc, x, y + d, x + 4, y - d, 2, TEXT);
        g::select(dc, font);
        g::text_color(dc, TEXT);
        g::text(dc, &plain(&i.title), 22, 0, w, h, DT_VCENTER | DT_SINGLELINE);
        return;
    }
    g::fill(dc, 0, 0, w, h, 0xFFFFFF);
    let border = if i.focused { ACCENT } else { 0xE0E0E0 };
    g::round_rect(dc, 0, 0, w, h, 4.0, Some(if pressed { 0xE6EEF7 } else { 0xFFFFFF }), Some(border));
    let color = if off { TEXT_DISABLED } else { HEADING };
    let left = link_left(kind == 1);
    let (main, note) = link_parts(&i.title);
    let room = w - left - 10;
    let (head, _, hh) = flow(dc, &main, false, room, large, color);
    let (more, ..) = flow(dc, &note, false, room, font, if off { TEXT_DISABLED } else { TEXT });
    if kind == 0 {
        let y = 8 + g::text_size(dc, "Ag").1 / 2 + 2;
        g::line(dc, 10, y, 22, y, 2, color);
        g::line(dc, 17, y - 5, 22, y, 2, color);
        g::line(dc, 17, y + 5, 22, y, 2, color);
    }
    let more = more.into_iter().map(|p| Piece { y: p.y + hh, ..p });
    for p in head.into_iter().chain(more) {
        g::select(dc, p.font);
        g::text_color(dc, p.color);
        g::text(dc, &p.text, left + p.x, 8 + p.y, w, 8 + p.y + 200, DT_SINGLELINE);
    }
}

// ---- Anzeigen --------------------------------------------------------------------------------------------

/// Die Seite aus dem Zustand in den Dialog setzen
fn open_page(dlg: usize) {
    let page = with(dlg, |s| {
        s.expanded = s.page.flags & EXPANDED_BY_DEFAULT != 0;
        s.verified = s.page.flags & VERIFICATION_CHECKED != 0;
        s.since = Instant::now();
        (s.page.title.clone(), s.page.flags & CALLBACK_TIMER != 0)
    });
    let Some((title, timer)) = page else { return };
    let w: Vec<u16> = title.encode_utf16().chain([0]).collect();
    controls::with_charset(true, || send(dlg, WM_SETTEXT, 0, w.as_ptr() as isize));
    build(dlg);
    arrange(dlg);
    if timer {
        SetTimer(dlg, TIMER, 200, 0);
    } else {
        KillTimer(dlg, TIMER);
    }
    let first = with(dlg, |s| {
        let id = s.page.buttons.iter().find(|b| b.0 == s.page.default).or(s.page.buttons.first()).map(|b| b.0)?;
        s.children.iter().find(|c| c.0 == Role::Button(id)).map(|c| c.1)
    });
    SetFocus(first.flatten().unwrap_or(dlg));
}
/// Knopf, Optionsfeld und Häkchen beim Schließen
fn run(owner: usize, page: Page) -> Result<(i32, i32, bool), i32> {
    if !ui(super::ensure_wl) {
        eprintln!("nocta-pe: Aufgabendialog ohne Anzeige – „{}“: {} {}", page.title, page.main, page.content);
        return Err(E_FAIL);
    }
    let minimize = if page.flags & CAN_BE_MINIMIZED != 0 { 0x2_0000 } else { 0 };
    let style = WS_CAPTION | WS_SYSMENU | minimize;
    // SAFETY: interne Klasse, Titel als Rust-Zeichenkette
    let dlg = unsafe {
        create_window(0, Ok("nocta-taskdialog".into()), String::new(), style, CW_USEDEFAULT, 0, 400, 200, 0, 0, 0, 0, true, 0, 0)
    };
    if dlg == 0 {
        return Err(E_FAIL);
    }
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&dlg) {
            w.parent = owner;
        }
    });
    let large = g::font_pt(12, 400, "Segoe UI");
    let state = State {
        page,
        children: Vec::new(),
        pieces: Vec::new(),
        area: 0,
        foot: 0,
        expanded: false,
        verified: false,
        radio: 0,
        result: None,
        since: Instant::now(),
        large,
    };
    STATES.lock().unwrap().push((dlg, state));
    open_page(dlg);
    notify(dlg, TDN_DIALOG_CONSTRUCTED, 0, 0);
    if owner != 0 {
        EnableWindow(owner, 0);
    }
    show(dlg, true);
    let focus = ui(|u| u.focus);
    if !ui(|u| is_descendant(u, focus, dlg)) {
        SetFocus(dlg);
    }
    notify(dlg, TDN_CREATED, 0, 0);

    let mut quit = None;
    let button = loop {
        match with(dlg, |s| s.result) {
            Some(Some(r)) => break r,
            Some(None) if IsWindow(dlg) != 0 => {}
            _ => break 0,
        }
        let mut m = std::mem::MaybeUninit::<MSG>::zeroed();
        // SAFETY: lokale MSG-Struktur
        unsafe {
            if get_message(m.as_mut_ptr(), 0, 0, 0) <= 0 {
                quit = Some((*m.as_ptr()).wparam as i32);
                break IDCANCEL as i32;
            }
            let msg = &*m.as_ptr();
            if msg.message == WM_KEYDOWN && msg.wparam == VK_F1 && ui(|u| is_descendant(u, msg.hwnd, dlg)) {
                notify(dlg, TDN_HELP, 0, 0);
            } else if !controls::is_dialog_message(dlg, m.as_ptr()) {
                TranslateMessage(m.as_ptr());
                dispatch(m.as_ptr());
            }
        }
    };
    notify(dlg, TDN_DESTROYED, 0, 0);
    let last = with(dlg, |s| (s.radio, s.verified)).unwrap_or_default();
    STATES.lock().unwrap().retain(|e| e.0 != dlg);
    if owner != 0 {
        EnableWindow(owner, 1);
        SetFocus(owner);
    }
    destroy(dlg);
    super::super::gdi32::delete_object(large);
    if let Some(code) = quit {
        PostQuitMessage(code); // WM_QUIT für die Hauptschleife erhalten
    }
    Ok((button, last.0, last.1))
}

/// TASKDIALOGCONFIG; die Ausgaben sind alle freiwillig
unsafe extern "win64" fn TaskDialogIndirect(config: usize, button: *mut i32, radio: *mut i32, verified: *mut i32) -> i32 {
    let put = |p: *mut i32, v: i32| {
        if !p.is_null() {
            p.write_unaligned(v);
        }
    };
    put(button, 0);
    let Some(page) = read_page(config) else { return E_INVALIDARG };
    let owner = wow::get_ptr((config + 4) as *const u8);
    match run(owner, page) {
        Ok((b, r, v)) => {
            put(button, b);
            put(radio, r);
            put(verified, v as i32);
            S_OK
        }
        Err(e) => e,
    }
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn TaskDialog(
    owner: usize,
    instance: usize,
    title: usize,
    main: usize,
    content: usize,
    buttons: u32,
    icon: usize,
    button: *mut i32,
) -> i32 {
    if !button.is_null() {
        button.write_unaligned(0);
    }
    let title = text_of(instance, title);
    let mut list = common_buttons(buttons);
    if list.is_empty() {
        list = common_buttons(1);
    }
    let page = Page {
        flags: 0,
        instance,
        title: if title.is_empty() { program_name() } else { title },
        main: text_of(instance, main),
        content: text_of(instance, content),
        expanded: String::new(),
        footer: String::new(),
        verification: String::new(),
        expander: Default::default(),
        icon: icon_of(instance, icon, false, 32),
        footer_icon: Icon::None,
        buttons: list,
        own: 0,
        default: 0,
        radios: Vec::new(),
        default_radio: 0,
        callback: 0,
        data: 0,
        width: 0,
    };
    match run(owner, page) {
        Ok((b, ..)) => {
            if !button.is_null() {
                button.write_unaligned(b);
            }
            S_OK
        }
        Err(e) => e,
    }
}

pub fn comctl32_exports() -> ExportTable {
    vec![("TaskDialogIndirect", TaskDialogIndirect as *const () as usize), ("TaskDialog", TaskDialog as *const () as usize)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyperlinks_are_found() {
        let some = |t: &str, h: &str| (t.to_owned(), Some(h.to_owned()));
        let none = |t: &str| (t.to_owned(), None);
        assert_eq!(links("a <A HREF=\"x y\">b</A> c"), [none("a "), some("b", "x y"), none(" c")]);
        assert_eq!(links("1 < 2 <a href=x>"), [none("1 < 2 <a href=x>")]);
        assert_eq!(links("<a href='u'>v</a>"), [some("v", "u")]);
    }
    #[test]
    fn words_keep_their_space() {
        assert_eq!(words("ab  c\nd "), ["ab  ", "c", "\n", "d "]);
        assert_eq!(words("\n\n"), ["\n", "\n"]);
    }
}
