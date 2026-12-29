//! Dateien auf dem Desktop (D-169): eine Fläche über dem Hauptbildschirm (Namensraum `nocta-files`,
//! Ebene „Background“, ohne Glas) mit den Symbolen aus dem Ordner „Schreibtisch“. Es gibt sie nur,
//! wenn etwas anzuzeigen ist. Neu gezeichnet wird immer nur der Ausschnitt, der sich ändert.

use super::{Act, App, BTN_LEFT, BTN_RIGHT, DRAG};
use nocta_design::{tokens, Color};
use nocta_i18n::{tf, tr};
use nocta_shell::canvas::{Canvas, Rect};
use nocta_shell::deskfiles::{self, Area, Cell, Entry, Places, CELL, GNOME, ICON, KDE_CUT, PLAIN, PORTAL, URIS};
use nocta_shell::live;
use nocta_shell::menu::Row;
use nocta_shell::pages::Glyph;
use nocta_shell::text::Weight;
use nocta_shell::widgets::Note;
use smithay_client_toolkit::compositor::Region;
use smithay_client_toolkit::data_device_manager::data_device::{DataDevice, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{CopyPasteSource, DataSourceHandler, DragSource};
use smithay_client_toolkit::data_device_manager::{DataDeviceManagerState, ReadPipe, WritePipe};
use smithay_client_toolkit::delegate_data_device;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_data_device::WlDataDevice, wl_data_device_manager::DndAction, wl_data_source::WlDataSource, wl_output::WlOutput, wl_shm,
    wl_surface::WlSurface,
};
use smithay_client_toolkit::reexports::client::{Connection, Proxy, QueueHandle};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerSurface};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use tiny_skia::Pixmap;

/// Zwei Klicks in dieser Zeit öffnen
const DOUBLE: Duration = Duration::from_millis(400);
/// Sichtbare Kachel in ihrer Zelle; dazwischen beginnt der Auswahlrahmen
const INSET: f32 = 4.0;
const LABEL: f32 = 12.5;
const LINE: f32 = 16.0;

/// Was Hilfsfäden zurückmelden (Lesen aus anderen Programmen, Kopieren)
pub enum Msg {
    /// Dateien, die gerade über den Desktop gezogen werden
    Offered(Vec<PathBuf>),
    /// Kopiert oder verschoben: neue Pfade, Fehlschläge, Zelle für die neuen Symbole
    Pasted { done: Vec<PathBuf>, failed: usize, at: Option<Cell>, offer: Option<DragOffer>, clear: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum FileAct {
    Open,
    OpenWith,
    Wallpaper,
    Rename,
    Copy,
    Cut,
    Trash,
    NewFolder,
    Paste,
    Toggle,
    Properties,
}

struct Surface {
    output: WlOutput,
    layer: LayerSurface,
    scale: i32,
    size: (i32, i32),
    configured: bool,
    frame_pending: bool,
    /// Letzter Inhalt (ARGB), damit nur Geändertes neu gezeichnet werden muss
    shadow: Vec<u8>,
    dirty: Option<Rect>,
}

impl Surface {
    fn resize(&mut self, size: (u32, u32)) {
        self.configured = true;
        self.size = (size.0.max(1) as i32, size.1.max(1) as i32);
        self.shadow.clear();
        self.dirty = Some(Rect::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32));
    }

    /// Geänderten Ausschnitt mit `paint` zeichnen und zeigen, höchstens einmal je Bild
    fn flush(&mut self, pool: &mut SlotPool, qh: &QueueHandle<App>, paint: impl FnOnce(Rect, f32) -> (Vec<u8>, usize)) {
        if !self.configured || self.frame_pending {
            return;
        }
        let Some(d) = self.dirty.take() else { return };
        let (k, (w, h)) = (self.scale, self.size);
        // Auf ganze Punkte und den Bildschirm bringen
        let (x0, y0) = (d.x.floor().max(0.0), d.y.floor().max(0.0));
        let (x1, y1) = ((d.x + d.w).ceil().min(w as f32), (d.y + d.h).ceil().min(h as f32));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (px, row) = paint(Rect::new(x0, y0, x1 - x0, y1 - y0), k as f32);
        let (pw, ph) = ((w * k) as usize, (h * k) as usize);
        self.shadow.resize(pw * ph * 4, 0);
        let (ox, oy) = (x0 as usize * k as usize, y0 as usize * k as usize);
        for (i, line) in px.chunks_exact(row * 4).enumerate() {
            let to = ((oy + i) * pw + ox) * 4;
            self.shadow[to..to + row * 4].copy_from_slice(line);
        }
        let Ok((buffer, canvas)) = pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Argb8888) else { return };
        canvas[..self.shadow.len()].copy_from_slice(&self.shadow);
        let wl = self.layer.wl_surface();
        wl.set_buffer_scale(k);
        wl.damage_buffer(ox as i32, oy as i32, row as i32, (px.len() / (row * 4)) as i32);
        wl.frame(qh, wl.clone());
        self.frame_pending = true;
        if buffer.attach_to(wl).is_ok() {
            self.layer.commit();
        }
    }
}

struct Press {
    at: (f64, f64),
    name: Option<String>,
    serial: u32,
    /// Erst beim Loslassen: auf diese eine Datei beschränken bzw. sie abwählen
    single: bool,
    toggle: bool,
}

struct Band {
    start: (f64, f64),
    at: (f64, f64),
    base: BTreeSet<String>,
    ctrl: bool,
}

/// Rahmen dort, wo keine Symbole liegen: leerer Desktop und die übrigen Bildschirme. Die Fläche gibt es
/// nur, solange gezogen wird; die Maus hält derweil die Fläche `nocta-desktop`.
struct Loose {
    output: WlOutput,
    band: Band,
    surface: Option<Surface>,
}

struct Rename {
    name: String,
    text: Note,
    /// Der Name ohne Endung ist markiert: Das erste Zeichen ersetzt ihn
    fresh: bool,
}

struct Drag {
    source: DragSource,
    names: Vec<String>,
    paths: Vec<PathBuf>,
    from: Cell,
    _icon: WlSurface,
}

struct Incoming {
    own: bool,
    paths: Option<Vec<PathBuf>>,
    at: (f64, f64),
    /// Über der Fläche mit den Symbolen (sonst: leerer Desktop oder anderer Bildschirm)
    here: bool,
    dropped: bool,
}

struct Clip {
    source: CopyPasteSource,
    paths: Vec<PathBuf>,
    cut: bool,
}

pub struct Files {
    surface: Option<Surface>,
    dir: Option<PathBuf>,
    seen: Option<SystemTime>,
    looked: Option<Instant>,
    places: Places,
    /// Stand auf der Platte
    saved: Places,
    entries: Vec<Entry>,
    icons: HashMap<(String, bool), Pixmap>,
    cells: HashMap<String, Cell>,
    area: Area,
    sel: BTreeSet<String>,
    /// Von hier aus wählt Umschalt einen Bereich
    anchor: Option<String>,
    /// Zuletzt berührte Datei (Pfeiltasten)
    cursor: Option<String>,
    hover: Option<String>,
    press: Option<Press>,
    band: Option<Band>,
    loose: Option<Loose>,
    rename: Option<Rename>,
    click: Option<(Instant, String)>,
    pub focused: bool,
    pub shift: bool,
    /// Nummer des letzten Klicks oder Tastendrucks (Zwischenablage)
    pub serial: u32,
    manager: Option<DataDeviceManagerState>,
    pub device: Option<DataDevice>,
    drag: Option<Drag>,
    incoming: Option<Incoming>,
    /// Ordner unter gezogenen Dateien
    target: Option<String>,
    clip: Option<Clip>,
    tx: Sender<Msg>,
}

impl Files {
    pub fn new(manager: Option<DataDeviceManagerState>, tx: Sender<Msg>) -> Files {
        let places = Places::load();
        Files {
            saved: places.clone(),
            surface: None,
            dir: None,
            seen: None,
            looked: None,
            places,
            entries: Vec::new(),
            icons: HashMap::new(),
            cells: HashMap::new(),
            area: Area::default(),
            sel: BTreeSet::new(),
            anchor: None,
            cursor: None,
            hover: None,
            press: None,
            band: None,
            loose: None,
            rename: None,
            click: None,
            focused: false,
            shift: false,
            serial: 0,
            manager,
            device: None,
            drag: None,
            incoming: None,
            target: None,
            clip: None,
            tx,
        }
    }

    pub fn manager(&self) -> Option<&DataDeviceManagerState> {
        self.manager.as_ref()
    }

    pub fn owns(&self, s: &WlSurface) -> bool {
        self.surface.as_ref().is_some_and(|f| f.layer.wl_surface() == s)
    }

    /// Plätze sichern, wenn sich etwas geändert hat
    fn store(&mut self) {
        if self.places != self.saved {
            if let Err(e) = self.places.save() {
                eprintln!("nocta-widgets: Plätze der Dateien nicht gespeichert: {e}");
            }
            self.saved = self.places.clone();
        }
    }

    fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// Ausgewählte Dateien in der Reihenfolge auf dem Bildschirm
    fn chosen(&self) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.entries.iter().filter(|e| self.sel.contains(&e.name)).collect();
        v.sort_by_key(|e| self.cells.get(&e.name));
        v
    }

    fn paths(&self) -> Vec<PathBuf> {
        self.chosen().iter().map(|e| e.path.clone()).collect()
    }

    fn tile(&self, name: &str) -> Option<Rect> {
        let (x, y) = self.area.origin(*self.cells.get(name)?);
        Some(Rect::new(x as f32, y as f32, CELL.0 as f32, CELL.1 as f32).grow(-INSET))
    }

    fn at(&self, (x, y): (f64, f64)) -> Option<String> {
        // Bei vollem Schirm liegen Symbole übereinander: das zuletzt gezeichnete zählt
        self.entries.iter().rev().find(|e| self.tile(&e.name).is_some_and(|r| r.has(x as f32, y as f32))).map(|e| e.name.clone())
    }

    fn mark(&mut self, r: Rect) {
        let Some(s) = &mut self.surface else { return };
        s.dirty = Some(match s.dirty {
            Some(d) => union(d, r),
            None => r,
        });
    }

    fn mark_all(&mut self) {
        if let Some((w, h)) = self.surface.as_ref().map(|s| s.size) {
            self.mark(Rect::new(0.0, 0.0, w as f32, h as f32));
        }
    }

    fn mark_tile(&mut self, name: &str) {
        if let Some(r) = self.tile(name) {
            self.mark(r.grow(INSET));
        }
    }

    /// Die eine ausgewählte Datei, deren Name nicht in zwei Zeilen passt: Karte mit allen Zeilen (D-195).
    /// Unten am Rand rückt sie nach oben über das Symbol.
    fn full_name(&self) -> Option<(Rect, Vec<String>)> {
        let name = self.sel.first().filter(|_| self.sel.len() == 1 && self.rename.is_none())?;
        let (tile, e) = (self.tile(name)?, self.entry(name)?);
        let c = Canvas::new(1.0, 1.0, 1.0);
        let lines = deskfiles::wrap_full(&e.label, tile.w - 6.0, |s| c.width(s, LABEL, Weight::SemiBold));
        if lines.len() < 3 {
            return None;
        }
        let h = LINE * lines.len() as f32 + 10.0;
        let bottom = (self.area.y + self.area.rows() * CELL.1) as f32;
        let y = (tile.y + 6.0 + ICON as f32).min(bottom - h).max(self.area.y as f32);
        Some((Rect::new(tile.x, y, tile.w, h), lines))
    }

    fn mark_full_name(&mut self) {
        if let Some((r, _)) = self.full_name() {
            self.mark(r.grow(2.0));
        }
    }

    fn set_sel(&mut self, sel: BTreeSet<String>) {
        self.mark_full_name();
        for n in self.sel.symmetric_difference(&sel).cloned().collect::<Vec<_>>() {
            self.mark_tile(&n);
        }
        self.sel = sel;
        self.mark_full_name();
    }

    fn only(&mut self, name: &str) {
        self.set_sel(BTreeSet::from([name.to_string()]));
        (self.anchor, self.cursor) = (Some(name.into()), Some(name.into()));
    }

    /// Alles im Rechteck zwischen Anfang (`anchor`) und `name`, wie auf dem Windows-Desktop
    fn range(&mut self, name: &str, add: bool) {
        let from = self.anchor.clone().filter(|a| self.cells.contains_key(a)).unwrap_or_else(|| name.into());
        let (Some(a), Some(b)) = (self.cells.get(&from).copied(), self.cells.get(name).copied()) else { return };
        let within = |c: &Cell| (a.0.min(b.0)..=a.0.max(b.0)).contains(&c.0) && (a.1.min(b.1)..=a.1.max(b.1)).contains(&c.1);
        let hits = self.cells.iter().filter(|(_, c)| within(c)).map(|(n, _)| n.clone());
        let sel = if add { hits.chain(self.sel.iter().cloned()).collect() } else { hits.collect() };
        self.set_sel(sel);
        (self.anchor, self.cursor) = (Some(from), Some(name.into()));
    }

    fn set_hover(&mut self, to: Option<String>) {
        if self.hover != to {
            for n in [std::mem::replace(&mut self.hover, to), self.hover.clone()].into_iter().flatten() {
                self.mark_tile(&n);
            }
        }
    }

    fn set_target(&mut self, to: Option<String>) {
        if self.target != to {
            for n in [std::mem::replace(&mut self.target, to), self.target.clone()].into_iter().flatten() {
                self.mark_tile(&n);
            }
        }
    }

    fn move_band(&mut self, at: (f64, f64)) {
        let Some(b) = &mut self.band else { return };
        let old = band_rect(b);
        b.at = at;
        let new = band_rect(b);
        let (mut sel, ctrl) = (b.base.clone(), b.ctrl);
        for e in &self.entries {
            if self.tile(&e.name).is_some_and(|t| touches(t, new)) && !(ctrl && sel.remove(&e.name)) {
                sel.insert(e.name.clone());
            }
        }
        self.set_sel(sel);
        self.mark(union(old, new).grow(2.0));
    }

    fn end_band(&mut self, keep: bool) {
        let Some(b) = self.band.take() else { return };
        self.mark(band_rect(&b).grow(2.0));
        if !keep {
            self.set_sel(b.base);
        }
        self.anchor = self.chosen().first().map(|e| e.name.clone());
        self.cursor = self.anchor.clone();
    }

    /// Ordner, auf dem abgelegt würde (die gezogenen selbst zählen nicht)
    fn folder_at(&self, at: (f64, f64)) -> Option<&Entry> {
        let e = self.entry(&self.at(at)?)?;
        (e.folder && !self.drag.as_ref().is_some_and(|d| d.names.contains(&e.name))).then_some(e)
    }

    /// Ausschnitt `r` zeichnen; Rückgabe: Pixel (ARGB) und Breite
    fn paint(&self, r: Rect, scale: f32) -> (Vec<u8>, usize) {
        let mut c = Canvas::new(r.w, r.h, scale);
        let t = tokens();
        for e in &self.entries {
            let Some(tile) = self.tile(&e.name).filter(|t| touches(t.grow(INSET), r)) else { continue };
            let tile = Rect::new(tile.x - r.x, tile.y - r.y, tile.w, tile.h);
            let radius = t.radius("lg") as f32;
            let (sel, target) = (self.sel.contains(&e.name), self.target.as_ref() == Some(&e.name));
            if sel || target {
                c.rrect(tile, radius, t.color("state-selected"));
                c.outline(tile, radius, if target { 1.5 } else { 1.0 }, Color { a: if target { 255 } else { 140 }, ..t.color("accent") });
            } else if self.hover.as_ref() == Some(&e.name) {
                c.rrect(tile, radius, t.color("state-hover"));
            }
            let cut = self.clip.as_ref().is_some_and(|c| c.cut && c.paths.contains(&e.path));
            let icon = Rect::new(tile.cx() - ICON as f32 / 2.0, tile.y + 6.0, ICON as f32, ICON as f32);
            if let Some(pm) = self.icons.get(&(e.name.clone(), e.folder)) {
                c.image(pm, icon, 0.0, if cut { 0.5 } else { 1.0 });
            }
            let top = icon.y + icon.h + 5.0;
            if let Some(re) = self.rename.as_ref().filter(|re| re.name == e.name) {
                draw_rename(&mut c, re, Rect::new(tile.x, top - 1.0, tile.w, 22.0));
                continue;
            }
            let wt = if sel { Weight::SemiBold } else { Weight::Medium };
            let room = tile.w - 6.0;
            let lines = deskfiles::wrap(&e.label, room, |s| c.width(s, LABEL, wt), |s| c.ellipsize(s, LABEL, wt, room));
            for (i, l) in lines.iter().enumerate() {
                let y = top + LINE * (i as f32 + 0.5);
                // Schatten rundum: lesbar auf jedem Hintergrundbild
                for (dx, dy, a) in [(0.0, 1.0, 150), (0.0, -1.0, 60), (1.0, 0.0, 90), (-1.0, 0.0, 90), (0.0, 2.0, 70)] {
                    c.center(l, LABEL, wt, tile.cx() + dx, y + dy, Color { r: 0, g: 0, b: 0, a });
                }
                c.center(l, LABEL, wt, tile.cx(), y, t.color("text-primary"));
            }
        }
        if let Some((card, lines)) = self.full_name().filter(|(card, _)| touches(card.grow(2.0), r)) {
            let card = Rect::new(card.x - r.x, card.y - r.y, card.w, card.h);
            c.rrect(card, t.radius("lg") as f32, Color { a: 240, ..t.color("surface-sunken") });
            c.outline(card, t.radius("lg") as f32, 1.0, Color { a: 140, ..t.color("accent") });
            for (i, l) in lines.iter().enumerate() {
                c.center(l, LABEL, Weight::SemiBold, card.cx(), card.y + 5.0 + LINE * (i as f32 + 0.5), t.color("text-primary"));
            }
        }
        if let Some(b) = &self.band {
            draw_band(&mut c, b, r);
        }
        let w = c.pm.width() as usize;
        (c.into_argb(), w)
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
}

fn touches(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn band_rect(b: &Band) -> Rect {
    let (x, y) = (b.start.0.min(b.at.0), b.start.1.min(b.at.1));
    Rect::new(x as f32, y as f32, (b.start.0 - b.at.0).abs().max(1.0) as f32, (b.start.1 - b.at.1).abs().max(1.0) as f32)
}

/// Rahmen wie in Dateien (SelectionBand.qml), im Ausschnitt `r`
fn draw_band(c: &mut Canvas, b: &Band, r: Rect) {
    let (b, t) = (band_rect(b), tokens());
    let b = Rect::new(b.x - r.x, b.y - r.y, b.w, b.h);
    let (radius, accent) = ((t.radius("sm") as f32).min(b.w / 2.0).min(b.h / 2.0), t.color("accent"));
    c.rrect(b, radius, Color { a: 36, ..accent });
    c.outline(b, radius, 1.0, Color { a: 178, ..accent });
}

/// Länge des Namens ohne Endung, in Zeichen
fn stem(name: &str) -> usize {
    name.rfind('.').filter(|i| *i > 0).map_or(name.chars().count(), |i| name[..i].chars().count())
}

fn draw_rename(c: &mut Canvas, re: &Rename, r: Rect) {
    let t = tokens();
    c.rrect(r, 6.0, t.color("surface-sunken"));
    c.outline(r, 6.0, 1.5, t.color("focus-ring"));
    let text = &re.text.text;
    let before: String = text.chars().take(re.text.caret).collect();
    let (full, caret) = (c.width(text, LABEL, Weight::Medium), c.width(&before, LABEL, Weight::Medium));
    // Zu lang: so weit schieben, dass die Schreibmarke zu sehen ist
    let room = r.w - 12.0;
    let left = if full <= room { r.x + 6.0 + (room - full) / 2.0 } else { r.x + 6.0 - (caret - room).max(0.0) };
    let mut inner = Canvas::new(room, r.h, c.k);
    let x = left - r.x - 6.0;
    if re.fresh {
        inner.rrect(Rect::new(x, 3.0, caret, r.h - 6.0), 3.0, t.color("state-selected"));
    }
    inner.text(text, LABEL, Weight::Medium, x, r.h / 2.0, t.color("text-primary"));
    inner.rrect(Rect::new((x + caret).clamp(0.0, room - 1.5), 4.0, 1.5, r.h - 8.0), 0.5, t.color("accent"));
    c.image(&inner.pm, Rect::new(r.x + 6.0, r.y, room, r.h), 0.0, 1.0);
}

/// Alles aus einem anderen Programm lesen, höchstens 4 MB Pfade
fn read_files(p: ReadPipe) -> Option<(Vec<PathBuf>, bool)> {
    let mut text = String::new();
    p.take(4 << 20).read_to_string(&mut text).ok()?;
    deskfiles::parse_data(&text)
}

fn complain(text: &str) {
    live::spawn("notify-send", &["-a", tr("Dateien"), "-i", "nocta-files", text]);
}

impl App {
    fn primary(&self) -> Option<(WlOutput, Option<Area>)> {
        let all = nocta_shell::ipc_timeout(&serde_json::json!({"cmd": "outputs"}), 200);
        let main = all.as_ref().and_then(|v| v["outputs"].as_array()?.iter().find(|o| o["primary"] == true).cloned());
        // Keine Antwort: beim bisherigen Bildschirm bleiben
        if let (None, Some(s)) = (&main, &self.files.surface) {
            if self.desks.iter().any(|d| d.output == s.output) {
                return Some((s.output.clone(), None));
            }
        }
        let name = main.as_ref().and_then(|o| o["name"].as_str());
        let found = self.desks.iter().find(|d| Some(self.output_name(&d.output).as_str()) == name).map(|d| d.output.clone());
        let usable = found.as_ref().and(main.as_ref()).and_then(|o| {
            let (u, n) = (&o["usable"], |v: &serde_json::Value| v.as_i64().map(|v| v as i32));
            Some(Area { x: n(&u["x"])? - n(&o["x"])?, y: n(&u["y"])? - n(&o["y"])?, w: n(&u["width"])?, h: n(&u["height"])? })
        });
        Some((found.or_else(|| self.desks.first().map(|d| d.output.clone()))?, usable))
    }

    /// Regelmäßig: Hat sich im Ordner, an den Einstellungen oder am Platz etwas geändert?
    pub fn files_pulse(&mut self) {
        let dir = deskfiles::dir();
        let seen = dir.as_ref().and_then(|d| std::fs::metadata(d).ok()?.modified().ok());
        let old = self.files.looked.is_none_or(|t| t.elapsed() > Duration::from_secs(4));
        if dir != self.files.dir || seen != self.files.seen {
            (self.files.dir, self.files.seen) = (dir, seen);
            self.files_reload();
        } else if old {
            self.files_layout();
        }
    }

    pub fn files_reload(&mut self) {
        let f = &mut self.files;
        f.seen = f.dir.as_ref().and_then(|d| std::fs::metadata(d).ok()?.modified().ok());
        f.entries = f.dir.as_deref().filter(|_| f.places.show).map(deskfiles::list).unwrap_or_default();
        let names: BTreeSet<String> = f.entries.iter().map(|e| e.name.clone()).collect();
        f.sel.retain(|n| names.contains(n));
        for n in [&mut f.anchor, &mut f.cursor, &mut f.hover, &mut f.target] {
            n.take_if(|n| !names.contains(n));
        }
        f.rename.take_if(|r| !names.contains(&r.name));
        // Starter können sich geändert haben (anderes Symbol), alles andere hängt nur am Namen
        let entries = &f.entries;
        f.icons.retain(|(n, folder), _| entries.iter().any(|e| e.name == *n && e.folder == *folder && e.app.is_none()));
        // Plätze gelöschter Dateien vergessen, aber nicht, solange der Ordner fehlt oder ausgeblendet ist
        if f.dir.is_some() && f.places.show {
            f.places.cells.retain(|n, _| names.contains(n));
        }
        self.files_layout();
        self.files.mark_all();
        self.files_draw();
    }

    /// Fläche und Plätze an Bildschirm, Leiste, Dock und Widgets angleichen
    pub fn files_layout(&mut self) {
        self.files.looked = Some(Instant::now());
        if self.files.entries.is_empty() {
            self.files.surface = None;
            self.files.focused = false;
            self.files.store();
            return;
        }
        let Some((output, usable)) = self.primary() else { return };
        if self.files.surface.as_ref().is_none_or(|s| s.output != output) {
            self.files_open(output.clone());
        }
        let (w, h) = self.screen(&output);
        let area = match usable {
            Some(u) => inner(u),
            // Der Compositor antwortet gerade nicht (Bildschirmfoto, viel Last): Alles bleibt, wo es ist,
            // sonst rutschten die Symbole mitten im Ziehen unter dem Zeiger weg
            None if self.files.area.w > 0 => self.files.area,
            None => inner(Area { x: 0, y: 56, w, h: h - 152 }),
        };
        let widgets: Vec<Rect> = self
            .widgets
            .iter()
            .filter(|w| w.output == output && w.grab.is_none())
            .map(|w| Rect::new(w.at.0 as f32, w.at.1 as f32, w.size.0 as f32, w.size.1 as f32))
            .collect();
        let f = &mut self.files;
        let names: Vec<String> = f.entries.iter().map(|e| e.name.clone()).collect();
        let cells = f.places.arrange(&names, area, covered(area, &widgets));
        f.store();
        if cells != f.cells || area != f.area {
            (f.cells, f.area) = (cells, area);
            f.mark_all();
            self.files_draw();
        }
    }

    fn files_open(&mut self, output: WlOutput) {
        self.files.icons.clear();
        self.files.surface = Some(self.files_surface(output));
    }

    fn files_surface(&self, output: WlOutput) -> Surface {
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, Layer::Background, Some("nocta-files"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        layer.commit();
        let scale = self.output_state.info(&output).map_or(1, |o| o.scale_factor).clamp(1, 2);
        Surface { output, layer, scale, size: (0, 0), configured: false, frame_pending: false, shadow: Vec::new(), dirty: None }
    }

    /// Linke Maustaste auf der Fläche `nocta-desktop`, also neben allen Symbolen und Widgets
    pub fn loose_pointer(&mut self, output: &WlOutput, ev: &PointerEvent) {
        match ev.kind {
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                self.files_rename_end(true);
                let (ctrl, at) = (self.ctrl, ev.position);
                if !ctrl && !self.files.shift {
                    self.files.set_sel(BTreeSet::new());
                    (self.files.anchor, self.files.cursor) = (None, None);
                    self.files_draw();
                }
                let band = Band { start: at, at, base: BTreeSet::new(), ctrl };
                self.files.loose = Some(Loose { output: output.clone(), band, surface: None });
            }
            PointerEventKind::Press { .. } | PointerEventKind::Release { button: BTN_LEFT, .. } => self.files.loose = None,
            PointerEventKind::Motion { .. } => {
                let Some(l) = self.files.loose.as_mut().filter(|l| &l.output == output) else { return };
                let (old, start) = (band_rect(&l.band), l.band.start);
                l.band.at = ev.position;
                let new = band_rect(&l.band);
                if let Some(s) = &mut l.surface {
                    let d = union(old, new).grow(2.0);
                    s.dirty = Some(s.dirty.map_or(d, |o| union(o, d)));
                    self.loose_draw();
                } else if (ev.position.0 - start.0).hypot(ev.position.1 - start.1) >= DRAG {
                    let s = self.files_surface(output.clone());
                    // Die Maus bleibt bei der Fläche darunter
                    if let Ok(r) = Region::new(&self.compositor) {
                        s.layer.wl_surface().set_input_region(Some(r.wl_region()));
                    }
                    s.layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                    s.layer.commit();
                    if let Some(l) = &mut self.files.loose {
                        l.surface = Some(s);
                    }
                }
            }
            _ => {}
        }
    }

    fn loose_draw(&mut self) {
        let Some(Loose { band, surface: Some(s), .. }) = &mut self.files.loose else { return };
        s.flush(&mut self.pool, &self.qh, |r, k| {
            let mut c = Canvas::new(r.w, r.h, k);
            draw_band(&mut c, band, r);
            let w = c.pm.width() as usize;
            (c.into_argb(), w)
        });
    }

    fn loose_surface(&mut self) -> Option<&mut Surface> {
        self.files.loose.as_mut()?.surface.as_mut()
    }

    pub fn files_configure(&mut self, layer: &LayerSurface, size: (u32, u32)) -> bool {
        if let Some(s) = self.loose_surface().filter(|s| &s.layer == layer) {
            s.resize(size);
            self.loose_draw();
            return true;
        }
        let Some(s) = self.files.surface.as_mut().filter(|s| &s.layer == layer) else { return false };
        s.resize(size);
        self.files_layout();
        self.files.mark_all();
        self.files_draw();
        true
    }

    pub fn files_scale(&mut self, surface: &WlSurface, factor: i32) {
        let Some(s) = self.files.surface.as_mut().filter(|s| s.layer.wl_surface() == surface && s.scale != factor) else { return };
        s.scale = factor;
        s.shadow.clear();
        self.files.icons.clear();
        self.files.mark_all();
        self.files_draw();
    }

    pub fn files_frame(&mut self, surface: &WlSurface) -> bool {
        if let Some(s) = self.loose_surface().filter(|s| s.layer.wl_surface() == surface) {
            s.frame_pending = false;
            self.loose_draw();
            return true;
        }
        let Some(s) = self.files.surface.as_mut().filter(|s| s.layer.wl_surface() == surface) else { return false };
        s.frame_pending = false;
        self.files_draw();
        true
    }

    pub fn files_closed(&mut self, layer: &LayerSurface) {
        self.files.surface.take_if(|s| &s.layer == layer);
        self.files.loose.take_if(|l| l.surface.as_ref().is_some_and(|s| &s.layer == layer));
    }

    /// Bildschirm weg: Fläche schließen, der nächste Blick legt sie auf dem neuen Hauptbildschirm an
    pub fn files_output_gone(&mut self, output: &WlOutput) {
        self.files.loose.take_if(|l| &l.output == output);
        if self.files.surface.take_if(|s| &s.output == output).is_some() {
            self.files.looked = None;
        }
    }

    /// Geänderten Ausschnitt zeichnen, höchstens einmal je Bild
    fn files_draw(&mut self) {
        let f = &mut self.files;
        let Some(mut s) = f.surface.take() else { return };
        if s.configured && !s.frame_pending && s.dirty.is_some() {
            for e in &f.entries {
                let key = (e.name.clone(), e.folder);
                if !f.icons.contains_key(&key) {
                    if let Some(pm) = deskfiles::icon(e, (ICON * s.scale) as u32) {
                        f.icons.insert(key, pm);
                    }
                }
            }
            s.flush(&mut self.pool, &self.qh, |r, k| f.paint(r, k));
        }
        f.surface = Some(s);
    }

    // ---- Zeiger ----------------------------------------------------------------------------

    pub fn files_pointer(&mut self, ev: &PointerEvent) {
        let pos = ev.position;
        let (ctrl, shift) = (self.ctrl, self.files.shift);
        let f = &mut self.files;
        match ev.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                if f.band.is_some() {
                    f.move_band(pos);
                } else if let Some(p) = f.press.as_ref().filter(|p| (pos.0 - p.at.0).hypot(pos.1 - p.at.1) >= DRAG) {
                    if p.name.is_some() {
                        self.files_drag();
                    } else {
                        let base = if ctrl || shift { f.sel.clone() } else { BTreeSet::new() };
                        f.band = Some(Band { start: p.at, at: p.at, base, ctrl });
                        f.set_hover(None);
                        f.move_band(pos);
                    }
                } else {
                    let over = f.at(pos);
                    f.set_hover(over);
                }
            }
            PointerEventKind::Leave { .. } => f.set_hover(None),
            PointerEventKind::Press { button: BTN_LEFT, serial, .. } => {
                self.menu = None;
                self.files_rename_end(true);
                let f = &mut self.files;
                f.serial = serial;
                let name = f.at(pos);
                let (mut single, mut toggle) = (false, false);
                if let Some(n) = &name {
                    let now = Instant::now();
                    let twice = f.click.take().is_some_and(|(t, m)| m == *n && now - t < DOUBLE);
                    if twice && !ctrl && !shift {
                        f.only(n);
                        self.files_draw();
                        return self.files_act(FileAct::Open);
                    }
                    f.click = Some((now, n.clone()));
                    if shift {
                        f.range(n, ctrl);
                    } else if f.sel.contains(n) {
                        // Erst beim Loslassen, damit sich mehrere gemeinsam ziehen lassen
                        (single, toggle) = (!ctrl, ctrl);
                    } else if ctrl {
                        let sel = f.sel.iter().cloned().chain([n.clone()]).collect();
                        f.set_sel(sel);
                        (f.anchor, f.cursor) = (Some(n.clone()), Some(n.clone()));
                    } else {
                        f.only(n);
                    }
                } else if !ctrl && !shift {
                    f.set_sel(BTreeSet::new());
                    (f.anchor, f.cursor) = (None, None);
                }
                f.press = Some(Press { at: pos, name, serial, single, toggle });
            }
            PointerEventKind::Release { button: BTN_LEFT, .. } => {
                f.end_band(true);
                if let Some(Press { name: Some(n), single, toggle, .. }) = f.press.take() {
                    if single {
                        f.only(&n);
                    } else if toggle {
                        let sel = f.sel.iter().filter(|m| **m != n).cloned().collect();
                        f.set_sel(sel);
                    }
                }
            }
            PointerEventKind::Press { button: BTN_RIGHT, serial, .. } => {
                self.files_rename_end(true);
                let f = &mut self.files;
                f.serial = serial;
                f.end_band(true);
                f.press = None;
                let Some(output) = f.surface.as_ref().map(|s| s.output.clone()) else { return };
                let at = (pos.0 as i32, pos.1 as i32);
                if let Some(n) = f.at(pos) {
                    if !f.sel.contains(&n) {
                        f.only(&n);
                    }
                    self.files_draw();
                    return self.files_menu(output, at);
                }
                f.set_sel(BTreeSet::new());
                self.files_draw();
                return self.desk_menu(output, at);
            }
            _ => return,
        }
        self.files_draw();
    }

    fn files_menu(&mut self, output: WlOutput, at: (i32, i32)) {
        let chosen = self.files.chosen();
        let [first, ..] = chosen[..] else { return };
        let one = chosen.len() == 1;
        let title = if one { first.label.clone() } else { tf!("{} Objekte", "{} items", chosen.len()) };
        let picture = one && deskfiles::kind(first) == "image";
        let mut rows = vec![(Row::item(tr("Öffnen")).with_glyph(Glyph::Open), FileAct::Open)];
        if one && !first.folder && first.app.is_none() {
            rows.push((Row::item(tr("Öffnen mit …")).with_glyph(Glyph::Open), FileAct::OpenWith));
        }
        if picture {
            rows.push((Row::item(tr("Als Hintergrund festlegen")).with_glyph(Glyph::Image), FileAct::Wallpaper));
        }
        rows.extend([
            (Row::item(tr("Kopieren")).with_glyph(Glyph::Copy), FileAct::Copy),
            (Row::item(tr("Ausschneiden")).with_glyph(Glyph::Scissors), FileAct::Cut),
        ]);
        if one {
            rows.push((Row::item(tr("Umbenennen")).with_glyph(Glyph::Pencil), FileAct::Rename));
        }
        let mut rows: Vec<_> = rows.into_iter().map(|(r, a)| (r, Some(Act::File(a)))).collect();
        rows.push((Row::Separator, None));
        rows.push((Row::danger(tr("In den Papierkorb")).with_glyph(Glyph::Trash), Some(Act::File(FileAct::Trash))));
        rows.push((Row::Separator, None));
        rows.push((Row::item(tr("Eigenschaften")).with_glyph(Glyph::Info), Some(Act::File(FileAct::Properties))));
        // Der Titel steht in einer Zeile fester Breite
        let c = Canvas::new(1.0, 1.0, 1.0);
        let title = c.ellipsize(&title, 13.0, Weight::SemiBold, nocta_shell::menu::WIDTH as f32 - 36.0);
        self.open_menu(output, at, title, rows);
    }

    /// Punkte für das Menü des freien Desktops
    pub fn files_desk_rows(&self) -> Vec<(Row, Option<Act>)> {
        let mut v = Vec::new();
        if self.files.dir.is_some() {
            if self.files.places.show {
                v.push((Row::item(tr("Neuer Ordner")).with_glyph(Glyph::FolderPlus), Some(Act::File(FileAct::NewFolder))));
                if self.files_can_paste() {
                    v.push((Row::item(tr("Einfügen")).with_glyph(Glyph::Paste), Some(Act::File(FileAct::Paste))));
                }
            }
            let label = if self.files.places.show { tr("Dateien ausblenden") } else { tr("Dateien anzeigen") };
            v.push((Row::item(label).with_glyph(Glyph::Eye), Some(Act::File(FileAct::Toggle))));
            v.push((Row::Separator, None));
        }
        v
    }

    fn files_can_paste(&self) -> bool {
        let offered = || self.files.device.as_ref()?.data().selection_offer();
        self.files.clip.is_some() || offered().is_some_and(|o| o.with_mime_types(|m| m.iter().any(|m| m == GNOME || m == URIS)))
    }

    // ---- Aktionen --------------------------------------------------------------------------

    pub fn files_act(&mut self, a: FileAct) {
        match a {
            FileAct::Open => {
                for e in self.files.chosen() {
                    open(e);
                }
            }
            FileAct::OpenWith => {
                if let Some(p) = self.files.paths().first().and_then(|p| p.to_str()) {
                    live::spawn("nocta-files", &["--open-with", p]);
                }
            }
            FileAct::Properties => {
                let paths = self.files.paths();
                let args: Vec<&str> = std::iter::once("--properties").chain(paths.iter().filter_map(|p| p.to_str())).collect();
                live::spawn("nocta-files", &args);
            }
            FileAct::Wallpaper => {
                if let Some(p) = self.files.paths().first().and_then(|p| p.to_str()) {
                    live::spawn("nocta-ctl", &["wallpaper", "use", "all", p]);
                }
            }
            FileAct::Rename => {
                if let [e] = self.files.chosen()[..] {
                    let (name, caret) = (e.name.clone(), stem(&e.name));
                    self.files.mark_tile(&name);
                    self.files.mark_full_name();
                    self.files.rename = Some(Rename { text: Note { text: name.clone(), caret }, name, fresh: true });
                    self.files_keyboard(true);
                }
            }
            FileAct::Copy | FileAct::Cut => self.files_copy(a == FileAct::Cut),
            FileAct::Trash => {
                let paths = self.files.paths();
                let failed = deskfiles::trash(&paths);
                if failed > 0 {
                    complain(&tf!(
                        "{failed} von {} Objekten konnten nicht in den Papierkorb",
                        "{failed} of {} items could not be moved to the trash",
                        paths.len()
                    ));
                }
                self.files_reload();
            }
            FileAct::NewFolder => {
                let Some(dir) = self.files.dir.clone() else { return };
                match deskfiles::make_folder(&dir) {
                    Ok(p) => {
                        self.files_reload();
                        if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                            self.files.only(n);
                            self.files_act(FileAct::Rename);
                        }
                    }
                    Err(_) => complain(tr("Ordner konnte nicht angelegt werden")),
                }
            }
            FileAct::Paste => self.files_paste(),
            FileAct::Toggle => {
                self.files.places.show = !self.files.places.show;
                self.files_reload();
            }
        }
        self.files_draw();
    }

    /// Beim Umbenennen gehört die Tastatur dem Namensfeld, auch wenn vorher ein Menü sie hatte
    fn files_keyboard(&mut self, hold: bool) {
        if let Some(s) = &self.files.surface {
            s.layer.set_keyboard_interactivity(if hold { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::OnDemand });
            s.layer.commit();
        }
    }

    /// Tastatur weg (Klick in ein Fenster): Der getippte Name gilt
    pub fn files_unfocus(&mut self) {
        if std::mem::take(&mut self.files.focused) {
            self.files_rename_end(true);
        }
    }

    fn files_rename_end(&mut self, keep: bool) {
        let Some(r) = self.files.rename.take() else { return };
        self.files.mark_tile(&r.name);
        self.files.mark_full_name();
        self.files_keyboard(false);
        if !keep || r.text.text.trim() == r.name {
            return self.files_draw();
        }
        let Some(path) = self.files.entry(&r.name).map(|e| e.path.clone()) else { return };
        match deskfiles::rename(&path, &r.text.text) {
            Some(p) => {
                let new = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
                // Der Platz zieht mit um
                if let Some(c) = self.files.cells.get(&r.name).copied() {
                    self.files.places.cells.remove(&r.name);
                    self.files.places.cells.insert(new.clone(), c);
                }
                self.files_reload();
                self.files.only(&new);
            }
            None => complain(tr("Name ist vergeben oder ungültig")),
        }
        self.files_draw();
    }

    fn files_copy(&mut self, cut: bool) {
        let paths = self.files.paths();
        let (Some(m), Some(d), false) = (&self.files.manager, &self.files.device, paths.is_empty()) else { return };
        let source = m.create_copy_paste_source(&self.qh, mimes(&paths, cut));
        source.set_selection(d, self.files.serial);
        self.files.clip = Some(Clip { source, paths, cut });
        self.files.mark_all();
    }

    fn files_paste(&mut self) {
        let Some(dir) = self.files.dir.clone() else { return };
        let tx = self.files.tx.clone();
        let run = move |(paths, cut): (Vec<PathBuf>, bool)| {
            let (done, failed) = deskfiles::paste(&paths, &dir, cut);
            let _ = tx.send(Msg::Pasted { done, failed, at: None, offer: None, clear: cut });
        };
        if let Some(c) = &self.files.clip {
            let own = (c.paths.clone(), c.cut);
            std::thread::spawn(move || run(own));
            return;
        }
        let Some(o) = self.files.device.as_ref().and_then(|d| d.data().selection_offer()) else { return };
        let Some(mime) = [GNOME, URIS].into_iter().find(|m| o.with_mime_types(|l| l.iter().any(|x| x == m))) else { return };
        if let Ok(pipe) = o.receive(mime.into()) {
            std::thread::spawn(move || read_files(pipe).map(run));
        }
    }

    pub fn files_msg(&mut self, m: Msg) {
        match m {
            Msg::Offered(paths) => {
                let Some(i) = &mut self.files.incoming else { return };
                i.paths = Some(paths);
                if i.dropped {
                    self.files_dropped();
                } else {
                    self.files_offer();
                }
            }
            Msg::Pasted { done, failed, at, offer, clear } => {
                if let Some(o) = offer {
                    o.finish();
                    o.destroy();
                }
                if failed > 0 {
                    complain(&tf!("{failed} Objekte ließen sich nicht übertragen", "{failed} items could not be transferred"));
                }
                if clear && failed == 0 {
                    if let Some(d) = &self.files.device {
                        d.unset_selection(self.files.serial);
                    }
                    self.files.clip = None;
                }
                let f = &mut self.files;
                let new: Vec<String> = done
                    .iter()
                    .filter(|p| p.parent() == f.dir.as_deref())
                    .filter_map(|p| Some(p.file_name()?.to_str()?.to_string()))
                    .collect();
                if let Some(at) = at {
                    let mut used: Vec<Cell> = f.cells.values().copied().collect();
                    for n in &new {
                        if let Some(c) = deskfiles::nearest(at, f.area, |c| used.contains(&c)) {
                            used.push(c);
                            f.places.cells.insert(n.clone(), c);
                        }
                    }
                }
                self.files_reload();
                if !new.is_empty() {
                    self.files.set_sel(new.into_iter().collect());
                }
                self.files_draw();
            }
        }
    }

    // ---- Tastatur --------------------------------------------------------------------------

    pub fn files_key(&mut self, ev: KeyEvent) {
        if self.files.rename.is_some() {
            return self.files_rename_key(ev);
        }
        let f = &mut self.files;
        match ev.keysym {
            Keysym::Escape if f.band.is_some() => {
                f.end_band(false);
                f.press = None;
            }
            Keysym::Escape => f.set_sel(BTreeSet::new()),
            Keysym::Return | Keysym::KP_Enter => return self.files_act(FileAct::Open),
            Keysym::Delete => return self.files_act(FileAct::Trash),
            Keysym::F2 => return self.files_act(FileAct::Rename),
            Keysym::a | Keysym::A if self.ctrl => {
                let all = f.entries.iter().map(|e| e.name.clone()).collect();
                f.set_sel(all);
            }
            Keysym::c if self.ctrl => return self.files_act(FileAct::Copy),
            Keysym::x if self.ctrl => return self.files_act(FileAct::Cut),
            Keysym::v if self.ctrl => return self.files_act(FileAct::Paste),
            Keysym::N | Keysym::n if self.ctrl && f.shift => return self.files_act(FileAct::NewFolder),
            Keysym::Left | Keysym::Right | Keysym::Up | Keysym::Down => {
                let (dx, dy) = match ev.keysym {
                    Keysym::Left => (-1, 0),
                    Keysym::Right => (1, 0),
                    Keysym::Up => (0, -1),
                    _ => (0, 1),
                };
                if let Some(n) = f.neighbour(dx, dy) {
                    if f.shift {
                        f.range(&n, false);
                    } else {
                        f.only(&n);
                    }
                }
            }
            _ => return,
        }
        self.files_draw();
    }

    fn files_rename_key(&mut self, ev: KeyEvent) {
        let Some(r) = &mut self.files.rename else { return };
        let fresh = std::mem::take(&mut r.fresh);
        // Markierten Namen ersetzen: alles vor der Endung weg
        let clear = |n: &mut Note| {
            n.text = n.text.chars().skip(n.caret).collect();
            n.caret = 0;
        };
        match ev.keysym {
            Keysym::Return | Keysym::KP_Enter => return self.files_rename_end(true),
            Keysym::Escape => return self.files_rename_end(false),
            Keysym::BackSpace | Keysym::Delete if fresh => clear(&mut r.text),
            Keysym::BackSpace => r.text.backspace(),
            Keysym::Delete => r.text.delete(),
            Keysym::Left => r.text.step(-1),
            Keysym::Right => r.text.step(1),
            Keysym::Home => r.text.line_end(-1),
            Keysym::End => r.text.line_end(1),
            _ => {
                let typed = ev.utf8.filter(|_| !self.ctrl).map(|t| t.replace(|c: char| c.is_control() || c == '/', "")).unwrap_or_default();
                if typed.is_empty() {
                    r.fresh = fresh;
                    return;
                }
                if fresh {
                    clear(&mut r.text);
                }
                r.text.insert(&typed);
            }
        }
        let name = r.name.clone();
        self.files.mark_tile(&name);
        self.files_draw();
    }

    // ---- Ziehen und Ablegen ----------------------------------------------------------------

    fn files_drag(&mut self) {
        let f = &mut self.files;
        let Some(Press { name: Some(name), serial, .. }) = f.press.take() else { return };
        let (paths, names): (Vec<_>, Vec<_>) = f.chosen().iter().map(|e| (e.path.clone(), e.name.clone())).unzip();
        let (Some(m), Some(d), Some(s)) = (&f.manager, &f.device, &f.surface) else { return };
        let Some(from) = f.cells.get(&name).copied().filter(|_| !paths.is_empty()) else { return };
        let k = s.scale;
        let source = m.create_drag_and_drop_source(&self.qh, mimes(&paths, false), DndAction::Copy | DndAction::Move);
        let icon = self.compositor.create_surface(&self.qh);
        source.start_drag(d, s.layer.wl_surface(), Some(&icon), serial);
        // Zugbild: Symbol der gegriffenen Datei, bei mehreren mit Anzahl
        let side = ICON as f32 + 12.0;
        let mut c = Canvas::new(side, side, k as f32);
        if let Some(pm) = f.entry(&name).and_then(|e| f.icons.get(&(name.clone(), e.folder))) {
            let at = Rect::new(0.0, 10.0, ICON as f32, ICON as f32);
            if names.len() > 1 {
                c.image(pm, Rect::new(at.x + 6.0, at.y - 6.0, at.w, at.h), 0.0, 0.5);
            }
            c.image(pm, at, 0.0, 1.0);
        }
        if names.len() > 1 {
            let n = if names.len() > 99 { "99+".to_string() } else { names.len().to_string() };
            let w = (c.width(&n, 11.0, Weight::SemiBold) + 10.0).max(18.0);
            c.rrect(Rect::new(side - w, 0.0, w, 18.0), 9.0, tokens().color("accent"));
            c.center(&n, 11.0, Weight::SemiBold, side - w / 2.0, 9.0, tokens().color("text-on-accent"));
        }
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let px = c.into_argb();
        if let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) {
            canvas[..px.len()].copy_from_slice(&px);
            icon.set_buffer_scale(k);
            icon.damage_buffer(0, 0, w, h);
            if icon.version() >= 5 {
                icon.offset(-ICON / 2, -ICON / 2 - 10);
            }
            // Das Zugbild fängt keine Klicks
            if let Ok(r) = Region::new(&self.compositor) {
                icon.set_input_region(Some(r.wl_region()));
            }
            if buffer.attach_to(&icon).is_ok() {
                icon.commit();
            }
        }
        f.click = None;
        f.set_hover(None);
        f.drag = Some(Drag { source, names, paths, from, _icon: icon });
    }

    fn drag_offer(&self) -> Option<DragOffer> {
        self.files.device.as_ref()?.data().drag_offer()
    }

    /// Dem anderen Programm sagen, was beim Loslassen geschähe
    fn files_offer(&mut self) {
        let f = &self.files;
        let (Some(i), Some(o)) = (&f.incoming, self.drag_offer()) else { return };
        let dest = f.folder_at(i.at).filter(|_| i.here).map(|e| e.path.clone()).or(f.dir.clone());
        let paths = if i.own { f.drag.as_ref().map(|d| &d.paths) } else { i.paths.as_ref() };
        let stay = i.own && dest == f.dir;
        let mv = stay || dest.zip(paths).is_some_and(|(d, p)| deskfiles::same_disk(p, &d));
        o.set_actions(DndAction::Copy | DndAction::Move, if mv { DndAction::Move } else { DndAction::Copy });
    }

    /// Gezogene Dateien über dem Desktop: Ordner darunter hervorheben
    fn files_over(&mut self, x: f64, y: f64) {
        let Some(i) = &mut self.files.incoming else { return };
        i.at = (x, y);
        let here = i.here;
        let to = self.files.folder_at((x, y)).filter(|_| here).map(|e| e.name.clone());
        if to != self.files.target {
            self.files.set_target(to);
            self.files_offer();
            self.files_draw();
        }
    }

    /// Losgelassen, und die Dateien sind bekannt
    fn files_dropped(&mut self) {
        let Some(offer) = self.drag_offer() else { return };
        let Some(i) = self.files.incoming.take() else { return };
        let f = &mut self.files;
        f.set_target(None);
        let action = offer.selected_action;
        let into = f.folder_at(i.at).filter(|_| i.here).map(|e| e.path.clone());
        let own = i.own.then(|| f.drag.take()).flatten();
        let paths = own.as_ref().map(|d| d.paths.clone()).or(i.paths).unwrap_or_default();
        if action.is_empty() || paths.is_empty() {
            offer.destroy();
            return self.files_draw();
        }
        let mv = action.contains(DndAction::Move);
        let cell = (i.here && into.is_none()).then(|| f.area.cell_at(i.at.0, i.at.1));
        if let (Some(d), Some(to), true) = (&own, cell, mv) {
            // Nur den Platz auf dem Desktop ändern
            let by = (to.0 - d.from.0, to.1 - d.from.1);
            let shown = f.cells.clone();
            f.places.shift(&shown, &d.names, by, f.area, |_| false);
            offer.finish();
            offer.destroy();
            self.files_layout();
            return self.files_draw();
        }
        let Some(dir) = into.or(f.dir.clone()) else { return offer.destroy() };
        let tx = f.tx.clone();
        std::thread::spawn(move || {
            let (done, failed) = deskfiles::paste(&paths, &dir, mv);
            let _ = tx.send(Msg::Pasted { done, failed, at: cell, offer: Some(offer), clear: false });
        });
        self.files_draw();
    }
}

impl Files {
    /// Nächste Datei in Pfeilrichtung: erst in derselben Reihe oder Spalte, sonst die nächstliegende
    fn neighbour(&self, dx: i32, dy: i32) -> Option<String> {
        let Some(c) = self.cursor.as_ref().and_then(|n| self.cells.get(n)) else {
            return self.cells.iter().min_by_key(|(_, c)| **c).map(|(n, _)| n.clone());
        };
        let along = |o: &Cell| (o.0 - c.0) * dx + (o.1 - c.1) * dy;
        let aside = |o: &Cell| ((o.0 - c.0) * dy).abs() + ((o.1 - c.1) * dx).abs();
        self.cells.iter().filter(|(_, o)| along(o) > 0).min_by_key(|(_, o)| (aside(o) * 100 + along(o), **o)).map(|(n, _)| n.clone())
    }
}

/// Rasterfläche in dem Bereich, den Leiste und Dock frei lassen
fn inner(u: Area) -> Area {
    Area { x: u.x + 12, y: u.y + 8, w: u.w - 24, h: u.h - 12 }
}

fn covered(area: Area, widgets: &[Rect]) -> impl Fn(Cell) -> bool + '_ {
    move |c| {
        let (x, y) = area.origin(c);
        let r = Rect::new(x as f32, y as f32, CELL.0 as f32, CELL.1 as f32).grow(-INSET);
        widgets.iter().any(|w| touches(*w, r))
    }
}

fn open(e: &Entry) {
    let Some(path) = e.path.to_str() else { return };
    let ok = if let Some(a) = &e.app {
        nocta_shell::desktop::launch(a).is_ok()
    } else if e.folder {
        live::spawn("nocta-files", &[path])
    } else {
        // Dieselbe Zuordnung wie im Dateimanager (D-166), ohne passende App fragt er
        live::spawn("nocta-files", &["--open", path])
    };
    if !ok {
        complain(tr("Ließ sich nicht öffnen"));
    }
}

fn mimes(paths: &[PathBuf], cut: bool) -> Vec<&'static str> {
    let mut v = vec![URIS, GNOME, PLAIN[0], PLAIN[1]];
    if cut {
        v.push(KDE_CUT);
    }
    // Ordner nimmt das Dateiportal nicht überall an
    if paths.iter().all(|p| p.is_file()) && Path::new("/usr/libexec/xdg-document-portal").exists() {
        v.push(PORTAL);
    }
    v
}

impl DataDeviceHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64, surface: &WlSurface) {
        let Some(o) = self.drag_offer() else { return };
        let here = self.files.owns(surface);
        let desk = here || self.desks.iter().any(|d| d.layer.wl_surface() == surface);
        let own = self.files.drag.is_some();
        let files = o.with_mime_types(|m| m.iter().any(|m| m == URIS));
        if !desk || !files || self.files.dir.is_none() || !self.files.places.show {
            o.accept_mime_type(o.serial, None);
            o.set_actions(DndAction::empty(), DndAction::empty());
            return;
        }
        o.accept_mime_type(o.serial, Some(URIS.into()));
        self.files.incoming = Some(Incoming { own, paths: None, at: (x, y), here, dropped: false });
        self.files_offer();
        if !own {
            if let Ok(pipe) = o.receive(URIS.into()) {
                let tx = self.files.tx.clone();
                std::thread::spawn(move || tx.send(Msg::Offered(read_files(pipe).map(|f| f.0).unwrap_or_default())));
            }
        }
        self.files_over(x, y);
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.files.incoming.take_if(|i| !i.dropped);
        self.files.set_target(None);
        self.files_draw();
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        self.files_over(x, y);
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        let Some(i) = &mut self.files.incoming else { return };
        i.dropped = true;
        if i.own || i.paths.is_some() {
            self.files_dropped();
        }
    }
}

impl DataOfferHandler for App {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
}

impl DataSourceHandler for App {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}

    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource, mime: String, fd: WritePipe) {
        let f = &self.files;
        let drag = f.drag.as_ref().filter(|d| d.source.inner() == source).map(|d| (d.paths.clone(), false));
        let clip = || f.clip.as_ref().filter(|c| c.source.inner() == source).map(|c| (c.paths.clone(), c.cut));
        let Some((paths, cut)) = drag.or_else(clip) else { return };
        std::thread::spawn(move || {
            let mut fd = std::fs::File::from(std::os::fd::OwnedFd::from(fd));
            let data = if mime == PORTAL {
                deskfiles::portal_key(&paths).inspect_err(|e| eprintln!("nocta-widgets: Dateiportal: {e}")).unwrap_or_default()
            } else {
                deskfiles::data_for(&mime, &paths, cut)
            };
            let _ = fd.write_all(data.as_bytes());
        });
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.files.drag.take_if(|d| d.source.inner() == source);
        if self.files.clip.take_if(|c| c.source.inner() == source).is_some_and(|c| c.cut) {
            self.files.mark_all();
            self.files_draw();
        }
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.files.drag.take_if(|d| d.source.inner() == source);
    }

    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

delegate_data_device!(App);
