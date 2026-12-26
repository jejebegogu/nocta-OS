//! Erweiterter Grafikmodus eines DC: Weltkoordinaten, Drehsinn der Bögen, gewählte Objekte.
//!
//! Quellen: Microsoft-Dokumentation „SetGraphicsMode“, „SetWorldTransform“, „ModifyWorldTransform“,
//! „XFORM“, „SetArcDirection“, „GetCurrentObject“.
//! Umgesetzt ist von der Weltabbildung nur die Verschiebung; Drehen, Scheren und Skalieren lehnt
//! `SetWorldTransform` ab (KI-PE-060).

use super::shapes::with_dc;
use crate::teb;

const GM_COMPATIBLE: i32 = 1;
const GM_ADVANCED: i32 = 2;
pub(super) const AD_COUNTERCLOCKWISE: i32 = 1;
const AD_CLOCKWISE: i32 = 2;
const ERROR_INVALID_PIXEL_FORMAT: u32 = 2000;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;

/// XFORM: eM11, eM12, eM21, eM22, eDx, eDy
type Xform = [f32; 6];
const IDENTITY: Xform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Was nur im erweiterten Modus einstellbar ist
#[derive(Clone, Copy)]
pub(super) struct Advanced {
    mode: i32,
    /// Verschiebung der Weltkoordinaten
    pub world: (i32, i32),
    pub arc_direction: i32,
}
impl Default for Advanced {
    fn default() -> Self {
        Advanced { mode: GM_COMPATIBLE, world: (0, 0), arc_direction: AD_COUNTERCLOCKWISE }
    }
}

fn fail(e: u32) -> i32 {
    crate::teb::set_last_error(e);
    0
}

extern "win64" fn SetGraphicsMode(hdc: usize, mode: i32) -> i32 {
    if mode != GM_COMPATIBLE && mode != GM_ADVANCED {
        return fail(ERROR_INVALID_PARAMETER);
    }
    with_dc(hdc, |d| {
        // Zurück geht es laut Doku nur ohne Weltabbildung
        if mode == GM_COMPATIBLE && d.advanced.world != (0, 0) {
            return 0;
        }
        std::mem::replace(&mut d.advanced.mode, mode)
    })
    .unwrap_or(0)
}
extern "win64" fn GetGraphicsMode(hdc: usize) -> i32 {
    with_dc(hdc, |d| d.advanced.mode).unwrap_or(0)
}

fn set_world(hdc: usize, x: Xform) -> i32 {
    if x[..4] != IDENTITY[..4] {
        return fail(ERROR_NOT_SUPPORTED);
    }
    let set = with_dc(hdc, |d| {
        let ok = d.advanced.mode == GM_ADVANCED;
        if ok {
            d.advanced.world = (x[4].round() as i32, x[5].round() as i32);
        }
        ok
    });
    set.unwrap_or(false) as i32
}
unsafe extern "win64" fn SetWorldTransform(hdc: usize, x: *const Xform) -> i32 {
    if x.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    set_world(hdc, x.read_unaligned())
}
unsafe extern "win64" fn GetWorldTransform(hdc: usize, x: *mut Xform) -> i32 {
    let Some((dx, dy)) = with_dc(hdc, |d| d.advanced.world).filter(|_| !x.is_null()) else {
        return fail(ERROR_INVALID_PARAMETER);
    };
    x.write_unaligned([1.0, 0.0, 0.0, 1.0, dx as f32, dy as f32]);
    1
}
unsafe extern "win64" fn ModifyWorldTransform(hdc: usize, x: *const Xform, mode: u32) -> i32 {
    const MWT_IDENTITY: u32 = 1;
    const MWT_LEFTMULTIPLY: u32 = 2;
    const MWT_RIGHTMULTIPLY: u32 = 3;
    match mode {
        MWT_IDENTITY => set_world(hdc, IDENTITY),
        // Verschiebungen sind vertauschbar: links und rechts ergeben dasselbe
        MWT_LEFTMULTIPLY | MWT_RIGHTMULTIPLY if !x.is_null() => {
            let Some((dx, dy)) = with_dc(hdc, |d| d.advanced.world) else { return 0 };
            let mut x = x.read_unaligned();
            x[4] += dx as f32;
            x[5] += dy as f32;
            set_world(hdc, x)
        }
        _ => fail(ERROR_INVALID_PARAMETER),
    }
}

/// Erst `a`, dann `b`
unsafe extern "win64" fn CombineTransform(out: *mut Xform, a: *const Xform, b: *const Xform) -> i32 {
    if out.is_null() || a.is_null() || b.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    let (a, b) = (a.read_unaligned(), b.read_unaligned());
    out.write_unaligned([
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]);
    1
}

extern "win64" fn SetArcDirection(hdc: usize, direction: i32) -> i32 {
    if direction != AD_COUNTERCLOCKWISE && direction != AD_CLOCKWISE {
        return fail(ERROR_INVALID_PARAMETER);
    }
    with_dc(hdc, |d| std::mem::replace(&mut d.advanced.arc_direction, direction)).unwrap_or(0)
}
extern "win64" fn GetArcDirection(hdc: usize) -> i32 {
    with_dc(hdc, |d| d.advanced.arc_direction).unwrap_or(0)
}

extern "win64" fn GetCurrentObject(hdc: usize, kind: u32) -> usize {
    const OBJ_PEN: u32 = 1;
    const OBJ_BRUSH: u32 = 2;
    const OBJ_FONT: u32 = 6;
    const OBJ_BITMAP: u32 = 7;
    with_dc(hdc, |d| match kind {
        OBJ_PEN => d.pen,
        OBJ_BRUSH => d.brush,
        OBJ_FONT => d.font,
        OBJ_BITMAP => d.bitmap,
        _ => 0,
    })
    .unwrap_or(0)
}

// OpenGL über WGL gibt es nicht (KI-PE-061): Kein Pixelformat ist wählbar, also hat auch nie ein
// Gerätekontext eines. Programme weichen dann auf Vulkan oder eigenes Zeichnen aus.
fn no_pixel_format() -> i32 {
    teb::set_last_error(ERROR_INVALID_PIXEL_FORMAT);
    0
}
extern "win64" fn ChoosePixelFormat(_dc: usize, _wish: usize) -> i32 {
    no_pixel_format()
}
extern "win64" fn GetPixelFormat(_dc: usize) -> i32 {
    no_pixel_format()
}
extern "win64" fn SetPixelFormat(_dc: usize, _format: i32, _desc: usize) -> i32 {
    no_pixel_format()
}
extern "win64" fn DescribePixelFormat(_dc: usize, _format: i32, _size: u32, _desc: usize) -> i32 {
    no_pixel_format()
}
extern "win64" fn SwapBuffers(_dc: usize) -> i32 {
    no_pixel_format()
}

pub(super) fn exports() -> crate::win::ExportTable {
    macro_rules! t {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const () as usize)),*] };
    }
    t![
        SetGraphicsMode,
        GetGraphicsMode,
        SetWorldTransform,
        GetWorldTransform,
        ModifyWorldTransform,
        CombineTransform,
        SetArcDirection,
        GetArcDirection,
        GetCurrentObject,
        ChoosePixelFormat,
        GetPixelFormat,
        SetPixelFormat,
        DescribePixelFormat,
        SwapBuffers,
    ]
}
