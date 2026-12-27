//! Bild-in-Bild (D-056).
//!
//! Wird ein Fenster minimiert, in dem gerade ein Video läuft, bleibt es als kleines schwebendes
//! Live-Bild über allem stehen (unten rechts im nutzbaren Bereich). Erkennung ohne App-Hilfe:
//! Ein Fenster gilt als „Video“, wenn es in der Sekunde vor dem Minimieren mindestens
//! `VIDEO_FPS` Bilder geliefert hat. Musik-Apps zeichnen beim Abspielen kaum neu und lösen
//! daher nichts aus; Spiele und Animationen allerdings schon (KI-COMP-015).
//!
//! Gezeigt wird nur das Video, wenn Nocta seine Lage im Fenster kennt (video_area.rs, D-163), sonst das
//! ganze Fenster.
//!
//! Bedienung: Ziehen verschiebt, Ziehen an einer Ecke ändert die Größe (Seitenverhältnis bleibt),
//! beim Zeigen erscheinen Knöpfe: zurück zum Fenster (oben links), schließen (oben rechts),
//! Wiedergabe/Pause (Mitte, über MPRIS: `nocta-ctl media play-pause`). Abschaltbar in den
//! Einstellungen (Datei `~/.config/nocta/pip` mit `off`).

use crate::render::{NoctaElement, SceneCapture, WinElement};
use crate::state::Nocta;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::{CropRenderElement, RescaleRenderElement};
use smithay::backend::renderer::element::{AsRenderElements, Kind};
use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{IsAlive, Logical, Physical, Point, Rectangle, Scale, Size, Transform};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Ab so vielen Bildern pro Sekunde gilt ein Fenster als Video.
pub const VIDEO_FPS: usize = 15;
/// Standardbreite und Grenzen (logisch).
const DEFAULT_W: f64 = 384.0;
const MIN_W: f64 = 200.0;
const MARGIN: f64 = 24.0;
/// Greifbereich an den Ecken zum Größe-Ändern (logisch).
const CORNER: f64 = 18.0;

/// Bildzeitpunkte eines Fensters (letzte Sekunde), in WindowData.
#[derive(Default)]
pub struct CommitLog(RefCell<VecDeque<Instant>>);

impl CommitLog {
    pub fn record(&self, now: Instant) {
        let mut q = self.0.borrow_mut();
        q.push_back(now);
        while q.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1)) {
            q.pop_front();
        }
        while q.len() > 240 {
            q.pop_front();
        }
    }

    /// Wann das letzte Bild kam
    pub fn last(&self) -> Option<Instant> {
        self.0.borrow().back().copied()
    }

    /// Bilder in der Sekunde vor `now`.
    pub fn rate(&self, now: Instant) -> usize {
        self.0.borrow().iter().filter(|t| now.duration_since(**t) <= Duration::from_secs(1)).count()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Body,
    Back,
    Close,
    PlayPause,
    /// Ecke: (links?, oben?)
    Corner(bool, bool),
}

enum Drag {
    Move { grab: Point<f64, Logical>, start: Point<f64, Logical> },
    Resize { left: bool, top: bool, start: Rectangle<f64, Logical> },
}

/// Zwischengespeicherte Rasterbilder: Schlüssel, Knöpfe/Kante, Schatten/Grund, Versatz
type PipBuffers = (String, MemoryRenderBuffer, MemoryRenderBuffer, (i32, i32));

pub struct Pip {
    pub window: Window,
    /// Lage des Videos im Fenster, bezogen auf dessen Oberfläche; None: ganzes Fenster
    video: Option<Rectangle<i32, Logical>>,
    /// Lage und Größe (global, logisch)
    pub rect: Rectangle<f64, Logical>,
    pub hover: Option<Part>,
    drag: Option<(u32, Drag)>,
    /// (Schlüssel, Knöpfe/Kante, Schatten/Grund, Versatz)
    cache: RefCell<Option<PipBuffers>>,
    /// Zwischenspeicher der runden Ecken (GPU)
    corners: smithay::utils::user_data::UserDataMap,
}

impl Pip {
    /// Gezeigter Ausschnitt, bezogen auf die Oberfläche des Fensters
    fn shown(&self) -> Rectangle<i32, Logical> {
        self.video.unwrap_or_else(|| self.window.geometry())
    }
}

/// Seitenverhältnis-treue Größe mit Breite `w`.
fn size_for(win: Size<i32, Logical>, w: f64) -> Size<f64, Logical> {
    let aspect = if win.w > 0 && win.h > 0 { win.h as f64 / win.w as f64 } else { 9.0 / 16.0 };
    Size::from((w, (w * aspect).round()))
}

/// Teil des Bild-in-Bild-Fensters unter einem Punkt relativ zu seiner linken oberen Ecke.
pub fn part_at(size: Size<f64, Logical>, x: f64, y: f64) -> Option<Part> {
    if x < 0.0 || y < 0.0 || x >= size.w || y >= size.h {
        return None;
    }
    let near = |v: f64, len: f64| v < CORNER || v >= len - CORNER;
    if near(x, size.w) && near(y, size.h) {
        return Some(Part::Corner(x < size.w / 2.0, y < size.h / 2.0));
    }
    let b = crate::chrome::PIP_BUTTON as f64;
    let m = crate::chrome::PIP_INSET as f64;
    if y >= m && y < m + b {
        if x >= m && x < m + b {
            return Some(Part::Back);
        }
        if x >= size.w - m - b && x < size.w - m {
            return Some(Part::Close);
        }
    }
    let (cx, cy) = (size.w / 2.0, size.h / 2.0);
    let r = crate::chrome::PIP_PLAY as f64 / 2.0;
    if (x - cx).powi(2) + (y - cy).powi(2) <= r * r {
        return Some(Part::PlayPause);
    }
    Some(Part::Body)
}

fn enabled() -> bool {
    let Some(home) = std::env::var_os("HOME") else { return true };
    let p = std::path::Path::new(&home).join(".config/nocta/pip");
    !std::fs::read_to_string(p).is_ok_and(|s| s.trim() == "off")
}

/// Musik-Player: zeichnen beim Abspielen eigene Animationen (Spotify mit über 15 Bildern je
/// Sekunde), zeigen aber kein Video. Ohne eigene Wahl bekommen sie kein Bild-in-Bild (D-106).
const MUSIC_APPS: &[&str] = &[
    "spotify",
    "com.spotify.client",
    "rhythmbox",
    "org.gnome.rhythmbox3",
    "lollypop",
    "org.gnome.lollypop",
    "amberol",
    "io.bassi.amberol",
    "elisa",
    "org.kde.elisa",
    "strawberry",
    "org.strawberrymusicplayer.strawberry",
    "clementine",
    "audacious",
    "deadbeef",
    "quodlibet",
    "io.github.quodlibet.quodlibet",
    "gnome-music",
    "org.gnome.music",
    "g4music",
    "com.github.neithern.g4music",
    "tidal-hifi",
    "deezer",
    "deezer-desktop",
    "youtube-music",
    "com.github.th_ch.youtube_music",
    "cider",
    "sh.cider.cider",
    "feishin",
    "nuclear",
    "tauon",
    "plexamp",
];

/// Datei mit der Wahl je App: Zeilen `app_id on|off` (Einstellungen → Eingabe & Geräte → Videos)
fn apps_file() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config/nocta/pip-apps"))
}

/// Vorgabe ohne eigene Wahl: kein Bild-in-Bild für Musik-Player (Liste oder Desktop-Kategorie
/// Audio/Music ohne Video) und Spiele (Kategorie Game; minimiert man ein Spiel, will man es weg).
pub fn default_allowed(app_id: &str, categories: &str) -> bool {
    let id = app_id.to_ascii_lowercase();
    let cats: Vec<&str> = categories.split(';').map(str::trim).collect();
    let has = |c: &str| cats.iter().any(|x| x.eq_ignore_ascii_case(c));
    let music = MUSIC_APPS.contains(&id.as_str()) || ((has("Audio") || has("Music")) && !has("Video"));
    !music && !has("Game")
}

/// Darf diese App Bild-in-Bild bekommen? Eigene Wahl aus `text` geht vor, sonst
/// `default_allowed`. Zweiter Wert: ob die App schon in der Datei steht.
pub fn app_allowed(text: &str, app_id: &str, categories: &str) -> (bool, bool) {
    let id = app_id.to_ascii_lowercase();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(a), Some(v)) = (it.next(), it.next()) {
            if a.eq_ignore_ascii_case(&id) {
                return (v != "off", true);
            }
        }
    }
    (default_allowed(&id, categories), false)
}

/// Schwebendes Video, das der Browser selbst als eigenes Fenster öffnet (Bild-in-Bild von Chromium und
/// Firefox, D-155)? Wayland kennt dafür keine eigene Art Fenster, deshalb zählen Titel und Kennung:
/// Chromium lässt die Kennung leer.
pub fn is_video_window(window: &Window) -> bool {
    let id = Nocta::app_id_of(window).to_lowercase();
    window.toplevel().is_some()
        && (id.is_empty() || id.contains("firefox") || crate::decorations::is_glass_browser(window))
        && is_video_title(&crate::decorations::window_title(window))
}

fn is_video_title(title: &str) -> bool {
    matches!(title.to_lowercase().replace('-', " ").as_str(), "bild im bild" | "bild in bild" | "picture in picture")
}

impl Nocta {
    /// Oberstes Fenster, das den Fokus erben kann: ein schwebendes Video liegt immer oben, soll ihn
    /// aber nicht bekommen, wenn ein anderes Fenster schließt
    pub fn top_window(&self) -> Option<Window> {
        self.space.elements().rev().find(|w| !is_video_window(w)).cloned()
    }

    /// Ein schwebendes Video öffnet unten rechts über allem und lässt den Fokus, wo er ist
    pub fn place_video_window(&mut self, window: &Window, area: Rectangle<i32, Logical>) {
        let data = crate::decorations::WindowData::get(window);
        let size = window.geometry().size;
        let loc = area.loc + Point::from(((area.size.w - size.w).max(0), (area.size.h - size.h).max(0)));
        data.placed.set(true);
        data.anim.start(crate::anim::Kind::Open);
        self.space.map_element(window.clone(), loc, false);
        if !data.pinned.get() {
            self.toggle_pin(window);
        }
    }

    /// Beim Minimieren: läuft im Fenster ein Video, als Bild-in-Bild weiterzeigen.
    pub fn pip_on_minimize(&mut self, window: &Window) {
        let rate = crate::decorations::WindowData::get(window).commits.rate(Instant::now());
        let size = window.geometry().size;
        if is_video_window(window) {
            return;
        }
        if rate < VIDEO_FPS || size.w < 200 || size.h < 120 || !enabled() {
            return;
        }
        // Wahl je App; neue Apps landen mit ihrer Vorgabe in der Datei, damit man sie in den
        // Einstellungen umschalten kann
        let app_id = Nocta::app_id_of(window);
        if !app_id.is_empty() {
            if let Some(path) = apps_file() {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let (allowed, listed) = app_allowed(&text, &app_id, &crate::app_icon::categories_for_app_id(&app_id));
                if !listed {
                    use std::io::Write;
                    let _ = path.parent().map(std::fs::create_dir_all);
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                        let _ = writeln!(f, "{} {}", app_id, if allowed { "on" } else { "off" });
                    }
                }
                if !allowed {
                    return;
                }
            }
        }
        let Some(output) = self.primary_output() else { return };
        let Some(area) = self.usable_area(&output) else { return };
        let video = crate::decorations::WindowData::get(window).video.best(Instant::now());
        let s = size_for(video.map_or(size, |v| v.size), DEFAULT_W.min(area.size.w as f64 * 0.4));
        let loc = Point::from(((area.loc.x + area.size.w) as f64 - s.w - MARGIN, (area.loc.y + area.size.h) as f64 - s.h - MARGIN));
        self.pip = Some(Pip {
            window: window.clone(),
            video,
            rect: Rectangle::new(loc, s),
            hover: None,
            drag: None,
            cache: RefCell::new(None),
            corners: Default::default(),
        });
        self.needs_redraw = true;
    }

    /// Das Video liegt inzwischen woanders in der Seite (nächstes Video, Werbung vorbei): Ausschnitt
    /// nachziehen. Breite und untere rechte Ecke bleiben.
    pub fn pip_follow_video(&mut self, window: &Window, now: Instant) {
        let Some(p) = self.pip.as_mut().filter(|p| &p.window == window && p.drag.is_none()) else { return };
        let Some(video) = crate::decorations::WindowData::get(window).video.best(now) else { return };
        if p.video.is_some_and(|v| crate::video_area::same_area(v, video)) {
            return;
        }
        p.video = Some(video);
        let s = size_for(video.size, p.rect.size.w);
        p.rect = Rectangle::new((p.rect.loc.x, p.rect.loc.y + p.rect.size.h - s.h).into(), s);
    }

    /// Nach jedem Bild: Bild-in-Bild schließen, wenn das Fenster weg oder zurück ist.
    pub fn pip_prune(&mut self) {
        let gone = self.pip.as_ref().is_some_and(|p| !p.window.alive() || !self.minimized.iter().any(|(w, _)| w == &p.window));
        if gone {
            self.pip = None;
            self.needs_redraw = true;
        }
    }

    /// Frame-Callbacks an das minimierte Fenster, damit das Video weiterläuft.
    pub fn pip_send_frames(&self, output: &Output, time: Duration) {
        if let Some(p) = &self.pip {
            p.window.send_frame(output, time, Some(Duration::ZERO), |_, _| Some(output.clone()));
        }
    }

    fn pip_part(&self, pos: Point<f64, Logical>) -> Option<Part> {
        let p = self.pip.as_ref()?;
        part_at(p.rect.size, pos.x - p.rect.loc.x, pos.y - p.rect.loc.y)
    }

    /// Zeigerbewegung: ziehen bzw. Hover. Gibt zurück, ob die Bewegung verbraucht ist.
    pub fn pip_motion(&mut self, pos: Point<f64, Logical>) -> bool {
        let hit = self.pip_part(pos);
        let bounds = self.primary_output().and_then(|o| self.space.output_geometry(&o)).map(|g| g.to_f64());
        let Some(p) = self.pip.as_mut() else { return false };
        let win_size = p.shown().size;
        if let Some((_, drag)) = &p.drag {
            match drag {
                Drag::Move { grab, start } => {
                    let mut loc = *start + (pos - *grab);
                    if let Some(b) = bounds {
                        loc.x = loc.x.clamp(b.loc.x, b.loc.x + b.size.w - p.rect.size.w);
                        loc.y = loc.y.clamp(b.loc.y, b.loc.y + b.size.h - p.rect.size.h);
                    }
                    p.rect.loc = loc;
                }
                Drag::Resize { left, top, start } => {
                    // Gegenüberliegende Ecke bleibt stehen
                    let anchor_x = if *left { start.loc.x + start.size.w } else { start.loc.x };
                    let anchor_y = if *top { start.loc.y + start.size.h } else { start.loc.y };
                    let max_w = bounds.map(|b| b.size.w * 0.6).unwrap_or(1200.0);
                    let w = (if *left { anchor_x - pos.x } else { pos.x - anchor_x }).clamp(MIN_W, max_w.max(MIN_W));
                    let s = size_for(win_size, w);
                    let x = if *left { anchor_x - s.w } else { anchor_x };
                    let y = if *top { anchor_y - s.h } else { anchor_y };
                    p.rect = Rectangle::new((x, y).into(), s);
                }
            }
            self.needs_redraw = true;
            return true;
        }
        if p.hover != hit {
            p.hover = hit;
            self.needs_redraw = true;
        }
        false
    }

    /// Maustaste. Gibt zurück, ob sie verbraucht ist (dann geht sie an keine App).
    pub fn pip_button(&mut self, button: u32, pressed: bool, pos: Point<f64, Logical>) -> bool {
        let Some(p) = self.pip.as_mut() else { return false };
        if !pressed {
            if p.drag.as_ref().is_some_and(|(b, _)| *b == button) {
                p.drag = None;
                return true;
            }
            return false;
        }
        let Some(part) = part_at(p.rect.size, pos.x - p.rect.loc.x, pos.y - p.rect.loc.y) else { return false };
        match part {
            Part::Body => p.drag = Some((button, Drag::Move { grab: pos, start: p.rect.loc })),
            Part::Corner(left, top) => p.drag = Some((button, Drag::Resize { left, top, start: p.rect })),
            Part::Close => self.pip = None,
            Part::Back => {
                let w = p.window.clone();
                self.pip = None;
                if let Some(i) = self.minimized.iter().position(|(m, _)| m == &w) {
                    let (window, loc) = self.minimized.remove(i);
                    self.space.map_element(window.clone(), loc, true);
                    self.start_restore_anim(&window);
                    self.focus_window(&window, smithay::utils::SERIAL_COUNTER.next_serial());
                }
            }
            Part::PlayPause => {
                // Über MPRIS (wie die Medientaste); Kind im Hintergrund abwarten
                match std::process::Command::new("nocta-ctl").args(["media", "play-pause"]).spawn() {
                    Ok(mut child) => {
                        std::thread::spawn(move || child.wait());
                    }
                    Err(e) => tracing::warn!("nocta-ctl nicht startbar: {e}"),
                }
            }
        }
        self.needs_redraw = true;
        true
    }

    /// Für IPC und Tests.
    pub fn pip_state(&self) -> Option<(String, Rectangle<f64, Logical>)> {
        let p = self.pip.as_ref()?;
        Some((crate::decorations::window_title(&p.window), p.rect))
    }
}

/// Bild-in-Bild über die Szene `acc` (oberstes zuerst) legen: Knöpfe, runde Ecken, Live-Bild, Schatten.
pub fn draw<R>(renderer: &mut R, state: &Nocta, output: &Output, acc: &mut Vec<NoctaElement<R>>, phys: Size<i32, Physical>)
where
    R: SceneCapture,
    R::TextureId: Clone + Send + 'static,
{
    let Some(p) = &state.pip else { return };
    let Some(geo) = state.space.output_geometry(output) else { return };
    if !geo.to_f64().overlaps(p.rect) || !p.window.alive() {
        return;
    }
    let scale = output.current_scale().fractional_scale();
    let k = scale.ceil() as i32;
    let (rx, ry) = ((p.rect.loc.x - geo.loc.x as f64).round(), (p.rect.loc.y - geo.loc.y as f64).round());
    let (rw, rh) = (p.rect.size.w.round() as i32, p.rect.size.h.round() as i32);
    let mut out: Vec<NoctaElement<R>> = Vec::new();
    let key = format!("{rw}x{rh}|{:?}|{k}", p.hover);
    let mut cache = p.cache.borrow_mut();
    if cache.as_ref().is_none_or(|(c, _, _, _)| *c != key) {
        let hover = p.hover.map(|h| match h {
            Part::Back => 1,
            Part::Close => 2,
            Part::PlayPause => 3,
            _ => 0,
        });
        let over = crate::chrome::pip_overlay(rw, rh, hover, k);
        let back = crate::chrome::pip_backdrop(rw, rh, k);
        let mk = |f: &crate::chrome::Frame| MemoryRenderBuffer::from_slice(&f.pixels, Fourcc::Argb8888, f.size, k, Transform::Normal, None);
        *cache = Some((key, mk(&over), mk(&back), back.offset));
    }
    let Some((_, buf, back, (ox, oy))) = cache.as_ref() else { return };
    // Oben Knöpfe und Kante, dann das Live-Bild, unten Schatten und dunkler Grund
    let overlay = MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        ((rx + *ox as f64) * scale, (ry + *oy as f64) * scale),
        buf,
        None,
        None,
        None,
        Kind::Unspecified,
    );
    if let Ok(e) = overlay {
        out.push(NoctaElement::Memory(e));
    }
    // Schatten und dunkler Grund (falls das Bild nicht ganz füllt)
    if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        ((rx + *ox as f64) * scale, (ry + *oy as f64) * scale),
        back,
        None,
        None,
        None,
        Kind::Unspecified,
    ) {
        acc.insert(0, NoctaElement::Memory(e));
    }
    // Runde Ecken: Flicken mit der Szene darunter, samt Schatten. Ohne GPU bleiben die Bildecken eckig.
    let ph = |v: f64| (v * scale).round() as i32;
    let r = crate::chrome::pip_radius();
    let pane = crate::gpu_glass::Pane {
        x: ph(rx),
        y: ph(ry),
        w: ph(rw as f64),
        h: ph(rh as f64),
        radii: [r as f32 * scale as f32; 4],
        bevel: 0.0,
        refraction: 0.0,
        light: 0.0,
        saturation: 1.0,
        tint: [0.0; 4],
        grain: 0.0,
        grain_scale: 1.0,
    };
    if let Some(four) = renderer.gpu_corners(acc, (phys.w, phys.h), scale, &p.corners, &pane, ph(r as f64)) {
        let (x, y) = (rx as i32, ry as i32);
        for (at, t) in [(x, y), (x + rw - r, y), (x, y + rh - r), (x + rw - r, y + rh - r)].into_iter().zip(four.iter()) {
            out.push(NoctaElement::Texture(crate::decorations::texture_element(renderer, t, at.into(), (r, r).into(), scale)));
        }
    }
    // Live-Bild: der gezeigte Ausschnitt füllt das Rechteck, alles andere vom Fenster fällt weg
    let shown = p.shown();
    let f = (p.rect.size.w / shown.size.w.max(1) as f64).max(p.rect.size.h / shown.size.h.max(1) as f64);
    let loc: Point<i32, Physical> = (ph(rx - shown.loc.x as f64 * f), ph(ry - shown.loc.y as f64 * f)).into();
    let frame = Rectangle::new((pane.x, pane.y).into(), (pane.w, pane.h).into());
    let elems: Vec<WaylandSurfaceRenderElement<R>> = p.window.render_elements(renderer, loc, Scale::from(scale), 1.0);
    out.extend(elems.into_iter().filter_map(|e| {
        let e = RescaleRenderElement::from_element(WinElement::Surface(e), loc, Scale::from(f));
        CropRenderElement::from_element(e, Scale::from(scale), frame).map(NoctaElement::Cropped)
    }));
    acc.splice(0..0, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_apps_off_unless_chosen() {
        assert_eq!(app_allowed("", "Spotify", ""), (false, false));
        assert_eq!(app_allowed("", "firefox", "Network;WebBrowser;"), (true, false));
        assert_eq!(app_allowed("", "neuplayer", "AudioVideo;Audio;Player;"), (false, false));
        assert_eq!(app_allowed("", "mpv", "AudioVideo;Audio;Video;Player;TV;"), (true, false));
        assert_eq!(app_allowed("", "spiel", "Game;"), (false, false));
        assert_eq!(app_allowed("spotify on\nfirefox off\n", "spotify", ""), (true, true));
        assert_eq!(app_allowed("spotify on\nfirefox off\n", "Firefox", ""), (false, true));
    }

    #[test]
    fn commit_rate_counts_last_second_only() {
        let log = CommitLog::default();
        let t0 = Instant::now();
        for i in 0..30 {
            log.record(t0 + Duration::from_millis(i * 33));
        }
        assert!(log.rate(t0 + Duration::from_millis(990)) >= 29);
        assert_eq!(log.rate(t0 + Duration::from_secs(5)), 0);
    }

    #[test]
    fn parts_corners_buttons_and_body() {
        let s = Size::from((384.0, 216.0));
        assert_eq!(part_at(s, 2.0, 2.0), Some(Part::Corner(true, true)));
        assert_eq!(part_at(s, 383.0, 215.0), Some(Part::Corner(false, false)));
        assert_eq!(part_at(s, 192.0, 108.0), Some(Part::PlayPause));
        assert_eq!(part_at(s, 100.0, 150.0), Some(Part::Body));
        let m = crate::chrome::PIP_INSET as f64 + 4.0;
        assert_eq!(part_at(s, 384.0 - m - 20.0 + 16.0, m + 4.0).is_some(), true);
        assert_eq!(part_at(s, 400.0, 10.0), None);
        // Größe behält das Seitenverhältnis
        assert_eq!(size_for(Size::from((1280, 720)), 384.0), Size::from((384.0, 216.0)));
    }
}
