//! nocta-gpu-wach – hält RTX-50-Karten während eines Spiels wach (D-143).
//!
//! Auf RTX-50-Karten hält NVIDIAs Linux-Treiber gelegentlich das Signal „Arbeit fertig“ für 1 bis
//! 10 Sekunden zurück; das Spiel steht so lange (NVIDIA/open-gpu-kernel-modules#880). Laut Berichten
//! dort hilft andere Arbeit auf der Karte. Dieses Programm gibt ihr alle 5 ms eine winzige Aufgabe
//! (4 Bytes füllen), zeichnet nichts und fasst das Spiel nicht an. Verfahren und Werte nach
//! rtx50-keepalive (MIT, github.com/wmuschetto/rtx50-keepalive), hier neu geschrieben.
//!
//! Der Compositor startet es mit dem ersten Proton-Fenster und beendet es nach dem letzten.
//! Abschalten: `aus` in `~/.config/nocta/gpu-wach`. `an` lässt es auch auf anderen Karten laufen.

use ash::vk;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(5);
/// Aufgaben, die zugleich unterwegs sein dürfen: reicht bei 5 ms für gut 10 Sekunden Stillstand
const SLOTS: usize = 2048;
/// Ab hier gilt eine Aufgabe als zurückgehalten; normal ist deutlich unter 1 ms
const LATE: Duration = Duration::from_millis(20);
/// Der NVIDIA-Treiber öffnet je Fence eine Datei
const FILES: u64 = SLOTS as u64 + 64;

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// Nur RTX 50 (Vorgabe)
    Auto,
    On,
    Off,
}

fn parse_mode(s: &str) -> Mode {
    match s.trim() {
        "aus" | "off" | "0" => Mode::Off,
        "an" | "on" | "1" => Mode::On,
        _ => Mode::Auto,
    }
}

fn mode() -> Mode {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")));
    let text = dir.and_then(|d| std::fs::read_to_string(d.join("nocta/gpu-wach")).ok());
    parse_mode(&text.unwrap_or_default())
}

/// GeForce RTX 5050 bis 5090, auch Ti, Super und Laptop. Nicht „RTX 5000 Ada“ (ältere Bauart).
fn is_rtx50(vendor: u32, name: &str) -> bool {
    vendor == 0x10de
        && name.split_once("GeForce RTX 50").is_some_and(|(_, rest)| {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            digits == 2
        })
}

/// Fasst aufeinanderfolgende verspätete Aufgaben zu einem Aussetzer zusammen
#[derive(Default)]
struct Holds {
    open: Option<Duration>,
    count: u32,
    longest: Duration,
}

impl Holds {
    /// Dauer einer fertigen Aufgabe eintragen; liefert den längsten Wert eines gerade beendeten Aussetzers
    fn add(&mut self, took: Duration) -> Option<Duration> {
        self.longest = self.longest.max(took);
        if took > LATE {
            self.open = Some(self.open.unwrap_or_default().max(took));
            return None;
        }
        let ended = self.open.take();
        self.count += ended.is_some() as u32;
        ended
    }
}

fn raise_file_limit() -> Result<(), String> {
    // SAFETY: getrlimit/setrlimit lesen und schreiben nur die übergebene Struktur
    unsafe {
        let mut l: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) != 0 {
            return Err("Datei-Limit nicht lesbar".into());
        }
        if l.rlim_max < FILES {
            return Err(format!("Datei-Limit zu niedrig ({}, nötig {FILES})", l.rlim_max));
        }
        l.rlim_cur = l.rlim_cur.max(FILES);
        if libc::setrlimit(libc::RLIMIT_NOFILE, &l) != 0 {
            return Err("Datei-Limit nicht setzbar".into());
        }
    }
    Ok(())
}

fn run(mode: Mode) -> Result<(), String> {
    let step = |what: &'static str| move |e: vk::Result| format!("{what}: {e}");
    // SAFETY: Alle Vulkan-Objekte leben bis zum Ende der Funktion, werden nur aus diesem Thread benutzt
    // und erst nach device_wait_idle freigegeben. Bei einem Fehler endet das Programm gleich danach.
    unsafe {
        let entry = ash::Entry::load().map_err(|e| format!("Vulkan nicht ladbar: {e}"))?;
        let app = vk::ApplicationInfo::default().application_name(c"nocta-gpu-wach").api_version(vk::API_VERSION_1_1);
        let instance =
            entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).map_err(step("Vulkan-Instanz"))?;
        let devices = instance.enumerate_physical_devices().map_err(step("Grafikkarten"))?;
        let found = devices.into_iter().find_map(|d| {
            let p = instance.get_physical_device_properties(d);
            let name = p.device_name_as_c_str().unwrap_or_default().to_string_lossy().into_owned();
            (mode == Mode::On || is_rtx50(p.vendor_id, &name)).then_some((d, name))
        });
        let Some((physical, name)) = found else {
            eprintln!("nocta-gpu-wach: keine RTX-50-Karte, nichts zu tun");
            return Ok(());
        };
        raise_file_limit()?;
        // Füllen dürfen nur Warteschlangen mit Grafik oder Compute
        let family = instance
            .get_physical_device_queue_family_properties(physical)
            .iter()
            .position(|f| f.queue_flags.intersects(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE))
            .ok_or("keine passende Warteschlange")? as u32;
        let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[0.0])];
        let device = instance
            .create_device(physical, &vk::DeviceCreateInfo::default().queue_create_infos(&queues), None)
            .map_err(step("Vulkan-Gerät"))?;
        let queue = device.get_device_queue(family, 0);

        let buffer = device
            .create_buffer(&vk::BufferCreateInfo::default().size(4).usage(vk::BufferUsageFlags::TRANSFER_DST), None)
            .map_err(step("Puffer"))?;
        let need = device.get_buffer_memory_requirements(buffer);
        // Bei Puffern ohne besondere Merkmale ist immer mindestens ein Speichertyp erlaubt
        let alloc = vk::MemoryAllocateInfo::default().allocation_size(need.size).memory_type_index(need.memory_type_bits.trailing_zeros());
        let memory = device.allocate_memory(&alloc, None).map_err(step("Speicher"))?;
        device.bind_buffer_memory(buffer, memory, 0).map_err(step("Speicher binden"))?;

        let pool = device
            .create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family), None)
            .map_err(step("Befehlsvorrat"))?;
        let info = vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(SLOTS as u32);
        let commands = device.allocate_command_buffers(&info).map_err(step("Befehle"))?;
        let mut free = VecDeque::with_capacity(SLOTS);
        for c in commands {
            device.begin_command_buffer(c, &vk::CommandBufferBeginInfo::default()).map_err(step("Befehle"))?;
            device.cmd_fill_buffer(c, buffer, 0, 4, 0);
            device.end_command_buffer(c).map_err(step("Befehle"))?;
            free.push_back((c, device.create_fence(&vk::FenceCreateInfo::default(), None).map_err(step("Fence"))?));
        }

        eprintln!("nocta-gpu-wach: läuft auf {name}");
        let start = Instant::now();
        let (mut jobs, mut holds) = (0u64, Holds::default());
        let mut busy: VecDeque<(vk::CommandBuffer, vk::Fence, Instant)> = VecDeque::with_capacity(SLOTS);
        let mut next = start;
        while !STOP.load(Ordering::Relaxed) {
            if let Some((c, f)) = free.pop_front() {
                let buffers = [c];
                device.queue_submit(queue, &[vk::SubmitInfo::default().command_buffers(&buffers)], f).map_err(step("Aufgabe"))?;
                busy.push_back((c, f, Instant::now()));
                jobs += 1;
            }
            // Auf die älteste warten: Genau dieses Signal bleibt beim Fehler aus
            while let Some(&(c, f, since)) = busy.front() {
                let left = (next + TICK).saturating_duration_since(Instant::now());
                match device.wait_for_fences(&[f], true, left.as_nanos() as u64) {
                    Ok(()) => {}
                    Err(vk::Result::TIMEOUT) => break,
                    Err(e) => return Err(format!("Warten: {e}")),
                }
                if let Some(d) = holds.add(since.elapsed()) {
                    eprintln!("nocta-gpu-wach: AUSSETZER, Karte meldete sich {} ms nicht", d.as_millis());
                }
                device.reset_fences(&[f]).map_err(step("Fence"))?;
                busy.pop_front();
                free.push_back((c, f));
            }
            next += TICK;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else {
                // Nach einer Verspätung nicht mit einem Schwall aufholen
                next = now;
            }
        }
        eprintln!(
            "nocta-gpu-wach: beendet nach {} s, {jobs} Aufgaben, {} Aussetzer, längste {:.1} ms",
            start.elapsed().as_secs(),
            holds.count + holds.open.is_some() as u32,
            holds.longest.as_secs_f64() * 1000.0
        );
        let _ = device.device_wait_idle();
        for f in free.iter().map(|x| x.1).chain(busy.iter().map(|x| x.1)) {
            device.destroy_fence(f, None);
        }
        device.destroy_command_pool(pool, None);
        device.destroy_buffer(buffer, None);
        device.free_memory(memory, None);
        device.destroy_device(None);
        instance.destroy_instance(None);
    }
    Ok(())
}

fn main() {
    let mode = mode();
    if mode == Mode::Off {
        eprintln!("nocta-gpu-wach: abgeschaltet (~/.config/nocta/gpu-wach)");
        return;
    }
    // Steam-Overlay und MangoHud gehören nicht in dieses Programm. Vor dem ersten Thread gesetzt.
    std::env::set_var("VK_LOADER_LAYERS_DISABLE", "~all~");
    // SAFETY: Der Behandler setzt nur einen Merker; PDEATHSIG beendet uns mit dem Compositor
    unsafe {
        let handler = on_stop as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::signal(libc::SIGTERM, handler);
        libc::signal(libc::SIGINT, handler);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
    }
    if let Err(e) = run(mode) {
        eprintln!("nocta-gpu-wach: aus ({e})");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rtx50_is_kept_awake() {
        for n in ["NVIDIA GeForce RTX 5070 Ti", "NVIDIA GeForce RTX 5090", "NVIDIA GeForce RTX 5060 Laptop GPU"] {
            assert!(is_rtx50(0x10de, n), "{n}");
        }
        for n in ["NVIDIA GeForce RTX 4080", "NVIDIA RTX 5000 Ada Generation", "NVIDIA GeForce GTX 1660", "llvmpipe"] {
            assert!(!is_rtx50(0x10de, n), "{n}");
        }
        assert!(!is_rtx50(0x8086, "GeForce RTX 5070"));
    }

    #[test]
    fn mode_file() {
        assert_eq!((parse_mode("aus\n"), parse_mode("an"), parse_mode("")), (Mode::Off, Mode::On, Mode::Auto));
    }

    #[test]
    fn late_jobs_in_a_row_are_one_hold() {
        let ms = Duration::from_millis;
        let mut h = Holds::default();
        let ended: Vec<_> = [1, 2900, 2895, 40, 1, 1].iter().filter_map(|&t| h.add(ms(t))).collect();
        assert_eq!((ended, h.count, h.longest), (vec![ms(2900)], 1, ms(2900)));
    }
}
