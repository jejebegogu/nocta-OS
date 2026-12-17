//! Zeiger-Grabs: Fenster verschieben.

use crate::state::Nocta;
use smithay::desktop::Window;
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, Focus, GestureHoldBeginEvent, GestureHoldEndEvent,
    GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent,
    GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData, MotionEvent, PointerGrab,
    PointerHandle, PointerInnerHandle, RelativeMotionEvent,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Serial};

pub struct MoveGrab {
    start: GrabStartData<Nocta>,
    window: Window,
    initial: Point<i32, Logical>,
}

pub fn start_move(
    state: &mut Nocta,
    pointer: &PointerHandle<Nocta>,
    window: Window,
    start: GrabStartData<Nocta>,
    serial: Serial,
) {
    let Some(initial) = state.space.element_location(&window) else {
        return;
    };
    // Maximierte Fenster werden beim Ziehen wiederhergestellt.
    if window.toplevel().is_some_and(|t| t.with_pending_state(|s| s.states.contains(smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Maximized))) {
        state.set_maximized(&window, false);
    }
    let initial = state.space.element_location(&window).unwrap_or(initial);
    pointer.set_grab(
        state,
        MoveGrab {
            start,
            window,
            initial,
        },
        serial,
        Focus::Clear,
    );
}

impl PointerGrab<Nocta> for MoveGrab {
    fn motion(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        let delta = event.location - self.start.location;
        let mut new: Point<i32, Logical> = (self.initial.to_f64() + delta).to_i32_round();
        // Titelleiste darf nicht über den oberen Bildschirmrand geschoben werden.
        new.y = new.y.max(crate::decorations::titlebar_height());
        data.space.map_element(self.window.clone(), new, true);
        data.needs_redraw = true;
    }
    fn relative_motion(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, focus, event);
    }
    fn button(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        const BTN_LEFT: u32 = 0x110;
        if !handle.current_pressed().contains(&BTN_LEFT) {
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }
    fn axis(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        details: AxisFrame,
    ) {
        handle.axis(data, details)
    }
    fn frame(&mut self, data: &mut Nocta, handle: &mut PointerInnerHandle<'_, Nocta>) {
        handle.frame(data);
    }
    fn gesture_swipe_begin(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureSwipeBeginEvent,
    ) {
        h.gesture_swipe_begin(d, e)
    }
    fn gesture_swipe_update(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureSwipeUpdateEvent,
    ) {
        h.gesture_swipe_update(d, e)
    }
    fn gesture_swipe_end(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureSwipeEndEvent,
    ) {
        h.gesture_swipe_end(d, e)
    }
    fn gesture_pinch_begin(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GesturePinchBeginEvent,
    ) {
        h.gesture_pinch_begin(d, e)
    }
    fn gesture_pinch_update(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GesturePinchUpdateEvent,
    ) {
        h.gesture_pinch_update(d, e)
    }
    fn gesture_pinch_end(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GesturePinchEndEvent,
    ) {
        h.gesture_pinch_end(d, e)
    }
    fn gesture_hold_begin(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureHoldBeginEvent,
    ) {
        h.gesture_hold_begin(d, e)
    }
    fn gesture_hold_end(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureHoldEndEvent,
    ) {
        h.gesture_hold_end(d, e)
    }
    fn start_data(&self) -> &GrabStartData<Nocta> {
        &self.start
    }
    fn unset(&mut self, _data: &mut Nocta) {}
}

// ---- Größe ändern ----------------------------------------------------------------------------

use smithay::utils::{Rectangle, Size};
use smithay::wayland::compositor;
use smithay::wayland::shell::xdg::SurfaceCachedState;
use std::cell::RefCell;

/// Kanten als Bitmaske (gleiche Werte wie xdg_toplevel::ResizeEdge).
pub mod edge {
    pub const TOP: u32 = 1;
    pub const BOTTOM: u32 = 2;
    pub const LEFT: u32 = 4;
    pub const RIGHT: u32 = 8;
}

/// Zustand eines Fensters während/nach einer Größenänderung (für die Positionskorrektur
/// bei Änderungen an der oberen/linken Kante, sobald der Client den neuen Puffer liefert).
#[derive(Default, Clone, Copy)]
enum ResizeState {
    #[default]
    Idle,
    Resizing {
        edges: u32,
        initial: Rectangle<i32, Logical>,
    },
    WaitingForLastCommit {
        edges: u32,
        initial: Rectangle<i32, Logical>,
    },
}

fn with_resize_state<T>(surface: &WlSurface, f: impl FnOnce(&mut ResizeState) -> T) -> T {
    compositor::with_states(surface, |s| {
        s.data_map
            .insert_if_missing(RefCell::<ResizeState>::default);
        f(&mut s
            .data_map
            .get::<RefCell<ResizeState>>()
            .unwrap()
            .borrow_mut())
    })
}

pub struct ResizeGrab {
    start: GrabStartData<Nocta>,
    window: Window,
    edges: u32,
    initial: Rectangle<i32, Logical>,
    last_size: Size<i32, Logical>,
}

pub fn start_resize(
    state: &mut Nocta,
    pointer: &PointerHandle<Nocta>,
    window: Window,
    edges: u32,
    start: GrabStartData<Nocta>,
    serial: Serial,
) {
    use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
    let Some(loc) = state.space.element_location(&window) else {
        return;
    };
    let Some(toplevel) = window.toplevel() else {
        return;
    };
    if toplevel.with_pending_state(|s| s.states.contains(State::Maximized)) {
        return; // maximierte Fenster werden nicht per Kante skaliert
    }
    let initial = Rectangle::new(loc, window.geometry().size);
    with_resize_state(toplevel.wl_surface(), |s| {
        *s = ResizeState::Resizing { edges, initial }
    });
    toplevel.with_pending_state(|s| {
        s.states.set(State::Resizing);
    });
    toplevel.send_pending_configure();
    pointer.set_grab(
        state,
        ResizeGrab {
            start,
            window,
            edges,
            initial,
            last_size: initial.size,
        },
        serial,
        Focus::Clear,
    );
}

impl PointerGrab<Nocta> for ResizeGrab {
    fn motion(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        let d = event.location - self.start.location;
        let mut w = self.initial.size.w;
        let mut h = self.initial.size.h;
        if self.edges & edge::LEFT != 0 {
            w -= d.x as i32;
        } else if self.edges & edge::RIGHT != 0 {
            w += d.x as i32;
        }
        if self.edges & edge::TOP != 0 {
            h -= d.y as i32;
        } else if self.edges & edge::BOTTOM != 0 {
            h += d.y as i32;
        }
        let Some(toplevel) = self.window.toplevel() else {
            return;
        };
        let (min, max) = compositor::with_states(toplevel.wl_surface(), |s| {
            let mut g = s.cached_state.get::<SurfaceCachedState>();
            let c = g.current();
            (c.min_size, c.max_size)
        });
        let clamp =
            |v: i32, lo: i32, hi: i32| v.max(lo.max(1)).min(if hi == 0 { i32::MAX } else { hi });
        // Untergrenze aus dem Design: Platz für Titelleiste und Knöpfe.
        let floor = 2 * crate::decorations::titlebar_height();
        self.last_size = (
            clamp(w, min.w.max(floor), max.w),
            clamp(h, min.h.max(floor / 2), max.h),
        )
            .into();
        toplevel.with_pending_state(|s| s.size = Some(self.last_size));
        toplevel.send_pending_configure();
    }
    fn relative_motion(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, focus, event);
    }
    fn button(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        const BTN_LEFT: u32 = 0x110;
        if !handle.current_pressed().contains(&BTN_LEFT) {
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }
    fn axis(
        &mut self,
        data: &mut Nocta,
        handle: &mut PointerInnerHandle<'_, Nocta>,
        details: AxisFrame,
    ) {
        handle.axis(data, details)
    }
    fn frame(&mut self, data: &mut Nocta, handle: &mut PointerInnerHandle<'_, Nocta>) {
        handle.frame(data);
    }
    fn gesture_swipe_begin(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureSwipeBeginEvent,
    ) {
        h.gesture_swipe_begin(d, e)
    }
    fn gesture_swipe_update(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureSwipeUpdateEvent,
    ) {
        h.gesture_swipe_update(d, e)
    }
    fn gesture_swipe_end(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureSwipeEndEvent,
    ) {
        h.gesture_swipe_end(d, e)
    }
    fn gesture_pinch_begin(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GesturePinchBeginEvent,
    ) {
        h.gesture_pinch_begin(d, e)
    }
    fn gesture_pinch_update(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GesturePinchUpdateEvent,
    ) {
        h.gesture_pinch_update(d, e)
    }
    fn gesture_pinch_end(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GesturePinchEndEvent,
    ) {
        h.gesture_pinch_end(d, e)
    }
    fn gesture_hold_begin(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureHoldBeginEvent,
    ) {
        h.gesture_hold_begin(d, e)
    }
    fn gesture_hold_end(
        &mut self,
        d: &mut Nocta,
        h: &mut PointerInnerHandle<'_, Nocta>,
        e: &GestureHoldEndEvent,
    ) {
        h.gesture_hold_end(d, e)
    }
    fn start_data(&self) -> &GrabStartData<Nocta> {
        &self.start
    }
    fn unset(&mut self, _data: &mut Nocta) {
        use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
        if let Some(t) = self.window.toplevel() {
            t.with_pending_state(|s| {
                s.states.unset(State::Resizing);
                s.size = Some(self.last_size);
            });
            t.send_pending_configure();
            with_resize_state(t.wl_surface(), |s| {
                if let ResizeState::Resizing { edges, initial } = *s {
                    *s = ResizeState::WaitingForLastCommit { edges, initial };
                }
            });
        }
    }
}

/// Bei jedem Commit: Fensterposition korrigieren, wenn an oberer/linker Kante gezogen wird.
pub fn handle_resize_commit(state: &mut Nocta, surface: &WlSurface) {
    let Some(window) = state.window_for_surface(surface) else {
        return;
    };
    let Some(mut loc) = state.space.element_location(&window) else {
        return;
    };
    let size = window.geometry().size;
    let fix = with_resize_state(surface, |s| match *s {
        ResizeState::Resizing { edges, initial } => Some((edges, initial)),
        ResizeState::WaitingForLastCommit { edges, initial } => {
            *s = ResizeState::Idle;
            Some((edges, initial))
        }
        ResizeState::Idle => None,
    });
    if let Some((edges, initial)) = fix {
        let mut moved = false;
        if edges & edge::LEFT != 0 {
            loc.x = initial.loc.x + (initial.size.w - size.w);
            moved = true;
        }
        if edges & edge::TOP != 0 {
            loc.y = initial.loc.y + (initial.size.h - size.h);
            moved = true;
        }
        if moved {
            state.space.map_element(window, loc, false);
        }
    }
}
