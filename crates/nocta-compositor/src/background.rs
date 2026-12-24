//! Hintergrundbild je Bildschirm (D-105). Einstellung: `~/.config/nocta/wallpaper`
//! (nocta_design::wallpaper), geschrieben von `nocta-ctl wallpaper`, das danach die IPC
//! `{"cmd":"wallpaper"}` schickt.
//!
//! Laden, Rechnen und Skalieren laufen in einem eigenen Thread. Bis das neue Bild fertig ist,
//! bleibt das alte stehen, dann wird weich übergeblendet. Beim Start liegt sofort eine kleine,
//! hochgezogene Fassung, damit die erste Anzeige nicht wartet.

use crate::state::Nocta;
use nocta_design::wallpaper::{self, Choice, Setting, Source, Wallpaper};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::reexports::calloop::channel::{self, Event, Sender};
use smithay::reexports::calloop::LoopHandle;
use smithay::utils::Transform;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Woran ein fertiges Bild erkannt wird
#[derive(Clone, Debug, PartialEq)]
struct Key {
    choice: Choice,
    size: (i32, i32),
    /// Restkörnung gerechneter Hintergründe (Einstellung „Körnung“)
    dither: f32,
}

pub struct Picture {
    key: Key,
    pub wp: Wallpaper,
    pub buf: MemoryRenderBuffer,
}

struct Screen {
    name: String,
    want: Key,
    shown: Arc<Picture>,
    /// Vorheriges Bild, solange übergeblendet wird
    old: Option<(Arc<Picture>, Instant, Duration)>,
}

#[derive(Default)]
pub struct Backgrounds {
    setting: Setting,
    screens: Vec<Screen>,
    loading: Vec<Key>,
    done: Option<Sender<Arc<Picture>>>,
    /// Beim ersten Bild eines Bildschirms nicht warten (aus für die headless-Tests)
    quick: bool,
}

/// Gleichzeitig ladende Bilder; beim schnellen Durchklicken zählt danach nur das letzte
const MAX_LOADING: usize = 2;

fn make(key: Key, small: bool) -> Picture {
    let (w, h) = if small { ((key.size.0 / 8).max(2), (key.size.1 / 8).max(2)) } else { key.size };
    let wp = wallpaper::render(&key.choice, w, h, small).unwrap_or_else(|e| {
        tracing::warn!("Hintergrund nicht ladbar, Standard bleibt: {e}");
        wallpaper::generate(w, h)
    });
    // In Gerätepixeln; beim Zeichnen auf die logische Ausgabegröße gesetzt
    let buf = MemoryRenderBuffer::from_slice(&wp.pixels, Fourcc::Argb8888, (wp.width, wp.height), 1, Transform::Normal, None);
    // Die kleine Fassung darf nie als fertig gelten
    let key = if small { Key { size: (0, 0), ..key } } else { key };
    Picture { key, wp, buf }
}

impl Backgrounds {
    pub fn new(handle: &LoopHandle<'static, Nocta>, quick: bool) -> Self {
        let (tx, rx) = channel::channel();
        let source = handle.insert_source(rx, |ev, _, state| {
            if let Event::Msg(p) = ev {
                state.wallpaper.borrow_mut().finish(p);
                state.needs_redraw = true;
            }
        });
        if let Err(e) = &source {
            tracing::warn!("Hintergrund lädt ohne eigenen Thread: {e}");
        }
        Backgrounds { setting: Setting::load(), done: source.is_ok().then_some(tx), quick, ..Default::default() }
    }

    /// Einstellung neu lesen; Bilder abgesteckter Bildschirme freigeben
    pub fn reload(&mut self, outputs: &[String]) {
        self.setting = Setting::load();
        self.screens.retain(|s| outputs.contains(&s.name));
    }

    /// Vor jedem Bild: Passt der Hintergrund von `name` noch? Sonst laden lassen.
    pub fn ensure(&mut self, name: &str, size: (i32, i32)) {
        let choice = self.setting.for_output(name);
        let dither = match choice.source {
            Source::Builtin(_) => nocta_design::look::look().dither(),
            Source::Own(_) => 0.0,
        };
        let i = self.screens.iter().position(|s| s.name == name);
        let want = Key { choice: choice.clone(), size, dither };
        // Liegt dasselbe Bild schon auf einem anderen Bildschirm, mitbenutzen
        let ready = self.screens.iter().find(|s| s.shown.key == want).map(|s| s.shown.clone());
        let i = i.unwrap_or_else(|| {
            let shown = ready.clone().unwrap_or_else(|| Arc::new(make(want.clone(), self.quick)));
            self.screens.push(Screen { name: name.into(), want: want.clone(), shown, old: None });
            self.screens.len() - 1
        });
        let s = &mut self.screens[i];
        s.want = want.clone();
        if s.shown.key == want {
            return;
        }
        if let Some(p) = ready {
            return s.show(p);
        }
        if self.loading.contains(&want) || self.loading.len() >= MAX_LOADING {
            return;
        }
        let Some(tx) = self.done.clone() else { return s.show(Arc::new(make(want, false))) };
        let key = want.clone();
        let job = move || drop(tx.send(Arc::new(make(key, false))));
        match std::thread::Builder::new().name("hintergrund".into()).spawn(job) {
            Ok(_) => self.loading.push(want),
            Err(e) => {
                tracing::warn!("Hintergrund-Thread: {e}");
                s.show(Arc::new(make(want, false)));
            }
        }
    }

    fn finish(&mut self, p: Arc<Picture>) {
        self.loading.retain(|k| *k != p.key);
        for s in self.screens.iter_mut().filter(|s| s.want == p.key && s.shown.key != p.key) {
            s.show(p.clone());
        }
    }

    /// Bilder eines Bildschirms, oberstes zuerst, mit Deckkraft
    pub fn layers(&self, name: &str, now: Instant) -> Vec<(&Picture, f32)> {
        let Some(s) = self.screens.iter().find(|s| s.name == name) else { return Vec::new() };
        match &s.old {
            Some((old, start, dur)) if now.duration_since(*start) < *dur => {
                let p = now.duration_since(*start).as_secs_f32() / dur.as_secs_f32();
                let a = nocta_design::motion::ease(nocta_design::tokens().motion.ease_standard, p);
                vec![(&s.shown, a), (old, 1.0)]
            }
            _ => vec![(&s.shown, 1.0)],
        }
    }

    /// Wird gerade übergeblendet (dann weiter zeichnen)? Gibt fertig überblendete Bilder frei.
    pub fn animating(&mut self) -> bool {
        let mut any = false;
        for s in &mut self.screens {
            any |= s.old.is_some();
            s.old.take_if(|(_, start, dur)| start.elapsed() >= *dur);
        }
        any
    }

    /// Für IPC und Tests: Name, Bild, fertig geladen
    pub fn status(&self) -> Vec<(String, String, bool)> {
        self.screens.iter().map(|s| (s.name.clone(), s.want.choice.to_string(), s.shown.key == s.want && s.old.is_none())).collect()
    }
}

impl Screen {
    fn show(&mut self, p: Arc<Picture>) {
        let old = std::mem::replace(&mut self.shown, p);
        // Neue Größe oder Körnung: einfach tauschen, nur ein anderes Bild blendet über
        let dur = nocta_design::motion::scaled("shell", nocta_design::tokens().motion.slow * 2);
        self.old = (old.key.choice != self.shown.key.choice && !dur.is_zero()).then(|| (old, Instant::now(), dur));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choose(b: &mut Backgrounds, id: &str) {
        b.setting.all.source = Source::Builtin(id.into());
    }

    #[test]
    fn first_picture_is_small_then_replaced_without_fade() {
        let mut b = Backgrounds { quick: true, ..Default::default() };
        // Ohne Sender lädt ensure sofort nach: erst klein, dann in voller Größe
        b.ensure("A", (320, 160));
        assert_eq!(b.screens[0].shown.wp.width, 320);
        assert!(b.screens[0].old.is_none(), "klein → groß ohne Überblenden");
    }

    #[test]
    fn other_picture_fades_and_is_shared_between_equal_screens() {
        let mut b = Backgrounds::default();
        b.ensure("A", (160, 90));
        b.ensure("B", (160, 90));
        assert!(Arc::ptr_eq(&b.screens[0].shown, &b.screens[1].shown), "gleiches Bild nur einmal im Speicher");
        choose(&mut b, "seide");
        b.ensure("A", (160, 90));
        b.ensure("B", (160, 90));
        assert!(Arc::ptr_eq(&b.screens[0].shown, &b.screens[1].shown));
        assert!(b.animating());
        let l = b.layers("A", Instant::now());
        assert_eq!(l.len(), 2);
        assert!(l[0].1 < 1.0 && l[1].1 == 1.0);
        assert_eq!(b.layers("A", Instant::now() + Duration::from_secs(5)).len(), 1);
    }

    #[test]
    fn late_result_of_an_older_choice_is_not_shown() {
        let mut b = Backgrounds::default();
        b.ensure("A", (160, 90));
        choose(&mut b, "seide");
        b.ensure("A", (160, 90));
        let late = make(Key { choice: Choice::default(), size: (160, 90), dither: b.screens[0].want.dither }, false);
        b.finish(Arc::new(late));
        assert_eq!(b.screens[0].shown.key.choice.source, Source::Builtin("seide".into()));
    }

    #[test]
    fn missing_file_falls_back_to_default() {
        let mut b = Backgrounds::default();
        b.setting.all.source = Source::Own("gibt-es-nicht".into());
        b.ensure("A", (160, 90));
        assert!(b.screens[0].shown.wp.pixels.chunks(4).any(|p| p[0] > 60));
        assert!(b.screens[0].shown.key == b.screens[0].want, "nicht in jedem Bild neu versuchen");
    }
}
