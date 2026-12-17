//! Server-Side-Decorations: Titelleiste und Rahmen im Nocta-Design.
//!
//! Stand M1: rechteckige Titelleiste + 1-px-Rahmen aus Design-Tokens. Abgerundete Ecken,
//! Schatten, Fenster-Knöpfe und Titeltext folgen mit dem Effekt-Renderer (M2).

use nocta_design::tokens;
use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle, Scale, Size};
use std::cell::{Cell, RefCell};

pub fn titlebar_height() -> i32 {
    tokens().window.titlebar_height as i32
}

pub fn border_width() -> i32 {
    tokens().window.border_width as i32
}

/// Farbe als deckendes Premultiplied-RGBA (über dem Desktop-Hintergrund).
pub fn opaque(name: &str) -> [f32; 4] {
    let t = tokens();
    t.color(name).over(t.color("background")).to_f32()
}

/// Farbe mit Alpha, vormultipliziert (für Smithay-Renderer).
pub fn premul(name: &str) -> [f32; 4] {
    let [r, g, b, a] = tokens().color(name).to_f32();
    [r * a, g * a, b * a, a]
}

/// Pro-Fenster-Daten von Nocta.
pub struct WindowData {
    pub placed: Cell<bool>,
    pub restore: Cell<Option<Rectangle<i32, Logical>>>,
    titlebar: RefCell<SolidColorBuffer>,
    borders: RefCell<[SolidColorBuffer; 4]>,
}

impl WindowData {
    pub fn get(window: &Window) -> &WindowData {
        window.user_data().insert_if_missing(|| WindowData {
            placed: Cell::new(false),
            restore: Cell::new(None),
            titlebar: RefCell::new(SolidColorBuffer::default()),
            borders: RefCell::new(Default::default()),
        });
        window.user_data().get::<WindowData>().unwrap()
    }
}

/// Rechteck der Titelleiste in Space-Koordinaten.
pub fn titlebar_rect(
    content_loc: Point<i32, Logical>,
    content_size: Size<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let tb = titlebar_height();
    Rectangle::new(
        (content_loc.x, content_loc.y - tb).into(),
        (content_size.w, tb).into(),
    )
}

/// Erzeugt die Render-Elemente der Dekoration eines Fensters (oberste zuerst).
pub fn elements(
    window: &Window,
    content_loc: Point<i32, Logical>,
    output_loc: Point<i32, Logical>,
    scale: f64,
    active: bool,
) -> Vec<SolidColorRenderElement> {
    let data = WindowData::get(window);
    let size = window.geometry().size;
    if size.w <= 0 || size.h <= 0 {
        return Vec::new();
    }
    let tb = titlebar_rect(content_loc, size);
    let bw = border_width();
    let bar_color = if active {
        opaque("surface-raised")
    } else {
        opaque("surface")
    };
    let border_color = premul(if active { "border-strong" } else { "border" });
    let scale = Scale::from(scale);
    let mut out = Vec::with_capacity(5);

    // Rahmen um Titelleiste + Inhalt (oben, unten, links, rechts)
    let outer = Rectangle::<i32, Logical>::new(
        (tb.loc.x - bw, tb.loc.y - bw).into(),
        (size.w + 2 * bw, size.h + tb.size.h + 2 * bw).into(),
    );
    let sides = [
        Rectangle::new(outer.loc, (outer.size.w, bw).into()),
        Rectangle::new(
            (outer.loc.x, outer.loc.y + outer.size.h - bw).into(),
            (outer.size.w, bw).into(),
        ),
        Rectangle::new(
            (outer.loc.x, outer.loc.y + bw).into(),
            (bw, outer.size.h - 2 * bw).into(),
        ),
        Rectangle::new(
            (outer.loc.x + outer.size.w - bw, outer.loc.y + bw).into(),
            (bw, outer.size.h - 2 * bw).into(),
        ),
    ];
    let mut borders = data.borders.borrow_mut();
    for (buf, r) in borders.iter_mut().zip(sides) {
        buf.update(r.size, border_color);
        out.push(SolidColorRenderElement::from_buffer(
            buf,
            (r.loc - output_loc).to_physical_precise_round(scale),
            scale,
            1.0,
            Kind::Unspecified,
        ));
    }

    let mut bar = data.titlebar.borrow_mut();
    bar.update(tb.size, bar_color);
    out.push(SolidColorRenderElement::from_buffer(
        &bar,
        (tb.loc - output_loc).to_physical_precise_round(scale),
        scale,
        1.0,
        Kind::Unspecified,
    ));
    out
}
