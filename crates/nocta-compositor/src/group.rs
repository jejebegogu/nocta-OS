//! Fenstergruppen (D-144): Nebeneinander eingerastete Fenster gehören zusammen. Alt+Tab zeigt sie
//! als eine Kachel, Aufrufen und Minimieren gelten für alle.
//!
//! Die Gruppe entsteht beim Einrasten (`regroup`) aus dem Fenster und allen eingerasteten Fenstern
//! auf demselben Bildschirm, die gerade unverdeckt daneben stehen. Sie bleibt bestehen, wenn sie
//! verdeckt oder minimiert wird. Wer sein Fenster herauszieht, nimmt es aus der Gruppe.

use crate::decorations::{self, WindowData};
use crate::snap::Slot;
use crate::state::Nocta;
use smithay::desktop::Window;
use smithay::utils::SERIAL_COUNTER;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Überdecken sich zwei Felder (Anteile der Fläche)? Gemeinsame Kanten zählen nicht.
fn overlap(a: Slot, b: Slot) -> bool {
    const EPS: f32 = 0.01;
    let ((ax, ay, aw, ah), (bx, by, bw, bh)) = (a.fraction(), b.fraction());
    ax + aw > bx + EPS && bx + bw > ax + EPS && ay + ah > by + EPS && by + bh > ay + EPS
}

/// Welche der eingerasteten Fenster (`below`, von oben nach unten) neben `own` zu sehen sind
fn beside(own: Slot, below: &[Slot]) -> Vec<usize> {
    let mut seen = vec![own];
    let mut out = Vec::new();
    for (i, s) in below.iter().enumerate() {
        if !seen.iter().any(|o| overlap(*o, *s)) {
            out.push(i);
        }
        // Auch ein selbst verdecktes Fenster verdeckt, was darunter liegt
        seen.push(*s);
    }
    out
}

impl Nocta {
    /// Fenster wurde eingerastet: Gruppe mit den Nachbarn daneben neu bilden.
    pub fn regroup(&mut self, window: &Window) {
        let data = WindowData::get(window);
        data.group.set(None);
        let Some(own) = data.snapped.get() else { return };
        // Über die linke obere Ecke: Die Größe zieht der Client erst später nach
        let output = |w: &Window| self.space.element_location(w).and_then(|l| self.output_at(l.to_f64()));
        let here = output(window);
        let below: Vec<(Window, Slot)> = self
            .space
            .elements()
            .rev()
            .filter(|w| *w != window && output(w) == here)
            .take_while(|w| !decorations::is_maximized(w) && !decorations::is_fullscreen(w))
            .filter_map(|w| Some((w.clone(), WindowData::get(w).snapped.get()?)))
            .collect();
        let slots: Vec<Slot> = below.iter().map(|(_, s)| *s).collect();
        let found = beside(own, &slots);
        if found.is_empty() {
            return;
        }
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        data.group.set(Some(id));
        for i in found {
            WindowData::get(&below[i].0).group.set(Some(id));
        }
    }

    /// Alle Fenster der Gruppe samt `window`: sichtbare von oben nach unten, dann minimierte
    /// (zuletzt minimiert zuerst). Ohne Gruppe nur das Fenster selbst.
    pub fn group_of(&self, window: &Window) -> Vec<Window> {
        let Some(id) = WindowData::get(window).group.get() else { return vec![window.clone()] };
        self.space
            .elements()
            .rev()
            .chain(self.minimized.iter().rev().map(|(w, _)| w))
            .filter(|w| WindowData::get(w).group.get() == Some(id))
            .cloned()
            .collect()
    }

    /// Minimiertes Fenster an alter Stelle wieder zeigen (ohne Fokus). `false`, wenn es keins war.
    pub fn unminimize(&mut self, window: &Window) -> bool {
        let Some(i) = self.minimized.iter().position(|(m, _)| m == window) else { return false };
        let (w, loc) = self.minimized.remove(i);
        // Auch ohne Fokus einmal als aktiv melden: Nur daran erkennt ein Programm, dass es wieder zu sehen
        // ist (D-229). Der nächste Fokuswechsel nimmt die Aktivierung den Nachbarn wieder ab.
        w.set_activated(true);
        if let Some(t) = w.toplevel() {
            t.send_pending_configure();
        }
        self.space.map_element(w, loc, false);
        self.start_restore_anim(window);
        true
    }

    /// Fenster samt Gruppe nach vorn holen (minimierte zurück) und das Fenster fokussieren.
    pub fn raise_group(&mut self, window: &Window) {
        for w in self.group_of(window).iter().rev().filter(|w| *w != window) {
            self.unminimize(w);
            self.space.raise_element(w, false);
            for d in self.dialogs_of(w) {
                self.space.raise_element(&d, false);
            }
        }
        self.unminimize(window);
        self.focus_window(window, SERIAL_COUNTER.next_serial());
    }

    /// Fenster samt Gruppe minimieren (unterstes zuerst, so bleibt die Reihenfolge erhalten).
    pub fn minimize_group(&mut self, window: &Window) {
        for w in self.group_of(window).iter().rev() {
            self.minimize_window(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Slot::*;

    #[test]
    fn neighbours_group_and_covered_windows_do_not() {
        assert_eq!(beside(LeftThird, &[CenterThird, RightThird]), [0, 1]);
        assert_eq!(beside(Left, &[TopRight, BottomRight]), [0, 1]);
        // Gleiche Stelle: Das untere ist verdeckt
        assert_eq!(beside(Left, &[Left, Right, Right]), [1]);
        // Das mittlere Drittel steckt teilweise unter der linken Hälfte
        assert_eq!(beside(LeftThird, &[Left, CenterThird, RightThird]), [2]);
        assert!(beside(Left, &[LeftTwoThirds]).is_empty());
    }
}
