# ARCHITECTURE – Systemarchitektur von Nocta

```
┌─────────────────────────────────────────────────────────────────────────┐
│  System-Apps (Qt6/QML, Modul Nocta.Design)                              │
│  Dateien · Einstellungen · Terminal · Software · Tasks · Updates · …    │
├─────────────────────────────────────────────────────────────────────────┤
│  nocta-shell (Rust, wlr-layer-shell-Clients, D-015)                      │
│  Systemleiste · Dock · Launcher/Suche · Kontrollzentrum · Benachr.      │
│  Sperrbildschirm (ext-session-lock-v1)                                  │
├───────────────────────────────┬─────────────────────────────────────────┤
│  Linux-Apps (Wayland/Xwayland)│  Windows-Apps über nocta-pe             │
│                               │  PE-Loader · kernel32/ntdll/msvcrt …    │
│                               │  user32/gdi32 → Wayland (geplant)       │
├───────────────────────────────┴─────────────────────────────────────────┤
│  nocta-compositor (Rust, Smithay)                                       │
│  Fensterverwaltung · Effekte (Blur, Rundung, Schatten, Animation)       │
│  Multi-Monitor · Eingabe (libinput) · DRM/KMS · Xwayland                │
├─────────────────────────────────────────────────────────────────────────┤
│  Systemdienste (bestehende Backends)                                    │
│  systemd · logind/seatd · NetworkManager · PipeWire · BlueZ · UPower ·  │
│  PackageKit/APT · udisks2 · polkit · fwupd · Btrfs-Snapshots (snapper)  │
├─────────────────────────────────────────────────────────────────────────┤
│  Debian 13 „trixie“ · Linux-Kernel · Mesa · Firmware                    │
└─────────────────────────────────────────────────────────────────────────┘
```

## Repository-Struktur
| Pfad | Inhalt |
|---|---|
| `design/tokens.toml` | Design-Tokens (einzige Quelle der Wahrheit, D-012) |
| `crates/nocta-design` | Liest Tokens, generiert Rust-Konstanten + QML-Singleton |
| `crates/nocta-compositor` | Wayland-Compositor (Smithay) |
| `crates/nocta-pe` | Windows-Kompatibilitätsschicht (PE-Loader + API-Implementierungen) |
| `crates/nocta-shell` | Shell-Flächen in Rust (D-015): `nocta-panel` (Systemleiste), `nocta-dock` (Dock), `nocta-launcher` (Startmenü, Zwischenablage, Emoji), `nocta-control` (Kontrollzentrum), `nocta-notifyd` + `nocta-notifications` (Mitteilungen) |
| `shell/` | QML-Design-Modul `Nocta.Design` für System-Apps |
| `apps/` | System-Apps – ab M4 |
| `image/` | Reproduzierbarer Image-Build (mmdebstrap) und QEMU-Testskripte |
| `tests/` | Integrations-Tests, Test-EXEs (`tests/pe/*.c`, gebaut mit mingw-w64) |

## Compositor (`nocta-compositor`)
- **Backends:** `udev` (DRM/KMS + libinput + libseat, echter Rechner), `winit`
  (Entwicklung im Fenster), `headless` (Pixman, für automatisierte Tests ohne GPU).
- **Renderer:** GLES2 (Hardware), Pixman (Fallback/Tests).
- **Protokolle (Ziel):** xdg-shell, xdg-decoration (Server-Side-Decorations als Default,
  damit alle Fenster einheitlich aussehen), wlr-layer-shell, ext-session-lock, viewporter,
  fractional-scale, presentation-time, linux-dmabuf, primary-selection, data-device,
  xdg-activation, foreign-toplevel (für Dock), idle-inhibit, text-input/input-method,
  pointer-constraints, relative-pointer, Xwayland.
- **Fensterverwaltung:** Floating als Grundkonzept (wie macOS), Snapping an Bildschirmhälften
  und Vierteln, Maximieren, Fokus-Folgt-Klick. Keine virtuellen Desktops (SPEC).
- **Effekte:** werden als eigene Render-Elemente umgesetzt: abgerundete Ecken per Shader-Maske,
  Schatten als vorberechnete 9-Slice-Textur, Blur als Dual-Kawase (nur für Flächen, die es
  anfordern), Animationen über einen zentralen Animator mit Feder-/Ease-Kurven aus den Tokens.
- **IPC:** Unix-Socket `$XDG_RUNTIME_DIR/nocta-compositor.sock`, JSON-Zeilen, für Shell und
  Einstellungen (Monitor-Anordnung, Fensterliste, Effekte an/aus).

## Shell (`nocta-shell`)
Ein Prozess, mehrere Layer-Surfaces. Datenquellen über D-Bus (NetworkManager, UPower,
PipeWire über wireplumber, BlueZ, org.freedesktop.Notifications für das
Benachrichtigungszentrum – die Shell *ist* der Notification-Daemon).
Globale Suche: Apps (`.desktop`-Dateien, inkl. Windows-Apps), Dateien (Tracker/localsearch
als Backend oder eigener Indexer – Entscheidung offen), Einstellungen, Rechner.

## Windows-Kompatibilität (`nocta-pe`)
1. **PE-Parser:** DOS/NT-Header, Sektionen, Data Directories (Import, Export, Reloc, TLS,
   Exception, Resource).
2. **Loader:** reserviert Speicher (bevorzugt an `ImageBase`, sonst Relokation), kopiert
   Sektionen, setzt Seitenschutz (`mprotect`), löst Importe auf.
3. **API-Module:** In Rust implementierte DLLs (`kernel32`, `ntdll`, `msvcrt`, …) mit
   `extern "win64"`. Unbekannte Importe werden zu einem Stub, der beim *Aufruf* einen klaren
   Fehler meldet (kein stilles Fehlverhalten).
4. **Thread-Umgebung:** TEB/PEB müssen über das GS-Segment erreichbar sein
   (`arch_prctl(ARCH_SET_GS)`), da Compiler-Code `gs:[0x30]` etc. liest.
5. **Später:** echte DLLs aus dem Programmordner laden, SEH/Unwinding, Registry
   (eigene Datenbank pro Präfix), Dateisystem-Mapping `C:\` → `~/.local/share/nocta/windows/c`,
   `user32`/`gdi32` → Wayland-Fenster mit Nocta-Dekoration, `binfmt_misc`-Registrierung,
   damit `.exe` per Doppelklick startet.

## Systemaufbau / Image
`image/build.sh` erzeugt mit `mmdebstrap --mode=unshare` ein Root-Dateisystem aus Debian
trixie plus Nocta-Paketen, daraus ein bootfähiges Disk-Image (UEFI, systemd-boot) und später
ein Live-ISO mit Installer. `image/run-qemu.sh` startet es in QEMU (KVM, wenn verfügbar).
Keine Operation verändert das Host-System.

**Startkette** (installiertes System): UEFI → `nocta-boot` (grafischer Boot-Manager, D-110) →
systemd-boot → Kernel. Windows und andere Systeme startet `nocta-boot` direkt. Fällt es aus, startet
systemd-boot mit seinem eigenen Menü. Einstellungen und Liste der Systeme tauscht es über
EFI-Variablen mit `nocta-sysconf` aus.

## Paketierung
Jede Komponente wird als `.deb` gebaut (`debian/`-Verzeichnisse), ein eigenes APT-Repo
`nocta` ergänzt die Debian-Quellen. Updates laufen über APT/PackageKit; der Update-Manager
legt vorher einen Btrfs-Snapshot an.
