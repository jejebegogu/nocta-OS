//! Auslastung der Grafikkarte für die obere Leiste, ohne sie zu wecken.
//!
//! - NVIDIA: NVML (`libnvidia-ml.so.1`, kommt mit dem Treiber und wird erst bei Bedarf geladen).
//! - AMD: `gpu_busy_percent` in sysfs.
//! - Intel: Rechenzeit der eigenen Programme aus `/proc/<pid>/fdinfo` (i915 und xe). Eine Gesamtzahl gibt der
//!   Kernel dort nur mit Sonderrechten heraus.
//!
//! Eine schlafende Karte (Laufzeit-Stromsparen) wird nicht angefasst, sie zählt als 0 %.

use std::collections::{HashMap, HashSet};
use std::ffi::{c_int, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(2);
/// Darf die Karte einschlafen und tut sie nichts, bleibt sie so lange in Ruhe
const REST: Duration = Duration::from_secs(30);
/// So oft wird nach Programmen gesucht, die neu mit der Karte arbeiten (Intel)
const SEARCH: Duration = Duration::from_secs(10);

/// Messfaden: eigener Faden, damit ein hängender Treiber die übrigen Leistenwerte nicht aufhält
#[derive(Clone, Default)]
pub struct Meter {
    percent: Arc<Mutex<Option<u32>>>,
    wanted: Arc<AtomicBool>,
}

impl Meter {
    pub fn spawn() -> Meter {
        let m = Meter::default();
        let own = m.clone();
        // Zum Ausprobieren ohne Grafikkarte: Ordner mit nachgestellten Karten
        let drm = std::env::var_os("NOCTA_DRM_DIR").map_or_else(|| PathBuf::from("/sys/class/drm"), PathBuf::from);
        std::thread::spawn(move || {
            let mut source: Option<Source> = None;
            loop {
                let v = if own.wanted.load(Ordering::Relaxed) {
                    source.get_or_insert_with(|| Source::find(&drm)).read()
                } else {
                    source = None; // gibt auch NVML frei
                    None
                };
                *own.percent.lock().unwrap() = v;
                std::thread::sleep(EVERY);
            }
        });
        m
    }

    /// Letzter Wert; `wanted` schaltet das Messen ein und aus
    pub fn percent(&self, wanted: bool) -> Option<u32> {
        self.wanted.store(wanted, Ordering::Relaxed);
        self.percent.lock().unwrap().filter(|_| wanted)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Vendor {
    Intel,
    Amd,
    Nvidia,
}

#[derive(Clone, Debug, PartialEq)]
struct Card {
    device: PathBuf,
    vendor: Vendor,
    /// Grafikspeicher (AMD): unterscheidet eine Karte von der Grafik im Prozessor
    vram: u64,
}

fn line(p: PathBuf) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// Karten in `/sys/class/drm`, die wichtigste zuerst: NVIDIA, AMD nach Speicher, Intel
fn cards(drm: &Path) -> Vec<Card> {
    let mut v: Vec<Card> = std::fs::read_dir(drm)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().and_then(|n| n.strip_prefix("card")).is_some_and(|n| n.parse::<u32>().is_ok()))
        .filter_map(|e| {
            let device = e.path().join("device");
            let vendor = match line(device.join("vendor"))?.as_str() {
                "0x10de" => Vendor::Nvidia,
                "0x1002" => Vendor::Amd,
                "0x8086" => Vendor::Intel,
                _ => return None,
            };
            let vram = line(device.join("mem_info_vram_total")).and_then(|s| s.parse().ok()).unwrap_or(0);
            Some(Card { device, vendor, vram })
        })
        .collect();
    v.sort_by(|a, b| (b.vendor, b.vram).cmp(&(a.vendor, a.vram)).then_with(|| a.device.cmp(&b.device)));
    v
}

impl Card {
    fn asleep(&self) -> bool {
        line(self.device.join("power/runtime_status")).is_some_and(|s| s == "suspended")
    }
    fn may_sleep(&self) -> bool {
        line(self.device.join("power/control")).is_some_and(|s| s == "auto")
    }
}

struct Source {
    cards: Vec<Card>,
    nvml: Option<Nvml>,
    clients: Clients,
    /// Messungen ohne Last nacheinander
    idle: u32,
    rest_until: Option<Instant>,
}

impl Source {
    fn find(drm: &Path) -> Source {
        Source { cards: cards(drm), nvml: None, clients: Clients::default(), idle: 0, rest_until: None }
    }

    /// Prozent der wichtigsten Karte. Schweigt sie, gibt es keinen Wert statt dem der falschen Karte.
    fn read(&mut self) -> Option<u32> {
        if self.rest_until.is_some_and(|t| Instant::now() < t) {
            return Some(0);
        }
        self.rest_until = None;
        let c = self.cards.first()?;
        if c.asleep() {
            self.nvml = None;
            return Some(0);
        }
        let v = match c.vendor {
            Vendor::Nvidia => {
                if self.nvml.is_none() {
                    self.nvml = Nvml::open();
                }
                self.nvml.as_ref().and_then(Nvml::busiest)
            }
            Vendor::Amd => line(c.device.join("gpu_busy_percent")).and_then(|s| s.parse().ok()),
            Vendor::Intel => self.clients.read(Path::new("/proc")),
        }?
        .min(100);
        self.idle = if v == 0 { self.idle + 1 } else { 0 };
        // Offenes NVML hielte eine Karte wach, die gerade einschlafen könnte
        if c.vendor == Vendor::Nvidia && self.idle >= 3 && c.may_sleep() {
            (self.nvml, self.idle) = (None, 0);
            self.rest_until = Some(Instant::now() + REST);
        }
        Some(v)
    }
}

// ---- NVIDIA -------------------------------------------------------------------------------------

type Handle = *mut c_void;

/// `nvmlUtilization_t`
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

struct Nvml {
    lib: libloading::Library,
}

impl Nvml {
    fn open() -> Option<Nvml> {
        // SAFETY: Bibliothek des Treibers; Signaturen nach der NVML-Referenz (nvml.h), 0 ist NVML_SUCCESS
        unsafe {
            let lib = libloading::Library::new("libnvidia-ml.so.1").ok()?;
            let init: libloading::Symbol<unsafe extern "C" fn() -> c_int> = lib.get(b"nvmlInit_v2\0").ok()?;
            (init() == 0).then_some(())?;
            Some(Nvml { lib })
        }
    }

    /// Höchste Auslastung aller NVIDIA-Karten
    fn busiest(&self) -> Option<u32> {
        // SAFETY: wie oben; NVML ist gestartet, alle Zeiger zeigen auf lebende Variablen
        unsafe {
            let count: libloading::Symbol<unsafe extern "C" fn(*mut c_uint) -> c_int> = self.lib.get(b"nvmlDeviceGetCount_v2\0").ok()?;
            let handle: libloading::Symbol<unsafe extern "C" fn(c_uint, *mut Handle) -> c_int> =
                self.lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            let rates: libloading::Symbol<unsafe extern "C" fn(Handle, *mut Utilization) -> c_int> =
                self.lib.get(b"nvmlDeviceGetUtilizationRates\0").ok()?;
            let mut n = 0;
            (count(&mut n) == 0).then_some(())?;
            (0..n)
                .filter_map(|i| {
                    let (mut h, mut u) = (std::ptr::null_mut(), Utilization::default());
                    (handle(i, &mut h) == 0 && rates(h, &mut u) == 0).then_some(u.gpu)
                })
                .max()
        }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: Gegenstück zu nvmlInit_v2, danach wird die Bibliothek nicht mehr benutzt
        unsafe {
            if let Ok(f) = self.lib.get::<unsafe extern "C" fn() -> c_int>(b"nvmlShutdown\0") {
                f();
            }
        }
    }
}

// ---- Intel --------------------------------------------------------------------------------------

/// Verbrauch eines Programms je Einheit (render, video …)
#[derive(Clone, Debug, Default, PartialEq)]
struct Usage {
    client: String,
    /// Einheit → (verbraucht, gesamt). i915 zählt Nanosekunden (gesamt 0: gegen die Uhr), xe Takte
    engines: HashMap<String, (u64, u64)>,
}

/// `drm-…`-Zeilen aus fdinfo (docs.kernel.org/gpu/drm-usage-stats.html); nur Intel-Treiber
fn parse_fdinfo(s: &str) -> Option<Usage> {
    let mut u = Usage::default();
    let mut capacity: HashMap<&str, u64> = HashMap::new();
    let (mut driver, mut pdev, mut id) = ("", "", "");
    for l in s.lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v = v.trim();
        let num = || v.split_whitespace().next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        match k {
            "drm-driver" => driver = v,
            "drm-pdev" => pdev = v,
            "drm-client-id" => id = v,
            _ => {
                if let Some(e) = k.strip_prefix("drm-engine-capacity-") {
                    capacity.insert(e, num());
                } else if let Some(e) = k.strip_prefix("drm-engine-").or_else(|| k.strip_prefix("drm-cycles-")) {
                    u.engines.entry(e.into()).or_default().0 = num();
                } else if let Some(e) = k.strip_prefix("drm-total-cycles-") {
                    u.engines.entry(e.into()).or_default().1 = num();
                }
            }
        }
    }
    if !matches!(driver, "i915" | "xe") || id.is_empty() {
        return None;
    }
    for (e, n) in capacity {
        if let Some(x) = u.engines.get_mut(e) {
            x.0 /= n.max(1);
        }
    }
    u.client = format!("{pdev}/{id}");
    Some(u)
}

/// Auslastung der am stärksten beschäftigten Einheit zwischen zwei Messungen
fn busy(before: &HashMap<String, Usage>, now: &HashMap<String, Usage>, elapsed: Duration) -> u32 {
    let mut sum: HashMap<&str, f64> = HashMap::new();
    for (id, u) in now {
        let Some(b) = before.get(id) else { continue };
        for (e, (used, total)) in &u.engines {
            let Some((used0, total0)) = b.engines.get(e) else { continue };
            let span = if *total > 0 { total.saturating_sub(*total0) as f64 } else { elapsed.as_nanos() as f64 };
            if span > 0.0 {
                *sum.entry(e).or_default() += used.saturating_sub(*used0) as f64 / span;
            }
        }
    }
    (sum.values().copied().fold(0.0, f64::max).min(1.0) * 100.0).round() as u32
}

#[derive(Default)]
struct Clients {
    files: Vec<PathBuf>,
    searched: Option<Instant>,
    last: Option<(HashMap<String, Usage>, Instant)>,
}

impl Clients {
    fn read(&mut self, proc: &Path) -> Option<u32> {
        if self.searched.is_none_or(|t| t.elapsed() >= SEARCH) {
            self.files = drm_files(proc);
            self.searched = Some(Instant::now());
        }
        let at = Instant::now();
        // Derselbe Zugang kann in mehreren Programmen offen sein und zählt nur einmal
        let now: HashMap<String, Usage> =
            self.files.iter().filter_map(|f| parse_fdinfo(&std::fs::read_to_string(f).ok()?)).map(|u| (u.client.clone(), u)).collect();
        if now.is_empty() {
            return None;
        }
        let v = self.last.as_ref().map(|(b, t)| busy(b, &now, at - *t));
        self.last = Some((now, at));
        v
    }
}

/// fdinfo aller offenen `/dev/dri`-Zugänge; fremde und geschützte Programme bleiben außen vor
fn drm_files(proc: &Path) -> Vec<PathBuf> {
    let list = |p: &Path| std::fs::read_dir(p).into_iter().flatten().flatten();
    let pids = list(proc).filter(|e| e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())));
    let mut seen = HashSet::new();
    pids.flat_map(|p| list(&p.path().join("fd")).map(move |f| (p.path(), f)).collect::<Vec<_>>())
        .filter(|(_, f)| std::fs::read_link(f.path()).is_ok_and(|t| t.starts_with("/dev/dri")))
        .map(|(p, f)| p.join("fdinfo").join(f.file_name()))
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nocta-gpu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn write(p: PathBuf, s: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }

    #[test]
    fn picks_the_big_card_and_never_touches_a_sleeping_one() {
        let d = dir("cards");
        write(d.join("card0/device/vendor"), "0x1002\n");
        write(d.join("card0/device/mem_info_vram_total"), "536870912\n");
        write(d.join("card0/device/gpu_busy_percent"), "3\n");
        write(d.join("card1/device/vendor"), "0x1002\n");
        write(d.join("card1/device/mem_info_vram_total"), "17163091968\n");
        write(d.join("card1/device/gpu_busy_percent"), "87\n");
        write(d.join("card1-DP-1/device/vendor"), "0x10de\n");
        let mut s = Source::find(&d);
        assert_eq!(s.cards.len(), 2, "Anschlüsse sind keine Karten");
        assert_eq!(s.read(), Some(87));
        write(d.join("card1/device/power/runtime_status"), "suspended\n");
        assert_eq!(s.read(), Some(0));
        write(d.join("card2/device/vendor"), "0x10de\n");
        assert_eq!(cards(&d)[0].vendor, Vendor::Nvidia);
        assert_eq!(Source::find(&dir("none")).read(), None, "ohne Karte kein Wert");
        std::fs::remove_dir_all(d).unwrap();
    }

    fn i915(id: u32, render: u64, video: u64) -> String {
        format!("pos:\t0\ndrm-driver:\ti915\ndrm-client-id:\t{id}\ndrm-pdev:\t0000:00:02.0\ndrm-engine-render:\t{render} ns\ndrm-engine-video:\t{video} ns\ndrm-engine-capacity-video:\t2\n")
    }

    #[test]
    fn intel_sums_programs_per_engine() {
        let map = |v: &[String]| v.iter().filter_map(|s| parse_fdinfo(s)).map(|u| (u.client.clone(), u)).collect::<HashMap<_, _>>();
        let a = map(&[i915(1, 0, 0), i915(2, 5_000, 0)]);
        // Je Sekunde: render 200 + 100 ms, video 1000 ms auf zwei Einheiten; Nr. 3 ist neu und zählt noch nicht
        let b = map(&[i915(1, 200_000_000, 1_000_000_000), i915(2, 100_005_000, 0), i915(3, 900_000_000, 0)]);
        assert_eq!(busy(&a, &b, Duration::from_secs(1)), 50);
        let xe = |used: u64, total: u64| {
            format!("drm-driver:\txe\ndrm-client-id:\t4\ndrm-pdev:\tx\ndrm-cycles-rcs:\t{used}\ndrm-total-cycles-rcs:\t{total}\n")
        };
        assert_eq!(busy(&map(&[xe(10, 1000)]), &map(&[xe(260, 2000)]), Duration::from_secs(9)), 25, "Takte statt Uhr");
        assert_eq!(parse_fdinfo("drm-driver:\tamdgpu\ndrm-client-id:\t1\n"), None);
        assert_eq!(parse_fdinfo("pos:\t0\nflags:\t02\n"), None);
    }

    #[test]
    fn finds_open_cards_in_proc() {
        let d = dir("proc");
        write(d.join("42/fdinfo/7"), &i915(1, 0, 0));
        std::fs::create_dir_all(d.join("42/fd")).unwrap();
        std::os::unix::fs::symlink("/dev/dri/renderD128", d.join("42/fd/7")).unwrap();
        std::os::unix::fs::symlink("/dev/null", d.join("42/fd/1")).unwrap();
        let mut c = Clients::default();
        assert_eq!(c.read(&d), None, "erst die zweite Messung ergibt eine Last");
        assert_eq!(c.files, [d.join("42/fdinfo/7")]);
        assert_eq!(c.read(&d), Some(0));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn without_nvidia_driver_there_is_no_value() {
        if !Path::new("/dev/nvidiactl").exists() {
            assert!(Nvml::open().and_then(|n| n.busiest()).is_none());
        }
    }
}
