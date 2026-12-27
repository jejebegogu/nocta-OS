//! Eingebauter Windows Installer (D-063) von Anfang bis Ende: Die Tests bauen eigene Pakete,
//! installieren, reparieren, aktualisieren und entfernen sie in einer Wegwerf-Umgebung.

use msi::{Column, Insert, Package, PackageType, Value};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

const PRODUCT: [&str; 2] = ["{11111111-2222-3333-4444-555555555501}", "{11111111-2222-3333-4444-555555555502}"];
/// Kategorie veröffentlichter Komponenten (Tabelle PublishComponent)
const CATEGORY: &str = "{6B1C7C5E-0A3B-4E0C-9E43-0D3C6E5A1B04}";
const UPGRADE: &str = "{6B1C7C5E-0A3B-4E0C-9E43-0D3C6E5A1B01}";

/// Cabinet mit einem ungepackten Ordner ([MS-CAB])
fn cabinet(files: &[(&str, &[u8])]) -> Vec<u8> {
    let data: Vec<u8> = files.iter().flat_map(|f| f.1.to_vec()).collect();
    let mut list = Vec::new();
    let mut offset = 0u32;
    for (name, d) in files {
        list.extend((d.len() as u32).to_le_bytes());
        list.extend(offset.to_le_bytes());
        list.extend([0; 2]); // Ordner 0
        list.extend([0x43, 0x50, 0, 0, 0x20, 0]); // 2020-02-03, Attribute
        list.extend(name.as_bytes());
        list.push(0);
        offset += d.len() as u32;
    }
    let mut b = b"MSCF".to_vec();
    b.resize(36, 0);
    b[16..20].copy_from_slice(&44u32.to_le_bytes());
    b[26] = 1;
    b[28..30].copy_from_slice(&(files.len() as u16).to_le_bytes());
    b.extend((44 + list.len() as u32).to_le_bytes());
    b.extend([1, 0, 0, 0]); // ein Block, ungepackt
    b.extend(list);
    b.extend([0; 4]);
    b.extend((data.len() as u16).to_le_bytes());
    b.extend((data.len() as u16).to_le_bytes());
    b.extend(data);
    b
}

/// Tabelle anlegen. Spalten: `*` Schlüssel, `#` Zahl; leere Felder sind NULL.
fn table(p: &mut Package<Cursor<Vec<u8>>>, name: &str, columns: &str, rows: &[&[&str]]) {
    let mut numeric = Vec::new();
    let columns = columns.split(' ').map(|c| {
        let mut b = Column::build(c.trim_end_matches(['*', '#']));
        b = if c.contains('*') { b.primary_key() } else { b.nullable() };
        numeric.push(c.contains('#'));
        if c.contains('#') {
            b.int32()
        } else {
            b.string(255)
        }
    });
    let columns: Vec<Column> = columns.collect();
    p.create_table(name, columns).unwrap();
    let rows = rows.iter().map(|r| {
        let value = |(v, n): (&&str, &bool)| match (*v, *n) {
            ("", _) => Value::Null,
            (v, true) => Value::Int(v.parse().unwrap()),
            (v, false) => Value::Str(v.to_string()),
        };
        r.iter().zip(&numeric).map(value).collect()
    });
    p.insert_rows(Insert::into(name).rows(rows.collect())).unwrap();
}

/// Paket mit zwei Dateien, Registry, Pfad, Verknüpfung und Ablösung älterer Versionen.
/// `STOPP=1` bricht nach dem Schreiben der Registry ab.
fn package(to: &Path, version: u32) {
    let mut p = Package::create(PackageType::Installer, Cursor::new(Vec::new())).unwrap();
    p.summary_info_mut().set_arch("x64");
    p.summary_info_mut().set_word_count(2);
    let (code, number) = (PRODUCT[version as usize - 1], format!("{version}.0.0"));
    table(
        &mut p,
        "Property",
        "Property* Value",
        &[
            &["ProductCode", code],
            &["ProductName", "Nocta Testprogramm"],
            &["ProductVersion", &number],
            &["ProductLanguage", "1031"],
            &["Manufacturer", "Nocta"],
            &["UpgradeCode", UPGRADE],
            &["ALLUSERS", "1"],
            &["SecureCustomProperties", "ALT;NEU"],
        ],
    );
    table(
        &mut p,
        "Directory",
        "Directory* Directory_Parent DefaultDir",
        &[
            &["TARGETDIR", "", "SourceDir"],
            &["ProgramFiles64Folder", "TARGETDIR", "."],
            &["ProgramMenuFolder", "TARGETDIR", "."],
            &["INSTALLDIR", "ProgramFiles64Folder", "NOCTAT~1|Nocta Test"],
            &["Zusatz", "INSTALLDIR", "Zusatz"],
        ],
    );
    let (a, b) = ("{6B1C7C5E-0A3B-4E0C-9E43-0D3C6E5A1B02}", "{6B1C7C5E-0A3B-4E0C-9E43-0D3C6E5A1B03}");
    table(
        &mut p,
        "Component",
        "Component* ComponentId Directory_ Attributes# Condition KeyPath",
        &[&["Programm", a, "INSTALLDIR", "256", "", "liesmich"], &["Extra", b, "Zusatz", "256", "", "mehr"]],
    );
    table(
        &mut p,
        "Feature",
        "Feature* Feature_Parent Title Description Display# Level# Directory_ Attributes#",
        &[&["Haupt", "", "", "", "1", "1", "", "0"], &["Extra", "", "", "", "2", "1", "", "0"]],
    );
    table(&mut p, "FeatureComponents", "Feature_* Component_*", &[&["Haupt", "Programm"], &["Extra", "Extra"]]);
    // Kategorie „Hilfe“: ein Text je Sprache, wie Office seine Sprachdateien veröffentlicht
    table(
        &mut p,
        "PublishComponent",
        "ComponentId* Qualifier* Component_* AppData Feature_",
        &[&[CATEGORY, "1031", "Programm", "Deutsch", "Haupt"], &[CATEGORY, "1033", "Extra", "", "Extra"]],
    );
    let text = format!("Version {version}\r\n");
    let size = text.len().to_string();
    table(
        &mut p,
        "File",
        "File* Component_ FileName FileSize# Version Language Attributes# Sequence#",
        &[
            &["liesmich", "Programm", "LIESMICH.TXT|Liesmich.txt", &size, "", "", "0", "1"],
            &["mehr", "Extra", "mehr.txt", "4", "", "", "0", "2"],
        ],
    );
    table(&mut p, "Media", "DiskId* LastSequence# DiskPrompt Cabinet VolumeLabel Source", &[&["1", "2", "", "#daten.cab", "", ""]]);
    table(
        &mut p,
        "Registry",
        "Registry* Root# Key Name Value Component_",
        &[
            &["r1", "2", "Software\\Nocta\\Test", "Ordner", "[INSTALLDIR]", "Programm"],
            &["r2", "2", "Software\\Nocta\\Test", "Zahl", "#42", "Programm"],
        ],
    );
    table(&mut p, "Environment", "Environment* Name Value Component_", &[&["pfad", "=-*PATH", "[~];[INSTALLDIR]", "Programm"]]);
    table(
        &mut p,
        "Shortcut",
        "Shortcut* Directory_ Name Component_ Target Arguments Description Hotkey# Icon_ IconIndex# ShowCmd# WkDir",
        &[&["s1", "ProgramMenuFolder", "Nocta Test", "Programm", "[#liesmich]", "", "", "", "", "", "", "INSTALLDIR"]],
    );
    table(
        &mut p,
        "Upgrade",
        "UpgradeCode* VersionMin* VersionMax* Language* Attributes# Remove ActionProperty",
        &[&[UPGRADE, "0.0.0", &number, "1031", "1", "", "ALT"], &[UPGRADE, &number, "9.0.0", "1031", "2", "", "NEU"]],
    );
    table(
        &mut p,
        "CustomAction",
        "Action* Type# Source Target",
        &[&["Halt", "19", "", "Absichtlicher Abbruch"], &["ZuAlt", "19", "", "Eine neuere Version ist schon installiert"]],
    );
    let sequence: Vec<[String; 3]> = [
        ("FindRelatedProducts", ""),
        ("ZuAlt", "NEU"),
        ("ValidateProductID", ""),
        ("CostInitialize", ""),
        ("FileCost", ""),
        ("CostFinalize", ""),
        ("InstallValidate", ""),
        ("RemoveExistingProducts", ""),
        ("InstallInitialize", ""),
        ("ProcessComponents", ""),
        ("UnpublishFeatures", ""),
        ("RemoveRegistryValues", ""),
        ("RemoveShortcuts", ""),
        ("RemoveEnvironmentStrings", ""),
        ("RemoveFiles", ""),
        ("InstallFiles", ""),
        ("CreateShortcuts", ""),
        ("WriteRegistryValues", ""),
        ("WriteEnvironmentStrings", ""),
        ("Halt", "STOPP=1"),
        ("RegisterUser", ""),
        ("RegisterProduct", ""),
        ("PublishFeatures", ""),
        ("PublishProduct", ""),
        ("InstallFinalize", ""),
    ]
    .iter()
    .enumerate()
    .map(|(i, (action, condition))| [action.to_string(), condition.to_string(), ((i + 1) * 100).to_string()])
    .collect();
    let rows: Vec<Vec<&str>> = sequence.iter().map(|r| r.iter().map(String::as_str).collect()).collect();
    let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    table(&mut p, "InstallExecuteSequence", "Action* Condition Sequence#", &rows);
    p.write_stream("daten.cab").unwrap().write_all(&cabinet(&[("liesmich", text.as_bytes()), ("mehr", b"mehr")])).unwrap();
    std::fs::write(to, p.into_inner().unwrap().into_inner()).unwrap();
}

struct Env {
    dir: PathBuf,
}
impl Env {
    fn new(name: &str) -> Env {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("msi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("c")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        package(&dir.join("eins.msi"), 1);
        package(&dir.join("zwei.msi"), 2);
        Env { dir }
    }
    fn run(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_nocta-run"))
            .args(args)
            .env("HOME", self.dir.join("home"))
            .env_remove("XDG_DATA_HOME")
            .env_remove("WAYLAND_DISPLAY")
            .env("LANG", "de_DE.UTF-8")
            .env("NOCTA_PE_DRIVE_C", self.dir.join("c"))
            .env("NOCTA_PE_REGISTRY", self.dir.join("reg"))
            .current_dir(&self.dir)
            .output()
            .unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
    }
    /// cmd zeigt den vollen Exitcode, den Linux auf 8 Bit kürzt
    fn cmd(&self, line: &str) -> String {
        self.run(&["--command", &format!("cmd.exe /v:on /c \"{line} & echo code=!errorlevel!\"")]).1
    }
    fn c(&self, path: &str) -> PathBuf {
        self.dir.join("c").join(path)
    }
    fn registry(&self) -> String {
        std::fs::read_to_string(self.dir.join("reg/hklm.json")).unwrap_or_default()
    }
}
impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn hex(s: &str) -> String {
    s.encode_utf16().flat_map(u16::to_le_bytes).map(|b| format!("{b:02x}")).collect()
}

const FILE: &str = "Program Files/Nocta Test/Liesmich.txt";
const EXTRA: &str = "Program Files/Nocta Test/Zusatz/mehr.txt";
const SHORTCUT: &str = "ProgramData/Microsoft/Windows/Start Menu/Programs/Nocta Test.lnk";

#[test]
fn install_repair_uninstall() {
    let e = Env::new("ablauf");
    let (code, out) = e.run(&["eins.msi", "/qn"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(e.c(FILE)).unwrap(), "Version 1\r\n");
    assert!(e.c(EXTRA).exists() && e.c(SHORTCUT).exists());
    let reg = e.registry();
    assert!(reg.contains(&hex("C:\\Program Files\\Nocta Test\\")) && reg.contains("2a000000"), "{reg}");
    let programs = e.run(&["--programs"]).1;
    assert!(programs.contains("Nocta Testprogramm") && programs.contains(PRODUCT[0]), "{programs}");
    // Der neue Eintrag im PATH gilt für das nächste Windows-Programm
    let path = e.run(&["--command", "cmd.exe /c echo %PATH%"]).1;
    assert!(path.trim_end().ends_with("C:\\Program Files\\Nocta Test\\"), "{path}");

    std::fs::remove_file(e.c(EXTRA)).unwrap();
    assert!(e.cmd(&format!("msiexec /fa {} /qn", PRODUCT[0])).contains("code=0"));
    assert!(e.c(EXTRA).exists());

    std::fs::write(e.c("Program Files/Nocta Test/eigenes.txt"), "bleibt").unwrap();
    assert!(e.cmd(&format!("msiexec /x {} /qn", PRODUCT[0])).contains("code=0"));
    assert!(!e.c(FILE).exists() && !e.c("Program Files/Nocta Test/Zusatz").exists() && !e.c(SHORTCUT).exists());
    // Fremde Dateien und die Ordner von Windows bleiben stehen
    assert!(e.c("Program Files/Nocta Test/eigenes.txt").exists() && e.c("Program Files").exists());
    let reg = e.registry();
    assert!(!reg.contains("Nocta\\\\Test") && !reg.contains(&hex("Nocta Test")), "{reg}");
    assert_eq!(e.run(&["--programs"]).1.trim(), "[]");
    assert!(e.cmd(&format!("msiexec /x {} /qn", PRODUCT[0])).contains("code=1605"));
    // ERROR_UNKNOWN_PRODUCT
}

#[test]
fn features_and_target_folder() {
    let e = Env::new("auswahl");
    let (code, out) = e.run(&["eins.msi", "/qn", "ADDLOCAL=Haupt", "INSTALLDIR=C:\\Eigener Ordner"]);
    assert_eq!(code, 0, "{out}");
    assert!(e.c("Eigener Ordner/Liesmich.txt").exists());
    assert!(!e.c("Eigener Ordner/Zusatz").exists() && !e.c("Program Files/Nocta Test").exists());
}

#[test]
fn failure_restores_everything() {
    let e = Env::new("abbruch");
    let out = e.cmd("msiexec /i eins.msi /qn STOPP=1");
    assert!(out.contains("code=1603") && out.contains("Absichtlicher Abbruch"), "{out}");
    assert!(!e.c("Program Files/Nocta Test").exists() && !e.c(SHORTCUT).exists());
    assert!(!e.registry().contains("Nocta\\\\Test"));
    assert_eq!(e.run(&["--programs"]).1.trim(), "[]");
}

#[test]
fn upgrade_replaces_older_version() {
    let e = Env::new("wechsel");
    assert_eq!(e.run(&["eins.msi", "/qn"]).0, 0);
    let (code, out) = e.run(&["zwei.msi", "/qn"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(e.c(FILE)).unwrap(), "Version 2\r\n");
    let programs = e.run(&["--programs"]).1;
    assert!(programs.contains(PRODUCT[1]) && !programs.contains(PRODUCT[0]), "{programs}");
    // Zurück zur älteren Version lehnt das Paket selbst ab
    let out = e.cmd("msiexec /i eins.msi /qn");
    assert!(out.contains("code=1603") && out.contains("neuere Version"), "{out}");
    assert_eq!(std::fs::read_to_string(e.c(FILE)).unwrap(), "Version 2\r\n");
}

/// Testprogramm in der Breite aus NOCTA_PE_TEST_ARCH; `None`: kein mingw da
fn build_api_program(to: &Path) -> Option<bool> {
    let wide = std::env::var("NOCTA_PE_TEST_ARCH").as_deref() != Ok("i686");
    let compiler = if wide { "x86_64-w64-mingw32-gcc" } else { "i686-w64-mingw32-gcc" };
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/pe/msiapi.c");
    let libs = ["-lmsi", "-lole32", "-loleaut32", "-lshell32", "-ladvapi32", "-luuid"];
    match Command::new(compiler).arg("-O2").arg("-o").arg(to).arg(src).args(libs).status() {
        Ok(s) if s.success() => Some(wide),
        Ok(s) => panic!("mingw-Build von msiapi fehlgeschlagen: {s}"),
        Err(_) if std::env::var("NOCTA_REQUIRE_MINGW").is_ok() => panic!("{compiler} fehlt"),
        Err(_) => {
            eprintln!("ÜBERSPRUNGEN: {compiler} nicht installiert");
            None
        }
    }
}

#[test]
fn msi_dll_and_msiexec_from_programs() {
    let e = Env::new("api");
    let Some(wide) = build_api_program(&e.dir.join("msiapi.exe")) else { return };
    let (code, out) = e.run(&["--strict", "msiapi.exe", "eins.msi"]);
    assert_eq!(code, 0, "{out}");
    let wow = format!("wow={} nt=1\n", !wide as u8);
    for want in [
        "oeffnen=0\nholen=0\nklein=234 laenge=18\nname=Nocta Testprogramm felder=1\nende=259\n",
        "datei=liesmich 11\ndatei=mehr 4\n",
        "installieren=0\n",
        "suche=0 {11111111-2222-3333-4444-555555555501}\nstand=5\nversion=1.0.0\ninhaber=1 1 00 klein=-3 1 fremd=-1\nkeins_mehr=259\n",
        "besitzer=0 {11111111-2222-3333-4444-555555555501} dann=259 fremd=1607 unsinn=87\n",
        "oberflaeche=1 1\n",
        "teil=0 1031 Deutsch\nteil=0 1033 \nteil=259\nkurz=234\n",
        "nutzen=3 -1\nliefern=0 Liesmich.txt\nfehlt=1611 1607\n",
        "entfernen=0\nunbekannt=1605\nkein_paket=1619\n",
        "admin=0 erhoeht=0 shell=0\nsid_gleich=1 kennt=1\n",
        "admin=1 erhoeht=1 shell=1\nsid_gleich=1 kennt=1\nexitcode=70000\n",
        wow.as_str(),
        "hku=0 hkcu=5\nstandard=0\n",
        "eigenschaften=0\nsetzen=0\nladen=0\nkennung=31 Nocta.Test\n",
    ] {
        assert!(out.replace("\r\n", "\n").contains(want), "fehlt {want:?} in:\n{out}");
    }
}

/// Installiert ein Programm aus einem Paket (D-181), gelten trotzdem die echten Systemordner: Was es nur in seinem
/// Ordner VFS gibt, fehlt dort und muss angelegt werden
#[test]
fn installing_from_a_packaged_program() {
    let e = Env::new("paket");
    let app = e.c("Program Files/Paket");
    let package = app.join("VFS/ProgramFilesX64/Nocta Test");
    for d in [&package, &app.join("Programm")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let exe = app.join("Programm/msiapi.exe");
    if build_api_program(&exe).is_none() {
        return;
    }
    let (code, out) = e.run(&[exe.to_str().unwrap(), "direkt", "eins.msi"]);
    assert!(code == 0 && out.contains("direkt=0"), "{out}");
    assert!(e.c(FILE).is_file(), "{out}");
    assert_eq!(std::fs::read_dir(&package).unwrap().count(), 0);
}
