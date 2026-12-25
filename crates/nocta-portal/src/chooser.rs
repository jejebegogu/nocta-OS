//! Auswahl „Was möchtest du teilen?“: Bildschirme und Fenster mit Vorschaubild.
//!
//! Eigener Prozess (`nocta-portal auswahl ARTEN APP`), damit der Dienst weiterläuft, falls hier
//! etwas schiefgeht. Die Vorschaubilder holt ein Thread nacheinander; das Fenster ist sofort da.
//! Bedienung: Klick wählt, Doppelklick oder „Teilen“ teilt; Pfeiltasten, Tab, Enter, Esc.

use crate::wl::{Capture, Pick, Shot, SCREEN, WINDOW};
use nocta_design::tokens;
use nocta_i18n::{tf, tr};
use nocta_shell::canvas::{fade, hit_at, mix, Canvas, Fx, Rect, Ui};
use nocta_shell::text::Weight;
use nocta_shell::{desktop, icons};
use smithay_client_toolkit::reexports::calloop::{channel, EventLoop};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_pointer, delegate_registry, delegate_seat,
    delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers},
        pointer::{CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

const W: f32 = 736.0;
const H: f32 = 520.0;
const PAD: f32 = 24.0;
const GAP: f32 = 14.0;
const COLS: usize = 3;
const CARD_W: f32 = (W - 2.0 * PAD - 2.0 * GAP) / 3.0;
const IMAGE_H: f32 = CARD_W * 9.0 / 16.0;
const CARD_H: f32 = IMAGE_H + 40.0;
const FOOT: f32 = 76.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const BTN_LEFT: u32 = 0x110;

struct Item {
    pick: Pick,
    title: String,
    icon: Option<Pixmap>,
    thumb: Option<Pixmap>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hit {
    Tab(u32),
    Card(usize),
    Cancel,
    Share,
}

/// Inhalt der Auswahl, unabhängig vom Fenster
struct View {
    app: String,
    types: u32,
    tab: u32,
    items: Vec<Item>,
    selected: Option<usize>,
    scroll: f32,
    fx: Fx<Hit>,
    hits: Vec<(Rect, Hit)>,
}

/// None = noch offen, Some(None) = abgebrochen
type Done = Option<Option<Pick>>;

impl View {
    fn new(app: String, types: u32, items: Vec<Item>) -> View {
        let tab = if types & SCREEN != 0 { SCREEN } else { WINDOW };
        let mut v = View { app, types, tab, items, selected: None, scroll: 0.0, fx: Fx::default(), hits: Vec::new() };
        v.open(tab);
        v
    }

    /// Nummern der Einträge auf der offenen Seite
    fn shown(&self) -> Vec<usize> {
        let screen = self.tab == SCREEN;
        (0..self.items.len()).filter(|i| matches!(self.items[*i].pick, Pick::Screen(_)) == screen).collect()
    }

    fn open(&mut self, tab: u32) {
        (self.tab, self.scroll) = (tab, 0.0);
        // Gibt es nur eins, ist die Wahl klar; geteilt wird trotzdem erst auf „Teilen“
        self.selected = Some(self.shown()).filter(|s| s.len() == 1).map(|s| s[0]);
    }

    fn top(&self) -> f32 {
        if self.types == SCREEN | WINDOW {
            142.0
        } else {
            92.0
        }
    }

    fn max_scroll(&self) -> f32 {
        let rows = self.shown().len().div_ceil(COLS) as f32;
        (rows * (CARD_H + GAP) - GAP + 8.0 - (H - FOOT - self.top())).max(0.0)
    }

    fn scroll_by(&mut self, d: f32) {
        self.scroll = (self.scroll + d).clamp(0.0, self.max_scroll());
    }

    fn click(&mut self, h: Hit, double: bool) -> Done {
        match h {
            Hit::Tab(t) if t != self.tab => self.open(t),
            Hit::Tab(_) => {}
            Hit::Card(i) => {
                self.selected = Some(i);
                if double {
                    return self.share();
                }
            }
            Hit::Cancel => return Some(None),
            Hit::Share => return self.share(),
        }
        None
    }

    fn share(&self) -> Done {
        self.selected.map(|i| Some(self.items[i].pick.clone()))
    }

    /// Auswahl um `d` Karten weiter
    fn step(&mut self, d: i32) {
        let s = self.shown();
        if s.is_empty() {
            return;
        }
        let at = self.selected.and_then(|i| s.iter().position(|x| *x == i));
        let n = at.map_or(0, |a| (a as i32 + d).clamp(0, s.len() as i32 - 1) as usize);
        self.selected = Some(s[n]);
        // Gewählte Karte ins Bild holen
        let y = (n / COLS) as f32 * (CARD_H + GAP);
        let room = H - FOOT - self.top();
        self.scroll = self.scroll.clamp((y + CARD_H + 8.0 - room).max(0.0), y.max(0.0)).min(self.max_scroll());
    }

    fn key(&mut self, k: Keysym) -> Done {
        match k {
            Keysym::Escape => return Some(None),
            Keysym::Return | Keysym::KP_Enter => return self.share(),
            Keysym::Left => self.step(-1),
            Keysym::Right => self.step(1),
            Keysym::Up => self.step(-(COLS as i32)),
            Keysym::Down => self.step(COLS as i32),
            Keysym::Tab | Keysym::ISO_Left_Tab if self.types == SCREEN | WINDOW => self.open(SCREEN + WINDOW - self.tab),
            _ => {}
        }
        None
    }

    fn draw(&mut self, k: f32) -> Canvas {
        let t = tokens();
        let ty = &t.typography;
        let (ink, soft) = (t.color("text-primary"), t.color("text-secondary"));
        let top = self.top();
        let shown = self.shown();
        self.fx.begin();

        // Karten zuerst: Was beim Rollen übersteht, wird danach weggewischt
        let mut c = Canvas::new(W, H, k);
        let mut ui = Ui { c: &mut c, fx: &mut self.fx, hits: Vec::new() };
        let mut cards = Vec::new();
        for (n, &i) in shown.iter().enumerate() {
            let x = PAD + (n % COLS) as f32 * (CARD_W + GAP);
            let y = top + 4.0 + (n / COLS) as f32 * (CARD_H + GAP) - self.scroll;
            let r = Rect::new(x, y, CARD_W, CARD_H);
            if y + CARD_H < top || y > H - FOOT {
                continue;
            }
            // Klickfläche nur im sichtbaren Teil
            let (y0, y1) = (y.max(top), (y + CARD_H).min(H - FOOT));
            cards.push((Rect::new(x, y0, CARD_W, y1 - y0), Hit::Card(i)));
            let (hv, pr) = (ui.fx.hovered(Hit::Card(i)), ui.fx.press(Hit::Card(i)));
            let on = self.selected == Some(i);
            let r = r.scaled(1.0 + 0.012 * hv - 0.02 * pr);
            ui.c.rrect(r, 14.0, if on { t.color("state-selected") } else { fade(ink, 0.06 + 0.06 * hv) });
            let img = Rect::new(r.x + 6.0, r.y + 6.0, r.w - 12.0, IMAGE_H - 6.0);
            ui.c.rrect(img, 9.0, t.color("surface-sunken"));
            let it = &self.items[i];
            if let Some(p) = &it.thumb {
                // Ganz zeigen, nicht beschneiden: Breitbild bleibt Breitbild
                let s = (img.w / p.width() as f32).min(img.h / p.height() as f32);
                let (w, h) = (p.width() as f32 * s, p.height() as f32 * s);
                ui.c.image(p, Rect::new(img.cx() - w / 2.0, img.cy() - h / 2.0, w, h), 7.0_f32.min(h / 2.0), 1.0);
            }
            let ly = r.y + r.h - 17.0;
            let mut lx = r.x + 10.0;
            if let Some(p) = &it.icon {
                ui.c.image(p, Rect::new(lx, ly - 9.0, 18.0, 18.0), 4.0, 1.0);
                lx += 25.0;
            }
            let label = ui.c.ellipsize(&it.title, ty.size_body as f32, Weight::Medium, r.x + r.w - 10.0 - lx);
            ui.c.text(&label, ty.size_body as f32, Weight::Medium, lx, ly, ink);
            if on || hv > 0.001 {
                let line = if on { t.color("accent") } else { fade(ink, 0.25 * hv) };
                ui.c.outline(r, 14.0, if on { 2.0 } else { 1.0 }, line);
            }
        }
        if shown.is_empty() {
            let msg = if self.tab == SCREEN { tr("Kein Bildschirm gefunden") } else { tr("Gerade ist kein Fenster offen") };
            ui.c.center(msg, ty.size_body_lg as f32, Weight::Medium, W / 2.0, (top + H - FOOT) / 2.0, soft);
        }
        clear_rows(ui.c, 0.0, top);
        clear_rows(ui.c, H - FOOT, H);
        ui.hits.extend(cards);

        ui.c.text(tr("Was möchtest du teilen?"), ty.size_headline as f32, Weight::SemiBold, PAD, 36.0, ink);
        let who = if self.app.is_empty() { tr("Eine App").to_string() } else { self.app.clone() };
        let sub = ui.c.ellipsize(
            &tf!("{who} zeigt anderen, was du hier auswählst.", "{who} shows others what you select here."),
            ty.size_body as f32,
            Weight::Medium,
            W - 2.0 * PAD,
        );
        ui.c.text(&sub, ty.size_body as f32, Weight::Medium, PAD, 64.0, soft);

        if self.types == SCREEN | WINDOW {
            let bar = Rect::new(PAD, 88.0, 2.0 * 132.0 + 8.0, 40.0);
            ui.c.rrect(bar, 20.0, fade(t.color("surface-sunken"), 0.55));
            let m = &t.motion;
            let slide = ui.fx.glide("tab", if self.tab == SCREEN { 0.0 } else { 1.0 }, m.slow, m.ease_out);
            ui.c.rrect(Rect::new(bar.x + 4.0 + 132.0 * slide, bar.y + 4.0, 132.0, 32.0), 16.0, fade(ink, 0.16));
            for (n, (label, tab)) in [(tr("Bildschirme"), SCREEN), (tr("Fenster"), WINDOW)].into_iter().enumerate() {
                let r = Rect::new(bar.x + 4.0 + 132.0 * n as f32, bar.y + 4.0, 132.0, 32.0);
                ui.zone(r, Hit::Tab(tab));
                let hv = ui.fx.hovered(Hit::Tab(tab));
                let color = if tab == self.tab { ink } else { mix(soft, ink, hv) };
                ui.c.center(label, ty.size_body as f32, Weight::SemiBold, r.cx(), r.cy(), color);
            }
        }
        let by = H - FOOT + (FOOT - 36.0) / 2.0;
        ui.pill(Rect::new(W - PAD - 110.0 - 10.0 - 120.0, by, 120.0, 36.0), tr("Abbrechen"), Hit::Cancel, false);
        let share = Rect::new(W - PAD - 110.0, by, 110.0, 36.0);
        if self.selected.is_some() {
            ui.pill(share, tr("Teilen"), Hit::Share, true);
        } else {
            ui.c.rrect(share, 18.0, fade(ink, 0.06));
            ui.c.center(tr("Teilen"), ty.size_body as f32, Weight::SemiBold, share.cx(), share.cy(), t.color("text-tertiary"));
        }
        self.hits = ui.hits;
        c
    }
}

/// Zeilen von `y0` bis `y1` wieder durchsichtig machen
fn clear_rows(c: &mut Canvas, y0: f32, y1: f32) {
    let row = c.pm.width() as usize * 4;
    let (a, b) = ((y0 * c.k) as usize, ((y1 * c.k).ceil() as usize).min(c.pm.height() as usize));
    c.pm.data_mut()[a * row..b * row].fill(0);
}

/// Aufnahme auf höchstens `max` Pixel Breite verkleinern (Mittelwert, damit Schrift nicht flimmert)
fn thumbnail(px: &[u8], (w, h): (u32, u32), max: u32) -> Option<Pixmap> {
    let f = w.max(h * 16 / 9).div_ceil(max).max(1);
    let (tw, th) = ((w / f).max(1), (h / f).max(1));
    let mut out = Pixmap::new(tw, th)?;
    for (i, p) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (x0, y0) = (i as u32 % tw * f, i as u32 / tw * f);
        let (mut sum, mut n) = ([0u32; 3], 0);
        for y in y0..(y0 + f).min(h) {
            for x in x0..(x0 + f).min(w) {
                let s = ((y * w + x) * 4) as usize;
                (0..3).for_each(|c| sum[c] += px[s + c] as u32);
                n += 1;
            }
        }
        let n = n.max(1);
        p.copy_from_slice(&[(sum[2] / n) as u8, (sum[1] / n) as u8, (sum[0] / n) as u8, 255]);
    }
    Some(out)
}

fn app_named<'a>(apps: &'a [desktop::App], id: &str) -> Option<&'a desktop::App> {
    apps.iter().filter_map(|a| Some((a.match_rank(id)?, a))).min_by_key(|(r, _)| *r).map(|(_, a)| a)
}

fn items(cap: &Capture, types: u32, apps: &[desktop::App]) -> Vec<Item> {
    let mut v = Vec::new();
    if types & SCREEN != 0 {
        for (n, s) in cap.state.screens.iter().enumerate() {
            let title = tf!("Bildschirm {} · {} × {}", "Display {} · {} × {}", n + 1, s.size.0, s.size.1);
            v.push(Item { pick: Pick::Screen(s.name.clone()), title, icon: None, thumb: None });
        }
    }
    if types & WINDOW != 0 {
        for w in &cap.state.windows {
            let app = app_named(apps, &w.app_id);
            let name = app.map_or(w.app_id.as_str(), |a| a.name.as_str());
            let title = if w.title.trim().is_empty() { name.to_string() } else { w.title.clone() };
            let icon = Some(icons::for_app(app.map_or("", |a| a.icon.as_str()), name, 36));
            v.push(Item { pick: Pick::Window(w.id.clone()), title, icon, thumb: None });
        }
    }
    v
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    layer: LayerSurface,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<ThemedPointer>,
    cursor: Option<CursorIcon>,
    at: Option<(f32, f32)>,
    last_click: Option<(Hit, Instant)>,
    k: i32,
    configured: bool,
    waiting: bool,
    dirty: bool,
    view: View,
    done: Done,
}

impl App {
    fn draw(&mut self, qh: &QueueHandle<App>) {
        if !self.configured || self.waiting || !self.dirty {
            return;
        }
        let c = self.view.draw(self.k as f32);
        let (w, h) = (c.pm.width() as i32, c.pm.height() as i32);
        let Ok((buffer, px)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        px.copy_from_slice(&c.into_argb());
        let s = self.layer.wl_surface();
        s.set_buffer_scale(self.k);
        s.damage_buffer(0, 0, w, h);
        if buffer.attach_to(s).is_err() {
            return;
        }
        s.frame(qh, s.clone());
        self.layer.commit();
        self.waiting = true;
        self.dirty = self.view.fx.moving;
    }

    fn hit(&self) -> Option<Hit> {
        self.at.and_then(|(x, y)| hit_at(&self.view.hits, x, y)).map(|(_, h)| h)
    }

    fn hover(&mut self) {
        let h = self.hit();
        if self.view.fx.hover != h {
            self.view.fx.hover = h;
            self.dirty = true;
        }
    }

    fn update_cursor(&mut self, conn: &Connection) {
        let want = if self.hit().is_some() { CursorIcon::Pointer } else { CursorIcon::Default };
        if self.at.is_some() && self.cursor != Some(want) {
            if let Some(p) = &self.pointer {
                if p.set_cursor(conn, want).is_ok() {
                    self.cursor = Some(want);
                }
            }
        }
    }
}

/// Auswahl zeigen. None = abgebrochen.
pub fn run(types: u32, app_id: &str) -> Result<Option<Pick>, Box<dyn std::error::Error>> {
    nocta_design::motion::set_area("shell");
    let mut cap = Capture::connect()?;
    let apps = desktop::load_all();
    let list = items(&cap, types, &apps);
    let name = app_named(&apps, app_id).map_or(app_id.to_string(), |a| a.name.clone());
    let picks: Vec<Pick> = list.iter().map(|i| i.pick.clone()).collect();
    let view = View::new(name, types, list);

    // Bildschirme aufnehmen, bevor die Auswahl selbst darauf liegt: Sie erscheint erst danach
    let (tx, rx) = channel::channel::<(usize, Pixmap)>();
    let small = |s: &Shot| thumbnail(s.pixels(), s.size, CARD_W as u32 * 2);
    let (screens, windows): (Vec<_>, Vec<_>) = picks.into_iter().enumerate().partition(|(_, p)| matches!(p, Pick::Screen(_)));
    for (i, p) in &screens {
        if let Some(t) = cap.grab(p).ok().and_then(|s| small(&s)) {
            let _ = tx.send((*i, t));
        }
    }
    std::thread::spawn(move || {
        for (i, p) in windows {
            if let Some(t) = cap.grab(&p).ok().and_then(|s| thumbnail(s.pixels(), s.size, CARD_W as u32 * 2)) {
                if tx.send((i, t)).is_err() {
                    return;
                }
            }
        }
    });

    let conn = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init(&conn)?;
    let qh: QueueHandle<App> = queue.handle();
    let shm = Shm::bind(&globals, &qh)?;
    let compositor = CompositorState::bind(&globals, &qh)?;
    let shell = LayerShell::bind(&globals, &qh)?;
    let layer = shell.create_layer_surface(&qh, compositor.create_surface(&qh), Layer::Overlay, Some("nocta-share"), None);
    layer.set_size(W as u32, H as u32);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.commit();
    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        compositor,
        pool: SlotPool::new((W * H) as usize * 8, &shm)?,
        shm,
        layer,
        keyboard: None,
        pointer: None,
        cursor: None,
        at: None,
        last_click: None,
        k: 1,
        configured: false,
        waiting: false,
        dirty: true,
        view,
        done: None,
    };
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(conn.clone(), queue).insert(event_loop.handle()).map_err(|e| format!("Wayland-Quelle: {e}"))?;
    event_loop
        .handle()
        .insert_source(rx, |ev, _, app| {
            if let channel::Event::Msg((i, t)) = ev {
                app.view.items[i].thumb = Some(t);
                app.dirty = true;
            }
        })
        .map_err(|e| format!("Vorschau-Quelle: {e}"))?;
    while app.done.is_none() {
        event_loop.dispatch(Duration::from_millis(1000), &mut app)?;
        app.update_cursor(&conn);
        app.draw(&qh);
    }
    Ok(app.done.flatten())
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.done = Some(None); // Bildschirm weg oder Sitzung gesperrt
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, _: LayerSurfaceConfigure, _: u32) {
        self.configured = true;
        self.dirty = true;
    }
}

impl KeyboardHandler for App {
    #[allow(clippy::too_many_arguments)]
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
        self.done = self.view.key(ev.keysym);
        self.dirty = true;
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: Modifiers, _: u32) {}
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            self.at = Some((ev.position.0 as f32, ev.position.1 as f32));
            match ev.kind {
                PointerEventKind::Enter { .. } => self.cursor = None,
                PointerEventKind::Leave { .. } => self.at = None,
                PointerEventKind::Press { button: BTN_LEFT, .. } => {
                    self.view.fx.pressed = self.hit();
                    self.dirty = true;
                }
                PointerEventKind::Release { button: BTN_LEFT, .. } => {
                    self.dirty = true;
                    if let Some(h) = self.view.fx.pressed.take().filter(|h| self.hit() == Some(*h)) {
                        let double = self.last_click.is_some_and(|(l, t)| l == h && t.elapsed() < DOUBLE_CLICK);
                        self.last_click = Some((h, Instant::now()));
                        self.done = self.view.click(h, double);
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    self.view.scroll_by(vertical.absolute as f32 * 3.0);
                    self.dirty = true;
                }
                _ => {}
            }
            self.hover();
            if self.done.is_some() {
                return;
            }
        }
    }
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
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, _: Capability) {}
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, k: i32) {
        self.k = k.clamp(1, 3);
        self.dirty = true;
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.waiting = false;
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

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_pointer!(App);
delegate_layer!(App);
delegate_registry!(App);

#[cfg(test)]
mod tests {
    use super::*;

    fn view(types: u32, screens: usize, windows: usize) -> View {
        let item = |pick: Pick| Item { pick, title: "Titel".into(), icon: None, thumb: None };
        let s = (0..screens).map(|n| item(Pick::Screen(format!("DP-{n}"))));
        let w = (0..windows).map(|n| item(Pick::Window(format!("w{n}"))));
        View::new("Discord".into(), types, s.chain(w).collect())
    }

    #[test]
    fn nothing_is_shared_without_a_choice() {
        let mut v = view(SCREEN | WINDOW, 2, 1);
        assert_eq!(v.key(Keysym::Return), None, "nichts gewählt");
        v.click(Hit::Card(1), false);
        assert_eq!(v.key(Keysym::Return), Some(Some(Pick::Screen("DP-1".into()))));
        assert_eq!(v.key(Keysym::Escape), Some(None));
    }

    #[test]
    fn page_and_choice_follow_what_the_app_asks_for() {
        let mut v = view(WINDOW, 0, 1);
        assert_eq!(v.key(Keysym::Return), Some(Some(Pick::Window("w0".into()))), "einziges Fenster ist vorgewählt");
        let mut v2 = view(SCREEN | WINDOW, 1, 2);
        v2.key(Keysym::Tab);
        assert_eq!((v2.tab, v2.selected), (WINDOW, None), "Wahl der anderen Seite gilt nicht mehr");
        v.key(Keysym::Tab);
        assert_eq!(v.tab, WINDOW, "Bildschirme sind nicht gefragt");
    }

    #[test]
    fn arrows_keep_the_card_in_view() {
        let mut v = view(WINDOW, 0, 20);
        (0..8).for_each(|_| drop(v.key(Keysym::Down)));
        assert_eq!(v.selected, Some(19));
        assert!(v.scroll > 0.0 && v.scroll <= v.max_scroll());
        (0..8).for_each(|_| drop(v.key(Keysym::Up)));
        assert_eq!((v.selected, v.scroll), (Some(0), 0.0));
    }

    #[test]
    fn thumbnail_keeps_shape_and_colors() {
        let px: Vec<u8> = [10u8, 20, 200, 0].repeat(3440 * 1440);
        let t = thumbnail(&px, (3440, 1440), 440).unwrap();
        assert!(t.width() <= 440 && t.width() > 300);
        assert!((t.width() as f32 / t.height() as f32 - 3440.0 / 1440.0).abs() < 0.03);
        assert_eq!(&t.data()[..4], &[200, 20, 10, 255], "Rot und Blau vertauscht?");
    }
}
