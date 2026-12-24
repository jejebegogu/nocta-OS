//! Hintergrundbilder gegen den headless-Compositor: eigenes Bild je Bildschirm, ohne Verzerrung,
//! Wechsel im Betrieb, Sprung zurück auf den Standard (D-105).

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Compositor {
    child: Child,
    dir: PathBuf,
}
impl Drop for Compositor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Compositor {
    fn ipc(&self, req: Value) -> Value {
        let mut s = UnixStream::connect(self.dir.join("ipc.sock")).expect("IPC-Verbindung");
        writeln!(s, "{req}").unwrap();
        let mut line = String::new();
        BufReader::new(&s).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    /// Einstellung schreiben, melden und warten, bis alle Bildschirme fertig sind
    fn choose(&self, setting: &str) {
        std::fs::write(self.dir.join("nocta/wallpaper"), setting).unwrap();
        self.ipc(json!({"cmd": "wallpaper"}));
        let t = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(40));
            let r = self.ipc(json!({"cmd": "wallpaper"}));
            if r["outputs"].as_array().unwrap().iter().all(|o| o["ready"] == true) {
                std::thread::sleep(Duration::from_millis(60));
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "Hintergrund wird nicht fertig: {r}");
        }
    }
    /// Pixel (R, G, B) an den Stellen des Gesamtbilds
    fn pixels(&self, at: &[(usize, usize)]) -> Vec<[u8; 3]> {
        let shot = self.dir.join("shot.png");
        assert_eq!(self.ipc(json!({"cmd": "screenshot", "path": shot}))["ok"], true);
        let mut r = png::Decoder::new(std::fs::File::open(&shot).unwrap()).read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size()];
        let i = r.next_frame(&mut buf).unwrap();
        let n = i.color_type.samples();
        at.iter().map(|(x, y)| buf[(y * i.width as usize + x) * n..][..3].try_into().unwrap()).collect()
    }
}

/// 200×100: linke Hälfte rot, rechte blau
fn write_picture(path: &std::path::Path) {
    let mut e = png::Encoder::new(std::fs::File::create(path).unwrap(), 200, 100);
    e.set_color(png::ColorType::Rgb);
    let px: Vec<u8> = (0..200 * 100).flat_map(|i| if i % 200 < 100 { [255, 0, 0] } else { [0, 0, 255] }).collect();
    e.write_header().unwrap().write_image_data(&px).unwrap();
}

#[test]
fn own_picture_per_screen_switches_live_and_falls_back() {
    let dir = std::env::temp_dir().join(format!("nocta-test-wallpaper-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("nocta/wallpapers")).unwrap();
    write_picture(&dir.join("nocta/wallpapers/bild-1.png"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_nocta-compositor"))
        .args(["--backend", "headless", "--size", "860x360,400x400", "--socket", "wl", "--ipc"])
        .arg(dir.join("ipc.sock"))
        .envs(["XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME"].map(|k| (k, &dir)))
        .env("RUST_LOG", "warn")
        .env("NOCTA_XWAYLAND", "0")
        .stdout(Stdio::piped())
        .spawn()
        .expect("Compositor startet");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let c = Compositor { child, dir };
    std::thread::sleep(Duration::from_millis(300));
    // Ohne Datei: Standard, oben links leuchtet Lagune (Grün über Rot)
    let start = c.pixels(&[(172, 43), (860 + 80, 48)]);
    assert!(start.iter().all(|p| p[1] > p[0] + 40), "{start:?}");

    // Nur der zweite Bildschirm bekommt das Bild, ganz gezeigt: Mitte rot|blau, Rand dunkler
    c.choose("default=builtin:glasshaus fill 50\noutput.HEADLESS-2=own:bild-1 fit 50\n");
    let p = c.pixels(&[(172, 43), (860 + 100, 200), (860 + 300, 200), (860 + 50, 20)]);
    assert_eq!(p[0], start[0], "erster Bildschirm bleibt");
    assert_eq!((p[1], p[2]), ([255, 0, 0], [0, 0, 255]));
    assert!(p[3][0] > 60 && p[3][0] < 200, "Rand abgedunkelt: {:?}", p[3]);

    // Für alle und füllend: Ausschnitt links zeigt auf dem quadratischen Schirm nur Rot
    c.choose("default=own:bild-1 fill 0\n");
    let p = c.pixels(&[(400, 180), (460, 180), (860 + 390, 200)]);
    assert_eq!(p, [[255, 0, 0], [0, 0, 255], [255, 0, 0]]);

    // Bild fehlt: Standard statt Schwarz oder Absturz
    c.choose("default=own:gibt-es-nicht fill 50\n");
    assert_eq!(c.pixels(&[(172, 43)])[0], start[0]);
}
