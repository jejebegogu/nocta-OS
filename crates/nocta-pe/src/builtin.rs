//! Eingebaute Programme, die Windows als Dateien in System32 mitbringt (cmd.exe, where.exe …).
//!
//! Andere Programme suchen diese Dateien auf der Platte und starten sie mit vollem Pfad. Deshalb
//! liegt für jedes ein kleiner Platzhalter in `C:\Windows\System32`: ein gültiger PE32+-Kopf ohne
//! Code, dessen DOS-Teil eine Kennung und den Namen enthält. `nocta-run` erkennt die Kennung und
//! führt die eigene Umsetzung aus. Eine vorhandene fremde Datei wird nie überschrieben.

use crate::cmd;
use std::path::PathBuf;

const MARK: &[u8] = b"NOCTA-PE-EINGEBAUT\0";
/// Beginn der Kennung: direkt hinter dem DOS-Kopf
const MARK_AT: usize = 0x40;

/// Platzhalter-EXE für ein eingebautes Programm
pub(crate) fn stub(name: &str) -> Vec<u8> {
    let mut b = vec![0u8; 0x400];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(0, b"MZ");
    put(0x3C, &0x80u32.to_le_bytes()); // e_lfanew
    put(MARK_AT, MARK);
    put(MARK_AT + MARK.len(), name.as_bytes());
    put(0x80, b"PE\0\0");
    put(0x84, &0x8664u16.to_le_bytes()); // IMAGE_FILE_MACHINE_AMD64
    put(0x86, &1u16.to_le_bytes()); // eine Sektion
    put(0x94, &240u16.to_le_bytes()); // SizeOfOptionalHeader
    put(0x96, &0x22u16.to_le_bytes()); // ausführbar, große Adressen
    let o = 0x98; // optionaler Kopf (PE32+)
    put(o, &0x20Bu16.to_le_bytes());
    put(o + 4, &0x200u32.to_le_bytes()); // SizeOfCode
    put(o + 16, &0x1000u32.to_le_bytes()); // AddressOfEntryPoint
    put(o + 20, &0x1000u32.to_le_bytes()); // BaseOfCode
    put(o + 24, &0x1_4000_0000u64.to_le_bytes()); // ImageBase
    put(o + 32, &0x1000u32.to_le_bytes()); // SectionAlignment
    put(o + 36, &0x200u32.to_le_bytes()); // FileAlignment
    put(o + 40, &10u16.to_le_bytes());
    put(o + 48, &10u16.to_le_bytes()); // MajorSubsystemVersion
    put(o + 56, &0x2000u32.to_le_bytes()); // SizeOfImage
    put(o + 60, &0x200u32.to_le_bytes()); // SizeOfHeaders
    put(o + 68, &3u16.to_le_bytes()); // IMAGE_SUBSYSTEM_WINDOWS_CUI
    put(o + 108, &16u32.to_le_bytes()); // NumberOfRvaAndSizes
    let s = o + 240;
    put(s, b".text");
    put(s + 8, &1u32.to_le_bytes());
    put(s + 12, &0x1000u32.to_le_bytes());
    put(s + 16, &0x200u32.to_le_bytes());
    put(s + 20, &0x200u32.to_le_bytes());
    put(s + 36, &0x6000_0020u32.to_le_bytes()); // Code, ausführbar, lesbar
    put(0x200, &[0xCC]); // int3: wird nie ausgeführt
    b
}

/// Name des eingebauten Programms, wenn `data` ein Platzhalter ist
pub fn name_of(data: &[u8]) -> Option<String> {
    let r = data.get(MARK_AT..)?.strip_prefix(MARK)?;
    let end = r.iter().position(|b| *b == 0)?;
    let n = std::str::from_utf8(&r[..end]).ok()?;
    (matches!(n, "cmd" | "msiexec" | "squirrel" | "msix") || cmd::tools::NAMES.contains(&n)).then(|| n.to_string())
}

/// Platzhalter anlegen, soweit sie fehlen
pub fn install() {
    let Ok(dir) = crate::win::paths::to_unix("C:\\Windows\\System32") else { return };
    let files = ["cmd", "msiexec"].into_iter().chain(cmd::tools::NAMES.iter().copied());
    let missing: Vec<(&str, PathBuf)> =
        files.map(|n| (n, dir.join(format!("{n}.{}", if n == "chcp" { "com" } else { "exe" })))).filter(|(_, p)| !p.exists()).collect();
    if missing.is_empty() || std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    for (n, p) in missing {
        // Erst unter anderem Namen schreiben: gleichzeitig startende Programme sehen nie eine
        // halbe Datei
        let tmp = dir.join(format!(".{n}.{}", std::process::id()));
        if std::fs::write(&tmp, stub(n)).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

/// Eingebautes Programm ausführen
pub fn run(name: &str, cmdline: &str) -> i32 {
    if name == "cmd" {
        return cmd::main(cmdline);
    }
    let args = crate::win::process::split_command_line(cmdline);
    if name == "msiexec" {
        return crate::msi::msiexec(args.get(1..).unwrap_or(&[]));
    }
    cmd::tools::main(name, args.get(1..).unwrap_or(&[]))
}

#[cfg(test)]
mod tests {
    #[test]
    fn stub_is_a_valid_executable() {
        let b = super::stub("cmd");
        let pe = crate::pe::PeFile::parse(&b).expect("gültige PE-Datei");
        assert!(!pe.is_dll());
        assert_eq!(pe.subsystem, 3);
        assert_eq!(super::name_of(&b).as_deref(), Some("cmd"));
        assert_eq!(super::name_of(&[0u8; 100]), None);
    }
}
