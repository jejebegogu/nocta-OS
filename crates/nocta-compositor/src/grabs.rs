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
