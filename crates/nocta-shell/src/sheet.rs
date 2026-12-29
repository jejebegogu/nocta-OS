//! Shell-Flächen, die bei jedem Zoom scharf sind (D-215).
//!
//! Leiste, Insel und Dock rechnen in eigenen Punkten. Auf den Bildschirm kommen sie mit zwei
//! Faktoren: der Größe von Leiste und Dock (`ui`, Einstellungen → Anzeige, je Bildschirm) und dem
//! Zoom des Bildschirms (wp_fractional_scale_v1). [`Sheet`] rechnet Größe, Ränder und Zeiger um und
//! gibt dem Compositor ein Bild mit genau so vielen Pixeln, wie auf dem Bildschirm dafür da sind
//! (wp_viewporter). Nichts wird nachträglich gestreckt oder gestaucht.

use smithay_client_toolkit::compositor::{CompositorState, Region};
use smithay_client_toolkit::reexports::client::globals::GlobalList;
use smithay_client_toolkit::reexports::client::protocol::{wl_shm, wl_surface::WlSurface};
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, Proxy, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{Event, WpFractionalScaleV1},
};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use smithay_client_toolkit::seat::pointer::PointerEvent;
use smithay_client_toolkit::shell::{wlr_layer::LayerSurface, WaylandSurface};
use smithay_client_toolkit::shm::slot::SlotPool;
use std::cell::Cell;

/// Größe von Leiste und Dock auf einem Bildschirm laut `~/.config/nocta/display`. Der Compositor
/// schreibt die Datei (`ui NAME FAKTOR`, `*` für alle übrigen).
pub fn ui_of(output: &str) -> f64 {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")));
    base.and_then(|b| std::fs::read_to_string(b.join("nocta/display")).ok()).map_or(1.0, |t| parse_ui(&t, output))
}

fn parse_ui(text: &str, output: &str) -> f64 {
    let find = |name: &str| {
        text.lines().find_map(|l| {
            let mut it = l.split_whitespace();
            let hit = it.next() == Some("ui") && it.next() == Some(name);
            it.next().filter(|_| hit)?.parse::<f64>().ok().filter(|v| (0.25..=4.0).contains(v))
        })
    };
    find(output).or_else(|| find("*")).unwrap_or(1.0)
}

/// Wer Flächen dieser Art hat: Der Zoom unter einer Fläche hat sich geändert
pub trait Zoomed {
    fn zoomed(&mut self, surface: &WlSurface, zoom: f64);
}

/// Die beiden Protokolle; ohne sie (fremder Compositor) bleibt es bei ganzen Zahlen
#[derive(Clone)]
pub struct Sheets(Option<(WpViewporter, WpFractionalScaleManagerV1)>);

/// Kennung der Protokollobjekte, damit sie sich mit nichts anderem überschneiden
pub struct Tag;

impl<D: Zoomed + Dispatch<WpFractionalScaleV1, WlSurface>> Dispatch<WpFractionalScaleV1, WlSurface, D> for Tag {
    fn event(state: &mut D, _: &WpFractionalScaleV1, e: Event, surface: &WlSurface, _: &Connection, _: &QueueHandle<D>) {
        if let Event::PreferredScale { scale } = e {
            state.zoomed(surface, scale as f64 / 120.0);
        }
    }
}

macro_rules! silent {
    ($($t:ty),+) => {$(
        impl<D: Dispatch<$t, ()>> Dispatch<$t, (), D> for Tag {
            fn event(_: &mut D, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<D>) {}
        }
    )+};
}
silent!(WpViewporter, WpViewport, WpFractionalScaleManagerV1);

/// Die Protokolle dieses Moduls an den Zustand eines Programms anschließen
#[macro_export]
macro_rules! delegate_sheets {
    ($ty:ty) => {
        $crate::delegate_sheets!(@ $ty, wp::viewporter::client::wp_viewporter::WpViewporter, ());
        $crate::delegate_sheets!(@ $ty, wp::viewporter::client::wp_viewport::WpViewport, ());
        $crate::delegate_sheets!(@ $ty, wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, ());
        $crate::delegate_sheets!(@ $ty, wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1,
            smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface);
    };
    (@ $ty:ty, $($p:ident)::+, $data:ty) => {
        smithay_client_toolkit::reexports::client::delegate_dispatch!($ty:
            [smithay_client_toolkit::reexports::protocols::$($p)::+: $data] => $crate::sheet::Tag);
    };
}

impl Sheets {
    pub fn bind<D>(globals: &GlobalList, qh: &QueueHandle<D>) -> Sheets
    where
        D: Dispatch<WpViewporter, ()> + Dispatch<WpFractionalScaleManagerV1, ()> + 'static,
    {
        Sheets(globals.bind(qh, 1..=1, ()).ok().zip(globals.bind(qh, 1..=1, ()).ok()))
    }

    /// Spricht der Compositor beide Protokolle?
    pub fn fine(&self) -> bool {
        self.0.is_some()
    }

    /// Fläche übernehmen. `ui`: Größe von Leiste und Dock, `zoom`: vermuteter Zoom, bis der
    /// Compositor den richtigen meldet
    pub fn sheet<D>(&self, qh: &QueueHandle<D>, layer: LayerSurface, ui: f64, zoom: f64) -> Sheet
    where
        D: Dispatch<WpViewport, ()> + Dispatch<WpFractionalScaleV1, WlSurface> + 'static,
    {
        let s = layer.wl_surface();
        let fine = self.0.as_ref().map(|(v, f)| (v.get_viewport(s, qh, ()), f.get_fractional_scale(s, qh, s.clone())));
        let ui = if fine.is_some() { ui } else { 1.0 };
        Sheet { layer, fine, ui, zoom: Cell::new(zoom), size: Cell::new((0, 0)), given: Cell::new(None) }
    }
}

pub struct Sheet {
    layer: LayerSurface,
    fine: Option<(WpViewport, WpFractionalScaleV1)>,
    pub ui: f64,
    zoom: Cell<f64>,
    /// Zuletzt gewünschte Größe in eigenen Punkten
    size: Cell<(u32, u32)>,
    /// Vom Compositor zugeteilte Größe
    given: Cell<Option<(u32, u32)>>,
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // Vor der Fläche, zu der sie gehören
        if let Some((v, f)) = self.fine.take() {
            v.destroy();
            f.destroy();
        }
    }
}

impl std::ops::Deref for Sheet {
    type Target = LayerSurface;
    fn deref(&self) -> &LayerSurface {
        &self.layer
    }
}

impl PartialEq<LayerSurface> for Sheet {
    fn eq(&self, o: &LayerSurface) -> bool {
        &self.layer == o
    }
}

fn outer(ui: f64, v: u32) -> u32 {
    (v as f64 * ui - 1e-6).ceil().max(0.0) as u32
}

/// Bild `(w, h)` auf `to` bringen: überstehende Zeilen und Spalten weg, fehlende durchsichtig
fn fit(src: &[u8], (w, h): (i32, i32), dst: &mut [u8], (tw, th): (i32, i32)) {
    let (row, trow, n) = (w as usize * 4, tw as usize * 4, w.min(tw) as usize * 4);
    for y in 0..th as usize {
        let line = &mut dst[y * trow..(y + 1) * trow];
        if y < h as usize {
            line[..n].copy_from_slice(&src[y * row..y * row + n]);
            line[n..].fill(0);
        } else {
            line.fill(0);
        }
    }
}

impl Sheet {
    /// Gerätepixel je eigenem Punkt
    pub fn k(&self) -> f32 {
        (self.ui * self.zoom.get()) as f32
    }

    /// Neuer Zoom; `true`, wenn neu gezeichnet werden muss
    pub fn set_zoom(&self, zoom: f64) -> bool {
        self.zoom.replace(zoom) != zoom
    }

    pub fn zoom(&self) -> f64 {
        self.zoom.get()
    }

    // ---- Eigene Punkte → Bildschirm ----------------------------------------------------------

    /// Länge auf dem Bildschirm (logisch)
    pub fn out(&self, v: i32) -> i32 {
        (v as f64 * self.ui).round() as i32
    }

    /// Rechteck (x, y, Breite, Höhe) auf dem Bildschirm
    pub fn out_rect(&self, [x, y, w, h]: [i32; 4]) -> [i32; 4] {
        [self.out(x), self.out(y), self.out(x + w) - self.out(x), self.out(y + h) - self.out(y)]
    }

    /// Größe der Fläche auf dem Bildschirm
    pub fn outer_size(&self) -> [u32; 2] {
        let (w, h) = self.size.get();
        [outer(self.ui, w), outer(self.ui, h)]
    }

    pub fn set_size(&self, w: u32, h: u32) {
        self.size.set((w, h));
        self.layer.set_size(outer(self.ui, w), outer(self.ui, h));
    }

    pub fn set_margin(&self, top: i32, right: i32, bottom: i32, left: i32) {
        self.layer.set_margin(self.out(top), self.out(right), self.out(bottom), self.out(left));
    }

    /// Negative Werte (Sonderbedeutung im Protokoll) bleiben, wie sie sind
    pub fn set_exclusive_zone(&self, zone: i32) {
        self.layer.set_exclusive_zone(if zone > 0 { self.out(zone) } else { zone });
    }

    /// Eingabebereich aus Rechtecken (x, y, Breite, Höhe) in eigenen Punkten
    pub fn set_input(&self, compositor: &CompositorState, rects: impl IntoIterator<Item = (f32, f32, f32, f32)>) {
        let Ok(r) = Region::new(compositor) else { return };
        let ui = self.ui as f32;
        for (x, y, w, h) in rects {
            let (x0, y0) = ((x * ui).floor() as i32, (y * ui).floor() as i32);
            r.add(x0, y0, ((x + w) * ui).ceil() as i32 - x0, ((y + h) * ui).ceil() as i32 - y0);
        }
        self.layer.wl_surface().set_input_region(Some(r.wl_region()));
    }

    // ---- Bildschirm → eigene Punkte ----------------------------------------------------------

    /// Zugeteilte Größe in eigenen Punkten (0: der Compositor überlässt sie der Fläche)
    pub fn configured(&self, (w, h): (u32, u32)) -> (u32, u32) {
        let (sw, sh) = self.size.get();
        let (ow, oh) = (outer(self.ui, sw), outer(self.ui, sh));
        self.given.set(Some((if w == 0 { ow } else { w }, if h == 0 { oh } else { h })));
        let own = |v: u32, want: u32, out: u32| if v == 0 || v == out { want } else { (v as f64 / self.ui) as u32 };
        (own(w, sw, ow), own(h, sh, oh))
    }

    pub fn pointer(&self, ev: &PointerEvent) -> PointerEvent {
        PointerEvent { position: (ev.position.0 / self.ui, ev.position.1 / self.ui), ..ev.clone() }
    }

    // ---- Zeigen ------------------------------------------------------------------------------

    /// Größe in Gerätepixeln
    pub fn pixels(&self) -> (i32, i32) {
        let (sw, sh) = self.size.get();
        let (w, h) = self.given.get().unwrap_or((outer(self.ui, sw), outer(self.ui, sh)));
        let px = |v: u32| ((v as f64 * self.zoom.get()).round() as i32).max(1);
        (px(w), px(h))
    }

    /// Bild (ARGB8888) in Gerätepixeln zeigen; `damage`: geänderter Bereich, sonst alles
    pub fn show(&self, pool: &mut SlotPool, size: (i32, i32), argb: &[u8], damage: Option<(i32, i32, i32, i32)>) -> bool {
        let to = self.pixels();
        let Ok((buffer, canvas)) = pool.create_buffer(to.0, to.1, to.0 * 4, wl_shm::Format::Argb8888) else {
            eprintln!("nocta-shell: Puffer konnte nicht angelegt werden");
            return false;
        };
        fit(argb, size, canvas, to);
        let s = self.layer.wl_surface();
        match &self.fine {
            Some((view, _)) => {
                let (sw, sh) = self.size.get();
                let (w, h) = self.given.get().unwrap_or((outer(self.ui, sw), outer(self.ui, sh)));
                view.set_destination(w.max(1) as i32, h.max(1) as i32);
            }
            None => s.set_buffer_scale(self.zoom.get().round() as i32),
        }
        let (x, y, w, h) = damage.unwrap_or((0, 0, to.0, to.1));
        s.damage_buffer(x, y, w, h);
        let ok = buffer.attach_to(s).is_ok();
        if ok {
            self.layer.commit();
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_of_bar_and_dock_per_screen() {
        let t = "span=size\nui DP-3 0.75\noutput DP-3 pos=0,0\nui * 0.9\nui HDMI-A-1 9\n";
        assert_eq!(parse_ui(t, "DP-3"), 0.75);
        assert_eq!(parse_ui(t, "HDMI-A-1"), 0.9, "Unsinn zählt nicht");
        assert_eq!(parse_ui("", "DP-3"), 1.0);
    }

    #[test]
    fn outer_size_never_cuts() {
        assert_eq!((outer(0.75, 32), outer(0.75, 517), outer(1.1, 10), outer(1.0, 7), outer(0.8, 0)), (24, 388, 11, 7, 0));
    }

    #[test]
    fn picture_is_cropped_or_padded_never_stretched() {
        let src: Vec<u8> = (0..6u8).flat_map(|v| [v + 1; 4]).collect(); // 3×2
        let mut dst = vec![9u8; 2 * 3 * 4];
        fit(&src, (3, 2), &mut dst, (2, 3));
        let px: Vec<u8> = dst.chunks(4).map(|p| p[0]).collect();
        assert_eq!(px, [1, 2, 4, 5, 0, 0]);
    }
}
