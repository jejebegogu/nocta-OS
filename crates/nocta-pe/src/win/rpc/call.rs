//! Ausführung der Prozedurbeschreibungen von MIDL (Betriebsart /Oif): Beim Aufrufer werden die Argumente vom Stapel
//! gepackt, beim Dienst daraus wieder ein Stapel gebaut und die Prozedur des Programms gerufen.
//!
//! Quellen: Microsoft-Dokumentation „The Header“ und „The -Oif Parameter Descriptors“ (RPC NDR Interpreter Format
//! Strings), „NdrClientCall2“, „NdrServerCall2“, „RPC_MESSAGE“ und „MIDL_STUB_DESC“.

use super::ndr::{is_pointer, pointee, simple_size, Memory, Ndr, Res, RPC_X_BAD_STUB_DATA, RPC_X_NULL_REF_POINTER};
use crate::win::heap;
use crate::wow::{self, get_ptr, ptr_size, put_ptr};

const RPC_S_CANNOT_SUPPORT: u32 = 1764;
const RPC_S_PROCNUM_OUT_OF_RANGE: u32 = 1745;
const RPC_S_OUT_OF_MEMORY: u32 = 14;
const RPC_S_INVALID_BINDING: u32 = 1702;

const OI_OBJECT_PROC: u8 = 0x04;
const OI_HAS_RPCFLAGS: u8 = 0x08;

const HAS_RETURN: u8 = 0x04;
const HAS_PIPES: u8 = 0x08;
const HAS_EXTENSIONS: u8 = 0x40;
const HAS_ASYNC: u8 = 0x80;

const IS_PIPE: u16 = 0x04;
const IS_IN: u16 = 0x08;
const IS_OUT: u16 = 0x10;
const IS_RETURN: u16 = 0x20;
const IS_BASETYPE: u16 = 0x40;
const IS_BY_VALUE: u16 = 0x80;
const IS_SIMPLE_REF: u16 = 0x100;
const SERVER_ALLOC_SHIFT: u16 = 13;

const FC_BIND_CONTEXT: u8 = 0x30;
const FC_BIND_GENERIC: u8 = 0x31;
const FC_BIND_PRIMITIVE: u8 = 0x32;
const FC_AUTO_HANDLE: u8 = 0x33;
const FC_RP: u8 = 0x11;
const FC_FLOAT: u8 = 0x0A;
const FC_DOUBLE: u8 = 0x0C;

unsafe fn u16_at(p: *const u8) -> u16 {
    (p as *const u16).read_unaligned()
}
unsafe fn field(p: usize, index: usize) -> usize {
    get_ptr((p + index * ptr_size()) as *const u8)
}

/// MIDL_STUB_DESC: Beschreibung der Schnittstelle, Speicherfunktionen, Typen
struct Stub {
    addr: usize,
}
impl Stub {
    unsafe fn interface(&self) -> usize {
        field(self.addr, 0)
    }
    unsafe fn memory(&self) -> Memory {
        Memory { allocate: field(self.addr, 1), free: field(self.addr, 2) }
    }
    unsafe fn types(&self) -> *const u8 {
        field(self.addr, 8) as *const u8
    }
}

struct Param {
    attrs: u16,
    offset: usize,
    ty: *const u8,
}
/// Wo ein Parameter liegt: auf dem Stapel selbst oder dort, wohin der Stapelplatz zeigt
enum At {
    Slot(usize),
    /// Referenz: Platz des Zeigers und Typ dahinter
    Ref(usize, *const u8),
}
impl Param {
    unsafe fn at(&self, stack: usize) -> At {
        let slot = stack + self.offset;
        if self.attrs & IS_SIMPLE_REF != 0 {
            return At::Ref(slot, self.ty);
        }
        if self.attrs & (IS_BASETYPE | IS_RETURN) != 0 {
            return At::Slot(slot);
        }
        match *self.ty {
            FC_RP => At::Ref(slot, pointee(self.ty)),
            // widl beschreibt hier gleich den inneren Zeiger. Zu erkennen ist es daran, dass der Dienst Platz für den
            // äußeren vorhalten soll, was es sonst nur bei Referenzen gibt.
            t if is_pointer(t) && self.attrs >> SERVER_ALLOC_SHIFT != 0 => At::Ref(slot, self.ty),
            t if is_pointer(t) || t == 0xB7 => At::Slot(slot),
            // Strukturen als Wert: 64 Bit übergibt alles, was nicht in ein Register passt, als Zeiger
            _ if self.attrs & IS_BY_VALUE != 0 => match (ptr_size(), simple_size(self.ty)) {
                (4, _) | (8, 1 | 2 | 4 | 8) => At::Slot(slot),
                _ => At::Ref(slot, self.ty),
            },
            _ => At::Ref(slot, self.ty),
        }
    }
}

struct Proc {
    number: u32,
    stack_size: usize,
    /// Art, Schalter und Stapelplatz der Verbindung, wenn sie ein Argument ist
    explicit: Option<(u8, u8, usize)>,
    implicit: u8,
    has_return: bool,
    robust: bool,
    params: Vec<Param>,
}

unsafe fn parse(stub: &Stub, f: *const u8) -> Res<Proc> {
    let (implicit, oi) = (*f, *f.add(1));
    if oi & OI_OBJECT_PROC != 0 {
        return Err(RPC_S_CANNOT_SUPPORT);
    }
    let mut p = f.add(2);
    if oi & OI_HAS_RPCFLAGS != 0 {
        p = p.add(4);
    }
    let (number, stack_size) = (u16_at(p) as u32, u16_at(p.add(2)) as usize);
    p = p.add(4);
    let mut explicit = None;
    if implicit == 0 {
        explicit = Some((*p, *p.add(1), u16_at(p.add(2)) as usize));
        p = p.add(if *p == FC_BIND_PRIMITIVE { 4 } else { 6 });
    }
    let (opts, count) = (*p.add(4), *p.add(5));
    p = p.add(6);
    if opts & (HAS_PIPES | HAS_ASYNC) != 0 {
        return Err(RPC_S_CANNOT_SUPPORT);
    }
    let mut robust = false;
    if opts & HAS_EXTENSIONS != 0 {
        robust = *p.add(1) & 1 != 0;
        p = p.add(*p as usize);
    }
    let types = stub.types();
    let mut params = Vec::new();
    for i in 0..count as usize {
        let q = p.add(6 * i);
        let attrs = u16_at(q);
        if attrs & IS_PIPE != 0 {
            return Err(RPC_S_CANNOT_SUPPORT);
        }
        let offset = u16_at(q.add(2)) as usize;
        // widl führt auch die Verbindung als Parameter auf; übertragen wird sie nie
        if explicit.is_some_and(|e| e.2 == offset) {
            continue;
        }
        let ty = if attrs & IS_BASETYPE != 0 { q.add(4) } else { types.add(u16_at(q.add(4)) as usize) };
        params.push(Param { attrs, offset, ty });
    }
    Ok(Proc { number, stack_size, explicit, implicit, has_return: opts & HAS_RETURN != 0, robust, params })
}

/// Aufruf aus einem Programm. `stack` zeigt auf seine Argumente.
pub unsafe fn client(desc: usize, format: *const u8, stack: usize) -> Res<u64> {
    let stub = Stub { addr: desc };
    let proc = parse(&stub, format)?;
    let binding = match proc.explicit {
        Some((FC_BIND_PRIMITIVE, flags, offset)) => {
            let h = get_ptr((stack + offset) as *const u8);
            if flags != 0 && h != 0 {
                get_ptr(h as *const u8)
            } else {
                h
            }
        }
        Some((FC_BIND_CONTEXT | FC_BIND_GENERIC, ..)) => return Err(RPC_S_CANNOT_SUPPORT),
        Some(_) => return Err(RPC_X_BAD_STUB_DATA),
        None if proc.implicit == FC_BIND_PRIMITIVE => match field(desc, 3) {
            0 => 0,
            p => get_ptr(p as *const u8),
        },
        None if proc.implicit == FC_AUTO_HANDLE => 0,
        None => return Err(RPC_S_CANNOT_SUPPORT),
    };
    if binding == 0 {
        return Err(RPC_S_INVALID_BINDING);
    }
    let mut ndr = Ndr::new(desc, stack, proc.robust, stub.memory());
    ndr.reuse = true;
    for p in proc.params.iter().filter(|p| p.attrs & IS_IN != 0) {
        match p.at(stack) {
            At::Slot(m) => ndr.put(m, p.ty)?,
            At::Ref(slot, ty) => match get_ptr(slot as *const u8) {
                0 => return Err(RPC_X_NULL_REF_POINTER),
                m => ndr.put(m, ty)?,
            },
        }
    }
    for p in proc.params.iter().filter(|p| p.attrs & (IS_IN | IS_OUT) == IS_OUT && p.attrs & IS_RETURN == 0) {
        if let At::Ref(slot, ty) = p.at(stack) {
            match get_ptr(slot as *const u8) {
                0 => return Err(RPC_X_NULL_REF_POINTER),
                m => ndr.clear(m, ty),
            }
        }
    }
    let request = std::mem::take(&mut ndr.out);
    ndr.input = super::invoke(binding, stub.interface(), proc.number, &request)?;
    let mut result = 0u64;
    for p in proc.params.iter().filter(|p| p.attrs & IS_OUT != 0) {
        if p.attrs & IS_RETURN != 0 {
            ndr.get(&mut result as *mut u64 as usize, p.ty, true)?;
            continue;
        }
        match p.at(stack) {
            At::Slot(m) => ndr.get(m, p.ty, true)?,
            At::Ref(slot, ty) => ndr.get(get_ptr(slot as *const u8), ty, true)?,
        };
    }
    ndr.verify()?;
    Ok(result)
}

// RPC_MESSAGE, Plätze je Programmgröße: (64 Bit, 32 Bit)
fn at(big: usize, small: usize) -> usize {
    if ptr_size() == 8 {
        big
    } else {
        small
    }
}
pub const MESSAGE_SIZE: usize = 80;

/// Was die Laufzeit dem Verteiler einer Schnittstelle übergibt
pub unsafe fn message(m: *mut u8, binding: usize, data: *const u8, len: usize, number: u32, interface: usize, epv: usize) {
    put_ptr(m, binding);
    (m.add(at(8, 4)) as *mut u32).write_unaligned(0x10); // Little Endian, ASCII, IEEE
    put_ptr(m.add(at(16, 8)), data as usize);
    (m.add(at(24, 12)) as *mut u32).write_unaligned(len as u32);
    (m.add(at(28, 16)) as *mut u32).write_unaligned(number);
    put_ptr(m.add(at(32, 20)), interface + 24);
    put_ptr(m.add(at(40, 24)), interface);
    put_ptr(m.add(at(56, 32)), epv);
}
/// Puffer einer RPC_MESSAGE
pub unsafe fn message_buffer(m: *const u8) -> (*mut u8, usize) {
    (get_ptr(m.add(at(16, 8))) as *mut u8, (m.add(at(24, 12)) as *const u32).read_unaligned() as usize)
}

/// Aufruf beim Dienst: auspacken, Prozedur rufen, Antwort packen
pub unsafe fn server(m: *mut u8) -> Res<()> {
    let interface = get_ptr(m.add(at(40, 24)));
    let info = get_ptr((interface + at(80, 60)) as *const u8);
    if info == 0 {
        return Err(RPC_S_CANNOT_SUPPORT);
    }
    let number = (m.add(at(28, 16)) as *const u32).read_unaligned() as usize;
    // MIDL_SERVER_INFO: Beschreibung, Prozeduren, Formatkette, Anfang jeder Prozedur darin
    let stub = Stub { addr: field(info, 0) };
    let table = match get_ptr(m.add(at(56, 32))) {
        0 => field(info, 1),
        epv => epv,
    };
    let format = field(info, 2) + u16_at((field(info, 3) + 2 * number) as *const u8) as usize;
    let proc = parse(&stub, format as *const u8)?;
    let f = field(table, number);
    if f == 0 {
        return Err(RPC_S_PROCNUM_OUT_OF_RANGE);
    }

    let stack = heap::calloc(1, proc.stack_size + 16);
    if stack.is_null() {
        return Err(RPC_S_OUT_OF_MEMORY);
    }
    let mut ndr = Ndr::new(stub.addr, stack as usize, proc.robust, stub.memory());
    ndr.scratch.push(stack);
    let (data, len) = message_buffer(m);
    if len > 0 {
        ndr.input = std::slice::from_raw_parts(data, len).to_vec();
    }
    let done = serve(&mut ndr, &proc, f, stack, get_ptr(m));
    // Auch nach einem Fehler: Was schon ausgepackt ist, gehört wieder freigegeben
    for p in &proc.params {
        match p.at(stack as usize) {
            _ if p.attrs & (IS_BASETYPE | IS_RETURN) != 0 => {}
            At::Slot(m) => ndr.release(m, p.ty),
            At::Ref(slot, ty) => {
                let m = get_ptr(slot as *const u8);
                if m != 0 {
                    ndr.release(m, ty);
                }
            }
        }
    }
    done?;
    let reply = heap::malloc(ndr.out.len().max(1));
    if reply.is_null() {
        return Err(RPC_S_OUT_OF_MEMORY);
    }
    std::ptr::copy_nonoverlapping(ndr.out.as_ptr(), reply, ndr.out.len());
    put_ptr(m.add(at(16, 8)), reply as usize);
    (m.add(at(24, 12)) as *mut u32).write_unaligned(ndr.out.len() as u32);
    Ok(())
}

unsafe fn serve(ndr: &mut Ndr, proc: &Proc, f: usize, stack: *mut u8, binding: usize) -> Res<()> {
    let base = stack as usize;
    if let Some((FC_BIND_PRIMITIVE, flags, offset)) = proc.explicit {
        let mut value = binding;
        if flags != 0 {
            let p = heap::calloc(1, 8);
            put_ptr(p, binding);
            ndr.scratch.push(p);
            value = p as usize;
        }
        put_ptr(stack.add(offset), value);
    } else if proc.explicit.is_some() {
        return Err(RPC_S_CANNOT_SUPPORT);
    }
    for p in proc.params.iter().filter(|p| p.attrs & IS_IN != 0) {
        match p.at(base) {
            At::Slot(m) => {
                ndr.get(m, p.ty, false)?;
            }
            At::Ref(slot, ty) => {
                let m = ndr.get(0, ty, false)?;
                put_ptr(slot as *mut u8, m);
            }
        }
    }
    ndr.verify()?;
    for p in proc.params.iter().filter(|p| p.attrs & (IS_IN | IS_OUT) == IS_OUT && p.attrs & IS_RETURN == 0) {
        if let At::Ref(slot, ty) = p.at(base) {
            let m = ndr.blank(ty)?;
            put_ptr(slot as *mut u8, m);
        }
    }
    let ret = proc.params.iter().find(|p| p.attrs & IS_RETURN != 0).filter(|_| proc.has_return);
    let used = ret.map_or(proc.stack_size, |r| r.offset);
    let (int, float) = wow::call_with_stack(f, stack, used / ptr_size());
    if let Some(r) = ret {
        let v = if matches!(*r.ty, FC_FLOAT | FC_DOUBLE) && r.attrs & IS_BASETYPE != 0 { float } else { int };
        std::ptr::copy_nonoverlapping(&v as *const u64 as *const u8, stack.add(r.offset), 8);
    }
    for p in proc.params.iter().filter(|p| p.attrs & IS_OUT != 0) {
        match p.at(base) {
            At::Slot(m) => ndr.put(m, p.ty)?,
            At::Ref(slot, ty) => ndr.put(get_ptr(slot as *const u8), ty)?,
        }
    }
    Ok(())
}
