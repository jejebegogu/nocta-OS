//! Glas auf der GPU (GLES): Szene hinter einem Fenster oder einer Shell-Fläche als Textur,
//! Weichzeichnen per Dual-Kawase (halbe Auflösung je Stufe), dann ein Durchgang für die Scheibe:
//! Lichtbrechung an der gewölbten Kante, Sättigung, Licht von oben links, Tönung und Körnung,
//! ausgeschnitten als abgerundetes Rechteck. Dasselbe Ergebnis wie glass.rs + chrome.rs auf der
//! CPU (dort: `frost`, `refract`, `fill_backdrop`, `glass_fill`, `grain`), aber ohne die Szene
//! auszulesen (KI-COMP-005). Nur der GLES-Renderer nutzt das; Pixman bleibt beim CPU-Weg.

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType};
use smithay::backend::renderer::{Bind, Frame, Offscreen, Renderer};
use smithay::utils::{Buffer as BufferCoord, Rectangle, Size, Transform};

/// Gemeinsamer Kopf: smithay ersetzt `//_DEFINES_` und erwartet `tex`, `alpha`, `v_coords`.
const HEAD: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
"#;

/// Dual-Kawase abwärts: Mitte ×4 plus vier Diagonalen, /8. `hp`: halbe Quelltexel (UV).
const DOWN: &str = r#"
uniform vec2 hp;
void main() {
    vec2 uv = v_coords;
    vec4 s = texture2D(tex, uv) * 4.0;
    s += texture2D(tex, uv - hp);
    s += texture2D(tex, uv + hp);
    s += texture2D(tex, uv + vec2(hp.x, -hp.y));
    s += texture2D(tex, uv - vec2(hp.x, -hp.y));
    gl_FragColor = s / 8.0 * alpha;
}
"#;

/// Dual-Kawase aufwärts: acht Abgriffe, /12.
const UP: &str = r#"
uniform vec2 hp;
void main() {
    vec2 uv = v_coords;
    vec4 s = texture2D(tex, uv + vec2(-hp.x * 2.0, 0.0));
    s += texture2D(tex, uv + vec2(-hp.x, hp.y)) * 2.0;
    s += texture2D(tex, uv + vec2(0.0, hp.y * 2.0));
    s += texture2D(tex, uv + vec2(hp.x, hp.y)) * 2.0;
    s += texture2D(tex, uv + vec2(hp.x * 2.0, 0.0));
    s += texture2D(tex, uv + vec2(hp.x, -hp.y)) * 2.0;
    s += texture2D(tex, uv + vec2(0.0, -hp.y * 2.0));
    s += texture2D(tex, uv + vec2(-hp.x, -hp.y)) * 2.0;
    gl_FragColor = s / 12.0 * alpha;
}
"#;

/// Scheibe bzw. Ecken-Flicken. `uv0`/`uvd`: UV-Ursprung und -Ausdehnung des Rechtecks in der
/// Quelltextur, `size`: Rechteck in Pixeln (Szene), `radii`: oben links, oben rechts, unten
/// rechts, unten links. `mode` 0 = Scheibe (innen deckend), 1 = Ecken-Flicken (außen deckend,
/// Szene scharf, ohne Tönung). `glass`: Kantenbreite, Brechung (px), Licht (8-Bit-Stufen),
/// Sättigung. `tintc`: Tönung (RGB, Deckkraft). `grain`: Körnung (8-Bit-Stufen), Pixelmaß.
const GLASS: &str = r#"
uniform vec2 uv0;
uniform vec2 uvd;
uniform vec2 size;
uniform vec4 radii;
uniform vec4 glass;
uniform vec4 tintc;
uniform vec2 grain;
uniform float mode;

// Abstand zur Kante (innen positiv) und Normale nach außen, wie glass::rounded_edge
vec3 edge(vec2 p) {
    vec2 c = size * 0.5;
    vec2 d = p - c;
    float r = d.x < 0.0 ? (d.y < 0.0 ? radii.x : radii.w) : (d.y < 0.0 ? radii.y : radii.z);
    vec2 q = abs(d) - (c - vec2(r));
    vec2 sg = vec2(d.x < 0.0 ? -1.0 : 1.0, d.y < 0.0 ? -1.0 : 1.0);
    if (q.x > 0.0 && q.y > 0.0) {
        float l = max(length(q), 1e-4);
        return vec3(r - l, q.x / l * sg.x, q.y / l * sg.y);
    } else if (q.x > q.y) {
        return vec3(r - q.x, sg.x, 0.0);
    }
    return vec3(r - q.y, 0.0, sg.y);
}

float hash(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

void main() {
    vec2 p = (v_coords - uv0) / uvd * size;
    vec3 e = edge(p);
    float inside = clamp(e.x + 0.5, 0.0, 1.0);
    if (mode > 0.5) {
        float a = 1.0 - inside;
        gl_FragColor = vec4(texture2D(tex, v_coords).rgb, 1.0) * a * alpha;
        return;
    }
    float bevel = glass.x;
    float t = 0.0;
    if (bevel > 0.0 && e.x < bevel) {
        t = clamp(1.0 - max(e.x, 0.0) / bevel, 0.0, 1.0);
    }
    float disp = glass.y * t * t;
    vec2 uv = uv0 + (p + e.yz * disp) / size * uvd;
    vec3 col = texture2D(tex, uv).rgb;
    float l = dot(col, vec3(0.2126, 0.7152, 0.0722));
    col = vec3(l) + (col - vec3(l)) * glass.w;
    // Helles dahinter dämpfen, damit die helle Schrift lesbar bleibt (Werte wie glass::calm)
    if (l > 0.48) {
        col *= (0.48 + 0.05 * (1.0 - exp((0.48 - l) / 0.05))) / l;
    }
    float facing = dot(e.yz, vec2(-0.70710678, -0.70710678));
    float shade = glass.z * pow(t, 1.5) * (facing > 0.0 ? facing : facing * 0.6);
    col = clamp(col + shade / 255.0, 0.0, 1.0);
    col = mix(col, tintc.rgb, tintc.a);
    vec2 px = floor(p * grain.y);
    col = clamp(col + (hash(px) - 0.5) * 2.0 * grain.x / 255.0, 0.0, 1.0);
    gl_FragColor = vec4(col, 1.0) * inside * alpha;
}
"#;

#[derive(Clone)]
pub struct Programs {
    down: GlesTexProgram,
    up: GlesTexProgram,
    glass: GlesTexProgram,
}

impl Programs {
    pub fn new(r: &mut GlesRenderer) -> Result<Self, String> {
        let hp = [UniformName::new("hp", UniformType::_2f)];
        let down = r.compile_custom_texture_shader(format!("{HEAD}{DOWN}"), &hp).map_err(|e| format!("Blur-Shader (ab): {e}"))?;
        let up = r.compile_custom_texture_shader(format!("{HEAD}{UP}"), &hp).map_err(|e| format!("Blur-Shader (auf): {e}"))?;
        let glass = r
            .compile_custom_texture_shader(
                format!("{HEAD}{GLASS}"),
                &[
                    UniformName::new("uv0", UniformType::_2f),
                    UniformName::new("uvd", UniformType::_2f),
                    UniformName::new("size", UniformType::_2f),
                    UniformName::new("radii", UniformType::_4f),
                    UniformName::new("glass", UniformType::_4f),
                    UniformName::new("tintc", UniformType::_4f),
                    UniformName::new("grain", UniformType::_2f),
                    UniformName::new("mode", UniformType::_1f),
                ],
            )
            .map_err(|e| format!("Glas-Shader: {e}"))?;
        Ok(Self { down, up, glass })
    }
}

thread_local! {
    /// Übersetzte Shader je Renderer (Kontext); ein GLES-Renderer je Thread
    static PROGRAMS: std::cell::RefCell<Option<(smithay::backend::renderer::ContextId<GlesTexture>, Programs)>> =
        const { std::cell::RefCell::new(None) };
}

/// Shader des Renderers (beim ersten Mal übersetzen). None, wenn sie nicht übersetzbar sind –
/// dann bleibt es beim CPU-Glas.
pub fn programs(r: &mut GlesRenderer) -> Option<Programs> {
    let ctx = r.context_id();
    if let Some(p) = PROGRAMS.with(|c| c.borrow().as_ref().filter(|(k, _)| *k == ctx).map(|(_, p)| p.clone())) {
        return Some(p);
    }
    match Programs::new(r) {
        Ok(p) => {
            PROGRAMS.with(|c| *c.borrow_mut() = Some((ctx, p.clone())));
            Some(p)
        }
        Err(e) => {
            tracing::warn!("GPU-Glas nicht verfügbar, CPU-Glas: {e}");
            None
        }
    }
}

/// Was ein Glas-Element von der GPU braucht
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Request {
    pub pane: Pane,
    /// Blur-Stufen (`levels_for`)
    pub levels: u32,
    /// Kantenlänge der Ecken-Flicken unten (Szenenpixel), 0 = keine
    pub corner: i32,
}

/// Fertige Texturen samt stabiler Element-Ids (neu nur, wenn sich der Inhalt ändert)
#[derive(Clone)]
pub struct Output<T> {
    pub pane: (T, smithay::backend::renderer::element::Id),
    pub corners: Option<((T, smithay::backend::renderer::element::Id), (T, smithay::backend::renderer::element::Id))>,
}

type CornerTex<T> = Option<((T, smithay::backend::renderer::element::Id), (T, smithay::backend::renderer::element::Id))>;

/// Zwischenspeicher getrennt nach Bildschirm (Hash des Namens): Ein Fenster über zwei
/// Bildschirmen hat auf jedem ein anderes Glas.
pub struct PerOutput<C>(std::cell::RefCell<Vec<(u64, std::rc::Rc<std::cell::RefCell<C>>)>>);

impl<C> Default for PerOutput<C> {
    fn default() -> Self {
        Self(std::cell::RefCell::new(Vec::new()))
    }
}

impl<C: Default> PerOutput<C> {
    pub fn of(&self, output: u64) -> std::rc::Rc<std::cell::RefCell<C>> {
        let mut v = self.0.borrow_mut();
        if let Some((_, c)) = v.iter().find(|(o, _)| *o == output) {
            return c.clone();
        }
        let c = std::rc::Rc::new(std::cell::RefCell::new(C::default()));
        v.push((output, c.clone()));
        c
    }

    pub fn forget(&self, output: u64) {
        self.0.borrow_mut().retain(|(o, _)| *o != output);
    }
}

/// Zwischenspeicher je Fenster bzw. Shell-Fläche (in deren user_data)
pub struct Cache<T> {
    scene: Option<(u64, T)>,
    blurred: Option<((u64, u32), T, (i32, i32))>,
    out: Option<((u64, Request), (T, smithay::backend::renderer::element::Id), CornerTex<T>)>,
}

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self { scene: None, blurred: None, out: None }
    }
}

/// GPU-Glas für eine Szene (Schlüssel `key`, aus render::scene_key) erzeugen bzw. aus dem Cache.
/// `draw_scene` zeichnet die Szene in eine Textur, falls sie neu ist.
pub fn run(
    r: &mut GlesRenderer,
    cache: &std::cell::RefCell<Cache<GlesTexture>>,
    key: u64,
    size: (i32, i32),
    req: &Request,
    draw_scene: impl FnOnce(&mut GlesRenderer) -> Option<GlesTexture>,
) -> Option<Output<GlesTexture>> {
    use smithay::backend::renderer::element::Id;
    let progs = programs(r)?;
    let mut c = cache.borrow_mut();
    if c.scene.as_ref().is_none_or(|(k, _)| *k != key) {
        let t = draw_scene(r)?;
        c.scene = Some((key, t));
        c.blurred = None;
    }
    let scene = c.scene.as_ref()?.1.clone();
    if c.blurred.as_ref().is_none_or(|(k, _, _)| *k != (key, req.levels)) {
        let (b, bs) = blur(r, &progs, &scene, size, req.levels)?;
        c.blurred = Some(((key, req.levels), b, bs));
    }
    let (_, b, bs) = c.blurred.clone()?;
    if c.out.as_ref().is_none_or(|(k, _, _)| *k != (key, *req)) {
        let g = pane(r, &progs, &b, bs, size, &req.pane)?;
        let corners = if req.corner > 0 {
            let l = corner(r, &progs, &scene, size, &req.pane, req.corner, false, false)?;
            let rr = corner(r, &progs, &scene, size, &req.pane, req.corner, true, false)?;
            Some(((l, Id::new()), (rr, Id::new())))
        } else {
            None
        };
        c.out = Some(((key, *req), (g, Id::new()), corners));
    }
    let (_, pane, corners) = c.out.clone()?;
    Some(Output { pane, corners })
}

/// Vier Ecken-Flicken: oben links, oben rechts, unten links, unten rechts
pub type Corners<T> = [(T, smithay::backend::renderer::element::Id); 4];

/// Zwischenspeicher der Ecken je Fenster ohne Nocta-Rahmen
pub struct CornerCache<T> {
    scene: Option<(u64, T)>,
    out: Option<((u64, Pane, i32), Corners<T>)>,
}

impl<T> Default for CornerCache<T> {
    fn default() -> Self {
        Self { scene: None, out: None }
    }
}

/// Runde Ecken für Fenster ohne Nocta-Rahmen: Flicken aus der scharfen Szene dahinter, ohne Blur
/// und ohne die Szene auszulesen.
pub fn run_corners(
    r: &mut GlesRenderer,
    cache: &std::cell::RefCell<CornerCache<GlesTexture>>,
    key: u64,
    size: (i32, i32),
    pane: &Pane,
    rp: i32,
    draw_scene: impl FnOnce(&mut GlesRenderer) -> Option<GlesTexture>,
) -> Option<Corners<GlesTexture>> {
    use smithay::backend::renderer::element::Id;
    let progs = programs(r)?;
    let mut c = cache.borrow_mut();
    if c.scene.as_ref().is_none_or(|(k, _)| *k != key) {
        c.scene = Some((key, draw_scene(r)?));
    }
    let scene = c.scene.as_ref()?.1.clone();
    if c.out.as_ref().is_none_or(|(k, _)| *k != (key, *pane, rp)) {
        let mut mk = |right, top| Some((corner(r, &progs, &scene, size, pane, rp, right, top)?, Id::new()));
        let four = [mk(false, true)?, mk(true, true)?, mk(false, false)?, mk(true, false)?];
        c.out = Some(((key, *pane, rp), four));
    }
    c.out.as_ref().map(|(_, o)| o.clone())
}

/// Eine Textur im Vorrat; frei, sobald sie niemand sonst mehr hält
struct Pooled {
    context: smithay::backend::renderer::ContextId<GlesTexture>,
    size: (i32, i32),
    texture: GlesTexture,
    used: std::time::Instant,
}

/// So lange bleibt eine freie Textur im Vorrat
const POOL_KEEP: std::time::Duration = std::time::Duration::from_secs(3);

thread_local! {
    static POOL: std::cell::RefCell<Vec<Pooled>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Textur zum Hineinzeichnen, wenn möglich eine schon benutzte (Inhalt beliebig). Glas braucht je
/// Durchgang rund elf davon; Grafikspeicher dafür jedes Mal neu anzufordern dauert, wenn ein Spiel
/// ihn füllt.
pub fn texture(r: &mut GlesRenderer, size: (i32, i32)) -> Option<GlesTexture> {
    let context = r.context_id();
    let now = std::time::Instant::now();
    let free = POOL.with(|p| {
        let mut p = p.borrow_mut();
        let t =
            p.iter_mut().filter(|t| t.size == size && t.context == context).find_map(|t| t.texture.is_unique_reference().then_some(t))?;
        t.used = now;
        Some(t.texture.clone())
    });
    if free.is_some() {
        return free;
    }
    let texture: GlesTexture = r.create_buffer(Fourcc::Abgr8888, Size::from(size)).ok()?;
    POOL.with(|p| p.borrow_mut().push(Pooled { context, size, texture: texture.clone(), used: now }));
    Some(texture)
}

/// Länger nicht gebrauchte Texturen freigeben (einmal je Sekunde aus main.rs)
pub fn trim_pool() {
    POOL.with(|p| p.borrow_mut().retain_mut(|t| t.used.elapsed() < POOL_KEEP || !t.texture.is_unique_reference()));
}

/// Ein Durchgang: `src` (ganz) nach `dst` (ganz), mit Programm und Uniforms.
fn pass(
    r: &mut GlesRenderer,
    src: &GlesTexture,
    src_rect: Rectangle<f64, BufferCoord>,
    dst: &mut GlesTexture,
    dst_size: (i32, i32),
    prog: &GlesTexProgram,
    uniforms: &[Uniform<'_>],
) -> Option<()> {
    let mut fb = r.bind(dst).ok()?;
    let size = Size::from(dst_size);
    let mut frame = r.render(&mut fb, size, Transform::Normal).ok()?;
    let full = Rectangle::from_size(size);
    frame.clear([0.0; 4].into(), &[full]).ok()?;
    frame.render_texture_from_to(src, src_rect, full, &[full], &[], Transform::Normal, 1.0, Some(prog), uniforms).ok()?;
    let _ = frame.finish().ok()?;
    Some(())
}

/// Weichgezeichnete Szene: `levels` Stufen abwärts (je halbe Größe), dann bis Stufe 1 aufwärts.
/// Liefert Textur und Größe (halbe Szenengröße).
pub fn blur(r: &mut GlesRenderer, p: &Programs, scene: &GlesTexture, size: (i32, i32), levels: u32) -> Option<(GlesTexture, (i32, i32))> {
    let levels = levels.clamp(1, 6);
    let mut sizes = vec![size];
    for i in 1..=levels {
        let (w, h) = sizes[i as usize - 1];
        sizes.push(((w / 2).max(1), (h / 2).max(1)));
    }
    let mut texs: Vec<GlesTexture> = Vec::new();
    // abwärts
    let mut src = scene.clone();
    for i in 1..=levels as usize {
        let (sw, sh) = sizes[i - 1];
        let mut dst = texture(r, sizes[i])?;
        let hp = Uniform::new("hp", (0.5 / sw as f32, 0.5 / sh as f32));
        pass(r, &src, Rectangle::from_size((sw as f64, sh as f64).into()), &mut dst, sizes[i], &p.down, &[hp])?;
        texs.push(dst.clone());
        src = dst;
    }
    // aufwärts bis Stufe 1
    for i in (1..levels as usize).rev() {
        let (sw, sh) = sizes[i + 1];
        let mut dst = texture(r, sizes[i])?;
        let hp = Uniform::new("hp", (0.5 / sw as f32, 0.5 / sh as f32));
        pass(r, &src, Rectangle::from_size((sw as f64, sh as f64).into()), &mut dst, sizes[i], &p.up, &[hp])?;
        src = dst;
    }
    Some((src, sizes[1]))
}

/// Stufenzahl für einen Blur-Radius (Szenenpixel, wie glass::frost). frost wirkt mit drei
/// Boxdurchgängen auf Viertelgröße etwa wie ein Gauß mit σ ≈ radius; Dual-Kawase mit n Stufen
/// grob wie σ ≈ 1,2 · 2^n. Abgeglichen im Test `pane_matches_cpu_glass` (radius 40 → 5 Stufen).
pub fn levels_for(radius: f32) -> u32 {
    (radius.max(1.0) / 1.2).log2().round().clamp(1.0, 6.0) as u32
}

/// Bildschirmausschnitt, den eine Scheibe braucht: sie selbst plus Reichweite von Blur und
/// Brechung. Auf dem Raster der gröbsten Blur-Stufe, damit das Ergebnis dem ganzen Bildschirm
/// gleicht; nur am Bildschirmrand krumm.
pub fn region(pane: &Pane, levels: u32, size: (i32, i32)) -> Rectangle<i32, smithay::utils::Physical> {
    let grid = 1 << levels;
    let m = if levels == 0 { 0 } else { 4 * grid + pane.refraction.ceil() as i32 + 1 };
    let axis = |at: i32, len: i32, full: i32| {
        let a = ((at - m).max(0) / grid * grid).min(full - 1);
        let b = ((at + len + m + grid - 1).div_euclid(grid) * grid).clamp(a + 1, full);
        (a, b - a)
    };
    let (x, w) = axis(pane.x, pane.w, size.0);
    let (y, h) = axis(pane.y, pane.h, size.1);
    Rectangle::new((x, y).into(), (w, h).into())
}

/// Parameter einer Scheibe (Szenenpixel)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pane {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// oben links, oben rechts, unten rechts, unten links
    pub radii: [f32; 4],
    pub bevel: f32,
    pub refraction: f32,
    pub light: f32,
    pub saturation: f32,
    /// Tönung: RGB (0..1) und Deckkraft
    pub tint: [f32; 4],
    pub grain: f32,
    /// Rasterpixel je Szenenpixel (für die Körnung)
    pub grain_scale: f32,
}

fn uniforms(pane: &Pane, uv0: (f32, f32), uvd: (f32, f32), mode: f32) -> Vec<Uniform<'static>> {
    vec![
        Uniform::new("uv0", uv0),
        Uniform::new("uvd", uvd),
        Uniform::new("size", (pane.w as f32, pane.h as f32)),
        Uniform::new("radii", (pane.radii[0], pane.radii[1], pane.radii[2], pane.radii[3])),
        Uniform::new("glass", (pane.bevel, pane.refraction, pane.light, pane.saturation)),
        Uniform::new("tintc", (pane.tint[0], pane.tint[1], pane.tint[2], pane.tint[3])),
        Uniform::new("grain", (pane.grain, pane.grain_scale)),
        Uniform::new("mode", mode),
    ]
}

/// Scheibe rendern: liefert eine Textur der Größe w×h (vormultipliziert, außerhalb der
/// Rundung durchsichtig). `blurred`: aus `blur`, `bsize` dessen Größe, `scene_size` Szenengröße.
pub fn pane(
    r: &mut GlesRenderer,
    p: &Programs,
    blurred: &GlesTexture,
    bsize: (i32, i32),
    scene_size: (i32, i32),
    pane: &Pane,
) -> Option<GlesTexture> {
    let (w, h) = (pane.w.max(1), pane.h.max(1));
    // Rechteck der Scheibe in Koordinaten der weichgezeichneten Textur
    let (fx, fy) = (bsize.0 as f64 / scene_size.0 as f64, bsize.1 as f64 / scene_size.1 as f64);
    let src = Rectangle::new((pane.x as f64 * fx, pane.y as f64 * fy).into(), (w as f64 * fx, h as f64 * fy).into());
    let uv0 = ((src.loc.x / bsize.0 as f64) as f32, (src.loc.y / bsize.1 as f64) as f32);
    let uvd = ((src.size.w / bsize.0 as f64) as f32, (src.size.h / bsize.1 as f64) as f32);
    let mut dst = texture(r, (w, h))?;
    pass(r, blurred, src, &mut dst, (w, h), &p.glass, &uniforms(pane, uv0, uvd, 0.0))?;
    Some(dst)
}

/// Ecken-Flicken (rp×rp) aus der scharfen Szene: außerhalb der Rundung deckend, innen
/// durchsichtig – wie chrome::corner_patch. `pane`: ganze Scheibe (für die Form), `right`: rechte
/// Ecke, sonst linke; `top`: obere statt untere.
#[allow(clippy::too_many_arguments)]
pub fn corner(
    r: &mut GlesRenderer,
    p: &Programs,
    scene: &GlesTexture,
    scene_size: (i32, i32),
    pane: &Pane,
    rp: i32,
    right: bool,
    top: bool,
) -> Option<GlesTexture> {
    let rp = rp.max(1);
    let x = if right { pane.x + pane.w - rp } else { pane.x };
    let y = if top { pane.y } else { pane.y + pane.h - rp };
    let src = Rectangle::new((x as f64, y as f64).into(), (rp as f64, rp as f64).into());
    // UV so wählen, dass p (in Scheibenpixeln) zur ganzen Scheibe passt
    let (sw, sh) = (scene_size.0 as f32, scene_size.1 as f32);
    let uvd = (pane.w as f32 / sw, pane.h as f32 / sh);
    let uv0 = (pane.x as f32 / sw, pane.y as f32 / sh);
    let mut dst = texture(r, (rp, rp))?;
    pass(r, scene, src, &mut dst, (rp, rp), &p.glass, &uniforms(pane, uv0, uvd, 1.0))?;
    Some(dst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{gles_read, gles_scene_texture, NoctaElement};
    use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
    use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
    use smithay::backend::renderer::element::Kind;

    fn renderer() -> Option<GlesRenderer> {
        let dev = EGLDevice::enumerate().ok().and_then(|mut it| it.find(|d| d.is_software()))?;
        // SAFETY: Display, Kontext und Renderer leben nur im jeweiligen Test und Thread.
        let display = unsafe { EGLDisplay::new(dev) }.ok()?;
        let ctx = EGLContext::new(&display).ok()?;
        // SAFETY: siehe oben
        unsafe { GlesRenderer::new(ctx) }.ok()
    }

    /// Szene (ARGB8888) als Textur
    fn scene(r: &mut GlesRenderer, px: &[u8], size: (i32, i32)) -> GlesTexture {
        let buf = MemoryRenderBuffer::from_slice(px, Fourcc::Argb8888, size, 1, Transform::Normal, None);
        let e = MemoryRenderBufferRenderElement::from_buffer(r, (0.0, 0.0), &buf, None, None, None, Kind::Unspecified).unwrap();
        gles_scene_texture(r, &[NoctaElement::Memory(e)], size, 1.0, [0.0, 0.0, 0.0, 1.0]).expect("Szene")
    }

    fn plain(x: i32, y: i32, w: i32, h: i32) -> Pane {
        Pane {
            x,
            y,
            w,
            h,
            radii: [0.0; 4],
            bevel: 0.0,
            refraction: 0.0,
            light: 0.0,
            saturation: 1.0,
            tint: [0.0; 4],
            grain: 0.0,
            grain_scale: 1.0,
        }
    }

    /// Skalierung über 100 %: Das Element zeigt die ganze Textur, nicht nur ihre obere linke Ecke
    #[test]
    fn texture_element_uses_whole_texture_when_scaled() {
        use smithay::backend::renderer::element::{Element, Id};
        let Some(mut r) = renderer() else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        let tex = (scene(&mut r, &[255; 150 * 90 * 4], (150, 90)), Id::new());
        let e = crate::decorations::texture_element(&r, &tex, (10, 20).into(), (100, 60).into(), 1.5);
        assert_eq!(e.src(), Rectangle::from_size((150.0, 90.0).into()));
        assert_eq!(e.geometry(1.5.into()), Rectangle::new((15, 30).into(), (150, 90).into()));
    }

    /// Auf der GPU gestreckter Schatten = auf der CPU gestreckter, auch bei doppeltem Raster
    /// (Skalierung über 100 %)
    #[test]
    fn composed_shadow_matches_cpu() {
        use crate::render::SceneCapture;
        let Some(mut r) = renderer() else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        for scale in [1, 2] {
            for active in [true, false] {
                let key = crate::chrome::FrameKey { width: 700, height: 532, active, maximized: false, scale };
                let st = crate::chrome::frame_stretch(&key).unwrap();
                let mut tex = r.compose(&st).expect("Schatten");
                let gpu = gles_read(&mut r, &mut tex, st.size, true).unwrap();
                let cpu = st.expand();
                let (at, worst) = gpu.iter().zip(&cpu).map(|(a, b)| a.abs_diff(*b)).enumerate().max_by_key(|(_, d)| *d).unwrap();
                let px = at as i32 / 4;
                assert!(
                    worst <= 2,
                    "Skalierung {scale}: Abweichung {worst} bei {},{} von {:?}, Schnitt {:?}",
                    px % st.size.0,
                    px / st.size.0,
                    st.size,
                    st.cut
                );
            }
        }
    }

    /// Lage und Farbe bleiben erhalten: oben rot, unten blau, links grün in der Szene muss in der
    /// Scheibe genauso liegen (kein Spiegeln über Offscreen-Texturen hinweg)
    #[test]
    fn pane_keeps_orientation() {
        let Some(mut r) = renderer() else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        let (w, h) = (128, 128);
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                if x < 32 {
                    [0u8, 160, 0, 255] // dunkel genug, dass `glass::calm` nichts dämpft
                } else if y < 64 {
                    [0u8, 0, 255, 255]
                } else {
                    [255u8, 0, 0, 255]
                }
            })
            .collect();
        let t = scene(&mut r, &px, (w, h));
        let p = Programs::new(&mut r).expect("Shader");
        let (b, bs) = blur(&mut r, &p, &t, (w, h), 1).expect("Blur");
        let pn = plain(16, 0, 96, 128);
        let mut g = pane(&mut r, &p, &b, bs, (w, h), &pn).expect("Scheibe");
        let out = gles_read(&mut r, &mut g, (96, 128), true).unwrap();
        let at = |x: i32, y: i32| -> [u8; 4] { out[((y * 96 + x) * 4) as usize..((y * 96 + x) * 4 + 4) as usize].try_into().unwrap() };
        let top = at(60, 10);
        let bottom = at(60, 118);
        let left = at(2, 60);
        assert!(top[2] > 200 && top[0] < 40, "oben rot erwartet: {top:?}");
        assert!(bottom[0] > 200 && bottom[2] < 40, "unten blau erwartet: {bottom:?}");
        assert!(left[1] > 130 && left[0].max(left[2]) < 40, "links grün erwartet: {left:?}");
    }

    /// Ergebnis ähnelt dem CPU-Weg (glass::frost + glass::refract) auf einer weichen Szene
    #[test]
    fn pane_matches_cpu_glass() {
        let Some(mut r) = renderer() else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        let (w, h) = (320, 240);
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let b = (128.0 + 100.0 * (x / 23.0).sin()) as u8;
                let g = (128.0 + 100.0 * (y / 17.0).cos()) as u8;
                let rr = if (x as i32 / 40 + y as i32 / 40) % 2 == 0 { 230 } else { 30 };
                [b, g, rr, 255]
            })
            .collect();
        let radius = 40.0;
        let (sat, bevel, refr, light) = (1.4, 14.0, 9.0, 40.0);
        let (x, y, pw, ph) = (60, 40, 200, 150);
        // CPU wie decorations::glass_elements
        let sc = crate::glass::Scene { width: w, height: h, pixels: &px, f: 1.0, id: 0 };
        let m = refr as i32 + 1;
        let padded = crate::glass::frost(&sc, x - m, y - m, pw + 2 * m, ph + 2 * m, radius as i32, sat);
        let lens = crate::glass::Lens { radius: 16.0, bevel, refraction: refr, light };
        let cpu = crate::glass::refract(&padded, m, pw, ph, &lens);
        // GPU
        let t = scene(&mut r, &px, (w, h));
        let p = Programs::new(&mut r).expect("Shader");
        let (b, bs) = blur(&mut r, &p, &t, (w, h), levels_for(radius)).expect("Blur");
        let pn = Pane { radii: [16.0; 4], bevel, refraction: refr, light, saturation: sat, ..plain(x, y, pw, ph) };
        let mut g = pane(&mut r, &p, &b, bs, (w, h), &pn).expect("Scheibe");
        let gpu = gles_read(&mut r, &mut g, (pw, ph), true).unwrap();
        // Vergleich innerhalb der Rundung (Ecken ausgenommen)
        let (mut sum, mut n) = (0f64, 0f64);
        for yy in 20..ph - 20 {
            for xx in 20..pw - 20 {
                let i = ((yy * pw + xx) * 4) as usize;
                for k in 0..3 {
                    sum += (cpu[i + k] as f64 - gpu[i + k] as f64).abs();
                    n += 1.0;
                }
            }
        }
        let mean = sum / n;
        eprintln!("mittlere Abweichung CPU/GPU: {mean:.1} (Stufen {})", levels_for(radius));
        assert!(mean < 14.0, "GPU-Glas weicht zu stark vom CPU-Glas ab: {mean:.1}");
    }
}
