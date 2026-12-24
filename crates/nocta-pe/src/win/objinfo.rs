#![allow(non_snake_case)]
//! ntdll.dll: Auskunft über ein Handle (Zugriffsrechte, Objektart, Name).
//!
//! Quellen: Microsoft-Dokumentation „NtQueryObject“, „PUBLIC_OBJECT_BASIC_INFORMATION“,
//! „PUBLIC_OBJECT_TYPE_INFORMATION“, Zugriffsrechte der einzelnen Objektarten.
//! Rechte je Handle führen wir nur für Dateien (Öffnungsart) und Dateiabbildungen; alle anderen
//! Handles haben immer die vollen Rechte ihrer Art. Zähler der Handles und Zeiger sind 1.

use super::handles::{self, Object};
use super::{filemap, fs, sync};
use crate::wow;

const STATUS_INFO_LENGTH_MISMATCH: u32 = 0xC000_0004;
const STATUS_INVALID_INFO_CLASS: u32 = 0xC000_0003;
const STATUS_INVALID_HANDLE: u32 = 0xC000_0008;
const STATUS_NOT_SUPPORTED: u32 = 0xC000_00BB;
const FILE_GENERIC_READ: u32 = 0x12_0089;
const FILE_GENERIC_WRITE: u32 = 0x12_0116;
const CURRENT_PROCESS: usize = usize::MAX;
const CURRENT_THREAD: usize = usize::MAX - 1;

/// Objektart und Zugriffsrechte eines Handles
fn describe(h: usize) -> Option<(&'static str, u32)> {
    match h {
        CURRENT_PROCESS => return Some(("Process", 0x1F_FFFF)),
        CURRENT_THREAD => return Some(("Thread", 0x1F_FFFF)),
        _ => {}
    }
    Some(match handles::get(h)? {
        Object::Fd { fd, .. } => {
            // SAFETY: Abfrage ohne Zeiger; ein ungültiger Deskriptor ergibt -1.
            let mode = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            if mode < 0 {
                return None;
            }
            let access = match mode & libc::O_ACCMODE {
                libc::O_RDONLY => FILE_GENERIC_READ,
                libc::O_WRONLY => FILE_GENERIC_WRITE,
                _ => FILE_GENERIC_READ | FILE_GENERIC_WRITE,
            };
            ("File", access)
        }
        Object::Find => ("File", FILE_GENERIC_READ),
        Object::Sync => match sync::kind(h)? {
            "Mutant" => ("Mutant", 0x1F_0001),
            k @ ("Process" | "Thread") => (k, 0x1F_FFFF),
            k => (k, 0x1F_0003),
        },
        Object::Token => ("Token", 0xF_01FF),
        Object::Mapping => ("Section", filemap::access(h)?),
        Object::Snapshot => ("Section", 0xF_001F),
        Object::Port => ("IoCompletion", 0x1F_0003),
        Object::Job => ("Job", 0x1F_003F),
    })
}

/// UNICODE_STRING an den Anfang des Puffers, der Text folgt nach `head` Bytes.
///
/// # Safety
/// `out` hat mindestens `head` + Textlänge + 2 beschreibbare Bytes.
unsafe fn put_text(out: *mut u8, head: usize, text: &[u16]) {
    std::ptr::write_bytes(out, 0, head);
    if text.is_empty() {
        return;
    }
    let bytes = text.len() * 2;
    (out as *mut u16).write_unaligned(bytes as u16);
    (out as *mut u16).add(1).write_unaligned(bytes as u16 + 2);
    wow::put_ptr(out.add(wow::ptr_size()), out as usize + head);
    std::ptr::copy_nonoverlapping(text.as_ptr() as *const u8, out.add(head), bytes);
    std::ptr::write_bytes(out.add(head + bytes), 0, 2);
}

unsafe extern "win64" fn NtQueryObject(h: usize, class: u32, out: *mut u8, len: u32, ret: *mut u32) -> u32 {
    const BASIC: u32 = 0;
    const NAME: u32 = 1;
    const TYPE: u32 = 2;
    let Some((kind, access)) = describe(h) else { return STATUS_INVALID_HANDLE };
    let string = 2 * wow::ptr_size();
    let (head, text): (usize, Vec<u16>) = match class {
        BASIC => (56, Vec::new()),
        // Benannt sind bei uns nur Dateien; ein leerer Name heißt „ohne Namen“.
        NAME if kind == "File" => (string, fs::nt_path(h).unwrap_or_default().encode_utf16().collect()),
        NAME => (string, Vec::new()),
        TYPE => (string + 88, kind.encode_utf16().collect()),
        _ => return STATUS_INVALID_INFO_CLASS,
    };
    let need = if text.is_empty() { head } else { head + text.len() * 2 + 2 };
    if !ret.is_null() {
        ret.write_unaligned(need as u32);
    }
    if out.is_null() || (len as usize) < need || (class == BASIC && len as usize != need) {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    put_text(out, head, &text);
    if class == BASIC {
        for (i, v) in [0, access, 1, 1].into_iter().enumerate() {
            (out as *mut u32).add(i).write_unaligned(v);
        }
    }
    0
}

/// Fremde Prozesse halten wir nicht an: Bliebe der Aufrufer danach stehen, käme das angehaltene
/// Programm nie wieder zurück. Der Absturzmelder von Chromium (crashpad) ruft beide Funktionen ohne
/// Prüfung auf ihr Vorhandensein; mit einem Fehler verzichtet er auf seinen Bericht.
extern "win64" fn NtSuspendProcess(_process: usize) -> u32 {
    STATUS_NOT_SUPPORTED
}
extern "win64" fn NtResumeProcess(_process: usize) -> u32 {
    STATUS_NOT_SUPPORTED
}

pub fn exports() -> super::ExportTable {
    vec![
        ("NtQueryObject", NtQueryObject as *const () as usize),
        ("NtSuspendProcess", NtSuspendProcess as *const () as usize),
        ("NtResumeProcess", NtResumeProcess as *const () as usize),
    ]
}
