#![allow(non_snake_case)]
//! user32: Abfragen zu Eingabe, Anzeige und Energie sowie Dienste, die Nocta Programmen nicht
//! gibt (globale Tastenkürzel, künstliche Eingaben, weitere Desktops, Ereignis-Hooks).
//!
//! Quellen: Microsoft-Dokumentation der einzelnen Funktionen. Was fehlt, meldet den dafür
//! vorgesehenen Fehler (KI-PE-057).

use super::{tid, ui, wndmisc, Instant};
use crate::{teb, wow};

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_WINDOW_HANDLE: u32 = 1400;
const ERROR_INVALID_HOOK_HANDLE: u32 = 1404;
const ERROR_HOTKEY_NOT_REGISTERED: u32 = 1419;

fn fail(e: u32) -> i32 {
    teb::set_last_error(e);
    0
}

// ---- Warteschlange -------------------------------------------------------------------------------

/// Art einer eingereihten Nachricht (QS_*)
fn kind(message: u32) -> u32 {
    match message {
        0x100..=0x109 => 0x1,                            // QS_KEY
        0x200 | 0xA0 => 0x2,                             // QS_MOUSEMOVE
        0x201..=0x20E | 0xA1..=0xAD => 0x4,              // QS_MOUSEBUTTON
        0xFF => 0x400,                                   // QS_RAWINPUT
        0x240 | 0x241 | 0x245..=0x247 | 0x24E => 0x1000, // QS_POINTER
        _ => 0x8 | 0x100,                                // QS_POSTMESSAGE, QS_ALLPOSTMESSAGE
    }
}
/// Oben: was gerade wartet. Unten: was seit dem letzten Aufruf dazukam; das merkt sich Nocta
/// nicht je Nachricht und nennt auch hier alles Wartende.
extern "win64" fn GetQueueStatus(mask: u32) -> u32 {
    // Neue Ereignisse des Compositors einreihen, nichts entnehmen
    super::try_get(0, u32::MAX, u32::MAX, false);
    let me = tid();
    let waiting = ui(|u| {
        let mut f = u.queues.get(&me).map_or(0, |q| q.iter().fold(0, |f, m| f | kind(m.message)));
        if u.quit.contains_key(&me) {
            f |= 0x8 | 0x100;
        }
        if u.sent.get(&me).is_some_and(|q| !q.is_empty()) {
            f |= 0x40; // QS_SENDMESSAGE
        }
        if u.wnds.values().any(|w| w.tid == me && w.visible && (w.invalid.is_some() || w.internal_paint)) {
            f |= 0x20; // QS_PAINT
        }
        let now = Instant::now();
        if u.timers.iter().any(|t| t.tid == me && t.next <= now) {
            f |= 0x10; // QS_TIMER
        }
        f
    }) & mask;
    waiting << 16 | waiting
}

// ---- Zeiger und Eingabe ----------------------------------------------------------------------------

/// CURSORINFO { cbSize, flags, hCursor, Lage }
unsafe extern "win64" fn GetCursorInfo(out: *mut u8) -> i32 {
    let ps = wow::ptr_size();
    let size = 16 + ps;
    if out.is_null() || (out as *const u32).read_unaligned() as usize != size {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let cursor = wndmisc::cursor();
    (out.add(4) as *mut u32).write_unaligned((cursor != 0 && wndmisc::cursor_shown()) as u32); // CURSOR_SHOWING
    wow::put_ptr(out.add(8), cursor);
    let (x, y) = ui(|u| u.pointer);
    (out.add(8 + ps) as *mut [i32; 2]).write_unaligned([x, y]);
    1
}
/// LASTINPUTINFO: Ein Wayland-Programm erfährt nur eigene Eingaben, nicht die des ganzen Systems
extern "win64" fn GetLastInputInfo(_info: usize) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
/// Künstliche Eingaben für andere Fenster lässt Nocta nicht zu: 0 Ereignisse eingefügt
extern "win64" fn SendInput(_n: u32, _inputs: usize, _size: i32) -> u32 {
    fail(ERROR_ACCESS_DENIED) as u32
}
extern "win64" fn SetKeyboardState(_keys: usize) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
/// Globale Tastenkürzel vergibt Nocta selbst (Einstellungen, D-085)
extern "win64" fn RegisterHotKey(_hwnd: usize, _id: i32, _mods: u32, _vk: u32) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn UnregisterHotKey(_hwnd: usize, _id: i32) -> i32 {
    fail(ERROR_HOTKEY_NOT_REGISTERED)
}
/// Rohe Eingaben fehlen (KI-PE-052): -1 heißt Fehler
extern "win64" fn GetRawInputData(_raw: usize, _cmd: u32, _data: usize, _size: usize, _header: u32) -> u32 {
    fail(ERROR_INVALID_HANDLE);
    u32::MAX
}
extern "win64" fn GetRawInputDeviceInfoW(_device: usize, _cmd: u32, _data: usize, _size: usize) -> u32 {
    fail(ERROR_INVALID_HANDLE);
    u32::MAX
}
unsafe extern "win64" fn GetRawInputDeviceList(_list: usize, n: *mut u32, _size: u32) -> u32 {
    if n.is_null() {
        fail(ERROR_INVALID_PARAMETER);
        return u32::MAX;
    }
    n.write_unaligned(0);
    0
}
extern "win64" fn GetRawInputDeviceInfoA(_device: usize, _cmd: u32, _data: usize, _size: usize) -> u32 {
    fail(ERROR_INVALID_HANDLE);
    u32::MAX
}
/// Es wartet nie eine rohe Eingabe: benötigter Platz 0, 0 Einträge
unsafe extern "win64" fn GetRawInputBuffer(_data: usize, size: *mut u32, _header: u32) -> u32 {
    if size.is_null() {
        fail(ERROR_INVALID_PARAMETER);
        return u32::MAX;
    }
    size.write_unaligned(0);
    0
}
extern "win64" fn DefRawInputProc(_input: usize, _n: i32, _header: u32) -> isize {
    -1
}
/// Stift und Finger kommen als Mausnachrichten an; Zeigergeräte gibt es deshalb keine
unsafe extern "win64" fn GetPointerDevices(n: *mut u32, _devices: usize) -> i32 {
    if n.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    n.write_unaligned(0);
    1
}
extern "win64" fn GetPointerDevice(_device: usize, _out: usize) -> i32 {
    fail(ERROR_INVALID_PARAMETER)
}
extern "win64" fn RegisterPointerDeviceNotifications(_hwnd: usize, _range: i32) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn GetPointerType(_id: u32, _out: usize) -> i32 {
    fail(ERROR_INVALID_PARAMETER)
}
extern "win64" fn GetPointerInfo(_id: u32, _out: usize) -> i32 {
    fail(ERROR_INVALID_PARAMETER)
}
/// Künstliche Berührungen fehlen wie künstliche Tasten (SendInput)
extern "win64" fn InitializeTouchInjection(_max: u32, _mode: u32) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn InjectTouchInput(_n: u32, _contacts: usize) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn GetPointerPenInfo(_id: u32, _out: usize) -> i32 {
    fail(ERROR_INVALID_PARAMETER)
}
extern "win64" fn GetPointerPenInfoHistory(_id: u32, _count: usize, _out: usize) -> i32 {
    fail(ERROR_INVALID_PARAMETER)
}
/// Berührungen kommen bisher als Mausereignisse an, WM_TOUCH gibt es nicht (KI-PE-057)
extern "win64" fn RegisterTouchWindow(_hwnd: usize, _flags: u32) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn RegisterTouchHitTestingWindow(_hwnd: usize, _value: u32) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
/// Ob sich der Bildschirm von selbst dreht, entscheidet Nocta; Programme erfahren AR_NOT_SUPPORTED.
unsafe extern "win64" fn GetAutoRotationState(out: *mut u32) -> i32 {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    out.write_unaligned(0x20);
    1
}
/// INPUT_MESSAGE_SOURCE: Gerät und Herkunft der zuletzt abgeholten Nachricht. Berührungen und Stift
/// kommen als Maus an, und eingespielte Eingaben gibt es nicht: Alles stammt von einem Gerät.
unsafe extern "win64" fn GetCurrentInputMessageSource(out: *mut [u32; 2]) -> i32 {
    const KEYBOARD: u32 = 1; // IMDT_*
    const MOUSE: u32 = 2;
    const HARDWARE: u32 = 1; // IMO_HARDWARE
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    out.write_unaligned(match ui(|u| u.msg_kind) {
        0x100..=0x109 => [KEYBOARD, HARDWARE],
        0x200..=0x20E | 0xA0..=0xAD => [MOUSE, HARDWARE],
        _ => [0, 0],
    });
    1
}
/// Zu welchem Bildschirm ein Fenster gehört, bestimmt allein seine Lage
extern "win64" fn InheritWindowMonitor(_hwnd: usize, _from: usize) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn GetTouchInputInfo(_h: usize, _count: u32, _out: usize, _size: i32) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
/// Den Zeiger des Systems bestimmt der Nutzer
extern "win64" fn SetSystemCursor(_cursor: usize, _id: u32) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn CloseTouchInputHandle(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}

// ---- Fenster -----------------------------------------------------------------------------------------

fn exists(hwnd: usize) -> bool {
    ui(|u| u.wnds.contains_key(&hwnd))
}
/// WINDOWINFO (60 Bytes): Rahmen, Client-Bereich, Stile, Randbreiten und Klasse
unsafe extern "win64" fn GetWindowInfo(hwnd: usize, out: *mut u8) -> i32 {
    if out.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let Some((style, ex, atom)) = ui(|u| u.wnds.get(&hwnd).map(|w| (w.style, w.exstyle, w.class_atom))) else {
        return fail(ERROR_INVALID_WINDOW_HANDLE);
    };
    let zero = || super::Rect { l: 0, t: 0, r: 0, b: 0 };
    let (mut outer, mut client) = (zero(), zero());
    super::GetWindowRect(hwnd, &mut outer);
    super::GetClientRect(hwnd, &mut client);
    let mut at = [0i32; 2];
    super::ClientToScreen(hwnd, &mut at);
    let (border_x, border_y) = ((at[0] - outer.l).max(0), (outer.b - at[1] - client.b).max(0));
    let active = super::GetForegroundWindow() == hwnd;
    let fields = [
        outer.l,
        outer.t,
        outer.r,
        outer.b,
        at[0],
        at[1],
        at[0] + client.r,
        at[1] + client.b,
        style as i32,
        ex as i32,
        active as i32, // WS_ACTIVECAPTION
        border_x,
        border_y,
        // atomWindowType und wCreatorVersion (Windows 10)
        (atom as u32 | 0x0A00 << 16) as i32,
    ];
    (out.add(4) as *mut [i32; 14]).write_unaligned(fields);
    1
}
extern "win64" fn GetClassWord(hwnd: usize, idx: i32) -> u16 {
    super::class_long_api(hwnd, idx, 2, None) as u16
}
/// Die Oberfläche von Nocta ist kein Windows-Fenster
extern "win64" fn GetShellWindow() -> usize {
    0
}
/// Fokus und Tastenzustand gelten bei Nocta ohnehin für alle Threads des Programms
extern "win64" fn AttachThreadInput(from: u32, to: u32, _attach: i32) -> i32 {
    // SAFETY: Signal 0 prüft nur, ob es den Thread in diesem Prozess gibt
    let own = |t: u32| unsafe { libc::syscall(libc::SYS_tgkill, libc::getpid(), t as libc::c_int, 0) == 0 };
    if from != to && own(from) && own(to) {
        1
    } else {
        fail(ERROR_INVALID_PARAMETER)
    }
}
/// Welches Fenster vorn ist, entscheidet der Compositor
extern "win64" fn AllowSetForegroundWindow(_pid: u32) -> i32 {
    fail(ERROR_ACCESS_DENIED)
}
extern "win64" fn IsWindowArranged(_hwnd: usize) -> i32 {
    0
}
/// Jedes Fenster darf in Bildschirmfotos erscheinen (WDA_NONE), anderes ist nicht umgesetzt
unsafe extern "win64" fn GetWindowDisplayAffinity(hwnd: usize, out: *mut u32) -> i32 {
    if out.is_null() || !exists(hwnd) {
        return fail(ERROR_INVALID_WINDOW_HANDLE);
    }
    out.write_unaligned(0);
    1
}
extern "win64" fn SetWindowDisplayAffinity(hwnd: usize, affinity: u32) -> i32 {
    match (exists(hwnd), affinity) {
        (false, _) => fail(ERROR_INVALID_WINDOW_HANDLE),
        (true, 0) => 1,
        _ => fail(ERROR_NOT_SUPPORTED),
    }
}
/// Fenster in freier Form gibt es nicht: ERROR heißt „keine Region gesetzt“
extern "win64" fn GetWindowRgn(_hwnd: usize, _rgn: usize) -> i32 {
    0
}
extern "win64" fn GetWindowRgnBox(_hwnd: usize, _rect: usize) -> i32 {
    0 // ERROR: Das Fenster hat keine eigene Form
}
/// Nur das Zurücknehmen der Region (0) gelingt
extern "win64" fn SetWindowRgn(hwnd: usize, rgn: usize, _redraw: i32) -> i32 {
    match (exists(hwnd), rgn) {
        (false, _) => fail(ERROR_INVALID_WINDOW_HANDLE),
        (true, 0) => 1,
        _ => fail(ERROR_NOT_SUPPORTED),
    }
}
extern "win64" fn PrintWindow(_hwnd: usize, _hdc: usize, _flags: u32) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
/// Anzahl der GDI- (0) und USER-Objekte (1); Buch geführt wird nur über Fenster
extern "win64" fn GetGuiResources(_process: usize, kind: u32) -> u32 {
    if kind == 1 {
        ui(|u| u.wnds.len() as u32)
    } else {
        fail(ERROR_NOT_SUPPORTED) as u32
    }
}

// ---- Desktops, Ereignis-Hooks, Energie -----------------------------------------------------------------

extern "win64" fn CreateDesktopW(_name: usize, _dev: usize, _mode: usize, _flags: u32, _access: u32, _sa: usize) -> usize {
    fail(ERROR_ACCESS_DENIED) as usize
}
extern "win64" fn CreateWindowStationW(_name: usize, _flags: u32, _access: u32, _sa: usize) -> usize {
    fail(ERROR_ACCESS_DENIED) as usize
}
extern "win64" fn SetProcessWindowStation(_h: usize) -> i32 {
    fail(ERROR_ACCESS_DENIED)
}
/// Ereignisse anderer Programme beobachten geht unter Wayland nicht
extern "win64" fn SetWinEventHook(_min: u32, _max: u32, _module: usize, _f: usize, _pid: u32, _tid: u32, _flags: u32) -> usize {
    fail(ERROR_NOT_SUPPORTED) as usize
}
/// Es gibt keine Haken für Ereignisse (SetWinEventHook scheitert), also hört auch niemand zu.
extern "win64" fn IsWinEventHookInstalled(_event: u32) -> i32 {
    0
}
extern "win64" fn UnhookWinEvent(_h: usize) -> i32 {
    fail(ERROR_INVALID_HOOK_HANDLE)
}
/// Herunterfahren aufhalten können Programme in Nocta nicht
extern "win64" fn ShutdownBlockReasonCreate(_hwnd: usize, _reason: usize) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
extern "win64" fn ShutdownBlockReasonDestroy(_hwnd: usize) -> i32 {
    fail(ERROR_NOT_SUPPORTED)
}
/// Bescheid über Ruhezustand und Akku bekommen Windows-Programme noch nicht
extern "win64" fn RegisterSuspendResumeNotification(_h: usize, _flags: u32) -> usize {
    fail(ERROR_NOT_SUPPORTED) as usize
}
extern "win64" fn UnregisterSuspendResumeNotification(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}
extern "win64" fn RegisterPowerSettingNotification(_h: usize, _guid: usize, _flags: u32) -> usize {
    fail(ERROR_NOT_SUPPORTED) as usize
}
extern "win64" fn UnregisterPowerSettingNotification(_h: usize) -> i32 {
    fail(ERROR_INVALID_HANDLE)
}

/// Titelleisten zeichnet der Compositor und skaliert sie immer mit (DESIGN.md); das Gewünschte gilt
/// also von Anfang an.
extern "win64" fn EnableNonClientDpiScaling(_hwnd: usize) -> i32 {
    1
}

pub fn exports() -> crate::win::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        GetQueueStatus,
        EnableNonClientDpiScaling,
        GetCursorInfo,
        GetLastInputInfo,
        SendInput,
        SetKeyboardState,
        RegisterHotKey,
        UnregisterHotKey,
        GetRawInputData,
        GetRawInputDeviceInfoW,
        GetRawInputDeviceList,
        DefRawInputProc,
        GetPointerDevices,
        GetPointerDevice,
        RegisterPointerDeviceNotifications,
        GetPointerType,
        GetPointerPenInfo,
        CloseTouchInputHandle,
        GetPointerPenInfoHistory,
        RegisterTouchWindow,
        RegisterTouchHitTestingWindow,
        GetAutoRotationState,
        GetCurrentInputMessageSource,
        InheritWindowMonitor,
        GetTouchInputInfo,
        SetSystemCursor,
        GetRawInputDeviceInfoA,
        GetRawInputBuffer,
        GetPointerInfo,
        InitializeTouchInjection,
        InjectTouchInput,
        GetWindowInfo,
        GetClassWord,
        GetShellWindow,
        AttachThreadInput,
        ShutdownBlockReasonCreate,
        ShutdownBlockReasonDestroy,
        AllowSetForegroundWindow,
        IsWindowArranged,
        GetWindowDisplayAffinity,
        SetWindowDisplayAffinity,
        GetWindowRgn,
        GetWindowRgnBox,
        SetWindowRgn,
        PrintWindow,
        GetGuiResources,
        CreateDesktopW,
        CreateWindowStationW,
        SetProcessWindowStation,
        SetWinEventHook,
        UnhookWinEvent,
        IsWinEventHookInstalled,
        RegisterSuspendResumeNotification,
        UnregisterSuspendResumeNotification,
        RegisterPowerSettingNotification,
        UnregisterPowerSettingNotification,
    ]
}
