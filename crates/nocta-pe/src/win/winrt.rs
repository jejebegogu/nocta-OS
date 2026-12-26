#![allow(non_snake_case)]
//! combase.dll: Klassen der Windows-Laufzeit (WinRT), die ein Programm selbst mitbringt.
//!
//! Quellen: Microsoft-Dokumentation zu RoGetActivationFactory, RoActivateInstance,
//! DllGetActivationFactory, IActivationFactory, GetRestrictedErrorInfo und zur Anmeldung ohne
//! Registry („Enhancing non-packaged desktop apps using Windows Runtime components“): Das Manifest
//! nennt je DLL (`file`, wahlweise mit `loadFrom`) ihre Klassen (`activatableClass`).
//!
//! Von den Klassen von Windows selbst gibt es nur wenige ([`super::winrtclass`]). Wer eine andere
//! verlangt, bekommt REGDB_E_CLASSNOTREG (KI-PE-053).

use super::hstring;
use crate::msix::tags;
use crate::wow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const S_FALSE: i32 = 1;
const IID_IACTIVATIONFACTORY: [u8; 16] = [0x35, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];

/// Klassenname → DLL, aus dem Text eines Manifests
fn classes(xml: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let mut dll = None;
    for t in tags(xml) {
        match (t.name, t.opens) {
            ("file", true) => dll = t.get("loadFrom").or_else(|| t.get("name")),
            ("file", false) => dll = None,
            ("activatableClass", true) => {
                if let (Some(class), Some(dll)) = (t.get("name"), &dll) {
                    found.insert(class, dll.clone());
                }
            }
            _ => {}
        }
    }
    found
}
/// Datei mit dem Manifest eines Programms: es selbst, sonst `Programm.exe.manifest` daneben
pub(super) fn manifest_file(exe: &Path) -> Option<PathBuf> {
    if std::fs::read(exe).ok().and_then(|d| crate::icon::manifest(&d)).is_some() {
        return Some(exe.to_path_buf());
    }
    let want = format!("{}.manifest", exe.file_name()?.to_str()?);
    let mut all = std::fs::read_dir(exe.parent()?).ok()?.flatten();
    all.find(|e| e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(&want))).map(|e| e.path())
}
fn program_manifest() -> Option<String> {
    let exe = super::fs::EXE_PATH.lock().unwrap().clone()?;
    let file = manifest_file(&exe)?;
    let data = std::fs::read(&file).ok()?;
    if file == exe {
        return crate::icon::manifest(&data);
    }
    Some(String::from_utf8_lossy(&data).into_owned())
}
fn dll_of(class: &str) -> Option<String> {
    static CLASSES: OnceLock<HashMap<String, String>> = OnceLock::new();
    let dll = CLASSES.get_or_init(|| program_manifest().map(|x| classes(&x)).unwrap_or_default()).get(class)?;
    Some(super::sysinfo::expand_env(dll)) // Umgebungsvariablen setzt das Programm oft erst beim Start
}

/// IActivationFactory der Klasse aus der DLL des Programms
unsafe fn factory(class: usize) -> Result<usize, i32> {
    let name = hstring::to_string(class);
    let Some(dll) = dll_of(&name) else {
        if let Some(own) = super::winrtclass::factory(&name) {
            return Ok(own);
        }
        if std::env::var_os("NOCTA_PE_TRACE").is_some() {
            eprintln!("nocta-pe: WinRT-Klasse {name} ist nicht angemeldet");
        }
        return Err(REGDB_E_CLASSNOTREG);
    };
    let hresult = |e: u32| (0x8007_0000 | e) as i32;
    let base = crate::modules::load(&dll, None).map_err(|e| {
        eprintln!("nocta-pe: {dll} für die Klasse {name} lässt sich nicht laden (Fehler {e})");
        hresult(e)
    })?;
    let get = crate::modules::export_address(base, &crate::modules::Sym::Name("DllGetActivationFactory")).ok_or(hresult(127))?;
    let mut slot = Out::new();
    match wow::call_app(get, &[class, slot.at()]) as i32 {
        r if r < 0 => Err(r),
        _ if slot.value() == 0 => Err(REGDB_E_CLASSNOTREG),
        _ => Ok(slot.value()),
    }
}
/// Platz für einen Zeiger, den auch 32-Bit-Programme beschreiben können
struct Out(*mut u8);
impl Out {
    unsafe fn new() -> Self {
        Out(super::heap::calloc(1, 8) as *mut u8)
    }
    fn at(&mut self) -> usize {
        self.0 as usize
    }
    unsafe fn value(&self) -> usize {
        wow::get_ptr(self.0)
    }
}
impl Drop for Out {
    fn drop(&mut self) {
        // SAFETY: eigener Block aus `new`
        unsafe { super::heap::free(self.0) }
    }
}

unsafe extern "win64" fn RoGetActivationFactory(class: usize, iid: usize, out: *mut u8) -> i32 {
    if out.is_null() || iid == 0 {
        return E_POINTER;
    }
    wow::put_ptr(out, 0);
    match factory(class) {
        Ok(f) => {
            let r = super::comrest::method(f, 0, &[iid, out as usize]) as i32;
            super::comrest::method(f, 2, &[]);
            r
        }
        Err(e) => e,
    }
}
unsafe extern "win64" fn RoActivateInstance(class: usize, out: *mut u8) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, 0);
    let mut f = Out::new();
    let r = RoGetActivationFactory(class, wow::low_static(&IID_IACTIVATIONFACTORY) as usize, f.at() as *mut u8);
    if r < 0 {
        return r;
    }
    // Platz 6 nach IUnknown (3) und IInspectable (3): ActivateInstance
    let r = super::comrest::method(f.value(), 6, &[out as usize]) as i32;
    super::comrest::method(f.value(), 2, &[]);
    r
}
/// Ausführliche Fehlerangaben hält Nocta nicht fest (siehe RoOriginateError): S_FALSE, keine da
unsafe extern "win64" fn GetRestrictedErrorInfo(out: *mut u8) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    wow::put_ptr(out, 0);
    S_FALSE
}
extern "win64" fn SetRestrictedErrorInfo(_info: usize) -> i32 {
    0
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![RoGetActivationFactory, RoActivateInstance, GetRestrictedErrorInfo, SetRestrictedErrorInfo]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn klassen_aus_dem_manifest() {
        let xml = r#"<assembly><asmv3:file name="a.dll" loadFrom="%ORT%\a.dll">
            <winrtv1:activatableClass name="N.Eins" threadingModel="both"></winrtv1:activatableClass></asmv3:file>
            <file name="b.dll"><activatableClass name="N.Zwei"/></file><activatableClass name="N.Lose"/></assembly>"#;
        let c = classes(xml);
        assert_eq!(c.len(), 2);
        assert_eq!(c["N.Eins"], r"%ORT%\a.dll");
        assert_eq!(c["N.Zwei"], "b.dll");
    }
}
