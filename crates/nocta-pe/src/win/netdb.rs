#![allow(non_snake_case)]
//! ws2_32.dll: ältere Namensdienste (getservbyname, getprotobyname, gethostbyaddr …).
//!
//! Quellen: Microsoft-Dokumentation „SERVENT“, „PROTOENT“, „HOSTENT“. Das Ergebnis liegt wie
//! unter Windows in einem Puffer je Thread, den der nächste Aufruf überschreibt.

use crate::{teb, wow};
use std::cell::RefCell;
use std::ffi::CStr;

const WSANO_DATA: u32 = 11004;
const WSAHOST_NOT_FOUND: u32 = 11001;
const WSAEFAULT: u32 = 10014;

thread_local! {
    /// Vorgänger bleibt bis zum nächsten Aufruf gültig; u64 für die Ausrichtung
    static RESULT: RefCell<Box<[u64]>> = RefCell::new(Box::new([]));
}

enum Field {
    Str(String),
    /// Leere, mit NULL abgeschlossene Liste
    Empty,
    /// Liste von Adressen
    List(Vec<Vec<u8>>),
    Short(u16),
}

/// Struktur aus Zeigern und Zahlen samt Inhalt in einem Block
fn publish(fields: &[Field]) -> usize {
    let ps = wow::ptr_size();
    // 1. Größe des Kopfs
    let mut head: usize = 0;
    let mut at = Vec::new();
    for f in fields {
        let n = if matches!(f, Field::Short(_)) { 2 } else { ps };
        head = head.next_multiple_of(n);
        at.push(head);
        head += n;
    }
    head = head.next_multiple_of(ps);
    let extra: usize = fields
        .iter()
        .map(|f| match f {
            Field::Str(s) => s.len() + 1 + ps,
            Field::Empty => 2 * ps,
            Field::List(l) => (l.len() + 2) * ps + l.iter().map(|a| a.len().next_multiple_of(ps)).sum::<usize>(),
            Field::Short(_) => 0,
        })
        .sum();
    let mut b = vec![0u64; (head + extra).div_ceil(8) + 1].into_boxed_slice();
    let base = b.as_mut_ptr() as usize;
    let mut end = head;
    // SAFETY: alle Schreibzugriffe liegen in der oben berechneten Größe
    unsafe {
        for (f, &o) in fields.iter().zip(&at) {
            end = end.next_multiple_of(ps);
            match f {
                Field::Short(v) => ((base + o) as *mut u16).write_unaligned(*v),
                Field::Str(s) => {
                    std::ptr::copy_nonoverlapping(s.as_ptr(), (base + end) as *mut u8, s.len());
                    wow::put_ptr((base + o) as *mut u8, base + end);
                    end += s.len() + 1;
                }
                Field::Empty => {
                    wow::put_ptr((base + o) as *mut u8, base + end);
                    end += ps;
                }
                Field::List(l) => {
                    wow::put_ptr((base + o) as *mut u8, base + end);
                    let slots = end;
                    end += (l.len() + 1) * ps;
                    for (i, a) in l.iter().enumerate() {
                        std::ptr::copy_nonoverlapping(a.as_ptr(), (base + end) as *mut u8, a.len());
                        wow::put_ptr((base + slots + i * ps) as *mut u8, base + end);
                        end += a.len().next_multiple_of(ps);
                    }
                }
            }
        }
    }
    RESULT.with(|r| *r.borrow_mut() = b);
    base
}

fn text(p: *const libc::c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: nullterminierte Zeichenkette der C-Bibliothek
    unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() }
}
fn none(code: u32) -> usize {
    teb::set_last_error(code);
    0
}

/// SERVENT: x64 mit s_proto vor s_port, x86 umgekehrt
unsafe fn service(s: *mut libc::servent) -> usize {
    if s.is_null() {
        return none(WSANO_DATA);
    }
    let (name, proto, port) = (Field::Str(text((*s).s_name)), Field::Str(text((*s).s_proto)), Field::Short((*s).s_port as u16));
    if wow::active() {
        publish(&[name, Field::Empty, port, proto])
    } else {
        publish(&[name, Field::Empty, proto, port])
    }
}
unsafe extern "win64" fn getservbyname(name: *const u8, proto: *const u8) -> usize {
    if name.is_null() {
        return none(WSAEFAULT);
    }
    service(libc::getservbyname(name as *const _, proto as *const _))
}
unsafe extern "win64" fn getservbyport(port: i32, proto: *const u8) -> usize {
    service(libc::getservbyport(port as u16 as i32, proto as *const _))
}

unsafe fn protocol(p: *mut libc::protoent) -> usize {
    if p.is_null() {
        return none(WSANO_DATA);
    }
    publish(&[Field::Str(text((*p).p_name)), Field::Empty, Field::Short((*p).p_proto as u16)])
}
unsafe extern "win64" fn getprotobyname(name: *const u8) -> usize {
    if name.is_null() {
        return none(WSAEFAULT);
    }
    protocol(libc::getprotobyname(name as *const _))
}
unsafe extern "win64" fn getprotobynumber(n: i32) -> usize {
    protocol(libc::getprotobynumber(n))
}

/// HOSTENT { name, aliases, short addrtype, short length, addr_list }
unsafe extern "win64" fn gethostbyaddr(addr: *const u8, len: i32, family: i32) -> usize {
    if addr.is_null() {
        return none(WSAEFAULT);
    }
    let mut st: libc::sockaddr_storage = std::mem::zeroed();
    let (n, sl) = match (family, len) {
        (2, 4) => {
            st.ss_family = libc::AF_INET as u16;
            std::ptr::copy_nonoverlapping(addr, (&mut st as *mut _ as *mut u8).add(4), 4);
            (4, 16)
        }
        (23, 16) => {
            st.ss_family = libc::AF_INET6 as u16;
            std::ptr::copy_nonoverlapping(addr, (&mut st as *mut _ as *mut u8).add(8), 16);
            (16, 28)
        }
        _ => return none(WSAEFAULT),
    };
    let mut host = [0 as libc::c_char; 1025];
    let r = libc::getnameinfo(&st as *const _ as *const _, sl, host.as_mut_ptr(), 1025, std::ptr::null_mut(), 0, libc::NI_NAMEREQD);
    if r != 0 {
        return none(WSAHOST_NOT_FOUND);
    }
    let a = std::slice::from_raw_parts(addr, n).to_vec();
    publish(&[Field::Str(text(host.as_ptr())), Field::Empty, Field::Short(family as u16), Field::Short(n as u16), Field::List(vec![a])])
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![getservbyname, getservbyport, getprotobyname, getprotobynumber, gethostbyaddr]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn aufbau() {
        let p = publish(&[Field::Str("tcp".into()), Field::Empty, Field::Short(6), Field::List(vec![vec![1, 2, 3, 4]])]);
        // SAFETY: gerade aufgebauter Block (64-Bit-Aufbau)
        unsafe {
            let q = |o: usize| *((p + o) as *const usize);
            assert_eq!(CStr::from_ptr(q(0) as *const _), CString::new("tcp").unwrap().as_c_str());
            assert_eq!(*(q(8) as *const usize), 0);
            assert_eq!(*((p + 16) as *const u16), 6);
            assert_eq!(*(*(q(24) as *const usize) as *const [u8; 4]), [1, 2, 3, 4]);
            assert_eq!(*((q(24) + 8) as *const usize), 0);
        }
    }
}
