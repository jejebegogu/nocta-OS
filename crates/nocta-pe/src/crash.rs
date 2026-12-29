//! Absturzbericht für Windows-Programme: Bei einer unbehandelten Ausnahme hält eine Textdatei unter
//! `~/.local/state/nocta/windows/` Aufrufkette, Register und den Zustand des angesprochenen Speichers fest. So lässt sich
//! ein Absturz auf einem fremden Rechner auswerten, ohne ihn dort mit einem Mitschnitt wiederholen zu müssen. Der
//! Fehlerbericht der Einstellungen übernimmt die jüngsten Dateien. Speicherinhalte des Programms stehen nicht darin.

use crate::unwind::{self, Context};
use std::collections::VecDeque;
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// So viele Berichte bleiben liegen
const KEEP: usize = 5;
const FRAMES: usize = 40;
const REGISTERS: [&str; 16] =
    ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];

/// Zuletzt freigegebene Bereiche (Beginn, Länge, womit, Thread): beantwortet, ob ein Zugriff verschwundenem Speicher galt
static FREED: Mutex<VecDeque<(usize, usize, &'static str, u32)>> = Mutex::new(VecDeque::new());

pub fn freed(base: usize, len: usize, how: &'static str) {
    let tid = crate::win::sync::tid();
    let mut f = FREED.lock().unwrap();
    if f.len() == 512 {
        f.pop_front();
    }
    f.push_back((base, len, how, tid));
}

/// „modul.dll+0x12ab“ oder die blanke Adresse
fn place(addr: usize) -> String {
    match crate::modules::containing(addr) {
        Some(m) => format!("{}+0x{:x}", m.name, addr - m.base),
        None => match program() {
            (name, base, size) if (base..base + size).contains(&addr) => format!("{name}+0x{:x}", addr - base),
            _ => format!("0x{addr:x}"),
        },
    }
}

/// Das Programm selbst (Dateiname, Basis, Größe); es steht nicht unter den Modulen
fn program() -> (String, usize, usize) {
    let base = *crate::win::kernel32::MAIN_IMAGE.lock().unwrap();
    let path = crate::win::fs::EXE_PATH.lock().unwrap().clone();
    let name = path.as_deref().and_then(|p| p.file_name()).map_or_else(|| "programm.exe".into(), |n| n.to_string_lossy().into_owned());
    if base == 0 {
        return (name, 0, 0);
    }
    // SAFETY: geladenes Image; e_lfanew zeigt auf den PE-Kopf, SizeOfImage steht für 32 und 64 Bit an derselben Stelle
    let size = unsafe { ((base + ((base + 0x3C) as *const u32).read_unaligned() as usize + 24 + 56) as *const u32).read_unaligned() };
    (name, base, size as usize)
}

/// Aufrufkette des Programms ab `ctx`; endet, wo es unseren eigenen Code verlässt
fn frames(ctx: &Context) -> Vec<usize> {
    let mut cur = ctx.clone();
    let mut out = vec![cur.rip() as usize];
    while out.len() < FRAMES {
        let before = cur.rsp();
        // SAFETY: Zustand im Programmcode. Der Stack wird vorher auf Lesbarkeit geprüft.
        if crate::win::seh::read_safe(before as usize, &mut [0u8; 8]).is_none() || unsafe { unwind::step(0, &mut cur) }.is_none() {
            break;
        }
        if cur.rip() == 0 || cur.rsp() <= before {
            break;
        }
        out.push(cur.rip() as usize);
    }
    out
}

/// Was an `addr` liegt: die Einblendung selbst oder ihre Nachbarn, dazu die letzte Freigabe
fn memory(addr: usize, maps: &str) -> String {
    let mut s = String::new();
    let (mut below, mut above) = (None, None);
    for l in maps.lines() {
        let mut it = l.split_whitespace();
        let Some((a, b)) = it.next().and_then(|r| r.split_once('-')) else { continue };
        let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else { continue };
        let rights = it.next().unwrap_or("");
        // Nur der Dateiname: Pfade verraten, was der Nutzer offen hat
        let file = it.nth(3).and_then(|p| p.rsplit('/').next()).unwrap_or("");
        let text = format!("0x{a:x}–0x{b:x} {rights} {file}").trim_end().to_string();
        if b <= addr {
            below = Some(text);
        } else if a > addr {
            above = Some(text);
            break;
        } else {
            let _ = writeln!(s, "  liegt in {text}");
        }
    }
    if s.is_empty() {
        let _ = writeln!(s, "  nicht belegt; darunter {}, darüber {}", below.unwrap_or_default(), above.unwrap_or_default());
    }
    if let Ok(f) = FREED.try_lock() {
        for (base, len, how, tid) in f.iter().rev().filter(|(b, l, ..)| (*b..*b + *l).contains(&addr)).take(3) {
            let _ = writeln!(s, "  freigegeben mit {how}: 0x{base:x}, {len} Bytes, von Thread {tid}");
        }
    }
    s
}

/// Bericht als Text. `ctx` fehlt bei 32-Bit-Programmen, `target` ist die angesprochene Adresse.
fn text(what: &str, target: Option<usize>, ctx: Option<&Context>) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "{what}\nThread {}", crate::win::sync::tid());
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    if let Some(a) = target {
        let _ = write!(s, "\nSpeicher bei 0x{a:x}\n{}", memory(a, &maps));
    }
    if let Some(ctx) = ctx {
        s.push_str("\nAufrufkette\n");
        for f in frames(ctx) {
            let _ = writeln!(s, "  {}", place(f));
        }
        s.push_str("\nRegister\n");
        for (i, name) in REGISTERS.iter().enumerate() {
            let _ = writeln!(s, "  {name} {}", place(ctx.reg(i as u8) as usize));
        }
    }
    s
}

/// „2026-12-28-231500“, sortiert nach Zeit
fn local_time() -> String {
    // SAFETY: Ausgabe in eigene Puffer passender Größe
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        let mut buf = [0u8; 32];
        let n = libc::strftime(buf.as_mut_ptr() as *mut _, buf.len(), c"%Y-%m-%d-%H%M%S".as_ptr(), &tm);
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }
}

fn dir() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(state.join("nocta/windows"))
}

/// Schreibt den Bericht und räumt ältere weg
pub fn record(what: &str, target: Option<usize>, ctx: Option<&Context>) -> Option<PathBuf> {
    let dir = dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let exe = program().0;
    let now = local_time();
    // SAFETY: getpid ist immer erlaubt
    let path = dir.join(format!("{now}-{exe}-{}.txt", unsafe { libc::getpid() }));
    std::fs::write(&path, format!("{exe}, {now}\n{}", text(what, target, ctx))).ok()?;
    let mut old: Vec<PathBuf> =
        std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
    old.sort();
    for p in old.iter().rev().skip(KEEP) {
        let _ = std::fs::remove_file(p);
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_names_neighbours_and_the_last_release() {
        let maps = "1000-2000 rw-p 00000000 00:00 0\n5000-6000 r--p 00000000 08:01 7 /home/ich/geheim/schrift.ttf\n";
        assert_eq!(memory(0x5004, maps), "  liegt in 0x5000–0x6000 r--p schrift.ttf\n");
        assert!(memory(0x3000, maps).contains("nicht belegt; darunter 0x1000–0x2000 rw-p, darüber 0x5000–0x6000"));
        freed(0x7777_0000, 0x1000, "VirtualFree");
        assert!(memory(0x7777_0004, maps).contains("freigegeben mit VirtualFree: 0x77770000, 4096 Bytes"));
    }
}
