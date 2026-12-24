//! Duplizierter Bildschirm (projection.rs): zeigt die ganze Szene des Hauptbildschirms samt
//! Zeiger, mittig und ohne Verzerrung auf die eigene Auflösung skaliert, Rest schwarz.
//!
//! Unter GLES liegt die Szene in einer eigenen Textur, in die nur geänderte Stellen neu
//! gezeichnet werden. Einzeln skalierte Elemente bekämen an gebrochenen Faktoren Nähte.
//! Ausgänge duplizierter Bildschirme haben immer Skalierung 1: logisch = Gerätepixel.

use crate::render::{self, NoctaElement, SceneCapture};
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::texture::TextureRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::utils::DamageBag;
use smithay::backend::renderer::{Bind, Offscreen, Renderer};
use smithay::output::Output;
use smithay::utils::{Buffer, Logical, Rectangle, Size, Transform};

/// Größe eines Ausgangs in Gerätepixeln, wie man ihn ansieht (Drehung eingerechnet)
pub fn upright(output: &Output) -> Option<(i32, i32)> {
    let s = output.current_transform().transform_size(output.current_mode()?.size);
    Some((s.w, s.h))
}

/// Größtes Rechteck im Seitenverhältnis von `src`, mittig in `dst`
pub fn fit(src: (i32, i32), dst: (i32, i32)) -> Rectangle<i32, Logical> {
    let f = (dst.0 as f64 / src.0.max(1) as f64).min(dst.1 as f64 / src.1.max(1) as f64);
    let w = ((src.0 as f64 * f).round() as i32).clamp(1, dst.0.max(1));
    let h = ((src.1 as f64 * f).round() as i32).clamp(1, dst.1.max(1));
    Rectangle::new(((dst.0 - w) / 2, (dst.1 - h) / 2).into(), (w, h).into())
}

/// Alles, was `source` zeigt, samt Zeiger
pub fn source_elements<R>(renderer: &mut R, state: &Nocta, source: &Output, cursor: bool) -> Vec<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let scene = render::output_elements(renderer, state, source);
    let shot = crate::pointer_fx::backdrop_for(renderer, state, source, &scene);
    let bd = shot.as_ref().map(|(px, w, h)| crate::pointer_fx::Backdrop { pixels: px, width: *w, height: *h });
    let mut out = crate::pointer_fx::elements(renderer, state, source, cursor, bd.as_ref());
    out.extend(scene);
    out
}

/// Textur mit der Szene des Hauptbildschirms, bleibt von Bild zu Bild erhalten
pub struct MirrorTexture {
    size: (i32, i32),
    scale: f64,
    texture: GlesTexture,
    tracker: OutputDamageTracker,
    id: Id,
    damage: DamageBag<i32, Buffer>,
}

/// Szene (`size` Gerätepixel) auf einen Bildschirm der Größe `dst` bringen
pub fn gles_elements(
    renderer: &mut GlesRenderer,
    cache: &mut Option<MirrorTexture>,
    scene: &[NoctaElement<GlesRenderer>],
    size: (i32, i32),
    scale: f64,
    dst: (i32, i32),
) -> Option<NoctaElement<GlesRenderer>> {
    let fresh = cache.as_ref().is_none_or(|c| c.size != size || c.scale != scale);
    if fresh {
        *cache = Some(MirrorTexture {
            size,
            scale,
            texture: renderer.create_buffer(Fourcc::Abgr8888, size.into()).ok()?,
            tracker: OutputDamageTracker::new(size, scale, Transform::Normal),
            id: Id::new(),
            damage: DamageBag::default(),
        });
    }
    let c = cache.as_mut()?;
    let drawn = {
        let mut fb = renderer.bind(&mut c.texture).ok()?;
        let r = c.tracker.render_output(renderer, &mut fb, if fresh { 0 } else { 1 }, scene, render::clear_color());
        match r {
            Ok(r) => r.damage.cloned(),
            Err(e) => {
                tracing::warn!("Duplizierter Bildschirm: {e}");
                None
            }
        }
    };
    if let Some(d) = drawn.filter(|d| !d.is_empty()) {
        c.damage.add(d.into_iter().map(|r| Rectangle::new((r.loc.x, r.loc.y).into(), (r.size.w, r.size.h).into())));
    }
    let to = fit(size, dst);
    Some(NoctaElement::Texture(TextureRenderElement::from_texture_with_damage(
        c.id.clone(),
        renderer.context_id(),
        (to.loc.x as f64, to.loc.y as f64),
        c.texture.clone(),
        1,
        Transform::Normal,
        None,
        Some(Rectangle::from_size(Size::from((size.0 as f64, size.1 as f64)))),
        Some(to.size),
        None,
        c.damage.snapshot(),
        Kind::Unspecified,
    )))
}

/// Dasselbe über den Arbeitsspeicher (headless)
pub fn captured_element<R>(
    renderer: &mut R,
    scene: &[NoctaElement<R>],
    size: (i32, i32),
    scale: f64,
    dst: (i32, i32),
) -> Option<NoctaElement<R>>
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let px = renderer.capture_scene(scene, size, scale)?;
    let buf = MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, size, 1, Transform::Normal, None);
    let to = fit(size, dst);
    MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        (to.loc.x as f64, to.loc.y as f64),
        &buf,
        None,
        Some(Rectangle::from_size(Size::from((size.0 as f64, size.1 as f64)))),
        Some(to.size),
        Kind::Unspecified,
    )
    .ok()
    .map(NoctaElement::Memory)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};

    #[test]
    fn keeps_aspect_ratio_and_centers() {
        assert_eq!(fit((3440, 1440), (1920, 1080)), Rectangle::new((0, 138).into(), (1920, 804).into()));
        assert_eq!(fit((1920, 1080), (3840, 2160)), Rectangle::new((0, 0).into(), (3840, 2160).into()));
        assert_eq!(fit((1080, 1920), (1920, 1080)), Rectangle::new((656, 0).into(), (608, 1080).into()));
    }

    /// Derselbe Weg wie unter DRM: richtig herum, schwarzer Rand, und eine kleine Änderung kommt
    /// auch über das Schadensrechteck an der richtigen Stelle an.
    #[test]
    fn gles_mirror_is_upright_and_follows_partial_changes() {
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
        // SAFETY: wie oben
        let mut r = unsafe { GlesRenderer::new(ctx) }.expect("GLES");
        const RED: [u8; 4] = [0, 0, 255, 255];
        const BLUE: [u8; 4] = [255, 0, 0, 255];
        const GREEN: [u8; 4] = [0, 255, 0, 255];
        let solid = |w: i32, h: i32, c: [u8; 4]| {
            MemoryRenderBuffer::from_slice(&c.repeat((w * h) as usize), Fourcc::Argb8888, (w, h), 1, Transform::Normal, None)
        };
        // Quelle 80×40: oben rot, unten blau
        let (top, bottom, dot) = (solid(80, 20, RED), solid(80, 20, BLUE), solid(20, 10, GREEN));
        let mut cache = None;
        let mut target: GlesTexture = r.create_buffer(Fourcc::Abgr8888, (160, 120).into()).unwrap();
        let mut tracker = OutputDamageTracker::new((160, 120), 1.0, Transform::Normal);
        let mut show = |r: &mut GlesRenderer, with_dot: bool, age: usize| {
            let mut el = |b: &MemoryRenderBuffer, y: f64| {
                NoctaElement::Memory(
                    MemoryRenderBufferRenderElement::from_buffer(r, (0.0, y), b, None, None, None, Kind::Unspecified).unwrap(),
                )
            };
            let mut scene = Vec::new();
            if with_dot {
                scene.push(el(&dot, 0.0));
            }
            scene.push(el(&top, 0.0));
            scene.push(el(&bottom, 20.0));
            let e = gles_elements(r, &mut cache, &scene, (80, 40), 1.0, (160, 120)).unwrap();
            {
                let mut fb = r.bind(&mut target).unwrap();
                tracker.render_output(r, &mut fb, age, &[e], [0.0, 0.0, 0.0, 1.0]).unwrap();
            }
            render::gles_read(r, &mut target, (160, 120), false).unwrap()
        };
        let at = |px: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&px[(y * 160 + x) * 4..][..4]).unwrap();
        // 160×80 mittig in 160×120: 20 px Rand oben und unten
        let px = show(&mut r, false, 0);
        assert_eq!(at(&px, 80, 8), [0, 0, 0, 255], "Rand schwarz");
        assert_eq!((at(&px, 10, 30), at(&px, 10, 90)), (RED, BLUE));
        let px = show(&mut r, true, 1);
        assert_eq!((at(&px, 10, 30), at(&px, 100, 30), at(&px, 10, 90)), (GREEN, RED, BLUE), "Änderung oben links");
        let px = show(&mut r, false, 1);
        assert_eq!(at(&px, 10, 30), RED, "Änderung wieder weg");
    }
}
