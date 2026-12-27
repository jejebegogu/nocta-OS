//! Lämpchen der Tastatur (Feststelltaste, Num, Rollen). Der Kernel schaltet sie unter Wayland nicht
//! selbst: Der Compositor kennt den Zustand der Tasten und muss ihn jedem Gerät mitteilen.

use crate::state::Nocta;
use smithay::backend::input::InputEvent;
use smithay::backend::libinput::LibinputInputBackend;
use smithay::input::keyboard::LedState;
use smithay::reexports::input::{Device, DeviceCapability};

#[derive(Default)]
pub struct Leds {
    /// Zuletzt gemeldeter Zustand (auch für IPC `leds`)
    pub current: LedState,
    /// Angeschlossene Tastaturen
    keyboards: Vec<Device>,
}

impl Leds {
    /// Geräte an- und abmelden. Eine neue Tastatur übernimmt sofort den Zustand der anderen; nach
    /// einem Sitzungswechsel meldet libinput alle neu.
    pub fn device_event(&mut self, event: &InputEvent<LibinputInputBackend>) {
        match event {
            InputEvent::DeviceAdded { device } if device.has_capability(DeviceCapability::Keyboard) => {
                let mut device = device.clone();
                device.led_update(self.current.into());
                self.keyboards.push(device);
            }
            InputEvent::DeviceRemoved { device } => self.keyboards.retain(|d| d != device),
            _ => {}
        }
    }
}

impl Nocta {
    pub fn set_leds(&mut self, leds: LedState) {
        self.leds.current = leds;
        for k in &mut self.leds.keyboards {
            k.led_update(leds.into());
        }
    }
}
