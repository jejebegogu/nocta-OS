//! Wo im Fenster läuft das Video? (D-162)
//!
//! Browser melden mit jedem Bild, welcher Teil des Fensters sich geändert hat. Läuft ein Video, ist das fast
//! immer genau seine Fläche. Wir zählen diese Flächen mit; die häufigste ist das Video. Das geht ohne Hilfe der
//! App und in jedem Browser. Ändert sich fast das ganze Fenster (Scrollen, neue Seite, Videoplayer wie mpv),
//! beginnt die Zählung neu, weil alte Lagen nicht mehr stimmen.

use smithay::backend::renderer::utils::{CommitCounter, RendererSurfaceStateUserData};
use smithay::desktop::Window;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::compositor::{with_surface_tree_downward, TraversalAction};
use smithay::wayland::seat::WaylandFocus;
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// So oft muss sich eine Fläche geändert haben, um als Video zu gelten
const MIN_COUNT: u32 = 10;
/// So lange gilt eine Fläche, die sich nicht mehr ändert
const FRESH: Duration = Duration::from_secs(5);
/// Kleinere Flächen sind Ladekreise und Fortschrittsbalken
const MIN_SIZE: (i32, i32) = (160, 90);
/// Runden bei krummer Skalierung: so weit dürfen Kanten derselben Fläche auseinanderliegen
const SLACK: i32 = 3;
const MAX_AREAS: usize = 32;

struct Area {
    rect: Rectangle<i32, Logical>,
    count: u32,
    last: Instant,
}

#[derive(Default)]
struct Tally {
    /// Zuletzt gesehener Stand je Oberfläche des Fensters
    seen: Vec<(WlSurface, CommitCounter)>,
    areas: Vec<Area>,
}

/// Flächen eines Fensters, die sich ändern; in WindowData
#[derive(Default)]
pub struct VideoArea(RefCell<Tally>);

/// Dieselbe Fläche bis auf Rundung?
pub fn same_area(a: Rectangle<i32, Logical>, b: Rectangle<i32, Logical>) -> bool {
    let near = |a: i32, b: i32| (a - b).abs() <= SLACK;
    near(a.loc.x, b.loc.x)
        && near(a.loc.y, b.loc.y)
        && near(a.loc.x + a.size.w, b.loc.x + b.size.w)
        && near(a.loc.y + a.size.h, b.loc.y + b.size.h)
}

impl Tally {
    fn add(&mut self, rect: Rectangle<i32, Logical>, window: Size<i32, Logical>, now: Instant) {
        if rect.size.w * 100 >= window.w * 85 && rect.size.h * 100 >= window.h * 70 {
            self.areas.clear();
            return;
        }
        if rect.size.w < MIN_SIZE.0 || rect.size.h < MIN_SIZE.1 {
            return;
        }
        if let Some(a) = self.areas.iter_mut().find(|a| same_area(a.rect, rect)) {
            a.count += 1;
            a.last = now;
            // Langes Abspielen soll eine neue Lage nicht ewig überstimmen
            if a.count > 600 {
                self.areas.iter_mut().for_each(|a| a.count /= 4);
            }
            return;
        }
        if self.areas.len() >= MAX_AREAS {
            self.areas.retain(|a| now.duration_since(a.last) < FRESH && a.count > 1);
            self.areas.truncate(MAX_AREAS - 1);
        }
        self.areas.push(Area { rect, count: 1, last: now });
    }

    fn best(&self, now: Instant) -> Option<Rectangle<i32, Logical>> {
        self.areas.iter().filter(|a| a.count >= MIN_COUNT && now.duration_since(a.last) <= FRESH).max_by_key(|a| a.count).map(|a| a.rect)
    }
}

impl VideoArea {
    /// Nach jedem Commit des Fensters: geänderte Flächen mitzählen
    pub fn record(&self, window: &Window, now: Instant) {
        let Some(root) = window.wl_surface() else { return };
        let size = window.geometry().size;
        let tally = &mut *self.0.borrow_mut();
        let mut changed = Vec::new();
        let mut seen = Vec::with_capacity(tally.seen.len());
        with_surface_tree_downward(
            &root,
            Point::<i32, Logical>::default(),
            |_, states, loc| match states.data_map.get::<RendererSurfaceStateUserData>().and_then(|d| d.lock().unwrap().view()) {
                Some(view) => TraversalAction::DoChildren(*loc + view.offset),
                None => TraversalAction::SkipChildren,
            },
            |surface, states, loc| {
                let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else { return };
                let data = data.lock().unwrap();
                let (Some(view), Some(buffer)) = (data.view(), data.buffer_size()) else { return };
                let before = tally.seen.iter().find(|(s, _)| s == surface).map(|(_, c)| *c);
                let current = data.current_commit();
                seen.push((surface.clone(), current));
                if before.is_none_or(|c| c == current) {
                    return;
                }
                // Puffer → Oberfläche (Skalierung, Ausschnitt des Viewports) → Fenster
                let (fx, fy) = (view.dst.w as f64 / view.src.size.w.max(1.0), view.dst.h as f64 / view.src.size.h.max(1.0));
                let visible = Rectangle::from_size(view.dst);
                for d in data.damage_since(before).iter() {
                    let r = d.to_f64().to_logical(
                        data.buffer_scale() as f64,
                        data.buffer_transform(),
                        &buffer.to_f64().to_buffer(data.buffer_scale() as f64, data.buffer_transform()),
                    );
                    let a = Point::<f64, Logical>::from(((r.loc.x - view.src.loc.x) * fx, (r.loc.y - view.src.loc.y) * fy));
                    let s = Size::<f64, Logical>::from((r.size.w * fx, r.size.h * fy));
                    if let Some(r) = Rectangle::new(a, s).to_i32_round().intersection(visible) {
                        changed.push(Rectangle::new(r.loc + *loc + view.offset, r.size));
                    }
                }
            },
            |_, _, _| true,
        );
        tally.seen = seen;
        for r in changed {
            tally.add(r, size, now);
        }
    }

    /// Fläche des laufenden Videos, bezogen auf die Oberfläche des Fensters. None: keine, oder das ganze Fenster.
    pub fn best(&self, now: Instant) -> Option<Rectangle<i32, Logical>> {
        self.0.borrow().best(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn most_frequent_area_is_the_video() {
        let (win, t0) = (Size::from((1600, 1000)), Instant::now());
        let mut t = Tally::default();
        let video = rect(100, 140, 960, 540);
        for i in 0..40 {
            let now = t0 + Duration::from_millis(i * 40);
            // Jedes dritte Bild färbt YouTube auch den Schein um das Video neu
            t.add(if i % 3 == 0 { rect(20, 90, 1120, 700) } else { video }, win, now);
            // Ladekreis im Tab
            t.add(rect(20, 10, 16, 16), win, now);
        }
        let end = t0 + Duration::from_millis(1600);
        assert_eq!(t.best(end), Some(video));
        assert_eq!(t.best(end + Duration::from_secs(6)), None, "steht das Video, gilt die Lage nicht mehr");
        // Gescrollt: die alte Lage zählt nicht weiter, die neue gewinnt
        t.add(rect(0, 86, 1600, 914), win, end);
        assert_eq!(t.best(end), None);
        for _ in 0..12 {
            t.add(rect(100, 41, 960, 539), win, end);
            t.add(rect(100, 40, 960, 540), win, end);
        }
        assert!(same_area(t.best(end).unwrap(), rect(100, 40, 960, 540)));
    }

    #[test]
    fn whole_window_is_no_area() {
        let (win, t0) = (Size::from((1280, 720)), Instant::now());
        let mut t = Tally::default();
        (0..30).for_each(|_| t.add(rect(0, 0, 1280, 720), win, t0));
        assert_eq!(t.best(t0), None);
    }
}
