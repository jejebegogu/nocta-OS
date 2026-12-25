//! Launcher: zentrierte Glasfläche mit Suchfeld und Trefferliste (Apps).
//! Tippen filtert, ↑/↓ wählt, Enter startet, Esc schließt.

use crate::desktop::App;
use crate::icons;
use crate::text::{self, Weight};
use nocta_design::{tokens, Color};
use nocta_i18n::tr;
use tiny_skia::{Pixmap, Transform};

pub const WIDTH: i32 = 620;
pub const ROWS: usize = 7;
const FIELD_H: f32 = 52.0;
pub const ROW_H: f32 = 44.0;
pub const ICON: u32 = 28;

pub fn height() -> i32 {
    let p = tokens().spacing("md") as f32;
    (p + FIELD_H + p + ROWS as f32 * ROW_H + p).ceil() as i32
}

/// Suchwörter der Einstellungen (D-097), dieselbe Datei wie in nocta-settings.
pub const SETTINGS_SEARCH: &str = "/usr/share/nocta/settings-search.json";
const SETTINGS_PREFIX: &str = "nocta-settings:";

/// Zusatz hinter dem Namen einer ganzen Seite
const SETTINGS_SUFFIX: &str = " – Einstellungen";

/// Einträge „Einstellung (Seite)“ aus settings-search.json; öffnen nocta-settings direkt an der
/// Stelle (`--page SEITE --find TITEL`). Ohne Suchtext erscheinen sie nicht (siehe `score`).
pub fn settings_entries(json: &str) -> Vec<App> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let quote = |s: &str| format!("'{}'", s.replace('\'', ""));
    let mut out: Vec<App> = Vec::new();
    for e in v["entries"].as_array().into_iter().flatten() {
        let Some(page) = e["page"].as_str() else { continue };
        let title = e["title"].as_str();
        let name = match title {
            Some(t) => format!("{} ({})", tr(t), tr(page)),
            None => format!("{}{}", tr(page), tr(SETTINGS_SUFFIX)),
        };
        let mut exec = format!("nocta-settings --page {}", quote(page));
        if let Some(t) = title {
            exec.push_str(&format!(" --find {}", quote(t)));
        }
        let mut keywords: Vec<String> = e["words"].as_str().unwrap_or("").split_whitespace().map(str::to_string).collect();
        // Beide Sprachen treffen, egal wie die Oberfläche eingestellt ist
        for t in [Some(page), title].into_iter().flatten() {
            keywords.extend([t, nocta_i18n::english(t).unwrap_or("")].iter().flat_map(|t| t.split_whitespace()).map(str::to_string));
        }
        let id = format!("{SETTINGS_PREFIX}{page}/{}", title.unwrap_or(""));
        if out.iter().any(|a| a.id == id) {
            continue;
        }
        out.push(App { id, name, icon: "nocta-settings".into(), exec, wm_class: None, no_display: false, keywords });
    }
    out
}

/// Trefferwert einer App für `q` (kleingeschrieben); `None` = kein Treffer.
pub fn score(app: &App, q: &str) -> Option<u32> {
    let setting = app.id.starts_with(SETTINGS_PREFIX);
    if q.is_empty() {
        return (!setting).then_some(1);
    }
    // Einstellungsseiten erst ab zwei Zeichen und immer hinter allen passenden Apps (Apps haben
    // mindestens 20). Gezählt wird nur der eigene Name der Seite bzw. Zeile, nicht der Zusatz
    // „– Einstellungen“, sonst träfe „ein“ jede Seite.
    if setting {
        if q.chars().count() < 2 {
            return None;
        }
        let name = app.name.to_lowercase();
        let own = name.trim_end_matches(tr(SETTINGS_SUFFIX).to_lowercase().as_str());
        return if own.starts_with(q) {
            Some(15)
        } else if own.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) {
            Some(12)
        } else if app.keywords.iter().any(|k| k.to_lowercase().starts_with(q)) {
            Some(5)
        } else {
            None
        };
    }
    let name = app.name.to_lowercase();
    if name.starts_with(q) {
        return Some(100);
    }
    if name.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) {
        return Some(80);
    }
    if name.contains(q) {
        return Some(60);
    }
    if app.keywords.iter().any(|k| k.to_lowercase().starts_with(q)) {
        return Some(40);
    }
    if app.id.to_lowercase().contains(q) || app.exec.to_lowercase().contains(q) {
        return Some(20);
    }
    None
}

/// Sichtbare Apps passend zu `query`, beste zuerst, gleich gute alphabetisch.
pub fn search<'a>(apps: &'a [App], query: &str) -> Vec<&'a App> {
    let q = query.trim().to_lowercase();
    let mut hits: Vec<(u32, &App)> = apps.iter().filter(|a| !a.no_display).filter_map(|a| score(a, &q).map(|s| (s, a))).collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
    hits.into_iter().map(|(_, a)| a).collect()
}

/// Erste sichtbare Zeile, damit `selected` im Fenster liegt.
pub fn scroll(selected: usize, first: usize) -> usize {
    if selected < first {
        selected
    } else if selected >= first + ROWS {
        selected + 1 - ROWS
    } else {
        first
    }
}

/// Zeile unter (x, y) (absoluter Index), falls vorhanden.
pub fn row_at(y: f64, first: usize, count: usize) -> Option<usize> {
    let p = tokens().spacing("md") as f64;
    let top = p + FIELD_H as f64 + p;
    if y < top {
        return None;
    }
    let i = ((y - top) / ROW_H as f64) as usize;
    (i < ROWS && first + i < count).then_some(first + i)
}

fn paint(c: Color, a: f32) -> tiny_skia::Paint<'static> {
    let mut p = tiny_skia::Paint::default();
    p.anti_alias = true;
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, (c.a as f32 * a).round() as u8));
    p
}

/// Zeichnet den Launcher-Inhalt (ARGB8888, Grund transparent – Glas vom Compositor).
/// `sel_pos`: sichtbare Position der Auswahlmarke in Zeilen (gleitet zwischen Zeilen, siehe
/// nocta-launcher); Text und „Enter“ folgen sofort `selected`.
pub fn render(query: &str, hits: &[(&App, &Pixmap)], selected: usize, sel_pos: f32, first: usize, caret: bool) -> Vec<u8> {
    render_with(tr("Apps durchsuchen"), query, hits, selected, sel_pos, first, caret)
}

/// Wie [`render`], mit eigenem Platzhalter (Zwischenablage, Emoji; picker.rs).
#[allow(clippy::too_many_arguments)]
pub fn render_with(
    placeholder: &str,
    query: &str,
    hits: &[(&App, &Pixmap)],
    selected: usize,
    sel_pos: f32,
    first: usize,
    caret: bool,
) -> Vec<u8> {
    let t = tokens();
    let (w, h) = (WIDTH, height());
    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
    let p = t.spacing("md") as f32;
    let wf = w as f32;
    // Suchfeld: eingelassenes Glas mit Lupe
    if let Some(field) = icons::rounded(p, p, wf - 2.0 * p, FIELD_H, t.radius("lg") as f32) {
        pm.fill_path(&field, &paint(t.color("surface-sunken"), 0.45), tiny_skia::FillRule::Winding, Transform::identity(), None);
        let mut s = tiny_skia::Stroke::default();
        s.width = 1.0;
        pm.stroke_path(&field, &paint(t.color("border"), 1.0), &s, Transform::identity(), None);
    }
    let cy = p + FIELD_H / 2.0;
    let lx = p + 22.0;
    let mut lens = tiny_skia::PathBuilder::new();
    lens.push_circle(lx, cy - 1.5, 6.5);
    lens.move_to(lx + 4.8, cy + 3.3);
    lens.line_to(lx + 9.0, cy + 7.5);
    if let Some(path) = lens.finish() {
        let mut s = tiny_skia::Stroke::default();
        s.width = 1.75;
        s.line_cap = tiny_skia::LineCap::Round;
        pm.stroke_path(&path, &paint(t.color("text-secondary"), 1.0), &s, Transform::identity(), None);
    }
    let tx = lx + 22.0;
    let size = t.typography.size_body_lg as f32 + 2.0;
    if query.is_empty() {
        text::draw(&mut pm, placeholder, size, Weight::Medium, tx, cy, t.color("text-tertiary"));
    } else {
        text::draw(&mut pm, query, size, Weight::Medium, tx, cy, t.color("text-primary"));
    }
    if caret {
        let cx = (tx + text::measure(query, size, Weight::Medium) + 1.5).round();
        if let Some(r) = tiny_skia::Rect::from_xywh(cx, cy - 10.0, 2.0, 20.0) {
            pm.fill_rect(r, &paint(t.color("accent"), 1.0), Transform::identity(), None);
        }
    }
    // Treffer
    let top = p + FIELD_H + p;
    if hits.is_empty() {
        let msg = tr("Keine passende App gefunden");
        let mw = text::measure(msg, t.typography.size_body as f32, Weight::Medium);
        text::draw(&mut pm, msg, t.typography.size_body as f32, Weight::Medium, (wf - mw) / 2.0, top + 40.0, t.color("text-tertiary"));
    }
    // Auswahlmarke (auf die Trefferliste begrenzt)
    if !hits.is_empty() {
        let rel = (sel_pos - first as f32).clamp(-0.5, ROWS as f32 - 0.5);
        let y = top + rel * ROW_H;
        if let Some(sel) = icons::rounded(p, y + 2.0, wf - 2.0 * p, ROW_H - 4.0, t.radius("md") as f32) {
            pm.fill_path(&sel, &paint(t.color("state-selected"), 1.0), tiny_skia::FillRule::Winding, Transform::identity(), None);
            let mut s = tiny_skia::Stroke::default();
            s.width = 1.0;
            pm.stroke_path(&sel, &paint(t.color("accent"), 0.35), &s, Transform::identity(), None);
        }
    }
    for (row, (app, icon)) in hits.iter().enumerate().skip(first).take(ROWS) {
        let y = top + (row - first) as f32 * ROW_H;
        let ix = p + 12.0;
        let iy = y + (ROW_H - ICON as f32) / 2.0;
        pm.draw_pixmap(ix as i32, iy.round() as i32, icon.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
        let nx = ix + ICON as f32 + 12.0;
        let col = if row == selected { t.color("text-primary") } else { t.color("text-secondary") };
        let name = text::ellipsize(&app.name, t.typography.size_body_lg as f32, Weight::Medium, wf - nx - 2.0 * p - 60.0);
        text::draw(&mut pm, &name, t.typography.size_body_lg as f32, Weight::Medium, nx, y + ROW_H / 2.0, col);
        if row == selected {
            let hint = tr("Enter");
            let hw = text::measure(hint, t.typography.size_caption as f32, Weight::Medium);
            text::draw(
                &mut pm,
                hint,
                t.typography.size_caption as f32,
                Weight::Medium,
                wf - 2.0 * p - hw - 4.0,
                y + ROW_H / 2.0,
                t.color("text-tertiary"),
            );
        }
    }
    let mut out = pm.data().to_vec();
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::parse;

    fn app(id: &str, name: &str, kw: &str) -> App {
        parse(id, &format!("[Desktop Entry]\nType=Application\nName={name}\nExec={id}\nKeywords={kw}\n"), "de").unwrap()
    }

    #[test]
    fn ranks_prefix_before_word_before_substring() {
        let apps = vec![
            app("a", "Texteditor", "editor;"),
            app("b", "LibreOffice Writer", "Text;Word;"),
            app("c", "Kontext", ""),
            app("d", "Terminal", "shell;console;"),
        ];
        let names = |q: &str| search(&apps, q).iter().map(|a| a.name.clone()).collect::<Vec<_>>();
        assert_eq!(names("text"), ["Texteditor", "Kontext", "LibreOffice Writer"]);
        assert_eq!(names("writ"), ["LibreOffice Writer"]);
        assert_eq!(names("shell"), ["Terminal"]);
        assert_eq!(names("").len(), 4);
        assert!(names("zzz").is_empty());
    }

    #[test]
    fn settings_entries_from_search_file() {
        let json =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../system/overlay/usr/share/nocta/settings-search.json"))
                .unwrap();
        let mut apps = settings_entries(&json);
        assert!(apps.len() > 30);
        let vol = apps.iter().find(|a| a.name == "Lautstärke (Ton)").unwrap();
        assert_eq!(vol.exec, "nocta-settings --page 'Ton' --find 'Lautstärke'");
        apps.push(app("firefox", "Firefox", "web"));
        // ohne Suchtext nur Apps, mit Alltagswort die Einstellung
        assert_eq!(search(&apps, "").len(), 1);
        let hits = search(&apps, "blaulicht");
        assert_eq!(hits[0].name, "Nachtlicht (Anzeige)");
        let hits = search(&apps, "wlan");
        assert!(hits.iter().any(|a| a.name == "WLAN (Netzwerk)"));
        assert_eq!(search(&apps, "f")[0].name, "Firefox");
        // Die App „Einstellungen“ steht vor allen Seiten; Seiten passen nicht über den Zusatz
        apps.push(App { keywords: vec!["einstellungen".into()], ..app("nocta-settings", "Settings", "nocta-settings") });
        let hits = search(&apps, "ein");
        assert_eq!(hits[0].id, "nocta-settings");
        assert!(!hits.iter().any(|a| a.name == "Animationen – Einstellungen"), "{:?}", hits.iter().map(|a| &a.name).collect::<Vec<_>>());
        assert!(hits.iter().any(|a| a.name.starts_with("Eingabe")));
    }

    #[test]
    fn hidden_apps_are_not_listed() {
        let mut a = app("x", "Versteckt", "");
        a.no_display = true;
        assert!(search(&[a], "").is_empty());
    }

    #[test]
    fn scrolling_keeps_selection_visible() {
        assert_eq!(scroll(0, 0), 0);
        assert_eq!(scroll(ROWS, 0), 1);
        assert_eq!(scroll(2, 5), 2);
        assert_eq!(scroll(5, 1), 1);
    }

    #[test]
    fn row_hit_testing() {
        let p = tokens().spacing("md") as f64;
        let top = p + FIELD_H as f64 + p;
        assert_eq!(row_at(top + 1.0, 0, 3), Some(0));
        assert_eq!(row_at(top + ROW_H as f64 * 2.5, 2, 10), Some(4));
        assert_eq!(row_at(top + ROW_H as f64 * 2.5, 0, 2), None);
        assert_eq!(row_at(5.0, 0, 3), None);
    }

    #[test]
    fn renders_selection_and_transparent_corners() {
        let apps = vec![app("a", "Alpha", ""), app("b", "Beta", "")];
        let ic = icons::fallback("A", ICON);
        let hits: Vec<_> = apps.iter().map(|a| (a, &ic)).collect();
        let img = render("al", &hits, 0, 0.0, 0, true);
        assert_eq!(img.len(), (WIDTH * height() * 4) as usize);
        assert_eq!(img[3], 0, "Ecke transparent");
        let p = tokens().spacing("md") as i32;
        let y = p + FIELD_H as i32 + p + ROW_H as i32 / 2;
        let i = ((y * WIDTH + WIDTH - 2 * p - 2) * 4 + 3) as usize;
        let j = ((((y as f32 + ROW_H) as i32) * WIDTH + WIDTH - 2 * p - 2) * 4 + 3) as usize;
        assert!(img[i] > img[j], "ausgewählte Zeile hervorgehoben");
    }
}
