//! Installation von Nocta auf eine Platte (M5, D-026).
//!
//! Ablauf (`run`): Platte leeren und GPT anlegen (ESP 512 MiB + Root), ESP als FAT32, Root als
//! Btrfs mit den Subvolumes `@` (Standard), `@home`, `@snapshots` – dasselbe Layout wie das Image
//! (D-024). Das laufende System wird mit rsync kopiert (ohne /home, Laufzeitverzeichnisse und
//! Snapshots), dann in einer chroot eingerichtet: fstab per UUID, Gerätename, Zeitzone, Sprache,
//! Tastatur, Benutzer (der Entwicklungsbenutzer `nocta` des Images wird entfernt), automatische
//! Anmeldung. Zum Schluss systemd-boot mit Kernel und initrd auf der ESP (wie image/build.sh).
//!
//! Sicherheit: Die Platte, auf der das laufende System liegt, wird verweigert; ebenso Platten
//! unter 16 GiB. Mit `NOCTA_INSTALL_DRYRUN=1` werden alle Befehle nur protokolliert (Tests).

use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Stdio};

pub const MIN_SIZE: u64 = 16 * 1024 * 1024 * 1024;
const ESP_MB: u64 = 512;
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
}

#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub path: String,
    pub model: String,
    pub size: u64,
    pub removable: bool,
    /// Trägt das laufende System (oder das Startmedium) – wird nie angefasst
    pub system: bool,
    pub partitions: Vec<Part>,
}

impl Disk {
    pub fn to_json(&self) -> Value {
        json!({
            "path": self.path, "model": self.model, "size": self.size, "removable": self.removable,
            "system": self.system,
            "partitions": self.partitions.iter().map(|p| json!({"path": p.path, "size": p.size, "fstype": p.fstype, "label": p.label})).collect::<Vec<_>>(),
        })
    }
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
    let v: Value = serde_json::from_str(text).map_err(|e| format!("lsblk-Ausgabe: {e}"))?;
    let devs = v["blockdevices"].as_array().ok_or("lsblk: blockdevices fehlt")?;
    let mut out = Vec::new();
    for d in devs {
        let name = d["name"].as_str().unwrap_or("");
        let size = d["size"].as_u64().unwrap_or(0);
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
                        size: p["size"].as_u64().unwrap_or(0),
                        fstype: p["fstype"].as_str().map(str::to_string),
                        label: p["label"].as_str().map(str::to_string),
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
            partitions,
        });
    }
    Ok(out)
}

pub fn disks() -> Result<Vec<Disk>, String> {
    if let Ok(f) = std::env::var("NOCTA_INSTALL_LSBLK") {
        // Testhilfe: lsblk-Ausgabe aus einer Datei
        return parse_lsblk(&std::fs::read_to_string(f).map_err(|e| e.to_string())?);
    }
    let o = Command::new("lsblk")
        .args(["-J", "-b", "-o", "NAME,PATH,MODEL,SIZE,RM,TYPE,FSTYPE,LABEL,MOUNTPOINTS"])
        .output()
        .map_err(|e| format!("lsblk: {e}"))?;
    if !o.status.success() {
        return Err(format!("lsblk: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    parse_lsblk(&String::from_utf8_lossy(&o.stdout))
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
pub struct Plan {
    pub disk: String,
    pub hostname: String,
    pub user: String,
    pub fullname: String,
    pub password: String,
    pub autologin: bool,
    pub timezone: String,
    pub language: String,
    pub keyboard: String,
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
    v[k].as_str().map(str::to_string).ok_or_else(|| format!("Feld „{k}“ fehlt"))
}

/// Plan aus JSON lesen und prüfen. `disks` = erkannte Platten, `root` = Wurzel für Zeitzonen-/
/// Locale-Prüfung (Tests). Liefert den Plan und Warnungen (z. B. vorhandene Daten auf der Platte).
pub fn parse_plan(text: &str, disks: &[Disk], root: &Path) -> Result<(Plan, Vec<String>), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("Plan ist kein gültiges JSON: {e}"))?;
    let u = &v["user"];
    let plan = Plan {
        disk: field(&v, "disk")?,
        hostname: field(&v, "hostname")?,
        user: field(u, "name")?,
        fullname: u["fullname"].as_str().unwrap_or("").to_string(),
        password: field(u, "password")?,
        autologin: u["autologin"].as_bool().unwrap_or(false),
        timezone: field(&v, "timezone")?,
        language: field(&v, "language")?,
        keyboard: field(&v, "keyboard")?,
        serial_console: v["serial_console"].as_bool().unwrap_or(false),
    };
    let disk = disks.iter().find(|d| d.path == plan.disk).ok_or_else(|| format!("Platte {} gibt es nicht", plan.disk))?;
    if disk.system {
        return Err(format!("{} trägt das laufende System und wird nicht überschrieben", disk.path));
    }
    if disk.size < MIN_SIZE {
        return Err(format!("{} ist zu klein ({} GiB, mindestens 16 GiB)", disk.path, disk.size >> 30));
    }
    if !valid_hostname(&plan.hostname) {
        return Err("Gerätename: nur Buchstaben, Ziffern und Bindestrich, höchstens 63 Zeichen".into());
    }
    if !valid_user(&plan.user) {
        return Err("Benutzername: Kleinbuchstaben, Ziffern, _ und -, beginnt mit einem Buchstaben, kein Systemname".into());
    }
    if plan.fullname.chars().any(|c| c == ':' || c == ',' || c.is_control()) {
        return Err("Vollständiger Name darf keine Doppelpunkte, Kommas oder Steuerzeichen enthalten".into());
    }
    if plan.password.is_empty() || plan.password.contains('\n') || plan.password.contains(':') {
        return Err("Passwort darf nicht leer sein und keinen Zeilenumbruch oder Doppelpunkt enthalten".into());
    }
    let tz_ok = !plan.timezone.contains("..")
        && plan.timezone.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c))
        && root.join("usr/share/zoneinfo").join(&plan.timezone).is_file();
    if !tz_ok {
        return Err(format!("Zeitzone „{}“ unbekannt", plan.timezone));
    }
    if !plan.language.chars().all(|c| c.is_ascii_alphanumeric() || "_.-@".contains(c)) || !plan.language.contains('_') {
        return Err(format!("Sprache „{}“ ungültig (z. B. de_DE.UTF-8)", plan.language));
    }
    if plan.keyboard.is_empty() || !plan.keyboard.chars().all(|c| c.is_ascii_lowercase() || c == ',') {
        return Err(format!("Tastaturbelegung „{}“ ungültig (z. B. de)", plan.keyboard));
    }
    let mut warnings = Vec::new();
    if !disk.partitions.is_empty() {
        warnings.push(format!("Alle Daten auf {} ({} Partitionen) werden gelöscht", disk.path, disk.partitions.len()));
    }
    if disk.removable {
        warnings.push(format!("{} ist ein Wechseldatenträger", disk.path));
    }
    Ok((plan, warnings))
}

// ---- Ausführung ----------------------------------------------------------------------------------

/// Führt Befehle aus oder protokolliert sie (Trockenlauf)
pub struct Runner {
    pub dry: bool,
    pub log: Vec<String>,
}

impl Runner {
    pub fn new(dry: bool) -> Self {
        Runner { dry, log: Vec::new() }
    }

    /// Befehl ausführen; stdin optional. Liefert stdout.
    pub fn run(&mut self, cmd: &str, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
        // Passwörter nie protokollieren
        self.log.push(format!("{cmd} {}{}", args.join(" "), if stdin.is_some() { " < (Eingabe)" } else { "" }));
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

/// Loader-Eintrag für systemd-boot
pub fn loader_entry(root_uuid: &str, serial: bool) -> String {
    let extra = if serial { " console=tty0 console=ttyS0,115200" } else { "" };
    format!("title   Nocta\nlinux   /nocta/vmlinuz\ninitrd  /nocta/initrd.img\noptions root=UUID={root_uuid} rootfstype=btrfs rw quiet{extra}\n")
}

pub fn run(plan: &Plan, r: &mut Runner) -> Result<(), String> {
    let esp = part_path(&plan.disk, 1);
    let root = part_path(&plan.disk, 2);

    progress("partition", 2, &format!("Partitioniere {}", plan.disk));
    r.run("wipefs", &["-a", &plan.disk], None)?;
    let table = format!(
        "label: gpt\nstart=2048, size={}, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name=\"ESP\"\ntype=4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709, name=\"nocta-root\"\n",
        ESP_MB * 2048
    );
    r.run("sfdisk", &["-q", "--wipe", "always", &plan.disk], Some(&table))?;
    r.run("udevadm", &["settle"], None)?;

    progress("format", 6, "Lege Dateisysteme an");
    r.run("mkfs.fat", &["-F", "32", "-n", "NOCTA-ESP", &esp], None)?;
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

    progress("copy", 10, "Kopiere das System");
    let mut args: Vec<String> = vec!["-aAXH".into(), "--one-file-system".into(), "--info=progress2".into(), "--no-inc-recursive".into()];
    for e in EXCLUDES {
        args.push(format!("--exclude={e}"));
    }
    args.push(source_root());
    args.push(format!("{TARGET}/"));
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    r.run("rsync", &a, None)?;
    progress("copy", 75, "System kopiert");

    progress("configure", 78, "Richte das System ein");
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
        return Err("UUIDs der neuen Partitionen nicht lesbar".into());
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
    // Sprache: Locale erzeugen, falls nötig
    let lang_line = plan.language.replace(".UTF-8", ".UTF-8 UTF-8");
    r.chroot(&["sed", "-i", &format!("s/^# *{lang_line}/{lang_line}/"), "/etc/locale.gen"], None)?;
    r.chroot(&["locale-gen"], None)?;
    r.write(&format!("{TARGET}/etc/default/locale"), &format!("LANG={}\n", plan.language))?;
    r.write(
        &format!("{TARGET}/etc/default/keyboard"),
        &format!("XKBMODEL=\"pc105\"\nXKBLAYOUT=\"{}\"\nXKBVARIANT=\"\"\nXKBOPTIONS=\"\"\n", plan.keyboard),
    )?;
    progress("configure", 85, "Lege den Benutzer an");
    // Entwicklungsbenutzer des Images (KI-IMG-001) gehört nicht ins installierte System
    // (heißt der neue Benutzer ebenfalls nocta, wird er unten frisch angelegt)
    let _ = r.chroot(&["userdel", "nocta"], None);
    r.chroot(&["useradd", "-m", "-s", "/usr/bin/fish", "-G", "sudo,video,input,render", "-c", &plan.fullname, &plan.user], None)?;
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

    progress("bootloader", 92, "Installiere den Bootloader");
    let kver =
        if r.dry { "VERSION".to_string() } else { latest_kernel(&format!("{TARGET}/boot")).ok_or("Kein Kernel in /boot gefunden")? };
    let efi = format!("{TARGET}/boot/efi");
    r.run("mkdir", &["-p", &format!("{efi}/EFI/BOOT"), &format!("{efi}/loader/entries"), &format!("{efi}/nocta")], None)?;
    r.run("cp", &[&format!("{TARGET}/usr/lib/systemd/boot/efi/systemd-bootx64.efi"), &format!("{efi}/EFI/BOOT/BOOTX64.EFI")], None)?;
    r.run("cp", &[&format!("{TARGET}/boot/vmlinuz-{kver}"), &format!("{efi}/nocta/vmlinuz")], None)?;
    r.run("cp", &[&format!("{TARGET}/boot/initrd.img-{kver}"), &format!("{efi}/nocta/initrd.img")], None)?;
    r.write(&format!("{efi}/loader/loader.conf"), "default nocta.conf\ntimeout 2\nconsole-mode keep\n")?;
    r.write(&format!("{efi}/loader/entries/nocta.conf"), &loader_entry(&root_uuid, plan.serial_console))?;

    progress("bootloader", 97, "Hänge die Platte aus");
    r.run("sync", &[], None)?;
    if r.run("umount", &["-R", TARGET], None).is_err() {
        // Ein Prozess hält noch etwas unter /dev oder /sys offen: verzögert aushängen. Die Daten
        // sind nach sync geschrieben; das Btrfs selbst wird ausgehängt, sobald nichts mehr offen ist.
        r.run("umount", &["-R", "-l", TARGET], None)?;
    }
    progress("done", 100, "Installation abgeschlossen");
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
    let _ = r.run("umount", &["-R", TARGET], None);
    let _ = r.run("umount", &[TOP], None);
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
        assert!(loader_entry("R", false).contains("root=UUID=R rootfstype=btrfs rw quiet\n"));
        assert!(loader_entry("R", true).contains("console=ttyS0"));
        assert_eq!(strip_initial_session("[terminal]\nvt = 1\n[initial_session]\nuser = \"x\"\n"), "[terminal]\nvt = 1\n");
        let _ = std::fs::remove_dir_all(root);
    }
}
