//! Der Satz selbst: Text in Stücke gleicher Schrift teilen, umbrechen, ausrichten, kürzen.
//!
//! Quellen: Microsoft-Dokumentation zu IDWriteTextLayout, DWRITE_WORD_WRAPPING, DWRITE_TRIMMING,
//! DWRITE_LINE_METRICS, DWRITE_LINE_SPACING_METHOD, DWRITE_CLUSTER_METRICS; Unicode-Anhänge 9
//! (Schreibrichtung) und 14 (Zeilenumbruch).

use super::shape::{self, Font, Glyph};
use super::{object, Laying, Props, State};
use crate::win::gfx::com::Ref;
use std::ops::Range;
use std::sync::Arc;
use unicode_bidi::Level;

/// Platz, den Rundungsfehler beim Umbruch bekommen
const SLACK: f32 = 0.01;

pub enum Kind {
    Text { font: Arc<Font>, glyphs: Vec<Glyph> },
    Tab,
    Newline,
    Object { object: Ref },
}
/// Stück Text mit einer Schrift, einer Richtung und einer Formatierung
pub struct Item {
    pub kind: Kind,
    pub props: Arc<Props>,
    pub level: u8,
    /// Höhe über und unter der Grundlinie, Zwischenraum
    pub extent: [f32; 3],
}
/// Kleinste Einheit des Satzes (DWRITE_CLUSTER_METRICS)
pub struct Cluster {
    pub start: u32,
    pub len: u32,
    pub item: usize,
    pub glyphs: Range<usize>,
    pub width: f32,
    pub wrap_after: bool,
    pub space: bool,
    pub newline: bool,
    pub hyphen: bool,
    /// Linke Kante, Zeile und Richtung nach dem Satz
    pub x: f32,
    pub line: usize,
    pub level: u8,
    /// Beim Kürzen weggelassen
    pub hidden: bool,
}
/// Zusammenhängende Einheiten eines Stücks auf einer Zeile, in Sichtreihenfolge
pub struct Piece {
    /// `None`: das Kürzungszeichen
    pub item: Option<usize>,
    pub clusters: Range<usize>,
    pub level: u8,
    pub x: f32,
    pub width: f32,
}
#[derive(Default)]
pub struct Line {
    pub clusters: Range<usize>,
    pub start: u32,
    pub len: u32,
    pub trailing: u32,
    pub newline: u32,
    pub x: f32,
    /// Ohne und mit Leerraum am Ende
    pub width: f32,
    pub full: f32,
    pub top: f32,
    pub height: f32,
    pub baseline: f32,
    pub trimmed: bool,
    pub pieces: Vec<Piece>,
}
#[derive(Default)]
pub struct Layout {
    pub items: Vec<Item>,
    pub clusters: Vec<Cluster>,
    pub lines: Vec<Line>,
    /// Oberkante der ersten Zeile und Höhe aller Zeilen
    pub top: f32,
    pub height: f32,
    pub depth: u32,
    pub sign: [f32; 3],
}

fn newline(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{B}' | '\u{C}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}
fn space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{A0}' | '\u{202F}' | '\u{2007}')
}

/// Darf nach der Textstelle (Ende eines Zeichens) umbrochen werden?
pub fn breaks(text: &[(u32, char)], len: usize) -> Vec<bool> {
    let string: String = text.iter().map(|t| t.1).collect();
    let mut after = vec![false; len + 1];
    let mut chars = text.iter().peekable();
    let mut byte = 0;
    for (at, _) in unicode_linebreak::linebreaks(&string) {
        while byte < at {
            let Some((_, c)) = chars.next() else { break };
            byte += c.len_utf8();
        }
        after[chars.peek().map_or(len, |t| t.0 as usize)] = true;
    }
    after
}

/// Abstand zwischen den Zeichen (IDWriteTextLayout1::SetCharacterSpacing) für eine Einheit
pub fn space_out(glyphs: &mut [Glyph], [lead, trail, least]: [f32; 3]) {
    let Some(first) = glyphs.first_mut() else { return };
    first.advance += lead;
    for g in glyphs.iter_mut() {
        g.along += lead;
    }
    // Hinter dem ersten Zeichen ist der Stift schon weiter
    for g in glyphs.iter_mut().skip(1) {
        g.along -= lead;
    }
    let width: f32 = glyphs.iter().map(|g| g.advance).sum();
    if let Some(last) = glyphs.last_mut() {
        last.advance += trail + (least - width - trail).max(0.0);
    }
}

impl Layout {
    pub unsafe fn new(s: &State) -> Layout {
        let mut l = Layout::default();
        let base = u8::from(s.para.reading == 1);
        l.itemize(s, base);
        l.break_lines(s);
        l.place(s, base);
        l
    }

    /// Schrift einer Formatierung, ihre Maße in der gesetzten Größe
    fn primary(p: &Props) -> Option<Arc<Font>> {
        shape::pick(&p.catalog, &p.family_name(), p.weight, p.stretch, p.style)
    }
    fn extent(f: Option<&Arc<Font>>, p: &Props) -> [f32; 3] {
        f.map_or([0.8, 0.2, 0.0], |f| f.extent()).map(|v| v * p.size)
    }

    unsafe fn itemize(&mut self, s: &State, base: u8) {
        let text = shape::chars(&s.text);
        let levels = unicode_bidi::utf16::BidiInfo::new(&s.text, Level::new(base).ok()).levels;
        let scripts = shape::scripts(&text);
        let after = breaks(&text, s.text.len());
        let end_of = |i: usize| text.get(i).map_or(s.text.len() as u32, |t| t.0);
        let mut i = 0;
        let mut primary: Option<(usize, Option<Arc<Font>>)> = None;
        while i < text.len() {
            let (start, c) = text[i];
            let (n, span) = s.span_at(start);
            let props = span.props.clone();
            let level = levels[start as usize].number();
            if primary.as_ref().is_none_or(|p| p.0 != n) {
                primary = Some((n, Layout::primary(&props)));
            }
            let own = primary.as_ref().and_then(|p| p.1.clone());
            let plain = Layout::extent(own.as_ref(), &props);
            let single = |l: &mut Layout, kind: Kind, extent: [f32; 3], last: usize, width: f32| {
                let (break_line, end) = (matches!(kind, Kind::Newline), end_of(last));
                l.clusters.push(Cluster {
                    wrap_after: after[end as usize],
                    space: break_line || matches!(kind, Kind::Tab),
                    newline: break_line,
                    ..Cluster::plain(start, end - start, l.items.len(), width)
                });
                l.items.push(Item { kind, props: props.clone(), level, extent });
                last
            };
            if props.object.ptr() != 0 {
                // Der ganze Bereich steht für ein einziges Objekt
                let mut last = i + 1;
                while last < text.len() && s.span_at(text[last].0).1.props.object.ptr() == props.object.ptr() {
                    last += 1;
                }
                let [w, h, b] = object::inline_metrics(&props.object);
                i = single(self, Kind::Object { object: props.object.clone() }, [b, h - b, 0.0], last, w);
                continue;
            }
            if newline(c) {
                let pair = c == '\r' && text.get(i + 1).is_some_and(|t| t.1 == '\n');
                i = single(self, Kind::Newline, plain, i + 1 + usize::from(pair), 0.0);
                continue;
            }
            if c == '\t' {
                i = single(self, Kind::Tab, plain, i + 1, 0.0);
                continue;
            }
            // So weit, wie Formatierung, Richtung, Schriftsystem und Schrift gleich bleiben
            let choose = |c: char, before: Option<&Arc<Font>>| -> Option<Arc<Font>> {
                if let Some(f) = before.filter(|f| shape::neutral(c) || (f.has(c) && scripts_joined(c))) {
                    return Some(f.clone());
                }
                let own = own.as_ref().filter(|f| shape::neutral(c) || f.has(c)).cloned();
                own.or_else(|| shape::fallback(c, props.weight, props.stretch, props.style)).or_else(|| primary.as_ref()?.1.clone())
            };
            let font = choose(c, None);
            let mut last = i + 1;
            while last < text.len() {
                let (at, c) = text[last];
                let same = at < span.end && levels[at as usize].number() == level && scripts[last] == scripts[i];
                if !same || newline(c) || c == '\t' {
                    break;
                }
                let next = choose(c, font.as_ref());
                if next.as_ref().map(Arc::as_ptr) != font.as_ref().map(Arc::as_ptr) {
                    break;
                }
                last += 1;
            }
            let Some(font) = font else {
                // Kein Schriftverzeichnis: Text ohne Bild, aber mit seiner Länge
                i = single(self, Kind::Object { object: Ref::NONE }, plain, last, 0.0);
                continue;
            };
            let locale = String::from_utf16_lossy(&props.locale);
            let wishes = props.wishes();
            let style = shape::Style { size: props.size, rtl: level & 1 == 1, script: scripts[i], locale: &locale, wishes: &wishes };
            let mut glyphs = shape::shape(&font, &text[i..last], &style);
            if let Some((scale, _)) = s.grid {
                for g in &mut glyphs {
                    g.advance = (g.advance * scale).round() / scale;
                }
            }
            let end = end_of(last);
            let item = self.items.len();
            let mut at = 0;
            while at < glyphs.len() {
                let from = glyphs[at].cluster;
                let to = glyphs[at..].iter().position(|g| g.cluster != from).map_or(glyphs.len(), |n| at + n);
                let stop = glyphs.get(to).map_or(end, |g| g.cluster);
                if props.spacing != [0.0; 3] {
                    space_out(&mut glyphs[at..to], props.spacing);
                }
                let mut inside = text[i..last].iter().filter(|t| (from..stop).contains(&t.0));
                self.clusters.push(Cluster {
                    glyphs: at..to,
                    wrap_after: after[stop as usize],
                    space: inside.clone().all(|t| space(t.1)),
                    hyphen: inside.any(|t| t.1 == '\u{AD}'),
                    ..Cluster::plain(from, stop - from, item, glyphs[at..to].iter().map(|g| g.advance).sum())
                });
                at = to;
            }
            let extent = Layout::extent(Some(&font), &props);
            self.items.push(Item { kind: Kind::Text { font, glyphs }, props, level, extent });
            i = last;
        }
        self.depth = self.items.iter().map(|i| i.level as u32).max().unwrap_or(base as u32);
    }

    fn break_lines(&mut self, s: &State) {
        /// DWRITE_WORD_WRAPPING
        const NO_WRAP: u32 = 1;
        const WHOLE_WORD: u32 = 3;
        const CHARACTER: u32 = 4;
        let limit = s.size[0] + SLACK;
        let tab = if s.para.tab > 0.0 { s.para.tab } else { 4.0 * s.base.size };
        let n = self.clusters.len();
        let mut from = 0;
        let mut open = true; // Nach einem Absatzende folgt immer noch eine Zeile
        while from < n || open {
            open = false;
            let (mut w, mut chance, mut i) = (0.0f32, None, from);
            let end = loop {
                let Some(c) = self.clusters.get_mut(i) else { break n };
                if c.newline {
                    open = true;
                    break i + 1;
                }
                if matches!(self.items[c.item].kind, Kind::Tab) {
                    c.width = ((w / tab + 1e-3).floor() + 1.0) * tab - w;
                }
                if s.para.wrapping != NO_WRAP && !c.space && i > from && w + c.width > limit {
                    match chance {
                        _ if s.para.wrapping == CHARACTER => break i,
                        Some(at) => break at,
                        None if s.para.wrapping != WHOLE_WORD => break i,
                        None => {}
                    }
                }
                w += c.width;
                i += 1;
                if c.wrap_after {
                    chance = Some(i);
                }
            };
            self.lines.push(Line { clusters: from..end, ..Line::default() });
            from = end;
        }
    }

    unsafe fn place(&mut self, s: &State, base: u8) {
        let count = self.lines.len();
        let mut lines = std::mem::take(&mut self.lines);
        if s.para.trimming[0] != 0 && s.para.sign.ptr() != 0 {
            self.sign = object::inline_metrics(&s.para.sign);
        }
        let mut y = 0.0;
        for (i, line) in lines.iter_mut().enumerate() {
            let last = i + 1 == count || self.clusters[line.clusters.clone()].last().is_some_and(|c| c.newline);
            self.place_line(s, base, line, i, last);
            line.top = y;
            y += line.height;
        }
        self.height = y;
        // DWRITE_PARAGRAPH_ALIGNMENT: NEAR 0, FAR 1, CENTER 2
        self.top = match s.para.paragraph {
            1 => s.size[1] - y,
            2 => (s.size[1] - y) / 2.0,
            _ => 0.0,
        };
        for l in &mut lines {
            l.top += self.top;
        }
        self.lines = lines;
    }

    unsafe fn place_line(&mut self, s: &State, base: u8, line: &mut Line, number: usize, last: bool) {
        let range = line.clusters.clone();
        let text_end = s.text.len() as u32;
        line.start = self.clusters.get(range.start).map_or(text_end, |c| c.start);
        let end = range.clone().rev().find(|&i| !self.clusters[i].space).map_or(range.start, |i| i + 1);
        let sum = |c: &[Cluster]| c.iter().map(|c| c.len).sum::<u32>();
        line.len = sum(&self.clusters[range.clone()]);
        line.trailing = sum(&self.clusters[end..range.end]);
        line.newline = self.clusters[range.clone()].last().filter(|c| c.newline).map_or(0, |c| c.len);

        // Höhe: die größten Maße der Zeile; eine leere Zeile hat die ihrer Textstelle
        let mut extent = [0.0f32; 3];
        for c in &self.clusters[range.clone()] {
            let e = self.items[c.item].extent;
            extent = std::array::from_fn(|i| extent[i].max(e[i]));
        }
        if range.is_empty() {
            let p = &s.span_at(line.start.saturating_sub(1)).1.props;
            extent = Layout::extent(Layout::primary(p).as_ref(), p);
        }
        // DWRITE_FONT_LINE_GAP_USAGE_DISABLED: Zwischenraum der Schrift weglassen
        let gap = if s.para.laying.gap == 1 { 0.0 } else { extent[2] };
        let natural = extent[0] + extent[1] + gap;
        let Laying { method, height, baseline, .. } = s.para.laying;
        (line.height, line.baseline) = match method {
            1 => (height, baseline),
            2 => (natural * height, extent[0] * baseline),
            _ => (natural, extent[0]),
        };

        for (i, c) in self.clusters[range.clone()].iter_mut().enumerate() {
            c.line = number;
            c.level = if range.start + i >= end || matches!(self.items[c.item].kind, Kind::Tab) { base } else { self.items[c.item].level };
        }
        let width = |c: &[Cluster]| c.iter().map(|c| c.width).sum::<f32>();
        line.width = width(&self.clusters[range.start..end]);
        let limit = s.size[0];
        let mut parts = vec![range.clone()];
        if s.para.trimming[0] != 0 && line.width > limit + SLACK {
            let (head, tail) = self.trim(s, range.start..end);
            for c in &mut self.clusters[head..tail] {
                c.hidden = true;
            }
            line.trimmed = true;
            line.width = width(&self.clusters[range.start..head]) + self.sign[0] + width(&self.clusters[tail..end]);
            parts = vec![range.start..head, tail..range.end];
        }
        // DWRITE_TEXT_ALIGNMENT_JUSTIFIED: den Rest auf die Leerstellen verteilen
        if s.para.align == 3 && !last && !line.trimmed && line.width < limit {
            let gaps: Vec<usize> = (range.start..end).filter(|&i| self.clusters[i].space).collect();
            for &i in &gaps {
                self.clusters[i].width += (limit - line.width) / gaps.len() as f32;
            }
            if !gaps.is_empty() {
                line.width = limit;
            }
        }
        line.full = line.width + width(&self.clusters[end..range.end]);

        let mut pieces: Vec<Piece> = Vec::new();
        for (n, part) in parts.iter().enumerate() {
            if n > 0 {
                pieces.push(Piece { item: None, clusters: part.start..part.start, level: base, x: 0.0, width: self.sign[0] });
            }
            for i in part.clone() {
                let c = &self.clusters[i];
                match pieces.last_mut().filter(|p| p.item == Some(c.item) && p.level == c.level) {
                    Some(p) => {
                        p.clusters.end = i + 1;
                        p.width += c.width;
                    }
                    None => pieces.push(Piece { item: Some(c.item), clusters: i..i + 1, level: c.level, x: 0.0, width: c.width }),
                }
            }
        }
        reorder(&mut pieces);

        // DWRITE_TEXT_ALIGNMENT: LEADING 0, TRAILING 1, CENTER 2
        let room = limit - line.width;
        line.x = match (s.para.align, base) {
            (2, _) => room / 2.0,
            (1, 0) | (0 | 3, 1) => room,
            _ => 0.0,
        };
        // Leerraum am Ende hängt über: links bei rechtsläufigem Absatz
        let mut x = if base == 1 { line.x - (line.full - line.width) } else { line.x };
        for p in &mut pieces {
            p.x = x;
            let mut at = if p.level & 1 == 1 { x + p.width } else { x };
            for c in &mut self.clusters[p.clusters.clone()] {
                if p.level & 1 == 1 {
                    at -= c.width;
                    c.x = at;
                } else {
                    c.x = at;
                    at += c.width;
                }
            }
            x += p.width;
        }
        if line.trimmed {
            let mark = pieces.iter().find(|p| p.item.is_none()).map_or(line.x, |p| p.x);
            for c in self.clusters[range].iter_mut().filter(|c| c.hidden) {
                (c.x, c.width) = (mark, 0.0);
            }
        }
        line.pieces = pieces;
    }

    /// Zu lange Zeile kürzen: Ergebnis ist der Bereich, den das Kürzungszeichen ersetzt.
    fn trim(&self, s: &State, line: Range<usize>) -> (usize, usize) {
        const GRANULARITY_WORD: u32 = 2;
        let [granularity, delimiter, count] = s.para.trimming;
        let c = &self.clusters;
        let mut room = s.size[0] - self.sign[0];
        let mut tail = line.end;
        if delimiter != 0 {
            // Den Schluss ab dem n-ten Trenner von hinten behalten, etwa den Dateinamen eines Pfads
            let is = |i: &usize| s.text.get(c[*i].start as usize).is_some_and(|&u| u as u32 == delimiter);
            if let Some(at) = line.clone().rev().filter(is).nth(count.max(1) as usize - 1) {
                let w: f32 = c[at..line.end].iter().map(|c| c.width).sum();
                if w <= room {
                    tail = at;
                    room -= w;
                }
            }
        }
        let (mut w, mut head, mut word) = (0.0, line.start, None);
        while head < tail && w + c[head].width <= room {
            w += c[head].width;
            head += 1;
            if c[head - 1].wrap_after {
                word = Some(head);
            }
        }
        if granularity == GRANULARITY_WORD {
            head = word.unwrap_or(head);
        }
        (head, tail)
    }

    /// Kleinste Breite, bei der kein Wort zerrissen wird
    pub fn min_width(&self) -> f32 {
        let (mut best, mut w, mut hanging) = (0.0f32, 0.0, 0.0);
        for c in &self.clusters {
            if c.space {
                hanging += c.width;
            } else {
                w += hanging + c.width;
                hanging = 0.0;
            }
            best = best.max(w);
            if c.wrap_after || c.newline {
                (w, hanging) = (0.0, 0.0);
            }
        }
        best
    }

    /// Überstand der Farbe über den Kasten: links, oben, rechts, unten
    pub fn overhang(&self, size: [f32; 2]) -> [f32; 4] {
        let mut ink: Option<[f32; 4]> = None;
        let mut grow = |r: [f32; 4]| {
            let i = ink.get_or_insert(r);
            *i = [i[0].min(r[0]), i[1].min(r[1]), i[2].max(r[2]), i[3].max(r[3])];
        };
        for l in &self.lines {
            for p in &l.pieces {
                let y = l.top + l.baseline;
                let Some(item) = p.item.map(|i| &self.items[i]) else {
                    grow([p.x, y - self.sign[2], p.x + p.width, y - self.sign[2] + self.sign[1]]);
                    continue;
                };
                match &item.kind {
                    Kind::Text { font, glyphs } => {
                        for c in &self.clusters[p.clusters.clone()] {
                            let mut pen = 0.0;
                            for g in &glyphs[c.glyphs.clone()] {
                                if let Some(b) = font.ink(g.id) {
                                    let left =
                                        if p.level & 1 == 1 { c.x + c.width - pen - g.advance - g.along } else { c.x + pen + g.along };
                                    let b = b.map(|v| v * item.props.size);
                                    grow([left + b[0], y - g.up + b[1], left + b[2], y - g.up + b[3]]);
                                }
                                pen += g.advance;
                            }
                        }
                    }
                    Kind::Object { object } if object.ptr() != 0 => {
                        grow([p.x, y - item.extent[0], p.x + p.width, y + item.extent[1]]);
                    }
                    _ => {}
                }
            }
        }
        ink.map_or([0.0, 0.0, -size[0], -size[1]], |r| [-r[0], -r[1], r[2] - size[0], r[3] - size[1]])
    }

    /// Zeile in der Höhe `y`, am Rand die nächstgelegene
    pub fn line_at(&self, y: f32) -> &Line {
        let after = self.lines.partition_point(|l| l.top <= y);
        &self.lines[after.max(1) - 1]
    }
}
impl Cluster {
    fn plain(start: u32, len: u32, item: usize, width: f32) -> Cluster {
        Cluster {
            start,
            len,
            item,
            glyphs: 0..0,
            width,
            wrap_after: false,
            space: false,
            newline: false,
            hyphen: false,
            x: 0.0,
            line: 0,
            level: 0,
            hidden: false,
        }
    }
}
/// Zeichen, die sich an das davor hängen, statt eine eigene Schrift zu wählen
fn scripts_joined(c: char) -> bool {
    use unicode_script::{Script, UnicodeScript};
    matches!(c.script(), Script::Inherited)
}

/// Sichtreihenfolge nach Regel L2: von der höchsten Stufe abwärts jede Folge umdrehen
fn reorder(p: &mut [Piece]) {
    let high = p.iter().map(|p| p.level).max().unwrap_or(0);
    for level in (1..=high).rev() {
        for run in p.split_mut(|p| p.level < level) {
            run.reverse();
        }
    }
}
