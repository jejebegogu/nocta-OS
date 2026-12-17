# PROGRESS – Tatsächlicher Entwicklungsstand

Nur Nachgewiesenes. Letzte Aktualisierung: 2026-12-17.

## Überblick
| Bereich | Stand | Nachweis |
|---|---|---|
| Dokumentation | Alle Pflichtdateien angelegt | dieses Repo |
| Design-System | Tokens + Regeln; Validierung (WCAG-Kontrast, 4-px-Raster, Bewegung); QML-Singleton generiert | `cargo test -p nocta-design` (6 Tests) |
| Compositor | Läuft headless (Pixman) und als winit-Fenster; xdg-shell, xdg-decoration (Server-Side), wlr-layer-shell (exklusive Zonen werden bei Platzierung/Maximieren beachtet), wl_shm, wl_seat, data-device, Popups; Platzierung zentriert/kaskadiert; Fokus; Fenster-Chrom aus Tokens (Titelleiste mit runden oberen Ecken, Titeltext in Inter, Knöpfe Maximieren/Schließen mit Hover-Symbol, weicher Schatten, Kontur); Verschieben per Titelleiste; Größe ändern an allen Kanten; Maximieren (Protokoll + Super+↑); Schließen (Super+Q); IPC (windows/outputs/layers/screenshot/pointer/quit) | `cargo test -p nocta-compositor` (9 Ende-zu-Ende-Tests mit echtem Wayland-Client, Pixelprüfung und Zeiger-Injektion; Layer-Shell-Test mit echter Leiste; 7 Unit-Tests für Chrom/Kanten); manuell: foot läuft (Screenshot in docs/) |
| Windows-Kompatibilität | PE32+-Loader ohne Wine: Relokationen, Importe, TLS-Callbacks, TEB/PEB über GS; 47 kernel32- und ~57 msvcrt-Funktionen; mingw-Konsolenprogramme laufen | `cargo test -p nocta-pe` (11 Unit- + 6 Integrationstests mit echten EXEs) |
| Terminal/Shell | Entscheidung fish (D-013); Easteregg `limp bizzkit` | `tests/system/test_limp.sh` |
| System-Image | noch nicht begonnen | – |
| Shell (Dock, Leiste …) | noch nicht begonnen (nur Design-Modul) | – |

## Nicht getestet / offen
- winit-Backend wurde nur kompiliert, nicht interaktiv getestet (keine grafische Sitzung in der
  Entwicklungsumgebung). Muss auf echter Hardware/VM geprüft werden.
- udev/DRM-Backend fehlt → Compositor läuft noch nicht ohne bestehende Sitzung.

## Verlauf
### 2026-12-17
- Projektstart, Entscheidungen D-001 … D-013.
- nocta-design, nocta-pe (W1+W2), nocta-compositor (M1-Grundgerüst) implementiert und getestet.
