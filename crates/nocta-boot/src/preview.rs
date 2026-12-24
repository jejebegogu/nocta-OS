//! Vorschau ohne UEFI: nocta-boot BREITExHÖHE ZIEL.ppm|ZIEL_VERZ [t=MS] [mode=…] [keys=…@MS,…]
//! Mit einem Verzeichnis und fps=N entstehen Einzelbilder bis t (für Filme).
use nocta_boot::config::Config;
use nocta_boot::loaders::{arrange, Entry, Kind};
use nocta_boot::ui::{Key, Ui};
use std::io::Write;

fn save(ui: &Ui, path: &std::path::Path) {
    let mut o = format!("P6\n{} {}\n255\n", ui.w, ui.h).into_bytes();
    o.extend(ui.frame.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    std::fs::File::create(path).and_then(|mut f| f.write_all(&o)).expect("Bild schreiben");
}

pub fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let Some((w, h)) = a.first().and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) else {
        eprintln!("Aufruf: nocta-boot BREITExHÖHE ZIEL [t=MS] [fps=N] [keys=right@MS,…] [extra=Name] [Einstellung=Wert …]");
        std::process::exit(2);
    };
    let out = std::path::PathBuf::from(a.get(1).cloned().unwrap_or_else(|| "startmenue.ppm".into()));
    let opt = |k: &str| a.iter().find_map(|s| s.strip_prefix(k)?.strip_prefix('='));
    let cfg = Config::parse(&a[2.min(a.len())..].join("\n"));
    let end: u64 = opt("t").and_then(|v| v.parse().ok()).unwrap_or(2500);
    let fps: u64 = opt("fps").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut keys: Vec<(u64, Key)> = opt("keys")
        .unwrap_or("")
        .split(',')
        .filter_map(|k| k.split_once('@'))
        .map(|(k, t)| {
            let key = match k {
                "left" => Key::Left,
                "right" => Key::Right,
                "up" => Key::Up,
                "down" => Key::Down,
                "enter" => Key::Enter,
                c => Key::Char(c.chars().next().unwrap_or(' ')),
            };
            (t.parse().unwrap_or(0), key)
        })
        .collect();
    keys.reverse();
    let mut e = vec![
        Entry::new("nocta.conf", "Nocta", Kind::Nocta),
        Entry::new("auto-windows", "Windows", Kind::Windows),
        Entry::new("nocta-safe.conf", "Sicherer Modus", Kind::Variant),
        Entry::new("auto-firmware", "BIOS-Einstellungen", Kind::Firmware),
        Entry::new("auto-reboot", "Neu starten", Kind::Reboot),
        Entry::new("auto-poweroff", "Ausschalten", Kind::PowerOff),
    ];
    if let Some(x) = opt("extra") {
        e.push(Entry::new("efi-extra", x, Kind::Other));
    }
    let mut ui = Ui::new(w, h, arrange(e), &cfg, None, true, 0);
    let step = 1000u64.checked_div(fps).unwrap_or(16);
    let mut n = 0;
    let mut t = 0;
    while t <= end {
        while keys.last().is_some_and(|k| k.0 <= t) {
            ui.key(keys.pop().unwrap().1, t);
        }
        ui.tick(t);
        ui.render(t);
        if fps > 0 {
            save(&ui, &out.join(format!("{n:05}.ppm")));
            n += 1;
        }
        t += step;
    }
    if fps == 0 {
        save(&ui, &out);
    }
}
