//! Kombinationsfeld mit Bildern `ComboBoxEx32` (comctl32).
//!
//! Quellen: Microsoft-Dokumentation „ComboBoxEx Control Reference“ (CBEM_*, CBEN_*, CBENF_*,
//! COMBOBOXEXITEM, NMCBEENDEDIT). Wie unter Windows ist es ein Rahmenfenster um ein gewöhnliches,
//! vom Besitzer gezeichnetes Kombinationsfeld: Einträge mit Text, Bild, Einzug und lParam liegen
//! hier, die Texte zusätzlich im Kombinationsfeld (Suche, Tastatur).
//! Umgesetzt: Einträge einfügen/ändern/lesen/löschen (A/W, auch LPSTR_TEXTCALLBACK als leerer Text),
//! Bildliste, alle CB_*-Nachrichten, WM_COMMAND-Meldungen, CBEN_BEGINEDIT und CBEN_ENDEDIT
//! (Eingabetaste, Escape, Fokusverlust, Aufklappen).
//! Nicht umgesetzt (KI-PE-092): Bild im Textfeld neben dem gewählten Eintrag, Überlagerungsbilder,
//! CBEN_GETDISPINFO, CBEN_DRAGBEGIN, CBES_EX_*; 32-Bit-Programme bekommen kein CBEN_ENDEDIT.

use super::super::comctl32;
use super::super::gdi32::api as g;
use super::super::gdi32::{DT_SINGLELINE, DT_VCENTER};
use super::controls::{info, with_charset, Info, ACCENT, TEXT, WM_ENABLE, WM_GETFONT, WM_SETFONT};
use super::nm::Buf;
use super::*;

pub const COMBOEX_ATOM: u16 = 0xC10C;

const WM_NOTIFY: u32 = 0x004E;
const WM_DRAWITEM: u32 = 0x002B;
const WM_MEASUREITEM: u32 = 0x002C;
const COMBO_ATOM: usize = 0x85;
/// CBS_OWNERDRAWFIXED | CBS_HASSTRINGS
const OWNER: u32 = 0x0010 | 0x0200;
const EDIT_SUBCLASS: usize = 0x4342_4558;

const CBEN_BEGINEDIT: i32 = -804;
const CBEN_ENDEDITA: i32 = -805;
const CBEN_ENDEDITW: i32 = -806;
const CBENF_KILLFOCUS: i32 = 1;
const CBENF_RETURN: i32 = 2;
const CBENF_ESCAPE: i32 = 3;
const CBENF_DROPDOWN: i32 = 4;

const CBEIF_TEXT: u32 = 0x01;
const CBEIF_IMAGE: u32 = 0x02;
const CBEIF_SELECTEDIMAGE: u32 = 0x04;
const CBEIF_INDENT: u32 = 0x10;
const CBEIF_LPARAM: u32 = 0x20;

#[derive(Clone, Default)]
struct Item {
    text: String,
    image: i32,
    selected: i32,
    indent: i32,
    data: isize,
}

#[derive(Default)]
struct Field {
    combo: usize,
    edit: usize,
    images: usize,
    ex_style: u32,
    items: Vec<Item>,
    /// Text zu Beginn der Eingabe (fChanged)
    before: String,
    /// CBEN_BEGINEDIT gemeldet, CBEN_ENDEDIT steht noch aus
    editing: bool,
    /// Von welcher Art das Programm ist (CBEM_SETUNICODEFORMAT)
    ansi: bool,
}

static FIELDS: Mutex<Option<HashMap<usize, Field>>> = Mutex::new(None);

fn field<R>(hwnd: usize, f: impl FnOnce(&mut Field) -> R) -> R {
    let mut g = FIELDS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

fn text_of(hwnd: usize) -> String {
    let n = with_charset(true, || send(hwnd, WM_GETTEXTLENGTH, 0, 0)).max(0) as usize;
    let mut b = vec![0u16; n + 1];
    let got = with_charset(true, || send(hwnd, WM_GETTEXT, n + 1, b.as_mut_ptr() as isize)).max(0) as usize;
    String::from_utf16_lossy(&b[..got.min(n)])
}
fn set_text(hwnd: usize, t: &str) {
    let w: Vec<u16> = t.encode_utf16().chain([0]).collect();
    with_charset(true, || send(hwnd, WM_SETTEXT, 0, w.as_ptr() as isize));
}

/// COMBOBOXEXITEM: mask, iItem, pszText, cchTextMax, iImage, iSelectedImage, iOverlay, iIndent, lParam
struct Raw(*mut u8);
impl Raw {
    fn ps(&self) -> usize {
        crate::wow::ptr_size()
    }
    unsafe fn mask(&self) -> u32 {
        (self.0 as *const u32).read_unaligned()
    }
    unsafe fn index(&self) -> isize {
        let v = crate::wow::get_ptr(self.0.add(self.ps()));
        if crate::wow::active() {
            v as u32 as i32 as isize
        } else {
            v as isize
        }
    }
    unsafe fn text(&self) -> usize {
        crate::wow::get_ptr(self.0.add(2 * self.ps()))
    }
    /// Zahl Nummer `k` hinter pszText: 0 cchTextMax, 1 iImage, 2 iSelectedImage, 3 iOverlay, 4 iIndent
    fn int(&self, k: usize) -> *mut i32 {
        self.0.wrapping_add(3 * self.ps() + 4 * k) as *mut i32
    }
    fn data(&self) -> *mut u8 {
        // 64 Bit: 24 + 5 · 4 = 44, ausgerichtet 48; 32 Bit: 12 + 20 = 32
        self.0.wrapping_add((3 * self.ps() + 20).next_multiple_of(self.ps()))
    }
}

/// Angegebene Felder in den Eintrag übernehmen
unsafe fn merge(item: &mut Item, raw: &Raw, wide: bool) {
    let mask = raw.mask();
    if mask & CBEIF_TEXT != 0 {
        let p = raw.text();
        // LPSTR_TEXTCALLBACK (-1): Text käme per CBEN_GETDISPINFO, siehe KI-PE-092
        let callback = p == usize::MAX || (crate::wow::active() && p == u32::MAX as usize);
        item.text = match (callback || p == 0, wide) {
            (true, _) => String::new(),
            (_, true) => str_w(p as *const u16),
            (_, false) => str_a(p as *const u8),
        };
    }
    if mask & CBEIF_IMAGE != 0 {
        item.image = raw.int(1).read_unaligned();
    }
    if mask & CBEIF_SELECTEDIMAGE != 0 {
        item.selected = raw.int(2).read_unaligned();
    }
    if mask & CBEIF_INDENT != 0 {
        item.indent = raw.int(4).read_unaligned();
    }
    if mask & CBEIF_LPARAM != 0 {
        item.data = crate::wow::get_ptr(raw.data()) as isize;
    }
}

/// CBEN_ENDEDIT melden; true = Programm lehnt ab
fn end_edit(hwnd: usize, why: i32) -> bool {
    let (editing, combo, edit, before, ansi) =
        field(hwnd, |f| (std::mem::take(&mut f.editing), f.combo, f.edit, std::mem::take(&mut f.before), f.ansi));
    let Some(i) = info(hwnd).filter(|_| editing) else { return false };
    if crate::wow::active() {
        eprintln!("nocta-pe: ComboBoxEx32: CBEN_ENDEDIT wird 32-Bit-Programmen noch nicht gemeldet (KI-PE-092)");
        return false;
    }
    let text = text_of(edit);
    let selected = send(combo, 0x0147, 0, 0) as i32; // CB_GETCURSEL
                                                     // NMCBEENDEDIT { NMHDR; BOOL fChanged; int iNewSelection; TCHAR szText[260]; int iWhy }
    let unit: usize = if ansi { 1 } else { 2 };
    let b = Buf::notify(hwnd, i.id, if ansi { CBEN_ENDEDITA } else { CBEN_ENDEDITW }, (32 + 260 * unit + 4usize).next_multiple_of(8));
    b.put_i32(24, (text != before) as i32);
    b.put_i32(28, selected);
    // SAFETY: szText liegt mit 260 Zeichen innerhalb des Puffers
    unsafe { copy_text_out(&text, b.addr() + 32, 260, !ansi) };
    b.put_i32(32 + 260 * unit, why);
    send(i.parent, WM_NOTIFY, i.id, b.addr() as isize) != 0
}

/// Unterklasse des Textfelds: Beginn und Ende der Eingabe
extern "win64" fn edit_hook(edit: usize, msg: u32, wp: usize, lp: isize, _id: usize, hwnd: usize) -> isize {
    match msg {
        WM_SETFOCUS => {
            let text = text_of(edit);
            let fresh = field(hwnd, |f| {
                f.before = text;
                !std::mem::replace(&mut f.editing, true)
            });
            if let Some(i) = info(hwnd).filter(|_| fresh) {
                let b = Buf::notify(hwnd, i.id, CBEN_BEGINEDIT, 0);
                send(i.parent, WM_NOTIFY, i.id, b.addr() as isize);
            }
        }
        WM_KILLFOCUS => {
            end_edit(hwnd, CBENF_KILLFOCUS);
        }
        WM_KEYDOWN if wp == 0x0D || wp == 0x1B => {
            if wp == 0x1B {
                let before = field(hwnd, |f| f.before.clone());
                set_text(edit, &before);
            }
            // Während der Meldung kann das Programm das Feld auflösen
            end_edit(hwnd, if wp == 0x0D { CBENF_RETURN } else { CBENF_ESCAPE });
            if is_window(edit) {
                let text = text_of(edit);
                field(hwnd, |f| (f.before, f.editing) = (text, true));
            }
            return 0;
        }
        // Kein Warnton und kein Umbruch für die eben behandelten Tasten
        WM_CHAR if wp == 0x0D || wp == 0x1B => return 0,
        _ => {}
    }
    super::subclass::DefSubclassProc(edit, msg, wp, lp)
}

/// Eine Zeile der aufgeklappten Liste (DRAWITEMSTRUCT, 64 Bit)
unsafe fn draw(hwnd: usize, d: *const u32) {
    let (index, state) = (*d.add(2) as usize, *d.add(4));
    let dc = *(d as *const usize).add(4);
    let r = std::slice::from_raw_parts(d.add(10) as *const i32, 4);
    let Some((item, images)) = field(hwnd, |f| f.items.get(index).cloned().map(|i| (i, f.images))) else { return };
    let on = state & 1 != 0;
    g::fill(dc, r[0], r[1], r[2], r[3], if on { ACCENT } else { 0xFFFFFF });
    let mut x = r[0] + 6 + item.indent.max(0) * 10;
    if let Some((w, h)) = comctl32::icon_size(images) {
        comctl32::draw(images, if on { item.selected } else { item.image }, dc, x, r[1] + (r[3] - r[1] - h) / 2);
        x += w + 6;
    }
    g::text_color(dc, if on { 0xFFFFFF } else { TEXT });
    g::text(dc, &item.text, x, r[1], r[2] - 4, r[3], DT_SINGLELINE | DT_VCENTER);
}

fn create(hwnd: usize, i: &Info) -> isize {
    // Stil des Rahmens ohne Rand und Bildlauf, mit den CBS_*-Bits des Programms
    let style = 0x4000_0000 | 0x1000_0000 | (i.style & 0xFFFF & !0x0030) | OWNER;
    // SAFETY: eingebaute Klasse, keine Zeiger aus dem Programm
    let combo =
        unsafe { create_window(0, Ok("combobox".into()), String::new(), style, 0, 0, i.cw, i.ch, hwnd, i.id, 0, 0, true, COMBO_ATOM, 0) };
    if combo == 0 {
        return -1;
    }
    let edit = ui(|u| u.wnds.iter().find(|(_, w)| w.parent == combo && w.class_atom == 0x81).map(|(h, _)| *h)).unwrap_or(0);
    field(hwnd, |f| (f.combo, f.edit) = (combo, edit));
    if edit != 0 {
        super::subclass::SetWindowSubclass(edit, edit_hook as *const () as usize, EDIT_SUBCLASS, hwnd);
    }
    fit(hwnd);
    0
}

/// Wie das Kombinationsfeld selbst ist auch der Rahmen nur so hoch wie das Auswahlfeld
fn fit(hwnd: usize) {
    let combo = field(hwnd, |f| f.combo);
    let (Some(i), Some(c)) = (info(hwnd), info(combo)) else { return };
    if c.cw != i.cw {
        SetWindowPos(combo, 0, 0, 0, i.cw, c.ch, 0x4); // SWP_NOZORDER
        let edit = field(hwnd, |f| f.edit);
        if let Some(e) = info(edit) {
            SetWindowPos(edit, 0, 0, 0, (e.cw + i.cw - c.cw).max(0), e.ch, 0x2 | 0x4);
        }
    }
    if i.ch != c.ch {
        SetWindowPos(hwnd, 0, 0, 0, i.cw, c.ch, 0x2 | 0x4); // SWP_NOMOVE | SWP_NOZORDER
    }
}

pub extern "win64" fn comboex_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        return create(hwnd, &i);
    }
    let combo = field(hwnd, |f| f.combo);
    match msg {
        WM_NCDESTROY => {
            FIELDS.lock().unwrap().as_mut().map(|m| m.remove(&hwnd));
            def_window_proc(hwnd, msg, wp, lp, true)
        }
        WM_SIZE => {
            fit(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_SETFOCUS => {
            SetFocus(combo);
            0
        }
        // Text, Schrift, Sperre und alle CB_*-Nachrichten gelten dem Kombinationsfeld
        WM_SETTEXT | WM_GETTEXT | WM_GETTEXTLENGTH | WM_SETFONT | WM_GETFONT => send(combo, msg, wp, lp),
        WM_ENABLE => {
            EnableWindow(combo, (wp != 0) as i32);
            0
        }
        WM_COMMAND if lp as usize == combo => {
            let code = wp >> 16;
            // CBN_DROPDOWN beendet die Eingabe im Textfeld
            if code == 7 {
                end_edit(hwnd, CBENF_DROPDOWN);
            }
            send(i.parent, WM_COMMAND, code << 16 | i.id & 0xFFFF, hwnd as isize)
        }
        WM_MEASUREITEM => {
            let h = comctl32::icon_size(field(hwnd, |f| f.images)).map_or(0, |s| s.1 + 4).max(22);
            // SAFETY: MEASUREITEMSTRUCT (64 Bit) von unserem Kombinationsfeld, itemHeight an Stelle 4
            unsafe { *(lp as *mut u32).add(4) = h as u32 };
            1
        }
        WM_DRAWITEM => {
            // SAFETY: DRAWITEMSTRUCT (64 Bit) von unserem Kombinationsfeld
            unsafe { draw(hwnd, lp as *const u32) };
            1
        }
        0x0402 => {
            // CBEM_SETIMAGELIST
            let old = field(hwnd, |f| std::mem::replace(&mut f.images, lp as usize));
            if let Some((_, h)) = comctl32::icon_size(lp as usize) {
                send(combo, 0x0153, 0, (h + 4).max(22) as isize); // CB_SETITEMHEIGHT
            }
            old as isize
        }
        0x0403 => field(hwnd, |f| f.images) as isize, // CBEM_GETIMAGELIST
        0x0406 => combo as isize,                     // CBEM_GETCOMBOCONTROL
        0x0407 => field(hwnd, |f| f.edit) as isize,   // CBEM_GETEDITCONTROL
        0x0408 | 0x040E => {
            // CBEM_SETEXTENDEDSTYLE(Maske, Stil): gemerkt, ohne Wirkung
            field(hwnd, |f| {
                let mask = if wp == 0 { u32::MAX } else { wp as u32 };
                let new = f.ex_style & !mask | lp as u32 & mask;
                std::mem::replace(&mut f.ex_style, new) as isize
            })
        }
        0x0409 => field(hwnd, |f| f.ex_style) as isize, // CBEM_GETEXTENDEDSTYLE
        0x040A => {
            // CBEM_HASEDITCHANGED
            let (edit, before) = field(hwnd, |f| (f.edit, f.before.clone()));
            (edit != 0 && text_of(edit) != before) as isize
        }
        0x2005 => field(hwnd, |f| !std::mem::replace(&mut f.ansi, wp == 0)) as isize, // CCM_SETUNICODEFORMAT
        0x2006 => field(hwnd, |f| !f.ansi) as isize,                                  // CCM_GETUNICODEFORMAT
        0x0401 | 0x040B => {
            // CBEM_INSERTITEMA/W
            if lp == 0 {
                return -1;
            }
            let raw = Raw(lp as *mut u8);
            let mut item = Item::default();
            // SAFETY: COMBOBOXEXITEM des Programms
            let at = unsafe {
                merge(&mut item, &raw, msg == 0x040B);
                raw.index()
            };
            let n = field(hwnd, |f| f.items.len()) as isize;
            if at > n || at < -1 {
                return -1;
            }
            let at = if at == -1 { n } else { at };
            let w: Vec<u16> = item.text.encode_utf16().chain([0]).collect();
            field(hwnd, |f| f.items.insert(at as usize, item));
            with_charset(true, || send(combo, 0x014A, at as usize, w.as_ptr() as isize))
            // CB_INSERTSTRING
        }
        0x0405 | 0x040C => {
            // CBEM_SETITEMA/W
            if lp == 0 {
                return 0;
            }
            let raw = Raw(lp as *mut u8);
            // SAFETY: COMBOBOXEXITEM des Programms
            let at = unsafe { raw.index() };
            let Some(mut item) = field(hwnd, |f| f.items.get(at.max(0) as usize).filter(|_| at >= 0).cloned()) else { return 0 };
            let before = item.text.clone();
            // SAFETY: wie oben
            unsafe { merge(&mut item, &raw, msg == 0x040C) };
            let text = item.text.clone();
            field(hwnd, |f| f.items[at as usize] = item);
            if text != before {
                // Text im Kombinationsfeld austauschen, Auswahl behalten
                let cur = send(combo, 0x0147, 0, 0);
                send(combo, 0x0144, at as usize, 0);
                let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
                with_charset(true, || send(combo, 0x014A, at as usize, w.as_ptr() as isize));
                if cur == at {
                    send(combo, 0x014E, at as usize, 0);
                }
            }
            1
        }
        0x0404 | 0x040D => {
            // CBEM_GETITEMA/W; iItem -1: Text des Textfelds
            if lp == 0 {
                return 0;
            }
            let raw = Raw(lp as *mut u8);
            // SAFETY: COMBOBOXEXITEM des Programms, geschrieben wird nur, was die Maske verlangt
            unsafe {
                let at = raw.index();
                let item = if at == -1 {
                    Some(Item { text: text_of(combo), image: -1, selected: -1, ..Default::default() })
                } else {
                    field(hwnd, |f| f.items.get(at.max(0) as usize).filter(|_| at >= 0).cloned())
                };
                let Some(item) = item else { return 0 };
                let mask = raw.mask();
                if mask & CBEIF_TEXT != 0 && raw.text() != 0 {
                    copy_text_out(&item.text, raw.text(), raw.int(0).read_unaligned().max(0) as usize, msg == 0x040D);
                }
                for (bit, k, v) in [(CBEIF_IMAGE, 1, item.image), (CBEIF_SELECTEDIMAGE, 2, item.selected), (CBEIF_INDENT, 4, item.indent)] {
                    if mask & bit != 0 {
                        raw.int(k).write_unaligned(v);
                    }
                }
                if mask & CBEIF_LPARAM != 0 {
                    crate::wow::put_ptr(raw.data(), item.data as usize);
                }
            }
            1
        }
        0x0144 => {
            // CBEM_DELETEITEM = CB_DELETESTRING
            let known = field(hwnd, |f| wp < f.items.len() && (f.items.remove(wp), true).1);
            if known {
                send(combo, msg, wp, lp)
            } else {
                -1
            }
        }
        0x014B => {
            // CB_RESETCONTENT
            field(hwnd, |f| f.items.clear());
            send(combo, msg, wp, lp)
        }
        0x0150 => field(hwnd, |f| f.items.get(wp).map_or(-1, |i| i.data)), // CB_GETITEMDATA
        0x0151 => field(hwnd, |f| f.items.get_mut(wp).map_or(-1, |i| (i.data = lp, 0).1)), // CB_SETITEMDATA
        // Einträge entstehen nur über CBEM_INSERTITEM
        0x0143 | 0x014A => -1,
        0x0140..=0x0163 => send(combo, msg, wp, lp),
        _ => def_window_proc(hwnd, msg, wp, lp, true),
    }
}
