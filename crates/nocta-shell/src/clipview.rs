//! Liste des Zwischenablage-Verlaufs (Super+V, D-136): kleine Bilder links, daneben
//! Text bis zwei Zeilen bzw. Dateinamen; flache Zeilen, damit viele Einträge auf einen Blick passen. Inhalt und Lage; Tastatur und Zeiger bedient `nocta-launcher`.

use crate::canvas::{fade, Canvas, Fx, Rect};
use crate::clipboard::{Entry, Kind, PICTURE};
use crate::start::clip_rows;
use crate::text::{self, Weight};
use nocta_design::{picture, tokens};
use nocta_i18n::{tf, tr};
use std::collections::HashMap;
use std::path::Path;
use std::time::SystemTime;
use tiny_skia::Pixmap;

pub const WIDTH: i32 = 620;
/// Höhe, wenn der Bildschirm sie hergibt
pub const HEIGHT: i32 = 640;
const PAD: f32 = 12.0;
const FIELD: f32 = 52.0;
const TOP: f32 = PAD + FIELD + PAD;
/// Innenabstand einer Zeile
const IN: f32 = 12.0;
/// Innenabstand oben und unten
const VPAD: f32 = 8.0;
const GAP: f32 = 4.0;
const LINE: f32 = 21.0;
const LINES: usize = 2;
/// Rechts neben Text: Alter bzw. „Enter“
const SIDE: f32 = 92.0;

struct Item {
    entry: Entry,
    /// Vorschau in Zeichengröße, erst geladen, wenn sie zu sehen ist
    preview: Option<Pixmap>,
    lines: Vec<String>,
    /// Gezeichnete Größe des Bilds, falls es eins gibt
    picture: Option<(f32, f32)>,
}

impl Item {
    fn new(entry: Entry) -> Item {
        let size = tokens().typography.size_body as f32;
        let room = WIDTH as f32 - 2.0 * (PAD + IN) - SIDE;
        let picture = picture_size(&entry);
        let beside = room - picture.map_or(0.0, |_| PICTURE.0 + IN);
        let lines = match &entry.kind {
            Kind::Text(t) => wrap(t, size, room, LINES),
            Kind::Image(_) => vec![entry_title(&entry)],
            Kind::Files(_) => vec![text::ellipsize(&entry_title(&entry), size, Weight::Medium, beside)],
        };
        Item { entry, preview: None, lines, picture }
    }

    /// Höhe des Textblocks
    fn text_height(&self) -> f32 {
        match self.entry.kind {
            Kind::Files(_) => 2.0 * LINE,
            _ => self.lines.len() as f32 * LINE,
        }
    }

    fn height(&self) -> f32 {
        2.0 * VPAD + self.text_height().max(self.picture.map_or(0.0, |_| PICTURE.1))
    }
}

/// Gezeichnete Größe des Bilds, falls es eins gibt: ganz in [`PICTURE`], kleine nicht vergrößert
fn picture_size(entry: &Entry) -> Option<(f32, f32)> {
    let (w, h) = png_size(&entry.preview())?;
    let real = match entry.kind {
        Kind::Image(Some(s)) => s,
        _ => (w, h),
    };
    let k = (PICTURE.0 / w as f32).min(PICTURE.1 / h as f32).min(real.0 as f32 / w as f32);
    Some(((w as f32 * k).max(1.0), (h as f32 * k).max(1.0)))
}

/// Vorschau sauber auf die gezeichnete Größe rechnen
fn thumbnail(path: &Path, (w, h): (u32, u32)) -> Option<Pixmap> {
    let p = picture::read_png(path).ok()?;
    let mut px = picture::resample(&p, (0.0, 0.0, p.width as f32, p.height as f32), w as i32, h as i32);
    px.chunks_exact_mut(4).for_each(|c| c.swap(0, 2));
    Pixmap::from_vec(px, tiny_skia::IntSize::from_wh(w, h)?)
}

/// Breite und Höhe aus dem Kopf einer PNG-Datei
fn png_size(path: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut b = [0; 24];
    std::fs::File::open(path).ok()?.read_exact(&mut b).ok()?;
    let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    (b.starts_with(b"\x89PNG") && n(16) > 0 && n(20) > 0).then(|| (n(16), n(20)))
}

fn name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn entry_title(e: &Entry) -> String {
    match &e.kind {
        Kind::Text(t) => t.clone(),
        Kind::Image(Some((w, h))) => tf!("Bild · {w} × {h}", "Picture · {w} × {h}"),
        Kind::Image(None) => {
            let ext = e.path.extension().map_or_else(String::new, |x| x.to_string_lossy().to_uppercase());
            tf!("Bild ({ext}, ohne Vorschau)", "Picture ({ext}, no preview)")
        }
        Kind::Files(f) if f.len() == 1 => name(&f[0]),
        Kind::Files(f) => tf!("{} Dateien", "{} files", f.len()),
    }
}

/// Zweite Zeile bei Dateien: Ordner bzw. die Namen
fn detail(files: &[std::path::PathBuf]) -> String {
    if let [one] = files {
        let folder = one.parent().unwrap_or(one);
        let home = std::env::var_os("HOME").filter(|h| !h.is_empty());
        return match home.and_then(|h| folder.strip_prefix(h).ok().map(|r| r.display().to_string())) {
            Some(r) if r.is_empty() => tr("Persönlicher Ordner").into(),
            Some(r) => r,
            None => folder.display().to_string(),
        };
    }
    files.iter().map(|p| name(p)).collect::<Vec<_>>().join(", ")
}

/// Text auf höchstens `max` Zeilen umbrechen, zu lange Wörter hart; Leerraum fällt zusammen
fn wrap(s: &str, size: f32, room: f32, max: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let words: Vec<&str> = s.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        let count = out.len();
        let line = out.last_mut().unwrap();
        let joined = if line.is_empty() { w.to_string() } else { format!("{line} {w}") };
        if text::measure(&joined, size, Weight::Medium) <= room {
            *line = joined;
            continue;
        }
        if count == max {
            // Letzte Zeile: Rest anhängen und mit … kürzen
            let rest: String = format!("{line} {}", words[i..].join(" ")).trim_start().chars().take(200).collect();
            *line = text::ellipsize(&rest, size, Weight::Medium, room);
            return out;
        }
        if !line.is_empty() {
            out.push(String::new());
        }
        for c in w.chars() {
            let line = out.last_mut().unwrap();
            line.push(c);
            if text::measure(line, size, Weight::Medium) > room {
                line.pop();
                if out.len() == max {
                    let line = out.last_mut().unwrap();
                    *line = text::ellipsize(&format!("{line}{c}…"), size, Weight::Medium, room);
                    return out;
                }
                out.push(c.to_string());
            }
        }
    }
    out
}

fn age(t: SystemTime) -> String {
    let min = t.elapsed().map_or(0, |d| d.as_secs() / 60);
    match (min, min / 60, min / 1440) {
        (0, ..) => tr("gerade eben").into(),
        (m, 0, _) => tf!("vor {m} Min.", "{m} min ago"),
        (_, h, 0) => tf!("vor {h} Std.", "{h} h ago"),
        (_, _, 1) => tr("vor 1 Tag").into(),
        (_, _, d) => tf!("vor {d} Tagen", "{d} days ago"),
    }
}

pub struct ClipView {
    items: Vec<Item>,
    query: String,
    /// Index in den Treffern
    selected: usize,
    scroll: f32,
    height: f32,
    fx: Fx<()>,
}

impl ClipView {
    pub fn new(entries: Vec<Entry>, query: String, height: i32) -> ClipView {
        let items = entries.into_iter().map(Item::new).collect();
        ClipView { items, query, selected: 0, scroll: 0.0, height: height as f32, fx: Fx::default() }
    }

    /// Neuer Stand des Verlaufs, während die Liste offen ist; die Auswahl bleibt auf ihrem Eintrag
    pub fn reload(&mut self, entries: Vec<Entry>) {
        let chosen = self.chosen().filter(|_| self.selected > 0).map(|e| e.id.clone());
        let mut old: HashMap<String, Item> = self.items.drain(..).map(|i| (i.entry.id.clone(), i)).collect();
        self.items = entries
            .into_iter()
            .map(|e| match old.remove(&e.id) {
                Some(i) => Item { entry: e, ..i },
                None => Item::new(e),
            })
            .collect();
        self.selected = self.hits().iter().position(|i| chosen.as_ref() == Some(&self.items[*i].entry.id)).unwrap_or(0);
        self.reveal();
    }

    fn hits(&self) -> Vec<usize> {
        (0..self.items.len()).filter(|i| self.items[*i].entry.matches(&self.query)).collect()
    }

    pub fn chosen(&self) -> Option<&Entry> {
        self.hits().get(self.selected).map(|i| &self.items[*i].entry)
    }

    /// Oberkante und Höhe jedes Treffers, ungescrollt ab Listenanfang
    fn rows(&self) -> Vec<(f32, f32)> {
        let mut y = 0.0;
        let hits = self.hits();
        hits.iter()
            .map(|i| {
                let h = self.items[*i].height();
                y += h + GAP;
                (y - h - GAP, h)
            })
            .collect()
    }

    fn view(&self) -> f32 {
        self.height - TOP - PAD
    }

    fn max_scroll(&self) -> f32 {
        self.rows().last().map_or(0.0, |r| (r.0 + r.1 - self.view()).max(0.0))
    }

    /// Auswahl ganz ins Bild holen
    fn reveal(&mut self) {
        if let Some(&(y, h)) = self.rows().get(self.selected) {
            self.scroll = self.scroll.max(y + h - self.view()).min(y);
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    pub fn step(&mut self, by: i32) {
        let last = self.hits().len().saturating_sub(1) as i64;
        self.selected = (self.selected as i64 + by as i64).clamp(0, last) as usize;
        self.reveal();
    }

    pub fn type_text(&mut self, t: &str) {
        if !t.is_empty() && t.chars().all(|c| !c.is_control()) {
            self.query.push_str(t);
            (self.selected, self.scroll) = (0, 0.0);
        }
    }

    pub fn backspace(&mut self) {
        self.query.pop();
        (self.selected, self.scroll) = (0, 0.0);
    }

    pub fn wheel(&mut self, dy: f32) {
        self.scroll = (self.scroll + dy).clamp(0.0, self.max_scroll());
    }

    /// Zeile unter dem Zeiger auswählen; `true`, wenn dort eine liegt
    pub fn point(&mut self, y: f32) -> bool {
        if !(TOP..self.height - PAD).contains(&y) {
            return false;
        }
        let at = y - TOP + self.scroll;
        let row = self.rows().iter().position(|r| (r.0..r.0 + r.1 + GAP).contains(&at));
        self.selected = row.unwrap_or(self.selected);
        row.is_some()
    }

    /// Zweiter Wert: es bewegt sich noch etwas
    pub fn draw(&mut self, k: f32) -> (Canvas, bool) {
        let t = tokens();
        let m = &t.motion;
        let (size, small) = (t.typography.size_body as f32, t.typography.size_caption as f32);
        let mut c = Canvas::new(WIDTH as f32, self.height, k);
        let (hits, rows) = (self.hits(), self.rows());
        self.fx.begin();
        let scroll = self.fx.glide("rollen", self.scroll, m.fast, m.ease_out);
        let w = WIDTH as f32 - 2.0 * PAD;
        if let Some(&(y, h)) = rows.get(self.selected) {
            let y = self.fx.glide("marke", y, m.normal, m.ease_out);
            let h = self.fx.glide("markenhoehe", h, m.normal, m.ease_out);
            let r = Rect::new(PAD, TOP + y - scroll, w, h);
            c.rrect(r, t.radius("md") as f32, t.color("state-selected"));
            c.outline(r, t.radius("md") as f32, 1.0, fade(t.color("accent"), 0.35));
        }
        for (n, (&i, &(y, h))) in hits.iter().zip(&rows).enumerate() {
            let y = TOP + y - scroll;
            if y > self.height - PAD || y + h < TOP {
                continue;
            }
            let item = &mut self.items[i];
            let (mut x, right, mid) = (PAD + IN, PAD + w - IN, y + h / 2.0);
            if let Some((pw, ph)) = item.picture {
                if item.preview.is_none() {
                    let px = |v: f32| ((v * k).round() as u32).max(1);
                    item.preview = thumbnail(&item.entry.preview(), (px(pw), px(ph)));
                }
                // Mittig im gleich breiten Feld, damit die Texte daneben fluchten
                let r = Rect::new((x + (PICTURE.0 - pw) / 2.0).round(), (mid - ph / 2.0).round(), pw, ph);
                if let Some(p) = &item.preview {
                    let round = (t.radius("sm") as f32).min(pw.min(ph) / 4.0);
                    c.image(p, r, round, 1.0);
                    c.outline(r, round, 1.0, t.color("border"));
                }
                x += PICTURE.0 + IN;
            }
            let on = n == self.selected;
            let side = if on { tr("Enter").to_string() } else { age(item.entry.time) };
            let bright = if on { t.color("text-primary") } else { t.color("text-secondary") };
            let y = mid - item.text_height() / 2.0;
            for (l, line) in item.lines.iter().enumerate() {
                c.text(line, size, Weight::Medium, x, y + (l as f32 + 0.5) * LINE, bright);
            }
            if let Kind::Files(f) = &item.entry.kind {
                let d = c.ellipsize(&detail(f), small, Weight::Medium, right - x);
                c.text(&d, small, Weight::Medium, x, y + 1.5 * LINE, t.color("text-tertiary"));
            }
            c.right(&side, small, Weight::Medium, right, y + 0.5 * LINE, t.color("text-tertiary"));
        }
        // Was über den sichtbaren Bereich hinausgescrollt ist, verschwindet weich
        clip_rows(&mut c, TOP, self.height - PAD / 2.0, scroll > 0.5, 14.0);
        if hits.is_empty() {
            let msg = if self.items.is_empty() { tr("Noch nichts kopiert") } else { tr("Nichts Passendes im Verlauf") };
            c.center(msg, size, Weight::Medium, WIDTH as f32 / 2.0, TOP + 40.0, t.color("text-tertiary"));
        }
        self.field(&mut c);
        (c, self.fx.moving)
    }

    /// Suchfeld wie in launcher.rs
    fn field(&self, c: &mut Canvas) {
        let t = tokens();
        let r = Rect::new(PAD, PAD, WIDTH as f32 - 2.0 * PAD, FIELD);
        c.rrect(r, t.radius("lg") as f32, fade(t.color("surface-sunken"), 0.45));
        c.outline(r, t.radius("lg") as f32, 1.0, t.color("border"));
        let (lx, cy) = (r.x + 23.0, r.cy());
        c.arc(lx, cy - 1.5, 6.5, 0.0, 1.0, 1.75, t.color("text-secondary"));
        c.line(&[(lx + 4.8, cy + 3.3), (lx + 9.0, cy + 7.5)], 1.75, t.color("text-secondary"));
        let (tx, size) = (lx + 22.0, t.typography.size_body_lg as f32 + 2.0);
        let mut shown = self.query.as_str();
        // Bei langem Text bleibt das Ende sichtbar
        while c.width(shown, size, Weight::Medium) > r.x + r.w - tx - 16.0 {
            shown = &shown[shown.chars().next().map_or(0, char::len_utf8)..];
        }
        let end = if shown.is_empty() {
            c.text(tr("Zwischenablage durchsuchen"), size, Weight::Medium, tx, cy, t.color("text-tertiary"));
            tx - 3.0
        } else {
            c.text(shown, size, Weight::Medium, tx, cy, t.color("text-primary"));
            tx + c.width(shown, size, Weight::Medium) + 1.5
        };
        c.rrect(Rect::new(end, cy - 10.0, 2.0, 20.0), 1.0, t.color("accent"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_entry(id: &str, s: &str) -> Entry {
        Entry { path: format!("/nichts/{id}.txt").into(), id: id.into(), kind: Kind::Text(s.into()), time: SystemTime::now() }
    }

    #[test]
    fn long_text_wraps_and_ends_with_dots() {
        let room = 300.0;
        let command = "VKD3D_DISABLE_EXTENSIONS=VK_EXT_mesh_shader,VK_NV_raw_access_chains ".repeat(9);
        let l = wrap(&command, 14.0, room, 3);
        assert_eq!(l.len(), 3);
        assert!(l[2].ends_with('…'), "{l:?}");
        assert!(l.iter().all(|l| text::measure(l, 14.0, Weight::Medium) <= room), "{l:?}");
        assert_eq!(wrap("kurz\n  und gut", 14.0, room, 3), ["kurz und gut"]);
    }

    #[test]
    fn selection_stays_visible_and_survives_new_entries() {
        let entries: Vec<Entry> = (0..40).map(|i| text_entry(&format!("e{i}"), &format!("Eintrag {i}"))).collect();
        let mut v = ClipView::new(entries.clone(), String::new(), 400);
        v.step(25);
        let (y, h) = v.rows()[25];
        assert!(v.scroll <= y && y + h <= v.scroll + v.view());
        let mut more = vec![text_entry("neu", "frisch kopiert")];
        more.extend(entries);
        v.reload(more);
        assert_eq!(v.chosen().unwrap().id, "e25");
        v.type_text("frisch");
        assert_eq!(v.chosen().unwrap().id, "neu");
        assert!(v.point(TOP + 5.0));
        assert!(!v.point(TOP + 200.0));
    }
}
