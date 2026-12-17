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

/// Bestimmt, ob `pos` im Greifbereich einer Fensterkante liegt (außerhalb des Inhalts, innerhalb
/// von `window.resize-margin` um Rahmen und Titelleiste). Liefert Kanten-Bitmaske (grabs::edge).
pub fn resize_edges_at(
    content_loc: Point<i32, Logical>,
    content_size: Size<i32, Logical>,
    pos: Point<f64, Logical>,
) -> u32 {
    use crate::grabs::edge;
    let m = tokens().window.resize_margin as f64 + border_width() as f64;
    let tb = titlebar_rect(content_loc, content_size);
    let (l, t) = (tb.loc.x as f64, tb.loc.y as f64);
    let (r, b) = (
        (content_loc.x + content_size.w) as f64,
        (content_loc.y + content_size.h) as f64,
    );
    if pos.x < l - m || pos.x > r + m || pos.y < t - m || pos.y > b + m {
        return 0;
    }
    if pos.x >= l && pos.x <= r && pos.y >= t && pos.y <= b {
        return 0; // innerhalb von Titelleiste/Inhalt
    }
    let mut e = 0;
    if pos.x < l {
        e |= edge::LEFT;
    } else if pos.x > r {
        e |= edge::RIGHT;
    }
    if pos.y < t {
        e |= edge::TOP;
    } else if pos.y > b {
        e |= edge::BOTTOM;
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grabs::edge;

    #[test]
    fn edge_detection() {
        let loc = Point::from((100, 100));
        let size = Size::from((200, 100));
        let tb = titlebar_height() as f64;
        assert_eq!(resize_edges_at(loc, size, (150.0, 150.0).into()), 0);
        assert_eq!(resize_edges_at(loc, size, (97.0, 150.0).into()), edge::LEFT);
        assert_eq!(
            resize_edges_at(loc, size, (303.0, 150.0).into()),
            edge::RIGHT
        );
        assert_eq!(
            resize_edges_at(loc, size, (150.0, 203.0).into()),
            edge::BOTTOM
        );
        assert_eq!(
            resize_edges_at(loc, size, (150.0, 100.0 - tb - 3.0).into()),
            edge::TOP
        );
        assert_eq!(
            resize_edges_at(loc, size, (303.0, 203.0).into()),
            edge::BOTTOM | edge::RIGHT
        );
        assert_eq!(resize_edges_at(loc, size, (400.0, 150.0).into()), 0);
    }
}
