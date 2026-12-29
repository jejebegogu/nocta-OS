//! Installation von Nocta auf eine Platte (M5, D-026).
//!
//! Ablauf (`run`): Platte leeren und GPT anlegen (ESP 512 MiB + Root), ESP als FAT32, Root als
//! Btrfs mit den Subvolumes `@` (Standard), `@home`, `@snapshots` – dasselbe Layout wie das Image
//! (D-024). Das laufende System wird mit rsync kopiert (ohne /home, Laufzeitverzeichnisse und
//! Snapshots), dann in einer chroot eingerichtet: fstab per UUID, Gerätename, Zeitzone, Sprache,
//! Tastatur, Benutzer (der Entwicklungsbenutzer `nocta` des Images wird entfernt), automatische
//! Anmeldung. Zum Schluss systemd-boot mit Kernel und initrd auf der ESP (wie image/build.sh).
//!
//! Neben Windows (Dual Boot, D-034): Mit `"partition"` im Plan wird nur diese eine Partition
//! ersetzt. Sie wird in eine Boot-Partition (XBOOTLDR, 1 GiB, FAT32 – Kernel und Starteinträge)
//! und das Btrfs-Root geteilt; alle anderen Partitionen bleiben unberührt. Auf die vorhandene ESP
//! kommt nur systemd-boot (EFI/systemd/) samt loader.conf und ein Eintrag im UEFI-Startmenü;
//! systemd-boot findet Windows (EFI/Microsoft/Boot/bootmgfw.efi) dort selbst. So reicht auch die
//! übliche 100-MiB-ESP von Windows.
//!
//! Verschlüsselung (D-222): Mit `"encryption"` im Plan liegt das Btrfs in einem LUKS2-Behälter. Kernel
//! und initrd bleiben lesbar auf der ESP bzw. Boot-Partition, das initramfs fragt beim Start nach dem
//! Passwort (`/usr/lib/nocta/unlock-prompt`). ESP, Boot-Manager und Windows bleiben, wie sie sind.
//!
//! Sicherheit: Die Platte, auf der das laufende System liegt, wird verweigert; ebenso Platten
//! unter 16 GiB. Im Partitionsmodus werden ESP, Windows-Partitionen (NTFS, BitLocker, MSR,
//! Wiederherstellung), eingehängte und zu kleine Partitionen verweigert.
//! Mit `NOCTA_INSTALL_DRYRUN=1` werden alle Befehle nur protokolliert (Tests).

use nocta_i18n::{tf, tr};
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Stdio};

pub const MIN_SIZE: u64 = 16 * 1024 * 1024 * 1024;
const ESP_MB: u64 = 512;
/// Partitionsmodus: Größe der Boot-Partition (XBOOTLDR) in 512-Byte-Sektoren (1 GiB)
const XBOOT_SECTORS: u64 = 2 * 1024 * 1024;
pub const TYPE_ESP: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
const TYPE_XBOOTLDR: &str = "BC13C2FF-59E6-4262-A352-B275FD6F7172";
const TYPE_ROOT_X86_64: &str = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
/// Partitionsarten, die nie ersetzt werden: ESP, Microsoft reserviert, Windows-Wiederherstellung,
/// XBOOTLDR (eines anderen Systems)
const PROTECTED_TYPES: &[&str] =
    &[TYPE_ESP, "e3c9e316-0b5c-4db8-817d-f92df00215ae", "de94bba4-06d1-4d40-a16a-bfd50179d6ac", "bc13c2ff-59e6-4262-a352-b275fd6f7172"];
/// Dateisysteme, die nie ersetzt werden (Windows-Daten)
const PROTECTED_FS: &[&str] = &["ntfs", "BitLocker", "exfat", "vfat", "refs"];
/// Einhängepunkt der vorhandenen ESP im Partitionsmodus
pub const ESP_MNT: &str = "/run/nocta-install/esp";
/// Einhängepunkte während der Installation
pub const TOP: &str = "/run/nocta-install/top";
pub const TARGET: &str = "/run/nocta-install/target";

// ---- Platten -------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub path: String,
    pub size: u64,
    pub fstype: Option<String>,
    pub label: Option<String>,
    /// GPT-Partitionsart (Kleinbuchstaben)
    pub parttype: Option<String>,
    /// Partitionsnummer und Beginn in 512-Byte-Sektoren
    pub partn: u32,
    pub start: u64,
    pub mounted: bool,
    /// ESP mit Windows-Start-Manager (EFI/Microsoft/Boot/bootmgfw.efi); nur ermittelt, wenn eine
    /// Platte mehrere ESPs hat (`disks`)
    pub windows_boot: bool,
}

impl Part {
    fn is_esp(&self) -> bool {
        self.parttype.as_deref() == Some(TYPE_ESP)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub path: String,
    pub model: String,
    pub size: u64,
    pub removable: bool,
    /// Trägt das laufende System (oder das Startmedium) – wird nie angefasst
    pub system: bool,
    /// Art der Partitionstabelle („gpt“, „dos“)
    pub pttype: Option<String>,
    pub partitions: Vec<Part>,
}

/// Freier, nicht zugeordneter Bereich einer Platte (512-Byte-Sektoren, auf 1 MiB ausgerichtet)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Free {
    pub start: u64,
    pub sectors: u64,
}

impl Disk {
    pub fn to_json(&self) -> Value {
        json!({
            "path": self.path, "model": self.model, "size": self.size, "removable": self.removable,
            "system": self.system,
            "partitions": self.partitions.iter().map(|p| json!({
                "path": p.path, "size": p.size, "fstype": p.fstype, "label": p.label, "esp": p.is_esp(), "mounted": p.mounted,
                "replaceable": replace_refusal(self, p).is_none(),
            })).collect::<Vec<_>>(),
            "esp": self.esp().map(|e| e.path.clone()),
            // Freier Platz, in den Nocta neben Windows passt (Auswahl als "free:START")
            "free": self.free().iter().filter(|f| self.dual_refusal().is_none() && f.sectors * 512 >= MIN_SIZE + XBOOT_SECTORS * 512)
                .map(|f| json!({"id": format!("free:{}", f.start), "size": f.sectors * 512})).collect::<Vec<_>>(),
        })
    }
}

impl Disk {
    /// Erste EFI-Systempartition der Platte
    /// Die ESP für den Bootloader: bei mehreren (z. B. Windows und ein anderes Linux) die mit
    /// dem Windows-Start-Manager, damit systemd-boot Windows im Menü zeigt; sonst die erste.
    /// Die übrigen ESPs bleiben unberührt.
    pub fn esp(&self) -> Option<&Part> {
        self.partitions.iter().find(|p| p.is_esp() && p.windows_boot).or_else(|| self.partitions.iter().find(|p| p.is_esp()))
    }

    /// Warum auf dieser Platte kein Dual Boot geht (None = geht)
    pub fn dual_refusal(&self) -> Option<String> {
        if self.system {
            return Some(tf!("{} trägt das laufende System", "{} holds the running system", self.path));
        }
        if self.pttype.as_deref() != Some("gpt") {
            return Some(tf!(
                "{} hat keine GPT-Partitionstabelle (Windows im UEFI-Modus nutzt GPT)",
                "{} has no GPT partition table (Windows in UEFI mode uses GPT)",
                self.path
            ));
        }
        if self.esp().is_none() {
            return Some(tf!(
                "{} hat keine EFI-Systempartition (Dual Boot braucht die vorhandene)",
                "{} has no EFI system partition (dual boot needs the existing one)",
                self.path
            ));
        }
        if self.partitions.iter().any(|p| p.partn == 0 || p.start == 0) {
            return Some(tf!(
                "Lage der Partitionen auf {} unbekannt (lsblk ohne PARTN/START)",
                "Location of the partitions on {} unknown (lsblk without PARTN/START)",
                self.path
            ));
        }
        None
    }

    /// Nicht zugeordnete Bereiche (GPT: ab Sektor 2048 bis vor die Sicherungskopie am Ende)
    pub fn free(&self) -> Vec<Free> {
        const ALIGN: u64 = 2048;
        let last = (self.size / 512).saturating_sub(34);
        let mut used: Vec<(u64, u64)> = self.partitions.iter().map(|p| (p.start, p.start + p.size / 512)).collect();
        used.sort();
        let mut out = Vec::new();
        let mut pos = ALIGN;
        for (a, b) in used.into_iter().chain(std::iter::once((last, last))) {
            let start = pos.div_ceil(ALIGN) * ALIGN;
            if a > start {
                let sectors = (a - start) / ALIGN * ALIGN;
                if sectors >= ALIGN {
                    out.push(Free { start, sectors });
                }
            }
            pos = pos.max(b);
        }
        out
    }
}

/// Warum diese Partition nicht ersetzt werden darf (None = darf)
pub fn replace_refusal(disk: &Disk, p: &Part) -> Option<String> {
    if disk.system {
        return Some(tf!("{} liegt auf der Platte des laufenden Systems", "{} is on the disk of the running system", p.path));
    }
    if let Some(why) = disk.dual_refusal() {
        return Some(why);
    }
    if p.parttype.as_deref().is_some_and(|t| PROTECTED_TYPES.contains(&t)) {
        return Some(tf!(
            "{} ist eine System-Partition (EFI, Microsoft reserviert, Wiederherstellung oder Boot)",
            "{} is a system partition (EFI, Microsoft reserved, recovery or boot)",
            p.path
        ));
    }
    if let Some(fs) = p.fstype.as_deref().filter(|f| PROTECTED_FS.iter().any(|x| x.eq_ignore_ascii_case(f))) {
        return Some(tf!(
            "{} enthält {fs} (vermutlich Windows-Daten) und wird nicht angefasst",
            "{} contains {fs} (probably Windows data) and will not be touched",
            p.path
        ));
    }
    if p.mounted {
        return Some(tf!("{} ist gerade eingehängt", "{} is currently mounted", p.path));
    }
    if p.size < MIN_SIZE + XBOOT_SECTORS * 512 {
        return Some(tf!("{} ist zu klein ({} GiB, mindestens 17 GiB)", "{} is too small ({} GiB, at least 17 GiB)", p.path, p.size >> 30));
    }
    None
}

/// Eingehängt, auch über einen geöffneten Behälter darin (LUKS, LVM)
fn mounted(v: &Value) -> bool {
    v["mountpoints"].as_array().is_some_and(|m| m.iter().any(Value::is_string))
        || v["children"].as_array().is_some_and(|c| c.iter().any(mounted))
}

fn mounts_system(v: &Value) -> bool {
    let own = v["mountpoints"]
        .as_array()
        .is_some_and(|m| m.iter().filter_map(Value::as_str).any(|p| p == "/" || p == "/boot/efi" || p.starts_with("/run/nocta-live")));
    own || v["children"].as_array().is_some_and(|c| c.iter().any(mounts_system))
}

/// lsblk -J -b -o NAME,PATH,MODEL,SIZE,RM,TYPE,FSTYPE,LABEL,MOUNTPOINTS auswerten.
/// Nur echte Platten (TYPE disk), keine zram-/Loop-/ROM-Geräte, keine Größe 0.
pub fn parse_lsblk(text: &str) -> Result<Vec<Disk>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| tf!("lsblk-Ausgabe: {e}", "lsblk output: {e}"))?;
    let devs = v["blockdevices"].as_array().ok_or(tr("lsblk: blockdevices fehlt"))?;
    let mut out = Vec::new();
    for d in devs {
        let name = d["name"].as_str().unwrap_or("");
        let size = num(&d["size"]);
        if d["type"] != "disk" || size == 0 || name.starts_with("zram") || name.starts_with("loop") {
            continue;
        }
        let partitions = d["children"]
            .as_array()
            .map(|c| {
                c.iter()
                    .filter(|p| p["type"] == "part")
                    .map(|p| Part {
                        path: p["path"].as_str().unwrap_or("").to_string(),
                        size: num(&p["size"]),
                        fstype: p["fstype"].as_str().map(str::to_string),
                        label: p["label"].as_str().map(str::to_string),
                        parttype: p["parttype"].as_str().map(str::to_ascii_lowercase),
                        partn: num(&p["partn"]) as u32,
                        start: num(&p["start"]),
                        mounted: mounted(p),
                        windows_boot: false,
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.push(Disk {
            path: d["path"].as_str().map(str::to_string).unwrap_or_else(|| format!("/dev/{name}")),
            model: d["model"].as_str().unwrap_or("").trim().to_string(),
            size,
            removable: d["rm"].as_bool().unwrap_or(false),
            system: mounts_system(d),
            pttype: d["pttype"].as_str().map(str::to_string),
            partitions,
        });
    }
    Ok(out)
}

/// lsblk liefert Zahlen je nach Version als Zahl oder Zeichenkette
fn num(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
}

pub fn disks() -> Result<Vec<Disk>, String> {
    if let Ok(f) = std::env::var("NOCTA_INSTALL_LSBLK") {
        // Testhilfe: lsblk-Ausgabe aus einer Datei
        return parse_lsblk(&std::fs::read_to_string(f).map_err(|e| e.to_string())?);
    }
    let o = Command::new("lsblk")
        .args(["-J", "-b", "-o", "NAME,PATH,MODEL,SIZE,RM,TYPE,FSTYPE,LABEL,MOUNTPOINTS,PARTTYPE,PARTN,START,PTTYPE"])
        .output()
        .map_err(|e| format!("lsblk: {e}"))?;
    if !o.status.success() {
        return Err(format!("lsblk: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    let mut disks = parse_lsblk(&String::from_utf8_lossy(&o.stdout))?;
    for d in &mut disks {
        if d.partitions.iter().filter(|p| p.is_esp()).count() > 1 {
            for p in d.partitions.iter_mut().filter(|p| p.is_esp()) {
                // Nur lesen, ohne Einhängen (mtools); ohne Rechte oder mtools bleibt es bei „nein“
                p.windows_boot = Command::new("mdir")
                    .args(["-i", &p.path, "::/EFI/Microsoft/Boot/bootmgfw.efi"])
                    .env("MTOOLS_SKIP_CHECK", "1")
                    .output()
                    .is_ok_and(|o| o.status.success());
            }
        }
    }
    Ok(disks)
}

/// Partitionspfad: /dev/vda → /dev/vda1, /dev/nvme0n1 → /dev/nvme0n1p1
pub fn part_path(disk: &str, n: u32) -> String {
    if disk.chars().last().is_some_and(|c| c.is_ascii_digit()) {
        format!("{disk}p{n}")
    } else {
        format!("{disk}{n}")
    }
}

// ---- Plan ----------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Dual {
    /// Vorhandene Partition ersetzen (sonst: freien Platz nutzen, zwei neue Partitionen)
    pub reuse: bool,
    /// Nummer der Boot-Partition (vorhandene oder neue)
    pub partn: u32,
    /// Beginn und Größe in 512-Byte-Sektoren
    pub start: u64,
    pub sectors: u64,
    pub esp: String,
    pub esp_partn: u32,
    /// Freie Nummer für die neue Root-Partition
    pub root_partn: u32,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub disk: String,
    /// Dual Boot: nur diese Partition ersetzen (None = ganze Platte)
    pub partition: Option<String>,
    /// Daten zur Partition, von parse_plan aus der Plattenliste ergänzt
    pub dual: Option<Dual>,
    pub hostname: String,
    pub user: String,
    pub fullname: String,
    pub password: String,
    pub autologin: bool,
    pub timezone: String,
    pub language: String,
    pub keyboard: String,
    /// Passwort für die Festplatte (None = unverschlüsselt)
    pub encryption: Option<String>,
    /// Kernel-Ausgabe zusätzlich auf die serielle Schnittstelle (VM-Tests)
    pub serial_console: bool,
}

const RESERVED_USERS: &[&str] = &[
    "root",
    "daemon",
    "bin",
    "sys",
    "sync",
    "games",
    "man",
    "lp",
    "mail",
    "news",
    "uucp",
    "proxy",
    "www-data",
    "backup",
    "list",
    "irc",
    "nobody",
    "systemd-network",
    "messagebus",
    "polkitd",
    "_greetd",
];

pub fn valid_hostname(h: &str) -> bool {
    !h.is_empty() && h.len() <= 63 && !h.starts_with('-') && !h.ends_with('-') && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn valid_user(u: &str) -> bool {
    let mut c = u.chars();
    matches!(c.next(), Some(f) if f.is_ascii_lowercase() || f == '_')
        && u.len() <= 32
        && c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        && !RESERVED_USERS.contains(&u)
}

fn field(v: &Value, k: &str) -> Result<String, String> {
    v[k].as_str().map(str::to_string).ok_or_else(|| tf!("Feld „{k}“ fehlt", "Field “{k}” is missing"))
}

/// Plan aus JSON lesen und prüfen. `disks` = erkannte Platten, `root` = Wurzel für Zeitzonen-/
/// Locale-Prüfung (Tests). Liefert den Plan und Warnungen (z. B. vorhandene Daten auf der Platte).
pub fn parse_plan(text: &str, disks: &[Disk], root: &Path) -> Result<(Plan, Vec<String>), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| tf!("Plan ist kein gültiges JSON: {e}", "The plan is not valid JSON: {e}"))?;
    let u = &v["user"];
    let plan = Plan {
        disk: field(&v, "disk")?,
        partition: v["partition"].as_str().filter(|p| !p.is_empty()).map(str::to_string),
        dual: None,
        hostname: field(&v, "hostname")?,
        user: field(u, "name")?,
        fullname: u["fullname"].as_str().unwrap_or("").to_string(),
        password: field(u, "password")?,
        autologin: u["autologin"].as_bool().unwrap_or(false),
        timezone: field(&v, "timezone")?,
        language: field(&v, "language")?,
        keyboard: field(&v, "keyboard")?,
        encryption: match &v["encryption"] {
            Value::Null => None,
            e => Some(field(e, "password")?),
        },
        serial_console: v["serial_console"].as_bool().unwrap_or(false),
    };
    let mut plan = plan;
    let disk =
        disks.iter().find(|d| d.path == plan.disk).ok_or_else(|| tf!("Platte {} gibt es nicht", "Disk {} does not exist", plan.disk))?;
    if disk.system {
        return Err(tf!(
            "{} trägt das laufende System und wird nicht überschrieben",
            "{} holds the running system and will not be overwritten",
            disk.path
        ));
    }
    if disk.size < MIN_SIZE {
        return Err(tf!(
            "{} ist zu klein ({} GiB, mindestens 16 GiB)",
            "{} is too small ({} GiB, at least 16 GiB)",
            disk.path,
            disk.size >> 30
        ));
    }
    if !valid_hostname(&plan.hostname) {
        return Err(tr("Gerätename: nur Buchstaben, Ziffern und Bindestrich, höchstens 63 Zeichen").into());
    }
    if !valid_user(&plan.user) {
        return Err(tr("Benutzername: Kleinbuchstaben, Ziffern, _ und -, beginnt mit einem Buchstaben, kein Systemname").into());
    }
    if plan.fullname.chars().any(|c| c == ':' || c == ',' || c.is_control()) {
        return Err(tr("Vollständiger Name darf keine Doppelpunkte, Kommas oder Steuerzeichen enthalten").into());
    }
    if plan.password.is_empty() || plan.password.contains('\n') || plan.password.contains(':') {
        return Err(tr("Passwort darf nicht leer sein und keinen Zeilenumbruch oder Doppelpunkt enthalten").into());
    }
    let tz_ok = !plan.timezone.contains("..")
        && plan.timezone.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c))
        && root.join("usr/share/zoneinfo").join(&plan.timezone).is_file();
    if !tz_ok {
        return Err(tf!("Zeitzone „{}“ unbekannt", "Time zone “{}” unknown", plan.timezone));
    }
    if !plan.language.chars().all(|c| c.is_ascii_alphanumeric() || "_.-@".contains(c)) || !plan.language.contains('_') {
        return Err(tf!("Sprache „{}“ ungültig (z. B. de_DE.UTF-8)", "Language “{}” invalid (e.g. en_US.UTF-8)", plan.language));
    }
    if plan.keyboard.is_empty() || !plan.keyboard.chars().all(|c| c.is_ascii_lowercase() || c == ',') {
        return Err(tf!("Tastaturbelegung „{}“ ungültig (z. B. de)", "Keyboard layout “{}” invalid (e.g. us)", plan.keyboard));
    }
    if let Some(pw) = &plan.encryption {
        check_disk_password(pw)?;
        let layout = plan.keyboard.split(',').next().unwrap_or("");
        if NON_LATIN.contains(&layout) {
            return Err(tf!(
                "Mit der Tastaturbelegung „{layout}“ lässt sich das Festplatten-Passwort beim Start nicht eintippen. Wähle eine mit lateinischen Buchstaben oder installiere ohne Verschlüsselung.",
                "The disk password can't be typed at startup with the keyboard layout “{layout}”. Choose one with Latin letters or install without encryption."
            ));
        }
    }
    let mut warnings = Vec::new();
    if let Some(pp) = plan.partition.clone() {
        let esp = disk.esp();
        // sfdisk -N mit einer noch unbelegten Nummer nimmt die kleinste freie Nummer (geprüft mit
        // sfdisk 2.41); deshalb planen wir genau diese und kontrollieren sie nach dem Anlegen
        let used: Vec<u32> = disk.partitions.iter().map(|p| p.partn).collect();
        let unused = |skip: u32| (1..).find(|n| !used.contains(n) && *n != skip).unwrap_or(1);
        let label = |o: &Part| format!("{} ({})", o.path, o.label.clone().or_else(|| o.fstype.clone()).unwrap_or_default());
        let keep: Vec<String>;
        if let Some(start) = pp.strip_prefix("free:") {
            // Freier Platz: nichts wird gelöscht, zwei neue Partitionen
            if let Some(why) = disk.dual_refusal() {
                return Err(why);
            }
            let start: u64 = start.parse().map_err(|_| tf!("Ungültige Angabe {pp}", "Invalid value {pp}"))?;
            let f = disk.free().into_iter().find(|f| f.start == start).ok_or_else(|| {
                tf!("Auf {} ist ab Sektor {start} kein freier Platz", "There is no free space on {} from sector {start}", disk.path)
            })?;
            if f.sectors * 512 < MIN_SIZE + XBOOT_SECTORS * 512 {
                return Err(tf!(
                    "Der freie Platz ist zu klein ({} GiB, mindestens 17 GiB)",
                    "The free space is too small ({} GiB, at least 17 GiB)",
                    (f.sectors * 512) >> 30
                ));
            }
            let esp = esp.ok_or(tr("keine EFI-Systempartition"))?;
            let boot_n = unused(0);
            plan.dual = Some(Dual {
                reuse: false,
                partn: boot_n,
                start: f.start,
                sectors: f.sectors,
                esp: esp.path.clone(),
                esp_partn: esp.partn,
                root_partn: unused(boot_n),
            });
            warnings.push(tf!(
                "Nocta kommt in den freien Platz ({} GB), es wird nichts gelöscht",
                "Nocta goes into the free space ({} GB), nothing will be erased",
                f.sectors * 512 / 1_000_000_000
            ));
            keep = disk.partitions.iter().map(label).collect();
        } else {
            let p = disk
                .partitions
                .iter()
                .find(|p| p.path == pp)
                .ok_or_else(|| tf!("Partition {pp} gibt es auf {} nicht", "Partition {pp} does not exist on {}", disk.path))?;
            if let Some(why) = replace_refusal(disk, p) {
                return Err(why);
            }
            let esp = esp.ok_or(tr("keine EFI-Systempartition"))?;
            plan.dual = Some(Dual {
                reuse: true,
                partn: p.partn,
                start: p.start,
                sectors: p.size / 512,
                esp: esp.path.clone(),
                esp_partn: esp.partn,
                root_partn: unused(0),
            });
            let what = p.label.clone().or_else(|| p.fstype.clone()).unwrap_or_else(|| tr("ohne Dateisystem").into());
            warnings.push(tf!(
                "Alle Daten auf {} ({what}, {} GB) werden gelöscht",
                "All data on {} ({what}, {} GB) will be erased",
                p.path,
                p.size / 1_000_000_000
            ));
            keep = disk.partitions.iter().filter(|o| o.path != p.path).map(label).collect();
        }
        if !keep.is_empty() {
            warnings.push(tf!("Unverändert bleiben: {}", "Stays unchanged: {}", keep.join(", ")));
        }
    } else if !disk.partitions.is_empty() {
        warnings.push(tf!(
            "Alle Daten auf {} ({} Partitionen) werden gelöscht",
            "All data on {} ({} partitions) will be erased",
            disk.path,
            disk.partitions.len()
        ));
    }
    if disk.removable {
        warnings.push(tf!("{} ist ein Wechseldatenträger", "{} is a removable drive", disk.path));
    }
    Ok((plan, warnings))
}

// ---- Verschlüsselung -----------------------------------------------------------------------------

pub const MIN_DISK_PASSWORD: usize = 8;
/// XKB-Belegungen ohne lateinische Buchstaben auf der ersten Ebene
const NON_LATIN: &[&str] = &[
    "af", "am", "ara", "bd", "bg", "bt", "by", "et", "ge", "gr", "il", "in", "iq", "ir", "kg", "kh", "kz", "la", "lk", "ma", "mk", "mm",
    "mn", "mv", "np", "pk", "rs", "ru", "sy", "th", "tj", "ua",
];

/// Beim Start gibt es nur die einfache Textkonsole. Umlaute und andere Sonderzeichen kämen dort je nach
/// Belegung anders an als im Installer, und dann ließe sich die Platte nie wieder öffnen.
pub fn check_disk_password(pw: &str) -> Result<(), String> {
    if !pw.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        return Err(tr("Festplatten-Passwort: nur Buchstaben ohne Umlaute, Ziffern, Leerzeichen und einfache Satzzeichen").into());
    }
    if pw.len() < MIN_DISK_PASSWORD {
        return Err(tr("Festplatten-Passwort: mindestens 8 Zeichen").into());
    }
    Ok(())
}

/// Hat das System, das kopiert wird, alles zum Entsperren beim Start? Ältere Abbilder nicht.
pub fn can_encrypt() -> bool {
    if let Ok(v) = std::env::var("NOCTA_INSTALL_CAN_ENCRYPT") {
        return v == "1"; // Testhilfe
    }
    let src = source_root();
    let src = Path::new(&src);
    ["usr/sbin/cryptsetup", "usr/share/initramfs-tools/hooks/cryptroot", "usr/bin/setupcon", "usr/lib/nocta/unlock-prompt"]
        .iter()
        .all(|f| src.join(f).exists())
}

/// Name des geöffneten Behälters unter /dev/mapper: je Installation eigen, damit eine zweite
/// verschlüsselte Platte im selben Rechner nicht im Weg ist
fn mapper_name(luks_uuid: &str) -> String {
    format!("nocta-{}", luks_uuid.split('-').next().unwrap_or("root"))
}

/// /etc/crypttab des installierten Systems. `initramfs`: schon vor dem Einhängen von / öffnen;
/// `tries=0`: beliebig oft fragen; `discard`: gelöschte Blöcke an die SSD melden (wie Ubuntu und Fedora).
pub fn crypttab(name: &str, luks_uuid: &str) -> String {
    format!(
        "# Nocta (nocta-install, D-222): Name, Gerät, Schlüsseldatei, Optionen\n\
         {name} UUID={luks_uuid} none luks,discard,initramfs,tries=0,keyscript=/usr/lib/nocta/unlock-prompt\n"
    )
}

/// Behälter anlegen und öffnen. Liefert (Name, UUID).
fn encrypt(part: &str, password: &str, r: &mut Runner) -> Result<(String, String), String> {
    progress("format", 7, tr("Verschlüssele die Festplatte"));
    // Was vorher unverschlüsselt dort lag, soll nicht lesbar liegen bleiben (SSDs; sonst wirkungslos)
    let _ = r.run("blkdiscard", &["-f", part], None);
    r.run(
        "cryptsetup",
        &["luksFormat", "--type", "luks2", "--batch-mode", "--label", "nocta-luks", "--key-file", "-", part],
        Some(password),
    )?;
    let uuid = r.run("cryptsetup", &["luksUUID", part], None)?.trim().to_string();
    let uuid = if r.dry { "LUKS-UUID".to_string() } else { uuid };
    if uuid.is_empty() {
        return Err(tr("UUIDs der neuen Partitionen nicht lesbar").into());
    }
    let name = mapper_name(&uuid);
    r.run("cryptsetup", &["open", "--type", "luks2", "--allow-discards", "--key-file", "-", part, &name], Some(password))?;
    r.mapper = Some(name.clone());
    r.run("udevadm", &["settle"], None)?;
    Ok((name, uuid))
}

// ---- Ausführung ----------------------------------------------------------------------------------

/// Führt Befehle aus oder protokolliert sie (Trockenlauf)
pub struct Runner {
    pub dry: bool,
    pub log: Vec<String>,
    /// Eingaben an sfdisk (für Tests; Passwörter landen hier nie)
    pub tables: Vec<String>,
    /// Geöffneter LUKS-Behälter (Name unter /dev/mapper), am Ende wieder zu schließen
    pub mapper: Option<String>,
}

impl Runner {
    pub fn new(dry: bool) -> Self {
        Runner { dry, log: Vec::new(), tables: Vec::new(), mapper: None }
    }

    /// Befehl ausführen; stdin optional. Liefert stdout.
    pub fn run(&mut self, cmd: &str, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
        // Passwörter nie protokollieren
        self.log.push(format!("{cmd} {}{}", args.join(" "), if stdin.is_some() { " < (Eingabe)" } else { "" }));
        if cmd == "sfdisk" {
            self.tables.extend(stdin.map(str::to_string));
        }
        if self.dry {
            return Ok(String::new());
        }
        let mut c = Command::new(cmd);
        c.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        c.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
        let mut child = c.spawn().map_err(|e| format!("{cmd}: {e}"))?;
        if let Some(s) = stdin {
            use std::io::Write;
            let mut w = child.stdin.take().ok_or("stdin")?;
            w.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
        }
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(format!("{cmd} {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    }

    pub fn write(&mut self, path: &str, content: &str) -> Result<(), String> {
        self.log.push(format!("schreibe {path}"));
        if self.dry {
            return Ok(());
        }
        if let Some(p) = Path::new(path).parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        std::fs::write(path, content).map_err(|e| format!("{path}: {e}"))
    }

    fn chroot(&mut self, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
        let mut a = vec![TARGET];
        a.extend_from_slice(args);
        self.run("chroot", &a, stdin)
    }
}

pub fn progress(step: &str, percent: u32, message: &str) {
    println!("{}", json!({"step": step, "percent": percent, "message": message}));
}

/// Im Live-Modus (Start mit `nocta.live`) ist / ein Overlay mit Änderungen im Arbeitsspeicher;
/// kopiert wird dann das unveränderte System darunter, das unter /run/nocta-live eingehängt ist.
pub const LIVE_ROOT: &str = "/run/nocta-live";

/// Quelle für rsync: `NOCTA_INSTALL_SOURCE`, sonst das Live-System oder /
pub fn source_root() -> String {
    if let Ok(s) = std::env::var("NOCTA_INSTALL_SOURCE") {
        return s;
    }
    let live = std::fs::read_to_string("/proc/self/mountinfo").is_ok_and(|m| m.lines().any(|l| l.split(' ').nth(4) == Some(LIVE_ROOT)));
    if live {
        format!("{LIVE_ROOT}/")
    } else {
        "/".into()
    }
}

/// Was beim Kopieren ausgelassen wird (relativ zur Quelle)
pub const EXCLUDES: &[&str] = &[
    "/dev/*",
    "/proc/*",
    "/sys/*",
    "/run/*",
    "/tmp/*",
    "/mnt/*",
    "/media/*",
    "/home/*",
    "/.snapshots/*",
    "/boot/efi/*",
    "/var/tmp/*",
    "/var/cache/apt/archives/*.deb",
    "/var/lib/nocta-live",
    "/swapfile",
    "/etc/machine-id",
    // SSH-Host-Schlüssel erzeugt jedes System selbst (ssh.service, Drop-in nocta-hostkeys.conf)
    "/etc/ssh/ssh_host_*",
];

/// fstab des installierten Systems
pub fn fstab(root_uuid: &str, esp_uuid: &str) -> String {
    format!(
        "# Nocta (nocta-install): Btrfs-Subvolumes wie im Image (D-024)\n\
         UUID={root_uuid} / btrfs defaults 0 0\n\
         UUID={root_uuid} /home btrfs subvol=@home 0 0\n\
         UUID={root_uuid} /.snapshots btrfs subvol=@snapshots 0 0\n\
         UUID={esp_uuid} /boot/efi vfat umask=0077 0 2\n"
    )
}

/// Zusätzliche Kernelparameter für die serielle Schnittstelle (VM-Tests). Die letzte Konsole ist die
/// Hauptkonsole; bei Verschlüsselung bleibt es der Bildschirm, damit die Passwortfrage dort steht.
fn console_opts(plan: &Plan) -> &'static str {
    match (plan.serial_console, plan.encryption.is_some()) {
        (false, _) => "",
        (true, false) => " console=tty0 console=ttyS0,115200",
        (true, true) => " console=ttyS0,115200 console=tty0",
    }
}

/// Loader-Eintrag für systemd-boot
pub fn loader_entry(root_uuid: &str, extra: &str) -> String {
    format!(
        "title   Nocta\nsort-key a\nlinux   /nocta/vmlinuz\ninitrd  /nocta/initrd.img\noptions root=UUID={root_uuid} rootfstype=btrfs rw quiet{extra}\n"
    )
}

/// Rückfall-Eintrag: ohne Grafiktreiber (NVIDIA gesperrt, kein Modeset), Software-Rendering.
/// Für den Fall, dass der Grafiktreiber nach einem Update oder auf neuer Hardware nicht lädt.
pub const SAFE_OPTS: &str = "nomodeset module_blacklist=nvidia,nvidia_drm,nvidia_modeset,nvidia_uvm nocta.softgl";

pub fn loader_entry_safe(root_uuid: &str, extra: &str) -> String {
    format!(
        "title   Nocta (sicherer Grafikmodus)\nsort-key b\nlinux   /nocta/vmlinuz\ninitrd  /nocta/initrd.img\noptions root=UUID={root_uuid} rootfstype=btrfs rw {SAFE_OPTS}{extra}\n"
    )
}

pub fn run(plan: &Plan, r: &mut Runner) -> Result<(), String> {
    // ESP: im Partitionsmodus die neue Boot-Partition (XBOOTLDR) – unter /boot/efi eingehängt,
    // damit esp-sync und Kernel-Updates unverändert funktionieren
    let (esp, root) = match &plan.dual {
        None => {
            progress("partition", 2, &tf!("Partitioniere {}", "Partitioning {}", plan.disk));
            r.run("wipefs", &["-a", &plan.disk], None)?;
            let table = format!(
                "label: gpt\nstart=2048, size={}, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name=\"ESP\"\ntype=4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709, name=\"nocta-root\"\n",
                ESP_MB * 2048
            );
            r.run("sfdisk", &["-q", "--wipe", "always", &plan.disk], Some(&table))?;
            r.run("udevadm", &["settle"], None)?;
            progress("format", 6, tr("Lege Dateisysteme an"));
            let esp = part_path(&plan.disk, 1);
            r.run("mkfs.fat", &["-F", "32", "-n", "NOCTA-ESP", &esp], None)?;
            (esp, part_path(&plan.disk, 2))
        }
        Some(d) => split_partition(plan, d, r)?,
    };
    let luks = match &plan.encryption {
        Some(pw) => Some(encrypt(&root, pw, r)?),
        None => None,
    };
    let root = luks.as_ref().map(|(name, _)| format!("/dev/mapper/{name}")).unwrap_or(root);
    r.run("mkfs.btrfs", &["-f", "-q", "-L", "nocta-root", &root], None)?;
    r.run("mkdir", &["-p", TOP, TARGET], None)?;
    r.run("mount", &["-t", "btrfs", &root, TOP], None)?;
    for sv in ["@", "@home", "@snapshots"] {
        r.run("btrfs", &["subvolume", "create", &format!("{TOP}/{sv}")], None)?;
    }
    r.run("chmod", &["750", &format!("{TOP}/@snapshots")], None)?;
    r.run("btrfs", &["subvolume", "set-default", &format!("{TOP}/@")], None)?;
    r.run("umount", &[TOP], None)?;
    r.run("mount", &["-t", "btrfs", "-o", "subvol=@", &root, TARGET], None)?;
    for (d, sv) in [("home", "@home"), (".snapshots", "@snapshots")] {
        r.run("mkdir", &["-p", &format!("{TARGET}/{d}")], None)?;
        r.run("mount", &["-t", "btrfs", "-o", &format!("subvol={sv}"), &root, &format!("{TARGET}/{d}")], None)?;
    }
    r.run("mkdir", &["-p", &format!("{TARGET}/boot/efi")], None)?;
    r.run("mount", &["-t", "vfat", &esp, &format!("{TARGET}/boot/efi")], None)?;

    progress("copy", 10, tr("Kopiere das System"));
    let mut args: Vec<String> = vec!["-aAXH".into(), "--one-file-system".into(), "--info=progress2".into(), "--no-inc-recursive".into()];
    for e in EXCLUDES {
        args.push(format!("--exclude={e}"));
    }
    args.push(source_root());
    args.push(format!("{TARGET}/"));
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    r.run("rsync", &a, None)?;
    progress("copy", 75, tr("System kopiert"));

    progress("configure", 78, tr("Richte das System ein"));
    // /dev, /proc, /sys für die chroot; rslave, damit Aushängen nicht ins laufende System
    // zurückwirkt. /run bekommt ein frisches tmpfs: ein rbind von /run enthielte das Ziel selbst
    // (/run/nocta-install/target) und ließe sich nicht mehr aushängen (VM-Test e1cb5c8).
    for d in ["dev", "proc", "sys"] {
        r.run("mount", &["--rbind", &format!("/{d}"), &format!("{TARGET}/{d}")], None)?;
        r.run("mount", &["--make-rslave", &format!("{TARGET}/{d}")], None)?;
    }
    r.run("mount", &["-t", "tmpfs", "tmpfs", &format!("{TARGET}/run")], None)?;
    let root_uuid = r.run("blkid", &["-s", "UUID", "-o", "value", &root], None)?.trim().to_string();
    let esp_uuid = r.run("blkid", &["-s", "UUID", "-o", "value", &esp], None)?.trim().to_string();
    let (root_uuid, esp_uuid) = if r.dry { ("ROOT-UUID".to_string(), "ESP-UUID".to_string()) } else { (root_uuid, esp_uuid) };
    if root_uuid.is_empty() || esp_uuid.is_empty() {
        return Err(tr("UUIDs der neuen Partitionen nicht lesbar").into());
    }
    r.write(&format!("{TARGET}/etc/fstab"), &fstab(&root_uuid, &esp_uuid))?;
    r.write(&format!("{TARGET}/etc/hostname"), &format!("{}\n", plan.hostname))?;
    r.write(
        &format!("{TARGET}/etc/hosts"),
        &format!("127.0.0.1 localhost\n127.0.1.1 {}\n::1 localhost ip6-localhost ip6-loopback\n", plan.hostname),
    )?;
    r.write(&format!("{TARGET}/etc/machine-id"), "")?;
    r.chroot(&["ln", "-sf", &format!("/usr/share/zoneinfo/{}", plan.timezone), "/etc/localtime"], None)?;
    r.write(&format!("{TARGET}/etc/timezone"), &format!("{}\n", plan.timezone))?;
    // Neben Windows: Windows hält die Hardware-Uhr in Ortszeit. Nocta liest sie ebenso, sonst
    // geht nach jedem Wechsel eine der beiden Uhren um die UTC-Abweichung falsch.
    if plan.dual.is_some() {
        r.write(&format!("{TARGET}/etc/adjtime"), "0.0 0 0.0\n0\nLOCAL\n")?;
    }
    // Sprache: Locale erzeugen, falls nötig
    let lang_line = plan.language.replace(".UTF-8", ".UTF-8 UTF-8");
    r.chroot(&["sed", "-i", &format!("s/^# *{lang_line}/{lang_line}/"), "/etc/locale.gen"], None)?;
    r.chroot(&["locale-gen"], None)?;
    r.write(&format!("{TARGET}/etc/default/locale"), &format!("LANG={}\n", plan.language))?;
    r.write(
        &format!("{TARGET}/etc/default/keyboard"),
        &format!("XKBMODEL=\"pc105\"\nXKBLAYOUT=\"{}\"\nXKBVARIANT=\"\"\nXKBOPTIONS=\"\"\n", plan.keyboard),
    )?;
    if let Some((name, uuid)) = &luks {
        r.write(&format!("{TARGET}/etc/crypttab"), &crypttab(name, uuid))?;
        // Belegung der Tastatur ins initramfs: Sonst gälte bei der Passwortfrage die amerikanische
        r.write(&format!("{TARGET}/etc/initramfs-tools/conf.d/nocta-keymap"), "# Festplatten-Passwort beim Start (D-222)\nKEYMAP=y\n")?;
        progress("configure", 82, tr("Richte die Passwortabfrage beim Start ein"));
        r.chroot(&["update-initramfs", "-u", "-k", "all"], None)?;
        check_initramfs(uuid, r)?;
    }
    progress("configure", 85, tr("Lege den Benutzer an"));
    // Entwicklungsbenutzer des Images (KI-IMG-001) gehört nicht ins installierte System
    // (heißt der neue Benutzer ebenfalls nocta, wird er unten frisch angelegt)
    let _ = r.chroot(&["userdel", "nocta"], None);
    // kvm: virtuelle Maschinen (z. B. Claude Cowork, D-058); Gruppe sicherheitshalber anlegen
    let _ = r.chroot(&["groupadd", "-f", "-r", "kvm"], None);
    r.chroot(
        &["useradd", "-m", "-s", "/usr/bin/fish", "-G", "sudo,video,input,render,lpadmin,kvm", "-c", &plan.fullname, &plan.user],
        None,
    )?;
    r.chroot(&["chpasswd"], Some(&format!("{}:{}\n", plan.user, plan.password)))?;
    // Boot-Test-Dienst des Entwicklungsimages abschalten
    let _ = r.chroot(&["systemctl", "disable", "nocta-boot-check.service"], None);
    let greetd = format!("{TARGET}/etc/greetd/config.toml");
    let base = if r.dry { String::new() } else { std::fs::read_to_string(&greetd).unwrap_or_default() };
    let mut g: String = strip_initial_session(&base);
    if plan.autologin {
        g.push_str(&format!("\n[initial_session]\ncommand = \"nocta-session\"\nuser = \"{}\"\n", plan.user));
    }
    if !base.is_empty() || plan.autologin {
        r.write(&greetd, &g)?;
    }

    progress("bootloader", 92, tr("Installiere den Bootloader"));
    let kver =
        if r.dry { "VERSION".to_string() } else { latest_kernel(&format!("{TARGET}/boot")).ok_or(tr("Kein Kernel in /boot gefunden"))? };
    let efi = format!("{TARGET}/boot/efi");
    r.run("mkdir", &["-p", &format!("{efi}/loader/entries"), &format!("{efi}/nocta")], None)?;
    if plan.dual.is_none() {
        r.run("mkdir", &["-p", &format!("{efi}/EFI/BOOT")], None)?;
        r.run("cp", &[&format!("{TARGET}/usr/lib/systemd/boot/efi/systemd-bootx64.efi"), &format!("{efi}/EFI/BOOT/BOOTX64.EFI")], None)?;
    }
    r.run("cp", &[&format!("{TARGET}/boot/vmlinuz-{kver}"), &format!("{efi}/nocta/vmlinuz")], None)?;
    r.run("cp", &[&format!("{TARGET}/boot/initrd.img-{kver}"), &format!("{efi}/nocta/initrd.img")], None)?;
    r.write(&format!("{efi}/loader/loader.conf"), "default nocta.conf\ntimeout 2\nconsole-mode keep\n")?;
    r.write(&format!("{efi}/loader/entries/nocta.conf"), &loader_entry(&root_uuid, console_opts(plan)))?;
    r.write(&format!("{efi}/loader/entries/nocta-safe.conf"), &loader_entry_safe(&root_uuid, console_opts(plan)))?;
    if let Some(d) = &plan.dual {
        install_on_shared_esp(d, plan, r)?;
    } else if copy_boot_menu(&efi, r) {
        register_boot_menu(&plan.disk, 1, r);
    }

    progress("bootloader", 97, tr("Hänge die Platte aus"));
    r.run("sync", &[], None)?;
    if r.run("umount", &["-R", TARGET], None).is_err() {
        // Ein Prozess hält noch etwas unter /dev oder /sys offen: verzögert aushängen. Die Daten
        // sind nach sync geschrieben; das Btrfs selbst wird ausgehängt, sobald nichts mehr offen ist.
        r.run("umount", &["-R", "-l", TARGET], None)?;
    }
    close_mapper(r);
    progress("done", 100, tr("Installation abgeschlossen"));
    Ok(())
}

/// Das neue initramfs muss die Platte öffnen können, sonst startet das installierte System nie
fn check_initramfs(luks_uuid: &str, r: &mut Runner) -> Result<(), String> {
    if r.dry {
        return Ok(());
    }
    let kver = latest_kernel(&format!("{TARGET}/boot")).ok_or(tr("Kein Kernel in /boot gefunden"))?;
    let img = format!("/boot/initrd.img-{kver}");
    let list = r.chroot(&["lsinitramfs", &img], None)?;
    let missing: Vec<&str> =
        ["cryptroot/crypttab", "sbin/cryptsetup", "unlock-prompt", "etc/nocta-unlock.conf", "dm-crypt.ko", "etc/console-setup/cached"]
            .into_iter()
            .filter(|f| !list.contains(f))
            .collect();
    let tab = r.chroot(
        &[
            "sh",
            "-c",
            "d=$(mktemp -d) && unmkinitramfs \"$1\" \"$d\" && find \"$d\" -path '*cryptroot/crypttab' -exec cat {} +; rm -rf \"$d\"",
            "sh",
            &img,
        ],
        None,
    )?;
    if !missing.is_empty() || !tab.contains(luks_uuid) {
        return Err(tf!(
            "Die Passwortabfrage beim Start ist unvollständig ({}). Installiere ohne Verschlüsselung oder versuche es erneut.",
            "The password prompt at startup is incomplete ({}). Install without encryption or try again.",
            missing.join(", ")
        ));
    }
    Ok(())
}

/// Dual Boot: die gewählte Partition (nur sie) in Boot-Partition + Root teilen.
/// Liefert (Boot-Partition, Root-Partition).
fn split_partition(plan: &Plan, d: &Dual, r: &mut Runner) -> Result<(String, String), String> {
    let old = part_path(&plan.disk, d.partn);
    if d.reuse {
        progress(
            "partition",
            2,
            &tf!("Ersetze {old} (andere Partitionen bleiben unverändert)", "Replacing {old} (other partitions stay unchanged)"),
        );
        // Nur die Signaturen dieser einen Partition löschen – nie die Partitionstabelle der Platte
        r.run("wipefs", &["-a", &old], None)?;
    } else {
        progress("partition", 2, tr("Lege Partitionen im freien Platz an (vorhandene bleiben unverändert)"));
    }
    let boot = format!("start={}, size={XBOOT_SECTORS}, type={TYPE_XBOOTLDR}, name=\"nocta-boot\"\n", d.start);
    r.run("sfdisk", &["-q", "--no-reread", "-N", &d.partn.to_string(), &plan.disk], Some(&boot))?;
    let root =
        format!("start={}, size={}, type={TYPE_ROOT_X86_64}, name=\"nocta-root\"\n", d.start + XBOOT_SECTORS, d.sectors - XBOOT_SECTORS);
    r.run("sfdisk", &["-q", "--no-reread", "-N", &d.root_partn.to_string(), &plan.disk], Some(&root))?;
    // Lage nachprüfen, bevor irgendetwas formatiert wird: unter jeder Nummer muss genau die
    // geplante Partition stehen (sonst träfe mkfs womöglich eine fremde Partition)
    if !r.dry {
        let dump = r.run("sfdisk", &["-d", &plan.disk], None)?;
        for (n, st) in [(d.partn, d.start), (d.root_partn, d.start + XBOOT_SECTORS)] {
            let found = dump_start(&dump, &part_path(&plan.disk, n));
            if found != Some(st) {
                return Err(tf!(
                    "Partition {n} liegt nach dem Anlegen nicht wie geplant bei Sektor {st} ({found:?}); abgebrochen, nichts formatiert",
                    "Partition {n} is not at sector {st} as planned after creating it ({found:?}); aborted, nothing formatted"
                ));
            }
        }
    }
    // Kernel über die geänderte und die neue Partition informieren (BLKPG, auch wenn andere
    // Partitionen der Platte eingehängt sind)
    // (partx -u ändert vorhandene, -a meldet neue an; beide melden Fehler für die jeweils andere Art)
    let _ = r.run("partx", &["-u", &plan.disk], None);
    let _ = r.run("partx", &["-a", &plan.disk], None);
    r.run("udevadm", &["settle"], None)?;
    let boot = part_path(&plan.disk, d.partn);
    let root = part_path(&plan.disk, d.root_partn);
    if !r.dry {
        // Der Kernel muss die neue Lage kennen (Start und Größe aus /sys), sonst träfe mkfs die alte
        let root_sectors = d.sectors - XBOOT_SECTORS;
        for (dev, st, n) in [(&boot, d.start, XBOOT_SECTORS), (&root, d.start + XBOOT_SECTORS, root_sectors)] {
            let name = dev.rsplit('/').next().unwrap_or("");
            let read =
                |f: &str| std::fs::read_to_string(format!("/sys/class/block/{name}/{f}")).ok().and_then(|v| v.trim().parse::<u64>().ok());
            if read("start") != Some(st) || read("size") != Some(n) {
                return Err(tf!("Der Kernel kennt die neue Lage von {dev} noch nicht; bitte neu starten und die Installation wiederholen (nichts formatiert)", "The kernel doesn't know the new layout of {dev} yet; please restart and repeat the installation (nothing formatted)"));
            }
        }
    }
    progress("format", 6, tr("Lege Dateisysteme an"));
    r.run("mkfs.fat", &["-F", "32", "-n", "NOCTA-BOOT", &boot], None)?;
    Ok((boot, root))
}

/// Startsektor einer Partition aus `sfdisk -d`
fn dump_start(dump: &str, dev: &str) -> Option<u64> {
    dump.lines().find_map(|l| {
        let (name, rest) = l.split_once(':')?;
        if name.trim() != dev {
            return None;
        }
        rest.split(',').find_map(|f| f.trim().strip_prefix("start=")).and_then(|v| v.trim().parse().ok())
    })
}

/// Grafisches Startmenü (nocta-boot, D-110) neben systemd-boot auf die ESP `mnt` legen. Es ist eine
/// Zugabe: Fehlt es im System oder klappt etwas nicht, startet Nocta über systemd-boot.
/// Liefert, ob das Programm auf der ESP liegt.
fn copy_boot_menu(mnt: &str, r: &mut Runner) -> bool {
    let src = format!("{TARGET}/usr/lib/nocta/nocta-boot.efi");
    if !r.dry && !std::path::Path::new(&src).exists() {
        return false;
    }
    r.run("mkdir", &["-p", &format!("{mnt}/EFI/nocta")], None).is_ok()
        && r.run("cp", &[&src, &format!("{mnt}/EFI/nocta/nocta-boot.efi")], None).is_ok()
}

fn have_efivars(r: &Runner) -> bool {
    r.dry || std::path::Path::new("/sys/firmware/efi/efivars").exists()
}

/// UEFI-Eintrag für das Startmenü an erster Stelle. Der Dienst nocta-boot-menu holt ihn beim
/// ersten Start nach, falls es hier nicht geht.
fn register_boot_menu(disk: &str, esp_partn: u32, r: &mut Runner) {
    if have_efivars(r) {
        let part = esp_partn.to_string();
        let loader = "\\EFI\\nocta\\nocta-boot.efi";
        let _ = r.run(
            "efibootmgr",
            &["-q", "--create", "--disk", disk, "--part", &part, "--label", "Nocta Boot Manager", "--loader", loader],
            None,
        );
    }
}

/// Dual Boot: systemd-boot auf die vorhandene ESP legen, ohne dort etwas anderes zu ändern
fn install_on_shared_esp(d: &Dual, plan: &Plan, r: &mut Runner) -> Result<(), String> {
    r.run("mkdir", &["-p", ESP_MNT], None)?;
    r.run("mount", &["-t", "vfat", &d.esp, ESP_MNT], None)?;
    let res = (|| {
        r.run("mkdir", &["-p", &format!("{ESP_MNT}/EFI/systemd"), &format!("{ESP_MNT}/loader")], None)?;
        let sdboot = format!("{TARGET}/usr/lib/systemd/boot/efi/systemd-bootx64.efi");
        r.run("cp", &[&sdboot, &format!("{ESP_MNT}/EFI/systemd/systemd-bootx64.efi")], None)?;
        // Rückfallpfad nur anlegen, wenn er fehlt – einen vorhandenen (Windows, anderes System)
        // überschreiben wir nicht
        let fallback = format!("{ESP_MNT}/EFI/BOOT/BOOTX64.EFI");
        if !r.dry && !std::path::Path::new(&fallback).exists() {
            r.run("mkdir", &["-p", &format!("{ESP_MNT}/EFI/BOOT")], None)?;
            r.run("cp", &[&sdboot, &fallback], None)?;
        }
        // systemd-boot liest loader.conf nur von der ESP; Einträge findet es auch auf XBOOTLDR,
        // Windows (EFI/Microsoft/Boot/bootmgfw.efi) erkennt es selbst
        r.write(&format!("{ESP_MNT}/loader/loader.conf"), "default nocta.conf\ntimeout 5\nconsole-mode keep\n")?;
        let menu = copy_boot_menu(ESP_MNT, r);
        r.run("sync", &[], None)?;
        Ok::<bool, String>(menu)
    })();
    let _ = r.run("umount", &[ESP_MNT], None);
    let menu = res?;
    // Eintrag im UEFI-Startmenü (NVRAM); fehlt efivarfs (z. B. BIOS-Start), bleibt der Rückfallpfad
    if have_efivars(r) {
        let loader = "\\EFI\\systemd\\systemd-bootx64.efi";
        r.run(
            "efibootmgr",
            &["-q", "--create", "--disk", &plan.disk, "--part", &d.esp_partn.to_string(), "--label", "Nocta", "--loader", loader],
            None,
        )?;
    }
    if menu {
        register_boot_menu(&plan.disk, d.esp_partn, r);
    }
    Ok(())
}

fn strip_initial_session(cfg: &str) -> String {
    let mut out = String::new();
    let mut skip = false;
    for l in cfg.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            skip = t == "[initial_session]";
        }
        if !skip {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

fn latest_kernel(boot: &str) -> Option<String> {
    let mut v: Vec<String> = std::fs::read_dir(boot)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_prefix("vmlinuz-")).map(str::to_string))
        .collect();
    v.sort();
    v.pop()
}

/// Nach einem Fehler alles aushängen, damit die Platte nicht belegt bleibt
pub fn cleanup(r: &mut Runner) {
    let _ = r.run("umount", &[ESP_MNT], None);
    let _ = r.run("umount", &["-R", TARGET], None);
    let _ = r.run("umount", &[TOP], None);
    close_mapper(r);
}

/// `--deferred`: Hält noch etwas das Dateisystem offen, schließt der Kernel danach
fn close_mapper(r: &mut Runner) {
    if let Some(name) = r.mapper.take() {
        let _ = r.run("cryptsetup", &["close", "--deferred", &name], None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LSBLK: &str = r#"{"blockdevices":[
      {"name":"zram0","path":"/dev/zram0","model":null,"size":0,"rm":false,"type":"disk","fstype":null,"label":null,"mountpoints":[null]},
      {"name":"vda","path":"/dev/vda","model":null,"size":4294967296,"rm":false,"type":"disk","fstype":null,"label":null,"mountpoints":[null],
       "children":[{"name":"vda1","path":"/dev/vda1","model":null,"size":268435456,"rm":false,"type":"part","fstype":"vfat","label":"NOCTA-ESP","mountpoints":[null]},
                   {"name":"vda2","path":"/dev/vda2","model":null,"size":4000000000,"rm":false,"type":"part","fstype":"btrfs","label":"nocta-root","mountpoints":["/home","/"]}]},
      {"name":"vdb","path":"/dev/vdb","model":"QEMU HARDDISK ","size":34359738368,"rm":false,"type":"disk","fstype":null,"label":null,"mountpoints":[null]},
      {"name":"sdc","path":"/dev/sdc","model":"Stick","size":8589934592,"rm":true,"type":"disk","fstype":null,"label":null,"mountpoints":[null]}
    ]}"#;

    /// Eigenes Verzeichnis je Test: Tests laufen parallel und räumen ihr Verzeichnis selbst weg
    fn tzroot() -> std::path::PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("nocta-install-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(d.join("usr/share/zoneinfo/Europe")).unwrap();
        std::fs::write(d.join("usr/share/zoneinfo/Europe/Berlin"), "TZif").unwrap();
        d
    }

    fn plan(disk: &str) -> String {
        format!(
            r#"{{"disk":"{disk}","hostname":"lina-pc","user":{{"name":"lina","fullname":"Lina M","password":"geheim","autologin":true}},"timezone":"Europe/Berlin","language":"de_DE.UTF-8","keyboard":"de"}}"#
        )
    }

    #[test]
    fn disks_from_lsblk() {
        let d = parse_lsblk(LSBLK).unwrap();
        assert_eq!(d.len(), 3, "zram ausgelassen");
        assert!(d[0].system, "Platte mit / ist Systemplatte");
        assert_eq!(d[0].partitions.len(), 2);
        assert!(!d[1].system);
        assert_eq!(d[1].model, "QEMU HARDDISK");
        assert!(d[2].removable);
        assert_eq!(part_path("/dev/vdb", 2), "/dev/vdb2");
        assert_eq!(part_path("/dev/nvme0n1", 1), "/dev/nvme0n1p1");
    }

    #[test]
    fn plan_checks() {
        let d = parse_lsblk(LSBLK).unwrap();
        let root = tzroot();
        let (p, w) = parse_plan(&plan("/dev/vdb"), &d, &root).unwrap();
        assert_eq!(p.user, "lina");
        assert!(w.is_empty());
        assert!(parse_plan(&plan("/dev/vda"), &d, &root).unwrap_err().contains("laufende System"));
        assert!(parse_plan(&plan("/dev/sdc"), &d, &root).unwrap_err().contains("zu klein"));
        assert!(parse_plan(&plan("/dev/vdx"), &d, &root).is_err());
        let bad = plan("/dev/vdb").replace("lina-pc", "-x");
        assert!(parse_plan(&bad, &d, &root).is_err());
        let bad = plan("/dev/vdb").replace("\"name\":\"lina\"", "\"name\":\"root\"");
        assert!(parse_plan(&bad, &d, &root).is_err());
        let bad = plan("/dev/vdb").replace("Europe/Berlin", "../../etc/passwd");
        assert!(parse_plan(&bad, &d, &root).is_err());
        let bad = plan("/dev/vdb").replace("geheim", "");
        assert!(parse_plan(&bad, &d, &root).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn dry_run_sequence() {
        let d = parse_lsblk(LSBLK).unwrap();
        let root = tzroot();
        let (p, _) = parse_plan(&plan("/dev/vdb"), &d, &root).unwrap();
        let mut r = Runner::new(true);
        run(&p, &mut r).unwrap();
        let log = r.log.join("\n");
        assert!(log.contains("mkfs.btrfs -f -q -L nocta-root /dev/vdb2"));
        assert!(log.contains("btrfs subvolume set-default /run/nocta-install/top/@"));
        assert!(log.contains("--exclude=/home/*"));
        assert!(log.contains("chroot /run/nocta-install/target chpasswd < (Eingabe)"));
        assert!(!log.contains("geheim"), "Passwort darf nicht im Protokoll stehen");
        assert!(log.find("wipefs").unwrap() < log.find("rsync").unwrap());
        assert!(fstab("R", "E").contains("UUID=R /home btrfs subvol=@home"));
        assert!(loader_entry("R", "").contains("root=UUID=R rootfstype=btrfs rw quiet\n"));
        assert!(loader_entry("R", " console=ttyS0,115200").contains("console=ttyS0"));
        assert_eq!(strip_initial_session("[terminal]\nvt = 1\n[initial_session]\nuser = \"x\"\n"), "[terminal]\nvt = 1\n");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn encrypted_install() {
        let d = parse_lsblk(LSBLK).unwrap();
        let root = tzroot();
        let with = |pw: &str| plan("/dev/vdb").replace("\"keyboard\"", &format!("\"encryption\":{{\"password\":\"{pw}\"}},\"keyboard\""));
        let (p, _) = parse_plan(&with("Zypern 8 yz-Weg!"), &d, &root).unwrap();
        let mut r = Runner::new(true);
        run(&p, &mut r).unwrap();
        let log = r.log.join("\n");
        assert!(!log.contains("Zypern"), "Passwort darf nicht im Protokoll stehen");
        let at = |s: &str| log.find(s).unwrap_or_else(|| panic!("{s} fehlt:\n{log}"));
        assert!(at("luksFormat") < at("cryptsetup open"));
        assert!(at("cryptsetup open") < at("mkfs.btrfs -f -q -L nocta-root /dev/mapper/nocta-LUKS"));
        assert!(at("etc/crypttab") < at("update-initramfs"));
        // Tastatur und Sprache stehen fest, bevor sie ins initramfs wandern, und das neue kommt auf die ESP
        assert!(at("etc/default/keyboard") < at("update-initramfs"));
        assert!(at("update-initramfs") < at("nocta/initrd.img"));
        assert!(at("umount -R /run/nocta-install/target") < at("cryptsetup close"));
        assert!(!log.contains("/dev/vdb2 /run/nocta-install"), "nie am Behälter vorbei einhängen");
        assert!(crypttab("nocta-1a2b", "1a2b-3c").contains("nocta-1a2b UUID=1a2b-3c none luks,discard,initramfs,"));

        for bad in ["kurz", "Passwört123", ""] {
            assert!(parse_plan(&with(bad), &d, &root).is_err(), "{bad:?}");
        }
        assert!(parse_plan(&with("langgenug").replace("\"keyboard\":\"de\"", "\"keyboard\":\"ru\""), &d, &root).is_err());
        // Ohne Angabe bleibt alles wie bisher
        let (p, _) = parse_plan(&plan("/dev/vdb"), &d, &root).unwrap();
        let mut r = Runner::new(true);
        run(&p, &mut r).unwrap();
        assert!(!r.log.join("\n").contains("crypt"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn opened_container_counts_as_mounted() {
        let text = DUAL.replace(r#""fstype":"ext4","label":"Roota","mountpoints":[null]"#, r#""fstype":"crypto_LUKS","label":null,"mountpoints":[null],"children":[{"name":"x","path":"/dev/mapper/x","type":"crypt","mountpoints":["/mnt"]}]"#);
        let d = parse_lsblk(&text).unwrap();
        assert!(replace_refusal(&d[1], &d[1].partitions[4]).is_some());
    }

    /// Platte wie bei Windows + deepin: kleine ESP, MSR, Windows, Wiederherstellung, deepin
    const DUAL: &str = r#"{"blockdevices":[
      {"name":"sda","path":"/dev/sda","model":"Live","size":8589934592,"rm":true,"type":"disk","fstype":null,"label":null,"mountpoints":[null],"partn":null,"start":null,
       "children":[{"name":"sda1","path":"/dev/sda1","size":8589934592,"rm":true,"type":"part","fstype":"iso9660","label":"NOCTA_ISO","mountpoints":["/run/nocta-iso"],"parttype":null,"partn":1,"start":0}]},
      {"name":"nvme0n1","path":"/dev/nvme0n1","model":"Samsung SSD","size":1000204886016,"rm":false,"type":"disk","pttype":"gpt","fstype":null,"label":null,"mountpoints":[null],
       "children":[
        {"name":"nvme0n1p1","path":"/dev/nvme0n1p1","size":104857600,"type":"part","fstype":"vfat","label":"SYSTEM","mountpoints":[null],"parttype":"C12A7328-F81F-11D2-BA4B-00A0C93EC93B","partn":1,"start":2048},
        {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","size":16777216,"type":"part","fstype":null,"label":null,"mountpoints":[null],"parttype":"e3c9e316-0b5c-4db8-817d-f92df00215ae","partn":2,"start":206848},
        {"name":"nvme0n1p3","path":"/dev/nvme0n1p3","size":700000000000,"type":"part","fstype":"ntfs","label":"Windows","mountpoints":[null],"parttype":"ebd0a0a2-b9e5-4433-87c0-68b6b72699c7","partn":3,"start":239616},
        {"name":"nvme0n1p4","path":"/dev/nvme0n1p4","size":681574400,"type":"part","fstype":"ntfs","label":null,"mountpoints":[null],"parttype":"de94bba4-06d1-4d40-a16a-bfd50179d6ac","partn":4,"start":1367427072},
        {"name":"nvme0n1p5","path":"/dev/nvme0n1p5","size":"298000000000","type":"part","fstype":"ext4","label":"Roota","mountpoints":[null],"parttype":"0fc63daf-8483-4772-8e79-3d69d8477de4","partn":"5","start":"1368758272"}]}
    ]}"#;

    #[test]
    fn dual_boot_partition() {
        let d = parse_lsblk(DUAL).unwrap();
        let root = tzroot();
        let nv = &d[1];
        assert_eq!(nv.esp().unwrap().path, "/dev/nvme0n1p1");
        // Geschützt: ESP, MSR, Windows (NTFS), Wiederherstellung
        for n in 1..=4 {
            assert!(replace_refusal(nv, &nv.partitions[n - 1]).is_some(), "Partition {n} muss geschützt sein");
        }
        assert!(replace_refusal(nv, &nv.partitions[4]).is_none());
        let with = |part: &str| plan("/dev/nvme0n1").replacen("\"hostname\"", &format!("\"partition\":\"{part}\",\"hostname\""), 1);
        for bad in ["/dev/nvme0n1p1", "/dev/nvme0n1p3", "/dev/nvme0n1p4", "/dev/sda1"] {
            assert!(parse_plan(&with(bad), &d, &root).is_err(), "{bad} darf nicht ersetzt werden");
        }
        let (p, w) = parse_plan(&with("/dev/nvme0n1p5"), &d, &root).unwrap();
        assert!(w[0].contains("/dev/nvme0n1p5 (Roota"));
        assert!(w[1].contains("Unverändert bleiben") && w[1].contains("/dev/nvme0n1p3 (Windows)"));
        let mut r = Runner::new(true);
        run(&p, &mut r).unwrap();
        let log = r.log.join("\n");
        // Platte selbst nie löschen, ESP nie formatieren
        assert!(!log.contains("wipefs -a /dev/nvme0n1\n") && !log.contains("--wipe"));
        assert!(log.contains("wipefs -a /dev/nvme0n1p5"));
        assert!(!log.contains("mkfs.fat -F 32 -n NOCTA-ESP"));
        assert!(!log.lines().any(|l| l.starts_with("mkfs") && l.contains("nvme0n1p1")));
        assert!(log.contains("mkfs.fat -F 32 -n NOCTA-BOOT /dev/nvme0n1p5"));
        assert!(log.contains("mkfs.btrfs -f -q -L nocta-root /dev/nvme0n1p6"));
        assert!(log.contains("sfdisk -q --no-reread -N 5 /dev/nvme0n1"));
        assert!(log.contains("sfdisk -q --no-reread -N 6 /dev/nvme0n1"));
        assert!(r.tables[0].starts_with("start=1368758272, size=2097152, type=BC13C2FF"));
        assert!(r.tables[1].starts_with(&format!(
            "start={}, size={}, type=4F68BCE3",
            1368758272u64 + 2097152,
            298000000000u64 / 512 - 2097152
        )));
        // Auf die geteilte ESP kommt nur systemd-boot + loader.conf, dazu der NVRAM-Eintrag
        assert!(log.contains("mount -t vfat /dev/nvme0n1p1 /run/nocta-install/esp"));
        assert!(log.contains("/run/nocta-install/esp/EFI/systemd/systemd-bootx64.efi"));
        assert!(!log.contains("/run/nocta-install/esp/EFI/BOOT/BOOTX64.EFI"), "Rückfallpfad nie blind überschreiben");
        assert!(log.contains("efibootmgr -q --create --disk /dev/nvme0n1 --part 1 --label Nocta"));
        // Das Startmenü wird zuletzt angemeldet und steht damit vor systemd-boot
        assert!(log.contains("/run/nocta-install/esp/EFI/nocta/nocta-boot.efi"));
        let (old, menu) = (log.find("--label Nocta --loader").unwrap(), log.find("--label Nocta Boot Manager").unwrap());
        assert!(old < menu);
        assert!(!log.contains("target/boot/efi/EFI/BOOT"));
        assert!(log.contains("/etc/adjtime"), "Hardware-Uhr in Ortszeit wie Windows");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Zwei ESPs auf einer Platte (z. B. Windows und deepin): Bootloader auf die mit Windows,
    /// die andere bleibt unberührt und geschützt
    #[test]
    fn dual_boot_two_esps() {
        let two = DUAL.replacen(
            r#""fstype":"ntfs","label":null,"mountpoints":[null],"parttype":"de94bba4-06d1-4d40-a16a-bfd50179d6ac""#,
            r#""fstype":"vfat","label":null,"mountpoints":[null],"parttype":"c12a7328-f81f-11d2-ba4b-00a0c93ec93b""#,
            1,
        );
        let mut d = parse_lsblk(&two).unwrap();
        assert_eq!(d[1].esp().unwrap().path, "/dev/nvme0n1p1", "ohne Hinweis die erste ESP");
        d[1].partitions[3].windows_boot = true;
        let nv = &d[1];
        assert_eq!(nv.esp().unwrap().path, "/dev/nvme0n1p4");
        assert!(replace_refusal(nv, &nv.partitions[0]).is_some() && replace_refusal(nv, &nv.partitions[3]).is_some());
        let root = tzroot();
        let txt = plan("/dev/nvme0n1").replacen("\"hostname\"", "\"partition\":\"/dev/nvme0n1p5\",\"hostname\"", 1);
        let (p, _) = parse_plan(&txt, &d, &root).unwrap();
        let mut r = Runner::new(true);
        run(&p, &mut r).unwrap();
        let log = r.log.join("\n");
        assert!(log.contains("mount -t vfat /dev/nvme0n1p4 /run/nocta-install/esp"));
        assert!(!log.contains("/dev/nvme0n1p1 "), "die andere ESP wird nicht angefasst:\n{log}");
        assert!(log.contains("efibootmgr -q --create --disk /dev/nvme0n1 --part 4 --label Nocta"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Laptop: Windows plus nicht zugeordneter Platz (512 GB, davon rund 250 GB frei)
    const LAPTOP: &str = r#"{"blockdevices":[
      {"name":"nvme0n1","path":"/dev/nvme0n1","model":"WD SN740","size":512110190592,"rm":false,"type":"disk","pttype":"gpt","fstype":null,"label":null,"mountpoints":[null],
       "children":[
        {"name":"nvme0n1p1","path":"/dev/nvme0n1p1","size":272629760,"type":"part","fstype":"vfat","label":null,"mountpoints":[null],"parttype":"c12a7328-f81f-11d2-ba4b-00a0c93ec93b","partn":1,"start":2048},
        {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","size":16777216,"type":"part","fstype":null,"label":null,"mountpoints":[null],"parttype":"e3c9e316-0b5c-4db8-817d-f92df00215ae","partn":2,"start":534528},
        {"name":"nvme0n1p3","path":"/dev/nvme0n1p3","size":250000000000,"type":"part","fstype":"BitLocker","label":null,"mountpoints":[null],"parttype":"ebd0a0a2-b9e5-4433-87c0-68b6b72699c7","partn":3,"start":567296},
        {"name":"nvme0n1p4","path":"/dev/nvme0n1p4","size":1048576000,"type":"part","fstype":"ntfs","label":null,"mountpoints":[null],"parttype":"de94bba4-06d1-4d40-a16a-bfd50179d6ac","partn":4,"start":988848128}]}
    ]}"#;

    #[test]
    fn dual_boot_free_space() {
        let d = parse_lsblk(LAPTOP).unwrap();
        let root = tzroot();
        let nv = &d[0];
        let free = nv.free();
        // Lücke zwischen Windows (endet bei 567296 + 488281250) und der Wiederherstellung, Rest am Ende
        let gap_start = (567296u64 + 250000000000 / 512).div_ceil(2048) * 2048;
        assert_eq!(free[0], Free { start: gap_start, sectors: (988848128 - gap_start) / 2048 * 2048 });
        let j = nv.to_json();
        assert_eq!(j["free"].as_array().unwrap().len(), 1, "nur Lücken ab 17 GiB werden angeboten");
        assert!(j["partitions"].as_array().unwrap().iter().all(|p| p["replaceable"] == false), "BitLocker, ESP & Co. gesperrt");
        let with = |part: &str| plan("/dev/nvme0n1").replacen("\"hostname\"", &format!("\"partition\":\"{part}\",\"hostname\""), 1);
        assert!(parse_plan(&with("free:12345"), &d, &root).is_err());
        assert!(parse_plan(&with("/dev/nvme0n1p3"), &d, &root).unwrap_err().contains("BitLocker"));
        let (p, w) = parse_plan(&with(&format!("free:{gap_start}")), &d, &root).unwrap();
        assert!(w[0].contains("es wird nichts gelöscht"));
        let mut r = Runner::new(true);
        run(&p, &mut r).unwrap();
        let log = r.log.join("\n");
        assert!(!log.contains("wipefs"), "im freien Platz wird nichts gelöscht");
        assert!(log.contains("sfdisk -q --no-reread -N 5 /dev/nvme0n1") && log.contains("sfdisk -q --no-reread -N 6 /dev/nvme0n1"));
        assert!(r.tables[0].starts_with(&format!("start={gap_start}, size=2097152, type=BC13C2FF")));
        assert!(log.contains("mkfs.fat -F 32 -n NOCTA-BOOT /dev/nvme0n1p5"));
        assert!(log.contains("mkfs.btrfs -f -q -L nocta-root /dev/nvme0n1p6"));
        let dump = "/dev/nvme0n1p4 : start=     2336768, size=     2097152, type=BC13\n/dev/nvme0n1p6 : start=4433920, size=1";
        assert_eq!(dump_start(dump, "/dev/nvme0n1p4"), Some(2336768));
        assert_eq!(dump_start(dump, "/dev/nvme0n1p6"), Some(4433920));
        assert_eq!(dump_start(dump, "/dev/nvme0n1p5"), None);
        // Lücke in der Nummerierung: neue Partitionen bekommen die kleinsten freien Nummern
        let gaps = parse_lsblk(&LAPTOP.replace("\"partn\":2", "\"partn\":7")).unwrap();
        let (p, _) = parse_plan(&with(&format!("free:{gap_start}")), &gaps, &root).unwrap();
        assert_eq!((p.dual.as_ref().unwrap().partn, p.dual.as_ref().unwrap().root_partn), (2, 5));
        // Ohne GPT kein Dual Boot
        let mbr = parse_lsblk(&LAPTOP.replace("\"gpt\"", "\"dos\"")).unwrap();
        assert!(parse_plan(&with(&format!("free:{gap_start}")), &mbr, &root).unwrap_err().contains("GPT"));
        let _ = std::fs::remove_dir_all(root);
    }
}
