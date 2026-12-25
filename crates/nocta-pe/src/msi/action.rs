//! DLL-Aktionen eines Pakets (CustomAction Typ 1 und 17) in einem eigenen Prozess.
//!
//! Wie unter Windows läuft die fremde DLL nicht im Installer selbst: Sie kann abstürzen, und
//! 32-Bit-DLLs brauchen einen 32-Bit-Prozess. Der Zustand der Sitzung geht als JSON-Datei hin, das
//! Ergebnis kommt als JSON-Datei zurück. Im Kindprozess bedient `win/msi.rs` die Aufrufe der DLL.

use super::install::TempDir;
use super::Ui;
use crate::loader::{self, MissingPolicy};
use crate::pe::PeFile;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Zustand der laufenden Installation, wie ihn eine Aktion sieht
#[derive(Debug, Clone)]
pub struct Session {
    pub package: PathBuf,
    pub props: BTreeMap<String, String>,
    /// Aufgeschobene Aktion: sieht nur CustomActionData und zwei weitere Eigenschaften
    pub deferred: bool,
    /// Name → (Zustand vorher, gewünscht)
    pub features: BTreeMap<String, (i32, i32)>,
    pub components: BTreeMap<String, (i32, i32)>,
    pub ui: Ui,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub code: u32,
    /// Geänderte Eigenschaften in der Reihenfolge der Aufrufe
    pub changed: Vec<(String, String)>,
    /// MsiDoAction: (Aktion, Wert der gleichnamigen Eigenschaft in diesem Moment)
    pub actions: Vec<(String, String)>,
    /// MsiSetFeatureState
    pub requests: Vec<(String, i32)>,
    pub messages: Vec<String>,
}

fn pairs(v: &Value) -> Vec<(String, String)> {
    let rows = v.as_array().cloned().unwrap_or_default();
    rows.iter().filter_map(|r| Some((r[0].as_str()?.to_string(), r[1].as_str()?.to_string()))).collect()
}

impl Outcome {
    pub fn to_json(&self) -> Value {
        json!({ "code": self.code, "changed": self.changed, "actions": self.actions, "requests": self.requests, "messages": self.messages })
    }
    fn from_json(v: &Value) -> Outcome {
        Outcome {
            code: v["code"].as_u64().unwrap_or(1603) as u32,
            changed: pairs(&v["changed"]),
            actions: pairs(&v["actions"]),
            requests: v["requests"]
                .as_array()
                .map(|a| a.iter().filter_map(|r| Some((r[0].as_str()?.to_string(), r[1].as_i64()? as i32))).collect())
                .unwrap_or_default(),
            messages: v["messages"].as_array().map(|a| a.iter().filter_map(|m| m.as_str().map(String::from)).collect()).unwrap_or_default(),
        }
    }
}

impl Session {
    /// `entry` in `dll` in einem Kindprozess rufen
    pub fn call(&self, dll: &Path, entry: &str) -> Result<Outcome, String> {
        let dir = TempDir::new().map_err(|e| e.to_string())?;
        let (input, output) = (dir.0.join("sitzung.json"), dir.0.join("ergebnis.json"));
        let j = json!({
            "package": self.package, "props": self.props, "deferred": self.deferred, "features": self.features,
            "components": self.components, "ui": self.ui.level(), "dll": dll, "entry": entry, "output": output,
        });
        std::fs::write(&input, j.to_string()).map_err(|e| e.to_string())?;
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let status = std::process::Command::new(me)
            .arg("--msi-aktion")
            .arg(&input)
            .env_remove(crate::win::process::CMDLINE_ENV)
            .stdin(std::process::Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        let text = std::fs::read_to_string(&output)
            .map_err(|_| nocta_i18n::tf!("die DLL ist abgestürzt ({status})", "the DLL crashed ({status})"))?;
        Ok(Outcome::from_json(&serde_json::from_str(&text).map_err(|e| e.to_string())?))
    }
}

/// Kindprozess (`nocta-run --msi-aktion sitzung.json`): DLL laden und rufen. Exitcode 0, sobald ein
/// Ergebnis geschrieben ist.
pub fn child(input: &str) -> i32 {
    let run = || -> Result<(), String> {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(input).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let states = |v: &Value| -> BTreeMap<String, (i32, i32)> {
            let get = |s: &Value, i: usize| s[i].as_i64().unwrap_or(-1) as i32;
            v.as_object().map(|o| o.iter().map(|(k, s)| (k.clone(), (get(s, 0), get(s, 1)))).collect()).unwrap_or_default()
        };
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let session = Session {
            package: PathBuf::from(text("package")),
            props: v["props"]
                .as_object()
                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect())
                .unwrap_or_default(),
            deferred: v["deferred"] == true,
            features: states(&v["features"]),
            components: states(&v["components"]),
            ui: Ui::from_level(v["ui"].as_i64().unwrap_or(2) as i32),
        };
        let (dll, entry, output) = (text("dll"), text("entry"), text("output"));
        let bytes = std::fs::read(&dll).map_err(|e| e.to_string())?;
        let pe = PeFile::parse(&bytes).map_err(|e| e.to_string())?;
        *crate::win::fs::EXE_PATH.lock().unwrap() = Some(PathBuf::from(&dll));
        crate::modules::defer_init();
        let img = loader::load(&pe, MissingPolicy::LazyFail).map_err(|e| e.to_string())?;
        let handle = crate::win::msi::open_session(session);
        // SAFETY: frisch geladenes Modul; Aktionen haben die Form `UINT __stdcall f(MSIHANDLE)`
        let code = unsafe { loader::run_dll_export(&img, &dll, &entry, &[handle as usize]) }.map_err(|e| e.to_string())?;
        let out = crate::win::msi::close_session(code);
        std::fs::write(&output, out.to_json().to_string()).map_err(|e| e.to_string())
    };
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("msiexec (nocta-pe): DLL-Aktion: {e}");
            1
        }
    }
}
