//! Dock: schwebende Glasleiste unten mit angehefteten und laufenden Apps.
//!
//! Klick auf eine App ohne Fenster startet sie; mit Fenster übernimmt der Compositor
//! (`activate_app`): aktives Fenster minimieren, sonst nach vorn holen oder zurückholen.

use crate::desktop::App;
use crate::icons;
use nocta_design::{tokens, Color};
use tiny_skia::{Pixmap, Transform};

/// Fenster laut Compositor-IPC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Win {
    pub app_id: String,
    pub focused: bool,
    pub minimized: bool,
    /// Fenstertitel: Ersatz, wenn zur app_id keine Starterdatei passt (z. B. zenity-Dialog
    /// „Steam installer“ → Steam)
    pub title: String,
}

/// App eines Fensters: über die app_id; passt nur eine versteckte Starterdatei (NoDisplay, z. B.
/// org.gnome.Zenity) oder keine, zählt der Titel (zenity-Dialog „Steam installer“ → Steam).
/// Mehrere Treffer: genaueste Zuordnung zuerst (Desktop-ID vor Programmname), außer der Titel
/// nennt genau eine der passenden Apps (Installer im Terminal: „Steam installieren“).
fn app_for<'a>(apps: &'a [App], w: &Win) -> Option<&'a App> {
    let titled =
        apps.iter().find(|a| !a.no_display && a.matches(&w.app_id) && !w.title.is_empty() && a.name.eq_ignore_ascii_case(w.title.trim()));
    if titled.is_some() {
        return titled;
    }
    let by_id = apps.iter().filter_map(|a| Some((a, a.match_rank(&w.app_id)?))).min_by_key(|(a, r)| (a.no_display, *r)).map(|(a, _)| a);
    match by_id {
        Some(a) if !a.no_display => Some(a),
        hidden => app_by_title(apps, &w.title).or(hidden),
    }
}

/// App zu einem Fenster ohne passende Starterdatei über den Titel finden: Das erste Wort des
/// Titels ist der Name einer App (mindestens drei Zeichen, Groß-/Kleinschreibung egal).
fn app_by_title<'a>(apps: &'a [App], title: &str) -> Option<&'a App> {
    let first = title.split_whitespace().next()?.trim_matches(|c: char| !c.is_alphanumeric());
    if first.chars().count() < 3 {
        return None;
    }
    // Name, erstes Wort des Namens („Steam (Runtime)“), Desktop-ID oder Programmname
    apps.iter().filter(|a| !a.no_display).find(|a| {
        let name_first = a.name.split_whitespace().next().unwrap_or("");
        a.name.eq_ignore_ascii_case(first) || name_first.eq_ignore_ascii_case(first) || a.matches(first)
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Eindeutiger Schlüssel (Desktop-ID oder `window:<app_id>`).
    pub key: String,
    pub app: Option<App>,
    pub label: String,
    pub icon: String,
    /// `app_id`s der Fenster dieser App (leer: läuft nicht).
    pub windows: Vec<String>,
    pub focused: bool,
    pub pinned: bool,
}

impl Entry {
    pub fn running(&self) -> bool {
        !self.windows.is_empty()
    }
}

/// Angeheftete Apps zuerst (Reihenfolge der Konfiguration), dahinter laufende, nicht angeheftete.
pub fn entries(pinned: &[String], apps: &[App], wins: &[Win]) -> Vec<Entry> {
    let mut out: Vec<Entry> = pinned
        .iter()
        .filter_map(|id| apps.iter().find(|a| &a.id == id))
        .map(|a| Entry {
            key: a.id.clone(),
            app: Some(a.clone()),
            label: a.name.clone(),
            icon: a.icon.clone(),
            windows: Vec::new(),
            focused: false,
            pinned: true,
        })
        .collect();
    for w in wins {
        let own = app_for(apps, w);
        let idx = out.iter().position(|e| {
            e.app.as_ref().is_some_and(|a| match own {
                // Pinned-Eintrag derselben App, auch wenn mehrere Starterdateien passen
                Some(o) => {
                    // Andere Starterdatei: nur ein angepinnter Eintrag, der mindestens so genau
                    // passt, und nicht, wenn der Fenstertitel die eigene App nennt (Installer)
                    o.id == a.id
                        || (e.pinned
                            && !o.no_display
                            && !o.name.eq_ignore_ascii_case(w.title.trim())
                            && a.match_rank(&w.app_id).is_some_and(|r| o.match_rank(&w.app_id).is_some_and(|ro| r <= ro)))
                }
                None => false,
            }) || e.key == format!("window:{}", w.app_id)
        });
        let idx = match idx {
            Some(i) => i,
            None => {
                let app = own.cloned();
                out.push(Entry {
                    key: app.as_ref().map(|a| a.id.clone()).unwrap_or_else(|| format!("window:{}", w.app_id)),
                    label: app.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| w.app_id.clone()),
                    icon: app.as_ref().map(|a| a.icon.clone()).unwrap_or_else(|| w.app_id.clone()),
                    app,
                    windows: Vec::new(),
                    focused: false,
                    pinned: false,
                });
                out.len() - 1
            }
        };
        out[idx].windows.push(w.app_id.clone());
        out[idx].focused |= w.focused && !w.minimized;
    }
    out
}

/// Geometrie: Kachelgröße, Innenabstand, Abstand zwischen Kacheln.
pub struct Layout {
    pub icon: f32,
    pub pad: f32,
    pub gap: f32,
    /// Index der ersten nicht angehefteten App (dort sitzt ein Trenner), falls vorhanden.
    pub divider: Option<usize>,
    pub n: usize,
}

impl Layout {
    pub fn new(entries: &[Entry]) -> Self {
        let t = tokens();
        let first_unpinned = entries.iter().position(|e| !e.pinned);
        let divider = first_unpinned.filter(|&i| i > 0);
        Layout { icon: t.dock.icon_size as f32, pad: t.dock.padding as f32, gap: t.spacing("sm") as f32, divider, n: entries.len() }
    }

    fn divider_w(&self) -> f32 {
        if self.divider.is_some() {
            self.gap + 1.0
        } else {
            0.0
        }
    }

    pub fn size(&self) -> (i32, i32) {
        let n = self.n.max(1) as f32;
        let w = 2.0 * self.pad + n * self.icon + (n - 1.0) * self.gap + self.divider_w();
        (w.ceil() as i32, (self.icon + 2.0 * self.pad + 4.0).ceil() as i32)
    }

    /// Linke Kante der Kachel `i`.
    pub fn x(&self, i: usize) -> f32 {
        let extra = if self.divider.is_some_and(|d| i >= d) { self.divider_w() } else { 0.0 };
        self.pad + i as f32 * (self.icon + self.gap) + extra
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let (_, h) = self.size();
        if y < 0.0 || y >= h as f64 {
            return None;
        }
        (0..self.n).find(|&i| {
            let x0 = (self.x(i) - self.gap / 2.0) as f64;
            x >= x0 && x < x0 + (self.icon + self.gap) as f64
        })
    }
}

fn sk(c: Color, a: f32) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * a).round() as u8)
}

fn paint(c: Color, a: f32) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    p.anti_alias = true;
    p.set_color(sk(c, a));
    p
}

/// Inhalt des Docks (ARGB8888, transparent; Glas vom Compositor). `icons[i]` gehört zu `entries[i]`.
/// `hover[i]`/`press[i]` sind animierte Anteile 0..1 (fehlende Einträge = 0).
pub fn render(entries: &[Entry], icons: &[Pixmap], hover: &[f32], press: &[f32]) -> (i32, i32, Vec<u8>) {
    let t = tokens();
    let l = Layout::new(entries);
    let (w, h) = l.size();
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let top = l.pad;
    for (i, e) in entries.iter().enumerate() {
        let x = l.x(i);
        let (hov, prs) = (hover.get(i).copied().unwrap_or(0.0), press.get(i).copied().unwrap_or(0.0));
        if hov > 0.001 {
            // Glaskachel hinter dem Icon, blendet mit dem Hover ein und wächst leicht mit
            let g = 2.0 + 2.0 * hov;
            if let Some(p) = icons::rounded(x - g, top - g, l.icon + 2.0 * g, l.icon + 2.0 * g, t.radius("md") as f32 + g) {
                pm.fill_path(&p, &paint(t.color("state-hover"), hov.min(1.0)), tiny_skia::FillRule::Winding, Transform::identity(), None);
            }
        }
        if let Some(icon) = icons.get(i) {
            // Hover hebt um bis zu 3 px (Feder darf leicht überschießen), Drücken senkt und staucht
            let lift = -3.0 * hov + 3.0 * prs;
            let k = 1.0 + 0.04 * hov - 0.08 * prs;
            let off = l.icon * (1.0 - k) / 2.0;
            let tr = Transform::from_row(k, 0.0, 0.0, k, x + off, top + lift + off);
            let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            pm.draw_pixmap(0, 0, icon.as_ref(), &paint, tr, None);
        }
        if e.running() {
            let (cx, cy) = (x + l.icon / 2.0, h as f32 - 4.0);
            let (c, r) = if e.focused { (t.color("accent"), 2.5) } else { (t.color("text-secondary"), 2.0) };
            let mut pb = tiny_skia::PathBuilder::new();
            pb.push_circle(cx, cy, r);
            if let Some(p) = pb.finish() {
                pm.fill_path(&p, &paint(c, 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
            }
        }
    }
    if let Some(d) = l.divider {
        let x = (l.x(d) - l.gap - 0.5).round();
        if let Some(r) = tiny_skia::Rect::from_xywh(x, top + 8.0, 1.0, l.icon - 16.0) {
            pm.fill_rect(r, &paint(t.color("divider"), 1.0), Transform::identity(), None);
        }
    }
    let mut out = pm.data().to_vec();
    for p in out.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    (w, h, out)
}

/// Angeheftete Apps aus `~/.config/nocta/dock` (eine Desktop-ID je Zeile); sonst Vorgabe.
pub fn pinned(apps: &[App]) -> Vec<String> {
    if let Some(s) = dock_config().and_then(|p| std::fs::read_to_string(p).ok()) {
        return s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string).collect();
    }
    const DEFAULT: &[&str] =
        &["org.codeberg.dnkl.foot", "nocta-files", "nocta-settings", "firefox-esr", "firefox", "chromium", "libreoffice-writer", "vim"];
    DEFAULT.iter().filter(|id| apps.iter().any(|a| a.id == **id)).map(|s| s.to_string()).collect()
}

// ---- Kontextmenü (Rechtsklick) ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Pin,
    Unpin,
    NewWindow,
    Quit,
}

/// Menüpunkte für einen Eintrag
pub fn menu_items(e: &Entry) -> Vec<(MenuAction, &'static str)> {
    let mut v = Vec::new();
    if e.app.is_some() {
        if e.running() {
            v.push((MenuAction::NewWindow, "Neues Fenster"));
        }
        v.push(if e.pinned { (MenuAction::Unpin, "Aus dem Dock entfernen") } else { (MenuAction::Pin, "Im Dock behalten") });
    }
    if e.running() {
        v.push((MenuAction::Quit, if e.windows.len() > 1 { "Alle Fenster schließen" } else { "Beenden" }));
    }
    v
}

fn dock_config() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")))
        .map(|d| d.join("nocta/dock"))
}

/// Anheften bzw. lösen und `~/.config/nocta/dock` schreiben (Reihenfolge bleibt, neu ans Ende)
pub fn set_pinned(apps: &[App], id: &str, on: bool) -> std::io::Result<Vec<String>> {
    let mut list = pinned(apps);
    list.retain(|x| x != id);
    if on {
        list.push(id.to_string());
    }
    if let Some(p) = dock_config() {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(p, list.iter().map(|l| format!("{l}\n")).collect::<String>())?;
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::parse;

    fn app(id: &str, exec: &str) -> App {
        parse(id, &format!("[Desktop Entry]\nType=Application\nName={id}\nIcon={exec}\nExec={exec}\n"), "de").unwrap()
    }

    #[test]
    fn pinned_first_then_running_with_flags() {
        let apps = vec![app("org.codeberg.dnkl.foot", "foot"), app("files", "nocta-files")];
        let wins = vec![
            Win { app_id: "foot".into(), focused: true, minimized: false, title: String::new() },
            Win { app_id: "foot".into(), focused: false, minimized: true, title: String::new() },
            Win { app_id: "fremd".into(), focused: false, minimized: false, title: String::new() },
        ];
        let e = entries(&["org.codeberg.dnkl.foot".into(), "files".into()], &apps, &wins);
        assert_eq!(e.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["org.codeberg.dnkl.foot", "files", "window:fremd"]);
        assert_eq!(e[0].windows.len(), 2);
        assert!(e[0].focused && e[0].running());
        assert!(!e[1].running());
        assert!(!e[2].pinned && e[2].running());
        assert_eq!(Layout::new(&e).divider, Some(2));
    }

    #[test]
    fn terminal_windows_keep_terminal_icon_installer_window_its_own() {
        // Installer, die über foot starten, stehen alphabetisch oft vor foot
        let mut inst = parse(
            "nocta-steam-install",
            "[Desktop Entry]\nType=Application\nName=Steam installieren\nIcon=steam\nExec=foot --title \"Steam installieren\" /usr/bin/nocta-steam-install\n",
            "de",
        )
        .unwrap();
        inst.name = "Steam installieren".into();
        let apps = vec![inst, app("org.codeberg.dnkl.foot", "foot")];
        let wins = vec![
            Win { app_id: "foot".into(), focused: true, minimized: false, title: "~".into() },
            Win { app_id: "foot".into(), focused: false, minimized: false, title: "Steam installieren".into() },
        ];
        let e = entries(&[], &apps, &wins);
        assert_eq!(
            e.iter().map(|e| (e.key.as_str(), e.icon.as_str())).collect::<Vec<_>>(),
            [("org.codeberg.dnkl.foot", "foot"), ("nocta-steam-install", "steam")]
        );
        // Angepinnter Installer sammelt keine fremden Terminalfenster ein
        let e = entries(&["nocta-steam-install".into()], &apps, &wins[..1]);
        assert_eq!(
            e.iter().map(|e| (e.key.as_str(), e.windows.len())).collect::<Vec<_>>(),
            [("nocta-steam-install", 0), ("org.codeberg.dnkl.foot", 1)]
        );
    }

    #[test]
    fn dialog_without_desktop_file_joins_app_by_title() {
        let mut steam = app("steam", "steam");
        steam.name = "Steam".into();
        let apps = vec![steam];
        let zenity =
            parse("org.gnome.Zenity", "[Desktop Entry]\nType=Application\nName=Zenity\nExec=zenity\nNoDisplay=true\n", "de").unwrap();
        let apps = vec![apps[0].clone(), zenity];
        let wins = vec![
            Win { app_id: "zenity".into(), focused: true, minimized: false, title: "Steam installer".into() },
            Win { app_id: "zenity".into(), focused: false, minimized: false, title: "Frage".into() },
        ];
        let e = entries(&[], &apps, &wins);
        assert_eq!(e.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["steam", "org.gnome.Zenity"]);
        assert_eq!(e[0].icon, "steam");
        // Debian nennt die App anders als den Fenstertitel: Treffer über Desktop-ID
        let mut deb = app("steam", "steam");
        deb.name = "Steam (Runtime)".into();
        let e = entries(&[], &[deb.clone(), apps[1].clone()], &wins[..1]);
        assert_eq!(e[0].key, "steam");
        deb.name = "Valve-Spiele".into();
        let e = entries(&[], &[deb, apps[1].clone()], &wins[..1]);
        assert_eq!(e[0].key, "steam");
    }

    #[test]
    fn layout_hit_testing_matches_tiles() {
        let apps = vec![app("a", "a"), app("b", "b")];
        let e = entries(&["a".into(), "b".into()], &apps, &[]);
        let l = Layout::new(&e);
        let (w, h) = l.size();
        assert_eq!(w as f32, 2.0 * l.pad + 2.0 * l.icon + l.gap);
        assert_eq!(l.hit((l.x(0) + 10.0) as f64, 20.0), Some(0));
        assert_eq!(l.hit((l.x(1) + l.icon - 1.0) as f64, 20.0), Some(1));
        assert_eq!(l.hit(10.0, h as f64 + 1.0), None);
    }

    #[test]
    fn render_marks_running_and_focused_apps() {
        let apps = vec![app("a", "a"), app("b", "b")];
        let wins = vec![Win { app_id: "a".into(), focused: true, minimized: false, title: String::new() }];
        let e = entries(&["a".into(), "b".into()], &apps, &wins);
        let ic: Vec<_> = e.iter().map(|e| icons::fallback(&e.label, tokens().dock.icon_size)).collect();
        let (w, h, px) = render(&e, &ic, &[], &[]);
        let l = Layout::new(&e);
        let at = |x: f32, y: i32| {
            let i = ((y * w + x as i32) * 4) as usize;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        let dot_a = at(l.x(0) + l.icon / 2.0, h - 4);
        assert!(dot_a[3] > 200 && dot_a[1] > 150, "Lagunen-Punkt unter aktiver App: {dot_a:?}");
        assert_eq!(at(l.x(1) + l.icon / 2.0, h - 4)[3], 0, "kein Punkt unter nicht laufender App");
        assert_eq!(px[3], 0, "Grund transparent");
    }
}
