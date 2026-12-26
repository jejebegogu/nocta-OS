#![allow(non_snake_case)]
//! WS_SERVICE_PROXY und WsCall: Aufruf eines SOAP-Dienstes nach der Beschreibung, die wsutil.exe erzeugt.

use super::channel::{run, target, Channel, Config};
use super::message::Message;
use super::types::{read_element, write_element, Field, Struct, READ_REQUIRED_POINTER};
use super::*;
use crate::win::http::{Cancel, Jar, Target};
use crate::wow;
use std::sync::{Arc, Mutex};

/// Mehrere Threads dürfen gleichzeitig über einen Proxy rufen, deshalb liegt alles Veränderliche hinter einer Sperre
struct Proxy {
    config: Config,
    live: Mutex<Live>,
    jar: Arc<Mutex<Jar>>,
}
#[derive(Default)]
struct Live {
    /// WS_SERVICE_PROXY_STATE
    state: u32,
    to: Option<(String, Target)>,
    calls: Vec<Arc<Cancel>>,
}
unsafe fn proxy<'a>(p: usize) -> Res<&'a Proxy> {
    match (p as *const Proxy).as_ref() {
        Some(p) => Ok(p),
        None => fault(E_INVALIDARG, "The service proxy is NULL."),
    }
}
unsafe fn proxy_properties(c: &mut Config, props: usize, count: u32) -> Res<()> {
    // Vorgabe eines Aufrufs: 30 Sekunden für alles zusammen
    for (id, value, size) in properties(props, count) {
        if id == 0 {
            c.times = [property_number(value, size)? as u32; 4];
        }
    }
    Ok(())
}
fn made(config: Config) -> Proxy {
    Proxy { config, live: Mutex::default(), jar: Arc::default() }
}
unsafe extern "win64" fn WsCreateServiceProxy(
    kind: u32,
    binding: u32,
    security: usize,
    props: usize,
    count: u32,
    channel_props: usize,
    channel_count: u32,
    out: *mut u8,
    error: usize,
) -> i32 {
    create(out, error, || {
        if kind != 8 || binding != 0 {
            return unsupported("A service proxy that does not use HTTP requests");
        }
        let mut c = Config::new();
        c.channel_properties(channel_props, channel_count)?;
        c.security(security)?;
        proxy_properties(&mut c, props, count)?;
        Ok(made(c))
    })
}
/// WS_…_BINDING_TEMPLATE (Werte des Programms) und WS_…_POLICY_DESCRIPTION (aus der WSDL erzeugt) beginnen beide mit Kanal- und
/// Sicherheitseigenschaften; danach folgen die Bindungen, im Template mit einem Zeiger auf die Zugangsdaten
unsafe extern "win64" fn WsCreateServiceProxyFromTemplate(
    kind: u32,
    props: usize,
    count: u32,
    template: u32,
    value: usize,
    _size: u32,
    description: usize,
    _dsize: u32,
    out: *mut u8,
    error: usize,
) -> i32 {
    create(out, error, || {
        // WS_BINDING_TEMPLATE_TYPE: HTTP, HTTP+TLS, HTTP+Anmeldung, HTTP+TLS+Anmeldung
        let bindings: &[u32] = match template {
            0 => &[],
            1 => &[1],
            2 => &[3],
            3 => &[1, 3],
            _ => return unsupported("This binding template"),
        };
        if kind != 8 {
            return unsupported("A service proxy that does not use HTTP requests");
        }
        let mut c = Config::new();
        let list = |l: &mut Look| {
            l.align(ptr_size());
            let v = (l.ptr(), l.num::<u32>());
            l.align(ptr_size());
            v
        };
        // Eigenschaften der Bindungen aus der Beschreibung; die Zugangsdaten stehen nur im Template
        let mut described = vec![(0, 0); bindings.len()];
        if description != 0 {
            let mut l = Look(description);
            let (p, n) = list(&mut l);
            c.channel_properties(p, n)?;
            if !bindings.is_empty() {
                list(&mut l);
                described.iter_mut().for_each(|d| *d = list(&mut l));
            }
        }
        if value != 0 {
            let mut l = Look(value);
            let (p, n) = list(&mut l);
            c.channel_properties(p, n)?;
            if !bindings.is_empty() {
                list(&mut l);
                for (kind, from) in bindings.iter().zip(&described) {
                    let own = list(&mut l);
                    let credential = l.ptr();
                    let (p, n) = if own.1 > 0 { own } else { *from };
                    c.binding(*kind, p, n, credential)?;
                }
            }
        }
        proxy_properties(&mut c, props, count)?;
        Ok(made(c))
    })
}
unsafe extern "win64" fn WsOpenServiceProxy(p: usize, address: usize, _context: usize, error: usize) -> i32 {
    answer(
        error,
        (|| {
            let mut live = proxy(p)?.live.lock().unwrap();
            if live.state != 0 {
                return fault(INVALID_OPERATION, "The service proxy was already opened.");
            }
            live.to = Some(target(address)?);
            live.state = 2;
            Ok(0)
        })(),
    )
}
fn stop(p: &Proxy, state: u32) {
    let mut live = p.live.lock().unwrap();
    live.calls.drain(..).for_each(|c| c.cancel());
    live.state = state;
}
unsafe extern "win64" fn WsCloseServiceProxy(p: usize, _context: usize, error: usize) -> i32 {
    answer(
        error,
        proxy(p).map(|p| {
            stop(p, 4);
            0
        }),
    )
}
unsafe extern "win64" fn WsAbortServiceProxy(p: usize, error: usize) -> i32 {
    answer(
        error,
        proxy(p).map(|p| {
            stop(p, 5);
            0
        }),
    )
}
unsafe extern "win64" fn WsFreeServiceProxy(p: usize) {
    free::<Proxy>(p);
}

/// WS_MESSAGE_DESCRIPTION: Aktion und Beschreibung des Inhalts
unsafe fn message_description(p: usize) -> (Vec<u8>, usize) {
    if p == 0 {
        return (Vec::new(), 0);
    }
    let mut l = Look(p);
    (xml_string(l.ptr()).unwrap_or_default(), l.ptr())
}
/// Struktur, deren Felder die einzelnen Parameter sind: Größe und Felder
unsafe fn body_struct(element: usize) -> Res<(usize, Vec<Field>)> {
    let mut l = Look(element);
    l.ptr();
    l.ptr();
    l.num::<u32>();
    let desc = l.ptr();
    let d = Struct::at(desc)?;
    Ok((types::size_of_type(26, desc)?, d.fields.iter().map(|f| Field::at(*f)).collect()))
}
struct Parameter {
    /// 0 Wert, 1 Liste, 2 Länge der Liste, 3 ganze Nachricht
    kind: u32,
    input: u16,
    output: u16,
    /// Adresse der Parametervariablen im Rumpf der erzeugten Funktion
    at: usize,
    /// Wohin das Ergebnis soll
    to: usize,
}
const ABSENT: u16 = u16::MAX;
/// Platz und Größe des Parameters in der Struktur
unsafe fn slot(kind: u32, f: Option<&Field>) -> Res<(usize, usize)> {
    match f {
        Some(f) if kind == 2 => Ok((f.count_offset, 4)),
        Some(f) => Ok((f.offset, f.size()?)),
        None => fault(E_INVALIDARG, "A parameter has no field in the message."),
    }
}
/// Aufruf, der nur noch über das Netz muss
struct Prepared {
    channel: Channel,
    message: Message,
    output: usize,
    out_options: u32,
    parameters: Vec<Parameter>,
}
unsafe fn tell(f: usize, state: usize, heap: usize, m: &mut Message) -> Res<()> {
    if f == 0 {
        return Ok(());
    }
    // WS_PROXY_MESSAGE_CALLBACK: Nachricht, Speicher, Zustand, Fehlerobjekt
    let hr = wow::call_app(f, &[m as *mut Message as usize, heap, state, 0]) as i32;
    if hr < 0 {
        fault(hr, "The message callback failed.")
    } else {
        Ok(())
    }
}
/// Anfrage schreiben. Das geschieht auch bei WS_ASYNC_CONTEXT noch im Aufruf selbst, denn die Liste der Parameter liegt auf dem
/// Stapel der von wsutil.exe erzeugten Funktion, und die kehrt danach sofort zurück.
unsafe fn prepare(p: &Proxy, operation: usize, arguments: usize, heap: usize, context: [usize; 4], cancel: Arc<Cancel>) -> Res<Prepared> {
    let to = {
        let live = p.live.lock().unwrap();
        match (&live.to, live.state) {
            (Some(t), 2) => t.clone(),
            _ => return fault(INVALID_OPERATION, "The service proxy is not open."),
        }
    };
    let mut l = Look(operation);
    let _version: u32 = l.num();
    let (input, output) = (message_description(l.ptr()), l.ptr());
    let (in_options, out_options) = (l.num::<u32>(), l.num::<u32>());
    let count = l.num::<u32>() as u16 as usize;
    let list = l.ptr();
    let mut parameters: Vec<Parameter> = (0..count)
        .map(|i| {
            let mut l = Look(list + i * 8);
            Parameter { kind: l.num(), input: l.num(), output: l.num(), at: get_ptr((arguments + i * ptr_size()) as *const u8), to: 0 }
        })
        .collect();
    let mut channel = Channel::shared(p.config.clone(), to, cancel, p.jar.clone());
    let mut m = p.config.message();
    m.initialize_request()?;
    m.set_action(&input.0)?;
    tell(context[0], context[1], heap, &mut m)?;
    channel.begin_write(&mut m)?;
    if input.1 != 0 {
        let Some(o) = m.writer.as_mut() else { return fault(INVALID_OPERATION, "The message has no writer.") };
        match parameters.iter().find(|p| p.kind == 3 && p.input != ABSENT) {
            Some(p) => {
                let option = if in_options & 1 != 0 { 4 } else { 2 }; // WS_WRITE_…_POINTER
                write_element(&mut o.writer, input.1, option, p.at, ptr_size() as u32)?;
            }
            None => {
                let (size, fields) = body_struct(input.1)?;
                let mut memory = Heap::new(usize::MAX);
                let base = memory.alloc(size)?;
                for p in parameters.iter().filter(|p| p.input != ABSENT) {
                    let (offset, n) = slot(p.kind, fields.get(p.input as usize))?;
                    // Ein- und Ausgabe in einem: Der Parameter ist ein Zeiger auf den Wert
                    let from = if p.output != ABSENT { get_ptr(p.at as *const u8) } else { p.at };
                    if from != 0 {
                        std::ptr::copy_nonoverlapping(from as *const u8, (base + offset) as *mut u8, n);
                    }
                }
                write_element(&mut o.writer, input.1, 1, base, size as u32)?;
            }
        }
    }
    for p in parameters.iter_mut().filter(|p| p.output != ABSENT) {
        p.to = get_ptr(p.at as *const u8);
    }
    Ok(Prepared { channel, message: m, output, out_options, parameters })
}
/// Anfrage verschicken, Antwort lesen und auf die Parameter verteilen
unsafe fn finish(prepared: Prepared, heap: usize, context: [usize; 4]) -> Res<i32> {
    let Prepared { mut channel, message: mut m, output, out_options, parameters } = prepared;
    channel.end_write(&mut m)?;
    if output == 0 {
        return Ok(0); // Einbahn-Nachricht
    }
    let output = message_description(output);
    let mut m = channel.config.message();
    channel.read(&mut m)?;
    tell(context[2], context[3], heap, &mut m)?;
    m.take_fault()?;
    if output.1 == 0 {
        return Ok(0);
    }
    let Some(o) = m.reader.as_mut() else { return fault(INVALID_OPERATION, "The message has no reader.") };
    let r = &mut o.reader;
    if let Some(p) = parameters.iter().find(|p| p.kind == 3 && p.output != ABSENT) {
        let mut l = Look(output.1);
        l.ptr();
        l.ptr();
        let (option, size) = match out_options & 1 {
            0 => (1, types::size_of_type(l.num(), l.ptr())?), // WS_READ_REQUIRED_VALUE
            _ => (4, ptr_size()),                             // WS_READ_NILLABLE_POINTER
        };
        read_element(r, output.1, option, heap, p.to, size as u32)?;
        return Ok(0);
    }
    let (_, fields) = body_struct(output.1)?;
    let mut base = [0usize; 1];
    read_element(r, output.1, READ_REQUIRED_POINTER, heap, base.as_mut_ptr() as usize, 8)?;
    for p in parameters.iter().filter(|p| p.output != ABSENT) {
        let (offset, n) = slot(p.kind, fields.get(p.output as usize))?;
        if p.to != 0 {
            std::ptr::copy_nonoverlapping((base[0] + offset) as *const u8, p.to as *mut u8, n);
        }
    }
    Ok(0)
}
unsafe extern "win64" fn WsCall(
    service: usize,
    operation: usize,
    arguments: usize,
    heap: usize,
    props: usize,
    count: u32,
    context: usize,
    error: usize,
) -> i32 {
    let p = match proxy(service) {
        Ok(_) if operation == 0 || heap == 0 => return answer(error, fault(E_INVALIDARG, "A pointer is NULL.")),
        Ok(p) => p,
        Err(e) => return answer(error, Err(e)),
    };
    let mut callbacks = [0; 4];
    for (id, value, _) in properties(props, count).into_iter().filter(|p| p.1 != 0) {
        if let 1 | 2 = id {
            let mut l = Look(value);
            let at = 2 * (id as usize - 1);
            (callbacks[at], callbacks[at + 1]) = (l.ptr(), l.ptr());
        }
    }
    let cancel: Arc<Cancel> = Arc::default();
    p.live.lock().unwrap().calls.push(cancel.clone());
    let prepared = prepare(p, operation, arguments, heap, callbacks, cancel.clone());
    let done = move || {
        // SAFETY: Der Proxy lebt laut Doku, bis alle Aufrufe zurück sind
        if let Ok(p) = unsafe { proxy(service) } {
            p.live.lock().unwrap().calls.retain(|c| !Arc::ptr_eq(c, &cancel));
        }
    };
    match prepared {
        Ok(prepared) => run(context, error, move || {
            let r = finish(prepared, heap, callbacks);
            done();
            r
        }),
        Err(e) => {
            done();
            answer(error, Err(e))
        }
    }
}

pub fn exports() -> super::super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        WsAbortServiceProxy,
        WsCall,
        WsCloseServiceProxy,
        WsCreateServiceProxy,
        WsCreateServiceProxyFromTemplate,
        WsFreeServiceProxy,
        WsOpenServiceProxy,
    ]
}
