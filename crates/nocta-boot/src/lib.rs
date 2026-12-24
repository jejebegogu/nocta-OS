//! Startmenü von Nocta: Zeichnen, Bedienung und Konfiguration (ohne UEFI-Abhängigkeit, damit
//! alles auf dem Entwicklungsrechner testbar ist). Das UEFI-Programm steht in `main.rs`.
//!
//! UEFI-Programme rechnen Gleitkomma in Software (kein SSE in der Zielplattform). Deshalb sind
//! alle Schleifen über Pixel ganzzahlig; Gleitkomma kommt nur beim Aufbau und je Bild vor.
#![cfg_attr(target_os = "uefi", no_std)]

extern crate alloc;

pub mod config;
pub mod gfx;
pub mod icons;
pub mod loaders;
pub mod text;
pub mod ui;

pub mod tokens {
    //! Aus design/tokens.toml erzeugt (build.rs)
    use crate::gfx::Color;
    include!(concat!(env!("OUT_DIR"), "/tokens.rs"));
}
