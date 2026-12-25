//! Einblendung nach Medientasten (D-048): Lautstärke, Mikrofon, Helligkeit.
//!
//! `nocta-ctl media …` führt die Taste aus und meldet das Ergebnis per IPC `osd`. Die Kachel
//! liegt unten mittig über dem Dock, blendet schnell ein und nach 1,2 s weich aus. Ein weiterer
//! Tastendruck aktualisiert nur den Balken und verlängert die Anzeige.

use crate::outputs::empty_buffer;
use crate::render::NoctaElement;
use crate::state::Nocta;
use nocta_i18n::tr;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::ImportMem;
use smithay::output::Output;
use smithay::utils::Transform;
use std::time::{Duration, Instant};

/// So lange bleibt die Einblendung nach dem letzten Tastendruck stehen.
const HOLD: Duration = Duration::from_millis(1200);

pub struct Osd {
    pub kind: String,
    pub level: Option<f32>,
    pub muted: bool,
    pub max: f32,
    /// Erstes Einblenden (für das Hereinkommen)
    pub since: Instant,
    /// Letzte Aktualisierung (Haltezeit läuft ab hier)
    pub updated: Instant,
    cache: std::cell::RefCell<(String, i32, MemoryRenderBuffer, (i32, i32))>,
}

fn label(kind: &str) -> &'static str {
    match kind {
        "mic" => tr("Mikrofon"),
        "brightness" => tr("Helligkeit"),
        _ => tr("Lautstärke"),
    }
}

impl Nocta {
    /// IPC `osd`: zeigen bzw. aktualisieren (läuft eine Einblendung derselben Art, kein neues Einblenden).
    pub fn show_osd(&mut self, kind: &str, level: Option<f32>, muted: bool, max: f32) {
        let now = Instant::now();
        match self.osd.as_mut() {
            Some(o) if o.kind == kind && now.duration_since(o.updated) < HOLD => {
                o.level = level;
                o.muted = muted;
                o.max = max;
                o.updated = now;
            }
            _ => {
                self.osd = Some(Osd {
                    kind: kind.to_string(),
                    level,
                    muted,
                    max,
                    since: now,
                    updated: now,
                    cache: std::cell::RefCell::new((String::new(), 0, empty_buffer(), (0, 0))),
                })
            }
        }
        self.needs_redraw = true;
    }
}

/// (Deckkraft, Versatz nach unten in px) zum Zeitpunkt `now`; None = vorbei.
fn appearance(o: &Osd, now: Instant) -> Option<(f32, f64)> {
    let m = &nocta_design::tokens().motion;
    let slow = nocta_design::motion::slowdown();
    let fast = m.fast as f32 / 1000.0 * slow;
    let close = m.close as f32 / 1000.0 * slow;
    let since_in = now.duration_since(o.since).as_secs_f32();
    let since_upd = now.duration_since(o.updated);
    if since_upd < HOLD {
        let p = (since_in / fast).min(1.0);
        let e = nocta_design::motion::ease(m.ease_out, p);
        return Some((e, (1.0 - e as f64) * 12.0));
    }
    let p = (since_upd - HOLD).as_secs_f32() / close;
    if p >= 1.0 {
        return None;
    }
    let e = nocta_design::motion::ease(m.ease_accelerate, p);
    Some((1.0 - e, e as f64 * 8.0))
}

/// Läuft eine Ein- oder Ausblendung (oder steht sie)? Räumt eine abgelaufene weg.
pub fn animating(state: &mut Nocta) -> bool {
    let Some(o) = &state.osd else { return false };
    if appearance(o, Instant::now()).is_none() {
        state.osd = None;
        return true; // ein letztes Bild ohne Einblendung
    }
    true
}

pub fn elements<R>(renderer: &mut R, state: &Nocta, output: &Output) -> Vec<NoctaElement<R>>
where
    R: ImportMem,
    R::TextureId: Clone + Send + 'static,
{
    let Some(o) = &state.osd else { return Vec::new() };
    let target = state.space.output_under(state.pointer_location).next().cloned().or_else(|| state.primary_output());
    if target.as_ref() != Some(output) {
        return Vec::new();
    }
    let Some((alpha, dy)) = appearance(o, Instant::now()) else { return Vec::new() };
    let (Some(geo), Some(area)) = (state.space.output_geometry(output), state.usable_area(output)) else { return Vec::new() };
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let key = format!("{}|{:?}|{}|{}", o.kind, o.level.map(|l| (l * 100.0).round() as i32), o.muted, o.max);
    let mut cache = o.cache.borrow_mut();
    if cache.0 != key || cache.1 != k {
        let f = crate::chrome::osd(&o.kind, label(&o.kind), o.level, if o.kind == "volume" { o.max } else { 1.0 }, o.muted, k);
        cache.2 = MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
        cache.0 = key;
        cache.1 = k;
        cache.3 = f.offset;
    }
    let (w, h) = crate::chrome::OSD_SIZE;
    let (ox, oy) = cache.3;
    // Unten mittig im nutzbaren Bereich (über dem Dock), mit etwas Abstand
    let x = (area.loc.x - geo.loc.x + (area.size.w - w) / 2 + ox) as f64;
    let y = (area.loc.y - geo.loc.y + area.size.h - h - 32 + oy) as f64 + dy;
    MemoryRenderBufferRenderElement::from_buffer(renderer, (x * scale, y * scale), &cache.2, Some(alpha), None, None, Kind::Unspecified)
        .ok()
        .map(NoctaElement::Memory)
        .into_iter()
        .collect()
}
