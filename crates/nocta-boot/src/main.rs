//! nocta-boot: grafisches Startmenü.
//!
//! Als UEFI-Programm (`--target x86_64-unknown-uefi`) das Startmenü selbst (`efi.rs`), auf dem
//! Entwicklungsrechner ein Vorschauprogramm, das Bilder des Menüs schreibt (`preview.rs`).
#![cfg_attr(target_os = "uefi", no_main, no_std)]

#[cfg(target_os = "uefi")]
extern crate alloc;
#[cfg(target_os = "uefi")]
mod efi;

#[cfg(not(target_os = "uefi"))]
mod preview;
#[cfg(not(target_os = "uefi"))]
fn main() {
    preview::main()
}
