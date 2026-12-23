#![allow(non_snake_case)]
//! Job-Objekte (kernel32): Prozesse als Gruppe verwalten.
//!
//! Quellen: Microsoft-Dokumentation „Job Objects“, „SetInformationJobObject“,
//! „JOBOBJECT_BASIC_LIMIT_INFORMATION“, „JOBOBJECT_EXTENDED_LIMIT_INFORMATION“,
//! „JOBOBJECT_ASSOCIATE_COMPLETION_PORT“, „QueryInformationJobObject“.
//!
//! Umgesetzt: Zuordnung, gemeinsames Beenden (auch der Nachkommen), Beenden beim Schließen
//! (JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, auch am Programmende), Meldungen an einen Completion
//! Port, Abfragen. Echte Obergrenzen für Speicher, Rechenzeit oder Prozesszahl werden abgelehnt
//! statt still hingenommen (KI-PE-041). Jobs gelten nur innerhalb des anlegenden Prozesses.

use super::handles::{self, Object};
use super::kernel32::{Bool, FALSE, TRUE};
use super::sync;
use crate::{teb, wow};
use std::collections::HashMap;
use std::sync::Mutex;

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_MORE_DATA: u32 = 234;

const LIMIT_BREAKAWAY_OK: u32 = 0x800;
const LIMIT_SILENT_BREAKAWAY_OK: u32 = 0x1000;
const LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x400;
const LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

const MSG_ACTIVE_PROCESS_ZERO: u32 = 4;
const MSG_NEW_PROCESS: u32 = 6;
const MSG_EXIT_PROCESS: u32 = 7;

#[derive(Default)]
struct Job {
    limits: u32,
    /// laufende Prozesse
    pids: Vec<u32>,
    total: u32,
    port: Option<(usize, usize)>,
}

static JOBS: Mutex<Option<HashMap<usize, Job>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HashMap<usize, Job>) -> R) -> R {
    f(JOBS.lock().unwrap().get_or_insert_with(HashMap::new))
}

/// Nachkommen eines Prozesses laut /proc: Unter Windows gehören sie automatisch zum Job
pub(super) fn descendants(root: &[u32]) -> Vec<u32> {
    let mut parents: Vec<(u32, u32)> = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else { continue };
        // Der Name steht in Klammern und kann selbst Klammern enthalten: ab der letzten lesen
        let ppid = stat.rsplit(')').next().and_then(|r| r.split_whitespace().nth(1)).and_then(|p| p.parse().ok());
        parents.extend(ppid.map(|p| (pid, p)));
    }
    let mut all = root.to_vec();
    let mut i = 0;
    while i < all.len() {
        for &(pid, pp) in &parents {
            if pp == all[i] && !all.contains(&pid) {
                all.push(pid);
            }
        }
        i += 1;
    }
    all
}

fn kill(pids: &[u32], code: u32) {
    let own = std::process::id();
    let list: Vec<u32> = pids.iter().copied().filter(|&p| p != own).collect();
    for p in descendants(&list) {
        super::process::kill_with(p, code);
    }
    if pids.contains(&own) {
        super::kernel32::ExitProcess(code)
    }
}

/// CloseHandle auf den Job
pub(super) fn forget(h: usize) {
    if let Some(j) = with(|m| m.remove(&h)) {
        if j.limits & LIMIT_KILL_ON_JOB_CLOSE != 0 {
            // Der eigene Prozess schließt gerade selbst; nur die anderen beenden
            let own = std::process::id();
            kill(&j.pids.iter().copied().filter(|&p| p != own).collect::<Vec<_>>(), 0);
        }
    }
}

/// Programmende: Windows schließt alle Handles, also auch Jobs mit KILL_ON_JOB_CLOSE
extern "C" fn at_exit() {
    let Ok(mut g) = JOBS.try_lock() else { return };
    let own = std::process::id();
    let list: Vec<u32> = g
        .take()
        .into_iter()
        .flatten()
        .filter(|(_, j)| j.limits & LIMIT_KILL_ON_JOB_CLOSE != 0)
        .flat_map(|(_, j)| j.pids)
        .filter(|&p| p != own)
        .collect();
    drop(g);
    if !list.is_empty() {
        kill(&list, 0);
    }
}

fn notify(j: &Job, msg: u32, pid: u32) {
    if let Some((port, key)) = j.port {
        // Der Platz für lpOverlapped trägt die Prozess-ID
        super::aio::post(port, msg, key, pid as usize);
    }
}

fn add(j: &mut Job, pid: u32) {
    if !j.pids.contains(&pid) {
        j.pids.push(pid);
        j.total += 1;
        notify(j, MSG_NEW_PROCESS, pid);
    }
}

/// Neues Kind: gehört der eigene Prozess zu einem Job, gehört das Kind dazu
pub(super) fn child_started(pid: u32) {
    let own = std::process::id();
    with(|m| {
        for j in m.values_mut().filter(|j| j.pids.contains(&own) && j.limits & LIMIT_SILENT_BREAKAWAY_OK == 0) {
            add(j, pid);
        }
    });
}

pub(super) fn process_ended(pid: u32, _code: u32) {
    with(|m| {
        for j in m.values_mut().filter(|j| j.pids.contains(&pid)) {
            j.pids.retain(|&p| p != pid);
            notify(j, MSG_EXIT_PROCESS, pid);
            if j.pids.is_empty() {
                notify(j, MSG_ACTIVE_PROCESS_ZERO, 0);
            }
        }
    });
}

fn create(named: bool) -> usize {
    if named {
        eprintln!("nocta-pe: benannte Job-Objekte gelten nur in diesem Prozess (KI-PE-041)");
    }
    static HOOK: std::sync::Once = std::sync::Once::new();
    // SAFETY: Rückruf ohne Vorbedingungen
    HOOK.call_once(|| unsafe {
        libc::atexit(at_exit);
    });
    let h = handles::insert(Object::Job);
    with(|m| m.insert(h, Job::default()));
    teb::set_last_error(0);
    h
}
unsafe extern "win64" fn CreateJobObjectW(_sa: usize, name: *const u16) -> usize {
    create(!name.is_null() && *name != 0)
}
unsafe extern "win64" fn CreateJobObjectA(_sa: usize, name: *const u8) -> usize {
    create(!name.is_null() && *name != 0)
}

fn pid_of(process: usize) -> Option<u32> {
    if process == usize::MAX || process as u32 == u32::MAX {
        return Some(std::process::id());
    }
    sync::process_state(process).map(|s| s.0)
}

fn err(code: u32) -> Bool {
    teb::set_last_error(code);
    FALSE
}

extern "win64" fn AssignProcessToJobObject(job: usize, process: usize) -> Bool {
    let Some(pid) = pid_of(process) else { return err(ERROR_INVALID_HANDLE) };
    if sync::process_state(process).is_some_and(|s| s.1) {
        return err(ERROR_ACCESS_DENIED); // schon beendet
    }
    match with(|m| m.get_mut(&job).map(|j| add(j, pid))) {
        Some(()) => TRUE,
        None => err(ERROR_INVALID_HANDLE),
    }
}

extern "win64" fn TerminateJobObject(job: usize, code: u32) -> Bool {
    let Some(pids) = with(|m| m.get(&job).map(|j| j.pids.clone())) else { return err(ERROR_INVALID_HANDLE) };
    kill(&pids, code);
    TRUE
}

unsafe extern "win64" fn IsProcessInJob(process: usize, job: usize, out: *mut Bool) -> Bool {
    let Some(pid) = pid_of(process) else { return err(ERROR_INVALID_HANDLE) };
    if out.is_null() {
        return err(ERROR_INVALID_PARAMETER);
    }
    let r = with(|m| match job {
        0 => Some(m.values().any(|j| j.pids.contains(&pid))),
        h => m.get(&h).map(|j| j.pids.contains(&pid)),
    });
    let Some(r) = r else { return err(ERROR_INVALID_HANDLE) };
    out.write_unaligned(r as Bool);
    TRUE
}

/// Größen von BASIC_LIMIT_INFORMATION und EXTENDED_LIMIT_INFORMATION (x64, x86)
fn limit_sizes() -> (usize, usize) {
    if wow::active() {
        (48, 112)
    } else {
        (64, 144)
    }
}

unsafe extern "win64" fn SetInformationJobObject(job: usize, class: u32, info: *const u8, len: u32) -> Bool {
    let (basic, ext) = limit_sizes();
    match class {
        // JobObjectBasicLimitInformation, JobObjectExtendedLimitInformation: LimitFlags bei 16
        2 | 9 => {
            if info.is_null() || len as usize != if class == 2 { basic } else { ext } {
                return err(ERROR_BAD_LENGTH);
            }
            let flags = (info.add(16) as *const u32).read_unaligned();
            let known = LIMIT_BREAKAWAY_OK | LIMIT_SILENT_BREAKAWAY_OK | LIMIT_DIE_ON_UNHANDLED_EXCEPTION | LIMIT_KILL_ON_JOB_CLOSE;
            if flags & !known != 0 {
                eprintln!("nocta-pe: Job-Grenzen 0x{:x} werden nicht unterstützt (KI-PE-041)", flags & !known);
                return err(ERROR_NOT_SUPPORTED);
            }
            match with(|m| m.get_mut(&job).map(|j| j.limits = flags)) {
                Some(()) => TRUE,
                None => err(ERROR_INVALID_HANDLE),
            }
        }
        // JobObjectAssociateCompletionPortInformation { CompletionKey, CompletionPort }
        7 => {
            let ps = wow::ptr_size();
            if info.is_null() || len as usize != 2 * ps {
                return err(ERROR_BAD_LENGTH);
            }
            let (key, port) = (wow::get_ptr(info), wow::get_ptr(info.add(ps)));
            let done = with(|m| {
                m.get_mut(&job).map(|j| {
                    j.port = (port != 0).then_some((port, key));
                    // Schon zugeordnete Prozesse werden nachgemeldet
                    for &p in &j.pids {
                        notify(j, MSG_NEW_PROCESS, p);
                    }
                })
            });
            done.map_or_else(|| err(ERROR_INVALID_HANDLE), |()| TRUE)
        }
        _ => {
            eprintln!("nocta-pe: SetInformationJobObject, Klasse {class}: nicht unterstützt (KI-PE-041)");
            err(ERROR_NOT_SUPPORTED)
        }
    }
}

unsafe extern "win64" fn QueryInformationJobObject(job: usize, class: u32, out: *mut u8, len: u32, ret: *mut u32) -> Bool {
    let own = std::process::id();
    // 0 = Job des eigenen Prozesses
    let found = with(|m| {
        let j = if job != 0 { m.get(&job) } else { m.values().find(|j| j.pids.contains(&own)) };
        j.map(|j| (j.limits, j.pids.clone(), j.total))
    });
    let Some((limits, pids, total)) = found else {
        return err(if job == 0 { ERROR_ACCESS_DENIED } else { ERROR_INVALID_HANDLE });
    };
    let (basic, ext) = limit_sizes();
    let ps = wow::ptr_size();
    let mut b: Vec<u8> = match class {
        // Buchführung: vier Zeiten, dann PageFaults, TotalProcesses, ActiveProcesses, Terminated
        1 => {
            let mut b = vec![0u8; 48];
            b[36..40].copy_from_slice(&total.to_le_bytes());
            b[40..44].copy_from_slice(&(pids.len() as u32).to_le_bytes());
            b
        }
        2 | 9 => {
            let mut b = vec![0u8; if class == 2 { basic } else { ext }];
            b[16..20].copy_from_slice(&limits.to_le_bytes());
            b
        }
        // NumberOfAssignedProcesses, NumberOfProcessIdsInList, ProcessIdList[]
        3 => {
            let all = descendants(&pids);
            let mut b = Vec::new();
            b.extend((all.len() as u32).to_le_bytes());
            b.extend((all.len() as u32).to_le_bytes());
            for p in all {
                b.extend(&(p as u64).to_le_bytes()[..ps]);
            }
            b
        }
        _ => return err(ERROR_NOT_SUPPORTED),
    };
    let short = (len as usize) < b.len();
    if short && (class != 3 || (len as usize) < 8) || out.is_null() {
        return err(ERROR_BAD_LENGTH);
    }
    if short {
        b.truncate(8 + (len as usize - 8) / ps * ps);
        let n = ((b.len() - 8) / ps) as u32;
        b[4..8].copy_from_slice(&n.to_le_bytes());
    }
    std::ptr::copy_nonoverlapping(b.as_ptr(), out, b.len());
    if !ret.is_null() {
        ret.write_unaligned(b.len() as u32);
    }
    if short {
        return err(ERROR_MORE_DATA);
    }
    TRUE
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        CreateJobObjectW,
        CreateJobObjectA,
        AssignProcessToJobObject,
        TerminateJobObject,
        IsProcessInJob,
        SetInformationJobObject,
        QueryInformationJobObject,
    ]
}
