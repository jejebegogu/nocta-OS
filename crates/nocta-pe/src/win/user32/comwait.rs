#![allow(non_snake_case)]
//! CoWaitForMultipleHandles: auf Objekte warten, ohne dass Fenster und Aufrufe des Threads stehen bleiben.
//!
//! Von anderen Threads geschickte Nachrichten (SendMessage) laufen währenddessen weiter. Eingereihte Nachrichten bleiben
//! liegen, außer das Programm verlangt sie mit COWAIT_DISPATCH_WINDOW_MESSAGES. Quelle: Microsoft-Dokumentation
//! „CoWaitForMultipleHandles“ und „COWAIT_FLAGS“.

use super::*;
use crate::win::sync;

const WAITALL: u32 = 1;
const ALERTABLE: u32 = 2;
const INPUTAVAILABLE: u32 = 4;
const DISPATCH_WINDOW_MESSAGES: u32 = 0x10;
/// Alle Schalter; 8 (COWAIT_DISPATCH_CALLS) gilt nur für ASTA und wird sonst übergangen
const KNOWN: u32 = 0x1F;

const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const RPC_E_NO_SYNC: i32 = 0x8001_0120_u32 as i32;
const RPC_S_CALLPENDING: i32 = 0x8001_0115_u32 as i32;
const WAIT_TIMEOUT: u32 = 0x102;
const WAIT_FAILED: u32 = u32::MAX;
const WAIT_IO_COMPLETION: u32 = 0xC0;

pub(in crate::win) unsafe extern "win64" fn CoWaitForMultipleHandles(flags: u32, ms: u32, n: u32, hs: *const u8, index: *mut u32) -> i32 {
    if hs.is_null() || index.is_null() || flags & !KNOWN != 0 {
        return E_INVALIDARG;
    }
    index.write_unaligned(0);
    if n == 0 {
        return RPC_E_NO_SYNC;
    }
    let ps = crate::wow::ptr_size();
    let v: Vec<usize> = (0..n as usize).map(|i| crate::wow::get_ptr(hs.add(i * ps))).collect();
    let done = |r: u32| {
        index.write_unaligned(r);
        0
    };
    let ready = || match sync::wait(&v, flags & WAITALL != 0, 0) {
        WAIT_TIMEOUT => None,
        WAIT_FAILED => Some(0x8007_0000_u32 as i32 | crate::teb::last_error() as i32),
        r => Some(done(r)),
    };
    let deadline = (ms != u32::MAX).then(|| Instant::now() + Duration::from_millis(ms as u64));
    let _waiting = ObjectWaiter::new();
    loop {
        if flags & ALERTABLE != 0 && sync::run_apcs() {
            return done(WAIT_IO_COMPLETION);
        }
        if let Some(r) = ready() {
            return r;
        }
        dispatch_sent();
        // Das Nachsehen leert auch den Wecker; was danach eintrifft, weckt wieder
        if let Some(m) = try_get(0, 0, 0, false) {
            if flags & INPUTAVAILABLE != 0 {
                return done(n);
            }
            // WM_QUIT gehört der Nachrichtenschleife des Programms
            if flags & DISPATCH_WINDOW_MESSAGES != 0 && m.message != WM_QUIT {
                let mut msg: MSG = std::mem::zeroed();
                if PeekMessageW(&mut msg, 0, 0, 0, 1) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                continue;
            }
        }
        // Zwischen Prüfen und Leeren kann ein Objekt signalisiert worden sein
        if let Some(r) = ready() {
            return r;
        }
        let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        if left == Some(Duration::ZERO) {
            return RPC_S_CALLPENDING;
        }
        let step = Duration::from_secs(1);
        wait_for_message_for(Some(left.map_or(step, |l| l.min(step))));
    }
}
