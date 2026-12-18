//! Dialoge aus Vorlagen (DLGTEMPLATE und DLGTEMPLATEEX, z. B. aus `.rc`-Ressourcen):
//! DialogBox*/CreateDialog*, EndDialog, DefDlgProc, Dialog-Einheiten.
//!
//! Die Dialogklasse ist „#32770“ (Atom 0x8002 wie unter Windows). Die Dialogprozedur liegt in den
//! Fensterbytes bei DWLP_DLGPROC (8), das Ergebnis einer Nachricht bei DWLP_MSGRESULT (0).

use super::super::gdi32::api as g;
use super::super::rsrc::{self, Id};
use super::controls::{is_dialog_message, IDCANCEL, WM_SETFONT};
use super::*;

const DS_SETFONT: u32 = 0x40;
const DS_CENTER: u32 = 0x800;
const WM_INITDIALOG: u32 = 0x0110;
const DWLP_MSGRESULT: i32 = 0;
const DWLP_DLGPROC: i32 = 8;
/// DLGWINDOWEXTRA auf x64
pub(super) const DLG_EXTRA: i32 = 48;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_DISABLED: u32 = 0x0800_0000;

type DlgProc = extern "win64" fn(usize, u32, usize, isize) -> isize;

/// Ergebnis von EndDialog je Dialog; Schrift je Dialog
static RESULTS: Mutex<Vec<(usize, isize)>> = Mutex::new(Vec::new());
static FONTS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

fn dlg_font(hwnd: usize) -> usize {
    FONTS.lock().unwrap().iter().find(|f| f.0 == hwnd).map_or_else(g::default_font, |f| f.1)
}

/// Dialog-Basiseinheiten (Durchschnittsbreite, Zeilenhöhe) der Schrift in Pixeln
fn base_units(font: usize) -> (i32, i32) {
    let dc = g::memory_dc();
    g::select(dc, font);
    let (w, h) = g::text_size(dc, "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz");
    g::delete_dc(dc);
    (((w / 26) + 1) / 2, h.max(1))
}

// ---- Fensterprozedur der Dialogklasse ------------------------------------------------------------

const DM_GETDEFID: u32 = 0x0400;
const DM_SETDEFID: u32 = 0x0401;
const WM_NEXTDLGCTL: u32 = 0x0028;

/// Standardverhalten (DefDlgProc ohne Dialogprozedur)
fn dialog_default(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_ERASEBKGND => {
            if let Some((cw, ch)) = ui(|u| u.wnds.get(&hwnd).map(|w| (w.cw, w.ch))) {
                super::super::gdi32::fill_window(hwnd, (0, 0, cw, ch), 16); // COLOR_3DFACE + 1
            }
            1
        }
        WM_CLOSE => {
            send(hwnd, WM_COMMAND, IDCANCEL, GetDlgItem(hwnd, IDCANCEL as i32) as isize);
            0
        }
        WM_SETFONT => {
            FONTS.lock().unwrap().retain(|f| f.0 != hwnd);
            FONTS.lock().unwrap().push((hwnd, wp));
            0
        }
        controls::WM_GETFONT => dlg_font(hwnd) as isize,
        WM_NEXTDLGCTL => {
            // lParam ≠ 0: wParam ist das Ziel; sonst nächster (0) bzw. vorheriger Tabstopp
            let target = if lp & 0xFFFF != 0 { wp } else { controls::next_tab_stop(hwnd, GetFocus(), wp != 0) };
            if target != 0 {
                SetFocus(target);
                // Textfelder markieren beim Betreten alles (wie Windows)
                if ui(|u| u.wnds.get(&target).map(|w| w.class_atom)) == Some(0x81) {
                    send(target, 0x00B1, 0, -1); // EM_SETSEL
                }
            }
            0
        }
        DM_GETDEFID => {
            // MAKELONG(Kennung, DC_HASDEFID) des Standardknopfs, sonst 0
            let def = ui(|u| u.wnds.values().find(|w| w.parent == hwnd && w.class_atom == 0x80 && w.style & 0xF == 1).map(|w| w.id));
            def.map_or(0, |id| (0x534B << 16) | (id as isize & 0xFFFF))
        }
        DM_SETDEFID => {
            // Alten Standardknopf zurückstufen, neuen hervorheben (nur Druckknöpfe)
            let changed: Vec<usize> = ui(|u| {
                let mut v = Vec::new();
                for (h, w) in u.wnds.iter_mut() {
                    if w.parent != hwnd || w.class_atom != 0x80 {
                        continue;
                    }
                    let kind = w.style & 0xF;
                    if kind == 1 && w.id != wp {
                        w.style &= !0xF;
                        v.push(*h);
                    } else if kind == 0 && w.id == wp {
                        w.style |= 1;
                        v.push(*h);
                    }
                }
                v
            });
            for h in changed {
                controls::invalidate(h);
            }
            1
        }
        WM_NCDESTROY => {
            FONTS.lock().unwrap().retain(|f| f.0 != hwnd);
            RESULTS.lock().unwrap().retain(|f| f.0 != hwnd);
            0
        }
        _ => def_window_proc(hwnd, msg, wp, lp, true),
    }
}

pub extern "win64" fn dialog_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let p = get_long(hwnd, DWLP_DLGPROC) as usize;
    if p != 0 {
        set_long(hwnd, DWLP_MSGRESULT, 0, 8);
        // SAFETY: Dialogprozedur des Programms
        let f: DlgProc = unsafe { std::mem::transmute(p) };
        let r = f(hwnd, msg, wp, lp);
        if r != 0 {
            // Diese Nachrichten liefern den Rückgabewert direkt, alle anderen DWLP_MSGRESULT
            return match msg {
                0x0132..=0x0138 | WM_INITDIALOG | 0x0039 | 0x002E | 0x002F | 0x0037 => r,
                _ => get_long(hwnd, DWLP_MSGRESULT),
            };
        }
    }
    dialog_default(hwnd, msg, wp, lp)
}

extern "win64" fn DefDlgProcA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    dialog_default(hwnd, msg, wp, lp)
}
extern "win64" fn DefDlgProcW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    dialog_default(hwnd, msg, wp, lp)
}

// ---- Vorlagen lesen --------------------------------------------------------------------------------

struct Reader {
    p: usize,
}
impl Reader {
    unsafe fn u16(&mut self) -> u16 {
        let v = std::ptr::read_unaligned(self.p as *const u16);
        self.p += 2;
        v
    }
    unsafe fn u32(&mut self) -> u32 {
        let v = std::ptr::read_unaligned(self.p as *const u32);
        self.p += 4;
        v
    }
    unsafe fn i16(&mut self) -> i32 {
        self.u16() as i16 as i32
    }
    unsafe fn sz(&mut self) -> String {
        let mut w = Vec::new();
        loop {
            let c = self.u16();
            if c == 0 {
                break;
            }
            w.push(c);
        }
        String::from_utf16_lossy(&w)
    }
    /// sz_Or_Ord: 0 = leer, 0xFFFF + Nummer, sonst Zeichenkette
    unsafe fn sz_or_ord(&mut self) -> Result<String, u16> {
        let first = std::ptr::read_unaligned(self.p as *const u16);
        match first {
            0 => {
                self.p += 2;
                Ok(String::new())
            }
            0xFFFF => {
                self.p += 2;
                Err(self.u16())
            }
            _ => Ok(self.sz()),
        }
    }
    fn align4(&mut self) {
        self.p = (self.p + 3) & !3;
    }
}

struct Item {
    style: u32,
    exstyle: u32,
    rect: (i32, i32, i32, i32),
    id: usize,
    class: Result<String, u16>,
    title: Result<String, u16>,
    extra: usize,
}

struct Template {
    style: u32,
    exstyle: u32,
    rect: (i32, i32, i32, i32),
    menu: Result<String, u16>,
    class: Result<String, u16>,
    title: String,
    font: Option<(i32, i32, String)>,
    items: Vec<Item>,
}

unsafe fn parse(p: usize) -> Template {
    let mut r = Reader { p };
    let ex = std::ptr::read_unaligned(p as *const u16) == 1 && std::ptr::read_unaligned((p + 2) as *const u16) == 0xFFFF;
    let (style, exstyle, count);
    if ex {
        r.p += 4;
        let _help = r.u32();
        exstyle = r.u32();
        style = r.u32();
    } else {
        style = r.u32();
        exstyle = r.u32();
    }
    count = r.u16();
    let rect = (r.i16(), r.i16(), r.i16(), r.i16());
    let menu = r.sz_or_ord();
    let class = r.sz_or_ord();
    let title = r.sz();
    let font = if style & DS_SETFONT != 0 {
        let pt = r.u16() as i32;
        let weight = if ex {
            let w = r.u16() as i32;
            let _italic_charset = r.u16();
            w
        } else {
            400
        };
        Some((pt, weight, r.sz()))
    } else {
        None
    };
    let mut items = Vec::new();
    for _ in 0..count {
        r.align4();
        let (style, exstyle, id);
        if ex {
            let _help = r.u32();
            exstyle = r.u32();
            style = r.u32();
        } else {
            style = r.u32();
            exstyle = r.u32();
        }
        let rect = (r.i16(), r.i16(), r.i16(), r.i16());
        id = if ex { r.u32() as usize } else { r.u16() as usize };
        let class = r.sz_or_ord();
        let title = r.sz_or_ord();
        let n = r.u16() as usize;
        let extra = if n > 0 { r.p } else { 0 };
        r.p += n;
        items.push(Item { style, exstyle, rect, id, class, title, extra });
    }
    Template { style, exstyle, rect, menu, class, title, font, items }
}

fn class_of_ordinal(o: u16) -> String {
    match o {
        0x80 => "button",
        0x81 => "edit",
        0x82 => "static",
        0x83 => "listbox",
        0x84 => "scrollbar",
        0x85 => "combobox",
        _ => "?",
    }
    .to_string()
}

// ---- Dialog anlegen ----------------------------------------------------------------------------------

/// # Safety
/// `tpl` zeigt auf eine gültige Dialogvorlage.
unsafe fn create_dialog(inst: usize, tpl: usize, owner: usize, proc_: usize, param: isize) -> usize {
    let t = parse(tpl);
    if !matches!(&t.menu, Ok(m) if m.is_empty()) {
        eprintln!("nocta-pe: Dialogvorlage mit Menü – Menüs fehlen noch (KI-PE-009), Dialog ohne Menü");
    }
    let font = match &t.font {
        Some((pt, weight, face)) => g::font_pt(*pt, *weight, face),
        None => g::default_font(),
    };
    let (bx, by) = base_units(font);
    let px = |r: (i32, i32, i32, i32)| (r.0 * bx / 4, r.1 * by / 8, r.2 * bx / 4, r.3 * by / 8);
    let (_, _, cw, ch) = px(t.rect);
    let child = t.style & WS_CHILD != 0;
    let style = t.style & !WS_VISIBLE & !(DS_SETFONT | DS_CENTER);
    let (fl, ft, fr, fb) = frame_size(style);
    let class = match &t.class {
        Ok(c) if !c.is_empty() => Ok(c.to_lowercase()),
        Ok(_) => Ok("#32770".to_string()),
        Err(a) => Err(*a),
    };
    let (x, y) = if child { (px(t.rect).0, px(t.rect).1) } else { (CW_USEDEFAULT, 0) };
    let dlg = create_window(
        t.exstyle,
        class,
        t.title.clone(),
        style,
        x,
        y,
        cw + fl + fr,
        ch + ft + fb,
        if child { owner } else { 0 },
        0,
        inst,
        0,
        true,
        0,
        0,
    );
    if dlg == 0 {
        return 0;
    }
    // CW_USEDEFAULT nimmt 800×600 an – Clientgröße aus der Vorlage setzen
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&dlg) {
            w.cw = cw.max(1);
            w.ch = ch.max(1);
            w.buf = vec![0xF0F0F0; (w.cw * w.ch) as usize];
            if !child {
                w.parent = owner;
            }
        }
    });
    FONTS.lock().unwrap().push((dlg, font));
    for it in &t.items {
        let (x, y, w, h) = px(it.rect);
        let class = match &it.class {
            Ok(c) => Ok(c.to_lowercase()),
            Err(o) => Ok(class_of_ordinal(*o)),
        };
        let title = it.title.clone().unwrap_or_default();
        let c = create_window(it.exstyle, class, title, it.style | WS_CHILD, x, y, w, h, dlg, it.id, inst, it.extra, true, 0, 0);
        if c == 0 {
            eprintln!("nocta-pe: Dialog „{}“: Steuerelement {} konnte nicht angelegt werden", t.title, it.id);
            destroy(dlg);
            return 0;
        }
        send(c, WM_SETFONT, font, 0);
    }
    set_long(dlg, DWLP_DLGPROC, proc_ as isize, 8);
    let first = first_tabstop(dlg);
    if send(dlg, WM_INITDIALOG, first, param) != 0 && first != 0 {
        SetFocus(first);
    }
    if t.style & WS_VISIBLE != 0 {
        show(dlg, true);
    }
    dlg
}

fn first_tabstop(dlg: usize) -> usize {
    ui(|u| {
        let mut v: Vec<(usize, u32)> =
            u.wnds.iter().filter(|(_, w)| w.parent == dlg && w.style & WS_CHILD != 0).map(|(h, w)| (*h, w.style)).collect();
        v.sort();
        v.iter().find(|(_, s)| s & WS_TABSTOP != 0 && s & WS_DISABLED == 0).map_or(0, |(h, _)| *h)
    })
}

/// Modale Schleife bis EndDialog
unsafe fn run_modal(dlg: usize, owner: usize) -> isize {
    if owner != 0 {
        EnableWindow(owner, 0);
    }
    show(dlg, true);
    if GetFocus() == 0 || !ui(|u| is_descendant(u, u.focus, dlg)) {
        let f = first_tabstop(dlg);
        SetFocus(if f != 0 { f } else { dlg });
    }
    let mut quit = None;
    let result = loop {
        if let Some(r) = RESULTS.lock().unwrap().iter().find(|e| e.0 == dlg).map(|e| e.1) {
            break r;
        }
        if IsWindow(dlg) == 0 {
            break -1;
        }
        let mut m = std::mem::MaybeUninit::<MSG>::zeroed();
        if get_message(m.as_mut_ptr(), 0, 0, 0) <= 0 {
            quit = Some((*m.as_ptr()).wparam as i32);
            break 0;
        }
        if !is_dialog_message(dlg, m.as_ptr()) {
            TranslateMessage(m.as_ptr());
            dispatch(m.as_ptr());
        }
    };
    if owner != 0 {
        EnableWindow(owner, 1);
        SetFocus(owner);
    }
    destroy(dlg);
    if let Some(code) = quit {
        PostQuitMessage(code);
    }
    result
}

unsafe extern "win64" fn DialogBoxIndirectParamA(inst: usize, tpl: usize, owner: usize, p: usize, param: isize) -> isize {
    DialogBoxIndirectParamW(inst, tpl, owner, p, param)
}
unsafe extern "win64" fn DialogBoxIndirectParamW(inst: usize, tpl: usize, owner: usize, p: usize, param: isize) -> isize {
    let dlg = create_dialog(inst, tpl, owner, p, param);
    if dlg == 0 {
        return -1;
    }
    run_modal(dlg, owner)
}
unsafe fn template_of(inst: usize, name: Id) -> usize {
    match rsrc::find(inst, &Id::Num(rsrc::RT_DIALOG as u16), &name, None) {
        Some((p, _)) => p,
        None => {
            eprintln!("nocta-pe: Dialogvorlage {name:?} nicht in den Ressourcen");
            teb::set_last_error(1813); // ERROR_RESOURCE_TYPE_NOT_FOUND
            0
        }
    }
}
unsafe extern "win64" fn DialogBoxParamA(inst: usize, name: usize, owner: usize, p: usize, param: isize) -> isize {
    let t = template_of(inst, Id::from_a(name));
    if t == 0 {
        return -1;
    }
    DialogBoxIndirectParamW(inst, t, owner, p, param)
}
unsafe extern "win64" fn DialogBoxParamW(inst: usize, name: usize, owner: usize, p: usize, param: isize) -> isize {
    let t = template_of(inst, Id::from_w(name));
    if t == 0 {
        return -1;
    }
    DialogBoxIndirectParamW(inst, t, owner, p, param)
}
unsafe extern "win64" fn CreateDialogIndirectParamA(inst: usize, tpl: usize, owner: usize, p: usize, param: isize) -> usize {
    create_dialog(inst, tpl, owner, p, param)
}
unsafe extern "win64" fn CreateDialogIndirectParamW(inst: usize, tpl: usize, owner: usize, p: usize, param: isize) -> usize {
    create_dialog(inst, tpl, owner, p, param)
}
unsafe extern "win64" fn CreateDialogParamA(inst: usize, name: usize, owner: usize, p: usize, param: isize) -> usize {
    let t = template_of(inst, Id::from_a(name));
    if t == 0 {
        return 0;
    }
    create_dialog(inst, t, owner, p, param)
}
unsafe extern "win64" fn CreateDialogParamW(inst: usize, name: usize, owner: usize, p: usize, param: isize) -> usize {
    let t = template_of(inst, Id::from_w(name));
    if t == 0 {
        return 0;
    }
    create_dialog(inst, t, owner, p, param)
}

extern "win64" fn EndDialog(dlg: usize, result: isize) -> i32 {
    if IsWindow(dlg) == 0 {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let mut r = RESULTS.lock().unwrap();
    r.retain(|e| e.0 != dlg);
    r.push((dlg, result));
    drop(r);
    show(dlg, false);
    wake();
    1
}

unsafe extern "win64" fn MapDialogRect(dlg: usize, rc: *mut Rect) -> i32 {
    let (bx, by) = base_units(dlg_font(dlg));
    let r = &mut *rc;
    r.l = r.l * bx / 4;
    r.r = r.r * bx / 4;
    r.t = r.t * by / 8;
    r.b = r.b * by / 8;
    1
}
extern "win64" fn GetDialogBaseUnits() -> i32 {
    let (bx, by) = base_units(g::default_font());
    (by << 16) | bx
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        DialogBoxParamA,
        DialogBoxParamW,
        DialogBoxIndirectParamA,
        DialogBoxIndirectParamW,
        CreateDialogParamA,
        CreateDialogParamW,
        CreateDialogIndirectParamA,
        CreateDialogIndirectParamW,
        EndDialog,
        DefDlgProcA,
        DefDlgProcW,
        MapDialogRect,
        GetDialogBaseUnits,
    ]
}
