//! Klassen der Windows-Laufzeit (WinRT), die Nocta selbst mitbringt.
//!
//! Quellen: Microsoft-Dokumentation zu `Windows.Foundation.PropertyValue`, `IPropertyValue`, `IReference<T>`,
//! `Windows.System.DispatcherQueue.GetForCurrentThread` und `IInspectable`; Reihenfolge der Methoden,
//! Kennungen und Nummern der Typen aus den Windows-Metadaten von Microsoft. Die Kennungen von
//! `IReference<T>` sind nach „The Windows Runtime (WinRT) type system“ aus der Signatur berechnet.
//!
//! PropertyValue verpackt einzelne Werte in Objekte. Felder (Create…Array) fehlen (KI-PE-083).

use super::gfx::com::*;
use super::{heap, hstring};
use crate::wow;

const E_OUTOFMEMORY: HResult = 0x8007_000E_u32 as i32;
const TYPE_E_TYPEMISMATCH: HResult = 0x8002_8CA0_u32 as i32;
const DISP_E_OVERFLOW: HResult = 0x8002_000A_u32 as i32;
pub(super) const IINSPECTABLE: Iid = guid(0xaf86_e2e0, 0xb12d, 0x4c6a, 0x9c5a_d7aa_6510_1e90);
/// Leere Schnittstelle: Das Objekt darf aus jedem Thread benutzt werden
pub(super) const IAGILE: Iid = guid(0x94ea_2b94, 0xe9cc, 0x49e0, 0xc0ff_ee64_ca8f_5b90);
pub(super) const IFACTORY: Iid = guid(0x35, 0, 0, 0xc000_0000_0000_0046);
const ISTATICS: Iid = guid(0x629b_dbc8, 0xd932, 0x4ff4, 0x96b9_8d96_c5c1_e858);
const IVALUE: Iid = guid(0x4bd6_82dd, 0x7554, 0x40e9, 0x9a9b_8265_4ede_7e62);
const IQUEUES: Iid = guid(0xa96d_83d7, 0x9371, 0x4517, 0x9245_d082_4ac1_2c74);

const IAPI: Iid = guid(0x9974_39fe, 0xf681, 0x4a11, 0xb416_c13a_47e8_ba36);
const API: &str = "Windows.Foundation.Metadata.ApiInformation";
/// Alle Klassen, die [`factory`] kennt
const OWN: [&str; 5] = [
    API,
    super::winrturi::NAME,
    "Windows.Foundation.PropertyValue",
    "Windows.System.DispatcherQueue",
    "Windows.Management.Deployment.PackageManager",
];

/// IActivationFactory für eine Klasse von Nocta; `None`, wenn es sie nicht gibt
pub unsafe fn factory(class: &str) -> Option<usize> {
    match class {
        API => Some(new(Api)),
        super::winrturi::NAME => Some(new(super::winrturi::Uris)),
        "Windows.Foundation.PropertyValue" => Some(new(Values)),
        "Windows.System.DispatcherQueue" => Some(new(Queues)),
        "Windows.Management.Deployment.PackageManager" => Some(new(super::winrtpackages::Managers)),
        _ => None,
    }
}

// ---- IInspectable ------------------------------------------------------------------------------------------

pub(super) unsafe extern "win64" fn iids(this: usize, n: *mut u32, out: *mut u8) -> HResult {
    if n.is_null() || out.is_null() {
        return E_POINTER;
    }
    let all: Vec<Iid> = iids_of(this).into_iter().filter(|i| *i != IINSPECTABLE).collect();
    // Der Aufrufer gibt die Liste mit CoTaskMemFree frei
    let p = heap::malloc(all.len() * 16);
    if p.is_null() {
        return fail(out, E_OUTOFMEMORY);
    }
    std::ptr::copy_nonoverlapping(all.as_ptr() as *const u8, p, all.len() * 16);
    n.write_unaligned(all.len() as u32);
    wow::put_ptr(out, p as usize);
    S_OK
}
pub(super) unsafe extern "win64" fn trust(_: usize, out: *mut i32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(0); // BaseTrust
    S_OK
}
unsafe extern "win64" fn no_instance(_: usize, out: *mut u8) -> HResult {
    fail(out, E_NOTIMPL)
}

// ---- Windows.Foundation.Metadata.ApiInformation --------------------------------------------------------------

/// Auskunft, welche Teile von WinRT da sind. Programme fragen vor dem Benutzen und nehmen sonst einen anderen Weg.
/// Nocta hat nur einzelne Klassen und keinen Vertrag (Contract) vollständig, also nennt es auch nur die Klassen.
struct Api;
impl Class for Api {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static ALL: [&Interface; 2] = [&API_FACTORY, &API_INFO];
        &ALL
    }
}
interface!(API_FACTORY, [IFACTORY, IINSPECTABLE, IAGILE], {
    iids => b"www", api_name => b"ww", trust => b"ww", no_instance => b"ww",
});
interface!(API_INFO, [IAPI], {
    iids => b"www", api_name => b"ww", trust => b"ww",
    type_present => b"www", member_present => b"wwww", overload_present => b"wwwww", member_present => b"wwww",
    member_present => b"wwww", member_present => b"wwww", member_present => b"wwww", member_present => b"wwww",
    member_present => b"wwww", overload_present => b"wwwww",
});
unsafe extern "win64" fn api_name(_: usize, out: *mut u8) -> HResult {
    hstring::give(API, out)
}
unsafe extern "win64" fn type_present(_: usize, name: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write(OWN.contains(&hstring::to_string(name).as_str()) as u8);
    S_OK
}
/// Methoden, Eigenschaften, Ereignisse, Werte und Verträge
unsafe extern "win64" fn member_present(_: usize, _name: usize, _member: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write(0);
    S_OK
}
unsafe extern "win64" fn overload_present(this: usize, name: usize, member: usize, _n: usize, out: *mut u8) -> HResult {
    member_present(this, name, member, out)
}

// ---- Windows.System.DispatcherQueue ------------------------------------------------------------------------

struct Queues;
impl Class for Queues {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static ALL: [&Interface; 2] = [&QUEUE_FACTORY, &QUEUES];
        &ALL
    }
}
interface!(QUEUE_FACTORY, [IFACTORY, IINSPECTABLE, IAGILE], {
    iids => b"www", queues_name => b"ww", trust => b"ww", no_instance => b"ww",
});
interface!(QUEUES, [IQUEUES], { iids => b"www", queues_name => b"ww", trust => b"ww", queue => b"ww" });
unsafe extern "win64" fn queues_name(_: usize, out: *mut u8) -> HResult {
    hstring::give("Windows.System.DispatcherQueue", out)
}
/// Warteschlangen von Windows kann in Nocta niemand anlegen, also hat auch kein Thread eine. Dafür ist
/// laut Dokumentation NULL die Antwort, kein Fehler.
unsafe extern "win64" fn queue(_: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    fail(out, S_OK)
}

// ---- Windows.Foundation.PropertyValue ----------------------------------------------------------------------

const STRING: i32 = 12;
/// Verpackter Wert: Nummer aus PropertyType und seine Bytes; bei einem Text das HSTRING
struct Boxed {
    kind: i32,
    bytes: [u8; 16],
}
impl Boxed {
    fn text(&self) -> usize {
        usize::from_le_bytes(self.bytes[..8].try_into().unwrap())
    }
    /// Zahl eines Zahlentyps; Ganzzahlen bleiben genau
    fn number(&self) -> Option<Number> {
        let b = &self.bytes;
        let int = |n: usize, signed: bool| {
            let mut w = [if signed && b[n - 1] >= 0x80 { 0xFF } else { 0 }; 16];
            w[..n].copy_from_slice(&b[..n]);
            Some(Number::Int(i128::from_le_bytes(w)))
        };
        match self.kind {
            1 => int(1, false),
            2 => int(2, true),
            3 => int(2, false),
            4 => int(4, true),
            5 => int(4, false),
            6 => int(8, true),
            7 => int(8, false),
            8 => Some(Number::Real(f32::from_le_bytes(b[..4].try_into().unwrap()) as f64)),
            9 => Some(Number::Real(f64::from_le_bytes(b[..8].try_into().unwrap()))),
            _ => None,
        }
    }
}
impl Drop for Boxed {
    fn drop(&mut self) {
        if self.kind == STRING {
            // SAFETY: eigenes Duplikat aus `create_text`
            unsafe { hstring::delete(self.text()) }
        }
    }
}
#[derive(Clone, Copy)]
enum Number {
    Int(i128),
    Real(f64),
}
/// Wandelt eine Zahl in einen Typ, wenn sie hineinpasst
trait Fits: Copy {
    fn fit(n: Number) -> Option<Self>;
}
macro_rules! fits_int {
    ($($t:ty),*) => { $(impl Fits for $t {
        fn fit(n: Number) -> Option<$t> {
            match n {
                Number::Int(i) => <$t>::try_from(i).ok(),
                Number::Real(r) if r.is_finite() => <$t>::try_from(r as i128).ok(),
                Number::Real(_) => None,
            }
        }
    })* };
}
fits_int!(u8, i16, u16, i32, u32, i64, u64);
impl Fits for f64 {
    fn fit(n: Number) -> Option<f64> {
        Some(match n {
            Number::Int(i) => i as f64,
            Number::Real(r) => r,
        })
    }
}
impl Fits for f32 {
    fn fit(n: Number) -> Option<f32> {
        let r = f64::fit(n)?;
        Some(r as f32).filter(|v| v.is_finite() || !r.is_finite())
    }
}

/// Schnittstellen eines verpackten Werts: IPropertyValue und das passende `IReference<T>`
macro_rules! references {
    ($($kind:literal $name:ident $size:literal $iid:expr, $text:literal;)*) => {
        $(interface!($name, [$iid], { iids => b"www", boxed_name => b"ww", trust => b"ww", reference => b"ww" });)*
        impl Class for Boxed {
            fn interfaces(&self) -> &'static [&'static Interface] {
                match self.kind {
                    $($kind => {
                        static ALL: [&Interface; 2] = [&VALUE, &$name];
                        &ALL
                    })*
                    _ => {
                        static ALL: [&Interface; 1] = [&VALUE];
                        &ALL
                    }
                }
            }
        }
        /// Größe des Werts und Name seines Typs
        fn shape(kind: i32) -> (usize, &'static str) {
            match kind {
                $($kind => ($size, $text),)*
                _ => (0, ""),
            }
        }
    };
}
references! {
    1 REF_U8 1 guid(0xe519_8cc8, 0x2873, 0x55f5, 0xb0a1_84ff_9e4a_ad62), "UInt8";
    2 REF_I16 2 guid(0x6ec9_e41b, 0x6709, 0x5647, 0x9918_a127_0110_fc4e), "Int16";
    3 REF_U16 2 guid(0x5ab7_d2c3, 0x6b62, 0x5e71, 0xa4b6_2d49_c4f2_38fd), "UInt16";
    4 REF_I32 4 guid(0x548c_efbd, 0xbc8a, 0x5fa0, 0x8df2_9574_40fc_8bf4), "Int32";
    5 REF_U32 4 guid(0x513e_f3af, 0xe784, 0x5325, 0xa91e_97c2_b811_1cf3), "UInt32";
    6 REF_I64 8 guid(0x4dda_9e24, 0xe69f, 0x5c6a, 0xa0a6_9342_7365_af2a), "Int64";
    7 REF_U64 8 guid(0x6755_e376, 0x53bb, 0x568b, 0xa11d_1723_9868_309e), "UInt64";
    8 REF_F32 4 guid(0x719c_c2ba, 0x3e76, 0x5def, 0x9f1a_38d8_5a14_5ea8), "Single";
    9 REF_F64 8 guid(0x2f2d_6c29, 0x5473, 0x5f3e, 0x92e7_9657_2bb9_90e2), "Double";
    10 REF_CHAR 2 guid(0xfb39_3ef3, 0xbbac, 0x5bd5, 0x9144_84f2_3576_f415), "Char16";
    11 REF_BOOL 1 guid(0x3c00_fd60, 0x2950, 0x5939, 0xa21a_2d12_c5a0_1b8a), "Boolean";
    12 REF_STRING 8 guid(0xfd41_6dfb, 0x2a07, 0x52eb, 0xaae3_dfce_1411_6c05), "String";
    14 REF_DATE 8 guid(0x5541_d8a7, 0x497c, 0x5aa4, 0x86fc_7713_adbf_2a2c), "Windows.Foundation.DateTime";
    15 REF_SPAN 8 guid(0x604d_0c4c, 0x91de, 0x5c2a, 0x935f_362f_13ea_f800), "Windows.Foundation.TimeSpan";
    16 REF_GUID 16 guid(0x7d50_f649, 0x632c, 0x51f9, 0x849a_ee49_4289_33ea), "Guid";
    17 REF_POINT 8 guid(0x84f1_4c22, 0xa00a, 0x5272, 0x8d3d_8211_2e66_df00), "Windows.Foundation.Point";
    18 REF_SIZE 8 guid(0x6172_3086, 0x8e53, 0x5276, 0x9f36_2a4b_b93e_2b75), "Windows.Foundation.Size";
    19 REF_RECT 16 guid(0x8042_3f11, 0x054f, 0x5eac, 0xafd3_63b6_ce15_e77b), "Windows.Foundation.Rect";
}
unsafe extern "win64" fn boxed_name(this: usize, out: *mut u8) -> HResult {
    let (_, name) = shape(data::<Boxed>(this).kind);
    hstring::give(&format!("Windows.Foundation.IReference`1<{name}>"), out)
}
/// Den Wert genau so herausgeben, wie er hineinkam
unsafe fn hand_out(b: &Boxed, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    if b.kind == STRING {
        return hstring::duplicate(b.text(), out);
    }
    std::ptr::copy_nonoverlapping(b.bytes.as_ptr(), out, shape(b.kind).0);
    S_OK
}
unsafe extern "win64" fn reference(this: usize, out: *mut u8) -> HResult {
    hand_out(data::<Boxed>(this), out)
}
unsafe extern "win64" fn kind(this: usize, out: *mut i32) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    out.write_unaligned(data::<Boxed>(this).kind);
    S_OK
}
unsafe extern "win64" fn is_number(this: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    *out = data::<Boxed>(this).number().is_some() as u8;
    S_OK
}
/// Zahlen lassen sich als jeder Zahlentyp lesen, in den sie passen
unsafe extern "win64" fn as_number<T: Fits>(this: usize, out: *mut T) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let Some(n) = data::<Boxed>(this).number() else { return TYPE_E_TYPEMISMATCH };
    let Some(v) = T::fit(n) else { return DISP_E_OVERFLOW };
    out.write_unaligned(v);
    S_OK
}
/// Alles andere nur als sein eigener Typ
unsafe extern "win64" fn as_kind<const KIND: i32>(this: usize, out: *mut u8) -> HResult {
    let b = data::<Boxed>(this);
    if b.kind != KIND {
        return TYPE_E_TYPEMISMATCH;
    }
    hand_out(b, out)
}
unsafe extern "win64" fn as_list(_: usize, n: *mut u32, out: *mut u8) -> HResult {
    if !n.is_null() {
        n.write_unaligned(0);
    }
    fail(out, TYPE_E_TYPEMISMATCH)
}
interface!(VALUE, [IVALUE, IINSPECTABLE, IAGILE], {
    iids => b"www", boxed_name => b"ww", trust => b"ww", kind => b"ww", is_number => b"ww",
    as_number::<u8> => b"ww", as_number::<i16> => b"ww", as_number::<u16> => b"ww", as_number::<i32> => b"ww",
    as_number::<u32> => b"ww", as_number::<i64> => b"ww", as_number::<u64> => b"ww", as_number::<f32> => b"ww",
    as_number::<f64> => b"ww", as_kind::<10> => b"ww", as_kind::<11> => b"ww", as_kind::<12> => b"ww",
    as_kind::<16> => b"ww", as_kind::<14> => b"ww", as_kind::<15> => b"ww", as_kind::<17> => b"ww",
    as_kind::<18> => b"ww", as_kind::<19> => b"ww",
    as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www",
    as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www",
    as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www", as_list => b"www",
    as_list => b"www",
});

struct Values;
impl Class for Values {
    fn interfaces(&self) -> &'static [&'static Interface] {
        static WIDE: [&Interface; 2] = [&VALUE_FACTORY, &VALUES];
        static NARROW: [&Interface; 2] = [&VALUE_FACTORY, &VALUES32];
        if wow::active() {
            &NARROW
        } else {
            &WIDE
        }
    }
}
interface!(VALUE_FACTORY, [IFACTORY, IINSPECTABLE, IAGILE], {
    iids => b"www", values_name => b"ww", trust => b"ww", no_instance => b"ww",
});
unsafe extern "win64" fn values_name(_: usize, out: *mut u8) -> HResult {
    hstring::give("Windows.Foundation.PropertyValue", out)
}
unsafe fn pack(kind: i32, v: &[u8], out: *mut u8) -> HResult {
    let mut bytes = [0; 16];
    bytes[..v.len()].copy_from_slice(v);
    give(out, Boxed { kind, bytes })
}
/// Leerer Wert: laut Dokumentation NULL
unsafe extern "win64" fn create_empty(_: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    fail(out, S_OK)
}
/// Ganzzahlen, Zeichen, Wahrheitswerte und Paare aus zwei Kommazahlen kommen in einem Register
unsafe extern "win64" fn create<const KIND: i32>(_: usize, v: u64, out: *mut u8) -> HResult {
    pack(KIND, &v.to_le_bytes()[..shape(KIND).0], out)
}
unsafe extern "win64" fn create_f32(_: usize, v: f32, out: *mut u8) -> HResult {
    pack(8, &v.to_le_bytes(), out)
}
unsafe extern "win64" fn create_f64(_: usize, v: f64, out: *mut u8) -> HResult {
    pack(9, &v.to_le_bytes(), out)
}
unsafe extern "win64" fn create_text(_: usize, v: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let mut own = 0usize;
    let r = hstring::duplicate(v, &mut own as *mut usize as *mut u8);
    if r < 0 {
        return fail(out, r);
    }
    pack(STRING, &own.to_le_bytes(), out)
}
/// Ein Objekt braucht keine Verpackung, es kommt selbst zurück
unsafe extern "win64" fn create_object(_: usize, v: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    Ref::new(v).put(out);
    S_OK
}
/// 16 Byte große Werte kommen in 64 Bit als Zeiger, in 32 Bit als vier Wörter
unsafe extern "win64" fn create_big<const KIND: i32>(_: usize, v: *const [u8; 16], out: *mut u8) -> HResult {
    pack(KIND, &v.read_unaligned(), out)
}
unsafe extern "win64" fn create_big32<const KIND: i32>(_: usize, a: u32, b: u32, c: u32, d: u32, out: *mut u8) -> HResult {
    let v: Vec<u8> = [a, b, c, d].iter().flat_map(|w| w.to_le_bytes()).collect();
    pack(KIND, &v, out)
}
unsafe extern "win64" fn create_list(_: usize, _n: u32, _v: usize, out: *mut u8) -> HResult {
    if first_time("PropertyValue-Felder") {
        eprintln!("nocta-pe: Windows.Foundation.PropertyValue: Felder gibt es noch nicht (KI-PE-083)");
    }
    fail(out, E_NOTIMPL)
}
macro_rules! statics {
    ($name:ident, $big:ident, $args:literal) => {
        interface!($name, [ISTATICS], {
            iids => b"www", values_name => b"ww", trust => b"ww", create_empty => b"ww", create::<1> => b"www",
            create::<2> => b"www", create::<3> => b"www", create::<4> => b"www", create::<5> => b"www",
            create::<6> => b"wqw", create::<7> => b"wqw", create_f32 => b"wfw", create_f64 => b"wdw",
            create::<10> => b"www", create::<11> => b"www", create_text => b"www", create_object => b"www",
            $big::<16> => $args, create::<14> => b"wqw", create::<15> => b"wqw", create::<17> => b"wqw",
            create::<18> => b"wqw", $big::<19> => $args,
            create_list => b"wwww", create_list => b"wwww", create_list => b"wwww", create_list => b"wwww",
            create_list => b"wwww", create_list => b"wwww", create_list => b"wwww", create_list => b"wwww",
            create_list => b"wwww", create_list => b"wwww", create_list => b"wwww", create_list => b"wwww",
            create_list => b"wwww", create_list => b"wwww", create_list => b"wwww", create_list => b"wwww",
            create_list => b"wwww", create_list => b"wwww", create_list => b"wwww",
        });
    };
}
statics!(VALUES, create_big, b"www");
statics!(VALUES32, create_big32, b"wwwwww");
