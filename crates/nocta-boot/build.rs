//! Farben, Kurven und Zeiten aus design/tokens.toml als Konstanten (im UEFI-Programm gibt es
//! keinen TOML-Leser).
use std::fmt::Write;

fn main() {
    println!("cargo:rerun-if-changed=../../design/tokens.toml");
    let t = nocta_design::tokens();
    let mut o = String::new();
    for (name, key) in [
        ("BACKGROUND", "background"),
        ("SURFACE", "surface"),
        ("SURFACE_RAISED", "surface-raised"),
        ("SURFACE_SUNKEN", "surface-sunken"),
        ("BORDER", "border"),
        ("TEXT", "text-primary"),
        ("TEXT2", "text-secondary"),
        ("TEXT3", "text-tertiary"),
        ("ACCENT", "accent"),
        ("ACCENT_PRESSED", "accent-pressed"),
        ("GLOW_LAGOON", "glow-lagoon"),
        ("SUN", "warning"),
        ("CORAL", "danger"),
        ("INFO", "info"),
    ] {
        let c = t.color(key);
        writeln!(o, "pub const {name}: Color = Color {{ r: {}, g: {}, b: {}, a: {} }};", c.r, c.g, c.b, c.a).unwrap();
    }
    writeln!(o, "pub const GLOWS: &[(f32, f32, f32, f32, Color)] = &[").unwrap();
    for (g, c) in &t.wallpaper {
        writeln!(o, "({:?}, {:?}, {:?}, {:?}, Color {{ r: {}, g: {}, b: {}, a: 255 }}),", g.x, g.y, g.radius, g.alpha, c.r, c.g, c.b)
            .unwrap();
    }
    writeln!(o, "];").unwrap();
    let m = &t.motion;
    for (n, v) in [("NORMAL", m.normal), ("SLOW", m.slow), ("HOVER", m.hover), ("OPEN", m.open), ("CLOSE", m.close)] {
        writeln!(o, "pub const {n}: u32 = {v};").unwrap();
    }
    for (n, v) in [("EASE_OUT", m.ease_out), ("EASE_SPRING", m.ease_spring), ("EASE_ACCELERATE", m.ease_accelerate)] {
        writeln!(o, "pub const {n}: [f32; 4] = {v:?};").unwrap();
    }
    // Kennung dieses Baus: ein gescheiterter Start gilt nur für genau dieses Programm (efi.rs)
    println!("cargo:rerun-if-changed=src");
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut files: Vec<_> = std::fs::read_dir("src").unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    for b in files.iter().flat_map(|f| std::fs::read(f).unwrap()).chain(o.bytes()).collect::<Vec<u8>>() {
        hash = (hash ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    println!("cargo:rustc-env=NOCTA_BOOT_BUILD={hash:016x}");
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("tokens.rs"), o).unwrap();
}
