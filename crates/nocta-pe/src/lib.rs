//! # nocta-pe – Windows-Kompatibilitätsschicht von Nocta
//!
//! Eigenständige Implementierung (kein Wine/Proton, siehe DECISIONS D-007):
//! - [`pe`]: PE32+-Parser
//! - [`loader`]: Abbildung in den Speicher, Relokationen, Importe, TLS
//! - [`mem`]: Seitenschutz und `VirtualQuery`-Buchführung
//! - [`teb`]: TEB/PEB über das GS-Segment
//! - [`win`]: eigene Implementierungen von kernel32, msvcrt, …
//!
//! Nur x86-64-Linux.

#[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
compile_error!("nocta-pe unterstützt nur x86-64-Linux");

/// Diagnose auf stderr. Anders als die Fassung von std bricht sie nie ab: Windows-Programme erben stderr von ihrem
/// Elternprozess, und endet der zuerst (so machen es Installer), liest niemand mehr mit. Ein verlorener Hinweis darf das
/// Programm dann nicht beenden.
macro_rules! eprintln {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = std::writeln!(std::io::stderr(), $($t)*);
    }};
}

pub mod builtin;
pub mod calltrace64;
pub mod cmd;
pub mod crash;
pub mod fence;
pub mod icon;
pub mod loader;
pub mod mem;
pub mod modules;
pub mod msi;
pub mod msix;
pub mod pe;
pub mod programs;
pub mod squirrel;
pub mod tasks;
pub mod teb;
pub mod unwind;
pub mod win;
pub mod wow;
pub mod zip;
