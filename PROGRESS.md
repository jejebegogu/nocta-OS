# PROGRESS – Tatsächlicher Entwicklungsstand

Nur Nachgewiesenes. Letzte Aktualisierung: 2027-01-01.

## Überblick
| Bereich | Stand | Nachweis |
|---|---|---|
| Dokumentation | Alle Pflichtdateien angelegt | dieses Repo |
| Design-System | Tokens + Regeln; Validierung (WCAG-Kontrast, 4-px-Raster, Bewegung); QML-Singleton generiert | `cargo test -p nocta-design` (6 Tests) |
| Compositor | Läuft headless (Pixman) und als winit-Fenster; xdg-shell, xdg-decoration (Server-Side), wlr-layer-shell (exklusive Zonen werden bei Platzierung/Maximieren beachtet), wl_shm, wl_seat, data-device, Popups; Platzierung zentriert/kaskadiert; Fokus; Liquid Glass nach Glasshaus-Vorlage: echtes Glas über das ganze Fenster (Szene dahinter wird offscreen gezeichnet, weichgezeichnet und gesättigt – bisher nur Software-Pfad), Rim-Lichtkante, Glaskörper, drei Schattenebenen, runde untere Ecken, Titel linksbündig mit Akzentpunkt, freistehende Knöpfe Minimieren/Maximieren/Schließen mit Hover-Glaspille, gewölbte Glaskante mit Lichtbrechung, Mattglas-Körnung; prozeduraler Hintergrund mit Leuchtflecken; Verschieben per Titelleiste; Größe ändern an allen Kanten; Maximieren (Protokoll + Super+↑); Schließen (Super+Q); IPC (windows/outputs/layers/screenshot/pointer/quit) | `cargo test -p nocta-compositor` (10 Ende-zu-Ende-Tests, u. a. „transparentes Fenster zeigt das Fenster dahinter weichgezeichnet“ mit echtem Wayland-Client, Pixelprüfung und Zeiger-Injektion; Layer-Shell-Test mit echter Leiste; 16 Unit-Tests für Glas/Blur/Chrom/Hintergrund/Kanten); manuell: foot mit Nocta-Farbschema läuft (Screenshot in docs/) |
| Windows-Kompatibilität | PE32+-Loader ohne Wine: Relokationen, Importe, TLS-Callbacks, TEB/PEB über GS; 122 kernel32- (inkl. Dateisystem, Umgebung, Laufwerk C:, Threads, Synchronisation, Prozesse, Pipes) und ~81 msvcrt-Funktionen (inkl. fopen-Familie mit Textmodus); UCRT (ucrtbase/api-ms-win-crt-*/vcruntime140) mit MSVC-Startsequenz; C-Mathematik, scanf, ctype; strukturierte Ausnahmen (SEH: Hardware-Fehler, RaiseException, __try/__except/__finally, Vektor-Handler) sowie C++-Ausnahmen (mingw g++ und MSVC-ABI über `__CxxFrameHandler3`); mingw-Konsolenprogramme (msvcrt und UCRT, C und C++) laufen; Windows-Fensterprogramme (user32/gdi32) öffnen echte Nocta-Fenster, zeichnen, reagieren auf Maus/Tastatur, nutzen Knöpfe, Kontrollkästchen, Optionsfelder, Textfelder, MessageBox, Zeichenkettenressourcen und Dialoge aus .rc-Vorlagen (noch ohne Menüs/Listen, KI-PE-009) | `cargo test -p nocta-pe` (43 Unit- + 30 Integrationstests mit echten EXEs, davon eine 32-Bit-EXE, davon mehrere im headless-Compositor inkl. NSIS-Installer mit Oberfläche) |
| Terminal/Shell | Entscheidung fish (D-013); Easteregg `limp bizzkit` | `tests/system/test_limp.sh` |
| System-Image | Debian 13 (trixie) per mmdebstrap, UEFI/GPT, systemd-boot; Benutzer `nocta` mit fish; Anmeldung über greetd + nocta-greeter auf VT 7 (D-019), grafische Sitzung nocta-session (Compositor auf DRM/KMS, Leiste, Dock, Starter, Kontrollzentrum, Mitteilungen), Sperrbildschirm nocta-lock (PAM), Einstellungen (Qt/QML) | GitHub Actions `image.yml` (Lauf 34f667d): Build + QEMU-Boot mit virtio-gpu, alle Prüfungen grün: `fish fishtheme limp compositor greeter drm drmwin panel dock launcher control notify settings lock` plus 4 Bildschirmfotos über eine Transferplatte mit SHA-256-Prüfung (Anmeldung, Desktop, Sperrbildschirm, Einstellungen). Qt rendert dort über Mesa llvmpipe (Desktop-GL 4.5, Software) |
| Shell (Dock, Leiste …) | Systemleiste `nocta-panel` (Rust, D-015): schwebende Glaspille mit aktivem Fenster (IPC), Uhrzeit, Datum; Compositor legt echtes Glas unter `nocta-*`-Layer. Dock `nocta-dock`: angeheftete + laufende Apps aus .desktop-Dateien, Icons (PNG/SVG, Ersatz-Icon), Klick startet App bzw. fokussiert/minimiert/holt zurück (IPC `activate_app`), Klicks auf Shell-Flächen ändern den Fensterfokus nicht. Launcher `nocta-launcher` (Super+Leertaste/IPC `launcher`): Suche über alle Apps, Tastatur und Maus, startet Apps; Compositor gibt exklusiven Layern den Tastaturfokus und danach zurück. Kontrollzentrum `nocta-control` (Klick aufs Datum): WLAN (nmcli), Lautstärke (wpctl), Helligkeit (Backlight/logind (D-147)), Akku – nur vorhandene Backends. Mitteilungen: eigener Daemon `nocta-notifyd` (D-Bus, zbus) mit Toasts, Mitteilungszentrum `nocta-notifications` (Klick auf die Uhr) mit Verlauf, „Nicht stören“, „Alle löschen“ | `cargo test -p nocta-shell` (3 Tests: deutsche Uhr, transparenter Grund + Text, Titel überlappt Uhr nie); `chrome::panel`-Test; Screenshot docs/screenshots/2026-12-17-systemleiste.png |

## Nicht getestet / offen
- winit-Backend wurde nur kompiliert, nicht interaktiv getestet (keine grafische Sitzung in der
  Entwicklungsumgebung). Muss auf echter Hardware/VM geprüft werden.
- udev/DRM-Backend (`--backend drm`) ist implementiert; Nachweis läuft im QEMU-Boot-Test (virtio-gpu, Software-Rendering): Seitenwechsel gezählt (`presented`), foot als echter Client. Auf echter Hardware noch nicht getestet. Nach Anmeldung auf tty1 startet `nocta-session` den Compositor mit foot (Beenden: Super+Umschalt+E) – im CI noch nicht über logind nachgewiesen.

## Verlauf
### 2027-01-02 · Penumbra als eigenes App-Update (D-260)
- Paket `nocta-notes` mit eigenem Lauf (`penumbra.yml`), ohne Abbild und Boot-Test. Im App-Center hat jede App einen Knopf „Aktualisieren“.
- Nachweis: Umstieg mit nachgebauten Paketen über `apt upgrade`, `nala upgrade` (mit `full_upgrade`) und PackageKit; Dateiübergabe mit dem
  echten `nocta-desktop` 0.207; Veröffentlichen gegen ein nachgestelltes Release, auch zwei Läufe gleichzeitig und mit liegen gebliebener
  Sperre; `staleListIsRefreshedOnce`; App-Center im headless-Compositor bedient. Auf dem Laptop steht es aus.
- Der Start auf nacktem Debian fand einen Absturz aller Qt-Apps, sobald Sprache und `/etc/default/locale` fehlen. Behoben in `i18n.h`.

### 2027-01-02 · Penumbra: Zettel und Bilder ragen über den Seitenrand (D-174)
- Frage vom Laptop: Ein eingefügtes Bild am Rand war am Blatt abgeschnitten, nur der Auswahlrahmen ragte hinaus. Gezeichnet wurde bisher
  nur innerhalb der Seite. Jetzt gibt es dafür eigene durchsichtige Kacheln über den Seiten.
- Der überstehende Teil lässt sich antippen, ziehen, beschreiben und radieren; Glas und Pipette sehen ihn.
- Nachweis: Test `hangsOverTheEdge`, dazu in der laufenden App in 1920×1200 mit Bild rechts, gedrehtem Bild links und Haftnotiz über zwei
  Seiten, auch beim Zoomen.

### 2027-01-01 · Leiste: CPU, RAM und GPU fehlten, wenn eine App schwieg
- Alle Messwerte kamen aus einem Faden. Fragte er einen Player, der nie antwortet, blieb er für immer stehen: zbus füllt den
  Eigenschafts-Cache ohne Frist. Danach fehlte alles, was neu auf die Leiste kam, auf jedem Bildschirm.
- Jede Quelle hat jetzt einen eigenen Faden, Player und Statussymbole werden ohne diesen Cache gefragt, und `wpctl`, `pw-dump`
  und `nmcli` haben eine Frist. Die Leiste fragt auch nicht mehr nebenbei alle Tonströme und Bluetooth ab.
- Nachweis: `a_silent_player_does_not_block` (hing vorher), `a_silent_tool_is_given_up_on`, Bilder vorher und nachher mit einem
  hängenden `wpctl`. Die Spuren vom Haupt-PC passen dazu, beweisen den stummen Player aber nicht.

### 2027-01-01 · CPU-Temperatur in der Leiste (D-254)
- Eigener Baustein neben „CPU und RAM“, gelb ab 85 °C, rot ab 95 °C, entfernbar und verschiebbar wie alle anderen.
- Nachweis: `processor_temperature_comes_from_the_processor`, `hot_processor_changes_color`, `config_roundtrip_place_and_defaults`;
  die Leiste im headless-Compositor mit nachgestellten Fühlern angesehen. Echte Fühler (Ryzen, Framework 12) stehen aus.

### 2027-01-01 · Akkuwarnung bei 25 % und 10 % (D-253)
- Gelb ab 25 %, rot ab 10 %, je eine Meldung, einzeln abschaltbar. Nachweis: `each_threshold_warns_once_and_can_be_turned_off`,
  `battery_colors_follow_the_limits`; Meldungen und Schalter mit nachgestelltem Akku im Compositor angesehen.

### 2027-01-01 · Penumbra: leichter zoomen, bis zu sechs Notizbücher (D-174)
- Meldung vom Laptop: Zoomen ruckelt manchmal mit zwei Notizbüchern. Nachgestellt mit zwei Bögen als PNG: Die Werkzeugleiste malte ihr Glas
  bei jedem Bild neu und hielt dabei die Oberfläche an, und beim Herauszoomen entstanden Kacheln in der alten, zu feinen Auflösung.
- Nachweis: Glas malen 2,2 statt jetzt 0,7 ms und höchstens 20-mal je Sekunde, unnötige Kacheln 41 statt jetzt 0 je Geste, Warten auf den
  Abgleich im Mittel 13,5 statt jetzt 8 ms (Software-OpenGL). Test `zoomStaysLight`. Auf dem Laptop ungemessen.
- Bis zu sechs Notizbücher in einem Fenster, als Kacheln oder mit Reitern hintereinander; geprüft mit vier in 1920×1200 und dreien in
  1200×1920. Dasselbe Notizbuch in einem zweiten Penumbra wird abgelehnt (Test `oneWindowPerNotebook`).

### 2027-01-01 · Penumbra: `<…=>` rechnet auch Kästchen an Kästchen (D-175)
- Meldung vom Laptop mit Bild: `<68-19=>` auf einem Charakterbogen (eingefügtes PNG) tat nichts, `68-19=` schon. Nachgestellt: Stand
  rechts daneben Tinte, etwa im Nachbarkästchen, brach das Lesen ohne Meldung ab. Die Regel schützt ein Ergebnis, das neben das = soll; bei
  `<…=>` ersetzt es die Rechnung und braucht den Platz nicht. Am Laptop stand dort eine 0 (vom Nutzer bestätigt).
- Das `<` darf jetzt auch als letzter Strich kommen.
- Nachweis: Test `replacesBesideInk`; die Striche aus dem Bild nachgezogen, in sechs Größen und auf einem PNG richtig gelesen.

### 2027-01-01 · Penumbra lastet keinen Kern mehr aus
- Meldung vom Framework Laptop 12 (0.190): `nocta-notes` dauerhaft bei 8,3 % von 12 Threads, also einem ganzen Kern. Ursache: Der
  Timer, der das Schreibgeräusch bei stillstehendem Stift beenden soll, hatte keine Zeit gesetzt und lief ab dem ersten Strich
  endlos. Jetzt läuft er einmal nach 60 ms und beendet das Geräusch wirklich.
- Nachweis: Test `restsAfterWriting` (vorher 585 491 Timer in 0,5 s), Rechenzeit der laufenden App vorher 100 %, jetzt 0 %, auch mit
  zwei Notizbüchern nebeneinander und mit still aufliegendem Stift. Gemessen mit Qt 6.4, am Laptop noch unbestätigt.

### 2027-01-01 · Bildschirmtastatur in der Größe ziehbar (D-238)
- Ecken und Griff oben an der Tastatur ändern Breite, Höhe und Platz, quer und hochkant getrennt gemerkt; doppelt antippen stellt zurück.
- Nachweis: `keyboard_can_be_resized_and_reset` (Finger und Maus gegen den headless Compositor), Rechentests in `osk.rs`, Bilder in
  1200×1920 und 1920×1200. Am Laptop noch ungesehen.

### 2027-01-01 · Einstellungen lasten den Prozessor nicht mehr aus (D-237)
- Meldung vom Framework Laptop 12: 100 % Last, Einstellungen gehen nicht auf, 14 Fenster offen. Ursache: Endlosschleife im
  Zeiger-Raster unter „Aussehen“, mit Qt 6.8.2 nachgestellt (10 s Laufzeit: 9,9 s Rechenzeit, jetzt 0,5 s und danach Ruhe).
- Einstellungen öffnen nur noch ein Fenster, der Zustand kommt im Hintergrund, der Fehlerbericht nennt Takt und Hitze.
- Nachweis: 16 Seiten einzeln mit Qt 6.8.2 im headless Compositor gemessen; vier gleichzeitige Starts ergeben ein Fenster, auch nach
  Absturz und bei hängendem erstem Fenster; Tests in `heat.rs`. Am Laptop noch unbestätigt.

### 2027-01-01 · Battlemap für D&D (D-236)
- Neue App `nocta-battlemap`: DM-Fenster und Party-Fenster, Inventar mit Ordnern und Gruppen, Raster und Bewegung in ft, Nebel in Ebenen,
  Wände, Türen und Räume mit Licht, Zauberflächen, Status-Ringe, HP, Initiative, Notizen, Laserpointer, GIMP-Import, `.battlemap`-Dateien.
- Nachweis: `battlemap-test` (14 Tests, GIMP-Dateien mit echtem GIMP 2.10 erzeugt); mit Qt 6.4 und 6.8 unter Xvfb mit Maus und Tastatur durchgeklickt,
  Party-Fenster auf einem nachgestellten zweiten Bildschirm. Große Map (6000×4000, 72 Tokens): Pinselstrich unter 1 ms, Schaden 13 ms.
  Am Fernseher und am Laptop noch ungesehen (KI-BATTLE-001).

### 2027-01-01 · Apps öffnen so, wie sie zuletzt waren (D-239)
- Größe, Platz, maximiert und eingerastet werden je App gemerkt, auch über einen Neustart.
- Nachweis: `apps_open_the_way_they_were_left`, `x11_apps_open_the_way_they_were_left` (xterm); echtes Penumbra (Qt 6.4) headless:
  maximiert geschlossen, wieder geöffnet, vom ersten Bild an maximiert; zurückgeholt wieder 1180×800. Am Gerät noch ungesehen.

### 2027-01-01 · Nala übersieht keine Nocta-Updates mehr (D-242)
- Meldung des Nutzers: Das App-Center bot Nocta 0.190 an, `sudo nala upgrade` meldete „All packages are up to date“.
- Ursache: Das Update brachte ein neues Paket mit (power-profiles-daemon). Ab Werk lässt nala solche Updates stumm aus.
- Nachgestellt mit nala 0.16.0 und zwei Testpaketen: vorher dieselbe Meldung, mit der Änderung wird beides installiert. Wer den
  Schalter zurückstellt, behält das. Am Laptop noch ungesehen.

### 2026-12-31 · Strom sparen am Laptop (D-235)
- Energiemodus (power-profiles-daemon), unter 20 % Akku von selbst „Sparsam“; Bereitschaft nach 15 Minuten ohne Eingabe im Akkubetrieb; zugeklappt und
  noch wach: Bereitschaft wird nachgeholt. Einstellungen → Energie zeigt Watt, Restzeit und Akkuzustand.
- Nachweis: `an_unused_laptop_goes_to_sleep_on_battery`, `an_unused_laptop_stays_awake_with_charger_or_sound`,
  `a_closed_laptop_goes_to_sleep_even_if_logind_missed_it` mit nachgestelltem Akku und systemctl; Umschalten von Hand gegen den echten Dienst.
  Am Gerät noch ungemessen (KI-POWER-002).

### 2026-12-30 · Zoom unter 100 % ist zurück und klar (D-233)
- Meldung vom Haupt-PC: Auf dem zweiten Bildschirm ist alles zu groß, auch Browser-Tabs, und der Zoom ging nur noch größer.
- 50 bis 90 % sind wieder wählbar. Apps zeichnen dafür doppelt so fein, das Bild wird genau halbiert. Die Einstellungen
  zeigen, welcher Wert dem Hauptbildschirm entspricht. Eine verkleinerte Leiste wird einmalig wieder zum Zoom.
- Nachweis: `small_zoom_is_drawn_twice_as_large`, `size_of_bar_and_dock_becomes_the_zoom_again`,
  `window_gets_the_zoom_of_its_screen_and_stays_there`; Chromium, Einstellungen, Leiste, Dock und Startmenü bei 75 %
  mit GPU-Zeichenweg (Software-Treiber) verglichen. Am Haupt-PC noch ungesehen.

### 2026-12-31 · Bewegung hinter Fenstern lastet die Grafik nicht mehr aus (D-234)
- Meldung vom Framework Laptop 12: heiß, ruckelt, 95 % GPU mit Penumbra vorn und mehreren Apps dahinter.
- Das Glas eines Fensters entsteht höchstens zehnmal je Sekunde neu, wenn sich dahinter nur Inhalt bewegt; ganz verdeckte
  Fenster zeichnen nur noch in diesem Takt.
- Nachweis: `gles_motion_behind_glass_is_cheap_and_still_arrives` (Software-Treiber). Ob die Last am Laptop dadurch sinkt,
  ist noch ungemessen, ebenso, welche App sie ausgelöst hat.

### 2026-12-29 · Einstellungen: Seite „Aussehen“ (D-232)
- Hintergrund, Farben & Glas, Mauszeiger und Animationen liegen als Reiter auf einer Seite. Die Suche nennt Seite und Reiter, und die
  Seitenleiste scrollt nach einem Sprung zum gewählten Eintrag.
- Nachweis: headless auf Deutsch und Englisch durchgeklickt (alle Reiter, Knopf bei „Eingabe & Geräte“, Suche nach „grain“, „glove“,
  „appearance“, „wallpaper“), dazu `--page` mit alten und neuen Namen. Auf echter Hardware nicht gesehen.

### 2026-12-29 · Discord und andere Electron-Apps mehrmals minimieren (D-229)
- Nach dem ersten Minimieren und Zurückholen nahmen Electron-Apps unter Wayland keine Klicks mehr an, also auch keine auf ihre
  Fensterknöpfe. Behoben im Compositor für alle Programme.
- Nachweis: `minimizing_and_restoring_tells_the_app`, `snapped_windows_switch_and_minimize_as_a_group`; Electron 45 mit eigener
  Titelleiste headless unter Wayland und Xwayland: dreimal minimieren und über das Dock zurück, maximieren, maximiert minimieren,
  schließen. Mit dem echten Discord am PC ungesehen.

### 2026-12-29 · Festplatte bei der Installation verschlüsseln (D-222)
- Schalter „Festplatte verschlüsseln“ auf der Kontoseite des Installers, ganze Platte oder neben Windows. Beim Start fragt Nocta
  nach dem Festplatten-Passwort, mit der gewählten Tastaturbelegung. Im Live-System gilt die gewählte Tastatur jetzt sofort.
- Nachweis: Tests in `nocta-install`; Oberfläche headless angesehen; in einer VM mit Ubuntu-Unterbau verschlüsselt installiert,
  davon gestartet, falsches und richtiges Passwort über Tasten eingegeben (y, z, - und ? auf deutscher Belegung). Der Boot-Test
  des Abbilds installiert den Laptop-Fall verschlüsselt (`freeluks`, `freeboot`). Auf echter Hardware nicht geprüft.

### 2026-12-29 · Jeder Mauszeiger einzeln wählbar (D-230)
- Einstellungen → Aussehen → Mauszeiger → „Einzelne Zeiger“: für jede der 14 Rollen ein beliebiges Bild aus Nocta, Themes oder
  Windows-Zeigerpaketen (ZIP, CUR, ANI, alle Fassungen), auch animiert und quer gemischt. Zurücksetzen einzeln und gesamt.
- Nachweis: Unit- und Headless-Tests des Compositors; mit einem echten Paket (12 Fassungen zu 21 Zeigern) headless durchgeklickt:
  eingefügt, Hand als Link und Text, animierter Wartezeiger, Paket entfernt. Auf echter Hardware nicht geprüft.

### 2026-12-29 · Nala im Terminal (D-221)
- `nala` gehört ab Werk dazu, neben `apt`. Installierte Systeme bekommen es mit dem nächsten Nocta-Update.
- Geprüft mit nala 0.16.0 unter Ubuntu 24.04: Installieren, Rückgängig machen, und die apt-Haken laufen einmal davor und danach (daran hängt snapper).
  Der Boot-Test prüft `nala=ok`. Am Haupt-PC noch ungesehen.

### 2026-12-29 · Penumbra als Android-App (D-228)
- Wunsch des Nutzers: Penumbra als APK für Tablet und Handy mit S Pen. Gleicher Quelltext wie am Laptop, eigene Teile nur
  für Stift, Ränder, Dateiauswahl, PDF und Schreibgeräusch. Auf schmalen Bildschirmen rückt die Kopfzeile zusammen.
- Die eine Taste am S Pen: antippen öffnet das Waffenrad, halten radiert.
- Nachweis: `tests/android/probe.py` im Emulator (Android 15) mit nachgemachtem Stift: Schreiben mit Druck, Handballen
  verschiebt das Blatt nicht, Radierer, Waffenrad, Speichern, PDF hinaus und herein; `notes-test` am Rechner.
  Echter S Pen, Ton, Zwei-Finger-Zoom und HEIC-Fotos ungeprüft (KI-NOTES-003).

### 2026-12-29 · Gleich hohe Bildschirme und scharfer Zoom (D-215)
- Meldung des Nutzers: Ein Bildschirm wirkt höher, obwohl beide gleich hoch sind, und der Zoom macht alles unscharf.
- Die Maus wechselt auf derselben echten Höhe den Bildschirm und läuft nicht mehr ins Leere. Die Einstellungen zeichnen
  die Bildschirme in echter Größe. Umstellbar unter Anzeige → „Maus zwischen Bildschirmen“.
- Leiste und Dock lassen sich je Bildschirm kleiner stellen und bleiben scharf. Zoom unter 100 % entfällt; ein
  gespeicherter Wert wird zur Größe von Leiste und Dock.
- Nachweis: Unit-Tests in `crossing.rs`, `display.rs` und `sheet.rs`, `dock_can_be_smaller_on_one_screen`,
  `window_gets_the_zoom_of_its_screen_and_stays_there`; headless mit 3440×1440 und 1920×1080 bei 75 und 125 %
  angesehen und bedient. Auf echter Hardware nicht geprüft.

### 2026-12-29 · Einheitlichkeit: Zeichen in allen Shell-Menüs (Design-Thread)
- Dock-, Desktop-, Datei-, Widget- und Leistenmenü zeigen Zeichen vor den Einträgen (neue Glyphen
  in pages.rs: Pin, Stift, Zahnrad, Öffnen, Bild, Schere, Papierkorb, Info, Ordner+, Einfügen,
  Auge). Dock-Menü heißt „Dock einstellen …“ wie „Leiste/Widgets einstellen …“. Dialoge in
  Aufgaben und Dateiauswahl mit Radius lg wie die anderen Dialoge. Headless angesehen.
### 2026-12-29 · Einheitlichkeit, erster Schritt (Design-Thread)
- Energie überall gleich: Sperren, Standby, Neu starten, Ausschalten mit denselben Zeichen in
  Leistenmenü, Kontrollzentrum (Zeichen über dem Wort), Startmenü und Sperrbildschirm; dieselben
  Wörter in Energie-Einstellungen und Systemklängen (vorher Neustart/Aus/Bereitschaft/Ruhemodus).
  Shell-Menüs können Zeichen vor Einträgen zeigen (menu::Row::with_glyph).
- Knöpfe mit Text sind überall Pillen mit 34 px Höhe (Einstellungen, Installer, Aufgaben waren
  eckig oder 30–36 px), DESIGN.md angepasst. Headless geprüft (Leiste, Kontrollzentrum,
  Startmenü, Einstellungen, Aufgaben); Sperrbildschirm nicht angesehen.
### 2026-12-29 · Fenstervorschau: durchsichtige Apps lesbar (D-188)
- Bei Terminal und Einstellungen schien in der Vorschau alles Dahinterliegende durch. Hinter jedem Bild liegt jetzt ein
  dunkler Grund mit 90 % Deckkraft; deckende Fenster sehen aus wie vorher.
- Nachweis: `window_preview_shows_activates_and_closes_windows` (durchsichtiges Fenster, Farbe geprüft), Bilder vorher und
  nachher auch mit minimiertem Fenster (headless-gles). Auf dem echten PC noch ungesehen.

### 2026-12-29 · Mixer zeigt die richtigen Symbole und Spielnamen (D-214)
- Meldung des Nutzers: Spotify und „Voyage“ hatten im Kontrollzentrum nur Buchstabenkacheln.
- Der Mixer findet Name und Symbol jetzt über Flatpak-Kennung, Programmdatei oder Steam-AppID, auch in Einstellungen → Ton.
- „Cable · Wi-Fi an“ heißt auf Englisch jetzt „on“ bzw. „off“.
- Nachweis: Tests in `stream_app.rs` und `audio.rs`; dazu im Container mit echtem PipeWire nachgestellte Ströme (Spotify über
  den Programmnamen, Spiel über `SteamAppId`). Echtes Spotify und Proton-Spiel am Haupt-PC noch nicht gesehen.

### 2026-12-28 · Super klappt das Dock aus (D-213)
- Ein Tipp auf Super holt mit dem Startmenü auch das versteckte Dock, auch über ein Spiel im Vollbild. Hielt das Spiel die
  Maus fest, ist sie so lange frei; vorher waren Menü und Dock dann nicht anklickbar.
- Nachweis: `super_unfolds_the_dock_even_over_a_fullscreen_window`, `start_menu_frees_the_pointer_from_a_game`. Mit einem
  echten Spiel am PC noch ungesehen.

### 2026-12-29 · Spielfenster rutschen nicht mehr unter die Titelleiste
- The Last Caretaker saß am Haupt-PC 70 Pixel zu tief und war unten abgeschnitten. Ursache: Das Spiel war maximiert,
  verlangte Bildschirmgröße und legte erst danach den Rahmen ab. Nocta erkannte das nicht als Vollbild. Jetzt zählt auch
  der spätere Rahmenwechsel, und Maximieren verschiebt ein Vollbild nicht mehr.
- Nachweis: `tests/x11_games.rs` spielt 19 Reihenfolgen durch, fünf davon schlugen vorher fehl. Am Haupt-PC noch ungesehen.

### 2026-12-28 · Alt+Tab gibt die Maus aus Spielen frei (KI-COMP-011)
- Meldung des Nutzers (The Last Caretaker, mehrere Bildschirme): Nach Alt+Tab blieb die Maus im Spiel gefangen. Die Sperre
  wurde zwar gelöst, die nächste Bewegung über dem Spiel schaltete sie aber gleich wieder ein. Jetzt hält nur noch das
  Fenster mit dem Tastaturfokus die Maus, und auch der offene Umschalter macht sie frei.
- Blendet das verlassene Spiel den Zeiger aus, zeigt Nocta seinen Pfeil. Rohe Bewegung bekommt es dann nicht mehr. Beim
  Zurückwechseln mit Alt+Tab springt die Maus dorthin, wo sie im Spiel war, und wird wieder gefangen.
- Nachweis: `alt_tab_frees_the_pointer_and_coming_back_catches_it_again` und der erweiterte Test
  `proton_style_fullscreen_is_recognized` (Xwayland, eingesperrt wie von Wine und Mausblick), beide ohne die Änderung rot.
  Mit einem echten Spiel am PC noch ungesehen.

### 2026-12-28 · „Siehst du dieses Bild?“ nimmt jeden Klick an (D-112)
- Meldung des Nutzers: Der Klick behielt das Bild nicht. Er zählte nur auf der Karte, obwohl dort „Klick behält es“ steht.
  Jetzt zählt er überall, und der Zeiger zieht mit auf den zweiten Bildschirm.
- Ein Bildschirmfoto hält den Countdown an, auch den der Bildschirm-Einstellungen. Eingabe und Esc wirken auch, wenn die
  App alle Kürzel hat. Meldet sich der abgeschaltete Hauptbildschirm kurz ab und wieder an, bleibt er aus.
- Nachweis: `a_click_anywhere_keeps_the_picture_and_a_screenshot_stops_the_countdown`,
  `a_sleeping_main_screen_that_reconnects_stays_off`. Am Gerät noch nicht bestätigt.

### 2026-12-27 · Fenstervorschau ohne Kachel, Titel in einer Pille (D-188)
- Zu sehen sind nur noch die Fensterbilder, darüber je eine Glas-Pille mit Symbol, Titel und ×. „Dock bearbeiten“ hat eine
  neue Zeile „Vorschau“: Schwebend (ab Werk), Auf der Kante, Aus. Der Schalter in den Einstellungen nutzt denselben Wert.
- Nachweis: `thumbs_follow_the_shape_of_their_window_and_carry_a_pill`, `tiles_are_dragged_and_edited_right_in_the_dock`,
  `window_preview_shows_activates_and_closes_windows`, Bilder beider Arten (headless-gles). Auf dem echten PC noch ungesehen.

### 2026-12-29 · Leiste direkt bearbeiten, Akkus am Bolt-Empfänger (D-215, D-216)
- Rechtsklick auf die Leiste → „Leiste anpassen“: Bausteine in der Leiste greifen und ziehen, × entfernt, darunter der Vorrat
  zum Hochziehen oder Anklicken. Jeder Baustein geht beliebig oft (nur die Insel einmal), der Vorrat füllt sich sichtbar nach.
  Dieselben Regeln gelten auf der Seite „Leiste“ in den Einstellungen.
- MX Master 4 und andere Geräte am Logi-Bolt-Empfänger stehen bei den Akkus verbundener Geräte. Mäuse zählen nicht mehr als
  eingebauter Akku, die beiden Bausteine heißen jetzt „Eingebauter Akku“ und „Akkus verbundener Geräte“.
- Symbole von Apps (z. B. Solaar) lassen sich per Rechtsklick ausblenden und im Leistenmenü zurückholen; die App läuft weiter.
- Behoben: Klick auf CPU und RAM öffnete auf Englisch die Netzwerk-Einstellungen, jetzt den Task-Manager (GPU auch).
  Denselben Fehler hatten WLAN und Bluetooth im Kontrollzentrum und zwei Knöpfe der Begrüßung.
- Rechner: Die Fakultät rechnet auch mit Kommazahlen (π! ≈ 7,188, über die Gammafunktion).
- Nachweis: Unit-Tests in `bar`, `bar_edit`, `bolt`, `tray`, `control` und `calc`; Ziehen, Entfernen, volle Leiste und das
  Ausblenden mit einem nachgebauten Solaar im headless-Compositor bedient. Ein echter Bolt-Empfänger steht aus.

### 2026-12-29 · GPU-Auslastung in der Leiste (D-220)
- Neuer Baustein „GPU“, einmalig neben „CPU und RAM“ gesetzt, wo dieser schon steht; abschaltbar wie alle anderen.
- Behoben: Ein in einen anderen Bereich gezogener Baustein verschwand beim nächsten Lesen der Belegung, und der
  Kalender-Lauftext ragte auf schmalen Bildschirmen in die Uhr.
- Nachweis: Unit-Tests in `nocta-shell::gpu` und `bar`, headless-Sitzung mit nachgestellter NVIDIA-Karte.

### 2026-12-28 · Insel: Zufall und Wiederholen
- Musikseite in Insel und Desktop-Widget schaltet Zufall und Wiederholen (aus, alles, nur dieser Titel) um. Was
  an ist, leuchtet in der Coverfarbe mit Punkt darunter.
- Nachweis: Unit-Tests in `nocta-shell::player` und `pages`, Bedienung im headless-Compositor mit einem nachgebauten
  Player, der verzögert antwortet, und einem, der ablehnt. Echtes Spotify offen.

### 2026-12-27 · Fenstervorschau schlanker und abschaltbar (D-188)
- Vom Haupt-PC (21:9): dicke leere Balken um das Bild. Die Karte folgt jetzt dem Seitenverhältnis des Fensters, Rand
  rundum 6 px, runde Bildecken. Neuer Schalter „Fenstervorschau“ unter Einstellungen → Dock → Verhalten, ab Werk an.
- Nachweis: `thumbs_follow_the_shape_of_their_window_with_an_even_border`, Bilder mit breitem, hohem und mehreren
  Fenstern (headless-gles). Auf dem echten PC noch ungesehen.

### 2026-12-27 · Größerer Tonpuffer gegen Knacken bei Spiel und Video zugleich (D-195)
- Größerer Tonpuffer für alle Programme, Abschnitt „Ton“ im Fehlerbericht.
- Nachweis: nachgestellt mit ausgelasteten Kernen und ohne Echtzeit-Vorrang, 13 und 12 Aussetzer vorher, 0 und 1 nachher. Am Haupt-PC offen (KI-AUDIO-003).

### 2026-12-27 · Auswahlrahmen auf jedem Desktop (D-169)
- Meldung vom Haupt-PC: Beim Ziehen auf dem Desktop erschien kein Rahmen. Er fehlte auf leerem Schreibtisch und auf allen
  Nebenbildschirmen; jetzt gibt es ihn überall.
- Nachweis: `test_dnd.py desktop_rahmen_ohne_dateien` und `desktop_rahmen_auf_allen_bildschirmen` (Bildpunkte, headless);
  beide scheitern mit dem alten Stand. Auf dem echten PC noch ungesehen.

### 2026-12-27 · Geprüfte Windows-Programme im App-Center (D-189)
- „Windows-Apps“ zeigt zuerst sieben Programme, die in Nocta wirklich benutzt wurden: Obsidian, Notepad++, 7-Zip, VSCodium,
  draw.io, WinSCP, WinMerge. Installer direkt vom Hersteller, Version und Prüfsumme fest. Der WinGet-Katalog bleibt daneben.
- Dafür behoben: Installer von Electron-Programmen stürzten ab, VSCodium blieb beim Beenden hängen, Klicks in die rechte Hälfte
  von WinMerge gingen verloren, Alt+F4 öffnete in Notepad++ das Menü. Das Drei-Punkte-Menü klappt am unteren Rand nach oben.
- Nachweis: jedes Programm von Hand installiert, benutzt, neu gestartet, entfernt; 7-Zip auch über die Oberfläche. Tests
  `app_center_parts`, `app_center_window` (64/32 Bit), `crates/nocta-winget/tests/verified.rs`, `test_winget`. Auf dem echten PC
  noch ungesehen.
### 2026-12-29 · Zuschauerfenster für die Bau-VM (D-218)
- Klick auf das Widget „Nocta-Bau“: Auftrag, Schritt, laufende Ausgabe und beim Probestart das Bild des Test-Nocta. Das
  Widget zeigt jetzt auch Tests von Zweigen.
- Nachweis: `console-test`, `a_long_console_loses_only_its_start`; CI-Job `zuschauen` mit echtem Runner-Protokoll und QEMU;
  headless durchgeklickt. Mit der echten VM am PC noch ungesehen.

### 2026-12-27 · Aufnahmen auch als WebP (D-202)
- Viertes Format in der Aufnahmeleiste und in den Einstellungen, mit vollen Farben, sonst wie GIF.
- Nachweis: `webp_keeps_colours_timing_and_form`, `noisy_webp_frames_are_lossy_but_close`, `tests/system/test_save_folders.sh`,
  headless bei 1920×1080 und 3440×1440 aufgenommen und mit Pillow gelesen: Dauer stimmt, Tempo wie GIF. Auf dem echten PC
  noch ungesehen.

### 2026-12-27 · Bildschirmfoto als PNG, JPEG oder GIF (D-210)
- Rechts in der Aufnahmeleiste: Format, beim GIF auch die Dauer. Vorgabe unter Einstellungen → System → Bildschirmfotos. Die
  zuletzt benutzte Aufnahmeart ist beim nächsten Foto vorausgewählt.
- Nachweis: Einheitentests (Leiste, GIF, JPEG), `recorder_pill_is_not_recorded_and_unfreeze_resumes`,
  `tests/system/test_save_folders.sh`. Headless durchgespielt mit einem und zwei Bildschirmen und 150 %: PNG pixelgleich, GIF
  ohne Rahmen und Anzeige, Dauer stimmt. Tempo ohne Grafikkarte: Ausschnitt 12,7 Bilder je Sekunde, 1920×1080 12, 3440×1440
  rund 7. Auf dem echten PC noch ungesehen.

### 2026-12-27 · Fehlerbericht zeigt, wo ein Spiel hängt
- Bei Unreal-Spielen unter Proton stehen jetzt die Aufruflisten der hängenden Threads und die Startoptionen im Bericht.
- Nachweis: `game_logs_keep_the_hang_and_drop_accounts` mit nachgestelltem Absturzbericht.
- RTX 50: Nocta schaltet Descriptor Heaps für DirectX-12-Spiele selbst ab (D-196). Nachweis nur
  `tests/system/test_game_env.sh` mit nachgestellten Karten, Wirkung auf der echten Karte offen.

### 2026-12-27 · Terminal: Einstellungen, Tasten, Aliase (D-197)
- Tab-Leiste ab Werk ausgeklappt, Zahnrad darin öffnet die neue Seite Einstellungen → Terminal: Leiste, Schriftgröße, alle
  Tasten des Terminals, Aliase anlegen, ändern, löschen und die Datei im Editor öffnen.
- Strg+C kopiert bei Auswahl, sonst bricht es ab; Strg+V fügt ein. `..` bis 17 Punkte, `ll` und `la` sind vorbelegt.
- Nachweis: Tests in nocta-design, nocta-shell (mit echter fish und bash) und nocta-terminal; im Headless-Compositor
  durchgeklickt, samt geänderter Taste und neuem Alias in einem neuen Tab. Auf dem echten PC noch nicht gesehen.
- 2026-12-28: Alias-Datei mit vollem Pfad verlinkt, Pfad kopierbar, Knopf öffnet sie mit nano im Terminal;
  im Headless-Compositor durchgeklickt. Dabei behoben: In einem frisch geöffneten Terminal-Fenster ging Einfügen nicht,
  bis man das Fenster einmal gewechselt hatte.

### 2026-12-26 · Schloss für die Bildschirmtastatur (D-187)
- Schalter neben dem Tastaturknopf: Antippen sperrt, eine Sekunde halten entsperrt, ein Ring zeigt den Fortschritt.
- Nachweis: `keyboard_lock_closes_by_tap_and_opens_by_holding`. Auf dem Framework Laptop 12 noch ungesehen.

### 2026-12-27 · Nachfrage, wenn ein Programm nicht mehr reagiert (D-192)
- Karte über dem hängenden Programm, auch im Vollbild: Warten, Neu starten, Schließen. Maus oder Pfeiltasten und Eingabe.
- Nachweis: `tests/hang.rs` mit echten Prozessen (erscheint, verschwindet von selbst, alle drei Antworten, längere Frist beim
  Rechnen, X11-Vollbild) und `steam_tree_ends_as_a_whole`. Mit einem echten Spiel noch ungesehen.

### 2026-12-26 · Fenstervorschau am Dock (D-188)
- Zeiger auf einer laufenden App: Ihre Fenster erscheinen als Live-Bilder, auch minimierte. Klick holt eines nach vorn,
  × oder Mausrad-Klick schließt es. Nebenbei behoben: Minimierte Fenster ließen sich vom Dock aus nicht schließen.
- Nachweis: `window_preview_shows_activates_and_closes_windows` mit zwei echten Fenstern (Bildinhalt geprüft), dazu Bilder
  mit Dock unten und links. Auf dem echten PC noch ungesehen.

### 2026-12-30 · Speichern-Fenster: neuer Ordner mit Namen
- Meldung: Beim Speichern ließ sich kein Ordner anlegen. Das „+“ legte ungefragt „Neuer Ordner“ an und wechselte hinein. Jetzt
  heißt der Knopf „Neuer Ordner“ und fragt nach dem Namen, auch per Rechtsklick und Strg+Umschalt+N; danach ist der Ordner das Ziel.
- Meldungen beim Speichern (etwa ein ungültiger Name) waren unsichtbar und erscheinen jetzt über dem Fuß.
- Nachweis: `test_dnd.py speichern_in_neuen_ordner` (headless). Auf dem echten PC noch ungesehen.

### 2026-12-29 · Dateien: Tabs (D-226)
- Mehrere Ordner in einem Fenster, waagerecht über der Werkzeugleiste. Jeder Tab behält Ordner, Verlauf, Auswahl und Filter.
- Nachweis: `test_dnd.py tabs_im_fenster` (headless). Auf dem echten PC noch ungesehen.

### 2026-12-29 · Dateien: ZIP, Vorschaubilder, Liste, zuletzt geöffnet (D-225)
- Rechtsklick: „Hier entpacken“ (ZIP, 7z, RAR, tar und mehr) und „Als ZIP packen“. Bilder und Videos zeigen sich selbst.
  Liste mit Datum, Typ und Größe als zweite Ansicht, Klick auf die Spalte sortiert. Sortieren nach „Geöffnet“.
- Nachweis: `packAndUnpack`, `unpackForeignAndHostile`, `thumbnailsAreCachedAndFollowChanges`, `openedIsRememberedAndSorts`,
  `test_dnd.py liste_vorschau_und_zip` (headless). Auf dem echten PC noch ungesehen.

### 2026-12-27 · Dateien: Neuestes oben, Sortieren und Filtern (D-201)
- Neues steht sofort ganz oben, auch Kopien mit altem Datum. Sortieren nach Datum, Name, Größe, Typ in beide Richtungen, je
  Ordner gemerkt; Filter nach Name, Art, Endung, Alter. Gilt auch in der Dateiauswahl anderer Apps.
- Nachweis: `viewSortsFiltersAndRemembers`, `test_dnd.py sortieren_und_filtern` (headless). Auf dem echten PC noch ungesehen.

### 2026-12-27 · Eigenschaften, ganze Dateinamen, Speicherorte (D-195)
- Dateien und Desktop: „Eigenschaften“ im Rechtsklick-Menü, lange Namen klappen beim Auswählen aus. Einstellungen → System →
  Speicherorte: Ordner für Bildschirmfotos und Fehlerberichte.
- Nachweis: `propertiesShowNameSizeAndDate`, `names_wrap_to_two_lines`, `tests/system/test_save_folders.sh`; dazu im
  headless-Compositor durchgeklickt, samt Ordnerwahl. Auf dem echten PC noch ungesehen.

### 2026-12-26 · Tastaturknopf verschiebbar (D-178)
- Der Knopf der Bildschirmtastatur lässt sich ziehen und merkt sich den Platz; die Hand beim Schreiben löst ihn nicht aus.
- Nachweis: `keyboard_button_moves_and_ignores_the_palm`. Auf dem Framework Laptop 12 noch ungesehen.

### 2026-12-26 · Hand-Zeiger aus einem Windows-Zeigerpaket (D-190)
- Einstellungen → Eingabe & Geräte → Hand-Zeiger: Paket einfügen, nur die Hände tauschen; Pfeil und Farbe bleiben.
- Nachweis: `package_becomes_a_theme_with_the_fitting_size`, `imported_hands_replace_only_the_hands`,
  `small_sizes_come_smooth_from_the_large_image`, dazu das echte Paket des
  Nutzers eingelesen und das Bild geprüft. Auf dem Haupt-PC noch ungesehen.

### 2026-12-26 · Bildschirmfoto-Knopf im umgeklappten Laptop (D-177)
- Leiste zeigt umgeklappt ein Symbol fürs Bildschirmfoto; die Auswahl geht mit Finger und Stift.
- Nachweis: headless durchgespielt (Ausschnitt mit Finger und Stift, Fenster antippen, Fotos geprüft),
  `screenshot_waits_with_rotation_and_hides_the_keyboard_button`, `screenshot_button_only_when_folded`. Auf dem Framework
  Laptop 12 noch ungesehen.

### 2026-12-26 · Feststelltaste leuchtet
- Nocta sagte der Tastatur nie, welche Lämpchen an sein sollen. Jetzt folgen Feststell-, Num- und Rollen-Licht den Tasten,
  auch an später angesteckten Tastaturen.
- Nachweis: `keyboard_layout_follows_file` prüft den Zustand im Compositor. Auf echter Tastatur noch ungesehen (KI-INPUT-009).

### 2026-12-26 · Direct2D, Textsatz, Direct3D 10 und WIC in der Windows-Schicht (D-172, D-173)
- Windows-Programme malen jetzt mit Direct2D und Direct3D 10 (vom Prozessor) und lesen Bilder über WIC. Dazu Musterpinsel,
  Adressen zerlegen (WinHTTP, WinINet) und Klassen in Strömen. DirectWrite setzt Text: Umbruch, Kürzung, Schreibrichtung.
- OneNote öffnet damit in der Testumgebung sein erstes Fenster, ein Meldungsfenster, noch ohne sichtbaren Inhalt. Offen: KI-PE-054, KI-PE-075, KI-PE-077,
  KI-PE-078.
- Nachweis: Tests `software_graphics`, `text_layout` und `office_start` in 64 und 32 Bit. Auf dem echten PC noch ungesehen.

### 2027-01-01 · Penumbra: zwei Notizbücher hintereinander
- Wunsch des Nutzers (Bild vom Laptop, hochkant): eins hinter das andere schieben, versetzt sichtbar, oben per Knopf oder
  Wischen nach vorn holen. Gemerkt wird die Anordnung für quer und hochkant getrennt.
- Ein Blatt, das vorher ganz ins Fenster passte, wird beim Verkleinern nicht mehr abgeschnitten. „Alles auf einen Stapel“ bei
  den Vokabeln hat sein Symbol wieder.
- Nachweis: `behindTakesNoPenAndStaysWhole`, in der App quer und hochkant mit Stift, Finger und Maus. Am Gerät noch ungesehen.

### 2027-01-01 · Penumbra: Scrollleiste wandert, Wischen gleich nach dem Schreiben
- Meldungen des Nutzers: Die rechte Hand scrollte über die Scrollleiste, und nach dem Schreiben ließ sich das Blatt 2 bis 3 s
  nicht schieben. Die Sperre galt je Finger bis zum Abheben, und eine liegende Hand sperrte alle anderen mit.
- Scrollleiste links oder rechts (`qml/ScrollRail.qml`), nur am Griff. Zügiges Wischen hebt die Sperre auf (`palm.h`).
- Nachweis: `fingerMovesPalmDoesNot`, dazu in der App mit Stift und Fingern über die IPC. Am Gerät noch ungesehen.

### 2026-12-30 · Penumbra: zwei Notizbücher nebeneinander
- Knopf „Daneben öffnen“ in der Kopfzeile: anderes Notizbuch oder dasselbe noch einmal. Bei demselben erscheint jeder Strich schon
  beim Schreiben auf beiden Seiten, jede steht an ihrer eigenen Stelle.
- Teiler ziehen (Mitte rastet ein), Seiten tauschen, neben- oder untereinander; quer und hochkant merken sich ihre eigene Anordnung.
- Über Fenstern wie „Wie soll die Datei ins Notizbuch?“ schreibt der Stift nicht mehr aufs Blatt darunter.
- Nachweis: `notes-test` (43 Fälle), quer und hochkant in der App unter dem Compositor. Am Gerät noch ungesehen.

### 2026-12-30 · Penumbra: saubere Formen, einrastende Linien
- Form malen und den Stift halten: Rechteck, Quadrat, Dreieck, Raute, Parallelogramm, Kreis, Ellipse, Vielecke und Sterne werden
  sauber und fast gerade Lagen ausgerichtet; weiterziehen ändert die Größe (`shape.cpp`). Buchstaben unter 9 mm bleiben, wie sie sind.
- Eine gehaltene Linie rastet mit Anfang und Ende an Enden gerader Linien und Ecken von Formen ein.
- `<100-6=>`: das Ergebnis steht genau dort, wo die alte Zahl stand. Vorher rückte es jedes Mal um das `<` nach links.
- Fenster „Neues Notizbuch“: PDF oder Bild direkt öffnen, der Dateiname wird als Name vorgeschlagen.
- Nachweis: `notes-test` (42 Fälle), Formen und Fenster in der App unter dem Compositor angesehen. Am Gerät noch ungesehen.

### 2026-12-29 · Penumbra: lange Kommas richtig lesen
- „20261,34 − 1013,6 =“ ergab 2025965.1667, weil lange, schräge Kommas als 1 oder Bruchstrich gelesen wurden. Jetzt entscheidet
  ihre Lage unter der Zeile.
- Das Ergebnis steht mit Komma da, wenn die Rechnung eines hat, auch bei englischer Systemsprache.
- Ein Wort zwischen zwei Ziffern gilt als verlesen: 20261 wurde beinahe zu „2cos1“.

### 2026-12-26 · Penumbra: Radierer per Stifttaste, Gleichungen mit x im Nenner
- Untere Stifttaste kurz halten, loslassen, radieren bis zum Abheben. Antippen löst nichts aus.
- Radierer nimmt nur das unter dem Kreis, den Teilstrich bis zur nächsten Kreuzung oder den ganzen Strich; Größe und Art auch in
  den Einstellungen.
- „324/12=24/x“ wird gelöst, auch mit Bruchstrichen. Die Lösung erscheint von selbst und wird auf Antippen hingeschrieben.
- Am Framework Laptop 12 noch nicht geprüft.

### 2026-12-26 · Penumbra: Brüche, Wurzeln, Hochzahlen, sin
- Vom Framework 12: ³√600 über sin(6²), mal 116, blieb ohne Ergebnis. Gestapelte Brüche, Wurzeln mit Exponent, Hochzahlen
  und sin, cos, tan, ln, log werden jetzt gelesen und gerechnet, Winkel in Grad (D-175). Das Netz ist dafür neu gelernt.
- Nachweis: `readsFormulas`, `fractionOnPage`, `calculates`; dazu 1170 nachgestellte Rechnungen und die Rechnung des Nutzers,
  aus dem Bildschirmfoto nachgezogen und headless mit dem Stift geschrieben. Am Gerät noch ungesehen.

### 2026-12-26 · Penumbra hochkant
- Hochkant (1200 × 1920 und mit Zoom 1,5) durchgesehen. Beim Drehen steht die Werkzeugleiste sofort am Platz, statt halb aus
  dem Bild zu fahren; in schmalen Fenstern passt ihre zweite Zeile ganz hinein. Vergrößert bleibt die Mitte in der Mitte.
  Vokabelkarten nutzen hochkant die Breite.
- Nachweis: Test `turnsUpright`, dazu headless gedreht angesehen. Am Gerät noch ungesehen.

### 2026-12-26 · Penumbra: Blatt über den Rand hinaus schieben
- Zur Seite gewischt (Finger, zwei Finger, Touchpad, Hand) gibt der Rand nach kurzem Zug nach, bis er kurz vor der Mitte liegt.
  So bleibt die Hand beim Schreiben am rechten Rand liegen. Das Blatt bleibt dort, auch beim Blättern; zurückgeschoben rastet
  es an seinem Platz ein, Strg+0 holt es sofort zurück. Hoch und runter verrutscht seitlich nichts.
- Nachweis: Test `slidesPastTheEdge`. Am Gerät noch ungesehen.

### 2026-12-26 · Penumbra: `<…=>` gnädiger gelesen (D-175)
- Aus der ersten Seite vom echten Stift: Das > wurde als 7 gelesen, die offene 9 als 5, schräge Einsen als /. Jetzt klärt der
  Zusammenhang < und >, unsinnige Folgen (//0, 0(34) zählen weniger, das Netz kennt neue Formen von 4, 6, 7, 9, < und >.
- Nachweis: Test `lenientBrackets`; 788 von 800 nachgestellten Zeilen richtig gerechnet, dazu die drei nachgezogenen Zeilen vom Gerät. Am Gerät noch ungesehen.

### 2026-12-26 · Mauszeiger bleibt neben dem Stift erhalten (Fehler aus D-174)
- Zeigerwünsche von Maus und Stift waren im Compositor vertauscht: Blendete ein Programm das Bild am Stift aus (Penumbra), war
  der Mauszeiger überall weg, und Formen wie Hand oder Textmarke kamen nicht an. Bei Stift und Finger bleibt er verborgen,
  bis sich Maus oder Touchpad rühren, auch wenn der Stift noch auf dem Gerät liegt.
- Nachweis: `hiding_the_pen_ring_keeps_the_mouse_pointer` (vorher rot). Am Framework 12 noch ungesehen.

### 2026-12-26 · Dateien auf dem Desktop (D-169)
- Symbole aus dem Ordner „Schreibtisch“: auswählen (Rahmen, Strg, Umschalt, Pfeiltasten), umsetzen, in Ordner und
  Fenster ziehen, umbenennen, kopieren, ausschneiden, einfügen, Papierkorb, neuer Ordner, ausblenden.
- Nachweis: neun Fälle in `tests/system/test_dnd.py` im echten Compositor (headless), zehn Tests in `deskfiles`. Auf dem
  echten PC noch ungesehen. Offen: KI-FILES-009.

### 2026-12-26 · Penumbra rechnet und würfelt (D-175)
- „291×1=“ füllt sich aus, „<198-8=>“ wird ersetzt, Halten auf „=“ löst nach x auf, Würfelketten zeigen jeden Wurf und werfen
  beim Antippen neu. Schild und Karte zum Ändern, was gelesen wurde; abschaltbar.
- Nachweis: `notes-test` (Rechnen, Gleichverteilung der Würfel, Lesen, Ausfüllen mit Stiftereignissen, Rückgängig, Ablage).
  Offen: KI-NOTES-002.

### 2026-12-26 · Penumbra, die Schreib-App (D-174)
- Notizbücher und Ordner, Gelstift, Füller, Kuli, Fineliner, Textmarker, Radierer, Lasso, Lineal, Geodreieck, Laser,
  Waffenrad, verschiebbare Werkzeugplatte, 11 Papiere mit Abstand, Farbe und Struktur (Papier, Textil), Pipette, unendliche Seite, Umblättern,
  Seitenübersicht, Bilder und PDF auf dem Blatt oder als Seiten, Zuschneiden, Vokabelkarten, getippter Text auf den Linien,
  Textfelder, Haftnotizen, Export als PDF und PNG, Schreibgeräusch. In ganz Nocta: Glasring unter dem schwebenden Stift.
- Nachweis: `notes-test` (25 Fälle, u. a. Finger gegen Handballen, Radiertaste, Halten macht gerade, Text auf der Linie) und
  Bedienung im echten Compositor (headless) mit nachgestelltem Stift. Am Gerät ungeprüft (KI-NOTES-001).

### 2026-12-26 · Ordner an die Seitenleiste anheften (D-164)
- Dateien: Ordner per Ziehen oder Rechtsklick anheften, umsortieren, lösen; die Dateiauswahl zeigt sie auch.
- Nachweis: `fs-test` (`pinsAreGtkBookmarks`) und vier neue Fälle in `tests/system/test_dnd.py` im echten Compositor
  (headless). Bedienung mit dem Finger nicht geprüft, auf dem echten PC noch ungesehen. Offen: KI-FILES-007.

### 2026-12-25 · Mehrere Dateien auswählen (D-168)
- Dateien und Dateiauswahl: Auswahlrahmen mit der Maus, Strg+Klick, Umschalt+Klick, in Dateien auch Umschalt+Pfeil.
- Nachweis: neun neue Fälle in `tests/system/test_dnd.py` im echten Compositor (headless). Auf dem echten PC noch
  ungesehen. Offen: KI-FILES-005.

### 2026-12-26 · „Öffnen mit“ und „Ausführen“ im Dateimanager (D-166)
- Rechtsklick → „Öffnen mit …“ mit Suche und „Immer damit öffnen“; „Ausführen“ für Skripte, .jar, .bat und Programme.
- Nachweis: `fs-test` (Zuordnung, Befehlszeilen, was ausführbar ist) und `test_dnd.py oeffnen_mit_und_ausfuehren` (echtes
  Fenster: wählen, merken, Doppelklick, Ausführen). Java-Installation und .bat aus dem Menü am echten PC noch ungeprüft.

### 2026-12-27 · Statussymbole: kein endloses Warten mehr
- Eine App, die nicht antwortet, hält die Leiste höchstens eine Sekunde auf; ihr Symbol kommt zurück, sobald sie wieder
  antwortet. Vorher wartete die Leiste ohne Frist.
- Der Test dazu hing gelegentlich für immer und blockierte die Prüfung bei GitHub: `object_server().at()` startet den
  Objektserver erst nach dem Verbinden, Aufrufe davor verwirft zbus. Objekte werden jetzt schon beim Verbinden
  angemeldet (`serve_at`). Tests bei GitHub enden außerdem spätestens nach 40 Minuten.
- Nachweis: `silent_app_neither_blocks_nor_disappears`; 1600 Durchläufe unter Last ohne Hänger.

### 2026-12-27 · Kein 404 mehr, wenn beim Aktualisieren gerade ein Update erscheint
- Die Paketquelle behält die letzten drei Pakete und alles unter 24 Stunden. Die Listen werden unter anderem Namen
  hochgeladen und dann zusammen umbenannt, damit apt keine halbe Fassung sieht.
- Das App-Center lädt bei einer veralteten Liste einmal neu und versucht es dann nochmal. Nebenbei behoben: Ein interner
  Fehler von PackageKit erschien dort als „Keine Berechtigung“.
- Nachweis: `pk-test` mit nachgebautem PackageKit; Veröffentlichen mit nachgebautem GitHub (Tausch, gescheiterter
  Tausch, Aufräumen).

### 2026-12-27 · Schnellere Updates (D-199)
- Der PC setzt nicht mehr für jedes Update das ganze Abbild neu zusammen, sondern spielt das neue Paket in das letzte
  getestete ein und startet es. Gebündelt wird drei statt acht Minuten.
- Nachweis: bei GitHub mit echtem Abbild und Paket durchgespielt (Paket einspielen, Boot-Test, kaputtes Paket führt zum
  vollen Bau). Dauer am PC noch nicht gemessen.

### 2026-12-27 · Bau-VM macht beim Spielen Platz (D-203)
- Läuft ein Steam-Spiel, fährt die Bau-VM herunter und startet zwei Minuten nach dem Beenden wieder. Das Widget zeigt
  „Pausiert, du spielst“; im Rechtsklick-Menü lässt es sich abschalten.
- Nachweis: Test mit nachgestelltem Spiel im headless-Compositor, Skript mit nachgestelltem `systemctl`, Widget-Test.
  Mit echter VM und echtem Spiel noch ungesehen.

### 2026-12-29 · Hinweis auf Neustart nach Nocta-Updates, Bau-VM gibt Speicher zurück (D-217)
- Kommt ein Nocta-Update in eine laufende Sitzung, auch über `apt`, erscheint eine Mitteilung. Vorher fehlten Neuerungen
  ohne Erklärung, zuletzt die Spielpause der Bau-VM am Haupt-PC.
- Nachweis: Test mit ersetztem Programm; `pc-bau-test.yml` misst den Speicher der VM und prüft die Spielpause mit echtem
  systemd.

### 2027-01-01 · Updates drängeln sich am PC vor Tests (D-257)
- Ein laufender Test schickt ein Update nicht mehr zu GitHub, obwohl der PC an ist.
- Nachweis: `warten.sh` mit nachgestelltem GitHub: junger Test wird abgebrochen, fast fertiger abgewartet, PC geht aus.

### 2026-12-26 · Desktop-Widget „Nocta-Bau“ (D-162)
- Zeigt, ob die Bau-VM läuft, welche Änderung sie baut, Schritt und Dauer, danach das Ergebnis. Pausieren, Weitermachen
  und der Lauf bei GitHub per Knopf. Starter in der App-Übersicht heißen jetzt auch englisch.
- Nachweis: headless mit echtem `melden.sh` und nachgestelltem `systemctl` durchgeklickt; die Starter stehen im
  Startmenü, ohne sich neu anzumelden. Mit der echten VM am PC noch ungesehen.

### 2026-12-26 · Ton mit Echtzeit-Vorrang, Azahar startet auf NVIDIA mit Vulkan (D-167)
- rtkit im Abbild und als Abhängigkeit von nocta-desktop; im Boot-Test hat PipeWire Echtzeit-Stufe 20 (`ton=ok`).
- Azahar 2127.1.1 im headless-Compositor mit nachgestelltem NVIDIA-EGL: vorher die Meldung vom Haupt-PC, mit dem Startwert
  startet es ohne sie. Test `azahar_gets_vulkan_on_nvidia_once`. Auf der echten Karte noch nicht geprüft.
### 2026-12-25 · Umbra: aktiver Tab violett, Titel „Umbra“
- Der Rand des aktiven Tabs läuft wie Adressleiste und Suchfeld von Türkis nach Violett statt nach Koralle.
- Hover-Flächen von „+“ und Tabsuche waren abgeschnitten bzw. eckig, jetzt ganze Kreise; ein Tooltip über der
  Adressleiste verschiebt sie nicht mehr. Nachweis: `browser_address_field_is_solid_with_gradient`, Chrome bei 125 und 200 %.
- Titelleiste, Alt+Tab und Fensterauswahl zeigen „… - Umbra“ statt „… - Chromium“ (`decorations::umbra_title`).

### 2026-12-27 · Zoom-Anzeige mit rollenden Zahlen (D-211)
- Zoomt man in Umbra, stehen oben mittig zwei Glas-Pillen: die Prozentzahl und „Zurücksetzen“. Nach 2,2 s verschwinden sie, unter
  dem Zeiger bleiben sie. Öffnet man nur eine Seite mit anderem gemerkten Zoom, kommen sie nicht.
- Nachweis: Test `zoom_pill_resets_the_app_and_goes_away`, Bilder mit Chrome for Testing (Zoomen, Rollen, Klick auf
  „Zurücksetzen“, Seitenwechsel, Vollbild). Auf echter Hardware ungesehen; andere Apps melden ihren Zoom noch nicht.

### 2026-12-27 · Umbra: Downloads liegen über den Glas-Leisten
- Meldung mit Bildschirmfoto: Auf dem Download-Fenster waren die Ränder der Lesezeichen-Pillen zu sehen. Fenster, die über den
  Leisten aufgehen, zeichnet der Compositor jetzt nach dem Glas (`decorations::is_bubble`).
- Nachweis: Vorher-nachher-Bilder mit Chromium (headless-gles), Test `bubbles_over_the_bars_are_told_from_the_page`.

### 2026-12-27 · Umbra: auf Google-Seiten angemeldet bleiben (D-200)
- Browser-Anmeldung aus, weil sie einen bei jedem Start auf YouTube und Google abmeldete.
- Nachweis: `tests/system/test_umbra.sh`: Cookie übersteht Schließen und Neustart, `signin.allowed` ist aus. Mit echtem
  Google-Konto ungeprüft.

### 2026-12-27 · Netflix in Umbra: Widevine auf Knopfdruck (D-199)
- Einstellungen → Browser → „Netflix und andere geschützte Videos“ lädt Widevine bei Google, geprüft per SHA-512.
- Nachweis: `installs_checked_archive_updates_and_removes`; `tests/system/test_umbra.sh` lädt es echt und lässt Debians
  Chromium damit Schlüssel anlegen. Mit einem Netflix-Konto ungeprüft.

### 2026-12-27 · Videos schweben nur noch aus Umbra (D-198)
- Noctas Bild-in-Bild beim Minimieren samt Einstellungen entfernt. In Umbra springt ein laufendes Video beim Tabwechsel,
  Minimieren und Verdecken von selbst heraus und kehrt zurück. × lässt es weiterlaufen, Zahnrad für die Qualität bei YouTube.
- Nachweis: `umbra_learns_when_it_is_left_and_when_it_is_back`, `quality_gear_on_floating_video_reports_the_choice`,
  `tests/system/test_umbra.sh` mit Debians Chromium, dazu von Hand mit Chrome for Testing und einem nachgestellten
  YouTube-Player (Stufe gewählt, Weiter, ×, Pause über MPRIS). Mit dem echten YouTube noch ungesehen.

### 2026-12-25 · Bild-in-Bild beim Minimieren: nur das Video (D-163, entfernt mit D-198)
- Statt des ganzen Browserfensters schwebt nur noch das Video, mit runden Ecken; wandert es in der Seite, zieht der
  Ausschnitt nach.
- Nachweis: `picture_in_picture_shows_only_the_video_of_a_page`, Zähltests in `video_area.rs`; Chrome mit nachgebauter
  Videoseite bei 100 und 125 % angesehen. YouTube selbst und echte GPU noch ungesehen.
- Alt+P, der Knopf und das violette Suchfeld fehlten in 0.75: Die Erweiterung war geändert, aber nicht neu gepackt.
  Jetzt gepackt, `test_umbra.sh` vergleicht das künftig. Nachgestellt: altes Profil mit Fassung 1.0 übernimmt die neue
  samt Kürzel und Knopf beim nächsten Start.

### 2026-12-25 · Eigene Zweige vor dem Einbauen auf dem PC testen (D-171)
- `ci.yml` schickt jeden Push zuerst an den PC, sonst testet GitHub; Forks nie. Ablauf: `packaging/pc-bau/README.md`.
- Nachweis: `warten.sh` mit nachgestelltem GitHub in 22 Fällen (aus, beschäftigt, gescheitert, abgebrochen …). Erster Update-Bau auf dem PC grün, 26 statt 29 Minuten bei GitHub (Kompilieren 1:48 statt 6:20,
  aber Pakete laden langsamer).

### 2026-12-25 · Dateien hängt nicht mehr, Passwortabfrage bleibt vorn (D-170)
- Einhängen, Auswerfen, Kopieren und Verschieben laufen im Hintergrund, Kopieren mit Balken und Abbrechen.
- Passwortfenster liegt über allem und nennt den Anlass auf Deutsch und Englisch.
- Nachweis: `fs-test` (offene Passwortfrage, Abbruch, Verschieben über Laufwerksgrenzen), `password_dialog_stays_on_top`,
  `dialog-test`; headless 4 GB kopiert und dabei Ordner gewechselt. Echte Hardware offen (KI-FILES-010).

### 2026-12-25 · Windows-Schicht auf Deutsch und Englisch (D-160)
- Meldungsfenster, Datei- und Ordnerauswahl, Fenstermenü, MSI/MSIX/Squirrel-Installation und cmd.exe folgen der Sprache.
- Nachweis: Test `messages_in_english_and_german`; alle Tests von nocta-pe laufen. Dialoge auf Englisch noch ungesehen.

### 2026-12-25 · Ganz Nocta auf Englisch (D-160)
- Einstellungen → System → „Sprache und Formate“ gilt ab der nächsten Anmeldung für Noctas eigene Oberfläche: Apps, Dock,
  Leiste, Startmenü, Insel, Widgets, Anmeldung, Meldungen, Boot-Manager, Installer, Umbra-Startseite, App-Namen.
- Die Suche in Einstellungen, Starter und Emoji-Liste findet deutsche und englische Wörter.
- Nachweis: Test `nocta-i18n::sources` (jeder Text hat eine englische Fassung); englische Sitzung headless angesehen.
  Auf dem echten PC noch ungesehen. Offen: KI-I18N-001.

### 2026-12-25 · Kreis unter jedem Finger auf dem Touchscreen (D-158)
- Jede Berührung zeigt einen Kreis, auch mehrere Finger und über allen Apps; Schalter „Berührungen anzeigen“.
- Nachweis: `every_finger_shows_a_dot_that_fades`; Aussehen headless auf hellem und dunklem Grund angesehen. Auf dem
  Framework Laptop 12 noch ungesehen.

### 2026-12-25 · „Um, what?“: in Umbras eigener Auswahl, Google-Links, Rand, Sprache
- Umbras Einstellungen → Suchmaschine → Ändern listet die eigene Suche (`nocta-ctl browser search offer`). Nachweis:
  echtes Chromium, dort hin und zurück gewechselt, auch mit einem Profil von 0.72; in der CI mit Debians Chromium.
- Google-Treffer der Form `/url?q=&url=…` führten ins Leere (Foto vom Nutzer), Verlauf des Suchfelds jetzt bis Violett.
- `nocta-session` übernimmt die Sprache aus /etc/default/locale, falls die Anmeldung sie nicht mitgibt.

### 2026-12-25 · Touchpad-Gesten, ab Werk aus (D-157)
- Eingabe & Geräte → Touchpad → „Touchpad-Gesten“, auch `nocta-ctl set touchpad_gestures on|off`: drei Finger zur Seite
  wechseln das Fenster, drei Finger hoch zeigen alle Fenster, Zoomen mit zwei Fingern bekommt die App.
- Nachweis: Test `touchpad_gestures_are_opt_in` (aus: nichts passiert; an: Wechsel, Abbruch, Übersicht, Tasten, Zoomen
  kommt beim Client an); Chromium bekommt das Zoomen nur bei eingeschaltetem Schalter. Echtes Touchpad offen (KI-INPUT-006).

### 2026-12-25 · Nocta-Symbol im App-Center
- `nocta-desktop.svg`: Mondsichel mit Stern wie im Boot-Manager, statt der Kachel mit „N“ auf der Update-Seite.
  Nachweis: echtes App-Center unter Xvfb mit nachgestelltem PackageKit. Auf dem echten PC noch ungesehen.

### 2026-12-26 · Touchpad: Tippen zum Klicken (D-186)
- Einmal tippen klickt, zwei Finger sind Rechtsklick. Ab Werk an, abschaltbar unter Eingabe & Geräte → Touchpad, auch
  `nocta-ctl set touchpad_tap on|off`.
- Nachweis: Speichern und Schalter headless (`config_lines`, `touchpad_scroll_direction_is_saved`). Das Tippen selbst
  braucht ein echtes Touchpad und ist offen (KI-INPUT-004).

### 2026-12-26 · Ein Regler fürs Scrollen (D-191)
- Eingabe & Geräte → „Scrollen“: eine Scrollgeschwindigkeit für Touchpad und Mausrad statt zwei Reglern; der Abschnitt
  Touchpad steht direkt darunter. `nocta-ctl set wheel_speed` entfällt, ein nur dort verstellter Wert wird übernommen.
- Der Schalter „Touchpad-Gesten“ zeigt jetzt den echten Stand (stand immer auf aus, weil `nocta-ctl state` ihn nicht meldete).
- Nachweis: `config_lines`, `touchpad_scroll_direction_is_saved`, Einstellungen headless. Echtes Touchpad offen (KI-INPUT-005).

### 2026-12-25 · Globale Scrollgeschwindigkeit (D-156)
- Eingabe & Geräte: Regler für Touchpad und Mausrad (25 bis 300 %), auch `nocta-ctl set scroll_speed|wheel_speed`.
  Programme scrollen beim selben Wischen jetzt ähnlich weit; vorher lag Faktor 16 dazwischen.
- Starterliste scrollt mit zwei Fingern nach Weg statt eine Zeile je Ereignis.
- Nachweis: Scrollweg in Chromium, Qt und GTK 3 gemessen, je unter Wayland und Xwayland; bei 50 % halbiert.
  Echtes Touchpad, Claude selbst und Firefox nicht geprüft (KI-INPUT-005).

### 2026-12-25 · Scrollrichtung invertieren mit Abbildung und Testfeld, Trennstriche in den Einstellungen
- Eingabe & Geräte → Touchpad: Schalter „Scrollrichtung invertieren“ (vorher „Wie Mausrad/Wie Handy“), bewegte Abbildung
  beider Richtungen mit Pfeilen, Testfeld mit endloser Seite (`Touchpad.qml`).
- Alle Seiten: Trennstrich neben jedem Gruppentitel, kräftigere Linien zwischen den Zeilen; Seitenleiste in Abschnitte geteilt.
- Nachweis: headless durchgeklickt, Testfeld über IPC `pointer` mit `"scroll"` (Werte wie von libinput). Echtes Touchpad
  weiter offen (KI-INPUT-004).

### 2026-12-25 · Eigene Suche in Umbra: „Um, what?“ (D-154)
- SearXNG als eingesperrter Benutzerdienst, Seiten im Nocta-Look; Suchmaschine wechselbar unter Einstellungen →
  Browser (eigene, DuckDuckGo, Google, Bing).
- Nachweis: `cargo test -p nocta-shell browser_search`; `tests/system/test_umbra_suche.sh` (Debians Python und
  Chromium: Fremde abgewiesen, Suche landet dort, Wechsel behält die Tabs); Boot-Test `suche=ok` (Socket weckt
  den Dienst, er sieht den Benutzerordner nicht). Auf dem echten PC noch ungesehen.
### 2026-12-25 · Weiche, formtreue Schrift (D-153)
- `nocta-text`: echter Vorschub, Unterschneidung und Drittelpixel für Leiste, Dock, Menüs, Titelleisten, Terminal
  und GDI-Text; Graustufen ohne Hinting für fremde Apps (Fontconfig, GSettings, GTK).
- Nachweis: Tests in `nocta-text` (Breite skaliert mit der Größe, Paare rücken zusammen, Lage auf Drittelpixel);
  Bilder aus dem headless-Compositor vorher/nachher; Chromium mit und ohne die Fontconfig-Regel verglichen.
  Firefox, GTK und echte Bildschirme noch ungesehen.
### 2026-12-25 · Umbra: Video als Bild-in-Bild (D-155)
- Knopf in der Leiste und Alt+P. Nachweis: `browser_video_window_floats_on_top_without_focus`; von Hand mit Chrome
  for Testing 159 im headless-Compositor: öffnen, zurückholen, ziehen, größer ziehen, Umbra minimieren.
### 2026-12-25 · Umbra: Adressleiste wie die Suche der Startseite (D-152)
- Zuerst durchsichtiges Glas, auf Wunsch jetzt deckend dunkel mit Verlauf von Türkis nach Violett im Feld und am
  Rand, auch ganz um die Vorschlagsliste. Vorher schien dort der Hintergrund durch und eine Lesezeichen-Pille lag darauf.
  Beim Tippen blieb an den Rundungen ein Rest von Chromiums eigenem Rand stehen (dicke, eckige Stelle), behoben.
  Nachweis: `browser_address_field_is_solid_with_gradient`, Bildschirmfotos mit Chrome for Testing 159
  bei Zoom 1, 1,25 und 2.
### 2026-12-25 · Bau-Helfer als VM unter Nocta (D-151)
- `packaging/pc-bau/einrichten.sh` statt Windows/WSL. Nachweis: `pc-bau-test.yml` legt die VM bei GitHub an, bis zur
  Anmeldung des Runners, hält sie an, startet und entfernt sie. Auf dem echten PC noch nicht gelaufen.
### 2026-12-25 · Änderungen gebündelt ausliefern (D-150)
- `sammeln.sh` wartet auf acht ruhige Minuten auf main, höchstens 20; Nachweis mit nachgebauten GitHub-Antworten.
### 2026-12-25 · Bau auf dem PC des Nutzers vorbereitet (D-149)
- `image.yml` gibt neue Stände von main zuerst an den PC, sonst baut GitHub. Einrichtung: `packaging/pc-bau/`.
- Nachweis: `warten.sh` gegen nachgebaute GitHub-Antworten (elf Fälle, u. a. PC aus, geht mitten im Bau aus,
  Bau rot, Paket kaputt); `einrichten.ps1` in PowerShell 7 mit nachgebautem WSL. Auf dem echten PC noch nicht
  gelaufen, Zeitgewinn unbekannt.
### 2026-12-25 · Scrollrichtung am Touchpad einstellbar
- Einstellungen → Eingabe & Geräte → Touchpad (nur mit Touchpad): „Wie Mausrad“ (Vorgabe) oder „Wie Handy“. Gilt sofort
  für alle Programme (libinput je Gerät), das Mausrad bleibt unberührt. Auch `nocta-ctl set touchpad_natural_scroll on|off`.
- Nachweis: `touchpad_scroll_direction_is_saved`; Auswahl headless in den Einstellungen durchgeklickt, Touchpad dabei
  nachgestellt. An einem echten Touchpad noch nicht geprüft (KI-INPUT-004).

### 2026-12-25 · Dock zeigt den Namen unter dem Zeiger
- Glasschild mit dem Namen neben der Kachel, an jedem Rand. Test `name_appears_under_the_pointer_and_leaves_with_it`.
### 2026-12-25 · Umbra, der Nocta-Browser (D-145)
- Chromium als eigene App: Tabs, Adressleiste und Lesezeichen aus Glas, aktiver Tab als schwebende Pille
  mit Farbverlauf, Lesezeichen als kleinere Pillen, Tabgruppen, DuckDuckGo, Startseite mit Bergen, Mond und
  Glas-Suche, matter Mond auf einer Kachel aus Nocta-Glas als Logo; Einstellungen → Browser.
- Nachweis: `browser_frame_becomes_glass`; Bildschirmfotos mit Chrome for Testing 159 im headless-Compositor
  bei Zoom 1, 1,25 und 2, auch ohne Fokus; Debians Chromium mit Web Store: `tests/system/test_umbra.sh` (CI).
  Nicht auf echter Grafikkarte gesehen (KI-BROWSER-001).
- Nebenbei: Dock, Starter und Alt+Tab laden PNG-Icons jetzt groß und verkleinern sie, bei Zoom über 100 %
  waren sie unscharf (`loads_png_and_svg_at_requested_size`).
### 2026-12-25 · Eingerastete Fenster als Gruppe (D-144)
- Nebeneinander eingerastete Fenster kommen mit Alt+Tab und Dock zusammen und minimieren zusammen; die
  Layout-Auswahl oben kommt nach 120 statt 400 ms. Nachweis: `snapped_windows_switch_and_minimize_as_a_group`,
  Bild bei 3440×1440 mit vier Terminals. Auf echter Hardware nicht geprüft.
### 2026-12-25 · Rechtsklick-Menüs im Nocta-Look (Design-Thread)
- GTK-3-Thema „Nocta“ und Firefox-Menüstil, beide aus den Tokens erzeugt (D-142). GTK 3
  (gtk3-widget-factory) und Electron-Menüs headless geprüft. Firefox ließ sich im Container nicht
  installieren: Stilvorlage und Autoconfig sind ungeprüft, bis jemand es am echten Rechner ansieht.
- Firefox nimmt die Systemsprache (`intl.locale.requested` leer).
### 2026-12-25 · Dateien ziehen, Strg+C und Strg+V zwischen Apps (D-138)
- Dateien lassen sich im Dateimanager auf Ordner, Seitenleiste und Pfad ziehen, in ein anderes Fenster und in
  andere Apps, nativ wie über Xwayland, und von dort zurück. Stehenbleiben über einem Ordner öffnet ihn.
- Strg+C/X/V im Dateimanager nutzt die gemeinsame Zwischenablage, also auch zu anderen Apps hin und von ihnen.
- Langes Drücken mit der Maus öffnete ungewollt das Kontextmenü; das gilt jetzt nur für den Finger. Ein über
  Laufwerke verschobener Verweis auf einen Ordner hätte den Ordner geleert; behoben.
- Nachweis: `tests/system/test_dnd.py` in der CI (13 Fälle, echter Dateimanager gegen GTK 3 nativ und über X11,
  auch 2 MiB am Stück); von Hand mit Chromium 159 nativ und über X11, Ziehen und Einfügen, mit und ohne
  Dateiportal. Auf echter Hardware nicht geprüft.
### 2026-12-25 · Dialoge bleiben über ihrem Fenster (Design-Thread)
- Compositor: Dialoge (xdg_toplevel.set_parent, und der Dateidialog von Nocta, der zum beim Öffnen
  fokussierten Fenster gehört) öffnen mittig über ihrem Fenster. Ein Klick auf das Fenster hebt es
  samt Dialog an und gibt dem Dialog den Fokus; das Fenster bleibt sonst gesperrt (Electron).
  Andere Fenster bekommen weiter Eingaben. Headless mit Electron + App-Center geprüft.
### 2026-12-25 · Zwischenablage-Verlauf kompakter
- Bilder klein links, Text daneben: sechs bis sieben Bilder oder noch mehr Texte auf einen Blick (vorher keine zwei
  Bilder). Nachweis: `tests/system/test_clipboard.sh`, headless bei 100 und 200 % angesehen.
### 2026-12-25 · Leistung: Vollbild direkt, Vorrang, billigeres Glas (D-139)
- Unter einem Vollbild wird nichts mehr gezeichnet, das Spielbild darf ohne Kopie auf den Bildschirm
  (nicht bei NVIDIA, KI-PERF-001);
  Nocta hat Vorrang auf Grafikkarte und Prozessor; Glas und Lichtkante brauchen weniger Speicher.
- Nachweis: `fullscreen_pauses_covered_windows_and_brings_them_back`, `rim_parts_match_the_whole`,
  `priority::tests`. Bildvergleich vorher/nachher mit zwei Fenstern: kein Pixel anders. Gemessen mit
  Software-Rendering: Fenster ziehen rund 510 → 395 ms Hauptthread für 75 Bilder, Vollbild 2,8 → 2,1 ms
  je Bild, verdeckte App 240 → 50 ms in 8 s. Auf NVIDIA nicht gemessen (KI-PERF-001).
### 2026-12-25 · App-Center: Logos für Windows-Treffer (Design-Thread)
- Windows-Treffer zeigen das Symbol der Herstellerseite (homepage aus nocta-winget, PR 41):
  `nocta-ctl icons site|url …` (brand::icon_for_url: apple-touch-icon/Manifest, bei github.com das
  Profilbild des Besitzers, Fehlschläge einen Tag gemerkt), apps/store/siteicons.h lädt im Hintergrund.
  Headless mit Ersatzkatalog geprüft (GitLab-Logo erscheint); GitHub-Profilbilder sind im Container
  gesperrt, also dort nicht gesehen. Bestehende Kataloge füllen homepage erst nach `nocta-winget update`.
### 2026-12-25 · Zwischenablage-Verlauf zeigt Bilder (D-136)
- Super+V zeigt Bilder ganz und groß, kopierte Dateien mit Namen (eine Bilddatei mit Vorschau), Text bis
  drei Zeilen. Bilder über 5 MB fielen vorher ganz aus dem Verlauf, jetzt bleiben sie vollständig.
- Nachweis: `tests/system/test_clipboard.sh` (Bild über 5 MB kommt nach Super+V und Enter Byte für Byte
  zurück, Datei als text/uri-list), Einheitentests in clipboard.rs und clipview.rs; headless bei 100 und
  200 % angesehen, Übernahme aus echtem cliphist. Auf echter Hardware nicht geprüft.
### 2026-12-24 · Spiele flüssiger, Vollbild von Proton-Spielen (D-137)
- Neue App-Bilder warten nicht mehr auf den 16-ms-Takt; Proton-Spiele starten im echten Vollbild auf dem
  verlangten Bildschirm, Leiste und Dock treten zurück.
- Nachweis: `pacing::tests` (Simulation), `tests/x11_games.rs` (schlägt ohne die Änderung fehl). Auf
  NVIDIA-Hardware und mit einem echten Proton-Spiel nicht geprüft (KI-GAME-001).
### 2026-12-25 · Dateiauswahl für andere Apps im Nocta-Look (Design-Thread)
- D-135: nocta-portal beantwortet FileChooser mit dem neuen Dialog aus Dateien (Öffnen, Speichern,
  Ordner). Headless mit Electron nachgewiesen (Öffnen mit zwei Dateien, Speichern). Tests
  nocta-portal files::tests. Mit der echten Claude-App noch nicht auf Hardware gesehen.
### 2026-12-24 · Bildschirm und Fenster teilen (D-134)
- In Discord und allen anderen Apps scheiterte die Freigabe immer. Jetzt fragt ein eigenes Fenster mit
  Vorschaubildern, welcher Bildschirm oder welches Fenster geteilt wird.
- Nachweis: `tests/system/test_screencast.sh` (beide Arten, verdecktes Fenster, Abbrechen, Fenster
  schließen beendet die Freigabe) in der CI, mit Software- und GLES-Zeichenweg; von Hand mit Chromium per getDisplayMedia, auch Breitbild und
  Zoomwechsel während der Freigabe. Mit echtem Discord und am echten PC nicht geprüft.
### 2026-12-24 · Zoom je Bildschirm (D-132)
- Einstellungen → Anzeige → Bildschirm wählen → „Zoom“, 50 bis 300 %, gilt sofort und nur für diesen
  Bildschirm (Leiste, Dock, Fenster, Text). Ersetzt die gemeinsame „Skalierung“. Auf der Kommandozeile:
  `nocta-ctl outputs zoom DP-1 1.25`. Unter 100 % zeichnen Apps seit D-233 doppelt so fein.
- Nachweis: `zoom_applies_to_one_screen_only` (mit echtem Dock, Speichern, Wiederanstecken),
  `window_gets_the_zoom_of_its_screen_and_stays_there`, `neighbours_stay_neighbours_when_one_changes_size`,
  `crowded_or_torn_layouts_are_put_together`; in den Einstellungen headless mit 2560×1080 und 1920×1080
  durchgeklickt. Auf echter Hardware nicht geprüft.

### 2026-12-24 · Passwortfenster nicht mehr abgeschnitten
- Auf dem PC des Auftraggebers war „Authentifizierung“ nur 80 px hoch (Passwortfeld und Knöpfe fehlten). Mindest- und
  Höchsthöhe hingen an der Höhe selbst; unter Qt 6.8 ist die Inhaltshöhe vor dem Anzeigen noch 0, dabei blieb es dann.
  Die Grenzen kommen jetzt nur noch aus dem Inhalt, das Fenster wächst auch bei langem Anlass mit.
- App-Center: statt „Changelog for this version is not yet available“ steht dort der deutsche Hinweis.
- Nachweis: `dialog-test` (Qt 6.4, offscreen und als Wayland-Fenster im Headless-Compositor, vorher rot), dieselben Schritte
  von Hand mit Qt 6.8.2 (vorher 48 px Inhalt, jetzt 267). Am echten PC noch nicht bestätigt.
### 2026-12-24 · Boot-Manager zeigt keine gelöschten Systeme mehr (D-110)
- Auf dem PC des Auftraggebers stand Garuda im Menü, obwohl es gelöscht ist: Sein GRUB liegt noch auf der EFI-Partition,
  ohne grub.cfg daneben. Die gesuchte Dateisystem-UUID wird jetzt auch aus grubx64.efi selbst gelesen.
- Einstellungen → Boot-Manager → „Im Menü anzeigen“ blendet andere Systeme von Hand aus.
- Nachweis: `tests/boot/run.py` (20 Startfälle, neu `geloeschtes-system`, `verschluesseltes-system`),
  `cargo test -p nocta-boot -p nocta-sysconf`. Am echten PC noch nicht bestätigt.
### 2026-12-24 · Dock direkt am Dock bearbeiten (D-119)
- Kacheln jederzeit mit der Maus verschieben; eine laufende App wird beim Ablegen angeheftet. Zwei Platzhalter: fest und
  „Freier Platz“, der ein gestrecktes Dock füllt (bei zweien steht die Mitte genau mittig).
- Rechtsklick → „Dock bearbeiten“: Tafel zum Hinzufügen (Klick oder ins Dock ziehen), × zum Entfernen, Größe, Rand,
  Strecken, Ausrichtung, Verstecken. Die Seite in den Einstellungen kennt die Platzhalter auch.
- Nachweis: Test `tiles_are_dragged_and_edited_right_in_the_dock` (echter Zeiger gegen den Compositor), Unit-Tests in
  `dock.rs` und `dock_edit.rs`, Bildschirmfotos headless. Auf echter Hardware noch nicht gesehen (KI-SHELL-008).
### 2026-12-24 · Dock verschwand, wenn sich ein Monitor kurz ab- und wieder anmeldet
- Gemeldet vom echten PC (DP-3 Hauptbildschirm, kein Dock). Nachgestellt: Der Compositor löschte den `wl_output` sofort.
  Wer ihn gerade band, verlor die ganze Verbindung („Invalid binding“). Das traf jedes Programm, nicht nur das Dock. Ob
  genau das auf dem PC passiert ist, zeigt erst sein Sitzungsprotokoll.
- Behoben (zugleich mit Super+P): Bildschirme werden erst abgemeldet und später gelöscht. Test `dock_survives_a_flapping_screen` (vorher rot).
- Neu: `/usr/lib/nocta/keep` startet Leiste, Dock, Widgets und Mitteilungsdienst nach einem Absturz neu (von Hand geprüft).
### 2026-12-24 · Hintergrundbild einstellbar (D-130)
- Einstellungen → Hintergrund: eigenes Bild (JPG, PNG, WebP), sechs mitgelieferte, für alle oder je
  Bildschirm, füllen oder ganz zeigen, Ausschnitt verschiebbar. Dazu Rechtsklick auf den Schreibtisch
  („Hintergrund ändern …“) und in Dateien auf ein Bild („Als Hintergrund festlegen“). Der Sperrbildschirm zieht mit.
- Rechenzeit bei 3440×1440 im eigenen Thread (4 Kerne ohne Grafikkarte): 0,15 s (Glasshaus) bis 1,1 s (Nordlicht).
- Nachweis: `own_picture_per_screen_switches_live_and_falls_back`, `pictures_are_never_stretched`,
  `late_result_of_an_older_choice_is_not_shown`, `bright_backdrops_are_calmed_dark_ones_untouched`;
  Bedienung headless mit 3440×1440 und 1920×1080 durchgeklickt. Auf echter Hardware nicht geprüft.

### 2026-12-24 · Fensterschatten und Glas bei Skalierung über 100 %
- Bei jeder Skalierung außer 100 % zeigten auf der GPU erzeugte Texturen (Fensterschatten, Glas der Titelleiste) nur ihre obere linke Ecke, vergrößert: Schatten mit sichtbarer Kante und am falschen Platz, Glas grob. Ursache: `texture_element` gab keine Quelle an, smithay nimmt dann die logische Zielgröße. Jetzt ist die ganze Textur die Quelle.
- Nachweis: Test `texture_element_uses_whole_texture_when_scaled`, dazu `composed_shadow_matches_cpu` (gestreckter Schatten GPU = CPU, einfach und doppelt); Headless-Bilder bei 150 % vorher und nachher verglichen. Auf dem echten PC noch ungesehen.

### 2026-12-24 · Zwei Bildschirme: Glas nicht mehr bei jedem Bild neu, schnellerer Sitzungsstart (D-100)
- Gemessen headless (Pixman, 1280×800 und 1024×768, zwei Fenster, 4 s Mausbewegung): 34 Bilder mit
  68 Glas-Aufnahmen → 316 Bilder mit 2. Auf der echten NVIDIA-Karte noch nicht gemessen.
- Hintergrund wird auf allen Prozessorkernen gerechnet; er hielt das erste Bild bei 3440×1440 rund 0,4 s auf.
- Nachweis: `second_output_keeps_window_glass_cached`.

### 2026-12-24 · Super+P schaltet Bildschirme um (D-112)
- Karte mit „Nur Hauptbildschirm“, „Duplizieren“, „Erweitern“, „Nur zweiter Bildschirm“: Super halten und P tippen,
  loslassen übernimmt; oder einmal Super+P und mit Pfeilen, 1–4, Eingabe oder Maus wählen. Kürzel änderbar, Auswahl auch
  unter Einstellungen → Anzeige und mit `nocta-ctl project`.
- Von selbst zurück, wenn kein Bild ankommt, niemand antwortet oder der Bildschirm abgezogen wird.
- Behoben: Offene Qt-Apps (z. B. die Einstellungen) konnten abstürzen, wenn ein Bildschirm verschwand.
- Nachweis: acht Tests in `tests/headless.rs`, Unit-Tests in `projection.rs` und `mirror.rs` (auch GLES), Bildschirmfotos
  headless. Auf echter Hardware noch nicht gesehen (KI-COMP-023).
### 2026-12-24 · Startmenü auf der Super-Taste (D-131)
- Super antippen öffnet ein Startmenü: angeheftete Apps, alle Apps, Suche beim Lostippen, Einstellungen, Sperren und
  Ein/Aus mit Neustart. Rechtsklick heftet an, löst und legt ins Dock; angeheftete Apps lassen sich ziehen.
- Ort unter Einstellungen → Dock → „Startmenü öffnen“ oder `nocta-ctl start position dock|left|right|center`. Liegt das
  Dock an der Seite, geht es daneben auf.
- Tasten direkt nach Super gehen nicht mehr verloren, auch wenn das Menü noch startet. Kürzel mit Super, Ziehen mit
  Super und Strg+Super öffnen nichts.
- Nachweis: `tests/start_menu.rs` (3 Tests mit echtem `nocta-launcher`), Unit-Tests in `start.rs`, Bildschirmfotos
  headless mit Dock unten, links und rechts sowie bei 800×480. Auf echter Hardware noch nicht gesehen (KI-SHELL-009).
- Behoben: Super+Q, Einrasten und Minimieren taten nichts, solange im Fenster ein Menü oder eine Klappliste offen war
  (`super_q_closes_the_window_under_an_open_list`).

### 2026-12-24 · Touch, Drehung, Stift und Bildschirmtastatur (D-101)
- Finger, Stift, automatische Drehung im umgeklappten Zustand und eigene Bildschirmtastatur im Compositor;
  Einstellungen → Eingabe & Geräte → „Touch und Stift“ (nur mit Touchscreen); Dateimanager: lange drücken = Menü.
- Nachweis: `cargo test -p nocta-compositor --test touch` (12 Tests mit echtem Wayland-Client). Von Hand headless:
  Tastatur erscheint und tippt „hOö“ in Qt 6.8.2, GTK 3 und GTK 4; Terminal, Dateien, Einstellungen, hochkant.
- Ein verstecktes Dock kommt beim Wischen vom Rand und bleibt, bis man woanders tippt (`tests/dock.rs`).
- Auf dem Framework Laptop 12 noch nicht getestet (KI-INPUT-003).

### 2026-12-24 · App-Center: Flathub- und Windows-Treffer mit Symbol und Installieren-Knopf (Design-Thread)
- WinPage: Zeilen mit AppIcon, Kurzbeschreibung (summary) und InstallButton direkt in der Zeile;
  Details weiter per Klick. nocta-flatpak liefert `icon` aus den lokalen Flathub-AppStream-Daten
  (Test icon_from_local_appstream). Headless mit Ersatz-nocta-flatpak geprüft; mit echtem Flathub
  noch nicht (kein Zugang im Container). Windows-Treffer: summary/icon fehlen noch in nocta-winget
  search (Windows-Thread angefragt), dort Herausgeber und Buchstabe.
### 2026-12-24 · Dock und Leiste frei einstellbar, auch auf mehreren Bildschirmen (D-104)
- Behoben: Das Dock zieht mit, wenn ein anderer Bildschirm zum Hauptbildschirm wird. Offene Einstellungen erschienen im
  Dock als „Erste Schritte“, weil beide dasselbe Programm starten.
- Neu: Dock nur auf dem Hauptbildschirm, gespiegelt oder je Bildschirm eigen; Größe, Rand, Ausrichtung, Strecken,
  Verstecken (immer oder nur bei Bedarf), Fenster neben, unter oder über dem Dock, Widgets (Starter, Uhr, Wetter, Medien,
  Timer, Auslastung, Papierkorb). Die Leiste kann sich verstecken. Seite „Dock“ in den Einstellungen.
- Maximierte und eingerastete Fenster passen sich an, wenn sich der freie Platz ändert.
- Nachweis: `crates/nocta-compositor/tests/dock.rs` (echtes Dock, zwei Bildschirme), Unit-Tests in nocta-shell,
  Bildschirmfotos headless. Auf echter Hardware noch nicht gesehen (KI-SHELL-008).
### 2026-12-24 · App-Center: ganze Seite scrollt, schöne Debian-Einträge, Azahar (Design-Thread)
- Entdecken: Beliebt und Empfohlen scrollen gemeinsam, nur die Suche bleibt oben; Updates-Kopf
  scrollt mit. Doppelte Einträge (OBS, GIMP) unter Empfohlen ausgeblendet.
- D-087: AppStream-Namen, deutsche Beschreibungen und Logos für Debian-Pakete; Test appstream-test.
  Headless mit echtem PackageKit (Ubuntu-Container) geprüft: Audacity, Inkscape, Kdenlive, Krita,
  LibreOffice, Thunderbird, VLC mit Logos. Auf Debian trixie noch nicht auf Hardware gesehen.
- Azahar (Flathub org.azahar_emu.Azahar, Manifest im Flathub-Repo geprüft) unter Beliebt.
### 2026-12-24 · Hänger beim Öffnen, bei Super und beim Überfahren; Flackern angehefteter Fenster (D-100)
- Messung vorher → nachher, 3440×1440, Software-GL ohne Grafikkarte, längster Stillstand der Hauptschleife:
  maximiertes Fenster öffnen 1579 → 255 ms, Starter 1176 → 256 ms, kleines Fenster 305 → 52 ms,
  Einstellungen überfahren 179 → 25 ms (Glasaufnahmen dabei 60 → 0). Auf der echten NVIDIA-Karte noch nicht gemessen.
- Zeigerbewegung allein löst ein Bild aus; verlorene VBlanks und Zeichenfehler lassen das Bild nicht mehr stehen.
- Angeheftete Fenster flackern nicht mehr, wenn dahinter ein Fenster gezogen wird.
- Glas an Leiste und Dock mischt am Bildschirmrand keine Farben vom gegenüberliegenden Rand mehr ein.
- Vollbild auf einem kleineren zweiten Bildschirm malte seine schwarzen Balken auch über den ersten; jetzt nur über den eigenen.
- Neu: Einstellungen → System → Diagnose (Grafiktreiber, „Bericht erstellen“), `nocta-ctl report`.
- Nachweis: `pointer_motion_alone_draws_new_frames`, `gles_moving_pointer_reads_nothing_back_until_window_closes`,
  `pinned_window_stays_on_top_during_drag`, `stretched_shadow_equals_full_raster`, `belly_strip_equals_full_body`,
  `fullscreen_on_second_output_leaves_first_visible`.

### 2026-12-24 · Bildschirmfoto: abgedunkelt, Auswahl hell; Ruckeln nachgemessen
- Beim Auswählen wird alles dunkler, hell bleibt nur Ausschnitt, Fenster, Bildschirm oder freie Form.
  Fotos bleiben pixelgleich mit dem Bild vom Tastendruck (Pixman mit zwei Bildschirmen, GLES bei 100 %
  und 150 %).
- Gemeldet: beim Auswählen 0,5 Bilder/s am echten PC. Mit dem Stand von PR 20 genau so nachgestellt
  (3440×1440 + 2560×1440, headless): Zeigerbewegung forderte kein Bild an, und im Standbild bewegt
  sich sonst nichts. D-100 behebt es: 124 Bilder/s, beim Ziehen mit Abdunkelung 67 (Software-Rendering).
  Einfrieren beider Bildschirme: 125 ms. Test in `shot_selection_gets_frozen_windows_…` ergänzt.

### 2026-12-24 · Auswahlleiste beim Bildschirmfoto (D-111)
- Super+Umschalt+S: Leiste oben mit Ausschnitt, Fenster, Ganzer Bildschirm (bei mehreren: Ein
  Bildschirm / Alle Bildschirme) und Freie Form. Tasten 1–5 und Tab wählen, Esc oder Rechtsklick
  bricht ab. Die Leiste wandert mit dem Zeiger auf den anderen Bildschirm und ist beim Ziehen weg.
- Nachweis: `shot_selection_gets_frozen_windows_and_the_pointer_without_motion`, fünf Tests in
  `shot.rs`; Durchlauf mit echtem grim (Pixman mit zwei Bildschirmen, GLES bei 100 % und 150 %): Fotos
  pixelgleich mit dem Bild vom Tastendruck, Leiste nie darauf. Auf echter Hardware (DRM) nicht geprüft.

### 2026-12-24 · Bildschirmfoto hält alle Bildschirme an (D-103)
- Ab dem Tastendruck stehen alle Bildschirme, das Foto enthält genau diese Pixel; gedrehte
  Bildschirme werden unter DRM jetzt in richtiger Ausrichtung aufgenommen.
- Nachweis: zwei neue Tests in `tests/everyday.rs`; Durchlauf mit echtem slurp/grim und einem
  Terminal mit Dauerausgabe (Pixman mit zwei Bildschirmen, GLES mit 3440×1440): Foto pixelgleich mit
  dem Standbild, Esc bricht ab, danach läuft das Bild weiter. Auf echter Hardware (DRM) nicht geprüft.

### 2026-12-25 · XML-Leser für Windows-Programme (Windows-Thread)
- xmllite.dll mit IXmlReader, dazu Funktionen der C-Laufzeit mit Gebietsschema (`_l`). OneNote startet damit das Windows App
  SDK durch und fragt als Nächstes nach Direct3D und Direct2D (KI-PE-075).
- Nachweis: `modern_runtime` (64 und 32 Bit), Unit-Tests in xmllite.rs.

### 2026-12-25 · Startbedarf moderner Windows-Programme (Windows-Thread, D-161)
- WinRT-Klassen aus dem Manifest, HSTRING-Aufbau wie C++/WinRT, veröffentlichte MSI-Komponenten, Domainnamen und
  Normalformen, ausführliche Angaben zum Aktivierungskontext, `_o_`-Namen der C-Laufzeit. Behoben: Die geratenen
  Ordinalzahlen 162 bis 166 der msi.dll waren falsch, jetzt gilt Microsofts Importbibliothek.
- OneNote lädt damit das Windows App SDK und scheitert erst am fehlenden XML-Leser (KI-PE-075).
- Nachweis: `modern_runtime`, `msi_dll_and_msiexec_from_programs` (64 und 32 Bit), Unit-Tests in hstring.rs und winrt.rs;
  OneNote von Hand in der Wegwerf-Umgebung mit nachgebildeter Installation und Platzhaltern für noch Fehlendes.

### 2026-12-25 · OneNote geprüft, erste Startlücken geschlossen (Windows-Thread)
- Microsofts aktuelles OneNote (16.0.20729) lädt alle Programmteile und startet, bricht aber beim Aufbau der Oberfläche ab,
  weil Direct2D fehlt. Der Installer kommt über den fehlenden Office-Dienst nicht hinaus (KI-PE-075).
- Behoben: Kindprozesse mit nur einem umgelenkten Strom starten jetzt; dazu kleine Funktionen aus psapi, ucrt und msi.
- Nachweis: `office_start`, `msi_dll_and_msiexec_from_programs`; OneNote von Hand in der Wegwerf-Umgebung, die
  Programmdateien direkt aus Microsofts Verteilstrom, ohne die Virtualisierungsschicht von Office.
### 2026-12-25 · Nur noch eine Reihe Fensterknöpfe bei Windows-Programmen (Windows-Thread, D-122)
- ChatGPT, Claude und DesignCraft zeigen nur noch ihre eigenen Knöpfe, mit Schatten und runden Ecken von Nocta.
- Behoben: Maximieren in ChatGPT tat nichts, weil jeder Klick auf die eigenen Knöpfe doppelt wirkte.
- Fenster mit eigener Titelleiste behalten ihre runden Ecken jetzt auch maximiert (auch bei Linux-Apps).
- Nachweis: `own_title_bar` erweitert; von Hand headless mit den drei Programmen (maximieren, zurück, minimieren).
### 2026-12-25 · ChatGPT nimmt die Anmeldung aus dem Browser entgegen (Windows-Thread)
- Auf dem Haupt-PC des Nutzers endete die Anmeldung mit „Verbindung fehlgeschlagen“: Der kleine Anmeldeserver der App
  stürzte bei der ersten Verbindung ab, weil Nocta keine Sockets verdoppeln konnte (WSADuplicateSocket).
- Dazu behoben: Ein zweiter Versuch kurz danach fand den Port noch belegt, und select verschluckte abgelehnte Verbindungen.
- Nachweis: `netz_und_shell` in 64 und 32 Bit; der echte Anmeldehelfer aus dem Paket gegen einen nachgestellten
  Anmeldeserver (Rückleitung, Zugangsdaten über HTTPS). Mit OpenAI selbst nicht geprüft.
### 2026-12-24 · Windows-Programme verlieren keine frühen Tasten mehr (Windows-Thread)
- War ein Programm beschäftigt, gingen Tasten nach einem Klick ins alte Fenster statt ins angeklickte Textfeld. Ihr Ziel
  steht jetzt wie unter Windows erst fest, wenn das Programm sie abholt.
- Nachweis: `win32_controls_and_message_box` staut Klick und Tasten absichtlich (vorher rot, jetzt grün, 64 und 32 Bit).
### 2026-12-24 · Go-Programme laufen, Threads lassen sich anhalten (Windows-Thread, D-121)
- Oh My Posh (in Go geschrieben) läuft. Ein Go-Testprogramm besteht Dateien, Netz, Unterprozesse, 2000 Go-Routinen,
  Ausnahmen und Speicherbereinigung trotz Endlosschleife, in 64 und 32 Bit.
- Neu: SuspendThread samt Registern, Fortsetzungs-Handler, die Seite KUSER_SHARED_DATA, Ordnerinhalt über das Handle.
- Behoben: Ein Thread verlor sein Objekt, wenn das Programm sein Handle früh schloss; GetLastError-Wert steht in 32 Bit
  jetzt im TEB; Ausnahmen brauchen vor den vektorisierten Handlern kaum noch Stapel.
- App-Center: Windows-Treffer mit Kurzbeschreibung (nach dem nächsten Aktualisieren der Liste), MSIX-Pakete installierbar.
- Nachweis: `language_runtimes`, alle Tests in 64 und 32 Bit; Go und Oh My Posh von Hand in der Wegwerf-Umgebung.
### 2026-12-24 · MSIX-Pakete per Doppelklick installieren (Windows-Thread, D-120)
- Das offizielle ChatGPT-Paket (855 MB) ist mit einem Klick eingerichtet, steht im Starter, startet und lässt sich wieder
  entfernen. Ein verändertes Paket lehnt Nocta ab.
- Neu: Signaturen von MSIX-Paketen, ZIP64, Zertifikate aus dem Microsoft Store, Microsofts Wurzeln von 2010 und 2011.
- Nachweis: Modultests in `msix`, `appchain`, `authenticode`; von Hand headless mit dem echten Paket.
### 2026-12-24 · ChatGPT für Windows startet bis zur Anmeldung (Windows-Thread, D-079)
- Das offizielle Paket (Chrome 159) öffnet sein Fenster, zeigt die Anmeldeseite mit richtigen Schriften und reagiert auf
  Klicks. Ein zweiter Start gibt an das laufende Programm ab. Anmelden ist ungeprüft (KI-PE-074).
- Neu: eigene COM-Klassen und Wohnungen, Laufwerksnamen (`\\?\Volume{…}`), Zahlenformate, Abbilder über ntdll,
  Namensauflösung mit GetAddrInfoEx, UDP in Stücken, IDWriteFontFace3; rund 220 Funktionen melden „nicht unterstützt“.
- Behoben: Fenster wuchs, wenn ein Programm die Titelleiste während SetWindowPos aus dem Stil nahm; Sprungstellen für
  32 Bit räumten bei gemeinsam genutzten Methoden die falsche Zahl Argumente ab; SAFEARRAY las in 64 Bit am falschen Platz.
- Nachweis: `chromium_start`, `directwrite_fonts` (64 und 32 Bit), von Hand headless mit dem echten Programm.
### 2026-12-24 · Zeigerfarben (Design-Thread)
- Eingabe & Geräte → Zeigerfarbe: Nocta, Weiß, Schwarz, Hoher Kontrast, eigene Farbe (8 Vorschläge
  oder #RRGGBB). `color=` in ~/.config/nocta/pointer, `nocta-ctl set cursor_color`. Gilt sofort für
  den selbst gezeichneten Zeiger und den Wackel-Zeiger (headless geprüft: schwarz/weiß, rot);
  das XCursor-Theme nocta-zeiger wird in ~/.local/share/icons neu geschrieben (Datei geprüft: rot),
  Apps mit eigenen Zeigerbildern übernehmen es beim nächsten Start.
- Fix: gespeicherte Wackel-Empfindlichkeit galt erst nach einer Änderung, jetzt schon beim Start.
### 2026-12-24 · Wackel-Zeiger, runde Hover-Füllung, Dunkelmodus für fremde Apps (Design-Thread)
- Zum Finden schütteln erst ab dem 3. Hin und Her (je Achse gezählt), Regler 2–6 in Eingabe & Geräte.
- „Öffnen“ im App-Center und Bildschirmkacheln: Hover-Füllung bleibt in der Rundung.
- D-086: Portal meldet `prefer-dark`; Umschalter unter Anzeige → Erscheinungsbild. Electron
  folgt nachweislich live (siehe D-086). Mit der echten Claude-App noch nicht auf Hardware geprüft.
### 2026-12-24 · Alle 18 ArtCraft-Apps als Windows-Programme installiert (Windows-Thread, D-078)
- Die offizielle Windows-Fassung des ArtCraft Launchers läuft, lädt alle 18 ArtCraft-Apps, prüft Signatur und Sperrlisten und
  installiert sie. Jede App startet bis zum Hauptfenster (von Hand headless, Software-Vulkan).
- Neu: Signaturen von .msi-Dateien, Zugangsdaten-Speicher (Cred*), Dateilisten (HDROP), Vulkan als Vorgabe für wgpu.
- Behoben: Sperrlisten kamen von Microsofts Servern nie an, weil die HTTP/1.0 ablehnen; jetzt HTTP/1.1.
- Nachweis: `stored_credentials` (64 und 32 Bit), `signatures_with_own_certificates`, `microsoft_root_is_the_published_one`.
### 2026-12-24 · Grafischer Boot-Manager (D-110)
- `nocta-boot`: UEFI-Programm im Nocta-Look mit Kacheln je System, Countdown, sicherem Modus, BIOS, Neustart, Ausschalten;
  Bedienung per Tastatur, bis 3440×1440 geprüft. Seite „Boot-Manager“ in den Einstellungen (Standard-System, Countdown,
  ohne Timer, überspringen, nur beim nächsten Start, Animationen, schlichtes Menü).
- Kommt per Update auf installierte Systeme und mit dem Installer auf neue.
- Nachweis: `tests/boot/run.py` (18 Startfälle in QEMU mit OVMF, darunter Absturz, fehlendes systemd-boot, BitLocker mit
  TPM), `tests/system/test_boot_menu.sh`, `cargo test -p nocta-boot -p nocta-sysconf -p nocta-install`; im Image-Test
  `dualmenu`, `freemenu`, `esp2menu`. Auf echter Hardware noch nicht geprüft.
### 2026-12-24 · Steam für Windows zeigt sein Anmeldefenster (Windows-Thread, D-076, D-077)
- Der echte Steam-Installer und die Selbstaktualisierung laufen durch, der Steam-Dienst wird eingerichtet und gestartet,
  das Anmeldefenster bleibt stabil und nimmt Tastatur und Maus an. Anmelden ist ungeprüft (KI-PE-071).
- Neu: Windows-Dienste, echte Prüfung von Authenticode-Signaturen, Threadvorrat und Zeitgeber-Warteschlangen, Registry
  über ntdll, mitgebrachte Schriften, Farbverläufe, Auskünfte über Netzwerkkarten und Arbeitsgruppe.
- Behoben: GetClassInfoEx schrieb alle Felder vier Byte zu weit und überschrieb Speicher des Programms.
- CEF-Programme (Steam) bekommen denselben Schutzzaun um ihre Seitenprozesse wie Electron (D-072).
- Nachweis: `windows_services`, `thread_pool`, `system_parts` (64 und 32 Bit), `signatures_with_own_certificates`,
  `finds_browsers_and_their_pages`; Steam von Hand in einem Wegwerf-Home.
### 2026-12-24 · Windows-Programme bekommen HTTPS vom System (Windows-Thread, D-075)
- secur32 bietet jetzt Schannel als Client: TLS 1.2 und 1.3 über rustls, ALPN, Schlüsselwechsel, ordentliches Beenden. Falscher Name, fremde Wurzel, abgelaufene und gesperrte Zertifikate werden abgelehnt. Test `schannel_tls_client` gegen `openssl s_server`, 64 und 32 Bit.
- crypt32 und Schannel fragen auf Wunsch Sperrlisten ab und heben sie auf.
- Das echte curl für Windows holt eine Seite von pypi.org (mit `--ssl-no-revoke`, weil die Testumgebung die Sperrlisten nicht erreicht).
- Eine wartende Pipe-Instanz lässt sich vererben. Vorher drehte Chromiums Absturzmelder in jedem Electron-Programm auf einem Prozessorkern im Kreis und blieb nach dem Beenden übrig; mit Claude 0.14.10 geprüft. Test `inherited_pipe_server`.

### 2026-12-24 · Windows-Programme teilen sich Mutexe, Events, Semaphoren und Speicher (Windows-Thread, D-074)
- Benannte Objekte gelten für alle Programme des Benutzers; namenlose lassen sich vererben und verdoppeln.
- Neu: CreateEventEx, CreateMutexEx, CreateSemaphoreEx. SECURITY_ATTRIBUTES und bInheritHandle gelten jetzt auch hier.
- Nachweis: `objects_shared_between_processes` (64 und 32 Bit; 400 Läufe unter Last ohne Fehler), Claude 0.14.10
  startet damit und meldet keine nicht vererbbaren Handles mehr.
### 2026-12-24 · Claude lässt sich mit dem echten Installer einrichten (Windows-Thread, D-072, D-073)
- Setups der Bauart Squirrel richtet nocta-run ohne .NET ein, samt Verknüpfungen, Ereignissen und Deinstallieren.
- Electron-Programme starten ohne `--no-sandbox`; Seitenprozesse sehen weder Dateien des Benutzers noch das Netzwerk.
- Behoben: Ende einer Pipe kam bei Node als „read UNKNOWN“ an; Absturz des Fehlermelders (NtSuspendProcess);
  FindWindow fand Nachrichtenfenster anderer Prozesse nicht, deshalb startete Claude zweimal.
- Nachweis: `squirrel_setup` und `window_messages_between_processes` (64 und 32 Bit),
  `fence_keeps_files_network_and_programs_out`; ClaudeSetup 0.14.10 von Hand in einem Wegwerf-Home installiert, zweimal
  gestartet und entfernt. Anmelden ist ungeprüft (claude.ai ist aus der Testumgebung nicht erreichbar).
### 2026-12-24 · Claude für Windows startet, eigene Titelleisten gehen (Windows-Thread, D-071)
- Das echte Claude 0.14.10 öffnet sein Fenster samt Menü. Dafür nötig: BuildSecurityDescriptorW und die
  Ladesperre im PEB (beides braucht Chromiums Absturzmelder). Anmelden ist ungeprüft.
- WM_NCHITTEST und WM_NC-Mausnachrichten, Maximieren, Minimieren und Zurückholen durch das Programm. Electron-Inhalte
  ordnen sich jetzt neu an, wenn Nocta die Fenstergröße ändert.
- Fehlt eine nachgeladene Funktion (/DELAYLOAD), steht ihr Name auf stderr.
- Nachweis: `own_title_bar`, `services_for_browsers` (64 und 32 Bit), Claude von Hand.
### 2026-12-24 · Körnung regelbar (Design-Thread)
- Einstellungen → Anzeige → Glas → Körnung (0–100 %, Vorgabe unverändert 100 % = window.grain 6).
  `nocta-ctl set grain N`, Datei ~/.config/nocta/look (nocta-design::look). Der Compositor
  rastert Hintergrund und Fensterrahmen bei Änderung neu; der Hintergrund behält eine
  Restkörnung gegen Farbringe (Vergleichsbilder zeigten Ringe ganz ohne).
- Nachweis: headless `set grain 0` im laufenden Compositor senkt die Pixelunruhe im Hintergrund
  von 0,51 auf 0,22 und auf dem Fensterglas von 5,8 auf 3,3 (mittlere Nachbardifferenz).
### 2026-12-24 · Windows-Programme haben Ton (Windows-Thread, D-068)
- WASAPI (Wiedergabe, Mikrofon, Mitschnitt der Ausgabe), waveOut und Multimedia-Timer, 64 und 32 Bit.
- Nachweis: `sound_playback_and_loopback` spielt Töne und schneidet sie beim Tonserver mit; Höhe, Länge und
  Lautstärke stimmen (PulseAudio, dasselbe Programm von Hand auch mit PipeWire).
- SoundCraft aus dem ArtCraft Launcher, von Hand headless: WAV importiert und abgespielt (440 Hz lückenlos
  mitgeschnitten), auf neuer Spur aufgenommen. Offen: echte Soundkarte, MIDI.
### 2026-12-24 · Animationen einstellbar (Design-Thread, D-084)
- Einstellungen → Animationen: Tempo 0,5× bis 3×, „Bewegung reduzieren“ (alles aus) und einzelne
  Bereiche (Fenster öffnen/schließen, Minimieren, Maximieren, Alt+Tab, Shell, Insel, Dateien,
  App-Center, andere Apps). Gilt in Compositor, Shell-Clients und allen Nocta-Qt-Apps sofort.
- Nachweis: Schalter schreiben ~/.config/nocta/motion (headless durchgeklickt); mit `all=off`
  erscheint ein neues Fenster sofort vollständig, mit `all=on` (Zeitlupe) ist es nach 0,4 s noch
  mitten im Aufgehen (Vergleichsbild); nocta-design-Test für Einlesen, Grenzen und Faktoren.
### 2026-12-24 · App-Center (Design-Thread)
- „Software“ heißt jetzt App-Center (Fenster, Starter, Dock, Update-Mitteilung).
- Installieren-Knopf (apps/store/qml/InstallButton.qml): verwandelt sich in einen Balken mit dem
  echten Fortschritt (PackageKit-Prozent, JSON-Zeilen von nocta-app-install/nocta-flatpak/
  nocta-winget), wird am Ende zu einem springenden Haken, dann „Öffnen“ (schwebt, Füllung von
  links unten) und ⋯. Beliebte Apps (außer Steam) installieren jetzt im App-Center selbst über
  `nocta-app-install --json`, nicht mehr im Terminal.
- ⋯-Menü (AppMenu.qml): Desktop-Verknüpfung erstellen, an Dock anheften (`nocta-ctl dock pin`),
  Deinstallieren (rot, Mülleimer, zweiter Klick bestätigt). Verknüpfung/Anheften nur für
  installierte Apps mit Desktop-Eintrag.
- Mitteilung „<App> ist installiert“ über org.freedesktop.Notifications.
- Echte App-Symbole in den Listen (image://appicon), sonst Kachel mit Anfangsbuchstaben.
- Herstellersymbole der beliebten Apps zur Laufzeit (D-057, `nocta-ctl icons fetch`): Nachweis
  mit claude.ai (Symbol geladen, „Claude installieren“-Eintrag bekommt es); im CI (Lauf
  51487029911) laden alle 8 Symbole als echte PNGs (Flathub 128 px, Claude/ChatGPT 180 px,
  WhatsApp 192 px, ArtCraft 256 px); die Prüfung läuft bei jedem Push mit.
- Nachweis: headless-Aufnahme mit nocta-notifyd und einem Testdouble für nocta-app-install
  (Installieren → Haken → Mitteilung → Öffnen → Menü → Verknüpfung → Deinstallieren);
  Verknüpfung lag danach in ~/Desktop. PackageKit-Zeilen und Flathub-Karte nur per qmllint
  geprüft (kein PackageKit in der Testumgebung).
### 2026-12-24 · Alltagstauglichkeit (Lückenliste: /mnt/project-files/nocta/alltag-luecken.md)
- VM-Lauf 81a6b8f (QEMU, virtio-gpu) grün mit neuen Prüfungen: Bildschirm geht nach Leerlauf aus
  und bei Eingabe an (`idle=ok`), grim nimmt über wlr-screencopy ein Bild auf (`screencopy=ok`),
  USB-Stick wird über udisks eingehängt, gelesen und ausgeworfen (`usb=ok`), Flathub eingetragen
  und erreichbar (3606 Apps, `flatpak=ok`), Xwayland und 32-Bit-Bibliotheken (`x11=ok`,
  `multiarch=ok`). Der Boot-Test meldet Abbrüche jetzt mit Zeile (ERR-Trap).
- Alt+Tab (D-047), Medientasten mit Einblendung, Lautstärke bis 150 % mit Raste, Mixer pro App in
  Einstellungen und Kontrollzentrum (D-048), Breitbild: höchste Bildrate, 16:9-Vollbild mittig mit
  schwarzen Rändern (D-049), Standardprogramme für Dateien (D-050), WLAN wählen mit Passwort
  (D-051), Drucken mit CUPS (D-052), Super+E/D/V/. (D-053). Nachweise: headless-Tests im
  Compositor, Ton mit echtem PipeWire, WLAN mit Ersatz-nmcli, Verlauf mit echtem cliphist; in der
  VM ausstehend: `openwith=ok`, `print=ok`. Auf echter Hardware noch nichts davon geprüft.
- Bildschirme an- und abstecken (D-046), Bildschirmfoto mit Super+Umschalt+S.

### 2026-12-24 · Rechner mit Mathe-Teil (D-133)
- Ausklappbar in Insel und Desktop-Widget: ², Hochzahlen, Wurzeln, Fakultät, Winkelfunktionen,
  Logarithmen, π. 2¹²⁸ mit allen 39 Stellen. Rücktaste der Tastatur löscht jetzt wirklich ein Zeichen.
- Nachweis: Unit-Tests in `nocta-shell::calc` und `pages`, Bedienung im headless-Compositor.

### 2026-12-24 · Insel, Desktop-Widgets, Akkus und Kalender (D-090, D-091, D-092)
- Insel in der Leiste mit Medien, Timer, Pomodoro, Rechner, Wetter und Terminen; laufende Timer mit
  eigener Pille (Restzeit und Kreis). Schnellansicht, Reiter und Kreisrichtung in Einstellungen →
  Widgets. Leiste: Akkus verbundener Geräte (gelb unter 25 %, rot unter 10 %), Trennstriche,
  Kalender-Lauftext mit Klick zu Google Kalender.
- `nocta-widgets`: zehn Widgets für den Schreibtisch (Uhr, Medien, Wetter, Monatsblatt, Termine,
  Timer, Pomodoro, Notizzettel, Auslastung, Taschenrechner).
- Nebenbei behoben: `pw-dump` liefert mehrere Listen, wenn sich der Tongraph gerade ändert; Mixer
  und Player zeigten dann kurz falsche Lautstärken.
- Nachweis: Unit-Tests in `nocta-shell` (u. a. kein Riss im Umriss in jedem Augenblick, Rechner,
  iCal, Pillen der Timer, ohne Bewegung sofort am Ziel), Bedienung im headless-Compositor mit echtem
  PipeWire, Schlüsselbund und MPRIS (mpv). Grenzen: KI-SHELL-006.

### 2026-12-24 · Systemklänge (D-062)
- 25 Klänge in drei Tonlagen für Sitzung, Fenster, Meldungen und Geräte; Einstellungen →
  Systemklänge mit Ton, eigener Datei, Lautstärke und Schalter je Aktion. Nachweis: Unit-Tests in
  `nocta-shell::sounds`, `window_actions_play_their_sound_once` (Compositor), `sounds_daemon.rs`
  (Klang endet vor dem Neustart), Aufnahme mit echtem PipeWire, Import von 14 Dateiformaten
  (MP3 bis MP4) von Hand. In der VM noch offen (KI-AUDIO-002).

### 2026-12-24 · Windows-Programme
- Windows-Kompatibilität: Mit Visual Studio gebaute Programme laufen (D-060). Neu sind die restliche
  C-Laufzeit, C++-Ausnahmen nach FH4, überlappte E/A mit Completion Ports, benannte Pipes,
  Job-Objekte, Fasern (64 Bit), Konsolentasten, Ordnerüberwachung und lesbare Zertifikatsspeicher.
  Nachweis: Testsuite von nocta-pe in 64 und 32 Bit, neue Testprogramme `tests/pe/overlapped.c`,
  `runtime.c` und `msvc_eh.cpp`. Von Hand in einer Wegwerf-Umgebung liefen Node 22, Python 3.15,
  CMake, 7-Zip, SQLite, ripgrep, clang-format und Cppcheck (Tabelle in COMPATIBILITY.md). Damals
  offen: Windows-eigenes TLS (inzwischen D-075).
- Eigene Eingabeaufforderung mit Stapeldateien (D-061). Nachweis: Tests `batch_language` und
  `cmd_from_programs` in 64 und 32 Bit; von Hand `npm install` mit 43 Paketen und
  `cmake --build` mit Ninja.
- 3D-Grafik über Vulkan (D-065): eigenes vulkan-1.dll vor dem Linux-Treiber. Nachweis: Test
  `vulkan_window` (zeichnet unter dem Headless-Compositor, nur 64 Bit, Software-Treiber).
- MSI-Pakete installieren, reparieren, aktualisieren und entfernen (D-063), „Als Administrator“
  (D-064), `nocta-winget uninstall` und `list`. Nachweis: `crates/nocta-pe/tests/msi.rs` (5 Tests,
  64 und 32 Bit) mit eigenen Paketen samt Abbruch und Rückweg; von Hand Node 22 (MSI), Notepad++
  (NSIS) und WinMerge (Inno Setup) über nocta-winget installiert und entfernt.
- PhotoCraft aus dem ArtCraft Launcher läuft als Windows-Programm: neues Bild, Tippen, Malen und Speichern.
  Dafür neu: Zertifikatsketten (D-066), DirectWrite-Schriften, Bildschirme und Tastaturbelegung aus der
  Sitzung, bestellte Bilder (RDW_INTERNALPAINT), Benutzerordner (D-067). Dialoge ohne verstellbaren Rand
  behalten ihre Größe. Nachweis: Tests `certificate_chains`, `display_keyboard_and_internal_paint`,
  `directwrite_fonts` in 64 und 32 Bit; PhotoCraft von Hand headless mit Software-Vulkan. Offen: echte
  Grafikkarte, Direct3D (KI-PE-053), der Launcher selbst.
- Electron, der Unterbau von Claude und ChatGPT, läuft als Windows-Programm: Seite anzeigen, tippen, klicken,
  HTTPS, Menüs, schließen. Dafür neu: Handles zwischen Prozessen (D-069), Zeichnen in fremde Fenster,
  Aufklappfenster (D-070), DPAPI, DirectWrite-Schriftanalyse, statisches TLS für laufende Threads, sofortiges
  Aufwecken. WordCraft und VectorCraft laufen auch. Nachweis: Tests `services_for_browsers` und
  `overlay_window_and_foreign_drawing`, alle Tests von nocta-pe in 64 und 32 Bit; Electron 37.2 von Hand headless
  mit eigener Testseite (10 von 10 Starts). Offen: Claude, ChatGPT und Steam selbst, Sandbox, Grafikkarte (KI-PE-062).

### 2026-12-23
- Schließen als schwarzes Loch: Das Fenster knittert (Kacheln verziehen sich), dann zieht ein Wirbel
  alles in ein Loch in der Mitte (Kern mit Lagunen-Ring), innen zuerst. 470 ms, nur Verschiebung und
  Größe je Kachel (keine Shader). Nachweis: Unit-Test `black_hole_starts_whole_and_ends_empty`,
  Aufnahme headless mit NOCTA_ANIM_SLOW=12 (Videos Echtzeit und Zeitlupe).
- Dateien: Ordner öffnen zoomt aus der Kachel, Kacheln erscheinen gestaffelt, Symbole schweben.
- Einstellungen → Energie: Gruppe „Bildschirm und Sperre“ (Bildschirm aus, automatisch sperren; 1 min
  bis 1 h oder nie) über neues `nocta-ctl idle` → IPC `idle` (D-042). Nachweis headless: Auswahl zeigt
  gespeicherte Werte, `nocta-ctl idle lock=300` schreibt `~/.config/nocta/idle`.
- Firefox/GTK (D-039): Compositor bietet KDE-server-decoration (GTK 3 verzichtet dann auf CSD),
  Firefox-Voreinstellungen (Systemtitelleiste, dunkel), GTK 3/4 dunkel ohne CSD-Knöpfe, Schriften
  Noto/Liberation und `/etc/fonts/local.conf`. Nachweis: Headless-Test für das Global, `fc-match` mit
  der neuen Konfiguration; echter Firefox im Abbild noch offen (KI-SHELL-007).
- Statussymbole in der Leiste (StatusNotifierItem): Nocta übernimmt `org.kde.StatusNotifierWatcher`
  auf dem Sitzungsbus (sonst Host am fremden Watcher), zeigt IconPixmap bzw. IconName, Klick ruft
  `Activate`, Rechtsklick zeigt das DBusMenu der App in Noctas Menü und löst Einträge per `Event` aus.
  Nachweis: Test `host_sees_item_activates_and_reads_menu` auf eigenem dbus-daemon (Anmelden, Symbol,
  Klick, Menü, Verschwinden), live headless mit `examples/tray_demo.rs` (Activate und Menüeintrag kamen
  an, Bildschirmfoto). Standardbelegung rechts: Statussymbole, WLAN, Lautstärke, Akku, Datum.
- Obere Leiste anpassbar: neun Bausteine (Aktives Fenster, Uhrzeit, Datum, WLAN, Lautstärke, Akku,
  CPU und RAM, Medien über MPRIS, Ein/Aus mit Menü) in drei Bereichen. Rechtsklick auf die Leiste:
  verschieben, entfernen, hinzufügen; Klick auf WLAN/Lautstärke/Akku öffnet das Kontrollzentrum,
  Mausrad auf Lautstärke regelt. Einstellungen → Leiste: Bausteine zwischen links/Mitte/rechts ziehen,
  × entfernt, Klick fügt hinzu (`nocta-ctl panel`). Gemeinsames Shell-Menü `menu.rs` für Dock und
  Leiste. Standard: WLAN, Lautstärke, Akku, Datum rechts. Nachweis headless: Rechtsklick-Menü,
  Hinzufügen von CPU/Ein-Aus, Ein/Aus-Menü, Ziehen in den Einstellungen schreibt die Datei;
  Render-Test für alle Bausteine. `nocta-settings --page NAME` öffnet eine Seite direkt.
- Echtes Vollbild (xdg_toplevel set_fullscreen, z. B. Videos, F11): Fenster deckt den ganzen Bildschirm,
  ohne Titelleiste, Glas und Schatten; Leiste und Dock (Layer Top) weichen und nehmen keine Klicks an,
  Overlay (Menüs, Mitteilungen) bleibt. Zurück an alte Lage und Größe; Start im Vollbild (`foot
  --fullscreen`) merkt sich eine mittige Lage. Nachweis: Headless-Test
  fullscreen_covers_output_without_frame_and_restores, Bildschirmfoto mit foot.
- Runde Ecken überall: Maximierte Fenster liegen jetzt mit demselben Rand (spacing.sm) wie eingerastete
  im nutzbaren Bereich, behalten Radius, Glaskante und Schatten. Fensterradius `radius.lg` 14 → 18
  (auch QML-Theme, Einrast-Vorschau). Nachweis headless: Super+Hoch und Super+Links, Ecken bündig mit
  der Leiste; Test maximize_button_toggles_maximized prüft Rand und Größe.
- Dock-Rechtsklick-Menü: Titel mit App-Namen, „Neues Fenster“ (laufende Apps), „Im Dock behalten“ bzw.
  „Aus dem Dock entfernen“ (schreibt `~/.config/nocta/dock`), „Beenden“/„Alle Fenster schließen“ über
  neues IPC `close_app` (höfliches Schließen aller Fenster der App, auch minimierte). Klick daneben
  schließt (Compositor). Nachweis headless mit foot: Neues Fenster 1→2, Beenden 2→0, Entfernen
  schreibt die Liste; Unit-Test für die Trefferzonen.
- Pin in der Titelleiste: Fenster immer im Vordergrund (KI-COMP-017).
- Fenster einrasten wie gewünscht: Ränder und Ecken, Layout-Auswahl beim Ziehen nach oben,
  Super+Pfeile (KI-COMP-016); Test und Bildschirmfotos.
- Nachtlicht (Gamma-Rampe, 1900–6500 K, Überblendung, Zeitplan) und VRR je Bildschirm in den
  Einstellungen → Anzeige (KI-COMP-015); Tests grün, Hardware-Nachweis offen.
- Einstellungen → Anzeige: Bildschirme anordnen (Ziehen, Einrasten an Kanten), Auflösung,
  Bildwiederholrate, Ausrichtung, Hauptbildschirm; Probe mit 15-s-Countdown (rollende Ziffer),
  „Beibehalten“/„Zurücksetzen“; „Bildschirme identifizieren“ als schwebende Kachel je Bildschirm
  (D-035, KI-COMP-014). Compositor: outputs.rs, IPC apply/confirm/revert/identify_outputs,
  DRM-Modusliste und `use_mode`, Drehung, Hintergrund je Bildschirmgröße zwischengespeichert.
  Nachgewiesen headless (Test `outputs_arrange_rotate_change_mode_and_revert_unconfirmed`,
  Klickdurchlauf in den Einstellungen); DRM-Moduswechsel auf Hardware noch offen.
- Live-ISO (D-033) in CI nachgewiesen (Lauf 51399954235): startet als CD und als USB-Stick bis
  zur Anmeldung „nocta-live login:“.
- WinSCP-Anmeldedialog vollständig sichtbar: Seitenleiste mit „New Site“, Felder an der richtigen
  Stelle, Split-Knöpfe, Port mit Auf/Ab-Feld (msctls_updown32 neu). Test `netz_und_shell`.
- Installer: Dual Boot neben Windows (D-034), Partition ersetzen oder freien Platz nutzen.
  Nachweis bisher: Unit-Tests im Trockenlauf und sfdisk am Abbild; VM-Test in CI ausstehend.
  Erster CI-Lauf (c006a1b): Installation auf beide Testplatten erfolgreich, Start danach nicht. Ursache
  per QEMU/OVMF mit systemd-boot nachgestellt: falsche Partitionsart-GUID für XBOOTLDR
  (…b275fd95f72c statt …b275fd6f7172), systemd-boot fand die Boot-Partition deshalb nicht. Mit
  korrigierter GUID zeigt das Startmenü „Nocta“ und „Windows Boot Manager“.
- Alltag: Super kurz antippen öffnet den Starter (im Headless-Compositor per IPC-Tasten geprüft:
  Antippen öffnet, Super+Leertaste schließt, Super+Taste öffnet nicht). Energieknöpfe im
  Kontrollzentrum (Sperren, Standby, Neustart, Aus) und auf Anmelde-/Sperrbildschirm (Standby,
  Neustart, Ausschalten) mit Maus; Bildschirmfoto docs/screenshots/2026-12-23-anmeldung-energieknoepfe.png.
  Ausgelöst wurden die Aktionen selbst nicht (systemctl über logind). Firefox ESR (deutsch) ab Werk.
### 2026-12-19
- WinSCP 6.7.2 zeigt jetzt Hauptfenster und Anmeldedialog (Screenshot im Headless-Compositor).
  Ursache der „Canvas does not allow drawing“-Dialoge: BeginPaint schickte WM_ERASEBKGND mit
  wParam 0 statt dem Zeichen-DC. Dazu Owner-Draw-Kombinationsfelder, FindFirstChangeNotification,
  CreateDIBitmap, RegisterDeviceNotification, Shell_NotifyIcon (ehrlicher Fehler: kein Tray).
  Nachweis: Test `netz_und_shell` (64/32 Bit, Debug) prüft Owner-Draw-Feld, CreateDIBitmap und
  Ordnerüberwachung. Offen: Im Anmeldedialog fehlen Seitenleiste und Eingabefelder, eine
  Verbindung zu einem Server wurde noch nicht versucht.
- WinSCP 6.7.2 (32 Bit) installiert sich über nocta-winget in der Wegwerf-Umgebung
  („Installation process succeeded“, DragExt64.dll per eingebautem regsvr32 registriert) und
  startet bis zu seinen eigenen, sauber gezeichneten Fehlerdialogen. Das Hauptfenster erscheint
  noch nicht (die Menüleiste der TBX-Bibliothek bekommt keine Zeichenfläche). Dafür neu:
  Winsock auf Linux-Sockets, CryptoAPI-Grundlagen, Tool Help/psapi, Shell-Namensraum
  (IShellFolder), System-Bildliste mit Symbolen, ImageList_Read/Write, msi-Abfragen, PlaySound
  über PipeWire, Dateiänderungs-Meldungen über inotify, Strukturumsetzung für überklassierte
  Steuerelemente in 32-Bit-Programmen. Test `netz_und_shell` (64 und 32 Bit, auch Debug):
  TCP-Verbindung über 127.0.0.1 mit select, WSAEventSelect (FD_READ/FD_CLOSE), WSASend,
  getaddrinfo, inet_pton/ntop; Base64, CryptGenRandom, CryptProtectMemory; eigener Prozess in
  der Prozessliste, GetModuleFileNameEx/GetModuleInformation; ParseDisplayName/BindToObject/
  EnumObjects/GetDisplayNameOf/ILCombine; System-Bildliste und ImageList_Write/Read im
  Speicherstrom; msi-Abfragen.
- WinMerge vergleicht Ordner (`WinMergeU.exe C:\ordnerA C:\ordnerB`, Wegwerf-Umgebung): die
  virtuelle Liste zeigt alle drei Dateien mit Symbolen und Ergebnis („Text files are
  different/identical“, „Left only“), Klick auf „Comparison Result“ sortiert um, Klick wählt
  aus („1 item selected“), Doppelklick öffnet den Dateivergleich („Selected files are
  identical“). Dafür neu: Listenansicht mit echter Kopfzeile (`SysHeader32`), LVS_OWNERDATA,
  LVN_GETDISPINFO, Bildlisten, Sortieren, Trefferprüfung, Kästchen; propsys.dll; StrCmpLogicalW;
  CreateDC für den Bildschirm; Doppelklicks (CS_DBLCLKS) und WM_CONTEXTMENU. Test `listview`
  (64 und 32 Bit, auch Debug) prüft Spalten, Rückfragen, Sortieren, 100 000 virtuelle Zeilen,
  Kopf-Klick und -Ziehen, Kontextmenü, Löschen und die propsys-Funktionen. Screenshots
  `2026-12-19-winmerge-ordnervergleich.png`, `-ordner-sortiert.png`, `-ordner-doppelklick.png`.
- WinMerge vergleicht in der Wegwerf-Umgebung zwei Textdateien (`WinMergeU.exe C:\links.txt
  C:\rechts.txt`): beide Seiten, geänderte und neue Zeilen farbig, Statuszeile „2 Differences
  Found“ (Screenshot). Kindfenster werden jetzt an der Clientfläche ihres Elternfensters
  abgeschnitten (vorher ragten sie z. B. über die Symbolleiste). Mit
  WM_WINDOWPOSCHANGING/-CHANGED stimmt auch die Aufteilung der MFC-Andockfenster
  (Ortsleiste links, Unterschiedsbereich unten über die volle Breite). Bedienung per Tastatur
  nachgewiesen: Alt+↓ (nächster Unterschied), Alt+→ (links nach rechts übernehmen), Strg+S –
  `rechts.txt` enthält danach die übernommene Zeile, Statuszeile „1 Difference Found“.
- WinMerge 2.16 (64-Bit-MFC mit eigenen DLLs: WinIMergeLib, WinWebDiffLib, 7z, Plugins)
  startet in der Wegwerf-Umgebung bis zum Hauptfenster mit Titelzeile, Menüleiste und
  Symbolleiste (Screenshot); Vergleiche noch nicht versucht. Dazu: eigene
  GDI+-Umsetzung (PNG/BMP, Füllen, Pfade, Bilder zeichnen), MDI, Aktivierungskontexte der
  Module, SHCreateMemStream, Desktop/Fensterstation, win.ini, GetCharWidth, GetThreadTimes,
  RtlGenRandom. Test `winmerge_start` (64 und 32 Bit). Neues Diagnosewerkzeug: 64-Bit-Aufrufe
  erscheinen jetzt auch in `NOCTA_PE_CALLTRACE=1` (ohne CRT-DLLs, ohne Rückgabewert);
  `NOCTA_PE_WINDUMP=<s>` gibt nach s Sekunden Nachrichtenschleife den Fensterbaum aus.
- WinMerge 2.16.60.2 (über `nocta-winget install WinMerge.WinMerge`, Inno Setup 5.5.9 still)
  installiert in der Wegwerf-Umgebung mit Code 0: 71 MB unter
  `C:\Users\<Name>\AppData\Local\Programs\WinMerge` (WinMergeU.exe, Frhed, WinIMerge,
  Merge7z, Plugins …); nur die Registrierung der Explorer-Erweiterung schlägt fehl (kein
  regsvr32). Ursache des früheren Abbruchs „Cannot Import WIZARDNOICONS“: Codepage 1252 fehlte
  (Delphi-Konstanten). WinMerge selbst startet noch nicht (GDI+ fehlt, KI-PE-029). Neues
  Diagnosewerkzeug `NOCTA_PE_CALLTRACE=1` (jeder API-Aufruf aus 32-Bit-Code). Test
  `winmerge_parts` (64 und 32 Bit).
- Notepad++ öffnet und sucht: Strg+O öffnet den Datei-Dialog, `C:\lesen.txt` wird geladen;
  Strg+F öffnet den Suchen-Dialog (mit Schieberegler für die Transparenz), „suchwort“ + Enter
  markiert den Treffer in Zeile 2 (Bildschirmfotos, Wegwerf-Umgebung). Neu: Schieberegler
  `msctls_trackbar32`, GetComboBoxInfo, GdiAlphaBlend/AlphaBlend; Test `notepadpp_parts`
  (64 und 32 Bit). Nicht geprüft: Ersetzen, In Dateien suchen, Plugins.
- Notepad++ speichert: Strg+S öffnet „Speichern unter“ über IFileSaveDialog (COM), Eingabe
  `C:\notiz.txt` legt die Datei an (28 Byte, Inhalt wie getippt), der Titel wechselt auf
  „C:\notiz.txt - Notepad++“ (Wegwerf-Umgebung, headless-Compositor, Tasten über IPC). Neu:
  COM-Datei-Dialoge, IShellItem, SHCreateItemFromParsingName; Tests `file_dialog_com_*`
  (64 und 32 Bit). Behoben: verlorene Tastenanschläge bei schneller Wiederholung, falsche
  32-Bit-Signatur von `__CxxFrameHandler3`/`RtlUnwind`.
- Notepad++ 8.9.9.1 ist benutzbar: Menüleiste, Werkzeugleiste mit Symbolen, Registerkarte
  „new 1“, Editor (Scintilla) mit Zeilennummern und Hervorhebung der aktuellen Zeile,
  Statusleiste (Länge, Zeile/Spalte, Zeilenende, Kodierung). Getippter Text erscheint im Editor,
  Titel und Karte zeigen „geändert“ (Bildschirmfoto im headless-Compositor, Tasten über IPC).
  Ursachen des schwarzen Editors waren: fehlendes WM_PRINT/WM_PRINTCLIENT (Notepad++ puffert
  Steuerelemente doppelt), CW_USEDEFAULT bei Kindfenstern (zweite Ansicht blieb sichtbar) und
  falsche Z-Reihenfolge (Registerkarten-Fläche lag über dem Editor). Neu: ToolbarWindow32,
  ReBarWindow32, ImageList_GetImageInfo; Test `notepadpp_parts` erweitert (64 und 32 Bit).
  Nicht geprüft: Speichern/Öffnen über die Dialoge, Suchen, Plugins.
- Notepad++ 8.9.9.1 (x64, über `nocta-winget install Notepad++.Notepad++`, NSIS still, Code 0)
  startet in der Wegwerf-Umgebung im headless-Compositor: Hauptfenster mit vollständiger
  Menüleiste erscheint, kein Abbruch. Noch ohne Registerkarten, Werkzeugleiste und sichtbare
  Editorfläche (fehlendes Tab-Steuerelement, KI-PE-024). Dafür rund 80 neue Funktionen
  (COMPATIBILITY.md), Test `notepadpp_parts` (64 und 32 Bit).
- 7-Zip 26.06 (x64, über `nocta-winget install 7zip.7zip`) läuft: Archive im 7z- und ZIP-Format
  anlegen, testen, auflisten, entpacken; entpackte Dateien byte-gleich, ZIP auch mit Pythons
  zipfile unabhängig geprüft. Dafür neu: Dateiabbildungen, GetFileInformationByHandle, harte
  Links, Get/SetFileSecurity über Linux-Rechte, Prozesszeiten, Speicherstatus, Affinität,
  Laufwerksliste, oleaut32-Importe per Ordinalzahl, fehlende alte msvcrt-Funktionen. Test
  `file_mapping_and_file_info` (64 und 32 Bit).
- 7-Zip-Oberfläche 7zG läuft im headless-Compositor: Dialog „Add to Archive“ vollständig, Archiv
  entsteht und ist gültig; Entpacken mit Fortschrittsfenster byte-gleich. Dafür neu:
  Zwischenablage über die Wayland-Auswahl (Kopieren zwischen zwei Windows-Programmen im Test
  nachgewiesen), SHBrowseForFolder, CheckRadioButton, Prioritätsklassen, `_purecall`. Korrektur:
  reine PeekMessage-Schleifen bekamen keine Wayland-Ereignisse. Suiten 46/46 je Architektur.
  Der Dateimanager 7zFM braucht noch Toolbar/Statusleiste/Eigenschaftsseiten, Drag & Drop,
  Toolhelp-Prozessliste und Ordnerüberwachung.
- nocta-winget: Downloadgröße nur noch aus 2xx-Antworten (Proxy-403 lieferte vorher 81 Byte).
- nocta-winget: Namenssuche (Namen aller 17 463 Pakete werden beim `update` gesammelt geholt,
  ~6 s) und `--json` im mit dem App-Center vereinbarten Format (search/show/install/update,
  Download-Fortschritt, Fehler als {"error"}). In der Wegwerf-Umgebung: `--json install
  JRSoftware.InnoSetup` liefert die Schritt-Zeilen bis „done“, Installation Code 0; Suche
  „inno setup“ findet Inno Setup 6 und 7. Versionsvergleich ist jetzt eine vollständige Ordnung
  (vorher Absturz beim Sortieren möglich, Test ergänzt).
- App-Center: Seite „Windows-Apps“ (Suche, Detailkarte mit Lizenz/Installer/Größe, Installieren-Knopf
  wird zur Fortschrittsleiste mit Stufe und Prozent, Fehleranzeige, Zustand „nocta-winget fehlt“). Brücke
  apps/store/winget.h ruft `nocta-winget --json`; ctest `winget-test` gegen ein Fake-Backend grün,
  im Compositor per Klick durchgespielt. Echtes Backend braucht noch die JSON-Ausgabe (KI-WG-001).
- **WinGet (W8, D-032):** neue Kiste `nocta-winget` – Index aus `microsoft/winget-pkgs` (Git-Klon
  ohne Inhalte, 17 463 Pakete in Sekunden), Suche, Anzeige, Download mit SHA256-Prüfung, stille
  Installation über nocta-pe. In der Wegwerf-Umgebung nachgewiesen: `nocta-winget install
  JRSoftware.InnoSetup` installiert Inno Setup 6.7.3 (Code 0); dessen ISCC baut ein Setup, das
  installiert (byte-gleich) und deinstalliert. Dafür in nocta-pe: Ressourcen ändern
  (Begin/Update/EndUpdateResource), Ressourcen aufzählen, FLS, GetFinalPathNameByHandle,
  SHPathPrepareForWrite, SHGetStockIconInfo, GetSystemWow64Directory. Tests: 6 in nocta-winget,
  `update_resources_fls_paths` (64 und 32 Bit); Suiten 44/44 auf beiden, Lib-Tests 65/65.
- nocta-pe: System-Bitmaps OBM_* und weitere SystemParametersInfo-Abfragen (u. a. 0x201C).
  Nachweis: Test `frames_and_dibits` (64 und 32 Bit), Unit-Test.
- nocta-pe: COMBOBOX mit WS_VSCROLL zeigte neben dem Feld eine überflüssige Bildlaufleiste;
  der Stil gilt jetzt nur der aufgeklappten Liste (Bildschirmfoto geprüft, Suiten grün).
- nocta-pe: Datei-öffnen/speichern-Dialoge (comdlg32). Nachweis: Test im Headless-Compositor
  per Tastatur (Ordner wechseln, Namen tippen, Standarderweiterung, Escape), 64 und 32 Bit;
  Suite 43/43 auf beiden, Lib-Tests 63/63. Bildschirmfoto geprüft.
- nocta-pe: Fenster-Hooks (WH_GETMESSAGE, WH_KEYBOARD, WH_MOUSE, WH_CALLWNDPROC(RET), WH_CBT).
  Nachweis: Test `window_hooks`; ganze Suite 41/41 auf 64 und 32 Bit, Lib-Tests 62/62.
- nocta-pe: Einfügemarke (Caret-API). Nachweis: Test `caret_is_drawn_and_hidden` im
  Headless-Compositor, Pixel vor/nach HideCaret/ShowCaret geprüft (64 und 32 Bit).
- nocta-pe: DrawEdge, DrawFrameControl, DrawFocusRect, InvertRect, GetDIBits, SetDIBits.
  Nachweis: Test `frames_and_dibits` (64 und 32 Bit) und Unit-Test grün.
- nocta-pe: shlwapi.dll mit 38 Pfad- und Textfunktionen (A/W), Verhalten nach Microsoft-Doku.
  Nachweis: Test `shlwapi_paths` und Unit-Test, 64 und 32 Bit grün. MessageBox ohne Compositor
  wartet nicht mehr ewig, sondern meldet sich auf stderr und gibt 0 zurück.
- nocta-pe: Fensternachrichten zwischen Prozessen (systemweit eindeutige HWNDs, Socket je
  Prozess). Damit läuft der Inno-Deinstaller vollständig: Die zweite Phase meldet sich per
  SendNotifyMessage bei der ersten, beide beenden sich, der Programmordner ist danach weg.
  Kompletter Kreislauf in der Wegwerf-Umgebung nachgewiesen: Inno Setup installieren → mit
  ISCC ein Setup bauen → installieren (byte-gleich) → deinstallieren. Nachweis: Test
  `window_messages_between_processes` (64 und 32 Bit), beide Suite-Läufe grün.
- nocta-pe: **mitgelieferte DLLs** (PE-DLL-Lader) und Konsolen-API. Ergebnis in der
  Wegwerf-Umgebung: Das mit nocta-pe installierte Inno Setup 6.4.3 läuft selbst – `Compil32.exe
  /ASSOC` trägt die .iss-Zuordnung ein, `ISCC.exe` kompiliert ein eigenes Skript („Successful
  compile“, LZMA2 über islzma.dll in Worker-Threads), und das so erzeugte Setup installiert
  still (`PrivilegesRequired=lowest`) zwei Dateien byte-gleich plus Startmenü-Verknüpfung. Der
  Deinstaller löscht Dateien und Verknüpfung, bleibt aber hängen, weil Fensternachrichten
  zwischen Prozessen fehlen (KI-PE-018). Neu außerdem: Umgebungsblock, wartbare Zeitgeber,
  SList, OpenProcess, IMalloc, PEB.ProcessParameters. Fehler gefunden: InitializeSListHead
  schrieb in 32-Bit-Programmen 16 statt 8 Byte. Nachweis: Tests `app_dlls`, `kernel_misc`
  (64 und 32 Bit), beide Suite-Läufe grün.
### 2026-12-18
- nocta-pe: Inno Setup, Teil 3 – **der echte Inno-Setup-6.4.3-Installer installiert sich still**
  (`/VERYSILENT /SUPPRESSMSGBOXES /CURRENTUSER`, Wegwerf-Umgebung mit eigenem Laufwerk C: und
  eigener Registry): 38 Dateien (20 MB) unter `C:\Users\<Name>\AppData\Local\Programs\Inno Setup 6`
  inklusive Deinstallationsprogramm und vier Startmenü-Verknüpfungen. Neu: GDI-Regionen und
  Clipping, Fensterursprung, SaveDC/RestoreDC, ROP2/ROP3, Polygone/Bögen, ExtTextOut,
  Owner-Draw-Listenfelder, RichEdit mit RTF, SHGetKnownFolderPath, GetComputerName(Ex), bcrypt
  (ECDSA P-256, D-031), breite C-Zeichenkettenfunktionen. Zwei echte Fehler behoben: VirtualFree
  gab angrenzenden Speicher von nocta-pe mit frei (Heap-Beschädigung), FormatMessage ließ den
  Ausgabepuffer im Fehlerfall uninitialisiert (Delphi gab dann einen Stapelzeiger frei).
  Offen: Der Nachlauf startet `Compil32.exe /ASSOC`; das bricht ab, weil nocta-pe noch keine
  mitgelieferten DLLs laden kann (ISCmplr.dll, KI-PE-018), und wartet dann auf eine MessageBox.
  Nachweis: neuer Test `inno_parts` (64 und 32 Bit), Unit-Tests, beide Suite-Läufe grün;
  Installationslauf manuell in der Wegwerf-Umgebung (Dateiliste geprüft).
- nocta-pe: Inno Setup, Teil 2. Symbole/Mauszeiger als echte Objekte, Fensterliste und
  -eigenschaften (GetWindow, Enum*, FindWindow, Props), Rechteck-Funktionen, TrackMouseEvent,
  uxtheme/dwmapi/shcore/imm32 (Designs/Komposition aus, BufferedPaint echt), Zeitumrechnung,
  DIB-Sections in allen unkomprimierten Formaten, OpenMutex/Event/Semaphore,
  Sicherheitsbeschreibungen und ACLs, version.dll, Schriftaufzählung, flache Bildlaufleisten.
  Ursache des Absturzes im Assistenten gefunden (verzögertes Laden von uxtheme schlug fehl, Delphi
  gab danach freigegebenen Speicher frei). Stand: Der Assistent (setup.tmp) läuft bis
  gdi32!CreateBrushIndirect; offen laut Importliste u. a. Ursprung/Clipping/Regionen, PatBlt,
  Polygon/Arc/RoundRect, ExtTextOutW, GetDIBits/SetDIBits, Haken (SetWindowsHookEx),
  Menü-Iteminfos, Caret, DrawEdge/DrawFrameControl, comdlg32, winhttp, mpr.
  Nachweis: neuer Test `delphi_basics` (64 und 32 Bit), Unit-Tests (DIB-Formate,
  Versionsbaum), beide Suite-Läufe grün.
- nocta-pe: Grundlagen für Delphi-Programme und Inno Setup (mit Zustimmung des Auftraggebers
  wurde der echte Inno-Setup-6.4.3-Installer, sha256 f3c42116…723b, in einer Wegwerf-Umgebung
  gestartet). Neu: Gebietsschema/Zeitzone/UI-Sprachen, Versionsprüfung, Systeminfo,
  FormatMessage, Atome, oleaut32 (BSTR/VARIANT/SafeArray), Token/SIDs/Rechte,
  SystemParametersInfo, Monitore, Tastatur, GetDeviceCaps, Paletten, GetObject für alle
  GDI-Objekte. Stand: Das Startprogramm läuft durch und startet den eigentlichen Assistenten
  (setup.tmp, 32-Bit-Delphi-VCL); der bricht noch an fehlenden Funktionen ab (KI-PE-015).
  Nachweis: Unit-Tests der neuen Module, beide Läufe der Suite 32/32.
- nocta-pe W9: MSVC-Ausnahmen in 32 Bit. `_except_handler3` (Scope-Tabelle, Filter mit ebp des
  Rahmens, lokales Abwickeln der `__finally`-Blöcke) und C++ nach MSVC-x86-ABI: `__CxxFrameHandler3`
  bekommt FuncInfo in eax (die Sprungstelle legt eax im TEB32 ab), sucht try-Block und Catch-Typ,
  kopiert das Objekt (Referenz, memcpy oder Kopierkonstruktor per thiscall), wickelt ab, ruft den
  Catch-Block und setzt hinter ihm fort; `throw;` über die laufende Ausnahme. Neue Tests
  `msvc_structured_exceptions` (beide Architekturen), `msvc_cxx_exceptions` jetzt auch als
  32-Bit-EXE. Beide Läufe der Suite 32/32.
- nocta-pe W9: `_except_handler4_common` (MSVC /GS: ScopeTable XOR Sicherheitscookie, TryLevel -2),
  `_local_unwind2/4`, `_global_unwind2`; in msvcrt und vcruntime140. Test über EH4-Personality
  (clang-IR umgeschrieben) grün. Die Cookie-Prüfung selbst wird nicht ausgeführt.
- nocta-pe W9: Gleitkomma-/SSE-Zustand im x86-CONTEXT bei Hardwareausnahmen (FXSAVE-Abbild aus dem
  Signalrahmen → ExtendedRegisters und FloatSave; beim Fortsetzen fxrstor direkt vor iretq). Test:
  Handler liest xmm1/MXCSR/FCW und ändert xmm1, das Programm sieht den neuen Wert (ohne den Fix: 0).
- nocta-pe W9 Stufe 3: x86-SEH. Der Signalhandler stellt im 32-Bit-Fall zuerst die FS-Basis des
  Rust-Codes her (eigener Einstieg im Übergangscode), legt EXCEPTION_RECORD/CONTEXT (x86) unter den
  Programmstapel und lässt den Thread außerhalb des Signals weiterlaufen; Fortsetzen per iretq in den
  Kompatibilitätsmodus. RaiseException, RtlUnwind, Vektor-Handler und Top-Level-Filter in 32 Bit.
  Test `wow32_structured_exceptions` grün; `unhandled_exception` läuft jetzt auch als 32-Bit-EXE,
  beide Läufe der Suite 31/31.
- nocta-pe W9 Stufe 3/4 (Teil): Threads in 32-Bit-Programmen, IShellLink-COM mit 32-Bit-Methodentabellen,
  Listen-/Baumansicht-Nachrichten mit Strukturen vom Programm. Damit laufen **echte x86-NSIS-Installer**
  (still mit Deinstallation und Startmenü-Eintrag, grafisch mit Fortschritt, Komponentenseite):
  die drei NSIS-Tests laufen im 32-Bit-Lauf der Suite als x86-unicode-Installer, 30/30 grün (SEH-Test
  übersprungen). Bildschirmfoto: x86-Installer „Completed“.
- nocta-pe W9 Stufe 2: 32-Bit-Fensterprogramme. Strukturen mit Zeigern werden an der Grenze
  umgesetzt (beschreibende Layouts, `wow::convert`), Fensterprozeduren des Programms laufen über den
  Kompatibilitätsmodus, DefWindowProc bekommt das 64-Bit-Original zurück. Die ganze Testsuite läuft
  zusätzlich als 32-Bit-EXEs (`NOCTA_PE_TEST_ARCH=i686`, auch in der CI): 30 von 30 grün, davon
  2 übersprungen (Threads/SEH, Stufe 3). Nebenbei: VirtualAlloc, UCRT-Datenzellen, onexit-Tabellen,
  CommandLineToArgvW in Zeigerbreite des Programms; genullte CRITICAL_SECTIONs werden beim ersten
  Gebrauch angelegt; fehlende Funktionen enden auch in 32 Bit mit Exitcode 127.
- nocta-pe W9 Stufe 1 (D-030): 32-Bit-Windows-Konsolenprogramme laufen ohne Wine im 64-Bit-Prozess
  (CPU-Kompatibilitätsmodus, eigener Übergangscode, TEB32 über FS/LDT, Allokator unter 2 GiB,
  Argument-Signaturen per build.rs aus den Rust-Quellen). Test `wow32_console_program` grün,
  alle 43 Unit- + 30 Integrationstests grün (keine 64-Bit-Regression). Fenster/SEH/Threads: KI-PE-014.
- W7: Ein echter NSIS-Installer (makensis 3.09, amd64-unicode) installiert still und deinstalliert
  vollständig (`nsis_installer_silent_install_and_uninstall`): Dateien, CopyFiles, INI, Registry,
  Deinstallationsprogramm mit Temp-Kopie und „beim Neustart“-Löschung (D-029). Dazu ~120 neue
  Funktionen in kernel32 (Systemordner, Temp, INI, Pfade, Kopieren/Verschieben, Speicherplatz, lstr*,
  Global/Local), shell32 (Sonderordner, SHFileOperation mit Papierkorb, ShellExecute), ole32-Grundgerüst,
  comctl32-Initialisierung, wsprintf, LoadImage/LoadBitmap mit DIB-Dekoder; Test `sysinfo.c`.
- W7: Auch die grafische NSIS-Oberfläche läuft im Compositor (`nsis_installer_gui_click_through`): Ordner-Seite,
  Installation mit Fortschrittsbalken und Detail-Liste, Schließen. Dafür comctl32-Fortschrittsbalken und
  -ListView, echtes thread-übergreifendes SendMessage (wartet auf das Ergebnis), GetClassInfo/ClassLong,
  Systemmenü, BM_SETSTYLE, WM_NEXTDLGCTL, DM_SETDEFID, durchsichtige Gruppenrahmen. Bildschirmfoto:
  `nocta-windows-installer-nsis-2026-12-18.png`.
- W7: Verknüpfungen: COM-Klasse ShellLink (IShellLink/IPersistFile, .lnk nach MS-SHLLINK). NSIS-`CreateShortcut`
  im Startmenü legt einen Eintrag im Nocta-Starter an, die Deinstallation entfernt ihn wieder (im NSIS-Test geprüft).
  Starter-Einträge bekommen das echte Programmsymbol aus der EXE.
- W7: NSIS-Komponentenseite: `SysTreeView32` und Bildlisten (ImageList_*) – NSIS' eigene Häkchen-Bitmap
  erscheint, Klicken und Leertaste wählen Komponenten an/ab, installiert wird genau die Auswahl
  (`nsis_installer_components_page`). Dazu GetMessagePos/GetMessageTime, echte ScreenToClient/ClientToScreen/
  MapWindowPoints für Kindfenster; Fehler behoben: Eingabe löste statt „Weiter“ ein Textfeld mit
  SS_CENTER-Stil aus (Standardknopf-Suche prüft jetzt die Klasse).
### 2026-12-17
- Projektstart, Entscheidungen D-001 … D-013.
- W7: Registry (D-028, `registry_persists_between_runs`), Windows-EXE startet im Nocta-Image direkt per binfmt
  (VM-Lauf zu 6a7c487: `exe=ok`, mingw-C-Programm mit Argumenten und Exitcode 42).
- nocta-pe W6f: Bildlaufleisten (WS_VSCROLL/WS_HSCROLL, SCROLLBAR, ScrollWindowEx, LISTBOX mit echter Leiste);
  `win32_scrollbars` grün, alle 24 nocta-pe-Integrationstests grün. Nebenbei: PAINTSTRUCT-Puffer waren nicht
  8-Byte-ausgerichtet (Absturz im Debug-Build möglich), WM_ERASEBKGND löscht nur noch den ungültigen Bereich.
- Live-Modus (D-027) und Skalierung in der VM nachgewiesen (Image-Lauf zu 1959caf, alle Pflichtprüfungen grün,
  dazu `scale=ok terminal=ok lock=ok live=ok livedisks=ok liveinstaller=ok`). Vorher: set_scale unter DRM war
  kein Hänger, sondern ein Panic (clamp min > max bei zu hohem Fenster), behoben in a5db1d8/2556ccd.
- nocta-design, nocta-pe (W1+W2), nocta-compositor (M1-Grundgerüst) implementiert und getestet.
- Design-Thread: Zeiger finden (KI-COMP-012): Schütteln vergrößert den Zeiger, Strg tippen lässt einen
  Wassertropfen mit Wellen fallen, Schalter unter Eingabe & Geräte; Zeiger und Wellen zeichnet
  `pointer_fx.rs` (DRM immer, headless mit `NOCTA_HEADLESS_CURSOR=1`); Zeiten/Maße als Tokens `[pointer]`.
  `NOCTA_ANIM_SLOW` bremst jetzt auch Dock und Kontrollzentrum (nocta-design `motion::slowdown`).
  Nachweis: Unit- und Ende-zu-Ende-Tests, GIFs (Buttons in Echtzeit/Zeitlupe, Zeiger finden).
  Test `window_is_placed_decorated_and_rendered` wartet jetzt die Öffnen-Animation ab (war wacklig).
- Design-Thread: Bewegungsprinzipien als verbindliche Regeln in DESIGN.md; Schalter dehnt sich, Seitenleiste
  schwebt mit Füllung von links unten, Fensterknöpfe zoomen mit aufsteigender Farbe, WLAN-Kachel schwebt mit
  Halbkreis-Füllung, Regler dehnt sich je nach Tempo, Prozentzahlen rollen; Strg-Tropfen bricht den echten
  Bildschirm (Test `refracted_ripple_bends_the_backdrop`). Nachweis: Tests, GIFs (v2) im Thread.
- Design-Thread: Zeiger neu (KI-COMP-013): Vektorformen, Cursor-Formen/-Bilder der Apps, Kantenpfeile,
  XCursor-Theme `nocta-zeiger` aus der Sitzung, Zeiger-Stil wählbar.
- Design-Thread: Fenster als eine Glasscheibe ohne Trennlinie, Kapsel entfernt (freie Glyphen +
  Hover-Pille), gewölbte Glaskante (Brechung + Licht oben links, `glass::refract`, 2 neue Unit-Tests),
  Körnung als Token `window.grain`; Screenshot `docs/screenshots/2026-12-17-glaskante.png`.
- Design-Thread: Systemleiste `nocta-panel` + Compositor-Glas unter Shell-Flächen (D-015).
- Design-Thread: Dock `nocta-dock`, App-Verzeichnis (`desktop.rs`), Icons (`icons.rs`), IPC `activate_app` mit Ende-zu-Ende-Test; manuell geprüft: Dock-Klick minimiert aktives foot-Fenster (Screenshot docs/screenshots/2026-12-17-dock.png).
- Design-Thread: Launcher `nocta-launcher` mit Suche (5 Unit-Tests); manuell geprüft: Öffnen per IPC nimmt dem Fenster den Fokus, Schließen gibt ihn zurück (Screenshot docs/screenshots/2026-12-17-launcher.png).
- Design-Thread: Kontrollzentrum `nocta-control` (3 Unit-Tests: Parser wpctl/nmcli, sysfs Backlight/Akku, fehlende Backends = fehlende Regler); manuell mit Test-Doubles für wpctl/nmcli geprüft: Leisten-Klick öffnet, Regler-Klick setzt Lautstärke (0,46). Auf echter Hardware noch ungetestet.
- Design-Thread: Mitteilungen – `nocta-notifyd` + `nocta-notifications` (5 Unit-Tests); Ende-zu-Ende mit echtem `notify-send` in einer D-Bus-Session geprüft: Toast erscheint, Verlauf hat 2 Einträge, Klick auf die Uhr öffnet das Zentrum (Screenshot docs/screenshots/2026-12-17-mitteilungen.png).
- Design-Thread: Sperrbildschirm-Client `nocta-lock` (ext-session-lock-v1, PAM-Dienst `nocta-lock` über eigene FFI ohne bindgen, Prüfung im Hintergrund-Thread, Passwortpuffer wird überschrieben); 2 PAM-Tests (einer mit echtem Konto, `--ignored`), Render-Test (deckend, nur Punkte). Ende-zu-Ende im Headless-Compositor als Testkonto geprüft: falsches Passwort → bleibt gesperrt, „Falsches Passwort“; richtiges → `lock_state` locked=false, Client beendet (Screenshot docs/screenshots/2026-12-17-sperrbildschirm.png). Dafür neuer IPC-Testbefehl `key` (evdev-Code, läuft durch dieselben Filter wie echte Tasten).
- Design-Thread: Anmeldeoberfläche `nocta-greeter` (greetd-IPC in `greetd.rs`: create_session → Passwortfrage beantworten → start_session; Benutzerliste aus /etc/passwd). 2 Unit-Tests (Protokoll gegen einen greetd-Ersatz, Benutzerfilter). Ende-zu-Ende im Container mit echtem greetd 0.x (Debian-Paket, `vt = "none"`, Greeter als `_greetd` im Headless-Compositor) geprüft: falsches Passwort → „Falsches Passwort“, richtiges → greetd startet die Sitzung als Testkonto (Marker-Datei geschrieben), Greeter und Compositor beendet (Screenshot docs/screenshots/2026-12-17-anmeldung.png). Einbindung ins Image (greetd-Konfiguration, `--exit-with-command`) macht der Kern-Thread.
- Design-Thread: Einstellungen `nocta-settings` (Qt 6/QML + C++, `apps/settings`, CMake) und QML-Bausteine `NGroup`/`NRow`/`NSwitch`/`NSlider`/`NGlyph` in `Nocta.Design`. Backend ist das neue `nocta-ctl` (Rust, nutzt dieselben Funktionen wie das Kontrollzentrum, plus `sysinfo.rs` mit 2 Tests). Geprüft im Headless-Compositor mit Qt 6.4 (Software-Renderer): alle Seiten zeichnen, „Über dieses System“ zeigt echte Werte (mit `df` abgeglichen), Klick auf den Lautstärkeregler setzt über `nocta-ctl` den Wert (Test-Double für wpctl: 0,82). Screenshots docs/screenshots/2026-12-17-einstellungen-*.png. Auf Debian (Qt 6.8) und echter Hardware noch ungetestet.
- Design-Thread: Fenster-Animationen im Compositor (`anim.rs`, Zeiten/Kurven aus `[motion]`): Öffnen federt auf, Maximieren/Wiederherstellen gleitet, Minimieren als Genie-Effekt (Standbild des Fensters inkl. Glas und Schatten, in 3-px-Streifen entlang eines Trichters ins Dock-Symbol; Zielposition meldet das Dock über IPC `dock_icons`), Zurückholen rückwärts; Shell-Flächen blenden beim ersten Erscheinen ein. Dock-Hover füllt sich schnell und klingt weich aus. Nachweis: 4 Unit-Tests (`anim`), alle Compositor-Tests grün (warten Animationsende ab), Zeitlupen-Bildfolgen im Headless-Compositor (NOCTA_ANIM_SLOW) begutachtet. Schließen (Knopf, Super+Q) blendet das Fenster als Standbild leicht schrumpfend aus; vorher fehlte bei foot ein Bild dazwischen (Client nimmt den Puffer vor dem Zerstören weg) – behoben, in der Bildfolge geprüft.
- Design-Thread: Einstellungen um technische Seiten erweitert: Energie (Deckel zuklappen Akku/Netzteil/Dock, Ein/Aus-Taste kurz/lang, Schlaftaste, Inaktivität), System (Gerätename, Zeitzone, NTP, Programme beim Abmelden beenden), Leistung (Swappiness, Journal-Größe). Daten und Setzen über `nocta-sysconf` (D-020), Seiten werden aus dessen Gruppen erzeugt; neue Bausteine `NSelect`, `NStepper`, `NTextField`. Setzen läuft asynchron (Polkit-Abfrage blockiert die Oberfläche nicht), Fehler (ungültig, keine Berechtigung, Anwenden fehlgeschlagen) stehen in der Zeile. Ende-zu-Ende im Headless-Compositor mit `NOCTA_SYSCONF_ROOT`: Auswahl „Deckel zuklappen (Akku) → Ruhezustand“ per Klick schreibt `HandleLidSwitch=hibernate` nach logind.conf.d; NTP-Schalter schreibt den Wert. Screenshots docs/screenshots/2026-12-17-einstellungen-energie.png, -system.png. Mit echter Polkit-Abfrage auf Debian noch ungetestet.
- Design-Thread: App-Center `nocta-store` (Qt/QML + C++, `apps/store`): Suche, Empfehlungen, Installieren/Entfernen und Updates über PackageKit per D-Bus (nur vertrauenswürdige Pakete), Fortschritt je Paket. 4 Qt-Tests (`pk-test`, u. a. echte PackageKit-Suche nach „fish“). Im Headless-Compositor mit echtem packagekitd des Containers geprüft: Empfehlungen zeigen echte Paketdaten (Screenshot docs/screenshots/2026-12-17-software.png). Echte Installation über die Oberfläche noch nicht vorgeführt (bräuchte Polkit-Agent, KI-IMG-004). Icon `nocta-store.svg`.
- Design-Thread: polkit-Authentifizierungsagent `nocta-polkit-agent` (D-022, Qt/QML + libpolkit-agent-1): Dialog mit Anlass, Benutzer, Passwortfeld, Fehlerzeile mit Schüttel-Animation, Warteschlange für mehrere Anfragen, Abbruch durch polkitd. Ende-zu-Ende im Container mit echtem polkitd, pkexec und PAM geprüft (Testkonto vorübergehend in Gruppe sudo): falsches Passwort → „Falsches Passwort“ (pam_authenticate failed), richtiges → `pkexec touch` legt die Datei als root an (Screenshot docs/screenshots/2026-12-17-polkit-agent.png). Einstellungen zusätzlich mit Seiten Netzwerk (Firewall) und Eingabe & Geräte (Tastaturbelegung, Bluetooth) aus den neuen nocta-sysconf-Schlüsseln.
- Design-Thread: Eigenes Terminal `nocta-terminal` (D-023, Rust: sctk-Fenster mit Compositor-Glas, eigenes Zeichnen mit JetBrains Mono, alacritty_terminal für PTY/Parser/Scrollback). 5 Unit-Tests (Palette, Tastenkodierung, Zeichnen von Farbe/Hintergrund/Transparenz, Rastergröße). Im Headless-Compositor mit fish geprüft: `ls --color /usr` per IPC-Tasten getippt → farbige Ausgabe; Maximieren passt Spalten/Zeilen an; `seq 200` + Umschalt+Bild↑ blättert im Verlauf (Screenshot docs/screenshots/2026-12-17-nocta-terminal.png). Umfang und Lücken: KI-TERM-001. Dabei behoben: Maximieren ignorierte die Leiste (Titelleiste lag darunter) – nutzt jetzt den nutzbaren Bereich.
- Design-Thread: nocta-terminal kann jetzt Text auswählen (Ziehen, Doppelklick Wort, Dreifachklick Zeile), Strg+Umschalt+C/V über die Wayland-Zwischenablage, mittlere Maustaste/Umschalt+Einfg für den Auswahl-Puffer und Bracketed Paste (ESC wird aus eingefügtem Text entfernt). Der Compositor bietet dafür jetzt zusätzlich `zwp_primary_selection` an. Geprüft im Headless-Compositor mit bash: „hallo welt“ per Maus markiert, kopiert und eingefügt; „foo“ per Doppelklick markiert und per Mittelklick eingefügt – bash zeigt den Text als Bracketed Paste markiert. 6 Unit-Tests im Terminal, Compositor-Tests grün.
- Design-Thread: nocta-terminal gibt die Maus an Programme weiter (xterm-Modi 1000/1002/1003, SGR 1006, X10; Umschalt hält die eigene Auswahl), Schriftgröße per Strg+Plus/Minus/0 (Schriften werden dabei nicht neu von der Platte gelesen) und ganzzahlige HiDPI-Skalierung. Geprüft im Headless-Compositor: Ein Python-Programm mit Mausmodus empfing `ESC[<0;5;3M`, Zieh-Berichte `ESC[<32;…M`, Loslassen `…m` und Rechtsklick; Umschalt+Ziehen erzeugte keinen Bericht. Mit dem neuen Testschalter `NOCTA_SCALE=2` zeichnet das Terminal scharf in doppelter Auflösung, Strg+= vergrößert die Schrift. 7 Unit-Tests (neu: Mauskodierung).
- Design-Thread: Bildschirmskalierung (D-025). Einstellungen → Anzeige → Skalierung (100/200/300 %) wirkt sofort und wird gespeichert; Compositor rastert Chrom, Glas, Schatten und Hintergrund in Gerätepixeln. Geprüft im Headless-Compositor bei 2560×1600: In den Einstellungen 200 % gewählt → Ausgabe meldet Skalierung 2 und 1280×800 logisch, Leiste/Dock/Fenster werden doppelt so groß und bleiben scharf (Titelleisten-Ausschnitt vergrößert geprüft), Fenster wird in den Bildschirm geschoben, `~/.config/nocta/display` enthält `scale=2`, `nocta-ctl state` liefert 2. Alle Compositor-Tests grün. Lücken: KI-COMP-006.
- Design-Thread: Zwischenstufen 125/150/175/250 % (wp_fractional_scale_v1, wp_viewporter) und Mauszeiger in Gerätepixeln (DRM; Position jetzt korrekt in Gerätepixeln umgerechnet). Geprüft headless bei 2560×1600: `nocta-ctl set scale 1,5` → 1707×1067 logisch, Einstellungen zeigen „150 %“, Titelleiste scharf, Hintergrund deckungsgleich mit 100 % (Fehler dabei gefunden und behoben: das Hintergrundbild wurde bei gebrochener Skalierung vergrößert ausgeschnitten). Zeiger-Rasterung per Test bei 1× und 2× geprüft; auf echter Hardware nicht getestet.
- Design-Thread: Schließ-Animation auch, wenn eine App sich selbst beendet (vorgehaltenes Standbild ≤ 1 s, KI-COMP-010). Geprüft mit 6× Zeitlupe: `nocta-terminal -e bash -c '…; sleep 4'` – nach dem Programmende blendet das Fenster sichtbar aus, statt schlagartig zu verschwinden. Compositor-Tests grün.
- Design-Thread: nocta-terminal hat Tabs (eigenes Terminal und eigene Shell je Tab, Tableiste ab zwei Tabs mit Titel vom Programm). Geprüft im Headless-Compositor: drei Tabs per Strg+Umschalt+T geöffnet, Strg+Bild↑ wechselt, Klick auf Tab 1 wählt ihn (Fenstertitel folgt), `exit` schließt den Tab, Strg+Umschalt+W den nächsten, danach verschwindet die Leiste; `exit` im letzten Tab beendet das Fenster. 8 Unit-Tests.
- Design-Thread: Update-Manager. Store-Seite „Updates“ zeigt Gesamt- und Paketgröße, Änderungsprotokoll je Paket zum Aufklappen und einen Neustart-Hinweis. Neuer Dienst `nocta-update-check` (in nocta-session) sucht im Hintergrund über PackageKit und meldet neue Updates als Mitteilung; Klick öffnet den Store. Abschaltbar in Einstellungen → System bzw. `nocta-ctl set update_check off`. Geprüft im Container mit echtem packagekitd (157 Updates, `--once` in 2–3 s, Toast erscheint, Klick öffnet „Software“). Lücken: KI-UPD-001.
- Design-Thread: Installer-Oberfläche `nocta-installer` (apps/installer, Qt/QML, D-026) auf dem Backend `nocta-install` des Kern-Threads. Im Headless-Compositor mit echtem Backend im Trockenlauf komplett durchgeklickt (Plattenwahl, Konto, Überblick, Fortschritt, Fertig) sowie Fehlerweg; 6 Qt-Tests. Echte Installation erst nach VM-Test des Kern-Threads nachgewiesen. Lücken: KI-INST-001. Bildschirmfotos docs/screenshots/2026-12-17-installer-*.png.
- Design-Thread: Mehrere Bildschirme. Headless-Backend kann mehrere Ausgänge (`--size A,B`), neue Fenster und Shell-Flächen ohne Wunschausgang öffnen auf dem Bildschirm unter dem Mauszeiger, Maximieren und Popups richten sich nach dem Bildschirm des Fensters, Super+Umschalt+←/→ schiebt Fenster auf den Nachbarbildschirm, `nocta-panel` legt je Bildschirm eine Leiste an. Nachweis: Ende-zu-Ende-Test mit zwei Ausgängen, Bildschirmfoto docs/screenshots/2026-12-17-zwei-bildschirme.png. Lücken: KI-COMP-011.
- Design-Thread: Systemwiederherstellung. Einstellungen → Wiederherstellung (Punkte anzeigen, anlegen, zurücksetzen mit Rückfrage, Neustart) auf nocta-snapshot; Store legt vor „Alle aktualisieren“ einen Punkt an. Im Headless-Compositor mit Testmodus durchgeklickt, Abbruchweg im Store mit echtem PackageKit. Außerdem: `--backend headless-gles` (GLES-Renderpfad wie DRM ohne Bildschirm) mit Test `gles_survives_client_exit`. Lücken: KI-REC-001.
- Design-Thread: Dateimanager `nocta-files` (Qt/QML + C++, `apps/files`): Orte, Verlauf, Brotkrumen, Suche, Raster mit eigenen Datei-Icons, Neuer Ordner, Umbenennen, Kopieren/Ausschneiden/Einfügen, Papierkorb (freedesktop, nie endgültig löschen), versteckte Dateien, Öffnen über die Standard-App. 7 Qt-Tests (`fs-test`, echtes Dateisystem). Ende-zu-Ende im Headless-Compositor geprüft: Strg+Umschalt+N + Name tippen legt „Fotos“ an, Entf verschiebt die gewählte Datei nach ~/.local/share/Trash (Screenshot docs/screenshots/2026-12-17-dateien.png). Dabei gefunden und behoben: Fehlt ~/.local/share, legte Qt den Papierkorb an einem falschen Ort an.
- Design-Thread: Aufgabenverwaltung `nocta-tasks` (Qt/QML + C++, `apps/tasks`): CPU-/Speicherlast mit Verlauf, Prozessliste aus /proc (CPU-Anteil als Differenz, Speicher = RSS, Kernel-Threads ausgeblendet, volle Namen statt 15-Zeichen-comm), Sortieren, Suche, Beenden mit Bestätigung (SIGTERM, nach 3 s „Sofort beenden“ = SIGKILL). 5 Qt-Tests (`procs-test`, u. a. echtes Beenden eines Kindprozesses). Ende-zu-Ende im Headless-Compositor: Lastprozess angeklickt, Entf, Enter → Prozess beendet (Screenshot docs/screenshots/2026-12-17-aufgabenverwaltung.png). Dabei gefunden: Repeater mit wechselndem Modell in einem Layout stürzt unter Qt 6.4 ab – Modelle jetzt fest.
- Kern-Thread: nocta-pe W6/W6b – Windows-Fensterprogramme als Nocta-Fenster (user32/gdi32 in Software, D-021), eingebaute Steuerelemente BUTTON/EDIT/STATIC, MessageBox, IsDialogMessage, Ressourcen (LoadString) und Dialoge aus .rc-Vorlagen (W6c), Menüleisten, Kontextmenüs und Tastenkürzel (W6d, aufgeklappte Menüs als `xdg_popup` mit Grab; dafür hat der Compositor jetzt echte Popup-Grabs), Listen- und Kombinationsfelder (W6e). Nachweis: `tests/pe/gui.c`, `controls.c`, `dialog.c`, `menu.c` und `lists.c` laufen im headless-Compositor (Pixel, Klick, Tippen, MessageBox mit Eingabetaste, Schließen mit Exitcode). nocta-sysconf um Tastaturbelegung (Compositor übernimmt sie im Betrieb, Test `keymap`), Sprache, automatische Anmeldung, Firewall (nftables) und Bluetooth erweitert (Unit-Tests im Testverzeichnis; Firewall/Tastatur/Sprache zusätzlich als `sysconf2` im VM-Boot-Test).
- Kern-Thread (2026-12-17, Abend): Btrfs-Root mit @/@home/@snapshots, snapper, `nocta-snapshot` (D-024) – Zurücksetzen in der VM nachgewiesen (`rollback=ok`: Snapshot, Änderung, restore, Neustart, alter Stand, /home unberührt). Installer-Backend `nocta-install` (D-026) – Installation auf zweite Platte und Start davon in der VM nachgewiesen (`install=ok installboot=ok`). nocta-pe W6d/W6e: Menüs (Maus, Tastatur, Kürzel, Kontextmenü), LISTBOX/COMBOBOX (Tests `menu.c`, `lists.c`).
- Kern-Thread (2026-12-23): Steam-Vorbereitung. Xwayland im Compositor (D-040: X11-Fenster, Fokus, Vollbild, Maximieren, Zwischenablage beidseitig, wlr-data-control; Test `x11_window_focus_fullscreen_and_clipboard` mit echtem Xwayland, VM-Prüfung `x11=ok`). pointer-constraints und relative-pointer für Spiele (`tests/pointer_lock.rs`). 32-Bit-Mesa/Vulkan und `nvidia-driver-libs:i386` im Abbild, „Steam installieren“ mit Lizenzbestätigung durch den Benutzer (D-041, VM-Prüfung `multiarch=ok`, Steam-Lauf optional per CI `steam=true`). Lücken: KI-X11-001, KI-COMP-011, KI-STEAM-001.

### Widescreen 21:9 und 32:9 (Design-Durchgang)
- Bei 3440x1440 und 5120x1440 headless geprüft: Leiste, Dock, Launcher, Kontrollzentrum, Sperrbildschirm und Anmeldung (greeter) sitzen mittig bzw. am rechten Rand und skalieren nicht mit.
- Hintergrundbild: Leuchtflecken waren rund (keine Verzerrung), wuchsen aber mit der langen Diagonale und färbten auf 32:9 alles ein. Jetzt misst die Größe an einem Bezugsrahmen zwischen 16:9 und der echten Breite; 16:9 bleibt unverändert. Test `ultrawide_keeps_glow_size_of_same_height`.

### Alt+Tab-Umschalter überarbeitet (Design-Durchgang)
- Auswahl nicht mehr als volle Akzentfläche, sondern zartes Akzentglas mit Haarlinie, Glanz und kurzer Leuchtmarke links; Text bleibt in seiner Farbe.
- Jede Zeile zeigt das echte App-Icon (neues Modul app_icon.rs: `app_id` → Desktop-Eintrag → Icon aus Nocta/hicolor/Pixmaps, PNG oder SVG über resvg, je App zwischengespeichert) und darunter den Anzeigenamen aus dem Desktop-Eintrag („Dateien“ statt „nocta-files“). Ohne Icon eine Monogramm-Kachel in fester Farbe aus dem App-Namen.
- Titel gleich App-Name: nur eine Zeile statt doppelt „foot / foot“.
- Headless-Test prüft jetzt die Leuchtmarke statt der vollen Akzentzeile.

### Lautstärke-Einblendung und Mixer nachpoliert (Design-Durchgang)
- Einblendung (chrome::osd): Symbol links in runder Mulde (Lautsprecher mit 0–3 Wellen je Pegel, Kreuz bei stumm, Sonne für Helligkeit, Mikrofon), Prozentzahl bündig mit dem Balkenende, Balken als eingelassene Rinne mit Lichtkante in der Füllung. Headless-Test misst den Balken an der neuen Stelle mit Toleranz.
- Kontrollzentrum: App-Regler zeigen das App-Icon (16 px, aus dem PipeWire-Symbolnamen, sonst Ersatz-Icon) vor dem Namen, gedimmt wenn stumm.
- Einstellungen → Ton: App-Zeilen mit App-Icon (neuer Bildlieferant `appicon` in nocta-settings, NRow mit optionalem `icon` und Monogramm-Kachel als Ersatz), stumme App-Regler gedämpft. Headless mit nachgestellten `nocta-ctl audio`-Daten geprüft.

### Schließanimation neu: Tuch statt Kacheln (2026-12-24)
- Die Kachel-Variante mit aufgeklebtem schwarzem Kreis ist ersetzt. Neues Modul hole.rs: Das Standbild bleibt eine zusammenhängende Fläche und wird wie ein Tuch, das man in der Mitte durch ein Loch zieht, eingezogen. Die Mitte verschwindet zuerst, unregelmäßige strahlenförmige Falten laufen nach außen, dazu Knüllfalten mit Licht von oben links und Schatten in den Tälern; Ränder und Ecken kommen zuletzt an. Kein sichtbares Loch.
- Umsetzung als CPU-Verzerrung (umkehrbare Abbildung je Zielpixel, Abbildung auf 4-px-Gitter, bilinear aus einer Mip-Kette, bis 4 Threads, Pixelbudget 380k): gleich auf GLES und Pixman. Gemessen ~9 ms je Bild bei 1100x760 auf 4 Kernen (Test `hole_frame_time`, ignoriert), Mip-Kette einmalig ~9 ms.
- Tests: Anfang = Fenster, Ende leer; innerer Bereich lückenlos deckend; schrumpft zur Mitte. Einzelbilder in Zeitlupe auf Risse, Kanten und abgelöste Inseln geprüft (Inseln durch Randausklang des Versatzes behoben).
- Dauer: motion.close + 380 ms.

### Terminal und Aufgabenverwaltung (Design-Durchgang, 2026-12-24)
- Terminal (foot): Schrift JetBrains Mono 10,5 (Paket war schon im Image, Rückfall monospace), Zeilenhöhe 15, Fenstertitel „Terminal“. Farben und Glas passten schon (headless mit Farbtabelle, git log und ls geprüft).
- Aufgabenverwaltung: Prozesszeilen zeigen echte App-Icons, sonst den Anfangsbuchstaben. Der Bildlieferant liegt jetzt geteilt in apps/shared/iconprovider.h (Einstellungen und Aufgabenverwaltung) und findet Icons auch über Desktop-Einträge (Programmname aus Exec, StartupWMClass); ohne Treffer liefert er 1×1 durchsichtig statt einer Qt-Warnung je Abruf.

### Nocta-Terminal: ausklappbare Tab-Anzeige (2026-12-24)
- Griff „Tabs“ oben rechts, auch bei nur einem Tab. Ausgeklappt: Tabs wählen, mit × oder Mittelklick schließen, mit Plus neu öffnen (`crates/nocta-terminal/src/tabs.rs`). Ersetzt die feste Leiste ab zwei Tabs. Titel in Inter statt in der mit Strg+Plus wachsenden Terminalschrift.
- Nachweis: im Headless-Compositor mit fish durchgeklickt (aufklappen, Plus, wechseln, tippen, × und Mittelklick, von selbst zuklappen beim letzten Tab, zehn Tabs, Textauswahl aus dem Terminal bis über die Leiste), Bewegung in Zeitlupe begutachtet, scharf mit NOCTA_SCALE=2. 5 neue Unit-Tests. Auf echter Hardware noch ungesehen.

### Alltag: Updates, Schlüsselbund, Suche, Fenster (2026-12-24, D-095 bis D-099)
- /etc-Dateien kommen mit Updates (D-095, `usr/lib/nocta/etc-sync`): unveränderte Dateien werden ersetzt, eigene Änderungen bleiben (neue Fassung als `.nocta-neu` daneben), gelöschte bleiben gelöscht. Nachweis: lokal mit Ersatz-Wurzel; der Update-Test in der VM prüft es (`etc:`-Zeilen), Lauf mit neuem Paket steht noch aus.
- Schlüsselbund (D-096): Electron-Apps (Claude) erkennen den Secret Service über `GNOME_DESKTOP_SESSION_ID`. Bei automatischer Anmeldung legt keyring-setup einen leeren Schlüsselbund im Klartextformat an (`--unlock` mit leerer Eingabe tat nichts, im VM-Lauf gefunden). Nachweis: lokal über zwei Sitzungen ohne Nachfrage gespeichert und gelesen; VM-Merker `keyringauto=ok` steht noch aus.
- Einstellungen durchsuchen (D-097): Suchfeld in der Seitenleiste (Strg+F) und im Starter, Sprung mit Aufblinken der Zeile. Nachweis: Headless-Screenshots.
- Fenster (D-098): Layout-Auswahl erst nach 400 ms Halten oben, größere Greifränder, Alt+Tab ändert beim Blättern den Stapel nicht, Strg+Umschalt+Esc öffnet die Aufgabenverwaltung, Doppelklick auf die Titelleiste maximiert, ein Klick auf die Titelleiste ändert nichts mehr an der Größe. Nachweis: Headless-Tests.
- Stapel (D-099): Nur das oberste Fenster an einer Stelle zählt (keine Treffer durch ein Fenster hindurch auf verdeckte Titelleisten); neue Lage oder Größe (X11-Configure, Maximieren, Vollbild) legt kein Fenster mehr nach oben. Nachweis: Headless-Tests, die auf dem alten Stand rot sind.
- Leiste und Schnelleinstellungen zeigen Ethernet, wenn kein WLAN verbunden ist. Dock und Fenstersymbole: die genaueste Starterdatei gewinnt (Terminals hatten teils das Steam-Symbol). Paketquelle: ein älterer Lauf überschreibt kein neueres Paket mehr.
- Auf dem echten PC noch ungesehen; kommt mit dem nächsten Update.

### GPU-Wachhalter gegen Einfrieren auf RTX 50 (2026-12-25, D-143)
- `nocta-gpu-wach` läuft von selbst mit, solange ein Proton-Spiel offen ist. Nachweis: Test auf Mesas llvmpipe (Aufgaben laufen durch, sauberes Ende), `tests/x11_games.rs` (startet nur bei `steam_app_*`, endet danach). Wirkung auf der RTX 5070 Ti ungeprüft (KI-GAME-002).

### WLAN findet Netze (2026-12-25, D-146)
- `wpasupplicant` und `wireless-regdb` kommen mit Abbild und Update, die Einstellungen melden eine fehlende
  oder nicht bereite WLAN-Karte. Nachweis: Unit-Test `wifi_device_state`; Boot-Test `wlan=ok` mit
  simulierten Funkkarten (CI). Auf dem Framework Laptop 12 noch unbestätigt.

### Bildschirmhelligkeit am Laptop (2026-12-25, D-147)
- Regler, Einstellungen und Helligkeitstasten setzen die Helligkeit über logind; vorher fehlte das Schreibrecht. Nachweis: `tests/brightness.rs` (nachgestelltes logind, echter D-Bus) und Unit-Test für den direkten Weg. Auf dem Framework Laptop 12 noch ungesehen.

### WLAN-Bedienung und Bluetooth (2026-12-25, D-148)
- Einstellungen: „Neu suchen“, „SSID eingeben“, Anmeldung mit Benutzername, Hinweis auf Anmeldeseiten, eigene Seite Bluetooth.
  Kontrollzentrum: Kachel Bluetooth, Zahnrad an beiden Kacheln. Nachweis: `tests/radio.rs` (Koppeln mit Codevergleich,
  Schulnetz mit falschem und richtigem Passwort), Unit-Tests in network.rs, bluetooth.rs und control.rs, echtes
  NetworkManager 1.46 nimmt alle Profilarten an, headless durchgeklickt. Boot-Test `wlanjoin=ok` mit simuliertem Funk.
  An echten Geräten und echten Schulnetzen ungeprüft (KI-NET-001, KI-BT-001).

### Laptopdeckel (2026-12-25, D-159)
- Zuklappen schaltet den eingebauten Bildschirm sofort aus, auch wenn die Bereitschaft ausbleibt; mit externem Bildschirm
  ziehen die Fenster dorthin. Nachweis: drei Tests in `tests/headless.rs` (nachgestellter Schalter). Am Gerät ungeprüft
  (KI-POWER-001).

### Auswahllisten in Java-Programmen (2026-12-25, D-165)
- Der angeklickte Eintrag wird übernommen. Nachweis: `tests/x11_menus.rs` und ein Swing-Programm von Hand (Fenster und
  Dialog, Liste innerhalb und außerhalb des Fensters, zwei Bildschirme, Zoom 125 %, mit Tipps). Mit PokeRandoZX am Haupt-PC ungeprüft.

### Bausteine für OneNote (2026-12-26)
- GDI+ mit Linienenden und mehr Pfaden, Netzliste (NetworkListManager), Objekttabelle, eigene RichEdit-Bibliothek von
  Programmen, TerminateProcess ohne Aufräumen. Nachweis: Test `office_parts` in 64 und 32 Bit. OneNote erreicht damit in
  einer Wegwerf-Umgebung das Hauptfenster, die Tinten-Klasse war dort nur eingetragen, nicht vorhanden (KI-PE-075).

### Direct2D-Effekte (2026-12-26)
- Zwölf eingebaute Effekte, eigene Effekte von Programmen mit Pixelshadern und Bilder des Programms als Malziel. Nachweis:
  Test `software_effects` in 64 und 32 Bit, Unit-Tests in filter.rs und author.rs. OneNote zeigt damit in der
  Wegwerf-Umgebung sein Menüband samt Beschriftungen (KI-PE-075).

### Fragefenster und Textbreite (2026-12-26)
- TaskDialog und TaskDialogIndirect sind selbst gebaut, Texte auf Deutsch und Englisch. Nachweis: Test `task_dialogs` in 64
  und 32 Bit, Unit-Tests in taskdlg.rs. In OneNote selbst noch nicht gesehen: Nach mehreren Abstürzen beendet es sich
  beim Start, ohne ein Fragefenster anzufordern (KI-PE-075).

### Tinte und Objektkennungen (2026-12-26)
- InkDisp mit Strichen, Sammlungen, Stifteigenschaften, Treffertests und Verformungen, dazu CreateItemMoniker und VarR4FromStr.
  Nachweis: Tests `ink` und `office_parts` in 64 und 32 Bit, Unit-Tests in ink/model.rs. OneNote zeigt damit in der
  Wegwerf-Umgebung sein Hauptfenster ohne nachgeholfene Registry-Einträge und ohne Testhilfen (KI-PE-075). Speichern und
  Laden von Tinte fehlen (KI-PE-081).

### Lizenzdienst und AES-Schlüssel (2026-12-26)
- slc und sppc antworten wahrheitsgemäß, dass keine Lizenz da ist, dazu AES-Schlüssel der CryptoAPI. Nachweis: Test
  `keys_and_licenses` in 64 und 32 Bit, Beispiele von NIST als Unit-Test. OneNote meldet statt eines Fehlers „Unlicensed
  Product“ und zeigt den Lizenzvertrag (KI-PE-075, KI-PE-082).

### Tinte speichern und laden (2026-12-26)
- InkDisp speichert und lädt Microsofts Format ISF, roh und als Base64. Nachweis: Die Beispieldatei aus Microsofts Dokumentation
  (zwölf handgeschriebene Striche) geht vollständig auf (`microsofts_sample`), dazu Test `ink` in 64 und 32 Bit (KI-PE-081).

### OneNote bis zum leeren Notizbuch (2026-12-26)
- SHGetSettings, GetTextCharset und MsiGetUserInfo ergänzt; an den ersten beiden brach OneNote ab. In der Testumgebung kommt
  es über Lizenzvertrag und Datenschutzhinweise bis zum leeren Notizbuch, das Anlegen eines Abschnitts bricht noch ab
  (KI-PE-075). Nachweis: Tests `netz_und_shell`, `office_start` und `msi_dll_and_msiexec_from_programs`, 64 und 32 Bit.

### OneNote schreibt (2026-12-26)
- In der Testumgebung öffnet OneNote Notizbuch, Abschnitt und Seite, nimmt Text an und zeigt ihn nach dem Neustart wieder,
  ohne Testhilfen. Dafür gebaut: WinRT-Klassen PropertyValue und DispatcherQueue, Größe der Cache-Zeile, einige kleine
  Funktionen und GDI+ mit Abbildungen, Regionen, Ausschneidebereichen, Verläufen, Mustern, gestrichelten Stiften und
  Farbmatrizen. Nachweis: Tests `modern_runtime`, `office_start` und `gdiplus_shapes`, 64 und 32 Bit (KI-PE-030, 075, 083).

### Netzabrufe für Windows-Programme (2026-12-26)
- WinHTTP und WinINet rufen Seiten wirklich ab, mit TLS, Proxy, Cookies, Weiterleitungen und WebSocket. Nachweis: Tests
  `winhttp_requests`, `winhttp_and_wininet_tls` und `wininet_requests` in 64 und 32 Bit gegen einen eigenen Server, Unit-Tests in
  http.rs, nethandle.rs, websocket.rs und weburl.rs. OneNote stellt damit seine Anfragen und fragt beim Anmelden
  Microsofts Einstellungsdienst; weiter ist es in der Testumgebung nicht prüfbar (KI-PE-059, KI-PE-075).

### OneNote fragt nach Abstürzen (2026-12-26)
- Nach mehreren Abstürzen beendete sich OneNote beim Start wortlos: Es wollte über dem Schreibtisch fragen, wie es starten soll,
  und Nocta ließ das Schreibtisch-Fenster nicht als Fenster gelten. Jetzt erscheint die Frage, „Start Normally“ führt ins
  Notizbuch. Nachweis: Test `notepadpp_parts` in 64 und 32 Bit, in der Wegwerf-Umgebung gesehen (KI-PE-075).

### OneNotes Installer kommt über das Startbild hinaus (2026-12-26)
- Er drehte sich endlos: Während ein Fehlerbehandler eines 32-Bit-Programms läuft, muss Windows' eigener Eintrag in der Kette
  FS:[0] stehen, sonst hängt die C++-Laufzeit von MSVC den fangenden Rahmen an sich selbst. Betraf jedes 32-Bit-Programm mit
  statischer Laufzeit, das im Catch-Block noch einmal wirft. Nachweis: Test `wow32_structured_exceptions`.
- Was er einrichten soll, steht in einer zweiten Unterschrift in der Datei. Nocta liest signierte Nachrichten jetzt aus.
  Nachweis: Test `signed_messages` in 64 und 32 Bit, Unit-Tests in certmsg.rs (KI-PE-037, KI-PE-075).
- `NOCTA_PE_CALLTRACE=/pfad` schreibt den Mitschnitt je Prozess in eine Datei, denn dieser Installer liest die Ausgabe
  seiner Kindprozesse.

### OneNotes Installer startet Click-to-Run (2026-12-26)
- Er lädt Microsofts Pakete, prüft und entpackt sie, liest seine Versionsliste, besteht die Vorprüfungen, legt
  `OfficeClickToRun.exe` ab und startet es. Dort geht es weiter: Dem Dienst fehlen Funktionen, vor allem RPC (KI-PE-075).
- Dafür gebaut: ein eigenes MSXML 6 mit XPath (Test `xml_documents`), Prüfung unterschriebener Kabinette (D-176),
  Zertifikatszwecke (Test `certificate_chains`) und kleine Installationshilfen (Test `setup_helpers`), alles in 64 und 32 Bit.
- WinHttpOpenRequest hinterlässt nach Erfolg keine alte Fehlernummer mehr; der Installer hielt sie für einen Fehlschlag.

### OneNotes Installer lädt OneNote (2026-12-26)
- Click-to-Run richtet seinen Dienst ein, startet ihn und gibt ihm Aufträge; der Dienst lädt OneNote, das Fenster zeigt den
  Fortschritt. Dafür gebaut: RPC mit NDR zwischen Programmen (D-177, KI-PE-085), IStream über Dateien, Identität des
  Aufrufers je Thread und rund 50 kleine Funktionen für Dienste und Installer. Nachweis: Tests `remote_calls` (zwei Prozesse)
  und `client_parts` in 64 und 32 Bit. Ein vollständiger Durchlauf steht noch aus (KI-PE-075).
- `__fastfail` beendet ein Programm mit 0xC0000409 und einer Meldung. Meldungen von Nocta reißen kein Programm mehr mit, wenn
  niemand sie liest. Fenstertitel zeigen die unsichtbaren Zeichen für die Schreibrichtung nicht mehr als Kästchen.

### OneNotes Installer lädt vollständig (2026-12-26)
- Alle 10.098 Teile kommen an. Beim Abschließen legt der Dienst Verknüpfungen an und prüfte sie danach vergeblich, weil Nocta
  immer das Ziel meldete. Jetzt melden die Abfragen die Verknüpfung selbst wie unter Windows (KI-PE-086). Nachweis: Test
  `system_folders_ini_and_shell_operations` in 64 und 32 Bit.
- Dazu gebaut: JPEG und GIF in GDI+ (KI-PE-030), Zeitzonen, die ein Programm selbst mitbringt, und das Land des Benutzers.
- Ein abgebrochener Installationsversuch lässt sich wiederholen: PathGetDriveNumber kennt jetzt die lange Schreibweise `\\?\C:\`.

### OneNotes Dienst richtet die Dateien ein (2026-12-26)
- Der Dienst legt jetzt alle Dateien ab, trägt OneNote in die Registry ein und startet Microsofts Integrator. Dafür gebaut:
  Rechte, die ein Objekt von seinem Elternobjekt erbt, Windows-Rechte als Text (SDDL, vorher nur eine leere Hülle) und Hilfen
  aus ntdll. Nachweis: Test `private_object_rights_and_ntdll_helpers` in 64 und 32 Bit.
- Verknüpfungen lassen sich mit FILE_FLAG_OPEN_REPARSE_POINT selbst öffnen, statt nur ihr Ziel (KI-PE-086).
- Ein Teil eines XML-Dokuments bringt seine Namensräume mit und lässt sich allein wieder einlesen; MSXML-Fehler stehen im Protokoll.

### OneNotes Dienst schließt die Einrichtung ab (2026-12-26)
- MSXML kann jetzt Umwandlungen (XSLT) und prüft Dokumente gegen XML-Schemas. Damit prüft der Dienst die Beschreibung seines
  Pakets. Nachweis: Test `xml_transforms_and_schemas` in 64 und 32 Bit.
- Programme können nachschlagen, welcher Ordner hinter einem Namen wie ProgramFilesX64 steckt (KnownFolderManager, KI-PE-087).
- Die Registry schreibt bei einer Änderung nur noch die Änderung, und gleichzeitige Prozesse verlieren nichts mehr (D-179).
  Nachweis: Test `registry_keeps_changes_of_parallel_processes`.
- Aufgabenplanung: `schtasks` legt Aufgaben an, ändert, zeigt, startet und löscht sie; ein eigener Planer führt sie zu ihren
  Zeiten aus (D-180, KI-PE-088). Nachweis: Test `scheduled_tasks_run`.
- Lizenzdokumente legt der Lizenzdienst jetzt ab. Als lizenziert gilt dadurch nichts (KI-PE-082).

### OneNote startet aus der echten Installation (2026-12-26)
- Der Installer läuft bis zum Ende, danach öffnet OneNote Begrüßung, Hauptfenster und Lizenzvertrag. Von Hand gesehen in der
  Wegwerf-Umgebung, ohne Eingriff in die Installation.
- Dafür gebaut: rund 30 Funktionen aus ntdll, die Microsofts Startschicht (App-V) direkt ruft (Test `native_calls`), der
  Ordner `VFS` eines Pakets über den Systemordnern (D-181, Test `package_folders_over_system_folders`) und Auskünfte über
  Produkte, die Office selbst beim Windows Installer anmeldet (Test `products_registered_by_programs`), alles in 64 und 32 Bit.
- Fenstertexte zeigen Steuerzeichen für die Schreibrichtung nicht mehr als Kästchen.

### WLAN-Seite meldet nichts Falsches mehr (2026-12-26)
- Die Einstellungen zeigten „NetworkManager (nmcli) nicht gefunden“ und einen gesperrten Schalter, solange die erste Suche lief
  (auf echten Karten viele Sekunden). Jetzt kommen Zustand und bekannte Netze sofort (`nocta-ctl wifi now`), die Suche läuft danach.
- Antwortet NetworkManager wirklich nicht, steht der echte Grund da (fehlt, läuft nicht, Fehlermeldung); eine einzelne missglückte
  Abfrage lässt die Anzeige stehen. Nachweis: Test `wifi_state_comes_without_a_scan_and_names_the_real_problem`; headless mit
  Ersatz-`nmcli`, dessen Suche 12 Sekunden dauert, vorher und nachher. Auf dem Framework noch unbestätigt.
- Leiste, Kontrollzentrum und `nocta-ctl state` lösen keine WLAN-Suche mehr aus (D-182). Nachweis: Test
  `reading_the_state_never_scans`. Der Fehlerbericht enthält jetzt das WLAN ohne Netznamen (Test
  `report_shows_wifi_trouble_without_names`).
- Neu verbinden, „zuletzt benutztes“ oder „bestes“ Netz, Schalter je Netz, WLAN-Infos (Signal, Sicherheit, Adressen, Lease, Kanal),
  NAT-Typ auf Knopfdruck, Passwort und QR-Code (D-183). Nachweis: Tests in `wifi.rs` (auch NAT-Typ gegen zwei nachgestellte
  STUN-Server), headless durchgeklickt, der QR-Code aus dem Bildschirmfoto ließ sich lesen. Boot-Test `wlankeep=ok`.

### OneNote sieht aus wie OneNote (2026-12-26)
- Im echten OneNote gesehen: Alle Symbole und die Titel in der Seitenliste sind da, „Datei > Öffnen“ zeigt „Dieser PC“ und
  „Durchsuchen“, und beim Schließen stürzt es nicht mehr ab.
- Symbole fehlten, weil eine einzige unbekannte Verrechnung (MASK_INVERT) in Direct2D das ganze Bild verwarf. Titel fehlten,
  weil GetObject die Höhe eines Bildes mit Vorzeichen meldete (Windows meldet sie immer positiv, KB 186586). GDI+ führt in
  Bildern jetzt die Deckkraft mit. Nachweis: Tests `software_effects` und `gdiplus_shapes` in 64 und 32 Bit.
- Dreiecksnetze in Direct2D, und jedes Ziel hat ein Gerät (Test `software_graphics`). Beides brauchte OneNote beim Schließen.
- Dazu rund 60 kleinere Funktionen: Formate aufzählen, Text suchen, Bindungskontext, Warten in COM, Netzlaufwerke (Auskunft:
  keine, KI-PE-089) und WebDAV-Adressen (Test `formats_and_text_search`).
- Eine Registry, mit der mehrere Programme gleichzeitig beginnen, verliert nichts mehr (Nachtrag zu D-179).

### OneNote spricht mit Microsofts Servern (2026-12-26)
- Sobald OneNote ins Netz kam, stürzte es ab, weil `webservices.dll` fehlte. Die Bibliothek ist jetzt gebaut: XML lesen und
  schreiben, Daten eines Programms in XML und zurück, SOAP-Dienste aufrufen, auch im Hintergrund (KI-PE-090). Nachweis: Test
  `web_services_soap` gegen einen kleinen Server in 64 und 32 Bit, Unit-Tests in `webservices/tests.rs`.
- Beendet sich ein Programm wegen einer C++-Ausnahme, die niemand fangen darf, steht im Protokoll jetzt, welche es war.
- Der XML-Schreiber von Windows (IXmlWriter), den OneNote nachlädt, ist gebaut. Nachweis: Test `modern_runtime` in 64 und
  32 Bit, Unit-Tests in `xmllite/writer.rs`. Dazu kommen vier Fensterfunktionen (IsGUIThread, ShowWindowAsync,
  CopyAcceleratorTable, CalculatePopupWindowPosition), geprüft im selben Test.
- „Sign in“ erreicht jetzt den nächsten Schritt: OneNote legt ein Fenster mit der eingebetteten Browser-Komponente
  (WebBrowser, Internet Explorer) an, und die fehlt in Nocta. „Sticky Notes“ beendet OneNote (KI-PE-075).
- Zur Fehlersuche: `NOCTA_PE_CALLTRACE=ring` merkt sich je Thread nur die letzten 600 Aufrufe und gibt sie aus, wenn ein
  Programm sich abbricht. Ausnahmen erscheinen sofort mit Aufrufkette. Der volle Mitschnitt bremst OneNote so, dass sich
  Fehler verschieben; der Ring tut das kaum.

### Webseiten in Windows-Programmen: OneNotes Anmeldefenster geht auf (2026-12-26)
- OneNote zeigt die Anmeldung in der alten Browser-Komponente von Windows. Nocta hat sie jetzt: Das Windows-Programm sieht die
  gewohnte Schnittstelle, die Seite lädt und zeichnet das Chromium des Systems ohne eigenes Fenster (D-184, KI-PE-091).
- Nachweis: Test `web_browser_control` in 64 und 32 Bit mit eigenem Server (Laden, Ereignisse, `window.external`, Bild, Klicken und
  Tippen, Formular, Umleitung, Hineinschreiben), dazu ein Unit-Test der Verbindung zu Chromium. Beide überspringen sich, wenn kein
  Chromium installiert ist; `NOCTA_PE_CHROMIUM` nennt ein anderes.
- Im echten OneNote erscheint nach „Sign in“ Microsofts Anmeldeseite mit dem Feld für die E-Mail-Adresse (vier von vier Läufen).
  Angemeldet hat sich dort noch niemand.
- Davor blieb das Fenster meist weiß: OneNote schaltet über einen Zeitgeber vom Wartebild zur Seite um, und Nocta nahm immer den
  ersten fälligen Zeitgeber der Liste. Ein schneller davor ließ die anderen verhungern. Jetzt kommt der am längsten fällige dran,
  Nachsehen ohne Abholen und Filter verbrauchen keinen mehr (Test `timers_take_turns`).

### Laptopdeckel bei schnellem Auf und Zu (2026-12-26, D-185)
- Es zählt der wirkliche Deckelstand laut ACPI, ein spätes Bild schaltet den Bildschirm nicht wieder ein. Nachweis:
  `the_real_lid_state_wins_over_lost_and_wrong_reports` in `tests/headless.rs`. VBlank-Teil und Gerät ungeprüft.

### OneNote: „Sticky Notes“ geht auf (2026-12-27)
- Der Klick beendete OneNote, aus zwei Gründen. xmllite fragte den Datenstrom des Programms nur nach ISequentialStream; der von
  Office nennt nur IStream. So blieb die Liste der Zusatzpakete leer, und OneNote brach ab. Danach fehlte die WinRT-Klasse
  ApiInformation, über die Programme fragen, was das System kann.
- Beides ist da (Test `modern_runtime`, 64/32 Bit). ApiInformation nennt nur Klassen, die Nocta wirklich hat, und keinen Vertrag.
- Nachweis im echten OneNote: Das Fenster geht auf, zeigt Knöpfe, Tipps und die Aufforderung zur Anmeldung, OneNote läuft weiter.

### OneNote: Symbole in „Sticky Notes“ (2026-12-27)
- Plus, Schließen, Lupe und die anderen Symbole fehlten, weil OneNote sie als SVG malt und Nocta das in Direct2D nicht konnte. Jetzt
  liest Nocta SVG, malt es in der Auflösung des Ziels, und Programme können es umfärben und umbauen (Test `svg_pictures`, 64/32 Bit).
- Dazu die WinRT-Klasse Windows.Foundation.Uri, die OneNote beim Aufbau dieses Fensters verlangt (Test `modern_runtime`).
- Nachweis im echten OneNote: Alle vorher leeren Stellen im Fenster zeigen ihr Symbol.

### OneNote einrichten: kein Hänger mehr kurz vor Schluss (2026-12-27)
- Auf dem PC des Nutzers stand der Balken zehn Minuten bei etwa 90 %. Der Installer rief das Teilpaket `C2RInt.16.msi` aus einem
  Programm im Office-Paket auf. Nocta hielt Ordner für vorhanden, die es nur im Paket gab, legte sie nicht an und brach mit 1603 ab.
  Jetzt arbeitet der Windows Installer immer mit den echten Ordnern (Nachtrag zu D-181, Test `installing_from_a_packaged_program`).
- Nachweis mit Microsofts Installer in der Testumgebung: derselbe Fehler nachgestellt, danach ist dieser Schritt nach 6 Sekunden fertig.
- Seine Fehlerseite beendete ihn bisher, weil Angaben für Bedienungshilfen und Text mit Verweisen fehlten. Beides ist da
  (Tests `accessibility_annotations` und `link_control`, KI-PE-095, KI-PE-093).
- Offen: Auf dem PC des Nutzers beendet sich OneNote direkt nach dem Start. In der Testumgebung startet dieselbe Version. Kurz vor
  dem Absturz suchte es dort zwei Dinge, die Nocta fehlten: die Codepage-Dienste (CMultiLanguage) und das System-Bitmap
  OBM_CHECKBOXES. Beides ist jetzt da (Tests `code_pages_of_mlang`, `frames_and_dibits`, KI-PE-094); ob das reicht, zeigt der PC.
- Fokusrahmen erscheinen in Programmen, die danach fragen, erst nach Tastaturbedienung (WM_CHANGEUISTATE, Test `link_control`).
- Offen: Das Wellenbild im Fenster des Office-Installers verdeckt einen Teil des Fortschrittsbalkens. Ursache ungeklärt.

### Kabel oder WLAN bevorzugen (2026-12-28)
- Schalter „WLAN bevorzugen“ unter Netzwerk, darunter steht, worüber das Internet gerade läuft (D-212). Nachweis: Test
  `wifi_can_go_before_the_cable`; mit echtem NetworkManager 1.46 und zwei virtuellen Kabeln wechselt die Metrik ohne Trennen;
  headless durchgeklickt. Mit echtem Kabel und WLAN zugleich noch unbestätigt.

### OneNote: großes Fenster und Absturzberichte (2026-12-28)
- Bei 3440×1440 verlor OneNote nach dem Öffnen die Verbindung zum Compositor. Zeichnet ein Programm schneller, als der Compositor
  nachkommt, wuchs der gemeinsame Bildspeicher ohne Grenze, bis Wayland ihn bei 2 GiB ablehnte. Jetzt sind je Fläche höchstens
  drei Bilder unterwegs, danach wartet nur das jüngste. Nachweis: echtes OneNote bleibt in dieser Größe offen.
- Offen: Auf dem PC des Nutzers stürzt OneNote eine Sekunde nach dem Hauptfenster ab, mit anderer Ursache (KI-PE-096).
- Dafür schreibt Nocta bei jedem Absturz eines Windows-Programms einen Bericht mit Aufrufkette, Registern und Zustand des
  angesprochenen Speichers nach `~/.local/state/nocta/windows/`. Der Fehlerbericht der Einstellungen nimmt die drei jüngsten mit
  (Tests `unhandled_exception`, `report_takes_the_latest_windows_crashes`).
- Neu: WM_MOUSEHOVER und WM_NCMOUSEHOVER (Test `own_title_bar`).
- timeKillEvent mit TIME_KILL_SYNCHRONOUS wartet einen laufenden Aufruf ab; `sound_playback_and_loopback` scheiterte daran zufällig.

### WhatsApp und Google Kalender in Umbra (2026-12-29)
- Beide liefen noch in Firefox, dort flackerte in WhatsApp die Frage nach dauerhaftem Speicher (Ursache: D-223). Jetzt öffnet sie
  Umbra. Nachweis: Flackern mit Firefox 140 nachgestellt; mit Chromium 159 headless und einer Testseite unter der Adresse von
  WhatsApp 40 gleiche Bilder in Folge, Kennung passt zum Eintrag. Mit echter WhatsApp-Anmeldung noch unbestätigt.
- PDFs aus den Web-Apps öffnen als Tab in Umbra, fremde Seiten bekommen „Zurück zu WhatsApp“, andere Downloads eine Mitteilung.
  Nachweis: headless mit Chromium 159 und Testseite durchgeklickt (Download, neuer Tab, selbes Fenster, Rückweg). PDFs aus dem
  Dateimanager öffnet ab Werk Umbra.

### Dia-Karussell für den Touch-Modus (2026-12-29)
- Von unten hochwischen und halten zeigt alle offenen Apps als Dias im Kreis; antippen öffnet, hochschieben schließt (D-231).
  Nachweis: vier neue Touch-Tests; mit sechs echten Nocta-Apps headless durchgespielt, quer und hochkant. Am Gerät noch
  unbestätigt (KI-INPUT-010).

### WLAN: falsches Passwort, Vergessen, Wartezeiten (2027-01-01)
- Ein falsches Passwort wird als falsch gemeldet und nicht gespeichert, das nächste zählt für sich, „Vergessen“ löscht
  jedes Profil des Netzes, Änderungen erscheinen ohne Warten auf eine Suche (D-246). Nachweis: `tests/radio.rs`,
  Vergessen mit echtem NetworkManager 1.46, headless durchgeklickt; Boot-Test `wlanpasswort` mit simuliertem Funk.
  Auf dem Framework Laptop 12 noch unbestätigt.

### WLAN: verbunden, aber ohne IPv4-Adresse (2027-01-01)
- Fehlt einer Verbindung die gewohnte IPv4-Adresse, fragt Nocta sie neu an, zeigt es unter Netzwerk und im Fehlerbericht
  (D-252). Nachweis: echter NetworkManager 1.46 mit stummem DHCP-Server, kurzer und langer Ausfall heilen von allein;
  Erkennung als Unit-Test, Anzeige headless. Über Funk und am Framework Laptop 12 unbestätigt (KI-NET-003).
- Geht IPv4 mitten in der Verbindung verloren, verbindet Nocta sofort neu statt nur nachzufragen (D-256). Nachweis: wie oben;
  am Repeater des Nutzers unbestätigt.

### Dia-Karussell ging am Laptop nicht auf (2027-01-01)
- Loslassen weit genug oben öffnet jetzt auch, Zittern beim Halten stört nicht mehr (Nachtrag zu D-231). Nachweis: Test
  `shaky_finger_opens_the_carousel`, hochkant mit den Maßen des Framework Laptop 12; mit dem alten Stand scheitert er.
