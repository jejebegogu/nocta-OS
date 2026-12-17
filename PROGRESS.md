# PROGRESS – Tatsächlicher Entwicklungsstand

Nur Nachgewiesenes. Letzte Aktualisierung: 2026-12-17.

## Überblick
| Bereich | Stand | Nachweis |
|---|---|---|
| Dokumentation | Alle Pflichtdateien angelegt | dieses Repo |
| Design-System | Tokens + Regeln; Validierung (WCAG-Kontrast, 4-px-Raster, Bewegung); QML-Singleton generiert | `cargo test -p nocta-design` (6 Tests) |
| Compositor | Läuft headless (Pixman) und als winit-Fenster; xdg-shell, xdg-decoration (Server-Side), wlr-layer-shell (exklusive Zonen werden bei Platzierung/Maximieren beachtet), wl_shm, wl_seat, data-device, Popups; Platzierung zentriert/kaskadiert; Fokus; Liquid Glass nach Glasshaus-Vorlage: echtes Glas über das ganze Fenster (Szene dahinter wird offscreen gezeichnet, weichgezeichnet und gesättigt – bisher nur Software-Pfad), Rim-Lichtkante, Glaskörper, drei Schattenebenen, runde untere Ecken, Titel linksbündig mit Akzentpunkt, freistehende Knöpfe Minimieren/Maximieren/Schließen mit Hover-Glaspille, gewölbte Glaskante mit Lichtbrechung, Mattglas-Körnung; prozeduraler Hintergrund mit Leuchtflecken; Verschieben per Titelleiste; Größe ändern an allen Kanten; Maximieren (Protokoll + Super+↑); Schließen (Super+Q); IPC (windows/outputs/layers/screenshot/pointer/quit) | `cargo test -p nocta-compositor` (10 Ende-zu-Ende-Tests, u. a. „transparentes Fenster zeigt das Fenster dahinter weichgezeichnet“ mit echtem Wayland-Client, Pixelprüfung und Zeiger-Injektion; Layer-Shell-Test mit echter Leiste; 16 Unit-Tests für Glas/Blur/Chrom/Hintergrund/Kanten); manuell: foot mit Nocta-Farbschema läuft (Screenshot in docs/) |
| Windows-Kompatibilität | PE32+-Loader ohne Wine: Relokationen, Importe, TLS-Callbacks, TEB/PEB über GS; 122 kernel32- (inkl. Dateisystem, Umgebung, Laufwerk C:, Threads, Synchronisation, Prozesse, Pipes) und ~81 msvcrt-Funktionen (inkl. fopen-Familie mit Textmodus); UCRT (ucrtbase/api-ms-win-crt-*/vcruntime140) mit MSVC-Startsequenz; C-Mathematik, scanf, ctype; mingw-Konsolenprogramme (msvcrt und UCRT) laufen | `cargo test -p nocta-pe` (20 Unit- + 14 Integrationstests mit echten EXEs) |
| Terminal/Shell | Entscheidung fish (D-013); Easteregg `limp bizzkit` | `tests/system/test_limp.sh` |
| System-Image | Debian 13 (trixie) per mmdebstrap, UEFI/GPT, systemd-boot; Benutzer `nocta` mit fish als Shell; `limp`, Compositor-Binärdatei und foot-Farbschema installiert; bootet in eine Textkonsole (noch keine grafische Sitzung, KI-IMG-003) | GitHub Actions `image.yml`: Build + QEMU-Boot-Test grün seit 36c23c2, Serienkonsole meldet `NOCTA-BOOT-OK kernel=6.12.117+deb13-amd64 fish=ok limp=ok compositor=ok`; Image als CI-Artefakt (≈ 380 MB komprimiert) |
| Shell (Dock, Leiste …) | Systemleiste `nocta-panel` (Rust, D-015): schwebende Glaspille mit aktivem Fenster (IPC), Uhrzeit, Datum; Compositor legt echtes Glas unter `nocta-*`-Layer. Dock `nocta-dock`: angeheftete + laufende Apps aus .desktop-Dateien, Icons (PNG/SVG, Ersatz-Icon), Klick startet App bzw. fokussiert/minimiert/holt zurück (IPC `activate_app`), Klicks auf Shell-Flächen ändern den Fensterfokus nicht. Launcher `nocta-launcher` (Super+Leertaste/IPC `launcher`): Suche über alle Apps, Tastatur und Maus, startet Apps; Compositor gibt exklusiven Layern den Tastaturfokus und danach zurück. Kontrollzentrum `nocta-control` (Klick aufs Datum): WLAN (nmcli), Lautstärke (wpctl), Helligkeit (Backlight/brightnessctl), Akku – nur vorhandene Backends. Mitteilungen: eigener Daemon `nocta-notifyd` (D-Bus, zbus) mit Toasts, Mitteilungszentrum `nocta-notifications` (Klick auf die Uhr) mit Verlauf, „Nicht stören“, „Alle löschen“ | `cargo test -p nocta-shell` (3 Tests: deutsche Uhr, transparenter Grund + Text, Titel überlappt Uhr nie); `chrome::panel`-Test; Screenshot docs/screenshots/2026-12-17-systemleiste.png |

## Nicht getestet / offen
- winit-Backend wurde nur kompiliert, nicht interaktiv getestet (keine grafische Sitzung in der
  Entwicklungsumgebung). Muss auf echter Hardware/VM geprüft werden.
- udev/DRM-Backend (`--backend drm`) ist implementiert; Nachweis läuft im QEMU-Boot-Test (virtio-gpu, Software-Rendering): Seitenwechsel gezählt (`presented`), foot als echter Client. Auf echter Hardware noch nicht getestet. Nach Anmeldung auf tty1 startet `nocta-session` den Compositor mit foot (Beenden: Super+Umschalt+E) – im CI noch nicht über logind nachgewiesen.

## Verlauf
### 2026-12-17
- Projektstart, Entscheidungen D-001 … D-013.
- nocta-design, nocta-pe (W1+W2), nocta-compositor (M1-Grundgerüst) implementiert und getestet.
- Design-Thread: Fenster als eine Glasscheibe ohne Trennlinie, Kapsel entfernt (freie Glyphen +
  Hover-Pille), gewölbte Glaskante (Brechung + Licht oben links, `glass::refract`, 2 neue Unit-Tests),
  Körnung als Token `window.grain`; Screenshot `docs/screenshots/2026-12-17-glaskante.png`.
- Design-Thread: Systemleiste `nocta-panel` + Compositor-Glas unter Shell-Flächen (D-015).
- Design-Thread: Dock `nocta-dock`, App-Verzeichnis (`desktop.rs`), Icons (`icons.rs`), IPC `activate_app` mit Ende-zu-Ende-Test; manuell geprüft: Dock-Klick minimiert aktives foot-Fenster (Screenshot docs/screenshots/2026-12-17-dock.png).
- Design-Thread: Launcher `nocta-launcher` mit Suche (5 Unit-Tests); manuell geprüft: Öffnen per IPC nimmt dem Fenster den Fokus, Schließen gibt ihn zurück (Screenshot docs/screenshots/2026-12-17-launcher.png).
- Design-Thread: Kontrollzentrum `nocta-control` (3 Unit-Tests: Parser wpctl/nmcli, sysfs Backlight/Akku, fehlende Backends = fehlende Regler); manuell mit Test-Doubles für wpctl/nmcli geprüft: Leisten-Klick öffnet, Regler-Klick setzt Lautstärke (0,46). Auf echter Hardware noch ungetestet.
- Design-Thread: Mitteilungen – `nocta-notifyd` + `nocta-notifications` (5 Unit-Tests); Ende-zu-Ende mit echtem `notify-send` in einer D-Bus-Session geprüft: Toast erscheint, Verlauf hat 2 Einträge, Klick auf die Uhr öffnet das Zentrum (Screenshot docs/screenshots/2026-12-17-mitteilungen.png).
- Design-Thread: Sperrbildschirm-Client `nocta-lock` (ext-session-lock-v1, PAM-Dienst `nocta-lock` über eigene FFI ohne bindgen, Prüfung im Hintergrund-Thread, Passwortpuffer wird überschrieben); 2 PAM-Tests (einer mit echtem Konto, `--ignored`), Render-Test (deckend, nur Punkte). Ende-zu-Ende im Headless-Compositor als Testkonto geprüft: falsches Passwort → bleibt gesperrt, „Falsches Passwort“; richtiges → `lock_state` locked=false, Client beendet (Screenshot docs/screenshots/2026-12-17-sperrbildschirm.png). Dafür neuer IPC-Testbefehl `key` (evdev-Code, läuft durch dieselben Filter wie echte Tasten).
