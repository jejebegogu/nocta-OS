//! MDI (Multiple Document Interface): Fensterklasse `mdiclient`, DefFrameProc, DefMDIChildProc,
//! CreateMDIWindow, TranslateMDISysAccel.
//!
//! Quellen: Microsoft-Dokumentation „Multiple Document Interface“, „About the Multiple Document
//! Interface“, CLIENTCREATESTRUCT, MDICREATESTRUCTW, WM_MDI*-Nachrichten, DefFrameProcW,
//! DefMDIChildProcW.
//! Umgesetzt: Kindfenster anlegen/zerstören/aktivieren (WM_MDIACTIVATE an beide Seiten),
//! WM_MDIGETACTIVE, WM_MDINEXT, WM_MDISETMENU/WM_MDIREFRESHMENU, Fenstermenü-Befehle
//! (idFirstChild …), Fokus- und Größenweitergabe, WM_CLOSE eines Kindes.
//! Vereinfachung (KI-PE-032): Kindfenster sind immer bildschirmfüllend im Client („maximiert“);
//! Überlappend anordnen, Kacheln und Symbole ändern nichts, eigene Titelleisten der Kinder werden
//! nicht gezeichnet; das Fenstermenü bekommt keine Einträge für die Kinder.

use super::super::gdi32::api as g;
use super::controls::{common, paint, wide, BORDER};
use super::*;
use crate::wow;

pub const MDICLIENT_ATOM: u16 = 0xC109;

const WM_CHILDACTIVATE: u32 = 0x0022;
const WM_NCACTIVATE: u32 = 0x0086;
const WM_MDICREATE: u32 = 0x0220;
const WM_MDIDESTROY: u32 = 0x0221;
const WM_MDIACTIVATE: u32 = 0x0222;
const WM_MDIRESTORE: u32 = 0x0223;
const WM_MDINEXT: u32 = 0x0224;
const WM_MDIMAXIMIZE: u32 = 0x0225;
const WM_MDITILE: u32 = 0x0226;
const WM_MDICASCADE: u32 = 0x0227;
const WM_MDIICONARRANGE: u32 = 0x0228;
const WM_MDIGETACTIVE: u32 = 0x0229;
const WM_MDISETMENU: u32 = 0x0230;
const WM_MDIREFRESHMENU: u32 = 0x0234;

const WS_EX_MDICHILD: u32 = 0x0000_0040;
const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
const WS_MAXIMIZE: u32 = 0x0100_0000;

const SC_CLOSE: usize = 0xF060;
const SC_NEXTWINDOW: usize = 0xF040;
const SC_PREVWINDOW: usize = 0xF050;
const SC_MINIMIZE: usize = 0xF020;
const SC_MAXIMIZE: usize = 0xF030;
const SC_RESTORE: usize = 0xF120;

#[derive(Default, Clone)]
struct Mdi {
    window_menu: usize,
    first_id: u32,
    /// Kinder in Aktivierungsreihenfolge: das letzte ist aktiv
    children: Vec<usize>,
}

static MDI: Mutex<Option<HashMap<usize, Mdi>>> = Mutex::new(None);

fn mdi<R>(client: usize, f: impl FnOnce(&mut Mdi) -> R) -> R {
    let mut m = MDI.lock().unwrap();
    f(m.get_or_insert_with(HashMap::new).entry(client).or_default())
}

fn is_client(h: usize) -> bool {
    MDI.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&h))
}

fn active(client: usize) -> usize {
    mdi(client, |m| m.children.last().copied().unwrap_or(0))
}

/// Lage eines maximierten Kindes: die Clientfläche des Kindes deckt den MDI-Client genau ab.
/// Windows legt dazu den Rahmen außerhalb (-Rand, -Titel); hier liegt bei Kindfenstern der
/// Client an der Fensterposition (Rahmen von Kindfenstern werden nicht gezeichnet), also 0,0 und
/// nur die Größe um den Rahmen erweitert (KI-PE-032).
fn max_rect(client: usize, style: u32, bars: (i32, i32)) -> (i32, i32, i32, i32) {
    let mut r = Rect::default();
    // SAFETY: lokales RECT
    unsafe { GetClientRect(client, &mut r) };
    let (l, t, rr, b) = nc_size(style, bars);
    (0, 0, r.r - r.l + l + rr, r.b - r.t + t + b)
}

/// Kind auf die volle Client-Fläche setzen
fn fit(client: usize, child: usize) {
    let (style, bars) = ui(|u| u.wnds.get(&child).map_or((0, (0, 0)), |w| (w.style, w.bars)));
    let (x, y, w, h) = max_rect(client, style, bars);
    SetWindowPos(child, 0, x, y, w, h, 0x0004 | 0x0010); // NOZORDER|NOACTIVATE
}

/// Ein Kind aktivieren: nach oben in der Reihenfolge, dann benachrichtigen
fn activate(client: usize, child: usize) {
    let old = active(client);
    if child == 0 || old == child || !mdi(client, |m| m.children.contains(&child)) {
        return;
    }
    mdi(client, |m| {
        m.children.retain(|&c| c != child);
        m.children.push(child);
    });
    notify(old, child);
}

/// WM_NCACTIVATE und WM_MDIACTIVATE (wParam = deaktiviertes, lParam = aktiviertes Kind) an beide
/// Seiten, Kind nach oben, Fokus
fn notify(old: usize, child: usize) {
    if old != 0 {
        send(old, WM_NCACTIVATE, 0, 0);
        send(old, WM_MDIACTIVATE, old, child as isize);
    }
    SetWindowPos(child, 0, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010 | 0x0040); // NOSIZE|NOMOVE|NOACTIVATE|SHOWWINDOW
    send(child, WM_NCACTIVATE, 1, 0);
    send(child, WM_MDIACTIVATE, old, child as isize);
    SetFocus(child);
}

/// Kind entfernen; danach das zuletzt aktive übrige Kind aktivieren
fn remove(client: usize, child: usize) {
    let was_active = active(client) == child;
    mdi(client, |m| m.children.retain(|&c| c != child));
    if was_active {
        send(child, WM_NCACTIVATE, 0, 0);
        send(child, WM_MDIACTIVATE, child, 0);
        let next = active(client);
        if next != 0 {
            SetWindowPos(next, 0, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010 | 0x0040);
            send(next, WM_NCACTIVATE, 1, 0);
            send(next, WM_MDIACTIVATE, child, next as isize);
            SetFocus(next);
        }
    }
}

/// WM_MDICREATE: MDICREATESTRUCT lesen und das Kind anlegen
unsafe fn create_child(client: usize, cs: *const u8, wide: bool) -> usize {
    if cs.is_null() {
        return 0;
    }
    let p = wow::ptr_size();
    let class = wow::get_ptr(cs);
    let title = wow::get_ptr(cs.add(p));
    let owner = wow::get_ptr(cs.add(2 * p));
    let style = *(cs.add(3 * p + 16) as *const u32);
    let id = mdi(client, |m| m.first_id + m.children.len() as u32);
    let title_s = if wide { str_w(title as *const u16) } else { str_a(title as *const u8) };
    let st = (style | WS_CHILD | WS_CLIPSIBLINGS | WS_MAXIMIZE) & !WS_VISIBLE;
    let (x, y, w, h) = max_rect(client, st, scroll::nc_bars(st));
    let h = create_window(
        WS_EX_MDICHILD,
        class_name(class, wide),
        title_s,
        st,
        x,
        y,
        w,
        h,
        client,
        id as usize,
        owner,
        cs as usize,
        wide,
        class,
        title,
    );
    if h == 0 {
        return 0;
    }
    let old = active(client);
    mdi(client, |m| m.children.push(h));
    show(h, true);
    notify(old, h);
    h
}

pub extern "win64" fn mdiclient_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_CREATE => {
            // CREATESTRUCT.lpCreateParams → CLIENTCREATESTRUCT { hWindowMenu, idFirstChild }
            // SAFETY: lp zeigt während WM_CREATE auf die CREATESTRUCT von CreateWindowEx
            let (menu, first) = unsafe {
                let ccs = wow::get_ptr(lp as *const u8);
                if ccs == 0 {
                    (0, 0)
                } else {
                    (wow::get_ptr(ccs as *const u8), *((ccs + wow::ptr_size()) as *const u32))
                }
            };
            mdi(hwnd, |m| {
                m.window_menu = menu;
                m.first_id = first;
            });
            0
        }
        // SAFETY: lp zeigt laut Vertrag von WM_MDICREATE auf eine MDICREATESTRUCT
        WM_MDICREATE => unsafe { create_child(hwnd, lp as *const u8, wide()) as isize },
        WM_MDIDESTROY => {
            remove(hwnd, wp);
            destroy(wp);
            0
        }
        WM_MDIACTIVATE => {
            activate(hwnd, wp);
            0
        }
        WM_MDIGETACTIVE => {
            if lp != 0 {
                // SAFETY: lp zeigt auf ein BOOL des Programms
                unsafe { *(lp as *mut i32) = (active(hwnd) != 0) as i32 };
            }
            active(hwnd) as isize
        }
        WM_MDINEXT => {
            // lParam 0 = nächstes, sonst voriges Kind (bezogen auf wParam oder das aktive)
            let list = mdi(hwnd, |m| m.children.clone());
            if list.len() > 1 {
                let target = if lp == 0 { list[0] } else { list[list.len() - 2] };
                activate(hwnd, target);
            }
            0
        }
        WM_MDIMAXIMIZE | WM_MDIRESTORE | WM_MDITILE | WM_MDICASCADE | WM_MDIICONARRANGE => {
            // Kinder sind immer maximiert (KI-PE-032)
            (msg == WM_MDITILE || msg == WM_MDICASCADE) as isize
        }
        WM_MDISETMENU => {
            let frame = GetParent(hwnd);
            let old = super::menus::GetMenu(frame);
            if lp != 0 {
                mdi(hwnd, |m| m.window_menu = lp as usize);
            }
            if wp != 0 {
                super::menus::SetMenu(frame, wp);
            }
            old as isize
        }
        WM_MDIREFRESHMENU => {
            let frame = GetParent(hwnd);
            super::menus::DrawMenuBar(frame);
            super::menus::GetMenu(frame) as isize
        }
        WM_SIZE => {
            for c in mdi(hwnd, |m| m.children.clone()) {
                fit(hwnd, c);
            }
            def_window_proc(hwnd, msg, wp, lp, true)
        }
        WM_SETFOCUS => {
            let a = active(hwnd);
            if a != 0 {
                SetFocus(a);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(hwnd, |dc, i| g::fill(dc, 0, 0, i.cw, i.ch, BORDER));
            0
        }
        WM_NCDESTROY => {
            if let Some(m) = MDI.lock().unwrap().as_mut() {
                m.remove(&hwnd);
            }
            common(hwnd, msg, wp, lp).unwrap_or(0)
        }
        _ => def_window_proc(hwnd, msg, wp, lp, wide()),
    }
}

fn def_frame(hwnd: usize, client: usize, msg: u32, wp: usize, lp: isize, wide: bool) -> isize {
    if client != 0 && is_client(client) {
        match msg {
            WM_COMMAND if lp == 0 => {
                // Fenstermenü: Befehl idFirstChild + n aktiviert das n-te Kind
                let (first, list) = mdi(client, |m| (m.first_id, m.children.clone()));
                let id = (wp & 0xFFFF) as u32;
                if id >= first && id < first + list.len() as u32 {
                    let target = list.iter().copied().find(|&c| GetDlgCtrlID(c) as u32 == id);
                    if let Some(t) = target {
                        activate(client, t);
                    }
                    return 0;
                }
                // Andere Befehle gehen an das aktive Kind, wenn es eines gibt (Windows: Systemmenü des Kindes)
            }
            WM_SIZE => {
                let (w, h) = ((lp & 0xFFFF) as i32, ((lp >> 16) & 0xFFFF) as i32);
                MoveWindow(client, 0, 0, w, h, 1);
                return 0;
            }
            WM_SETFOCUS => {
                SetFocus(client);
                return 0;
            }
            _ => {}
        }
    }
    def_window_proc(hwnd, msg, wp, lp, wide)
}

extern "win64" fn DefFrameProcW(hwnd: usize, client: usize, msg: u32, wp: usize, lp: isize) -> isize {
    def_frame(hwnd, client, msg, wp, lp, true)
}
extern "win64" fn DefFrameProcA(hwnd: usize, client: usize, msg: u32, wp: usize, lp: isize) -> isize {
    def_frame(hwnd, client, msg, wp, lp, false)
}

fn def_child(hwnd: usize, msg: u32, wp: usize, lp: isize, wide: bool) -> isize {
    let client = GetParent(hwnd);
    match msg {
        WM_CHILDACTIVATE => {
            activate(client, hwnd);
            0
        }
        WM_SETFOCUS => {
            if active(client) != hwnd {
                activate(client, hwnd);
            }
            def_window_proc(hwnd, msg, wp, lp, wide)
        }
        WM_CLOSE => {
            send(client, WM_MDIDESTROY, hwnd, 0);
            0
        }
        WM_SYSCOMMAND => match wp & 0xFFF0 {
            SC_CLOSE => {
                send(hwnd, WM_CLOSE, 0, 0);
                0
            }
            SC_NEXTWINDOW => {
                send(client, WM_MDINEXT, hwnd, 0);
                0
            }
            SC_PREVWINDOW => {
                send(client, WM_MDINEXT, hwnd, 1);
                0
            }
            SC_MINIMIZE | SC_MAXIMIZE | SC_RESTORE => 0,
            _ => def_window_proc(hwnd, msg, wp, lp, wide),
        },
        _ => def_window_proc(hwnd, msg, wp, lp, wide),
    }
}

extern "win64" fn DefMDIChildProcW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    def_child(hwnd, msg, wp, lp, true)
}
extern "win64" fn DefMDIChildProcA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    def_child(hwnd, msg, wp, lp, false)
}

/// Systemmenü-Kürzel der Kinder (Strg+F4, Strg+F6) gibt es noch nicht (KI-PE-032)
extern "win64" fn TranslateMDISysAccel(_client: usize, _msg: usize) -> i32 {
    0
}

#[allow(clippy::too_many_arguments)]
unsafe fn create_mdi_window(
    class: usize,
    title: usize,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: usize,
    inst: usize,
    lp: isize,
    wide: bool,
) -> usize {
    // MDICREATESTRUCT im Speicherlayout des laufenden Programms
    let p = wow::ptr_size();
    let mut buf = [0u8; 56];
    let b = buf.as_mut_ptr();
    wow::put_ptr(b, class);
    wow::put_ptr(b.add(p), title);
    wow::put_ptr(b.add(2 * p), inst);
    for (i, v) in [x, y, w, h].into_iter().enumerate() {
        *(b.add(3 * p + 4 * i) as *mut i32) = v;
    }
    *(b.add(3 * p + 16) as *mut u32) = style;
    wow::put_ptr(b.add(if p == 8 { 48 } else { 32 }), lp as usize);
    super::controls::with_charset(wide, || send(parent, WM_MDICREATE, 0, b as isize)) as usize
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreateMDIWindowW(
    class: usize,
    title: usize,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: usize,
    inst: usize,
    lp: isize,
) -> usize {
    create_mdi_window(class, title, style, x, y, w, h, parent, inst, lp, true)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreateMDIWindowA(
    class: usize,
    title: usize,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: usize,
    inst: usize,
    lp: isize,
) -> usize {
    create_mdi_window(class, title, style, x, y, w, h, parent, inst, lp, false)
}

pub(super) fn exports() -> Vec<(&'static str, usize)> {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![DefFrameProcW, DefFrameProcA, DefMDIChildProcW, DefMDIChildProcA, TranslateMDISysAccel, CreateMDIWindowW, CreateMDIWindowA]
}
