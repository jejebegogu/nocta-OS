//! nocta-shot: Auswahl fürs Bildschirmfoto (D-111), gestartet von nocta-screenshot.
//!
//! Liegt als durchsichtige Fläche über allen Bildschirmen (Namensraum `selection`: Der Compositor
//! zeigt darunter das Standbild vom Tastendruck, freeze.rs) und gibt die Wahl auf stdout aus, davor
//! Format und Dauer aus der Leiste, z. B. `png 5 bildschirm DP-1` (Vorgabe: Einstellungen, D-203):
//! - `teil NAME X Y B H [x,y;…]`: Ausschnitt eines Bildschirms in Gerätepixeln, mit Punkten freie Form
//! - `bereich X,Y BxH`, `form X,Y BxH x,y;…`: über mehrere Bildschirme, logische Pixel
//! - `bildschirm NAME`, `alles`
//!
//! Alles außer der Auswahl ist abgedunkelt. Das machen vier gestreckte 1×1-Flächen unter der
//! eigentlichen Fläche: Beim Ziehen ändern sich nur Lage und Größe, kein Bild wird neu gerechnet.
//!
//! Ohne Ausgabe: abgebrochen. Das Foto macht danach grim aus dem Standbild, die Leiste kann also
//! nie darauf sein. Zuschneiden, damit bei 125 % oder 150 % kein Pixel umgerechnet wird:
//! `grim -t ppm -o NAME - | nocta-shot --teil DATEI X Y B H [x,y;…]`; die freie Form aus einem
//! fertigen Foto schneidet `nocta-shot --form DATEI BREITE x,y;…`. `nocta-shot --jpeg PNG JPG`
//! wandelt um, `nocta-shot --record DATEI SEKUNDEN WAHL…` nimmt auf (record.rs).
//!
//! Finger: Der erste zählt, er wirkt wie die gedrückte linke Maustaste. Ein Stift kommt als Maus an.
//! Tasten: Esc bricht ab, 1 bis 5 wählen den Knopf, Tab geht weiter; P, J, G und W wählen das Format,
//! + und − die Dauer der Aufnahme. Vorausgewählt ist die Art des letzten Fotos; Enter nimmt auf, wo der
//! Zeiger steht (Fenster, Bildschirm, alle).

mod record;

use nocta_design::{tokens, Color};
use nocta_shell::canvas::{fade, Canvas, Rect};
use nocta_shell::shot::{self, Bar, Button, Mode, Point};
use nocta_shell::shotfile::{save_jpeg, Format, Prefs};
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_subsurface::WlSubsurface, wl_surface, wl_touch,
};
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, Proxy, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer, delegate_registry, delegate_seat,
    delegate_shm, delegate_subcompositor, delegate_touch,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer},
        touch::TouchHandler,
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{
        slot::{Buffer, SlotPool},
        Shm, ShmHandler,
    },
    subcompositor::SubcompositorState,
};
use std::collections::HashMap;
use std::time::Duration;

/// Rahmenstärke der Auswahl
const LINE: f32 = 2.0;
/// Kürzere Wege beim Ziehen gelten als Klick daneben
const MIN_DRAG: f32 = 4.0;
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// Bereich in Pufferpixeln: x, y, Breite, Höhe
type Area = (i32, i32, i32, i32);

/// Etwas zu Zeichnendes, schon in Pufferpixeln
enum Item {
    Fill(Area, [u8; 4]),
    Image(Area, Vec<u8>),
}

/// Gestreckte 1×1-Fläche, die einen Teil des Bildschirms abdunkelt
struct Shade {
    surface: wl_surface::WlSurface,
    sub: WlSubsurface,
    viewport: WpViewport,
    /// Gezeigte Lage und Deckkraft
    shown: Option<(Rect, u8)>,
}

struct Screen {
    name: String,
    rect: Rect,
    /// Gerätepixel je logischem Pixel (für die Größenanzeige)
    scale: f32,
    layer: LayerSurface,
    shades: Vec<Shade>,
    /// Puffer mit den Bereichen, die darin bemalt sind: Nur sie werden gelöscht und neu gezeichnet
    bufs: Vec<(Buffer, Vec<Area>)>,
    /// Bemalte Bereiche des zuletzt gezeigten Bilds
    shown: Vec<Area>,
    k: i32,
    configured: bool,
    waiting: bool,
    dirty: bool,
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    /// 1×1-Puffer der Abdunkelung je Deckkraft
    shade_px: HashMap<u8, Buffer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<ThemedPointer>,
    cursor: Option<CursorIcon>,
    touch: Option<wl_touch::WlTouch>,
    /// Finger auf dem Bildschirm: Nummer und Fläche, auf der er aufgesetzt hat
    finger: Option<(i32, wl_surface::WlSurface)>,
    qh: QueueHandle<App>,
    screens: Vec<Screen>,
    /// Fenster auf dem Standbild, oberstes zuerst
    windows: Vec<Rect>,
    bar: Bar,
    /// Bildschirm mit der Leiste
    bar_on: usize,
    mode: Mode,
    at: Option<Point>,
    /// Gedrückt auf einem Knopf der Leiste (oder daneben auf ihr: None)
    pressed: Option<Option<usize>>,
    /// Aufgezogene Punkte: Ausschnitt Anfang und Ende, freie Form alle
    drag: Vec<Point>,
    /// Wahl für stdout; leer = abgebrochen
    done: Option<String>,
}

fn premul(c: Color) -> [u8; 4] {
    let m = |v: u8| (v as u32 * c.a as u32 / 255) as u8;
    [m(c.b), m(c.g), m(c.r), c.a]
}

impl App {
    fn screen_at(&self, p: Point) -> Option<usize> {
        self.screens.iter().position(|s| s.rect.has(p.0, p.1))
    }

    fn window_at(&self, p: Point) -> Option<Rect> {
        self.windows.iter().find(|w| w.has(p.0, p.1)).copied()
    }

    fn bar_rect(&self) -> Rect {
        self.bar.rect(self.screens[self.bar_on].rect)
    }

    fn redraw(&mut self) {
        self.screens.iter_mut().for_each(|s| s.dirty = true);
    }

    /// Farbe der Abdunkelung; wird mit dem Hereinkommen der Leiste dunkel
    fn shade(&self) -> Color {
        fade(tokens().color("overlay"), self.bar.shown())
    }

    /// Was auf dem Bildschirm hell bleibt (bei der freien Form das Rechteck darum)
    fn bright(&self, s: &Screen) -> Option<Rect> {
        if let (Some(a), Some(b)) = (self.drag.first(), self.drag.last()) {
            return match self.mode {
                Mode::Free => shot::bounds(&self.drag).map(|b| b.grow(LINE * 2.0)),
                _ => Some(shot::span(*a, *b)),
            };
        }
        let p = self.at.filter(|p| self.over_bar(*p).is_none())?;
        match self.mode {
            Mode::Window => self.window_at(p),
            Mode::Screen => Some(s.rect).filter(|r| r.has(p.0, p.1)),
            Mode::All => Some(s.rect),
            _ => None,
        }
    }

    /// Abdunkelung nachführen; gilt mit dem nächsten Bild der Fläche darüber
    fn place_shades(&mut self, i: usize) {
        let c = self.shade();
        let s = &self.screens[i];
        let parts = shot::around(s.rect, self.bright(s));
        let px = match self.shade_px.entry(c.a) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let Ok((b, canvas)) = self.pool.create_buffer(1, 1, 4, wl_shm::Format::Argb8888) else { return };
                canvas[..4].copy_from_slice(&premul(c));
                e.insert(b)
            }
        };
        let s = &mut self.screens[i];
        for (d, part) in s.shades.iter_mut().zip(parts) {
            let want = part.map(|r| (r, c.a));
            if d.shown == want {
                continue;
            }
            if let Some((r, a)) = want {
                d.sub.set_position((r.x - s.rect.x) as i32, (r.y - s.rect.y) as i32);
                d.viewport.set_destination(r.w as i32, r.h as i32);
                if d.shown.is_none_or(|(_, old)| old != a) {
                    d.surface.attach(Some(px.wl_buffer()), 0, 0);
                    d.surface.damage_buffer(0, 0, 1, 1);
                }
            } else {
                d.surface.attach(None, 0, 0);
            }
            d.surface.commit();
            d.shown = want;
        }
    }

    /// Alles, was über dem Standbild liegt, in globalen logischen Koordinaten
    fn items(&self, s: &Screen) -> Vec<Item> {
        let t = tokens();
        let accent = t.color("accent");
        let k = s.k as f32;
        let area = |r: Rect| -> Area {
            let px = |v: f32| (v * k).round() as i32;
            (px(r.x - s.rect.x), px(r.y - s.rect.y), px(r.w), px(r.h))
        };
        let mut v = Vec::new();
        let image = |r: Rect, c: Canvas| {
            let (x, y, ..) = area(r);
            let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
            Item::Image((x, y, w, h), c.into_argb())
        };
        // Rahmen um `r`; außen, damit jedes Pixel der Auswahl zu sehen bleibt
        let frame = |v: &mut Vec<Item>, r: Rect| {
            let o = r.grow(LINE);
            for e in [
                Rect::new(o.x, o.y, o.w, LINE),
                Rect::new(o.x, r.y + r.h, o.w, LINE),
                Rect::new(o.x, r.y, LINE, r.h),
                Rect::new(r.x + r.w, r.y, LINE, r.h),
            ] {
                v.push(Item::Fill(area(e), premul(accent)));
            }
        };
        let dragging = !self.drag.is_empty();
        match (self.mode, self.at) {
            (Mode::Region, _) if dragging => {
                let r = shot::span(self.drag[0], self.drag[self.drag.len() - 1]);
                frame(&mut v, r);
                let sc = self.screen_at(self.drag[0]).map_or(1.0, |i| self.screens[i].scale);
                let text = format!("{} × {}", (r.w * sc).round(), (r.h * sc).round());
                let (w, h, c) = shot::size_label(&text, k);
                // Unter der Auswahl, am unteren Rand innen
                let end = self.screen_at(self.drag[self.drag.len() - 1]).map_or(s.rect, |i| self.screens[i].rect);
                let y = if r.y + r.h + 10.0 + h < end.y + end.h { r.y + r.h + 10.0 } else { r.y + r.h - h - 10.0 };
                let x = (r.x + r.w / 2.0 - w / 2.0).clamp(end.x + 4.0, (end.x + end.w - w - 4.0).max(end.x + 4.0));
                v.push(image(Rect::new(x, y, w, h), c));
            }
            (Mode::Free, _) if dragging => {
                if let Some(b) = shot::bounds(&self.drag).and_then(|b| shot::intersect(b.grow(LINE * 2.0), s.rect)) {
                    let mut c = Canvas::new(b.w, b.h, k);
                    let pts: Vec<Point> = self.drag.iter().map(|p| (p.0 - b.x, p.1 - b.y)).collect();
                    shot::shade_outside(&mut c.pm, k, &pts, self.shade());
                    c.line(&[pts[pts.len() - 1], pts[0]], 1.0, fade(accent, 0.6));
                    c.line(&pts, LINE, accent);
                    v.push(image(b, c));
                }
            }
            (Mode::Window, Some(p)) if self.over_bar(p).is_none() => {
                if let Some(r) = self.window_at(p) {
                    frame(&mut v, r);
                }
            }
            (Mode::Screen, Some(p)) if self.over_bar(p).is_none() && s.rect.has(p.0, p.1) => {
                frame(&mut v, s.rect.grow(-2.0 * LINE));
            }
            (Mode::All, Some(p)) if self.over_bar(p).is_none() => frame(&mut v, s.rect.grow(-2.0 * LINE)),
            _ => {}
        }
        if !dragging && s.rect == self.screens[self.bar_on].rect {
            let mut r = self.bar_rect();
            r.y += self.bar.lift();
            v.push(image(r, self.bar.draw(k)));
        }
        v
    }

    fn draw(&mut self, i: usize) {
        let s = &self.screens[i];
        if !s.configured || s.waiting || !s.dirty {
            return;
        }
        let (w, h) = (s.rect.w as i32 * s.k, s.rect.h as i32 * s.k);
        let items = self.items(s);
        let moving = self.bar.entering() || self.bar.moving() && i == self.bar_on && self.drag.is_empty();
        let s = &mut self.screens[i];
        let free = s.bufs.iter().position(|(b, _)| b.canvas(&mut self.pool).is_some());
        let n = match free {
            Some(n) => n,
            None if s.bufs.len() < 3 => {
                let Ok((b, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
                canvas.fill(0);
                s.bufs.push((b, Vec::new()));
                s.bufs.len() - 1
            }
            None => return, // alle Puffer noch beim Compositor: gleich noch einmal
        };
        let (buffer, painted) = &mut s.bufs[n];
        let Some(px) = buffer.canvas(&mut self.pool) else { return };
        let clip = |(x, y, aw, ah): Area| -> Option<Area> {
            let (x0, y0, x1, y1) = (x.max(0), y.max(0), (x + aw).min(w), (y + ah).min(h));
            (x1 > x0 && y1 > y0).then_some((x0, y0, x1 - x0, y1 - y0))
        };
        let row = |x: i32, y: i32, n: i32| (((y * w + x) * 4) as usize)..(((y * w + x + n) * 4) as usize);
        for &(x, y, aw, ah) in painted.iter() {
            (y..y + ah).for_each(|yy| px[row(x, yy, aw)].fill(0));
        }
        painted.clear();
        for it in &items {
            let a = match it {
                Item::Fill(a, _) | Item::Image(a, _) => *a,
            };
            let Some((x, y, aw, ah)) = clip(a) else { continue };
            for yy in y..y + ah {
                let dst = &mut px[row(x, yy, aw)];
                match it {
                    Item::Fill(_, c) => dst.chunks_exact_mut(4).for_each(|d| over(d, c)),
                    Item::Image(_, img) => {
                        let from = (((yy - a.1) * a.2 + (x - a.0)) * 4) as usize;
                        dst.chunks_exact_mut(4).zip(img[from..].chunks_exact(4)).for_each(|(d, c)| over(d, c));
                    }
                }
            }
            painted.push((x, y, aw, ah));
        }
        self.place_shades(i);
        let s = &mut self.screens[i];
        let (buffer, painted) = &s.bufs[n];
        let surface = s.layer.wl_surface();
        for &(x, y, aw, ah) in s.shown.iter().chain(painted.iter()) {
            surface.damage_buffer(x, y, aw, ah);
        }
        s.shown.clone_from(painted);
        surface.set_buffer_scale(s.k);
        if buffer.attach_to(surface).is_err() {
            return;
        }
        surface.frame(&self.qh, surface.clone());
        s.layer.commit();
        s.waiting = true;
        s.dirty = moving;
    }

    /// Knopf unter dem Zeiger: Some(None) = auf der Leiste, aber neben den Knöpfen
    fn over_bar(&self, p: Point) -> Option<Option<usize>> {
        let r = self.bar_rect();
        r.has(p.0, p.1).then(|| self.bar.hit(r, p))
    }

    fn choose(&mut self, i: usize) {
        match self.bar.button(i) {
            Some(Button::Close) => self.done = Some(String::new()),
            Some(Button::Mode(Mode::All)) => {
                self.mode = Mode::All;
                self.done = Some("alles".into());
            }
            // Nur ein Bildschirm: Es gibt nichts mehr auszuwählen
            Some(Button::Mode(Mode::Screen)) if self.screens.len() == 1 => {
                self.mode = Mode::Screen;
                self.done = Some(format!("bildschirm {}", self.screens[0].name));
            }
            Some(Button::Format(f)) => {
                self.format(f);
            }
            Some(b @ (Button::Less | Button::More)) => {
                self.bar.step_time(b == Button::More);
                self.redraw();
            }
            Some(Button::Mode(m)) => {
                self.mode = m;
                self.bar.select(i);
                self.redraw();
            }
            None => {}
        }
    }

    fn format(&mut self, f: Format) {
        self.bar.set_format(f);
        self.redraw();
    }

    fn moved(&mut self, p: Point) {
        self.at = Some(p);
        if !self.drag.is_empty() {
            match self.mode {
                Mode::Free if self.drag.last().is_some_and(|l| (l.0 - p.0).hypot(l.1 - p.1) >= 2.0) => self.drag.push(p),
                Mode::Region => {
                    self.drag.truncate(1);
                    self.drag.push(p);
                }
                _ => {}
            }
            return self.redraw();
        }
        if let Some(i) = self.screen_at(p).filter(|i| *i != self.bar_on) {
            self.bar_on = i; // Leiste folgt dem Zeiger auf den anderen Bildschirm
            self.redraw();
        }
        let over = self.over_bar(p);
        if self.bar.set_hover(over.flatten()) || matches!(self.mode, Mode::Window | Mode::Screen | Mode::All) {
            self.redraw();
        }
    }

    fn press(&mut self, p: Point) {
        self.moved(p);
        self.pressed = self.over_bar(p);
        if self.pressed.is_none() && matches!(self.mode, Mode::Region | Mode::Free) {
            self.drag = vec![p];
        }
    }

    fn release(&mut self, p: Point) {
        self.moved(p);
        if let Some(b) = self.pressed.take() {
            if let (Some(i), Some(Some(j))) = (b, self.over_bar(p)) {
                if i == j {
                    self.choose(i);
                }
            }
            return;
        }
        self.take(p);
    }

    /// Mit der gewählten Art an dieser Stelle aufnehmen
    fn take(&mut self, p: Point) {
        let drag = std::mem::take(&mut self.drag);
        let screens: Vec<Rect> = self.screens.iter().map(|s| s.rect).collect();
        let big = |r: &Rect| r.w > MIN_DRAG || r.h > MIN_DRAG;
        self.done = match self.mode {
            Mode::Region if !drag.is_empty() => Some(shot::span(drag[0], p)).filter(big).and_then(|r| self.part(r, &[])),
            Mode::Free => {
                let form = shot::bounds(&drag).filter(|r| r.w > MIN_DRAG && r.h > MIN_DRAG);
                form.and_then(|r| shot::on_screens(r, &screens)).and_then(|r| self.part(r, &drag))
            }
            Mode::Window => self.window_at(p).and_then(|r| self.part(r, &[])),
            Mode::Screen => self.screen_at(p).map(|i| format!("bildschirm {}", self.screens[i].name)),
            Mode::All => Some("alles".into()),
            _ => None,
        };
        self.redraw();
    }

    /// Wahl für einen Bereich, mit `points` als freie Form
    fn part(&self, r: Rect, points: &[Point]) -> Option<String> {
        let hits: Vec<&Screen> = self.screens.iter().filter(|s| shot::intersect(r, s.rect).is_some()).collect();
        let [s] = hits[..] else {
            let form = if points.is_empty() { String::new() } else { format!(" {}", shot::points_to_text(points, r)) };
            let what = if points.is_empty() { "bereich" } else { "form" };
            return (!hits.is_empty()).then(|| format!("{what} {}{form}", shot::geometry(r)));
        };
        let d = shot::device_rect(shot::intersect(r, s.rect)?, s.rect, s.scale);
        let pts: Vec<Point> = points.iter().map(|p| ((p.0 - s.rect.x) * s.scale, (p.1 - s.rect.y) * s.scale)).collect();
        Some(format!("teil {} {} {} {} {} {}", s.name, d.x, d.y, d.w, d.h, shot::points_to_text(&pts, d)).trim_end().to_string())
    }

    /// Punkt auf einer Fläche in Koordinaten über alle Bildschirme
    fn global(&self, surface: &wl_surface::WlSurface, (x, y): (f64, f64)) -> Option<Point> {
        let o = self.screens.iter().find(|s| s.layer.wl_surface() == surface)?.rect;
        Some((o.x + x as f32, o.y + y as f32))
    }

    fn update_cursor(&mut self, conn: &Connection) {
        let Some(p) = self.at else { return };
        let bar = self.drag.is_empty() && self.over_bar(p).is_some();
        let want = match self.mode {
            _ if bar => CursorIcon::Default,
            Mode::Region | Mode::Free => CursorIcon::Crosshair,
            _ => CursorIcon::Pointer,
        };
        if self.cursor != Some(want) {
            if let Some(ptr) = &self.pointer {
                if ptr.set_cursor(conn, want).is_ok() {
                    self.cursor = Some(want);
                }
            }
        }
    }
}

/// Vormultipliziert über den Zielpunkt legen
fn over(d: &mut [u8], c: &[u8]) {
    match c[3] {
        255 => d.copy_from_slice(c),
        0 => {}
        a => {
            let inv = 255 - a as u32;
            d.iter_mut().zip(c).for_each(|(d, c)| *d = (*c as u32 + (*d as u32 * inv + 127) / 255).min(255) as u8);
        }
    }
}

fn cut_out(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [file, width, points] = args else { return Err("Aufruf: nocta-shot --form DATEI BREITE PUNKTE".into()) };
    let mut img = tiny_skia::Pixmap::load_png(file)?;
    let pts = shot::points_from_text(points).ok_or("Punkte nicht lesbar")?;
    if !shot::cut_out(&mut img, width.parse()?, &pts) {
        return Err("Form ist leer".into());
    }
    img.save_png(file)?;
    Ok(())
}

/// PPM von stdin zuschneiden und als PNG speichern
fn crop(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (Some(file), Some(n)) = (args.first(), args.get(1..5)) else {
        return Err("Aufruf: nocta-shot --teil DATEI X Y B H [PUNKTE]".into());
    };
    let n = n.iter().map(|v| v.parse()).collect::<Result<Vec<f32>, _>>()?;
    let mut ppm = Vec::new();
    std::io::Read::read_to_end(&mut std::io::stdin().lock(), &mut ppm)?;
    let mut img = shot::crop_ppm(&ppm, Rect::new(n[0], n[1], n[2], n[3])).ok_or("Aufnahme nicht lesbar")?;
    if let Some(points) = args.get(5) {
        let pts = shot::points_from_text(points).ok_or("Punkte nicht lesbar")?;
        let w = img.width() as f32;
        if !shot::cut_out(&mut img, w, &pts) {
            return Err("Form ist leer".into());
        }
    }
    img.save_png(file)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--form") {
        return cut_out(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--teil") {
        return crop(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--record") {
        return record::run(&args[1..]);
    }
    if let [cmd, from, to] = &args[..] {
        if cmd == "--jpeg" {
            return Ok(save_jpeg(&tiny_skia::Pixmap::load_png(from)?, to)?);
        }
    }
    nocta_design::motion::set_area("shell");
    let conn = Connection::connect_to_env().map_err(|e| format!("keine Wayland-Verbindung: {e}"))?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<App> = queue.handle();
    let shm = Shm::bind(&globals, &qh).map_err(|_| "wl_shm fehlt")?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "wlr-layer-shell fehlt")?;
    let viewporter: WpViewporter = globals.bind(&qh, 1..=1, ()).map_err(|_| "wp_viewporter fehlt")?;
    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh).map_err(|_| "wl_compositor fehlt")?,
        pool: SlotPool::new(1920 * 1080 * 4, &shm)?,
        shade_px: HashMap::new(),
        shm,
        keyboard: None,
        pointer: None,
        cursor: None,
        touch: None,
        finger: None,
        qh: qh.clone(),
        screens: Vec::new(),
        windows: Vec::new(),
        bar: Bar::new(1, 0.0, Prefs::default()),
        bar_on: 0,
        mode: Mode::Region,
        at: None,
        pressed: None,
        drag: Vec::new(),
        done: None,
    };
    let subs = SubcompositorState::bind(app.compositor.wl_compositor().clone(), &globals, &qh).map_err(|_| "wl_subcompositor fehlt")?;
    let no_input = Region::new(&app.compositor)?;
    // Zwei Runden: erst die Bildschirme, dann ihre Lage (xdg-output)
    queue.roundtrip(&mut app)?;
    queue.roundtrip(&mut app)?;

    let known = nocta_shell::ipc(&serde_json::json!({"cmd": "outputs"})).unwrap_or_default();
    let known = known["outputs"].as_array().cloned().unwrap_or_default();
    for output in app.output_state.outputs().collect::<Vec<_>>() {
        let Some(info) = app.output_state.info(&output) else { continue };
        let (Some(name), Some((x, y)), Some((w, h))) = (info.name, info.logical_position, info.logical_size) else { continue };
        let scale = known.iter().find(|o| o["name"] == name.as_str()).and_then(|o| o["scale"].as_f64()).unwrap_or(1.0) as f32;
        let layer =
            layer_shell.create_layer_surface(&qh, app.compositor.create_surface(&qh), Layer::Overlay, Some("selection"), Some(&output));
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        let shades = (0..4).map(|_| {
            let (sub, surface) = subs.create_subsurface(layer.wl_surface().clone(), &qh);
            sub.place_below(layer.wl_surface());
            surface.set_input_region(Some(no_input.wl_region()));
            let viewport = viewporter.get_viewport(&surface, &qh, ());
            Shade { surface, sub, viewport, shown: None }
        });
        let shades = shades.collect();
        layer.commit();
        app.screens.push(Screen {
            name,
            rect: Rect::new(x as f32, y as f32, w as f32, h as f32),
            scale,
            layer,
            shades,
            bufs: Vec::new(),
            shown: Vec::new(),
            k: (scale.ceil() as i32).clamp(1, 2),
            configured: false,
            waiting: false,
            dirty: true,
        });
    }
    if app.screens.is_empty() {
        return Err("kein Bildschirm gefunden".into());
    }
    let narrowest = app.screens.iter().map(|s| s.rect.w).fold(f32::MAX, f32::min);
    app.bar = Bar::new(app.screens.len(), narrowest, Prefs::load());
    let last = Mode::last();
    if app.bar.start_with(last) {
        app.mode = last;
    }
    let start = std::env::var("NOCTA_SHOT_OUTPUT").unwrap_or_default();
    app.bar_on = app.screens.iter().position(|s| s.name == start).unwrap_or(0);
    let rects: Vec<Rect> = app.screens.iter().map(|s| s.rect).collect();
    let windows = nocta_shell::ipc(&serde_json::json!({"cmd": "freeze_windows"})).unwrap_or_default();
    for w in windows["windows"].as_array().into_iter().flatten() {
        let n = |k: &str| w[k].as_f64().unwrap_or(0.0) as f32;
        app.windows.extend(shot::on_screens(Rect::new(n("x"), n("y"), n("width"), n("height")), &rects));
    }

    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(conn.clone(), queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    while app.done.is_none() {
        // Wartet ein Bild auf einen freien Puffer, bald wieder nachsehen
        let stuck = app.screens.iter().any(|s| s.configured && s.dirty && !s.waiting);
        event_loop.dispatch(Duration::from_millis(if stuck { 8 } else { 1000 }), &mut app)?;
        app.update_cursor(&conn);
        for i in 0..app.screens.len() {
            app.draw(i);
        }
    }
    if let Some(c) = app.done.filter(|c| !c.is_empty()) {
        app.mode.remember();
        println!("{} {} {c}", app.bar.prefs.format.key(), app.bar.prefs.seconds);
    }
    Ok(())
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.done = Some(String::new()); // Bildschirm weg oder Sitzung gesperrt
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        if let Some(s) = self.screens.iter_mut().find(|s| s.layer.wl_surface() == layer.wl_surface()) {
            s.configured = true;
            s.dirty = true;
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        let n = self.bar.modes();
        match ev.keysym {
            Keysym::Escape => self.done = Some(String::new()),
            _ if !self.drag.is_empty() => {}
            // Weiter zum nächsten Knopf, der nicht sofort auslöst
            Keysym::Tab => {
                let next = (1..n).map(|d| (self.bar.selected + d) % n).find(|i| match self.bar.button(*i) {
                    Some(Button::Mode(Mode::Screen)) => self.screens.len() > 1,
                    Some(Button::Mode(m)) => m != Mode::All,
                    _ => false,
                });
                if let Some(i) = next {
                    self.choose(i);
                }
            }
            Keysym::Return | Keysym::KP_Enter => {
                let middle = self.screens[self.bar_on].rect;
                self.take(self.at.unwrap_or((middle.cx(), middle.cy())));
            }
            Keysym::p | Keysym::P => self.format(Format::Png),
            Keysym::j | Keysym::J => self.format(Format::Jpeg),
            Keysym::g | Keysym::G => self.format(Format::Gif),
            Keysym::w | Keysym::W => self.format(Format::WebP),
            Keysym::plus | Keysym::KP_Add | Keysym::minus | Keysym::KP_Subtract if self.bar.prefs.format.moves() => {
                self.bar.step_time(matches!(ev.keysym, Keysym::plus | Keysym::KP_Add));
                self.redraw();
            }
            _ => {
                let digit = ev.utf8.and_then(|t| t.parse::<usize>().ok()).filter(|d| (1..=n).contains(d));
                if let Some(d) = digit {
                    self.choose(d - 1);
                }
            }
        }
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: u32) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let Some(p) = self.global(&ev.surface, ev.position) else { continue };
            match ev.kind {
                PointerEventKind::Enter { .. } => {
                    self.cursor = None; // gilt je Fläche neu
                    self.moved(p);
                }
                PointerEventKind::Motion { .. } => self.moved(p),
                PointerEventKind::Press { button: BTN_LEFT, .. } => self.press(p),
                PointerEventKind::Release { button: BTN_LEFT, .. } => self.release(p),
                // Rechtsklick: angefangenes Ziehen verwerfen, sonst abbrechen
                PointerEventKind::Press { button: BTN_RIGHT, .. } => {
                    if self.drag.is_empty() {
                        self.done = Some(String::new());
                    }
                    self.drag.clear();
                    self.redraw();
                }
                _ => {}
            }
            if self.done.is_some() {
                return;
            }
        }
    }
}

impl TouchHandler for App {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        surface: wl_surface::WlSurface,
        id: i32,
        at: (f64, f64),
    ) {
        let Some(p) = self.global(&surface, at).filter(|_| self.finger.is_none()) else { return };
        self.finger = Some((id, surface));
        self.press(p);
    }
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: u32, id: i32, at: (f64, f64)) {
        if let Some(p) = self.finger.as_ref().filter(|f| f.0 == id).and_then(|f| self.global(&f.1, at)) {
            self.moved(p);
        }
    }
    fn up(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: u32, _: u32, id: i32) {
        if self.finger.take_if(|f| f.0 == id).is_none() {
            return;
        }
        if let Some(p) = self.at {
            self.release(p);
        }
        // Nach dem Loslassen schwebt nichts mehr über Knöpfen und Fenstern
        self.at = None;
        self.bar.set_hover(None);
        self.redraw();
    }
    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch) {
        self.finger = None;
        self.pressed = None;
        self.drag.clear();
        self.at = None;
        self.bar.set_hover(None);
        self.redraw();
    }
    fn shape(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: i32, _: f64, _: f64) {}
    fn orientation(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch, _: i32, _: f64) {}
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            let surface = self.compositor.create_surface(qh);
            self.pointer = self.seat_state.get_pointer_with_theme(qh, &seat, self.shm.wl_shm(), surface, ThemeSpec::default()).ok();
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
        if cap == Capability::Touch && self.touch.is_none() {
            self.touch = self.seat_state.get_touch(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(s) = self.screens.iter_mut().find(|s| s.layer.wl_surface() == surface) {
            s.waiting = false;
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

impl Dispatch<WpViewporter, ()> for App {
    fn event(_: &mut Self, _: &WpViewporter, _: <WpViewporter as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WpViewport, ()> for App {
    fn event(_: &mut Self, _: &WpViewport, _: <WpViewport as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_compositor!(App);
delegate_subcompositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_pointer!(App);
delegate_touch!(App);
delegate_layer!(App);
delegate_registry!(App);
