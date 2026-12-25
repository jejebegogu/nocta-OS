//! Bildtakt je Bildschirm unter DRM: wann ein neues App-Bild gezeichnet wird und wann die Apps
//! ihre Frame-Callbacks bekommen.
//!
//! Neue App-Bilder werden sofort gezeichnet. Warteten sie auf den 16-ms-Taktgeber, liefen Spiele
//! auch auf einem 165-Hz-Bildschirm nur mit rund 60 Bildern und ungleichmäßig (D-137). Nach oben
//! begrenzt der VBlank: Solange ein Bild übergeben ist, wird keines gezeichnet. Ändert ein Bild
//! nichts Sichtbares, gibt es keinen VBlank; dann bremsen die Abstände hier, sonst triebe eine App
//! mit leeren Bildern den Compositor im Kreis.

use smithay::output::Output;
use std::time::{Duration, Instant};

/// Mindestabstand nach einem Bild ohne sichtbare Änderung
const AFTER_EMPTY: Duration = Duration::from_millis(2);

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum When {
    Now,
    /// Erst nach dieser Zeit (einmaligen Wecker stellen)
    In(Duration),
    /// Wecker läuft schon
    Waiting,
}

#[derive(Default)]
pub struct Pacer {
    /// Letztes Bild ohne sichtbare Änderung (None: das letzte Bild ging an die Hardware)
    empty_at: Option<Instant>,
    callbacks_at: Option<Instant>,
    render_armed: bool,
    callbacks_armed: bool,
}

fn after(since: Option<Instant>, gap: Duration, now: Instant, armed: &mut bool) -> When {
    match since.map(|t| (t + gap).saturating_duration_since(now)) {
        Some(d) if !d.is_zero() => {
            if std::mem::replace(armed, true) {
                When::Waiting
            } else {
                When::In(d)
            }
        }
        _ => When::Now,
    }
}

impl Pacer {
    /// Eine App hat ein neues Bild geliefert und kein Bild wartet auf VBlank: wann zeichnen?
    pub fn on_commit(&mut self, now: Instant) -> When {
        after(self.empty_at, AFTER_EMPTY, now, &mut self.render_armed)
    }

    pub fn render_timer_fired(&mut self) {
        self.render_armed = false;
    }

    /// Ein Bild wurde gezeichnet (`shown`: es ging an die Hardware): wann Frame-Callbacks senden?
    pub fn on_render(&mut self, now: Instant, shown: bool, refresh: Duration) -> When {
        self.empty_at = (!shown).then_some(now);
        let when = if shown { When::Now } else { after(self.callbacks_at, refresh, now, &mut self.callbacks_armed) };
        if when == When::Now {
            self.callbacks_at = Some(now);
        }
        when
    }

    pub fn callback_timer_fired(&mut self, now: Instant) {
        self.callbacks_armed = false;
        self.callbacks_at = Some(now);
    }
}

/// Dauer eines Bilds laut Modus (Vorgabe 60 Hz)
pub fn refresh_interval(output: &Output) -> Duration {
    let mhz = output.current_mode().map(|m| m.refresh).filter(|r| *r > 0).unwrap_or(60_000);
    Duration::from_nanos(1_000_000_000_000 / mhz as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ165: Duration = Duration::from_micros(6060);

    /// Spiel, das alle `frame` ein Bild liefert, auf einem 165-Hz-Bildschirm, 1 s in 0,1-ms-Schritten.
    /// `immediate`: App-Bilder sofort zeichnen (jetzt) oder nur im 16-ms-Takt (früher).
    /// Ergebnis: angezeigte Bilder und größte Wartezeit bis zum Zeichnen.
    fn simulate(frame: Duration, immediate: bool) -> (u32, Duration) {
        let start = Instant::now();
        let step = Duration::from_micros(100);
        let mut p = Pacer::default();
        let (mut shown, mut worst) = (0, Duration::ZERO);
        let (mut next_frame, mut next_tick) = (Duration::ZERO, Duration::ZERO);
        let mut vblank: Option<Duration> = None;
        let mut fresh: Option<Duration> = None;
        let mut wake: Option<Duration> = None;
        let mut t = Duration::ZERO;
        while t < Duration::from_secs(1) {
            let now = start + t;
            let mut draw = false;
            if vblank.is_some_and(|v| t >= v) {
                vblank = None;
                draw = true;
            }
            if t >= next_frame {
                next_frame += frame;
                fresh = fresh.or(Some(t));
                if immediate && vblank.is_none() {
                    match p.on_commit(now) {
                        When::Now => draw = true,
                        When::In(d) => wake = Some(t + d),
                        When::Waiting => {}
                    }
                }
            }
            if wake.is_some_and(|w| t >= w) {
                wake = None;
                p.render_timer_fired();
                draw |= vblank.is_none();
            }
            if t >= next_tick {
                next_tick += Duration::from_millis(16);
                draw |= vblank.is_none() && fresh.is_some();
            }
            if draw && vblank.is_none() {
                let had = fresh.take();
                p.on_render(now, had.is_some(), HZ165);
                if let Some(since) = had {
                    shown += 1;
                    worst = worst.max(t - since);
                    // nächster VBlank im festen Raster
                    let n = t.as_nanos() / HZ165.as_nanos() + 1;
                    vblank = Some(HZ165 * n as u32);
                }
            }
            t += step;
        }
        (shown, worst)
    }

    #[test]
    fn game_frames_are_not_tied_to_the_16_ms_tick() {
        let frame = Duration::from_millis(10); // 100 Bilder je Sekunde
        let (old, old_wait) = simulate(frame, false);
        let (new, new_wait) = simulate(frame, true);
        assert!(old < 80, "früher: {old} Bilder");
        assert!(old_wait > Duration::from_millis(9), "{old_wait:?}");
        assert!(new >= 99, "jetzt: {new} Bilder");
        assert!(new_wait <= HZ165, "{new_wait:?}");
    }

    #[test]
    fn empty_frames_do_not_spin() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut p = Pacer::default();
        assert_eq!(p.on_render(t, false, HZ165), When::Now);
        // Sofort wieder ein leeres Bild: beides wartet, und nur ein Wecker läuft
        assert_eq!(p.on_commit(t), When::In(AFTER_EMPTY));
        assert_eq!(p.on_commit(t + ms(1)), When::Waiting);
        p.render_timer_fired();
        assert_eq!(p.on_render(t + ms(2), false, HZ165), When::In(HZ165 - ms(2)));
        assert_eq!(p.on_render(t + ms(4), false, HZ165), When::Waiting);
        p.callback_timer_fired(t + ms(6));
        // Ein sichtbares Bild gibt die Callbacks sofort frei, der VBlank bremst
        assert_eq!(p.on_render(t + ms(7), true, HZ165), When::Now);
        assert_eq!(p.on_commit(t + ms(7)), When::Now);
    }
}
