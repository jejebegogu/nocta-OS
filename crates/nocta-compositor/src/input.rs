//! Eingabeverarbeitung (Backend-unabhängig über smithays InputBackend).
//!
//! Tastenkürzel (Super = Logo-Taste):
//! - Super+Q: Fenster schließen
//! - Super+←/→: Fenster in die linke/rechte Hälfte einrasten; Super+↑/↓: ins obere/untere
//!   Viertel bzw. maximieren / alte Größe (snap.rs)
//! - Strg+Alt+F1…F12: virtuelles Terminal wechseln (DRM)
//! - Super+Umschalt+E: Sitzung beenden
//! - Super+M: Minimieren (samt eingerasteten Nachbarn, group.rs), Super+Umschalt+M: zuletzt minimiertes Fenster zurückholen
//! - Super+Leertaste oder Super kurz antippen: Launcher öffnen/schließen
//! - Super+Umschalt+←/→: Fenster auf den Bildschirm links/rechts schieben
//! - Alt+Tab / Alt+Umschalt+Tab: zwischen Fenstern wechseln, Escape bricht ab (switcher.rs)
//! - Medientasten (Lautstärke, Stumm, Mikrofon, Wiedergabe, Helligkeit): nocta-ctl media, Einblendung osd.rs
//! - Super+E: Dateimanager, Super+D: Schreibtisch zeigen/zurück, Super+V: Zwischenablage-Verlauf,
//!   Super+.: Emoji (wie Windows), Super+C oder Rechner-Taste: Taschenrechner in der Insel
//! - Super+P: Bildschirme umschalten (projection.rs), mit Umschalt rückwärts blättern
//! - Druck: Bildschirmfoto, Umschalt+Druck oder Super+Umschalt+S: Bereich (nocta-screenshot)

use crate::decorations::{self, WindowData};
use crate::state::Nocta;
use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, GestureBeginEvent, GestureEndEvent, GesturePinchUpdateEvent,
    GestureSwipeUpdateEvent, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent,
    PointerMotionEvent, Switch, SwitchState, SwitchToggleEvent, TabletToolButtonEvent, TabletToolEvent, TabletToolProximityEvent,
    TabletToolTipEvent, TabletToolTipState, TouchEvent,
};
use smithay::backend::input::{Device, DeviceCapability, ProximityState};
use smithay::input::keyboard::{keysyms, FilterResult};
use smithay::input::pointer::{AxisFrame, ButtonEvent, GrabStartData, MotionEvent};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::tablet_manager::TabletDescriptor;

/// So lange wartet Getipptes höchstens auf das Startmenü
const START_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

#[derive(Debug, Clone)]
enum Action {
    CloseWindow,
    Minimize,
    Restore,
    /// Wechsel auf virtuelles Terminal n (Strg+Alt+F1…F12, nur DRM-Backend)
    SwitchVt(i32),
    /// Compositor (und damit die Sitzung) beenden
    Quit,
    /// Launcher (nocta-launcher) öffnen bzw. schließen
    Launcher,
    /// Sperrbildschirm (nocta-lock) starten
    Lock,
    /// Fenster auf den benachbarten Bildschirm (-1 links, 1 rechts)
    MoveToOutput(i32),
    /// Druck: Bildschirmfoto (true = Bereich wählen, Umschalt+Druck)
    Screenshot(bool),
    /// Einrasten per Super+Pfeil (snap.rs)
    Snap(i32, i32),
    /// Alt+Tab: nächstes (1) bzw. vorheriges (-1) Fenster wählen (switcher.rs)
    Switch(i32),
    /// Escape beim Ziehen und Ablegen (dnd.rs)
    DragCancel,
    /// Escape während Alt+Tab: Wechsel abbrechen
    SwitchCancel,
    /// Eingabetaste in der Übersicht: Auswahl übernehmen
    SwitchCommit,
    /// Medientaste: Argument für `nocta-ctl media`
    Media(&'static str),
    /// Super+E: Dateimanager öffnen
    Files,
    /// Super+D: Schreibtisch zeigen (alle Fenster weg) bzw. zurückholen
    ShowDesktop,
    /// Super+C oder Rechner-Taste: Taschenrechner in der Insel (Leiste)
    Island(&'static str),
    /// Super+V: Zwischenablage-Verlauf, Super+.: Emoji (Starter mit Argument)
    Picker(&'static str),
    /// Super+Eingabe: Terminal öffnen
    Terminal,
    /// Strg+Umschalt+Esc: Aufgabenverwaltung (wie Windows)
    Tasks,
    /// Super+P: Bildschirme umschalten bzw. weiterblättern (-1 rückwärts, projection.rs)
    Project(i32),
    /// Taste bei offener Karte oder Nachfrage
    ProjectKey(crate::projection::Key),
    /// Nachfrage zu einem hängenden Programm (hang.rs)
    HangKey(crate::hang::Key),
    /// Eigenes oder umbelegtes Kürzel (shortcuts.rs)
    Custom(crate::shortcuts::Target),
}

impl Action {
    /// ID des Nocta-Kürzels (shortcuts::BUILTINS), falls es sich umbelegen lässt
    fn builtin_id(&self) -> Option<&'static str> {
        Some(match self {
            Action::Launcher => "launcher",
            Action::CloseWindow => "close",
            Action::Files => "files",
            Action::ShowDesktop => "desktop",
            Action::Picker("--zwischenablage") => "clipboard",
            Action::Picker(_) => "emoji",
            Action::Island("calc") => "calculator",
            Action::Lock => "lock",
            Action::Screenshot(true) => "screenshot-area",
            Action::Minimize => "minimize",
            Action::Restore => "restore",
            Action::Terminal => "terminal",
            Action::Tasks => "tasks",
            Action::Project(_) => "project",
            _ => return None,
        })
    }

    fn from_builtin(id: &str) -> Option<Action> {
        Some(match id {
            "launcher" => Action::Launcher,
            "close" => Action::CloseWindow,
            "files" => Action::Files,
            "desktop" => Action::ShowDesktop,
            "clipboard" => Action::Picker("--zwischenablage"),
            "emoji" => Action::Picker("--emoji"),
            "calculator" => Action::Island("calc"),
            "lock" => Action::Lock,
            "screenshot-area" => Action::Screenshot(true),
            "minimize" => Action::Minimize,
            "restore" => Action::Restore,
            "terminal" => Action::Terminal,
            "tasks" => Action::Tasks,
            "project" => Action::Project(1),
            _ => return None,
        })
    }
}

/// Medientaste → Befehl für `nocta-ctl media`
fn media_key(sym: u32) -> Option<&'static str> {
    Some(match sym {
        keysyms::KEY_XF86AudioRaiseVolume => "volume-up",
        keysyms::KEY_XF86AudioLowerVolume => "volume-down",
        keysyms::KEY_XF86AudioMute => "mute",
        keysyms::KEY_XF86AudioMicMute => "mic-mute",
        keysyms::KEY_XF86AudioPlay | keysyms::KEY_XF86AudioPause => "play-pause",
        keysyms::KEY_XF86AudioNext => "next",
        keysyms::KEY_XF86AudioPrev => "previous",
        keysyms::KEY_XF86MonBrightnessUp => "brightness-up",
        keysyms::KEY_XF86MonBrightnessDown => "brightness-down",
        _ => return None,
    })
}

/// Absolute Position als Anteil der Panelfläche (0…1 je Achse)
fn normalized<I: InputBackend>(e: &impl AbsolutePositionEvent<I>) -> (f64, f64) {
    const FULL: i32 = 1 << 16;
    let p = e.position_transformed((FULL, FULL).into());
    (p.x / FULL as f64, p.y / FULL as f64)
}

impl Nocta {
    /// Maus oder Touchpad wurde benutzt: Zeiger wieder da, Knopf der Bildschirmtastatur weg
    pub fn mouse_used(&mut self) {
        if self.touch.active || self.touch.direct {
            self.touch.active = false;
            self.touch.direct = false;
            // Liegt der Stift noch auf dem Gerät, gehört der Zeiger trotzdem der Maus, bis er sich rührt
            self.pen.near = false;
            self.needs_redraw = true;
        }
    }

    /// Lage und Achsen eines Stiftereignisses weitergeben
    fn pen_event<I: InputBackend>(&mut self, e: &impl TabletToolEvent<I>, time: &impl Event<I>) {
        let Some(pos) = self.map_builtin(normalized(e)) else { return };
        let axes = crate::pen::Axes {
            pressure: e.pressure_has_changed().then(|| e.pressure()),
            distance: e.distance_has_changed().then(|| e.distance()),
            tilt: e.tilt_has_changed().then(|| e.tilt()),
            rotation: e.rotation_has_changed().then(|| e.rotation()),
            slider: e.slider_has_changed().then(|| e.slider_position()),
            wheel: e.wheel_has_changed().then(|| (e.wheel_delta(), e.wheel_delta_discrete())),
        };
        self.pen_motion(&TabletDescriptor::from(&time.device()), &e.tool(), pos, axes, time.time_msec());
    }

    pub fn process_input_event<I: InputBackend>(&mut self, event: InputEvent<I>) {
        if !matches!(event, InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. }) {
            self.note_activity();
        }
        if matches!(&event, InputEvent::Keyboard { event } if event.state() == KeyState::Pressed) {
            self.lid_key();
        }
        if matches!(event, InputEvent::TouchDown { .. } | InputEvent::TabletToolTip { .. }) {
            self.lid_touch();
        }
        // Maus oder Touchpad: Zeiger wieder zeigen
        let mouse = matches!(
            event,
            InputEvent::PointerMotion { .. }
                | InputEvent::PointerMotionAbsolute { .. }
                | InputEvent::PointerButton { .. }
                | InputEvent::PointerAxis { .. }
                | InputEvent::GestureSwipeBegin { .. }
                | InputEvent::GesturePinchBegin { .. }
        );
        if mouse {
            self.mouse_used();
        }
        // Super oder Strg halten und eine Geste machen ist kein Antippen der Taste
        if matches!(event, InputEvent::GestureSwipeBegin { .. } | InputEvent::GesturePinchBegin { .. }) {
            self.super_tap = false;
            self.pointer_fx.cancel_tap();
        }
        match event {
            InputEvent::DeviceAdded { device } => {
                if device.has_capability(DeviceCapability::Switch) {
                    self.lid_switch_added();
                }
                if device.has_capability(DeviceCapability::Touch) {
                    self.ensure_touch();
                }
                if device.has_capability(DeviceCapability::TabletTool) {
                    self.add_pen_device(&TabletDescriptor::from(&device));
                }
            }
            InputEvent::DeviceRemoved { device } => {
                if device.has_capability(DeviceCapability::TabletTool) {
                    self.remove_pen_device(&TabletDescriptor::from(&device));
                }
            }
            InputEvent::SwitchToggle { event } => {
                let on = event.state() == SwitchState::On;
                match event.switch() {
                    Some(Switch::TabletMode) => self.set_folded(on),
                    Some(Switch::Lid) => self.set_lid(on),
                    _ => {}
                }
            }
            InputEvent::TouchDown { event } => {
                if let Some(pos) = self.map_builtin(normalized(&event)) {
                    self.touch_down(event.slot(), pos, event.time_msec());
                }
            }
            InputEvent::TouchMotion { event } => {
                if let Some(pos) = self.map_builtin(normalized(&event)) {
                    self.touch_motion(event.slot(), pos, event.time_msec());
                }
            }
            InputEvent::TouchUp { event } => self.touch_up(event.slot(), event.time_msec()),
            InputEvent::TouchCancel { event } => self.touch_cancel(event.time_msec()),
            InputEvent::TouchFrame { .. } => self.touch_frame(),
            InputEvent::TabletToolProximity { event } => {
                let tool = event.tool();
                match event.state() {
                    ProximityState::In => self.pen_event(&event, &event),
                    ProximityState::Out => self.pen_leave(&tool, event.time_msec()),
                }
            }
            InputEvent::TabletToolAxis { event } => self.pen_event(&event, &event),
            InputEvent::TabletToolTip { event } => {
                self.pen_event(&event, &event);
                self.pen_tip(&event.tool(), event.tip_state() == TabletToolTipState::Down, event.time_msec());
            }
            InputEvent::TabletToolButton { event } => {
                self.pen_button(&event.tool(), event.button(), event.button_state(), event.time_msec());
            }
            InputEvent::Keyboard { event, .. } => {
                self.keyboard_key(event.key_code(), event.state(), Event::time_msec(&event));
            }
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let Some(output) = self.primary_output() else {
                    return;
                };
                let Some(geo) = self.space.output_geometry(&output) else {
                    return;
                };
                let pos = event.position_transformed(geo.size) + geo.loc.to_f64();
                self.pointer_moved(pos, event.time_msec());
            }
            InputEvent::PointerMotion { event, .. } => {
                self.pointer_relative(event.delta(), event.delta_unaccel(), event.time(), event.time_msec());
            }
            InputEvent::PointerButton { event, .. } => {
                self.pointer_button(event.button_code(), event.state(), event.time_msec());
            }
            InputEvent::PointerAxis { event, .. } => {
                self.super_tap = false;
                self.pointer_fx.cancel_tap();
                let source = event.source();
                let h = event.amount(Axis::Horizontal).unwrap_or_else(|| event.amount_v120(Axis::Horizontal).unwrap_or(0.0) * 15.0 / 120.);
                let v = event.amount(Axis::Vertical).unwrap_or_else(|| event.amount_v120(Axis::Vertical).unwrap_or(0.0) * 15.0 / 120.);
                if self.carousel_active() {
                    if source != AxisSource::Finger && (h != 0.0 || v != 0.0) {
                        self.carousel_step(if h + v > 0.0 { 1 } else { -1 });
                    }
                    return;
                }
                let mut frame = AxisFrame::new(event.time_msec()).source(source);
                if h != 0.0 {
                    frame = frame.value(Axis::Horizontal, h);
                    if let Some(d) = event.amount_v120(Axis::Horizontal) {
                        frame = frame.v120(Axis::Horizontal, d as i32);
                    }
                }
                if v != 0.0 {
                    frame = frame.value(Axis::Vertical, v);
                    if let Some(d) = event.amount_v120(Axis::Vertical) {
                        frame = frame.v120(Axis::Vertical, d as i32);
                    }
                }
                if source == AxisSource::Finger {
                    if event.amount(Axis::Horizontal) == Some(0.0) {
                        frame = frame.stop(Axis::Horizontal);
                    }
                    if event.amount(Axis::Vertical) == Some(0.0) {
                        frame = frame.stop(Axis::Vertical);
                    }
                }
                self.send_axis(frame);
            }
            InputEvent::GestureSwipeBegin { event } => self.swipe_begin(event.fingers(), event.time_msec()),
            InputEvent::GestureSwipeUpdate { event } => self.swipe_update(event.delta(), event.time_msec()),
            InputEvent::GestureSwipeEnd { event } => self.swipe_end(event.cancelled(), event.time_msec()),
            InputEvent::GesturePinchBegin { event } => self.pinch_begin(event.fingers(), event.time_msec()),
            InputEvent::GesturePinchUpdate { event } => {
                self.pinch_update(event.delta(), event.scale(), event.rotation(), event.time_msec());
            }
            InputEvent::GesturePinchEnd { event } => self.pinch_end(event.cancelled(), event.time_msec()),
            InputEvent::GestureHoldBegin { event } => self.hold_begin(event.fingers(), event.time_msec()),
            InputEvent::GestureHoldEnd { event } => self.hold_end(event.cancelled(), event.time_msec()),
            _ => {}
        }
    }

    /// Spiel oder VM im Vordergrund will alle Tasten (keyboard-shortcuts-inhibit): Nocta-Kürzel aus
    pub fn shortcuts_inhibited(&self) -> bool {
        use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat;
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        focus.is_some_and(|s| self.seat.keyboard_shortcuts_inhibitor_for_surface(&s).is_some_and(|i| i.is_active()))
    }

    /// Eine Taste (xkb-Keycode = evdev + 8) durch Kürzelfilter und Tastaturfokus schicken.
    /// Von echten Eingabegeräten und vom IPC-Befehl `key` genutzt.
    pub fn keyboard_key(&mut self, code: smithay::input::keyboard::Keycode, key_state: KeyState, time: u32) {
        // Startmenü geht gerade auf: sofort Getipptes aufheben, bis es die Tastatur hat
        if let Some(held) = self.start_keys.as_mut() {
            held.push((code, key_state));
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let pressed = key_state == KeyState::Pressed;
        let locked = self.is_locked();
        let shortcuts_off = self.shortcuts_inhibited();
        if self.pointer_fx.key(code.raw(), pressed, self.pointer_location, time) {
            self.needs_redraw = true;
        }
        let action = self.seat.get_keyboard().unwrap().input::<Action, _>(self, code, key_state, serial, time, |st, mods, handle| {
            let sym = handle.modified_sym().raw();
            // Super allein antippen (drücken und loslassen ohne andere Taste) öffnet den Launcher
            let is_super = matches!(handle.raw_syms().first().map(|k| k.raw()), Some(keysyms::KEY_Super_L | keysyms::KEY_Super_R));
            let tap = if is_super {
                if pressed {
                    // Nur Super ganz allein, nicht als Teil einer Kombination wie Umschalt+Super
                    st.super_tap = !(mods.ctrl || mods.alt || mods.shift);
                    false
                } else {
                    std::mem::take(&mut st.super_tap)
                }
            } else {
                if pressed {
                    st.super_tap = false;
                }
                false
            };
            if tap && !locked {
                // Loslassen trotzdem an den Client geben (sonst bliebe Super dort „gedrückt“)
                st.super_launch = true;
            }
            // Medientasten gehen immer (auch gesperrt und bei abgegebenen Kürzeln), wie bei Windows
            if let Some(m) = media_key(sym) {
                if pressed {
                    return FilterResult::Intercept(Action::Media(m));
                }
                return FilterResult::Forward;
            }
            if pressed && (keysyms::KEY_XF86Switch_VT_1..=keysyms::KEY_XF86Switch_VT_12).contains(&sym) {
                return FilterResult::Intercept(Action::SwitchVt((sym - keysyms::KEY_XF86Switch_VT_1 + 1) as i32));
            }
            // „Siehst du dieses Bild?“ beantwortet man auch, wenn die App alle Kürzel hat (Spiele, Fernsteuerung)
            let answer = pressed && st.projection_asking() && {
                let raw = handle.raw_syms().first().map(|k| k.raw());
                matches!(raw, Some(keysyms::KEY_Return | keysyms::KEY_KP_Enter | keysyms::KEY_Escape))
            };
            if locked || (shortcuts_off && !answer) {
                // Gesperrt: keine Kürzel, alles geht an die Lock-Surface. Kürzel abgegeben: an die App.
                if shortcuts_off {
                    st.super_launch = false;
                }
                return FilterResult::Forward;
            }
            // Alt+Tab: Alt halten, Tab wählt, Loslassen übernimmt (das Loslassen geht trotzdem an die App)
            let raw = handle.raw_syms().first().map(|k| k.raw());
            if pressed && mods.alt && matches!(raw, Some(keysyms::KEY_Tab | keysyms::KEY_ISO_Left_Tab)) {
                return FilterResult::Intercept(Action::Switch(if mods.shift { -1 } else { 1 }));
            }
            if st.switcher.is_some() {
                if !pressed && matches!(raw, Some(keysyms::KEY_Alt_L | keysyms::KEY_Alt_R | keysyms::KEY_Meta_L | keysyms::KEY_Meta_R)) {
                    st.switch_release = true;
                } else if pressed && raw == Some(keysyms::KEY_Escape) {
                    return FilterResult::Intercept(Action::SwitchCancel);
                }
            }
            if st.carousel_active() && pressed && raw == Some(keysyms::KEY_Escape) {
                return FilterResult::Intercept(Action::SwitchCancel);
            }
            // Offene Übersicht (gestures.rs) oder Karussell: Pfeile und Tab wählen, Eingabe übernimmt; mit allem
            // anderen arbeitet man weiter, also geht sie weg
            if pressed && (st.carousel_active() || st.switcher.as_ref().is_some_and(|s| s.overview)) {
                match raw {
                    Some(keysyms::KEY_Left | keysyms::KEY_Up | keysyms::KEY_ISO_Left_Tab) => {
                        return FilterResult::Intercept(Action::Switch(-1));
                    }
                    Some(keysyms::KEY_Tab) => return FilterResult::Intercept(Action::Switch(if mods.shift { -1 } else { 1 })),
                    Some(keysyms::KEY_Right | keysyms::KEY_Down) => return FilterResult::Intercept(Action::Switch(1)),
                    Some(keysyms::KEY_Return | keysyms::KEY_KP_Enter) => return FilterResult::Intercept(Action::SwitchCommit),
                    _ if !handle.raw_latin_sym_or_raw_current_sym().is_some_and(crate::shortcuts::is_modifier) => {
                        st.switcher = None;
                        st.carousel_cancel();
                        st.needs_redraw = true;
                    }
                    _ => {}
                }
            }
            // Escape beim Ziehen bricht ab, egal welche App die Tastatur hat
            if pressed && raw == Some(keysyms::KEY_Escape) && st.dnd.drag.is_some() && !st.dnd.from_x11() {
                return FilterResult::Intercept(Action::DragCancel);
            }
            // Super+P: Karte offen bzw. Nachfrage nach „nur zweiter Bildschirm“
            if st.projection_cycled() && !pressed && is_super {
                st.projection.release = true;
            }
            if pressed && (st.projection_picking() || st.projection_asking()) {
                use crate::projection::Key;
                let picking = st.projection_picking();
                let plain = !mods.logo && !mods.ctrl && !mods.alt;
                let key = match raw {
                    Some(keysyms::KEY_Escape) => Some(Key::Cancel),
                    Some(keysyms::KEY_Return | keysyms::KEY_KP_Enter) => Some(Key::Commit),
                    Some(keysyms::KEY_Left | keysyms::KEY_Up) if picking => Some(Key::Step(-1)),
                    Some(keysyms::KEY_Right | keysyms::KEY_Down | keysyms::KEY_Tab) if picking => Some(Key::Step(1)),
                    Some(keysyms::KEY_p) if picking && plain => Some(Key::Step(if mods.shift { -1 } else { 1 })),
                    Some(n @ keysyms::KEY_1..=keysyms::KEY_4) if picking && plain => Some(Key::Pick((n - keysyms::KEY_1) as usize)),
                    _ => None,
                };
                if let Some(k) = key {
                    return FilterResult::Intercept(Action::ProjectKey(k));
                }
                // Weitergetippt: die Taste ist für die App, die Karte geht weg
                if picking && plain && !handle.raw_latin_sym_or_raw_current_sym().is_some_and(crate::shortcuts::is_modifier) {
                    st.projection_dismiss();
                }
            }
            // Das Programm mit der Tastatur hängt: Pfeile wählen, Eingabe übernimmt, Esc wartet weiter
            if pressed && !mods.logo && !mods.ctrl && !mods.alt && st.switcher.is_none() && st.hang_showing() {
                use crate::hang::Key;
                let key = match raw {
                    Some(keysyms::KEY_Escape) => Some(Key::Cancel),
                    Some(keysyms::KEY_Return | keysyms::KEY_KP_Enter) => Some(Key::Commit),
                    Some(keysyms::KEY_Left | keysyms::KEY_ISO_Left_Tab) => Some(Key::Step(-1)),
                    Some(keysyms::KEY_Tab) => Some(Key::Step(if mods.shift { -1 } else { 1 })),
                    Some(keysyms::KEY_Right) => Some(Key::Step(1)),
                    _ => None,
                };
                if let Some(k) = key {
                    return FilterResult::Intercept(Action::HangKey(k));
                }
            }
            if pressed && handle.modified_sym().raw() == keysyms::KEY_XF86Calculator {
                return FilterResult::Intercept(Action::Island("calc"));
            }
            if pressed && handle.modified_sym().raw() == keysyms::KEY_Print {
                return FilterResult::Intercept(Action::Screenshot(mods.shift));
            }
            // Eigene Kürzel und umbelegte Nocta-Kürzel (D-085) vor den Vorgaben
            if pressed {
                if let Some(sym) = handle.raw_latin_sym_or_raw_current_sym().filter(|s| !crate::shortcuts::is_modifier(*s)) {
                    if let Some(t) = st.shortcuts.press(&crate::shortcuts::step_of(mods, sym)) {
                        return FilterResult::Intercept(Action::Custom(t));
                    }
                }
            }
            // Wie Windows: Strg+Umschalt+Esc öffnet die Aufgabenverwaltung
            if pressed && mods.ctrl && mods.shift && !mods.logo && !mods.alt && raw == Some(keysyms::KEY_Escape) {
                if st.shortcuts.is_overridden("tasks") {
                    return FilterResult::Forward;
                }
                return FilterResult::Intercept(Action::Tasks);
            }
            if pressed && mods.logo {
                let mut found = None;
                match handle.modified_sym().raw() {
                    keysyms::KEY_q | keysyms::KEY_Q => found = Some(Action::CloseWindow),
                    keysyms::KEY_space => found = Some(Action::Launcher),
                    // Wie Windows: Super+E Dateimanager, Super+D Schreibtisch
                    keysyms::KEY_e if !mods.shift => found = Some(Action::Files),
                    keysyms::KEY_d | keysyms::KEY_D => found = Some(Action::ShowDesktop),
                    keysyms::KEY_c | keysyms::KEY_C => found = Some(Action::Island("calc")),
                    keysyms::KEY_v | keysyms::KEY_V => found = Some(Action::Picker("--zwischenablage")),
                    keysyms::KEY_period | keysyms::KEY_semicolon => found = Some(Action::Picker("--emoji")),
                    keysyms::KEY_l | keysyms::KEY_L => found = Some(Action::Lock),
                    keysyms::KEY_p | keysyms::KEY_P => found = Some(Action::Project(if mods.shift { -1 } else { 1 })),
                    keysyms::KEY_Up => found = Some(Action::Snap(0, -1)),
                    keysyms::KEY_Down => found = Some(Action::Snap(0, 1)),
                    keysyms::KEY_Left if !mods.shift => found = Some(Action::Snap(-1, 0)),
                    keysyms::KEY_Right if !mods.shift => found = Some(Action::Snap(1, 0)),
                    keysyms::KEY_Left if mods.shift => found = Some(Action::MoveToOutput(-1)),
                    keysyms::KEY_Right if mods.shift => found = Some(Action::MoveToOutput(1)),
                    // Wie Windows: Super+Umschalt+S = Bereich ausschneiden (Bildschirmfoto)
                    keysyms::KEY_S | keysyms::KEY_s if mods.shift => found = Some(Action::Screenshot(true)),
                    keysyms::KEY_E if mods.shift => found = Some(Action::Quit),
                    keysyms::KEY_e if mods.shift => found = Some(Action::Quit),
                    keysyms::KEY_M => found = Some(Action::Restore),
                    keysyms::KEY_m if mods.shift => found = Some(Action::Restore),
                    keysyms::KEY_m => found = Some(Action::Minimize),
                    keysyms::KEY_Return => found = Some(Action::Terminal),
                    _ => {}
                }
                // Vorgabe umbelegt oder abgeschaltet: Taste geht an die App
                if let Some(a) = found {
                    if a.builtin_id().is_some_and(|id| st.shortcuts.is_overridden(id)) {
                        return FilterResult::Forward;
                    }
                    return FilterResult::Intercept(a);
                }
            }
            FilterResult::Forward
        });
        if let Some(a) = action {
            self.run_action(a);
        }
        if std::mem::take(&mut self.switch_release) {
            self.switch_commit();
        }
        if std::mem::take(&mut self.projection.release) {
            self.projection_commit();
        }
        if std::mem::take(&mut self.super_launch) {
            self.run_action(Action::Launcher);
        }
    }

    /// Relative Bewegung (echte Mäuse/Touchpads über libinput): auf die Bildschirme begrenzen (crossing.rs).
    /// Spiele bekommen die rohe Bewegung immer; festgehaltener/eingesperrter Zeiger bleibt stehen.
    pub fn pointer_relative(&mut self, delta: Point<f64, Logical>, delta_unaccel: Point<f64, Logical>, utime: u64, time: u32) {
        if self.space.outputs().next().is_none() {
            return;
        }
        let pos = self.pointer_glide(self.pointer_location + delta);
        match self.constrain_motion(delta, delta_unaccel, utime, pos) {
            crate::constraints::Motion::Free => self.pointer_moved(pos, time),
            crate::constraints::Motion::Hold => {
                let pointer = self.seat.get_pointer().unwrap();
                pointer.frame(self);
            }
        }
    }

    /// Hat die App unter dem Zeiger ihn ausgeblendet (Spiele, Videos)?
    fn cursor_hidden(&self) -> bool {
        // Beim Ziehen hängt das Bild der Datei am Zeiger, auch wenn die App ihn ausblendet
        self.dnd.icon().is_none()
            && self.cursor_override.is_none()
            && self.pointer_over_client
            && !self.hang_wants_arrow()
            && !self.freed_wants_arrow()
            && matches!(self.cursor_status, smithay::input::pointer::CursorImageStatus::Hidden)
    }

    pub fn pointer_moved(&mut self, pos: Point<f64, Logical>, time: u32) {
        let moved = self.pointer_location != pos;
        let hidden = self.cursor_hidden();
        self.pointer_to(pos, time);
        // Der Zeiger gehört zum Bild: Ohne das bliebe er über ruhigen Flächen stehen, bis zufällig
        // etwas anderes (Uhr, App) ein neues Bild auslöst. Ein ausgeblendeter ändert nichts; die
        // leeren Bilder dazu verzögerten sonst die des Spiels.
        if moved && !(hidden && self.cursor_hidden()) {
            self.needs_redraw = true;
        }
    }

    fn pointer_to(&mut self, pos: Point<f64, Logical>, time: u32) {
        self.pointer_location = pos;
        self.pointer_fx.motion(pos);
        if self.osk_swallow {
            self.osk_motion(None, pos);
        }
        let frozen = self.is_frozen();
        if !frozen {
            self.switch_pointer_motion(pos);
            self.carousel_move(pos);
            self.projection_motion(pos);
            self.quality_motion(pos);
            self.zoom_motion(pos);
            self.hang_motion(pos);
            self.update_button_hover(pos);
        }
        let serial = SERIAL_COUNTER.next_serial();
        let pointer = self.seat.get_pointer().unwrap();
        let under = self.surface_under(pos);
        self.pointer_over_client = under.is_some();
        if !pointer.is_grabbed() {
            let want = self.resize_edge_under(pos).filter(|_| !frozen).map(|(_, e)| crate::cursor::edge_shape(e));
            if want != self.cursor_override {
                self.cursor_override = want;
                self.needs_redraw = true;
            }
        }
        if self.dnd.from_x11() {
            self.xdnd_source_motion(under.clone(), pos, time);
        }
        let grabbed = pointer.is_grabbed();
        pointer.motion(self, under.clone(), &MotionEvent { location: pos, serial, time });
        if grabbed && !pointer.is_grabbed() {
            // Ein beendeter Popup-Grab schluckt die Bewegung, die ihn abräumt, und stellt den
            // Fokus mit der alten Position wieder her: Bewegung nachreichen, sonst trägt der
            // nächste Klick veraltete Koordinaten.
            let serial = SERIAL_COUNTER.next_serial();
            pointer.motion(self, under, &MotionEvent { location: pos, serial, time });
        }
        pointer.frame(self);
        self.maybe_activate_constraint();
    }

    /// Fenster, dessen Titelleiste unter dem Punkt liegt, nur wenn kein anderes Fenster davor liegt.
    fn titlebar_under(&self, pos: Point<f64, Logical>) -> Option<smithay::desktop::Window> {
        self.window_at(pos).filter(|(_, content)| !content).map(|(w, _)| w)
    }

    /// Knopf (und Fenster) unter dem Punkt.
    fn button_under(&self, pos: Point<f64, Logical>) -> Option<(smithay::desktop::Window, crate::chrome::Button)> {
        let w = self.titlebar_under(pos)?;
        let loc = self.space.element_location(&w)?;
        let tb = decorations::titlebar_rect(loc, w.geometry().size);
        let b = crate::chrome::button_at(tb.size.w, pos.x - tb.loc.x as f64, pos.y - tb.loc.y as f64)?;
        Some((w, b))
    }

    fn update_button_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = self.button_under(pos);
        self.set_button_hover(hit);
    }

    /// Kein Knopf ist hervorgehoben (Finger abgehoben)
    pub fn clear_button_hover(&mut self) {
        self.set_button_hover(None);
    }

    fn set_button_hover(&mut self, hit: Option<(smithay::desktop::Window, crate::chrome::Button)>) {
        let mut changed = false;
        for w in self.space.elements() {
            let want = hit.as_ref().filter(|(hw, _)| hw == w).map(|(_, b)| *b);
            let d = WindowData::get(w);
            if d.hover.get() != want {
                d.hover.set(want);
                changed = true;
                // Zoom schnell, dann langsam; die Farbe läuft langsamer hinterher (DESIGN.md)
                let m = &nocta_design::tokens().motion;
                let mut a = d.btn_anim.borrow_mut();
                for (i, b) in crate::chrome::BUTTONS.into_iter().enumerate() {
                    if want == Some(b) {
                        a[i].0.retarget(1.0, m.normal, m.ease_out);
                        a[i].1.retarget(1.0, m.slow + m.normal, m.ease_out);
                    } else {
                        a[i].0.retarget(0.0, m.close, m.ease_standard);
                        a[i].1.retarget(0.0, m.hover, m.ease_out);
                    }
                }
            }
        }
        if changed {
            self.needs_redraw = true;
        }
    }

    /// Fensterkante unter dem Punkt (oberstes Fenster zuerst), nur wenn kein Fensterinhalt darüber liegt.
    fn resize_edge_under(&self, pos: Point<f64, Logical>) -> Option<(smithay::desktop::Window, u32)> {
        // Über einem Fenster greift nur sein abgerundetes Eckstück (resize_edges_at)
        if let Some((w, _)) = self.window_at(pos) {
            if !WindowData::get(&w).placed.get() || decorations::is_fullscreen(&w) || decorations::is_maximized(&w) {
                return None;
            }
            let loc = self.space.element_location(&w)?;
            let e = decorations::resize_edges_at(loc, w.geometry().size, pos);
            return (e != 0).then_some((w, e));
        }
        self.space.elements().rev().filter(|w| WindowData::get(w).placed.get() && !decorations::is_fullscreen(w)).find_map(|w| {
            let loc = self.space.element_location(w)?;
            let e = decorations::resize_edges_at(loc, w.geometry().size, pos);
            (e != 0).then(|| (w.clone(), e))
        })
    }

    pub fn pointer_button(&mut self, button: u32, state: ButtonState, time: u32) {
        self.pointer_fx.cancel_tap();
        self.super_tap = false;
        let pointer = self.seat.get_pointer().unwrap();
        let serial = SERIAL_COUNTER.next_serial();
        let pos = pointer.current_location();
        // Bildschirmtastatur mit der Maus bedient
        if button == 0x110 {
            if state == ButtonState::Pressed && !pointer.is_grabbed() && self.osk_down(None, pos, time) {
                self.osk_swallow = true;
                return;
            }
            if state == ButtonState::Released && std::mem::take(&mut self.osk_swallow) {
                self.osk_up(None, time);
                return;
            }
        }
        if self.is_locked() {
            // Gesperrt: Klick fokussiert höchstens die Lock-Surface dieses Ausgangs.
            if state == ButtonState::Pressed {
                if let Some((s, _)) = self.lock_surface_under(pos) {
                    let kb = self.seat.get_keyboard().unwrap();
                    kb.set_focus(self, Some(s), serial);
                }
            }
            pointer.button(self, &ButtonEvent { button, state, serial, time });
            pointer.frame(self);
            return;
        }
        // Standbild fürs Bildschirmfoto: Klicks gehen nur an die Auswahl (bzw. einen laufenden Griff)
        if self.is_frozen() {
            pointer.button(self, &ButtonEvent { button, state, serial, time });
            pointer.frame(self);
            return;
        }
        // Super+P-Karte bzw. Nachfrage: Klick wählt oder schließt, das Loslassen geht an niemanden
        if state == ButtonState::Pressed && self.projection_click(pos) {
            self.switch_swallow_release = Some(button);
            return;
        }
        // Nachfrage zu einem hängenden Programm
        if state == ButtonState::Pressed && self.hang_click(pos) {
            self.switch_swallow_release = Some(button);
            return;
        }
        // Dia-Karussell: Ziehen dreht, Klicken öffnet, wie mit dem Finger; die App dahinter merkt nichts
        if self.carousel_active() {
            if button == 0x110 {
                match state {
                    ButtonState::Pressed => self.carousel_down(pos, false),
                    ButtonState::Released => self.carousel_up(false),
                }
            }
            self.switch_swallow_release = (state == ButtonState::Pressed).then_some(button);
            return;
        }
        // Zoom-Anzeige
        if state == ButtonState::Pressed && self.switcher.is_none() && self.zoom_click(pos) {
            self.switch_swallow_release = Some(button);
            return;
        }
        // Zahnrad und Qualitätsliste am schwebenden Video liegen über den Fenstern
        if state == ButtonState::Pressed && self.switcher.is_none() && self.quality_click(pos) {
            self.switch_swallow_release = Some(button);
            return;
        }
        // Offener Alt+Tab-Umschalter: Klick auf eine Zelle übernimmt, daneben bricht ab; der Klick
        // geht an keine App (das Loslassen auch nicht).
        if self.switcher.is_some() || self.switch_swallow_release == Some(button) {
            if state == ButtonState::Pressed && self.switch_pointer_click(pos) {
                self.switch_swallow_release = Some(button);
            } else if state == ButtonState::Released {
                self.switch_swallow_release = None;
            }
            self.needs_redraw = true;
            return;
        }
        // Kontextmenüs der Shell (Layer-Namensraum „nocta-…-menu“) schließen bei einem Klick
        // außerhalb – wie ein Popup-Grab, ohne dass die Shell dafür xdg_popup braucht.
        if state == ButtonState::Pressed {
            self.close_shell_menus_except(pos);
        }
        // Shell-Flächen (Leiste, Dock) über allem: Klick geht nur an sie, Fensterfokus bleibt.
        let on_shell = { self.layer_surface_under(pos, self.shell_layers_at(pos)).is_some() };
        if state == ButtonState::Pressed && !pointer.is_grabbed() && !on_shell {
            const BTN_LEFT: u32 = 0x110;
            // Super + Ziehen verschiebt jedes Fenster, auch eines ohne (sichtbare) Titelleiste
            let logo = self.seat.get_keyboard().is_some_and(|k| k.modifier_state().logo);
            if button == BTN_LEFT && logo {
                if let Some((window, _)) = self.window_at(pos) {
                    if !decorations::is_fullscreen(&window) {
                        self.focus_window(&window, serial);
                        let start = GrabStartData { focus: None, button, location: pos };
                        crate::grabs::start_move(self, &pointer, window, start, serial);
                        return;
                    }
                }
            }
            // Super + rechte Maustaste: Größe ändern an der nächstgelegenen Ecke (wie Super + Ziehen)
            const BTN_RIGHT: u32 = 0x111;
            if button == BTN_RIGHT && logo {
                if let Some((window, _)) = self.window_at(pos) {
                    if !decorations::is_fullscreen(&window) && !decorations::is_maximized(&window) {
                        if let Some(loc) = self.space.element_location(&window) {
                            use crate::grabs::edge;
                            let size = window.geometry().size;
                            let (cx, cy) = (loc.x as f64 + size.w as f64 / 2.0, loc.y as f64 + size.h as f64 / 2.0);
                            let edges =
                                (if pos.x < cx { edge::LEFT } else { edge::RIGHT }) | (if pos.y < cy { edge::TOP } else { edge::BOTTOM });
                            self.focus_window(&window, serial);
                            let start = GrabStartData { focus: None, button, location: pos };
                            crate::grabs::start_resize(self, &pointer, window, edges, start, serial);
                            return;
                        }
                    }
                }
            }
            if button == BTN_LEFT {
                if let Some((window, edges)) = self.resize_edge_under(pos) {
                    self.focus_window(&window, serial);
                    pointer.button(self, &ButtonEvent { button, state, serial, time });
                    pointer.frame(self);
                    let start = GrabStartData { focus: None, button, location: pos };
                    crate::grabs::start_resize(self, &pointer, window, edges, start, serial);
                    return;
                }
            }
            if button == BTN_LEFT {
                if let Some((window, b)) = self.button_under(pos) {
                    // Knöpfe lösen beim Drücken aus; der Klick geht nicht an den Client.
                    self.focus_window(&window, serial);
                    match b {
                        crate::chrome::Button::Close => self.request_close(&window),
                        crate::chrome::Button::Maximize => {
                            let max = decorations::is_maximized(&window);
                            self.set_maximized(&window, !max);
                        }
                        // Mit Umschalt nur dieses Fenster, sonst samt eingerasteten Nachbarn
                        crate::chrome::Button::Minimize => {
                            if self.seat.get_keyboard().is_some_and(|k| k.modifier_state().shift) {
                                self.minimize_window(&window)
                            } else {
                                self.minimize_group(&window)
                            }
                        }
                        crate::chrome::Button::Pin => self.toggle_pin(&window),
                    }
                    return;
                }
            }
            if let Some(window) = self.titlebar_under(pos) {
                // Doppelklick auf die Titelleiste: maximieren bzw. zurück
                let now = std::time::Instant::now();
                let double = button == BTN_LEFT
                    && self.last_title_click.as_ref().is_some_and(|(w, t, p)| {
                        w == &window
                            && now.duration_since(*t).as_millis() as u32 <= nocta_design::tokens().motion.double_click
                            && (p.x - pos.x).hypot(p.y - pos.y) < if self.touch.active { 24.0 } else { 8.0 }
                    });
                if double {
                    self.last_title_click = None;
                    self.focus_window(&window, serial);
                    let max = decorations::is_maximized(&window);
                    self.set_maximized(&window, !max);
                    return;
                }
                if button == BTN_LEFT {
                    self.last_title_click = Some((window.clone(), now, pos));
                }
                // Klick auf die Titelleiste: fokussieren und (erst beim Losziehen) verschieben.
                self.focus_window(&window, serial);
                pointer.button(self, &ButtonEvent { button, state, serial, time });
                pointer.frame(self);
                if button == BTN_LEFT {
                    let start = GrabStartData { focus: None, button, location: pos };
                    crate::grabs::start_move(self, &pointer, window, start, serial);
                }
                return;
            }
            if let Some((window, _)) = self.window_at(pos) {
                self.focus_window(&window, serial);
            } else {
                // Freier Schreibtisch: Fokus weg, außer ein Widget (Notizzettel) will ihn
                let widget = self.desktop_focus_under(pos);
                let kb = self.seat.get_keyboard().unwrap();
                kb.set_focus(self, widget, serial);
            }
        }
        pointer.button(self, &ButtonEvent { button, state, serial, time });
        pointer.frame(self);
        if self.dnd.from_x11() && !pointer.is_grabbed() {
            self.xdnd_source_released();
        }
    }

    /// Fenster mit dem Tastaturfokus. Bei offenem Menü oder offener Klappliste gehört die Tastatur
    /// dem Popup; gemeint ist dann das Fenster darunter.
    pub(crate) fn focused_window(&self) -> Option<smithay::desktop::Window> {
        let focus = self.seat.get_keyboard()?.current_focus()?;
        self.window_for_surface(&focus).or_else(|| {
            let root = match self.popups.find_popup(&focus) {
                Some(popup) => smithay::desktop::find_popup_root_surface(&popup).ok(),
                // Popup gerade geschlossen, der Fokus ist noch nicht zurück
                None if !smithay::utils::IsAlive::alive(&focus) => self.popup_grab.as_ref().and_then(|(grab, _)| grab.current_grab()),
                None => None,
            };
            self.window_for_surface(&root?)
        })
    }

    fn run_action(&mut self, a: Action) {
        // Standbild fürs Bildschirmfoto: nichts auslösen, was man gerade nicht sieht
        if self.is_frozen() && !matches!(a, Action::Media(_) | Action::SwitchVt(_) | Action::Quit | Action::Lock) {
            return;
        }
        if !matches!(a, Action::Project(_) | Action::ProjectKey(_) | Action::Custom(_) | Action::Media(_)) {
            self.projection_dismiss();
        }
        // Startmenü über der Übersicht (Super angetippt): sie macht Platz
        if matches!(a, Action::Launcher) {
            self.switcher = None;
            self.carousel_cancel();
        }
        match a {
            Action::Project(dir) => return self.projection_press(dir),
            Action::ProjectKey(k) => return self.projection_key(k),
            Action::HangKey(k) => return self.hang_key(k),
            Action::Switch(dir) => return self.switch_step(dir),
            Action::DragCancel => return self.dnd_cancel(),
            Action::SwitchCancel => return self.switch_cancel(),
            Action::SwitchCommit => return self.switch_commit(),
            Action::Files => {
                match std::process::Command::new("nocta-files").spawn() {
                    Ok(mut child) => {
                        std::thread::spawn(move || child.wait());
                    }
                    Err(e) => tracing::warn!("nocta-files nicht startbar: {e}"),
                }
                return;
            }
            Action::Tasks => {
                match std::process::Command::new("nocta-tasks").spawn() {
                    Ok(mut child) => {
                        std::thread::spawn(move || child.wait());
                    }
                    Err(e) => tracing::warn!("nocta-tasks nicht startbar: {e}"),
                }
                return;
            }
            Action::ShowDesktop => return self.toggle_desktop(),
            Action::Island(page) => {
                self.spawn_shell("nocta-ctl", &["island", page]);
                return;
            }
            Action::Terminal => {
                // NOCTA_TERMINAL, sonst das Nocta-Terminal (D-140); foot nur, wenn es fehlt
                let term = std::env::var("NOCTA_TERMINAL").unwrap_or_else(|_| default_terminal());
                return spawn_detached(&term);
            }
            Action::Custom(t) => {
                use crate::shortcuts::Target;
                match t {
                    Target::Builtin(id) => {
                        if let Some(a) = Action::from_builtin(&id) {
                            self.run_action(a);
                        }
                    }
                    Target::Screenshot(area) => self.run_action(Action::Screenshot(area)),
                    // Desktop-ID über gtk-launch-ähnlichen Weg: nocta-ctl startet die App wie der Starter
                    Target::App(id) => spawn_detached(&format!("exec nocta-ctl launch {}", shell_quote(&id))),
                    Target::Setting(kv) => {
                        let args: Vec<String> = kv.split_whitespace().map(shell_quote).collect();
                        spawn_detached(&format!("exec nocta-ctl set {}", args.join(" ")))
                    }
                    Target::Command(cmd) => spawn_detached(&cmd),
                }
                return;
            }
            Action::Picker(arg) => {
                // Gleiche Fläche wie der Starter: ist er offen, schließen; sonst mit Modus starten
                if !self.close_layer("nocta-launcher") {
                    self.spawn_shell("nocta-launcher", &[arg]);
                }
                return;
            }
            Action::Media(key) => {
                // nocta-ctl führt aus und meldet die Einblendung per IPC; Kind im Hintergrund abwarten
                match std::process::Command::new("nocta-ctl").args(["media", key]).spawn() {
                    Ok(mut child) => {
                        std::thread::spawn(move || child.wait());
                    }
                    Err(e) => tracing::warn!("nocta-ctl nicht startbar: {e}"),
                }
                return;
            }
            _ => {}
        }
        if let Action::Restore = a {
            self.restore_minimized();
            return;
        }
        if let Action::Lock = a {
            self.spawn_locker();
            return;
        }
        if let Action::Screenshot(region) = a {
            self.take_screenshot(region);
            return;
        }
        if let Action::Launcher = a {
            self.toggle_launcher();
            return;
        }
        if let Action::Quit = a {
            tracing::info!("Sitzung wird beendet (Super+Umschalt+E)");
            self.loop_signal.stop();
            return;
        }
        if let Action::SwitchVt(n) = a {
            if let crate::state::Backend::Drm(b) = &mut self.backend {
                use smithay::backend::session::Session;
                if let Err(e) = b.session.change_vt(n) {
                    tracing::warn!("VT-Wechsel auf {n}: {e}");
                }
            }
            return;
        }
        let Some(window) = self.focused_window() else {
            return;
        };
        match a {
            Action::CloseWindow => self.request_close(&window),
            Action::Minimize => self.minimize_group(&window),
            Action::MoveToOutput(dir) => self.move_to_output(&window, dir),
            Action::Snap(dx, dy) => self.snap_key(&window, (dx, dy)),
            Action::Restore
            | Action::Media(_)
            | Action::Files
            | Action::ShowDesktop
            | Action::Picker(_)
            | Action::Island(_)
            | Action::SwitchVt(_)
            | Action::Quit
            | Action::Launcher
            | Action::Lock
            | Action::Screenshot(_)
            | Action::Switch(_)
            | Action::DragCancel
            | Action::SwitchCancel
            | Action::SwitchCommit
            | Action::Tasks
            | Action::Project(_)
            | Action::ProjectKey(_)
            | Action::Terminal
            | Action::Custom(_)
            | Action::HangKey(_) => {}
        }
    }
}

impl Nocta {
    /// Alle Shell-Menüs schließen, die nicht unter `pos` liegen
    pub fn close_shell_menus_except(&mut self, pos: Point<f64, Logical>) {
        use smithay::desktop::layer_map_for_output;
        for o in self.space.outputs().cloned().collect::<Vec<_>>() {
            let Some(geo) = self.space.output_geometry(&o) else { continue };
            let map = layer_map_for_output(&o);
            for l in map.layers() {
                if !(l.namespace().starts_with("nocta-") && l.namespace().ends_with("-menu")) {
                    continue;
                }
                let inside = map.layer_geometry(l).is_some_and(|g| g.to_f64().contains(pos - geo.loc.to_f64()));
                if !inside {
                    l.layer_surface().send_close();
                }
            }
        }
    }

    /// Fenster auf den Nachbarbildschirm schieben (Reihenfolge nach x-Position). Die relative Lage
    /// bleibt erhalten; maximierte Fenster werden dort neu maximiert.
    pub fn move_to_output(&mut self, window: &smithay::desktop::Window, dir: i32) {
        let mut outs: Vec<_> = self.space.outputs().filter_map(|o| Some((self.space.output_geometry(o)?, o.clone()))).collect();
        outs.sort_by_key(|(g, _)| g.loc.x);
        let Some(cur) = self.output_of_window(window) else { return };
        let Some(i) = outs.iter().position(|(_, o)| *o == cur) else { return };
        let j = i as i32 + dir;
        if j < 0 || j >= outs.len() as i32 {
            return;
        }
        let (from, _) = outs[i];
        let (to, _) = outs[j as usize];
        let maximized = decorations::is_maximized(window);
        if maximized {
            // Erst an der Wiederherstellungsposition umsetzen, dann auf dem Ziel maximieren
            self.set_maximized(window, false);
        }
        let Some(loc) = self.space.element_location(window) else { return };
        WindowData::get(window).group.set(None);
        let size = window.geometry().size;
        let fx = (loc.x - from.loc.x) as f64 / from.size.w.max(1) as f64;
        let fy = (loc.y - from.loc.y) as f64 / from.size.h.max(1) as f64;
        let tb = decorations::titlebar_height();
        let nx = (to.loc.x + (fx * to.size.w as f64) as i32).clamp(to.loc.x, (to.loc.x + to.size.w - size.w).max(to.loc.x));
        let ny = (to.loc.y + (fy * to.size.h as f64) as i32).clamp(to.loc.y + tb, (to.loc.y + to.size.h - size.h).max(to.loc.y + tb));
        let from_rect = decorations::visual_rect(window, loc);
        self.space.map_element(window.clone(), (nx, ny), true);
        if maximized {
            self.set_maximized(window, true);
        } else {
            let to_rect = decorations::visual_rect(window, (nx, ny).into());
            WindowData::get(window).anim.start(crate::anim::Kind::Resize { from: from_rect, to: to_rect });
        }
        self.needs_redraw = true;
    }

    /// Startmenü umschalten (Super antippen, Super+Leertaste).
    pub fn toggle_launcher(&mut self) {
        if self.close_layer("nocta-launcher") {
            return;
        }
        if !self.spawn_shell("nocta-launcher", &[]) || self.start_keys.is_some() {
            return;
        }
        // Bis das Menü da ist, landet Getipptes in `start_keys`. Kommt es nicht, bekommt es nach
        // kurzer Zeit das Fenster, das den Fokus hat.
        self.start_keys = Some(Vec::new());
        self.start_wait += 1;
        let wait = self.start_wait;
        let timer = smithay::reexports::calloop::timer::Timer::from_duration(START_WAIT);
        let armed = self.loop_handle.insert_source(timer, move |_, _, state: &mut Nocta| {
            if state.start_wait == wait {
                state.release_start_keys();
            }
            smithay::reexports::calloop::timer::TimeoutAction::Drop
        });
        if armed.is_err() {
            self.start_keys = None;
        }
    }

    /// Aufgehobene Tasten an den jetzigen Fokus geben (Startmenü offen oder Wartezeit vorbei)
    pub fn release_start_keys(&mut self) {
        let Some(held) = self.start_keys.take() else { return };
        for (code, key_state) in held {
            let time = self.start_time.elapsed().as_millis() as u32;
            self.keyboard_key(code, key_state, time);
        }
    }

    /// Shell-Fläche umschalten: offen → schließen, sonst das gleichnamige Programm starten
    /// (neben der Compositor-Binärdatei oder aus PATH). Namensraum = Programmname.
    pub fn toggle_shell(&mut self, name: &str) {
        if name == "nocta-launcher" {
            return self.toggle_launcher();
        }
        if self.close_layer(name) {
            return;
        }
        self.spawn_shell(name, &[]);
    }

    /// Shell-Programm starten (neben der Compositor-Binärdatei oder aus PATH).
    pub fn spawn_shell(&mut self, name: &str, args: &[&str]) -> bool {
        let sibling = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(name))).filter(|p| p.exists());
        let prog = sibling.map(|p| p.into_os_string()).unwrap_or_else(|| name.into());
        match std::process::Command::new(&prog).args(args).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                true
            }
            Err(e) => {
                tracing::warn!("{name} konnte nicht gestartet werden: {e}");
                false
            }
        }
    }
}

/// Startet eine Befehlszeile über `sh -c`, losgelöst vom Compositor (eigene Prozessgruppe).
fn spawn_detached(cmd: &str) {
    use std::os::unix::process::CommandExt;
    match std::process::Command::new("sh").arg("-c").arg(cmd).stdin(std::process::Stdio::null()).process_group(0).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => tracing::warn!("Kürzel: {cmd:?} nicht startbar: {e}"),
    }
}

/// Wort für `sh -c` in einfache Anführungszeichen setzen
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Standard-Terminal: nocta-terminal, wenn es im PATH liegt, sonst foot (Rückfall, D-140)
fn default_terminal() -> String {
    let found = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("nocta-terminal").is_file()));
    if found { "nocta-terminal" } else { "foot" }.into()
}
