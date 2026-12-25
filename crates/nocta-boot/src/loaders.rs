//! Welche Systeme stehen im Menü? Auswertung von Starteinträgen und Fremd-Bootloadern
//! (reine Textarbeit, die Dateien liest das UEFI-Programm).
use crate::config::{Config, DEFAULT_ID, LAST_ID, WINDOWS_ID};
use alloc::{string::String, string::ToString, vec::Vec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Nocta,
    Windows,
    /// Anderes System (Kachel mit Anfangsbuchstabe)
    Other,
    /// Varianten von Nocta: sicherer Modus, vorheriger Kernel …
    Variant,
    Firmware,
    Reboot,
    PowerOff,
}

impl Kind {
    /// Große Kachel (Systeme) statt kleinem Knopf (Werkzeuge)
    pub fn is_card(self) -> bool {
        matches!(self, Kind::Nocta | Kind::Windows | Kind::Other)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub kind: Kind,
}

impl Entry {
    pub fn new(id: &str, title: &str, kind: Kind) -> Entry {
        Entry { id: id.to_string(), title: title.to_string(), kind }
    }
}

/// Eigene Namen auf Englisch. Die Liste für die Einstellungen (`VAR_ENTRIES`) bleibt deutsch, dort
/// übersetzt nocta-sysconf.
pub fn english(e: &mut Entry) {
    let t = match e.id.as_str() {
        "nocta-safe.conf" => "Safe mode",
        "nocta-old.conf" => "Previous kernel",
        "auto-firmware" => "BIOS settings",
        "auto-reboot" => "Restart",
        "auto-poweroff" => "Shut down",
        _ => return,
    };
    e.title = t.to_string();
}

/// Starteintrag (loader/entries/*.conf) auswerten; None, wenn nichts Startbares darin steht
pub fn parse_type1(file: &str, text: &str) -> Option<Entry> {
    let id = file.to_ascii_lowercase();
    if !id.ends_with(".conf") || id.starts_with("auto-") {
        return None;
    }
    let (mut title, mut bootable) = (None, false);
    for l in text.lines().map(str::trim) {
        let Some((k, v)) = l.split_once(char::is_whitespace) else { continue };
        match k {
            "title" => title = Some(v.trim().to_string()),
            "linux" | "efi" | "uki" => bootable = true,
            _ => {}
        }
    }
    if !bootable {
        return None;
    }
    let title = title.unwrap_or_else(|| id.trim_end_matches(".conf").to_string());
    if id == DEFAULT_ID {
        return Some(Entry::new(&id, "Nocta", Kind::Nocta));
    }
    if id.starts_with("nocta-") {
        let short = match id.as_str() {
            "nocta-safe.conf" => "Sicherer Modus".to_string(),
            "nocta-old.conf" => "Vorheriger Kernel".to_string(),
            // „Nocta Live (installieren)“ → „Nocta Live“
            _ => title.split(" (").next().unwrap_or(&title).to_string(),
        };
        return Some(Entry { id, title: short, kind: Kind::Variant });
    }
    Some(Entry { id, title, kind: Kind::Other })
}

/// Bootloader anderer Systeme in EFI/<Verzeichnis>/, in dieser Reihenfolge gesucht
pub const FOREIGN: &[&str] = &["shimx64.efi", "grubx64.efi", "refind_x64.efi", "limine_x64.efi", "elilo.efi"];

/// Verzeichnisse, die nie ein eigenes System sind
pub fn skip_dir(dir: &str) -> bool {
    ["boot", "systemd", "nocta", "microsoft", "linux", "tools", "memtest86"].iter().any(|d| dir.eq_ignore_ascii_case(d))
}

/// Anzeigename aus dem Verzeichnisnamen
pub fn foreign_title(dir: &str) -> String {
    for (d, t) in [
        ("ubuntu", "Ubuntu"),
        ("fedora", "Fedora"),
        ("opensuse", "openSUSE"),
        ("arch", "Arch Linux"),
        ("linuxmint", "Linux Mint"),
        ("pop", "Pop!_OS"),
    ] {
        if dir.eq_ignore_ascii_case(d) {
            return t.to_string();
        }
    }
    let mut c = dir.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// UUID des Dateisystems, auf dem GRUB seine Konfiguration sucht (EFI/<dir>/grub.cfg)
pub fn grub_uuid(cfg: &str) -> Option<[u8; 16]> {
    cfg.split(|c: char| c.is_whitespace() || c == '\'' || c == '"' || c == '=').find_map(parse_uuid)
}

/// Dieselbe Angabe, fest in GRUB eingebaut: So macht es grub-install ohne Secure Boot (Arch,
/// Garuda, Manjaro …), eine grub.cfg liegt dann nicht daneben.
pub fn embedded_uuid(efi: &[u8]) -> Option<[u8; 16]> {
    const KEY: &[u8] = b"search.fs_uuid ";
    efi.windows(KEY.len() + 36).filter(|w| w.starts_with(KEY)).find_map(|w| parse_uuid(core::str::from_utf8(&w[KEY.len()..]).ok()?))
}

/// Überbleibsel eines gelöschten Systems: Das Dateisystem, das sein Bootloader sucht, gibt es
/// nicht mehr. Im Zweifel nein, denn ein lebendes System darf nie verschwinden: Mit LUKS, LVM oder
/// RAID im Rechner kann das gesuchte Dateisystem in einem solchen Behälter liegen.
pub fn is_stale(wanted: Option<[u8; 16]>, heads: &[Vec<u8>]) -> bool {
    wanted.is_some_and(|u| !heads.iter().any(|h| is_container(h) || fs_uuid(h) == Some(u)))
}

/// Partition, deren Dateisysteme von außen nicht zu sehen sind (LUKS, LVM, Linux-RAID)
fn is_container(head: &[u8]) -> bool {
    const MD: &[u8] = &[0xfc, 0x4e, 0x2b, 0xa9];
    head.starts_with(b"LUKS\xba\xbe")
        || (0..4).any(|s| head.get(s * 512..s * 512 + 8) == Some(b"LABELONE"))
        || head.starts_with(MD)
        || head.get(4096..4100) == Some(MD)
}

pub fn parse_uuid(s: &str) -> Option<[u8; 16]> {
    let b = s.as_bytes();
    if b.len() != 36 || [8, 13, 18, 23].iter().any(|&i| b[i] != b'-') {
        return None;
    }
    let mut out = [0u8; 16];
    let mut hex = b.iter().filter(|c| **c != b'-').map(|c| (*c as char).to_digit(16));
    for o in &mut out {
        *o = (hex.next()?? * 16 + hex.next()??) as u8;
    }
    hex.next().is_none().then_some(out)
}

/// UUID eines Dateisystems aus dem Anfang der Partition (ext2–4, Btrfs, XFS, F2FS)
pub fn fs_uuid(head: &[u8]) -> Option<[u8; 16]> {
    let at = |o: usize| head.get(o..o + 16).and_then(|s| s.try_into().ok());
    if head.get(..4) == Some(b"XFSB") {
        return at(32);
    }
    if head.get(0x438..0x43a) == Some(&[0x53, 0xef]) {
        return at(0x468);
    }
    if head.get(0x10040..0x10048) == Some(b"_BHRfS_M") {
        return at(0x10020);
    }
    if head.get(0x400..0x404) == Some(&[0x10, 0x20, 0xf5, 0xf2]) {
        return at(0x46c);
    }
    None
}

/// BitLocker-Partition (Kennung im Startsektor)?
pub fn is_bitlocker(head: &[u8]) -> bool {
    head.get(3..11) == Some(b"-FVE-FS-")
}

/// Reihenfolge im Menü: Nocta, Windows, andere, dann Varianten und Werkzeuge
pub fn arrange(mut e: Vec<Entry>) -> Vec<Entry> {
    let rank = |k: Kind| match k {
        Kind::Nocta => 0,
        Kind::Windows => 1,
        Kind::Other => 2,
        Kind::Variant => 3,
        Kind::Firmware => 4,
        Kind::Reboot => 5,
        Kind::PowerOff => 6,
    };
    e.sort_by(|a, b| rank(a.kind).cmp(&rank(b.kind)).then_with(|| a.title.cmp(&b.title)));
    e.dedup_by(|a, b| a.id == b.id);
    e
}

/// Index des Standardsystems (nur echte Systeme, nie „Ausschalten“)
pub fn default_index(entries: &[Entry], cfg: &Config, last: Option<&str>) -> usize {
    let want = if cfg.default == LAST_ID { last.unwrap_or(DEFAULT_ID) } else { &cfg.default };
    let bootable = |e: &&Entry| e.kind.is_card() || e.kind == Kind::Variant;
    let find = |id: &str| entries.iter().position(|e| e.id.eq_ignore_ascii_case(id) && bootable(&e));
    find(want).or_else(|| find(DEFAULT_ID)).or_else(|| find(WINDOWS_ID)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Mode;

    #[test]
    fn nocta_entries() {
        let e = parse_type1("nocta.conf", "title   Nocta\nsort-key a\nlinux   /nocta/vmlinuz\n").unwrap();
        assert_eq!((e.kind, e.title.as_str()), (Kind::Nocta, "Nocta"));
        let e = parse_type1("nocta-safe.conf", "title Nocta (sicherer Grafikmodus)\nlinux /nocta/vmlinuz\n").unwrap();
        assert_eq!((e.kind, e.title.as_str()), (Kind::Variant, "Sicherer Modus"));
        let e = parse_type1("nocta-live.conf", "title Nocta Live (installieren)\nlinux /nocta/vmlinuz\n").unwrap();
        assert_eq!(e.title, "Nocta Live");
        assert!(parse_type1("kaputt.conf", "title Nichts\n").is_none());
        assert_eq!(parse_type1("arch.conf", "linux /vmlinuz\n").unwrap().title, "arch");
    }

    #[test]
    fn stale_grub_is_recognised() {
        let cfg = "search.fs_uuid 0a1b2c3d-0000-1111-2222-333344445555 root hd0,gpt4 \nset prefix=($root)'/boot/grub'\n";
        let u = grub_uuid(cfg).unwrap();
        assert_eq!(u[..4], [0x0a, 0x1b, 0x2c, 0x3d]);
        let mut ext4 = alloc::vec![0u8; 0x11000];
        ext4[0x438] = 0x53;
        ext4[0x439] = 0xef;
        ext4[0x468..0x478].copy_from_slice(&u);
        assert_eq!(fs_uuid(&ext4), Some(u));
        assert_eq!(fs_uuid(&[0; 512]), None);
        assert_eq!(grub_uuid("configfile /grub.cfg"), None);
    }

    #[test]
    fn leftover_without_grub_cfg() {
        let mut efi = alloc::vec![0u8; 5000];
        // Der Befehlsname allein steht auch im GRUB-Modul
        efi[100..115].copy_from_slice(b"search.fs_uuid\0");
        assert_eq!(embedded_uuid(&efi), None);
        let line = b"search.fs_uuid 0a1b2c3d-0000-1111-2222-333344445555 root \n";
        efi[3000..3000 + line.len()].copy_from_slice(line);
        let u = embedded_uuid(&efi);
        assert_eq!(u.unwrap()[..4], [0x0a, 0x1b, 0x2c, 0x3d]);
        let mut btrfs = alloc::vec![0u8; 0x11000];
        btrfs[0x10040..0x10048].copy_from_slice(b"_BHRfS_M");
        assert!(is_stale(u, &[btrfs.clone()]));
        btrfs[0x10020..0x10030].copy_from_slice(&u.unwrap());
        assert!(!is_stale(u, &[btrfs]));
        assert!(!is_stale(None, &[]), "ohne Angabe wird nichts versteckt");
        let mut lvm = alloc::vec![0u8; 0x11000];
        lvm[512..520].copy_from_slice(b"LABELONE");
        assert!(!is_stale(u, &[lvm]) && !is_stale(u, &[b"LUKS\xba\xbe".to_vec()]));
    }

    #[test]
    fn default_selection() {
        let list = arrange(alloc::vec![
            Entry::new("off", "Ausschalten", Kind::PowerOff),
            Entry::new("auto-windows", "Windows", Kind::Windows),
            Entry::new("nocta-safe.conf", "Sicherer Modus", Kind::Variant),
            Entry::new("nocta.conf", "Nocta", Kind::Nocta),
        ]);
        assert_eq!(list[0].kind, Kind::Nocta);
        let mut c = Config { mode: Mode::Timer, ..Config::default() };
        assert_eq!(default_index(&list, &c, None), 0);
        c.default = "auto-windows".into();
        assert_eq!(default_index(&list, &c, None), 1);
        c.default = LAST_ID.into();
        assert_eq!(default_index(&list, &c, Some("auto-windows")), 1);
        assert_eq!(default_index(&list, &c, Some("gibt-es-nicht")), 0);
        c.default = "off".into();
        assert_eq!(default_index(&list, &c, None), 0, "Ausschalten ist nie Standard");
    }
}
