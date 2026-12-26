//! Ereignisse der Browser-Komponente (`DWebBrowserEvents2`): Das Programm meldet einen Empfänger an, Nocta ruft ihn über
//! `IDispatch::Invoke`.
//!
//! Quellen: Microsoft-Dokumentation „DWebBrowserEvents2“, „IConnectionPoint“, „DISPPARAMS“ (Argumente stehen rückwärts).

use super::super::oleaut32::{put_object, put_reference, variant_bytes, VT_BOOL, VT_DISPATCH, VT_VARIANT};
use super::*;
use crate::win::dispatch::IDISPATCH;
use std::sync::atomic::AtomicU32;

const IEVENTS: Iid = guid(0xeab2_2ac2, 0x30c1, 0x11cf, 0xa7eb_0000_c05b_ae0b);
const IEVENTS2: Iid = guid(0x34a7_15a0, 0x6587, 0x11d0, 0x924a_0020_afc7_ac4d);
const INOTIFY: Iid = guid(0x9bfb_bc02, 0xeff1, 0x101a, 0x84ed_00aa_0034_1d07);
const IPOINT: Iid = guid(0xb196_b286, 0xbab4, 0x101a, 0xb69c_00aa_0034_1d07);
const CONNECT_E_NOCONNECTION: HResult = 0x8004_0200_u32 as i32;
const CONNECT_E_CANNOTCONNECT: HResult = 0x8004_0202_u32 as i32;

// Nummern der Ereignisse
pub const DOWNLOAD_COMPLETE: i32 = 104;
const DOWNLOAD_BEGIN: i32 = 106;
pub const TITLE_CHANGE: i32 = 113;
const BEFORE_NAVIGATE: i32 = 250;
pub const NAVIGATE_COMPLETE: i32 = 252;
pub const DOCUMENT_COMPLETE: i32 = 259;
pub const WINDOW_CLOSING: i32 = 263;
const NAVIGATE_ERROR: i32 = 271;
pub const NEW_WINDOW3: i32 = 273;

pub enum Arg {
    Object(usize),
    Text(String),
    Bool(bool),
    Int(i32),
    /// Verweis auf ein VARIANT
    RefText(String),
    RefInt(i32),
    RefNothing,
    RefBytes(Vec<u8>),
    /// Verweis auf einen Wahrheitswert, den der Empfänger setzen darf
    Cancel(bool),
    /// Verweis auf ein Objekt, das der Empfänger setzen darf; der Verweis geht an uns
    RefObject(usize),
}

/// Ein Ereignis an alle Empfänger; `args` in der Reihenfolge der Dokumentation, danach mit ihren Antworten
pub fn fire(c: &Control, id: i32, args: &mut [Arg]) {
    let sinks: Vec<Ref> = c.s().sinks.iter().filter(|s| s.1 != INOTIFY).map(|s| s.2.clone()).collect();
    for s in sinks {
        // SAFETY: gehaltener IDispatch-Zeiger, Aufruf im Thread des Programms
        unsafe { invoke_event(s.ptr(), id, args) };
    }
}
unsafe fn invoke_event(sink: usize, id: i32, args: &mut [Arg]) {
    let (n, size) = (args.len(), variant_bytes());
    // Erst die Argumente (rückwärts), dahinter je ein VARIANT oder Wert, auf den sie verweisen
    let b = Block::new(2 * n * size + 1);
    for (i, a) in args.iter().enumerate() {
        let (v, inner) = (b.at((n - 1 - i) * size), b.at((n + i) * size));
        match a {
            Arg::Object(p) => put_object(v, Ref::new(*p).into_raw()),
            Arg::Text(t) => drop(put_plain(v, Plain::Text(t))),
            Arg::Bool(x) => drop(put_plain(v, Plain::Bool(*x))),
            Arg::Int(x) => drop(put_plain(v, Plain::Int(*x))),
            Arg::RefText(t) => drop(put_plain(inner, Plain::Text(t))),
            Arg::RefInt(x) => drop(put_plain(inner, Plain::Int(*x))),
            Arg::RefBytes(x) => drop(oleaut32::put_bytes(inner, x)),
            Arg::RefNothing => {}
            Arg::Cancel(x) => {
                (inner as *mut i16).write_unaligned(-(*x as i16));
                put_reference(v, VT_BOOL, inner);
            }
            Arg::RefObject(p) => {
                wow::put_ptr(inner, *p);
                put_reference(v, VT_DISPATCH, inner);
            }
        }
        if matches!(a, Arg::RefText(_) | Arg::RefInt(_) | Arg::RefBytes(_) | Arg::RefNothing) {
            put_reference(v, VT_VARIANT, inner);
        }
    }
    invoke(sink, id, METHOD, b.at(0), n, 0, None);
    for (i, a) in args.iter_mut().enumerate() {
        let (v, inner) = (b.at((n - 1 - i) * size), b.at((n + i) * size));
        match a {
            Arg::Cancel(x) => *x = (inner as *const i16).read_unaligned() != 0,
            Arg::RefObject(p) => *p = wow::get_ptr(inner),
            Arg::RefText(_) | Arg::RefInt(_) | Arg::RefBytes(_) => drop(oleaut32::VariantClear(inner)),
            Arg::RefNothing => {}
            _ => drop(oleaut32::VariantClear(v)),
        }
    }
}

pub const METHOD: u32 = 1;
pub const PROPERTY_GET: u32 = 2;
pub const PROPERTY_PUT: u32 = 4;
/// IDispatch::Invoke mit `n` Argumenten ab `args` (rückwärts); `named` davon benannt (Zuweisung an eine Eigenschaft)
pub unsafe fn invoke(obj: usize, id: i32, how: u32, args: *const u8, n: usize, named: usize, result: Option<*mut u8>) -> HResult {
    const DISPID_PROPERTYPUT: i32 = -3;
    let p = wow::ptr_size();
    // DISPPARAMS, IID_NULL, Nummer des benannten Arguments, EXCEPINFO, Nummer des falschen Arguments
    let b = Block::new(160);
    let (params, iid, put, info, wrong) = (b.at(0), b.at(32), b.at(48), b.at(56), b.at(152));
    (put as *mut i32).write_unaligned(DISPID_PROPERTYPUT);
    wow::put_ptr(params, if n == 0 { 0 } else { args as usize });
    wow::put_ptr(params.add(p), if named == 0 { 0 } else { put as usize });
    (params.add(2 * p) as *mut [u32; 2]).write_unaligned([n as u32, named as u32]);
    let r = result.map_or(0, |r| r as usize);
    let list = [obj, id as usize, iid as usize, 0x409, how as usize, params as usize, r, info as usize, wrong as usize];
    let stack = Block::new(9 * p);
    for (i, a) in list.iter().enumerate() {
        wow::put_ptr(stack.at(i * p), *a);
    }
    let f = wow::get_ptr((wow::get_ptr(obj as *const u8) as *const u8).add(6 * p));
    let e = wow::call_with_stack(f, stack.at(0), 9).0 as i32;
    // EXCEPINFO: zwei Zahlen, drei Texte
    for i in 0..3 {
        super::super::oleaut32::SysFreeString(wow::get_ptr(info.add(if p == 8 { 8 } else { 4 } + i * p)) as *mut u16);
    }
    e
}

/// BeforeNavigate2: Darf die Seite geladen werden?
pub fn before(c: &Control, url: &str, headers: &[(String, String)], body: &[u8]) -> bool {
    let lines: String = headers.iter().map(|(n, v)| format!("{n}: {v}\r\n")).collect();
    let mut a = [
        Arg::Object(c.me()),
        Arg::RefText(url.into()),
        Arg::RefInt(0),
        Arg::RefNothing,
        if body.is_empty() { Arg::RefNothing } else { Arg::RefBytes(body.to_vec()) },
        if lines.is_empty() { Arg::RefNothing } else { Arg::RefText(lines) },
        Arg::Cancel(false),
    ];
    fire(c, BEFORE_NAVIGATE, &mut a);
    let go = !matches!(a[6], Arg::Cancel(true));
    trace(if go { "lädt" } else { "lädt auf Wunsch des Programms nicht" }, url);
    if go {
        {
            let mut s = c.s();
            s.busy = true;
            s.ready = LOADING;
        }
        fire(c, DOWNLOAD_BEGIN, &mut []);
    }
    go
}
pub fn failed(c: &Control, url: &str, code: i32) {
    let mut a = [Arg::Object(c.me()), Arg::RefText(url.into()), Arg::RefNothing, Arg::RefInt(code), Arg::Cancel(false)];
    fire(c, NAVIGATE_ERROR, &mut a);
}

// ---- Anmeldung (IConnectionPointContainer, IConnectionPoint) -------------------------------------------------

interface!(pub POINTS, [IPOINTS], { nope => b"ww", find => b"www" });
interface!(POINT, [IPOINT], { interface_id => b"ww", owner => b"ww", connect => b"www", disconnect => b"ww", nope => b"ww" });
struct Point {
    control: Ref,
    iid: Iid,
}
impl Class for Point {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&POINT] }
    }
}
unsafe extern "win64" fn find(this: usize, iid: *const Iid, to: *mut u8) -> HResult {
    if iid.is_null() || to.is_null() {
        return E_POINTER;
    }
    let iid = iid.read_unaligned();
    if ![IEVENTS, IEVENTS2, INOTIFY, IDISPATCH].contains(&iid) {
        return fail(to, CONNECT_E_NOCONNECTION);
    }
    super::super::gfx::com::give(to, Point { control: Ref::new(control(this).me()), iid })
}
unsafe extern "win64" fn interface_id(this: usize, to: *mut Iid) -> HResult {
    out(to, data::<Point>(this).iid)
}
unsafe extern "win64" fn owner(this: usize, to: *mut u8) -> HResult {
    data::<Point>(this).control.query(&IPOINTS).map_or(fail(to, E_FAIL), |p| {
        p.put(to);
        S_OK
    })
}
unsafe extern "win64" fn connect(this: usize, sink: usize, cookie: *mut u32) -> HResult {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if sink == 0 || cookie.is_null() {
        return E_POINTER;
    }
    cookie.write_unaligned(0);
    let p = data::<Point>(this);
    // Viele Empfänger bieten nur IDispatch an
    let sink = Ref::new(sink);
    let Some(sink) = sink.query(&p.iid).or_else(|| sink.query(&IDISPATCH)) else { return CONNECT_E_CANNOTCONNECT };
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    control(p.control.ptr()).s().sinks.push((n, p.iid, sink));
    out(cookie, n)
}
unsafe extern "win64" fn disconnect(this: usize, cookie: u32) -> HResult {
    let gone = {
        let mut s = control(data::<Point>(this).control.ptr()).s();
        s.sinks.iter().position(|e| e.0 == cookie).map(|i| s.sinks.remove(i))
    };
    // Release des Programms erst ohne die Sperre
    gone.map_or(CONNECT_E_NOCONNECTION, |_| S_OK)
}
