//! Fensterverwaltung, die Delphi-VCL-Programme (z. B. der Inno-Setup-Assistent) brauchen:
//! Rechteck-Hilfen, Fenstereigenschaften (SetProp/GetProp), Durchlaufen der Fensterliste
//! (GetWindow, EnumWindows, FindWindow …), Besitzer-Popups und Fensterplatzierung.
//!
//! Z-Reihenfolge: nocta-pe führt keine eigene. Geschwister gelten in Erzeugungsreihenfolge als
//! sortiert – Kindfenster wie unter Windows (CreateWindow legt Kinder unten an, GW_CHILD liefert
//! also das zuerst erzeugte), Top-Level-Fenster umgekehrt (das neueste liegt oben).

use super::*;
use std::collections::HashSet;

use super::frame::{self, WS_MAXIMIZE, WS_MINIMIZE};

// ---- Rechtecke --------------------------------------------------------------------------------

unsafe extern "win64" fn SetRect(r: *mut Rect, l: i32, t: i32, rr: i32, b: i32) -> i32 {
    if r.is_null() {
        return 0;
    }
    *r = Rect { l, t, r: rr, b };
    1
}
unsafe extern "win64" fn SetRectEmpty(r: *mut Rect) -> i32 {
    SetRect(r, 0, 0, 0, 0)
}
unsafe extern "win64" fn CopyRect(d: *mut Rect, s: *const Rect) -> i32 {
    if d.is_null() || s.is_null() {
        return 0;
    }
    *d = *s;
    1
}
unsafe extern "win64" fn OffsetRect(r: *mut Rect, dx: i32, dy: i32) -> i32 {
    if r.is_null() {
        return 0;
    }
    let r = &mut *r;
    r.l += dx;
    r.r += dx;
    r.t += dy;
    r.b += dy;
    1
}
unsafe extern "win64" fn InflateRect(r: *mut Rect, dx: i32, dy: i32) -> i32 {
    if r.is_null() {
        return 0;
    }
    let r = &mut *r;
    r.l -= dx;
    r.r += dx;
    r.t -= dy;
    r.b += dy;
    1
}
fn empty(r: &Rect) -> bool {
    r.l >= r.r || r.t >= r.b
}
unsafe extern "win64" fn IsRectEmpty(r: *const Rect) -> i32 {
    (r.is_null() || empty(&*r)) as i32
}
unsafe extern "win64" fn EqualRect(a: *const Rect, b: *const Rect) -> i32 {
    if a.is_null() || b.is_null() {
        return 0;
    }
    let (a, b) = (&*a, &*b);
    (a.l == b.l && a.t == b.t && a.r == b.r && a.b == b.b) as i32
}
unsafe extern "win64" fn IntersectRect(d: *mut Rect, a: *const Rect, b: *const Rect) -> i32 {
    if d.is_null() || a.is_null() || b.is_null() {
        return 0;
    }
    let (a, b) = (*a, *b);
    let r = Rect { l: a.l.max(b.l), t: a.t.max(b.t), r: a.r.min(b.r), b: a.b.min(b.b) };
    if empty(&r) {
        *d = Rect { l: 0, t: 0, r: 0, b: 0 };
        return 0;
    }
    *d = r;
    1
}
/// Zieht nur ab, wo `b` das Rechteck `a` in einer Richtung ganz durchschneidet und ein Rechteck übrig bleibt
unsafe extern "win64" fn SubtractRect(d: *mut Rect, a: *const Rect, b: *const Rect) -> i32 {
    if d.is_null() || a.is_null() || b.is_null() {
        return 0;
    }
    let (mut r, b) = (*a, *b);
    if !empty(&r) && b.l < r.r && b.r > r.l && b.t < r.b && b.b > r.t {
        if b.t <= r.t && b.b >= r.b {
            if b.l <= r.l {
                r.l = b.r;
            } else if b.r >= r.r {
                r.r = b.l;
            }
        } else if b.l <= r.l && b.r >= r.r {
            if b.t <= r.t {
                r.t = b.b;
            } else if b.b >= r.b {
                r.b = b.t;
            }
        }
    }
    if empty(&r) {
        *d = Rect { l: 0, t: 0, r: 0, b: 0 };
        return 0;
    }
    *d = r;
    1
}
unsafe extern "win64" fn UnionRect(d: *mut Rect, a: *const Rect, b: *const Rect) -> i32 {
    if d.is_null() || a.is_null() || b.is_null() {
        return 0;
    }
    let (a, b) = (*a, *b);
    let r = match (empty(&a), empty(&b)) {
        (true, true) => Rect { l: 0, t: 0, r: 0, b: 0 },
        (true, false) => b,
        (false, true) => a,
        _ => Rect { l: a.l.min(b.l), t: a.t.min(b.t), r: a.r.max(b.r), b: a.b.max(b.b) },
    };
    *d = r;
    (!empty(&r)) as i32
}
/// POINT wird als Wert übergeben: x im unteren, y im oberen Doppelwort.
fn point(pt: u64) -> (i32, i32) {
    (pt as u32 as i32, (pt >> 32) as u32 as i32)
}
unsafe extern "win64" fn PtInRect(r: *const Rect, pt: u64) -> i32 {
    if r.is_null() {
        return 0;
    }
    let (x, y) = point(pt);
    let r = &*r;
    (x >= r.l && x < r.r && y >= r.t && y < r.b) as i32
}

// ---- Fenstereigenschaften (SetProp/GetProp) -------------------------------------------------
//
// Windows legt für Eigenschaftsnamen globale Atome an; ein Name und sein Atom bezeichnen also
// dieselbe Eigenschaft. Gespeichert wird je (Fenster, Atom).

static PROPS: Mutex<Option<HashMap<(usize, u16), usize>>> = Mutex::new(None);

fn props<R>(f: impl FnOnce(&mut HashMap<(usize, u16), usize>) -> R) -> R {
    f(PROPS.lock().unwrap().get_or_insert_with(HashMap::new))
}
/// Entfernt alle Eigenschaften eines zerstörten Fensters.
pub(super) fn drop_props(hwnd: usize) {
    props(|p| p.retain(|(h, _), _| *h != hwnd));
}

unsafe fn set_prop(hwnd: usize, name: usize, v: usize, wide: bool) -> i32 {
    if IsWindow(hwnd) == 0 {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let a = super::super::sysmisc::prop_atom(name, wide, true);
    if a == 0 {
        return 0;
    }
    props(|p| p.insert((hwnd, a), v));
    1
}
unsafe fn get_prop(hwnd: usize, name: usize, wide: bool) -> usize {
    let a = super::super::sysmisc::prop_atom(name, wide, false);
    if a == 0 {
        return 0;
    }
    props(|p| p.get(&(hwnd, a)).copied().unwrap_or(0))
}
unsafe fn remove_prop(hwnd: usize, name: usize, wide: bool) -> usize {
    let a = super::super::sysmisc::prop_atom(name, wide, false);
    if a == 0 {
        return 0;
    }
    props(|p| p.remove(&(hwnd, a)).unwrap_or(0))
}
unsafe extern "win64" fn SetPropW(hwnd: usize, name: usize, v: usize) -> i32 {
    set_prop(hwnd, name, v, true)
}
unsafe extern "win64" fn SetPropA(hwnd: usize, name: usize, v: usize) -> i32 {
    set_prop(hwnd, name, v, false)
}
unsafe extern "win64" fn GetPropW(hwnd: usize, name: usize) -> usize {
    get_prop(hwnd, name, true)
}
unsafe extern "win64" fn GetPropA(hwnd: usize, name: usize) -> usize {
    get_prop(hwnd, name, false)
}
unsafe extern "win64" fn RemovePropW(hwnd: usize, name: usize) -> usize {
    remove_prop(hwnd, name, true)
}
unsafe extern "win64" fn RemovePropA(hwnd: usize, name: usize) -> usize {
    remove_prop(hwnd, name, false)
}

// ---- Fensterliste -----------------------------------------------------------------------------

fn is_child(w: &Wnd) -> bool {
    w.style & WS_CHILD != 0
}
/// Geschwister in Z-Reihenfolge (oben zuerst): Kinder von `parent` bzw. alle Top-Level-Fenster.
pub(super) fn siblings(u: &Ui, parent: Option<usize>) -> Vec<usize> {
    let mut v: Vec<usize> = u
        .wnds
        .iter()
        .filter(|(_, w)| match parent {
            Some(p) => is_child(w) && w.parent == p,
            None => !is_child(w),
        })
        .map(|(h, _)| *h)
        .collect();
    if parent.is_none() {
        v.sort_unstable();
        v.reverse();
    } else {
        v.sort_unstable_by_key(|h| u.wnds[h].z);
    }
    v
}
fn sibling_group(w: &Wnd) -> Option<usize> {
    if is_child(w) {
        Some(w.parent)
    } else {
        None
    }
}
/// Alle Nachkommen von `h` (Tiefensuche, Kinder in Z-Reihenfolge)
fn descendants(u: &Ui, h: usize, out: &mut Vec<usize>) {
    for c in siblings(u, Some(h)) {
        out.push(c);
        descendants(u, c, out);
    }
}

extern "win64" fn GetWindow(hwnd: usize, cmd: u32) -> usize {
    const GW_HWNDFIRST: u32 = 0;
    const GW_HWNDLAST: u32 = 1;
    const GW_HWNDNEXT: u32 = 2;
    const GW_HWNDPREV: u32 = 3;
    const GW_OWNER: u32 = 4;
    const GW_CHILD: u32 = 5;
    const GW_ENABLEDPOPUP: u32 = 6;
    let r = ui(|u| {
        let w = u.wnds.get(&hwnd)?;
        let group = sibling_group(w);
        let sib = || siblings(u, group);
        Some(match cmd {
            GW_HWNDFIRST => sib().first().copied().unwrap_or(0),
            GW_HWNDLAST => sib().last().copied().unwrap_or(0),
            GW_HWNDNEXT | GW_HWNDPREV => {
                let s = sib();
                let i = s.iter().position(|&h| h == hwnd).unwrap_or(0);
                let j = if cmd == GW_HWNDNEXT { i.checked_add(1) } else { i.checked_sub(1) };
                j.and_then(|j| s.get(j).copied()).unwrap_or(0)
            }
            GW_OWNER => {
                if is_child(w) {
                    0
                } else {
                    w.parent
                }
            }
            GW_CHILD => siblings(u, Some(hwnd)).first().copied().unwrap_or(0),
            GW_ENABLEDPOPUP => siblings(u, None)
                .into_iter()
                .find(|h| u.wnds.get(h).is_some_and(|p| p.parent == hwnd && p.visible && p.style & controls_ws_disabled() == 0))
                .unwrap_or(0),
            _ => {
                teb::set_last_error(87);
                0
            }
        })
    });
    match r {
        Some(h) => h,
        None => {
            teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
            0
        }
    }
}
extern "win64" fn GetTopWindow(hwnd: usize) -> usize {
    ui(|u| {
        let s = if hwnd == 0 { siblings(u, None) } else { siblings(u, Some(hwnd)) };
        s.first().copied().unwrap_or(0)
    })
}
extern "win64" fn GetNextWindow(hwnd: usize, cmd: u32) -> usize {
    GetWindow(hwnd, cmd)
}

/// Ruft die Rückruffunktion (HWND, LPARAM) → BOOL für jedes Fenster auf, bis sie FALSE liefert.
fn enum_call(list: Vec<usize>, f: usize, lp: usize) -> i32 {
    for h in list {
        // Fenster kann in einem früheren Rückruf zerstört worden sein
        if !ui(|u| u.wnds.contains_key(&h)) {
            continue;
        }
        // SAFETY: WNDENUMPROC des Programms
        if unsafe { crate::wow::call_app(f, &[h, lp]) } as u32 == 0 {
            return 0;
        }
    }
    1
}
extern "win64" fn EnumWindows(f: usize, lp: usize) -> i32 {
    let list = ui(|u| siblings(u, None));
    enum_call(list, f, lp);
    1
}
/// Es gibt nur einen Desktop, also dieselben Fenster wie EnumWindows
extern "win64" fn EnumDesktopWindows(_desktop: usize, f: usize, lp: usize) -> i32 {
    EnumWindows(f, lp)
}
extern "win64" fn EnumChildWindows(parent: usize, f: usize, lp: usize) -> i32 {
    let list = ui(|u| {
        let mut v = Vec::new();
        if parent == 0 {
            for t in siblings(u, None) {
                v.push(t);
                descendants(u, t, &mut v);
            }
        } else {
            descendants(u, parent, &mut v);
        }
        v
    });
    enum_call(list, f, lp);
    1
}
extern "win64" fn EnumThreadWindows(thread: u32, f: usize, lp: usize) -> i32 {
    let list = ui(|u| siblings(u, None).into_iter().filter(|h| u.wnds[h].tid == thread).collect::<Vec<_>>());
    if list.is_empty() {
        return 0;
    }
    enum_call(list, f, lp);
    1
}

/// Wie ShowWindow, wartet aber nicht auf den Thread eines fremden Fensters
extern "win64" fn ShowWindowAsync(hwnd: usize, cmd: i32) -> i32 {
    match ui(|u| u.wnds.get(&hwnd).map(|w| (w.tid, w.visible))) {
        None => {
            teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
            0
        }
        Some((t, _)) if t == tid() => frame::show_command(hwnd, cmd) as i32,
        Some((_, visible)) => {
            crate::win::sync::spawn_app_thread(move || {
                frame::show_command(hwnd, cmd);
            });
            visible as i32
        }
    }
}
/// Fenster und Nachrichten stehen in Nocta jedem Thread von Anfang an offen, umwandeln muss man keinen
extern "win64" fn IsGUIThread(_convert: i32) -> i32 {
    1
}
unsafe extern "win64" fn GetWindowThreadProcessId(hwnd: usize, pid: *mut u32) -> u32 {
    match ui(|u| u.wnds.get(&hwnd).map(|w| w.tid)) {
        Some(t) => {
            if !pid.is_null() {
                *pid = libc::getpid() as u32;
            }
            t
        }
        None => match super::ipc::foreign_slot(hwnd).and_then(|n| super::ipc::info(n, hwnd)) {
            // Fenster eines anderen nocta-pe-Prozesses
            Some((p, t)) => {
                if !pid.is_null() {
                    *pid = p;
                }
                t
            }
            None => {
                teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
                0
            }
        },
    }
}

/// Klassen, die über RegisterClass(Ex)A angelegt wurden (Fenster dieser Klassen sind ANSI).
pub(super) static ANSI_CLASSES: Mutex<Option<HashSet<u16>>> = Mutex::new(None);
pub(super) fn mark_ansi(atom: u16) {
    if atom != 0 {
        ANSI_CLASSES.lock().unwrap().get_or_insert_with(HashSet::new).insert(atom);
    }
}
extern "win64" fn IsWindowUnicode(hwnd: usize) -> i32 {
    let Some(atom) = ui(|u| u.wnds.get(&hwnd).map(|w| w.class_atom)) else { return 0 };
    (!ANSI_CLASSES.lock().unwrap().as_ref().is_some_and(|s| s.contains(&atom))) as i32
}

extern "win64" fn IsChild(parent: usize, hwnd: usize) -> i32 {
    ui(|u| {
        let mut h = hwnd;
        while let Some(w) = u.wnds.get(&h) {
            if !is_child(w) {
                return false;
            }
            if w.parent == parent {
                return true;
            }
            h = w.parent;
        }
        false
    }) as i32
}
pub(crate) extern "win64" fn IsIconic(hwnd: usize) -> i32 {
    ui(|u| u.wnds.get(&hwnd).is_some_and(|w| w.style & WS_MINIMIZE != 0)) as i32
}
extern "win64" fn IsZoomed(hwnd: usize) -> i32 {
    ui(|u| u.wnds.get(&hwnd).is_some_and(|w| w.style & WS_MAXIMIZE != 0)) as i32
}

/// Klassenname bzw. Titel vergleichen (Klassen ohne Groß-/Kleinschreibung, Atom erlaubt)
unsafe fn find(parent: Option<usize>, after: usize, class: usize, title: usize, wide: bool) -> usize {
    let class = if class == 0 { None } else { Some(class_name(class, wide)) };
    let title = if title == 0 {
        None
    } else if wide {
        Some(str_w(title as *const u16))
    } else {
        Some(str_a(title as *const u8))
    };
    let local = ui(|u| {
        let list = siblings(u, parent);
        let start = if after == 0 { 0 } else { list.iter().position(|&h| h == after).map_or(list.len(), |i| i + 1) };
        list[start..].iter().copied().find(|h| {
            let w = &u.wnds[h];
            let class_ok = match &class {
                None => true,
                Some(Err(atom)) => w.class_atom == *atom,
                Some(Ok(name)) => u.classes.iter().any(|c| c.atom == w.class_atom && c.name == name.to_lowercase()),
            };
            class_ok && title.as_ref().is_none_or(|t| *t == w.title)
        })
    });
    // Oberste Fenster anderer nocta-pe-Prozesse (FindWindow über Prozessgrenzen)
    let found = local.or_else(|| if parent.is_none() && after == 0 { super::ipc::find(&class, &title) } else { None });
    found.unwrap_or_else(|| {
        teb::set_last_error(1400);
        0
    })
}
unsafe extern "win64" fn FindWindowW(class: usize, title: usize) -> usize {
    find(None, 0, class, title, true)
}
unsafe extern "win64" fn FindWindowA(class: usize, title: usize) -> usize {
    find(None, 0, class, title, false)
}
/// HWND_MESSAGE (-3): nur Nachrichtenfenster – solche führt nocta-pe als gewöhnliche Fenster.
unsafe extern "win64" fn FindWindowExW(parent: usize, after: usize, class: usize, title: usize) -> usize {
    find(if parent == 0 || parent as isize == -3 { None } else { Some(parent) }, after, class, title, true)
}
unsafe extern "win64" fn FindWindowExA(parent: usize, after: usize, class: usize, title: usize) -> usize {
    find(if parent == 0 || parent as isize == -3 { None } else { Some(parent) }, after, class, title, false)
}

// ---- Besitzer, Eltern, Aktivierung ---------------------------------------------------------

extern "win64" fn SetActiveWindow(hwnd: usize) -> usize {
    ui(|u| {
        if !u.wnds.get(&hwnd).is_some_and(|w| !is_child(w)) {
            return 0;
        }
        std::mem::replace(&mut u.active, hwnd)
    })
}
/// Zuletzt aktives Popup, das `hwnd` besitzt (ohne eigene Aktivierungsgeschichte: das aktive
/// Fenster, falls es zu `hwnd` gehört, sonst `hwnd` selbst).
extern "win64" fn GetLastActivePopup(hwnd: usize) -> usize {
    ui(|u| {
        let a = u.active;
        if a != 0 && a != hwnd && u.wnds.get(&a).is_some_and(|w| !is_child(w) && w.parent == hwnd) {
            a
        } else {
            hwnd
        }
    })
}
extern "win64" fn ShowOwnedPopups(hwnd: usize, show_: i32) -> i32 {
    let owned = ui(|u| {
        if !u.wnds.contains_key(&hwnd) {
            return None;
        }
        Some(siblings(u, None).into_iter().filter(|h| u.wnds[h].parent == hwnd && u.wnds[h].style & WS_POPUP != 0).collect::<Vec<_>>())
    });
    let Some(owned) = owned else {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    for h in owned {
        show(h, show_ != 0);
    }
    1
}
pub(super) extern "win64" fn SetParent(hwnd: usize, parent: usize) -> usize {
    let r = ui(|u| {
        if parent != 0 && !u.wnds.contains_key(&parent) {
            return None;
        }
        let w = u.wnds.get_mut(&hwnd)?;
        let old = w.parent;
        w.parent = parent;
        if parent == 0 {
            w.style &= !WS_CHILD;
        }
        Some(old)
    });
    match r {
        Some(old) => {
            // SAFETY: kein Rechteck (ganzer Client-Bereich)
            unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
            old
        }
        None => {
            teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
            0
        }
    }
}

// ---- Platzierung, Neuzeichnen ------------------------------------------------------------------

#[repr(C)]
struct WindowPlacement {
    length: u32,
    flags: u32,
    show_cmd: u32,
    min: [i32; 2],
    max: [i32; 2],
    normal: Rect,
}
unsafe extern "win64" fn GetWindowPlacement(hwnd: usize, p: *mut WindowPlacement) -> i32 {
    let mut r = Rect { l: 0, t: 0, r: 0, b: 0 };
    if p.is_null() || GetWindowRect(hwnd, &mut r) == 0 {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let st = ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.style));
    // Kindfenster: rcNormalPosition in Client-Koordinaten des Elternfensters
    let (ox, oy) = ui(|u| u.wnds.get(&hwnd).filter(|w| w.style & WS_CHILD != 0).map_or((0, 0), |w| client_origin(u, w.parent)));
    r = Rect { l: r.l - ox, t: r.t - oy, r: r.r - ox, b: r.b - oy };
    let p = &mut *p;
    p.flags = 0;
    // Maximiert zählt hier die Größe davor
    if let Some((nw, nh)) =
        ui(|u| u.wnds.get(&hwnd).filter(|w| w.style & WS_MAXIMIZE != 0).and_then(|w| w.normal.map(|n| (n.0 - w.cw, n.1 - w.ch))))
    {
        r.r += nw;
        r.b += nh;
    }
    // SW_SHOWMINIMIZED 2, SW_SHOWMAXIMIZED 3, SW_SHOWNORMAL 1
    p.show_cmd = if st & WS_MINIMIZE != 0 {
        2
    } else if st & WS_MAXIMIZE != 0 {
        3
    } else {
        1
    };
    p.min = [-1, -1];
    p.max = [-1, -1];
    p.normal = r;
    1
}
unsafe extern "win64" fn SetWindowPlacement(hwnd: usize, p: *const WindowPlacement) -> i32 {
    if p.is_null() || IsWindow(hwnd) == 0 {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let p = &*p;
    let n = p.normal;
    MoveWindow(hwnd, n.l, n.t, n.r - n.l, n.b - n.t, 1);
    ShowWindow(hwnd, p.show_cmd as i32);
    1
}

unsafe extern "win64" fn RedrawWindow(hwnd: usize, r: *const Rect, _rgn: usize, flags: u32) -> i32 {
    const RDW_INVALIDATE: u32 = 1;
    const RDW_INTERNALPAINT: u32 = 2;
    const RDW_ERASE: u32 = 4;
    const RDW_VALIDATE: u32 = 8;
    const RDW_NOINTERNALPAINT: u32 = 0x10;
    const RDW_ALLCHILDREN: u32 = 0x80;
    const RDW_UPDATENOW: u32 = 0x100;
    const RDW_ERASENOW: u32 = 0x200;
    let hwnd = if hwnd == 0 { GetDesktopWindow() } else { hwnd };
    let mut targets = vec![hwnd];
    if flags & RDW_ALLCHILDREN != 0 {
        ui(|u| descendants(u, hwnd, &mut targets));
    }
    for (i, &h) in targets.iter().enumerate() {
        let rr = if i == 0 { r } else { std::ptr::null() };
        if flags & RDW_INVALIDATE != 0 {
            InvalidateRect(h, rr, (flags & RDW_ERASE != 0) as i32);
        } else if flags & RDW_VALIDATE != 0 {
            ValidateRect(h, rr);
        }
        // WM_PAINT ohne ungültigen Bereich: so bestellen winit und Spiele das nächste Bild
        if flags & (RDW_INTERNALPAINT | RDW_NOINTERNALPAINT) != 0 {
            ui(|u| {
                if let Some(w) = u.wnds.get_mut(&h) {
                    w.internal_paint = flags & RDW_INTERNALPAINT != 0;
                }
            });
            super::wake();
        }
    }
    if flags & (RDW_UPDATENOW | RDW_ERASENOW) != 0 {
        for &h in &targets {
            if flags & RDW_UPDATENOW != 0 && ui(|u| u.wnds.get_mut(&h).is_some_and(|w| w.visible && std::mem::take(&mut w.internal_paint)))
            {
                super::send_paint(h, 0, 0);
            }
            UpdateWindow(h);
        }
    }
    1
}
unsafe extern "win64" fn GetUpdateRect(hwnd: usize, r: *mut Rect, _erase: i32) -> i32 {
    let inv = ui(|u| u.wnds.get(&hwnd).map(|w| w.invalid));
    let Some(inv) = inv else { return 0 };
    let (l, t, rr, b) = inv.unwrap_or((0, 0, 0, 0));
    if !r.is_null() {
        *r = Rect { l, t, r: rr, b };
    }
    inv.is_some_and(|(l, t, r, b)| l < r && t < b) as i32
}

/// GetUpdateRgn: ungültiger Bereich als Region (Client-Koordinaten). nocta-pe führt ihn als ein
/// Rechteck. bErase: steht das Löschen des Hintergrunds noch aus, wird WM_ERASEBKGND geschickt.
extern "win64" fn GetUpdateRgn(hwnd: usize, rgn: usize, erase: i32) -> i32 {
    let Some((inv, pending)) = ui(|u| u.wnds.get(&hwnd).map(|w| (w.invalid, w.erase))) else { return 0 };
    let inv = inv.filter(|&(l, t, r, b)| l < r && t < b);
    let k = crate::win::gdi32::region_set_rect(rgn, inv);
    if erase != 0 && pending && inv.is_some() {
        let dc = crate::win::gdi32::api::get_dc(hwnd);
        if send(hwnd, WM_ERASEBKGND, dc, 0) != 0 {
            ui(|u| u.wnds.get_mut(&hwnd).map(|w| w.erase = false));
        }
        crate::win::gdi32::api::release_dc(hwnd, dc);
    }
    k
}

// ---- Nachrichten -----------------------------------------------------------------------------

/// SendNotifyMessage: im eigenen Thread wie SendMessage, sonst einreihen ohne zu warten.
extern "win64" fn SendNotifyMessageW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> i32 {
    if hwnd as isize == -1 {
        // HWND_BROADCAST: alle Top-Level-Fenster
        let list = ui(|u| siblings(u, None));
        for h in list {
            SendNotifyMessageW(h, msg, wp, lp);
        }
        return 1;
    }
    match ui(|u| u.wnds.get(&hwnd).map(|w| w.tid)) {
        // Fenster eines anderen Prozesses: wie bei einem anderen Thread ohne Warten zustellen
        None if super::ipc::foreign_slot(hwnd).is_some() => post(hwnd, msg, wp, lp) as i32,
        None => {
            teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
            0
        }
        Some(t) if t == tid() => {
            send_checked(hwnd, msg, wp, lp, true);
            1
        }
        Some(_) => post(hwnd, msg, wp, lp) as i32,
    }
}
extern "win64" fn SendNotifyMessageA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> i32 {
    controls::with_charset(false, || SendNotifyMessageW(hwnd, msg, wp, lp))
}
/// ReplyMessage: nocta-pe stellt eine thread-übergreifend gesendete Nachricht erst nach der
/// Rückkehr der Fensterprozedur zu; ein vorzeitiges Antworten gibt es nicht. FALSE heißt laut
/// Dokumentation „keine Nachricht eines anderen Threads in Bearbeitung“ – der Absender wartet
/// dann wie gewohnt bis zum Ende.
extern "win64" fn ReplyMessage(_r: isize) -> i32 {
    0
}
/// Zusatzinformation der Eingabe (z. B. Kennung für Stift/Touch) – Wayland liefert keine.
/// Größe des Häkchens: Breite unten, Höhe oben (SM_CXMENUCHECK, SM_CYMENUCHECK)
extern "win64" fn GetMenuCheckMarkDimensions() -> i32 {
    super::GetSystemMetrics(71) & 0xffff | super::GetSystemMetrics(72) << 16
}
extern "win64" fn GetMessageExtraInfo() -> isize {
    0
}

/// Der Zeiger lässt sich unter Wayland nicht durch Programme versetzen.
extern "win64" fn SetCursorPos(_x: i32, _y: i32) -> i32 {
    teb::set_last_error(5); // ERROR_ACCESS_DENIED
    0
}

/// Bereich, in dem sich der Zeiger bewegen darf: immer alle Bildschirme (siehe `ClipCursor`).
unsafe extern "win64" fn GetClipCursor(out: *mut Rect) -> i32 {
    if out.is_null() {
        teb::set_last_error(998); // ERROR_NOACCESS
        return 0;
    }
    let (x, y, w, h) = super::virtual_screen();
    out.write_unaligned(Rect { l: x, t: y, r: x + w, b: y + h });
    1
}
/// Freigeben (NULL) gelingt immer. Einsperren kann ein Wayland-Fenster den Zeiger nur über
/// pointer-constraints, das fehlt noch (KI-PE-052) und wird deshalb ehrlich abgelehnt.
extern "win64" fn ClipCursor(rect: usize) -> i32 {
    if rect == 0 {
        return 1;
    }
    teb::set_last_error(5); // ERROR_ACCESS_DENIED
    0
}

/// WaitForInputIdle: Kindprozesse laufen als eigene Linux-Prozesse; ihren Eingabezustand sehen
/// wir nicht. Wie bei Windows für Prozesse ohne Nachrichtenschlange kehrt der Aufruf sofort zurück.
extern "win64" fn WaitForInputIdle(_process: usize, _ms: u32) -> u32 {
    0
}

/// Fenster unter einem Punkt in „Bildschirm“-Koordinaten (siehe `client_origin`)
fn window_at(u: &Ui, top: usize, x: i32, y: i32) -> usize {
    let mut best = top;
    loop {
        let next = siblings(u, Some(best)).into_iter().find(|c| {
            let w = &u.wnds[c];
            let (ox, oy) = client_origin(u, *c);
            w.visible && x >= ox && y >= oy && x < ox + w.cw && y < oy + w.ch
        });
        match next {
            Some(c) => best = c,
            None => return best,
        }
    }
}
extern "win64" fn WindowFromPoint(pt: u64) -> usize {
    let (x, y) = point(pt);
    ui(|u| {
        if let Some(p) = popups::at(u, x, y) {
            return window_at(u, p, x, y);
        }
        let top = if u.active != 0 { u.active } else { siblings(u, None).into_iter().find(|h| u.wnds[h].visible).unwrap_or(0) };
        if top == 0 {
            return 0;
        }
        let w = &u.wnds[&top];
        if x < 0 || y < 0 || x >= w.cw || y >= w.ch {
            return 0;
        }
        window_at(u, top, x, y)
    })
}
extern "win64" fn WindowFromPhysicalPoint(pt: u64) -> usize {
    WindowFromPoint(pt) // gleiche Koordinaten, siehe GetPhysicalCursorPos
}
/// ChildWindowFromPoint: Punkt in Client-Koordinaten von `parent`, nur direkte Kinder.
extern "win64" fn ChildWindowFromPoint(parent: usize, pt: u64) -> usize {
    let (x, y) = point(pt);
    ui(|u| {
        let Some(p) = u.wnds.get(&parent) else { return 0 };
        if x < 0 || y < 0 || x >= p.cw || y >= p.ch {
            return 0;
        }
        siblings(u, Some(parent))
            .into_iter()
            .find(|c| {
                let w = &u.wnds[c];
                x >= w.x && y >= w.y && x < w.x + w.cw && y < w.y + w.ch
            })
            .unwrap_or(parent)
    })
}

static CURSOR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x50);
pub(super) fn set_cursor(c: usize) -> usize {
    CURSOR.swap(c, std::sync::atomic::Ordering::Relaxed)
}
pub(super) fn cursor() -> usize {
    CURSOR.load(std::sync::atomic::Ordering::Relaxed)
}
pub(super) fn cursor_shown() -> bool {
    CURSOR_COUNT.load(std::sync::atomic::Ordering::Relaxed) >= 0
}
extern "win64" fn GetCursor() -> usize {
    CURSOR.load(std::sync::atomic::Ordering::Relaxed)
}

unsafe extern "win64" fn RegisterClipboardFormatW(s: usize) -> u32 {
    super::super::sysmisc::register_message(s, true)
}
unsafe extern "win64" fn RegisterClipboardFormatA(s: usize) -> u32 {
    super::super::sysmisc::register_message(s, false)
}

/// Name eines selbst angemeldeten Formats; die festen (unter 0xC000) haben keinen
unsafe extern "win64" fn GetClipboardFormatNameW(format: u32, out: *mut u16, size: i32) -> i32 {
    match u16::try_from(format) {
        Ok(f @ 0xC000..) => super::super::sysmisc::GlobalGetAtomNameW(f, out, size) as i32,
        _ => {
            crate::teb::set_last_error(87); // ERROR_INVALID_PARAMETER
            0
        }
    }
}

// ---- TrackMouseEvent ---------------------------------------------------------------------------

#[repr(C)]
struct TrackMouseEventS {
    size: u32,
    flags: u32,
    hwnd: usize,
    hover: u32,
}
const TME_HOVER: u32 = 1;
const TME_LEAVE: u32 = 2;
const TME_NONCLIENT: u32 = 0x10;
const TME_QUERY: u32 = 0x4000_0000;
const TME_CANCEL: u32 = 0x8000_0000;

const WM_MOUSEHOVER: u32 = 0x02A1;
const WM_NCMOUSEHOVER: u32 = 0x02A0;
/// Wartezeit, wenn das Programm keine nennt (SPI_GETMOUSEHOVERTIME)
const HOVER_MS: u32 = 400;
/// So weit darf der Zeiger wandern und ruht trotzdem (Rechteck von 4×4 Punkten, SPI_GETMOUSEHOVERWIDTH)
const HOVER_REACH: i32 = 2;

/// Verfolgung bis zum Ruhen des Zeigers
#[derive(Clone, Copy)]
pub(super) struct Hover {
    hwnd: usize,
    nc: bool,
    at: (i32, i32),
    wait: u32,
    pub(super) until: Instant,
}

/// Der Zeiger hat sich über `hwnd` bewegt: Die Wartezeit beginnt neu, in einem anderen Fenster endet die Verfolgung
pub(super) fn hover_moved(u: &mut Ui, me: u32, hwnd: usize, nc: bool) {
    let at = u.pointer;
    let Some(h) = u.track_hover.get_mut(&me) else { return };
    if (h.hwnd, h.nc) != (hwnd, nc) {
        u.track_hover.remove(&me);
    } else if (at.0 - h.at.0).abs() > HOVER_REACH || (at.1 - h.at.1).abs() > HOVER_REACH {
        h.at = at;
        h.until = Instant::now() + Duration::from_millis(h.wait as u64);
    }
}

/// Fälliges WM_MOUSEHOVER. Danach ist die Verfolgung wie unter Windows zu Ende.
pub(super) fn hover_due(u: &mut Ui, me: u32, remove: bool) -> Option<Msg> {
    let h = *u.track_hover.get(&me)?;
    if !u.wnds.contains_key(&h.hwnd) {
        u.track_hover.remove(&me);
        return None;
    }
    if h.until > Instant::now() {
        return None;
    }
    if remove {
        u.track_hover.remove(&me);
    }
    let pt = u.pointer;
    let (message, wparam, origin) = if h.nc {
        (WM_NCMOUSEHOVER, 2, (0, 0)) // HTCAPTION
    } else {
        (WM_MOUSEHOVER, key_state(u), client_origin(u, h.hwnd))
    };
    Some(Msg { hwnd: h.hwnd, message, wparam, lparam: mk_lparam(pt.0 - origin.0, pt.1 - origin.1), time: now_ms(), pt, mods: 0 })
}

/// Zeiger liegt jetzt über `h` (None: hat alle Fenster verlassen). Wie unter Windows bekommt
/// das verfolgte Fenster dann genau ein WM_MOUSELEAVE, danach endet die Verfolgung.
pub(super) fn pointer_over(u: &mut Ui, h: Option<usize>) {
    let left: Vec<(u32, (usize, bool))> = u.track_leave.iter().filter(|(_, (w, _))| Some(*w) != h).map(|(t, w)| (*t, *w)).collect();
    u.track_hover.retain(|_, t| Some(t.hwnd) == h);
    for (t, (w, nc)) in left {
        u.track_leave.remove(&t);
        enqueue(u, w, frame::leave_message(nc), 0, 0);
    }
}

unsafe extern "win64" fn TrackMouseEvent(t: *mut TrackMouseEventS) -> i32 {
    // 32-Bit-Programme: cbSize, dwFlags, hwndTrack, dwHoverTime – je 4 Byte
    let (flags, hwnd, hover) = if crate::wow::active() {
        let p = t as *const u32;
        (*p.add(1), *p.add(2) as usize, *p.add(3))
    } else {
        ((*t).flags, (*t).hwnd, (*t).hover)
    };
    let me = tid();
    if flags & TME_QUERY != 0 {
        let (leave, hovering) = ui(|u| (u.track_leave.get(&me).copied(), u.track_hover.get(&me).copied()));
        let cur = leave.or(hovering.map(|h| (h.hwnd, h.nc)));
        let kinds = if leave.is_some() { TME_LEAVE } else { 0 } | if hovering.is_some() { TME_HOVER } else { 0 };
        let wait = hovering.map_or(0, |h| h.wait);
        if crate::wow::active() {
            let p = t as *mut u32;
            *p.add(1) = cur.map_or(0, |(_, nc)| kinds | if nc { TME_NONCLIENT } else { 0 });
            *p.add(2) = cur.map_or(0, |(h, _)| h) as u32;
            *p.add(3) = wait;
        } else {
            (*t).flags = cur.map_or(0, |(_, nc)| kinds | if nc { TME_NONCLIENT } else { 0 });
            (*t).hwnd = cur.map_or(0, |(h, _)| h);
            (*t).hover = wait;
        }
        return 1;
    }
    if IsWindow(hwnd) == 0 {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    if flags & TME_CANCEL != 0 {
        if flags & TME_HOVER != 0 {
            ui(|u| u.track_hover.retain(|_, w| w.hwnd != hwnd));
        }
        if flags & TME_LEAVE != 0 {
            ui(|u| u.track_leave.retain(|_, w| w.0 != hwnd));
        }
        return 1;
    }
    let nc = flags & TME_NONCLIENT != 0;
    if flags & TME_HOVER != 0 {
        let wait = if matches!(hover, 0 | u32::MAX) { HOVER_MS } else { hover };
        let until = Instant::now() + Duration::from_millis(wait as u64);
        ui(|u| {
            // Ohne Zeiger über einem unserer Fenster gibt es nichts, was ruhen könnte
            if u.pointer_surface != 0 {
                let at = u.pointer;
                u.track_hover.insert(me, Hover { hwnd, nc, at, wait, until });
            }
        });
    }
    if flags & TME_LEAVE != 0 {
        let over = ui(|u| {
            if u.pointer_surface == 0 {
                return false;
            }
            u.track_leave.insert(me, (hwnd, nc));
            true
        });
        if !over {
            // Zeiger ist schon außerhalb: Windows schickt sofort WM_MOUSELEAVE
            post(hwnd, frame::leave_message(nc), 0, 0);
        }
    }
    1
}

// ---- Weitere Fensterverwaltung (Notepad++) -----------------------------------------------------

/// GetAncestor: GA_PARENT (1) liefert für Top-Level-Fenster das Desktop-Fenster, GA_ROOT (2)
/// das oberste Elternfenster, GA_ROOTOWNER (3) zusätzlich die Besitzerkette hinauf.
extern "win64" fn GetAncestor(hwnd: usize, flags: u32) -> usize {
    ui(|u| {
        let Some(w) = u.wnds.get(&hwnd) else { return 0 };
        let root = |mut h: usize| {
            while let Some(w) = u.wnds.get(&h) {
                if !is_child(w) || !u.wnds.contains_key(&w.parent) {
                    break;
                }
                h = w.parent;
            }
            h
        };
        match flags {
            1 => {
                if is_child(w) {
                    w.parent
                } else {
                    super::GetDesktopWindow()
                }
            }
            2 => root(hwnd),
            3 => {
                let mut h = root(hwnd);
                let mut guard = 0;
                while let Some(o) = u.wnds.get(&h).map(|w| w.parent).filter(|o| *o != 0 && u.wnds.contains_key(o)) {
                    h = root(o);
                    guard += 1;
                    if guard > 64 {
                        break;
                    }
                }
                h
            }
            _ => 0,
        }
    })
}

/// nocta-pe führt keine Z-Reihenfolge (siehe Kopf der Datei) und Wayland lässt Programme
/// ihre Fenster nicht selbst nach vorn holen: gültige Fenster werden bestätigt, sonst Fehler.
extern "win64" fn BringWindowToTop(hwnd: usize) -> i32 {
    if super::is_window(hwnd) {
        ui(|u| super::set_z(u, hwnd, 0));
        super::flush_window(hwnd);
        1
    } else {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        0
    }
}

static LOCKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// LockWindowUpdate: höchstens ein gesperrtes Fenster (Doku). Beim Entsperren wird es neu
/// gezeichnet. Zeichnen während der Sperre wird nicht unterdrückt – das ändert nur, wie oft
/// gezeichnet wird, nicht das Ergebnis.
unsafe extern "win64" fn LockWindowUpdate(hwnd: usize) -> i32 {
    use std::sync::atomic::Ordering::SeqCst;
    if hwnd == 0 {
        let old = LOCKED.swap(0, SeqCst);
        if old != 0 && super::is_window(old) {
            RedrawWindow(old, std::ptr::null(), 0, 0x1 | 0x4 | 0x80); // RDW_INVALIDATE|ERASE|ALLCHILDREN
        }
        return 1;
    }
    if !super::is_window(hwnd) {
        return 0;
    }
    if LOCKED.compare_exchange(0, hwnd, SeqCst, SeqCst).is_ok() {
        1
    } else {
        0
    }
}

/// ChildWindowFromPointEx mit CWP_SKIPINVISIBLE (1), CWP_SKIPDISABLED (2),
/// CWP_SKIPTRANSPARENT (4, WS_EX_TRANSPARENT).
extern "win64" fn ChildWindowFromPointEx(parent: usize, pt: u64, flags: u32) -> usize {
    let (x, y) = point(pt);
    ui(|u| {
        let Some(p) = u.wnds.get(&parent) else { return 0 };
        if x < 0 || y < 0 || x >= p.cw || y >= p.ch {
            return 0;
        }
        siblings(u, Some(parent))
            .into_iter()
            .find(|c| {
                let w = &u.wnds[c];
                if flags & 1 != 0 && !w.visible
                    || flags & 2 != 0 && w.style & controls_ws_disabled() != 0
                    || flags & 4 != 0 && w.exstyle & 0x20 != 0
                {
                    return false;
                }
                x >= w.x && y >= w.y && x < w.x + w.cw && y < w.y + w.ch
            })
            .unwrap_or(parent)
    })
}

// DeferWindowPos: Änderungen sammeln und bei EndDeferWindowPos der Reihe nach anwenden.
type DeferList = Vec<(usize, usize, i32, i32, i32, i32, u32)>;
static DEFER: std::sync::Mutex<Vec<(usize, DeferList)>> = std::sync::Mutex::new(Vec::new());
static DEFER_NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0xD0F0);

extern "win64" fn BeginDeferWindowPos(n: i32) -> usize {
    if n < 0 {
        teb::set_last_error(87);
        return 0;
    }
    let h = DEFER_NEXT.fetch_add(4, std::sync::atomic::Ordering::Relaxed);
    DEFER.lock().unwrap().push((h, Vec::with_capacity(n as usize)));
    h
}
#[allow(clippy::too_many_arguments)]
extern "win64" fn DeferWindowPos(h: usize, hwnd: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> usize {
    if !super::is_window(hwnd) {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    }
    let mut d = DEFER.lock().unwrap();
    let Some((_, list)) = d.iter_mut().find(|(k, _)| *k == h) else {
        teb::set_last_error(1405); // ERROR_INVALID_DWP_HANDLE
        return 0;
    };
    // Ein Fenster nur einmal je Liste: spätere Angaben ersetzen frühere
    list.retain(|e| e.0 != hwnd);
    list.push((hwnd, after, x, y, cx, cy, flags));
    h
}
extern "win64" fn EndDeferWindowPos(h: usize) -> i32 {
    let list = {
        let mut d = DEFER.lock().unwrap();
        let Some(i) = d.iter().position(|(k, _)| *k == h) else {
            teb::set_last_error(1405); // ERROR_INVALID_DWP_HANDLE
            return 0;
        };
        d.remove(i).1
    };
    let mut ok = 1;
    for (hwnd, after, x, y, cx, cy, flags) in list {
        if super::SetWindowPos(hwnd, after, x, y, cx, cy, flags) == 0 {
            ok = 0;
        }
    }
    ok
}

/// User Interface Privilege Isolation gibt es unter nocta-pe nicht: jede Nachricht kommt an.
/// CHANGEFILTERSTRUCT.ExtStatus = MSGFLTINFO_NONE.
unsafe extern "win64" fn ChangeWindowMessageFilterEx(hwnd: usize, _msg: u32, action: u32, p: *mut u32) -> i32 {
    if !super::is_window(hwnd) || !(0..=2).contains(&action) {
        teb::set_last_error(87);
        return 0;
    }
    if !p.is_null() {
        *p.add(1) = 0;
    }
    1
}
extern "win64" fn ChangeWindowMessageFilter(_msg: u32, flag: u32) -> i32 {
    (flag == 1 || flag == 2) as i32
}

/// Ohne Bedienungshilfen-Schnittstelle (MSAA/UI Automation, KI-PE-024) gibt es keine Empfänger;
/// die Meldung hat laut Doku keinen Rückgabewert.
extern "win64" fn NotifyWinEvent(_event: u32, _hwnd: usize, _obj: i32, _child: i32) {}

/// FlashWindowEx: Rückgabe wie dokumentiert (war das Fenster aktiv?). Das Aufblinken selbst
/// zeigt die Nocta-Shell noch nicht an (KI-PE-024).
unsafe extern "win64" fn FlashWindowEx(p: *const u8) -> i32 {
    if p.is_null() {
        return 0;
    }
    let hwnd = crate::wow::get_ptr(p.add(crate::wow::ptr_size()));
    ui(|u| (u.active == hwnd && hwnd != 0) as i32)
}
extern "win64" fn FlashWindow(hwnd: usize, _invert: i32) -> i32 {
    ui(|u| (u.active == hwnd && hwnd != 0) as i32)
}

static CURSOR_COUNT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
/// ShowCursor führt den Anzeigezähler wie Windows; das Ausblenden des Zeigers unter Wayland
/// fehlt noch (KI-PE-024).
extern "win64" fn ShowCursor(show: i32) -> i32 {
    let d = if show != 0 { 1 } else { -1 };
    CURSOR_COUNT.fetch_add(d, std::sync::atomic::Ordering::Relaxed) + d
}

fn wchar(c: u16) -> Option<char> {
    char::from_u32(c as u32)
}
/// Hilfe im alten Format (.hlp): Windows selbst liefert den Betrachter seit Vista nicht mehr mit.
/// HELP_QUIT (Programme melden sich beim Beenden ab) gelingt, alles andere schlägt ehrlich fehl.
extern "win64" fn WinHelpW(_hwnd: usize, file: *const u16, command: u32, _data: usize) -> i32 {
    const HELP_QUIT: u32 = 2;
    if command != HELP_QUIT {
        // SAFETY: Zeichenkette des Programms oder NULL
        eprintln!("nocta-pe: WinHelp: Hilfe im alten Format wird nicht angezeigt: {}", unsafe { str_w(file) });
    }
    (command == HELP_QUIT) as i32
}
extern "win64" fn WinHelpA(hwnd: usize, file: *const u8, command: u32, data: usize) -> i32 {
    // SAFETY: Zeichenkette des Programms oder NULL
    let w: Vec<u16> = unsafe { str_a(file) }.encode_utf16().chain([0]).collect();
    WinHelpW(hwnd, w.as_ptr(), command, data)
}
extern "win64" fn IsCharAlphaW(c: u16) -> i32 {
    wchar(c).is_some_and(|c| c.is_alphabetic()) as i32
}
extern "win64" fn IsCharAlphaNumericW(c: u16) -> i32 {
    wchar(c).is_some_and(|c| c.is_alphanumeric()) as i32
}
extern "win64" fn IsCharLowerW(c: u16) -> i32 {
    wchar(c).is_some_and(|c| c.is_lowercase()) as i32
}
extern "win64" fn IsCharUpperW(c: u16) -> i32 {
    wchar(c).is_some_and(|c| c.is_uppercase()) as i32
}

pub(super) fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        GetUpdateRgn,
        GetAncestor,
        BringWindowToTop,
        LockWindowUpdate,
        ChildWindowFromPointEx,
        BeginDeferWindowPos,
        DeferWindowPos,
        EndDeferWindowPos,
        ChangeWindowMessageFilterEx,
        ChangeWindowMessageFilter,
        NotifyWinEvent,
        FlashWindowEx,
        FlashWindow,
        ShowCursor,
        WinHelpW,
        WinHelpA,
        IsCharAlphaW,
        IsCharAlphaNumericW,
        IsCharLowerW,
        IsCharUpperW,
        SetRect,
        SetRectEmpty,
        CopyRect,
        OffsetRect,
        InflateRect,
        IsRectEmpty,
        EqualRect,
        IntersectRect,
        SubtractRect,
        UnionRect,
        PtInRect,
        SetPropW,
        SetPropA,
        GetPropW,
        GetPropA,
        RemovePropW,
        RemovePropA,
        GetWindow,
        GetTopWindow,
        GetNextWindow,
        EnumWindows,
        EnumDesktopWindows,
        EnumChildWindows,
        EnumThreadWindows,
        GetWindowThreadProcessId,
        IsGUIThread,
        ShowWindowAsync,
        IsWindowUnicode,
        IsChild,
        IsIconic,
        IsZoomed,
        FindWindowW,
        FindWindowA,
        FindWindowExW,
        FindWindowExA,
        SetActiveWindow,
        GetLastActivePopup,
        ShowOwnedPopups,
        SetParent,
        GetWindowPlacement,
        SetWindowPlacement,
        RedrawWindow,
        GetUpdateRect,
        SendNotifyMessageW,
        SendNotifyMessageA,
        ReplyMessage,
        GetMessageExtraInfo,
        GetMenuCheckMarkDimensions,
        SetCursorPos,
        GetClipCursor,
        ClipCursor,
        WaitForInputIdle,
        WindowFromPoint,
        WindowFromPhysicalPoint,
        ChildWindowFromPoint,
        GetCursor,
        TrackMouseEvent,
        RegisterClipboardFormatW,
        GetClipboardFormatNameW,
        RegisterClipboardFormatA,
    ];
    v.push(("GetComboBoxInfo", super::lists::GetComboBoxInfo as *const () as usize));
    v
}
