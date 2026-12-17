# Nocta

Ein eigenständiges Desktop-Betriebssystem auf Linux-Basis (Debian) mit **eigener
Desktop-Umgebung**, eigenem Design-System und einer **eigenen Windows-Kompatibilitätsschicht
ohne Wine**.

> Status: frühe Entwicklung (Meilensteine M0/M1/W2). Noch kein installierbares System.
> Was wirklich funktioniert, steht in [PROGRESS.md](PROGRESS.md).

![Zwei foot-Terminals im Nocta-Compositor: echtes Glas – Hintergrund-Leuchtflecken und das hintere Fenster scheinen weichgezeichnet durch – headless gerendert](docs/screenshots/2026-12-17-echtes-glas.png)

## Komponenten
| Verzeichnis | Inhalt |
|---|---|
| `crates/nocta-compositor` | Wayland-Compositor (Rust, Smithay) |
| `crates/nocta-pe` | Windows-EXE-Loader und eigene Windows-API (`nocta-run programm.exe`) |
| `crates/nocta-design` | Design-Tokens: Validierung, QML-Generator |
| `design/tokens.toml` | Farben, Radien, Abstände, Bewegung – einzige Quelle der Wahrheit |
| `shell/` | QML-Shell (Design-Modul `Nocta.Design` vorhanden, Shell folgt in M3) |
| `system/overlay` | Systemdateien für das Image |
| `tests/` | Test-EXEs (C, mingw-w64) und System-Tests |

## Bauen
Voraussetzungen (Debian/Ubuntu):
```sh
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libpixman-1-dev \
    libegl-dev libgles-dev libudev-dev libinput-dev libgbm-dev libseat-dev gcc-mingw-w64-x86-64
curl https://sh.rustup.rs -sSf | sh   # Rust ≥ 1.88
```
Dann:
```sh
cargo build --workspace
cargo test --workspace          # inkl. echter Windows-EXEs und Compositor-Ende-zu-Ende-Tests
tests/system/test_limp.sh
```

## Ausprobieren
```sh
# Compositor als Fenster in einer bestehenden Wayland/X11-Sitzung
cargo run -p nocta-compositor -- --backend winit -c foot

# Headless mit IPC und Screenshot
cargo run -p nocta-compositor -- --backend headless --ipc /tmp/nocta.sock &
echo '{"cmd":"screenshot","path":"/tmp/nocta.png"}' | socat - UNIX-CONNECT:/tmp/nocta.sock

# Windows-Programm starten (x86-64, Konsole)
x86_64-w64-mingw32-gcc -o hallo.exe tests/pe/crt_hello.c
cargo run -p nocta-pe --bin nocta-run -- --report hallo.exe a b
```

## Dokumentation
[SPEC](SPEC.md) · [ARCHITECTURE](ARCHITECTURE.md) · [ROADMAP](ROADMAP.md) · [PROGRESS](PROGRESS.md) ·
[DECISIONS](DECISIONS.md) · [DESIGN](DESIGN.md) · [COMPATIBILITY](COMPATIBILITY.md) ·
[KNOWN_ISSUES](KNOWN_ISSUES.md) · [AGENTS](AGENTS.md)

## Lizenz
GPL-3.0-or-later (Code), CC BY-SA 4.0 (Design-Assets) – siehe DECISIONS D-010.
