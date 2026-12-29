#![allow(non_snake_case, clippy::too_many_arguments)]
//! user32 (W6): Fensterklassen, Fenster, Nachrichtenschleife, Eingabe, Zeichnen-Rahmen.
//!
//! Top-Level-Fenster werden zu Wayland-Fenstern (wl.rs) mit Nocta-Chrom vom Compositor; der
//! Client-Bereich ist ein eigener Pixelpuffer (0x00RRGGBB wie ein Windows-DIB), in den gdi32
//! zeichnet. Kindfenster haben eigene Puffer und werden beim Anzeigen in den Puffer des
//! Top-Level-Fensters kopiert. Jede Nachricht gehört zur Warteschlange des Threads, der das
//! Fenster erzeugt hat. Fensterprozeduren laufen nie unter einer Sperre.
//!
//! Fensterkoordinaten: Da der Compositor Rahmen und Titelleiste zeichnet, ist die Fenstergröße
//! aus CreateWindow die Außengröße; der Client-Bereich ist um die Windows-Standardmaße
//! (AdjustWindowRect) kleiner – so bleibt die Rechnung der Programme stimmig.

mod caret;
mod clipboard;
mod comboex;
mod commctl;
mod comwait;
mod controls;
mod dialogs;
mod filedlg;
mod filedlgcom;
mod folderdlg;
mod frame;
pub(super) use comwait::CoWaitForMultipleHandles;
pub use filedlg::comdlg32_exports;
pub use filedlgcom::create as file_dialog_create;
pub(crate) use filedlgcom::item_for as shell_item;
pub use filedlgcom::shell32_exports as shellitem_exports;
pub use folderdlg::shell32_exports as folderdlg_exports;
pub use taskdlg::comctl32_exports as taskdlg_exports;
mod header;
mod hooks;
mod ipc;
pub(super) use ipc::dir as runtime_dir;
mod lists;
mod listview;
mod mdi;
mod menus;
mod nm;

/// Farben der eingebauten Steuerelemente für andere Module (Systemsymbole in sysicons.rs):
/// Akzent, Text, Rahmen, Fläche (0xRRGGBB)
pub(crate) const UI_COLORS: [u32; 4] = [controls::ACCENT, controls::TEXT, controls::BORDER, controls::FACE];
mod popups;
mod queries;
mod rebar;
mod richedit;
mod scroll;
mod statusbar;
mod subclass;
mod syslink;
mod tabctl;
mod taskdlg;
mod toolbar;
mod tooltip;
mod trackbar;
mod updown;
pub(crate) use statusbar::{CreateStatusWindowA, CreateStatusWindowW};
pub use subclass::exports as subclass_exports;
pub(crate) use toolbar::CreateToolbarEx;
mod treeview;
pub mod webview;
mod wndmisc;
pub(crate) use wndmisc::IsIconic;
mod wow32;
pub(crate) use wow32::override32;

use super::wl::{self, Event, Wl};
use super::ExportTable;
use crate::teb;
pub(super) use controls::MessageBoxW;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ---- Konstanten (WinUser.h) -----------------------------------------------------------------

pub const WM_NULL: u32 = 0x0000;
pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_MOVE: u32 = 0x0003;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_ACTIVATE: u32 = 0x0006;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_SETTEXT: u32 = 0x000C;
pub const WM_GETTEXT: u32 = 0x000D;
pub const WM_GETTEXTLENGTH: u32 = 0x000E;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_PRINT: u32 = 0x0317;
pub const WM_PRINTCLIENT: u32 = 0x0318;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_QUIT: u32 = 0x0012;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_SHOWWINDOW: u32 = 0x0018;
pub const WM_SETCURSOR: u32 = 0x0020;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_NCCREATE: u32 = 0x0081;
const WM_NCCALCSIZE: u32 = 0x0083;
pub const WM_NCDESTROY: u32 = 0x0082;
const WM_CHANGEUISTATE: u32 = 0x0127;
const WM_UPDATEUISTATE: u32 = 0x0128;
const WM_QUERYUISTATE: u32 = 0x0129;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_SYSCHAR: u32 = 0x0106;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_SYSCOMMAND: u32 = 0x0112;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_USER: u32 = 0x0400;
pub const WM_CONTEXTMENU: u32 = 0x007B;
const CS_DBLCLKS: u32 = 0x0008;

const SC_CLOSE: usize = 0xF060;
const VK_MENU: usize = 0x12;
const VK_F4: usize = 0x73;
const VK_F10: usize = 0x79;

const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
/// Kleinste Größe eines Wayland-Fensters
const MIN_SIZE: (u32, u32) = (120, 80);
const WS_THICKFRAME: u32 = 0x0004_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_POPUP: u32 = 0x8000_0000;

const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;

const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;
pub(super) const GWLP_WNDPROC: i32 = -4;
const GWLP_HINSTANCE: i32 = -6;
const GWLP_HWNDPARENT: i32 = -8;
const GWLP_ID: i32 = -12;
const GWLP_USERDATA: i32 = -21;

const PM_REMOVE: u32 = 1;

const MK_LBUTTON: usize = 1;
const MK_RBUTTON: usize = 2;
const MK_SHIFT: usize = 4;
const MK_CONTROL: usize = 8;
const MK_MBUTTON: usize = 0x10;

// Windows-10-Standardmaße (96 dpi) für Rahmen und Titelleiste
const SM_CXFRAME_TOTAL: i32 = 8;
const SM_CYCAPTION: i32 = 23;

const ERROR_INVALID_WINDOW_HANDLE: u32 = 1400;
const ERROR_CANNOT_FIND_WND_CLASS: u32 = 1407;
const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;

// ---- Datenstrukturen -----------------------------------------------------------------------

#[derive(Clone)]
#[allow(dead_code)] // Stil/Instanz/Cursor werden für GetClassInfo/GetClassLong vorgehalten
pub struct Class {
    name: String, // klein geschrieben
    atom: u16,
    wndproc: usize,
    style: u32,
    wnd_extra: i32,
    /// Zusatzspeicher (cbClsExtra), gemeinsam für alle Fenster der Klasse
    extra: Vec<u8>,
    instance: usize,
    background: usize,
    cursor: usize,
    icon: usize,
}

pub struct Wnd {
    class_atom: u16,
    /// UISF_HIDEFOCUS, UISF_HIDEACCEL (WM_QUERYUISTATE)
    ui_state: u32,
    pub wndproc: usize,
    pub title: String,
    pub style: u32,
    pub exstyle: u32,
    pub parent: usize,
    pub id: usize,
    pub instance: usize,
    /// Position des Fensters (Top-Level: Außenrahmen auf dem Bildschirm, Kind: im Client des Elternfensters)
    pub x: i32,
    pub y: i32,
    /// Client-Größe
    pub cw: i32,
    pub ch: i32,
    pub tid: u32,
    pub userdata: isize,
    pub extra: Vec<u8>,
    pub visible: bool,
    pub buf: Vec<u32>,
    /// Ungültiger Bereich (l, t, r, b) und ob der Hintergrund gelöscht werden muss
    pub invalid: Option<(i32, i32, i32, i32)>,
    /// RedrawWindow(RDW_INTERNALPAINT): WM_PAINT schicken, auch wenn nichts ungültig ist
    pub internal_paint: bool,
    /// BeginPaint/ValidateRect kam seit dem letzten WM_PAINT. Was danach ungültig wurde, gehört
    /// schon zum nächsten Bild und darf nicht verworfen werden.
    pub painted: bool,
    pub erase: bool,
    pub background: usize,
    toplevel: Option<popups::Shell>,
    surface: u32,
    mapped: bool,
    /// Fläche des Grafiktreibers (Vulkan) über der Clientfläche
    gpu: Option<wl::GpuSurface>,
    /// Menüleiste (nur Top-Level): Menü, gezeichnete Pixel, Bereiche der Einträge
    pub menu: usize,
    bar: Vec<u32>,
    bar_items: Vec<(i32, i32)>,
    bar_w: i32,
    bar_dirty: bool,
    bar_hot: Option<usize>,
    /// Bildlaufleisten: 0 waagerecht, 1 senkrecht (WS_HSCROLL/WS_VSCROLL), 2 SCROLLBAR-Steuerelement
    pub sb: [scroll::Sb; 3],
    /// Z-Reihenfolge unter Geschwistern (kleiner = weiter oben). Neue Kindfenster kommen wie
    /// unter Windows nach unten, das zuerst erzeugte liegt also oben (Tab-Reihenfolge in Dialogen).
    pub z: i64,
    /// Breite der senkrechten und Höhe der waagerechten Fensterleiste, wie sie beim letzten
    /// WM_NCCALCSIZE vom Fenster abgezogen wurden (das Programm darf sie sich sparen)
    bars: (i32, i32),
    /// Ob je hineingezeichnet wurde. Vorher ist ein Kindfenster durchsichtig: unter Windows steht
    /// an seiner Stelle weiter, was das Elternfenster gezeichnet hat.
    drawn: bool,
    /// Durchsichtigkeit (WS_EX_LAYERED)
    layer: popups::Layer,
    /// Clientgröße vor dem Maximieren
    normal: Option<(i32, i32)>,
    /// Ein eigener Wunsch (Maximieren, Zurückholen) wartet auf das configure
    state_due: bool,
    /// Zeichnet das Programm seine Titelleiste selbst?
    title_bar: frame::Title,
}

#[derive(Clone, Copy, Debug)]
pub struct Msg {
    pub hwnd: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: (i32, i32),
    /// Umschalt/Strg/Alt beim Einreihen (Bit 0/1/2, Bit 7 = gültig). Windows führt den
    /// Tastenzustand pro Nachricht: GetKeyState liefert den Stand der zuletzt abgeholten.
    pub mods: u8,
}
/// Bit in `Msg::mods`: Taste von der Tastatur, ihr Ziel steht erst beim Abholen fest ([`aim_keys`])
const TYPED: u8 = 0x40;

#[repr(C)]
struct MSG {
    hwnd: usize,
    message: u32,
    _pad: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt_x: i32,
    pt_y: i32,
    private: u32,
}

struct Timer {
    hwnd: usize,
    id: usize,
    interval: Duration,
    next: Instant,
    proc_: usize,
    tid: u32,
}

#[derive(Default)]
struct Ui {
    classes: Vec<Class>,
    wnds: HashMap<usize, Wnd>,
    next_hwnd: usize,
    next_atom: u16,
    queues: HashMap<u32, VecDeque<Msg>>,
    quit: HashMap<u32, i32>,
    timers: Vec<Timer>,
    wl: Option<Wl>,
    wl_error: Option<String>,
    /// Zeigerposition (Client-Koordinaten des Top-Levels) und gedrückte Tasten
    pointer: (i32, i32),
    pointer_surface: u32,
    buttons: usize,
    shift: bool,
    ctrl: bool,
    alt: bool,
    /// Alt wurde ohne weitere Taste gedrückt (Loslassen öffnet das Menü)
    alt_alone: bool,
    /// Die letzte Eingabe kam von der Tastatur, nicht von der Maus (UIS_INITIALIZE)
    keys_last: bool,
    /// Letzter Mausklick für Doppelklicks: (Fenster, Taste, Bildschirm-x, -y, Zeitpunkt)
    last_click: Option<(usize, u32, f64, f64, std::time::Instant)>,
    /// Tastenzustand der zuletzt abgeholten Eingabe-Nachricht (siehe Msg::mods)
    msg_mods: u8,
    /// Zeigerposition und Zeit der zuletzt abgeholten Nachricht (GetMessagePos/GetMessageTime)
    msg_pos: (i32, i32),
    msg_time: u32,
    /// Nummer der zuletzt abgeholten Nachricht (GetCurrentInputMessageSource)
    msg_kind: u32,
    focus: usize,
    active: usize,
    capture: usize,
    /// Text zu WM_KEYDOWN-Nachrichten für TranslateMessage, je (Zeit, Taste, Fenster) in
    /// Reihenfolge – gleiche Taste mehrfach in derselben Millisekunde geht so nicht verloren
    pending_chars: HashMap<(u32, usize, u32), std::collections::VecDeque<String>>,
    /// Gedrückte bzw. gezogene Bildlaufleiste
    sb_drag: Option<scroll::Drag>,
    /// Thread-übergreifend gesendete Nachrichten, je Zielthread (SendMessage wartet auf Antwort)
    sent: HashMap<u32, VecDeque<Sent>>,
    /// TrackMouseEvent(TME_LEAVE): je Thread das Fenster, das WM_MOUSELEAVE erwartet
    /// (true: im Nicht-Client-Bereich, WM_NCMOUSELEAVE)
    track_leave: HashMap<u32, (usize, bool)>,
    /// TrackMouseEvent(TME_HOVER): je Thread das Fenster, das WM_MOUSEHOVER erwartet
    track_hover: HashMap<u32, wndmisc::Hover>,
    /// Eigene Titelleisten: letzter Klick
    frame: frame::Track,
    /// Fenster, deren Größe der Compositor geändert hat (und ob auch ihren Zustand)
    resized: Vec<(usize, bool)>,
    /// Flächen des Grafiktreibers, deren Fenster schon zu ist
    gpu_orphans: Vec<(usize, wl::GpuSurface)>,
}

/// Antwortfach für eine gesendete Nachricht: Ergebnis + Signal an den wartenden Absender.
type Reply = std::sync::Arc<(Mutex<Option<isize>>, std::sync::Condvar)>;

struct Sent {
    hwnd: usize,
    msg: u32,
    wp: usize,
    lp: isize,
    wide: bool,
    reply: Reply,
}

static UI: Mutex<Option<Ui>> = Mutex::new(None);

thread_local! {
    /// Bereich, den WM_ERASEBKGND aus BeginPaint löschen soll
    static ERASE_RECT: std::cell::Cell<Option<(i32, i32, i32, i32)>> = const { std::cell::Cell::new(None) };
}

fn ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
    let mut g = UI.lock().unwrap();
    let u = g.get_or_insert_with(|| {
        // next_hwnd = 0: der erste CreateWindow belegt den Prozessplatz für HWNDs (ipc.rs)
        let mut u = Ui { next_hwnd: 0, next_atom: 0xC000, ..Default::default() };
        // Eingebaute Steuerelemente (BUTTON, EDIT, STATIC) und interne Klassen
        for (name, atom, wndproc, wnd_extra) in controls::builtin_classes() {
            // CS_DBLCLKS für die eingebauten Klassen, die WM_LBUTTONDBLCLK auswerten
            let style = if matches!(name, "syslistview32" | "systreeview32" | "sysheader32") { CS_DBLCLKS } else { 0 };
            let extra = Vec::new();
            u.classes.push(Class {
                name: name.into(),
                atom,
                wndproc,
                style,
                wnd_extra,
                extra,
                instance: 0,
                background: 0,
                cursor: 0,
                icon: 0,
            });
        }
        u
    });
    f(u)
}

fn tid() -> u32 {
    super::sync::tid()
}

fn now_ms() -> u32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u32
}

/// eventfd zum Aufwecken eines in GetMessage wartenden Threads (PostMessage aus anderem Thread).
fn wake_fd() -> i32 {
    WAKER.with(|w| w.0)
}

/// Wecker (eventfd) eines Threads, der auf Nachrichten wartet. Jeder hat seinen eigenen: Einen
/// gemeinsamen könnte ein Thread leeren, bevor der gemeinte ihn gesehen hat.
struct Waker(i32);
static WAKERS: Mutex<Vec<i32>> = Mutex::new(Vec::new());
thread_local! {
    static WAKER: Waker = {
        // SAFETY: eventfd hat keine Vorbedingungen.
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        WAKERS.lock().unwrap().push(fd);
        Waker(fd)
    };
}
impl Drop for Waker {
    fn drop(&mut self) {
        WAKERS.lock().unwrap().retain(|f| *f != self.0);
        // SAFETY: eigener Deskriptor, ab hier nirgends mehr vermerkt
        unsafe { libc::close(self.0) };
    }
}
/// Alle Threads wecken, die auf Nachrichten warten; wen es nicht betrifft, wartet weiter
fn wake() {
    let one: u64 = 1;
    for fd in WAKERS.lock().unwrap().iter() {
        // SAFETY: 8 Bytes in ein offenes eventfd schreiben.
        unsafe { libc::write(*fd, &one as *const u64 as *const _, 8) };
    }
}
fn drain_wake() {
    let mut v: u64 = 0;
    // SAFETY: nicht blockierendes eventfd.
    unsafe { libc::read(wake_fd(), &mut v as *mut u64 as *mut _, 8) };
}

/// Threads, die gerade auf Nachrichten und Objekte zugleich warten
static OBJECT_WAITERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Von sync.rs: Ein Objekt wurde signalisiert
pub(super) fn objects_changed() {
    if OBJECT_WAITERS.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        wake();
    }
}

/// App-ID für den Compositor: Programmname ohne .exe
pub(crate) fn app_id() -> String {
    let exe = super::fs::EXE_PATH.lock().unwrap().clone();
    exe.and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase())).unwrap_or_else(|| "windows-programm".into())
}

fn ensure_wl(u: &mut Ui) -> bool {
    if u.wl.is_some() {
        return true;
    }
    if u.wl_error.is_some() {
        return false;
    }
    match Wl::connect() {
        Ok(w) => {
            u.wl = Some(w);
            true
        }
        Err(e) => {
            eprintln!("nocta-pe: Fenster können nicht angezeigt werden: {e}");
            u.wl_error = Some(e);
            false
        }
    }
}

// ---- Text -----------------------------------------------------------------------------------

unsafe fn str_a(p: *const u8) -> String {
    if p.is_null() {
        String::new()
    } else {
        String::from_utf8_lossy(super::cstr_bytes(p)).into_owned()
    }
}
unsafe fn str_w(p: *const u16) -> String {
    if p.is_null() {
        String::new()
    } else {
        String::from_utf16_lossy(std::slice::from_raw_parts(p, super::wstr_len(p)))
    }
}
/// Klassenname: Zeichenkette oder Atom (MAKEINTATOM, < 0x10000)
unsafe fn class_name(p: usize, wide: bool) -> Result<String, u16> {
    if p < 0x10000 {
        Err(p as u16)
    } else if wide {
        Ok(str_w(p as *const u16).to_lowercase())
    } else {
        Ok(str_a(p as *const u8).to_lowercase())
    }
}

// ---- Fensterklassen ---------------------------------------------------------------------------

#[repr(C)]
struct WndClassExA {
    size: u32,
    style: u32,
    wndproc: usize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu_name: usize,
    class_name: usize,
    icon_sm: usize,
}
#[repr(C)]
struct WndClassA {
    style: u32,
    wndproc: usize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu_name: usize,
    class_name: usize,
}

#[allow(clippy::too_many_arguments)]
fn register(
    name: String,
    wndproc: usize,
    style: u32,
    (cls_extra, wnd_extra): (i32, i32),
    instance: usize,
    background: usize,
    cursor: usize,
    icon: usize,
) -> u16 {
    ui(|u| {
        if u.classes.iter().any(|c| c.name == name) {
            teb::set_last_error(ERROR_CLASS_ALREADY_EXISTS);
            return 0;
        }
        let atom = u.next_atom;
        u.next_atom += 1;
        let extra = vec![0; cls_extra.max(0) as usize];
        u.classes.push(Class { name, atom, wndproc, style, wnd_extra, extra, instance, background, cursor, icon });
        atom
    })
}
unsafe extern "win64" fn RegisterClassExA(c: *const WndClassExA) -> u16 {
    let c = &*c;
    let atom = register(
        str_a(c.class_name as *const u8).to_lowercase(),
        c.wndproc,
        c.style,
        (c.cls_extra, c.wnd_extra),
        c.instance,
        c.background,
        c.cursor,
        c.icon,
    );
    if atom != 0 && c.menu_name != 0 {
        menus::set_class_menu(atom, super::rsrc::Id::from_a(c.menu_name));
    }
    wndmisc::mark_ansi(atom);
    atom
}
unsafe extern "win64" fn RegisterClassExW(c: *const WndClassExA) -> u16 {
    let c = &*c;
    let atom = register(
        str_w(c.class_name as *const u16).to_lowercase(),
        c.wndproc,
        c.style,
        (c.cls_extra, c.wnd_extra),
        c.instance,
        c.background,
        c.cursor,
        c.icon,
    );
    if atom != 0 && c.menu_name != 0 {
        menus::set_class_menu(atom, super::rsrc::Id::from_w(c.menu_name));
    }
    atom
}
unsafe extern "win64" fn RegisterClassA(c: *const WndClassA) -> u16 {
    let c = &*c;
    let atom = register(
        str_a(c.class_name as *const u8).to_lowercase(),
        c.wndproc,
        c.style,
        (c.cls_extra, c.wnd_extra),
        c.instance,
        c.background,
        c.cursor,
        c.icon,
    );
    if atom != 0 && c.menu_name != 0 {
        menus::set_class_menu(atom, super::rsrc::Id::from_a(c.menu_name));
    }
    wndmisc::mark_ansi(atom);
    atom
}
unsafe extern "win64" fn RegisterClassW(c: *const WndClassA) -> u16 {
    let c = &*c;
    let atom = register(
        str_w(c.class_name as *const u16).to_lowercase(),
        c.wndproc,
        c.style,
        (c.cls_extra, c.wnd_extra),
        c.instance,
        c.background,
        c.cursor,
        c.icon,
    );
    if atom != 0 && c.menu_name != 0 {
        menus::set_class_menu(atom, super::rsrc::Id::from_w(c.menu_name));
    }
    atom
}
unsafe extern "win64" fn UnregisterClassA(name: usize, _inst: usize) -> i32 {
    let key = class_name(name, false);
    ui(|u| {
        let n = u.classes.len();
        u.classes.retain(|c| match &key {
            Ok(s) => c.name != *s,
            Err(a) => c.atom != *a,
        });
        (u.classes.len() != n) as i32
    })
}
unsafe extern "win64" fn UnregisterClassW(name: usize, _inst: usize) -> i32 {
    let key = class_name(name, true);
    ui(|u| {
        let n = u.classes.len();
        u.classes.retain(|c| match &key {
            Ok(s) => c.name != *s,
            Err(a) => c.atom != *a,
        });
        (u.classes.len() != n) as i32
    })
}

// ---- Klasseninformationen ------------------------------------------------------------------

const ERROR_CLASS_DOES_NOT_EXIST: u32 = 1411;

fn find_class(key: &Result<String, u16>) -> Option<Class> {
    ui(|u| {
        u.classes
            .iter()
            .find(|c| match key {
                Ok(s) => c.name == *s,
                Err(a) => c.atom == *a,
            })
            .cloned()
    })
}

/// Füllt WNDCLASS(EX) (A- und W-Layout sind gleich groß); Rückgabe: Atom oder 0.
unsafe fn class_info(name: usize, wide: bool, out: *mut u8, ex: bool) -> usize {
    let key = class_name(name, wide);
    let Some(c) = find_class(&key) else {
        if std::env::var_os("NOCTA_PE_TRACE").is_some() {
            eprintln!("nocta-pe: GetClassInfo: Klasse {key:?} unbekannt");
        }
        teb::set_last_error(ERROR_CLASS_DOES_NOT_EXIST);
        return 0;
    };
    if out.is_null() {
        return c.atom as usize;
    }
    // WNDCLASSEX hat vorn cbSize, das genau die Fülllücke von WNDCLASS belegt: Nur `style` rückt
    // um vier Byte weiter, alle übrigen Felder stehen in beiden Strukturen an derselben Stelle.
    let base = out;
    *(base.add(if ex { 4 } else { 0 }) as *mut u32) = c.style;
    *(base.add(8) as *mut usize) = c.wndproc;
    *(base.add(16) as *mut i32) = c.extra.len() as i32;
    *(base.add(20) as *mut i32) = c.wnd_extra;
    *(base.add(24) as *mut usize) = c.instance;
    *(base.add(32) as *mut usize) = c.icon;
    *(base.add(40) as *mut usize) = c.cursor;
    *(base.add(48) as *mut usize) = c.background;
    *(base.add(56) as *mut usize) = 0; // Menüname: nicht gespeichert
    *(base.add(64) as *mut usize) = name;
    if ex {
        *(base.add(72) as *mut usize) = c.icon;
    }
    c.atom as usize
}
unsafe extern "win64" fn GetClassInfoA(_inst: usize, name: usize, out: *mut u8) -> i32 {
    (class_info(name, false, out, false) != 0) as i32
}
unsafe extern "win64" fn GetClassInfoW(_inst: usize, name: usize, out: *mut u8) -> i32 {
    (class_info(name, true, out, false) != 0) as i32
}
unsafe extern "win64" fn GetClassInfoExA(_inst: usize, name: usize, out: *mut u8) -> i32 {
    class_info(name, false, out, true) as i32
}
unsafe extern "win64" fn GetClassInfoExW(_inst: usize, name: usize, out: *mut u8) -> i32 {
    class_info(name, true, out, true) as i32
}

const GCLP_MENUNAME: i32 = -8;
const GCLP_HBRBACKGROUND: i32 = -10;
const GCLP_HCURSOR: i32 = -12;
const GCLP_HICON: i32 = -14;
const GCLP_HMODULE: i32 = -16;
const GCL_CBWNDEXTRA: i32 = -18;
const GCL_CBCLSEXTRA: i32 = -20;
const GCLP_WNDPROC: i32 = -24;
const GCL_STYLE: i32 = -26;
const GCW_ATOM: i32 = -32;
const GCLP_HICONSM: i32 = -34;

/// Liest oder ändert ein Feld der Klasse eines Fensters; `None` = unbekannter Index.
fn class_long(hwnd: usize, idx: i32, set: Option<usize>) -> Option<usize> {
    ui(|u| {
        let atom = u.wnds.get(&hwnd)?.class_atom;
        let c = u.classes.iter_mut().find(|c| c.atom == atom)?;
        let field: &mut usize = match idx {
            GCLP_HBRBACKGROUND => &mut c.background,
            GCLP_HCURSOR => &mut c.cursor,
            GCLP_HICON | GCLP_HICONSM => &mut c.icon,
            GCLP_WNDPROC => &mut c.wndproc,
            GCLP_HMODULE => &mut c.instance,
            GCL_STYLE => {
                let old = c.style as usize;
                if let Some(v) = set {
                    c.style = v as u32;
                }
                return Some(old);
            }
            GCW_ATOM | GCL_CBWNDEXTRA | GCL_CBCLSEXTRA | GCLP_MENUNAME if set.is_none() => {
                return Some(match idx {
                    GCW_ATOM => c.atom as usize,
                    GCL_CBWNDEXTRA => c.wnd_extra as usize,
                    GCL_CBCLSEXTRA => c.extra.len(),
                    _ => 0,
                })
            }
            _ => return None,
        };
        let old = *field;
        if let Some(v) = set {
            *field = v;
        }
        Some(old)
    })
}
/// `width` Bytes aus dem Zusatzspeicher der Klasse (Index = Versatz)
fn class_extra(hwnd: usize, at: usize, width: usize, set: Option<usize>) -> Option<usize> {
    ui(|u| {
        let atom = u.wnds.get(&hwnd)?.class_atom;
        let c = u.classes.iter_mut().find(|c| c.atom == atom)?;
        let field = c.extra.get_mut(at..at + width)?;
        let mut old = [0u8; 8];
        old[..width].copy_from_slice(field);
        if let Some(v) = set {
            field.copy_from_slice(&(v as u64).to_le_bytes()[..width]);
        }
        Some(u64::from_le_bytes(old) as usize)
    })
}
fn class_long_api(hwnd: usize, idx: i32, width: usize, set: Option<usize>) -> usize {
    let r = if idx >= 0 { class_extra(hwnd, idx as usize, width, set) } else { class_long(hwnd, idx, set) };
    match r {
        Some(v) => v,
        None => {
            teb::set_last_error(1413); // ERROR_INVALID_INDEX
            0
        }
    }
}
extern "win64" fn GetClassLongPtrW(hwnd: usize, idx: i32) -> usize {
    class_long_api(hwnd, idx, crate::wow::ptr_size(), None)
}
extern "win64" fn SetClassLongPtrW(hwnd: usize, idx: i32, v: usize) -> usize {
    class_long_api(hwnd, idx, crate::wow::ptr_size(), Some(v))
}
extern "win64" fn GetClassLongW(hwnd: usize, idx: i32) -> u32 {
    class_long_api(hwnd, idx, 4, None) as u32
}
extern "win64" fn SetClassLongW(hwnd: usize, idx: i32, v: i32) -> u32 {
    class_long_api(hwnd, idx, 4, Some(v as u32 as usize)) as u32
}
unsafe extern "win64" fn GetClassNameW(hwnd: usize, buf: *mut u16, max: i32) -> i32 {
    let Some(name) = ui(|u| {
        let atom = u.wnds.get(&hwnd)?.class_atom;
        u.classes.iter().find(|c| c.atom == atom).map(|c| c.name.clone())
    })
    .or_else(|| ipc::state(hwnd).map(|s| s.class)) else {
        teb::set_last_error(1400); // ERROR_INVALID_WINDOW_HANDLE
        return 0;
    };
    if buf.is_null() || max <= 0 {
        return 0;
    }
    let w: Vec<u16> = name.encode_utf16().take(max as usize - 1).collect();
    std::ptr::copy_nonoverlapping(w.as_ptr(), buf, w.len());
    *buf.add(w.len()) = 0;
    w.len() as i32
}
unsafe extern "win64" fn GetClassNameA(hwnd: usize, buf: *mut u8, max: i32) -> i32 {
    let mut w = vec![0u16; 257];
    let n = GetClassNameW(hwnd, w.as_mut_ptr(), 257);
    if n == 0 || buf.is_null() || max <= 0 {
        return 0;
    }
    let s = String::from_utf16_lossy(&w[..n as usize]);
    let b = &s.as_bytes()[..s.len().min(max as usize - 1)];
    std::ptr::copy_nonoverlapping(b.as_ptr(), buf, b.len());
    *buf.add(b.len()) = 0;
    b.len() as i32
}

// ---- Fensterprozedur aufrufen ----------------------------------------------------------------

/// SendMessage im selben Thread: Fensterprozedur direkt aufrufen (ohne Sperre).
pub fn send(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let Some(proc_) = ui(|u| u.wnds.get(&hwnd).map(|w| w.wndproc)) else {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    hooks::around_send(hwnd, msg, wp, lp, |hwnd, msg, wp, lp| {
        if proc_ == 0 {
            return def_window_proc(hwnd, msg, wp, lp, false);
        }
        wow32::call_proc(proc_, hwnd, msg, wp, lp)
    })
}

pub(crate) fn post(hwnd: usize, msg: u32, wp: usize, lp: isize) -> bool {
    let ok = ui(|u| {
        let t = if hwnd == 0 {
            tid()
        } else {
            match u.wnds.get(&hwnd) {
                Some(w) => w.tid,
                None => return false,
            }
        };
        let pt = u.pointer;
        u.queues.entry(t).or_default().push_back(Msg { hwnd, message: msg, wparam: wp, lparam: lp, time: now_ms(), pt, mods: 0 });
        true
    });
    if ok {
        wake();
    } else if let Some(n) = ipc::foreign_slot(hwnd) {
        // Fenster eines anderen nocta-pe-Prozesses
        if ipc::post(n, hwnd, msg, wp, lp) {
            return true;
        }
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
    } else {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
    }
    ok
}

// ---- Fenster anlegen -------------------------------------------------------------------------

#[repr(C)]
struct CreateStruct {
    params: usize,
    instance: usize,
    menu: usize,
    parent: usize,
    cy: i32,
    cx: i32,
    y: i32,
    x: i32,
    style: u32,
    _pad: u32,
    name: usize,
    class: usize,
    exstyle: u32,
}

fn frame_size(style: u32) -> (i32, i32, i32, i32) {
    // (links, oben, rechts, unten) wie AdjustWindowRect
    // Kindfenster zeichnen ihren Rand selbst (Steuerelemente); nur mit Titelleiste gibt es einen Rahmen
    if style & WS_CHILD != 0 && style & WS_CAPTION != WS_CAPTION {
        return (0, 0, 0, 0);
    }
    if style & WS_POPUP != 0 && style & (WS_CAPTION | WS_THICKFRAME | WS_BORDER) == 0 {
        return (0, 0, 0, 0);
    }
    let caption = if style & WS_CAPTION == WS_CAPTION { SM_CYCAPTION } else { 0 };
    (SM_CXFRAME_TOTAL, SM_CXFRAME_TOTAL + caption, SM_CXFRAME_TOTAL, SM_CXFRAME_TOTAL)
}

/// Rahmen wie frame_size, zusätzlich Bildlaufleisten rechts/unten (Außengröße ↔ Client-Größe).
/// AdjustWindowRect rechnet wie unter Windows ohne Leisten.
fn nc_size(style: u32, (vs, hs): (i32, i32)) -> (i32, i32, i32, i32) {
    let (l, t, r, b) = frame_size(style);
    (l, t, r + vs, b + hs)
}

unsafe fn create_window(
    exstyle: u32,
    class: Result<String, u16>,
    title: String,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: usize,
    menu: usize,
    instance: usize,
    param: usize,
    wide: bool,
    raw_class: usize,
    raw_title: usize,
) -> usize {
    let cls = ui(|u| {
        u.classes
            .iter()
            .find(|c| match &class {
                Ok(s) => c.name == *s,
                Err(a) => c.atom == *a,
            })
            .cloned()
    });
    let Some(cls) = cls else {
        let name = class.clone().unwrap_or_else(|a| format!("#{a}"));
        eprintln!("nocta-pe: Fensterklasse „{name}“ ist nicht registriert (eingebaute Steuerelemente fehlen noch, KI-PE-009)");
        teb::set_last_error(ERROR_CANNOT_FIND_WND_CLASS);
        return 0;
    };
    // COMBOBOX: WS_VSCROLL/WS_HSCROLL gelten der aufgeklappten Liste, nicht dem Feld selbst
    let style = if cls.atom == 0x85 { style & !(scroll::WS_VSCROLL | scroll::WS_HSCROLL) } else { style };
    let (fl, ft, fr, fb) = nc_size(style, scroll::nc_bars(style));
    // Top-Level: hMenu ist ein Menü (sonst das Klassenmenü); Kind: hMenu ist die Kennung
    let top_menu = if style & WS_CHILD == 0 {
        if menu != 0 {
            menu
        } else {
            menus::class_menu(cls.atom, instance)
        }
    } else {
        0
    };
    let bar_h = if top_menu != 0 { menus::MENU_H } else { 0 };
    // CW_USEDEFAULT bei Kindfenstern: Position und Größe 0 (laut CreateWindowEx-Doku)
    let child = style & WS_CHILD != 0;
    let (dw, dh, dx, dy) = if child { (0, 0, 0, 0) } else { (800, 600, 100, 100) };
    let (ow, oh) = (if w == CW_USEDEFAULT { dw } else { w }, if h == CW_USEDEFAULT || w == CW_USEDEFAULT { dh } else { h });
    let cw = (ow - fl - fr).max(0);
    let ch = (oh - ft - fb - bar_h).max(0);
    let (px, py) = (if x == CW_USEDEFAULT { dx } else { x }, if y == CW_USEDEFAULT || x == CW_USEDEFAULT { dy } else { y });
    let menu = if style & WS_CHILD == 0 { top_menu } else { menu };
    if ui(|u| u.next_hwnd == 0) {
        // Systemweit eindeutige HWNDs (Platz des Prozesses, ipc.rs) – außerhalb der Sperre belegen
        let first = ipc::first_hwnd();
        ui(|u| {
            if u.next_hwnd == 0 {
                u.next_hwnd = first;
            }
        });
    }
    let hwnd = ui(|u| {
        let h = u.next_hwnd;
        u.next_hwnd += 2;
        // Kindfenster übernehmen den Zustand des Elternfensters
        let ui_state = u.wnds.get(&parent).filter(|_| style & WS_CHILD != 0).map_or(0, |w| w.ui_state);
        u.wnds.insert(
            h,
            Wnd {
                class_atom: cls.atom,
                ui_state,
                wndproc: cls.wndproc,
                title: title.clone(),
                style: style & !WS_VISIBLE,
                exstyle,
                parent,
                id: menu,
                instance,
                x: px,
                y: py,
                cw,
                ch,
                tid: tid(),
                userdata: 0,
                extra: vec![0; cls.wnd_extra.max(0) as usize],
                visible: false,
                buf: vec![0xFFFFFF; (cw * ch) as usize],
                invalid: None,
                internal_paint: false,
                painted: false,
                erase: false,
                background: cls.background,
                toplevel: None,
                gpu: None,
                surface: 0,
                mapped: false,
                menu: if style & WS_CHILD == 0 { menu } else { 0 },
                bar: Vec::new(),
                bar_items: Vec::new(),
                bar_w: 0,
                bar_dirty: true,
                bar_hot: None,
                sb: Default::default(),
                z: h as i64,
                bars: scroll::nc_bars(style),
                drawn: false,
                layer: Default::default(),
                normal: None,
                title_bar: frame::Title::default(),
                state_due: false,
            },
        );
        h
    });
    let cs = CreateStruct {
        params: param,
        instance,
        menu,
        parent,
        cy: oh,
        cx: ow,
        y: py,
        x: px,
        style,
        _pad: 0,
        name: raw_title,
        class: raw_class,
        exstyle,
    };
    let lp = &cs as *const CreateStruct as isize;
    // Zeichensatz des Aufrufs (CreateWindowExA/W) gilt für die Erzeugungsnachrichten; eingebaute
    // Steuerelemente merken ihn sich z. B. für ihre WM_NOTIFY-Codes (A- oder W-Variante).
    if hooks::cbt_create(hwnd, lp) {
        if std::env::var_os("NOCTA_PE_TRACE").is_some() {
            eprintln!("nocta-pe: CreateWindowEx({}): CBT-Hook lehnt ab", cls.name);
        }
        ui(|u| u.wnds.remove(&hwnd));
        return 0;
    }
    if controls::with_charset(wide, || send(hwnd, WM_NCCREATE, 0, lp)) == 0 {
        if std::env::var_os("NOCTA_PE_TRACE").is_some() {
            eprintln!("nocta-pe: CreateWindowEx({}): WM_NCCREATE lehnt ab", cls.name);
        }
        destroy(hwnd);
        return 0;
    }
    let (cw, ch) = if style & (scroll::WS_VSCROLL | scroll::WS_HSCROLL) != 0 {
        calc_bars(hwnd, px, py, ow, oh);
        ui(|u| {
            u.wnds.get_mut(&hwnd).map(|w| {
                let (l, t, r, b) = nc_size(w.style, w.bars);
                let size = ((ow - l - r).max(0), (oh - t - b - bar_h).max(0));
                if size != (w.cw, w.ch) {
                    (w.cw, w.ch) = size;
                    w.buf = vec![0xFFFFFF; (size.0 * size.1) as usize];
                }
                size
            })
        })
        .unwrap_or((cw, ch))
    } else {
        (cw, ch)
    };
    if controls::with_charset(wide, || send(hwnd, WM_CREATE, 0, lp)) == -1 {
        if std::env::var_os("NOCTA_PE_TRACE").is_some() {
            eprintln!("nocta-pe: CreateWindowEx({}): WM_CREATE lehnt ab", cls.name);
        }
        destroy(hwnd);
        return 0;
    }
    if std::env::var_os("NOCTA_PE_TRACE").is_some() {
        eprintln!("nocta-pe: CreateWindowEx({}) = {hwnd:#x}, Eltern {parent:#x}, Stil {style:#x}, {px},{py} {cw}×{ch}", cls.name);
    }
    send(hwnd, WM_SIZE, 0, ((ch as isize) << 16) | (cw as isize & 0xFFFF));
    send(hwnd, WM_MOVE, 0, ((py as isize & 0xFFFF) << 16) | (px as isize & 0xFFFF));
    if style & WS_VISIBLE != 0 {
        show(hwnd, true);
    }
    hwnd
}

unsafe extern "win64" fn CreateWindowExA(
    ex: u32,
    class: usize,
    title: *const u8,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: usize,
    menu: usize,
    inst: usize,
    param: usize,
) -> usize {
    create_window(ex, class_name(class, false), str_a(title), style, x, y, w, h, parent, menu, inst, param, false, class, title as usize)
}
unsafe extern "win64" fn CreateWindowExW(
    ex: u32,
    class: usize,
    title: *const u16,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    parent: usize,
    menu: usize,
    inst: usize,
    param: usize,
) -> usize {
    create_window(ex, class_name(class, true), str_w(title), style, x, y, w, h, parent, menu, inst, param, true, class, title as usize)
}

fn is_toplevel(w: &Wnd) -> bool {
    w.style & WS_CHILD == 0
}

/// Fenster anzeigen/verbergen. Top-Level-Fenster bekommen beim ersten Anzeigen ihr Wayland-Fenster.
fn show(hwnd: usize, visible: bool) -> bool {
    let was = ui(|u| {
        let Some(w) = u.wnds.get(&hwnd) else { return None };
        let was = w.visible;
        let top = is_toplevel(w);
        let title = w.title.clone();
        if visible && top && w.toplevel.is_none() {
            if !ensure_wl(u) {
                return Some(was);
            }
            if !popups::open(u, hwnd) {
                let wl = u.wl.as_mut().unwrap();
                let win = popups::Shell::Window(wl.create_window(&title, &app_id(), MIN_SIZE));
                let w = u.wnds.get_mut(&hwnd).unwrap();
                if w.style & frame::WS_MAXIMIZE != 0 {
                    if let Some(x) = win.window() {
                        x.set_maximized();
                    }
                    w.state_due = true;
                }
                if let (frame::Title::Own, Some(x)) = (w.title_bar, win.window()) {
                    wl::own_title(x);
                }
                w.surface = wl::surface_id(win.surface());
                w.toplevel = Some(win);
            }
            if u.wnds.iter().any(|(h, w)| w.gpu.is_some() && toplevel_of(u, *h) == hwnd) {
                map_now(u, hwnd);
                present(u, hwnd);
            }
        }
        let w = u.wnds.get_mut(&hwnd).unwrap();
        w.visible = visible;
        if visible {
            w.invalid = Some((0, 0, w.cw, w.ch));
            w.erase = true;
        } else if top {
            // Verbergen: Wayland-Fenster schließen, beim nächsten Anzeigen neu anlegen
            detach_gpu(u, hwnd);
            popups::close_over(u, hwnd);
            let w = u.wnds.get_mut(&hwnd).unwrap();
            w.toplevel = None;
            w.mapped = false;
            w.surface = 0;
        }
        Some(was)
    });
    let Some(was) = was else {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return false;
    };
    if was != visible {
        send(hwnd, WM_SHOWWINDOW, visible as usize, 0);
        if visible {
            ui(|u| {
                // Kindfenster werden nie von selbst aktiv
                if u.active == 0 && u.wnds.get(&hwnd).is_some_and(is_toplevel) {
                    u.active = hwnd;
                    // Dialoge haben ihrem ersten Feld den Fokus oft schon gegeben
                    if !is_descendant(u, u.focus, hwnd) {
                        u.focus = hwnd;
                    }
                }
            });
        }
    }
    was
}

fn destroy(hwnd: usize) -> bool {
    if !ui(|u| u.wnds.contains_key(&hwnd)) {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return false;
    }
    // Kinder zuerst
    let children: Vec<usize> =
        ui(|u| u.wnds.iter().filter(|(_, w)| w.parent == hwnd && w.style & WS_CHILD != 0).map(|(h, _)| *h).collect());
    if hooks::cbt_destroy(hwnd) {
        return false;
    }
    send(hwnd, WM_DESTROY, 0, 0);
    for c in children {
        destroy(c);
    }
    send(hwnd, WM_NCDESTROY, 0, 0);
    ui(|u| {
        detach_gpu(u, hwnd);
        popups::close_over(u, hwnd);
        if let Some(g) = u.wnds.remove(&hwnd).and_then(|w| w.gpu) {
            // Der Treiber kann die Fläche noch benutzen, gpu_release räumt sie weg
            u.gpu_orphans.push((hwnd, g));
        }
        u.timers.retain(|t| t.hwnd != hwnd);
        for q in u.queues.values_mut() {
            q.retain(|m| m.hwnd != hwnd);
        }
        if u.focus == hwnd {
            u.focus = 0;
        }
        if u.active == hwnd {
            u.active = 0;
        }
        if let Some(wl) = u.wl.as_mut() {
            let _ = wl.conn.flush();
        }
    });
    wndmisc::drop_props(hwnd);
    true
}

// ---- Standardverhalten -----------------------------------------------------------------------

/// WM_CHANGEUISTATE und WM_UPDATEUISTATE: Ob Fokusrahmen und Unterstriche zu sehen sind, gilt für ein
/// ganzes Hauptfenster. Die Bitte steigt bis zu ihm auf, die Änderung läuft durch alle Kinder.
fn ui_state_message(hwnd: usize, msg: u32, wp: usize) {
    const UIS_SET: usize = 1;
    const UIS_CLEAR: usize = 2;
    const UIS_INITIALIZE: usize = 3;
    const HIDE_ALL: usize = 3; // UISF_HIDEFOCUS | UISF_HIDEACCEL
    let (mut action, mut flags) = (wp & 0xFFFF, wp >> 16 & 7);
    if action == UIS_INITIALIZE {
        action = if ui(|u| u.keys_last) { UIS_CLEAR } else { UIS_SET };
        flags = HIDE_ALL;
    }
    if !matches!(action, UIS_SET | UIS_CLEAR) || flags == 0 {
        return;
    }
    let Some((old, parent)) = ui(|u| u.wnds.get(&hwnd).map(|w| (w.ui_state, if w.style & WS_CHILD != 0 { w.parent } else { 0 }))) else {
        return;
    };
    let new = if action == UIS_SET { old | flags as u32 } else { old & !(flags as u32) };
    if msg == WM_CHANGEUISTATE {
        if parent != 0 {
            send(parent, msg, wp, 0);
        } else if new != old {
            send(hwnd, WM_UPDATEUISTATE, flags << 16 | action, 0);
        }
        return;
    }
    let children = ui(|u| {
        if let Some(w) = u.wnds.get_mut(&hwnd) {
            w.ui_state = new;
        }
        u.wnds.iter().filter(|(_, w)| w.parent == hwnd && w.style & WS_CHILD != 0).map(|(h, _)| *h).collect::<Vec<_>>()
    });
    if new != old {
        controls::ui_state_changed(hwnd);
    }
    children.into_iter().for_each(|c| {
        send(c, msg, wp, 0);
    });
}

fn def_window_proc(hwnd: usize, msg: u32, wp: usize, lp: isize, wide: bool) -> isize {
    match msg {
        WM_WINDOWPOSCHANGED if lp != 0 => {
            let ps = crate::wow::ptr_size();
            // SAFETY: lp zeigt laut Vertrag auf eine WINDOWPOS (flags nach hwnd, after und 4 int)
            let flags = unsafe { ((lp as usize + 2 * ps + 16) as *const u32).read_unaligned() };
            windowpos_changed(hwnd, flags);
            0
        }
        WM_NCCALCSIZE => {
            if lp != 0 {
                let Some((style, menu)) = ui(|u| u.wnds.get(&hwnd).map(|w| (w.style, w.menu))) else { return 0 };
                let (l, t, r, b) = nc_size(style, scroll::nc_bars(style));
                let rc = lp as *mut Rect;
                // SAFETY: lp zeigt laut Vertrag auf ein RECT (auch vorn in NCCALCSIZE_PARAMS)
                unsafe {
                    let v = rc.read_unaligned();
                    let top = v.t + t + if menu != 0 { menus::MENU_H } else { 0 };
                    rc.write_unaligned(Rect { l: v.l + l, t: top, r: (v.r - r).max(v.l + l), b: (v.b - b).max(top) });
                }
            }
            0
        }
        WM_NCCREATE => {
            // Titel steht schon im Fenster
            1
        }
        // Rechte Maustaste losgelassen: WM_CONTEXTMENU mit Bildschirmkoordinaten; ein
        // Kindfenster reicht WM_CONTEXTMENU an sein Elternfenster weiter (wie Windows).
        WM_RBUTTONUP => {
            let mut p = [(lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32];
            // SAFETY: lokaler Punkt
            unsafe { ClientToScreen(hwnd, &mut p) };
            send(hwnd, WM_CONTEXTMENU, hwnd, mk_lparam(p[0], p[1]));
            0
        }
        WM_CONTEXTMENU => {
            let parent = ui(|u| u.wnds.get(&hwnd).filter(|w| w.style & WS_CHILD != 0).map_or(0, |w| w.parent));
            if parent != 0 {
                send(parent, WM_CONTEXTMENU, wp, lp);
            }
            0
        }
        WM_CLOSE => {
            destroy(hwnd);
            0
        }
        WM_CHANGEUISTATE | WM_UPDATEUISTATE => {
            ui_state_message(hwnd, msg, wp);
            0
        }
        WM_QUERYUISTATE => ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.ui_state)) as isize,
        WM_SYSCOMMAND if wp & 0xFFF0 == menus::SC_KEYMENU => {
            menus::track_key(toplevel_of_hwnd(hwnd), lp as usize);
            0
        }
        // Tastatur-Bedienung der Menüleiste wie Windows: Alt allein (Drücken und Loslassen), F10,
        // Alt+Buchstabe (WM_SYSCHAR); Alt+F4 schließt.
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let alone = wp == VK_MENU;
            ui(|u| u.alt_alone = alone);
            if wp == VK_F10 {
                send(toplevel_of_hwnd(hwnd), WM_SYSCOMMAND, menus::SC_KEYMENU, 0);
            } else if msg == WM_SYSKEYDOWN && wp == VK_F4 {
                send(toplevel_of_hwnd(hwnd), WM_SYSCOMMAND, SC_CLOSE, 0);
            }
            0
        }
        WM_KEYUP | WM_SYSKEYUP => {
            if wp == VK_MENU && ui(|u| std::mem::take(&mut u.alt_alone)) {
                send(toplevel_of_hwnd(hwnd), WM_SYSCOMMAND, menus::SC_KEYMENU, 0);
            }
            0
        }
        WM_SYSCHAR => {
            send(toplevel_of_hwnd(hwnd), WM_SYSCOMMAND, menus::SC_KEYMENU, wp as isize);
            0
        }
        WM_SYSCOMMAND if wp & 0xFFF0 == menus::SC_MOUSEMENU => {
            menus::track_bar(hwnd, lp as usize);
            0
        }
        frame::WM_NCHITTEST => frame::hit_test(hwnd, lp),
        frame::WM_MOUSEACTIVATE => frame::mouse_activate(hwnd, wp, lp),
        frame::WM_NCLBUTTONDOWN | frame::WM_NCLBUTTONUP | frame::WM_NCLBUTTONDBLCLK => {
            frame::nc_button(hwnd, msg, wp);
            0
        }
        WM_SYSCOMMAND if matches!(wp & 0xFFF0, frame::SC_MOVE | frame::SC_SIZE) => {
            frame::drag(hwnd, (wp & 0xFFF0 == frame::SC_SIZE).then_some(wp & 0xF));
            0
        }
        WM_SYSCOMMAND if matches!(wp & 0xFFF0, frame::SC_MAXIMIZE | frame::SC_MINIMIZE | frame::SC_RESTORE) => {
            // SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE; Kindfenster behandelt MDI selbst
            if ui(|u| u.wnds.get(&hwnd).is_some_and(is_toplevel)) {
                ShowWindow(
                    hwnd,
                    match wp & 0xFFF0 {
                        frame::SC_MAXIMIZE => 3,
                        frame::SC_MINIMIZE => 6,
                        _ => 9,
                    },
                );
            }
            0
        }
        WM_SYSCOMMAND if wp & 0xFFF0 == SC_CLOSE => {
            if !menus::close_disabled(toplevel_of_hwnd(hwnd)) {
                send(hwnd, WM_CLOSE, 0, 0);
            }
            0
        }
        WM_PAINT => {
            let mut ps = [0usize; 9]; // PAINTSTRUCT, 8-Byte-ausgerichtet (BeginPaint schreibt den HDC als usize)
                                      // SAFETY: lokale PAINTSTRUCT
            unsafe {
                let dc = BeginPaint(hwnd, ps.as_mut_ptr() as *mut u8);
                let _ = dc;
                EndPaint(hwnd, ps.as_ptr() as *const u8);
            }
            0
        }
        WM_ERASEBKGND => {
            let bg = ui(|u| u.wnds.get(&hwnd).map(|w| (w.background, w.cw, w.ch)));
            if let Some((bg, cw, ch)) = bg {
                if bg != 0 {
                    let r = ERASE_RECT.with(|e| e.get()).unwrap_or((0, 0, cw, ch));
                    if wp != 0 {
                        // In den übergebenen DC (z. B. Speicher-DC aus WM_PRINT)
                        super::gdi32::fill_dc(wp, r, bg);
                    } else {
                        super::gdi32::fill_window(hwnd, r, bg);
                    }
                    return 1;
                }
            }
            0
        }
        WM_PRINT => {
            // PRF_CHECKVISIBLE 1, PRF_CLIENT 4, PRF_ERASEBKGND 8; Nicht-Client-Bereich und
            // Kindfenster (PRF_NONCLIENT/PRF_CHILDREN) werden nicht gezeichnet (KI-PE-026).
            if lp & 1 != 0 && !ui(|u| u.wnds.get(&hwnd).is_some_and(|w| w.visible)) {
                return 0;
            }
            if lp & 8 != 0 {
                send(hwnd, WM_ERASEBKGND, wp, 0);
            }
            if lp & 4 != 0 {
                send(hwnd, WM_PRINTCLIENT, wp, lp);
            }
            0
        }
        WM_SETTEXT => {
            // SAFETY: lParam zeigt auf eine Zeichenkette des Programms.
            let t = unsafe {
                if wide {
                    str_w(lp as *const u16)
                } else {
                    str_a(lp as *const u8)
                }
            };
            set_title(hwnd, t);
            1
        }
        0x0132..=0x0138 => controls::default_ctl_color(msg, wp) as isize,
        WM_GETTEXTLENGTH => {
            ui(|u| u.wnds.get(&hwnd).map_or(0, |w| if wide { w.title.encode_utf16().count() } else { w.title.len() })) as isize
        }
        WM_GETTEXT => {
            let t = ui(|u| u.wnds.get(&hwnd).map(|w| w.title.clone())).unwrap_or_default();
            // SAFETY: Puffer des Programms mit wp Zeichen.
            unsafe { copy_text_out(&t, lp as usize, wp, wide) as isize }
        }
        _ => 0,
    }
}

unsafe fn copy_text_out(t: &str, buf: usize, max: usize, wide: bool) -> usize {
    if buf == 0 || max == 0 {
        return 0;
    }
    if wide {
        let v: Vec<u16> = t.encode_utf16().take(max - 1).collect();
        std::ptr::copy_nonoverlapping(v.as_ptr(), buf as *mut u16, v.len());
        *(buf as *mut u16).add(v.len()) = 0;
        v.len()
    } else {
        let b = t.as_bytes();
        let n = b.len().min(max - 1);
        std::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, n);
        *(buf as *mut u8).add(n) = 0;
        n
    }
}

fn set_title(hwnd: usize, t: String) {
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&hwnd) {
            if let Some(tl) = w.toplevel.as_ref().and_then(|t| t.window()) {
                tl.set_title(wl::visible_title(&t));
            }
            w.title = t;
        }
        if let Some(wl) = u.wl.as_mut() {
            let _ = wl.conn.flush();
        }
    });
}

extern "win64" fn DefWindowProcA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    def_window_proc(hwnd, msg, wp, lp, false)
}
extern "win64" fn DefWindowProcW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    def_window_proc(hwnd, msg, wp, lp, true)
}

// ---- Wayland-Ereignisse → Nachrichten --------------------------------------------------------

fn hwnd_for_surface(u: &Ui, s: u32) -> usize {
    u.wnds.iter().find(|(_, w)| w.surface == s && s != 0).map_or(0, |(h, _)| *h)
}

/// Tiefstes sichtbares Kindfenster unter (x, y) (Client-Koordinaten von `top`).
fn child_at(u: &Ui, top: usize, x: i32, y: i32) -> (usize, i32, i32) {
    let mut cur = top;
    let (mut lx, mut ly) = (x, y);
    loop {
        let next = u.wnds.iter().filter(|(_, w)| {
            w.parent == cur
                && w.style & WS_CHILD != 0
                && !is_group_box(w)
                && w.style & controls_ws_disabled() == 0
                && w.visible
                && lx >= w.x
                && ly >= w.y
                && lx < w.x + w.cw + w.bars.0
                && ly < w.y + w.ch + w.bars.1
        });
        let next = next.min_by_key(|(_, w)| w.z);
        match next {
            Some((h, w)) => {
                lx -= w.x;
                ly -= w.y;
                cur = *h;
            }
            None => return (cur, lx, ly),
        }
    }
}

/// Gruppenfelder sind wie unter Windows durchsichtig: Sie liegen unter ihren Geschwistern und
/// nehmen keine Mausklicks an (HTTRANSPARENT).
fn is_group_box(w: &Wnd) -> bool {
    w.class_atom == 0x80 && w.style & 0xF == 7
}

const fn controls_ws_disabled() -> u32 {
    0x0800_0000
}

/// Zeigerposition für das Fenster mit Mauseinfang umrechnen
fn captured(u: &Ui) -> (usize, i32, i32) {
    let (x, y) = client_origin(u, u.capture);
    (u.capture, u.pointer.0 - x, u.pointer.1 - y)
}
/// Zeiger auf der Fläche von `top` → „Bildschirm“
fn set_pointer(u: &mut Ui, top: usize, x: f64, y: f64) {
    let (ox, oy) = client_origin(u, top);
    u.pointer = (x as i32 + ox, y as i32 + oy);
}

fn enqueue(u: &mut Ui, hwnd: usize, msg: u32, wp: usize, lp: isize) {
    let Some(t) = u.wnds.get(&hwnd).map(|w| w.tid) else { return };
    let pt = u.pointer;
    let mods = 0x80 | u.shift as u8 | (u.ctrl as u8) << 1 | (u.alt as u8) << 2;
    u.queues.entry(t).or_default().push_back(Msg { hwnd, message: msg, wparam: wp, lparam: lp, time: now_ms(), pt, mods });
}

/// Umschalt/Strg/Alt aus Sicht der zuletzt abgeholten Nachricht (GetKeyState-Semantik)
fn msg_mods(u: &Ui) -> (bool, bool, bool) {
    match u.msg_mods {
        m if m & 0x80 != 0 => (m & 1 != 0, m & 2 != 0, m & 4 != 0),
        _ => (u.shift, u.ctrl, u.alt),
    }
}

fn mk_lparam(x: i32, y: i32) -> isize {
    (((y as i16 as u16 as u32) << 16) | (x as i16 as u16 as u32)) as i32 as isize
}

fn key_state(u: &Ui) -> usize {
    u.buttons | if u.shift { MK_SHIFT } else { 0 } | if u.ctrl { MK_CONTROL } else { 0 }
}

/// Pending Wayland-Ereignisse in Windows-Nachrichten übersetzen. Liefert Fenster, deren Größe
/// sich geändert hat (für WM_SIZE außerhalb der Sperre).
fn translate_events(u: &mut Ui) {
    let events = match u.wl.as_mut() {
        Some(wl) => std::mem::take(&mut wl.state.events),
        None => return,
    };
    for e in events {
        match e {
            Event::Configure { surface, width, height, maximized } => {
                let h = hwnd_for_surface(u, surface);
                let Some(w) = u.wnds.get_mut(&h) else { continue };
                let first = !w.mapped;
                w.mapped = true;
                let state_changed = frame::configured(w, maximized);
                let bar_h = if w.menu != 0 { menus::MENU_H } else { 0 };
                // Fensterleisten liegen mit auf der Surface (rechts/unten)
                let (vs, hs) = w.bars;
                // 0 = Größe wählt das Programm (erste Konfiguration)
                let height = if height == 0 { 0 } else { (height as i32 - bar_h - hs).max(1) as u32 };
                let width = if width == 0 { 0 } else { (width as i32 - vs).max(1) as u32 };
                // Zurück zur normalen Größe, die Nocta nicht (mehr) kennt
                let (width, height) = match w.normal.filter(|_| state_changed && !maximized && (width == 0 || height == 0)) {
                    Some((nw, nh)) => (nw as u32, nh as u32),
                    None => (width, height),
                };
                if width > 0 && height > 0 && (width as i32 != w.cw || height as i32 != w.ch) {
                    let (nw, nh) = (width as i32, height as i32);
                    let mut nb = vec![0xFFFFFFu32; (nw * nh) as usize];
                    for y in 0..nh.min(w.ch) {
                        for x in 0..nw.min(w.cw) {
                            nb[(y * nw + x) as usize] = w.buf[(y * w.cw + x) as usize];
                        }
                    }
                    w.buf = nb;
                    w.cw = nw;
                    w.ch = nh;
                    w.invalid = Some((0, 0, nw, nh));
                    w.erase = true;
                    u.resized.push((h, state_changed));
                } else if first || state_changed {
                    w.invalid = Some((0, 0, w.cw, w.ch));
                    w.erase = true;
                    if state_changed {
                        u.resized.push((h, true));
                    }
                }
            }
            Event::Close { surface } => {
                let h = hwnd_for_surface(u, surface);
                if h != 0 {
                    enqueue(u, h, WM_SYSCOMMAND, SC_CLOSE, 0);
                }
            }
            Event::PointerEnter { surface, x, y } | Event::PointerMotion { surface, x, y } => {
                u.pointer_surface = surface;
                let top = hwnd_for_surface(u, surface);
                let y = y - bar_h(u, top) as f64;
                set_pointer(u, top, x, y);
                if let Some(p) = scroll::along(u, x as i32, y as i32) {
                    // Daumen wird gezogen: Bewegung gehört der Leiste
                    scroll::motion(u, p);
                    continue;
                }
                if top != 0 && y >= 0.0 {
                    let (h, lx, ly) = if u.capture != 0 { captured(u) } else { child_at(u, top, x as i32, y as i32) };
                    let ks = key_state(u);
                    enqueue(u, h, WM_MOUSEMOVE, ks, mk_lparam(lx, ly));
                }
            }
            Event::PointerLeave { surface: _ } => {
                wndmisc::pointer_over(u, None);
                u.pointer_surface = 0;
            }
            Event::Button { surface, x, y, button, pressed } => {
                let top = hwnd_for_surface(u, surface);
                if top == 0 {
                    continue;
                }
                let y = y - bar_h(u, top) as f64;
                if y < 0.0 {
                    // Menüleiste: Linksklick öffnet das Menü (WM_SYSCOMMAND/SC_MOUSEMENU wie Windows)
                    if pressed && button == 0x110 {
                        if let Some(i) = menus::bar_hit(u, top, x) {
                            enqueue(u, top, WM_SYSCOMMAND, menus::SC_MOUSEMENU, i as isize);
                        }
                    }
                    continue;
                }
                // evdev: BTN_LEFT 0x110, BTN_RIGHT 0x111, BTN_MIDDLE 0x112
                let (flag, down, up) = match button {
                    0x110 => (MK_LBUTTON, WM_LBUTTONDOWN, WM_LBUTTONUP),
                    0x111 => (MK_RBUTTON, WM_RBUTTONDOWN, WM_RBUTTONUP),
                    0x112 => (MK_MBUTTON, WM_MBUTTONDOWN, WM_MBUTTONUP),
                    _ => continue,
                };
                if pressed {
                    u.keys_last = false;
                    u.buttons |= flag;
                } else {
                    u.buttons &= !flag;
                }
                if !pressed && button == 0x110 && u.sb_drag.is_some() {
                    scroll::release(u);
                    continue;
                }
                set_pointer(u, top, x, y);
                let (h, lx, ly) = if u.capture != 0 { captured(u) } else { child_at(u, top, x as i32, y as i32) };
                // Linksklick auf eine Bildlaufleiste (Fensterrand oder SCROLLBAR): WM_VSCROLL/WM_HSCROLL
                if pressed && button == 0x110 && u.capture == 0 {
                    if let Some((bar, p, len, thick)) = u.wnds.get(&h).and_then(|w| scroll::bar_at(w, lx, ly)) {
                        let disabled = u.wnds.get(&h).is_some_and(|w| w.style & controls_ws_disabled() != 0);
                        if !disabled {
                            scroll::press(u, h, bar, p, len, thick);
                        }
                        continue;
                    }
                }
                let ks = key_state(u);
                let mut msg = if pressed { down } else { up };
                if pressed {
                    // Doppelklick wie Windows: Klasse mit CS_DBLCLKS, gleiches Fenster und gleiche
                    // Taste, innerhalb von GetDoubleClickTime und SM_CXDOUBLECLK/SM_CYDOUBLECLK
                    let dbl = u
                        .wnds
                        .get(&h)
                        .and_then(|w| u.classes.iter().find(|c| c.atom == w.class_atom))
                        .is_some_and(|c| c.style & CS_DBLCLKS != 0);
                    let now = std::time::Instant::now();
                    let hit = u.last_click.is_some_and(|(lh, lb, px, py, t)| {
                        lh == h
                            && lb == button
                            && (px - x).abs() <= 2.0
                            && (py - y).abs() <= 2.0
                            && now.duration_since(t).as_millis() <= GetDoubleClickTime() as u128
                    });
                    if dbl && hit {
                        msg = down + 2; // WM_xBUTTONDBLCLK
                        u.last_click = None;
                    } else {
                        u.last_click = Some((h, button, x, y, now));
                    }
                }
                enqueue(u, h, msg, ks, mk_lparam(lx, ly));
            }
            Event::Wheel { surface, x, y, delta } => {
                let top = hwnd_for_surface(u, surface);
                let y = y - bar_h(u, top) as f64;
                if top != 0 {
                    let d = (-delta * 120.0) as i32 as i16 as u16 as usize;
                    let ks = key_state(u);
                    set_pointer(u, top, x, y);
                    // Aufklappfenster haben selten den Fokus, das Rad gilt trotzdem ihnen
                    let to = if popups::base(u, top) != top { child_at(u, top, x as i32, y as i32).0 } else { u.focus.max(top) };
                    enqueue(u, to, WM_MOUSEWHEEL, (d << 16) | ks, mk_lparam(u.pointer.0, u.pointer.1));
                }
            }
            Event::KeyboardEnter { surface } => {
                let h = hwnd_for_surface(u, surface);
                if h != 0 {
                    frame::brought_back(u, h);
                    u.active = h;
                    if u.focus == 0 || !is_descendant(u, u.focus, h) {
                        u.focus = h;
                    }
                    enqueue(u, h, WM_ACTIVATE, 1, 0);
                    let f = u.focus;
                    enqueue(u, f, WM_SETFOCUS, 0, 0);
                }
            }
            Event::KeyboardLeave { surface } => {
                let h = hwnd_for_surface(u, surface);
                if h != 0 {
                    let f = u.focus;
                    enqueue(u, f, WM_KILLFOCUS, 0, 0);
                    enqueue(u, h, WM_ACTIVATE, 0, 0);
                }
            }
            Event::PopupConfigure { surface, x, y } => popups::configured(u, surface, x, y),
            Event::PopupDone { .. } => {}
            Event::Modifiers { shift, ctrl, alt } => {
                u.shift = shift;
                u.ctrl = ctrl;
                u.alt = alt;
            }
            Event::Key { surface, raw, keysym, text, pressed, time } => {
                let top = hwnd_for_surface(u, surface);
                // Ein Aufklappfenster kann den Fokus haben, die Tasten kommen dann über sein Fenster
                let target = if u.focus != 0 && popups::base(u, toplevel_of(u, u.focus)) == top { u.focus } else { top };
                if target == 0 {
                    continue;
                }
                let vk = vk_from(keysym, raw);
                u.keys_last |= pressed;
                let sys = u.alt && vk != 0x12;
                let msg = match (pressed, sys) {
                    (true, false) => WM_KEYDOWN,
                    (true, true) => WM_SYSKEYDOWN,
                    (false, false) => WM_KEYUP,
                    (false, true) => WM_SYSKEYUP,
                };
                let (scan, extended) = super::keymap::scancode(raw);
                let lp = 1 | ((scan as isize) << 16) | ((extended as isize) << 24) | if pressed { 0 } else { (1 << 30) | (1 << 31) };
                let lp = lp as u32 as i32 as isize;
                enqueue(u, target, msg, vk, lp);
                if let Some(m) = u.queues.get_mut(&u.wnds[&target].tid).and_then(|q| q.back_mut()) {
                    m.mods |= TYPED;
                }
                if let Some(t) = text.filter(|t| !t.is_empty() && pressed) {
                    let mt = u.queues.get(&u.wnds[&target].tid).and_then(|q| q.back()).map_or(0, |m| m.time);
                    let _ = time;
                    u.pending_chars.entry((mt, vk, target as u32)).or_default().push_back(t);
                }
            }
        }
    }
}

/// Höhe der Menüleiste eines Top-Levels (0 ohne Menü)
fn bar_h(u: &Ui, top: usize) -> i32 {
    u.wnds.get(&top).map_or(0, |w| if w.menu != 0 { menus::MENU_H } else { 0 })
}

fn is_descendant(u: &Ui, mut h: usize, top: usize) -> bool {
    while h != 0 {
        if h == top {
            return true;
        }
        h = u.wnds.get(&h).map_or(0, |w| if w.style & WS_CHILD != 0 { w.parent } else { 0 });
    }
    false
}

/// Virtueller Tastencode aus X-Keysym bzw. evdev-Code. Bei Zeichen zählt die Taste nach der
/// Belegung der Sitzung, bei Ziffernblock- und Sondertasten das Keysym (NumLock ist darin schon
/// berücksichtigt).
fn vk_from(keysym: u32, raw: u32) -> usize {
    match keysym {
        0x61..=0x7a => (keysym - 0x20) as usize,
        0x41..=0x5a | 0x30..=0x39 | 0x20 => keysym as usize,
        0xffb0..=0xffb9 => (0x60 + keysym - 0xffb0) as usize, // Ziffernblock
        0xffac | 0xffae => 0x6E,
        0xffaa..=0xffaf => (0x60 + (keysym & 0xF)) as usize,
        0xff95 => 0x24,
        0xff96..=0xff99 => (0x25 + keysym - 0xff96) as usize,
        0xff9a => 0x21,
        0xff9b => 0x22,
        0xff9c => 0x23,
        0xff9d => 0x0C,
        0xff9e => 0x2D,
        0xff9f => 0x2E,
        0xfe20 => 0x09, // Umschalt+Tab
        0xff08 => 0x08,
        0xff09 => 0x09,
        0xff0d | 0xff8d => 0x0D,
        0xff1b => 0x1B,
        0xff50 => 0x24,
        0xff51 => 0x25,
        0xff52 => 0x26,
        0xff53 => 0x27,
        0xff54 => 0x28,
        0xff55 => 0x21,
        0xff56 => 0x22,
        0xff57 => 0x23,
        0xff63 => 0x2D,
        0xffff => 0x2E,
        0xffe1 | 0xffe2 => 0x10,
        0xffe3 | 0xffe4 => 0x11,
        0xffe9 | 0xffea => 0x12,
        0xffbe..=0xffc9 => (0x70 + keysym - 0xffbe) as usize,
        _ => super::keymap::vk_of(raw, true) as usize,
    }
}

// ---- Flächen des Grafiktreibers ---------------------------------------------------------------

/// Fläche für Vulkan im Fenster anlegen: (wl_display, wl_surface) als Zeiger der C-Bibliothek.
/// Mehrere Grafikflächen je Fenster kennt Wayland nicht, eine zweite wird abgelehnt.
pub fn gpu_acquire(hwnd: usize) -> Option<(usize, usize)> {
    ui(|u| {
        if u.wnds.get(&hwnd)?.gpu.is_some() || !ensure_wl(u) {
            return None;
        }
        let wl = u.wl.as_mut()?;
        let g = wl.create_gpu_surface();
        let r = (wl.display_ptr(), g.ptr());
        u.wnds.get_mut(&hwnd)?.gpu = Some(g);
        let top = toplevel_of(u, hwnd);
        map_now(u, top);
        present(u, top);
        Some(r)
    })
}
/// Wayland bestätigt ein neues Fenster erst über die Nachrichtenschleife. Ein Grafiktreiber wartet
/// aber beim zweiten Bild, bis das erste zu sehen war, und das Programm käme nie bis zur Schleife.
/// Fenster mit Grafikfläche erscheinen deshalb sofort, wie unter Windows bei ShowWindow.
fn map_now(u: &mut Ui, top: usize) {
    if !u.wnds.get(&top).is_some_and(|w| w.toplevel.is_some() && !w.mapped) {
        return;
    }
    if let Some(wl) = u.wl.as_mut() {
        let _ = wl.queue.roundtrip(&mut wl.state);
    }
    translate_events(u);
}
/// Der Treiber benutzt die Fläche nicht mehr
pub fn gpu_release(hwnd: usize) {
    ui(|u| {
        let g = u.wnds.get_mut(&hwnd).and_then(|w| w.gpu.take());
        let orphan = u.gpu_orphans.iter().position(|o| o.0 == hwnd);
        if let Some(g) = g.or_else(|| orphan.map(|i| u.gpu_orphans.remove(i).1)) {
            g.destroy();
        }
        if let Some(wl) = &u.wl {
            let _ = wl.conn.flush();
        }
    })
}
pub fn gpu_display() -> Option<usize> {
    ui(|u| ensure_wl(u).then(|| u.wl.as_ref().map(|w| w.display_ptr())).flatten())
}
/// Größe der Clientfläche; `None`, wenn es das Fenster nicht mehr gibt
pub fn client_size(hwnd: usize) -> Option<(i32, i32)> {
    ui(|u| u.wnds.get(&hwnd).map(|w| (w.cw, w.ch)))
}
/// Flächen dieses Fensters und seiner Kinder vom Wayland-Fenster lösen
fn detach_gpu(u: &mut Ui, top: usize) {
    let all: Vec<usize> = u.wnds.iter().filter(|(_, w)| w.gpu.is_some()).map(|(h, _)| *h).collect();
    for h in all {
        if h == top || toplevel_of(u, h) == top {
            if let Some(g) = u.wnds.get_mut(&h).and_then(|w| w.gpu.as_mut()) {
                g.detach();
            }
        }
    }
}
/// Flächen unter `top` an ihre Stelle setzen; gilt ab dem nächsten Commit des Fensters
fn place_gpu(u: &mut Ui, top: usize) {
    let all: Vec<usize> = u.wnds.iter().filter(|(_, w)| w.gpu.is_some()).map(|(h, _)| *h).collect();
    for h in all {
        // Lage im Wayland-Fenster: Summe der Kindpositionen, darüber die Menüleiste
        let (mut pos, mut shown, mut at) = ((0, 0), true, h);
        while let Some(w) = u.wnds.get(&at).filter(|w| w.style & WS_CHILD != 0) {
            pos = (pos.0 + w.x, pos.1 + w.y);
            shown &= w.visible;
            at = w.parent;
        }
        if at != top {
            continue;
        }
        let Some(mut g) = u.wnds.get_mut(&h).and_then(|w| w.gpu.take()) else { continue };
        let t = u.wnds.get(&top);
        if t.is_some_and(|t| t.menu != 0) {
            pos.1 += menus::MENU_H;
        }
        match (t.and_then(|t| t.toplevel.as_ref()), u.wl.as_mut()) {
            (Some(tl), Some(wl)) if shown => wl.place_gpu_surface(&mut g, tl.surface(), pos),
            _ => g.detach(),
        }
        if let Some(w) = u.wnds.get_mut(&h) {
            w.gpu = Some(g);
        }
    }
}

// ---- Anzeigen ---------------------------------------------------------------------------------

/// Zeichnet Kindfenster in den Puffer des Top-Levels und reicht ihn an Wayland.
fn present(u: &mut Ui, top: usize) {
    let Some(w) = u.wnds.get(&top) else { return };
    if !w.mapped || w.toplevel.is_none() {
        return;
    }
    place_gpu(u, top);
    let Some(w) = u.wnds.get(&top) else { return };
    let (vs, hs) = w.bars;
    let (ccw, cch) = (w.cw, w.ch);
    // Surface = Client + Fensterleisten rechts/unten
    let (cw, ch) = (ccw + vs, cch + hs);
    let mut out = if vs == 0 && hs == 0 {
        w.buf.clone()
    } else {
        let mut o = vec![0xF0F0F0u32; (cw * ch) as usize];
        for y in 0..cch {
            o[(y * cw) as usize..(y * cw + ccw) as usize].copy_from_slice(&w.buf[(y * ccw) as usize..((y + 1) * ccw) as usize]);
        }
        o
    };
    compose_children(u, top, 0, 0, &mut out, cw, ch, (0, 0, cw, ch));
    caret::overlay(u, top, &mut out, cw, ch);
    let w = u.wnds.get(&top).unwrap();
    if vs > 0 || hs > 0 {
        scroll::blit_bars(w, &mut out, cw, ch, 0, 0, (0, 0, i32::MAX, i32::MAX));
    }
    let (out, ch) = if w.menu != 0 {
        // Menüleiste oben; ist sie noch nicht in dieser Breite gezeichnet, schlicht füllen
        // (refresh_bars zeichnet sie außerhalb der Sperre nach)
        let mut full = if w.bar_w == ccw && w.bar.len() == (ccw * menus::MENU_H) as usize && vs == 0 {
            w.bar.clone()
        } else if w.bar_w == ccw && w.bar.len() == (ccw * menus::MENU_H) as usize {
            // Menüleiste über die senkrechte Bildlaufleiste hinaus auffüllen
            let mut f = Vec::with_capacity((cw * menus::MENU_H) as usize);
            for row in w.bar.chunks(ccw as usize) {
                f.extend_from_slice(row);
                f.extend(std::iter::repeat_n(0xF9F9F9u32, vs as usize));
            }
            f
        } else {
            vec![0xF9F9F9; (cw * menus::MENU_H) as usize]
        };
        full.extend_from_slice(&out);
        (full, ch + menus::MENU_H)
    } else {
        (out, ch)
    };
    if let (Some(wl), Some(tl)) = (u.wl.as_mut(), w.toplevel.as_ref()) {
        // Dialoge ohne verstellbaren Rand behalten ihre Größe. Rahmenlose Fenster (Spiele) nicht:
        // sie sollen den ganzen Bildschirm füllen dürfen.
        if let Some(tl) = tl.window() {
            let fixed = w.style & WS_CAPTION == WS_CAPTION && w.style & (WS_THICKFRAME | WS_MAXIMIZEBOX) == 0;
            let size = (cw as u32, ch as u32);
            tl.set_min_size(Some(if fixed { size } else { MIN_SIZE }));
            tl.set_max_size(fixed.then_some(size));
        }
        let layer = w.layer;
        if let Err(e) = wl.present_with(tl.surface(), &out, cw as u32, ch as u32, |p| layer.pixel(p)) {
            eprintln!("nocta-pe: Anzeigen fehlgeschlagen: {e}");
        }
    }
}

/// Kinder von `parent` in `out` zeichnen. `clip` (l, t, r, b in `out`-Koordinaten) ist die
/// Clientfläche des Elternfensters: wie unter Windows ragt nichts darüber hinaus.
#[allow(clippy::too_many_arguments)]
fn compose_children(u: &Ui, parent: usize, ox: i32, oy: i32, out: &mut [u32], ow: i32, oh: i32, clip: (i32, i32, i32, i32)) {
    let mut kids: Vec<usize> =
        u.wnds.iter().filter(|(_, w)| w.parent == parent && w.style & WS_CHILD != 0 && w.visible).map(|(h, _)| *h).collect();
    // Von unten nach oben zeichnen; Gruppenfelder liegen immer zuunterst
    kids.sort_by_key(|h| (!is_group_box(&u.wnds[h]), std::cmp::Reverse(u.wnds[h].z)));
    let (cl, ct, cr, cb) = (clip.0.max(0), clip.1.max(0), clip.2.min(ow), clip.3.min(oh));
    for k in kids {
        let c = &u.wnds[&k];
        let (bx, by) = (ox + c.x, oy + c.y);
        for y in 0..if c.drawn { c.ch } else { 0 } {
            let ty = by + y;
            if ty < ct || ty >= cb {
                continue;
            }
            for x in 0..c.cw {
                let tx = bx + x;
                if tx >= cl && tx < cr {
                    out[(ty * ow + tx) as usize] = c.buf[(y * c.cw + x) as usize] | 0xFF00_0000;
                }
            }
        }
        let inner = (bx.max(cl), by.max(ct), (bx + c.cw).min(cr), (by + c.ch).min(cb));
        compose_children(u, k, bx, by, out, ow, oh, inner);
        let (vs, hs) = c.bars;
        if vs > 0 || hs > 0 {
            scroll::blit_bars(c, out, ow, oh, bx, by, (cl, ct, cr, cb));
        }
    }
}

/// Z-Reihenfolge eines Kindfensters ändern (SetWindowPos/BringWindowToTop).
/// `after`: HWND_TOP 0, HWND_BOTTOM 1, HWND_TOPMOST -1/HWND_NOTOPMOST -2 (bei Kindfenstern wie
/// HWND_TOP) oder das Geschwister, hinter dem das Fenster liegen soll.
fn set_z(u: &mut Ui, hwnd: usize, after: usize) {
    let Some(w) = u.wnds.get(&hwnd) else { return };
    if w.style & WS_CHILD == 0 {
        return; // Top-Level-Fenster ordnet der Compositor
    }
    let parent = w.parent;
    let mut sib: Vec<(i64, usize)> =
        u.wnds.iter().filter(|(h, x)| **h != hwnd && x.style & WS_CHILD != 0 && x.parent == parent).map(|(h, x)| (x.z, *h)).collect();
    sib.sort_unstable();
    let pos = match after as isize {
        0 | -1 | -2 => 0,
        1 => sib.len(),
        _ => match sib.iter().position(|&(_, h)| h == after) {
            Some(i) => i + 1,
            None => return,
        },
    };
    sib.insert(pos, (0, hwnd));
    // Neu nummerieren – unterhalb aller künftigen HWND-Werte, damit neue Fenster unten bleiben
    for (i, (_, h)) in sib.into_iter().enumerate() {
        if let Some(x) = u.wnds.get_mut(&h) {
            x.z = i as i64 - (1 << 40);
        }
    }
}

fn toplevel_of_hwnd(h: usize) -> usize {
    ui(|u| toplevel_of(u, h))
}

fn toplevel_of(u: &Ui, mut h: usize) -> usize {
    while let Some(w) = u.wnds.get(&h) {
        if w.style & WS_CHILD == 0 {
            return h;
        }
        h = w.parent;
    }
    0
}

/// Für den Desktopfenster-Manager (dwmapi)
pub fn overlay_alpha(hwnd: usize, on: bool) -> bool {
    popups::set_alpha(hwnd, on)
}

/// Von gdi32 nach dem Zeichnen außerhalb von WM_PAINT (GetDC/ReleaseDC).
pub fn flush_window(hwnd: usize) {
    if ipc::foreign_slot(hwnd).is_some() {
        return ipc::send_sheet(hwnd);
    }
    ui(|u| {
        let top = toplevel_of(u, hwnd);
        present(u, top);
    });
}

/// Größe der Fläche, auf die ein DC des Fensters zeichnet, auch in einem anderen Prozess
pub fn drawing_size(hwnd: usize) -> Option<(i32, i32)> {
    client_size(hwnd).or_else(|| ipc::with_sheet(hwnd, |_, w, h| (w, h)))
}

/// Zugriff auf den Client-Puffer eines Fensters (für gdi32).
pub fn with_buffer<R>(hwnd: usize, f: impl FnOnce(&mut [u32], i32, i32) -> R) -> Option<R> {
    if ipc::foreign_slot(hwnd).is_some() {
        return ipc::with_sheet(hwnd, f);
    }
    ui(|u| {
        u.wnds.get_mut(&hwnd).map(|w| {
            w.drawn = true;
            f(&mut w.buf, w.cw, w.ch)
        })
    })
}

// ---- Nachrichtenschleife ----------------------------------------------------------------------

fn filter_ok(m: &Msg, hwnd: usize, min: u32, max: u32) -> bool {
    (hwnd == 0 || m.hwnd == hwnd) && ((min == 0 && max == 0) || (m.message >= min && m.message <= max))
}

/// Eine Nachricht holen (ohne zu warten). `remove`: aus der Warteschlange nehmen.
fn try_get(hwnd: usize, min: u32, max: u32, remove: bool) -> Option<Msg> {
    let m = next_message(hwnd, min, max, remove);
    // Beim Verarbeiten der neuen Größe schicken sich Programme selbst Nachrichten
    frame::find_own_titles();
    if frame::tell_resized() && m.is_none() {
        return next_message(hwnd, min, max, remove);
    }
    m
}
/// Eingereihte Tasten gehen an das Fenster, das jetzt den Fokus hat. Ein Klick davor in der
/// Warteschlange kann ihn verschoben haben, seit sie eintrafen (Microsoft, „Keyboard Input“: Die
/// Taste kommt in die Warteschlange des Threads und von dort an das Fenster mit dem Fokus).
fn aim_keys(u: &mut Ui, me: u32) {
    let focus = u.focus;
    if u.wnds.get(&focus).map(|w| w.tid) != Some(me) {
        return;
    }
    let Some(q) = u.queues.get_mut(&me) else { return };
    for m in q
        .iter_mut()
        .filter(|m| m.mods & TYPED != 0 && m.hwnd != focus && matches!(m.message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP))
    {
        // Der Text für TranslateMessage hängt am Fenster und zieht mit um
        if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let old = (m.time, m.wparam, m.hwnd as u32);
            if let Some(texts) = u.pending_chars.get_mut(&old) {
                let text = texts.pop_front();
                if texts.is_empty() {
                    u.pending_chars.remove(&old);
                }
                u.pending_chars.entry((m.time, m.wparam, focus as u32)).or_default().extend(text);
            }
        }
        m.hwnd = focus;
    }
}
fn next_message(hwnd: usize, min: u32, max: u32, remove: bool) -> Option<Msg> {
    let me = tid();
    ui(|u| {
        if let Some(wl) = u.wl.as_mut() {
            if let Err(e) = wl.pump(Some(Duration::ZERO), wake_fd()) {
                connection_lost(&e);
            }
        }
        translate_events(u);
        drain_wake();
        aim_keys(u, me);
        // 1. eingereihte Nachrichten
        if let Some(q) = u.queues.get_mut(&me) {
            if let Some(i) = q.iter().position(|m| filter_ok(m, hwnd, min, max)) {
                let m = if remove { q.remove(i).unwrap() } else { q[i] };
                if remove && m.mods & 0x80 != 0 {
                    u.msg_mods = m.mods;
                }
                if remove {
                    u.msg_pos = m.pt;
                    u.msg_time = m.time;
                    u.msg_kind = m.message;
                }
                return Some(m);
            }
        }
        // 2. WM_QUIT
        if let Some(code) = u.quit.get(&me).copied() {
            if remove {
                u.quit.remove(&me);
            }
            return Some(Msg { hwnd: 0, message: WM_QUIT, wparam: code as usize, lparam: 0, time: now_ms(), pt: u.pointer, mods: 0 });
        }
        // 3. WM_PAINT für ungültige Fenster dieses Threads
        let paint =
            u.wnds.iter().filter(|(_, w)| w.tid == me && w.visible && (w.invalid.is_some() || w.internal_paint)).map(|(h, _)| *h).min();
        if let Some(h) = paint {
            let m = Msg { hwnd: h, message: WM_PAINT, wparam: 0, lparam: 0, time: now_ms(), pt: u.pointer, mods: 0 };
            if filter_ok(&m, hwnd, min, max) {
                if remove {
                    u.wnds.get_mut(&h).unwrap().internal_paint = false;
                }
                return Some(m);
            }
        }
        if let Some(m) = wndmisc::hover_due(u, me, remove).filter(|m| filter_ok(m, hwnd, min, max)) {
            return Some(m);
        }
        // 4. Zeitgeber: der am längsten fällige zuerst, sonst kämen langsame neben einem schnellen nie dran
        let now = Instant::now();
        let (time, pt) = (now_ms(), u.pointer);
        let due = u.timers.iter_mut().filter(|t| t.tid == me && t.next <= now).filter_map(|t| {
            let m = Msg { hwnd: t.hwnd, message: WM_TIMER, wparam: t.id, lparam: t.proc_ as isize, time, pt, mods: 0 };
            filter_ok(&m, hwnd, min, max).then_some((t, m))
        });
        if let Some((t, m)) = due.min_by_key(|(t, _)| t.next) {
            if remove {
                t.next = now + t.interval;
            }
            return Some(m);
        }
        None
    })
}

/// Ohne Compositor kann ein Fensterprogramm nicht weiterlaufen (wie ein X11-Programm ohne
/// Display): klar melden und beenden statt in einer Schleife zu drehen.
fn connection_lost(e: &str) -> ! {
    eprintln!("nocta-pe: Verbindung zum Wayland-Compositor verloren ({e}) – Programm wird beendet.");
    std::process::exit(1)
}

fn wait_for_message() {
    wait_for_message_for(None)
}

/// Auf Nachrichten warten, höchstens `limit` lang (None = bis zur nächsten Nachricht/Zeitgeber)
fn wait_for_message_for(limit: Option<Duration>) {
    let me = tid();
    let timers = ui(|u| {
        let hover = u.track_hover.get(&me).map(|h| h.until);
        let next = u.timers.iter().filter(|t| t.tid == me).map(|t| t.next).chain(hover).min();
        next.map(|t| t.saturating_duration_since(Instant::now()))
    });
    let timeout = match (timers, limit) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    // Wartezeit ohne Sperre: Wayland-Verbindung lesen (pump hält die Sperre nicht beim poll)
    let has_wl = ui(|u| u.wl.is_some());
    if has_wl {
        // Die Wayland-Queue gehört dem UI-Zustand; kurz sperren, um den Lesevorgang vorzubereiten,
        // dann außerhalb der Sperre warten.
        let prep = ui(|u| {
            let wl = u.wl.as_mut().unwrap();
            let _ = wl.queue.dispatch_pending(&mut wl.state);
            let _ = wl.conn.flush();
            if !wl.state.events.is_empty() {
                return None;
            }
            wl.queue.prepare_read()
        });
        let Some(guard) = prep else { return };
        use std::os::fd::AsRawFd;
        let fd = guard.connection_fd().as_raw_fd();
        let mut fds =
            [libc::pollfd { fd, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: wake_fd(), events: libc::POLLIN, revents: 0 }];
        let ms = timeout.map_or(-1, |t| t.as_millis().min(i32::MAX as u128) as i32);
        // SAFETY: gültiges pollfd-Feld.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
        if n > 0 && fds[0].revents & libc::POLLIN != 0 {
            if let Err(e) = guard.read() {
                if !super::wl::would_block(&e) {
                    connection_lost(&e.to_string());
                }
            }
        } else if n > 0 && fds[0].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            connection_lost("Verbindung geschlossen");
        } else {
            drop(guard);
        }
    } else {
        let mut fds = [libc::pollfd { fd: wake_fd(), events: libc::POLLIN, revents: 0 }];
        let ms = timeout.map_or(-1, |t| t.as_millis().min(i32::MAX as u128) as i32);
        // SAFETY: gültiges pollfd-Feld.
        unsafe { libc::poll(fds.as_mut_ptr(), 1, ms) };
    }
}

unsafe fn write_msg(out: *mut MSG, m: &Msg) {
    if out.is_null() {
        return;
    }
    *out = MSG {
        hwnd: m.hwnd,
        message: m.message,
        _pad: 0,
        wparam: m.wparam,
        lparam: m.lparam,
        time: m.time,
        pt_x: m.pt.0,
        pt_y: m.pt.1,
        private: 0,
    };
}

/// Diagnose `NOCTA_PE_WINDUMP=<Sekunden>`: einmal nach so vielen Sekunden Nachrichtenschleife
/// den Fensterbaum (Klasse, Titel, Stil, Lage, Sichtbarkeit) auf stderr ausgeben
fn windump_check() {
    static START: std::sync::OnceLock<Option<(std::time::Instant, u64)>> = std::sync::OnceLock::new();
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some((t0, secs)) =
        START.get_or_init(|| std::env::var("NOCTA_PE_WINDUMP").ok().and_then(|v| v.parse().ok()).map(|s| (std::time::Instant::now(), s)))
    else {
        return;
    };
    if t0.elapsed().as_secs() < *secs || DONE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    ui(|u| {
        fn walk(u: &Ui, parent: usize, depth: usize) {
            let mut kids: Vec<(&usize, &Wnd)> = u.wnds.iter().filter(|(_, w)| w.parent == parent).collect();
            kids.sort_by_key(|(h, w)| (w.z, **h));
            for (h, w) in kids {
                let cls = u.classes.iter().find(|c| c.atom == w.class_atom).map(|c| c.name.as_str()).unwrap_or("?");
                eprintln!(
                    "nocta-pe/fenster {}{h:#x} {cls} {:?} Stil {:#x}/{:#x} {},{} {}×{}{}",
                    "  ".repeat(depth),
                    w.title,
                    w.style,
                    w.exstyle,
                    w.x,
                    w.y,
                    w.cw,
                    w.ch,
                    if w.visible { "" } else { " (verborgen)" }
                );
                if depth < 12 {
                    walk(u, *h, depth + 1);
                }
            }
        }
        walk(u, 0, 0);
    });
}

unsafe fn get_message(out: *mut MSG, hwnd: usize, min: u32, max: u32) -> i32 {
    loop {
        windump_check();
        dispatch_sent();
        menus::refresh_bars();
        if let Some(m) = try_get(hwnd, min, max, true) {
            if hooks::filter_input(&m, true) {
                continue; // vom Tastatur-/Maus-Hook verworfen
            }
            let m = frame::retarget(m, true);
            write_msg(out, &m);
            hooks::get_message(out, true);
            return if m.message == WM_QUIT { 0 } else { 1 };
        }
        wait_for_message();
    }
}
unsafe extern "win64" fn GetMessageA(out: *mut MSG, hwnd: usize, min: u32, max: u32) -> i32 {
    get_message(out, hwnd, min, max)
}
unsafe extern "win64" fn GetMessageW(out: *mut MSG, hwnd: usize, min: u32, max: u32) -> i32 {
    get_message(out, hwnd, min, max)
}
unsafe extern "win64" fn PeekMessageA(out: *mut MSG, hwnd: usize, min: u32, max: u32, flags: u32) -> i32 {
    windump_check();
    dispatch_sent();
    menus::refresh_bars();
    let remove = flags & PM_REMOVE != 0;
    loop {
        return match try_get(hwnd, min, max, remove) {
            Some(m) => {
                if hooks::filter_input(&m, remove) {
                    continue; // vom Tastatur-/Maus-Hook verworfen
                }
                let m = frame::retarget(m, remove);
                write_msg(out, &m);
                hooks::get_message(out, remove);
                1
            }
            None => 0,
        };
    }
}
unsafe extern "win64" fn PeekMessageW(out: *mut MSG, hwnd: usize, min: u32, max: u32, flags: u32) -> i32 {
    PeekMessageA(out, hwnd, min, max, flags)
}
/// Solange es ihn gibt, wecken signalisierte Objekte auch wartende Nachrichtenschleifen
struct ObjectWaiter;
impl ObjectWaiter {
    fn new() -> ObjectWaiter {
        OBJECT_WAITERS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        ObjectWaiter
    }
}
impl Drop for ObjectWaiter {
    fn drop(&mut self) {
        OBJECT_WAITERS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}
/// MsgWaitForMultipleObjects(Ex): wartet auf Objekte oder auf eine Nachricht in der Warteschlange
/// des Threads. Rückgabe WAIT_OBJECT_0 + n, wenn eine Nachricht vorliegt. Die Wake-Maske wird
/// nicht nach Nachrichtenart unterschieden: jede Nachricht weckt.
unsafe fn msg_wait(n: u32, hs: *const usize, all: bool, ms: u32) -> u32 {
    const WAIT_TIMEOUT: u32 = 0x102;
    let v: Vec<usize> = (0..n as usize).map(|i| crate::wow::get_ptr((hs as *const u8).add(i * crate::wow::ptr_size()))).collect();
    let deadline = (ms != u32::MAX).then(|| Instant::now() + Duration::from_millis(ms as u64));
    let _waiting = (!v.is_empty()).then(ObjectWaiter::new);
    let signaled = || (!v.is_empty()).then(|| super::sync::wait(&v, all, 0)).filter(|r| *r != WAIT_TIMEOUT);
    loop {
        if let Some(r) = signaled() {
            return r;
        }
        dispatch_sent();
        if try_get(0, 0, 0, false).is_some() {
            return n;
        }
        // try_get hat den Wecker geleert, vielleicht auch den eines eben signalisierten Objekts
        if let Some(r) = signaled() {
            return r;
        }
        let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        if left == Some(Duration::ZERO) {
            return WAIT_TIMEOUT;
        }
        let step = Duration::from_secs(1);
        wait_for_message_for(Some(left.map_or(step, |l| l.min(step))));
    }
}
unsafe extern "win64" fn MsgWaitForMultipleObjects(n: u32, hs: *const usize, all: i32, ms: u32, _mask: u32) -> u32 {
    msg_wait(n, hs, all != 0, ms)
}
unsafe extern "win64" fn MsgWaitForMultipleObjectsEx(n: u32, hs: *const usize, ms: u32, _mask: u32, flags: u32) -> u32 {
    const MWMO_WAITALL: u32 = 1;
    msg_wait(n, hs, flags & MWMO_WAITALL != 0, ms)
}

/// ExitWindowsEx: Abmelden/Neustart der Linux-Sitzung durch ein Windows-Programm ist nicht
/// vorgesehen – Fehler wie bei fehlendem SE_SHUTDOWN_NAME-Recht.
extern "win64" fn ExitWindowsEx(flags: u32, _reason: u32) -> i32 {
    eprintln!("nocta-pe: Programm wollte Windows abmelden/neu starten (ExitWindowsEx {flags:#x}) – abgelehnt.");
    crate::teb::set_last_error(1314); // ERROR_PRIVILEGE_NOT_HELD
    0
}

unsafe extern "win64" fn RegisterWindowMessageW(s: usize) -> u32 {
    super::sysmisc::register_message(s, true)
}
unsafe extern "win64" fn RegisterWindowMessageA(s: usize) -> u32 {
    super::sysmisc::register_message(s, false)
}

extern "win64" fn WaitMessage() -> i32 {
    dispatch_sent();
    if try_get(0, 0, 0, false).is_none() {
        wait_for_message();
    }
    dispatch_sent();
    1
}

unsafe extern "win64" fn TranslateMessage(m: *const MSG) -> i32 {
    let m = &*m;
    if m.message != WM_KEYDOWN && m.message != WM_SYSKEYDOWN {
        return 0;
    }
    let key = (m.time, m.wparam, m.hwnd as u32);
    let text = ui(|u| {
        let q = u.pending_chars.get_mut(&key)?;
        let t = q.pop_front();
        if q.is_empty() {
            u.pending_chars.remove(&key);
        }
        t
    });
    let Some(text) = text else { return 0 };
    let cm = if m.message == WM_SYSKEYDOWN { WM_SYSCHAR } else { WM_CHAR };
    for c in text.encode_utf16() {
        ui(|u| {
            let pt = u.pointer;
            u.queues.entry(tid()).or_default().push_front(Msg {
                hwnd: m.hwnd,
                message: cm,
                wparam: c as usize,
                lparam: m.lparam,
                time: m.time,
                pt,
                mods: u.msg_mods,
            });
        });
    }
    1
}

unsafe fn dispatch(m: *const MSG) -> isize {
    let m = &*m;
    if m.message == WM_TIMER && m.lparam != 0 {
        // TIMERPROC(hwnd, WM_TIMER, id, time)
        crate::wow::call_app(m.lparam as usize, &[m.hwnd, WM_TIMER as usize, m.wparam, m.time as usize]);
        return 0;
    }
    if m.hwnd == 0 {
        return 0;
    }
    if crate::wow::calltrace() {
        eprintln!("nocta-pe/msg {:#x} {:#06x} wp={:#x} lp={:#x}", m.hwnd, m.message, m.wparam, m.lparam);
    }
    if m.message == WM_PAINT {
        return hooks::dispatching(|| send_paint(m.hwnd, m.wparam, m.lparam));
    }
    hooks::dispatching(|| send(m.hwnd, m.message, m.wparam, m.lparam))
}
/// WM_PAINT schicken. Hat die Prozedur nicht gezeichnet (kein BeginPaint), gilt das Fenster
/// trotzdem als gültig, sonst liefe die Nachrichtenschleife heiß.
fn send_paint(hwnd: usize, wp: usize, lp: isize) -> isize {
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&hwnd) {
            w.painted = false;
        }
    });
    let r = send(hwnd, WM_PAINT, wp, lp);
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&hwnd).filter(|w| !w.painted) {
            w.invalid = None;
        }
    });
    r
}
unsafe extern "win64" fn DispatchMessageA(m: *const MSG) -> isize {
    dispatch(m)
}
unsafe extern "win64" fn DispatchMessageW(m: *const MSG) -> isize {
    dispatch(m)
}

extern "win64" fn PostQuitMessage(code: i32) {
    ui(|u| {
        u.quit.insert(tid(), code);
    });
    wake();
}
extern "win64" fn PostMessageA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> i32 {
    post(hwnd, msg, wp, lp) as i32
}
extern "win64" fn PostMessageW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> i32 {
    post(hwnd, msg, wp, lp) as i32
}
pub(crate) fn post_thread(t: u32, msg: u32, wp: usize, lp: isize) -> bool {
    PostThreadMessageA(t, msg, wp, lp) != 0
}
extern "win64" fn PostThreadMessageA(t: u32, msg: u32, wp: usize, lp: isize) -> i32 {
    ui(|u| {
        let pt = u.pointer;
        u.queues.entry(t).or_default().push_back(Msg { hwnd: 0, message: msg, wparam: wp, lparam: lp, time: now_ms(), pt, mods: 0 });
    });
    wake();
    1
}

/// SendMessage an ein Fenster eines anderen Threads: Die Nachricht wird beim Zielthread
/// eingereiht und dort beim nächsten GetMessage/PeekMessage/WaitMessage (bzw. während er selbst
/// auf eine Antwort wartet) ausgeführt; der Absender wartet auf das Ergebnis. Währenddessen
/// bearbeitet er an ihn gesendete Nachrichten, damit gegenseitiges Senden nicht verklemmt –
/// wie unter Windows. `timeout`: SendMessageTimeout (None = unbegrenzt).
fn send_to_thread(target: u32, hwnd: usize, msg: u32, wp: usize, lp: isize, wide: bool, timeout: Option<Duration>) -> Option<isize> {
    let reply: Reply = std::sync::Arc::new((Mutex::new(None), std::sync::Condvar::new()));
    ui(|u| u.sent.entry(target).or_default().push_back(Sent { hwnd, msg, wp, lp, wide, reply: reply.clone() }));
    wake();
    let deadline = timeout.map(|t| Instant::now() + t);
    loop {
        {
            let (m, cv) = &*reply;
            let g = m.lock().unwrap();
            if let Some(r) = *g {
                return Some(r);
            }
            let (g, _) = cv.wait_timeout(g, Duration::from_millis(5)).unwrap();
            if let Some(r) = *g {
                return Some(r);
            }
        }
        dispatch_sent();
        if deadline.is_some_and(|d| Instant::now() >= d) {
            // Nicht mehr zustellen, falls noch nicht begonnen
            ui(|u| {
                if let Some(q) = u.sent.get_mut(&target) {
                    q.retain(|s| !std::sync::Arc::ptr_eq(&s.reply, &reply));
                }
            });
            let done = *reply.0.lock().unwrap();
            return done;
        }
        if !ui(|u| u.wnds.contains_key(&hwnd)) {
            // Fenster (oder Thread) ist weg: wie Windows mit 0 zurückkehren
            return Some(0);
        }
    }
}

/// An diesen Thread gesendete Nachrichten ausführen und beantworten.
fn dispatch_sent() {
    let me = tid();
    loop {
        let Some(s) = ui(|u| u.sent.get_mut(&me).and_then(|q| q.pop_front())) else { return };
        let r = controls::with_charset(s.wide, || send(s.hwnd, s.msg, s.wp, s.lp));
        let (m, cv) = &*s.reply;
        *m.lock().unwrap() = Some(r);
        cv.notify_all();
    }
}

/// SendMessageTimeout: wie SendMessage, bei anderem Thread mit Zeitgrenze. SMTO_ABORTIFHUNG
/// und SMTO_BLOCK ändern bei uns nichts (wir erkennen keine „hängenden“ Threads).
#[allow(clippy::too_many_arguments)]
fn send_timeout(hwnd: usize, msg: u32, wp: usize, lp: isize, timeout_ms: u32, result: *mut usize, wide: bool) -> isize {
    let owner = ui(|u| u.wnds.get(&hwnd).map(|w| w.tid));
    let r = match owner {
        None => match ipc::foreign_slot(hwnd) {
            Some(n) => ipc::send(n, hwnd, msg, wp, lp, wide, Some(Duration::from_millis(timeout_ms.max(1) as u64))),
            None => {
                teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
                return 0;
            }
        },
        Some(t) if t != tid() => send_to_thread(t, hwnd, msg, wp, lp, wide, Some(Duration::from_millis(timeout_ms as u64))),
        Some(_) => Some(controls::with_charset(wide, || send(hwnd, msg, wp, lp))),
    };
    match r {
        Some(v) => {
            if !result.is_null() {
                // SAFETY: DWORD_PTR-Ausgabe des Programms
                unsafe { crate::wow::put_ptr(result as *mut u8, v as usize) };
            }
            1
        }
        None => {
            teb::set_last_error(1460); // ERROR_TIMEOUT
            0
        }
    }
}
extern "win64" fn SendMessageTimeoutW(hwnd: usize, msg: u32, wp: usize, lp: isize, _flags: u32, ms: u32, result: *mut usize) -> isize {
    send_timeout(hwnd, msg, wp, lp, ms, result, true)
}
extern "win64" fn SendMessageTimeoutA(hwnd: usize, msg: u32, wp: usize, lp: isize, _flags: u32, ms: u32, result: *mut usize) -> isize {
    send_timeout(hwnd, msg, wp, lp, ms, result, false)
}

fn send_checked(hwnd: usize, msg: u32, wp: usize, lp: isize, wide: bool) -> isize {
    let owner = ui(|u| u.wnds.get(&hwnd).map(|w| w.tid));
    match owner {
        None => match ipc::foreign_slot(hwnd) {
            Some(n) => ipc::send(n, hwnd, msg, wp, lp, wide, None).unwrap_or(0),
            None => {
                teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
                0
            }
        },
        Some(t) if t != tid() => send_to_thread(t, hwnd, msg, wp, lp, wide, None).unwrap_or(0),
        Some(_) => controls::with_charset(wide, || send(hwnd, msg, wp, lp)),
    }
}
extern "win64" fn SendMessageA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    send_checked(hwnd, msg, wp, lp, false)
}
extern "win64" fn SendMessageW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    send_checked(hwnd, msg, wp, lp, true)
}
extern "win64" fn CallWindowProcA(f: usize, hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    wow32::call_proc(f, hwnd, msg, wp, lp)
}

// ---- Fensterverwaltung -------------------------------------------------------------------------

extern "win64" fn ShowWindow(hwnd: usize, cmd: i32) -> i32 {
    frame::show_command(hwnd, cmd) as i32
}
extern "win64" fn UpdateWindow(hwnd: usize) -> i32 {
    let invalid = ui(|u| u.wnds.get(&hwnd).map(|w| w.invalid.is_some() && w.visible));
    match invalid {
        None => 0,
        Some(true) => {
            send_paint(hwnd, 0, 0);
            1
        }
        Some(false) => 1,
    }
}
extern "win64" fn DestroyWindow(hwnd: usize) -> i32 {
    destroy(hwnd) as i32
}
pub(super) extern "win64" fn IsWindow(hwnd: usize) -> i32 {
    (hwnd == DESKTOP || is_window(hwnd)) as i32
}
extern "win64" fn IsWindowVisible(hwnd: usize) -> i32 {
    ui(|u| u.wnds.get(&hwnd).map(|w| w.visible)).or_else(|| ipc::state(hwnd).map(|s| s.visible)).unwrap_or(false) as i32
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

unsafe extern "win64" fn GetClientRect(hwnd: usize, r: *mut Rect) -> i32 {
    match client_size(hwnd).or_else(|| ipc::state(hwnd).map(|s| s.client)) {
        Some((cw, ch)) => {
            *r = Rect { l: 0, t: 0, r: cw, b: ch };
            1
        }
        None => {
            teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
            0
        }
    }
}
/// GetWindowRect: Bildschirmkoordinaten wie unter Windows – bei Kindfenstern also samt der Lage
/// des Eltern-Client-Bereichs (VCL rechnet die Lage verschachtelter Steuerelemente mit
/// MapWindowPoints daraus zurück; Elternlage vergessen = negative Koordinaten).
unsafe extern "win64" fn GetWindowRect(hwnd: usize, r: *mut Rect) -> i32 {
    match ui(|u| {
        u.wnds.get(&hwnd).map(|w| {
            let (ox, oy) = if w.style & WS_CHILD != 0 { client_origin(u, w.parent) } else { (0, 0) };
            (w.x + ox, w.y + oy, w.cw, w.ch, nc_size(w.style, w.bars), w.menu)
        })
    }) {
        Some((x, y, cw, ch, (l, t, rr, b), menu)) => {
            let bar = if menu != 0 { menus::MENU_H } else { 0 };
            *r = Rect { l: x, t: y, r: x + cw + l + rr, b: y + ch + t + b + bar };
            1
        }
        None => match ipc::state(hwnd).map(|s| s.outer) {
            Some((l, t, rr, b)) => {
                *r = Rect { l, t, r: rr, b };
                1
            }
            None => 0,
        },
    }
}
unsafe extern "win64" fn AdjustWindowRect(r: *mut Rect, style: u32, menu: i32) -> i32 {
    let (l, t, rr, b) = frame_size(style);
    let x = &mut *r;
    x.l -= l;
    x.t -= t + if menu != 0 { menus::MENU_H } else { 0 };
    x.r += rr;
    x.b += b;
    1
}
unsafe extern "win64" fn AdjustWindowRectEx(r: *mut Rect, style: u32, menu: i32, _ex: u32) -> i32 {
    AdjustWindowRect(r, style, menu)
}

extern "win64" fn MoveWindow(hwnd: usize, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32 {
    const SWP_NOZORDER: u32 = 4;
    const SWP_NOACTIVATE: u32 = 0x10;
    const SWP_NOREDRAW: u32 = 8;
    set_window_pos(hwnd, 0, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | if repaint == 0 { SWP_NOREDRAW } else { 0 })
}

const WM_WINDOWPOSCHANGING: u32 = 0x0046;
const WM_WINDOWPOSCHANGED: u32 = 0x0047;
const SWP_NOSIZE: u32 = 1;
const SWP_NOMOVE: u32 = 2;
const SWP_NOZORDER: u32 = 4;
const SWP_NOREDRAW: u32 = 8;
const SWP_SHOWWINDOW: u32 = 0x40;
const SWP_HIDEWINDOW: u32 = 0x80;
const SWP_NOSENDCHANGING: u32 = 0x400;
const SWP_FRAMECHANGED: u32 = 0x20;
const SWP_NOCLIENTSIZE: u32 = 0x800;
const SWP_NOCLIENTMOVE: u32 = 0x1000;

/// WINDOWPOS im Speicherlayout des Programms (unter 2 GiB für 32 Bit): Zeiger, Feld-Versätze
struct WinPos(*mut u8);
impl WinPos {
    fn new(hwnd: usize, after: usize, r: (i32, i32, i32, i32), flags: u32) -> Option<WinPos> {
        // SAFETY: 40 Byte vom Heap des Programms, danach nur über die Versätze unten beschrieben
        let p = unsafe { super::heap::malloc(40) };
        if p.is_null() {
            return None;
        }
        let w = WinPos(p);
        w.set(hwnd, after, r, flags);
        Some(w)
    }
    fn off(&self) -> (usize, usize) {
        let ps = crate::wow::ptr_size();
        (2 * ps, 2 * ps + 16) // x, y, cx, cy ab 2*ps; flags danach
    }
    fn set(&self, hwnd: usize, after: usize, r: (i32, i32, i32, i32), flags: u32) {
        let ps = crate::wow::ptr_size();
        let (o, of) = self.off();
        // SAFETY: Puffer aus new() (40 Byte)
        unsafe {
            crate::wow::put_ptr(self.0, hwnd);
            crate::wow::put_ptr(self.0.add(ps), after);
            for (i, v) in [r.0, r.1, r.2, r.3].into_iter().enumerate() {
                (self.0.add(o + 4 * i) as *mut i32).write_unaligned(v);
            }
            (self.0.add(of) as *mut u32).write_unaligned(flags);
        }
    }
    fn get(&self) -> ((i32, i32, i32, i32), u32, usize) {
        let ps = crate::wow::ptr_size();
        let (o, of) = self.off();
        // SAFETY: Puffer aus new()
        unsafe {
            let v = |i: usize| (self.0.add(o + 4 * i) as *const i32).read_unaligned();
            ((v(0), v(1), v(2), v(3)), (self.0.add(of) as *const u32).read_unaligned(), crate::wow::get_ptr(self.0.add(ps)))
        }
    }
}
impl Drop for WinPos {
    fn drop(&mut self) {
        // SAFETY: aus heap::malloc
        unsafe { super::heap::free(self.0) };
    }
}

/// WM_NCCALCSIZE für ein Fenster mit WS_VSCROLL/WS_HSCROLL und der künftigen Lage: Das Programm
/// entscheidet, ob neben der Clientfläche Platz für die Leisten bleibt. Browser setzen die Stile nur,
/// damit Touchpads Bildlauf schicken, und zeichnen ihre Leisten selbst.
fn calc_bars(hwnd: usize, x: i32, y: i32, w: i32, h: i32) {
    let Some((style, menu)) = ui(|u| u.wnds.get(&hwnd).map(|w| (w.style, w.menu))) else { return };
    let (vs, hs) = scroll::nc_bars(style);
    let mut bars = (vs, hs);
    if bars != (0, 0) {
        // RECT vorn in einem Block, den auch 32-Bit-Programme erreichen
        let Some(p) = WinPos::new(0, 0, (0, 0, 0, 0), 0) else { return };
        let rc = p.0 as *mut Rect;
        let (l, t, r, b) = frame_size(style);
        // SAFETY: 40 Byte vom Heap des Programms, RECT belegt die ersten 16
        let inner = unsafe {
            rc.write_unaligned(Rect { l: x, t: y, r: x + w, b: y + h });
            send(hwnd, WM_NCCALCSIZE, 0, rc as isize);
            rc.read_unaligned()
        };
        let bar_h = if menu != 0 { menus::MENU_H } else { 0 };
        // Ohne den Rahmen, den Nocta selbst zeichnet
        let left = (w - l - r - (inner.r - inner.l), h - t - b - bar_h - (inner.b - inner.t));
        bars = (if left.0 >= vs { vs } else { 0 }, if left.1 >= hs { hs } else { 0 });
    }
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&hwnd) {
            w.bars = bars;
        }
    });
}

/// Gemeinsamer Kern von SetWindowPos/MoveWindow/EndDeferWindowPos wie unter Windows:
/// WM_WINDOWPOSCHANGING (das Programm darf Lage, Größe und Flags ändern), anwenden,
/// WM_WINDOWPOSCHANGED; DefWindowProc macht daraus WM_SIZE/WM_MOVE.
fn set_window_pos(hwnd: usize, after: usize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32 {
    if std::env::var_os("NOCTA_PE_TRACE").is_some_and(|v| v == "2") {
        let c = ui(|u| {
            u.wnds.get(&hwnd).map(|w| u.classes.iter().find(|c| c.atom == w.class_atom).map(|c| c.name.clone()).unwrap_or_default())
        });
        eprintln!("nocta-pe: SetWindowPos({hwnd:#x} {}) → {x},{y} {w}×{h} Flags {flags:#x}", c.unwrap_or_default());
    }
    let outer = || {
        ui(|u| {
            u.wnds.get(&hwnd).map(|wn| {
                let (l, t, r, b) = nc_size(wn.style, wn.bars);
                (wn.x, wn.y, wn.cw + l + r, wn.ch + t + b)
            })
        })
    };
    let Some((cx, cy, cw, ch)) = outer() else {
        teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
        return 0;
    };
    let (nx, ny) = if flags & SWP_NOMOVE != 0 { (cx, cy) } else { (x, y) };
    let (nw, nh) = if flags & SWP_NOSIZE != 0 { (cw, ch) } else { (w.max(0), h.max(0)) };
    let wp = WinPos::new(hwnd, after, (nx, ny, nw, nh), flags);
    let ((nx, ny, nw, nh), flags, after) = match &wp {
        Some(p) if flags & SWP_NOSENDCHANGING == 0 => {
            send(hwnd, WM_WINDOWPOSCHANGING, 0, p.0 as isize);
            let (r, f, a) = p.get();
            // Was das Programm nicht ändern soll, bleibt
            let (rx, ry) = if f & SWP_NOMOVE != 0 { (cx, cy) } else { (r.0, r.1) };
            // Chromium nimmt in dieser Nachricht die Titelleiste aus dem Stil; die Außengröße danach zählt,
            // sonst wüchse der Inhalt jedes Mal um ihre Höhe
            let (_, _, cw, ch) = outer().unwrap_or((cx, cy, cw, ch));
            let (rw, rh) = if f & SWP_NOSIZE != 0 { (cw, ch) } else { (r.2.max(0), r.3.max(0)) };
            ((rx, ry, rw, rh), f, a)
        }
        _ => ((nx, ny, nw, nh), flags, after),
    };
    if (nw, nh) != (cw, ch) || flags & SWP_FRAMECHANGED != 0 {
        calc_bars(hwnd, nx, ny, nw, nh);
    }
    let r = ui(|u| {
        let wnd = u.wnds.get_mut(&hwnd)?;
        let (l, t, rr, b) = nc_size(wnd.style, wnd.bars);
        let (ncw, nch) = ((nw - l - rr).max(0), (nh - t - b).max(0));
        let moved = nx != wnd.x || ny != wnd.y;
        wnd.x = nx;
        wnd.y = ny;
        let resized = ncw != wnd.cw || nch != wnd.ch;
        if resized {
            wnd.cw = ncw;
            wnd.ch = nch;
            wnd.buf = vec![0xFFFFFF; (ncw * nch) as usize];
        }
        if flags & SWP_NOREDRAW == 0 || resized {
            wnd.invalid = Some((0, 0, ncw, nch));
            wnd.erase = true;
        }
        if moved || resized {
            popups::moved(u, hwnd);
        }
        Some((moved, resized))
    });
    let Some((moved, resized)) = r else { return 0 };
    if flags & SWP_NOZORDER == 0 {
        ui(|u| set_z(u, hwnd, after));
        flush_window(hwnd);
    }
    if flags & SWP_SHOWWINDOW != 0 {
        show(hwnd, true);
    }
    if flags & SWP_HIDEWINDOW != 0 {
        show(hwnd, false);
    }
    let done = flags | if resized { 0 } else { SWP_NOCLIENTSIZE } | if moved { 0 } else { SWP_NOCLIENTMOVE };
    match &wp {
        Some(p) => {
            p.set(hwnd, after, (nx, ny, nw, nh), done);
            send(hwnd, WM_WINDOWPOSCHANGED, 0, p.0 as isize);
        }
        None => windowpos_changed(hwnd, done),
    }
    1
}

/// DefWindowProc(WM_WINDOWPOSCHANGED): WM_SIZE und WM_MOVE mit Clientgröße bzw. -ursprung
fn windowpos_changed(hwnd: usize, flags: u32) {
    let Some((cw, ch, x, y)) = ui(|u| u.wnds.get(&hwnd).map(|w| (w.cw, w.ch, w.x, w.y))) else { return };
    if flags & SWP_NOCLIENTSIZE == 0 {
        let kind = ui(|u| u.wnds.get(&hwnd).map_or(0, frame::size_kind));
        send(hwnd, WM_SIZE, kind, mk_lparam(cw, ch));
    }
    if flags & SWP_NOCLIENTMOVE == 0 {
        send(hwnd, WM_MOVE, 0, mk_lparam(x, y));
    }
}

extern "win64" fn SetWindowPos(hwnd: usize, after: usize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32 {
    set_window_pos(hwnd, after, x, y, w, h, flags)
}

unsafe extern "win64" fn SetWindowTextA(hwnd: usize, t: *const u8) -> i32 {
    controls::with_charset(false, || send_checked(hwnd, WM_SETTEXT, 0, t as isize, false)) as i32
}
unsafe extern "win64" fn SetWindowTextW(hwnd: usize, t: *const u16) -> i32 {
    controls::with_charset(true, || send_checked(hwnd, WM_SETTEXT, 0, t as isize, true)) as i32
}
/// GetWindowText schickt wie Windows WM_GETTEXT, wenn das Fenster zum aufrufenden Thread gehört
/// (Steuerelemente wie COMBOBOX liefern so ihren eigentlichen Text); sonst der gespeicherte Titel.
fn own_window(hwnd: usize) -> bool {
    ui(|u| u.wnds.get(&hwnd).is_some_and(|w| w.tid == tid()))
}
/// Titel eines Fensters, auch aus einem anderen Prozess
fn title_of(hwnd: usize) -> String {
    ui(|u| u.wnds.get(&hwnd).map(|w| w.title.clone())).or_else(|| ipc::state(hwnd).map(|s| s.title)).unwrap_or_default()
}
unsafe extern "win64" fn GetWindowTextA(hwnd: usize, buf: *mut u8, max: i32) -> i32 {
    if own_window(hwnd) {
        if max <= 0 || buf.is_null() {
            return 0;
        }
        return send_checked(hwnd, WM_GETTEXT, max as usize, buf as isize, false) as i32;
    }
    let t = title_of(hwnd);
    copy_text_out(&t, buf as usize, max.max(0) as usize, false) as i32
}
unsafe extern "win64" fn GetWindowTextW(hwnd: usize, buf: *mut u16, max: i32) -> i32 {
    if own_window(hwnd) {
        if max <= 0 || buf.is_null() {
            return 0;
        }
        return send_checked(hwnd, WM_GETTEXT, max as usize, buf as isize, true) as i32;
    }
    let t = title_of(hwnd);
    copy_text_out(&t, buf as usize, max.max(0) as usize, true) as i32
}
extern "win64" fn GetWindowTextLengthA(hwnd: usize) -> i32 {
    if own_window(hwnd) {
        return send_checked(hwnd, WM_GETTEXTLENGTH, 0, 0, false) as i32;
    }
    title_of(hwnd).len() as i32
}
extern "win64" fn GetWindowTextLengthW(hwnd: usize) -> i32 {
    if own_window(hwnd) {
        return send_checked(hwnd, WM_GETTEXTLENGTH, 0, 0, true) as i32;
    }
    title_of(hwnd).encode_utf16().count() as i32
}

pub(super) fn get_long(hwnd: usize, idx: i32) -> isize {
    if matches!(idx, GWL_STYLE | GWL_EXSTYLE) {
        if let Some(s) = ipc::state(hwnd) {
            return if idx == GWL_STYLE { s.style } else { s.exstyle } as i32 as isize;
        }
    }
    ui(|u| {
        let Some(w) = u.wnds.get(&hwnd) else {
            teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
            return 0;
        };
        match idx {
            GWL_STYLE => (w.style | if w.visible { WS_VISIBLE } else { 0 }) as i32 as isize,
            GWL_EXSTYLE => w.exstyle as isize,
            GWLP_WNDPROC => w.wndproc as isize,
            GWLP_HINSTANCE => w.instance as isize,
            GWLP_HWNDPARENT => w.parent as isize,
            GWLP_ID => w.id as isize,
            GWLP_USERDATA => w.userdata,
            i if i >= 0 && (i as usize) + 8 <= w.extra.len() => {
                isize::from_le_bytes(w.extra[i as usize..i as usize + 8].try_into().unwrap())
            }
            i if i >= 0 && (i as usize) + 4 <= w.extra.len() => {
                i32::from_le_bytes(w.extra[i as usize..i as usize + 4].try_into().unwrap()) as isize
            }
            _ => {
                teb::set_last_error(1413); // ERROR_INVALID_INDEX
                0
            }
        }
    })
}
pub(super) fn set_long(hwnd: usize, idx: i32, v: isize, size: usize) -> isize {
    ui(|u| {
        let Some(w) = u.wnds.get_mut(&hwnd) else {
            teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
            return 0;
        };
        let old;
        match idx {
            GWL_STYLE => {
                old = w.style as isize;
                w.style = v as u32 & !WS_VISIBLE;
            }
            GWL_EXSTYLE => {
                old = w.exstyle as isize;
                w.exstyle = v as u32;
            }
            GWLP_WNDPROC => {
                old = w.wndproc as isize;
                w.wndproc = v as usize;
            }
            GWLP_ID => {
                old = w.id as isize;
                w.id = v as usize;
            }
            GWLP_USERDATA => {
                old = w.userdata;
                w.userdata = v;
            }
            i if i >= 0 && (i as usize) + size <= w.extra.len() => {
                let r = &mut w.extra[i as usize..i as usize + size];
                old = if size == 8 {
                    isize::from_le_bytes(r[..8].try_into().unwrap())
                } else {
                    i32::from_le_bytes(r[..4].try_into().unwrap()) as isize
                };
                r.copy_from_slice(&v.to_le_bytes()[..size]);
            }
            _ => {
                teb::set_last_error(1413);
                return 0;
            }
        }
        old
    })
}
extern "win64" fn GetWindowLongPtrA(hwnd: usize, idx: i32) -> isize {
    get_long(hwnd, idx)
}
extern "win64" fn SetWindowLongPtrA(hwnd: usize, idx: i32, v: isize) -> isize {
    set_long(hwnd, idx, v, 8)
}
extern "win64" fn GetWindowLongA(hwnd: usize, idx: i32) -> i32 {
    get_long(hwnd, idx) as i32
}
extern "win64" fn SetWindowLongA(hwnd: usize, idx: i32, v: i32) -> i32 {
    set_long(hwnd, idx, v as isize, 4) as i32
}

extern "win64" fn GetParent(hwnd: usize) -> usize {
    ui(|u| u.wnds.get(&hwnd).map(|w| w.parent)).or_else(|| ipc::state(hwnd).map(|s| s.parent)).unwrap_or(0)
}
extern "win64" fn GetDlgCtrlID(hwnd: usize) -> i32 {
    ui(|u| u.wnds.get(&hwnd).map_or(0, |w| w.id as i32))
}
extern "win64" fn GetDlgItem(parent: usize, id: i32) -> usize {
    ui(|u| u.wnds.iter().find(|(_, w)| w.parent == parent && w.id == id as usize).map_or(0, |(h, _)| *h))
}
extern "win64" fn GetFocus() -> usize {
    ui(|u| u.focus)
}
extern "win64" fn SetFocus(hwnd: usize) -> usize {
    let old = ui(|u| std::mem::replace(&mut u.focus, hwnd));
    if old == hwnd {
        // Hat schon den Fokus: Windows schickt dann keine Nachrichten
        return old;
    }
    if old != 0 {
        send(old, WM_KILLFOCUS, hwnd, 0);
    }
    if hwnd != 0 {
        send(hwnd, WM_SETFOCUS, old, 0);
    }
    old
}
extern "win64" fn GetActiveWindow() -> usize {
    ui(|u| u.active)
}
extern "win64" fn GetForegroundWindow() -> usize {
    ui(|u| u.active)
}
extern "win64" fn SetForegroundWindow(_hwnd: usize) -> i32 {
    // Wayland erlaubt Programmen nicht, sich selbst nach vorne zu holen
    0
}
extern "win64" fn SetCapture(hwnd: usize) -> usize {
    ui(|u| std::mem::replace(&mut u.capture, hwnd))
}
extern "win64" fn ReleaseCapture() -> i32 {
    ui(|u| u.capture = 0);
    1
}
extern "win64" fn GetCapture() -> usize {
    ui(|u| u.capture)
}
/// Liefert, ob das Fenster vorher gesperrt war (wie Windows).
extern "win64" fn EnableWindow(hwnd: usize, en: i32) -> i32 {
    let was = ui(|u| {
        let w = u.wnds.get_mut(&hwnd)?;
        let was = w.style & controls_ws_disabled() != 0;
        if en != 0 {
            w.style &= !controls_ws_disabled();
        } else {
            w.style |= controls_ws_disabled();
            if u.focus == hwnd {
                u.focus = 0;
            }
        }
        Some(was)
    });
    match was {
        Some(was) => {
            if was != (en == 0) {
                send(hwnd, controls::WM_ENABLE, (en != 0) as usize, 0);
            }
            was as i32
        }
        None => {
            teb::set_last_error(ERROR_INVALID_WINDOW_HANDLE);
            0
        }
    }
}
extern "win64" fn IsWindowEnabled(hwnd: usize) -> i32 {
    ui(|u| u.wnds.get(&hwnd).map(|w| w.style))
        .or_else(|| ipc::state(hwnd).map(|s| s.style))
        .is_some_and(|style| style & controls_ws_disabled() == 0) as i32
}

// ---- Ungültige Bereiche und Malen ----------------------------------------------------------------

unsafe extern "win64" fn InvalidateRect(hwnd: usize, r: *const Rect, erase: i32) -> i32 {
    let ok = ui(|u| {
        let targets: Vec<usize> = if hwnd == 0 { u.wnds.keys().copied().collect() } else { vec![hwnd] };
        let mut any = false;
        for h in targets {
            if let Some(w) = u.wnds.get_mut(&h) {
                let nr = if r.is_null() { (0, 0, w.cw, w.ch) } else { ((*r).l, (*r).t, (*r).r, (*r).b) };
                w.invalid = Some(match w.invalid {
                    Some(o) => (o.0.min(nr.0), o.1.min(nr.1), o.2.max(nr.2), o.3.max(nr.3)),
                    None => nr,
                });
                w.erase |= erase != 0;
                any = true;
            }
        }
        any
    });
    wake();
    ok as i32
}
/// Region als umschließendes Rechteck: `invalid` kennt nur Rechtecke, es wird höchstens zu viel gemalt
unsafe extern "win64" fn InvalidateRgn(hwnd: usize, rgn: usize, erase: i32) -> i32 {
    match super::gdi32::region_box(rgn) {
        None => InvalidateRect(hwnd, std::ptr::null(), erase),
        Some(r) if r.0 >= r.2 || r.1 >= r.3 => is_window(hwnd) as i32,
        Some(r) => InvalidateRect(hwnd, &Rect { l: r.0, t: r.1, r: r.2, b: r.3 }, erase),
    }
}
unsafe extern "win64" fn ValidateRect(hwnd: usize, _r: *const Rect) -> i32 {
    ui(|u| {
        if let Some(w) = u.wnds.get_mut(&hwnd) {
            w.invalid = None;
            w.painted = true;
        }
    });
    1
}

/// PAINTSTRUCT (x64): hdc 0, fErase 8, rcPaint 12..28, fRestore, fIncUpdate, rgbReserved[32] → 72 Bytes
pub unsafe extern "win64" fn BeginPaint(hwnd: usize, ps: *mut u8) -> usize {
    let info = ui(|u| {
        u.wnds.get_mut(&hwnd).map(|w| {
            w.painted = true;
            let r = w.invalid.take().unwrap_or((0, 0, w.cw, w.ch));
            let erase = std::mem::take(&mut w.erase);
            (r, erase)
        })
    });
    let Some((r, erase)) = info else { return 0 };
    let dc = super::gdi32::window_dc(hwnd, true);
    // Wie unter Windows ist der Zeichen-DC auf den ungültigen Bereich beschnitten; sonst wäre
    // nach ScrollWindowEx der verschobene Inhalt weg
    super::gdi32::clip_dc(dc, r);
    if erase {
        // WM_ERASEBKGND bekommt den Zeichen-DC in wParam (VCL/TBX zeichnen damit selbst)
        ERASE_RECT.with(|e| e.set(Some(r)));
        send(hwnd, WM_ERASEBKGND, dc, 0);
        ERASE_RECT.with(|e| e.set(None));
    }
    if !ps.is_null() {
        std::ptr::write_bytes(ps, 0, 72);
        *(ps as *mut usize) = dc;
        *(ps.add(8) as *mut i32) = erase as i32;
        let rc = ps.add(12) as *mut i32;
        *rc = r.0;
        *rc.add(1) = r.1;
        *rc.add(2) = r.2;
        *rc.add(3) = r.3;
    }
    dc
}
pub unsafe extern "win64" fn EndPaint(hwnd: usize, ps: *const u8) -> i32 {
    if !ps.is_null() {
        super::gdi32::release_dc(*(ps as *const usize));
    }
    flush_window(hwnd);
    1
}

// ---- Zeitgeber --------------------------------------------------------------------------------

extern "win64" fn SetTimer(hwnd: usize, id: usize, ms: u32, proc_: usize) -> usize {
    let interval = Duration::from_millis(ms.max(10) as u64);
    let id = ui(|u| {
        let id = if hwnd == 0 { u.timers.iter().map(|t| t.id).max().unwrap_or(0x7000) + 1 } else { id };
        u.timers.retain(|t| !(t.hwnd == hwnd && t.id == id));
        u.timers.push(Timer { hwnd, id, interval, next: Instant::now() + interval, proc_, tid: tid() });
        id
    });
    wake();
    id
}
/// Toleranz zum Zusammenlegen von Weckzeiten: Ein Hinweis zum Stromsparen, der Zeitgeber bleibt genau
extern "win64" fn SetCoalescableTimer(hwnd: usize, id: usize, ms: u32, proc_: usize, _tolerance: u32) -> usize {
    SetTimer(hwnd, id, ms, proc_)
}
extern "win64" fn KillTimer(hwnd: usize, id: usize) -> i32 {
    ui(|u| {
        let n = u.timers.len();
        u.timers.retain(|t| !(t.hwnd == hwnd && t.id == id));
        (u.timers.len() != n) as i32
    })
}

// ---- System -----------------------------------------------------------------------------------

pub(crate) fn system_metric(i: i32) -> i32 {
    GetSystemMetrics(i)
}
pub(crate) unsafe fn adjust_window_rect(r: *mut u8, style: u32, menu: i32, ex: u32) -> i32 {
    AdjustWindowRectEx(r as *mut Rect, style, menu, ex)
}

/// Bildschirmgröße für Windows-Programme (wie SM_CXSCREEN/SM_CYSCREEN)
pub(crate) fn screen_size() -> (i32, i32) {
    (GetSystemMetrics(0), GetSystemMetrics(1))
}
/// Größe des Hauptbildschirms und des Rechtecks um alle Bildschirme: (x, y, Breite, Höhe)
fn virtual_screen() -> (i32, i32, i32, i32) {
    let all = super::display::screens();
    let min = |f: fn(&super::display::Screen) -> i32| all.iter().map(f).min().unwrap_or(0);
    let max = |f: fn(&super::display::Screen) -> i32| all.iter().map(f).max().unwrap_or(0);
    let (x, y) = (min(|s| s.x), min(|s| s.y));
    (x, y, max(|s| s.x + s.w) - x, max(|s| s.y + s.h) - y)
}
/// Breite der Bildlaufleisten
pub(crate) fn scroll_size() -> i32 {
    scroll::SB_SIZE
}

extern "win64" fn GetSystemMetrics(i: i32) -> i32 {
    match i {
        0 | 16 => super::display::screens()[0].w, // SM_CXSCREEN, SM_CXFULLSCREEN
        1 => super::display::screens()[0].h,      // SM_CYSCREEN
        4 => SM_CYCAPTION,
        5 | 6 => 1,                                          // SM_CXBORDER/SM_CYBORDER
        7 | 8 => 3,                                          // SM_CXFIXEDFRAME
        32 | 33 => 4,                                        // SM_CXFRAME
        11 | 12 => 32,                                       // SM_CXICON
        13 | 14 => 32,                                       // SM_CXCURSOR
        49 | 50 => 16,                                       // SM_CXSMICON
        17 => super::display::screens()[0].h - SM_CYCAPTION, // SM_CYFULLSCREEN
        76 => virtual_screen().0,                            // SM_XVIRTUALSCREEN
        77 => virtual_screen().1,
        78 => virtual_screen().2, // SM_CXVIRTUALSCREEN
        79 => virtual_screen().3,
        80 => super::display::screens().len() as i32, // SM_CMONITORS
        19 => 1,                                      // SM_MOUSEPRESENT
        43 => 3,                                      // SM_CMOUSEBUTTONS
        2 | 3 | 20 | 21 => scroll::SB_SIZE,           // SM_CXVSCROLL, SM_CYHSCROLL, SM_CYVSCROLL, SM_CXHSCROLL
        9 | 10 => scroll::SB_SIZE,                    // SM_CYVTHUMB, SM_CXHTHUMB
        _ => 0,
    }
}

extern "win64" fn SetCursor(c: usize) -> usize {
    wndmisc::set_cursor(c)
}
unsafe extern "win64" fn GetCursorPos(p: *mut [i32; 2]) -> i32 {
    let (x, y) = ui(|u| u.pointer);
    *p = [x, y];
    1
}
/// Rohe Mausdaten (WM_INPUT) gibt es noch nicht (KI-PE-052); Programme nehmen dann die üblichen
/// Mausnachrichten
extern "win64" fn RegisterRawInputDevices(_devices: usize, _n: u32, _size: u32) -> i32 {
    teb::set_last_error(50); // ERROR_NOT_SUPPORTED
    0
}
/// Programme sehen durchgehend 96 dpi: physische und logische Koordinaten sind gleich
unsafe extern "win64" fn GetPhysicalCursorPos(p: *mut [i32; 2]) -> i32 {
    GetCursorPos(p)
}
/// Lage des Client-Bereichs von `h` in „Bildschirm“-Koordinaten. Unter Wayland gibt es keine
/// Bildschirmkoordinaten; als Bildschirm gilt der Client-Bereich des obersten Fensters (dort führt
/// auch der Zeiger seine Position). Für Kindfenster werden die Versätze bis dorthin aufsummiert.
fn client_origin(u: &Ui, mut h: usize) -> (i32, i32) {
    let (mut x, mut y) = (0, 0);
    while let Some(w) = u.wnds.get(&h) {
        if w.style & WS_CHILD == 0 {
            let (ox, oy) = popups::origin(w);
            return (x + ox, y + oy);
        }
        x += w.x;
        y += w.y;
        h = w.parent;
    }
    (x, y)
}
/// Lage des Client-Bereichs in Bildschirmkoordinaten (für gdi32)
pub(crate) fn screen_offset(hwnd: usize) -> (i32, i32) {
    ui(|u| client_origin(u, hwnd))
}
unsafe extern "win64" fn ScreenToClient(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    if p.is_null() {
        return 0;
    }
    let (ox, oy) = ui(|u| client_origin(u, hwnd));
    (*p)[0] -= ox;
    (*p)[1] -= oy;
    1
}
unsafe extern "win64" fn ClientToScreen(hwnd: usize, p: *mut [i32; 2]) -> i32 {
    if p.is_null() {
        return 0;
    }
    let (ox, oy) = ui(|u| client_origin(u, hwnd));
    (*p)[0] += ox;
    (*p)[1] += oy;
    1
}
/// Punkte von einem Fenster ins andere umrechnen (0 = Bildschirm); Rückgabe MAKELONG(dx, dy).
/// Ein RECT sind zwei Punkte (cPoints = 2).
unsafe extern "win64" fn MapWindowPoints(from: usize, to: usize, pts: *mut [i32; 2], n: u32) -> i32 {
    let (dx, dy) = ui(|u| {
        let a = if from == 0 { (0, 0) } else { client_origin(u, from) };
        let b = if to == 0 { (0, 0) } else { client_origin(u, to) };
        (a.0 - b.0, a.1 - b.1)
    });
    for k in 0..n as usize {
        if let Some(p) = pts.add(k).as_mut() {
            p[0] += dx;
            p[1] += dy;
        }
    }
    (dx as u16 as u32 | (dy as u16 as u32) << 16) as i32
}
/// Zeigerposition der zuletzt abgeholten Nachricht, gepackt wie MAKELONG(x, y)
extern "win64" fn GetMessagePos() -> u32 {
    let (x, y) = ui(|u| u.msg_pos);
    (x as u16 as u32) | ((y as u16 as u32) << 16)
}
extern "win64" fn GetMessageTime() -> i32 {
    ui(|u| u.msg_time) as i32
}
extern "win64" fn GetKeyState(vk: i32) -> i16 {
    let down = ui(|u| match vk {
        0x10 | 0xA0 | 0xA1 => msg_mods(u).0,
        0x11 | 0xA2 | 0xA3 => msg_mods(u).1,
        0x12 | 0xA4 | 0xA5 => msg_mods(u).2,
        0x01 => u.buttons & MK_LBUTTON != 0,
        0x02 => u.buttons & MK_RBUTTON != 0,
        _ => false,
    });
    if down {
        -0x8000
    } else {
        0
    }
}
/// GetKeyState für andere Module (Tastaturzustand)
pub(crate) fn vk_state(vk: i32) -> i16 {
    GetKeyState(vk)
}
extern "win64" fn GetAsyncKeyState(vk: i32) -> i16 {
    GetKeyState(vk)
}
extern "win64" fn MessageBeep(_t: u32) -> i32 {
    1
}
/// Das Fenster hinter allen anderen
const DESKTOP: usize = 0x10000;
extern "win64" fn GetDesktopWindow() -> usize {
    DESKTOP
}
extern "win64" fn GetDoubleClickTime() -> u32 {
    500
}

/// WS_EX_ACCEPTFILES setzen oder löschen
pub(crate) fn accept_files(hwnd: usize, on: bool) {
    const WS_EX_ACCEPTFILES: isize = 0x10;
    let ex = get_long(hwnd, GWL_EXSTYLE);
    set_long(hwnd, GWL_EXSTYLE, if on { ex | WS_EX_ACCEPTFILES } else { ex & !WS_EX_ACCEPTFILES }, 4);
}
pub(crate) fn is_window(hwnd: usize) -> bool {
    ui(|u| u.wnds.contains_key(&hwnd)) || ipc::foreign_slot(hwnd).is_some_and(|n| ipc::info(n, hwnd).is_some())
}

/// Meldungsfenster für nocta-pe selbst (eingebauter Installer); 0, wenn keine Anzeige da ist
pub(crate) fn message(text: &str, title: &str, typ: u32) -> i32 {
    controls::message_box(0, text.to_string(), Some(title.to_string()), typ)
}

pub fn exports() -> ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    let mut v = t![
        RegisterClassA,
        RegisterClassW,
        RegisterClassExA,
        RegisterClassExW,
        UnregisterClassA,
        UnregisterClassW,
        GetClassInfoA,
        GetClassInfoW,
        GetClassInfoExA,
        GetClassInfoExW,
        GetClassLongPtrW,
        SetClassLongPtrW,
        GetClassLongW,
        SetClassLongW,
        GetClassNameA,
        GetClassNameW,
        CreateWindowExA,
        CreateWindowExW,
        DefWindowProcA,
        DefWindowProcW,
        GetMessageA,
        GetMessageW,
        PeekMessageA,
        PeekMessageW,
        WaitMessage,
        MsgWaitForMultipleObjects,
        RegisterWindowMessageW,
        RegisterWindowMessageA,
        MsgWaitForMultipleObjectsEx,
        ExitWindowsEx,
        TranslateMessage,
        DispatchMessageA,
        DispatchMessageW,
        PostQuitMessage,
        PostMessageA,
        PostMessageW,
        PostThreadMessageA,
        SendMessageA,
        SendMessageW,
        SendMessageTimeoutA,
        SendMessageTimeoutW,
        CallWindowProcA,
        ShowWindow,
        UpdateWindow,
        DestroyWindow,
        IsWindow,
        IsWindowVisible,
        GetClientRect,
        GetWindowRect,
        AdjustWindowRect,
        AdjustWindowRectEx,
        MoveWindow,
        SetWindowPos,
        SetWindowTextA,
        SetWindowTextW,
        GetWindowTextA,
        GetWindowTextW,
        GetWindowTextLengthA,
        GetWindowTextLengthW,
        CheckDlgButton,
        CheckRadioButton,
        IsDlgButtonChecked,
        SendDlgItemMessageA,
        SendDlgItemMessageW,
        SetDlgItemTextA,
        SetDlgItemTextW,
        GetDlgItemTextA,
        GetDlgItemTextW,
        SetDlgItemInt,
        GetDlgItemInt,
        GetWindowLongPtrA,
        SetWindowLongPtrA,
        GetWindowLongA,
        SetWindowLongA,
        GetParent,
        GetDlgCtrlID,
        GetDlgItem,
        GetFocus,
        SetFocus,
        GetActiveWindow,
        GetForegroundWindow,
        SetForegroundWindow,
        SetCapture,
        ReleaseCapture,
        GetCapture,
        EnableWindow,
        IsWindowEnabled,
        InvalidateRect,
        InvalidateRgn,
        ValidateRect,
        BeginPaint,
        EndPaint,
        SetTimer,
        SetCoalescableTimer,
        KillTimer,
        GetSystemMetrics,
        SetCursor,
        GetCursorPos,
        GetPhysicalCursorPos,
        RegisterRawInputDevices,
        ScreenToClient,
        GetMessagePos,
        GetMessageTime,
        MapWindowPoints,
        ClientToScreen,
        GetKeyState,
        GetAsyncKeyState,
        MessageBeep,
        GetDesktopWindow,
        GetDoubleClickTime,
    ];
    v.extend(dialogs::exports());
    v.extend(popups::exports());
    v.extend(queries::exports());
    v.extend(menus::exports());
    v.extend(mdi::exports());
    v.extend(scroll::exports());
    v.extend(wndmisc::exports());
    v.extend(caret::exports());
    v.extend(clipboard::exports());
    v.extend(hooks::exports());
    for (n, a) in [
        ("IsDialogMessageA", controls::IsDialogMessageA as *const () as usize),
        ("IsDialogMessageW", controls::IsDialogMessageW as *const () as usize),
        ("MessageBoxA", controls::MessageBoxA as *const () as usize),
        ("MessageBoxW", controls::MessageBoxW as *const () as usize),
        ("MessageBoxExA", controls::MessageBoxExA as *const () as usize),
        ("MessageBoxExW", controls::MessageBoxExW as *const () as usize),
    ] {
        v.push((n, a));
    }
    // W-Varianten mit gleicher Logik (Zeichenketten werden nicht berührt)
    for (w, a) in [
        ("GetWindowLongPtrW", "GetWindowLongPtrA"),
        ("SetWindowLongPtrW", "SetWindowLongPtrA"),
        ("GetWindowLongW", "GetWindowLongA"),
        ("SetWindowLongW", "SetWindowLongA"),
        ("PostThreadMessageW", "PostThreadMessageA"),
        ("CallWindowProcW", "CallWindowProcA"),
        ("GetClassLongPtrA", "GetClassLongPtrW"),
        ("SetClassLongPtrA", "SetClassLongPtrW"),
        ("GetClassLongA", "GetClassLongW"),
        ("SetClassLongA", "SetClassLongW"),
    ] {
        let addr = v.iter().find(|(n, _)| *n == a).unwrap().1;
        v.push((w, addr));
    }
    v
}

// ---- Dialog-Hilfen für Steuerelemente ---------------------------------------------------------

extern "win64" fn SendDlgItemMessageA(dlg: usize, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
    send_checked(GetDlgItem(dlg, id), msg, wp, lp, false)
}
extern "win64" fn SendDlgItemMessageW(dlg: usize, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
    send_checked(GetDlgItem(dlg, id), msg, wp, lp, true)
}
/// Setzt in der Gruppe first..=last genau `check` (Doku: übrige werden abgewählt)
extern "win64" fn CheckRadioButton(dlg: usize, first: i32, last: i32, check: i32) -> i32 {
    for id in first.min(last)..=first.max(last) {
        CheckDlgButton(dlg, id, (id == check) as u32);
    }
    1
}
extern "win64" fn CheckDlgButton(dlg: usize, id: i32, check: u32) -> i32 {
    SendDlgItemMessageW(dlg, id, 0x00F1, check as usize, 0);
    1
}
extern "win64" fn IsDlgButtonChecked(dlg: usize, id: i32) -> u32 {
    SendDlgItemMessageW(dlg, id, 0x00F0, 0, 0) as u32
}
unsafe extern "win64" fn SetDlgItemTextA(dlg: usize, id: i32, t: *const u8) -> i32 {
    SetWindowTextA(GetDlgItem(dlg, id), t)
}
unsafe extern "win64" fn SetDlgItemTextW(dlg: usize, id: i32, t: *const u16) -> i32 {
    SetWindowTextW(GetDlgItem(dlg, id), t)
}
unsafe extern "win64" fn GetDlgItemTextA(dlg: usize, id: i32, buf: *mut u8, max: i32) -> u32 {
    GetWindowTextA(GetDlgItem(dlg, id), buf, max) as u32
}
unsafe extern "win64" fn GetDlgItemTextW(dlg: usize, id: i32, buf: *mut u16, max: i32) -> u32 {
    GetWindowTextW(GetDlgItem(dlg, id), buf, max) as u32
}
extern "win64" fn SetDlgItemInt(dlg: usize, id: i32, v: u32, signed: i32) -> i32 {
    let t = if signed != 0 { (v as i32).to_string() } else { v.to_string() };
    let w: Vec<u16> = t.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: lokale, nullterminierte Zeichenkette
    unsafe { SetDlgItemTextW(dlg, id, w.as_ptr()) }
}
unsafe extern "win64" fn GetDlgItemInt(dlg: usize, id: i32, ok: *mut i32, signed: i32) -> u32 {
    let t = ui(|u| dlg_item(u, dlg, id).map(|w| w.title.trim().to_string())).unwrap_or_default();
    let r: Option<i64> =
        t.parse()
            .ok()
            .filter(|v: &i64| if signed != 0 { *v >= i32::MIN as i64 && *v <= i32::MAX as i64 } else { *v >= 0 && *v <= u32::MAX as i64 });
    if !ok.is_null() {
        *ok = r.is_some() as i32;
    }
    r.map_or(0, |v| v as u32)
}
fn dlg_item(u: &Ui, dlg: usize, id: i32) -> Option<&Wnd> {
    u.wnds.values().find(|w| w.parent == dlg && w.id == id as usize)
}
