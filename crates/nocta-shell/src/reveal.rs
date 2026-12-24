//! Verstecken und Ausklappen von Dock und Leiste: Die Fläche gleitet über den Bildschirmrand
//! hinaus; ein unsichtbarer Streifen am Rand (`nocta-…-edge`) holt sie zurück.

use nocta_design::motion::Anim;
use nocta_design::tokens;
use std::time::{Duration, Instant};

/// So lange muss der Zeiger am Rand bleiben (sonst klappt es beim Vorbeiwischen auf)
const DWELL: Duration = Duration::from_millis(120);
/// So lange bleibt die Fläche stehen, nachdem der Zeiger sie verlassen hat
const LINGER: Duration = Duration::from_millis(450);
/// Breite des Streifens, solange nichts ausgeklappt ist
pub const STRIP: i32 = 2;
/// Schatten, der noch mit aus dem Bild muss
const SHADE: f32 = 26.0;

pub struct Reveal {
    /// 0 = da, 1 = versteckt
    pub slide: Anim,
    inside: bool,
    edge: Option<Instant>,
    linger: Option<Instant>,
}

impl Default for Reveal {
    fn default() -> Self {
        Reveal { slide: Anim::still(0.0), inside: false, edge: None, linger: None }
    }
}

impl Reveal {
    /// Zeiger auf der Fläche (`true`) oder nicht mehr
    pub fn over(&mut self, on: bool) {
        if self.inside && !on {
            self.linger = Some(Instant::now() + LINGER);
        }
        self.inside = on;
    }

    /// Zeiger am Bildschirmrand oder nicht mehr
    pub fn at_edge(&mut self, on: bool) {
        match (on, self.edge) {
            (true, None) => self.edge = Some(Instant::now()),
            (false, Some(_)) => {
                if self.summoned() {
                    self.linger = Some(Instant::now() + LINGER);
                }
                self.edge = None;
            }
            _ => {}
        }
    }

    /// Von außen gerufen (z. B. Insel per Tastenkürzel): kurz stehen lassen
    pub fn hold(&mut self) {
        self.linger = Some(Instant::now() + LINGER);
    }

    /// Der Zeiger wartet lange genug am Rand
    pub fn summoned(&self) -> bool {
        self.edge.is_some_and(|t| t.elapsed() >= DWELL)
    }

    /// Soll die Fläche gerade stehen bleiben?
    pub fn held(&self) -> bool {
        self.inside || self.summoned() || self.linger.is_some_and(|t| Instant::now() < t)
    }

    /// Wann sich [`Reveal::held`] ohne neues Ereignis ändert
    pub fn next(&self) -> Option<Duration> {
        let now = Instant::now();
        let dwell = self.edge.map(|t| t + DWELL).filter(|t| *t > now);
        let linger = self.linger.filter(|t| *t > now);
        dwell.into_iter().chain(linger).min().map(|t| t - now + Duration::from_millis(5))
    }

    /// Ziel setzen: da oder weg
    pub fn show(&mut self, on: bool) {
        let m = &tokens().motion;
        if on {
            self.slide.retarget(0.0, m.open, m.ease_spring);
        } else {
            self.slide.retarget(1.0, m.normal, m.ease_accelerate);
        }
    }

    pub fn hidden(&self) -> bool {
        self.slide.to > 0.5
    }

    /// Verschiebung über den Rand; `depth`: Dicke der Fläche samt Randabstand
    pub fn offset(&self, depth: i32) -> i32 {
        ((depth as f32 + SHADE) * self.slide.value()).round() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brushing_the_edge_does_not_summon_but_waiting_does() {
        let mut r = Reveal::default();
        r.show(false);
        r.at_edge(true);
        assert!(!r.held() && r.next().is_some());
        r.at_edge(false);
        assert!(!r.held(), "nur vorbeigewischt");
        r.at_edge(true);
        std::thread::sleep(DWELL);
        assert!(r.summoned() && r.held());
        // Auf dem Weg vom Rand zum Dock bleibt es stehen, danach auch noch kurz
        r.at_edge(false);
        assert!(r.held());
        r.over(true);
        r.over(false);
        assert!(r.held() && r.next().is_some());
        std::thread::sleep(LINGER);
        assert!(!r.held() && r.next().is_none());
    }
}
