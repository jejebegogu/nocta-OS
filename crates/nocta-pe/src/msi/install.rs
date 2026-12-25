//! Der Ablauf einer Installation oder Deinstallation: Tabelle InstallExecuteSequence.
//!
//! Quellen: Microsoft-Dokumentation „Windows Installer“ (Standard Actions, Database Tables,
//! Property Reference). Anders als Windows führt Nocta jede Aktion sofort aus, statt zwischen
//! InstallInitialize und InstallFinalize erst ein Skript zu schreiben; der Rückweg läuft über das
//! Journal (`journal.rs`).

use super::cab::Cabinet;
use super::db::{Db, Row, Val};
use super::expr::{self, Context};
use super::journal::{file_version, Journal};
use super::state::{self, holdings, normal_code, packed, reg_id, unix, version_number, EnvItem, Product, Published, RegItem};
use super::{Fail, Ui};
use crate::win::advapi32::{edit, sz};
use crate::win::{shell32, shelllink, sysinfo};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

pub const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_BINARY: u32 = 3;
const REG_DWORD: u32 = 4;
const REG_MULTI_SZ: u32 = 7;

/// INSTALLSTATE
const ABSENT: i32 = 2;
const LOCAL: i32 = 3;

pub const ENV_MACHINE: &str = "System\\CurrentControlSet\\Control\\Session Manager\\Environment";
pub const ENV_USER: &str = "Environment";

/// Protokoll (`/l`): UTF-16 mit Kennung, wie Windows es schreibt
#[derive(Default)]
pub struct Log(Option<std::fs::File>);

impl Log {
    pub fn open(path: &Path, append: bool) -> std::io::Result<Log> {
        let mut f = std::fs::File::options().create(true).write(true).append(append).truncate(!append).open(path)?;
        if f.metadata()?.len() == 0 {
            f.write_all(&[0xFF, 0xFE])?;
        }
        Ok(Log(Some(f)))
    }
    pub fn line(&mut self, s: &str) {
        if std::env::var_os("NOCTA_PE_TRACE").is_some() {
            eprintln!("msiexec: {s}");
        }
        if let Some(f) = &mut self.0 {
            let b: Vec<u8> = s.encode_utf16().chain([13, 10]).flat_map(|c| c.to_le_bytes()).collect();
            let _ = f.write_all(&b);
        }
    }
}

/// Von allen beteiligten Produkten geteilt: bei einem Upgrade läuft die Entfernung des
/// Vorgängers mitten in der Installation des neuen
#[derive(Default)]
pub struct Shared {
    pub log: Log,
    pub journal: Journal,
    /// Was die äußere Installation schon geschrieben hat; die innere Entfernung lässt es stehen
    pub held: HashSet<String>,
    pub reboot: bool,
}

/// Aktion, die erst am Ende (commit) oder beim Zurücknehmen (rollback) läuft
struct Later {
    action: String,
    data: String,
}

struct Comp {
    guid: String,
    dir: String,
    /// Zustand vorher und gewünschter Zustand
    old: i32,
    new: i32,
    attrs: i32,
    key_path: Option<String>,
}

pub struct Engine {
    pub db: Arc<Db>,
    pub package: PathBuf,
    pub props: BTreeMap<String, String>,
    pub ui: Ui,
    pub shared: Rc<RefCell<Shared>>,
    /// Vorhandene Installation desselben Produkts
    installed: Option<Product>,
    /// Was diese Installation anlegt
    product: Product,
    features: BTreeMap<String, (i32, i32)>,
    comps: BTreeMap<String, Comp>,
    commit: Vec<Later>,
    rollback: Vec<Later>,
    removing: bool,
    costed: bool,
    finished: bool,
}

type Step = Result<(), Fail>;

impl Context for Engine {
    fn property(&self, name: &str) -> String {
        self.props.get(name).cloned().unwrap_or_default()
    }
    fn env(&self, name: &str) -> String {
        sysinfo::windows_env(name).or_else(|| std::env::var(name).ok()).unwrap_or_default()
    }
    fn state(&self, kind: char, name: &str) -> Option<i32> {
        const UNKNOWN: i32 = -1;
        Some(match kind {
            '&' => self.features.get(name).map_or(UNKNOWN, |f| if f.0 == f.1 { UNKNOWN } else { f.1 }),
            '!' => self.features.get(name).map_or(UNKNOWN, |f| f.0),
            '$' => self.comps.get(name).map_or(UNKNOWN, |c| if c.old == c.new { UNKNOWN } else { c.new }),
            _ => self.comps.get(name).map_or(UNKNOWN, |c| c.old),
        })
    }
    fn file_path(&self, key: &str) -> Option<String> {
        let f = self.db.find("File", "File", key)?;
        Some(self.dir_of(&f.s("Component_"))? + long_name(&f.s("FileName")))
    }
    fn component_dir(&self, key: &str) -> Option<String> {
        self.dir_of(key)
    }
}

/// „KURZ~1|Langer Name“ → „Langer Name“
fn long_name(s: &str) -> &str {
    s.rsplit('|').next().unwrap_or(s)
}

fn with_slash(p: &str) -> String {
    let p = p.replace('/', "\\");
    if p.ends_with('\\') {
        p
    } else {
        p + "\\"
    }
}

impl Engine {
    pub fn new(package: &Path, props: Vec<(String, String)>, ui: Ui, shared: Rc<RefCell<Shared>>) -> Result<Engine, Fail> {
        let db = Db::open(package).map_err(|e| {
            Fail::new(
                if package.exists() { 1620 } else { 1619 },
                nocta_i18n::tf!("{}: Paket nicht lesbar: {e}", "{}: package cannot be read: {e}", package.display()),
            )
        })?;
        let mut e = Engine {
            db: Arc::new(db),
            package: package.to_path_buf(),
            props: BTreeMap::new(),
            ui,
            shared,
            installed: None,
            product: Product::default(),
            features: BTreeMap::new(),
            comps: BTreeMap::new(),
            commit: vec![],
            rollback: vec![],
            removing: false,
            costed: false,
            finished: false,
        };
        let arch = e.db.summary.arch.to_lowercase();
        if arch.contains("arm") || arch == "intel64" {
            return Err(Fail::new(
                1633,
                nocta_i18n::tf!(
                    "Das Paket ist für eine andere Prozessorart ({}) gebaut.",
                    "The package is built for a different type of processor ({}).",
                    e.db.summary.arch
                ),
            ));
        }
        e.set_properties(props)?;
        Ok(e)
    }

    pub fn log(&self, s: &str) {
        self.shared.borrow_mut().log.line(s);
    }
    pub fn name(&self) -> String {
        self.property("ProductName")
    }

    // ---- Eigenschaften ----------------------------------------------------------------------

    fn set_properties(&mut self, given: Vec<(String, String)>) -> Step {
        let db = self.db.clone();
        let mut set = |k: &str, v: String| {
            self.props.insert(k.to_string(), v);
        };
        for r in db.rows("Property") {
            set(&r.s("Property"), r.s("Value"));
        }
        for (k, v) in &given {
            set(k, v.clone());
        }
        let code = normal_code(&self.property("ProductCode")).ok_or_else(|| {
            Fail::new(
                1620,
                nocta_i18n::pick("Das Paket hat keinen gültigen Produktcode.", "The package has no valid product code.").to_string(),
            )
        })?;
        self.props.insert("ProductCode".into(), code.clone());
        self.installed = Product::load(&code);
        // Zu einer Entfernung oder Reparatur gehören die Ordner von damals
        if let Some(p) = &self.installed {
            for (k, v) in &p.props {
                if !given.iter().any(|g| g.0 == *k) {
                    self.props.insert(k.clone(), v.clone());
                }
            }
        }

        // Für wen: ALLUSERS=1 alle, leer nur dieser Benutzer, 2 je nach MSIINSTALLPERUSER
        let machine = match &self.installed {
            Some(p) => p.machine,
            None => match self.property("ALLUSERS").as_str() {
                "" => false,
                "2" => self.property("MSIINSTALLPERUSER") != "1",
                _ => true,
            },
        };
        self.props.insert("ALLUSERS".into(), if machine { "1".into() } else { String::new() });
        self.product = Product {
            upgrade: normal_code(&self.property("UpgradeCode")).unwrap_or_default(),
            package_code: self.db.summary.package_code.clone(),
            name: self.name(),
            version: self.property("ProductVersion"),
            language: self.property("ProductLanguage"),
            publisher: self.property("Manufacturer"),
            machine,
            code,
            ..Default::default()
        };

        let x64 = self.db.summary.arch.eq_ignore_ascii_case("x64");
        let folder = |id: u32| with_slash(&shell32::csidl_path(id).unwrap_or_default());
        let local = folder(0x1C);
        let programs = |machine_dir: u32| if machine { folder(machine_dir) } else { format!("{local}Programs\\") };
        let common = |own: u32, all: u32| folder(if machine { all } else { own });
        let package_dir = crate::win::paths::to_windows(self.package.parent().unwrap_or(Path::new("/")));
        let (y, mo, d, h, mi, s) = now();
        let mut set = |k: &str, v: String| {
            self.props.insert(k.to_string(), v);
        };
        for (k, v) in [
            ("ProgramFiles64Folder", programs(0x26)),
            ("ProgramFilesFolder", programs(0x2A)),
            ("CommonFiles64Folder", if machine { folder(0x2B) } else { format!("{local}Programs\\Common\\") }),
            ("CommonFilesFolder", if machine { folder(0x2C) } else { format!("{local}Programs\\Common\\") }),
            ("System64Folder", folder(0x25)),
            ("SystemFolder", folder(0x29)),
            ("System16Folder", "C:\\Windows\\System\\".into()),
            ("WindowsFolder", folder(0x24)),
            ("WindowsVolume", "C:\\".into()),
            ("FontsFolder", folder(0x14)),
            ("AppDataFolder", folder(0x1A)),
            ("LocalAppDataFolder", local.clone()),
            ("CommonAppDataFolder", folder(0x23)),
            ("PersonalFolder", folder(0x05)),
            ("MyPicturesFolder", folder(0x27)),
            ("FavoritesFolder", folder(0x06)),
            ("SendToFolder", folder(0x09)),
            ("TemplateFolder", common(0x15, 0x2D)),
            ("DesktopFolder", common(0x00, 0x19)),
            ("StartMenuFolder", common(0x0B, 0x16)),
            ("ProgramMenuFolder", common(0x02, 0x17)),
            ("StartupFolder", common(0x07, 0x18)),
            ("AdminToolsFolder", common(0x30, 0x2F)),
            ("TempFolder", with_slash(&sysinfo::temp_dir())),
            // Windows Installer meldet Programmen ab Windows 8.1 fest diese Version
            ("VersionNT", "603".into()),
            ("VersionNT64", "603".into()),
            ("WindowsBuild", "9600".into()),
            ("ServicePackLevel", "0".into()),
            ("MsiNTProductType", "1".into()),
            ("VersionMsi", "5.00".into()),
            ("Intel", "6".into()),
            ("AdminUser", "1".into()),
            ("Privileged", "1".into()),
            ("LogonUser", sysinfo::user_name()),
            ("ComputerName", sysinfo::windows_env("COMPUTERNAME").unwrap_or_default()),
            ("SystemLanguageID", sysinfo::lang_id().to_string()),
            ("UserLanguageID", sysinfo::lang_id().to_string()),
            ("ShellAdvtSupport", "1".into()),
            ("OLEAdvtSupport", "1".into()),
            ("PhysicalMemory", physical_memory().to_string()),
            ("Date", format!("{mo}/{d}/{y}")),
            ("Time", format!("{h}:{mi:02}:{s:02}")),
            ("UILevel", self.ui.level().to_string()),
            ("DATABASE", crate::win::paths::to_windows(&self.package)),
            ("OriginalDatabase", crate::win::paths::to_windows(&self.package)),
            ("SOURCEDIR", with_slash(&package_dir)),
            ("SourceDir", with_slash(&package_dir)),
        ] {
            set(k, v);
        }
        if x64 {
            set("Msix64", "6".into());
        }
        for (k, v) in [("USERNAME", sysinfo::user_name()), ("ROOTDRIVE", "C:\\".into()), ("INSTALLLEVEL", "1".into())] {
            if !given.iter().any(|g| g.0 == k) && self.property(k).is_empty() {
                self.props.insert(k.into(), v);
            }
        }
        if self.installed.is_some() {
            let now = format!("{:02}:{:02}:{:02}", h, mi, s);
            self.props.insert("Installed".into(), now);
        }
        Ok(())
    }

    // ---- Ordner, Features, Komponenten --------------------------------------------------------

    /// Zielordner (mit Backslash am Ende). Eine gleichnamige Eigenschaft gewinnt.
    fn directory(&self, id: &str, depth: u32) -> String {
        if let Some(v) = self.props.get(id).filter(|v| !v.is_empty()) {
            return with_slash(v);
        }
        let Some(r) = self.db.find("Directory", "Directory", id).filter(|_| depth < 200) else {
            return self.property("ROOTDRIVE");
        };
        match r.opt("Directory_Parent").filter(|p| p != id) {
            None => with_slash(&self.property("ROOTDRIVE")),
            Some(parent) => {
                let base = self.directory(&parent, depth + 1);
                // „Ziel:Quelle“, je „kurz|lang“; „.“ meint den Elternordner
                let def = r.s("DefaultDir");
                match long_name(def.split(':').next().unwrap_or("")) {
                    "." | "" => base,
                    name => format!("{base}{name}\\"),
                }
            }
        }
    }

    fn dir_of(&self, component: &str) -> Option<String> {
        if let Some(c) = self.comps.get(component) {
            return Some(c.dir.clone());
        }
        let r = self.db.find("Component", "Component", component)?;
        Some(self.directory(&r.s("Directory_"), 0))
    }

    /// Quellordner für nicht gepackte Dateien
    fn source_dir(&self, id: &str, depth: u32) -> String {
        let root = self.property("SOURCEDIR");
        let Some(r) = self.db.find("Directory", "Directory", id).filter(|_| depth < 200) else { return root };
        match r.opt("Directory_Parent").filter(|p| p != id) {
            None => root,
            Some(parent) => {
                let base = self.source_dir(&parent, depth + 1);
                let def = r.s("DefaultDir");
                match long_name(def.rsplit(':').next().unwrap_or("")) {
                    "." | "" => base,
                    name => format!("{base}{name}\\"),
                }
            }
        }
    }

    /// CostFinalize: Ordner festlegen, Features und Komponenten auswählen
    fn cost_finalize(&mut self) -> Step {
        let db = self.db.clone();
        let ids: Vec<String> = db.rows("Directory").map(|r| r.s("Directory")).collect();
        let resolved: Vec<(String, String)> = ids.iter().map(|id| (id.clone(), self.directory(id, 0))).collect();
        self.props.extend(resolved);
        self.select_features()?;

        let mut wanted: HashMap<String, (i32, i32)> = HashMap::new();
        for r in db.rows("FeatureComponents") {
            let Some(f) = self.features.get(&r.s("Feature_")) else { continue };
            let e = wanted.entry(r.s("Component_")).or_insert((ABSENT, ABSENT));
            *e = (e.0.max(f.0), e.1.max(f.1));
        }
        let mut comps = BTreeMap::new();
        for r in db.rows("Component") {
            let id = r.s("Component");
            let (old, mut new) = wanted.get(&id).copied().unwrap_or((ABSENT, ABSENT));
            if new == LOCAL && old != LOCAL && !self.condition(&r.s("Condition"))? {
                new = ABSENT;
            }
            comps.insert(
                id,
                Comp {
                    guid: r.s("ComponentId").to_uppercase(),
                    dir: self.directory(&r.s("Directory_"), 0),
                    old,
                    new,
                    attrs: r.i("Attributes"),
                    key_path: r.opt("KeyPath"),
                },
            );
        }
        self.comps = comps;
        self.costed = true;
        Ok(())
    }

    fn select_features(&mut self) -> Step {
        let db = self.db.clone();
        let mut level: BTreeMap<String, i32> = db.rows("Feature").map(|r| (r.s("Feature"), r.i("Level"))).collect();
        for r in db.rows("Condition") {
            if self.condition(&r.s("Condition"))? {
                level.insert(r.s("Feature_"), r.i("Level"));
            }
        }
        let limit = self.property("INSTALLLEVEL").trim().parse::<i32>().unwrap_or(1).max(1);
        let list = |p: String| -> Vec<String> { p.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect() };
        let add: Vec<String> = ["ADDLOCAL", "ADDDEFAULT", "ADDSOURCE", "ADVERTISE"].iter().flat_map(|p| list(self.property(p))).collect();
        let remove = list(self.property("REMOVE"));
        self.removing = remove.iter().any(|r| r == "ALL");
        let reinstall = !self.property("REINSTALL").is_empty();
        let parent: HashMap<String, String> =
            db.rows("Feature").filter_map(|r| Some((r.s("Feature"), r.opt("Feature_Parent")?))).filter(|(f, p)| f != p).collect();
        let follows: HashSet<String> = db.rows("Feature").filter(|r| r.i("Attributes") & 2 != 0).map(|r| r.s("Feature")).collect();
        let ancestors = |f: &str| {
            let mut v = Vec::new();
            let mut at = f;
            while let Some(p) = parent.get(at).filter(|_| v.len() < 64) {
                v.push(p.clone());
                at = p;
            }
            v
        };
        let mut on: HashSet<String> = HashSet::new();
        for (f, l) in &level {
            let chosen = if !add.is_empty() {
                add.iter().any(|a| a == "ALL" || a == f)
            } else if let Some(p) = &self.installed {
                p.features.get(f) == Some(&LOCAL)
            } else {
                *l <= limit
            };
            if chosen && *l > 0 {
                on.insert(f.clone());
                on.extend(ancestors(f));
            }
        }
        // Zusätzlich gewählte Features einer vorhandenen Installation kommen dazu
        if let Some(p) = &self.installed {
            on.extend(p.features.iter().filter(|(_, s)| **s == LOCAL).map(|(f, _)| f.clone()));
        }
        for f in level.keys() {
            let up = ancestors(f);
            // Kinder ohne gewählten Elternteil entfallen, „folgt dem Elternteil“ zieht mit
            if follows.contains(f) && up.first().is_some_and(|p| on.contains(p)) && level[f] > 0 {
                on.insert(f.clone());
            }
            if up.iter().any(|p| !on.contains(p)) || remove.iter().any(|r| r == "ALL" || r == f || up.contains(r)) {
                on.remove(f);
            }
        }
        self.features = level
            .keys()
            .map(|f| {
                let old = self.installed.as_ref().and_then(|p| p.features.get(f).copied()).unwrap_or(ABSENT);
                // Bei einer Reparatur wird alles Vorhandene neu geschrieben
                let old = if reinstall && !self.removing { ABSENT } else { old };
                (f.clone(), (old, if on.contains(f) { LOCAL } else { ABSENT }))
            })
            .collect();
        Ok(())
    }

    fn condition(&self, text: &str) -> Result<bool, Fail> {
        expr::condition(text, self).ok_or_else(|| {
            Fail::new(
                1603,
                nocta_i18n::tf!("Das Paket enthält eine fehlerhafte Bedingung: {text}", "The package contains a faulty condition: {text}"),
            )
        })
    }
    pub fn format(&self, s: &str) -> String {
        expr::format(s, self)
    }
    fn selected(&self, component: &str) -> bool {
        self.comps.get(component).is_some_and(|c| c.new == LOCAL && c.old != LOCAL)
    }
    /// Dauerhafte Komponenten bleiben beim Entfernen stehen und werden deshalb nicht vermerkt
    fn permanent(&self, component: &str) -> bool {
        self.comps.get(component).is_some_and(|c| c.attrs & 0x10 != 0)
    }

    // ---- Ablauf -------------------------------------------------------------------------------

    /// Ganze Ausführungsfolge. Bei einem Fehler wird alles zurückgenommen.
    pub fn execute(&mut self) -> Step {
        let r = self.sequence("InstallExecuteSequence");
        if let Err(f) = &r {
            self.log(&format!("Fehler {}: {}", f.code, f.text));
            for l in std::mem::take(&mut self.rollback).into_iter().rev() {
                let _ = self.custom_action(&l.action, Some(l.data));
            }
        }
        r
    }

    fn sequence(&mut self, table: &str) -> Step {
        let db = self.db.clone();
        let mut steps: Vec<(i32, String, String)> =
            db.rows(table).filter(|r| r.i("Sequence") > 0).map(|r| (r.i("Sequence"), r.s("Action"), r.s("Condition"))).collect();
        steps.sort();
        for (_, action, cond) in steps {
            if !self.condition(&cond)? {
                self.log(&format!("Aktion übersprungen: {action} (Bedingung {cond})"));
                continue;
            }
            self.log(&format!("Aktion: {action}"));
            if !self.action(&action)? {
                break;
            }
        }
        // Pakete ohne eigenes InstallFinalize (selten) schließen hier ab
        if !self.finished {
            self.finalize()?;
        }
        Ok(())
    }

    /// Eine Aktion ausführen; `false`: die restliche Folge entfällt (ohne Fehler)
    pub fn action(&mut self, name: &str) -> Result<bool, Fail> {
        match name {
            "FindRelatedProducts" => self.find_related(),
            "AppSearch" => self.app_search(),
            "LaunchConditions" => self.launch_conditions()?,
            "CostFinalize" => self.cost_finalize()?,
            "MigrateFeatureStates" => self.migrate_features(),
            "RemoveExistingProducts" => self.remove_existing()?,
            "InstallFiles" => self.install_files()?,
            "RemoveFiles" => self.remove_files()?,
            "CreateFolders" => self.create_folders()?,
            "RemoveFolders" => self.remove_folders(),
            "DuplicateFiles" => self.duplicate_files()?,
            "WriteRegistryValues" => self.write_registry()?,
            "RemoveRegistryValues" => self.remove_registry()?,
            "RegisterClassInfo" | "RegisterExtensionInfo" | "RegisterProgIdInfo" | "RegisterMIMEInfo" => self.advertise(name)?,
            "CreateShortcuts" => self.create_shortcuts()?,
            "WriteEnvironmentStrings" => self.write_environment()?,
            "RemoveEnvironmentStrings" => self.remove_environment()?,
            "WriteIniValues" => self.write_ini()?,
            "RegisterFonts" => self.register_fonts()?,
            "SelfRegModules" => self.self_register("")?,
            "SelfUnregModules" => self.self_register("/u ")?,
            "RegisterProduct" => self.register_product()?,
            "InstallFinalize" => self.finalize()?,
            "ScheduleReboot" | "ForceReboot" => self.shared.borrow_mut().reboot = true,
            "InstallServices" | "StartServices" | "InstallODBC" | "MsiPublishAssemblies" | "MoveFiles" | "BindImage" | "PatchFiles" => {
                self.not_supported(name)
            }
            // Vormerkungen, Kostenrechnung und Abmeldungen, die die Liste des Produkts miterledigt
            "CostInitialize"
            | "FileCost"
            | "ValidateProductID"
            | "InstallValidate"
            | "InstallInitialize"
            | "ProcessComponents"
            | "UnpublishFeatures"
            | "PublishFeatures"
            | "PublishProduct"
            | "PublishComponents"
            | "UnpublishComponents"
            | "RegisterUser"
            | "RemoveShortcuts"
            | "RemoveIniValues"
            | "RemoveDuplicateFiles"
            | "UnregisterClassInfo"
            | "UnregisterExtensionInfo"
            | "UnregisterProgIdInfo"
            | "UnregisterMIMEInfo"
            | "UnregisterFonts"
            | "RegisterComPlus"
            | "UnregisterComPlus"
            | "RegisterTypeLibraries"
            | "UnregisterTypeLibraries"
            | "StopServices"
            | "DeleteServices"
            | "RemoveODBC"
            | "SetODBCFolders"
            | "MsiUnpublishAssemblies"
            | "MsiConfigureServices"
            | "InstallExecute"
            | "InstallExecuteAgain"
            | "InstallAdminPackage"
            | "ResolveSource"
            | "IsolateComponents"
            | "AllocateRegistrySpace"
            | "InstallSFPCatalogFile"
            | "CCPSearch"
            | "RMCCPSearch"
            | "DisableRollback"
            | "ExecuteAction" => {}
            _ => return self.custom_action(name, None),
        }
        Ok(true)
    }

    /// Was Nocta nicht kann, steht im Protokoll und auf stderr, sofern das Paket es wirklich nutzt
    fn not_supported(&mut self, action: &str) {
        let (table, what) = match action {
            "InstallServices" => ("ServiceInstall", "Windows-Dienste werden nicht eingerichtet"),
            "InstallODBC" => ("ODBCDriver", "ODBC-Treiber werden nicht eingerichtet"),
            "MsiPublishAssemblies" => ("MsiAssembly", ".NET-Assemblys werden nicht registriert"),
            "MoveFiles" => ("MoveFile", "vorhandene Dateien werden nicht verschoben"),
            "PatchFiles" => ("Patch", "Patches werden nicht angewendet"),
            _ => return,
        };
        let used = self.db.rows(table).any(|r| r.opt("Component_").is_none_or(|c| self.selected(&c)));
        if used {
            let text = format!("{action}: {what} (KI-PE-039)");
            self.log(&text);
            eprintln!("msiexec (nocta-pe): {text}");
        }
    }

    // ---- Suche --------------------------------------------------------------------------------

    /// Passende Vorgänger zu einer Zeile der Tabelle Upgrade
    fn related(&self, r: &Row) -> Vec<String> {
        let code = r.s("UpgradeCode").to_uppercase();
        let attrs = r.i("Attributes");
        let langs: Vec<String> = r.s("Language").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let hit = |p: &Product| {
            let v = version_number(&p.version);
            let min = r.opt("VersionMin").map(|m| version_number(&m));
            let max = r.opt("VersionMax").map(|m| version_number(&m));
            p.upgrade == code
                && p.code != self.product.code
                // Benutzer- und Maschineninstallationen sehen sich nicht
                && p.machine == self.product.machine
                && min.is_none_or(|m| if attrs & 0x100 != 0 { v >= m } else { v > m })
                && max.is_none_or(|m| if attrs & 0x200 != 0 { v <= m } else { v < m })
                && (langs.is_empty() || langs.contains(&p.language) != (attrs & 0x400 != 0))
        };
        Product::all().iter().filter(|p| hit(p)).map(|p| p.code.clone()).collect()
    }

    fn find_related(&mut self) {
        // Gilt nur für neue Installationen
        if self.installed.is_some() {
            return;
        }
        let db = self.db.clone();
        for r in db.rows("Upgrade") {
            let found = self.related(&r);
            if !found.is_empty() {
                let prop = r.s("ActionProperty");
                self.log(&format!("{prop} = {}", found.join(";")));
                self.props.insert(prop, found.join(";"));
            }
        }
    }

    fn migrate_features(&mut self) {
        let db = self.db.clone();
        let codes: Vec<String> = db.rows("Upgrade").filter(|r| r.i("Attributes") & 1 != 0).flat_map(|r| self.related(&r)).collect();
        if self.installed.is_some() || !self.property("ADDLOCAL").is_empty() {
            return;
        }
        for old in codes.iter().filter_map(|c| Product::load(c)) {
            for (f, s) in old.features {
                if let Some(e) = self.features.get_mut(&f) {
                    e.1 = s;
                }
            }
        }
        let wanted: Vec<(String, i32)> =
            db.rows("FeatureComponents").filter_map(|r| Some((r.s("Component_"), self.features.get(&r.s("Feature_"))?.1))).collect();
        let mut best: HashMap<String, i32> = HashMap::new();
        for (c, s) in wanted {
            let e = best.entry(c).or_insert(ABSENT);
            *e = (*e).max(s);
        }
        for r in db.rows("Component") {
            let on = best.get(&r.s("Component")) == Some(&LOCAL) && self.condition(&r.s("Condition")).unwrap_or(false);
            if let Some(c) = self.comps.get_mut(&r.s("Component")) {
                c.new = if on { LOCAL } else { ABSENT };
            }
        }
    }

    fn app_search(&mut self) {
        let db = self.db.clone();
        for r in db.rows("AppSearch") {
            let sig = r.s("Signature_");
            if let Some(v) = self.search(&sig, 0).filter(|v| !v.is_empty()) {
                let prop = r.s("Property");
                self.log(&format!("{prop} = {v}"));
                self.props.insert(prop, v);
            }
        }
    }

    fn search(&self, sig: &str, depth: u32) -> Option<String> {
        if depth > 16 {
            return None;
        }
        let file = self.db.find("Signature", "Signature", sig).map(|r| long_name(&r.s("FileName")).to_string());
        let file_in = |dir: &str| -> Option<String> {
            match &file {
                None => unix(dir).filter(|p| p.is_dir()).map(|_| with_slash(dir)),
                Some(f) => {
                    let p = with_slash(dir) + f;
                    unix(&p).filter(|u| u.is_file()).map(|_| p)
                }
            }
        };
        if let Some(r) = self.db.find("RegLocator", "Signature_", sig) {
            let (machine, prefix) = self.reg_root(r.i("Root"));
            let key = format!("{prefix}{}", self.format(&r.s("Key")));
            let name = self.format(&r.s("Name"));
            let (t, d) = edit(|e| e.get(machine, &key, &name)).ok().flatten()?;
            let text = reg_text(t, &d);
            return match r.opt_i("Type").unwrap_or(1) & 0xF {
                2 => Some(text),
                // Ordner bzw. Datei, auf die der Wert zeigt
                kind => {
                    let path = sysinfo::expand_env(text.trim_start_matches("#%").trim_matches('"'));
                    match kind {
                        0 => file_in(path.trim_end_matches('\\')),
                        _ => file_in(&path).or_else(|| file_in(path.rsplit_once('\\')?.0)),
                    }
                }
            };
        }
        if let Some(r) = self.db.find("CompLocator", "Signature_", sig) {
            let guid = r.s("ComponentId").to_uppercase();
            let path = Product::all().iter().find_map(|p| p.components.get(&guid).cloned())?;
            return if r.opt_i("Type").unwrap_or(1) & 1 == 0 { file_in(path.rsplit_once('\\')?.0) } else { Some(path) };
        }
        if let Some(r) = self.db.find("IniLocator", "Signature_", sig) {
            let ini = sysinfo::Ini::parse(&read_text(&unix(&format!("C:\\Windows\\{}", long_name(&r.s("FileName"))))?)?);
            let v = ini.get(&r.s("Section"), &r.s("Key"))?.to_string();
            let v = match r.i("Field") {
                0 => v,
                n => v.split(',').nth(n as usize - 1)?.trim().to_string(),
            };
            return if r.opt_i("Type").unwrap_or(1) & 0xF == 2 { Some(v) } else { file_in(&v) };
        }
        let r = self.db.find("DrLocator", "Signature_", sig)?;
        let base = match r.opt("Parent") {
            Some(p) => with_slash(&self.search(&p, depth + 1)?),
            None => String::new(),
        };
        let dir = base + &self.format(&r.s("Path"));
        search_down(&dir, r.i("Depth"), &file_in)
    }

    fn launch_conditions(&mut self) -> Step {
        let db = self.db.clone();
        for r in db.rows("LaunchCondition") {
            if !self.condition(&r.s("Condition"))? {
                return Err(Fail::new(1603, self.format(&r.s("Description"))));
            }
        }
        Ok(())
    }

    // ---- Eigene Aktionen (Tabelle CustomAction) -----------------------------------------------

    /// `data`: CustomActionData einer aufgeschobenen Aktion, die jetzt laufen soll
    fn custom_action(&mut self, name: &str, data: Option<String>) -> Result<bool, Fail> {
        let db = self.db.clone();
        let Some(r) = db.find("CustomAction", "Action", name) else {
            // Dialoge stehen in derselben Folge; Nocta zeigt sie nicht
            self.log(&format!("{name}: keine auszuführende Aktion"));
            return Ok(true);
        };
        let kind = r.i("Type");
        let in_script = kind & 0x400 != 0;
        if in_script && data.is_none() {
            // Aufgeschoben: Werte sehen sie nur über die Eigenschaft mit ihrem Namen
            let later = Later { action: name.to_string(), data: self.property(name) };
            if kind & 0x100 != 0 {
                self.rollback.push(later);
                return Ok(true);
            }
            if kind & 0x200 != 0 {
                self.commit.push(later);
                return Ok(true);
            }
            return self.custom_action(name, Some(later.data));
        }
        let ignore = kind & 0x40 != 0;
        let (source, target) = (r.s("Source"), r.s("Target"));
        let outcome = match kind & 0x3F {
            51 => {
                let v = self.format(&target);
                self.set_property(&source, v);
                Ok(0)
            }
            35 => {
                let v = with_slash(&self.format(&target));
                self.set_directory(&source, v);
                Ok(0)
            }
            19 => {
                let text = self.format(&target);
                // Eine Zahl verweist auf die Tabelle Error
                let text = db.find("Error", "Error", &text).map(|e| e.s("Message")).unwrap_or(text);
                return Err(Fail::new(1603, text));
            }
            t @ (1 | 17) => self.dll_action(name, t == 17, &source, &target, data),
            t @ (2 | 18 | 34 | 50) => self.exe_action(t, &source, &target, kind),
            t => Err(nocta_i18n::tf!(
                "Skripte und verschachtelte Installationen (Typ {t}) werden nicht unterstützt (KI-PE-039)",
                "Scripts and nested installations (type {t}) are not supported (KI-PE-039)"
            )),
        };
        match outcome {
            Ok(0) => Ok(true),
            // ERROR_NO_MORE_ITEMS: Rest der Folge überspringen, kein Fehler
            Ok(259) => Ok(false),
            Ok(1602) if !ignore => {
                Err(Fail::new(1602, nocta_i18n::pick("Die Installation wurde abgebrochen.", "The installation was canceled.").into()))
            }
            Ok(c) if ignore => {
                self.log(&format!("{name}: Rückgabewert {c} wird laut Paket ignoriert"));
                Ok(true)
            }
            Ok(c) => Err(Fail::new(
                1603,
                nocta_i18n::tf!(
                    "Der Installationsschritt „{name}“ ist fehlgeschlagen (Rückgabewert {c}).",
                    "The installation step “{name}” failed (exit code {c})."
                ),
            )),
            Err(e) if ignore => {
                self.log(&format!("{name}: {e}; laut Paket kein Abbruch"));
                Ok(true)
            }
            Err(e) => Err(Fail::new(1603, nocta_i18n::tf!("Installationsschritt „{name}“: {e}", "Installation step “{name}”: {e}"))),
        }
    }

    pub fn set_property(&mut self, name: &str, value: String) {
        self.log(&format!("Eigenschaft {name} = {value}"));
        if self.costed && self.db.find("Directory", "Directory", name).is_some() {
            return self.set_directory(name, with_slash(&value));
        }
        if value.is_empty() {
            self.props.remove(name);
        } else {
            self.props.insert(name.to_string(), value);
        }
    }

    /// Ordner nach CostFinalize ändern: alles darunter zieht mit
    fn set_directory(&mut self, id: &str, new: String) {
        let old = self.property(id);
        self.props.insert(id.to_string(), new.clone());
        if !self.costed || old.is_empty() {
            return;
        }
        let db = self.db.clone();
        let mut below: HashSet<String> = [id.to_string()].into();
        loop {
            let more: Vec<String> = db
                .rows("Directory")
                .filter(|r| r.opt("Directory_Parent").is_some_and(|p| below.contains(&p)) && !below.contains(&r.s("Directory")))
                .map(|r| r.s("Directory"))
                .collect();
            if more.is_empty() {
                break;
            }
            below.extend(more);
        }
        for d in &below {
            if let Some(rest) = self.props.get(d).and_then(|v| v.strip_prefix(&old)).map(String::from) {
                self.props.insert(d.clone(), format!("{new}{rest}"));
            }
        }
        for r in db.rows("Component") {
            let dir = r.s("Directory_");
            if below.contains(&dir) {
                let path = self.property(&dir);
                if let Some(c) = self.comps.get_mut(&r.s("Component")) {
                    c.dir = with_slash(&path);
                }
            }
        }
    }

    /// Datei aus der Tabelle Binary in einen eigenen Ordner legen
    fn binary(&self, name: &str, ext: &str) -> Result<(TempDir, PathBuf), String> {
        let bytes = self
            .db
            .stream(&format!("Binary.{name}"))
            .map_err(|e| nocta_i18n::tf!("Binary „{name}“ fehlt: {e}", "Binary “{name}” is missing: {e}"))?;
        let dir = TempDir::new().map_err(|e| e.to_string())?;
        let p = dir.0.join(format!("aktion.{ext}"));
        std::fs::write(&p, bytes).map_err(|e| e.to_string())?;
        Ok((dir, p))
    }

    fn dll_action(&mut self, name: &str, from_file: bool, source: &str, entry: &str, data: Option<String>) -> Result<u32, String> {
        let (_dir, dll) = if from_file {
            let p = self.file_path(source).and_then(|p| unix(&p)).ok_or(nocta_i18n::pick("Datei fehlt", "file is missing"))?;
            (None, p)
        } else {
            let (d, p) = self.binary(source, "dll")?;
            (Some(d), p)
        };
        let deferred = data.is_some();
        let props = match data {
            Some(d) => [
                ("CustomActionData".to_string(), d),
                ("ProductCode".to_string(), self.product.code.clone()),
                ("UILevel".to_string(), self.ui.level().to_string()),
            ]
            .into(),
            None => self.props.clone(),
        };
        let states = |m: &mut dyn Iterator<Item = (String, i32, i32)>| m.map(|(k, a, b)| (k, (a, b))).collect::<BTreeMap<_, _>>();
        let session = super::action::Session {
            package: self.package.clone(),
            props,
            deferred,
            features: states(&mut self.features.iter().map(|(k, v)| (k.clone(), v.0, v.1))),
            components: states(&mut self.comps.iter().map(|(k, c)| (k.clone(), c.old, c.new))),
            ui: self.ui,
        };
        let out = session.call(&dll, entry)?;
        for m in &out.messages {
            self.log(&format!("{name}: {m}"));
        }
        for (k, v) in out.changed {
            self.set_property(&k, v);
        }
        for (feature, state) in out.requests {
            if let Some(f) = self.features.get_mut(&feature) {
                f.1 = state;
            }
        }
        // Aktionen, die die DLL über MsiDoAction angestoßen hat
        for (action, value) in out.actions {
            let before = self.props.insert(action.clone(), value);
            let r = self.action(&action);
            match before {
                Some(b) => self.props.insert(action, b),
                None => self.props.remove(&action),
            };
            r.map_err(|f| f.text)?;
        }
        Ok(out.code)
    }

    fn exe_action(&mut self, how: i32, source: &str, target: &str, kind: i32) -> Result<u32, String> {
        let args = self.format(target);
        let mut dir = None;
        let mut temp = None;
        let line = match how {
            2 => {
                let (t, p) = self.binary(source, "exe")?;
                temp = Some(t);
                format!("\"{}\" {args}", crate::win::paths::to_windows(&p))
            }
            18 => format!("\"{}\" {args}", self.file_path(source).ok_or(nocta_i18n::pick("Datei fehlt", "file is missing"))?),
            50 => format!("\"{}\" {args}", self.property(source).trim_matches('"')),
            _ => {
                dir = Some(self.directory(source, 0)).filter(|d| !source.is_empty() && unix(d).is_some_and(|p| p.is_dir()));
                args
            }
        };
        self.log(&format!("Start: {line}"));
        // Bit 0x80 ohne 0x40: am Ende der Folge warten; mit 0x40: gar nicht warten
        let wait = kind & 0xC0 != 0xC0;
        let code = super::start(&line, dir.as_deref(), wait)
            .ok_or_else(|| nocta_i18n::tf!("„{line}“ lässt sich nicht starten", "“{line}” cannot be started"))?;
        if !wait {
            // Das Programm läuft weiter und braucht seine Datei noch
            std::mem::forget(temp);
            return Ok(0);
        }
        Ok(code)
    }

    // ---- Dateien ------------------------------------------------------------------------------

    fn io(&self, what: &str, e: std::io::Error) -> Fail {
        Fail::new(1603, format!("{what}: {e}"))
    }

    fn install_files(&mut self) -> Step {
        let db = self.db.clone();
        struct Want {
            key: String,
            target: String,
            component: String,
            sequence: i32,
            packed: bool,
            source: String,
        }
        let compressed = db.summary.word_count & 2 != 0;
        let held = state::held_by_others(&self.product.code);
        let mode = self.property("REINSTALLMODE").to_lowercase();
        let mut wants = Vec::new();
        for r in db.rows("File") {
            let component = r.s("Component_");
            if !self.selected(&component) {
                continue;
            }
            let key = r.s("File");
            let target = self.dir_of(&component).unwrap_or_default() + long_name(&r.s("FileName"));
            let c = &self.comps[&component];
            let exists = unix(&target).is_some_and(|p| p.is_file());
            if exists && !mode.contains('a') {
                // Nie überschreiben (0x80) oder schon in neuerer Fassung da
                let new: Vec<u16> = r.s("Version").split('.').map(|p| p.parse().unwrap_or(0)).collect();
                let versioned = r.s("Version").contains('.');
                let old = file_version(&target);
                let newer = old.is_some_and(|o| !versioned || o.as_slice().cmp(new.as_slice()).is_gt() && o[..].iter().ne(new.iter()));
                if c.attrs & 0x80 != 0 || newer {
                    self.log(&format!("bleibt: {target}"));
                    if held.contains(&target.to_lowercase()) && !self.permanent(&component) {
                        self.product.files.push(target);
                    }
                    continue;
                }
            }
            let attrs = r.i("Attributes");
            let packed = if attrs & 0x4000 != 0 { true } else { attrs & 0x2000 == 0 && compressed };
            let dir = db.find("Component", "Component", &component).map(|c| c.s("Directory_")).unwrap_or_default();
            let source = if packed { String::new() } else { self.source_dir(&dir, 0) + long_name(&r.s("FileName")) };
            wants.push(Want { key, target, component, sequence: r.i("Sequence"), packed, source });
        }
        // Lose Dateien neben dem Paket
        for w in wants.iter().filter(|w| !w.packed) {
            let from = unix(&w.source)
                .filter(|p| p.is_file())
                .ok_or_else(|| Fail::new(1603, nocta_i18n::tf!("Quelldatei fehlt: {}", "Source file is missing: {}", w.source)))?;
            let to = self.new_file(&w.target, &w.component)?;
            std::fs::copy(&from, &to).map_err(|e| self.io(&w.target, e))?;
        }
        // Gepackte: je Cabinet einmal durchlaufen
        let mut media: Vec<(i32, String)> = db.rows("Media").map(|r| (r.i("LastSequence"), r.s("Cabinet"))).collect();
        media.sort();
        let mut first = i32::MIN;
        for (last, cab) in media {
            let mut here: HashMap<String, (String, String)> = wants
                .iter()
                .filter(|w| w.packed && w.sequence > first && w.sequence <= last)
                .map(|w| (w.key.clone(), (w.target.clone(), w.component.clone())))
                .collect();
            first = last;
            if here.is_empty() {
                continue;
            }
            let bytes = match cab.strip_prefix('#') {
                Some(s) => db.stream(s).map_err(|e| self.io(&cab, e))?,
                None => {
                    let p = unix(&(self.property("SOURCEDIR") + &cab)).unwrap_or_default();
                    std::fs::read(&p).map_err(|e| {
                        self.io(&nocta_i18n::tf!("Archiv „{cab}“ neben dem Paket", "Archive “{cab}” next to the package"), e)
                    })?
                }
            };
            let cabinet = Cabinet::open(bytes).map_err(|e| self.io(&cab, e))?;
            let mut times = Vec::new();
            let mut fail = None;
            let done = cabinet.extract(|entry| {
                let Some((target, component)) = here.remove(&entry.name) else { return Ok(None) };
                match self.new_file(&target, &component) {
                    Ok(p) => {
                        times.push((p.clone(), entry.mtime));
                        std::fs::File::create(p).map(|f| Some(std::io::BufWriter::new(f)))
                    }
                    Err(f) => {
                        fail = Some(f);
                        Err(std::io::Error::other("abgebrochen"))
                    }
                }
            });
            if let Some(f) = fail {
                return Err(f);
            }
            done.map_err(|e| self.io(&nocta_i18n::tf!("Auspacken von „{cab}“", "Unpacking “{cab}”"), e))?;
            if let Some(k) = here.keys().next() {
                return Err(Fail::new(
                    1603,
                    nocta_i18n::tf!("Die Datei „{k}“ fehlt im Archiv „{cab}“.", "The file “{k}” is missing from the archive “{cab}”."),
                ));
            }
            for (p, t) in times {
                let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(t.max(0) as u64);
                let _ = std::fs::File::options().write(true).open(p).and_then(|f| f.set_modified(when));
            }
        }
        Ok(())
    }

    /// Ziel einer neuen Datei vorbereiten und vermerken
    fn new_file(&mut self, target: &str, component: &str) -> Result<PathBuf, Fail> {
        self.log(&format!("Datei: {target}"));
        let mut tmp = Product::default();
        let r = self.shared.borrow_mut().journal.prepare_file(target, &mut tmp);
        let p = r.map_err(|e| self.io(target, e))?;
        self.shared.borrow_mut().held.insert(target.to_lowercase());
        if !self.permanent(component) {
            self.product.dirs.append(&mut tmp.dirs);
            self.product.files.push(target.to_string());
        }
        Ok(p)
    }

    fn write_file(&mut self, target: &str, component: &str, bytes: &[u8]) -> Step {
        let p = self.new_file(target, component)?;
        std::fs::write(p, bytes).map_err(|e| self.io(target, e))
    }

    fn create_folders(&mut self) -> Step {
        let db = self.db.clone();
        for r in db.rows("CreateFolder") {
            let c = r.s("Component_");
            if self.selected(&c) {
                let dir = self.directory(&r.s("Directory_"), 0);
                let mut tmp = Product::default();
                let made = self.shared.borrow_mut().journal.make_dir(&dir, &mut tmp);
                made.map_err(|e| self.io(&dir, e))?;
                if !self.permanent(&c) {
                    self.product.dirs.append(&mut tmp.dirs);
                }
            }
        }
        Ok(())
    }

    fn duplicate_files(&mut self) -> Step {
        let db = self.db.clone();
        for r in db.rows("DuplicateFile") {
            let c = r.s("Component_");
            if !self.selected(&c) {
                continue;
            }
            let Some(from) = self.file_path(&r.s("File_")) else { continue };
            let name = r.opt("DestName").map(|n| long_name(&n).to_string());
            let name = name.unwrap_or_else(|| from.rsplit('\\').next().unwrap_or("").to_string());
            let dir = r.opt("DestFolder").map_or_else(|| self.dir_of(&c).unwrap_or_default(), |d| self.directory(&d, 0));
            let bytes =
                unix(&from).ok_or_else(|| Fail::new(1603, from.clone())).and_then(|p| std::fs::read(p).map_err(|e| self.io(&from, e)))?;
            self.write_file(&(dir + &name), &c, &bytes)?;
        }
        Ok(())
    }

    fn remove_files(&mut self) -> Step {
        let db = self.db.clone();
        // Tabelle RemoveFile: Bit 1 beim Installieren, Bit 2 beim Entfernen
        for r in db.rows("RemoveFile") {
            let Some(c) = self.comps.get(&r.s("Component_")) else { continue };
            let when = r.i("InstallMode");
            let hit = when & 1 != 0 && c.new == LOCAL && c.old != LOCAL || when & 2 != 0 && c.new != LOCAL && c.old == LOCAL;
            let dir_id = r.s("DirProperty");
            let dir = self.directory(&dir_id, 0);
            // Ein unbekannter Ordner darf nicht zur Wurzel des Laufwerks werden
            if !hit || self.property(&dir_id).is_empty() || dir.len() <= 3 {
                continue;
            }
            match r.opt("FileName") {
                Some(pattern) => {
                    let pattern = long_name(&pattern).to_string();
                    let Some(rd) = unix(&dir).and_then(|p| std::fs::read_dir(p).ok()) else { continue };
                    for e in rd.flatten().filter(|e| e.path().is_file()) {
                        let n = e.file_name().to_string_lossy().into_owned();
                        if crate::win::paths::wildcard_match(&pattern, &n) {
                            let win = format!("{dir}{n}");
                            let gone = self.shared.borrow_mut().journal.remove_file(&win);
                            gone.map_err(|e| self.io(&win, e))?;
                        }
                    }
                }
                None => self.shared.borrow_mut().journal.remove_dir(&dir),
            }
        }
        if self.removing {
            self.remove_owned()?;
        }
        Ok(())
    }

    /// Dateien des Produkts löschen, die niemandem sonst gehören
    fn remove_owned(&mut self) -> Step {
        let Some(p) = self.installed.clone() else { return Ok(()) };
        let others = state::held_by_others(&p.code);
        for f in &p.files {
            let id = f.to_lowercase();
            let mut s = self.shared.borrow_mut();
            if others.contains(&id) || s.held.contains(&id) {
                continue;
            }
            let r = s.journal.remove_file(f);
            drop(s);
            r.map_err(|e| self.io(f, e))?;
        }
        Ok(())
    }

    fn remove_folders(&mut self) {
        if !self.removing {
            return;
        }
        let Some(p) = &self.installed else { return };
        for d in p.dirs.iter().rev() {
            self.shared.borrow_mut().journal.remove_dir(d);
        }
    }

    // ---- Registry -----------------------------------------------------------------------------

    /// Spalte Root → (HKLM?, Vorsatz)
    fn reg_root(&self, root: i32) -> (bool, &'static str) {
        match root {
            0 => (self.product.machine, "Software\\Classes\\"),
            1 => (false, ""),
            2 => (true, ""),
            _ => (self.product.machine, ""),
        }
    }

    fn write_registry(&mut self) -> Step {
        let db = self.db.clone();
        enum Op {
            Key(bool, String),
            Tree(bool, String),
            Value(RegItem, u32, Vec<u8>),
            /// REG_MULTI_SZ ergänzen: vorn oder hinten
            Extend(RegItem, Vec<String>, bool),
            Remove(RegItem),
        }
        let mut ops: Vec<(bool, Op)> = Vec::new();
        for r in db.rows("RemoveRegistry").filter(|r| self.selected(&r.s("Component_"))) {
            let (machine, prefix) = self.reg_root(r.i("Root"));
            let key = format!("{prefix}{}", self.format(&r.s("Key")));
            match r.opt("Name").as_deref() {
                Some("-") => ops.push((true, Op::Tree(machine, key))),
                name => ops.push((true, Op::Remove(RegItem { machine, key, name: self.format(name.unwrap_or("")) }))),
            }
        }
        for r in db.rows("Registry") {
            let c = r.s("Component_");
            if !self.selected(&c) {
                continue;
            }
            let (machine, prefix) = self.reg_root(r.i("Root"));
            let key = format!("{prefix}{}", self.format(&r.s("Key")));
            let keep = self.permanent(&c);
            let name = r.opt("Name");
            let op = match (name.as_deref(), r.opt("Value")) {
                (Some("+" | "*"), None) => Op::Key(machine, key),
                // „-“: beim Entfernen den ganzen Schlüssel löschen
                (Some("-"), None) => continue,
                (n, v) => {
                    let item = RegItem { machine, key, name: self.format(n.unwrap_or("")) };
                    let text = self.format(&v.unwrap_or_default());
                    match reg_value(&text) {
                        RegValue::Set(t, d) => Op::Value(item, t, d),
                        RegValue::Extend(list, front) => Op::Extend(item, list, front),
                    }
                }
            };
            ops.push((keep, op));
        }
        let mut made = Product::default();
        let mut lost = Product::default();
        let done = self.shared.borrow_mut().journal.registry(|reg| {
            for (keep, op) in &ops {
                let owner = if *keep { &mut lost } else { &mut made };
                match op {
                    Op::Key(m, k) => reg.create_key(*m, k, owner),
                    Op::Tree(m, k) => reg.remove_tree(*m, k),
                    Op::Remove(i) => reg.remove(i),
                    Op::Value(i, t, d) => {
                        reg.set(i, *t, d.clone(), owner);
                        owner.registry.push(i.clone());
                    }
                    Op::Extend(i, list, front) => {
                        let old = reg.edit.get(i.machine, &i.key, &i.name).map(|(_, d)| multi(&d)).unwrap_or_default();
                        let fresh = list.iter().filter(|s| !old.contains(s)).cloned();
                        let all: Vec<String> =
                            if *front { fresh.chain(old.clone()).collect() } else { old.iter().cloned().chain(fresh).collect() };
                        reg.set(i, REG_MULTI_SZ, multi_bytes(&all), owner);
                    }
                }
            }
        });
        done.map_err(|e| {
            Fail::new(1603, nocta_i18n::tf!("Registry nicht schreibbar (Fehler {e})", "Registry cannot be written (error {e})"))
        })?;
        self.record_registry(made);
        Ok(())
    }

    fn record_registry(&mut self, mut made: Product) {
        self.shared.borrow_mut().held.extend(made.registry.iter().map(reg_id));
        self.product.registry.append(&mut made.registry);
        self.product.keys.append(&mut made.keys);
    }

    /// Werte schreiben und dem Produkt zuordnen
    fn set_values(&mut self, values: Vec<(RegItem, u32, Vec<u8>)>) -> Step {
        let mut made = Product::default();
        let done = self.shared.borrow_mut().journal.registry(|reg| {
            for (i, t, d) in values {
                reg.set(&i, t, d, &mut made);
                made.registry.push(i);
            }
        });
        done.map_err(|e| {
            Fail::new(1603, nocta_i18n::tf!("Registry nicht schreibbar (Fehler {e})", "Registry cannot be written (error {e})"))
        })?;
        self.record_registry(made);
        Ok(())
    }

    fn remove_registry(&mut self) -> Step {
        if !self.removing {
            return Ok(());
        }
        let Some(p) = self.installed.clone() else { return Ok(()) };
        let others = state::held_by_others(&p.code);
        let mut trees = Vec::new();
        for r in self.db.rows("Registry").filter(|r| r.s("Name") == "-" && r.opt("Value").is_none()) {
            if self.comps.get(&r.s("Component_")).is_some_and(|c| c.old == LOCAL) {
                let (machine, prefix) = self.reg_root(r.i("Root"));
                trees.push((machine, format!("{prefix}{}", self.format(&r.s("Key")))));
            }
        }
        let mut s = self.shared.borrow_mut();
        let Shared { journal, held, .. } = &mut *s;
        let done = journal.registry(|reg| {
            for i in &p.registry {
                let id = reg_id(i);
                if !others.contains(&id) && !held.contains(&id) {
                    reg.remove(i);
                }
            }
            for (m, k) in trees {
                reg.remove_tree(m, &k);
            }
            for (m, k) in p.keys.iter().rev() {
                reg.remove_key_if_empty(*m, k);
            }
        });
        drop(s);
        done.map_err(|e| {
            Fail::new(1603, nocta_i18n::tf!("Registry nicht schreibbar (Fehler {e})", "Registry cannot be written (error {e})"))
        })
    }

    /// Tabellen Class, ProgId, Extension, Verb und MIME als gewöhnliche Registry-Einträge
    fn advertise(&mut self, action: &str) -> Step {
        let db = self.db.clone();
        let machine = self.product.machine;
        let mut out: Vec<(RegItem, u32, Vec<u8>)> = Vec::new();
        let mut put = |key: String, name: &str, value: &str| {
            out.push((RegItem { machine, key: format!("Software\\Classes\\{key}"), name: name.into() }, REG_SZ, sz(value)));
        };
        let feature_on = |f: &str| self.features.get(f).is_some_and(|s| s.1 == LOCAL && s.0 != LOCAL);
        let key_file = |c: &str| self.comps.get(c).and_then(|c| c.key_path.as_ref()).and_then(|k| self.file_path(k));
        match action {
            "RegisterClassInfo" => {
                for r in db.rows("Class").filter(|r| feature_on(&r.s("Feature_"))) {
                    let clsid = format!("CLSID\\{}", r.s("CLSID"));
                    let context = r.s("Context");
                    let Some(server) = key_file(&r.s("Component_")) else { continue };
                    let line = match r.opt("Argument") {
                        Some(a) => format!("\"{server}\" {}", self.format(&a)),
                        None => server,
                    };
                    put(clsid.clone(), "", &r.s("Description"));
                    put(format!("{clsid}\\{context}"), "", &line);
                    if let Some(p) = r.opt("ProgId_Default") {
                        put(format!("{clsid}\\ProgID"), "", &p);
                        put(format!("{p}\\CLSID"), "", &r.s("CLSID"));
                    }
                }
            }
            "RegisterProgIdInfo" => {
                let used: HashSet<String> =
                    db.rows("Extension").filter(|r| feature_on(&r.s("Feature_"))).filter_map(|r| r.opt("ProgId_")).collect();
                for r in db.rows("ProgId").filter(|r| used.contains(&r.s("ProgId"))) {
                    put(r.s("ProgId"), "", &r.s("Description"));
                }
            }
            "RegisterExtensionInfo" => {
                for r in db.rows("Extension").filter(|r| feature_on(&r.s("Feature_"))) {
                    let ext = r.s("Extension");
                    let Some(prog) = r.opt("ProgId_") else { continue };
                    let Some(exe) = key_file(&r.s("Component_")) else { continue };
                    put(format!(".{ext}"), "", &prog);
                    if let Some(m) = r.opt("MIME_") {
                        put(format!(".{ext}"), "Content Type", &m);
                    }
                    for v in db.rows("Verb").filter(|v| v.s("Extension_") == ext) {
                        let shell = format!("{prog}\\shell\\{}", v.s("Verb"));
                        if let Some(c) = v.opt("Command") {
                            put(shell.clone(), "", &self.format(&c));
                        }
                        put(format!("{shell}\\command"), "", &format!("\"{exe}\" {}", self.format(&v.s("Argument"))));
                    }
                }
            }
            _ => {
                for r in db.rows("MIME") {
                    let key = format!("MIME\\Database\\Content Type\\{}", r.s("ContentType"));
                    let on = db.rows("Extension").any(|e| e.s("Extension") == r.s("Extension_") && feature_on(&e.s("Feature_")));
                    if on {
                        put(key, "Extension", &format!(".{}", r.s("Extension_")));
                    }
                }
            }
        }
        self.set_values(out)
    }

    fn register_fonts(&mut self) -> Step {
        let db = self.db.clone();
        let mut out = Vec::new();
        for r in db.rows("Font") {
            let Some(f) = db.find("File", "File", &r.s("File_")).filter(|f| self.selected(&f.s("Component_"))) else { continue };
            let file = long_name(&f.s("FileName")).to_string();
            let title = r.opt("FontTitle").unwrap_or_else(|| file.clone());
            let key = "Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts".to_string();
            out.push((RegItem { machine: true, key, name: title }, REG_SZ, sz(&file)));
        }
        self.set_values(out)
    }

    fn self_register(&mut self, switch: &str) -> Step {
        let db = self.db.clone();
        for r in db.rows("SelfReg") {
            let key = r.s("File_");
            let c = db.find("File", "File", &key).map(|f| f.s("Component_")).unwrap_or_default();
            let hit =
                if switch.is_empty() { self.selected(&c) } else { self.removing && self.comps.get(&c).is_some_and(|c| c.old == LOCAL) };
            if let Some(p) = hit.then(|| self.file_path(&key)).flatten() {
                match super::start(&format!("regsvr32.exe /s {switch}\"{p}\""), None, true) {
                    Some(0) => {}
                    // Windows bricht hier ebenfalls nicht ab
                    c => self.log(&format!("Registrierung von {p} fehlgeschlagen ({c:?})")),
                }
            }
        }
        Ok(())
    }

    // ---- Verknüpfungen, Umgebung, INI ---------------------------------------------------------

    fn create_shortcuts(&mut self) -> Step {
        let db = self.db.clone();
        for r in db.rows("Shortcut") {
            let c = r.s("Component_");
            if !self.selected(&c) {
                continue;
            }
            let target = r.s("Target");
            let path = if target.contains('[') {
                self.format(&target)
            } else {
                // Name eines Features: „angekündigte“ Verknüpfung auf die Hauptdatei der Komponente
                let key = self.comps.get(&c).and_then(|c| c.key_path.clone()).unwrap_or_default();
                self.file_path(&key).unwrap_or_default()
            };
            if path.is_empty() {
                continue;
            }
            let dir = self.directory(&r.s("Directory_"), 0);
            let name = long_name(&r.s("Name")).to_string();
            let lnk = if name.to_lowercase().ends_with(".lnk") { format!("{dir}{name}") } else { format!("{dir}{name}.lnk") };
            let icon = match r.opt("Icon_") {
                Some(i) => self.icon_file(&i)?,
                None => String::new(),
            };
            let link = shelllink::Link {
                props: Vec::new(),
                path: path.clone(),
                args: self.format(&r.s("Arguments")),
                workdir: r.opt("WkDir").map(|w| self.directory(&w, 0).trim_end_matches('\\').to_string()).unwrap_or_default(),
                description: r.s("Description"),
                icon,
                icon_index: r.i("IconIndex"),
                show: r.opt_i("ShowCmd").unwrap_or(1),
                hotkey: r.i("Hotkey") as u16,
            };
            let meta = unix(&path).and_then(|p| p.metadata().ok());
            let (attrs, size) = meta.map_or((0x20, 0), |m| (if m.is_dir() { 0x10 } else { 0x20 }, m.len() as u32));
            self.write_file(&lnk, &c, &shelllink::encode(&link, attrs, size))?;
            shelllink::sync_desktop_entry(&lnk, &link);
        }
        Ok(())
    }

    /// Symbol aus der Tabelle Icon auf die Platte legen, wie Windows unter `Installer\{Code}`
    fn icon_file(&mut self, name: &str) -> Result<String, Fail> {
        let path = format!("{}\\{name}", Product::dir(&self.product.code));
        if !self.product.files.contains(&path) {
            let bytes =
                self.db.stream(&format!("Icon.{name}")).map_err(|e| self.io(&nocta_i18n::tf!("Symbol {name}", "Icon {name}"), e))?;
            self.write_file(&path, "", &bytes)?;
        }
        Ok(path)
    }

    fn write_environment(&mut self) -> Step {
        let db = self.db.clone();
        for r in db.rows("Environment") {
            if !self.selected(&r.s("Component_")) {
                continue;
            }
            let full = r.s("Name");
            let name = full.trim_start_matches(['=', '+', '-', '!', '*']).to_string();
            let flags = &full[..full.len() - name.len()];
            let machine = flags.contains('*');
            let key = if machine { ENV_MACHINE } else { ENV_USER };
            let old = edit(|e| e.get_str(machine, key, &name)).ok().flatten();
            let old = old.or_else(|| (machine && name.eq_ignore_ascii_case("Path")).then(|| DEFAULT_PATH.to_string()));
            let item = RegItem { machine, key: key.into(), name: name.clone() };
            let mut made = Product::default();
            let Some(value) = r.opt("Value").filter(|_| !flags.contains('!')) else {
                let _ = self.shared.borrow_mut().journal.registry(|reg| reg.remove(&item));
                continue;
            };
            // „[~];Wert“ hängt an, „Wert;[~]“ stellt voran
            let text = self.format(&value);
            let (new, part) = if let Some(add) = text.strip_prefix('\0') {
                (join_part(old.as_deref(), add.trim_start_matches(';'), false), Some(add.trim_start_matches(';').to_string()))
            } else if let Some(add) = text.strip_suffix('\0') {
                (join_part(old.as_deref(), add.trim_end_matches(';'), true), Some(add.trim_end_matches(';').to_string()))
            } else if flags.contains('+') && old.is_some() {
                continue;
            } else {
                (text, None)
            };
            let t = if new.contains('%') { REG_EXPAND_SZ } else { REG_SZ };
            let done = self.shared.borrow_mut().journal.registry(|reg| reg.set(&item, t, sz(&new), &mut made));
            done.map_err(|e| {
                Fail::new(1603, nocta_i18n::tf!("Registry nicht schreibbar (Fehler {e})", "Registry cannot be written (error {e})"))
            })?;
            if flags.contains('-') || part.is_some() {
                self.product.env.push(EnvItem { machine, name, part });
            }
        }
        Ok(())
    }

    fn remove_environment(&mut self) -> Step {
        let Some(p) = self.installed.clone().filter(|_| self.removing) else { return Ok(()) };
        for e in &p.env {
            let key = if e.machine { ENV_MACHINE } else { ENV_USER };
            let item = RegItem { machine: e.machine, key: key.into(), name: e.name.clone() };
            let done = self.shared.borrow_mut().journal.registry(|reg| {
                let Some(old) = reg.edit.get_str(e.machine, key, &e.name) else { return };
                let left = e.part.as_ref().map(|part| remove_part(&old, part)).unwrap_or_default();
                if left.is_empty() || (e.machine && left == DEFAULT_PATH) {
                    reg.remove(&item);
                } else {
                    let t = if left.contains('%') { REG_EXPAND_SZ } else { REG_SZ };
                    reg.set(&item, t, sz(&left), &mut Product::default());
                }
            });
            done.map_err(|e| {
                Fail::new(1603, nocta_i18n::tf!("Registry nicht schreibbar (Fehler {e})", "Registry cannot be written (error {e})"))
            })?;
        }
        Ok(())
    }

    fn write_ini(&mut self) -> Step {
        let db = self.db.clone();
        for r in db.rows("IniFile") {
            let c = r.s("Component_");
            // 0 anlegen, 1 nur wenn der Eintrag fehlt; 3 (Liste ergänzen) wird wie 0 behandelt
            if !self.selected(&c) {
                continue;
            }
            let dir = r.opt("DirProperty").map_or_else(|| "C:\\Windows\\".into(), |d| self.directory(&d, 0));
            let path = dir + long_name(&self.format(&r.s("FileName")));
            let (sec, key, val) = (self.format(&r.s("Section")), self.format(&r.s("Key")), self.format(&r.s("Value")));
            let exists = unix(&path).is_some_and(|p| p.is_file());
            let mut ini = sysinfo::Ini::parse(&unix(&path).and_then(|p| read_text(&p)).unwrap_or_default());
            if r.i("Action") == 1 && ini.get(&sec, &key).is_some() {
                continue;
            }
            ini.set(&sec, Some(&key), Some(&val));
            let ours = !exists || self.product.files.contains(&path);
            self.write_file(&path, &c, ini.render().as_bytes())?;
            if !ours {
                // Fremde INI-Datei: beim Entfernen nicht löschen
                self.product.files.retain(|f| *f != path);
            }
            self.product.files.dedup();
        }
        Ok(())
    }

    // ---- Anmelden und Abschließen ---------------------------------------------------------------

    fn remove_existing(&mut self) -> Step {
        if self.installed.is_some() {
            return Ok(());
        }
        let db = self.db.clone();
        let mut codes: Vec<String> = Vec::new();
        for r in db.rows("Upgrade").filter(|r| r.i("Attributes") & 2 == 0) {
            for c in self.property(&r.s("ActionProperty")).split(';').filter_map(normal_code) {
                if !codes.contains(&c) {
                    codes.push(c);
                }
            }
        }
        for code in codes {
            let Some(old) = Product::load(&code) else { continue };
            self.log(&format!("Entfernt wird der Vorgänger {} {}", old.name, old.version));
            let props = vec![("REMOVE".to_string(), "ALL".to_string()), ("UPGRADINGPRODUCTCODE".to_string(), self.product.code.clone())];
            let package = unix(&old.package()).unwrap_or_default();
            let mut e = Engine::new(&package, props, Ui::None, self.shared.clone())?;
            e.execute()?;
        }
        Ok(())
    }

    /// Eintrag unter „Apps & Features“ und die Registrierung des Windows Installers
    fn register_product(&mut self) -> Step {
        if self.removing {
            return Ok(());
        }
        let p = self.product.clone();
        let (y, m, d, ..) = now();
        let version = version_number(&p.version);
        let key = Product::uninstall_key(&p.code);
        let size: u64 = p.files.iter().filter_map(|f| Some(unix(f)?.metadata().ok()?.len())).sum();
        let mut values: Vec<(&str, u32, Vec<u8>)> = Vec::new();
        let no = |prop: &str| self.property(prop) == "1";
        for (n, v) in [
            ("DisplayName", p.name.clone()),
            ("DisplayVersion", p.version.clone()),
            ("Publisher", p.publisher.clone()),
            ("InstallDate", format!("{y:04}{m:02}{d:02}")),
            ("InstallSource", self.property("SOURCEDIR")),
            ("InstallLocation", self.property("ARPINSTALLLOCATION")),
            ("LocalPackage", p.package()),
            ("Contact", self.property("ARPCONTACT")),
            ("Comments", self.property("ARPCOMMENTS")),
            ("HelpLink", self.property("ARPHELPLINK")),
            ("HelpTelephone", self.property("ARPHELPTELEPHONE")),
            ("URLInfoAbout", self.property("ARPURLINFOABOUT")),
            ("URLUpdateInfo", self.property("ARPURLUPDATEINFO")),
            ("Readme", self.property("ARPREADME")),
        ] {
            values.push((n, REG_SZ, sz(&v)));
        }
        // Ein Fenster zum Ändern gibt es nicht, daher immer /X (entfernen)
        let line = format!("MsiExec.exe /X{}", p.code);
        values.push(("UninstallString", REG_EXPAND_SZ, sz(&line)));
        values.push(("ModifyPath", REG_EXPAND_SZ, sz(&line)));
        for (n, v) in [
            ("WindowsInstaller", 1),
            ("Version", version),
            ("VersionMajor", version >> 24),
            ("VersionMinor", (version >> 16) & 0xFF),
            ("Language", p.language.parse().unwrap_or(0)),
            ("EstimatedSize", (size / 1024) as u32),
        ] {
            values.push((n, REG_DWORD, v.to_le_bytes().to_vec()));
        }
        for (n, on) in [
            ("NoModify", no("ARPNOMODIFY")),
            ("NoRepair", no("ARPNOREPAIR")),
            ("NoRemove", no("ARPNOREMOVE")),
            ("SystemComponent", no("ARPSYSTEMCOMPONENT")),
        ] {
            if on {
                values.push((n, REG_DWORD, 1u32.to_le_bytes().to_vec()));
            }
        }
        if let Some(i) = Some(self.property("ARPPRODUCTICON")).filter(|i| !i.is_empty()) {
            let path = self.icon_file(&i)?;
            values.push(("DisplayIcon", REG_SZ, sz(&path)));
        }
        let item = |key: &str, name: &str| RegItem { machine: p.machine, key: key.to_string(), name: name.to_string() };
        let mut all: Vec<(RegItem, u32, Vec<u8>)> = values.into_iter().map(|(n, t, d)| (item(&key, n), t, d)).collect();
        let base = if p.machine { "Software\\Classes\\Installer" } else { "Software\\Microsoft\\Installer" };
        let prod = format!("{base}\\Products\\{}", packed(&p.code));
        all.push((item(&prod, "ProductName"), REG_SZ, sz(&p.name)));
        all.push((item(&prod, "PackageCode"), REG_SZ, sz(&packed(&p.package_code))));
        all.push((item(&prod, "Language"), REG_DWORD, p.language.parse::<u32>().unwrap_or(0).to_le_bytes().to_vec()));
        all.push((item(&prod, "Version"), REG_DWORD, version.to_le_bytes().to_vec()));
        if !p.upgrade.is_empty() {
            all.push((item(&format!("{base}\\UpgradeCodes\\{}", packed(&p.upgrade)), &packed(&p.code)), REG_SZ, sz("")));
        }
        self.set_values(all)
    }

    /// InstallFinalize: Produkt eintragen bzw. austragen, aufgeschobene Abschlussaktionen
    fn finalize(&mut self) -> Step {
        self.finished = true;
        let dir = Product::dir(&self.product.code);
        if self.removing {
            // Was das Paket selbst nicht mit eigenen Aktionen entfernt hat
            self.remove_owned()?;
            self.remove_registry()?;
            for f in ["nocta.json", "paket.msi"] {
                let r = self.shared.borrow_mut().journal.remove_file(&format!("{dir}\\{f}"));
                r.map_err(|e| self.io(f, e))?;
            }
            self.remove_folders();
            self.shared.borrow_mut().journal.remove_dir(&dir);
        } else {
            self.record()?;
        }
        for l in std::mem::take(&mut self.commit) {
            self.custom_action(&l.action, Some(l.data))?;
        }
        Ok(())
    }

    fn record(&mut self) -> Step {
        let dir = Product::dir(&self.product.code);
        // Ergänzung oder Reparatur: Früheres bleibt in der Liste
        if let Some(old) = self.installed.clone() {
            let new = std::mem::take(&mut self.product);
            let mut p = Product { files: old.files, dirs: old.dirs, registry: old.registry, keys: old.keys, env: old.env, ..new.clone() };
            p.files.extend(new.files);
            p.dirs.extend(new.dirs);
            p.keys.extend(new.keys);
            for r in new.registry {
                if !p.registry.contains(&r) {
                    p.registry.push(r);
                }
            }
            for e in new.env {
                if !p.env.contains(&e) {
                    p.env.push(e);
                }
            }
            let mut seen = HashSet::new();
            p.files.retain(|f| seen.insert(f.to_lowercase()));
            p.components = old.components;
            self.product = p;
        }
        let (y, m, d, ..) = now();
        self.product.date = format!("{y:04}{m:02}{d:02}");
        self.product.source = crate::win::paths::to_windows(&self.package);
        self.product.features = self.features.iter().map(|(k, v)| (k.clone(), v.1)).collect();
        let paths: Vec<(String, String)> = self
            .comps
            .values()
            .filter(|c| c.new == LOCAL && !c.guid.is_empty())
            .map(|c| (c.guid.clone(), c.key_path.as_ref().and_then(|k| self.file_path(k)).unwrap_or_else(|| c.dir.clone())))
            .collect();
        self.product.components.extend(paths);
        let published = self.db.rows("PublishComponent").filter_map(|r| {
            let c = self.comps.get(&r.s("Component_")).filter(|c| !c.guid.is_empty())?;
            Some(Published {
                category: normal_code(&r.s("ComponentId"))?,
                qualifier: r.s("Qualifier"),
                data: r.s("AppData"),
                component: c.guid.clone(),
            })
        });
        self.product.published = published.filter(|p| self.product.components.contains_key(&p.component)).collect();
        let is_dir = |k: &str| self.db.find("Directory", "Directory", k).is_some();
        self.product.props = self.props.iter().filter(|(k, _)| is_dir(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        self.product.version = self.property("ProductVersion");

        let target = format!("{dir}\\paket.msi");
        let same = unix(&target).is_some_and(|p| p.canonicalize().ok() == self.package.canonicalize().ok() && p.exists());
        if !same {
            let to = self.own_file(&target)?;
            std::fs::copy(&self.package, to).map_err(|e| self.io(&target, e))?;
        }
        let list = format!("{dir}\\nocta.json");
        let to = self.own_file(&list)?;
        let text = serde_json::to_string_pretty(&self.product.to_json()).unwrap_or_default();
        std::fs::write(to, text).map_err(|e| self.io(&list, e))
    }

    /// Verwaltungsdatei, die nicht in der Liste des Produkts steht
    fn own_file(&mut self, win: &str) -> Result<PathBuf, Fail> {
        let r = self.shared.borrow_mut().journal.prepare_file(win, &mut Product::default());
        r.map_err(|e| self.io(win, e))
    }

    pub fn holds(&self) -> Vec<String> {
        holdings(&self.product)
    }
}

// ---- Hilfen -----------------------------------------------------------------------------------

/// Eigener Ordner für eine Aktion, wird beim Verlassen gelöscht
pub struct TempDir(pub PathBuf);
impl TempDir {
    pub fn new() -> std::io::Result<TempDir> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let base = unix(&sysinfo::temp_dir()).unwrap_or_else(std::env::temp_dir);
        std::fs::create_dir_all(&base)?;
        let d = base.join(format!("msi-{}-{n}", std::process::id()));
        std::fs::create_dir(&d)?;
        Ok(TempDir(d))
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub const DEFAULT_PATH: &str = "%SystemRoot%\\System32;%SystemRoot%";

fn join_part(old: Option<&str>, add: &str, front: bool) -> String {
    let old = old.unwrap_or("").trim_matches(';');
    if old.is_empty() {
        return add.to_string();
    }
    if old.split(';').any(|p| p.eq_ignore_ascii_case(add)) {
        return old.to_string();
    }
    if front {
        format!("{add};{old}")
    } else {
        format!("{old};{add}")
    }
}
fn remove_part(old: &str, part: &str) -> String {
    let gone: Vec<&str> = part.split(';').collect();
    old.split(';').filter(|p| !gone.iter().any(|g| g.eq_ignore_ascii_case(p))).collect::<Vec<_>>().join(";")
}

/// Rückgabe: Jahr, Monat, Tag, Stunde, Minute, Sekunde (Ortszeit)
fn now() -> (i32, i32, i32, i32, i32, i32) {
    // SAFETY: eigene, vollständig initialisierte Strukturen
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

/// Arbeitsspeicher in MiB
fn physical_memory() -> u64 {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = text.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse::<u64>().ok());
    kb.unwrap_or(0) / 1024
}

fn read_text(p: &Path) -> Option<String> {
    let b = std::fs::read(p).ok()?;
    if b.starts_with(&[0xFF, 0xFE]) {
        return Some(String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()));
    }
    Some(String::from_utf8_lossy(&b).into_owned())
}

/// Suche unterhalb eines Ordners bis zur angegebenen Tiefe
fn search_down(dir: &str, depth: i32, hit: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if let Some(p) = hit(dir) {
        return Some(p);
    }
    if depth <= 0 {
        return None;
    }
    let mut subs: Vec<String> = std::fs::read_dir(unix(dir)?)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    subs.sort();
    subs.iter().find_map(|s| search_down(&(with_slash(dir) + s), depth - 1, hit))
}

enum RegValue {
    Set(u32, Vec<u8>),
    /// Teile einer Liste, `true` = voranstellen
    Extend(Vec<String>, bool),
}

/// Spalte Registry.Value: „#123“, „#x0A“, „#%…“, „a[~]b“ oder einfacher Text
fn reg_value(s: &str) -> RegValue {
    if s.contains('\0') {
        let (front, back) = (s.starts_with('\0'), s.ends_with('\0'));
        let list: Vec<String> = s.trim_matches('\0').split('\0').map(String::from).collect();
        return match (front, back) {
            (true, false) => RegValue::Extend(list, false),
            (false, true) => RegValue::Extend(list, true),
            _ => RegValue::Set(REG_MULTI_SZ, multi_bytes(&list)),
        };
    }
    let Some(rest) = s.strip_prefix('#') else { return RegValue::Set(REG_SZ, sz(s)) };
    if rest.starts_with('#') {
        return RegValue::Set(REG_SZ, sz(rest));
    }
    if let Some(e) = rest.strip_prefix('%') {
        return RegValue::Set(REG_EXPAND_SZ, sz(e));
    }
    if let Some(h) = rest.strip_prefix(['x', 'X']) {
        let h = if h.len() % 2 == 1 { format!("0{h}") } else { h.to_string() };
        let bytes: Option<Vec<u8>> = (0..h.len() / 2).map(|i| u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()).collect();
        return bytes.map_or_else(|| RegValue::Set(REG_SZ, sz(s)), |b| RegValue::Set(REG_BINARY, b));
    }
    match rest.trim().parse::<i64>() {
        Ok(n) => RegValue::Set(REG_DWORD, (n as u32).to_le_bytes().to_vec()),
        Err(_) => RegValue::Set(REG_SZ, sz(s)),
    }
}

fn multi_bytes(list: &[String]) -> Vec<u8> {
    let mut d: Vec<u8> = list.iter().filter(|s| !s.is_empty()).flat_map(|s| sz(s)).collect();
    d.extend([0, 0]);
    d
}
fn wide(d: &[u8]) -> String {
    String::from_utf16_lossy(&d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}
fn multi(d: &[u8]) -> Vec<String> {
    wide(d).split('\0').filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Wert, wie AppSearch ihn als Eigenschaft liefert
fn reg_text(t: u32, d: &[u8]) -> String {
    match t {
        REG_SZ => {
            let s = wide(d).trim_end_matches('\0').to_string();
            if s.starts_with('#') {
                format!("#{s}")
            } else {
                s
            }
        }
        REG_EXPAND_SZ => format!("#%{}", wide(d).trim_end_matches('\0')),
        REG_DWORD if d.len() >= 4 => format!("#{}", i32::from_le_bytes([d[0], d[1], d[2], d[3]])),
        REG_MULTI_SZ => wide(d).trim_end_matches('\0').replace('\0', "[~]"),
        _ => format!("#x{}", d.iter().map(|b| format!("{b:02X}")).collect::<String>()),
    }
}

/// Wert einer Zelle für Abfragen aus DLL-Aktionen
pub fn cell(v: &Val) -> String {
    v.text()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_values() {
        let set = |s: &str| match reg_value(s) {
            RegValue::Set(t, d) => (t, d),
            RegValue::Extend(l, f) => (100 + f as u32, l.join(",").into_bytes()),
        };
        assert_eq!(set("#-1"), (REG_DWORD, vec![255; 4]));
        assert_eq!(set("#x1ff"), (REG_BINARY, vec![1, 255]));
        assert_eq!(set("##12"), (REG_SZ, sz("#12")));
        assert_eq!(set("#%[X]%A%"), (REG_EXPAND_SZ, sz("[X]%A%")));
        assert_eq!(set("a\0b"), (REG_MULTI_SZ, multi_bytes(&["a".into(), "b".into()])));
        assert_eq!(set("\0c"), (100, b"c".to_vec()));
        assert_eq!(set("c\0"), (101, b"c".to_vec()));
        assert_eq!(reg_text(REG_DWORD, &[5, 0, 0, 0]), "#5");
    }

    #[test]
    fn path_parts() {
        assert_eq!(join_part(Some("A;B"), "C", false), "A;B;C");
        assert_eq!(join_part(Some("A;B"), "C", true), "C;A;B");
        assert_eq!(join_part(Some("A;b"), "B", false), "A;b");
        assert_eq!(join_part(None, "C", false), "C");
        assert_eq!(remove_part("A;C;B", "c"), "A;B");
        assert_eq!(long_name("KURZ~1|Langer Name"), "Langer Name");
    }
}
