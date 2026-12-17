//! Server-Side-Decorations: Titelleiste und Rahmen im Nocta-Design.
//!
//! Titelleiste mit abgerundeten oberen Ecken, Titel und Knöpfen, darunter weicher Schatten und
//! 1-px-Kontur – alles aus Design-Tokens (siehe chrome.rs). Abrunden der unteren Inhaltsecken
//! braucht Clipping im GPU-Renderer (KNOWN_ISSUES KI-COMP-001).

use crate::chrome::{self, Button, FrameKey, TitlebarKey};
use nocta_design::tokens;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::{ImportMem, Renderer};
use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::utils::{Logical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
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

/// Pro-Fenster-Daten von Nocta.
pub struct WindowData {
    pub placed: Cell<bool>,
    pub restore: Cell<Option<Rectangle<i32, Logical>>>,
    /// Knopf unter dem Zeiger (für Hover-Symbole).
    pub hover: Cell<Option<Button>>,
    titlebar: RefCell<Option<(TitlebarKey, MemoryRenderBuffer)>>,
    frame: RefCell<Option<(FrameKey, MemoryRenderBuffer, (i32, i32))>>,
}

impl WindowData {
    pub fn get(window: &Window) -> &WindowData {
        window.user_data().insert_if_missing(|| WindowData {
            placed: Cell::new(false),
            restore: Cell::new(None),
            hover: Cell::new(None),
            titlebar: RefCell::new(None),
            frame: RefCell::new(None),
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

pub fn window_title(window: &Window) -> String {
    window
        .toplevel()
        .map(|t| {
            with_states(t.wl_surface(), |s| {
                s.data_map
                    .get::<XdgToplevelSurfaceData>()
                    .and_then(|d| d.lock().unwrap().title.clone())
                    .unwrap_or_default()
            })
        })
        .unwrap_or_default()
}

pub fn is_maximized(window: &Window) -> bool {
    window.toplevel().is_some_and(|t| {
        t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized))
    })
}

/// Render-Elemente der Dekoration: (über dem Inhalt: Titelleiste, unter dem Inhalt: Schatten/Kontur).
pub fn elements<R>(
    renderer: &mut R,
    window: &Window,
    content_loc: Point<i32, Logical>,
    output_loc: Point<i32, Logical>,
    scale: f64,
    active: bool,
) -> (
    Vec<MemoryRenderBufferRenderElement<R>>,
    Vec<MemoryRenderBufferRenderElement<R>>,
)
where
    R: Renderer + ImportMem,
    R::TextureId: Send + Clone + 'static,
{
    let data = WindowData::get(window);
    let size = window.geometry().size;
    if size.w <= 0 || size.h <= 0 {
        return (Vec::new(), Vec::new());
    }
    let tb = titlebar_rect(content_loc, size);
    let maximized = is_maximized(window);
    let scale_s = Scale::from(scale);

    // Titelleiste (gecacht)
    let key = TitlebarKey {
        width: size.w,
        title: window_title(window),
        active,
        hover: data.hover.get(),
        maximized,
    };
    let mut cache = data.titlebar.borrow_mut();
    if cache.as_ref().is_none_or(|(k, _)| *k != key) {
        let px = chrome::titlebar(&key);
        let buf = MemoryRenderBuffer::from_slice(
            &px,
            Fourcc::Argb8888,
            (size.w, tb.size.h),
            1,
            Transform::Normal,
            None,
        );
        *cache = Some((key, buf));
    }
    let mut top = Vec::new();
    let loc = (tb.loc - output_loc).to_f64().to_physical(scale_s);
    match MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        loc,
        &cache.as_ref().unwrap().1,
        None,
        None,
        None,
        Kind::Unspecified,
    ) {
        Ok(e) => top.push(e),
        Err(e) => tracing::warn!("Titelleiste nicht importierbar: {e:?}"),
    }

    // Schatten + Kontur (gecacht)
    let fkey = FrameKey {
        width: size.w,
        height: size.h + tb.size.h,
        active,
        maximized,
    };
    let mut fcache = data.frame.borrow_mut();
    if fcache.as_ref().is_none_or(|(k, _, _)| *k != fkey) {
        let f = chrome::frame(&fkey);
        let buf = MemoryRenderBuffer::from_slice(
            &f.pixels,
            Fourcc::Argb8888,
            f.size,
            1,
            Transform::Normal,
            None,
        );
        *fcache = Some((fkey, buf, f.offset));
    }
    let (_, fbuf, off) = fcache.as_ref().unwrap();
    let mut bottom = Vec::new();
    let floc = (tb.loc + Point::from(*off) - output_loc)
        .to_f64()
        .to_physical(scale_s);
    match MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        floc,
        fbuf,
        None,
        None,
        None,
        Kind::Unspecified,
    ) {
        Ok(e) => bottom.push(e),
        Err(e) => tracing::warn!("Schatten nicht importierbar: {e:?}"),
    }
    (top, bottom)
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
