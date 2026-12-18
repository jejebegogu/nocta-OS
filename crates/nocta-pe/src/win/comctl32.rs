//! comctl32: allgemeine Steuerelemente (W7, im Aufbau).
//!
//! Bisher nur die Initialisierung. Die eigentlichen Steuerelemente (Fortschrittsbalken,
//! ListView, TreeView, Registerkarten …) fehlen noch: Fenster dieser Klassen schlagen bei
//! CreateWindow mit „Klasse nicht registriert“ fehl, statt still leer zu bleiben (KI-PE-013).

#![allow(non_snake_case)]

use super::kernel32::{Bool, FALSE, TRUE};

/// Registriert unter Windows die Fensterklassen von comctl32. Wir haben (noch) keine
/// zusätzlichen Klassen; der Aufruf hat nichts zu tun.
extern "win64" fn InitCommonControls() {}

/// ICC_STANDARD_CLASSES (Button, Edit, ListBox …) ist eingebaut; alles andere fehlt noch.
unsafe extern "win64" fn InitCommonControlsEx(icc: *const u32) -> Bool {
    const ICC_STANDARD_CLASSES: u32 = 0x4000;
    if icc.is_null() {
        return FALSE;
    }
    let flags = *icc.add(1);
    if flags & !ICC_STANDARD_CLASSES == 0 {
        TRUE
    } else {
        FALSE
    }
}

pub fn exports() -> super::ExportTable {
    vec![
        ("InitCommonControls", InitCommonControls as *const () as usize),
        ("InitCommonControlsEx", InitCommonControlsEx as *const () as usize),
    ]
}
