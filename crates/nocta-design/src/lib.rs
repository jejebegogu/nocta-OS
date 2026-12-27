//! Nocta Design-Tokens.
//!
//! `design/tokens.toml` ist die einzige Quelle der Wahrheit (DECISIONS D-012). Diese Crate
//! bettet die Datei zur Compile-Zeit ein, parst und validiert sie und kann daraus ein
//! QML-Singleton für Shell und System-Apps erzeugen.

pub mod look;
pub mod menus;
pub mod motion;
pub mod picture;
pub mod terminal;
pub mod wallpaper;

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

/// Inhalt von `design/tokens.toml`, zur Compile-Zeit eingebettet.
pub const TOKENS_TOML: &str = include_str!("../../../design/tokens.toml");

/// RGBA-Farbe mit 8 Bit pro Kanal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    /// Parst `#RRGGBB` oder `#RRGGBBAA`.
    pub fn parse(s: &str) -> Result<Self, TokenError> {
        let hex = s.strip_prefix('#').ok_or_else(|| TokenError(format!("Farbe ohne '#': {s}")))?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(TokenError(format!("ungültige Farbe: {s}")));
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
        Ok(Color { r: byte(0), g: byte(2), b: byte(4), a: if hex.len() == 8 { byte(6) } else { 255 } })
    }

    /// Farbe als normalisierte Gleitkommawerte (für Renderer), nicht vormultipliziert.
    pub fn to_f32(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a].map(|v| v as f32 / 255.0)
    }

    /// Alpha-Compositing dieser Farbe über eine deckende Hintergrundfarbe.
    pub fn over(self, bg: Color) -> Color {
        let a = self.a as f32 / 255.0;
        let mix = |f: u8, b: u8| (f as f32 * a + b as f32 * (1.0 - a)).round() as u8;
        Color { r: mix(self.r, bg.r), g: mix(self.g, bg.g), b: mix(self.b, bg.b), a: 255 }
    }

    /// Relative Luminanz nach WCAG 2.x.
    pub fn luminance(self) -> f64 {
        let ch = |v: u8| {
            let c = v as f64 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(self.r) + 0.7152 * ch(self.g) + 0.0722 * ch(self.b)
    }

    /// WCAG-Kontrastverhältnis zweier deckender Farben (1.0 … 21.0).
    pub fn contrast(self, other: Color) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Darstellung für QML (`#AARRGGBB`).
    pub fn to_qml(self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.a, self.r, self.g, self.b)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TokenError(pub String);

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for TokenError {}

#[derive(Debug, Clone, Deserialize)]
pub struct Shadow {
    pub y: f32,
    pub blur: f32,
    #[serde(default)]
    pub spread: f32,
    pub color: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Typography {
    pub family: String,
    pub family_mono: String,
    pub size_caption: u32,
    pub size_body: u32,
    pub size_body_lg: u32,
    pub size_title: u32,
    pub size_headline: u32,
    pub size_display: u32,
    pub weight_regular: u32,
    pub weight_medium: u32,
    pub weight_semibold: u32,
    pub line_height: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Blur {
    pub radius_window: u32,
    pub radius_panel: u32,
    pub passes: u32,
    pub saturation: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Motion {
    pub instant: u32,
    pub fast: u32,
    pub normal: u32,
    pub slow: u32,
    pub hover: u32,
    pub press: u32,
    pub open: u32,
    pub close: u32,
    /// Langes Drücken mit dem Finger = Rechtsklick
    pub hold: u32,
    /// Fenster oben am Rand halten, bis die Einrast-Auswahl erscheint
    pub snap_hold: u32,
    /// Zwei Klicks innerhalb dieser Zeit sind ein Doppelklick (Titelleiste maximieren)
    pub double_click: u32,
    pub ease_out: [f32; 4],
    pub ease_spring: [f32; 4],
    pub ease_standard: [f32; 4],
    pub ease_decelerate: [f32; 4],
    pub ease_accelerate: [f32; 4],
    pub spring_stiffness: f32,
    pub spring_damping: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Window {
    pub titlebar_height: u32,
    pub border_width: u32,
    pub control_width: u32,
    pub control_height: u32,
    pub glass_tint: f32,
    pub resize_margin: u32,
    /// Breite der gewölbten Glaskante in px.
    pub bevel: u32,
    /// Maximaler Versatz des Hintergrunds an der Glaskante in px (Lichtbrechung).
    pub refraction: f32,
    /// Stärke der Mattglas-Körnung in 8-Bit-Stufen.
    pub grain: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Glow {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub alpha: f32,
    pub color: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Dock {
    pub icon_size: u32,
    pub padding: u32,
    pub margin: u32,
    pub magnify: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Panel {
    pub height: u32,
}

/// Mauszeiger finden: Schütteln vergrößert ihn, Strg tippen lässt einen Tropfen fallen.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Pointer {
    pub shake_scale: f32,
    pub shake_grow: u32,
    pub shake_shrink: u32,
    pub shake_hold: u32,
    pub ripple_duration: u32,
    pub ripple_radius: u32,
    pub ripple_rings: u32,
}

/// Kreis unter jedem Finger auf dem Touchscreen
#[derive(Debug, Clone, Deserialize)]
pub struct Touch {
    pub radius: f32,
    pub spread: f32,
    pub press: u32,
    pub release: u32,
}

/// Rohdaten wie in der TOML-Datei.
#[derive(Debug, Clone, Deserialize)]
struct RawArt {
    name: String,
    order: u32,
    kind: ArtKind,
    colors: Vec<String>,
}

/// Motiv eines mitgelieferten Hintergrunds (gezeichnet in wallpaper.rs)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArtKind {
    Aurora,
    Silk,
    Dunes,
    Ridges,
    Deep,
}

impl ArtKind {
    /// So viele Farben braucht das Motiv
    fn colors(self) -> usize {
        match self {
            ArtKind::Aurora | ArtKind::Dunes | ArtKind::Ridges => 5,
            ArtKind::Silk | ArtKind::Deep => 4,
        }
    }
}

/// Mitgelieferter Hintergrund neben „Glasshaus“
#[derive(Debug, Clone)]
pub struct Art {
    pub id: String,
    pub name: String,
    pub kind: ArtKind,
    pub colors: Vec<Color>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawTokens {
    color: BTreeMap<String, String>,
    radius: BTreeMap<String, u32>,
    spacing: BTreeMap<String, u32>,
    typography: Typography,
    shadow: BTreeMap<String, Shadow>,
    blur: Blur,
    motion: Motion,
    window: Window,
    wallpaper: BTreeMap<String, Glow>,
    #[serde(default)]
    wallpapers: BTreeMap<String, RawArt>,
    dock: Dock,
    panel: Panel,
    pointer: Pointer,
    touch: Touch,
}

/// Validierte Design-Tokens.
#[derive(Debug, Clone)]
pub struct Tokens {
    pub colors: BTreeMap<String, Color>,
    pub radius: BTreeMap<String, u32>,
    pub spacing: BTreeMap<String, u32>,
    pub typography: Typography,
    pub shadows: BTreeMap<String, (Shadow, Color)>,
    pub blur: Blur,
    pub motion: Motion,
    pub window: Window,
    /// Lichtfelder des Standard-Hintergrunds mit geparster Farbe.
    pub wallpaper: Vec<(Glow, Color)>,
    /// Weitere mitgelieferte Hintergründe in Anzeigereihenfolge
    pub wallpapers: Vec<Art>,
    pub dock: Dock,
    pub panel: Panel,
    pub pointer: Pointer,
    pub touch: Touch,
}

/// Farb-Tokens, die jede Oberfläche voraussetzen darf.
pub const REQUIRED_COLORS: &[&str] = &[
    "background",
    "surface",
    "surface-raised",
    "surface-sunken",
    "overlay",
    "border",
    "text-primary",
    "text-secondary",
    "text-tertiary",
    "text-disabled",
    "text-on-accent",
    "accent",
    "accent-hover",
    "accent-pressed",
    "success",
    "warning",
    "danger",
    "info",
    "state-hover",
    "state-pressed",
    "state-selected",
    "focus-ring",
];

impl Tokens {
    pub fn parse(src: &str) -> Result<Self, TokenError> {
        let raw: RawTokens = toml::from_str(src).map_err(|e| TokenError(e.to_string()))?;
        let mut colors = BTreeMap::new();
        for (k, v) in &raw.color {
            colors.insert(k.clone(), Color::parse(v).map_err(|e| TokenError(format!("color.{k}: {e}")))?);
        }
        for req in REQUIRED_COLORS {
            if !colors.contains_key(*req) {
                return Err(TokenError(format!("Pflicht-Farbe fehlt: color.{req}")));
            }
        }
        let mut shadows = BTreeMap::new();
        for (k, s) in raw.shadow {
            let c = Color::parse(&s.color).map_err(|e| TokenError(format!("shadow.{k}: {e}")))?;
            shadows.insert(k, (s, c));
        }
        let mut wallpaper = Vec::new();
        for (k, g) in raw.wallpaper {
            let c = Color::parse(&g.color).map_err(|e| TokenError(format!("wallpaper.{k}: {e}")))?;
            wallpaper.push((g, c));
        }
        let mut arts: Vec<(u32, Art)> = Vec::new();
        for (id, a) in raw.wallpapers {
            let colors = a.colors.iter().map(|c| Color::parse(c)).collect::<Result<Vec<_>, _>>();
            let colors = colors.map_err(|e| TokenError(format!("wallpapers.{id}: {e}")))?;
            if colors.len() != a.kind.colors() {
                return Err(TokenError(format!("wallpapers.{id}: {} Farben nötig, {} da", a.kind.colors(), colors.len())));
            }
            arts.push((a.order, Art { id, name: a.name, kind: a.kind, colors }));
        }
        arts.sort_by_key(|(order, _)| *order);
        let wallpapers = arts.into_iter().map(|(_, a)| a).collect();
        let t = Tokens {
            colors,
            radius: raw.radius,
            spacing: raw.spacing,
            typography: raw.typography,
            shadows,
            blur: raw.blur,
            motion: raw.motion,
            window: raw.window,
            wallpaper,
            wallpapers,
            dock: raw.dock,
            panel: raw.panel,
            pointer: raw.pointer,
            touch: raw.touch,
        };
        t.validate()?;
        Ok(t)
    }

    /// Prüft Design-Regeln aus DESIGN.md (Kontrast, Raster, Bewegung).
    pub fn validate(&self) -> Result<(), TokenError> {
        let bg = self.color("background");
        let surface = self.color("surface").over(bg);
        let check = |name: &str, min: f64| -> Result<(), TokenError> {
            let c = self.color(name).over(surface).contrast(surface);
            if c < min {
                return Err(TokenError(format!("Kontrast {name} auf surface = {c:.2}, verlangt ≥ {min}")));
            }
            Ok(())
        };
        check("text-primary", 12.0)?;
        check("text-secondary", 7.0)?;
        check("text-tertiary", 3.0)?;
        let on_accent = self.color("text-on-accent").contrast(self.color("accent-pressed").over(surface));
        if on_accent < 3.0 {
            return Err(TokenError(format!("text-on-accent auf accent-pressed: {on_accent:.2} < 3.0")));
        }
        for (k, v) in &self.spacing {
            if *v != 2 && v % 4 != 0 {
                return Err(TokenError(format!("spacing.{k}={v} liegt nicht im 4-px-Raster")));
            }
        }
        let m = &self.motion;
        if !(m.instant < m.fast && m.fast < m.normal && m.normal < m.slow) {
            return Err(TokenError("motion-Dauern müssen streng steigen".into()));
        }
        for (name, c) in [
            ("ease-standard", m.ease_standard),
            ("ease-decelerate", m.ease_decelerate),
            ("ease-accelerate", m.ease_accelerate),
            ("ease-out", m.ease_out),
            ("ease-spring", m.ease_spring),
        ] {
            if !(0.0..=1.0).contains(&c[0]) || !(0.0..=1.0).contains(&c[2]) {
                return Err(TokenError(format!("motion.{name}: x-Kontrollpunkte müssen in [0,1] liegen")));
            }
        }
        if !(0.0..=1.0).contains(&self.window.glass_tint) {
            return Err(TokenError("window.glass-tint muss in [0,1] liegen".into()));
        }
        if self.window.refraction < 0.0 || self.window.refraction > self.window.bevel as f32 {
            return Err(TokenError("window.refraction muss in [0, window.bevel] liegen".into()));
        }
        if !(0.0..=24.0).contains(&self.window.grain) {
            return Err(TokenError("window.grain muss in [0,24] liegen".into()));
        }
        Ok(())
    }

    /// Farbe nach Name. Panik bei unbekanntem Namen ist gewollt: Tippfehler im Code sollen
    /// sofort auffallen; Pflichtfarben sind beim Parsen garantiert.
    pub fn color(&self, name: &str) -> Color {
        *self.colors.get(name).unwrap_or_else(|| panic!("unbekanntes Farb-Token: {name}"))
    }

    pub fn radius(&self, name: &str) -> u32 {
        *self.radius.get(name).unwrap_or_else(|| panic!("unbekanntes Radius-Token: {name}"))
    }

    pub fn spacing(&self, name: &str) -> u32 {
        *self.spacing.get(name).unwrap_or_else(|| panic!("unbekanntes Abstands-Token: {name}"))
    }

    /// Erzeugt das QML-Singleton `Theme.qml` für das Modul `Nocta.Design`.
    pub fn to_qml(&self) -> String {
        fn ident(k: &str) -> String {
            let mut out = String::new();
            let mut up = false;
            for ch in k.chars() {
                if ch == '-' {
                    up = true;
                } else if up {
                    out.extend(ch.to_uppercase());
                    up = false;
                } else {
                    out.push(ch);
                }
            }
            out
        }
        let mut s = String::from("// Automatisch erzeugt aus design/tokens.toml – nicht von Hand ändern.\n");
        s += "// Erzeugen: cargo run -p nocta-design --bin nocta-design-gen -- qml > shell/Nocta/Design/Theme.qml\n";
        s += "pragma Singleton\nimport QtQuick\n\nQtObject {\n";
        for (k, c) in &self.colors {
            s += &format!("    readonly property color {}: \"{}\"\n", ident(&format!("color-{k}")), c.to_qml());
        }
        for (k, v) in &self.radius {
            s += &format!("    readonly property int {}: {v}\n", ident(&format!("radius-{k}")));
        }
        for (k, v) in &self.spacing {
            s += &format!("    readonly property int {}: {v}\n", ident(&format!("spacing-{k}")));
        }
        let t = &self.typography;
        s += &format!("    readonly property string fontFamily: \"{}\"\n", t.family);
        s += &format!("    readonly property string fontFamilyMono: \"{}\"\n", t.family_mono);
        for (k, v) in [
            ("Caption", t.size_caption),
            ("Body", t.size_body),
            ("BodyLg", t.size_body_lg),
            ("Title", t.size_title),
            ("Headline", t.size_headline),
            ("Display", t.size_display),
        ] {
            s += &format!("    readonly property int fontSize{k}: {v}\n");
        }
        s += &format!("    readonly property real lineHeight: {}\n", t.line_height);
        let m = &self.motion;
        // Einstellungen → Animationen: Faktor aus apps/shared/motion.h (0 = ohne Bewegung)
        s += "    readonly property real motionFactor: typeof NoctaMotion !== \"undefined\" && NoctaMotion !== null ? NoctaMotion.factor : 1\n";
        for (k, v) in [
            ("Instant", m.instant),
            ("Fast", m.fast),
            ("Normal", m.normal),
            ("Slow", m.slow),
            ("Hover", m.hover),
            ("Press", m.press),
            ("Open", m.open),
            ("Close", m.close),
        ] {
            s += &format!("    readonly property int duration{k}: Math.round({v} * motionFactor)\n");
        }
        for (k, c) in [
            ("Standard", m.ease_standard),
            ("Decelerate", m.ease_decelerate),
            ("Accelerate", m.ease_accelerate),
            ("Out", m.ease_out),
            ("Spring", m.ease_spring),
        ] {
            s += &format!("    readonly property var ease{k}: [{}, {}, {}, {}, 1, 1]\n", c[0], c[1], c[2], c[3]);
        }
        s += &format!("    readonly property int panelHeight: {}\n", self.panel.height);
        s += &format!("    readonly property int dockIconSize: {}\n", self.dock.icon_size);
        s += &format!("    readonly property int titlebarHeight: {}\n", self.window.titlebar_height);
        s += "}\n";
        s
    }
}

/// Die eingebetteten, validierten Tokens (einmal geparst).
pub fn tokens() -> &'static Tokens {
    static T: OnceLock<Tokens> = OnceLock::new();
    T.get_or_init(|| Tokens::parse(TOKENS_TOML).expect("design/tokens.toml ist ungültig"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_tokens_are_valid() {
        let t = tokens();
        assert_eq!(t.color("accent"), Color::parse("#5EE8D2").unwrap());
        assert!(t.radius("lg") > t.radius("md"));
    }

    #[test]
    fn color_parsing() {
        assert_eq!(Color::parse("#FF000080").unwrap(), Color { r: 255, g: 0, b: 0, a: 128 });
        assert!(Color::parse("FF0000").is_err());
        assert!(Color::parse("#GG0000").is_err());
        assert!(Color::parse("#FFF").is_err());
    }

    #[test]
    fn contrast_matches_wcag_reference() {
        let black = Color::parse("#000000").unwrap();
        let white = Color::parse("#FFFFFF").unwrap();
        assert!((black.contrast(white) - 21.0).abs() < 1e-9);
        assert!((white.contrast(white) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn validation_rejects_low_contrast() {
        let bad = TOKENS_TOML.replace("text-primary      = \"#F4FBFA\"", "text-primary      = \"#30333A\"");
        let err = Tokens::parse(&bad).unwrap_err();
        assert!(err.0.contains("text-primary"), "{err}");
    }

    #[test]
    fn validation_rejects_off_grid_spacing() {
        let bad = TOKENS_TOML.replace("md  = 12", "md  = 13");
        assert!(Tokens::parse(&bad).unwrap_err().0.contains("4-px-Raster"));
    }

    #[test]
    fn qml_output_contains_tokens() {
        let q = tokens().to_qml();
        assert!(q.contains("pragma Singleton"));
        assert!(q.contains("readonly property color colorAccent: \"#ff5ee8d2\""));
        assert!(q.contains("readonly property int radiusLg: 14"));
        assert!(q.contains("durationNormal: Math.round(220 * motionFactor)"));
    }
}
