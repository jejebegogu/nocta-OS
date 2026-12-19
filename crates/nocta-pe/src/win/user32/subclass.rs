//! comctl32: Fenster-Unterklassen (SetWindowSubclass, GetWindowSubclass, RemoveWindowSubclass,
//! DefSubclassProc; Ordinale 410–413).
//!
//! Quelle: Microsoft-Dokumentation „Subclassing Controls“ und die vier Funktionsseiten.
//! Beim ersten SetWindowSubclass ersetzt `subclass_proc` die Fensterprozedur; die ursprüngliche
//! wird gemerkt. Die zuletzt eingetragene Unterklasse läuft zuerst, DefSubclassProc reicht an die
//! nächst ältere weiter und am Ende an die ursprüngliche Prozedur. Die aktuelle Tiefe steht je
//! Faden auf einem Stapel, so dass verschachtelte Nachrichten (SendMessage aus einer
//! Unterklasse) richtig weitergereicht werden.

#![allow(non_snake_case)]

use super::wow32::{call_proc, call_proc_ex, with_native_lp};
use super::{get_long, set_long, GWLP_WNDPROC};
use crate::win::kernel32::{Bool, FALSE, TRUE};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

const WM_NCDESTROY: u32 = 0x82;

#[derive(Clone, Copy)]
struct Entry {
    pfn: usize,
    id: usize,
    data: usize,
}

struct Chain {
    orig: usize,
    list: Vec<Entry>,
}

static CHAINS: Mutex<Option<HashMap<usize, Chain>>> = Mutex::new(None);

thread_local! {
    /// (Fenster, Index der gerade laufenden Unterklasse)
    static DEPTH: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
}

fn chains<R>(f: impl FnOnce(&mut HashMap<usize, Chain>) -> R) -> R {
    let mut g = CHAINS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new))
}

fn our_proc() -> usize {
    subclass_proc as *const () as usize
}

/// Ruft die Unterklasse mit Index `i` auf bzw. – ohne Eintrag – die ursprüngliche Prozedur.
fn dispatch(hwnd: usize, i: Option<usize>, msg: u32, wp: usize, lp: isize) -> isize {
    let (entry, orig) = chains(|c| match c.get(&hwnd) {
        Some(ch) => (i.and_then(|i| ch.list.get(i).copied()), ch.orig),
        None => (None, 0),
    });
    let Some(e) = entry else {
        if orig == 0 {
            return super::DefWindowProcW(hwnd, msg, wp, lp);
        }
        return call_proc(orig, hwnd, msg, wp, lp);
    };
    DEPTH.with(|d| d.borrow_mut().push((hwnd, i.unwrap())));
    let r = call_proc_ex(e.pfn, hwnd, msg, wp, lp, Some((e.id, e.data)));
    DEPTH.with(|d| d.borrow_mut().pop());
    r
}

extern "win64" fn subclass_proc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let top = chains(|c| c.get(&hwnd).and_then(|ch| ch.list.len().checked_sub(1)));
    let r = dispatch(hwnd, top, msg, wp, lp);
    if msg == WM_NCDESTROY {
        chains(|c| c.remove(&hwnd));
    }
    r
}

pub(super) extern "win64" fn SetWindowSubclass(hwnd: usize, pfn: usize, id: usize, data: usize) -> Bool {
    if pfn == 0 || !super::is_window(hwnd) {
        return FALSE;
    }
    let cur = get_long(hwnd, GWLP_WNDPROC) as usize;
    let ours = our_proc();
    // Hat das Fenster schon eine Kette, kommt nur der Eintrag dazu. Hat das Programm die
    // Prozedur danach selbst ersetzt (und ruft unsere per CallWindowProc weiter), bleibt das
    // so – sonst entstünde eine Schleife.
    let fresh = chains(|c| {
        let fresh = !c.contains_key(&hwnd);
        let ch = c.entry(hwnd).or_insert(Chain { orig: cur, list: Vec::new() });
        match ch.list.iter_mut().find(|e| e.pfn == pfn && e.id == id) {
            Some(e) => e.data = data,
            None => ch.list.push(Entry { pfn, id, data }),
        }
        fresh
    });
    if fresh && cur != ours {
        set_long(hwnd, GWLP_WNDPROC, ours as isize, 8);
    }
    TRUE
}

pub(super) extern "win64" fn GetWindowSubclass(hwnd: usize, pfn: usize, id: usize, data: *mut usize) -> Bool {
    let hit = chains(|c| c.get(&hwnd).and_then(|ch| ch.list.iter().find(|e| e.pfn == pfn && e.id == id).map(|e| e.data)));
    if !data.is_null() {
        // SAFETY: data ist laut Vertrag ein beschreibbarer DWORD_PTR (oder NULL)
        unsafe { crate::wow::put_ptr(data as *mut u8, hit.unwrap_or(0)) };
    }
    if hit.is_some() {
        TRUE
    } else {
        FALSE
    }
}

pub(super) extern "win64" fn RemoveWindowSubclass(hwnd: usize, pfn: usize, id: usize) -> Bool {
    let (found, empty, orig) = chains(|c| {
        let Some(ch) = c.get_mut(&hwnd) else { return (false, false, 0) };
        let n = ch.list.len();
        ch.list.retain(|e| !(e.pfn == pfn && e.id == id));
        (ch.list.len() != n, ch.list.is_empty(), ch.orig)
    });
    if !found {
        return FALSE;
    }
    // Läuft gerade keine Nachricht durch die Kette, kann die ursprüngliche Prozedur zurück.
    let busy = DEPTH.with(|d| d.borrow().iter().any(|&(h, _)| h == hwnd));
    if empty && !busy && get_long(hwnd, GWLP_WNDPROC) as usize == our_proc() {
        set_long(hwnd, GWLP_WNDPROC, orig as isize, 8);
        chains(|c| c.remove(&hwnd));
    }
    TRUE
}

pub(super) extern "win64" fn DefSubclassProc(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let cur = DEPTH.with(|d| d.borrow().iter().rev().find(|&&(h, _)| h == hwnd).map(|&(_, i)| i));
    // Nach einem Entfernen während des Aufrufs kann der Index zu groß sein: begrenzen.
    let next = cur.and_then(|i| i.checked_sub(1)).map(|i| {
        let n = chains(|c| c.get(&hwnd).map_or(0, |ch| ch.list.len()));
        i.min(n.saturating_sub(1))
    });
    let next = next.filter(|_| chains(|c| c.get(&hwnd).is_some_and(|ch| !ch.list.is_empty())));
    with_native_lp(msg, lp, |lp| dispatch(hwnd, next, msg, wp, lp))
}

pub fn exports() -> crate::win::ExportTable {
    vec![
        ("SetWindowSubclass", SetWindowSubclass as *const () as usize),
        ("GetWindowSubclass", GetWindowSubclass as *const () as usize),
        ("RemoveWindowSubclass", RemoveWindowSubclass as *const () as usize),
        ("DefSubclassProc", DefSubclassProc as *const () as usize),
    ]
}
