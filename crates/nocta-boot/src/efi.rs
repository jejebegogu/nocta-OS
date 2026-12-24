//! Das UEFI-Programm: Systeme suchen, Menü zeigen, Auswahl starten (D-110).
//!
//! Nocta startet weiterhin über systemd-boot (Kernel, initrd, Starteinträge, Rückfall-Kernel):
//! Dieses Menü gibt ihm den Eintrag und „kein eigenes Menü“ als flüchtige EFI-Variablen mit.
//! Windows und andere Systeme starten direkt über deren Bootloader.
//!
//! Notausgänge, damit ein Fehler hier nie den Rechner unstartbar macht:
//! - `NoctaBootTry` steht, bis das erste Bild gezeichnet ist. Hängt oder stürzt der Aufbau ab
//!   (Watchdog nach 30 s), zeigt der nächste Start gleich das einfache Menü von systemd-boot.
//! - Ein Absturz im laufenden Menü (panic) startet systemd-boot mit seinem Menü.
//! - Ohne Grafikausgabe oder ohne Einträge übernimmt ebenfalls systemd-boot.

use alloc::{format, string::String, string::ToString, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use nocta_boot::config::{self, Config, Mode};
use nocta_boot::loaders::{self, Entry, Kind};
use nocta_boot::ui::{Action, Key, Ui};
use uefi::boot::{self, LoadImageSource, OpenProtocolAttributes, OpenProtocolParams, ScopedProtocol};
use uefi::prelude::*;
use uefi::proto::console::gop::{BltOp, BltPixel, BltRegion, EdidActive, GraphicsOutput};
use uefi::proto::console::serial::Serial;
use uefi::proto::console::text::{Key as EfiKey, ScanCode};
use uefi::proto::device_path::{build, DevicePath};
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::media::block::BlockIO;
use uefi::proto::media::fs::SimpleFileSystem;
use uefi::proto::{tcg, BootPolicy, ProtocolPointer};
use uefi::runtime::{self, ResetType, VariableAttributes, VariableVendor};
use uefi::{CString16, Guid, Handle};

const NOCTA: VariableVendor = VariableVendor(guid(config::VENDOR));
const LOADER: VariableVendor = VariableVendor(guid(config::LOADER_VENDOR));
const GLOBAL: VariableVendor = VariableVendor(guid("8be4df61-93ca-11d2-aa0d-00e098032b8c"));
const VOLATILE: VariableAttributes = VariableAttributes::BOOTSERVICE_ACCESS.union(VariableAttributes::RUNTIME_ACCESS);
const STORED: VariableAttributes = VOLATILE.union(VariableAttributes::NON_VOLATILE);
/// Mit Suchwort davor steht die Kennung auffindbar in der Datei (tests/boot/run.py liest sie dort)
const BUILD_MARK: &str = concat!("NOCTA_BOOT_BUILD=", env!("NOCTA_BOOT_BUILD"));
const BUILD: &str = BUILD_MARK.split_at("NOCTA_BOOT_BUILD=".len()).1;
/// systemd-boot, in dieser Reihenfolge gesucht (nocta-install legt es je nach Art an)
const SDBOOT: &[&str] = &["\\EFI\\systemd\\systemd-bootx64.efi", "\\EFI\\BOOT\\BOOTX64.EFI"];
const WINDOWS: &str = "\\EFI\\Microsoft\\Boot\\bootmgfw.efi";

const fn guid(s: &str) -> Guid {
    Guid::parse_or_panic(s)
}

static SERIAL: AtomicBool = AtomicBool::new(false);
static PANICKED: AtomicBool = AtomicBool::new(false);

/// Protokollzeile auf die serielle Schnittstelle, nur in virtuellen Maschinen (EDK II), für die
/// automatischen Tests. Auf echter Hardware bleibt die Schnittstelle unberührt.
macro_rules! log {
    ($($a:tt)*) => { log_line(&format!($($a)*)) };
}
fn log_line(s: &str) {
    if !SERIAL.load(Ordering::Relaxed) {
        return;
    }
    if let Some(mut p) = boot::get_handle_for_protocol::<Serial>().ok().and_then(open::<Serial>) {
        let _ = p.write_exact(format!("nocta-boot: {s}\r\n").as_bytes());
    }
}

/// Protokoll mitbenutzen, ohne Treiber davon zu trennen (exklusives Öffnen würde z. B. die
/// Textkonsole vom Bildschirm oder das Dateisystem von der Partition lösen)
fn open<P: ProtocolPointer + ?Sized>(handle: Handle) -> Option<ScopedProtocol<P>> {
    let params = OpenProtocolParams { handle, agent: boot::image_handle(), controller: None };
    // SAFETY: Das Programm läuft allein; keines der benutzten Protokolle wird währenddessen
    // entfernt (es werden keine Treiber geladen oder getrennt, solange ein Zugriff offen ist).
    unsafe { boot::open_protocol(params, OpenProtocolAttributes::GetProtocol) }.ok()
}

// ---- Variablen ----------------------------------------------------------------------------------

fn name16(s: &str) -> Option<CString16> {
    CString16::try_from(s).ok()
}
fn var(name: &str, vendor: &VariableVendor) -> Option<Vec<u8>> {
    runtime::get_variable_boxed(&name16(name)?, vendor).ok().map(|(d, _)| d.into_vec())
}
fn set_var(name: &str, vendor: &VariableVendor, attr: VariableAttributes, data: &[u8]) -> bool {
    name16(name).is_some_and(|n| runtime::set_variable(&n, vendor, attr, data).is_ok())
}
fn del_var(name: &str, vendor: &VariableVendor) {
    if let Some(n) = name16(name) {
        let _ = runtime::delete_variable(&n, vendor);
    }
}
fn text_var(name: &str) -> Option<String> {
    String::from_utf8(var(name, &NOCTA)?).ok()
}
fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}
fn from_utf16(b: &[u8]) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u)
}
/// Vorgabe für systemd-boot, gilt nur für diesen Start. Eine gespeicherte Variable gleichen
/// Namens muss vorher weg, sonst lehnt die Firmware die anderen Attribute ab.
fn hint(name: &str, value: Option<&str>) {
    del_var(name, &LOADER);
    if let Some(v) = value {
        set_var(name, &LOADER, VOLATILE, &utf16(v));
    }
}

// ---- Dateien und Partitionen --------------------------------------------------------------------

struct Volume {
    fs: uefi::fs::FileSystem,
}

impl Volume {
    fn open(handle: Handle) -> Option<Volume> {
        Some(Volume { fs: uefi::fs::FileSystem::new(open::<SimpleFileSystem>(handle)?) })
    }
    fn exists(&mut self, path: &str) -> bool {
        name16(path).is_some_and(|p| self.fs.try_exists(p.as_ref()).unwrap_or(false))
    }
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        self.fs.read(name16(path)?.as_ref()).ok()
    }
    fn read_text(&mut self, path: &str) -> Option<String> {
        Some(String::from_utf8_lossy(&self.read(path)?).into_owned())
    }
    /// Namen in einem Verzeichnis (dirs: nur Verzeichnisse, sonst nur Dateien)
    fn list(&mut self, path: &str, dirs: bool) -> Vec<String> {
        let Some(it) = name16(path).and_then(|p| self.fs.read_dir(p.as_ref()).ok()) else { return Vec::new() };
        it.flatten().filter(|f| f.is_directory() == dirs).map(|f| f.file_name().to_string()).filter(|n| !n.starts_with('.')).collect()
    }
}

/// Gerätepfad ohne letzten Knoten: gleich für alle Partitionen einer Platte
fn disk_of(handle: Handle) -> Option<Vec<u8>> {
    let p = open::<DevicePath>(handle)?;
    let mut nodes: Vec<Vec<u8>> = p.node_iter().map(|n| [&[n.full_type().0 .0, n.full_type().1 .0][..], n.data()].concat()).collect();
    nodes.pop()?;
    Some(nodes.concat())
}

/// Anfang jeder Partition (für Dateisystem-UUID und BitLocker-Kennung)
fn partition_heads() -> Vec<Vec<u8>> {
    const WANT: usize = 0x11000;
    let mut out = Vec::new();
    for h in boot::find_handles::<BlockIO>().unwrap_or_default() {
        let Some(mut io) = open::<BlockIO>(h) else { continue };
        let (id, bs, last, ok) = {
            let m = io.media();
            (m.media_id(), m.block_size() as usize, m.last_block(), m.is_media_present() && m.is_logical_partition())
        };
        if !ok || bs == 0 || !WANT.is_multiple_of(bs) || last < (WANT / bs) as u64 {
            continue;
        }
        // Seiten sind auf 4 KiB ausgerichtet, das genügt jedem IoAlign
        let pages = WANT.div_ceil(4096);
        let Ok(mem) = boot::allocate_pages(boot::AllocateType::AnyPages, boot::MemoryType::LOADER_DATA, pages) else { continue };
        // SAFETY: frisch angefordert, `pages` Seiten groß, wird erst nach der letzten Nutzung freigegeben
        let buf = unsafe {
            core::ptr::write_bytes(mem.as_ptr(), 0, pages * 4096);
            core::slice::from_raw_parts_mut(mem.as_ptr(), WANT)
        };
        if io.read_blocks(id, 0, buf).is_ok() {
            out.push(buf.to_vec());
        }
        // SAFETY: siehe oben, `buf` wird danach nicht mehr benutzt
        let _ = unsafe { boot::free_pages(mem, pages) };
    }
    out
}

/// Wie ein Eintrag gestartet wird
#[derive(Clone)]
enum Start {
    /// Über systemd-boot, Kennung = Name des Starteintrags
    Sd,
    /// Bootloader direkt
    File(Handle, String),
    Firmware,
    Reboot,
    PowerOff,
}

struct Found {
    entries: Vec<Entry>,
    /// Kennung → Startart
    start: Vec<(String, Start)>,
    bitlocker: bool,
}

fn discover(own: Handle) -> Found {
    let mut list: Vec<(Entry, Start)> = Vec::new();
    let own_disk = disk_of(own);
    let heads = partition_heads();
    let mut handles = boot::find_handles::<SimpleFileSystem>().unwrap_or_default();
    // Eigene Partition zuerst: deren Windows bekommt die Kennung, die auch systemd-boot benutzt
    handles.sort_by_key(|h| *h != own);
    let mut windows = 0;
    for h in handles {
        let Some(mut v) = Volume::open(h) else { continue };
        // Starteinträge: eigene ESP und die Nocta-Boot-Partition (XBOOTLDR) derselben Platte,
        // also genau die, die auch systemd-boot liest
        if h == own || (disk_of(h) == own_disk && v.exists("\\nocta")) {
            for f in v.list("\\loader\\entries", false) {
                let e = v.read_text(&format!("\\loader\\entries\\{f}")).and_then(|t| loaders::parse_type1(&f, &t));
                list.extend(e.map(|e| (e, Start::Sd)));
            }
        }
        if v.exists(WINDOWS) {
            windows += 1;
            let e = if windows == 1 {
                Entry::new(config::WINDOWS_ID, "Windows", Kind::Windows)
            } else {
                Entry::new(&format!("{}-{windows}", config::WINDOWS_ID), &format!("Windows {windows}"), Kind::Windows)
            };
            list.push((e, Start::File(h, WINDOWS.to_string())));
        }
        for dir in v.list("\\EFI", true) {
            if loaders::skip_dir(&dir) {
                continue;
            }
            let Some(file) = loaders::FOREIGN.iter().find(|f| v.exists(&format!("\\EFI\\{dir}\\{f}"))) else { continue };
            // Überbleibsel gelöschter Systeme aussortieren
            let uuid = v
                .read_text(&format!("\\EFI\\{dir}\\grub.cfg"))
                .and_then(|t| loaders::grub_uuid(&t))
                .or_else(|| loaders::embedded_uuid(&v.read(&format!("\\EFI\\{dir}\\grubx64.efi"))?));
            if loaders::is_stale(uuid, &heads) {
                log!("übergangen: {dir} (Dateisystem gibt es nicht mehr)");
                continue;
            }
            let id = format!("efi-{}", dir.to_ascii_lowercase().replace(' ', "-"));
            if config::valid_id(&id) {
                list.push((Entry::new(&id, &loaders::foreign_title(&dir), Kind::Other), Start::File(h, format!("\\EFI\\{dir}\\{file}"))));
            }
        }
    }
    if var("OsIndicationsSupported", &GLOBAL).is_some_and(|v| v.first().is_some_and(|b| b & 1 != 0)) {
        list.push((Entry::new("auto-firmware", "BIOS-Einstellungen", Kind::Firmware), Start::Firmware));
    }
    list.push((Entry::new("auto-reboot", "Neu starten", Kind::Reboot), Start::Reboot));
    list.push((Entry::new("auto-poweroff", "Ausschalten", Kind::PowerOff), Start::PowerOff));
    let start = list.iter().map(|(e, s)| (e.id.clone(), s.clone())).collect();
    let entries = loaders::arrange(list.into_iter().map(|(e, _)| e).collect());
    let has_tpm = boot::get_handle_for_protocol::<tcg::v2::Tcg>().is_ok() || boot::get_handle_for_protocol::<tcg::v1::Tcg>().is_ok();
    Found { entries, start, bitlocker: has_tpm && heads.iter().any(|h| loaders::is_bitlocker(h)) }
}

// ---- Starten ------------------------------------------------------------------------------------

/// EFI-Programm starten; kehrt nur zurück, wenn es nicht startet oder sich selbst beendet
fn chainload(volume: Handle, path: &str) -> Result<(), String> {
    let e = |w: &str| format!("{path}: {w}");
    let dev = open::<DevicePath>(volume).ok_or_else(|| e("Gerätepfad fehlt"))?;
    let file = name16(path).ok_or_else(|| e("ungültiger Pfad"))?;
    let mut buf = Vec::new();
    let mut b = build::DevicePathBuilder::with_vec(&mut buf);
    for n in dev.node_iter() {
        b = b.push(&n).map_err(|_| e("Gerätepfad zu lang"))?;
    }
    let full = b.push(&build::media::FilePath { path_name: &file }).and_then(|b| b.finalize()).map_err(|_| e("Gerätepfad nicht baubar"))?;
    let src = LoadImageSource::FromDevicePath { device_path: full, boot_policy: BootPolicy::ExactMatch };
    let image = boot::load_image(boot::image_handle(), src).map_err(|s| e(&format!("Laden: {s}")))?;
    // Üblicher Watchdog der Firmware für gestartete Programme (5 Minuten)
    let _ = boot::set_watchdog_timer(300, 0x1_0000, None);
    let r = boot::start_image(image).map_err(|s| e(&format!("Start: {s}")));
    let _ = boot::set_watchdog_timer(0, 0x1_0000, None);
    r
}

fn find_sdboot(own: Handle) -> Option<&'static str> {
    let mut v = Volume::open(own)?;
    SDBOOT.iter().copied().find(|p| {
        // Am Rückfallpfad kann auch der Bootloader eines anderen Systems liegen – oder dieses
        // Programm selbst. Kennung „#### LoaderInfo: systemd-boot “ steht deshalb rückwärts hier:
        // sonst enthielte dieses Programm sie auch und würde sich endlos selbst starten.
        const MAGIC_REV: &[u8] = b" toob-dmetsys :ofnIredaoL ####";
        v.read(p).is_some_and(|d| d.windows(MAGIC_REV.len()).any(|w| w.iter().rev().eq(MAGIC_REV)))
    })
}

fn run_sdboot(own: Handle, entry: Option<&str>, timeout: Option<&str>) -> Result<(), String> {
    hint("LoaderEntryDefault", entry);
    hint("LoaderConfigTimeout", timeout);
    let r = find_sdboot(own).ok_or_else(|| "systemd-boot nicht gefunden".to_string()).and_then(|p| chainload(own, p));
    hint("LoaderEntryDefault", None);
    hint("LoaderConfigTimeout", None);
    r
}

/// Bei BitLocker mit TPM hängt der Schlüssel daran, welche Programme vor Windows liefen. Startet
/// Windows über ein fremdes Menü, fragt es nach dem Wiederherstellungsschlüssel. Deshalb wie
/// systemd-boot: den Windows-Eintrag der Firmware für den nächsten Start vormerken und neu starten.
fn reboot_to_windows() -> bool {
    let Some(order) = var("BootOrder", &GLOBAL) else { return false };
    for n in order.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])) {
        let Some(d) = var(&format!("Boot{n:04X}"), &GLOBAL) else { continue };
        if d.len() > 6 && from_utf16(&d[6..]).eq_ignore_ascii_case("Windows Boot Manager") {
            let at = now_secs().unwrap_or(0);
            // Merker gegen eine Schleife, falls die Firmware BootNext übergeht
            set_var("NoctaBootNext", &NOCTA, STORED, format!("{at}").as_bytes());
            if set_var("BootNext", &GLOBAL, STORED, &n.to_le_bytes()) {
                log!("Windows über die Firmware (BitLocker), Boot{n:04X}");
                runtime::reset(ResetType::COLD, Status::SUCCESS, None);
            }
        }
    }
    false
}

/// Wurde BootNext gerade eben (unter 90 s) gesetzt und wir laufen trotzdem wieder?
fn bootnext_ignored() -> bool {
    let Some(t) = text_var("NoctaBootNext").and_then(|t| t.parse::<u64>().ok()) else { return false };
    del_var("NoctaBootNext", &NOCTA);
    now_secs().is_none_or(|n| n.abs_diff(t) < 90)
}

/// Sekunden der Hardware-Uhr (nur für Abstände; Monat = 31 Tage genügt)
fn now_secs() -> Option<u64> {
    let t = runtime::get_time().ok()?;
    let days = t.year() as u64 * 372 + t.month() as u64 * 31 + t.day() as u64;
    Some(days * 86400 + t.hour() as u64 * 3600 + t.minute() as u64 * 60 + t.second() as u64)
}

fn launch(own: Handle, found: &Found, id: &str, cfg: &Config, via_firmware: bool) -> Result<(), String> {
    let start = found.start.iter().find(|(i, _)| i == id).map(|(_, s)| s.clone()).ok_or("Eintrag fehlt")?;
    log!("starte {id}");
    if cfg.default == config::LAST_ID && matches!(start, Start::Sd | Start::File(..)) && text_var(config::VAR_LAST).as_deref() != Some(id) {
        set_var(config::VAR_LAST, &NOCTA, STORED, id.as_bytes());
    }
    match start {
        Start::Sd => run_sdboot(own, Some(id), Some("menu-disabled")),
        Start::File(h, p) => {
            if p == WINDOWS && found.bitlocker && via_firmware {
                reboot_to_windows();
            }
            chainload(h, &p)
        }
        Start::Firmware => {
            let cur = var("OsIndications", &GLOBAL).and_then(|v| v.try_into().ok()).map_or(0, u64::from_le_bytes);
            set_var("OsIndications", &GLOBAL, STORED, &(cur | 1).to_le_bytes());
            runtime::reset(ResetType::WARM, Status::SUCCESS, None);
            Err("BIOS-Einstellungen nicht erreichbar".into())
        }
        Start::Reboot => {
            runtime::reset(ResetType::COLD, Status::SUCCESS, None);
            Err("Neustart nicht möglich".into())
        }
        Start::PowerOff => {
            runtime::reset(ResetType::SHUTDOWN, Status::SUCCESS, None);
            Err("Ausschalten nicht möglich".into())
        }
    }
}

// ---- Bildschirm, Tasten, Zeit -------------------------------------------------------------------

/// Auflösung des Bildschirms laut EDID (bevorzugte Zeitangabe)
fn native_mode(gop: Handle) -> Option<(usize, usize)> {
    let p = open::<EdidActive>(gop)?;
    let d = p.edid()?.get(54..66)?;
    let (w, h) = (d[2] as usize | (d[4] as usize & 0xf0) << 4, d[5] as usize | (d[7] as usize & 0xf0) << 4);
    (d[0] != 0 || d[1] != 0).then_some((w, h)).filter(|(w, h)| *w >= 800 && *h >= 600)
}

struct Screen {
    gop: ScopedProtocol<GraphicsOutput>,
    w: usize,
    h: usize,
}

impl Screen {
    fn open() -> Option<Screen> {
        let h = boot::get_handle_for_protocol::<GraphicsOutput>().ok()?;
        let mut gop = open::<GraphicsOutput>(h)?;
        let cur = gop.current_mode_info().resolution();
        // Manche Firmware startet Breitbildschirme in 1024×768 o. Ä.: auf die echte Auflösung
        // wechseln, aber nur, wenn Bildschirm und Grafikkarte sie beide melden
        if let Some(n) = native_mode(h).filter(|n| n.0 * n.1 > cur.0 * cur.1) {
            let mode = gop.modes().find(|m| m.info().resolution() == n);
            if let Some(m) = mode {
                let _ = gop.set_mode(&m);
            }
        }
        let (w, h) = gop.current_mode_info().resolution();
        (w >= 640 && h >= 400).then_some(Screen { gop, w, h })
    }

    fn show(&mut self, ui: &Ui, r: nocta_boot::gfx::Rect) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let px: &[u32] = &ui.frame.px;
        // SAFETY: BltPixel ist repr(C) mit vier Bytes B, G, R, reserviert – genau die
        // Speicherfolge eines little-endian u32 0x00RRGGBB, bei gleicher Größe und Ausrichtung ≤ 4.
        let buffer = unsafe { core::slice::from_raw_parts(px.as_ptr().cast::<BltPixel>(), px.len()) };
        let at = (r.x as usize, r.y as usize);
        let _ = self.gop.blt(BltOp::BufferToVideo {
            buffer,
            src: BltRegion::SubRectangle { coords: at, px_stride: self.w },
            dest: at,
            dims: (r.w as usize, r.h as usize),
        });
    }

    fn clear(&mut self) {
        let _ = self.gop.blt(BltOp::VideoFill { color: BltPixel::new(0, 0, 0), dest: (0, 0), dims: (self.w, self.h) });
    }
}

struct Clock {
    zero: u64,
    per_ms: u64,
}

impl Clock {
    fn new() -> Clock {
        // SAFETY: rdtsc gibt es auf jedem x86_64-Prozessor
        let tsc = || unsafe { core::arch::x86_64::_rdtsc() };
        let zero = tsc();
        boot::stall(Duration::from_millis(20));
        Clock { zero, per_ms: ((tsc() - zero) / 20).max(1) }
    }
    fn ms(&self) -> u64 {
        // SAFETY: wie oben
        unsafe { core::arch::x86_64::_rdtsc() }.wrapping_sub(self.zero) / self.per_ms
    }
}

fn read_key() -> Option<Key> {
    Some(match system::with_stdin(|i| i.read_key()).ok()?? {
        EfiKey::Special(s) => match s {
            ScanCode::LEFT => Key::Left,
            ScanCode::RIGHT => Key::Right,
            ScanCode::UP => Key::Up,
            ScanCode::DOWN => Key::Down,
            ScanCode::HOME => Key::Home,
            ScanCode::END => Key::End,
            ScanCode::ESCAPE => Key::Esc,
            _ => Key::Other,
        },
        EfiKey::Printable(c) => match char::from(c) {
            '\r' | '\n' => Key::Enter,
            c => Key::Char(c),
        },
    })
}

// ---- Ablauf -------------------------------------------------------------------------------------

/// Einfaches Menü von systemd-boot mit denselben Einstellungen (Schalter „Grafisches Startmenü“ aus)
fn classic(own: Handle, cfg: &Config) -> Result<(), String> {
    let last = text_var(config::VAR_LAST);
    let id = if cfg.default == config::LAST_ID { last.as_deref().unwrap_or(config::DEFAULT_ID) } else { &cfg.default };
    let timeout = match cfg.mode {
        Mode::Timer => format!("{}", cfg.timeout),
        Mode::Wait => "menu-force".to_string(),
        Mode::Direct => "menu-hidden".to_string(),
    };
    run_sdboot(own, Some(id), Some(&timeout))
}

fn run(own: Handle) -> Result<(), String> {
    let cfg = text_var(config::VAR_CONFIG).map(|t| Config::parse(&t)).unwrap_or_default();
    if !cfg.graphical {
        log!("einfaches Menü (Einstellung)");
        return classic(own, &cfg);
    }
    // Letzter Versuch dieses Programms kam nicht bis zum ersten Bild: einfaches Menü
    if text_var(config::VAR_TRY).as_deref() == Some(BUILD) {
        log!("letzter Start gescheitert, einfaches Menü");
        return run_sdboot(own, None, None);
    }
    set_var(config::VAR_TRY, &NOCTA, STORED, BUILD.as_bytes());
    let _ = boot::set_watchdog_timer(30, 0x1_0000, None);

    let clock = Clock::new();
    let mut found = discover(own);
    let mut list = String::new();
    for e in &found.entries {
        log!("Eintrag {} „{}“", e.id, e.title);
        if e.kind.is_card() || e.kind == Kind::Variant {
            list.push_str(&format!("{}\t{}\n", e.id, e.title));
        }
    }
    del_var(config::VAR_ENTRIES, &NOCTA);
    set_var(config::VAR_ENTRIES, &NOCTA, VOLATILE, list.as_bytes());
    // Ausgeblendetes steht weiter in der Liste für die Einstellungen, sonst käme es nie zurück
    found.entries.retain(|e| !cfg.hidden.contains(&e.id));
    if !found.entries.iter().any(|e| e.kind.is_card()) {
        return Err("keine Systeme gefunden".into());
    }
    let via_firmware = !bootnext_ignored();
    let started = || {
        del_var(config::VAR_TRY, &NOCTA);
        let _ = boot::set_watchdog_timer(0, 0x1_0000, None);
    };

    // Einmal-Auswahl aus dem laufenden System („Beim nächsten Start …“, bootctl set-oneshot)
    if let Some(id) = var("LoaderEntryOneShot", &LOADER).map(|v| from_utf16(&v)) {
        log!("Einmal-Auswahl {id}");
        started();
        let r = match found.start.iter().find(|(i, _)| i.eq_ignore_ascii_case(&id)) {
            Some((i, Start::File(..))) => {
                del_var("LoaderEntryOneShot", &LOADER);
                launch(own, &found, i, &Config::default(), via_firmware)
            }
            // systemd-boot liest und löscht die Variable selbst
            _ => run_sdboot(own, None, Some("menu-disabled")),
        };
        log!("Einmal-Auswahl fehlgeschlagen: {r:?}");
        del_var("LoaderEntryOneShot", &LOADER);
    }

    let last = text_var(config::VAR_LAST);
    let default = loaders::default_index(&found.entries, &cfg, last.as_deref());
    let mut countdown = true;
    if cfg.mode == Mode::Direct {
        // Menü überspringen, außer es wird gerade eine Taste gedrückt (die Tastatur braucht nach
        // dem Einschalten einen Moment)
        let until = clock.ms() + 700;
        let mut key = false;
        while clock.ms() < until && !key {
            key = read_key().is_some();
            boot::stall(Duration::from_millis(10));
        }
        if !key {
            started();
            let r = launch(own, &found, &found.entries[default].id, &cfg, via_firmware);
            log!("Start fehlgeschlagen: {r:?}");
        }
        countdown = false;
    }

    let mut screen = Screen::open().ok_or("keine Grafikausgabe")?;
    log!("Bildschirm {}x{}", screen.w, screen.h);
    screen.clear();
    let t0 = clock.ms();
    let mut ui = Ui::new(screen.w as i32, screen.h as i32, found.entries.clone(), &cfg, last.as_deref(), countdown, 0);
    log!("Aufbau {} ms", clock.ms() - t0);
    // Zeit ab dem ersten Bild zählen, damit der Aufbau keine Animation verschluckt
    let base = clock.ms();
    let now = || clock.ms() - base;
    let mut first = true;
    let mut frames = 0u32;
    loop {
        while let Some(k) = read_key() {
            ui.key(k, now());
        }
        let t = now();
        for r in ui.render(t) {
            screen.show(&ui, r);
            frames += 1;
        }
        if first {
            first = false;
            started();
            log!("Menü steht");
        }
        if let Some(a) = ui.tick(t) {
            log!("{frames} Bilder in {t} ms");
            screen.clear();
            let r = match a {
                Action::Launch(i) => launch(own, &found, &found.entries[i].id, &cfg, via_firmware),
                Action::Classic => {
                    log!("einfaches Menü (Taste M)");
                    run_sdboot(own, None, Some("menu-force"))
                }
            };
            // Zurück im Menü: Das System ließ sich nicht starten oder hat sich beendet
            log!("zurück im Menü: {r:?}");
            while read_key().is_some() {}
            screen = Screen::open().ok_or("keine Grafikausgabe")?;
            ui.failed(now());
        }
        boot::stall(Duration::from_millis(4));
    }
}

#[entry]
fn main() -> Status {
    let vendor = system::firmware_vendor().to_string();
    SERIAL.store(vendor.contains("EDK II"), Ordering::Relaxed);
    let Some(own) = own_volume() else { return Status::NOT_FOUND };
    if let Err(e) = run(own) {
        log!("Notausgang: {e}");
        let _ = boot::set_watchdog_timer(0, 0x1_0000, None);
        let e = run_sdboot(own, None, None);
        log!("systemd-boot: {e:?}");
    }
    // Ein Fehler lässt die Firmware ihren nächsten Eintrag nehmen (systemd-boot, Windows)
    Status::NOT_FOUND
}

fn own_volume() -> Option<Handle> {
    open::<LoadedImage>(boot::image_handle())?.device()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    if !PANICKED.swap(true, Ordering::Relaxed) {
        log!("Absturz: {info}");
        if let Some(own) = own_volume() {
            let _ = run_sdboot(own, None, None);
        }
    }
    runtime::reset(ResetType::COLD, Status::ABORTED, None);
    #[allow(clippy::empty_loop)]
    loop {}
}
