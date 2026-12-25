//! Menüs fremder Toolkits im Nocta-Look (D-142): GTK 3 (Thema „Nocta“ über Adwaita-dunkel, auch
//! Grundlage für Electron/Chromium-Farben) und Firefox (Benutzer-Stilvorlage über nocta.cfg).
//! Vorbild ist das Menü der Nocta-Apps (apps/store/qml/AppMenu.qml): eingelassene Fläche,
//! Lichtkante, Radius lg, 6 px Innenabstand, Einträge mit Radius md und Hover-Overlay.
//! Erzeugt mit `nocta-design-gen gtk3-css` bzw. `firefox-css`; CI vergleicht die Dateien im Overlay.

use crate::{Color, Tokens};

/// CSS-Farbe; Deckkraft mit drei Nachkommastellen
pub fn css(c: Color) -> String {
    if c.a == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    } else {
        format!("rgba({}, {}, {}, {:.3})", c.r, c.g, c.b, c.a as f64 / 255.0)
    }
}

struct Look {
    bg: String,
    hover: String,
    selected: String,
    edge: String,
    divider: String,
    text: String,
    text2: String,
    disabled: String,
    accent: String,
    shadow: String,
    r_menu: u32,
    r_item: u32,
    pad: u32,
    font: String,
    size: u32,
}

fn look(t: &Tokens) -> Look {
    let bg = t.color("surface-sunken");
    Look {
        bg: css(bg),
        // Menüs fremder Apps haben kein Glas dahinter: Overlays deckend vorrechnen
        hover: css(t.color("state-hover").over(bg)),
        selected: css(t.color("state-selected").over(bg)),
        edge: css(t.color("edge-light")),
        divider: css(t.color("divider")),
        text: css(t.color("text-primary")),
        text2: css(t.color("text-secondary")),
        disabled: css(t.color("text-disabled")),
        accent: css(t.color("accent")),
        shadow: css(t.color("belly")),
        r_menu: t.radius("lg"),
        r_item: t.radius("md"),
        pad: t.spacing("sm") - 2, // 6 px wie AppMenu.qml
        font: t.typography.family.clone(),
        size: t.typography.size_body,
    }
}

const HEAD: &str = "/* Erzeugt von nocta-design-gen aus design/tokens.toml – nicht von Hand ändern. */\n";

pub fn gtk3_css(t: &Tokens) -> String {
    let l = look(t);
    let Look { bg, hover, selected, edge, divider, text, text2, disabled, accent, shadow, r_menu, r_item, pad, font, size } = l;
    format!(
        r#"{HEAD}/* GTK-3-Thema „Nocta“: Adwaita dunkel, Menüs und Popover wie in den Nocta-Apps. */
@import url("resource:///org/gtk/libgtk/theme/Adwaita/gtk-contained-dark.css");

.csd.popup decoration, .popup decoration {{
  border-radius: {r_menu}px;
  box-shadow: 0 6px 18px {shadow}, 0 0 0 1px {edge};
}}
menu, .menu, .context-menu {{
  background-color: {bg};
  border: none;
  border-radius: {r_menu}px;
  padding: {pad}px;
  font-family: "{font}";
  font-size: {size}px;
}}
menu menuitem, .menu menuitem, .context-menu menuitem {{
  min-height: 22px;
  padding: 6px 10px;
  border-radius: {r_item}px;
  color: {text};
  text-shadow: none;
}}
menu menuitem:hover, .menu menuitem:hover, .context-menu menuitem:hover {{
  background-color: {hover};
  color: {text};
}}
menu menuitem:disabled, .menu menuitem:disabled {{ color: {disabled}; }}
menu menuitem accelerator, .menu menuitem accelerator {{ color: {text2}; }}
menu menuitem check:checked, menu menuitem radio:checked {{ color: {accent}; }}
menu separator, .menu separator {{
  margin: 4px 6px;
  min-height: 1px;
  background-color: {divider};
}}
menu > arrow {{ background-color: {bg}; border: none; }}
popover.background, popover.menu {{
  background-color: {bg};
  border: 1px solid {edge};
  border-radius: {r_menu}px;
  box-shadow: 0 6px 18px {shadow};
  padding: {pad}px;
}}
popover modelbutton {{ padding: 6px 10px; border-radius: {r_item}px; color: {text}; }}
popover modelbutton:hover {{ background-color: {hover}; }}
popover separator {{ background-color: {divider}; margin: 4px 6px; }}
*:selected, entry selection, textview text selection {{ background-color: {selected}; color: {text}; }}
"#
    )
}

pub fn firefox_css(t: &Tokens) -> String {
    let Look { bg, hover, edge, divider, text, text2, disabled, r_menu, r_item, pad, font, size, .. } = look(t);
    format!(
        r#"{HEAD}/* Firefox: Rechtsklick-, Menüleisten- und Auswahlmenüs im Nocta-Look. nocta.cfg meldet die
   Datei als Benutzer-Stilvorlage an; sie trifft nur XUL-Elemente, also nie Webseiten. */
@namespace url("http://www.mozilla.org/keymaster/gatekeeper/there.is.only.xul");

menupopup {{
  --panel-background: {bg} !important;
  --panel-color: {text} !important;
  --panel-border-color: {edge} !important;
  --panel-border-radius: {r_menu}px !important;
  --panel-padding: {pad}px !important;
  --menu-background-color: {bg} !important;
  --menu-color: {text} !important;
  --menu-border-color: {edge} !important;
  --menu-disabled-color: {disabled} !important;
  --menuitem-hover-background-color: {hover} !important;
  --menuitem-border-radius: {r_item}px !important;
  --menuitem-padding: 6px 10px !important;
  font-family: "{font}" !important;
  font-size: {size}px !important;
}}
menupopup::part(content) {{
  background-color: {bg} !important;
  color: {text} !important;
  border: 1px solid {edge} !important;
  border-radius: {r_menu}px !important;
  padding: {pad}px !important;
}}
menupopup > menuitem, menupopup > menu {{
  border-radius: {r_item}px !important;
  padding: 6px 10px !important;
  margin: 0 !important;
  min-height: 32px !important;
  color: {text} !important;
}}
menupopup > menuitem[_moz-menuactive], menupopup > menu[_moz-menuactive] {{
  background-color: {hover} !important;
  color: {text} !important;
}}
menupopup > menuitem[disabled="true"], menupopup > menu[disabled="true"] {{ color: {disabled} !important; }}
menupopup .menu-accel, menupopup .menu-accel-container {{ color: {text2} !important; }}
menupopup > menuseparator {{
  appearance: none !important;
  border-top: 1px solid {divider} !important;
  margin: 4px 6px !important;
  padding: 0 !important;
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_colors() {
        assert_eq!(css(Color { r: 0x17, g: 0x22, b: 0x2a, a: 255 }), "#17222a");
        assert_eq!(css(Color { r: 255, g: 255, b: 255, a: 0x47 }), "rgba(255, 255, 255, 0.278)");
    }

    #[test]
    fn generated_sheets_use_tokens() {
        let t = crate::tokens();
        let g = gtk3_css(t);
        assert!(g.contains(&format!("border-radius: {}px", t.radius("lg"))));
        assert!(g.contains(&css(t.color("surface-sunken"))));
        let f = firefox_css(t);
        assert!(f.contains("@namespace"), "nur XUL, nie Webseiten");
        assert_eq!(f.matches('{').count(), f.matches('}').count());
        assert_eq!(g.matches('{').count(), g.matches('}').count());
    }
}
