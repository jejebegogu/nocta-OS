# ROADMAP – Phasen und Meilensteine

Jeder Meilenstein ist erst „fertig“, wenn seine Abnahmekriterien nachweislich (Test, VM-Lauf)
erfüllt sind. Zeitangaben sind grobe Schätzungen, kein Termin (SPEC §7).

## M0 – Fundament (Dez 2026 bis Jan 2027)
- [x] Pflichtdokumentation angelegt
- [x] Grundsatzentscheidungen (DECISIONS.md D-001 … D-012)
- [x] Design-Tokens + Generator (Rust/QML)
- [x] CI auf GitHub Actions (Build + Tests; Workflows „CI“ und „Image“)
**Abnahme:** `cargo test --workspace` grün, Doku vollständig.

## M1 – Compositor-Kern (bis ca. Q2 2027)
- [x] Smithay-Grundgerüst, xdg-shell, headless-Backend mit Pixman
- [x] Automatisierter Test: echter Wayland-Client verbindet sich, Fenster wird gerendert
- [x] winit-Backend (kompiliert, interaktiver Test steht aus)
- [~] udev/DRM-Backend (echte Hardware): `--backend drm` mit libseat, GBM/EGL/GLES, DrmCompositor, libinput, VT-Wechsel; Nachweis im QEMU-Boot-Test mit virtio-gpu (drm=ok, drmwin=ok). Offen: Hotplug, mehrere GPUs, Client-Cursor
- [ ] Eingabe: Tastatur (xkb), Maus, Touchpad (libinput), Fokus
- [~] Touchscreen, automatische Drehung, Stift, Bildschirmtastatur (D-101; auf echter Hardware ungeprüft, KI-INPUT-003)
- [x] Platzierung, Fokus, Verschieben, Maximieren
- [x] Größe ändern (Kanten/Ecken, xdg resize_request)
- [x] Snapping an Bildschirmhälften (Super+Pfeile, Ziehen an den Rand)
- [x] Fensterwechsel mit Alt+Tab (D-047)
- [~] Offene Apps als Dia-Karussell für den Finger (D-231; auf echter Hardware ungeprüft, KI-INPUT-010)
- [x] Server-Side-Decorations (Titelleiste + Rahmen)
- [x] Fenster-Knöpfe (Maximieren, Schließen), Titeltext
- [~] Multi-Monitor: Anordnung, Modi (D-035), Zoom je Bildschirm (D-132), Maus und Anordnung nach echter Größe (D-215), An- und Abstecken (D-046, auf echter Hardware ungeprüft)
- [x] Xwayland (Fenster, Fokus, Vollbild, Zwischenablage; Lücken: KI-X11-001)
**Abnahme:** Firefox, foot und eine Qt-App laufen in QEMU mit virtio-gpu stabil.

## M2 – Effekte und Performance (Q2 bis Q3 2027)
- [x] Weicher Schatten, abgerundete Titelleiste (CPU-gerastert, rendererunabhängig)
- [ ] Inhalt abrunden, Blur, Animationen (GLES)
Abgerundete Ecken, Schatten, Dual-Kawase-Blur, Animationen, Damage-Tracking, Frame-Pacing,
Messung: < 1 ms Compositor-Zeit pro Frame bei 1080p ohne Blur, Ziel 60/120 Hz.

## M3 – Shell (Q3 2027 bis Q1 2028)
- [x] Compositor-Seite: wlr-layer-shell mit exklusiven Zonen
- [x] Systemleiste, Dock, Launcher, Kontrollzentrum, Mitteilungen (Rust, D-015); Startmenü auf Super (D-131)
- [x] Dock und Leiste frei einstellbar, auch je Bildschirm und direkt am Dock (D-104, D-119; auf echter Hardware offen, KI-SHELL-008)
- [x] Bildschirme umschalten mit Super+P (D-112; auf echter Hardware offen, KI-COMP-023)
- [x] Insel mit Medien, Timern, Rechner, Wetter, Terminen und Desktop-Widgets (D-090 bis D-092; echte Geräte und Dienste offen, KI-SHELL-006)
- [x] Sperrbildschirm `nocta-lock` (ext-session-lock-v1 + PAM), Anmeldung `nocta-greeter` (greetd)
Systemleiste, Dock, Launcher mit globaler Suche, Kontrollzentrum, Benachrichtigungszentrum,
Sperrbildschirm, Anmeldeoberfläche (greetd-Backend).

## M4 – System-Apps (2028)
- [~] fish als Standard-Shell mit Nocta-Farbschema und Prompt (D-013): fish ist Login-Shell im Image (QEMU-Boot-Test prüft es), Terminal-Farbschema (foot) sowie fish-Syntaxfarben und Prompt im Nocta-Schema liegen bei (`/etc/fish/conf.d/nocta.fish`, im QEMU-Boot-Test geprüft)
- [~] Nocta-Terminal mit Token-Farbschema (`nocta-terminal`, Tabs, Auswahl, Maus; im Dock erst nach `terminal=ok` im Boot-Test, KI-TERM-001)
- [~] Grafischer Boot-Manager `nocta-boot` mit Einstellungsseite (D-110); echte Hardware und Maus offen (KI-IMG-006)
- [~] Update-Manager: Store-Seite „Updates“ + Hintergrundsuche `nocta-update-check` (KI-UPD-001); Btrfs-Snapshot vor Updates offen
Einstellungen → Terminal → Dateimanager → App-Center (PackageKit/APT) →
Update-Manager (+ Btrfs-Snapshot) → Task-Manager → Systemwiederherstellung.
- [~] Systemwiederherstellung: Einstellungsseite + Punkt vor Updates (KI-REC-001), Zurücksetzen in der VM nachgewiesen

## M5 – Image, Installer, Alpha (parallel ab 2027, Alpha Ende 2027)
mmdebstrap-Image, QEMU-Tests in CI, Live-ISO, Installationsassistent, erste Alpha.
- [~] Installationsassistent: Backend `nocta-install` + Oberfläche `nocta-installer` (D-026); Backend in der VM nachgewiesen, Live-Modus (D-027) in der VM nachgewiesen; offen: Durchklicken der Oberfläche in der VM (KI-INST-001)

## W – Windows-Kompatibilität `nocta-pe` (fortlaufend, Forschungstrack)
- [x] W1: PE32+-Parser (Header, Sektionen, Importe, Relokationen)
- [x] W2: Loader + minimale kernel32/msvcrt → einfache Konsolen-EXE (mingw) läuft
- [~] W3: TEB/PEB über GS ✓, TLS-Callbacks ✓, MSVC-CRT-Start (ucrtbase/vcruntime) ✓; Mathe ✓, scanf ✓; echte MSVC-Programme (Node, Python, Cppcheck) ✓ 2026-12-24; offen: Locale (KI-PE-008)
- [x] W4: Dateisystem-API, Umgebungsvariablen, C-Dateiströme, Threads, Synchronisation, Prozesse + Pipes (Grenzen: KI-PE-006/007)
- [x] W5: SEH/Unwinding (`.pdata`), mingw-g++- und MSVC-C++-Exceptions (FH3, FH4) (offen: longjmp-Unwind, siehe KI-PE-001)
- [x] W6: `user32`/`gdi32` → Wayland-Fenster, Nachrichtenschleife (2026-12-17, `tests/pe/gui.c`; W6b Steuerelemente + MessageBox: `tests/pe/controls.c`; W6c Ressourcen + Dialogvorlagen: `tests/pe/dialog.c`; W6d Menüs + Tastenkürzel: `tests/pe/menu.c`; W6e Listen- und Kombinationsfelder: `tests/pe/lists.c`; W6f Bildlaufleisten: `tests/pe/scroll.c`; comctl32 offen → KI-PE-009)
- [x] W7: Registry ✓ (D-028, `tests/pe/registry.c`), NSIS still ✓ (Installation + Deinstallation), NSIS-Oberfläche klassisch ✓ (Fortschrittsbalken, ListView, Klick-Test), Verknüpfungen ✓ (IShellLink → Einträge im Nocta-Starter), EXE-Symbole im Starter ✓, Komponentenseite ✓ (TreeView + Bildlisten, Klick-/Tastatur-Test), Inno Setup ✓ 2026-12-19 (Installation, ISCC-Kompilieren, gebautes Setup, Deinstallation – in der Wegwerf-Umgebung), Desktop-Integration ✓ (binfmt_misc in der VM nachgewiesen, .desktop)
- [~] W8: WinGet-Manifeste im App-Center – Backend `nocta-winget` ✓ 2026-12-19 (Suche, Installation, Inno Setup 6.7.3 echt installiert); MSI-Pakete und Deinstallation ✓ 2026-12-24; Liste geprüfter Programme ohne WinGet (D-189) ✓ 2026-12-27; offen: Updates (KI-WG-001)
- [x] W9: 32-Bit-Programme (D-030): ~~Stufe 1 Konsole (Loader, Übergänge, Verteiler, C-Laufzeit)~~ ✅ 2026-12-18, ~~Stufe 2 Fenster/Dialoge (32-Bit-Strukturen)~~ ✅ 2026-12-18 (comctl32-Nachrichten mit Strukturen → Stufe 4), ~~Stufe 3 SEH/Threads~~ ✅ 2026-12-18, ~~Stufe 4 echte 32-Bit-Installer (NSIS x86, Inno Setup)~~ ✅ 2026-12-19 (beide 32 Bit; seitdem läuft jede neue Testdatei auf 64 und 32 Bit)
- [~] W10: Browser-Unterbau (Electron/Chromium): mehrere Prozesse, HTTPS, Menüs, Zeichnen in Software, Claude lässt sich installieren und startet, Seitenprozesse eingesperrt, Steam und ChatGPT bis zum Anmeldefenster ✓ 2026-12-24; offen: Grafikkarte, beide nach der Anmeldung (KI-PE-062, KI-PE-071, KI-PE-074)
**Erfolgsmessung:** nur über real getestete EXEs in COMPATIBILITY.md.
