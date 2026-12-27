//! Eingebaute Steuerelemente (W6b): BUTTON (Druckknopf, Kontrollkästchen, Optionsfeld,
//! Gruppenrahmen), STATIC, EDIT – sowie MessageBox und IsDialogMessage.
//!
//! Gezeichnet wird mit gdi32 in den Puffer des Kindfensters. Das Aussehen folgt einem schlichten,
//! hellen Windows-Stil, damit Programme so aussehen, wie ihre Entwickler sie gestaltet haben.
//! Benachrichtigungen (BN_CLICKED, EN_CHANGE …) gehen wie unter Windows als WM_COMMAND an das
//! Elternfenster.

use super::super::gdi32::api as g;
use super::super::gdi32::{DT_CALCRECT, DT_CENTER, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK};
use super::*;

// ---- Konstanten ----------------------------------------------------------------------------------

pub const WM_ENABLE: u32 = 0x000A;
pub const WM_SETFONT: u32 = 0x0030;
pub const WM_GETFONT: u32 = 0x0031;
pub const WM_GETDLGCODE: u32 = 0x0087;
pub const WM_CTLCOLOREDIT: u32 = 0x0133;
pub const WM_CTLCOLORBTN: u32 = 0x0135;
pub const WM_CTLCOLORSTATIC: u32 = 0x0138;

const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BM_GETSTATE: u32 = 0x00F2;
const BM_SETSTATE: u32 = 0x00F3;
const BM_SETSTYLE: u32 = 0x00F4;
const BM_CLICK: u32 = 0x00F5;

const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_GETLINECOUNT: u32 = 0x00BA;
const EM_LIMITTEXT: u32 = 0x00C5;
const EM_SETREADONLY: u32 = 0x00CF;

const BS_TYPEMASK: u32 = 0xF;
const BS_PUSHBUTTON: u32 = 0;
const BS_DEFPUSHBUTTON: u32 = 1;
const BS_AUTOCHECKBOX: u32 = 3;
const BS_RADIOBUTTON: u32 = 4;
const BS_AUTO3STATE: u32 = 6;
const BS_GROUPBOX: u32 = 7;
const BS_AUTORADIOBUTTON: u32 = 9;
/// Teilknöpfe (comctl32 6): Druckknopf mit eigenem Pfeilbereich rechts
const BS_OWNERDRAW: u32 = 0xB;
const BS_SPLITBUTTON: u32 = 0xC;
const BS_DEFSPLITBUTTON: u32 = 0xD;
/// Breite des Pfeilbereichs eines Teilknopfs
const SPLIT_W: i32 = 18;
/// BCN_DROPDOWN = BCN_FIRST (-1250) + 2
const BCN_DROPDOWN: i32 = -1248;
const WM_NOTIFY: u32 = 0x004E;
const BCM_SETDROPDOWNSTATE: u32 = 0x1606;
const BCM_SETSPLITINFO: u32 = 0x1607;
const BCM_GETSPLITINFO: u32 = 0x1608;

const SS_TYPEMASK: u32 = 0x1F;
const SS_CENTER: u32 = 1;
const SS_RIGHT: u32 = 2;
const SS_OWNERDRAW: u32 = 0xD;
const SS_NOTIFY: u32 = 0x100;
const SS_CENTERIMAGE: u32 = 0x200;

const ES_CENTER: u32 = 1;
const ES_RIGHT: u32 = 2;
const ES_MULTILINE: u32 = 4;
const ES_PASSWORD: u32 = 0x20;
const ES_READONLY: u32 = 0x800;
const ES_NUMBER: u32 = 0x2000;

const BN_CLICKED: usize = 0;
const EN_SETFOCUS: usize = 0x0100;
const EN_KILLFOCUS: usize = 0x0200;
const EN_CHANGE: usize = 0x0300;
const STN_CLICKED: usize = 0;

const WS_DISABLED: u32 = 0x0800_0000;
pub(super) const WS_TABSTOP: u32 = 0x0001_0000;
const WS_GROUP: u32 = 0x0002_0000;
pub(super) const WS_SYSMENU: u32 = 0x0008_0000;

const VK_TAB: usize = 0x09;
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const VK_SPACE: usize = 0x20;
const VK_END: usize = 0x23;
const VK_HOME: usize = 0x24;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;
const VK_DELETE: usize = 0x2E;

pub const IDOK: usize = 1;
pub const IDCANCEL: usize = 2;
const IDABORT: usize = 3;
const IDRETRY: usize = 4;
const IDIGNORE: usize = 5;
const IDYES: usize = 6;
const IDNO: usize = 7;

// Farben (0xRRGGBB)
pub(super) const ACCENT: u32 = 0x0067C0;
pub(super) const TEXT: u32 = 0x1B1B1B;
pub(super) const TEXT_DISABLED: u32 = 0xA0A0A0;
pub(super) const BORDER: u32 = 0xC4C4C4;
pub(super) const FACE: u32 = 0xFDFDFD;
pub(super) const FACE_PRESSED: u32 = 0xE6E6E6;

// ---- Zustand je Steuerelement ---------------------------------------------------------------------

#[derive(Clone, Default)]
pub(super) struct Ctl {
    font: usize,
    /// Knopf: gedrückt (Maus), Haken (0/1/2)
    pub(super) pressed: bool,
    /// Teilknopf: Pfeilbereich gedrückt (BCN_DROPDOWN läuft / BCM_SETDROPDOWNSTATE)
    dropped: bool,
    check: usize,
    /// Textfeld: Einfügemarke und Auswahlanker (Zeichenindex), Grenze, Bildlauf
    caret: usize,
    anchor: usize,
    limit: usize,
    scroll: i32,
    readonly: Option<bool>,
    /// Textfeld: Ränder (EM_SETMARGINS) und Formatierungsrechteck (EM_SETRECT/EM_SETRECTNP)
    margins: (i32, i32),
    fmt_rect: Option<(i32, i32, i32, i32)>,
}

static CTL: Mutex<Option<HashMap<usize, Ctl>>> = Mutex::new(None);

pub(super) fn ctl<R>(hwnd: usize, f: impl FnOnce(&mut Ctl) -> R) -> R {
    let mut m = CTL.lock().unwrap();
    let e = m.get_or_insert_with(HashMap::new).entry(hwnd).or_insert_with(|| Ctl {
        font: g::default_font(),
        limit: 30000,
        ..Default::default()
    });
    f(e)
}

/// Fensterdaten, die die Steuerelemente brauchen
pub(super) struct Info {
    pub(super) style: u32,
    pub(super) parent: usize,
    pub(super) id: usize,
    pub(super) cw: i32,
    pub(super) ch: i32,
    pub(super) title: String,
    pub(super) focused: bool,
}
pub(super) fn font_of(hwnd: usize) -> usize {
    ctl(hwnd, |c| c.font)
}

pub(super) fn info(hwnd: usize) -> Option<Info> {
    ui(|u| {
        let focus = u.focus;
        u.wnds.get(&hwnd).map(|w| Info {
            style: w.style,
            parent: w.parent,
            id: w.id,
            cw: w.cw,
            ch: w.ch,
            title: w.title.clone(),
            focused: focus == hwnd,
        })
    })
}

pub(super) fn invalidate(hwnd: usize) {
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&hwnd) {
            w.invalid = Some((0, 0, w.cw, w.ch));
        }
    });
    wake();
}

pub(super) fn notify(i: &Info, hwnd: usize, code: usize) {
    if i.parent != 0 {
        send(i.parent, WM_COMMAND, (code << 16) | (i.id & 0xFFFF), hwnd as isize);
    }
}

thread_local! {
    /// Kam die laufende Nachricht über eine A-Funktion (SendMessageA, SetWindowTextA …)?
    pub(super) static ANSI: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub(super) fn with_charset<R>(wide: bool, f: impl FnOnce() -> R) -> R {
    let old = ANSI.with(|a| a.replace(!wide));
    let r = f();
    ANSI.with(|a| a.set(old));
    r
}
pub(super) fn wide() -> bool {
    !ANSI.with(|a| a.get())
}

/// Hintergrund für Steuerelemente beim Elternfenster erfragen (WM_CTLCOLOR*), wie Windows.
pub(super) fn ctl_color(i: &Info, hwnd: usize, msg: u32, hdc: usize) -> usize {
    let b = if i.parent != 0 { send(i.parent, msg, hdc, hwnd as isize) as usize } else { 0 };
    if b != 0 {
        b
    } else {
        default_ctl_color(msg, hdc)
    }
}
/// DefWindowProc für WM_CTLCOLOR*: Textfelder weiß, alles andere in Dialogfarbe
pub(super) fn default_ctl_color(msg: u32, hdc: usize) -> usize {
    if msg == WM_CTLCOLOREDIT || msg == 0x0134 {
        g::text_color(hdc, g::sys_px(8));
        6 // COLOR_WINDOW + 1
    } else {
        g::text_color(hdc, g::sys_px(18));
        16 // COLOR_3DFACE + 1
    }
}

thread_local! {
    /// Ziel-DC eines laufenden WM_PRINTCLIENT (0 = normales WM_PAINT)
    static PRINT_DC: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Mit dem Gerätekontext eines WM_PAINT zeichnen – oder, während WM_PRINTCLIENT, in den
/// übergebenen DC (Doppelpufferung der Programme, z. B. Notepad++).
pub(super) fn paint(hwnd: usize, f: impl FnOnce(usize, &Info)) {
    let print = PRINT_DC.with(|p| p.replace(0));
    if print != 0 {
        if let Some(i) = info(hwnd) {
            let font = ctl(hwnd, |c| c.font);
            g::select(print, font);
            g::transparent(print);
            f(print, &i);
        }
        return;
    }
    let mut ps = [0usize; 9]; // PAINTSTRUCT, 8-Byte-ausgerichtet (BeginPaint schreibt den HDC als usize)
                              // SAFETY: lokale PAINTSTRUCT
    let dc = unsafe { BeginPaint(hwnd, ps.as_mut_ptr() as *mut u8) };
    if let Some(i) = info(hwnd) {
        let font = ctl(hwnd, |c| c.font);
        g::select(dc, font);
        g::transparent(dc);
        f(dc, &i);
    }
    // SAFETY: dieselbe PAINTSTRUCT
    unsafe { EndPaint(hwnd, ps.as_ptr() as *const u8) };
}

/// WM_PRINTCLIENT: die eigene WM_PAINT-Behandlung des Steuerelements mit dem DC aus wParam
/// ausführen. Die Klassenprozedur wird direkt aufgerufen (nicht über Unterklassen), damit eine
/// Doppelpuffer-Unterklasse des Programms nicht erneut BeginPaint ausführt.
fn print_client(hwnd: usize, dc: usize) -> isize {
    let atom = ui(|u| u.wnds.get(&hwnd).map(|w| w.class_atom));
    let Some(proc_) = atom.and_then(|a| builtin_classes().into_iter().find(|c| c.1 == a)).map(|c| c.2) else { return 0 };
    if dc == 0 {
        return 0;
    }
    // SAFETY: proc_ ist eine der eingebauten Fensterprozeduren (gleiche Signatur)
    let f: extern "win64" fn(usize, u32, usize, isize) -> isize = unsafe { std::mem::transmute(proc_) };
    PRINT_DC.with(|p| p.set(dc));
    f(hwnd, WM_PAINT, 0, 0);
    PRINT_DC.with(|p| p.set(0));
    0
}

/// Gemeinsame Nachrichten aller Steuerelemente; None = nicht behandelt
pub(super) fn common(hwnd: usize, msg: u32, wp: usize, lp: isize) -> Option<isize> {
    match msg {
        WM_PRINTCLIENT => Some(print_client(hwnd, wp)),
        // WM_PAINT mit DC in wParam (VCL-Doppelpuffer: DefaultHandler ruft die Klassenprozedur mit
        // einem Speicher-DC auf): in diesen DC zeichnen statt selbst BeginPaint auszuführen
        // (die eigene WM_PAINT-Behandlung läuft gleich weiter und nimmt den DC aus PRINT_DC)
        WM_PAINT if wp != 0 => {
            PRINT_DC.with(|p| p.set(wp));
            None
        }
        WM_SETFONT => {
            ctl(hwnd, |c| c.font = if wp == 0 { g::default_font() } else { wp });
            if lp != 0 {
                invalidate(hwnd);
            }
            Some(0)
        }
        WM_GETFONT => Some(ctl(hwnd, |c| c.font) as isize),
        WM_SETTEXT => {
            let r = def_window_proc(hwnd, msg, wp, lp, wide());
            invalidate(hwnd);
            Some(r)
        }
        WM_ENABLE => {
            invalidate(hwnd);
            Some(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            invalidate(hwnd);
            None
        }
        WM_NCDESTROY => {
            if let Some(m) = CTL.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
            Some(0)
        }
        _ => None,
    }
}

pub(super) fn disabled(i: &Info) -> bool {
    i.style & WS_DISABLED != 0
}

// ---- BUTTON ------------------------------------------------------------------------------------

pub extern "win64" fn button_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if let Some(r) = common(hwnd, msg, wp, lp) {
        return r;
    }
    let Some(i) = info(hwnd) else { return 0 };
    let kind = i.style & BS_TYPEMASK;
    match msg {
        WM_PAINT => {
            paint(hwnd, |dc, i| paint_button(hwnd, dc, i));
            0
        }
        WM_ERASEBKGND => 1,
        BM_SETSTYLE => {
            // Stil der Art (Druckknopf ↔ Standardknopf …) ändern, lParam = neu zeichnen
            ui(|u| {
                if let Some(w) = u.wnds.get_mut(&hwnd) {
                    w.style = (w.style & !0xFFFF) | (wp as u32 & 0xFFFF);
                }
            });
            if lp != 0 {
                invalidate(hwnd);
            }
            0
        }
        WM_GETDLGCODE => {
            // DLGC_BUTTON | DLGC_DEFPUSHBUTTON/UNDEFPUSHBUTTON | DLGC_RADIOBUTTON
            match kind {
                BS_DEFPUSHBUTTON | BS_DEFSPLITBUTTON => 0x2010,
                BS_PUSHBUTTON | BS_SPLITBUTTON | BS_OWNERDRAW => 0x2020,
                BS_RADIOBUTTON | BS_AUTORADIOBUTTON => 0x2040,
                _ => 0x2000,
            }
        }
        WM_LBUTTONDOWN
            if (kind == BS_SPLITBUTTON || kind == BS_DEFSPLITBUTTON) && !disabled(&i) && (lp & 0xFFFF) as i16 as i32 >= i.cw - SPLIT_W =>
        {
            // Pfeilbereich: BCN_DROPDOWN mit NMBCDROPDOWN (NMHDR, rcButton) an den Besitzer
            SetFocus(hwnd);
            ctl(hwnd, |c| c.dropped = true);
            invalidate(hwnd);
            if i.parent != 0 {
                let nm = super::nm::Buf::notify(hwnd, i.id, BCN_DROPDOWN, super::nm::HDR + 16);
                nm.put_i32(super::nm::HDR, 0);
                nm.put_i32(super::nm::HDR + 4, 0);
                nm.put_i32(super::nm::HDR + 8, i.cw);
                nm.put_i32(super::nm::HDR + 12, i.ch);
                send(i.parent, WM_NOTIFY, i.id, nm.addr() as isize);
            }
            ctl(hwnd, |c| c.dropped = false);
            invalidate(hwnd);
            0
        }
        BCM_SETDROPDOWNSTATE => {
            ctl(hwnd, |c| c.dropped = wp != 0);
            invalidate(hwnd);
            1
        }
        BCM_SETSPLITINFO | BCM_GETSPLITINFO => {
            // BUTTON_SPLITINFO: mask, himlGlyph, uSplitStyle, size – Glyphen und Größe fest
            // (Pfeil, 18 px); GET meldet das, SET nimmt die Angaben an, ändert aber nichts
            if msg == BCM_GETSPLITINFO && lp != 0 {
                let ps = crate::wow::ptr_size();
                // SAFETY: BUTTON_SPLITINFO des Programms
                unsafe {
                    let p = lp as *mut u8;
                    let mask = std::ptr::read_unaligned(p as *const u32);
                    if mask & 0x8 != 0 {
                        // BCSIF_SIZE
                        let off = 4 + if ps == 8 { 4 + 8 } else { 4 } + 4;
                        std::ptr::write_unaligned(p.add(off) as *mut i32, SPLIT_W);
                        std::ptr::write_unaligned(p.add(off + 4) as *mut i32, i.ch);
                    }
                }
            }
            1
        }
        WM_LBUTTONDOWN if kind != BS_GROUPBOX && !disabled(&i) => {
            ctl(hwnd, |c| c.pressed = true);
            SetFocus(hwnd);
            SetCapture(hwnd);
            invalidate(hwnd);
            0
        }
        WM_LBUTTONUP => {
            let was = ctl(hwnd, |c| std::mem::replace(&mut c.pressed, false));
            ReleaseCapture();
            invalidate(hwnd);
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            if was && x >= 0 && y >= 0 && x < i.cw && y < i.ch {
                click(hwnd, &i);
            }
            0
        }
        WM_KEYDOWN if wp == VK_SPACE && !disabled(&i) => {
            ctl(hwnd, |c| c.pressed = true);
            invalidate(hwnd);
            0
        }
        WM_KEYUP if wp == VK_SPACE => {
            if ctl(hwnd, |c| std::mem::replace(&mut c.pressed, false)) {
                invalidate(hwnd);
                click(hwnd, &i);
            }
            0
        }
        BM_CLICK => {
            if !disabled(&i) {
                click(hwnd, &i);
            }
            0
        }
        BM_GETCHECK => ctl(hwnd, |c| c.check) as isize,
        BM_SETCHECK => {
            ctl(hwnd, |c| c.check = wp.min(2));
            invalidate(hwnd);
            0
        }
        BM_GETSTATE => {
            let (p, c) = ctl(hwnd, |c| (c.pressed, c.check));
            (c | if p { 4 } else { 0 } | if i.focused { 8 } else { 0 }) as isize
        }
        BM_SETSTATE => {
            ctl(hwnd, |c| c.pressed = wp != 0);
            invalidate(hwnd);
            0
        }
        _ => def_window_proc(hwnd, msg, wp, lp, wide()),
    }
}

fn click(hwnd: usize, i: &Info) {
    match i.style & BS_TYPEMASK {
        BS_AUTOCHECKBOX => ctl(hwnd, |c| c.check = (c.check == 0) as usize),
        BS_AUTO3STATE => ctl(hwnd, |c| c.check = (c.check + 1) % 3),
        BS_AUTORADIOBUTTON => {
            // Gruppe: Geschwister bis zum nächsten WS_GROUP (vereinfacht: alle Auto-Optionsfelder
            // desselben Elternfensters zwischen zwei WS_GROUP-Markierungen)
            for h in radio_group(hwnd, i.parent) {
                ctl(h, |c| c.check = (h == hwnd) as usize);
                invalidate(h);
            }
        }
        _ => {}
    }
    invalidate(hwnd);
    notify(i, hwnd, BN_CLICKED);
}

fn radio_group(hwnd: usize, parent: usize) -> Vec<usize> {
    ui(|u| {
        let mut sibs: Vec<(usize, u32)> = u
            .wnds
            .iter()
            .filter(|(_, w)| w.parent == parent && w.style & WS_CHILD != 0 && w.wndproc == button_proc as *const () as usize)
            .map(|(h, w)| (*h, w.style))
            .collect();
        sibs.sort();
        let pos = sibs.iter().position(|(h, _)| *h == hwnd).unwrap_or(0);
        let mut start = pos;
        while start > 0 && sibs[start].1 & WS_GROUP == 0 {
            start -= 1;
        }
        let mut end = pos + 1;
        while end < sibs.len() && sibs[end].1 & WS_GROUP == 0 {
            end += 1;
        }
        sibs[start..end].iter().filter(|(_, s)| s & BS_TYPEMASK == BS_AUTORADIOBUTTON).map(|(h, _)| *h).collect()
    })
}

/// Das Elternfenster zeichnen lassen: WM_DRAWITEM mit DRAWITEMSTRUCT (BS_OWNERDRAW, SS_OWNERDRAW)
fn draw_by_owner(hwnd: usize, dc: usize, i: &Info, kind: u32, pressed: bool) {
    const WM_DRAWITEM: u32 = 0x002B;
    const ODA_DRAWENTIRE: i32 = 1;
    if i.parent == 0 {
        return;
    }
    // ODS_SELECTED, ODS_DISABLED, ODS_FOCUS
    let hidden = ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.ui_state)) as i32;
    // dazu ODS_NOFOCUSRECT, ODS_NOACCEL
    let state = pressed as i32 | (disabled(i) as i32) << 2 | (i.focused as i32) << 4 | (hidden & 1) << 9 | (hidden & 2) << 7;
    // CtlType, CtlID, itemID, itemAction, itemState, hwndItem@24, hDC@32, rcItem@40, itemData@56
    let d = super::nm::Buf::new(64);
    for (at, v) in [(0, kind as i32), (4, i.id as i32), (12, ODA_DRAWENTIRE), (16, state), (48, i.cw), (52, i.ch)] {
        d.put_i32(at, v);
    }
    d.put_u64(24, hwnd as u64);
    d.put_u64(32, dc as u64);
    send(i.parent, WM_DRAWITEM, i.id, d.addr() as isize);
}

/// Fokusrahmen und Unterstriche gehen an oder aus: selbst gemalte Knöpfe neu zeichnen lassen
pub(super) fn ui_state_changed(hwnd: usize) {
    if ui(|u| u.wnds.get(&hwnd).is_some_and(|w| w.class_atom == 0x80 && w.style & BS_TYPEMASK == BS_OWNERDRAW)) {
        invalidate(hwnd);
    }
}

fn paint_button(hwnd: usize, dc: usize, i: &Info) {
    let (pressed, check, dropped) = ctl(hwnd, |c| (c.pressed, c.check, c.dropped));
    let off = disabled(i);
    let label = i.title.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&");
    let (w, h) = (i.cw, i.ch);
    match i.style & BS_TYPEMASK {
        kind @ (BS_PUSHBUTTON | BS_DEFPUSHBUTTON | BS_SPLITBUTTON | BS_DEFSPLITBUTTON) => {
            let bg = ctl_color(i, hwnd, WM_CTLCOLORBTN, dc);
            g::fill_brush(dc, 0, 0, w, h, bg);
            let def = kind == BS_DEFPUSHBUTTON || kind == BS_DEFSPLITBUTTON;
            let split = kind == BS_SPLITBUTTON || kind == BS_DEFSPLITBUTTON;
            let (face, border, fg) = match (def && !off, pressed) {
                (true, false) => (ACCENT, ACCENT, 0xFFFFFF),
                (true, true) => (0x1975C5, 0x1975C5, 0xE0ECF8),
                (false, false) => (FACE, BORDER, TEXT),
                (false, true) => (FACE_PRESSED, BORDER, 0x5D5D5D),
            };
            g::round_rect(dc, 0, 0, w, h, 4.0, Some(face), Some(border));
            if i.focused && !def {
                g::round_rect(dc, 0, 0, w, h, 4.0, None, Some(ACCENT));
            }
            g::text_color(dc, if off { TEXT_DISABLED } else { fg });
            let tw = if split { w - SPLIT_W } else { w - 2 };
            g::text(dc, &label, 2, 0, tw, h, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            if split {
                // Trennlinie und Pfeil nach unten im Pfeilbereich
                let x0 = w - SPLIT_W;
                let col = if off { TEXT_DISABLED } else { fg };
                if dropped {
                    g::round_rect(dc, x0, 1, w - 1, h - 1, 3.0, Some(if def { 0x1975C5 } else { FACE_PRESSED }), None);
                }
                g::fill(dc, x0, 5, x0 + 1, h - 5, if def && !off { 0x7FB4E3 } else { BORDER });
                let (cx, cy) = (x0 + SPLIT_W / 2, h / 2);
                g::line(dc, cx - 4, cy - 2, cx, cy + 2, 2, col);
                g::line(dc, cx, cy + 2, cx + 4, cy - 2, 2, col);
            }
        }
        BS_OWNERDRAW => {
            let bg = ctl_color(i, hwnd, WM_CTLCOLORBTN, dc);
            g::fill_brush(dc, 0, 0, w, h, bg);
            draw_by_owner(hwnd, dc, i, 4, pressed); // ODT_BUTTON
        }
        BS_GROUPBOX => {
            let bg = ctl_color(i, hwnd, WM_CTLCOLORSTATIC, dc);
            g::fill_brush(dc, 0, 0, w, h, bg);
            let (tw, th) = g::text_size(dc, &label);
            g::round_rect(dc, 0, th / 2, w, h, 4.0, None, Some(BORDER));
            if !label.is_empty() {
                g::fill_brush(dc, 6, 0, 6 + tw + 6, th, bg);
            }
            g::text_color(dc, if off { TEXT_DISABLED } else { TEXT });
            g::text(dc, &label, 9, 0, w, th, DT_SINGLELINE);
        }
        kind => {
            // Kontrollkästchen und Optionsfelder: Kästchen links, Text daneben
            let bg = ctl_color(i, hwnd, WM_CTLCOLORSTATIC, dc);
            g::fill_brush(dc, 0, 0, w, h, bg);
            let s = 14;
            let (bx, by) = (1, (h - s) / 2);
            let radio = kind == BS_RADIOBUTTON || kind == BS_AUTORADIOBUTTON;
            let on = check != 0;
            let accent = if off { TEXT_DISABLED } else { ACCENT };
            if radio {
                let r = s as f32 / 2.0;
                if on {
                    g::round_rect(dc, bx, by, bx + s, by + s, r, Some(accent), None);
                    g::round_rect(dc, bx + 4, by + 4, bx + s - 4, by + s - 4, 3.0, Some(0xFFFFFF), None);
                } else {
                    g::round_rect(dc, bx, by, bx + s, by + s, r, Some(if pressed { FACE_PRESSED } else { 0xFFFFFF }), Some(0x8A8A8A));
                }
            } else if on {
                g::round_rect(dc, bx, by, bx + s, by + s, 3.0, Some(accent), None);
                if check == 2 {
                    g::fill(dc, bx + 3, by + 6, bx + s - 3, by + 8, 0xFFFFFF);
                } else {
                    g::line(dc, bx + 3, by + 7, bx + 6, by + 10, 2, 0xFFFFFF);
                    g::line(dc, bx + 6, by + 10, bx + 11, by + 4, 2, 0xFFFFFF);
                }
            } else {
                g::round_rect(dc, bx, by, bx + s, by + s, 3.0, Some(if pressed { FACE_PRESSED } else { 0xFFFFFF }), Some(0x8A8A8A));
            }
            if !off {
                // Textfarbe vom Elternfenster (WM_CTLCOLORSTATIC) gilt; sonst Standard
            } else {
                g::text_color(dc, TEXT_DISABLED);
            }
            g::text(dc, &label, bx + s + 6, 0, w, h, DT_VCENTER | DT_SINGLELINE);
            if i.focused {
                let (tw, th) = g::text_size(dc, &label);
                let ty = (h - th) / 2;
                g::fill(dc, bx + s + 5, ty + th, bx + s + 7 + tw, ty + th + 1, ACCENT);
            }
        }
    }
}

// ---- STATIC ------------------------------------------------------------------------------------

pub extern "win64" fn static_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    if let Some(r) = common(hwnd, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_PAINT => {
            paint(hwnd, |dc, i| {
                let bg = ctl_color(i, hwnd, WM_CTLCOLORSTATIC, dc);
                g::fill_brush(dc, 0, 0, i.cw, i.ch, bg);
                if i.style & SS_TYPEMASK == SS_OWNERDRAW {
                    draw_by_owner(hwnd, dc, i, 5, false); // ODT_STATIC
                    return;
                }
                if disabled(i) {
                    g::text_color(dc, TEXT_DISABLED);
                }
                let mut flags = match i.style & SS_TYPEMASK {
                    SS_CENTER => DT_CENTER | DT_WORDBREAK,
                    SS_RIGHT => DT_RIGHT | DT_WORDBREAK,
                    0 => DT_WORDBREAK,
                    _ => DT_SINGLELINE, // SS_LEFTNOWORDWRAP, SS_SIMPLE …
                };
                if i.style & SS_CENTERIMAGE != 0 {
                    flags = (flags & !DT_WORDBREAK) | DT_SINGLELINE | DT_VCENTER;
                }
                let label = i.title.replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&");
                g::text(dc, &label, 0, 0, i.cw, i.ch, flags);
            });
            0
        }
        WM_ERASEBKGND => 1,
        WM_LBUTTONDOWN => {
            if let Some(i) = info(hwnd) {
                if i.style & SS_NOTIFY != 0 {
                    notify(&i, hwnd, STN_CLICKED);
                }
            }
            0
        }
        WM_GETDLGCODE => 0x0100, // DLGC_STATIC
        _ => def_window_proc(hwnd, msg, wp, lp, wide()),
    }
}

// ---- EDIT --------------------------------------------------------------------------------------

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// Angezeigter Text (Kennwortfeld: Punkte)
fn shown(i: &Info) -> Vec<char> {
    if i.style & ES_PASSWORD != 0 {
        vec!['•'; i.title.chars().count()]
    } else {
        chars(&i.title)
    }
}

/// Zeilen (Zeichenbereiche) eines mehrzeiligen Feldes; Trenner ist "\r\n" oder "\n"
fn lines(text: &[char]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut start = 0;
    let mut k = 0;
    while k < text.len() {
        if text[k] == '\n' {
            let end = if k > start && text[k - 1] == '\r' { k - 1 } else { k };
            v.push((start, end));
            start = k + 1;
        }
        k += 1;
    }
    v.push((start, text.len()));
    v
}

fn set_text(hwnd: usize, t: String) {
    set_title(hwnd, t);
}

pub extern "win64" fn edit_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_SETTEXT => {
            let r = def_window_proc(hwnd, msg, wp, lp, wide());
            let n = info(hwnd).map_or(0, |i| i.title.chars().count());
            ctl(hwnd, |c| {
                c.caret = n;
                c.anchor = n;
                c.scroll = 0;
            });
            invalidate(hwnd);
            return r;
        }
        WM_SETFOCUS => {
            invalidate(hwnd);
            if let Some(i) = info(hwnd) {
                notify(&i, hwnd, EN_SETFOCUS);
            }
            return 0;
        }
        WM_KILLFOCUS => {
            invalidate(hwnd);
            if let Some(i) = info(hwnd) {
                notify(&i, hwnd, EN_KILLFOCUS);
            }
            return 0;
        }
        _ => {}
    }
    if let Some(r) = common(hwnd, msg, wp, lp) {
        return r;
    }
    let Some(i) = info(hwnd) else { return 0 };
    let multi = i.style & ES_MULTILINE != 0;
    match msg {
        WM_PAINT => {
            paint(hwnd, |dc, i| paint_edit(hwnd, dc, i));
            0
        }
        WM_ERASEBKGND => 1,
        WM_GETDLGCODE => {
            // DLGC_HASSETSEL | DLGC_WANTCHARS | DLGC_WANTARROWS (+ DLGC_WANTALLKEYS mehrzeilig)
            0x0008 | 0x0080 | 0x0001 | if multi { 0x0004 } else { 0 }
        }
        WM_LBUTTONDOWN => {
            if disabled(&i) {
                return 0;
            }
            SetFocus(hwnd);
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            let pos = hit(hwnd, &i, x, y);
            ctl(hwnd, |c| {
                c.caret = pos;
                c.anchor = pos;
            });
            invalidate(hwnd);
            0
        }
        WM_CHAR => {
            let readonly = ctl(hwnd, |c| c.readonly).unwrap_or(i.style & ES_READONLY != 0);
            if readonly || disabled(&i) {
                return 0;
            }
            let ch = char::from_u32(wp as u32).unwrap_or('\u{FFFD}');
            match wp {
                0x08 => {
                    let (mut caret, anchor) = ctl(hwnd, |c| (c.caret, c.anchor));
                    let mut t = chars(&i.title);
                    if caret != anchor {
                        let (a, b) = (caret.min(anchor), caret.max(anchor));
                        t.drain(a..b.min(t.len()));
                        caret = a;
                    } else if caret > 0 {
                        // "\r\n" als Einheit löschen
                        let n = if caret >= 2 && t[caret - 1] == '\n' && t[caret - 2] == '\r' { 2 } else { 1 };
                        t.drain(caret - n..caret);
                        caret -= n;
                    } else {
                        return 0;
                    }
                    changed(hwnd, &i, t, caret);
                }
                0x0D if multi => insert(hwnd, &i, "\r\n"),
                0x0D | 0x09 | 0x1B => {}
                0x01 => {
                    // Strg+A
                    let n = i.title.chars().count();
                    ctl(hwnd, |c| {
                        c.anchor = 0;
                        c.caret = n;
                    });
                    invalidate(hwnd);
                }
                _ if ch.is_control() => {}
                _ if i.style & ES_NUMBER != 0 && !ch.is_ascii_digit() => {
                    MessageBeep(0);
                }
                _ => insert(hwnd, &i, &ch.to_string()),
            }
            0
        }
        WM_KEYDOWN => {
            let shift = ui(|u| u.shift);
            let t = chars(&i.title);
            let (caret, anchor) = ctl(hwnd, |c| (c.caret.min(t.len()), c.anchor.min(t.len())));
            let ls = lines(&t);
            let line_of = |p: usize| ls.iter().position(|(a, b)| p >= *a && p <= *b).unwrap_or(0);
            let newpos = match wp {
                VK_LEFT if caret != anchor && !shift => Some(caret.min(anchor)),
                VK_RIGHT if caret != anchor && !shift => Some(caret.max(anchor)),
                VK_LEFT => {
                    Some(if caret >= 2 && t[caret - 1] == '\n' && t[caret - 2] == '\r' { caret - 2 } else { caret.saturating_sub(1) })
                }
                VK_RIGHT => {
                    Some(if caret + 1 < t.len() && t[caret] == '\r' && t[caret + 1] == '\n' { caret + 2 } else { (caret + 1).min(t.len()) })
                }
                VK_HOME => Some(if multi { ls[line_of(caret)].0 } else { 0 }),
                VK_END => Some(if multi { ls[line_of(caret)].1 } else { t.len() }),
                VK_UP | VK_DOWN if multi => {
                    let l = line_of(caret);
                    let col = caret - ls[l].0;
                    let nl = if wp == VK_UP { l.checked_sub(1) } else { Some(l + 1).filter(|n| *n < ls.len()) };
                    nl.map(|n| (ls[n].0 + col).min(ls[n].1))
                }
                VK_DELETE => {
                    let readonly = ctl(hwnd, |c| c.readonly).unwrap_or(i.style & ES_READONLY != 0);
                    if !readonly {
                        let mut t = t.clone();
                        if caret != anchor {
                            let (a, b) = (caret.min(anchor), caret.max(anchor));
                            t.drain(a..b);
                            changed(hwnd, &i, t, a);
                        } else if caret < t.len() {
                            let n = if t[caret] == '\r' && caret + 1 < t.len() && t[caret + 1] == '\n' { 2 } else { 1 };
                            t.drain(caret..caret + n);
                            changed(hwnd, &i, t, caret);
                        }
                    }
                    None
                }
                _ => None,
            };
            if let Some(p) = newpos {
                ctl(hwnd, |c| {
                    c.caret = p;
                    if !shift {
                        c.anchor = p;
                    }
                });
                invalidate(hwnd);
            }
            0
        }
        EM_SETRECT | EM_SETRECTNP => {
            // lParam: RECT* (NULL = Vorgabe); NP = ohne Neuzeichnen
            let r = if lp == 0 {
                None
            } else {
                // SAFETY: RECT des Programms (vier i32, in 32 und 64 Bit gleich)
                let q = unsafe { std::ptr::read_unaligned(lp as *const [i32; 4]) };
                Some((q[0], q[1], q[2], q[3]))
            };
            ctl(hwnd, |c| c.fmt_rect = r);
            if msg == EM_SETRECT {
                invalidate(hwnd);
            }
            0
        }
        EM_GETRECT => {
            if lp != 0 {
                let span = text_span(hwnd, &i);
                let r = ctl(hwnd, |c| c.fmt_rect).unwrap_or((span.0, 1, span.1, i.ch - 1));
                // SAFETY: RECT des Programms
                unsafe { std::ptr::write_unaligned(lp as *mut [i32; 4], [r.0, r.1, r.2, r.3]) };
            }
            0
        }
        EM_SETMARGINS => {
            // EC_LEFTMARGIN 1, EC_RIGHTMARGIN 2, EC_USEFONTINFO 0xFFFF (→ kleiner Standardrand)
            let (l, r) = ((lp & 0xFFFF) as u16, ((lp >> 16) & 0xFFFF) as u16);
            let val = |v: u16| if wp & 0xFFFF == 0xFFFF { 0 } else { v as i32 };
            ctl(hwnd, |c| {
                if wp & 1 != 0 || wp & 0xFFFF == 0xFFFF {
                    c.margins.0 = val(l);
                }
                if wp & 2 != 0 || wp & 0xFFFF == 0xFFFF {
                    c.margins.1 = val(r);
                }
            });
            invalidate(hwnd);
            0
        }
        EM_GETMARGINS => {
            let m = ctl(hwnd, |c| c.margins);
            ((m.0 as u16 as u32) | (m.1 as u16 as u32) << 16) as isize
        }
        EM_GETSEL => {
            let (c, a) = ctl(hwnd, |c| (c.caret, c.anchor));
            let (s, e) = (c.min(a), c.max(a));
            // SAFETY: optionale DWORD-Zeiger des Programms
            unsafe {
                if wp != 0 {
                    *(wp as *mut u32) = s as u32;
                }
                if lp != 0 {
                    *(lp as *mut u32) = e as u32;
                }
            }
            ((e.min(0xFFFF) << 16) | s.min(0xFFFF)) as isize
        }
        EM_SETSEL => {
            let n = i.title.chars().count();
            let (s, e) = (wp as isize, lp);
            let (s, e) = if s == -1 {
                (n, n) // keine Auswahl
            } else if e == -1 {
                (s as usize, n)
            } else {
                (s as usize, e as usize)
            };
            ctl(hwnd, |c| {
                c.anchor = s.min(n);
                c.caret = e.min(n);
            });
            invalidate(hwnd);
            0
        }
        EM_REPLACESEL => {
            // SAFETY: Zeichenkette des Programms
            let s = unsafe {
                if wide() {
                    str_w(lp as *const u16)
                } else {
                    str_a(lp as *const u8)
                }
            };
            insert(hwnd, &i, &s);
            0
        }
        EM_LIMITTEXT => {
            ctl(hwnd, |c| c.limit = if wp == 0 { 0x7FFF_FFFE } else { wp });
            0
        }
        EM_SETREADONLY => {
            ctl(hwnd, |c| c.readonly = Some(wp != 0));
            invalidate(hwnd);
            1
        }
        EM_GETLINECOUNT => lines(&chars(&i.title)).len() as isize,
        _ => def_window_proc(hwnd, msg, wp, lp, wide()),
    }
}

fn insert(hwnd: usize, i: &Info, s: &str) {
    let mut t = chars(&i.title);
    let (caret, anchor, limit) = ctl(hwnd, |c| (c.caret.min(t.len()), c.anchor.min(t.len()), c.limit));
    let (a, b) = (caret.min(anchor), caret.max(anchor));
    t.drain(a..b);
    let ins: Vec<char> = s.chars().filter(|c| i.style & ES_MULTILINE != 0 || (*c != '\r' && *c != '\n')).collect();
    if t.len() + ins.len() > limit {
        MessageBeep(0);
        return;
    }
    let n = ins.len();
    t.splice(a..a, ins);
    changed(hwnd, i, t, a + n);
}

fn changed(hwnd: usize, i: &Info, t: Vec<char>, caret: usize) {
    set_text(hwnd, t.into_iter().collect());
    ctl(hwnd, |c| {
        c.caret = caret;
        c.anchor = caret;
    });
    invalidate(hwnd);
    notify(i, hwnd, EN_CHANGE);
}

const PAD: i32 = 6;
const EM_GETRECT: u32 = 0x00B2;
const EM_SETRECT: u32 = 0x00B3;
const EM_SETRECTNP: u32 = 0x00B4;
const EM_SETMARGINS: u32 = 0x00D3;
const EM_GETMARGINS: u32 = 0x00D4;

/// Waagerechter Textbereich eines Textfelds: Formatierungsrechteck oder Rand + Ränder
fn text_span(hwnd: usize, i: &Info) -> (i32, i32) {
    let (m, r) = ctl(hwnd, |c| (c.margins, c.fmt_rect));
    match r {
        Some((l, _, rr, _)) => (l + 2, rr.min(i.cw) - 2),
        None => (PAD + m.0, i.cw - PAD - m.1),
    }
}

/// Linker Beginn einer Zeile der Breite `w` je nach ES_LEFT/ES_CENTER/ES_RIGHT
fn line_x(i: &Info, span: (i32, i32), w: i32) -> i32 {
    match i.style & 3 {
        ES_CENTER => span.0 + ((span.1 - span.0 - w) / 2).max(0),
        ES_RIGHT => span.0 + (span.1 - span.0 - w).max(0),
        _ => span.0,
    }
}

/// Zeichenindex unter (x, y)
fn hit(hwnd: usize, i: &Info, x: i32, y: i32) -> usize {
    let dc = g::memory_dc();
    g::select(dc, ctl(hwnd, |c| c.font));
    let scroll = ctl(hwnd, |c| c.scroll);
    let t = shown(i);
    let (_, lh) = g::text_size(dc, "Ag");
    let ls = lines(&t);
    let l = if i.style & ES_MULTILINE != 0 { ((y - PAD / 2) / lh.max(1)).clamp(0, ls.len() as i32 - 1) as usize } else { 0 };
    let (a, b) = ls[l];
    let mut best = a;
    let mut best_d = i32::MAX;
    let span = text_span(hwnd, i);
    let lw = g::text_size(dc, &t[a..b].iter().collect::<String>()).0;
    let x0 = line_x(i, span, lw) - scroll;
    for k in a..=b {
        let s: String = t[a..k].iter().collect();
        let px = x0 + g::text_size(dc, &s).0;
        let d = (px - x).abs();
        if d < best_d {
            best_d = d;
            best = k;
        }
    }
    g::delete_dc(dc);
    best
}

fn paint_edit(hwnd: usize, dc: usize, i: &Info) {
    let (caret, anchor, mut scroll, readonly) = ctl(hwnd, |c| (c.caret, c.anchor, c.scroll, c.readonly));
    let readonly = readonly.unwrap_or(i.style & ES_READONLY != 0);
    let off = disabled(i);
    let msg = if readonly || off { WM_CTLCOLORSTATIC } else { WM_CTLCOLOREDIT };
    let bg = ctl_color(i, hwnd, msg, dc);
    let bgpx = g::brush_px(bg).unwrap_or(0xFFFFFF);
    g::fill(dc, 0, 0, i.cw, i.ch, bgpx);
    g::round_rect(dc, 0, 0, i.cw, i.ch, 4.0, None, Some(BORDER));
    if i.focused && !off {
        g::fill(dc, 1, i.ch - 2, i.cw - 1, i.ch, ACCENT);
    }
    if off {
        g::text_color(dc, TEXT_DISABLED);
    }
    let t = shown(i);
    let caret = caret.min(t.len());
    let anchor = anchor.min(t.len());
    let (_, lh) = g::text_size(dc, "Ag");
    let ls = lines(&t);
    let multi = i.style & ES_MULTILINE != 0;
    let width_to = |a: usize, b: usize| g::text_size(dc, &t[a..b].iter().collect::<String>()).0;
    // Einzeilig: waagerecht so verschieben, dass die Einfügemarke sichtbar bleibt
    let span = text_span(hwnd, i);
    if !multi {
        let cx = width_to(0, caret);
        let vis = span.1 - span.0;
        if cx - scroll > vis {
            scroll = cx - vis;
        } else if cx < scroll {
            scroll = cx;
        }
        ctl(hwnd, |c| c.scroll = scroll);
    } else {
        scroll = 0;
    }
    let top = if multi { PAD / 2 } else { (i.ch - lh) / 2 };
    let (sa, sb) = (caret.min(anchor), caret.max(anchor));
    for (n, (a, b)) in ls.iter().enumerate() {
        let y = top + n as i32 * lh;
        if y > i.ch {
            break;
        }
        let line: String = t[*a..*b].iter().collect();
        let x0 = line_x(i, span, width_to(*a, *b)) - scroll;
        // Auswahl hinterlegen
        let (s, e) = (sa.max(*a), sb.min(*b));
        if s < e && i.focused {
            let xs = x0 + width_to(*a, s);
            let xe = x0 + width_to(*a, e);
            g::fill(dc, xs, y, xe, y + lh, ACCENT);
        }
        // Ausrichtung steckt schon in x0; rechts am Textbereich abschneiden
        g::text(dc, &line, x0, y, span.1.max(x0), y + lh, DT_SINGLELINE);
        if s < e && i.focused {
            // ausgewählten Teil hell darüber
            let xs = x0 + width_to(*a, s);
            let sel: String = t[s..e].iter().collect();
            g::text_color(dc, 0xFFFFFF);
            g::text(dc, &sel, xs, y, i.cw, y + lh, DT_SINGLELINE);
            g::text_color(dc, if off { TEXT_DISABLED } else { TEXT });
        }
        if i.focused && !off && caret >= *a && caret <= *b {
            let cx = x0 + width_to(*a, caret);
            g::fill(dc, cx, y + 1, cx + 1, y + lh - 1, TEXT);
        }
    }
}

// ---- IsDialogMessage -----------------------------------------------------------------------------

fn children_in_order(parent: usize) -> Vec<(usize, u32)> {
    ui(|u| {
        let mut v: Vec<(usize, u32)> =
            u.wnds.iter().filter(|(_, w)| w.parent == parent && w.style & WS_CHILD != 0 && w.visible).map(|(h, w)| (*h, w.style)).collect();
        v.sort();
        v
    })
}

/// Nächster (bzw. vorheriger) Tabstopp im Dialog nach `cur` (WM_NEXTDLGCTL).
pub(super) fn next_tab_stop(dlg: usize, cur: usize, back: bool) -> usize {
    let stops: Vec<usize> =
        children_in_order(dlg).into_iter().filter(|(_, s)| s & WS_TABSTOP != 0 && s & WS_DISABLED == 0).map(|(h, _)| h).collect();
    if stops.is_empty() {
        return 0;
    }
    let n = match (stops.iter().position(|h| *h == cur), back) {
        (Some(p), false) => (p + 1) % stops.len(),
        (Some(p), true) => (p + stops.len() - 1) % stops.len(),
        (None, _) => 0,
    };
    stops[n]
}

/// Tastatursteuerung von Dialogen: Tab/Umschalt+Tab wechseln zwischen WS_TABSTOP-Elementen,
/// Eingabe löst den Standardknopf aus (WM_COMMAND), Escape sendet IDCANCEL.
pub(super) unsafe fn is_dialog_message(dlg: usize, m: *const MSG) -> bool {
    let msg = &*m;
    if msg.hwnd == 0 || !(msg.hwnd == dlg || ui(|u| is_descendant(u, msg.hwnd, dlg))) {
        return false;
    }
    if msg.message == WM_KEYDOWN {
        let code = send(msg.hwnd, WM_GETDLGCODE, msg.wparam, m as isize);
        if code & 0x0004 == 0 && matches!(msg.wparam, VK_TAB | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
            send(msg.hwnd, WM_CHANGEUISTATE, 1 << 16 | 2, 0); // Fokus zeigen: UISF_HIDEFOCUS, UIS_CLEAR
        }
        match msg.wparam {
            VK_TAB if code & 0x0004 == 0 => {
                let back = ui(|u| u.shift);
                let stops: Vec<usize> = children_in_order(dlg)
                    .into_iter()
                    .filter(|(_, s)| s & WS_TABSTOP != 0 && s & WS_DISABLED == 0)
                    .map(|(h, _)| h)
                    .collect();
                if !stops.is_empty() {
                    let cur = stops.iter().position(|h| *h == msg.hwnd);
                    let next = match (cur, back) {
                        (Some(p), false) => (p + 1) % stops.len(),
                        (Some(p), true) => (p + stops.len() - 1) % stops.len(),
                        (None, _) => 0,
                    };
                    SetFocus(stops[next]);
                    // Textfelder markieren beim Betreten per Tab alles
                    send(stops[next], EM_SETSEL, 0, -1);
                }
                return true;
            }
            VK_RETURN if code & 0x0004 == 0 => {
                // Nur ein fokussierter Druckknopf löst sich selbst aus, sonst der Standardknopf
                let focused_btn = code & (0x0010 | 0x0020) != 0 && info(msg.hwnd).is_some_and(|i| !disabled(&i));
                let id = if focused_btn {
                    ui(|u| u.wnds.get(&msg.hwnd).map_or(IDOK, |w| w.id))
                } else {
                    children_in_order(dlg)
                        .into_iter()
                        // nur Knöpfe: andere Klassen nutzen die Stilbits anders (z. B. SS_CENTER = 1)
                        .find(|(h, s)| s & BS_TYPEMASK == BS_DEFPUSHBUTTON && ui(|u| u.wnds.get(h).is_some_and(|w| w.class_atom == 0x80)))
                        .and_then(|(h, _)| ui(|u| u.wnds.get(&h).map(|w| w.id)))
                        .unwrap_or(IDOK)
                };
                let h = GetDlgItem(dlg, id as i32);
                send(dlg, WM_COMMAND, id & 0xFFFF, h as isize);
                return true;
            }
            VK_ESCAPE => {
                send(dlg, WM_COMMAND, IDCANCEL, GetDlgItem(dlg, IDCANCEL as i32) as isize);
                return true;
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if code & 0x0040 != 0 => {
                // Optionsfelder: Pfeiltasten wählen das nächste der Gruppe
                let group = radio_group(msg.hwnd, GetParent(msg.hwnd));
                if let Some(p) = group.iter().position(|h| *h == msg.hwnd) {
                    let n = if msg.wparam == VK_LEFT || msg.wparam == VK_UP {
                        (p + group.len() - 1) % group.len()
                    } else {
                        (p + 1) % group.len()
                    };
                    SetFocus(group[n]);
                    send(group[n], BM_CLICK, 0, 0);
                }
                return true;
            }
            _ => {}
        }
    }
    TranslateMessage(m);
    dispatch(m);
    true
}

pub(super) unsafe extern "win64" fn IsDialogMessageA(dlg: usize, m: *const MSG) -> i32 {
    is_dialog_message(dlg, m) as i32
}
pub(super) unsafe extern "win64" fn IsDialogMessageW(dlg: usize, m: *const MSG) -> i32 {
    is_dialog_message(dlg, m) as i32
}

// ---- MessageBox ----------------------------------------------------------------------------------

static MSGBOX: Mutex<Vec<(usize, Option<usize>, bool)>> = Mutex::new(Vec::new());

pub extern "win64" fn msgbox_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_PAINT => {
            let mut ps = [0usize; 9]; // PAINTSTRUCT, 8-Byte-ausgerichtet (BeginPaint schreibt den HDC als usize)
                                      // SAFETY: lokale PAINTSTRUCT
            unsafe {
                let dc = BeginPaint(hwnd, ps.as_mut_ptr() as *mut u8);
                if let Some(i) = info(hwnd) {
                    g::fill(dc, 0, 0, i.cw, i.ch, 0xFFFFFF);
                    g::fill(dc, 0, i.ch - 52, i.cw, i.ch, 0xF0F0F0);
                }
                EndPaint(hwnd, ps.as_ptr() as *const u8);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLORSTATIC => {
            g::text_color(wp, TEXT);
            g::transparent(wp);
            0x0080_0000 // WHITE_BRUSH (Standardobjekt 0)
        }
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let mut list = MSGBOX.lock().unwrap();
            if let Some(e) = list.iter_mut().find(|e| e.0 == hwnd) {
                let has = GetDlgItem(hwnd, id as i32) != 0;
                // Escape/Schließen ohne Abbrechen-Knopf: nur bei reinem OK-Fenster (liefert IDOK)
                let r = if has {
                    Some(id)
                } else if id == IDCANCEL && e.2 {
                    Some(IDOK)
                } else {
                    None
                };
                if r.is_some() {
                    e.1 = r;
                }
            }
            0
        }
        WM_CLOSE => {
            send(hwnd, WM_COMMAND, IDCANCEL, 0);
            0
        }
        _ => def_window_proc(hwnd, msg, wp, lp, true),
    }
}

pub(super) fn message_box(owner: usize, text: String, caption: Option<String>, typ: u32) -> i32 {
    let buttons: &[(usize, &str)] = match typ & 0xF {
        1 => &[(IDOK, "OK"), (IDCANCEL, nocta_i18n::pick("Abbrechen", "Cancel"))],
        2 => &[
            (IDABORT, nocta_i18n::pick("Abbrechen", "Cancel")),
            (IDRETRY, nocta_i18n::pick("Wiederholen", "Retry")),
            (IDIGNORE, nocta_i18n::pick("Ignorieren", "Ignore")),
        ],
        3 => &[
            (IDYES, nocta_i18n::pick("Ja", "Yes")),
            (IDNO, nocta_i18n::pick("Nein", "No")),
            (IDCANCEL, nocta_i18n::pick("Abbrechen", "Cancel")),
        ],
        4 => &[(IDYES, nocta_i18n::pick("Ja", "Yes")), (IDNO, nocta_i18n::pick("Nein", "No"))],
        5 => &[(IDRETRY, nocta_i18n::pick("Wiederholen", "Retry")), (IDCANCEL, nocta_i18n::pick("Abbrechen", "Cancel"))],
        _ => &[(IDOK, "OK")],
    };
    // Standardknopf: MB_DEFBUTTON2/3 (0x100/0x200)
    let def = (((typ >> 8) & 0xF) as usize).min(buttons.len() - 1);
    let caption = caption.unwrap_or_else(|| nocta_i18n::pick("Fehler", "Error").into());
    if !ui(super::ensure_wl) {
        // Ohne Compositor kann niemand antworten: wie Windows ohne interaktiven Desktop
        // scheitert MessageBox (Rückgabe 0); der Text landet auf stderr statt verloren zu gehen.
        eprintln!("nocta-pe: MessageBox ohne Anzeige – „{caption}“: {text}");
        teb::set_last_error(1459); // ERROR_REQUIRES_INTERACTIVE_WINDOWSTATION
        return 0;
    }

    // Text messen
    let dc = g::memory_dc();
    g::select(dc, g::default_font());
    let (tw, th) = g::text(dc, &text, 0, 0, 420, 10_000, DT_WORDBREAK | DT_CALCRECT);
    g::delete_dc(dc);
    let (bw, bh, gap) = (96, 28, 8);
    let row = buttons.len() as i32 * (bw + gap) - gap;
    let cw = (tw + 48).max(row + 32).max(260);
    let ch = 24 + th.max(16) + 24 + 52;

    let style = 0x00C0_0000 | WS_SYSMENU; // WS_CAPTION | WS_SYSMENU
    let (fl, ft, fr, fb) = frame_size(style);
    // SAFETY: interne Klassen, Titel als Rust-Zeichenkette
    let dlg = unsafe {
        create_window(0, Ok("nocta-msgbox".into()), caption, style, CW_USEDEFAULT, 0, cw + fl + fr, ch + ft + fb, 0, 0, 0, 0, true, 0, 0)
    };
    if dlg == 0 {
        return 0;
    }
    MSGBOX.lock().unwrap().push((dlg, None, typ & 0xF == 0));
    // CW_USEDEFAULT setzt 800×600 – Größe danach festlegen
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&dlg) {
            w.cw = cw;
            w.ch = ch;
            w.buf = vec![0xFFFFFF; (cw * ch) as usize];
        }
    });
    let mk = |class: &str, title: &str, style: u32, x: i32, y: i32, w: i32, h: i32, id: usize| unsafe {
        create_window(0, Ok(class.into()), title.into(), WS_CHILD | WS_VISIBLE | style, x, y, w, h, dlg, id, 0, 0, true, 0, 0)
    };
    mk("static", &text, 0, 24, 24, tw.max(1), th.max(16), 0xFFFF);
    let mut x = cw - 16 - row;
    let mut focus = 0;
    for (n, (id, label)) in buttons.iter().enumerate() {
        let bs = if n == def { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON };
        let h = mk("button", label, bs | WS_TABSTOP, x, ch - 52 + (52 - bh) / 2, bw, bh, *id);
        if n == def {
            focus = h;
        }
        x += bw + gap;
    }
    if owner != 0 {
        EnableWindow(owner, 0);
    }
    show(dlg, true);
    SetFocus(focus);

    // Eigene Nachrichtenschleife bis zur Antwort (modal)
    let mut quit = None;
    let result = loop {
        if let Some(r) = MSGBOX.lock().unwrap().iter().find(|e| e.0 == dlg).and_then(|e| e.1) {
            break r;
        }
        let mut m = std::mem::MaybeUninit::<MSG>::zeroed();
        // SAFETY: lokale MSG-Struktur
        unsafe {
            if get_message(m.as_mut_ptr(), 0, 0, 0) <= 0 {
                quit = Some((*m.as_ptr()).wparam as i32);
                break buttons.iter().find(|b| b.0 == IDCANCEL).map_or(buttons[0].0, |b| b.0);
            }
            if !is_dialog_message(dlg, m.as_ptr()) {
                TranslateMessage(m.as_ptr());
                dispatch(m.as_ptr());
            }
        }
    };
    MSGBOX.lock().unwrap().retain(|e| e.0 != dlg);
    if owner != 0 {
        EnableWindow(owner, 1);
        SetFocus(owner);
    }
    destroy(dlg);
    if let Some(code) = quit {
        PostQuitMessage(code); // WM_QUIT für die Hauptschleife erhalten
    }
    result as i32
}

pub(super) unsafe extern "win64" fn MessageBoxA(owner: usize, text: *const u8, caption: *const u8, typ: u32) -> i32 {
    message_box(owner, str_a(text), (!caption.is_null()).then(|| str_a(caption)), typ)
}
pub(crate) unsafe extern "win64" fn MessageBoxW(owner: usize, text: *const u16, caption: *const u16, typ: u32) -> i32 {
    message_box(owner, str_w(text), (!caption.is_null()).then(|| str_w(caption)), typ)
}
pub(super) unsafe extern "win64" fn MessageBoxExA(owner: usize, text: *const u8, caption: *const u8, typ: u32, _lang: u16) -> i32 {
    MessageBoxA(owner, text, caption, typ)
}
pub(super) unsafe extern "win64" fn MessageBoxExW(owner: usize, text: *const u16, caption: *const u16, typ: u32, _lang: u16) -> i32 {
    MessageBoxW(owner, text, caption, typ)
}

/// Eingebaute Klassen (Name, Atom, Fensterprozedur) – Atome wie unter Windows
pub(super) fn builtin_classes() -> Vec<(&'static str, u16, usize, i32)> {
    vec![
        ("button", 0x80, button_proc as *const () as usize, 0),
        ("edit", 0x81, edit_proc as *const () as usize, 0),
        ("static", 0x82, static_proc as *const () as usize, 0),
        ("listbox", 0x83, super::lists::listbox_proc as *const () as usize, 0),
        ("scrollbar", super::scroll::SCROLLBAR_ATOM, super::scroll::scrollbar_proc as *const () as usize, 0),
        ("combobox", 0x85, super::lists::combobox_proc as *const () as usize, 0),
        ("comboboxex32", super::comboex::COMBOEX_ATOM, super::comboex::comboex_proc as *const () as usize, 0),
        ("nocta-msgbox", 0xBFF0, msgbox_proc as *const () as usize, 0),
        ("nocta-taskdialog", super::taskdlg::DIALOG_ATOM, super::taskdlg::dialog_proc as *const () as usize, 0),
        ("nocta-link", super::taskdlg::LINK_ATOM, super::taskdlg::link_proc as *const () as usize, 0),
        ("nocta-webpump", super::webview::PUMP_ATOM, super::webview::pump_proc as *const () as usize, 0),
        ("internet explorer_server", super::webview::VIEW_ATOM, super::webview::view_proc as *const () as usize, 0),
        ("#32770", 0x8002, super::dialogs::dialog_proc as *const () as usize, super::dialogs::DLG_EXTRA),
        // comctl32 (W7)
        ("msctls_progress32", super::commctl::PROGRESS_ATOM, super::commctl::progress_proc as *const () as usize, 0),
        ("syslistview32", super::listview::LISTVIEW_ATOM, super::listview::listview_proc as *const () as usize, 0),
        ("sysheader32", super::header::HEADER_ATOM, super::header::header_proc as *const () as usize, 0),
        ("systreeview32", super::treeview::TREEVIEW_ATOM, super::treeview::treeview_proc as *const () as usize, 0),
        ("systabcontrol32", super::tabctl::TAB_ATOM, super::tabctl::tab_proc as *const () as usize, 0),
        ("tooltips_class32", super::tooltip::TOOLTIP_ATOM, super::tooltip::tooltip_proc as *const () as usize, 0),
        ("msctls_statusbar32", super::statusbar::STATUS_ATOM, super::statusbar::status_proc as *const () as usize, 0),
        ("mdiclient", super::mdi::MDICLIENT_ATOM, super::mdi::mdiclient_proc as *const () as usize, 0),
        ("toolbarwindow32", super::toolbar::TOOLBAR_ATOM, super::toolbar::toolbar_proc as *const () as usize, 0),
        ("rebarwindow32", super::rebar::REBAR_ATOM, super::rebar::rebar_proc as *const () as usize, 0),
        ("msctls_trackbar32", super::trackbar::TRACKBAR_ATOM, super::trackbar::trackbar_proc as *const () as usize, 0),
        ("msctls_updown32", super::updown::UPDOWN_ATOM, super::updown::updown_proc as *const () as usize, 0),
        ("syslink", super::syslink::SYSLINK_ATOM, super::syslink::syslink_proc as *const () as usize, 0),
        // RichEdit (riched20/msftedit, nur reiner Text – KI-PE-017)
        ("richedit50w", 0xBF10, super::richedit::richedit_proc as *const () as usize, 0),
        ("richedit20w", 0xBF11, super::richedit::richedit_proc as *const () as usize, 0),
        ("richedit20a", 0xBF12, super::richedit::richedit_proc as *const () as usize, 0),
        ("richedit", 0xBF13, super::richedit::richedit_proc as *const () as usize, 0),
    ]
}

#[cfg(test)]
mod tests {
    /// Jede eingebaute Klasse braucht ein eigenes Atom: wow32.rs und WM_NOTIFY-Umsetzung
    /// erkennen Steuerelemente am Atom (eine Dopplung machte TVM_GETITEM in 32-Bit-Programmen kaputt).
    #[test]
    fn atome_eindeutig() {
        let mut atoms: Vec<u16> = super::builtin_classes().iter().map(|c| c.1).collect();
        let n = atoms.len();
        atoms.sort_unstable();
        atoms.dedup();
        assert_eq!(atoms.len(), n, "doppeltes Atom in builtin_classes");
    }
}
