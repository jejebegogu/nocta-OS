//! Grafik ohne Grafikkarte: das Software-Gerät von Direct3D 10 samt DXGI, Unterbau für Direct2D.
//!
//! Windows liefert mit WARP ein Gerät, das der Prozessor rechnet. Programme wie Office verlangen es
//! ausdrücklich (D3D10_DRIVER_TYPE_WARP), um Texturen anzulegen und mit Direct2D hineinzuzeichnen.
//! Genau das bietet diese Umsetzung (D-170). Eigene Shader der Programme führt sie auch aus.
//! Grenzen: KI-PE-077.

pub mod com;
pub mod d2d;
pub mod d3d10;
pub mod dxgi;
pub mod raster;
pub mod shader;
pub mod surface;
