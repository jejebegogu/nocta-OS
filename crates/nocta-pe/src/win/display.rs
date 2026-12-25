//! Bildschirme und Tastaturbelegung der Sitzung.
//!
//! Quellen: Microsoft-Dokumentation zu EnumDisplayDevicesW, EnumDisplaySettingsExW, DEVMODEW,
//! ChangeDisplaySettingsExW, QueryDisplayConfig, DisplayConfigGetDeviceInfo; Wayland-Protokolle
//! wl_output und xdg-output.
//!
//! Programme fragen Größe und Belegung oft ab, bevor sie ein Fenster haben. Dafür gibt es eine
//! eigene kurze Wayland-Verbindung, unabhängig von der des Fensters in `wl.rs`; diese meldet
//! spätere Änderungen an den Bildschirmen über [`set_screens`].

#![allow(non_snake_case)]

use super::kernel32::{Bool, FALSE, TRUE};
use crate::teb;
use smithay_client_toolkit::reexports::client::{
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_seat, wl_surface},
    Connection, QueueHandle,
};
use smithay_client_toolkit::{
    delegate_keyboard, delegate_output, delegate_registry, delegate_seat,
    output::{OutputHandler, OutputInfo, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keymap, Keysym, Modifiers},
        Capability, SeatHandler, SeatState,
    },
};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Lage und Größe in logischen Pixeln; der erste Bildschirm liegt bei (0, 0)
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Bildwiederholrate in Hz
    pub hz: u32,
    /// Größe in Millimetern (0: unbekannt)
    pub mm: (i32, i32),
    /// Anschluss, z. B. „HDMI-A-1“
    connector: String,
    /// Name für Menschen, z. B. „Samsung S34J55x“
    pub name: String,
}

impl Default for Screen {
    fn default() -> Self {
        // Ohne Sitzung (reine Konsolenprogramme): übliche Größe
        Screen { x: 0, y: 0, w: 1920, h: 1080, hz: 60, mm: (0, 0), connector: String::new(), name: "Nocta".into() }
    }
}

static SCREENS: Mutex<Vec<Screen>> = Mutex::new(Vec::new());

fn from_info(i: &OutputInfo) -> Option<Screen> {
    let mode = i.modes.iter().find(|m| m.current)?;
    let scale = i.scale_factor.max(1);
    let turned = matches!(
        i.transform,
        wl_output::Transform::_90 | wl_output::Transform::_270 | wl_output::Transform::Flipped90 | wl_output::Transform::Flipped270
    );
    let (mw, mh) = if turned { (mode.dimensions.1, mode.dimensions.0) } else { mode.dimensions };
    let (w, h) = i.logical_size.unwrap_or((mw / scale, mh / scale));
    let (x, y) = i.logical_position.unwrap_or(i.location);
    if w <= 0 || h <= 0 {
        return None;
    }
    let known = |s: &str| !s.trim().is_empty() && !s.eq_ignore_ascii_case("unknown");
    let name = match (known(&i.make), known(&i.model)) {
        (true, true) => format!("{} {}", i.make.trim(), i.model.trim()),
        (false, true) => i.model.trim().to_string(),
        _ => i.name.clone().unwrap_or_else(|| nocta_i18n::pick("Bildschirm", "Display").into()),
    };
    // Millihertz; virtuelle Bildschirme melden teils 0
    let hz = if mode.refresh_rate > 0 { (mode.refresh_rate as u32 + 500) / 1000 } else { 60 };
    Some(Screen { x, y, w, h, hz, mm: i.physical_size, connector: i.name.clone().unwrap_or_default(), name })
}

/// Bildschirme übernehmen. Bei Windows liegt der Hauptbildschirm bei (0, 0); das ist hier der, der
/// in der Sitzung am weitesten links oben liegt.
pub fn set_screens(outputs: &OutputState) {
    let mut list: Vec<Screen> = outputs.outputs().filter_map(|o| from_info(&outputs.info(&o)?)).collect();
    if list.is_empty() {
        return;
    }
    list.sort_by_key(|s| (s.x, s.y));
    let (x0, y0) = (list[0].x, list[0].y);
    for s in &mut list {
        s.x -= x0;
        s.y -= y0;
    }
    *SCREENS.lock().unwrap() = list;
}

/// Alle Bildschirme, mindestens einer; der erste ist der Hauptbildschirm
pub fn screens() -> Vec<Screen> {
    probe();
    let s = SCREENS.lock().unwrap();
    if s.is_empty() {
        vec![Screen::default()]
    } else {
        s.clone()
    }
}

/// Tastaturbelegung der Sitzung im Textformat von xkb
pub fn keymap() -> Option<&'static str> {
    probe().as_deref()
}

// ---- Abfrage ----------------------------------------------------------------------------------

struct Probe {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keymap: Option<String>,
}

/// Fragt die Sitzung einmal je Prozess
fn probe() -> &'static Option<String> {
    static KEYMAP: OnceLock<Option<String>> = OnceLock::new();
    KEYMAP.get_or_init(|| {
        // Ohne Sitzung gar nicht erst versuchen (Konsolenprogramme, Installer im Hintergrund)
        std::env::var_os("WAYLAND_DISPLAY")?;
        let conn = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<Probe>(&conn).ok()?;
        let qh = queue.handle();
        let mut p = Probe {
            registry: RegistryState::new(&globals),
            seats: SeatState::new(&globals, &qh),
            outputs: OutputState::new(&globals, &qh),
            keyboard: None,
            keymap: None,
        };
        // Erste Runde: Fähigkeiten und Bildschirme; zweite: Belegung der eben angeforderten Tastatur
        for _ in 0..2 {
            queue.roundtrip(&mut p).ok()?;
        }
        set_screens(&p.outputs);
        if let Some(k) = p.keyboard.take() {
            k.release();
        }
        let _ = conn.flush();
        p.keymap
    })
}

impl OutputHandler for Probe {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}
impl SeatHandler for Probe {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seats.get_keyboard(qh, &seat, None).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
impl KeyboardHandler for Probe {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: u32) {}
    fn update_keymap(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, map: Keymap<'_>) {
        self.keymap = Some(map.as_string());
    }
}
impl ProvidesRegistryState for Probe {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}
delegate_output!(Probe);
delegate_seat!(Probe);
delegate_keyboard!(Probe);
delegate_registry!(Probe);

// ---- Windows-Seite ------------------------------------------------------------------------------

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NOT_SUPPORTED: u32 = 50;
const CLASS_MONITOR: &str = "{4d36e96e-e325-11ce-bfc1-08002be10318}";
const CLASS_DISPLAY: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";

/// Gerätename des Bildschirms `i`
pub fn device_name(i: usize) -> String {
    format!("\\\\.\\DISPLAY{}", i + 1)
}

/// Text mit fester Länge in eine Struktur schreiben, ein- oder zweibyteweise
struct Out {
    p: *mut u8,
    wide: bool,
}
impl Out {
    unsafe fn text(&mut self, s: &str, chars: usize) {
        // put_w und put_a schreiben nur, was ganz passt; Zeichen außerhalb von ASCII zählen mehrfach
        let end = (0..=s.len().min(chars - 1)).rev().find(|&e| s.is_char_boundary(e)).unwrap_or(0);
        let s = &s[..end];
        if self.wide {
            super::fs::put_w(s, self.p as *mut u16, chars as u32);
            self.p = self.p.add(2 * chars);
        } else {
            super::fs::put_a(s, self.p, chars as u32);
            self.p = self.p.add(chars);
        }
    }
    unsafe fn put<T>(&mut self, v: T) {
        (self.p as *mut T).write_unaligned(v);
        self.p = self.p.add(std::mem::size_of::<T>());
    }
}

/// DISPLAY_DEVICE. Ohne `device` zählt `n` die Anschlüsse, mit `device` die Monitore daran.
unsafe fn display_device(device: Option<String>, n: u32, out: *mut u8, flags: u32, wide: bool) -> Bool {
    if out.is_null() || (out as *const u32).read_unaligned() < if wide { 840 } else { 424 } {
        teb::set_last_error(ERROR_INVALID_PARAMETER);
        return FALSE;
    }
    let all = screens();
    let find = |d: &str| (0..all.len()).find(|&i| device_name(i).eq_ignore_ascii_case(d));
    let (i, monitor) = match &device {
        None => (n as usize, false),
        Some(d) if n == 0 => (find(d).unwrap_or(usize::MAX), true),
        Some(_) => (usize::MAX, true),
    };
    let Some(s) = all.get(i) else { return FALSE };
    let mut o = Out { p: out.add(4), wide };
    if monitor {
        o.text(&format!("{}\\Monitor0", device_name(i)), 32);
        o.text(&s.name, 128);
        o.put(3u32); // DISPLAY_DEVICE_ACTIVE | DISPLAY_DEVICE_ATTACHED
        if flags & 1 != 0 {
            o.text(&monitor_path(i), 128); // EDD_GET_DEVICE_INTERFACE_NAME
        } else {
            o.text(&format!("MONITOR\\NOC{:04X}\\{CLASS_MONITOR}\\{i:04}", i + 1), 128);
        }
        o.text(&format!("\\Registry\\Machine\\System\\CurrentControlSet\\Control\\Class\\{CLASS_MONITOR}\\{i:04}"), 128);
    } else {
        o.text(&device_name(i), 32);
        o.text(nocta_i18n::pick("Nocta-Bildschirm", "Nocta Display"), 128);
        o.put(if i == 0 { 5u32 } else { 1 }); // ATTACHED_TO_DESKTOP, dazu PRIMARY_DEVICE
        o.text("", 128);
        o.text(&format!("\\Registry\\Machine\\System\\CurrentControlSet\\Control\\Video\\{CLASS_DISPLAY}\\{i:04}"), 128);
    }
    TRUE
}
fn monitor_path(i: usize) -> String {
    format!("\\\\?\\DISPLAY#NOC{:04X}#{i}#{{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}}", i + 1)
}
unsafe extern "win64" fn EnumDisplayDevicesW(device: *const u16, n: u32, out: *mut u8, flags: u32) -> Bool {
    display_device(super::fs::str_w(device), n, out, flags, true)
}
unsafe extern "win64" fn EnumDisplayDevicesA(device: *const u8, n: u32, out: *mut u8, flags: u32) -> Bool {
    display_device(super::fs::str_a(device), n, out, flags, false)
}

fn screen_by_device(device: Option<String>) -> Option<Screen> {
    let all = screens();
    let i = match device {
        None => 0,
        Some(d) => (0..all.len()).find(|&i| device_name(i).eq_ignore_ascii_case(&d))?,
    };
    all.into_iter().nth(i)
}

/// Orientierung, Farbtiefe, Größe, Anzeigeart, Bildrate, Lage
const DM_FIELDS: u32 = 0x80 | 0x4_0000 | 0x8_0000 | 0x10_0000 | 0x20_0000 | 0x40_0000 | 0x20;

/// Lage der Felder in DEVMODE hinter dem Gerätenamen; nach dmFormName verschieben sich beide Fassungen
fn devmode_tail(wide: bool) -> (usize, usize) {
    if wide {
        (64, 166)
    } else {
        (32, 102)
    }
}

/// Modus `n` (-1 aktueller, -2 gespeicherter): Ein Programm sieht genau den Modus der Sitzung,
/// denn Fenster zeichnen in logischen Pixeln und umschalten darf unter Wayland nur der Compositor.
unsafe fn display_settings(device: Option<String>, n: u32, dm: *mut u8, wide: bool) -> Bool {
    let Some(s) = screen_by_device(device).filter(|_| !dm.is_null() && matches!(n, 0 | u32::MAX | 0xFFFF_FFFE)) else {
        return FALSE;
    };
    let (head, tail) = devmode_tail(wide);
    let mut o = Out { p: dm, wide };
    o.text(nocta_i18n::pick("Nocta-Bildschirm", "Nocta Display"), 32);
    let at = |o: usize| dm.add(o);
    (at(head) as *mut [u16; 2]).write_unaligned([0x0401, 0x0401]);
    (at(head + 4) as *mut u16).write_unaligned(if wide { 220 } else { 156 });
    (at(head + 8) as *mut [u32; 5]).write_unaligned([DM_FIELDS, s.x as u32, s.y as u32, 0, 0]);
    (at(tail) as *mut u16).write_unaligned(96);
    (at(tail + 2) as *mut [u32; 5]).write_unaligned([32, s.w as u32, s.h as u32, 0, s.hz]);
    TRUE
}
unsafe extern "win64" fn EnumDisplaySettingsW(device: *const u16, n: u32, dm: *mut u8) -> Bool {
    display_settings(super::fs::str_w(device), n, dm, true)
}
unsafe extern "win64" fn EnumDisplaySettingsA(device: *const u8, n: u32, dm: *mut u8) -> Bool {
    display_settings(super::fs::str_a(device), n, dm, false)
}
unsafe extern "win64" fn EnumDisplaySettingsExW(device: *const u16, n: u32, dm: *mut u8, _flags: u32) -> Bool {
    display_settings(super::fs::str_w(device), n, dm, true)
}
unsafe extern "win64" fn EnumDisplaySettingsExA(device: *const u8, n: u32, dm: *mut u8, _flags: u32) -> Bool {
    display_settings(super::fs::str_a(device), n, dm, false)
}

/// Umschalten geht nur auf den Modus, der schon läuft (DISP_CHANGE_SUCCESSFUL 0), sonst
/// DISP_CHANGE_BADMODE (-2) bzw. DISP_CHANGE_BADPARAM (-5) für ein unbekanntes Gerät.
unsafe fn change_settings(device: Option<String>, dm: *const u8, wide: bool) -> i32 {
    let Some(s) = screen_by_device(device) else { return -5 };
    if dm.is_null() {
        return 0; // zurück zum gespeicherten Modus
    }
    let (head, tail) = devmode_tail(wide);
    let fields = (dm.add(head + 8) as *const u32).read_unaligned();
    let [bpp, w, h, _, hz] = (dm.add(tail + 2) as *const [u32; 5]).read_unaligned();
    let same = (fields & 0x4_0000 == 0 || bpp == 32)
        && (fields & 0x8_0000 == 0 || w == s.w as u32)
        && (fields & 0x10_0000 == 0 || h == s.h as u32)
        && (fields & 0x40_0000 == 0 || hz <= 1 || hz == s.hz);
    if same {
        0
    } else {
        eprintln!("nocta-pe: Programm wollte den Bildschirm auf {w}×{h} umschalten; das macht nur Nocta selbst");
        -2
    }
}
unsafe extern "win64" fn ChangeDisplaySettingsW(dm: *const u8, _flags: u32) -> i32 {
    change_settings(None, dm, true)
}
unsafe extern "win64" fn ChangeDisplaySettingsA(dm: *const u8, _flags: u32) -> i32 {
    change_settings(None, dm, false)
}
unsafe extern "win64" fn ChangeDisplaySettingsExW(device: *const u16, dm: *const u8, _hwnd: usize, _flags: u32, _lp: usize) -> i32 {
    change_settings(super::fs::str_w(device), dm, true)
}
unsafe extern "win64" fn ChangeDisplaySettingsExA(device: *const u8, dm: *const u8, _hwnd: usize, _flags: u32, _lp: usize) -> i32 {
    change_settings(super::fs::str_a(device), dm, false)
}

// QueryDisplayConfig: je Bildschirm ein Pfad (72 Byte) und zwei Modi (Quelle, Ziel; je 64 Byte)

const ADAPTER: u64 = 0x4E4F_4354; // LUID der gedachten Grafikkarte
const TARGET_BASE: u32 = 0x100;

/// DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY aus dem Namen des Anschlusses
fn technology(connector: &str) -> u32 {
    match connector.split('-').next().unwrap_or("") {
        "HDMI" => 5,
        "DVI" => 4,
        "VGA" => 0,
        "DP" => 10,
        "eDP" | "LVDS" | "DSI" => 0x8000_0000, // eingebaut
        _ => u32::MAX,                         // OTHER
    }
}

unsafe extern "win64" fn GetDisplayConfigBufferSizes(_flags: u32, paths: *mut u32, modes: *mut u32) -> i32 {
    if paths.is_null() || modes.is_null() {
        return ERROR_INVALID_PARAMETER as i32;
    }
    let n = screens().len() as u32;
    paths.write_unaligned(n);
    modes.write_unaligned(2 * n);
    0
}

unsafe extern "win64" fn QueryDisplayConfig(
    _flags: u32,
    npaths: *mut u32,
    paths: *mut u8,
    nmodes: *mut u32,
    modes: *mut u8,
    topology: *mut u32,
) -> i32 {
    if npaths.is_null() || nmodes.is_null() || paths.is_null() || modes.is_null() {
        return ERROR_INVALID_PARAMETER as i32;
    }
    let all = screens();
    let n = all.len();
    if (npaths.read_unaligned() as usize) < n || (nmodes.read_unaligned() as usize) < 2 * n {
        return ERROR_INSUFFICIENT_BUFFER as i32;
    }
    for (i, s) in all.iter().enumerate() {
        let id = i as u32;
        let rate = [s.hz, 1];
        let mut p = Out { p: paths.add(72 * i), wide: true };
        p.put(ADAPTER);
        p.put([id, 2 * id, 1]); // Quelle: Nummer, Modus, DISPLAYCONFIG_SOURCE_IN_USE
        p.put(ADAPTER);
        // Ziel: Nummer, Modus, Anschluss, Drehung (keine), Skalierung (keine), Bildrate, zeilenweise, vorhanden, in Gebrauch
        p.put([TARGET_BASE + id, 2 * id + 1, technology(&s.connector), 1, 1, rate[0], rate[1], 1, 1, 1]);
        p.put(1u32); // DISPLAYCONFIG_PATH_ACTIVE
        let mut m = Out { p: modes.add(128 * i), wide: true };
        std::ptr::write_bytes(m.p, 0, 128);
        m.put([1u32, id]); // Art Quelle
        m.put(ADAPTER);
        m.put([s.w, s.h, 4, s.x, s.y]); // 32 Bit je Pixel
        m.p = modes.add(128 * i + 64);
        m.put([2u32, TARGET_BASE + id]); // Art Ziel
        m.put(ADAPTER);
        m.put(s.w as u64 * s.h as u64 * s.hz as u64);
        m.put([s.h as u32 * s.hz, 1, rate[0], rate[1]]);
        m.put([s.w, s.h, s.w, s.h, 0, 1]);
    }
    npaths.write_unaligned(n as u32);
    nmodes.write_unaligned(2 * n as u32);
    if !topology.is_null() {
        topology.write_unaligned(if n == 1 { 1 } else { 4 }); // INTERNAL bzw. EXTEND
    }
    0
}

/// Kopf der Anfrage: Art, Größe, LUID, Nummer
unsafe extern "win64" fn DisplayConfigGetDeviceInfo(req: *mut u8) -> i32 {
    if req.is_null() {
        return ERROR_INVALID_PARAMETER as i32;
    }
    let u32_at = |o: usize| (req.add(o) as *const u32).read_unaligned();
    let (kind, size, id) = (u32_at(0), u32_at(4), u32_at(16));
    let all = screens();
    let i = if matches!(kind, 1 | 4) { id } else { id.wrapping_sub(TARGET_BASE) } as usize;
    let Some(s) = all.get(i) else { return ERROR_INVALID_PARAMETER as i32 };
    let need = match kind {
        1 => 84,  // Name der Quelle
        2 => 420, // Name des Monitors
        4 => 276, // Name der Grafikkarte
        9 => 32,  // erweiterte Farben
        11 => 24, // Weißpunkt
        _ => return ERROR_NOT_SUPPORTED as i32,
    };
    if size < need {
        return ERROR_INSUFFICIENT_BUFFER as i32;
    }
    let mut o = Out { p: req.add(20), wide: true };
    match kind {
        1 => o.text(&device_name(i), 32),
        2 => {
            o.put([1u32, technology(&s.connector)]); // Name stammt aus den Daten des Monitors
            o.put([0u16, 0]);
            o.put(0u32);
            o.text(&s.name, 64);
            o.text(&monitor_path(i), 128);
        }
        4 => o.text("\\\\?\\PCI#NOCTA#0#{5b45201d-f2f2-4f3b-85bb-30ff1f953599}", 128),
        9 => o.put([0u32, 0, 8]), // kein HDR, RGB, 8 Bit je Kanal
        _ => o.put(1000u32),      // 80 cd/m², der Wert ohne HDR
    }
    0
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        EnumDisplayDevicesW,
        EnumDisplayDevicesA,
        EnumDisplaySettingsW,
        EnumDisplaySettingsA,
        EnumDisplaySettingsExW,
        EnumDisplaySettingsExA,
        ChangeDisplaySettingsW,
        ChangeDisplaySettingsA,
        ChangeDisplaySettingsExW,
        ChangeDisplaySettingsExA,
        GetDisplayConfigBufferSizes,
        QueryDisplayConfig,
        DisplayConfigGetDeviceInfo,
    ]
}
