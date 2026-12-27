//! Werkzeugleiste `ToolbarWindow32` (comctl32).
//!
//! Quellen: Microsoft-Dokumentation „Toolbar Control Reference“ (TB_*, TBBUTTON,
//! TBBUTTONINFO, TBSTATE_*, BTNS_*, TBSTYLE_*, TBN_DROPDOWN, NMTOOLBAR, CCS_*).
//! Umgesetzt: Schaltflächen anlegen/einfügen/löschen/verschieben (A/W), Zustände (aktiviert,
//! gedrückt, abgehakt, versteckt …), Umschalt- und Gruppenknöpfe, Trenner, Bildlisten
//! (normal/heiß/deaktiviert/gedrückt), TB_ADDBITMAP aus Programmressourcen bzw. HBITMAP,
//! Zeichenketten (TB_ADDSTRING, iString), Text unter oder neben dem Bild (TBSTYLE_LIST),
//! Größen (Knopf, Bild, Abstände, Einzug, TB_GETMAXSIZE/IDEALSIZE), Umbruch (TBSTYLE_WRAPABLE),
//! Treffertest, Rechtecke, Klicks als WM_COMMAND, Aufklappknöpfe mit TBN_DROPDOWN,
//! Ausrichtung am Elternfenster (CCS_*), TB_AUTOSIZE.
//! Nicht umgesetzt (klare Meldung bzw. ehrlicher Rückgabewert): Systembilder aus comctl32
//! (HINST_COMMCTRL, TB_LOADIMAGES), Anpassen-Dialog (TB_CUSTOMIZE), Speichern/Laden
//! (TB_SAVERESTORE), Einfügemarken, NM_CUSTOMDRAW, Quickinfos (TBN_GETINFOTIP; KI-PE-025),
//! senkrechte Leisten (CCS_VERT).

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_SINGLELINE, DT_VCENTER};
use super::controls::{font_of, info, invalidate, paint, Info, BORDER, TEXT, TEXT_DISABLED};
use super::*;

pub const TOOLBAR_ATOM: u16 = 0xC106;

/// Leiste samt Bildern und Knöpfen in einem Aufruf (Vorläufer von CreateWindowEx + TB_*). 0 bei
/// Breite oder Höhe heißt: Vorgabe der Leiste behalten.
pub(crate) unsafe extern "win64" fn CreateToolbarEx(
    parent: usize,
    style: u32,
    id: u32,
    bitmaps: i32,
    inst: usize,
    bitmap: usize,
    buttons: *const u8,
    count: i32,
    button_w: i32,
    button_h: i32,
    bitmap_w: i32,
    bitmap_h: i32,
    struct_size: u32,
) -> usize {
    let class: Vec<u16> = "ToolbarWindow32\0".encode_utf16().collect();
    let name = class.as_ptr() as usize;
    let h = CreateWindowExW(0, name, std::ptr::null(), style | WS_CHILD, 0, 0, 100, 30, parent, id as usize, 0, 0);
    if h == 0 {
        return 0;
    }
    let size = |w: i32, h: i32| (w & 0xFFFF | h << 16) as isize;
    SendMessageW(h, 0x041E, struct_size as usize, 0); // TB_BUTTONSTRUCTSIZE
    if bitmap_w > 0 && bitmap_h > 0 {
        SendMessageW(h, 0x0420, 0, size(bitmap_w, bitmap_h)); // TB_SETBITMAPSIZE
    }
    if button_w > 0 && button_h > 0 {
        SendMessageW(h, 0x041F, 0, size(button_w, button_h)); // TB_SETBUTTONSIZE
    }
    if bitmaps > 0 {
        // TBADDBITMAP { HINSTANCE hInst; UINT_PTR nID }
        let mut add = [0u8; 16];
        crate::wow::put_ptr(add.as_mut_ptr(), inst);
        crate::wow::put_ptr(add.as_mut_ptr().add(crate::wow::ptr_size()), bitmap);
        SendMessageW(h, 0x0413, bitmaps as usize, add.as_ptr() as isize); // TB_ADDBITMAP
    }
    if count > 0 && !buttons.is_null() {
        SendMessageW(h, 0x0444, count as usize, buttons as isize); // TB_ADDBUTTONSW
    }
    h
}

const WM_NOTIFY: u32 = 0x004E;
const WM_MOUSELEAVE: u32 = 0x02A3;

const TBSTATE_CHECKED: u8 = 0x01;
const TBSTATE_PRESSED: u8 = 0x02;
const TBSTATE_ENABLED: u8 = 0x04;
const TBSTATE_HIDDEN: u8 = 0x08;
const TBSTATE_INDETERMINATE: u8 = 0x10;
const TBSTATE_WRAP: u8 = 0x20;
const TBSTATE_MARKED: u8 = 0x80;

const BTNS_SEP: u8 = 0x01;
const BTNS_CHECK: u8 = 0x02;
const BTNS_GROUP: u8 = 0x04;
const BTNS_DROPDOWN: u8 = 0x08;
const BTNS_AUTOSIZE: u8 = 0x10;
/// iBitmap ohne Bild
const I_IMAGENONE: i32 = -2;
const BTNS_SHOWTEXT: u8 = 0x40;
const BTNS_WHOLEDROPDOWN: u8 = 0x80;

const TBSTYLE_WRAPABLE: u32 = 0x0200;
const TBSTYLE_LIST: u32 = 0x1000;
const CCS_TOP: u32 = 0x0001;
const CCS_NORESIZE: u32 = 0x0004;
const CCS_NOPARENTALIGN: u32 = 0x0008;
const CCS_NODIVIDER: u32 = 0x0040;
const CCS_VERT: u32 = 0x0080;

const TBSTYLE_EX_DRAWDDARROWS: u32 = 0x01;
const TBSTYLE_EX_MIXEDBUTTONS: u32 = 0x08;

const TBN_DROPDOWN: i32 = -710;
const TBDDRET_DEFAULT: isize = 0;

const TBIF_IMAGE: u32 = 0x01;
const TBIF_TEXT: u32 = 0x02;
const TBIF_STATE: u32 = 0x04;
const TBIF_STYLE: u32 = 0x08;
const TBIF_LPARAM: u32 = 0x10;
const TBIF_COMMAND: u32 = 0x20;
const TBIF_SIZE: u32 = 0x40;
const TBIF_BYINDEX: u32 = 0x8000_0000;

/// Breite eines Aufklapppfeils
const DD_W: i32 = 13;

#[derive(Clone, Default)]
struct Button {
    image: i32,
    id: i32,
    state: u8,
    style: u8,
    data: usize,
    /// iString: Index in die Zeichenkettenliste oder eigener Text
    text: Option<String>,
    string_idx: isize,
    cx: i32,
}

#[derive(Clone)]
struct Toolbar {
    buttons: Vec<Button>,
    strings: Vec<String>,
    lists: [usize; 4], // normal, heiß, deaktiviert, gedrückt
    own_list: bool,
    bitmap: (i32, i32),
    button: (i32, i32),
    padding: (i32, i32),
    indent: i32,
    ex_style: u32,
    hot: i32,
    pressed: i32,
    tooltips: usize,
    notify: usize,
    width_limits: (i32, i32),
    /// Eigene Kopien von Knopftexten für TB_GETBUTTON (iString zeigt wie unter Windows auf
    /// den Text des Steuerelements); unter 2 GiB, freigegeben bei WM_NCDESTROY
    str_copies: HashMap<(String, bool), usize>,
}

impl Default for Toolbar {
    fn default() -> Self {
        Toolbar {
            buttons: Vec::new(),
            strings: Vec::new(),
            lists: [0; 4],
            own_list: false,
            bitmap: (16, 15),
            button: (0, 0),
            padding: (7, 6),
            indent: 0,
            ex_style: 0,
            hot: -1,
            pressed: -1,
            tooltips: 0,
            notify: 0,
            width_limits: (0, 0),
            str_copies: HashMap::new(),
        }
    }
}

static BARS: Mutex<Option<HashMap<usize, Toolbar>>> = Mutex::new(None);

fn tb<R>(hwnd: usize, f: impl FnOnce(&mut Toolbar) -> R) -> R {
    let mut g = BARS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new).entry(hwnd).or_default())
}

fn label(t: &Toolbar, b: &Button) -> String {
    if let Some(s) = &b.text {
        return s.clone();
    }
    if b.string_idx >= 0 {
        if let Some(s) = t.strings.get(b.string_idx as usize) {
            return s.clone();
        }
    }
    String::new()
}

fn has_text(t: &Toolbar, i: &Info, b: &Button) -> bool {
    if label(t, b).is_empty() {
        return false;
    }
    // TBSTYLE_EX_MIXEDBUTTONS: Text nur bei BTNS_SHOWTEXT (in der Listenansicht)
    !(t.ex_style & TBSTYLE_EX_MIXEDBUTTONS != 0 && i.style & TBSTYLE_LIST != 0 && b.style & BTNS_SHOWTEXT == 0)
}

fn bitmap_size(t: &Toolbar) -> (i32, i32) {
    super::super::comctl32::icon_size(t.lists[0]).unwrap_or(t.bitmap)
}

/// Lage aller Schaltflächen (versteckte: leeres Rechteck)
struct Layout {
    rects: Vec<(i32, i32, i32, i32)>,
    width: i32,
    height: i32,
}

fn layout(hwnd: usize, t: &Toolbar, i: &Info) -> Layout {
    let dc = g::memory_dc();
    g::select(dc, font_of(hwnd));
    let text_h = g::text_size(dc, "Ag").1;
    let (bw, bh) = bitmap_size(t);
    let list = i.style & TBSTYLE_LIST != 0;
    let any_text = t.buttons.iter().any(|b| has_text(t, i, b));
    // Standardgröße eines Knopfs: Bild + Abstände, bei Text darunter zusätzlich die Textzeile
    let base_h = if t.button.1 > 0 { t.button.1 } else { bh + t.padding.1 + if any_text && !list { text_h + 2 } else { 0 } };
    let base_w = if t.button.0 > 0 { t.button.0 } else { bw + t.padding.0 + 1 };
    let ddarrows = t.ex_style & TBSTYLE_EX_DRAWDDARROWS != 0;
    let mut rects = Vec::with_capacity(t.buttons.len());
    let top = if i.style & CCS_NODIVIDER != 0 { 0 } else { 2 };
    let (mut x, mut y) = (t.indent, top);
    let mut width = 0;
    let wrap_at = if i.style & TBSTYLE_WRAPABLE != 0 { i.cw } else { i32::MAX };
    for b in &t.buttons {
        if b.state & TBSTATE_HIDDEN != 0 {
            rects.push((x, y, x, y));
            continue;
        }
        let w = if b.style & BTNS_SEP != 0 {
            if b.image > 0 {
                b.image
            } else {
                8
            }
        } else if b.cx > 0 {
            b.cx
        } else {
            let tw = if has_text(t, i, b) { g::text_size(dc, &label(t, b).replace('&', "")).0 } else { 0 };
            let mut w = if list && b.image == I_IMAGENONE && tw > 0 {
                // ohne Bild (I_IMAGENONE) nur Text mit Rand
                tw + t.padding.0 + 1
            } else if list {
                base_w + if tw > 0 { tw + 6 } else { 0 }
            } else if b.style & BTNS_AUTOSIZE != 0 || t.button.0 == 0 {
                base_w.max(tw + 8)
            } else {
                base_w
            };
            w = w.clamp(t.width_limits.0.max(0), if t.width_limits.1 > 0 { t.width_limits.1 } else { i32::MAX });
            if b.style & BTNS_WHOLEDROPDOWN != 0 || (b.style & BTNS_DROPDOWN != 0 && ddarrows) {
                w += DD_W;
            }
            w
        };
        if x > t.indent && x + w > wrap_at {
            x = t.indent;
            y += base_h;
        }
        rects.push((x, y, x + w, y + base_h));
        x += w;
        width = width.max(x);
        if b.state & TBSTATE_WRAP != 0 {
            x = t.indent;
            y += base_h;
        }
    }
    g::delete_dc(dc);
    let height = rects.iter().map(|r| r.3).max().unwrap_or(top + base_h).max(top + base_h);
    Layout { rects, width, height }
}

fn hit(hwnd: usize, t: &Toolbar, i: &Info, x: i32, y: i32) -> i32 {
    let l = layout(hwnd, t, i);
    l.rects
        .iter()
        .enumerate()
        .find(|(k, r)| t.buttons[*k].state & TBSTATE_HIDDEN == 0 && x >= r.0 && x < r.2 && y >= r.1 && y < r.3)
        .map_or(-1, |(k, _)| k as i32)
}

fn index_of(t: &Toolbar, id: usize) -> Option<usize> {
    t.buttons.iter().position(|b| b.id as u32 as usize == id & 0xFFFF_FFFF)
}

fn notify_target(hwnd: usize, i: &Info) -> usize {
    let n = tb(hwnd, |t| t.notify);
    if n != 0 {
        n
    } else {
        i.parent
    }
}

/// Am Elternfenster ausrichten (oben bzw. unten mit CCS_*) – außer mit CCS_NORESIZE/NOPARENTALIGN
fn align(hwnd: usize, i: &Info) {
    if i.parent == 0 || i.style & CCS_VERT != 0 {
        return;
    }
    let t = tb(hwnd, |t| t.clone());
    let l = layout(hwnd, &t, i);
    let h = l.height + if i.style & CCS_NODIVIDER != 0 { 0 } else { 2 };
    if i.style & CCS_NORESIZE != 0 {
        return;
    }
    let Some((pw, ph)) = ui(|u| u.wnds.get(&i.parent).map(|p| (p.cw, p.ch))) else { return };
    if i.style & CCS_NOPARENTALIGN != 0 {
        // nur die Höhe anpassen
        SetWindowPos(hwnd, 0, 0, 0, i.cw, h, 0x0002 | 0x0004 | 0x0010);
        return;
    }
    let y = if i.style & 0x3 == 0x3 { ph - h } else { 0 }; // CCS_BOTTOM = 3
    let _ = CCS_TOP;
    SetWindowPos(hwnd, 0, 0, y, pw, h, 0x0004 | 0x0010);
}

/// TBBUTTON in Programmform: (Größe, Versatz dwData, Versatz iString)
fn tbbutton_off() -> (usize, usize, usize) {
    if crate::wow::active() {
        (20, 12, 16)
    } else {
        (32, 16, 24)
    }
}

unsafe fn read_button(p: *const u8, wide: bool) -> Button {
    let (_, od, os) = tbbutton_off();
    let istr = crate::wow::get_ptr(p.add(os)) as isize;
    let istr = if crate::wow::active() { istr as i32 as isize } else { istr };
    // iString: kleine Werte sind Indizes, sonst ein Zeiger auf Text (Doku)
    let own = OWN_TEXTS.lock().unwrap().as_ref().and_then(|m| m.get(&(istr as usize)).cloned());
    let (text, idx) = if let Some(s) = own {
        (Some(s), -1)
    } else if istr > 0xFFFF {
        let s = if wide { super::super::fs::str_w(istr as *const u16) } else { super::super::fs::str_a(istr as *const u8) };
        (Some(s.unwrap_or_default()), -1)
    } else {
        (None, istr)
    };
    if std::env::var_os("NOCTA_PE_TRACE").is_some() {
        eprintln!(
            "nocta-pe: Werkzeugleiste: Knopf id {} Bild {} Zustand {:#x} Stil {:#x} Text {:?}/{}",
            (p.add(4) as *const i32).read_unaligned(),
            (p as *const i32).read_unaligned(),
            *p.add(8),
            *p.add(9),
            text,
            idx
        );
    }
    Button {
        image: (p as *const i32).read_unaligned(),
        id: (p.add(4) as *const i32).read_unaligned(),
        state: *p.add(8),
        style: *p.add(9),
        data: crate::wow::get_ptr(p.add(od)),
        text,
        string_idx: idx,
        cx: 0,
    }
}

/// Dauerhafte, NUL-terminierte Kopie eines Knopftexts (UTF-16 oder ANSI)
fn text_copy(t: &mut Toolbar, s: &str, wide: bool) -> usize {
    if let Some(&p) = t.str_copies.get(&(s.to_string(), wide)) {
        return p;
    }
    let bytes: Vec<u8> =
        if wide { s.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect() } else { s.bytes().chain([0]).collect() };
    // SAFETY: frisch angelegter Puffer passender Größe
    let p = unsafe { super::super::heap::malloc(bytes.len()) };
    if p.is_null() {
        return 0;
    }
    // SAFETY: p hat bytes.len() Byte
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
    t.str_copies.insert((s.to_string(), wide), p as usize);
    OWN_TEXTS.lock().unwrap().get_or_insert_with(HashMap::new).insert(p as usize, s.to_string());
    p as usize
}

/// Zeiger aus TB_GETBUTTON → Text: Programme (MFC) fügen Knöpfe damit auch über die A-Fassung
/// wieder ein; das Steuerelement erkennt seine eigenen Kopien
static OWN_TEXTS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);

unsafe fn write_button(p: *mut u8, b: &Button) {
    let (_, od, os) = tbbutton_off();
    (p as *mut i32).write_unaligned(b.image);
    (p.add(4) as *mut i32).write_unaligned(b.id);
    *p.add(8) = b.state;
    *p.add(9) = b.style;
    crate::wow::put_ptr(p.add(od), b.data);
    crate::wow::put_ptr(p.add(os), b.string_idx as usize);
}

unsafe fn str_out(s: &str, buf: usize, wide: bool) -> isize {
    let n = if wide { s.encode_utf16().count() } else { s.len() };
    if buf != 0 {
        if wide {
            let w: Vec<u16> = s.encode_utf16().collect();
            std::ptr::copy_nonoverlapping(w.as_ptr(), buf as *mut u16, w.len());
            *(buf as *mut u16).add(w.len()) = 0;
        } else {
            std::ptr::copy_nonoverlapping(s.as_ptr(), buf as *mut u8, s.len());
            *(buf as *mut u8).add(s.len()) = 0;
        }
    }
    n as isize
}

/// TB_ADDSTRING: Ressourcen-ID (hInst ≠ 0) oder Liste aus NUL-getrennten Texten (doppeltes NUL)
unsafe fn add_strings(hwnd: usize, inst: usize, p: isize, wide: bool) -> isize {
    let mut new = Vec::new();
    if inst != 0 && (p as usize) < 0x10000 {
        let s = super::super::rsrc::string(inst, p as u32).map(|v| String::from_utf16_lossy(&v)).unwrap_or_default();
        // Ressourcentext: erstes Zeichen ist das Trennzeichen
        let mut chars = s.chars();
        match chars.next() {
            Some(sep) => new.extend(chars.as_str().split(sep).filter(|x| !x.is_empty()).map(String::from)),
            None => return -1,
        }
    } else if p != 0 {
        let mut q = p as usize;
        loop {
            let s =
                if wide { super::super::fs::str_w(q as *const u16) } else { super::super::fs::str_a(q as *const u8) }.unwrap_or_default();
            if s.is_empty() {
                break;
            }
            q += if wide { (s.encode_utf16().count() + 1) * 2 } else { s.len() + 1 };
            new.push(s);
        }
    } else {
        return -1;
    }
    tb(hwnd, |t| {
        let first = t.strings.len() as isize;
        t.strings.extend(new);
        first
    })
}

fn click(hwnd: usize, i: &Info, k: usize) {
    let (id, style) = tb(hwnd, |t| {
        let b = &mut t.buttons[k];
        if b.style & BTNS_CHECK != 0 {
            if b.style & BTNS_GROUP != 0 {
                b.state |= TBSTATE_CHECKED;
            } else {
                b.state ^= TBSTATE_CHECKED;
            }
        }
        (b.id, b.style)
    });
    if style & BTNS_CHECK != 0 && style & BTNS_GROUP != 0 {
        uncheck_group(hwnd, k);
    }
    invalidate(hwnd);
    let target = notify_target(hwnd, i);
    if target != 0 {
        send(target, WM_COMMAND, id as u16 as usize, hwnd as isize);
    }
}

/// Gruppenknöpfe: angrenzende BTNS_CHECKGROUP-Knöpfe ohne Trenner bilden eine Gruppe
fn uncheck_group(hwnd: usize, k: usize) {
    tb(hwnd, |t| {
        let grp = |b: &Button| b.style & (BTNS_CHECK | BTNS_GROUP) == (BTNS_CHECK | BTNS_GROUP);
        let mut a = k;
        while a > 0 && grp(&t.buttons[a - 1]) {
            a -= 1;
        }
        let mut e = k;
        while e + 1 < t.buttons.len() && grp(&t.buttons[e + 1]) {
            e += 1;
        }
        for j in a..=e {
            if j != k {
                t.buttons[j].state &= !TBSTATE_CHECKED;
            }
        }
    });
}

/// TBN_DROPDOWN mit NMTOOLBAR: NMHDR, iItem@24, TBBUTTON@28/32, cchText, pszText, rcButton
fn dropdown(hwnd: usize, i: &Info, k: usize, r: (i32, i32, i32, i32)) -> isize {
    let target = notify_target(hwnd, i);
    if target == 0 {
        return TBDDRET_DEFAULT;
    }
    let b = tb(hwnd, |t| t.buttons[k].clone());
    let mut nm = [0u8; 96];
    nm[0..8].copy_from_slice(&hwnd.to_le_bytes());
    nm[8..16].copy_from_slice(&i.id.to_le_bytes());
    nm[16..20].copy_from_slice(&TBN_DROPDOWN.to_le_bytes());
    nm[24..28].copy_from_slice(&b.id.to_le_bytes());
    // TBBUTTON (x64) ab 32
    nm[32..36].copy_from_slice(&b.image.to_le_bytes());
    nm[36..40].copy_from_slice(&b.id.to_le_bytes());
    nm[40] = b.state;
    nm[41] = b.style;
    nm[48..56].copy_from_slice(&b.data.to_le_bytes());
    nm[56..64].copy_from_slice(&b.string_idx.to_le_bytes());
    // cchText@64, pszText@72, rcButton@80
    for (n, v) in [r.0, r.1, r.2, r.3].iter().enumerate() {
        nm[80 + 4 * n..84 + 4 * n].copy_from_slice(&v.to_le_bytes());
    }
    send(target, WM_NOTIFY, i.id, nm.as_ptr() as isize)
}

pub extern "win64" fn toolbar_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(i) = info(hwnd) else { return 0 };
    if msg == WM_CREATE {
        if i.style & CCS_VERT != 0 {
            eprintln!("nocta-pe: ToolbarWindow32: senkrechte Leiste (CCS_VERT) wird waagerecht angeordnet");
        }
        tb(hwnd, |_| ());
        align(hwnd, &i);
        return 0;
    }
    if let Some(r) = super::controls::common(hwnd, msg, wp, lp) {
        if msg == WM_NCDESTROY {
            if let Some(t) = BARS.lock().unwrap().as_mut().and_then(|m| m.remove(&hwnd)) {
                for p in t.str_copies.into_values() {
                    if let Some(m) = OWN_TEXTS.lock().unwrap().as_mut() {
                        m.remove(&p);
                    }
                    // SAFETY: von heap::malloc in text_copy angelegt
                    unsafe { super::super::heap::free(p as *mut u8) };
                }
            }
        }
        return r;
    }
    let wide_of = |a: u32| msg != a;
    // SAFETY: Zeiger-lParams der TB_*-Nachrichten zeigen laut Doku auf die genannten Strukturen
    unsafe {
        match msg {
            WM_ERASEBKGND => 1,
            WM_SIZE => {
                invalidate(hwnd);
                0
            }
            WM_PAINT => {
                let t = tb(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                paint(hwnd, |dc, i| draw(dc, i, &t, &l));
                0
            }
            WM_MOUSEMOVE => {
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                let t = tb(hwnd, |t| t.clone());
                let k = hit(hwnd, &t, &i, x, y);
                let k = if k >= 0 && (t.buttons[k as usize].style & BTNS_SEP != 0 || t.buttons[k as usize].state & TBSTATE_ENABLED == 0) {
                    -1
                } else {
                    k
                };
                if k != t.hot {
                    tb(hwnd, |t| t.hot = k);
                    invalidate(hwnd);
                }
                0
            }
            WM_MOUSELEAVE => {
                tb(hwnd, |t| t.hot = -1);
                invalidate(hwnd);
                0
            }
            WM_LBUTTONDOWN => {
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                let t = tb(hwnd, |t| t.clone());
                let k = hit(hwnd, &t, &i, x, y);
                if k < 0 {
                    return 0;
                }
                let b = &t.buttons[k as usize];
                if b.style & BTNS_SEP != 0 || b.state & TBSTATE_ENABLED == 0 {
                    return 0;
                }
                let l = layout(hwnd, &t, &i);
                let r = l.rects[k as usize];
                let on_arrow = b.style & BTNS_WHOLEDROPDOWN != 0
                    || (b.style & BTNS_DROPDOWN != 0 && (t.ex_style & TBSTYLE_EX_DRAWDDARROWS == 0 || x >= r.2 - DD_W));
                if on_arrow {
                    tb(hwnd, |t| t.buttons[k as usize].state |= TBSTATE_PRESSED);
                    invalidate(hwnd);
                    dropdown(hwnd, &i, k as usize, r);
                    tb(hwnd, |t| {
                        if let Some(b) = t.buttons.get_mut(k as usize) {
                            b.state &= !TBSTATE_PRESSED;
                        }
                    });
                    invalidate(hwnd);
                    return 0;
                }
                tb(hwnd, |t| {
                    t.pressed = k;
                    t.buttons[k as usize].state |= TBSTATE_PRESSED;
                });
                SetCapture(hwnd);
                invalidate(hwnd);
                0
            }
            WM_LBUTTONUP => {
                let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                let p = tb(hwnd, |t| std::mem::replace(&mut t.pressed, -1));
                if p < 0 {
                    return 0;
                }
                ReleaseCapture();
                tb(hwnd, |t| {
                    if let Some(b) = t.buttons.get_mut(p as usize) {
                        b.state &= !TBSTATE_PRESSED;
                    }
                });
                let t = tb(hwnd, |t| t.clone());
                if hit(hwnd, &t, &i, x, y) == p {
                    click(hwnd, &i, p as usize);
                }
                invalidate(hwnd);
                0
            }
            0x0401 | 0x0402 | 0x0403 | 0x0404 | 0x0405 | 0x0406 => {
                // TB_ENABLEBUTTON, CHECKBUTTON, PRESSBUTTON, HIDEBUTTON, INDETERMINATE, MARKBUTTON
                let bit = [TBSTATE_ENABLED, TBSTATE_CHECKED, TBSTATE_PRESSED, TBSTATE_HIDDEN, TBSTATE_INDETERMINATE, TBSTATE_MARKED]
                    [(msg - 0x401) as usize];
                let on = lp & 0xFFFF != 0;
                let ok = tb(hwnd, |t| match index_of(t, wp) {
                    Some(k) => {
                        if on {
                            t.buttons[k].state |= bit;
                        } else {
                            t.buttons[k].state &= !bit;
                        }
                        true
                    }
                    None => false,
                });
                if ok && msg == 0x0402 && on {
                    if let Some(k) = tb(hwnd, |t| index_of(t, wp)) {
                        if tb(hwnd, |t| t.buttons[k].style & BTNS_GROUP != 0) {
                            uncheck_group(hwnd, k);
                        }
                    }
                }
                invalidate(hwnd);
                ok as isize
            }
            0x0409..=0x040E => {
                // TB_ISBUTTONENABLED … ISBUTTONHIGHLIGHTED
                let bit = [TBSTATE_ENABLED, TBSTATE_CHECKED, TBSTATE_PRESSED, TBSTATE_HIDDEN, TBSTATE_INDETERMINATE, TBSTATE_MARKED]
                    [(msg - 0x409) as usize];
                tb(hwnd, |t| index_of(t, wp).map_or(-1, |k| (t.buttons[k].state & bit != 0) as isize))
            }
            0x0411 => {
                // TB_SETSTATE
                let ok = tb(hwnd, |t| index_of(t, wp).map(|k| t.buttons[k].state = lp as u8).is_some());
                invalidate(hwnd);
                ok as isize
            }
            0x0412 => tb(hwnd, |t| index_of(t, wp).map_or(-1, |k| t.buttons[k].state as isize)), // TB_GETSTATE
            0x0413 => {
                // TB_ADDBITMAP(n, TBADDBITMAP{hInst, nID}): Rückgabe Index des ersten neuen Bilds
                if lp == 0 {
                    return -1;
                }
                let inst = crate::wow::get_ptr(lp as *const u8);
                let id = crate::wow::get_ptr((lp as *const u8).add(crate::wow::ptr_size()));
                if inst == usize::MAX || (crate::wow::active() && inst == 0xFFFF_FFFF) {
                    eprintln!("nocta-pe: ToolbarWindow32: Systembilder (HINST_COMMCTRL) werden nicht mitgeliefert");
                    return -1;
                }
                let hbm = if inst == 0 { id } else { super::super::rsrc::LoadImageW(inst, id, 0, 0, 0, 0) };
                if hbm == 0 {
                    return -1;
                }
                let (bw, bh) = tb(hwnd, |t| t.bitmap);
                let list = tb(hwnd, |t| {
                    if t.lists[0] == 0 {
                        t.own_list = true;
                        t.lists[0] = super::super::comctl32::new_list(bw, bh);
                    }
                    t.lists[0]
                });
                let first = super::super::comctl32::count(list);
                if super::super::comctl32::add_mapped(list, hbm) < 0 {
                    return -1;
                }
                invalidate(hwnd);
                first as isize
            }
            0x0414 | 0x0444 | 0x0415 | 0x0443 => {
                // TB_ADDBUTTONSA/W(n, TBBUTTON*), TB_INSERTBUTTONA/W(index, TBBUTTON*)
                if lp == 0 {
                    return 0;
                }
                let wide = msg == 0x0444 || msg == 0x0443;
                let insert = msg == 0x0415 || msg == 0x0443;
                let (size, _, _) = tbbutton_off();
                let n = if insert { 1 } else { wp };
                let new: Vec<Button> = (0..n).map(|k| read_button((lp as *const u8).add(k * size), wide)).collect();
                tb(hwnd, |t| {
                    if insert && (wp as i32) >= 0 && wp < t.buttons.len() {
                        t.buttons.insert(wp, new.into_iter().next().unwrap());
                    } else {
                        t.buttons.extend(new);
                    }
                });
                invalidate(hwnd);
                1
            }
            0x0416 => {
                // TB_DELETEBUTTON(index)
                let ok = tb(hwnd, |t| {
                    if wp < t.buttons.len() {
                        t.buttons.remove(wp);
                        true
                    } else {
                        false
                    }
                });
                invalidate(hwnd);
                ok as isize
            }
            0x0417 => {
                // TB_GETBUTTON(index, TBBUTTON*)
                let Some(mut b) = tb(hwnd, |t| t.buttons.get(wp).cloned()) else { return 0 };
                if let Some(s) = &b.text {
                    // Text als Zeiger zurückgeben: MFC fügt Knöpfe mit diesen Daten neu ein
                    b.string_idx = tb(hwnd, |t| text_copy(t, s, super::controls::wide())) as isize;
                }
                if lp != 0 {
                    write_button(lp as *mut u8, &b);
                }
                1
            }
            0x0418 => tb(hwnd, |t| t.buttons.len() as isize), // TB_BUTTONCOUNT
            0x0419 => tb(hwnd, |t| index_of(t, wp).map_or(-1, |k| k as isize)), // TB_COMMANDTOINDEX
            0x041A | 0x044C => {
                eprintln!("nocta-pe: ToolbarWindow32: TB_SAVERESTORE wird nicht unterstützt");
                0
            }
            0x041B => {
                eprintln!("nocta-pe: ToolbarWindow32: Anpassen-Dialog (TB_CUSTOMIZE) wird nicht unterstützt");
                0
            }
            0x041C | 0x044D => add_strings(hwnd, wp, lp, msg == 0x044D), // TB_ADDSTRINGA/W
            0x041D => {
                // TB_GETITEMRECT(index, RECT*)
                let t = tb(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                let Some(&(a, b, c, d)) = l.rects.get(wp) else { return 0 };
                if lp != 0 {
                    std::ptr::copy_nonoverlapping([a, b, c, d].as_ptr(), lp as *mut i32, 4);
                }
                1
            }
            0x041E => 0, // TB_BUTTONSTRUCTSIZE: Größe ergibt sich aus der Programmart (32/64 Bit)
            0x041F => {
                // TB_SETBUTTONSIZE
                tb(hwnd, |t| t.button = ((lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32));
                invalidate(hwnd);
                1
            }
            0x0420 => {
                // TB_SETBITMAPSIZE
                tb(hwnd, |t| t.bitmap = ((lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32));
                invalidate(hwnd);
                1
            }
            0x0421 => {
                // TB_AUTOSIZE
                align(hwnd, &i);
                invalidate(hwnd);
                0
            }
            0x0423 => tb(hwnd, |t| t.tooltips) as isize, // TB_GETTOOLTIPS
            0x0424 => {
                tb(hwnd, |t| t.tooltips = wp); // TB_SETTOOLTIPS
                0
            }
            0x0425 => tb(hwnd, |t| std::mem::replace(&mut t.notify, wp)) as isize, // TB_SETPARENT
            0x0428 => {
                // TB_GETROWS
                let t = tb(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                let mut ys: Vec<i32> = l.rects.iter().map(|r| r.1).collect();
                ys.dedup();
                ys.len().max(1) as isize
            }
            0x042A => {
                // TB_SETCMDID(index, id)
                tb(hwnd, |t| t.buttons.get_mut(wp).map(|b| b.id = lp as i32).is_some()) as isize
            }
            0x042B => {
                // TB_CHANGEBITMAP(id, iBitmap)
                let ok = tb(hwnd, |t| index_of(t, wp).map(|k| t.buttons[k].image = lp as i32).is_some());
                invalidate(hwnd);
                ok as isize
            }
            0x042C => tb(hwnd, |t| index_of(t, wp).map_or(0, |k| t.buttons[k].image as isize)), // TB_GETBITMAP
            0x042D | 0x044B => {
                // TB_GETBUTTONTEXTA/W(id, buf): Länge bzw. -1
                let s = tb(hwnd, |t| index_of(t, wp).map(|k| label(t, &t.buttons[k])));
                match s {
                    Some(s) => str_out(&s, lp as usize, msg == 0x044B),
                    None => -1,
                }
            }
            0x042F => {
                // TB_SETINDENT
                tb(hwnd, |t| t.indent = wp as i32);
                invalidate(hwnd);
                1
            }
            0x0430 | 0x0434 | 0x0436 | 0x0468 => {
                // TB_SETIMAGELIST / HOT / DISABLED / PRESSED: Rückgabe die alte
                let slot = match msg {
                    0x0430 => 0,
                    0x0434 => 1,
                    0x0436 => 2,
                    _ => 3,
                };
                // TB_SETPRESSEDIMAGELIST hat die Liste im lParam, die anderen auch (wParam = Index)
                let old = tb(hwnd, |t| {
                    if slot == 0 {
                        t.own_list = false;
                    }
                    std::mem::replace(&mut t.lists[slot], lp as usize)
                });
                invalidate(hwnd);
                old as isize
            }
            0x0431 | 0x0435 | 0x0437 | 0x0469 => {
                let slot = match msg {
                    0x0431 => 0,
                    0x0435 => 1,
                    0x0437 => 2,
                    _ => 3,
                };
                tb(hwnd, |t| t.lists[slot]) as isize
            }
            0x0432 => {
                eprintln!("nocta-pe: ToolbarWindow32: Systembilder (TB_LOADIMAGES) werden nicht mitgeliefert");
                0
            }
            0x0433 => {
                // TB_GETRECT(id, RECT*)
                let t = tb(hwnd, |t| t.clone());
                let Some(k) = index_of(&t, wp) else { return 0 };
                let l = layout(hwnd, &t, &i);
                let (a, b, c, d) = l.rects[k];
                if lp != 0 {
                    std::ptr::copy_nonoverlapping([a, b, c, d].as_ptr(), lp as *mut i32, 4);
                }
                1
            }
            0x0438 => {
                // TB_SETSTYLE
                ui(|u| u.wnds.get_mut(&hwnd).map(|w| w.style = lp as u32));
                invalidate(hwnd);
                0
            }
            0x0439 => i.style as isize, // TB_GETSTYLE
            0x043A => {
                // TB_GETBUTTONSIZE
                let t = tb(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                let (w, h) = l.rects.iter().zip(&t.buttons).find(|(_, b)| b.style & BTNS_SEP == 0).map_or_else(
                    || (bitmap_size(&t).0 + t.padding.0 + 1, bitmap_size(&t).1 + t.padding.1),
                    |(r, _)| (r.2 - r.0, r.3 - r.1),
                );
                ((h as isize & 0xFFFF) << 16) | (w as isize & 0xFFFF)
            }
            0x043B => {
                // TB_SETBUTTONWIDTH(0, MAKELPARAM(min, max))
                tb(hwnd, |t| t.width_limits = ((lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32));
                invalidate(hwnd);
                1
            }
            0x043C => 1, // TB_SETMAXTEXTROWS: Texte sind einzeilig
            0x043D => 1, // TB_GETTEXTROWS
            0x043F | 0x0441 => button_info(hwnd, wp, lp as *mut u8, wide_of(0x0441), false), // TB_GETBUTTONINFOW/A
            0x0440 | 0x0442 => {
                let r = button_info(hwnd, wp, lp as *mut u8, wide_of(0x0442), true); // TB_SETBUTTONINFOW/A
                invalidate(hwnd);
                r
            }
            0x0445 => {
                // TB_HITTEST(POINT*): Index oder negativ
                if lp == 0 {
                    return -1;
                }
                let p = lp as *const i32;
                let t = tb(hwnd, |t| t.clone());
                let k = hit(hwnd, &t, &i, p.read_unaligned(), p.add(1).read_unaligned());
                if k >= 0 && t.buttons[k as usize].style & BTNS_SEP != 0 {
                    -(k as isize) - 1
                } else {
                    k as isize
                }
            }
            0x0446 => 0,                            // TB_SETDRAWTEXTFLAGS: alte Flags (keine)
            0x0447 => tb(hwnd, |t| t.hot) as isize, // TB_GETHOTITEM
            0x0448 | 0x045E => {
                // TB_SETHOTITEM(2)
                let old = tb(hwnd, |t| std::mem::replace(&mut t.hot, wp as i32));
                invalidate(hwnd);
                old as isize
            }
            0x0449 | 0x044A => 0, // TB_SET/GETANCHORHIGHLIGHT
            0x044E | 0x045A => {
                // TB_MAPACCELERATORA/W(ch, UINT* id): Zugriffstaste im Text („&Datei“)
                let ch = char::from_u32(wp as u32).map(|c| c.to_lowercase().to_string()).unwrap_or_default();
                let id = tb(hwnd, |t| {
                    t.buttons
                        .iter()
                        .find(|b| {
                            let s = label(t, b).to_lowercase();
                            s.find('&').is_some_and(|p| s[p + 1..].starts_with(&ch))
                        })
                        .map(|b| b.id)
                });
                match id {
                    Some(id) if lp != 0 => {
                        (lp as *mut u32).write_unaligned(id as u32);
                        1
                    }
                    _ => 0,
                }
            }
            0x044F..=0x0451 | 0x0458 | 0x0459 => 0, // Einfügemarken: nicht unterstützt
            0x0452 => {
                // TB_MOVEBUTTON(from, to)
                let ok = tb(hwnd, |t| {
                    let to = lp as usize;
                    if wp < t.buttons.len() && to < t.buttons.len() {
                        let b = t.buttons.remove(wp);
                        t.buttons.insert(to, b);
                        true
                    } else {
                        false
                    }
                });
                invalidate(hwnd);
                ok as isize
            }
            0x0453 | 0x0463 => {
                // TB_GETMAXSIZE(0, SIZE*), TB_GETIDEALSIZE(fHeight, SIZE*)
                let t = tb(hwnd, |t| t.clone());
                let l = layout(hwnd, &t, &i);
                if lp != 0 {
                    let p = lp as *mut i32;
                    if msg == 0x0463 && wp != 0 {
                        p.add(1).write_unaligned(l.height);
                    } else if msg == 0x0463 {
                        p.write_unaligned(l.width);
                    } else {
                        p.write_unaligned(l.width);
                        p.add(1).write_unaligned(l.height);
                    }
                }
                1
            }
            0x0454 => {
                // TB_SETEXTENDEDSTYLE: Rückgabe alter Stil
                let old = tb(hwnd, |t| std::mem::replace(&mut t.ex_style, lp as u32));
                invalidate(hwnd);
                old as isize
            }
            0x0455 => tb(hwnd, |t| t.ex_style) as isize, // TB_GETEXTENDEDSTYLE
            0x0456 => tb(hwnd, |t| ((t.padding.1 as isize & 0xFFFF) << 16) | (t.padding.0 as isize & 0xFFFF)), // TB_GETPADDING
            0x0457 => {
                // TB_SETPADDING: Rückgabe alte Abstände
                let old = tb(hwnd, |t| std::mem::replace(&mut t.padding, ((lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32)));
                invalidate(hwnd);
                ((old.1 as isize & 0xFFFF) << 16) | (old.0 as isize & 0xFFFF)
            }
            0x045B | 0x045C => {
                // TB_GETSTRINGW/A(MAKEWPARAM(cch, index), buf)
                let (cch, idx) = (wp & 0xFFFF, (wp >> 16) & 0xFFFF);
                let Some(s) = tb(hwnd, |t| t.strings.get(idx).cloned()) else { return -1 };
                if lp != 0 && cch > 0 {
                    let s: String = s.chars().take(cch - 1).collect();
                    str_out(&s, lp as usize, msg == 0x045B)
                } else {
                    (if msg == 0x045B { s.encode_utf16().count() } else { s.len() }) as isize
                }
            }
            0x0462 => tb(hwnd, |t| t.lists.iter().filter(|&&l| l != 0).count()) as isize, // TB_GETIMAGELISTCOUNT
            0x2005 | 0x2006 => 1,                                                         // CCM_SET/GETUNICODEFORMAT
            0x2007 => 6,                                                                  // CCM_SETVERSION
            0x2008 => 6,                                                                  // CCM_GETVERSION
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// TBBUTTONINFO (x64): cbSize, dwMask, idCommand@8, iImage@12, fsState@16, fsStyle@17, cx@18,
/// lParam@24, pszText@32, cchText@40; (x86): lParam@20, pszText@24, cchText@28.
unsafe fn button_info(hwnd: usize, key: usize, p: *mut u8, wide: bool, set: bool) -> isize {
    if p.is_null() {
        return -1;
    }
    let (ol, ot, oc) = if crate::wow::active() { (20, 24, 28) } else { (24, 32, 40) };
    let mask = (p.add(4) as *const u32).read_unaligned();
    let k = tb(hwnd, |t| if mask & TBIF_BYINDEX != 0 { (key < t.buttons.len()).then_some(key) } else { index_of(t, key) });
    let Some(k) = k else { return -1 };
    if set {
        let text = if mask & TBIF_TEXT != 0 {
            let s = crate::wow::get_ptr(p.add(ot));
            Some(if s == 0 {
                String::new()
            } else if wide {
                super::super::fs::str_w(s as *const u16).unwrap_or_default()
            } else {
                super::super::fs::str_a(s as *const u8).unwrap_or_default()
            })
        } else {
            None
        };
        tb(hwnd, |t| {
            let b = &mut t.buttons[k];
            if mask & TBIF_COMMAND != 0 {
                b.id = (p.add(8) as *const i32).read_unaligned();
            }
            if mask & TBIF_IMAGE != 0 {
                b.image = (p.add(12) as *const i32).read_unaligned();
            }
            if mask & TBIF_STATE != 0 {
                b.state = *p.add(16);
            }
            if mask & TBIF_STYLE != 0 {
                b.style = *p.add(17);
            }
            if mask & TBIF_SIZE != 0 {
                b.cx = (p.add(18) as *const u16).read_unaligned() as i32;
            }
            if mask & TBIF_LPARAM != 0 {
                b.data = crate::wow::get_ptr(p.add(ol));
            }
            if let Some(s) = text {
                b.text = Some(s);
            }
        });
        return 1;
    }
    let (b, text) = tb(hwnd, |t| (t.buttons[k].clone(), label(t, &t.buttons[k])));
    if mask & TBIF_COMMAND != 0 {
        (p.add(8) as *mut i32).write_unaligned(b.id);
    }
    if mask & TBIF_IMAGE != 0 {
        (p.add(12) as *mut i32).write_unaligned(b.image);
    }
    if mask & TBIF_STATE != 0 {
        *p.add(16) = b.state;
    }
    if mask & TBIF_STYLE != 0 {
        *p.add(17) = b.style;
    }
    if mask & TBIF_SIZE != 0 {
        (p.add(18) as *mut u16).write_unaligned(b.cx as u16);
    }
    if mask & TBIF_LPARAM != 0 {
        crate::wow::put_ptr(p.add(ol), b.data);
    }
    if mask & TBIF_TEXT != 0 {
        let buf = crate::wow::get_ptr(p.add(ot));
        let cch = (p.add(oc) as *const i32).read_unaligned();
        if buf != 0 && cch > 0 {
            let s: String = text.chars().take(cch as usize - 1).collect();
            str_out(&s, buf, wide);
        }
    }
    k as isize
}

fn draw(dc: usize, i: &Info, t: &Toolbar, l: &Layout) {
    g::fill(dc, 0, 0, i.cw, i.ch, g::sys_px(15));
    if i.style & CCS_NODIVIDER == 0 {
        g::line(dc, 0, 0, i.cw, 0, 1, BORDER);
    }
    let (bw, bh) = bitmap_size(t);
    let list = i.style & TBSTYLE_LIST != 0;
    let ddarrows = t.ex_style & TBSTYLE_EX_DRAWDDARROWS != 0;
    for (k, (b, &(a, y0, c, y1))) in t.buttons.iter().zip(&l.rects).enumerate() {
        if b.state & TBSTATE_HIDDEN != 0 || c <= a {
            continue;
        }
        if b.style & BTNS_SEP != 0 {
            let x = (a + c) / 2;
            g::line(dc, x, y0 + 3, x, y1 - 3, 1, BORDER);
            continue;
        }
        let enabled = b.state & TBSTATE_ENABLED != 0;
        let pressed = b.state & TBSTATE_PRESSED != 0;
        let checked = b.state & TBSTATE_CHECKED != 0;
        let hot = k as i32 == t.hot && enabled;
        if pressed || checked || hot {
            let fill = if pressed {
                0xC8D9EF
            } else if checked {
                0xDCE6F4
            } else {
                0xE8EFF8
            };
            g::round_rect(dc, a + 1, y0 + 1, c - 1, y1 - 1, 4.0, Some(fill), Some(0xA9C1E2));
        }
        let arrow = b.style & BTNS_WHOLEDROPDOWN != 0 || (b.style & BTNS_DROPDOWN != 0 && ddarrows);
        let body_r = if arrow { c - DD_W } else { c };
        let off = if pressed { 1 } else { 0 };
        // Zugriffstasten-Präfixe wie DrawText: „&&“ → „&“, einzelnes „&“ entfällt
        let text = has_text(t, i, b).then(|| label(t, b).replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&"));
        let noimg = b.image == I_IMAGENONE;
        // Bild: heiß/gedrückt/deaktiviert, falls vorhanden, sonst normal
        let list_h = if !enabled && t.lists[2] != 0 {
            t.lists[2]
        } else if pressed && t.lists[3] != 0 {
            t.lists[3]
        } else if hot && t.lists[1] != 0 {
            t.lists[1]
        } else {
            t.lists[0]
        };
        let img_x = if list || text.is_none() {
            if list && text.is_some() {
                a + 4
            } else {
                a + (body_r - a - bw) / 2
            }
        } else {
            a + (body_r - a - bw) / 2
        };
        let img_y = if list || text.is_none() { y0 + (y1 - y0 - bh) / 2 } else { y0 + 3 };
        if b.image >= 0 && list_h != 0 {
            super::super::comctl32::draw(list_h, b.image, dc, img_x + off, img_y + off);
        }
        if let Some(s) = text {
            g::text_color(dc, if enabled { TEXT } else { TEXT_DISABLED });
            if list {
                let tx = if noimg { a + 3 } else { img_x + bw + 4 };
                g::text(dc, &s, tx + off, y0 + off, body_r - 2, y1, DT_SINGLELINE | DT_VCENTER);
            } else {
                g::text(dc, &s, a + 2 + off, img_y + bh + 1 + off, body_r - 2, y1 - 1, DT_SINGLELINE | 0x1);
            }
        }
        if arrow {
            // kleiner Pfeil nach unten
            let cx = body_r + DD_W / 2;
            let cy = (y0 + y1) / 2;
            let col = if enabled { TEXT } else { TEXT_DISABLED };
            for d in 0..3 {
                g::line(dc, cx - 2 + d, cy - 1 + d, cx + 3 - d, cy - 1 + d, 1, col);
            }
            if ddarrows && b.style & BTNS_WHOLEDROPDOWN == 0 && (hot || pressed) {
                g::line(dc, body_r, y0 + 3, body_r, y1 - 3, 1, 0xA9C1E2);
            }
        }
    }
}
