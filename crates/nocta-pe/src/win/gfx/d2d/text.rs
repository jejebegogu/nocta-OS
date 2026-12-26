//! DrawText und DrawTextLayout: der Satz kommt aus DirectWrite, gemalt wird über einen eigenen
//! IDWriteTextRenderer auf das Zeichenziel.
//!
//! Quellen: Microsoft-Dokumentation zu ID2D1RenderTarget::DrawText, DrawTextLayout,
//! D2D1_DRAW_TEXT_OPTIONS, IDWriteTextRenderer, IDWritePixelSnapping.

use super::super::com::*;
use super::path::{Matrix, Path, Point};
use super::resources::IBRUSH;
use super::target::{fill_box, glyphs, pop_box, push_box, transform_and_scale};
use crate::win::dwrite::text::{self, IPIXEL_SNAPPING, IRENDERER};

/// D2D1_DRAW_TEXT_OPTIONS
const NO_SNAP: u32 = 1;
const CLIP: u32 = 2;

/// Lebt nur während eines Zeichenaufrufs; Ziel und Pinsel hält so lange das Programm.
struct Painter {
    target: usize,
    brush: usize,
    options: u32,
}
interface!(PAINTER, [IPIXEL_SNAPPING, IRENDERER], {
    snapping_off => b"www",
    get_transform => b"www",
    pixels_per_dip => b"www",
    paint_glyphs => b"wwffwwww",
    paint_underline => b"wwffww",
    paint_strike => b"wwffww",
    paint_object => b"wwffwwww",
});
impl Class for Painter {
    fn interfaces(&self) -> &'static [&'static Interface] {
        const { &[&PAINTER] }
    }
}
impl Painter {
    /// Eine Zeichenwirkung, die ein Pinsel ist, ersetzt den Pinsel des Aufrufs.
    unsafe fn with_brush(&self, effect: usize, f: impl FnOnce(usize)) {
        let own = if effect == 0 { None } else { Ref::new(effect).query(&IBRUSH) };
        f(own.as_ref().map_or(self.brush, Ref::ptr));
    }
}
unsafe extern "win64" fn snapping_off(this: usize, _ctx: usize, out: *mut i32) -> HResult {
    out.write_unaligned((data::<Painter>(this).options & NO_SNAP != 0) as i32);
    S_OK
}
unsafe extern "win64" fn get_transform(this: usize, _ctx: usize, out: *mut Matrix) -> HResult {
    out.write_unaligned(transform_and_scale(data::<Painter>(this).target).0);
    S_OK
}
unsafe extern "win64" fn pixels_per_dip(this: usize, _ctx: usize, out: *mut f32) -> HResult {
    out.write_unaligned(transform_and_scale(data::<Painter>(this).target).1);
    S_OK
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn paint_glyphs(
    this: usize,
    _ctx: usize,
    x: f32,
    y: f32,
    _mode: u32,
    run: *const u8,
    _about: usize,
    effect: usize,
) -> HResult {
    let p = data::<Painter>(this);
    p.with_brush(effect, |b| glyphs(p.target, (x, y), run, b));
    S_OK
}
/// Unter- und Durchstreichung beginnen gleich: Breite, Dicke, Abstand zur Grundlinie.
unsafe extern "win64" fn paint_underline(this: usize, _ctx: usize, x: f32, y: f32, line: *const [f32; 3], effect: usize) -> HResult {
    let p = data::<Painter>(this);
    let [w, thick, at] = line.read_unaligned();
    p.with_brush(effect, |b| fill_box(p.target, &Path::rect([x, y + at, x + w, y + at + thick]), b));
    S_OK
}
unsafe extern "win64" fn paint_strike(this: usize, ctx: usize, x: f32, y: f32, line: *const [f32; 3], effect: usize) -> HResult {
    paint_underline(this, ctx, x, y, line, effect)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn paint_object(
    this: usize,
    ctx: usize,
    x: f32,
    y: f32,
    object: usize,
    sideways: i32,
    rtl: i32,
    effect: usize,
) -> HResult {
    text::inline_draw(object, ctx, this, x, y, [sideways as usize, rtl as usize, effect])
}

pub unsafe fn draw(target: usize, layout: usize, at: Point, size: Option<[f32; 2]>, brush: usize, options: u32) -> bool {
    let clip = size.filter(|_| options & CLIP != 0);
    if let Some([w, h]) = clip {
        push_box(target, [at.0, at.1, at.0 + w, at.1 + h]);
    }
    let p = Ref::adopt(new(Painter { target, brush, options }));
    let ok = text::draw_layout(layout, 0, p.ptr(), at.0, at.1);
    if clip.is_some() {
        pop_box(target);
    }
    ok
}
