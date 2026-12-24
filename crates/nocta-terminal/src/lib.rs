//! Nocta-Terminal (D-023): Fenster, Zeichnen und Tastatur sind eigen, Terminal-Logik (PTY,
//! VT-Parser, Raster, Scrollback) kommt aus der Bibliothek `alacritty_terminal` (Apache-2.0).

pub mod font;
pub mod keys;
pub mod palette;
pub mod render;
pub mod tabs;
