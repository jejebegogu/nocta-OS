//! oleaut32: BSTR, VARIANT und SAFEARRAY (Automatisierungs-Datentypen).
//!
//! Quelle: Microsoft-Dokumentation zu SysAllocStringLen, VariantInit/Clear/Copy/ChangeType,
//! SafeArrayCreate/…/PtrOfIndex und den Strukturen VARIANT und SAFEARRAY.
//! Zeigergrößen folgen dem Programm (32-Bit: VARIANT 16 Byte, 64-Bit: 24 Byte; D-030).
//! Speicher kommt aus dem C-Heap (in 32-Bit-Programmen unter 2 GiB).

#![allow(non_snake_case)]

use super::heap;
use crate::wow;

type HResult = u32;
const S_OK: HResult = 0;
const E_INVALIDARG: HResult = 0x8007_0057;
const E_OUTOFMEMORY: HResult = 0x8007_000E;
const DISP_E_BADVARTYPE: HResult = 0x8002_0008;
const DISP_E_TYPEMISMATCH: HResult = 0x8002_0005;
const DISP_E_OVERFLOW: HResult = 0x8002_000A;
const DISP_E_BADINDEX: HResult = 0x8002_000B;
const DISP_E_ARRAYISLOCKED: HResult = 0x8002_000D;

const VT_EMPTY: u16 = 0;
const VT_NULL: u16 = 1;
const VT_I2: u16 = 2;
const VT_I4: u16 = 3;
const VT_R4: u16 = 4;
const VT_R8: u16 = 5;
const VT_CY: u16 = 6;
const VT_DATE: u16 = 7;
pub(super) const VT_BSTR: u16 = 8;
pub(super) const VT_DISPATCH: u16 = 9;
const VT_ERROR: u16 = 10;
pub(super) const VT_BOOL: u16 = 11;
pub(super) const VT_VARIANT: u16 = 12;
const VT_UNKNOWN: u16 = 13;
const VT_I1: u16 = 16;
const VT_UI1: u16 = 17;
const VT_UI2: u16 = 18;
const VT_UI4: u16 = 19;
const VT_I8: u16 = 20;
const VT_UI8: u16 = 21;
const VT_INT: u16 = 22;
const VT_UINT: u16 = 23;
const VT_ARRAY: u16 = 0x2000;
const VT_BYREF: u16 = 0x4000;

// ---- BSTR ----------------------------------------------------------------------------------
// Aufbau: 4-Byte-Länge in Bytes, dann die Zeichen, dann ein NUL-Zeichen; der BSTR zeigt auf die
// Zeichen.

/// Neuer BSTR mit diesem Text, 0 ohne Speicher
pub(super) fn bstr(s: &str) -> usize {
    let w: Vec<u16> = s.encode_utf16().collect();
    // SAFETY: Puffer mit seiner Länge
    unsafe { bstr_alloc(w.as_ptr(), w.len()) as usize }
}
unsafe fn bstr_alloc(src: *const u16, len: usize) -> *mut u16 {
    let bytes = len * 2;
    let Ok(b32) = u32::try_from(bytes) else { return std::ptr::null_mut() };
    let p = heap::malloc(bytes + 6);
    if p.is_null() {
        return std::ptr::null_mut();
    }
    std::ptr::write_unaligned(p as *mut u32, b32);
    let s = p.add(4) as *mut u16;
    if src.is_null() {
        std::ptr::write_bytes(s, 0, len);
    } else {
        std::ptr::copy(src, s, len);
    }
    *s.add(len) = 0;
    s
}

unsafe fn bstr_len(b: *const u16) -> usize {
    if b.is_null() {
        0
    } else {
        std::ptr::read_unaligned((b as *const u8).sub(4) as *const u32) as usize / 2
    }
}

unsafe extern "win64" fn SysAllocString(s: *const u16) -> *mut u16 {
    if s.is_null() {
        return std::ptr::null_mut();
    }
    bstr_alloc(s, super::wstr_len(s))
}
unsafe extern "win64" fn SysAllocStringLen(s: *const u16, len: u32) -> *mut u16 {
    bstr_alloc(s, len as usize)
}
thread_local! {
    /// Fehlerobjekt des Threads (IErrorInfo), mit eigener Referenz
    static ERROR_INFO: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
unsafe extern "win64" fn SetErrorInfo(_res: u32, info: usize) -> i32 {
    if info != 0 {
        let vt = wow::get_ptr(info as *const u8);
        wow::call_app(wow::get_ptr((vt + wow::ptr_size()) as *const u8), &[info]);
        // AddRef
    }
    let old = ERROR_INFO.with(|c| c.replace(info));
    if old != 0 {
        let vt = wow::get_ptr(old as *const u8);
        wow::call_app(wow::get_ptr((vt + 2 * wow::ptr_size()) as *const u8), &[old]);
        // Release
    }
    0
}
/// Gibt das Fehlerobjekt samt Referenz ab; S_FALSE = keins gesetzt
unsafe extern "win64" fn GetErrorInfo(_res: u32, out: *mut u8) -> i32 {
    let p = ERROR_INFO.with(|c| c.replace(0));
    wow::put_ptr(out, p);
    (p == 0) as i32
}

unsafe extern "win64" fn SysAllocStringByteLen(s: *const u8, len: u32) -> *mut u16 {
    let p = heap::malloc(len as usize + 6);
    if p.is_null() {
        return std::ptr::null_mut();
    }
    std::ptr::write_unaligned(p as *mut u32, len);
    if !s.is_null() {
        std::ptr::copy(s, p.add(4), len as usize);
    }
    *p.add(4 + len as usize) = 0;
    *p.add(5 + len as usize) = 0;
    p.add(4) as *mut u16
}
pub(super) unsafe extern "win64" fn SysFreeString(b: *mut u16) {
    if !b.is_null() {
        heap::free((b as *mut u8).sub(4));
    }
}
unsafe extern "win64" fn SysStringLen(b: *const u16) -> u32 {
    bstr_len(b) as u32
}
unsafe extern "win64" fn SysStringByteLen(b: *const u16) -> u32 {
    if b.is_null() {
        0
    } else {
        std::ptr::read_unaligned((b as *const u8).sub(4) as *const u32)
    }
}
/// SysReAllocStringLen(*pbstr, src, len): neuer BSTR, alter wird freigegeben; src darf im alten liegen
unsafe extern "win64" fn SysReAllocStringLen(pb: *mut u8, src: *const u16, len: u32) -> i32 {
    if pb.is_null() {
        return 0;
    }
    let old = wow::get_ptr(pb) as *mut u16;
    let new = bstr_alloc(src, len as usize);
    if new.is_null() {
        return 0;
    }
    SysFreeString(old);
    wow::put_ptr(pb, new as usize);
    1
}
unsafe extern "win64" fn SysReAllocString(pb: *mut u8, src: *const u16) -> i32 {
    SysReAllocStringLen(pb, src, if src.is_null() { 0 } else { super::wstr_len(src) as u32 })
}

// ---- VARIANT -------------------------------------------------------------------------------

fn variant_size() -> usize {
    if wow::active() {
        16
    } else {
        24
    }
}

unsafe fn vt(v: *const u8) -> u16 {
    std::ptr::read_unaligned(v as *const u16)
}
unsafe fn set_vt(v: *mut u8, t: u16) {
    std::ptr::write_unaligned(v as *mut u16, t)
}
/// Datenteil ab Versatz 8
unsafe fn data(v: *const u8) -> *mut u8 {
    v.add(8) as *mut u8
}

/// IUnknown::AddRef (Index 1) / Release (Index 2) eines Programm- oder eigenen Objekts
unsafe fn unknown_call(obj: usize, index: usize) {
    if obj == 0 {
        return;
    }
    let vtbl = wow::get_ptr(obj as *const u8);
    let f = wow::get_ptr((vtbl + index * wow::ptr_size()) as *const u8);
    wow::call_app(f, &[obj]);
}

unsafe extern "win64" fn VariantInit(v: *mut u8) {
    if !v.is_null() {
        std::ptr::write_bytes(v, 0, 8);
    }
}

unsafe fn clear(v: *mut u8) -> HResult {
    let t = vt(v);
    if t & VT_BYREF == 0 {
        if t & VT_ARRAY != 0 {
            let r = SafeArrayDestroy(wow::get_ptr(data(v)));
            if r != S_OK {
                return r;
            }
        } else {
            match t {
                VT_BSTR => SysFreeString(wow::get_ptr(data(v)) as *mut u16),
                VT_UNKNOWN | VT_DISPATCH => unknown_call(wow::get_ptr(data(v)), 2),
                _ => {}
            }
        }
    }
    set_vt(v, VT_EMPTY);
    S_OK
}

pub(super) unsafe extern "win64" fn VariantClear(v: *mut u8) -> HResult {
    if v.is_null() {
        return E_INVALIDARG;
    }
    clear(v)
}

unsafe fn copy_into(dst: *mut u8, src: *const u8) -> HResult {
    let n = variant_size();
    let t = vt(src);
    std::ptr::copy(src, dst, n);
    if t & VT_BYREF != 0 {
        return S_OK;
    }
    if t & VT_ARRAY != 0 {
        let mut out = 0usize;
        let r = SafeArrayCopy(wow::get_ptr(data(src)), &mut out as *mut usize as *mut u8);
        if r != S_OK {
            set_vt(dst, VT_EMPTY);
            return r;
        }
        wow::put_ptr(data(dst), out);
        return S_OK;
    }
    match t {
        VT_BSTR => {
            let b = wow::get_ptr(data(src)) as *const u16;
            let c = if b.is_null() { b as *mut u16 } else { bstr_alloc(b, bstr_len(b)) };
            wow::put_ptr(data(dst), c as usize);
        }
        VT_UNKNOWN | VT_DISPATCH => unknown_call(wow::get_ptr(data(src)), 1),
        _ => {}
    }
    S_OK
}

pub(super) unsafe extern "win64" fn VariantCopy(dst: *mut u8, src: *const u8) -> HResult {
    if dst.is_null() || src.is_null() {
        return E_INVALIDARG;
    }
    if std::ptr::eq(dst, src) {
        return S_OK;
    }
    let r = clear(dst);
    if r != S_OK {
        return r;
    }
    copy_into(dst, src)
}

/// Wert als Zahl/Text für VariantChangeType
enum Val {
    Int(i64),
    Real(f64),
    Text(String),
    Empty,
}

unsafe fn read_val(v: *const u8) -> Result<Val, HResult> {
    let d = data(v);
    let rd = |n: usize| -> [u8; 8] {
        let mut b = [0u8; 8];
        std::ptr::copy_nonoverlapping(d, b.as_mut_ptr(), n);
        b
    };
    Ok(match vt(v) {
        VT_EMPTY => Val::Empty,
        VT_I1 => Val::Int(*d as i8 as i64),
        VT_UI1 => Val::Int(*d as i64),
        VT_I2 => Val::Int(i16::from_le_bytes(rd(2)[..2].try_into().unwrap()) as i64),
        VT_UI2 => Val::Int(u16::from_le_bytes(rd(2)[..2].try_into().unwrap()) as i64),
        VT_BOOL => Val::Int(if i16::from_le_bytes(rd(2)[..2].try_into().unwrap()) != 0 { -1 } else { 0 }),
        VT_I4 | VT_INT | VT_ERROR => Val::Int(i32::from_le_bytes(rd(4)[..4].try_into().unwrap()) as i64),
        VT_UI4 | VT_UINT => Val::Int(u32::from_le_bytes(rd(4)[..4].try_into().unwrap()) as i64),
        VT_I8 | VT_UI8 => Val::Int(i64::from_le_bytes(rd(8))),
        VT_R4 => Val::Real(f32::from_le_bytes(rd(4)[..4].try_into().unwrap()) as f64),
        VT_R8 | VT_DATE => Val::Real(f64::from_le_bytes(rd(8))),
        VT_CY => Val::Real(i64::from_le_bytes(rd(8)) as f64 / 10000.0),
        VT_BSTR => {
            let b = wow::get_ptr(d) as *const u16;
            Val::Text(String::from_utf16_lossy(if b.is_null() { &[] } else { std::slice::from_raw_parts(b, bstr_len(b)) }))
        }
        _ => return Err(DISP_E_TYPEMISMATCH),
    })
}

unsafe fn write_val(dst: *mut u8, t: u16, v: Val) -> HResult {
    let int = |v: &Val| -> Result<i64, HResult> {
        match v {
            Val::Int(i) => Ok(*i),
            Val::Real(r) if r.is_finite() => Ok(r.round_ties_even() as i64),
            Val::Real(_) => Err(DISP_E_OVERFLOW),
            Val::Text(s) => s
                .trim()
                .parse::<i64>()
                .or_else(|_| s.trim().parse::<f64>().map(|r| r.round_ties_even() as i64))
                .map_err(|_| DISP_E_TYPEMISMATCH),
            Val::Empty => Ok(0),
        }
    };
    let real = |v: &Val| -> Result<f64, HResult> {
        match v {
            Val::Int(i) => Ok(*i as f64),
            Val::Real(r) => Ok(*r),
            Val::Text(s) => s.trim().parse::<f64>().map_err(|_| DISP_E_TYPEMISMATCH),
            Val::Empty => Ok(0.0),
        }
    };
    let d = data(dst);
    let range = |x: i64, lo: i64, hi: i64| if x < lo || x > hi { Err(DISP_E_OVERFLOW) } else { Ok(x) };
    let r: Result<(), HResult> = (|| {
        match t {
            VT_EMPTY | VT_NULL => {}
            VT_I1 | VT_UI1 => {
                let x = if t == VT_I1 { range(int(&v)?, -128, 127)? } else { range(int(&v)?, 0, 255)? };
                *d = x as u8;
            }
            VT_I2 | VT_UI2 => {
                let x = if t == VT_I2 { range(int(&v)?, -32768, 32767)? } else { range(int(&v)?, 0, 65535)? };
                std::ptr::write_unaligned(d as *mut u16, x as u16);
            }
            VT_BOOL => {
                let b = match &v {
                    Val::Text(s) if s.eq_ignore_ascii_case("true") => true,
                    Val::Text(s) if s.eq_ignore_ascii_case("false") => false,
                    other => int(other)? != 0,
                };
                std::ptr::write_unaligned(d as *mut i16, if b { -1 } else { 0 });
            }
            VT_I4 | VT_INT | VT_ERROR => {
                std::ptr::write_unaligned(d as *mut i32, range(int(&v)?, i32::MIN as i64, i32::MAX as i64)? as i32)
            }
            VT_UI4 | VT_UINT => std::ptr::write_unaligned(d as *mut u32, range(int(&v)?, 0, u32::MAX as i64)? as u32),
            VT_I8 | VT_UI8 => std::ptr::write_unaligned(d as *mut i64, int(&v)?),
            VT_R4 => std::ptr::write_unaligned(d as *mut f32, real(&v)? as f32),
            VT_R8 | VT_DATE => std::ptr::write_unaligned(d as *mut f64, real(&v)?),
            VT_CY => std::ptr::write_unaligned(d as *mut i64, (real(&v)? * 10000.0).round() as i64),
            VT_BSTR => {
                let s = match v {
                    Val::Int(i) => i.to_string(),
                    Val::Real(r) => r.to_string(),
                    Val::Text(s) => s,
                    Val::Empty => String::new(),
                };
                let w: Vec<u16> = s.encode_utf16().collect();
                let b = bstr_alloc(w.as_ptr(), w.len());
                if b.is_null() {
                    return Err(E_OUTOFMEMORY);
                }
                wow::put_ptr(d, b as usize);
            }
            _ => return Err(DISP_E_BADVARTYPE),
        }
        Ok(())
    })();
    match r {
        Ok(()) => {
            set_vt(dst, t);
            S_OK
        }
        Err(e) => e,
    }
}

/// VariantChangeType: Zahlen, Wahrheitswerte und Text untereinander. Text↔Zahl ohne
/// Gebietsschema (Punkt als Dezimaltrenner); Objekte, Felder und Datumstext nicht (Fehler).
unsafe extern "win64" fn VariantChangeType(dst: *mut u8, src: *const u8, _flags: u16, t: u16) -> HResult {
    if dst.is_null() || src.is_null() {
        return E_INVALIDARG;
    }
    if vt(src) == t {
        return VariantCopy(dst, src);
    }
    let v = match read_val(src) {
        Ok(v) => v,
        Err(e) => return e,
    };
    // Ergebnis erst fertig bauen, dann das Ziel freigeben (dst darf == src sein)
    let mut tmp = [0u8; 24];
    let r = write_val(tmp.as_mut_ptr(), t, v);
    if r != S_OK {
        return r;
    }
    clear(dst);
    std::ptr::copy_nonoverlapping(tmp.as_ptr(), dst, variant_size());
    S_OK
}
unsafe extern "win64" fn VariantChangeTypeEx(dst: *mut u8, src: *const u8, _lcid: u32, flags: u16, t: u16) -> HResult {
    VariantChangeType(dst, src, flags, t)
}

// ---- SAFEARRAY -----------------------------------------------------------------------------
// cDims (WORD), fFeatures (WORD), cbElements, cLocks, pvData (Zeiger), rgsabound[cDims]
// {cElements, lLbound}. rgsabound[0] im Speicher ist die rechte (schnellste) Dimension.

const FADF_HAVEVARTYPE: u16 = 0x80;
const FADF_BSTR: u16 = 0x100;
const FADF_UNKNOWN: u16 = 0x200;
const FADF_DISPATCH: u16 = 0x400;
const FADF_VARIANT: u16 = 0x800;

/// Versatz von pvData: 12 in 32 Bit, 16 in 64 Bit (natürliche Ausrichtung des Zeigers)
fn data_off() -> usize {
    12usize.next_multiple_of(wow::ptr_size())
}

struct Sa(usize);
impl Sa {
    unsafe fn dims(&self) -> usize {
        std::ptr::read_unaligned(self.0 as *const u16) as usize
    }
    unsafe fn features(&self) -> u16 {
        std::ptr::read_unaligned((self.0 + 2) as *const u16)
    }
    unsafe fn elem(&self) -> usize {
        std::ptr::read_unaligned((self.0 + 4) as *const u32) as usize
    }
    unsafe fn locks(&self) -> *mut u32 {
        (self.0 + 8) as *mut u32
    }
    unsafe fn data_slot(&self) -> *mut u8 {
        (self.0 + data_off()) as *mut u8
    }
    unsafe fn data(&self) -> usize {
        wow::get_ptr(self.data_slot())
    }
    /// (cElements, lLbound) der Dimension im Speicher (0 = rechte)
    unsafe fn bound(&self, i: usize) -> (u32, i32) {
        let b = self.0 + data_off() + wow::ptr_size() + 8 * i;
        (std::ptr::read_unaligned(b as *const u32), std::ptr::read_unaligned((b + 4) as *const i32))
    }
    unsafe fn count(&self) -> usize {
        (0..self.dims()).map(|i| self.bound(i).0 as usize).product()
    }
    /// Versatz eines Elements; `idx` in Speicherreihenfolge (wie rgsabound)
    unsafe fn offset(&self, idx: *const i32) -> Option<usize> {
        let mut off = 0usize;
        let mut stride = 1usize;
        for i in 0..self.dims() {
            let (n, lb) = self.bound(i);
            let k = *idx.add(i) as i64 - lb as i64;
            if k < 0 || k >= n as i64 {
                return None;
            }
            off += k as usize * stride;
            stride *= n as usize;
        }
        Some(off * self.elem())
    }
}

fn elem_size(t: u16) -> Option<usize> {
    Some(match t {
        VT_I1 | VT_UI1 => 1,
        VT_I2 | VT_UI2 | VT_BOOL => 2,
        VT_I4 | VT_UI4 | VT_R4 | VT_INT | VT_UINT | VT_ERROR => 4,
        VT_R8 | VT_CY | VT_DATE | VT_I8 | VT_UI8 => 8,
        VT_BSTR | VT_UNKNOWN | VT_DISPATCH => wow::ptr_size(),
        VT_VARIANT => variant_size(),
        _ => return None,
    })
}

unsafe extern "win64" fn SafeArrayCreate(t: u16, dims: u32, bounds: *const u8) -> usize {
    let Some(es) = elem_size(t) else { return 0 };
    if dims == 0 || bounds.is_null() {
        return 0;
    }
    let ps = wow::ptr_size();
    // 4 Byte vor der Struktur: VARTYPE (FADF_HAVEVARTYPE), wie unter Windows
    let head = 16 + data_off() + ps + 8 * dims as usize;
    let block = heap::calloc(1, head);
    if block.is_null() {
        return 0;
    }
    let sa = block as usize + 16;
    std::ptr::write_unaligned((sa - 4) as *mut u32, t as u32);
    std::ptr::write_unaligned(sa as *mut u16, dims as u16);
    let feat = FADF_HAVEVARTYPE
        | match t {
            VT_BSTR => FADF_BSTR,
            VT_UNKNOWN => FADF_UNKNOWN,
            VT_DISPATCH => FADF_DISPATCH,
            VT_VARIANT => FADF_VARIANT,
            _ => 0,
        };
    std::ptr::write_unaligned((sa + 2) as *mut u16, feat);
    std::ptr::write_unaligned((sa + 4) as *mut u32, es as u32);
    let mut total = 1usize;
    for i in 0..dims as usize {
        // Eingabe: linke Dimension zuerst → im Speicher umgekehrt ablegen
        let src = bounds.add(8 * i);
        let dst = sa + data_off() + ps + 8 * (dims as usize - 1 - i);
        std::ptr::copy_nonoverlapping(src, dst as *mut u8, 8);
        total = total.saturating_mul(std::ptr::read_unaligned(src as *const u32) as usize);
    }
    let d = heap::calloc(1, total.saturating_mul(es).max(1));
    if d.is_null() {
        heap::free(block);
        return 0;
    }
    wow::put_ptr((sa + data_off()) as *mut u8, d as usize);
    sa
}

/// Eindimensionales Feld ab `low` mit `count` Elementen
unsafe extern "win64" fn SafeArrayCreateVector(t: u16, low: i32, count: u32) -> usize {
    let bound = [count.to_le_bytes(), low.to_le_bytes()]; // SAFEARRAYBOUND
    SafeArrayCreate(t, 1, bound.as_ptr() as *const u8)
}

unsafe fn vartype_of(sa: &Sa) -> u16 {
    let f = sa.features();
    if f & FADF_HAVEVARTYPE != 0 {
        std::ptr::read_unaligned((sa.0 - 4) as *const u32) as u16
    } else if f & FADF_BSTR != 0 {
        VT_BSTR
    } else if f & FADF_VARIANT != 0 {
        VT_VARIANT
    } else if f & FADF_UNKNOWN != 0 {
        VT_UNKNOWN
    } else if f & FADF_DISPATCH != 0 {
        VT_DISPATCH
    } else {
        0
    }
}

/// Ein Element freigeben (BSTR, VARIANT, Schnittstelle); der Platz selbst bleibt, wie er ist
unsafe fn release_element(t: u16, p: *mut u8) {
    match t {
        VT_BSTR => SysFreeString(wow::get_ptr(p) as *mut u16),
        VT_UNKNOWN | VT_DISPATCH => unknown_call(wow::get_ptr(p), 2),
        VT_VARIANT => {
            clear(p);
        }
        _ => {}
    }
}

/// Alle Elemente freigeben und auf 0 setzen
unsafe fn release_elements(sa: &Sa) {
    let t = vartype_of(sa);
    let (base, es) = (sa.data(), sa.elem());
    if base == 0 {
        return;
    }
    for i in 0..sa.count() {
        release_element(t, (base + i * es) as *mut u8);
    }
    std::ptr::write_bytes(base as *mut u8, 0, sa.count() * es);
}

unsafe extern "win64" fn SafeArrayDestroy(psa: usize) -> HResult {
    if psa == 0 {
        return S_OK;
    }
    let sa = Sa(psa);
    if *sa.locks() != 0 {
        return DISP_E_ARRAYISLOCKED;
    }
    release_elements(&sa);
    heap::free(sa.data() as *mut u8);
    heap::free((psa - 16) as *mut u8);
    S_OK
}

/// Ändert die rechte Dimension: überzählige Elemente werden freigegeben, neue sind 0
unsafe extern "win64" fn SafeArrayRedim(psa: usize, bound: *const u8) -> HResult {
    if psa == 0 || bound.is_null() {
        return E_INVALIDARG;
    }
    let sa = Sa(psa);
    if *sa.locks() != 0 {
        return DISP_E_ARRAYISLOCKED;
    }
    let (t, es) = (vartype_of(&sa), sa.elem());
    let old = sa.bound(0).0 as usize;
    let new = (bound as *const u32).read_unaligned() as usize;
    let rows: usize = (1..sa.dims()).map(|i| sa.bound(i).0 as usize).product();
    let Some(size) = new.checked_mul(rows).and_then(|n| n.checked_mul(es)) else { return E_OUTOFMEMORY };
    let data = heap::calloc(1, size.max(1));
    if data.is_null() {
        return E_OUTOFMEMORY;
    }
    let base = sa.data() as *mut u8;
    if !base.is_null() {
        for r in 0..rows {
            let row = base.add(r * old * es);
            std::ptr::copy_nonoverlapping(row, data.add(r * new * es), old.min(new) * es);
            for i in new..old {
                release_element(t, row.add(i * es));
            }
        }
        heap::free(base);
    }
    wow::put_ptr(sa.data_slot(), data as usize);
    std::ptr::copy_nonoverlapping(bound, (psa + data_off() + wow::ptr_size()) as *mut u8, 8);
    S_OK
}

unsafe extern "win64" fn SafeArrayCopy(psa: usize, out: *mut u8) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    if psa == 0 {
        wow::put_ptr(out, 0);
        return S_OK;
    }
    let sa = Sa(psa);
    let dims = sa.dims();
    // Grenzen wieder in Eingabereihenfolge (links zuerst)
    let mut b = vec![0u8; 8 * dims];
    for i in 0..dims {
        let (n, lb) = sa.bound(dims - 1 - i);
        b[8 * i..8 * i + 4].copy_from_slice(&n.to_le_bytes());
        b[8 * i + 4..8 * i + 8].copy_from_slice(&lb.to_le_bytes());
    }
    let t = vartype_of(&sa);
    let n = SafeArrayCreate(t, dims as u32, b.as_ptr());
    if n == 0 {
        return E_OUTOFMEMORY;
    }
    let dst = Sa(n);
    let es = sa.elem();
    for i in 0..sa.count() {
        let s = (sa.data() + i * es) as *const u8;
        let d = (dst.data() + i * es) as *mut u8;
        match t {
            VT_BSTR => {
                let bs = wow::get_ptr(s) as *const u16;
                wow::put_ptr(d, if bs.is_null() { 0 } else { bstr_alloc(bs, bstr_len(bs)) as usize });
            }
            VT_VARIANT => {
                copy_into(d, s);
            }
            VT_UNKNOWN | VT_DISPATCH => {
                std::ptr::copy_nonoverlapping(s, d, es);
                unknown_call(wow::get_ptr(s), 1);
            }
            _ => std::ptr::copy_nonoverlapping(s, d, es),
        }
    }
    wow::put_ptr(out, n);
    S_OK
}

/// Ein VARIANT mit einem Feld aus diesen Elementen (je 4 Byte: VT_I4 oder VT_R4) füllen
unsafe fn put_words(out: *mut u8, t: u16, words: &[[u8; 4]]) -> HResult {
    if out.is_null() {
        return 0x8000_4003; // E_POINTER
    }
    set_vt(out, VT_EMPTY);
    let psa = SafeArrayCreateVector(t, 0, words.len() as u32);
    if psa == 0 {
        return E_OUTOFMEMORY;
    }
    std::ptr::copy_nonoverlapping(words.as_ptr() as *const u8, Sa(psa).data() as *mut u8, 4 * words.len());
    set_vt(out, VT_ARRAY | t);
    wow::put_ptr(data(out), psa);
    S_OK
}
pub(super) unsafe fn put_longs(out: *mut u8, v: &[i32]) -> i32 {
    put_words(out, VT_I4, &v.iter().map(|x| x.to_le_bytes()).collect::<Vec<_>>()) as i32
}
pub(super) unsafe fn put_floats(out: *mut u8, v: &[f32]) -> i32 {
    put_words(out, VT_R4, &v.iter().map(|x| x.to_le_bytes()).collect::<Vec<_>>()) as i32
}
/// Ein VARIANT mit einem Feld aus Texten füllen
pub(super) unsafe fn put_texts(out: *mut u8, v: &[&str]) -> i32 {
    if out.is_null() {
        return 0x8000_4003_u32 as i32; // E_POINTER
    }
    set_vt(out, VT_EMPTY);
    let psa = SafeArrayCreateVector(VT_BSTR, 0, v.len() as u32);
    if psa == 0 {
        return E_OUTOFMEMORY as i32;
    }
    for (i, s) in v.iter().enumerate() {
        wow::put_ptr((Sa(psa).data() + i * wow::ptr_size()) as *mut u8, bstr(s));
    }
    set_vt(out, VT_ARRAY | VT_BSTR);
    wow::put_ptr(data(out), psa);
    S_OK as i32
}
/// Zahlen aus einem VARIANT mit eindimensionalem Feld aus VT_I4; ein leeres VARIANT ist ein leeres Feld
pub(super) unsafe fn longs(v: *const u8) -> Option<Vec<i32>> {
    if v.is_null() {
        return None;
    }
    let psa = match vt(v) {
        t if t == VT_ARRAY | VT_I4 => wow::get_ptr(data(v)),
        t if t == VT_BYREF | VT_ARRAY | VT_I4 => match wow::get_ptr(data(v)) {
            0 => return None,
            p => wow::get_ptr(p as *const u8),
        },
        t if t == VT_BYREF | VT_VARIANT => {
            let inner = wow::get_ptr(data(v)) as *const u8;
            let nested = !inner.is_null() && vt(inner) == VT_BYREF | VT_VARIANT;
            return if nested { None } else { longs(inner) };
        }
        VT_EMPTY | VT_NULL | VT_ERROR => return Some(Vec::new()), // VT_ERROR: Argument weggelassen
        _ => return None,
    };
    if psa == 0 {
        return Some(Vec::new());
    }
    let sa = Sa(psa);
    if sa.dims() != 1 || sa.elem() != 4 {
        return None;
    }
    Some((0..sa.count()).map(|i| ((sa.data() + 4 * i) as *const i32).read_unaligned()).collect())
}
/// Ein VARIANT mit einem Feld aus Bytes füllen
pub(super) unsafe fn put_bytes(out: *mut u8, v: &[u8]) -> i32 {
    if out.is_null() {
        return 0x8000_4003_u32 as i32; // E_POINTER
    }
    set_vt(out, VT_EMPTY);
    let psa = SafeArrayCreateVector(VT_UI1, 0, v.len() as u32);
    if psa == 0 {
        return E_OUTOFMEMORY as i32;
    }
    std::ptr::copy_nonoverlapping(v.as_ptr(), Sa(psa).data() as *mut u8, v.len());
    set_vt(out, VT_ARRAY | VT_UI1);
    wow::put_ptr(data(out), psa);
    S_OK as i32
}
/// Bytes aus einem Feld, auch über einen Verweis; `None` für alles andere
pub(super) unsafe fn bytes(v: *const u8) -> Option<Vec<u8>> {
    if v.is_null() {
        return None;
    }
    let psa = match vt(v) {
        t if t == VT_ARRAY | VT_UI1 => wow::get_ptr(data(v)),
        t if t == VT_BYREF | VT_ARRAY | VT_UI1 => match wow::get_ptr(data(v)) {
            0 => return None,
            p => wow::get_ptr(p as *const u8),
        },
        t if t == VT_BYREF | VT_VARIANT => {
            let inner = wow::get_ptr(data(v)) as *const u8;
            let nested = !inner.is_null() && vt(inner) == VT_BYREF | VT_VARIANT;
            return if nested { None } else { bytes(inner) };
        }
        _ => return None,
    };
    let sa = Sa(psa);
    if psa == 0 || sa.dims() != 1 || sa.elem() != 1 {
        return None;
    }
    Some(std::slice::from_raw_parts(sa.data() as *const u8, sa.count()).to_vec())
}
/// Texte eines einfachen Felds von VARIANT-Werten, Zahlen gewandelt
pub(super) unsafe fn texts(psa: usize) -> Option<Vec<String>> {
    let sa = Sa(psa);
    if psa == 0 || sa.dims() != 1 || sa.elem() != variant_size() {
        return None;
    }
    let one = |i| match given((sa.data() + i * variant_size()) as *const u8) {
        Given::Text(t) => t,
        _ => String::new(),
    };
    Some((0..sa.count()).map(one).collect())
}
/// Schlüssel in einem VARIANT: Nummer oder Text
pub(super) enum Name {
    Number(i32),
    Text(String),
}
pub(super) unsafe fn name(v: *const u8) -> Option<Name> {
    if v.is_null() || vt(v) & VT_ARRAY != 0 {
        return None;
    }
    match read_val(v).ok()? {
        Val::Int(i) => i32::try_from(i).ok().map(Name::Number),
        Val::Text(s) => Some(Name::Text(s)),
        _ => None,
    }
}
pub(super) unsafe fn text(b: *const u16) -> String {
    String::from_utf16_lossy(if b.is_null() { &[] } else { std::slice::from_raw_parts(b, bstr_len(b)) })
}
/// VARIANT mit einem Objekt; der Verweis geht an den Empfänger über
pub(super) unsafe fn put_object(out: *mut u8, p: usize) {
    set_vt(out, VT_DISPATCH);
    wow::put_ptr(data(out), p);
}
/// VARIANT, das auf einen Wert der Art `t` an der Adresse `p` verweist
pub(super) unsafe fn put_reference(out: *mut u8, t: u16, p: *mut u8) {
    set_vt(out, VT_BYREF | t);
    wow::put_ptr(data(out), p as usize);
}
/// Einfacher Wert, den ein eingebautes Objekt als VARIANT zurückgibt
pub(super) enum Plain<'a> {
    Null,
    Bool(bool),
    Int(i32),
    Real(f64),
    Text(&'a str),
    /// Ein Verweis auf das Objekt geht an den Empfänger über
    Object(usize),
}
pub(super) unsafe fn put_plain(out: *mut u8, v: Plain) -> i32 {
    if out.is_null() {
        return 0x8000_4003_u32 as i32; // E_POINTER
    }
    std::ptr::write_bytes(out, 0, variant_size());
    let (t, d) = (vt_of(&v), data(out));
    match v {
        Plain::Null => {}
        Plain::Bool(b) => (d as *mut i16).write_unaligned(-(b as i16)),
        Plain::Int(i) => (d as *mut i32).write_unaligned(i),
        Plain::Real(r) => (d as *mut f64).write_unaligned(r),
        Plain::Text(s) => wow::put_ptr(d, bstr(s)),
        Plain::Object(p) => wow::put_ptr(d, p),
    }
    set_vt(out, t);
    S_OK as i32
}
fn vt_of(v: &Plain) -> u16 {
    match v {
        Plain::Null => VT_NULL,
        Plain::Bool(_) => VT_BOOL,
        Plain::Int(_) => VT_I4,
        Plain::Real(_) => VT_R8,
        Plain::Text(_) => VT_BSTR,
        Plain::Object(_) => VT_DISPATCH,
    }
}
/// Was in einem VARIANT steht, das ein Programm übergibt; Verweise auf ein anderes sind aufgelöst
pub(super) enum Given {
    Nothing,
    /// Text, auch aus Zahlen und Wahrheitswerten gewandelt
    Text(String),
    /// Zeiger auf ein Objekt, der Verweis bleibt beim Programm
    Object(usize),
    Bytes(Vec<u8>),
    Other,
}
pub(super) unsafe fn given(v: *const u8) -> Given {
    if v.is_null() {
        return Given::Nothing;
    }
    let inner = |v: *const u8| wow::get_ptr(data(v)) as *const u8;
    match vt(v) {
        VT_EMPTY | VT_NULL | VT_ERROR => Given::Nothing,
        VT_UNKNOWN | VT_DISPATCH => match wow::get_ptr(data(v)) {
            0 => Given::Nothing,
            p => Given::Object(p),
        },
        t if t & !VT_BYREF == VT_UNKNOWN || t & !VT_BYREF == VT_DISPATCH => match inner(v) {
            p if p.is_null() || wow::get_ptr(p) == 0 => Given::Nothing,
            p => Given::Object(wow::get_ptr(p)),
        },
        t if t == VT_BYREF | VT_VARIANT => {
            let i = inner(v);
            if i.is_null() || vt(i) == VT_BYREF | VT_VARIANT {
                Given::Other
            } else {
                given(i)
            }
        }
        t if t == VT_BYREF | VT_BSTR => match inner(v) {
            p if p.is_null() => Given::Other,
            p => Given::Text(text(wow::get_ptr(p) as *const u16)),
        },
        VT_BOOL => Given::Text((data(v) as *const i16).read_unaligned().ne(&0).to_string()),
        t if t & VT_ARRAY != 0 => bytes(v).map_or(Given::Other, Given::Bytes),
        t if t & VT_BYREF != 0 => Given::Other,
        _ => match read_val(v) {
            Ok(Val::Text(s)) => Given::Text(s),
            Ok(Val::Int(i)) => Given::Text(i.to_string()),
            Ok(Val::Real(r)) => Given::Text(r.to_string()),
            _ => Given::Other,
        },
    }
}
/// Wahrheitswert oder Zahl in einem VARIANT, für Aufrufer, denen der Unterschied zu Text wichtig ist
pub(super) enum Scalar {
    Bool(bool),
    Number(f64),
}
pub(super) unsafe fn scalar(v: *const u8) -> Option<Scalar> {
    if v.is_null() || vt(v) & (VT_BYREF | VT_ARRAY) != 0 {
        return None;
    }
    if vt(v) == VT_BOOL {
        return Some(Scalar::Bool((data(v) as *const i16).read_unaligned() != 0));
    }
    match read_val(v) {
        Ok(Val::Int(i)) => Some(Scalar::Number(i as f64)),
        Ok(Val::Real(r)) => Some(Scalar::Number(r)),
        _ => None,
    }
}
/// Eigene Kopie eines VARIANTs, die sich selbst freigibt
pub(super) struct Variant(usize);
impl Variant {
    /// `None` für Objekte, Verweise und beschädigte Werte
    pub unsafe fn of(v: *const u8) -> Option<Variant> {
        if v.is_null() || vt(v) & VT_BYREF != 0 || matches!(vt(v) & 0xFFF, VT_UNKNOWN | VT_DISPATCH | VT_VARIANT) {
            return None;
        }
        let p = heap::calloc(1, variant_size());
        if p.is_null() {
            return None;
        }
        let new = Variant(p as usize);
        (copy_into(p, v) == S_OK).then_some(new)
    }
    /// In ein noch leeres VARIANT des Programms kopieren
    pub unsafe fn give(&self, out: *mut u8) -> i32 {
        if out.is_null() {
            return 0x8000_4003_u32 as i32; // E_POINTER
        }
        copy_into(out, self.0 as *const u8) as i32
    }
}
impl Clone for Variant {
    fn clone(&self) -> Variant {
        // SAFETY: `self.0` ist ein gültiges VARIANT ohne Objekte
        unsafe { Variant::of(self.0 as *const u8).expect("Kopie eines schon kopierten Werts") }
    }
}
impl Drop for Variant {
    fn drop(&mut self) {
        // SAFETY: eigenes VARIANT aus dem C-Heap
        unsafe {
            clear(self.0 as *mut u8);
            heap::free(self.0 as *mut u8);
        }
    }
}
pub(super) fn variant_bytes() -> usize {
    variant_size()
}

unsafe extern "win64" fn SafeArrayAccessData(psa: usize, out: *mut u8) -> HResult {
    if psa == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    let sa = Sa(psa);
    *sa.locks() += 1;
    wow::put_ptr(out, sa.data());
    S_OK
}
unsafe extern "win64" fn SafeArrayUnaccessData(psa: usize) -> HResult {
    if psa == 0 {
        return E_INVALIDARG;
    }
    let sa = Sa(psa);
    if *sa.locks() == 0 {
        return 0x8000_FFFF; // E_UNEXPECTED
    }
    *sa.locks() -= 1;
    S_OK
}
unsafe extern "win64" fn SafeArrayLock(psa: usize) -> HResult {
    if psa == 0 {
        return E_INVALIDARG;
    }
    *Sa(psa).locks() += 1;
    S_OK
}
unsafe extern "win64" fn SafeArrayUnlock(psa: usize) -> HResult {
    SafeArrayUnaccessData(psa)
}

unsafe extern "win64" fn SafeArrayPtrOfIndex(psa: usize, idx: *const i32, out: *mut u8) -> HResult {
    if psa == 0 || idx.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let sa = Sa(psa);
    let Some(off) = sa.offset(idx) else { return DISP_E_BADINDEX };
    wow::put_ptr(out, sa.data() + off);
    S_OK
}

/// SafeArrayGetElement: Kopie des Elements (BSTR/VARIANT kopiert, Schnittstellen mit AddRef)
unsafe extern "win64" fn SafeArrayGetElement(psa: usize, idx: *const i32, out: *mut u8) -> HResult {
    if psa == 0 || idx.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let sa = Sa(psa);
    let Some(off) = sa.offset(idx) else { return DISP_E_BADINDEX };
    let p = (sa.data() + off) as *const u8;
    match vartype_of(&sa) {
        VT_BSTR => {
            let b = wow::get_ptr(p) as *const u16;
            wow::put_ptr(out, if b.is_null() { 0 } else { bstr_alloc(b, bstr_len(b)) as usize });
        }
        VT_VARIANT => {
            VariantInit(out);
            return copy_into(out, p);
        }
        VT_UNKNOWN | VT_DISPATCH => {
            wow::put_ptr(out, wow::get_ptr(p));
            unknown_call(wow::get_ptr(p), 1);
        }
        _ => std::ptr::copy_nonoverlapping(p, out, sa.elem()),
    }
    S_OK
}

/// SafeArrayPutElement: bei BSTR und Schnittstellen ist `v` der Wert selbst, sonst ein Zeiger
unsafe extern "win64" fn SafeArrayPutElement(psa: usize, idx: *const i32, v: usize) -> HResult {
    if psa == 0 || idx.is_null() {
        return E_INVALIDARG;
    }
    let sa = Sa(psa);
    let Some(off) = sa.offset(idx) else { return DISP_E_BADINDEX };
    let p = (sa.data() + off) as *mut u8;
    match vartype_of(&sa) {
        VT_BSTR => {
            SysFreeString(wow::get_ptr(p) as *mut u16);
            let b = v as *const u16;
            wow::put_ptr(p, if b.is_null() { 0 } else { bstr_alloc(b, bstr_len(b)) as usize });
        }
        VT_VARIANT => {
            if v == 0 {
                return E_INVALIDARG;
            }
            clear(p);
            return copy_into(p, v as *const u8);
        }
        VT_UNKNOWN | VT_DISPATCH => {
            unknown_call(v, 1);
            unknown_call(wow::get_ptr(p), 2);
            wow::put_ptr(p, v);
        }
        _ => {
            if v == 0 {
                return E_INVALIDARG;
            }
            std::ptr::copy_nonoverlapping(v as *const u8, p, sa.elem());
        }
    }
    S_OK
}

/// Dimension nDim (1 = linke) → Index im Speicher
unsafe fn dim_index(sa: &Sa, n: u32) -> Option<usize> {
    let d = sa.dims();
    (n >= 1 && n as usize <= d).then(|| d - n as usize)
}
unsafe extern "win64" fn SafeArrayGetUBound(psa: usize, n: u32, out: *mut i32) -> HResult {
    if psa == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    let sa = Sa(psa);
    let Some(i) = dim_index(&sa, n) else { return DISP_E_BADINDEX };
    let (c, lb) = sa.bound(i);
    *out = lb + c as i32 - 1;
    S_OK
}
unsafe extern "win64" fn SafeArrayGetLBound(psa: usize, n: u32, out: *mut i32) -> HResult {
    if psa == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    let sa = Sa(psa);
    let Some(i) = dim_index(&sa, n) else { return DISP_E_BADINDEX };
    *out = sa.bound(i).1;
    S_OK
}
unsafe extern "win64" fn SafeArrayGetDim(psa: usize) -> u32 {
    if psa == 0 {
        0
    } else {
        Sa(psa).dims() as u32
    }
}
unsafe extern "win64" fn SafeArrayGetElemsize(psa: usize) -> u32 {
    if psa == 0 {
        0
    } else {
        Sa(psa).elem() as u32
    }
}

unsafe extern "win64" fn SafeArrayGetVartype(psa: usize, out: *mut u16) -> HResult {
    if psa == 0 || out.is_null() {
        return E_INVALIDARG;
    }
    let t = vartype_of(&Sa(psa));
    if t == 0 {
        return E_INVALIDARG;
    }
    out.write_unaligned(t);
    S_OK
}

/// Text als Zahl mit Dezimalpunkt; das Zahlenformat der Sprache wird nicht beachtet
unsafe extern "win64" fn VarR4FromStr(s: *const u16, _lcid: u32, _flags: u32, out: *mut f32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let text = if s.is_null() { &[] } else { std::slice::from_raw_parts(s, super::wstr_len(s)) };
    match String::from_utf16_lossy(text).trim().parse::<f64>() {
        Ok(v) if v.abs() > f32::MAX as f64 => DISP_E_OVERFLOW,
        Ok(v) if v.is_finite() => {
            out.write_unaligned(v as f32);
            S_OK
        }
        _ => DISP_E_TYPEMISMATCH,
    }
}
/// Wie [`VarR4FromStr`], gerundet zur nächsten ganzen Zahl (bei .5 zur geraden); auch `&H1F`
unsafe extern "win64" fn VarUI4FromStr(s: *const u16, _lcid: u32, _flags: u32, out: *mut u32) -> HResult {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let text = if s.is_null() { &[] } else { std::slice::from_raw_parts(s, super::wstr_len(s)) };
    let text = String::from_utf16_lossy(text);
    let text = text.trim();
    let hex = text.get(..2).filter(|p| p.eq_ignore_ascii_case("&h")).and_then(|_| u32::from_str_radix(&text[2..], 16).ok());
    let v = match hex.map(f64::from).or_else(|| text.parse::<f64>().ok()) {
        Some(v) if v.is_finite() => v.round_ties_even(),
        _ => return DISP_E_TYPEMISMATCH,
    };
    if !(0.0..=u32::MAX as f64).contains(&v) {
        return DISP_E_OVERFLOW;
    }
    out.write_unaligned(v as u32);
    S_OK
}
/// VARCMP_LT 0, _EQ 1, _GT 2; ein leerer Zeiger gilt als leerer Text
unsafe extern "win64" fn VarBstrCmp(a: *const u16, b: *const u16, lcid: u32, flags: u32) -> HResult {
    let len = |p| SysStringLen(p) as i32;
    match (len(a), len(b)) {
        (0, 0) => 1,
        (0, _) => 0,
        (_, 0) => 2,
        (x, y) => (super::nls::CompareStringW(lcid, flags, a, x, b, y) - 1) as HResult,
    }
}

// ---- Typbibliotheken -----------------------------------------------------------------------
// ITypeLib/ITypeInfo sind nicht umgesetzt (KI-PE-031): Laden meldet ehrlich
// TYPE_E_CANTLOADLIBRARY, wie bei einer fehlenden oder kaputten Typbibliothek.
const TYPE_E_CANTLOADLIBRARY: u32 = 0x8002_9C4A;

unsafe extern "win64" fn LoadTypeLibEx(file: *const u16, _kind: u32, out: *mut u8) -> u32 {
    if !out.is_null() {
        crate::wow::put_ptr(out, 0);
    }
    eprintln!(
        "nocta-pe: LoadTypeLib({}): Typbibliotheken werden noch nicht unterstützt (KI-PE-031)",
        super::fs::str_w(file).unwrap_or_default()
    );
    TYPE_E_CANTLOADLIBRARY
}
unsafe extern "win64" fn LoadTypeLib(file: *const u16, out: *mut u8) -> u32 {
    LoadTypeLibEx(file, 0, out)
}
unsafe extern "win64" fn LoadRegTypeLib(_guid: *const u8, major: u16, minor: u16, _lcid: u32, out: *mut u8) -> u32 {
    if !out.is_null() {
        crate::wow::put_ptr(out, 0);
    }
    eprintln!("nocta-pe: LoadRegTypeLib(Version {major}.{minor}): Typbibliotheken werden noch nicht unterstützt (KI-PE-031)");
    TYPE_E_CANTLOADLIBRARY
}

// ---- Datum als VARIANT-Zeit (DATE: Tage seit 1899-12-30, Bruchteil = Tageszeit) ------------

/// SystemTimeToVariantTime: Millisekunden werden wie unter Windows ignoriert; Jahre 100–9999
unsafe extern "win64" fn SystemTimeToVariantTime(st: *const u16, out: *mut f64) -> i32 {
    if st.is_null() || out.is_null() {
        return 0;
    }
    let f = |i: usize| st.add(i).read_unaligned() as u32;
    let (y, m, d, h, mi, s) = (f(0), f(1), f(3), f(4), f(5), f(6));
    if !(100..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 59 {
        return 0;
    }
    let days = (super::nls::days_from_civil(y as i64, m, d) - super::nls::days_from_civil(1899, 12, 30)) as f64;
    let frac = (h * 3600 + mi * 60 + s) as f64 / 86400.0;
    // Vor 1899-12-30 zählt der Bruchteil weiterhin vorwärts in den Tag: -1,25 = 29.12.1899 06:00
    out.write_unaligned(if days < 0.0 { days - frac } else { days + frac });
    1
}
/// VariantTimeToSystemTime: auf die Sekunde gerundet, Wochentag wird berechnet
unsafe extern "win64" fn VariantTimeToSystemTime(v: f64, st: *mut u16) -> i32 {
    if st.is_null() || !v.is_finite() || !(-657_434.0..=2_958_466.0).contains(&v) {
        return 0;
    }
    let day = v.trunc();
    let mut secs = ((v - day).abs() * 86400.0).round() as i64;
    let mut dn = day as i64;
    if secs >= 86400 {
        secs -= 86400;
        dn += if v < 0.0 { -1 } else { 1 };
    }
    let unix_days = dn + super::nls::days_from_civil(1899, 12, 30);
    let (y, m, d) = super::nls::civil_from_days(unix_days);
    let dow = (unix_days + 4).rem_euclid(7); // 1970-01-01 war ein Donnerstag
    for (i, x) in [y as u16, m as u16, dow as u16, d as u16, (secs / 3600) as u16, (secs / 60 % 60) as u16, (secs % 60) as u16, 0]
        .into_iter()
        .enumerate()
    {
        st.add(i).write_unaligned(x);
    }
    1
}

pub fn exports() -> super::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SafeArrayGetVartype,
        VarBstrCmp,
        VarR4FromStr,
        VarUI4FromStr,
        SystemTimeToVariantTime,
        VariantTimeToSystemTime,
        LoadTypeLib,
        LoadTypeLibEx,
        LoadRegTypeLib,
        SysAllocString,
        SysAllocStringLen,
        SysAllocStringByteLen,
        SetErrorInfo,
        GetErrorInfo,
        SysFreeString,
        SysStringLen,
        SysStringByteLen,
        SysReAllocString,
        SysReAllocStringLen,
        VariantInit,
        VariantClear,
        VariantCopy,
        VariantChangeType,
        VariantChangeTypeEx,
        SafeArrayCreate,
        SafeArrayCreateVector,
        SafeArrayRedim,
        SafeArrayDestroy,
        SafeArrayCopy,
        SafeArrayAccessData,
        SafeArrayUnaccessData,
        SafeArrayLock,
        SafeArrayUnlock,
        SafeArrayPtrOfIndex,
        SafeArrayGetElement,
        SafeArrayPutElement,
        SafeArrayGetUBound,
        SafeArrayGetLBound,
        SafeArrayGetDim,
        SafeArrayGetElemsize,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bstr_und_variant() {
        // SAFETY: Test mit eigenen Puffern; 64-Bit-Layout (wow nicht aktiv)
        unsafe {
            let s: Vec<u16> = "Hallo".encode_utf16().collect();
            let b = SysAllocStringLen(s.as_ptr(), 5);
            assert_eq!(SysStringLen(b), 5);
            let mut v = [0u8; 24];
            VariantInit(v.as_mut_ptr());
            set_vt(v.as_mut_ptr(), VT_BSTR);
            wow::put_ptr(data(v.as_mut_ptr()), b as usize);
            let mut n = [0u8; 24];
            let five: Vec<u16> = "42".encode_utf16().collect();
            let b2 = SysAllocStringLen(five.as_ptr(), 2);
            let mut src = [0u8; 24];
            set_vt(src.as_mut_ptr(), VT_BSTR);
            wow::put_ptr(data(src.as_mut_ptr()), b2 as usize);
            assert_eq!(VariantChangeType(n.as_mut_ptr(), src.as_ptr(), 0, VT_I4), S_OK);
            assert_eq!(std::ptr::read_unaligned(data(n.as_ptr()) as *const i32), 42);
            assert_eq!(VariantChangeType(n.as_mut_ptr(), v.as_ptr(), 0, VT_I4), DISP_E_TYPEMISMATCH);
            VariantClear(v.as_mut_ptr());
            VariantClear(src.as_mut_ptr());
            assert_eq!(vt(v.as_ptr()), VT_EMPTY);
        }
    }

    #[test]
    fn safearray_zweidimensional() {
        // SAFETY: Feld wird hier angelegt und zerstört
        unsafe {
            // 2 × 3, Untergrenzen 1 und 0
            let bounds: [u32; 4] = [2, 1, 3, 0];
            let sa = SafeArrayCreate(VT_I4, 2, bounds.as_ptr() as *const u8);
            assert_ne!(sa, 0);
            let mut ub = 0;
            SafeArrayGetUBound(sa, 1, &mut ub);
            assert_eq!(ub, 2);
            SafeArrayGetUBound(sa, 2, &mut ub);
            assert_eq!(ub, 2);
            // Index im Speicher: [rechte, linke]
            let idx = [2i32, 1];
            let val = 77i32;
            assert_eq!(SafeArrayPutElement(sa, idx.as_ptr(), &val as *const i32 as usize), S_OK);
            let mut got = 0i32;
            assert_eq!(SafeArrayGetElement(sa, idx.as_ptr(), &mut got as *mut i32 as *mut u8), S_OK);
            assert_eq!(got, 77);
            assert_eq!(SafeArrayGetElement(sa, [3i32, 1].as_ptr(), &mut got as *mut i32 as *mut u8), DISP_E_BADINDEX);
            assert_eq!(SafeArrayDestroy(sa), S_OK);
        }
    }
}
