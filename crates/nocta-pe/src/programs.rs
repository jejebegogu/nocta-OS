//! Installierte Windows-Programme für die Linux-Seite (nocta-winget, App-Center):
//! `nocta-run --programs` listet sie als JSON, `nocta-run --command "…"` führt eine
//! Windows-Befehlszeile aus, wie sie dort unter UninstallString steht.

use crate::win::{advapi32, process};
use serde_json::{json, Value};

pub(crate) const UNINSTALL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
/// 32-Bit-Programme legen ihren Eintrag unter 64-Bit-Windows dort ab
const UNINSTALL32: &str = "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall";

/// Einträge der Systemsteuerung „Programme und Features“
pub fn list() -> Value {
    let found = advapi32::edit(|reg| {
        let mut out = Vec::new();
        for (machine, root) in [(false, UNINSTALL), (true, UNINSTALL), (false, UNINSTALL32), (true, UNINSTALL32)] {
            for key in reg.subkeys(machine, root) {
                let path = format!("{root}\\{key}");
                let text = |name: &str| reg.get_str(machine, &path, name).filter(|s| !s.is_empty());
                let flag = |name: &str| reg.get(machine, &path, name).is_some_and(|(_, d)| d.first() == Some(&1));
                out.push(json!({
                    "key": format!("{}\\{path}", if machine { "HKLM" } else { "HKCU" }),
                    "code": key,
                    "name": text("DisplayName"),
                    "version": text("DisplayVersion"),
                    "publisher": text("Publisher"),
                    "uninstall": text("UninstallString"),
                    "quiet": text("QuietUninstallString"),
                    "msi": flag("WindowsInstaller"),
                    "hidden": flag("SystemComponent"),
                }));
            }
        }
        out
    });
    Value::Array(found.unwrap_or_default())
}

/// Windows-Befehlszeile ausführen und auf das Ende warten; `None`: Programm nicht gefunden.
/// Deinstallationsbefehle stehen in der Registry auch ohne Anführungszeichen um einen Pfad mit
/// Leerzeichen, das löst wie unter Windows CreateProcess auf.
pub fn command(line: &str) -> Option<i32> {
    process::run(line, None, true).map(|c| c as i32)
}
