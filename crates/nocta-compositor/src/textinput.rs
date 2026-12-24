//! `text-input-v3`: Apps melden, wann ein Textfeld den Cursor hat. Nocta nutzt das nur, um die
//! Bildschirmtastatur ein- und auszublenden; getippt wird über echte Tastenereignisse (osk.rs).
//! Das Global gibt es erst, wenn ein Touchscreen vorhanden ist.

use crate::state::Nocta;
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{self, ZwpTextInputV3};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};
use smithay::utils::{Logical, Rectangle};

struct Instance {
    obj: ZwpTextInputV3,
    /// Oberfläche, für die `enter` geschickt wurde
    entered: Option<WlSurface>,
    enabled: bool,
    cursor: Option<Rectangle<i32, Logical>>,
    pending_enable: Option<bool>,
    pending_cursor: Option<Rectangle<i32, Logical>>,
}

#[derive(Default)]
pub struct TextInputs {
    global: bool,
    instances: Vec<Instance>,
}

impl TextInputs {
    /// Aktives Textfeld: Oberfläche und Cursor-Rechteck (oberflächenlokal)
    pub fn active(&self) -> Option<(WlSurface, Option<Rectangle<i32, Logical>>)> {
        self.instances.iter().filter(|i| i.enabled).find_map(|i| Some((i.entered.clone().filter(|s| s.is_alive())?, i.cursor)))
    }

    /// Tastaturfokus gewechselt
    pub fn focus(&mut self, focus: Option<&WlSurface>) {
        for i in &mut self.instances {
            let want = focus.filter(|s| s.id().same_client_as(&i.obj.id()));
            if i.entered.as_ref() == want {
                continue;
            }
            if let Some(old) = i.entered.take() {
                i.enabled = false;
                i.cursor = None;
                if old.is_alive() {
                    i.obj.leave(&old);
                }
            }
            if let Some(s) = want {
                i.obj.enter(s);
                i.entered = Some(s.clone());
            }
        }
    }
}

impl Nocta {
    pub fn text_input_enable(&mut self) {
        if !std::mem::replace(&mut self.text_inputs.global, true) {
            self.display_handle.create_global::<Nocta, ZwpTextInputManagerV3, ()>(1, ());
        }
    }
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for Nocta {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, r: New<ZwpTextInputManagerV3>, _: &(), init: &mut DataInit<'_, Self>) {
        init.init(r, ());
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, .. } = request {
            let obj = init.init(id, ());
            state.text_inputs.instances.push(Instance {
                obj,
                entered: None,
                enabled: false,
                cursor: None,
                pending_enable: None,
                pending_cursor: None,
            });
            let focus = state.seat.get_keyboard().and_then(|k| k.current_focus());
            state.text_inputs.focus(focus.as_ref());
        }
    }
}

impl Dispatch<ZwpTextInputV3, ()> for Nocta {
    fn request(
        state: &mut Self,
        _: &Client,
        obj: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let Some(i) = state.text_inputs.instances.iter_mut().find(|i| &i.obj == obj) else { return };
        match request {
            zwp_text_input_v3::Request::Enable => {
                i.pending_enable = Some(true);
                i.pending_cursor = None;
            }
            zwp_text_input_v3::Request::Disable => i.pending_enable = Some(false),
            zwp_text_input_v3::Request::SetCursorRectangle { x, y, width, height } => {
                i.pending_cursor = Some(Rectangle::new((x, y).into(), (width.max(0), height.max(0)).into()));
            }
            zwp_text_input_v3::Request::Commit => {
                let enable = i.pending_enable.take();
                if let Some(on) = enable {
                    i.enabled = on && i.entered.is_some();
                    i.cursor = None;
                }
                if let Some(c) = i.pending_cursor.take() {
                    i.cursor = Some(c);
                }
                if enable.is_some() {
                    state.osk_text_changed();
                }
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, obj: &ZwpTextInputV3, _: &()) {
        state.text_inputs.instances.retain(|i| &i.obj != obj);
        state.osk_text_changed();
    }
}
