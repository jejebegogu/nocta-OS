//! Zusammenstellen der Render-Elemente eines Ausgangs (unabhängig vom Renderer).

use crate::anim::Xform;
use crate::decorations;
use crate::glass::Scene;
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement};
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::utils::{CropRenderElement, Relocate, RelocateRenderElement, RescaleRenderElement};
use smithay::backend::renderer::element::{AsRenderElements, Element, Kind};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::TextureMapping;
use smithay::backend::renderer::{Bind, ExportMem, ImportAll, ImportMem, Offscreen, Renderer};
use smithay::desktop::PopupManager;
use smithay::output::Output;
use smithay::reexports::pixman::Image;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Physical, Rectangle, Scale, Transform};
use smithay::wayland::seat::WaylandFocus;

smithay::backend::renderer::element::render_elements! {
    pub WinElement<R> where R: ImportAll + ImportMem;
    Surface = WaylandSurfaceRenderElement<R>,
    Memory = MemoryRenderBufferRenderElement<R>,
    Texture = TextureRenderElement<<R as smithay::backend::renderer::RendererSuper>::TextureId>,
}

smithay::backend::renderer::element::render_elements! {
    pub NoctaElement<R> where R: ImportAll + ImportMem;
    Surface = WaylandSurfaceRenderElement<R>,
    Memory = MemoryRenderBufferRenderElement<R>,
    Solid = smithay::backend::renderer::element::solid::SolidColorRenderElement,
    /// GPU-Glas (gpu_glass.rs): Scheibe und Ecken als Textur
    Texture = TextureRenderElement<<R as smithay::backend::renderer::RendererSuper>::TextureId>,
    /// Animiertes Fenster/Panel: skaliert um einen Ursprung, dann verschoben (anim.rs)
    Anim = RelocateRenderElement<RescaleRenderElement<WinElement<R>>>,
    /// Verkleinerter Ausschnitt eines Fensters (Fenstervorschau am Dock, dock_preview.rs)
    Cropped = CropRenderElement<RescaleRenderElement<WinElement<R>>>,
}

/// Elemente eines Fensters/Panels mit einer Animations-Transformation versehen.
pub(crate) fn apply_xform<R>(group: Vec<NoctaElement<R>>, x: &Xform, scale: f64) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    if x.is_identity() {
        return group;
    }
    let origin = x.origin.to_physical_precise_round(scale);
    let offset = x.offset.to_physical_precise_round(scale);
    group
        .into_iter()
        .map(|e| {
            let inner = match e {
                NoctaElement::Surface(s) => WinElement::Surface(s),
                NoctaElement::Memory(m) => WinElement::Memory(m),
                NoctaElement::Texture(t) => WinElement::Texture(t),
                other => return other,
            };
            let r = RescaleRenderElement::from_element(inner, origin, Scale { x: x.scale.0, y: x.scale.1 });
            NoctaElement::Anim(RelocateRenderElement::from_element(r, offset, Relocate::Relative))
        })
        .collect()
}

/// Rand um das Fenster, der beim Standbild mitkommt (Schatten).
const SNAPSHOT_MARGIN: f64 = 48.0;

/// Standbild eines Fensters: `group` (Ausgangskoordinaten) offscreen zeichnen und den Bereich
/// um das Fenster ausschneiden. Liefert Puffer (Pixel 1:1) und dessen Rechteck (global, logisch).
/// Vorrats-Standbilder für Apps, die sich selbst schließen. `NOCTA_NO_IDLE_SNAPSHOT=1` schaltet
/// sie ab (Fehlersuche im VM-Test, KI-COMP-010).
fn idle_snapshots() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NOCTA_NO_IDLE_SNAPSHOT").is_none())
}

/// Bereich eines Standbilds: Fenster samt Schattenrand, auf den Bildschirm beschnitten.
/// Liefert ihn in Gerätepixeln des Ausgangs und als Rechteck (global, logisch).
fn snapshot_area(
    window: &smithay::desktop::Window,
    loc: smithay::utils::Point<i32, smithay::utils::Logical>,
    out_geo: Rectangle<i32, smithay::utils::Logical>,
    phys: (i32, i32),
    scale: f64,
) -> Option<(Rectangle<i32, Physical>, Rectangle<f64, smithay::utils::Logical>)> {
    let vr = decorations::visual_rect(window, loc);
    let og = out_geo.to_f64();
    let m = SNAPSHOT_MARGIN;
    let x0 = (vr.loc.x - m).max(og.loc.x);
    let y0 = (vr.loc.y - m).max(og.loc.y);
    let x1 = (vr.loc.x + vr.size.w + m).min(og.loc.x + og.size.w);
    let y1 = (vr.loc.y + vr.size.h + m).min(og.loc.y + og.size.h);
    let px = |v: f64, o: f64| ((v - o) * scale).round() as i32;
    let (cx0, cy0) = (px(x0, og.loc.x).clamp(0, phys.0), px(y0, og.loc.y).clamp(0, phys.1));
    let (cx1, cy1) = (px(x1, og.loc.x).clamp(0, phys.0), px(y1, og.loc.y).clamp(0, phys.1));
    let (cw, ch) = (cx1 - cx0, cy1 - cy0);
    if cw <= 0 || ch <= 0 {
        return None;
    }
    let rect = Rectangle::new((x0, y0).into(), (cw as f64 / scale, ch as f64 / scale).into());
    Some((Rectangle::new((cx0, cy0).into(), (cw, ch).into()), rect))
}

fn snapshot_buffer(pixels: &[u8], area: Rectangle<i32, Physical>) -> Option<MemoryRenderBuffer> {
    let (w, h) = (area.size.w, area.size.h);
    (pixels.len() >= (w * h * 4) as usize)
        .then(|| MemoryRenderBuffer::from_slice(pixels, Fourcc::Argb8888, (w, h), 1, Transform::Normal, None))
}

fn take_snapshot<R>(
    renderer: &mut R,
    group: &[NoctaElement<R>],
    window: &smithay::desktop::Window,
    loc: smithay::utils::Point<i32, smithay::utils::Logical>,
    out_geo: Rectangle<i32, smithay::utils::Logical>,
    phys: (i32, i32),
    scale: f64,
) -> Option<(MemoryRenderBuffer, Rectangle<f64, smithay::utils::Logical>)>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let (area, rect) = snapshot_area(window, loc, out_geo, phys, scale)?;
    let _w = crate::watchdog::enter(crate::watchdog::Stage::Snapshot);
    let pixels = renderer.capture_snapshot(group, area, scale)?;
    Some((snapshot_buffer(&pixels, area)?, rect))
}

/// Vorgehaltenes Bild eines Fensters für Apps, die sich selbst schließen. Mit GLES bleibt es als
/// Textur auf der GPU und wird erst ausgelesen, wenn das Fenster wirklich verschwindet: Das
/// Auslesen hält die Hauptschleife an, und mit ihr den Mauszeiger.
pub struct KeptFrame {
    data: Kept,
    area: Rectangle<i32, Physical>,
    rect: Rectangle<f64, smithay::utils::Logical>,
}

enum Kept {
    Pixels(MemoryRenderBuffer),
    Gpu(Box<dyn std::any::Any>),
}

fn keep_frame<R>(
    renderer: &mut R,
    group: &[NoctaElement<R>],
    window: &smithay::desktop::Window,
    loc: smithay::utils::Point<i32, smithay::utils::Logical>,
    out_geo: Rectangle<i32, smithay::utils::Logical>,
    phys: (i32, i32),
    scale: f64,
) -> Option<KeptFrame>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let (area, rect) = snapshot_area(window, loc, out_geo, phys, scale)?;
    let _w = crate::watchdog::enter(crate::watchdog::Stage::Snapshot);
    let data = match renderer.keep_snapshot(group, area, scale) {
        Some(t) => Kept::Gpu(t),
        None => Kept::Pixels(snapshot_buffer(&renderer.capture_snapshot(group, area, scale)?, area)?),
    };
    Some(KeptFrame { data, area, rect })
}

/// Vorgehaltenes Bild in ein Standbild für die Schließen-Animation umwandeln
fn kept_to_snapshot<R>(renderer: &mut R, k: KeptFrame) -> Option<(MemoryRenderBuffer, Rectangle<f64, smithay::utils::Logical>)>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let buf = match k.data {
        Kept::Pixels(b) => b,
        Kept::Gpu(t) => {
            let _w = crate::watchdog::enter(crate::watchdog::Stage::Snapshot);
            snapshot_buffer(&renderer.read_kept(t, k.area)?, k.area)?
        }
    };
    Some((buf, k.rect))
}

/// Elemente aus einem Standbild: Genie-Streifen oder ein ausblendendes Bild (Schließen).
fn snap_elements<R>(
    renderer: &mut R,
    buf: &MemoryRenderBuffer,
    rect: Rectangle<f64, smithay::utils::Logical>,
    anim: crate::anim::SnapAnim,
    out_loc: smithay::utils::Point<i32, smithay::utils::Logical>,
    scale: f64,
) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let (p, target) = match anim {
        crate::anim::SnapAnim::Genie(p, target) => (p, target),
        crate::anim::SnapAnim::Hole(t) => return hole_elements(renderer, buf, rect, t, out_loc, scale),
        crate::anim::SnapAnim::Fade { alpha, scale: s, dy } => {
            let (w, h) = (rect.size.w * s, rect.size.h * s);
            let x = rect.loc.x + (rect.size.w - w) / 2.0 - out_loc.x as f64;
            let y = rect.loc.y + (rect.size.h - h) / 2.0 + dy - out_loc.y as f64;
            return MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                ((x * scale).round(), (y * scale).round()),
                buf,
                Some(alpha.clamp(0.0, 1.0)),
                None,
                Some((w.round() as i32, h.round() as i32).into()),
                Kind::Unspecified,
            )
            .map(|e| vec![NoctaElement::Memory(e)])
            .unwrap_or_default();
        }
    };
    // Pufferpixel = physische Pixel; Quellrechteck in Pufferkoordinaten (Pufferskala 1)
    let (bw, bh) = (rect.size.w * scale, rect.size.h * scale);
    // Letztes Stück blendet leicht aus, damit der Rest im Symbol nicht hart abreißt
    let alpha = (1.0 - ((p - 0.8) / 0.2).clamp(0.0, 1.0) * 0.7) as f32;
    let o = out_loc.to_f64();
    let mut out = Vec::new();
    for s in crate::anim::genie_strips(rect, target, p, 3.0 / scale.max(1.0)) {
        let top = ((s.dst.loc.y - o.y) * scale).round();
        let bottom = ((s.dst.loc.y + s.dst.size.h - o.y) * scale).round();
        let h = ((bottom - top) / scale).round() as i32;
        let w = s.dst.size.w.round().max(1.0) as i32;
        if h <= 0 {
            continue;
        }
        let src = Rectangle::new((0.0, s.src_v.0 * bh).into(), (bw, (s.src_v.1 - s.src_v.0) * bh).into());
        let x = ((s.dst.loc.x - o.x) * scale).round();
        match MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            (x, top),
            buf,
            (alpha < 1.0).then_some(alpha),
            Some(src),
            Some((w, h).into()),
            Kind::Unspecified,
        ) {
            Ok(e) => out.push(NoctaElement::Memory(e)),
            Err(e) => {
                tracing::warn!("Genie-Streifen nicht importierbar: {e:?}");
                break;
            }
        }
    }
    out
}

thread_local! {
    /// Mip-Kette des Standbilds, das gerade geschlossen wird: (Rechteck, Größe, letztes t, Kette)
    static HOLE_MIPS: std::cell::RefCell<Option<(Rectangle<f64, smithay::utils::Logical>, (i32, i32), f32, std::rc::Rc<crate::hole::Mips>)>> =
        const { std::cell::RefCell::new(None) };
    /// Zuletzt gerechnetes Bild (gleiches t auf mehreren Ausgängen nur einmal rechnen)
    static HOLE_FRAME: std::cell::RefCell<Option<(f32, MemoryRenderBuffer, (f32, f32), f32, (i32, i32))>> =
        const { std::cell::RefCell::new(None) };
}

/// Schließen: das Standbild als zusammenhängende, geknüllte Fläche in die Mitte gezogen
/// (hole.rs rechnet die Verzerrung auf der CPU, hier wird nur das fertige Bild gezeichnet).
fn hole_elements<R>(
    renderer: &mut R,
    buf: &MemoryRenderBuffer,
    rect: Rectangle<f64, smithay::utils::Logical>,
    t: f32,
    out_loc: smithay::utils::Point<i32, smithay::utils::Logical>,
    scale: f64,
) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    // Standbild hat 1:1 physische Pixel (take_snapshot)
    let (bw, bh) = ((rect.size.w * scale).round() as i32, (rect.size.h * scale).round() as i32);
    // Mip-Kette einmal je Schließen bauen (neues Rechteck oder t läuft wieder von vorn)
    let mips = HOLE_MIPS.with(|m| {
        let mut m = m.borrow_mut();
        let fresh = match m.as_ref() {
            Some((r, s, last, _)) => *r != rect || *s != (bw, bh) || t < *last,
            None => true,
        };
        if fresh {
            let mut copy = Vec::new();
            let mut b = buf.clone();
            let _ = b.render().draw(|mem: &mut [u8]| -> Result<Vec<Rectangle<i32, smithay::utils::Buffer>>, ()> {
                copy.extend_from_slice(mem);
                Ok(Vec::new())
            });
            if copy.len() < (bw * bh * 4) as usize {
                return None;
            }
            *m = Some((rect, (bw, bh), t, std::rc::Rc::new(crate::hole::Mips::new(&copy, bw, bh))));
        }
        let e = m.as_mut().unwrap();
        e.2 = t;
        Some(e.3.clone())
    });
    let Some(mips) = mips else { return Vec::new() };
    let frame = HOLE_FRAME.with(|f| {
        let mut f = f.borrow_mut();
        if f.as_ref().is_none_or(|(ft, ..)| *ft != t) {
            *f = crate::hole::warp(&mips, t).map(|w| {
                let mb = MemoryRenderBuffer::from_slice(&w.pixels, Fourcc::Argb8888, w.size, 1, Transform::Normal, None);
                (t, mb, w.origin, w.step, w.size)
            });
        }
        f.clone()
    });
    let Some((_, mb, origin, step, wsize)) = frame else { return Vec::new() };
    // Pufferpixel des Standbilds = physische Pixel; Ziel in logischen Einheiten
    let o = out_loc.to_f64();
    let x = (rect.loc.x - o.x) * scale + origin.0 as f64;
    let y = (rect.loc.y - o.y) * scale + origin.1 as f64;
    let lw = ((wsize.0 as f64 * step as f64 / scale).round() as i32).max(1);
    let lh = ((wsize.1 as f64 * step as f64 / scale).round() as i32).max(1);
    MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        (x.round(), y.round()),
        &mb,
        None,
        // ganzer Puffer als Quelle, sonst wird nur beschnitten statt skaliert
        Some(Rectangle::from_size((wsize.0 as f64, wsize.1 as f64).into())),
        Some((lw, lh).into()),
        Kind::Unspecified,
    )
    .map(|e| vec![NoctaElement::Memory(e)])
    .unwrap_or_default()
}

/// Gesperrt: nur die Lock-Surface dieses Ausgangs über Schwarz – sonst nichts (lock.rs).
fn locked_elements<R>(
    renderer: &mut R,
    state: &Nocta,
    output: &Output,
    phys: smithay::utils::Size<i32, smithay::utils::Physical>,
) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::element::Id;
    use smithay::backend::renderer::utils::CommitCounter;
    let scale = output.current_scale().fractional_scale();
    let mut v: Vec<NoctaElement<R>> = Vec::new();
    if let Some(s) = state.lock.surface_for(output) {
        v.extend(
            render_elements_from_surface_tree(renderer, s.wl_surface(), (0, 0), Scale::from(scale), 1.0, Kind::Unspecified)
                .into_iter()
                .map(NoctaElement::Surface),
        );
    }
    thread_local! {
        static BLACK_ID: Id = Id::new();
    }
    let id = BLACK_ID.with(|i| i.clone());
    v.push(NoctaElement::Solid(SolidColorRenderElement::new(
        id,
        Rectangle::from_size(phys),
        CommitCounter::default(),
        [0.0, 0.0, 0.0, 1.0],
        Kind::Unspecified,
    )));
    v
}

/// Löschfarbe unter dem Hintergrundbild.
pub fn clear_color() -> [f32; 4] {
    decorations::opaque("background")
}

/// Renderer, die eine Teilszene offscreen zeichnen und auslesen können – Grundlage für echtes
/// Glas (Blur dessen, was hinter einem Fenster liegt). Ohne diese Fähigkeit (Standard: `None`)
/// zeigt das Glas nur das Hintergrundbild (KI-COMP-003).
pub trait SceneCapture: Renderer + ImportAll + ImportMem + Sized
where
    <Self as smithay::backend::renderer::RendererSuper>::TextureId: Clone + Send + 'static,
{
    /// Zeichnet `elements` (oberstes zuerst) in einen Puffer der Größe `size` und liefert
    /// ARGB8888-Pixel zurück.
    fn capture_scene(&mut self, _elements: &[NoctaElement<Self>], _size: (i32, i32), _scale: f64) -> Option<Vec<u8>> {
        None
    }
    /// Wie `capture_scene`, aber auf durchsichtigem Grund und mit Alphakanal
    /// (vormultipliziert) – für Standbilder einzelner Fenster (Genie-Effekt).
    /// Nur der Bereich `area` (Gerätepixel des Ausgangs) wird gezeichnet und ausgelesen.
    fn capture_snapshot(&mut self, _elements: &[NoctaElement<Self>], _area: Rectangle<i32, Physical>, _scale: f64) -> Option<Vec<u8>> {
        None
    }
    /// `elements` als Bild für das Karussell (carousel_scene.rs) auf dem Grund `clear`; mit GLES
    /// bleibt es auf der GPU
    fn picture(
        &mut self,
        elements: &[NoctaElement<Self>],
        size: (i32, i32),
        clear: [f32; 4],
    ) -> Option<std::rc::Rc<crate::carousel_scene::Tex>>;
    /// Räumliche Flächen zeichnen (carousel_scene::gpu). None = Renderer kann es nicht, dann CPU
    fn draw_planes(
        &mut self,
        _quads: &[crate::carousel_scene::Quad],
        _size: (i32, i32),
        _scale: f64,
    ) -> Option<<Self as smithay::backend::renderer::RendererSuper>::TextureId> {
        None
    }
    /// Wie `capture_snapshot`, aber das Bild bleibt auf der GPU (kein Warten auf die Grafikkarte).
    /// None = Renderer kann es nicht.
    fn keep_snapshot(
        &mut self,
        _elements: &[NoctaElement<Self>],
        _area: Rectangle<i32, Physical>,
        _scale: f64,
    ) -> Option<Box<dyn std::any::Any>> {
        None
    }
    /// Gestrecktes Bild (Schatten) auf der GPU in eine Textur zeichnen, statt die volle Größe zu
    /// rechnen und hochzuladen. None = Renderer kann es nicht, dann `Stretch::expand`.
    fn compose(&mut self, _s: &crate::chrome::Stretch) -> Option<<Self as smithay::backend::renderer::RendererSuper>::TextureId> {
        None
    }
    /// Bild aus `keep_snapshot` auslesen
    fn read_kept(&mut self, _kept: Box<dyn std::any::Any>, _area: Rectangle<i32, Physical>) -> Option<Vec<u8>> {
        None
    }
    /// Runde Ecken eines Fensters ohne Nocta-Rahmen (D-094) auf der GPU, siehe gpu_glass::run_corners.
    fn gpu_corners(
        &mut self,
        _elements: &[NoctaElement<Self>],
        _size: (i32, i32),
        _scale: f64,
        _owner: &smithay::utils::user_data::UserDataMap,
        _pane: &crate::gpu_glass::Pane,
        _corner: i32,
    ) -> Option<crate::gpu_glass::Corners<<Self as smithay::backend::renderer::RendererSuper>::TextureId>> {
        None
    }
    /// Glas-Tabs des Browsers (gpu_glass::run_strip): `content` ist das Fenster ohne Rahmen
    fn gpu_strip(
        &mut self,
        _content: &[NoctaElement<Self>],
        _scale: f64,
        _owner: &smithay::utils::user_data::UserDataMap,
        _strip: &crate::gpu_glass::Strip,
        _pane: &(<Self as smithay::backend::renderer::RendererSuper>::TextureId, smithay::backend::renderer::element::Id),
    ) -> Option<(<Self as smithay::backend::renderer::RendererSuper>::TextureId, smithay::backend::renderer::element::Id)> {
        None
    }
    /// Glas-Zwischenspeicher eines Fensters für einen Bildschirm freigeben, auf dem es nicht liegt
    fn forget_glass(&mut self, _owner: &smithay::utils::user_data::UserDataMap, _output: u64) {}
    /// Glas auf der GPU (gpu_glass.rs): Szene `elements` als Textur (nur der Teil um die Scheibe),
    /// weichgezeichnet, Scheibe und Ecken. None = Renderer kann es nicht, dann CPU-Glas.
    fn gpu_glass(
        &mut self,
        _elements: &[NoctaElement<Self>],
        _size: (i32, i32),
        _scale: f64,
        _owner: &smithay::utils::user_data::UserDataMap,
        _req: &crate::gpu_glass::Request,
    ) -> Option<crate::gpu_glass::Output<<Self as smithay::backend::renderer::RendererSuper>::TextureId>> {
        None
    }
}

impl SceneCapture for PixmanRenderer {
    fn picture(
        &mut self,
        elements: &[NoctaElement<Self>],
        size: (i32, i32),
        clear: [f32; 4],
    ) -> Option<std::rc::Rc<crate::carousel_scene::Tex>> {
        Some(crate::carousel_scene::Tex::from_pixels(size, pixman_capture(self, elements, size, 1.0, clear)?))
    }
    fn capture_scene(&mut self, elements: &[NoctaElement<Self>], size: (i32, i32), scale: f64) -> Option<Vec<u8>> {
        pixman_capture(self, elements, size, scale, clear_color())
    }
    fn capture_snapshot(&mut self, elements: &[NoctaElement<Self>], area: Rectangle<i32, Physical>, scale: f64) -> Option<Vec<u8>> {
        pixman_capture(self, &shifted(elements, area), (area.size.w, area.size.h), scale, [0.0; 4])
    }
}

/// Elemente so verschoben, dass `area` bei (0, 0) beginnt (Ausschnitt statt ganzem Bildschirm)
fn shifted<E: smithay::backend::renderer::element::Element>(
    elements: &[E],
    area: Rectangle<i32, Physical>,
) -> Vec<RelocateRenderElement<&E>> {
    let off = smithay::utils::Point::from((-area.loc.x, -area.loc.y));
    elements.iter().map(|e| RelocateRenderElement::from_element(e, off, Relocate::Relative)).collect()
}

/// Teil der Szene, der `area` berührt, dorthin verschoben, samt Inhaltsschlüssel. Was außerhalb
/// liegt, zählt nicht mit: Ändert sich etwas mitten im Fenster, bleibt das Glas von Leiste und
/// Dock unverändert, statt bei jedem Hover den ganzen Bildschirm neu zu zeichnen.
fn scene_part<E: smithay::backend::renderer::element::Element>(
    elements: &[E],
    area: Rectangle<i32, Physical>,
    scale: f64,
) -> (Vec<RelocateRenderElement<&E>>, u64) {
    let sc = Scale::from(scale);
    let off = smithay::utils::Point::from((-area.loc.x, -area.loc.y));
    let part: Vec<_> = elements
        .iter()
        .filter(|e| e.geometry(sc).overlaps(area))
        .map(|e| RelocateRenderElement::from_element(e, off, Relocate::Relative))
        .collect();
    let key = scene_key(&part, (area.size.w, area.size.h), scale);
    (part, key)
}

fn pixman_capture<E: smithay::backend::renderer::element::RenderElement<PixmanRenderer>>(
    r: &mut PixmanRenderer,
    elements: &[E],
    size: (i32, i32),
    scale: f64,
    clear: [f32; 4],
) -> Option<Vec<u8>> {
    let mut buf: Image<'static, 'static> = r.create_buffer(Fourcc::Argb8888, size.into()).ok()?;
    let mut dt = OutputDamageTracker::new(size, scale, Transform::Normal);
    {
        let mut fb = r.bind(&mut buf).ok()?;
        dt.render_output(r, &mut fb, 0, elements, clear).ok()?;
    }
    let fb = r.bind(&mut buf).ok()?;
    let mapping = r.copy_framebuffer(&fb, Rectangle::from_size(size.into()), Fourcc::Argb8888).ok()?;
    drop(fb);
    r.map_texture(&mapping).ok().map(|b| b.to_vec())
}

/// GLES: Szene in eine Offscreen-Textur zeichnen und per glReadPixels auslesen.
/// GL liefert Zeilen von unten nach oben und RGBA; beides wird hier nach ARGB8888 (B, G, R, A,
/// oberste Zeile zuerst) umgesetzt. Getestet mit Mesa-Software-Rendering (Test unten).
impl SceneCapture for GlesRenderer {
    fn picture(
        &mut self,
        elements: &[NoctaElement<Self>],
        size: (i32, i32),
        clear: [f32; 4],
    ) -> Option<std::rc::Rc<crate::carousel_scene::Tex>> {
        Some(crate::carousel_scene::Tex::from_gpu(size, gles_scene_texture(self, elements, size, 1.0, clear)?))
    }
    fn draw_planes(&mut self, quads: &[crate::carousel_scene::Quad], size: (i32, i32), scale: f64) -> Option<GlesTexture> {
        crate::carousel_scene::gpu(self, quads, size, scale)
    }
    fn capture_scene(&mut self, elements: &[NoctaElement<Self>], size: (i32, i32), scale: f64) -> Option<Vec<u8>> {
        gles_capture(self, elements, size, scale, clear_color(), false)
    }
    fn capture_snapshot(&mut self, elements: &[NoctaElement<Self>], area: Rectangle<i32, Physical>, scale: f64) -> Option<Vec<u8>> {
        gles_capture(self, &shifted(elements, area), (area.size.w, area.size.h), scale, [0.0; 4], true)
    }
    fn keep_snapshot(
        &mut self,
        elements: &[NoctaElement<Self>],
        area: Rectangle<i32, Physical>,
        scale: f64,
    ) -> Option<Box<dyn std::any::Any>> {
        let tex = gles_scene_texture(self, &shifted(elements, area), (area.size.w, area.size.h), scale, [0.0; 4])?;
        Some(Box::new(tex))
    }
    fn compose(&mut self, s: &crate::chrome::Stretch) -> Option<GlesTexture> {
        let buf = MemoryRenderBuffer::from_slice(&s.small.pixels, Fourcc::Argb8888, s.small.size, 1, Transform::Normal, None);
        let mut elements = Vec::new();
        for ((sx, sy, sw, sh), (dx, dy, dw, dh)) in s.parts() {
            let src = Rectangle::new((sx as f64, sy as f64).into(), (sw as f64, sh as f64).into());
            let at = (dx as f64, dy as f64);
            let e = MemoryRenderBufferRenderElement::from_buffer(self, at, &buf, None, Some(src), Some((dw, dh).into()), Kind::Unspecified);
            elements.push(e.ok()?);
        }
        gles_scene_texture(self, &elements, s.size, 1.0, [0.0; 4])
    }
    fn read_kept(&mut self, kept: Box<dyn std::any::Any>, area: Rectangle<i32, Physical>) -> Option<Vec<u8>> {
        let mut tex = *kept.downcast::<GlesTexture>().ok()?;
        gles_read(self, &mut tex, (area.size.w, area.size.h), true)
    }
    fn forget_glass(&mut self, owner: &smithay::utils::user_data::UserDataMap, output: u64) {
        use crate::gpu_glass::{Cache, CornerCache, PerOutput, StripCache};
        if let Some(c) = owner.get::<PerOutput<StripCache<GlesTexture>>>() {
            c.forget(output);
        }
        if let Some(c) = owner.get::<PerOutput<Cache<GlesTexture>>>() {
            c.forget(output);
        }
        if let Some(c) = owner.get::<PerOutput<CornerCache<GlesTexture>>>() {
            c.forget(output);
        }
    }
    fn gpu_corners(
        &mut self,
        elements: &[NoctaElement<Self>],
        size: (i32, i32),
        scale: f64,
        owner: &smithay::utils::user_data::UserDataMap,
        pane: &crate::gpu_glass::Pane,
        corner: i32,
    ) -> Option<crate::gpu_glass::Corners<GlesTexture>> {
        if gpu_glass_off() {
            return None;
        }
        let cache =
            owner.get_or_insert(crate::gpu_glass::PerOutput::<crate::gpu_glass::CornerCache<GlesTexture>>::default).of(glass_output());
        let area = crate::gpu_glass::region(pane, 0, size);
        let (part, key) = scene_part(elements, area, scale);
        let pane = crate::gpu_glass::Pane { x: pane.x - area.loc.x, y: pane.y - area.loc.y, ..*pane };
        crate::gpu_glass::run_corners(self, &cache, key, (area.size.w, area.size.h), &pane, corner, |r| {
            let _w = crate::watchdog::enter(crate::watchdog::Stage::Glass);
            GLASS_CAPTURES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            gles_scene_texture(r, &part, (area.size.w, area.size.h), scale, clear_color())
        })
    }
    fn gpu_glass(
        &mut self,
        elements: &[NoctaElement<Self>],
        size: (i32, i32),
        scale: f64,
        owner: &smithay::utils::user_data::UserDataMap,
        req: &crate::gpu_glass::Request,
    ) -> Option<crate::gpu_glass::Output<GlesTexture>> {
        if gpu_glass_off() {
            return None;
        }
        let cache = owner.get_or_insert(crate::gpu_glass::PerOutput::<crate::gpu_glass::Cache<GlesTexture>>::default).of(glass_output());
        let area = crate::gpu_glass::region(&req.pane, req.levels, size);
        let (part, key) = scene_part(elements, area, scale);
        let mut req = *req;
        (req.pane.x, req.pane.y) = (req.pane.x - area.loc.x, req.pane.y - area.loc.y);
        let layout = layout_key(&part, (area.size.w, area.size.h), scale);
        crate::gpu_glass::run(self, &cache, (key, layout), (area.size.w, area.size.h), &req, |r| {
            let _w = crate::watchdog::enter(crate::watchdog::Stage::Glass);
            GLASS_CAPTURES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            gles_scene_texture(r, &part, (area.size.w, area.size.h), scale, clear_color())
        })
    }
    fn gpu_strip(
        &mut self,
        content: &[NoctaElement<Self>],
        scale: f64,
        owner: &smithay::utils::user_data::UserDataMap,
        strip: &crate::gpu_glass::Strip,
        pane: &(GlesTexture, smithay::backend::renderer::element::Id),
    ) -> Option<(GlesTexture, smithay::backend::renderer::element::Id)> {
        let cache =
            owner.get_or_insert(crate::gpu_glass::PerOutput::<crate::gpu_glass::StripCache<GlesTexture>>::default).of(glass_output());
        let (part, key) = scene_part(content, strip.area, scale);
        crate::gpu_glass::run_strip(self, &cache, key, strip, pane, |r| {
            gles_scene_texture(r, &part, (strip.area.size.w, strip.area.size.h), scale, clear_color())
        })
    }
}

thread_local! {
    /// Bildschirm, der gerade gezeichnet wird (Hash des Namens), für den Glas-Zwischenspeicher
    static GLASS_OUTPUT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn glass_output() -> u64 {
    GLASS_OUTPUT.with(|o| o.get())
}

/// NOCTA_GLASS=cpu erzwingt das CPU-Glas (Vergleich, Fehlersuche)
fn gpu_glass_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var("NOCTA_GLASS").is_ok_and(|v| v == "cpu"))
}

/// GLES: Elemente offscreen in eine Textur zeichnen (ohne Auslesen).
pub fn gles_scene_texture<E: smithay::backend::renderer::element::RenderElement<GlesRenderer>>(
    r: &mut GlesRenderer,
    elements: &[E],
    size: (i32, i32),
    scale: f64,
    clear: [f32; 4],
) -> Option<GlesTexture> {
    let mut tex = crate::gpu_glass::texture(r, size)?;
    let mut dt = OutputDamageTracker::new(size, scale, Transform::Normal);
    {
        let mut fb = r.bind(&mut tex).ok()?;
        dt.render_output(r, &mut fb, 0, elements, clear).ok()?;
    }
    Some(tex)
}

fn gles_capture<E: smithay::backend::renderer::element::RenderElement<GlesRenderer>>(
    r: &mut GlesRenderer,
    elements: &[E],
    size: (i32, i32),
    scale: f64,
    clear: [f32; 4],
    keep_alpha: bool,
) -> Option<Vec<u8>> {
    let mut tex = gles_scene_texture(r, elements, size, scale, clear)?;
    gles_read(r, &mut tex, size, keep_alpha)
}

/// GLES-Textur auslesen: ARGB8888, oberste Zeile zuerst.
pub fn gles_read(r: &mut GlesRenderer, tex: &mut GlesTexture, size: (i32, i32), keep_alpha: bool) -> Option<Vec<u8>> {
    if keep_alpha {
        SNAPSHOT_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    let fb = r.bind(tex).ok()?;
    let mapping = r.copy_framebuffer(&fb, Rectangle::from_size(size.into()), Fourcc::Abgr8888).ok()?;
    drop(fb);
    let flipped = mapping.flipped();
    let rgba = r.map_texture(&mapping).ok()?;
    let (w, h) = (size.0 as usize, size.1 as usize);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        // Empirisch (Test unten, Mesa): ohne `flipped` liegen die Zeilen von unten nach oben vor.
        let src_row = if flipped { y } else { h - 1 - y };
        let src = &rgba[src_row * w * 4..(src_row + 1) * w * 4];
        let dst = &mut out[y * w * 4..(y + 1) * w * 4];
        for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
            d.copy_from_slice(&[s[2], s[1], s[0], if keep_alpha { s[3] } else { 255 }]);
        }
    }
    Some(out)
}

/// Zuletzt aufgenommene Szene hinter einem Fenster oder einer Shell-Fläche (in deren user_data):
/// Schlüssel und Pixel. Solange sich darunter nichts ändert, wird weder neu gezeichnet noch
/// ausgelesen (KI-COMP-005).
#[derive(Default)]
struct SceneCache(std::cell::RefCell<Option<(u64, Vec<u8>)>>);

/// Wie oft für Glas eine Szene offscreen gezeichnet und ausgelesen wurde (IPC `stats`).
pub static GLASS_CAPTURES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Wie oft ein Fensterbild von der GPU zurückgelesen wurde (hält die Hauptschleife an; IPC `stats`).
pub static SNAPSHOT_READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Inhaltsschlüssel einer Elementliste – dieselben Merkmale, an denen smithays
/// Schadensverfolgung Änderungen erkennt: Id, Commit-Zähler, Lage, Quelle, Drehung, Deckkraft.
pub fn scene_key<E: smithay::backend::renderer::element::Element>(elements: &[E], size: (i32, i32), scale: f64) -> u64 {
    use std::hash::{Hash, Hasher};
    struct W<'a>(&'a mut std::collections::hash_map::DefaultHasher);
    impl std::fmt::Write for W<'_> {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write(s.as_bytes());
            Ok(())
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (size, scale.to_bits(), elements.len()).hash(&mut h);
    let sc = Scale::from(scale);
    for e in elements {
        e.id().hash(&mut h);
        // CommitCounter hat kein Hash, aber Debug
        let _ = std::fmt::Write::write_fmt(&mut W(&mut h), format_args!("{:?}{:?}", e.current_commit(), e.transform()));
        let g = e.geometry(sc);
        (g.loc.x, g.loc.y, g.size.w, g.size.h).hash(&mut h);
        let s = e.src();
        (s.loc.x.to_bits(), s.loc.y.to_bits(), s.size.w.to_bits(), s.size.h.to_bits(), e.alpha().to_bits()).hash(&mut h);
    }
    h.finish().max(1)
}

/// Nur die Lage einer Elementliste: bleibt gleich, solange sich bloß Inhalte ändern
fn layout_key<E: smithay::backend::renderer::element::Element>(elements: &[E], size: (i32, i32), scale: f64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (size, scale.to_bits(), elements.len()).hash(&mut h);
    for e in elements {
        let g = e.geometry(Scale::from(scale));
        (g.loc.x, g.loc.y, g.size.w, g.size.h, e.alpha().to_bits()).hash(&mut h);
    }
    h.finish()
}

/// Szene hinter `owner` liefern: aus dem Cache, wenn der Schlüssel passt, sonst neu aufnehmen.
fn backdrop<'c, R>(
    renderer: &mut R,
    cache: &'c SceneCache,
    acc: &[NoctaElement<R>],
    phys: (i32, i32),
    scale: f64,
) -> std::cell::Ref<'c, Option<(u64, Vec<u8>)>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let key = scene_key(acc, phys, scale);
    if cache.0.borrow().as_ref().is_none_or(|(k, _)| *k != key) {
        let captured = {
            let _w = crate::watchdog::enter(crate::watchdog::Stage::Glass);
            renderer.capture_scene(acc, phys, scale)
        };
        GLASS_CAPTURES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *cache.0.borrow_mut() = captured.map(|p| (key, p));
    }
    cache.0.borrow()
}

/// Glas samt Schatten für die Fläche `geo` (relativ zum Ausgang) über der Szene `acc`: auf der
/// GPU, sonst gerechnet. `owner` hält die Zwischenspeicher.
pub(crate) fn glass_under<R>(
    renderer: &mut R,
    owner: &smithay::utils::user_data::UserDataMap,
    geo: Rectangle<i32, smithay::utils::Logical>,
    scale: f64,
    acc: &[NoctaElement<R>],
    phys: (i32, i32),
    wallpaper: Option<&nocta_design::wallpaper::Wallpaper>,
) -> Vec<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    if let Some(g) = decorations::owned_glass_elements(renderer, owner, geo.loc, geo.size, scale, acc, phys) {
        return g;
    }
    let cache = owner.get_or_insert(SceneCache::default);
    let captured = backdrop(renderer, cache, acc, phys, scale);
    let (pixels, id): (&[u8], u64) = match (&*captured, wallpaper) {
        (Some((k, p)), _) => (p, *k),
        (None, Some(w)) => (&w.pixels, 0),
        (None, None) => (&[], 0),
    };
    if pixels.len() != (phys.0 * phys.1 * 4) as usize {
        return Vec::new();
    }
    let f = (scale / decorations::raster_scale(scale) as f64) as f32;
    let scene = Scene { width: phys.0, height: phys.1, pixels, f, id };
    decorations::layer_glass_elements(renderer, owner, geo.loc, geo.size, scale, &scene).into_iter().map(NoctaElement::Memory).collect()
}

/// So weit reicht der Schatten einer Shell-Fläche höchstens über ihren Rand
const SHADE: i32 = 24;

/// Shell-Flächen der Ebenen `layers` auf die Szene `acc` legen (von unten nach oben, zuletzt
/// geöffnete zuoberst, wie beim Anklicken). `nocta-*` bekommen echtes Glas.
#[allow(clippy::too_many_arguments)]
fn shell_elements<R>(
    renderer: &mut R,
    state: &Nocta,
    output: &Output,
    layers: &[smithay::wayland::shell::wlr_layer::Layer],
    acc: &mut Vec<NoctaElement<R>>,
    scale: f64,
    phys: smithay::utils::Size<i32, smithay::utils::Physical>,
    wallpaper: Option<&nocta_design::wallpaper::Wallpaper>,
    now: std::time::Instant,
) where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let map = smithay::desktop::layer_map_for_output(output);
    for &layer in layers {
        let ls: Vec<_> = map.layers_on(layer).cloned().collect();
        // Klickfläche des Schreibtischs und Randstreifen sind unsichtbar: gar nicht erst zeichnen
        let unseen = |l: &smithay::desktop::LayerSurface| (state.capturing || state.freezing) && crate::freeze::is_recorder(l);
        for l in ls.iter().filter(|l| !decorations::invisible(l.namespace()) && !unseen(l)) {
            let Some(geo) = map.layer_geometry(l) else { continue };
            // Ganz aus dem Bild geschoben (verstecktes Dock), auch der Schatten: kein Glas rechnen
            let screen = Rectangle::<i32, smithay::utils::Logical>::from_size(phys.to_f64().to_logical(scale).to_i32_ceil());
            if !screen.overlaps(Rectangle::new(
                (geo.loc.x - SHADE, geo.loc.y - SHADE).into(),
                (geo.size.w + 2 * SHADE, geo.size.h + 2 * SHADE).into(),
            )) {
                continue;
            }
            let loc = geo.loc.to_physical_precise_round(scale);
            let slot = l.user_data().get_or_insert(|| {
                let s = crate::anim::AnimSlot::default();
                if decorations::wants_glass(l.namespace()) {
                    s.start_shell(crate::anim::Kind::Open);
                }
                s
            });
            let lx = slot
                .get()
                .filter(|a| !a.done(now))
                .map(|a| {
                    let r = smithay::utils::Rectangle::new(geo.loc.to_f64(), geo.size.to_f64());
                    let mut x = a.xform(r, now);
                    x.offset.y *= 0.5; // Panels rücken nur wenig
                    x
                })
                .unwrap_or(Xform::identity());
            decorations::ELEMENT_ALPHA.with(|a| a.set(lx.alpha));
            let zoom = if decorations::follows_ui(l.namespace()) { crate::display::ui_of(state, &output.name()) } else { 1.0 };
            decorations::GLASS_ZOOM.with(|z| z.set(zoom as f32));
            let mut group: Vec<NoctaElement<R>> = l
                .render_elements::<WaylandSurfaceRenderElement<R>>(renderer, loc, Scale::from(scale), lx.alpha)
                .into_iter()
                .map(NoctaElement::Surface)
                .collect();
            if l.namespace() == crate::dock_preview::NAMESPACE {
                crate::dock_preview::below(renderer, state, output, geo, &lx, scale, acc, (phys.w, phys.h), wallpaper);
            } else if decorations::wants_glass(l.namespace()) {
                group.extend(glass_under(renderer, l.user_data(), geo, scale, acc, (phys.w, phys.h), wallpaper));
            }
            decorations::ELEMENT_ALPHA.with(|a| a.set(1.0));
            decorations::GLASS_ZOOM.with(|z| z.set(1.0));
            acc.splice(0..0, apply_xform(group, &lx, scale));
        }
    }
}

/// Alle Elemente eines Ausgangs, oberstes zuerst.
///
/// Aufbau von unten nach oben: Hintergrund → je Fenster (Schatten, Glaskörper, Inhalt,
/// Titelleiste, Ecken, Lichtkante, Popups) → obere Layer. Vor jedem Fenster wird die bis dahin
/// aufgebaute Szene einmal offscreen gezeichnet; daraus entsteht sein Glas.
pub fn output_elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let Some(out_geo) = state.space.output_geometry(output) else {
        return Vec::new();
    };
    GLASS_OUTPUT.with(|o| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        output.name().hash(&mut h);
        o.set(h.finish());
    });
    let scale = output.current_scale().fractional_scale();
    let phys = out_geo.size.to_f64().to_physical(scale).to_i32_round::<i32>();
    // Körnung geändert (Einstellungen → Aussehen): Fensterrahmen neu rastern (Hintergrund: background.rs)
    {
        thread_local! { static LOOK: std::cell::Cell<Option<nocta_design::look::Look>> = const { std::cell::Cell::new(None) }; }
        let now_look = nocta_design::look::look();
        if LOOK.with(|l| l.replace(Some(now_look))).is_some_and(|old| old != now_look) {
            for w in state.space.elements() {
                decorations::forget_chrome(w);
            }
        }
    }
    state.wallpaper.borrow_mut().ensure(&output.name(), (phys.w, phys.h));
    state.covered.borrow_mut().remove(&output.name());
    if state.is_locked() {
        let mut v = crate::osk::elements(renderer, state, output);
        v.extend(locked_elements(renderer, state, output, phys));
        return v;
    }
    // Bildschirmfoto: alles steht, darüber nur die Auswahl
    if let Some(still) = crate::freeze::elements(renderer, state, output) {
        return still;
    }
    // Vor dem Sperren der Layer-Map berechnen (braucht den nutzbaren Bereich)
    let mut above_shell = crate::snap::chooser_elements(renderer, state, output);
    above_shell.extend(crate::outputs::identify_elements(renderer, state, output));
    let mut identify: Vec<NoctaElement<R>> = Vec::new();
    identify.splice(0..0, crate::switcher::elements(renderer, state, output));
    identify.splice(0..0, crate::osd::elements(renderer, state, output));
    identify.splice(0..0, crate::projection::elements(renderer, state, output));
    identify.splice(0..0, crate::hang::elements(renderer, state, output));
    identify.splice(0..0, crate::osk::elements(renderer, state, output));
    let wp_all = state.wallpaper.borrow();
    let backgrounds = wp_all.layers(&output.name(), std::time::Instant::now());
    let wp_guard = backgrounds.first().map(|(p, _)| &p.wp);
    let focused = state.seat.get_keyboard().and_then(|k| k.current_focus());
    use smithay::desktop::layer_map_for_output;
    use smithay::wayland::shell::wlr_layer::Layer;
    // Szene von unten nach oben aufbauen; `acc` ist immer „oberstes zuerst“.
    let mut acc: Vec<NoctaElement<R>> = Vec::new();
    let now = std::time::Instant::now();
    // Sichtbare Fenster (von unten nach oben), danach „Geister“ beim Minimieren (schon aus dem Space)
    let mut windows: Vec<Drawn> = Vec::new();
    for window in state.space.elements() {
        let Some(loc) = state.space.element_location(window) else { continue };
        if !decorations::WindowData::get(window).placed.get() {
            continue; // noch nicht platziert (kein erster Buffer)
        }
        let a = decorations::WindowData::get(window).anim.get();
        let x = a.map(|a| a.xform(decorations::visual_rect(window, loc), now)).unwrap_or(Xform::identity());
        windows.push((window.clone(), loc, x, a.and_then(|a| a.snap(now))));
    }
    for (window, loc, a) in &state.leaving {
        windows.push((window.clone(), *loc, a.xform(decorations::visual_rect(window, *loc), now), a.snap(now)));
    }
    // Deckt ein Vollbild alles ab, entfällt alles darunter: Hintergrund, Widgets, Fenster und ihr Glas
    let cover = covering(renderer, &windows, out_geo, phys, scale);
    if let Some(i) = cover {
        state.covered.borrow_mut().insert(output.name(), windows[i].0.clone());
        windows.drain(..i);
    }
    let backdrop_layers: &[_] = if cover.is_some() { &[] } else { &backgrounds };
    acc.extend(wallpaper_elements(renderer, backdrop_layers, 1.0, out_geo.size));
    // Unter den Fenstern: Hintergrundflächen und Desktop-Widgets, ebenfalls aus Glas
    if cover.is_none() {
        shell_elements(renderer, state, output, &[Layer::Background, Layer::Bottom], &mut acc, scale, phys, wp_guard, now);
    }
    for (window, loc, xf, genie) in &windows {
        let (window, loc) = (window, *loc);
        // Fenster hat sich selbst geschlossen: vorgehaltenes Bild jetzt (einmal) auslesen
        let kept = decorations::WindowData::get(window).genie_kept.borrow_mut().take();
        if let Some(k) = kept {
            *decorations::WindowData::get(window).genie.borrow_mut() = kept_to_snapshot(renderer, k);
        }
        // Einrast-Vorschau liegt direkt hinter dem gezogenen Fenster
        acc.splice(0..0, crate::snap::preview_elements(renderer, state, output, window));
        // Fenster ganz auf einem anderen Bildschirm: hier gibt es nichts zu zeichnen. Ohne das
        // verdrängten sich die Bildschirme gegenseitig den Glas-Zwischenspeicher, und jedes Bild
        // rechnete das Glas aller Fenster neu.
        if xf.is_identity() && genie.is_none() && !reaches_output(window, loc, out_geo) {
            renderer.forget_glass(window.user_data(), glass_output());
            continue;
        }
        // Fenster mit eigener Titelleiste (X11 ohne Motif-Dekoration, Wayland „clientseitig“, D-094):
        // kein Nocta-Rahmen und Glas, aber Nocta-Schatten und runde Ecken
        if !decorations::has_frame(window) {
            if genie.is_some() {
                continue;
            }
            let render_loc = (loc - window.geometry().loc - out_geo.loc).to_physical_precise_round(scale);
            let mut group: Vec<NoctaElement<R>> = Vec::new();
            let full = decorations::is_fullscreen(window);
            let plain = full || window.x11_surface().is_some_and(|x| x.is_override_redirect());
            // Runde Ecken, auch maximiert wie bei Fenstern mit Nocta-Rahmen: Flicken mit der Szene
            // dahinter (nur ohne Animation, sonst stimmt sie nicht)
            let gpu = if !plain && xf.is_identity() {
                decorations::gpu_corner_elements(renderer, window, loc, out_geo.loc, scale, &acc, (phys.w, phys.h))
            } else {
                None
            };
            if let Some(corners) = gpu {
                group.extend(corners);
            } else if !plain && xf.is_identity() {
                let cache = window.user_data().get_or_insert(SceneCache::default);
                let captured = backdrop(renderer, cache, &acc, (phys.w, phys.h), scale);
                let (pixels, id): (&[u8], u64) = match (&*captured, wp_guard) {
                    (Some((k, p)), _) => (p, *k),
                    (None, Some(w)) => (&w.pixels, 0),
                    (None, None) => (&[], 0),
                };
                if pixels.len() == (phys.w * phys.h * 4) as usize {
                    let scene =
                        Scene { width: phys.w, height: phys.h, pixels, f: (scale / decorations::raster_scale(scale) as f64) as f32, id };
                    group.extend(
                        decorations::corner_elements(renderer, window, loc, out_geo.loc, scale, &scene)
                            .into_iter()
                            .map(NoctaElement::Memory),
                    );
                }
            }
            if let Some(surface) = window.toplevel().map(|t| t.wl_surface().clone()) {
                for (popup, popup_offset) in PopupManager::popups_for_surface(&surface) {
                    let offset = (loc + popup_offset - popup.geometry().loc - out_geo.loc).to_physical_precise_round(scale);
                    group.extend(
                        render_elements_from_surface_tree(
                            renderer,
                            popup.wl_surface(),
                            offset,
                            Scale::from(scale),
                            xf.alpha,
                            Kind::Unspecified,
                        )
                        .into_iter()
                        .map(NoctaElement::Surface),
                    );
                }
            }
            let elems: Vec<WaylandSurfaceRenderElement<R>> = window.render_elements(renderer, render_loc, Scale::from(scale), xf.alpha);
            group.extend(elems.into_iter().map(NoctaElement::Surface));
            if full {
                group.extend(letterbox(window, Rectangle::new(loc, window.geometry().size), out_geo, phys));
            } else if !plain {
                let active = window.wl_surface().is_some_and(|s| focused.as_ref() == Some(&*s));
                group.extend(decorations::shadow_element(renderer, window, loc, out_geo.loc, scale, active));
            }
            let rel = Xform { origin: xf.origin - out_geo.loc.to_f64(), ..*xf };
            acc.splice(0..0, apply_xform(group, &rel, scale));
            continue;
        }
        // Wayland-Fenster oder X11-Fenster, das einen Nocta-Rahmen wünscht
        let Some(surface) = window.wl_surface() else {
            continue;
        };
        // Genie mit vorhandenem Standbild: nur noch Streifen zeichnen
        if let Some(sa) = genie {
            if let Some((buf, rect)) = decorations::WindowData::get(window).genie.borrow().as_ref() {
                let strips = snap_elements(renderer, buf, *rect, *sa, out_geo.loc, scale);
                acc.splice(0..0, strips);
                continue;
            }
        }
        // Zwischen „close“ und dem Zerstören nimmt mancher Client seinen Puffer schon weg:
        // dann das Standbild stehen lassen statt eines leeren Bilds
        if genie.is_none() && window.geometry().size.w <= 0 {
            if let Some((buf, rect)) = decorations::WindowData::get(window).genie.borrow().as_ref() {
                let still = crate::anim::SnapAnim::Fade { alpha: 1.0, scale: 1.0, dy: 0.0 };
                acc.splice(0..0, snap_elements(renderer, buf, *rect, still, out_geo.loc, scale));
            }
            continue;
        }
        let surface: &WlSurface = &surface;
        let active = focused.as_ref() == Some(surface);
        let geo = window.geometry();
        // Für das Standbild wird das Fenster unverändert (deckend, ohne Transformation) gezeichnet
        let xf = if genie.is_some() { &Xform::identity() } else { xf };
        let alpha = xf.alpha;
        decorations::ELEMENT_ALPHA.with(|a| a.set(alpha));

        let full = decorations::is_fullscreen(window);
        let mut shadow = if full { None } else { decorations::shadow_element(renderer, window, loc, out_geo.loc, scale, active) };
        if xf.is_identity() && genie.is_none() {
            if let Some(sh) = shadow.take() {
                acc.insert(0, sh);
            }
        }
        let render_loc = (loc - geo.loc - out_geo.loc).to_physical_precise_round(scale);
        // Glas-Tabs (D-145) entstehen aus dem Fensterinhalt, immer ohne Ausblenden
        let strip_src: Vec<NoctaElement<R>> = if !full && decorations::is_glass_browser(window) {
            // Ohne Popups: Ein Tooltip über der Adressleiste sähe sonst aus wie ein Stück von ihr
            let v = render_elements_from_surface_tree(renderer, surface, render_loc, Scale::from(scale), 1.0, Kind::Unspecified);
            v.into_iter().map(NoctaElement::Surface).collect()
        } else {
            Vec::new()
        };
        // Download-Fenster, Erweiterungsliste und Ähnliches zeichnet Chromium in eigene Unterflächen. Sie gehören
        // über die Glas-Leisten, sonst bekäme ihr Inhalt deren Pillen
        let (bubbles, strip_src): (Vec<_>, Vec<_>) = strip_src.into_iter().partition(|e| {
            let g = e.geometry(scale.into());
            decorations::is_bubble(Rectangle::new(g.loc - render_loc - geo.loc.to_physical_precise_round(scale), g.size), geo.size, scale)
        });
        // Was liegt hinter diesem Fenster? (echte Szene oder – ohne Offscreen – nur Hintergrund)
        let gpu = if full {
            None
        } else {
            decorations::gpu_glass_elements(renderer, window, loc, out_geo.loc, scale, active, &acc, (phys.w, phys.h), &strip_src)
        };
        let (above, below): (Vec<NoctaElement<R>>, Vec<NoctaElement<R>>) = if full {
            (Vec::new(), Vec::new())
        } else if let Some(g) = gpu {
            g
        } else {
            let cache = window.user_data().get_or_insert(SceneCache::default);
            let captured = backdrop(renderer, cache, &acc, (phys.w, phys.h), scale);
            let (pixels, id): (&[u8], u64) = match (&*captured, wp_guard) {
                (Some((k, p)), _) => (p, *k),
                (None, Some(w)) => (&w.pixels, 0),
                (None, None) => (&[], 0),
            };
            if pixels.len() == (phys.w * phys.h * 4) as usize {
                let scene =
                    Scene { width: phys.w, height: phys.h, pixels, f: (scale / decorations::raster_scale(scale) as f64) as f32, id };
                let (a, b) = decorations::glass_elements(renderer, window, loc, out_geo.loc, scale, active, &scene);
                (a.into_iter().map(NoctaElement::Memory).collect(), b.into_iter().map(NoctaElement::Memory).collect())
            } else {
                (Vec::new(), Vec::new())
            }
        };

        let mut group: Vec<NoctaElement<R>> = Vec::new();
        // Popups liegen über ihrem Fenster.
        for (popup, popup_offset) in PopupManager::popups_for_surface(surface) {
            let offset = (loc + popup_offset - popup.geometry().loc - out_geo.loc).to_physical_precise_round(scale);
            group.extend(
                render_elements_from_surface_tree(renderer, popup.wl_surface(), offset, Scale::from(scale), alpha, Kind::Unspecified)
                    .into_iter()
                    .map(NoctaElement::Surface),
            );
        }
        let mut elems: Vec<WaylandSurfaceRenderElement<R>> = window.render_elements(renderer, render_loc, Scale::from(scale), alpha);
        let at = |e: &NoctaElement<R>| {
            let g = e.geometry(scale.into());
            Rectangle::new(g.loc - render_loc - geo.loc.to_physical_precise_round(scale), g.size)
        };
        let zoom: Vec<_> = bubbles.iter().filter(|e| decorations::is_zoom_bubble(at(e), geo.size, scale)).map(|e| e.id().clone()).collect();
        if state.hides_zoom_bubble(window, !zoom.is_empty()) {
            elems.retain(|e| !zoom.contains(e.id()));
        }
        let ids: Vec<_> = bubbles.iter().map(|e| e.id().clone()).collect();
        group.extend(elems.extract_if(.., |e| ids.contains(e.id())).map(NoctaElement::Surface));
        group.extend(above);
        group.extend(elems.into_iter().map(NoctaElement::Surface));
        group.extend(below);
        if full {
            group.extend(letterbox(window, Rectangle::new(loc, geo.size), out_geo, phys));
        }
        if let Some(sh) = shadow {
            group.push(sh); // nur bei Animation: Schatten wandert mit
        }
        decorations::ELEMENT_ALPHA.with(|a| a.set(1.0));
        if let Some(sa) = genie {
            // Erstes Bild der Animation: Fenster (mit Schatten und Glas) einmal abfotografieren
            if let Some((buf, rect)) = take_snapshot(renderer, &group, window, loc, out_geo, (phys.w, phys.h), scale) {
                acc.splice(0..0, snap_elements(renderer, &buf, rect, *sa, out_geo.loc, scale));
                *decorations::WindowData::get(window).genie.borrow_mut() = Some((buf, rect));
                continue;
            }
            // Renderer kann keine Standbilder: einfache Skalierung als Ersatz
            let a = decorations::WindowData::get(window).anim.get();
            let lx = state.leaving.iter().find(|(w, _, _)| w == window).map(|(_, _, a)| *a).or(a);
            if let Some(a) = lx {
                let fx = a.xform(decorations::visual_rect(window, loc), now);
                let rel = Xform { origin: fx.origin - out_geo.loc.to_f64(), ..fx };
                acc.splice(0..0, apply_xform(group, &rel, scale));
            }
            continue;
        }
        let data = decorations::WindowData::get(window);
        if data.close_pending.replace(false) {
            // Standbild für die Schließen-Animation, danach erst den Client bitten zu schließen
            *data.genie.borrow_mut() = take_snapshot(renderer, &group, window, loc, out_geo, (phys.w, phys.h), scale);
            data.close_snap_at.set(Some(std::time::Instant::now()));
            if let Some(t) = window.toplevel() {
                t.send_close();
            } else if let Some(x) = window.x11_surface() {
                let _ = x.close();
            }
        } else if xf.is_identity()
            && idle_snapshots()
            && data.last_frame_at.get().is_none_or(|t| now.duration_since(t).as_secs_f32() >= if full { 10.0 } else { 1.0 })
        {
            // Vorrat für Apps, die sich selbst schließen (Ausblenden ohne Puffer); im Vollbild
            // selten, weil jedes Bild eines Spiels neu ist und kopiert würde
            data.last_frame_at.set(Some(now));
            // nur, wenn sich das Fenster seitdem verändert hat
            let key = scene_key(&group, (phys.w, phys.h), scale);
            if data.last_frame_key.replace(key) != key || data.last_frame.borrow().is_none() {
                *data.last_frame.borrow_mut() = keep_frame(renderer, &group, window, loc, out_geo, (phys.w, phys.h), scale);
            }
        }
        let rel = Xform { origin: xf.origin - out_geo.loc.to_f64(), ..*xf };
        acc.splice(0..0, apply_xform(group, &rel, scale));
    }
    // Shell-Flächen (Top, dann Overlay) von unten nach oben; `nocta-*` bekommen echtes Glas.
    let map = layer_map_for_output(output);
    // Vollbild oben: Leiste und Dock treten zurück, Overlay (Menüs, Mitteilungen) bleibt
    let shell: &[Layer] = if state.fullscreen_on(output).is_some() { &[Layer::Overlay] } else { &[Layer::Top, Layer::Overlay] };
    drop(map);
    shell_elements(renderer, state, output, shell, &mut acc, scale, phys, wp_guard, now);
    acc.splice(0..0, above_shell);
    acc.splice(0..0, crate::video_window::quality_elements(renderer, state, output));
    let zoom = crate::zoom_pill::elements(renderer, state, output, &acc, (phys.w, phys.h));
    acc.splice(0..0, zoom);
    acc.splice(0..0, crate::carousel::elements(renderer, state, output, |r, a| wallpaper_elements(r, &backgrounds, a, out_geo.size)));
    // „Bildschirme identifizieren“ liegt über allem
    acc.splice(0..0, identify);
    acc
}

/// Hintergrundbild (beim Wechsel zwei übereinander) über den ganzen Bildschirm
fn wallpaper_elements<R>(
    renderer: &mut R,
    layers: &[(&crate::background::Picture, f32)],
    alpha: f32,
    size: smithay::utils::Size<i32, smithay::utils::Logical>,
) -> Vec<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let mut out = Vec::new();
    for (p, a) in layers {
        match MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            (0.0, 0.0),
            &p.buf,
            Some(*a * alpha),
            // ganzer Puffer (Quelle) auf die logische Ausgabegröße – passt bei jeder Skalierung
            Some(Rectangle::from_size((p.wp.width as f64, p.wp.height as f64).into())),
            Some(size),
            Kind::Unspecified,
        ) {
            Ok(e) => out.push(NoctaElement::Memory(e)),
            Err(e) => tracing::warn!("Hintergrund nicht importierbar: {e:?}"),
        }
    }
    out
}

/// Letterbox (D-049): Ist ein Vollbild kleiner als der Bildschirm (16:9 auf Breitbild), liegt
/// darunter eine schwarze Fläche über den ganzen Bildschirm (`phys`, Gerätepixel). Nur auf dem
/// Bildschirm, auf dem das Vollbild liegt: Die anderen zeigen weiter ihre eigenen Fenster.
fn letterbox<R>(
    window: &smithay::desktop::Window,
    rect: Rectangle<i32, smithay::utils::Logical>,
    out: Rectangle<i32, smithay::utils::Logical>,
    phys: smithay::utils::Size<i32, smithay::utils::Physical>,
) -> Option<NoctaElement<R>>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    if !rect.overlaps(out) || (rect.size.w >= out.size.w && rect.size.h >= out.size.h) {
        return None;
    }
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    struct LetterboxId(smithay::backend::renderer::element::Id);
    let id = window.user_data().get_or_insert(|| LetterboxId(smithay::backend::renderer::element::Id::new())).0.clone();
    Some(NoctaElement::Solid(SolidColorRenderElement::new(
        id,
        Rectangle::from_size(phys),
        smithay::backend::renderer::utils::CommitCounter::default(),
        [0.0, 0.0, 0.0, 1.0],
        Kind::Unspecified,
    )))
}

/// Zu zeichnendes Fenster: Position, Transformation und Standbild-Animation dieses Bilds
type Drawn = (smithay::desktop::Window, smithay::utils::Point<i32, smithay::utils::Logical>, Xform, Option<crate::anim::SnapAnim>);

/// Oberstes Vollbild, das den ganzen Bildschirm undurchsichtig füllt (Index in `windows`).
///
/// None, solange darunter noch etwas zu tun ist: Animationen und Standbilder zum Schließen
/// entstehen beim Zeichnen, ein übersprungenes Fenster ließe sich sonst nicht schließen.
fn covering<R>(
    renderer: &mut R,
    windows: &[Drawn],
    out: Rectangle<i32, smithay::utils::Logical>,
    phys: smithay::utils::Size<i32, Physical>,
    scale: f64,
) -> Option<usize>
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let calm = |(w, _, x, snap): &Drawn| {
        let d = decorations::WindowData::get(w);
        x.is_identity() && snap.is_none() && !d.close_pending.get() && d.genie_kept.borrow().is_none()
    };
    let i = windows.iter().rposition(|d| decorations::is_fullscreen(&d.0) && calm(d) && fills(renderer, d, out, phys, scale))?;
    windows[..i].iter().all(calm).then_some(i)
}

fn fills<R>(
    renderer: &mut R,
    (window, loc, ..): &Drawn,
    out: Rectangle<i32, smithay::utils::Logical>,
    phys: smithay::utils::Size<i32, Physical>,
    scale: f64,
) -> bool
where
    R: ImportAll + ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    use smithay::backend::renderer::element::Element;
    let geo = window.geometry();
    // Ohne Puffer gibt es nichts zu zeigen; ein kleineres Vollbild liegt auf der schwarzen Fläche
    if geo.size.w <= 0 || geo.size.h <= 0 {
        return false;
    }
    if letterbox::<R>(window, Rectangle::new(*loc, geo.size), out, phys).is_some() {
        return true;
    }
    let at = (*loc - geo.loc - out.loc).to_physical_precise_round(scale);
    let elems: Vec<WaylandSurfaceRenderElement<R>> = window.render_elements(renderer, at, Scale::from(scale), 1.0);
    elems.iter().any(|e| {
        let g = e.geometry(Scale::from(scale));
        e.opaque_regions(Scale::from(scale)).iter().any(|r| Rectangle::new(r.loc + g.loc, r.size).contains_rect(Rectangle::from_size(phys)))
    })
}

/// Berührt das Fenster samt Titelleiste, Schatten und Popups diesen Bildschirm?
fn reaches_output(
    window: &smithay::desktop::Window,
    loc: smithay::utils::Point<i32, smithay::utils::Logical>,
    out: Rectangle<i32, smithay::utils::Logical>,
) -> bool {
    let m = crate::chrome::window_shadow_reach();
    let mut frame = decorations::visual_rect(window, loc).to_i32_round::<i32>();
    frame.loc -= (m, m).into();
    frame.size += (2 * m, 2 * m).into();
    let mut content = window.bbox_with_popups();
    content.loc += loc - window.geometry().loc;
    frame.overlaps(out) || content.overlaps(out)
}

/// Der Bildschirm, der das Zeichentempo eines Fensters vorgibt: der mit dem größten Anteil.
/// None: Fenster liegt gerade auf keinem.
fn pacing_output(state: &Nocta, window: &smithay::desktop::Window) -> Option<Output> {
    let rect = Rectangle::new(state.space.element_location(window)?, window.geometry().size);
    state
        .space
        .outputs()
        .filter_map(|o| Some((o, state.space.output_geometry(o)?.intersection(rect)?)))
        .map(|(o, r)| (o, r.size.w as i64 * r.size.h as i64))
        .filter(|(_, area)| *area > 0)
        .max_by_key(|(_, area)| *area)
        .map(|(o, _)| o.clone())
}

/// Frame-Callbacks an alle sichtbaren Fenster senden. Jedes Fenster folgt nur seinem Bildschirm;
/// sonst zeichnete eine App auf dem 60-Hz-Bildschirm zusätzlich im Takt des schnelleren.
pub fn send_frames(state: &Nocta, output: &Output) {
    state.screencopy.rendered(output);
    let time = state.start_time.elapsed();
    let (hidden, windows) = split_hidden(state, output);
    for window in windows.iter().filter(|w| !behind_glass(state, w)) {
        window.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
    }
    if let Some((icon, _)) = state.dnd.icon() {
        smithay::desktop::utils::send_frames_surface_tree(icon, output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
    }
    state.switch_send_frames(output, time);
    state.carousel_send_frames(output, time);
    state.dock_preview_send_frames(output, time);
    state.capture_send_frames(output, time);
    for layer in smithay::desktop::layer_map_for_output(output).layers() {
        if !(hidden.is_some() && under_windows(layer)) {
            layer.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
        }
    }
}

/// Liegt das Fenster ganz unter dem Glas eines anderen? Davon scheint nur Weichgezeichnetes durch.
/// Nicht, solange es anderswo zu sehen ist: in einer Vorschau, im Umschalter oder geteilt.
fn behind_glass(state: &Nocta, window: &smithay::desktop::Window) -> bool {
    let shown = state.switcher.is_some() || state.carousel.is_some() || state.dock_preview.is_some();
    if shown || state.capture.windows().any(|w| w == window) {
        return false;
    }
    let rect = |w: &smithay::desktop::Window| {
        let loc = state.space.element_location(w)?;
        Some((decorations::visual_rect(w, loc), loc))
    };
    let Some((mut mine, loc)) = rect(window) else { return false };
    let mut all = window.bbox_with_popups();
    all.loc += loc - window.geometry().loc;
    // Schatten im Puffer (Client-Dekoration) zählt nicht, offene Menüs schon
    if window.toplevel().is_some_and(|t| PopupManager::popups_for_surface(t.wl_surface()).next().is_some()) {
        mine = mine.merge(all.to_f64());
    }
    state.space.elements().skip_while(|w| *w != window).skip(1).any(|w| {
        let d = decorations::WindowData::get(w);
        d.placed.get()
            && d.anim.get().is_none()
            && decorations::has_frame(w)
            && !decorations::is_fullscreen(w)
            && rect(w).is_some_and(|(r, _)| r.contains_rect(mine))
    })
}

/// Fenster unter Glas im Takt des Glases (`HOLD_WINDOW`) weiterzeichnen lassen: Mehr sähe niemand,
/// und jedes ihrer Bilder kostete sonst Grafikleistung.
pub fn send_glass_frames(state: &Nocta) {
    if state.idle.screen_off {
        return;
    }
    let time = state.start_time.elapsed();
    for output in state.space.outputs() {
        let (_, windows) = split_hidden(state, output);
        for window in windows.iter().filter(|w| behind_glass(state, w)) {
            window.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
        }
    }
}

fn under_windows(layer: &smithay::desktop::LayerSurface) -> bool {
    use smithay::wayland::shell::wlr_layer::Layer;
    matches!(layer.layer(), Layer::Background | Layer::Bottom)
}

/// Fenster, die `output` folgen: die von einem Vollbild verdeckten (None: es gibt keins) und der Rest
fn split_hidden(state: &Nocta, output: &Output) -> (Option<Vec<smithay::desktop::Window>>, Vec<smithay::desktop::Window>) {
    // Alle Fenster in Stapelfolge, das unterste zuerst
    let all: Vec<_> = state.space.elements().cloned().collect();
    let cover = state.covered.borrow().get(&output.name()).and_then(|c| all.iter().position(|w| w == c));
    let mine = |w: &&smithay::desktop::Window| pacing_output(state, w).is_none_or(|o| o == *output);
    let split = cover.unwrap_or(0);
    let hidden = cover.map(|_| all[..split].iter().filter(mine).cloned().collect());
    (hidden, all[split..].iter().filter(mine).cloned().collect())
}

/// Einmal je Sekunde: Apps unter einem Vollbild bekommen nur dann ein Zeichen zum Weiterzeichnen.
/// Ganz ohne blieben manche beim Tauschen ihrer Puffer hängen, im vollen Takt nähmen sie dem Spiel
/// Rechenzeit und Grafikkarte weg.
pub fn send_hidden_frames(state: &Nocta) {
    let time = state.start_time.elapsed();
    for output in state.space.outputs() {
        let (Some(hidden), _) = split_hidden(state, output) else { continue };
        for window in &hidden {
            window.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
        }
        for layer in smithay::desktop::layer_map_for_output(output).layers().filter(|l| under_windows(l)) {
            layer.send_frame(output, time, Some(std::time::Duration::ZERO), |_, _| Some(output.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};

    /// Prüft Farbreihenfolge und Zeilenrichtung des GLES-Auslesens mit einem Software-EGL-Gerät
    /// (Mesa llvmpipe). Ohne EGL-Gerät wird der Test übersprungen.
    #[test]
    fn gles_capture_keeps_orientation_and_colors() {
        let Some(dev) = EGLDevice::enumerate().ok().and_then(|mut it| it.find(|d| d.is_software())) else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        // SAFETY: Display, Kontext und Renderer leben nur in diesem Test und Thread.
        let Ok(display) = (unsafe { EGLDisplay::new(dev) }) else {
            eprintln!("ÜBERSPRUNGEN: EGL-Display nicht erzeugbar");
            return;
        };
        let ctx = EGLContext::new(&display).expect("EGL-Kontext");
        let mut r = unsafe { GlesRenderer::new(ctx) }.expect("GLES");
        // 8×8: obere Hälfte rot, untere blau (ARGB8888 = B, G, R, A)
        let px: Vec<u8> = (0..64).flat_map(|i| if i < 32 { [0u8, 0, 255, 255] } else { [255u8, 0, 0, 255] }).collect();
        let buf = MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, (8, 8), 1, Transform::Normal, None);
        let e = MemoryRenderBufferRenderElement::from_buffer(&mut r, (0.0, 0.0), &buf, None, None, None, Kind::Unspecified).unwrap();
        let out = r.capture_scene(&[NoctaElement::Memory(e)], (8, 8), 1.0).expect("Auslesen");
        assert_eq!(&out[0..4], &[0, 0, 255, 255], "oben links muss rot sein");
        assert_eq!(&out[63 * 4..64 * 4], &[255, 0, 0, 255], "unten rechts muss blau sein");
    }
}
