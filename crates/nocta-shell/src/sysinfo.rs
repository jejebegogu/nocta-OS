//! Systeminformationen für „Einstellungen → Über dieses System“ – alles aus echten Quellen
//! (/etc/os-release, /proc, statvfs), nichts geschätzt.

use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub host: Option<String>,
    pub cpu: Option<String>,
    pub cores: usize,
    pub memory_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
    pub disk_free_bytes: Option<u64>,
}

pub fn parse_os_release(s: &str) -> Option<String> {
    let get =
        |k: &str| s.lines().find_map(|l| l.strip_prefix(k).and_then(|v| v.strip_prefix('='))).map(|v| v.trim_matches('"').to_string());
    get("PRETTY_NAME").or_else(|| get("NAME"))
}

pub fn parse_cpu(s: &str) -> (Option<String>, usize) {
    let model = s.lines().find_map(|l| l.strip_prefix("model name").and_then(|v| v.split_once(':')).map(|(_, v)| v.trim().to_string()));
    let cores = s.lines().filter(|l| l.starts_with("processor")).count();
    (model, cores)
}

pub fn parse_meminfo(s: &str) -> Option<u64> {
    let kb: u64 = s.lines().find_map(|l| l.strip_prefix("MemTotal:"))?.split_whitespace().next()?.parse().ok()?;
    Some(kb * 1024)
}

fn statvfs(path: &Path) -> Option<(u64, u64)> {
    #[repr(C)]
    struct StatVfs {
        f_bsize: u64,
        f_frsize: u64,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_favail: u64,
        f_fsid: u64,
        f_flag: u64,
        f_namemax: u64,
        _spare: [i32; 6],
    }
    extern "C" {
        fn statvfs(path: *const std::os::raw::c_char, buf: *mut StatVfs) -> i32;
    }
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<StatVfs>::zeroed();
    // SAFETY: gültiger C-String, Puffer in der Größe von struct statvfs (x86-64/arm64 glibc)
    if unsafe { statvfs(c.as_ptr(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    let st = unsafe { st.assume_init() };
    Some((st.f_blocks * st.f_frsize, st.f_bavail * st.f_frsize))
}

/// Stand aus dem Paket (D-141, /usr/share/nocta/version, erste Zeile „Pre-Alpha 0.N“) statt
/// „(Entwicklung)“ aus dem ISO-Abbild: „Nocta Pre-Alpha 0.48“.
pub fn with_release_name(os: Option<String>, version_file: Option<String>) -> Option<String> {
    let name = version_file.as_deref().and_then(|v| v.lines().next()).map(str::trim).filter(|n| !n.is_empty());
    match (os, name) {
        (Some(o), Some(n)) if o.starts_with("Nocta") => Some(format!("Nocta {n}")),
        (o, _) => o,
    }
}

pub fn read() -> Info {
    let rd = |p: &str| std::fs::read_to_string(p).ok();
    let (cpu, cores) = rd("/proc/cpuinfo").map(|s| parse_cpu(&s)).unwrap_or((None, 0));
    let disk = statvfs(Path::new("/"));
    Info {
        os: with_release_name(rd("/etc/os-release").and_then(|s| parse_os_release(&s)), rd("/usr/share/nocta/version")),
        kernel: rd("/proc/sys/kernel/osrelease").map(|s| s.trim().to_string()),
        host: rd("/proc/sys/kernel/hostname").map(|s| s.trim().to_string()),
        cpu,
        cores,
        memory_bytes: rd("/proc/meminfo").and_then(|s| parse_meminfo(&s)),
        disk_total_bytes: disk.map(|d| d.0),
        disk_free_bytes: disk.map(|d| d.1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_name_from_package() {
        let os = Some("Nocta (Entwicklung)".to_string());
        assert_eq!(with_release_name(os.clone(), Some("Pre-Alpha 0.48\n1:0.48.1\n".into())).as_deref(), Some("Nocta Pre-Alpha 0.48"));
        assert_eq!(with_release_name(os.clone(), None), os);
        assert_eq!(with_release_name(Some("Debian".into()), Some("Pre-Alpha 0.48".into())).as_deref(), Some("Debian"));
    }

    #[test]
    fn parsers() {
        assert_eq!(
            parse_os_release("NAME=\"Debian GNU/Linux\"\nPRETTY_NAME=\"Nocta (Debian 13)\"\n").as_deref(),
            Some("Nocta (Debian 13)")
        );
        assert_eq!(parse_os_release("NAME=Nocta\n").as_deref(), Some("Nocta"));
        let (m, n) = parse_cpu("processor\t: 0\nmodel name\t: AMD Ryzen 7 7840U\nprocessor\t: 1\nmodel name\t: AMD Ryzen 7 7840U\n");
        assert_eq!((m.as_deref(), n), (Some("AMD Ryzen 7 7840U"), 2));
        assert_eq!(parse_meminfo("MemTotal:       16314612 kB\nMemFree: 1 kB\n"), Some(16314612 * 1024));
    }

    #[test]
    fn real_system_has_kernel_memory_and_disk() {
        let i = read();
        assert!(i.kernel.is_some() && i.memory_bytes.unwrap_or(0) > 0);
        let (t, f) = (i.disk_total_bytes.unwrap(), i.disk_free_bytes.unwrap());
        assert!(t > 0 && f <= t);
    }
}
