//! Server-Side-Decorations: Titelleiste und Rahmen im Nocta-Design.
//!
//! Liquid Glass nach der Glasshaus-Vorlage: das ganze Fenster ist eine Glasscheibe, durch die
//! die Szene dahinter weichgezeichnet und gesättigt scheint (glass.rs), mit Lichtkante,
//! Glaskörper und Tiefenebene als Schatten – alles aus Design-Tokens (siehe chrome.rs).
//! Untere Ecken: Ecken-Flicken mit der Szene dahinter liegen über dem Client (chrome::corner_patch).

use crate::chrome::{self, Button, FrameKey, RimKey, TitlebarKey};
use crate::glass::Scene;
use nocta_design::motion::Anim;
use nocta_design::tokens;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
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

/// Gecachte Puffer der Glasflächen eines Fensters (neu nur, wenn sich Hintergrund oder Zustand ändern).
struct GlassCache {
    key: (TitlebarKey, i32, i32),
    titlebar: MemoryRenderBuffer,
    body: MemoryRenderBuffer,
    corners: Option<(MemoryRenderBuffer, MemoryRenderBuffer)>,
}

thread_local! {
    /// Deckkraft für Schatten/Glas/Rahmen des gerade gezeichneten Fensters (Animationen, render.rs)
    pub static ELEMENT_ALPHA: Cell<f32> = const { Cell::new(1.0) };
}

/// Zwischengespeicherte Rahmenbilder eines Fensters verwerfen (z. B. nach geänderter Körnung)
pub fn forget_chrome(window: &Window) {
    let data = WindowData::get(window);
    *data.glass.borrow_mut() = None;
    *data.rim.borrow_mut() = None;
    if let Some(c) = window.user_data().get::<GpuChrome>() {
        *c.0.borrow_mut() = None;
    }
}

/// Sichtbares Rechteck eines Fensters (Inhalt plus Titelleiste) in logischen Koordinaten.
pub fn visual_rect(window: &Window, loc: Point<i32, Logical>) -> Rectangle<f64, Logical> {
    let tb = frame_top(window) as f64;
    let g = window.geometry();
    Rectangle::new((loc.x as f64, loc.y as f64 - tb).into(), (g.size.w as f64, g.size.h as f64 + tb).into())
}

/// Pro-Fenster-Daten von Nocta.
pub struct WindowData {
    /// Kennung für die Shell (IPC), je Sitzung einmalig
    pub id: u64,
    /// Wayland-Fenster zeichnet seine Titelleiste selbst (xdg-decoration „clientseitig“,
    /// z. B. Electron-Apps ohne Systemrahmen): kein Nocta-Rahmen, nur Schatten und runde Ecken
    pub csd: Cell<bool>,
    /// Windows-Programm (nocta-run); dessen eigene Titelleiste hat immer alle Knöpfe
    pub windows_program: Cell<bool>,
    pub placed: Cell<bool>,
    /// Hauptfenster seiner App und sein zuletzt gesehener Stand (winmem.rs)
    pub main: Cell<bool>,
    pub noted: Cell<Option<(Option<Rectangle<i32, Logical>>, bool, Option<crate::snap::Slot>)>>,
    /// Zuletzt mitgeteilte Skalierung (display.rs), 0 = noch keine
    pub scale: Cell<f64>,
    pub restore: Cell<Option<Rectangle<i32, Logical>>>,
    /// Eingerastet (snap.rs); alte Größe steht in `restore`
    pub snapped: Cell<Option<crate::snap::Slot>>,
    /// Gemeinsame Kennung nebeneinander eingerasteter Fenster (group.rs)
    pub group: Cell<Option<u64>>,
    /// Knopf unter dem Zeiger (für Hover-Symbole).
    pub hover: Cell<Option<Button>>,
    /// Hover-Animation je Knopf (Minimieren, Maximieren, Schließen): (Zoom, Füllung)
    pub btn_anim: RefCell<[(Anim, Anim); 4]>,
    /// Immer im Vordergrund
    pub pinned: Cell<bool>,
    /// Dateidialog von Nocta (nocta-portal, anderer Prozess): das Fenster, aus dem er geöffnet
    /// wurde. Wie ein Elternfenster nach xdg_toplevel.set_parent (state.rs `dialog_parent`).
    pub dialog_of: RefCell<Option<Window>>,
    /// Vollbild: Lage und Größe davor (maximiert bleibt als Zustand gesetzt)
    pub fullscreen: Cell<Option<Rectangle<i32, Logical>>>,
    /// Vollbild, das Nocta selbst erkannt hat (randloses X11-Fenster in Bildschirmgröße): endet,
    /// sobald das Programm kleiner werden will
    pub fullscreen_auto: Cell<bool>,
    /// X11-Fenster hat zuletzt genau Bildschirmgröße verlangt, bekam sie aber nicht, weil es noch einen
    /// Rahmen hatte oder maximiert war. Legt es den Rahmen ab, wird es Vollbild.
    pub wants_screen: Cell<bool>,
    /// Zuletzt gerasterte Hover-Pillen: Schlüssel (Zoom, Füllung, maximiert, Skalierung) und Puffer
    btn_buf: RefCell<[Option<((i32, i32, bool, i32), MemoryRenderBuffer, (i32, i32))>; 4]>,
    glass: RefCell<Option<GlassCache>>,
    /// Streifen mit ihrer Lage im Fenster
    rim: RefCell<Option<((RimKey, bool), Vec<(MemoryRenderBuffer, Point<i32, Logical>)>)>>,
    /// Laufende Animation (Öffnen, Zurückholen, Größenwechsel)
    pub anim: crate::anim::AnimSlot,
    /// Standbild des Fensters für den Genie-Effekt: Pixel und Rechteck (global, logisch).
    /// Wird beim ersten Bild einer Minimier-/Zurückhol-Animation aufgenommen.
    pub genie: RefCell<Option<(MemoryRenderBuffer, Rectangle<f64, Logical>)>>,
    /// Schließen angefordert: beim nächsten Bild Standbild aufnehmen, dann `close` senden
    pub close_pending: Cell<bool>,
    /// Wann das Schließen-Standbild entstand (lehnt die App ab, wird es danach verworfen)
    pub close_snap_at: Cell<Option<std::time::Instant>>,
    /// Zuletzt gesehenes Bild (höchstens einmal je Sekunde aufgefrischt): Schließt sich eine
    /// App selbst, ist ihr Puffer beim Zerstören schon weg – dann blendet dieses Bild aus.
    pub last_frame: RefCell<Option<crate::render::KeptFrame>>,
    /// Inhaltsschlüssel des Vorrats: gleicher Inhalt wird nicht noch einmal aufgenommen
    pub last_frame_key: Cell<u64>,
    /// Vorrat eines gerade zerstörten Fensters auf der GPU; das nächste Bild macht daraus `genie`
    pub genie_kept: RefCell<Option<crate::render::KeptFrame>>,
    pub last_frame_at: Cell<Option<std::time::Instant>>,
    /// Chromiums Zoom-Blase: seit wann sie da ist und ob Nocta sie ersetzt (zoom_pill.rs)
    pub zoom_bubble: Cell<Option<(std::time::Instant, bool)>>,
    /// Bildzeitpunkte der letzten Sekunde (zeichnet das Programm noch?)
    pub commits: crate::hang::CommitLog,
    /// Umbra: gerade minimiert oder größtenteils verdeckt (video_window.rs)
    pub left: Cell<bool>,
}

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl WindowData {
    pub fn get(window: &Window) -> &WindowData {
        window.user_data().insert_if_missing(|| WindowData {
            id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            csd: Cell::new(false),
            windows_program: Cell::new(false),
            placed: Cell::new(false),
            main: Cell::new(false),
            noted: Cell::new(None),
            scale: Cell::new(0.0),
            anim: Default::default(),
            genie: RefCell::new(None),
            close_pending: Cell::new(false),
            close_snap_at: Cell::new(None),
            last_frame: RefCell::new(None),
            last_frame_key: Cell::new(0),
            genie_kept: RefCell::new(None),
            last_frame_at: Cell::new(None),
            zoom_bubble: Cell::new(None),
            commits: Default::default(),
            left: Cell::new(false),
            restore: Cell::new(None),
            snapped: Cell::new(None),
            group: Cell::new(None),
            hover: Cell::new(None),
            btn_anim: RefCell::new([(Anim::still(0.0), Anim::still(0.0)); 4]),
            pinned: Cell::new(false),
            dialog_of: RefCell::new(None),
            fullscreen: Cell::new(None),
            fullscreen_auto: Cell::new(false),
            wants_screen: Cell::new(false),
            btn_buf: RefCell::new([None, None, None, None]),
            glass: RefCell::new(None),
            rim: RefCell::new(None),
        });
        window.user_data().get::<WindowData>().unwrap()
    }
}

/// Rechteck der Titelleiste in Space-Koordinaten.
pub fn titlebar_rect(content_loc: Point<i32, Logical>, content_size: Size<i32, Logical>) -> Rectangle<i32, Logical> {
    let tb = titlebar_height();
    Rectangle::new((content_loc.x, content_loc.y - tb).into(), (content_size.w, tb).into())
}

pub fn window_title(window: &Window) -> String {
    if let Some(x) = window.x11_surface() {
        return x.title();
    }
    let title = window
        .toplevel()
        .map(|t| {
            with_states(t.wl_surface(), |s| {
                s.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone()).unwrap_or_default()
            })
        })
        .unwrap_or_default();
    if crate::state::Nocta::app_id_of(window) == "umbra" {
        umbra_title(&title)
    } else {
        title
    }
}

/// Chromium hängt seinen eigenen Namen an jeden Fenstertitel; in Umbra steht dort Umbra
fn umbra_title(title: &str) -> String {
    match title.strip_suffix("Chromium") {
        Some(page) if page.is_empty() || page.ends_with("- ") || page.ends_with("– ") => format!("{page}Umbra"),
        _ => title.to_owned(),
    }
}

/// Bekommt das Fenster Nocta-Rahmen (Titelleiste, Schatten, Glas)? Wayland-Fenster immer;
/// X11-Fenster nur, wenn sie Fensterdekoration wünschen (_MOTIF_WM_HINTS) – Programme mit
/// eigener Titelleiste (GTK-Dialoge, viele Electron-Apps) zeichnen sie selbst.
pub fn has_frame(window: &Window) -> bool {
    match window.x11_surface() {
        Some(x) => {
            use smithay::xwayland::xwm::WmWindowType as T;
            // `is_decorated()` heißt bei smithay: „dekoriert sich selbst“ (Motif-Dekoration 0)
            let plain = matches!(x.window_type(), None | Some(T::Normal | T::Dialog | T::Utility | T::Toolbar));
            plain
                && !x.is_override_redirect()
                && !is_fullscreen(window)
                && (!x.is_decorated() || incomplete_own_controls(&x.class()) || incomplete_own_controls(&x.instance()))
        }
        None => {
            let data = window.user_data().get::<WindowData>();
            !data.is_some_and(|d| d.csd.get())
                || (!is_fullscreen(window)
                    && !data.is_some_and(|d| d.windows_program.get())
                    && incomplete_own_controls(&crate::state::Nocta::app_id_of(window)))
        }
    }
}

/// Apps, die ihre Titelleiste selbst zeichnen, dort aber nicht alle Fensterknöpfe anbieten:
/// Claude Desktop zeigt unter Linux nur ein Schließen-Kreuz (kein Minimieren, Maximieren,
/// Anheften). Gilt nur für die Linux-Fassung; unter Windows zeichnet Claude alle drei. Sie bekommen trotz „clientseitig“ den Nocta-Rahmen (D-105). Apps mit vollständigem
/// eigenem Knopfsatz (Obsidian, ArtCraft, ChatGPT) bleiben ohne zweiten Rahmen (D-094).
pub fn incomplete_own_controls(app_id: &str) -> bool {
    let id = app_id.to_ascii_lowercase();
    matches!(id.as_str(), "claude" | "claude-desktop" | "claude desktop") || id.starts_with("com.anthropic.claude")
}

/// Höhe der Nocta-Titelleiste über dem Inhalt (0 bei X11-Fenstern ohne Rahmen)
pub fn frame_top(window: &Window) -> i32 {
    if has_frame(window) {
        titlebar_height()
    } else {
        0
    }
}

/// Echtes Vollbild (Videos, Spiele): randlos, ohne Titelleiste, Schatten und Glas
pub fn is_fullscreen(window: &Window) -> bool {
    window.user_data().get::<WindowData>().is_some_and(|d| d.fullscreen.get().is_some())
}

pub fn is_maximized(window: &Window) -> bool {
    if let Some(x) = window.x11_surface() {
        return x.is_maximized();
    }
    window.toplevel().is_some_and(|t| t.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Maximized)))
}

/// Ganzzahlige Rasterskalierung für das Chrom (HiDPI). Gebrochene Skalierungen werden
/// aufgerundet gerastert und vom Renderer verkleinert, unter 100 % möglichst genau auf die Hälfte.
pub fn raster_scale(scale: f64) -> i32 {
    crate::display::whole(scale).clamp(1, 4)
}

fn element<R>(
    renderer: &mut R,
    loc: Point<i32, Logical>,
    buf: &MemoryRenderBuffer,
    scale: f64,
    what: &str,
) -> Option<MemoryRenderBufferRenderElement<R>>
where
    R: Renderer + ImportMem,
    R::TextureId: Send + Clone + 'static,
{
    let loc = loc.to_f64().to_physical(Scale::from(scale));
    let alpha = ELEMENT_ALPHA.with(|a| a.get());
    MemoryRenderBufferRenderElement::from_buffer(renderer, loc, buf, (alpha < 1.0).then_some(alpha), None, None, Kind::Unspecified)
        .map_err(|e| tracing::warn!("{what} nicht importierbar: {e:?}"))
        .ok()
}

/// Runde Ecken für Fenster ohne Nocta-Rahmen (eigene Titelleiste, D-094): vier Ecken-Flicken mit
/// der Szene dahinter liegen über den eckigen Ecken des Inhalts.
pub fn corner_elements<R>(
    renderer: &mut R,
    window: &Window,
    content_loc: Point<i32, Logical>,
    output_loc: Point<i32, Logical>,
    scale: f64,
    scene: &crate::glass::Scene,
) -> Vec<MemoryRenderBufferRenderElement<R>>
where
    R: Renderer + ImportMem,
    R::TextureId: Send + Clone + 'static,
{
    struct CornerCache(RefCell<Option<(u64, [MemoryRenderBuffer; 4])>>);
    let size = window.geometry().size;
    let r = chrome::window_radius(false) as i32;
    if r <= 0 || size.w < 2 * r || size.h < 2 * r {
        return Vec::new();
    }
    let k = raster_scale(scale);
    let rp = r * k;
    let pos = content_loc - output_loc;
    let spots = [(0, 0, false, true), (size.w - r, 0, true, true), (0, size.h - r, false, false), (size.w - r, size.h - r, true, false)];
    let crops: Vec<Vec<u8>> = spots.iter().map(|(x, y, _, _)| scene.crop((pos.x + x) * k, (pos.y + y) * k, rp, rp)).collect();
    let key = crops.iter().fold(rp as u64, |h, c| h.rotate_left(7) ^ crate::glass::hash(c));
    let cache = window.user_data().get_or_insert(|| CornerCache(RefCell::new(None)));
    let mut c = cache.0.borrow_mut();
    if c.as_ref().is_none_or(|(kk, _)| *kk != key) {
        let mk = |i: usize| {
            let (_, _, right, top) = spots[i];
            let px = chrome::corner_patch_any(rp, right, top, &crops[i]);
            MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, (rp, rp), k, Transform::Normal, None)
        };
        *c = Some((key, [mk(0), mk(1), mk(2), mk(3)]));
    }
    let (_, bufs) = c.as_ref().unwrap();
    spots
        .iter()
        .zip(bufs.iter())
        .filter_map(|((x, y, _, _), b)| element(renderer, (pos.x + x, pos.y + y).into(), b, scale, "Ecke"))
        .collect()
}

/// Schatten (Tiefenebene) eines Fensters – liegt unter allem anderen des Fensters.
pub fn shadow_element<R>(
    renderer: &mut R,
    window: &Window,
    content_loc: Point<i32, Logical>,
    output_loc: Point<i32, Logical>,
    scale: f64,
    active: bool,
) -> Option<crate::render::NoctaElement<R>>
where
    R: crate::render::SceneCapture,
    R::TextureId: Send + Clone + 'static,
{
    struct Cache<T>(RefCell<Option<(FrameKey, Shadow<T>)>>);
    let size = window.geometry().size;
    if size.w <= 0 || size.h <= 0 {
        return None;
    }
    // Rahmenlose Fenster (eigene Titelleiste): Schatten nur um den Inhalt
    let top = frame_top(window);
    let k = raster_scale(scale);
    let fkey = FrameKey { width: size.w, height: size.h + top, active, maximized: is_maximized(window), scale: k };
    let cache = window.user_data().get_or_insert(|| Cache::<R::TextureId>(RefCell::new(None)));
    let mut c = cache.0.borrow_mut();
    if c.as_ref().is_none_or(|(k, _)| *k != fkey) {
        let s = Shadow::new(renderer, chrome::frame_stretch(&fkey), || chrome::frame(&fkey), k);
        *c = Some((fkey, s));
    }
    let at = Point::from((content_loc.x - output_loc.x, content_loc.y - top - output_loc.y));
    c.as_ref()?.1.element(renderer, at, scale, "Schatten")
}

/// Fertiger Schatten: auf der GPU zusammengesetzt oder als Pixelpuffer
enum Shadow<T> {
    Gpu((T, smithay::backend::renderer::element::Id), Size<i32, Logical>, (i32, i32)),
    Memory(MemoryRenderBuffer, (i32, i32)),
}

impl<T: smithay::backend::renderer::Texture + Clone + Send + 'static> Shadow<T> {
    /// `stretch`: kleines Bild zum Strecken, sonst (kleine Fläche) `full`. `k`: Rasterfaktor.
    fn new<R>(renderer: &mut R, stretch: Option<chrome::Stretch>, full: impl FnOnce() -> chrome::Frame, k: i32) -> Self
    where
        R: crate::render::SceneCapture + smithay::backend::renderer::RendererSuper<TextureId = T>,
    {
        let buffer = |px: &[u8], size| MemoryRenderBuffer::from_slice(px, Fourcc::Argb8888, size, k, Transform::Normal, None);
        let Some(s) = stretch else {
            let f = full();
            return Shadow::Memory(buffer(&f.pixels, f.size), f.offset);
        };
        match renderer.compose(&s) {
            Some(t) => {
                let id = smithay::backend::renderer::element::Id::new();
                Shadow::Gpu((t, id), (s.size.0 / k, s.size.1 / k).into(), s.small.offset)
            }
            None => Shadow::Memory(buffer(&s.expand(), s.size), s.small.offset),
        }
    }

    /// `at`: linke obere Ecke der Fläche, die den Schatten wirft (logisch, relativ zum Ausgang)
    fn element<R>(&self, renderer: &mut R, at: Point<i32, Logical>, scale: f64, what: &str) -> Option<crate::render::NoctaElement<R>>
    where
        R: crate::render::SceneCapture + smithay::backend::renderer::RendererSuper<TextureId = T>,
    {
        use crate::render::NoctaElement;
        match self {
            Shadow::Gpu(t, size, off) => Some(NoctaElement::Texture(texture_element(renderer, t, at + Point::from(*off), *size, scale))),
            Shadow::Memory(b, off) => element(renderer, at + Point::from(*off), b, scale, what).map(NoctaElement::Memory),
        }
    }
}

/// Glas-Elemente eines Fensters: (über dem Inhalt: Lichtkante, Ecken, Titelleiste;
/// unter dem Inhalt: Glaskörper). `scene`: Bildschirm hinter dem Fenster (inkl. eigenem Schatten).
pub fn glass_elements<R>(
    renderer: &mut R,
    window: &Window,
    content_loc: Point<i32, Logical>,
    output_loc: Point<i32, Logical>,
    scale: f64,
    active: bool,
    scene: &Scene,
) -> (Vec<MemoryRenderBufferRenderElement<R>>, Vec<MemoryRenderBufferRenderElement<R>>)
where
    R: Renderer + ImportMem,
    R::TextureId: Send + Clone + 'static,
{
    let data = WindowData::get(window);
    let size = window.geometry().size;
    if size.w <= 0 || size.h <= 0 {
        return (Vec::new(), Vec::new());
    }
    let t = tokens();
    let tb = titlebar_rect(content_loc, size);
    let maximized = is_maximized(window);
    let pos = tb.loc - output_loc;
    let full_h = size.h + tb.size.h;
    // Die Szene liegt in Gerätepixeln vor; das Chrom wird in Gerätepixeln gerastert
    let k = raster_scale(scale);

    // Hintergrund hinter dem Fenster: roh (für Ecken) und Prüfsumme (für den Cache). Kennt die
    // Szene ihren Inhalt (Schlüssel), wird nur bei einem Neuaufbau ausgeschnitten.
    let crop = || scene.crop(pos.x * k, pos.y * k, size.w * k, full_h * k);
    let mut raw = (scene.id == 0).then(crop);
    let key = TitlebarKey {
        width: size.w,
        title: window_title(window),
        active,
        // Hover zeichnet eine eigene, animierte Pille darüber (button_overlay)
        hover: None,
        maximized,
        pinned: data.pinned.get(),
        backdrop: raw.as_deref().map_or(scene.id, crate::glass::hash),
        scale: k,
    };
    let mut cache = data.glass.borrow_mut();
    let ck = (key.clone(), size.h, (pos.x << 16) ^ pos.y);
    if cache.as_ref().is_none_or(|c| c.key != ck) {
        let raw = raw.get_or_insert_with(crop);
        // Weichzeichnen mit Rand, damit die gewölbte Kante Hintergrund von außerhalb brechen kann
        let r = chrome::window_radius(maximized);
        let m = t.window.refraction.ceil() as i32 + 1;
        let kf = k as f32;
        let padded = crate::glass::frost(
            scene,
            (pos.x - m) * k,
            (pos.y - m) * k,
            (size.w + 2 * m) * k,
            (full_h + 2 * m) * k,
            t.blur.radius_window as i32 * k,
            t.blur.saturation,
        );
        let lens = crate::glass::Lens {
            radius: r * kf,
            bevel: t.window.bevel as f32 * kf,
            refraction: t.window.refraction * kf,
            light: if active { 56.0 } else { 34.0 },
        };
        let (pw, ph) = (size.w * k, full_h * k);
        let frosted = crate::glass::refract(&padded, m * k, pw, ph, &lens);
        let row = (pw * 4) as usize;
        let split = (tb.size.h * k) as usize * row;
        let tpx = chrome::titlebar(&key, Some(&frosted[..split]));
        let bpx = chrome::body(size.w, size.h, maximized, Some(&frosted[split..]), k);
        let titlebar = MemoryRenderBuffer::from_slice(&tpx, Fourcc::Argb8888, (pw, tb.size.h * k), k, Transform::Normal, None);
        let body = MemoryRenderBuffer::from_slice(&bpx, Fourcc::Argb8888, (pw, size.h * k), k, Transform::Normal, None);
        let r = chrome::window_radius(maximized) as i32;
        let corners = (r > 0 && full_h >= r && size.w >= 2 * r).then(|| {
            // Ecken in Gerätepixeln: rp × rp
            let rp = r * k;
            let sub = |x0: i32| -> Vec<u8> {
                let mut v = Vec::with_capacity((rp * rp * 4) as usize);
                for y in (ph - rp)..ph {
                    let i = ((y * pw + x0) * 4) as usize;
                    v.extend_from_slice(&raw[i..i + (rp * 4) as usize]);
                }
                v
            };
            let l = chrome::corner_patch(rp, false, &sub(0));
            let rr = chrome::corner_patch(rp, true, &sub(pw - rp));
            (
                MemoryRenderBuffer::from_slice(&l, Fourcc::Argb8888, (rp, rp), k, Transform::Normal, None),
                MemoryRenderBuffer::from_slice(&rr, Fourcc::Argb8888, (rp, rp), k, Transform::Normal, None),
            )
        });
        *cache = Some(GlassCache { key: ck, titlebar, body, corners });
    }
    let c = cache.as_ref().unwrap();

    let (rim, buttons) = rim_and_buttons(renderer, window, pos, size, full_h, maximized, active, k, scale);
    let mut above = rim;
    if let Some((l, r)) = &c.corners {
        let rad = chrome::window_radius(maximized) as i32;
        above.extend(element(renderer, (pos.x, pos.y + full_h - rad).into(), l, scale, "Ecke"));
        above.extend(element(renderer, (pos.x + size.w - rad, pos.y + full_h - rad).into(), r, scale, "Ecke"));
    }
    above.extend(buttons);
    above.extend(element(renderer, pos, &c.titlebar, scale, "Titelleiste"));
    let below: Vec<_> = element(renderer, content_loc - output_loc, &c.body, scale, "Glaskörper").into_iter().collect();
    (above, below)
}

/// Lichtkante und Hover-Pillen der Knöpfe eines Fensters (beide über dem Inhalt; gleich für
/// CPU- und GPU-Glas).
#[allow(clippy::too_many_arguments)]
fn rim_and_buttons<R>(
    renderer: &mut R,
    window: &Window,
    pos: Point<i32, Logical>,
    size: Size<i32, Logical>,
    full_h: i32,
    maximized: bool,
    active: bool,
    k: i32,
    scale: f64,
) -> (Vec<MemoryRenderBufferRenderElement<R>>, Vec<MemoryRenderBufferRenderElement<R>>)
where
    R: Renderer + ImportMem,
    R::TextureId: Send + Clone + 'static,
{
    let data = WindowData::get(window);
    let exact = scale == k as f64;
    let rkey = (RimKey { width: size.w, height: full_h, active, maximized, scale: k }, exact);
    let mut rcache = data.rim.borrow_mut();
    let (_, parts) = match rcache.take() {
        Some(c) if c.0 == rkey => rcache.insert(c),
        _ => {
            let buffer = |p: chrome::RimPart| {
                let (x, y, w, h) = p.rect;
                (MemoryRenderBuffer::from_slice(&p.pixels, Fourcc::Argb8888, (w * k, h * k), k, Transform::Normal, None), (x, y).into())
            };
            let parts = chrome::rim_parts(&rkey.0, exact).into_iter().map(buffer).collect();
            rcache.insert((rkey, parts))
        }
    };
    let rim = parts.iter().filter_map(|(b, at)| element(renderer, pos + *at, b, scale, "Lichtkante")).collect();
    let mut above = Vec::new();
    // Hover-Pillen der Knöpfe (Zoom + einlaufende Füllung) über der Titelleiste
    {
        let anims = data.btn_anim.borrow();
        let mut bufs = data.btn_buf.borrow_mut();
        for (i, b) in chrome::BUTTONS.into_iter().enumerate() {
            let on = if b == Button::Pin { data.pinned.get() } else { maximized };
            let (zoom, fill) = (anims[i].0.value(), anims[i].1.value());
            if zoom < 0.01 && fill < 0.01 {
                bufs[i] = None;
                continue;
            }
            let bk = ((zoom * 200.0).round() as i32, (fill * 200.0).round() as i32, on, k);
            if bufs[i].as_ref().is_none_or(|(ok, _, _)| *ok != bk) {
                let (px, sz, off) = chrome::button_overlay(b, on, zoom, fill, k);
                bufs[i] = Some((bk, MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, sz, k, Transform::Normal, None), off));
            }
            if let Some((_, buf, off)) = bufs[i].as_ref() {
                let at = Point::from((pos.x + size.w + off.0, pos.y + off.1));
                above.extend(element(renderer, at, buf, scale, "Knopf"));
            }
        }
    }
    (rim, above)
}

thread_local! {
    /// Größe der Shell-Fläche, die gerade gezeichnet wird (Leiste und Dock, D-215)
    pub static GLASS_ZOOM: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

/// Eckenradius von Shell-Glas
fn glass_radius() -> f32 {
    tokens().radius("xl") as f32 * GLASS_ZOOM.with(|z| z.get())
}

/// Folgt diese Shell-Fläche der Größe von Leiste und Dock?
pub fn follows_ui(namespace: &str) -> bool {
    namespace.starts_with("nocta-panel") || namespace.starts_with("nocta-dock")
}

/// Bekommt diese Layer-Surface Nocta-Glas? Alle Shell-Flächen mit Namensraum `nocta-…`
/// (Systemleiste, Dock, Launcher); fremde Layer-Clients bleiben unverändert.
///
/// Ausnahme `nocta-island`: Die Insel zeichnet ihren fließenden Körper selbst (Verschmelzen und
/// Teilen geht nicht mit einem rechteckigen Glas). `nocta-files`: Dateien liegen frei auf dem
/// Hintergrund. Unsichtbare Flächen haben ebenfalls keins.
pub fn wants_glass(namespace: &str) -> bool {
    namespace.starts_with("nocta-") && !["nocta-island", "nocta-files"].contains(&namespace) && !invisible(namespace)
}

/// Flächen, die nur den Zeiger fangen und nie gezeichnet werden: `nocta-desktop` (Klicks auf den
/// freien Schreibtisch) und `nocta-…-edge` (Bildschirmrand, an dem Dock und Leiste ausklappen).
pub fn invisible(namespace: &str) -> bool {
    namespace == "nocta-desktop" || (namespace.starts_with("nocta-") && namespace.ends_with("-edge"))
}

/// Gecachtes Glas einer Shell-Fläche.
#[derive(Default)]
struct LayerGlass {
    key: Option<(i32, i32, u64)>,
    glass: Option<MemoryRenderBuffer>,
    shadow: Option<(MemoryRenderBuffer, (i32, i32))>,
}

/// Weicher Schatten unter einem runden Rechteck `at` (relativ zum Ausgang), wie bei Shell-Flächen
pub fn shadow_under<R>(
    renderer: &mut R,
    owner: &smithay::utils::user_data::UserDataMap,
    at: Rectangle<i32, Logical>,
    radius: f32,
    scale: f64,
) -> Vec<crate::render::NoctaElement<R>>
where
    R: Renderer + ImportMem,
    R::TextureId: Send + Clone + 'static,
{
    type Cached = RefCell<Option<((i32, i32, i32), MemoryRenderBuffer, (i32, i32))>>;
    struct Shade(Cached);
    let k = raster_scale(scale);
    let key = (at.size.w, at.size.h, k);
    let mut c = owner.get_or_insert(|| Shade(RefCell::new(None))).0.borrow_mut();
    if c.as_ref().is_none_or(|c| c.0 != key) {
        let f = chrome::panel_shadow(key.0, key.1, radius, k);
        *c = Some((key, MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None), f.offset));
    }
    let shade = c.as_ref().and_then(|(_, b, off)| element(renderer, at.loc + Point::from(*off), b, scale, "Vorschau-Schatten"));
    shade.map(crate::render::NoctaElement::Memory).into_iter().collect()
}

/// Glas und Schatten unter einer Shell-Fläche (`loc`, `size`: logisch, relativ zum Ausgang).
/// Liefert (Glas, Schatten) – beide liegen unter dem Inhalt der Fläche.
pub fn layer_glass_elements<R>(
    renderer: &mut R,
    owner: &smithay::utils::user_data::UserDataMap,
    loc: Point<i32, Logical>,
    size: Size<i32, Logical>,
    scale: f64,
    scene: &Scene,
) -> Vec<MemoryRenderBufferRenderElement<R>>
where
    R: Renderer + ImportMem,
    R::TextureId: Send + Clone + 'static,
{
    if size.w <= 0 || size.h <= 0 {
        return Vec::new();
    }
    let t = tokens();
    let radius = glass_radius().min(size.h as f32 / 2.0).min(size.w as f32 / 2.0);
    owner.insert_if_missing(|| RefCell::new(LayerGlass::default()));
    let cell = owner.get::<RefCell<LayerGlass>>().unwrap();
    let mut c = cell.borrow_mut();
    let k = raster_scale(scale);
    let kf = k as f32;
    let backdrop = if scene.id != 0 { scene.id } else { crate::glass::hash(&scene.crop(loc.x * k, loc.y * k, size.w * k, size.h * k)) };
    let key = (size.w, size.h * 8 + k, backdrop ^ ((loc.x as u64) << 32) ^ loc.y as u64);
    if c.key != Some(key) {
        let m = t.window.refraction.ceil() as i32 + 1;
        let padded = crate::glass::frost(
            scene,
            (loc.x - m) * k,
            (loc.y - m) * k,
            (size.w + 2 * m) * k,
            (size.h + 2 * m) * k,
            t.blur.radius_panel as i32 / 2 * k,
            t.blur.saturation,
        );
        let lens = crate::glass::Lens {
            radius: radius * kf,
            bevel: (t.window.bevel as f32).min(size.h as f32 / 2.0) * kf,
            refraction: t.window.refraction.min(size.h as f32 / 4.0) * kf,
            light: 40.0,
        };
        let frosted = crate::glass::refract(&padded, m * k, size.w * k, size.h * k, &lens);
        let px = chrome::panel(size.w, size.h, radius, &frosted, k);
        c.glass = Some(MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, (size.w * k, size.h * k), k, Transform::Normal, None));
        let f = chrome::panel_shadow(size.w, size.h, radius, k);
        c.shadow = Some((MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None), f.offset));
        c.key = Some(key);
    }
    let mut v = Vec::new();
    if let Some(g) = &c.glass {
        v.extend(element(renderer, loc, g, scale, "Shell-Glas"));
    }
    if let Some((s, off)) = &c.shadow {
        v.extend(element(renderer, loc + Point::from(*off), s, scale, "Shell-Schatten"));
    }
    v
}

/// Bestimmt, ob `pos` im Greifbereich einer Fensterkante liegt (außerhalb des Inhalts, innerhalb
/// von `window.resize-margin` um Rahmen und Titelleiste). Liefert Kanten-Bitmaske (grabs::edge).
/// Ecken greifen großzügiger: entlang der Kante zählen die ersten `corner_reach()` Pixel als Ecke,
/// und das abgerundete (unsichtbare) Eckstück innerhalb des Fensters greift auch. Mitten an den
/// Kanten bleibt das Fensterinnere frei, damit Bildlaufleisten und Knöpfe am Rand treffbar bleiben.
pub fn resize_edges_at(content_loc: Point<i32, Logical>, content_size: Size<i32, Logical>, pos: Point<f64, Logical>) -> u32 {
    use crate::grabs::edge;
    let m = tokens().window.resize_margin as f64 + border_width() as f64;
    let tb = titlebar_rect(content_loc, content_size);
    let (l, t) = (tb.loc.x as f64, tb.loc.y as f64);
    let (r, b) = ((content_loc.x + content_size.w) as f64, (content_loc.y + content_size.h) as f64);
    if pos.x < l - m || pos.x > r + m || pos.y < t - m || pos.y > b + m {
        return 0;
    }
    let reach = corner_reach();
    if pos.x >= l && pos.x <= r && pos.y >= t && pos.y <= b {
        // Innen nur das abgerundete Eckstück (dort ist ohnehin nichts vom Fenster zu sehen)
        let inset = corner_inset();
        let (nl, nr, nt, nb) = (pos.x - l < inset, r - pos.x < inset, pos.y - t < inset, b - pos.y < inset);
        return match (nl, nr, nt, nb) {
            (true, _, true, _) => edge::LEFT | edge::TOP,
            (_, true, true, _) => edge::RIGHT | edge::TOP,
            (true, _, _, true) => edge::LEFT | edge::BOTTOM,
            (_, true, _, true) => edge::RIGHT | edge::BOTTOM,
            _ => 0,
        };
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
    // Nahe einer Ecke zählt die Kante als Ecke
    if e & (edge::LEFT | edge::RIGHT) != 0 && e & (edge::TOP | edge::BOTTOM) == 0 {
        if pos.y - t < reach {
            e |= edge::TOP;
        } else if b - pos.y < reach {
            e |= edge::BOTTOM;
        }
    } else if e & (edge::TOP | edge::BOTTOM) != 0 && e & (edge::LEFT | edge::RIGHT) == 0 {
        if pos.x - l < reach {
            e |= edge::LEFT;
        } else if r - pos.x < reach {
            e |= edge::RIGHT;
        }
    }
    e
}

/// Wie weit eine Ecke entlang der Kanten greift: Fensterradius plus Greifrand
fn corner_reach() -> f64 {
    (tokens().radius.get("lg").copied().unwrap_or(14) + tokens().window.resize_margin) as f64
}

/// Eckstück innerhalb des Fensters, das zum Ziehen greift: der abgerundete Teil des Radius
fn corner_inset() -> f64 {
    tokens().radius.get("lg").copied().unwrap_or(14) as f64 * 0.45
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubbles_over_the_bars_are_told_from_the_page() {
        let rect = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
        let window = Size::from((1200, 800));
        assert!(is_bubble(rect(800, 80, 330, 90), window, 1.0), "Downloads");
        assert!(!is_bubble(rect(0, 0, 1200, 800), window, 1.0), "Seite");
        assert!(!is_bubble(rect(400, 300, 300, 200), window, 1.0), "mitten in der Seite");
    }

    #[test]
    fn umbra_shows_its_own_name() {
        assert_eq!(umbra_title("YouTube - Chromium"), "YouTube - Umbra");
        assert_eq!(umbra_title("YouTube – Chromium"), "YouTube – Umbra");
        assert_eq!(umbra_title("Chromium"), "Umbra");
        assert_eq!(umbra_title("Was ist Chromium"), "Was ist Chromium");
    }

    #[test]
    fn claude_gets_frame_despite_own_titlebar() {
        assert!(incomplete_own_controls("Claude"));
        assert!(incomplete_own_controls("claude"));
        assert!(incomplete_own_controls("com.anthropic.claude-desktop"));
        assert!(!incomplete_own_controls("obsidian"));
        assert!(!incomplete_own_controls("ChatGPT"));
        assert!(!incomplete_own_controls(""));
    }
    use crate::grabs::edge;

    #[test]
    fn edge_detection() {
        let loc = Point::from((100, 100));
        let size = Size::from((200, 100));
        let tb = titlebar_height() as f64;
        assert_eq!(resize_edges_at(loc, size, (150.0, 150.0).into()), 0);
        assert_eq!(resize_edges_at(loc, size, (97.0, 150.0).into()), edge::LEFT);
        assert_eq!(resize_edges_at(loc, size, (303.0, 150.0).into()), edge::RIGHT);
        assert_eq!(resize_edges_at(loc, size, (150.0, 203.0).into()), edge::BOTTOM);
        assert_eq!(resize_edges_at(loc, size, (150.0, 100.0 - tb - 3.0).into()), edge::TOP);
        assert_eq!(resize_edges_at(loc, size, (303.0, 203.0).into()), edge::BOTTOM | edge::RIGHT);
        assert_eq!(resize_edges_at(loc, size, (400.0, 150.0).into()), 0);
        // breiterer Rand außen, Ecken entlang der Kante und das runde Eckstück innen
        let m = tokens().window.resize_margin as f64;
        assert_eq!(resize_edges_at(loc, size, (300.0 + m, 150.0).into()), edge::RIGHT);
        assert_eq!(resize_edges_at(loc, size, (303.0, 195.0).into()), edge::RIGHT | edge::BOTTOM);
        assert_eq!(resize_edges_at(loc, size, (295.0, 203.0).into()), edge::RIGHT | edge::BOTTOM);
        assert_eq!(resize_edges_at(loc, size, (299.0, 199.0).into()), edge::RIGHT | edge::BOTTOM);
        assert_eq!(resize_edges_at(loc, size, (297.0, 150.0).into()), 0, "Rand innen bleibt fürs Fenster");
    }
}

// ---- GPU-Glas (gpu_glass.rs) -----------------------------------------------------------------

/// Durchsichtige Chrom-Ebenen über der GPU-Scheibe (Titelleiste, Bauch), je Fenster
#[derive(Default)]
#[allow(clippy::type_complexity)]
struct GpuChrome(RefCell<Option<((TitlebarKey, i32), MemoryRenderBuffer, MemoryRenderBuffer, i32)>>);

/// Textur als Element an `loc` (logisch, relativ zum Ausgang) mit logischer Größe `size`
pub(crate) fn texture_element<R>(
    renderer: &R,
    tex: &(R::TextureId, smithay::backend::renderer::element::Id),
    loc: Point<i32, Logical>,
    size: Size<i32, Logical>,
    scale: f64,
) -> smithay::backend::renderer::element::texture::TextureRenderElement<R::TextureId>
where
    R: Renderer,
    R::TextureId: Clone + 'static,
{
    use smithay::backend::renderer::Texture;
    let alpha = ELEMENT_ALPHA.with(|a| a.get());
    // Ganze Textur ausdrücklich als Quelle: Ohne Angabe nimmt smithay `size` und schneidet bei jeder
    // Skalierung außer 100 % nur die obere linke Ecke aus (verschobener Schatten, grobes Glas).
    let src = Rectangle::from_size((tex.0.width() as f64, tex.0.height() as f64).into());
    smithay::backend::renderer::element::texture::TextureRenderElement::from_static_texture(
        tex.1.clone(),
        renderer.context_id(),
        loc.to_f64().to_physical(Scale::from(scale)),
        tex.0.clone(),
        1,
        Transform::Normal,
        (alpha < 1.0).then_some(alpha),
        Some(src),
        Some(size),
        None,
        Kind::Unspecified,
    )
}

/// Glasscheibe: innerhalb der Rundung deckend. Was ganz dahinter liegt, muss niemand zeichnen; es
/// steckt schon weichgezeichnet im Glas.
fn pane_element<R>(
    renderer: &R,
    tex: &(R::TextureId, smithay::backend::renderer::element::Id),
    loc: Point<i32, Logical>,
    size: Size<i32, Logical>,
    scale: f64,
    radius: f32,
) -> smithay::backend::renderer::element::texture::TextureRenderElement<R::TextureId>
where
    R: Renderer,
    R::TextureId: Clone + 'static,
{
    use smithay::backend::renderer::Texture;
    let (w, h) = (tex.0.width() as i32, tex.0.height() as i32);
    // Zwei Punkte Luft für die weiche Kante und gebrochene Skalierung
    let (edge, r) = (2, (radius * scale as f32).ceil() as i32 + 2);
    let solid = [(edge, r), (r, edge)]
        .into_iter()
        .filter(|(x, y)| w > 2 * x && h > 2 * y)
        .map(|(x, y)| Rectangle::new((x, y).into(), (w - 2 * x, h - 2 * y).into()))
        .collect();
    let alpha = ELEMENT_ALPHA.with(|a| a.get());
    smithay::backend::renderer::element::texture::TextureRenderElement::from_static_texture(
        tex.1.clone(),
        renderer.context_id(),
        loc.to_f64().to_physical(Scale::from(scale)),
        tex.0.clone(),
        1,
        Transform::Normal,
        (alpha < 1.0).then_some(alpha),
        Some(Rectangle::from_size((w as f64, h as f64).into())),
        Some(size),
        Some(solid),
        Kind::Unspecified,
    )
}

/// Wie `corner_elements`, aber ganz auf der GPU. None: Renderer kann es nicht → CPU-Weg.
pub fn gpu_corner_elements<R>(
    renderer: &mut R,
    window: &Window,
    content_loc: Point<i32, Logical>,
    output_loc: Point<i32, Logical>,
    scale: f64,
    scene: &[crate::render::NoctaElement<R>],
    phys: (i32, i32),
) -> Option<Vec<crate::render::NoctaElement<R>>>
where
    R: crate::render::SceneCapture,
    R::TextureId: Send + Clone + 'static,
{
    let size = window.geometry().size;
    let r = chrome::window_radius(false) as i32;
    if r <= 0 || size.w < 2 * r || size.h < 2 * r {
        return Some(Vec::new());
    }
    let ph = |v: i32| (v as f64 * scale).round() as i32;
    let pos = content_loc - output_loc;
    let pane = crate::gpu_glass::Pane {
        x: ph(pos.x),
        y: ph(pos.y),
        w: ph(size.w),
        h: ph(size.h),
        radii: [r as f32 * scale as f32; 4],
        bevel: 0.0,
        refraction: 0.0,
        light: 0.0,
        saturation: 1.0,
        tint: [0.0; 4],
        grain: 0.0,
        grain_scale: 1.0,
    };
    let four = renderer.gpu_corners(scene, phys, scale, window.user_data(), &pane, ph(r))?;
    let spots = [(0, 0), (size.w - r, 0), (0, size.h - r), (size.w - r, size.h - r)];
    Some(
        spots
            .iter()
            .zip(four.iter())
            .map(|((x, y), t)| {
                let at = (pos.x + x, pos.y + y).into();
                crate::render::NoctaElement::Texture(texture_element(renderer, t, at, (r, r).into(), scale))
            })
            .collect(),
    )
}

/// Chromium und Chrome: Tabs und Adressleiste aus Glas, wenn das Nocta-Thema aktiv ist (D-145)
pub fn is_glass_browser(window: &Window) -> bool {
    matches!(crate::state::Nocta::app_id_of(window).as_str(), "umbra" | "chromium" | "chromium-browser" | "google-chrome")
}

/// Unterkante der Adressleiste und der Lesezeichenleiste in Chromium (logisch, ab Fensterinhalt)
pub const BROWSER_BARS: (i32, i32) = (86, 120);

/// Ist diese Fläche im Browserfenster die Vorschlagsliste? Chromium zeichnet sie samt Schatten in eine
/// eigene Unterfläche, die über den Tabs beginnt (Punkt 25) und unter die Adressleiste reicht.
fn is_suggestions(r: Rectangle<i32, smithay::utils::Physical>, scale: f64) -> bool {
    let y = r.loc.y as f64 / scale;
    (18.0..40.0).contains(&y) && r.loc.x as f64 > 40.0 * scale && (r.loc.y + r.size.h) as f64 > BROWSER_BARS.0 as f64 * scale
}

/// Liegt diese Unterfläche über Tabs, Adress- oder Lesezeichenleiste, ohne selbst dazuzugehören (Downloads,
/// Erweiterungen, Hinweise)? `r` ab Fensterinhalt; alles in Fensterbreite ist die Seite samt Leisten.
pub fn is_bubble(r: Rectangle<i32, smithay::utils::Physical>, window: Size<i32, Logical>, scale: f64) -> bool {
    let wide = r.size.w as f64 >= window.w as f64 * scale * 0.95;
    !wide && !is_suggestions(r, scale) && (r.loc.y as f64) < BROWSER_BARS.1 as f64 * scale
}

/// Chromiums eigene Zoom-Blase („125 %“ mit − und +) rechts unter der Adressleiste; andere Blasen sind höher
pub fn is_zoom_bubble(r: Rectangle<i32, smithay::utils::Physical>, window: Size<i32, Logical>, scale: f64) -> bool {
    let (w, h) = (r.size.w as f64 / scale, r.size.h as f64 / scale);
    is_bubble(r, window, scale) && (200.0..420.0).contains(&w) && (40.0..100.0).contains(&h)
}

/// Streifen für die Glas-Tabs; Farben wie in design/chromium/generate.py
fn browser_strip(
    content: Point<i32, Logical>,
    w: i32,
    h: i32,
    top: i32,
    scale: f64,
    look: &nocta_design::look::Look,
    list: Option<Rectangle<i32, smithay::utils::Physical>>,
) -> crate::gpu_glass::Strip {
    let ph = |v: i32| (v as f64 * scale).round() as i32;
    let rgb = |c: nocta_design::Color| [c.r, c.g, c.b].map(|v| v as f32 / 255.0);
    let t = tokens();
    let raised = t.color("surface-raised");
    let key = rgb(t.color("background"));
    let (over, a) = (rgb(raised), raised.a as f32 / 255.0);
    // Mit offener Vorschlagsliste reicht der Streifen bis an ihr Ende, sonst nur über die Leisten
    let rows = list.map_or(0, |r| ph(r.loc.y + r.size.h)).max(ph(BROWSER_BARS.1)).min(ph(h));
    crate::gpu_glass::Strip {
        area: Rectangle::new((ph(content.x), ph(content.y)).into(), (ph(w), rows).into()),
        // Rechts 17 Punkte Schatten, dann 12 bis vor das Ende der hervorgehobenen Zeile
        list: list.map(|r| r.loc.x as f32 + r.size.w as f32 - 29.0 * scale as f32),
        top: ph(top),
        key,
        bar: std::array::from_fn(|i| over[i] * a + key[i] * (1.0 - a)),
        heights: ((BROWSER_BARS.0 as f64 * scale) as f32, (BROWSER_BARS.1 as f64 * scale) as f32),
        scale: scale as f32,
        clear: look.browser_glass,
        floating: look.browser_floating,
        ring: ["accent", "info", "field-end"].map(|n| rgb(t.color(n))),
    }
}

/// Glas eines Fensters über die GPU. None: Renderer kann kein GPU-Glas → CPU-Weg
/// (`glass_elements`). Aufteilung wie dort: (über dem Inhalt, unter dem Inhalt), oberstes zuerst.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn gpu_glass_elements<R>(
    renderer: &mut R,
    window: &Window,
    content_loc: Point<i32, Logical>,
    output_loc: Point<i32, Logical>,
    scale: f64,
    active: bool,
    scene: &[crate::render::NoctaElement<R>],
    phys: (i32, i32),
    browser: &[crate::render::NoctaElement<R>],
) -> Option<(Vec<crate::render::NoctaElement<R>>, Vec<crate::render::NoctaElement<R>>)>
where
    R: crate::render::SceneCapture,
    R::TextureId: Send + Clone + 'static,
{
    use crate::render::NoctaElement;
    let size = window.geometry().size;
    if size.w <= 0 || size.h <= 0 {
        return Some((Vec::new(), Vec::new()));
    }
    let t = tokens();
    let tb = titlebar_rect(content_loc, size);
    let maximized = is_maximized(window);
    let pos = tb.loc - output_loc;
    let full_h = size.h + tb.size.h;
    let k = raster_scale(scale);
    let r = chrome::window_radius(maximized);
    let ph = |v: i32| (v as f64 * scale).round() as i32;
    let look = nocta_design::look::look();
    let mut tint = chrome::glass_tint_rgba();
    let mut grain = look.window_grain();
    if !browser.is_empty() {
        if !look.browser_grain {
            grain = 0.0;
        }
        if let Some(c) = look.browser_tint.token().map(|n| t.color(n)) {
            for (v, c) in tint.iter_mut().zip([c.r, c.g, c.b]) {
                *v = *v * 0.45 + c as f32 / 255.0 * 0.55;
            }
        }
    }
    let pane = crate::gpu_glass::Pane {
        x: ph(pos.x),
        y: ph(pos.y),
        w: ph(size.w),
        h: ph(full_h),
        radii: [r * scale as f32; 4],
        bevel: if maximized { 0.0 } else { t.window.bevel as f32 * scale as f32 },
        refraction: if maximized { 0.0 } else { t.window.refraction * scale as f32 },
        light: if active { 56.0 } else { 34.0 },
        saturation: t.blur.saturation,
        tint,
        grain,
        grain_scale: k as f32 / scale as f32,
    };
    let rp = r as i32;
    let corner = if rp > 0 && full_h >= rp && size.w >= 2 * rp { ph(rp) } else { 0 };
    let req = crate::gpu_glass::Request {
        pane,
        levels: crate::gpu_glass::levels_for(t.blur.radius_window as f32 * scale as f32),
        corner,
        hold: crate::gpu_glass::HOLD_WINDOW,
    };
    let out = renderer.gpu_glass(scene, phys, scale, window.user_data(), &req)?;

    // Chrom ohne Glasgrund: hängt nur von Titel, Zustand und Größe ab
    let tkey = TitlebarKey {
        width: size.w,
        title: window_title(window),
        active,
        hover: None,
        maximized,
        pinned: WindowData::get(window).pinned.get(),
        backdrop: 0,
        scale: k,
    };
    let chrome_cache = window.user_data().get_or_insert(GpuChrome::default);
    {
        let mut c = chrome_cache.0.borrow_mut();
        if c.as_ref().is_none_or(|(ck, _, _, _)| *ck != (tkey.clone(), size.h)) {
            let pw = size.w * k;
            let tpx = chrome::titlebar_overlay(&tkey);
            let (bpx, bh) = chrome::body_overlay(size.w, size.h, maximized, k);
            let tbuf = MemoryRenderBuffer::from_slice(&tpx, Fourcc::Argb8888, (pw, tb.size.h * k), k, Transform::Normal, None);
            let bbuf = MemoryRenderBuffer::from_slice(&bpx, Fourcc::Argb8888, (pw, bh * k), k, Transform::Normal, None);
            *c = Some(((tkey, size.h), tbuf, bbuf, bh));
        }
    }
    let c = chrome_cache.0.borrow();
    let (_, tbuf, bbuf, bh) = c.as_ref()?;

    let (rim, buttons) = rim_and_buttons(renderer, window, pos, size, full_h, maximized, active, k, scale);
    let mut above: Vec<NoctaElement<R>> = rim.into_iter().map(NoctaElement::Memory).collect();
    if let Some((l, rr)) = &out.corners {
        let lsz = Size::from((rp, rp));
        above.push(NoctaElement::Texture(texture_element(renderer, l, (pos.x, pos.y + full_h - rp).into(), lsz, scale)));
        above.push(NoctaElement::Texture(texture_element(renderer, rr, (pos.x + size.w - rp, pos.y + full_h - rp).into(), lsz, scale)));
    }
    above.extend(buttons.into_iter().map(NoctaElement::Memory));
    above.extend(element(renderer, pos, tbuf, scale, "Titelleiste").map(NoctaElement::Memory));
    // Glas-Tabs: liegt direkt über dem Fensterinhalt
    if !browser.is_empty() {
        let at = content_loc - output_loc;
        use smithay::backend::renderer::element::Element;
        let at_px: Point<i32, smithay::utils::Physical> = at.to_physical_precise_round(scale);
        let list = browser.iter().map(|e| Rectangle::new(e.geometry(scale.into()).loc - at_px, e.geometry(scale.into()).size));
        let list = list.filter(|r| is_suggestions(*r, scale)).max_by_key(|r| r.size.h);
        let s = browser_strip(at, size.w, size.h, tb.size.h, scale, &look, list);
        if let Some(tex) = renderer.gpu_strip(browser, scale, window.user_data(), &s, &out.pane) {
            let rows = (s.area.size.h as f64 / scale).round() as i32;
            above.push(NoctaElement::Texture(texture_element(renderer, &tex, at, (size.w, rows).into(), scale)));
        }
    }
    let mut below: Vec<NoctaElement<R>> = element(renderer, content_loc - output_loc + Point::from((0, size.h - bh)), bbuf, scale, "Bauch")
        .into_iter()
        .map(NoctaElement::Memory)
        .collect();
    below.push(NoctaElement::Texture(pane_element(renderer, &out.pane, pos, (size.w, full_h).into(), scale, r)));
    Some((above, below))
}

/// Schwebende Glas-Pille des Compositors; ohne GPU-Glas eine undurchsichtige Fläche.
pub fn pill_elements<R>(
    renderer: &mut R,
    owner: &smithay::utils::user_data::UserDataMap,
    loc: Point<i32, Logical>,
    size: Size<i32, Logical>,
    scale: f64,
    scene: &[crate::render::NoctaElement<R>],
    phys: (i32, i32),
) -> Vec<crate::render::NoctaElement<R>>
where
    R: crate::render::SceneCapture,
    R::TextureId: Send + Clone + 'static,
{
    use crate::render::NoctaElement;
    if let Some(v) = owned_glass_elements(renderer, owner, loc, size, scale, scene, phys) {
        return v;
    }
    type Solid = RefCell<Option<((i32, i32, i32), MemoryRenderBuffer, Point<i32, Logical>)>>;
    let k = raster_scale(scale);
    let mut solid = owner.get_or_insert(Solid::default).borrow_mut();
    if solid.as_ref().is_none_or(|(key, ..)| *key != (size.w, size.h, k)) {
        let f = chrome::solid_pill(size.w, size.h, k);
        let buf = MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
        *solid = Some(((size.w, size.h, k), buf, f.offset.into()));
    }
    let Some((_, buf, off)) = solid.as_ref() else { return Vec::new() };
    element(renderer, loc + *off, buf, scale, "Pille").map(NoctaElement::Memory).into_iter().collect()
}

/// Glaskörper, Lichtkante und Schatten an einer Stelle; `owner` hält die Zwischenspeicher.
pub fn owned_glass_elements<R>(
    renderer: &mut R,
    owner: &smithay::utils::user_data::UserDataMap,
    loc: Point<i32, Logical>,
    size: Size<i32, Logical>,
    scale: f64,
    scene: &[crate::render::NoctaElement<R>],
    phys: (i32, i32),
) -> Option<Vec<crate::render::NoctaElement<R>>>
where
    R: crate::render::SceneCapture,
    R::TextureId: Send + Clone + 'static,
{
    use crate::render::NoctaElement;
    if size.w <= 0 || size.h <= 0 {
        return Some(Vec::new());
    }
    let t = tokens();
    let radius = glass_radius().min(size.h as f32 / 2.0).min(size.w as f32 / 2.0);
    let k = raster_scale(scale);
    let ph = |v: i32| (v as f64 * scale).round() as i32;
    let s = scale as f32;
    let pane = crate::gpu_glass::Pane {
        x: ph(loc.x),
        y: ph(loc.y),
        w: ph(size.w),
        h: ph(size.h),
        radii: [radius * s; 4],
        bevel: (t.window.bevel as f32).min(size.h as f32 / 2.0) * s,
        refraction: t.window.refraction.min(size.h as f32 / 4.0) * s,
        light: 40.0,
        saturation: t.blur.saturation,
        tint: chrome::glass_tint_rgba(),
        grain: nocta_design::look::look().window_grain(),
        grain_scale: k as f32 / s,
    };
    let req = crate::gpu_glass::Request {
        pane,
        levels: crate::gpu_glass::levels_for((t.blur.radius_panel / 2) as f32 * s),
        corner: 0,
        hold: crate::gpu_glass::HOLD_SHELL,
    };
    let out = renderer.gpu_glass(scene, phys, scale, owner, &req)?;

    owner.insert_if_missing(|| RefCell::new(LayerGlass::default()));
    let cell = owner.get::<RefCell<LayerGlass>>().unwrap();
    let mut c = cell.borrow_mut();
    struct LayerShadow<T>(RefCell<Option<Shadow<T>>>);
    let shadow = owner.get_or_insert(|| LayerShadow::<R::TextureId>(RefCell::new(None)));
    // Überzug und Schatten hängen nur von Größe und Skalierung ab (Schlüssel ohne Szene)
    let ckey = (size.w, size.h * 8 + k, u64::MAX);
    if c.key != Some(ckey) {
        let px = chrome::panel_overlay(size.w, size.h, radius, k);
        c.glass = Some(MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, (size.w * k, size.h * k), k, Transform::Normal, None));
        let sh = Shadow::new(
            renderer,
            chrome::panel_shadow_stretch(size.w, size.h, radius, k),
            || chrome::panel_shadow(size.w, size.h, radius, k),
            k,
        );
        *shadow.0.borrow_mut() = Some(sh);
        c.key = Some(ckey);
    }
    let mut v: Vec<NoctaElement<R>> = Vec::new();
    if let Some(g) = &c.glass {
        v.extend(element(renderer, loc, g, scale, "Shell-Glas").map(NoctaElement::Memory));
    }
    v.push(NoctaElement::Texture(pane_element(renderer, &out.pane, loc, size, scale, radius)));
    if let Some(s) = shadow.0.borrow().as_ref() {
        v.extend(s.element(renderer, loc, scale, "Shell-Schatten"));
    }
    Some(v)
}
