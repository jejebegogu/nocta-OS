# DECISIONS – Technische Entscheidungen

Format: ID · Datum · Status · Entscheidung · Begründung · Alternativen.
Eine Entscheidung wird nur durch eine neue, begründete Entscheidung ersetzt (nicht gelöscht).

---

## D-001 · 2026-12-17 · angenommen · Arbeitsname „Nocta“
Das System heißt vorläufig **Nocta** (lat. *nox*, Nacht; passt zum Dark-Mode-Fokus).
Komponenten: `nocta-compositor`, `nocta-shell`, `nocta-pe` usw.
Vorläufig: vor einer Veröffentlichung Marken-/Namenskonflikte prüfen.

## D-002 · 2026-12-17 · angenommen · Basis: Debian 13 „trixie“ (stable), später Debian 14
- APT/DPKG/DEB sind nativ vorhanden (Pflichtanforderung).
- Lange Supportzyklen (≈3 Jahre + LTS), große Paketauswahl, gute Hardwareunterstützung.
- Keine Fremdmarke wie bei Ubuntu-Snap-Zwang; volle Kontrolle über Defaults.
- Firmware über `non-free-firmware` (seit Debian 12 offiziell im Installer).
- Kernel: Debian-Kernel, optional `trixie-backports` für neuere Hardware.
Alternativen: Ubuntu LTS (Snap-Zwang, Canonical-Abhängigkeit), Arch (kein APT), Fedora (kein APT).

## D-003 · 2026-12-17 · angenommen · Prozessorarchitektur: x86-64 zuerst, arm64 später
x86-64 ist Pflicht für die Windows-Kompatibilität (x86-64-PE-Code läuft nur nativ ohne Emulator).
arm64-Builds der Desktop-Umgebung sind möglich (Rust/Qt portabel), aber nicht Priorität.
Mindestziel: x86-64-v2 (Debian-Default ist v1; wir bleiben kompatibel mit v1).

## D-004 · 2026-12-17 · angenommen · Display-Protokoll: Wayland, Xwayland für X11-Apps
X11 ist veraltet; Wayland ist Standard. Xwayland sichert Kompatibilität mit alten Linux-Apps.

## D-005 · 2026-12-17 · angenommen · Compositor: eigener Compositor in Rust auf Basis von Smithay
- Smithay ist eine *Bibliothek* (Protokolle, Backends, Renderer), keine Desktop-Umgebung →
  erlaubt laut SPEC §3.
- Rust: Speichersicherheit im kritischsten Prozess des Systems (Absturz = alles weg).
- Eigene Fensterverwaltung, eigene Effekte (Blur, Rundungen, Schatten, Animationen) im
  eigenen Renderpfad (GLES2 über Smithay, Pixman als Software-Fallback und für Tests).
Alternativen: wlroots (C, gute Reife, aber C-Speichersicherheit), Mutter/KWin (verboten, da DE-Kern),
Weston (Referenz-Compositor, schlecht erweiterbar).

## D-006 · 2026-12-17 · angenommen · Shell-Oberflächen und System-Apps: Qt 6 / QML (C++)
- Dock, Systemleiste, Launcher, Kontroll- und Benachrichtigungszentrum laufen als eigene
  Wayland-Clients über `wlr-layer-shell` (Qt-Anbindung: LayerShellQt **als Bibliothek**,
  nicht Plasma).
- QML: GPU-beschleunigt, sehr gute Animationen, Hochwertiges Text-Rendering, ausgereifte
  Barrierefreiheit (AT-SPI), lange gepflegt. Debian trixie liefert Qt 6.8 LTS.
- Ein gemeinsames QML-Modul `Nocta.Design` setzt das Design-System um (siehe DESIGN.md).
- Blur hinter Fenstern macht der **Compositor**, nicht die Apps (eigenes Protokoll
  `nocta-surface-effects-v1`, später ggf. `ext-background-effect-v1`).
Alternativen: GTK4/libadwaita (zieht GNOME-Designsprache), iced (jung, schwache A11y),
Slint (keine Layer-Shell-Unterstützung upstream, kleineres Ökosystem).

## D-007 · 2026-12-17 · angenommen · Windows-Kompatibilität: eigene Schicht „nocta-pe“ in Rust
- **Kein Wine/Proton** (Pflichtvorgabe). Kein Code aus Wine wird kopiert oder portiert
  (auch wegen LGPL und weil es die Vorgabe umgehen würde).
- Ansatz: Userspace-PE-Loader (Mapping der Sektionen, Relokationen, Importauflösung, TLS),
  eigene Implementierung von `kernel32`, `ntdll`, `msvcrt`/`ucrtbase` usw. als Rust-Funktionen
  mit `extern "win64"`-ABI, später `user32`/`gdi32` → Wayland-Fenster.
- Dokumentation: öffentliche Microsoft-Dokumentation (learn.microsoft.com), PE/COFF-Spezifikation.
- Schrittweise: Konsolen-EXEs → einfache GUI-EXEs → Installer. Fortschritt in COMPATIBILITY.md.
- Ehrliche Einschätzung: Vollständige Kompatibilität ist ein Jahrzehnte-Projekt; der
  Fortschritt wird nur an real getesteten EXEs gemessen.

## D-008 · 2026-12-17 · angenommen · WinGet: Manifest-Index nutzen, kein WinGet-Client
WinGet ist im Kern ein öffentliches YAML-Manifest-Repository (`microsoft/winget-pkgs`) plus
Client. Plan: Das Software-Center liest Manifeste, lädt Installer (URL + SHA256 aus dem Manifest)
und führt sie über `nocta-pe` aus. Nutzbar erst, wenn `nocta-pe` Installer (MSI/NSIS/Inno)
ausführen kann. Bis dahin: nur Recherche, kein Fake-UI.

## D-009 · 2026-12-17 · angenommen · Dateisystem: Btrfs mit Snapshots (Standard), ext4 optional
Btrfs-Snapshots vor jedem Update ermöglichen die geforderte Systemwiederherstellung
(Rollback per Boot-Menü). ext4 bleibt im Installer wählbar.

## D-010 · 2026-12-17 · angenommen · Lizenz: GPL-3.0-or-later für eigenen Code
Kompatibel mit Smithay (MIT), Qt (LGPL/GPL), Debian. Schützt die eigene Arbeit vor proprietären Forks.
Design-Assets (Icons, Wallpaper): CC BY-SA 4.0. Kann vom Auftraggeber geändert werden.

## D-011 · 2026-12-17 · angenommen · Image-Build: mmdebstrap + eigene Skripte, Tests mit QEMU
Reproduzierbar (`SOURCE_DATE_EPOCH`, fester Snapshot von snapshot.debian.org möglich),
kein root-Zwang (`--mode=unshare`), keine Änderung am Host. Installer-Backend: Calamares
(nur als Backend-Bibliothek/Module mit eigener QML-Oberfläche) – Entscheidung wird beim
Installer-Meilenstein geprüft.

## D-012 · 2026-12-17 · angenommen · Design-Tokens als einzige Quelle der Wahrheit
`design/tokens.toml` → generiert Rust-Konstanten (Compositor) und QML-Singleton (Shell/Apps).
So bleiben Farben, Radien, Schatten und Animationszeiten überall identisch.

## D-013 · 2026-12-17 · angenommen · Standard-Shell: fish, eigenes Terminal mit Token-Farbschema
Wunsch des Auftraggebers: Terminal „wie fish“ mit farbiger Syntax. fish liefert Syntaxhervorhebung,
Autovorschläge und Tab-Vervollständigung ohne Konfiguration und ist in Debian enthalten.
Neu entwickeln wäre unnötig (SPEC §1). Nocta liefert:
- `fish` als Standard-Login-Shell für neue Benutzer (bash bleibt für Skripte `/bin/sh`-kompatibel installiert).
- Eine Nocta-fish-Konfiguration (`/etc/fish/conf.d/nocta.fish`): Farben aus `design/tokens.toml`
  (`fish_color_command` = accent, Fehler = danger, Strings = success …), eigener Prompt.
- Ein 16-Farben-ANSI-Schema aus den Tokens, das das Nocta-Terminal und fish gemeinsam nutzen.
- Eigene Terminal-App (Qt/QML, Terminal-Emulation über eine Bibliothek, z. B. libvterm) – M4.

## D-014 · 2026-12-17 · angenommen · Design-Vorlage „Glasshaus“ (Liquid Glass), echtes Glas im Compositor
Rückmeldung des Auftraggebers: der erste Entwurf „sieht aus wie GNOME“, der zweite „man kann gar
nicht durchgucken“. Vorgabe ist die Design-Vorlage *Glasshaus* (dunkles Theme): Palette Lagune /
Koralle / Sonne auf canvas, Glasflächen aus Blur + Sättigung + Füllung + Haarlinie + Rim + Glanz,
Glaskörper (helle Oberkante, dunkler Bauch), vier Tiefenebenen, Leuchtflecken im Hintergrund.
Abweichung: Schrift bleibt Inter (gefiel dem Auftraggeber).
Technisch: Der Compositor zeichnet vor jedem Fenster die Szene darunter offscreen und erzeugt daraus
das Glas (`render::SceneCapture`, `glass.rs`). Erst Software-Pfad (CPU-Blur, 1/4-Auflösung);
GPU-Blur (Dual-Kawase) folgt mit dem DRM/GLES-Backend (KI-COMP-003, KI-COMP-005).

## D-015 · 2026-12-17 · angenommen · Shell-Flächen in Rust, Glas vom Compositor
Ändert D-006 für die **Shell-Flächen** (Systemleiste, Dock, Launcher, Kontroll- und
Benachrichtigungszentrum); System-Apps (Dateimanager, Einstellungen …) bleiben bei Qt/QML.
Gründe: (1) Das Glas unter Shell-Flächen muss vom Compositor kommen (Blur, Brechung, Körnung,
Lichtkante, Schatten – identisch zu den Fenstern); die Shell zeichnet nur Inhalt auf transparentem
Grund. Dafür reicht ein schlanker Client. (2) Ein Rust-Client (smithay-client-toolkit + tiny-skia
+ fontdue) teilt Tokens und Textsatz direkt mit dem Compositor, startet in Millisekunden und braucht
im Leerlauf praktisch keinen Speicher (SPEC: geringe Hintergrundlast). (3) layer-shell-qt für Qt 6
ist in der Entwicklungsumgebung nicht verfügbar, die Rust-Variante ist hier und in CI testbar.
Regel: Jede Layer-Surface mit Namensraum `nocta-…` bekommt Compositor-Glas
(`decorations::layer_glass_elements`), Form = abgerundetes Rechteck mit Radius `xl` (höchstens
halbe Höhe → Pille). Fremde Layer-Clients bleiben unverändert.

## D-016 · 2026-12-17 · angenommen · Windows-Pfade in nocta-pe
Windows-Programme sehen Laufwerksbuchstaben, Linux hat einen Baum. Abbildung: `C:` ist ein eigenes
Verzeichnis pro Benutzer (`~/.local/share/nocta/c`, überschreibbar mit `NOCTA_PE_DRIVE_C`), damit
Programme dort Ordner wie `C:\Spiele` anlegen können, ohne das System zu berühren. `Z:` ist `/`
(Zugriff auf Linux-Dateien). Weitere Laufwerke nur über `NOCTA_PE_DRIVE_<X>`. Relative Pfade gelten
relativ zum Linux-Arbeitsverzeichnis; `GetCurrentDirectory` meldet es in Windows-Form zurück.
Groß-/Kleinschreibung: Jeder Pfadteil, der so nicht existiert, wird per Verzeichnisscan ohne
Beachtung der Schreibweise gesucht; neue Dateien behalten die Schreibweise des Programms.

## D-017 · 2026-12-17 · angenommen · SEH über Linux-Signale, Verteilung auf dem Thread-Stack
**Kontext:** W5 verlangt Windows-Ausnahmen (SEH) für Hardware-Fehler und RaiseException, ohne Wine.
**Entscheidung:** SIGSEGV/SIGBUS/SIGFPE/SIGILL laufen auf einem Alternativstack in einen kurzen
Handler, der EXCEPTION_RECORD und CONTEXT auf den Stack des Threads legt und den Thread nach dem
Signal in den Verteiler springen lässt. Verteilt und abgewickelt wird damit wie unter Windows im
normalen Thread-Kontext (Sprachhandler dürfen alles, auch RtlUnwindEx). Abwickeln liest `.pdata`/
UNWIND_INFO nach der öffentlichen x64-Doku. Die ntdll-Frames, die unter Windows zwischen Handler
und Programm liegen, ersetzt ein Thread-lokaler Stapel laufender Handler (für verschachtelte und
kollidierte Abwicklung, wie sie libgcc nutzt). Signale aus nocta-pe selbst (kein PE-Code an der
Fehleradresse) behalten das Linux-Standardverhalten.
**Folgen:** Ausnahmen kosten einen Signal-Round-Trip; keine Kernel-Änderung nötig.

## D-018 · 2026-12-17 · angenommen · Ein Backend für Kontrollzentrum und Einstellungen: `nocta-ctl`
Lautstärke, Helligkeit, WLAN, Akku, „Nicht stören“ und Systeminformationen gibt es genau einmal,
in Rust (`nocta-shell::control`, `notify`, `sysinfo`). Die Qt-Apps rufen `nocta-ctl state` (JSON)
und `nocta-ctl set …` auf, statt die Befehle (wpctl, nmcli, sysfs) in C++ nachzubauen. Gründe:
eine getestete Umsetzung statt zwei, gleiche Fehlerfälle in Shell und Apps. Kosten: ein
Prozessstart pro Abfrage (wenige Millisekunden); bei Bedarf später ein D-Bus-Dienst mit gleicher
Schnittstelle.

## D-019 · 2026-12-17 · angenommen · Anmeldung über greetd mit eigenem Greeter
**Kontext:** Die Anmeldung braucht PAM, Sitzungsstart als Benutzer und einen Bildschirm im Nocta-Look,
ohne GDM/SDDM (die an GNOME/KDE hängen).
**Entscheidung:** greetd (Debian-Paket, kleiner Daemon ohne eigene Oberfläche) übernimmt PAM und
Sitzungsstart. Auf VT 7 startet er als `_greetd` `/usr/lib/nocta/greeter-session`: nocta-compositor
im Greeter-Modus (`--exit-with-command`) mit `nocta-greeter` (layer-shell-Overlay, greetd-IPC).
Nach der Anmeldung startet greetd `nocta-session`. tty1 bleibt Textanmeldung (fish startet dort
ebenfalls nocta-session).
**Folgen:** Kein fremder Display-Manager; der Greeter ist eine normale Nocta-Shell-Fläche.

## D-020 · 2026-12-17 · angenommen · Technische Einstellungen über `nocta-sysconf` mit polkit
**Kontext:** Auch technische Einstellungen (Deckel zuklappen, Ein/Aus-Taste, Leerlauf, Zeitzone,
Gerätename, Swappiness, Protokollgröße …) sollen in den Einstellungen änderbar sein. Sie liegen in
Systemdateien, die nur root schreiben darf.
**Entscheidung:** Ein eigenes, kleines Programm `nocta-sysconf` (Crate `nocta-sysconf`) kennt eine
feste Liste von Einstellungen mit Typ und erlaubten Werten, liest den echten Zustand (systemd-
Konfiguration samt Drop-ins, /proc/sys, timedatectl) und schreibt nur in eigene Drop-in-Dateien
(`/etc/systemd/logind.conf.d/50-nocta.conf`, `journald.conf.d/50-nocta.conf`, `/etc/sysctl.d/60-nocta.conf`)
bzw. über hostnamectl/timedatectl. Ohne root ruft es sich selbst über `pkexec` auf (polkit-Aktion
`org.nocta.sysconf`). Mitglieder der Gruppe sudo dürfen das in ihrer aktiven lokalen Sitzung ohne
Passwort (polkit-Regel); alle anderen brauchen eine Administrator-Anmeldung über einen polkit-Agenten.
**Folgen:** Die Einstellungen-App braucht für neue technische Optionen nur einen Eintrag in
`nocta-sysconf`. Ergänzt 2026-12-17: Tastaturbelegung (`/etc/default/keyboard`, vom Compositor
beobachtet und sofort übernommen), Sprache (`/etc/default/locale`, fehlende Locales per
locale-gen), automatische Anmeldung (`[initial_session]` in der greetd-Konfiguration für den
auslösenden Benutzer aus PKEXEC_UID), Firewall (eigener nftables-Regelsatz, eingehend nur Antworten)
und Bluetooth (bluez-Dienst). Offen: ein eigener polkit-Agent in der Sitzung für Nicht-Administratoren (KI-IMG-004).

## D-021 · 2026-12-17 · angenommen · Windows-Fenster als native Wayland-Fenster, GDI in Software
**Kontext:** W6 verlangt Fensterprogramme (user32/gdi32) ohne Wine. Möglich wären ein eigener
X11-Server-Umweg, ein virtueller Bildschirm pro Programm oder echte Wayland-Fenster.
**Entscheidung:** `nocta-pe` spricht selbst Wayland (smithay-client-toolkit, nur xkbcommon, ohne
calloop). Jedes Hauptfenster (ohne WS_CHILD) wird ein `xdg_toplevel` mit Server-Dekoration des
Nocta-Compositors; die app_id ist der Programmname. Der Fensterinhalt ist ein Puffer je Fenster,
in den gdi32 in Software zeichnet (eigene Rasterung, Text mit fontdue); Kindfenster werden beim
Anzeigen in das Hauptfenster kopiert. Die Nachrichtenschleife wartet ohne Sperre per poll auf
Wayland-Socket, ein eventfd für Thread-Nachrichten und den nächsten Zeitgeber.
**Folgen:** Windows-Programme sehen aus wie andere Nocta-Fenster (Titelleiste, Animationen,
Dock-Integration) und funktionieren nur unter einem Wayland-Compositor. Bricht die Verbindung ab,
endet das Programm mit Meldung. Keine GPU-Beschleunigung für GDI; Direct3D/OpenGL sind ein
eigenes späteres Thema.

## D-022 · 2026-12-17 · angenommen · Eigener polkit-Agent auf libpolkit-agent-1
**Kontext:** Ohne Authentifizierungsagent in der Sitzung scheitern pkexec (nocta-sysconf) und
PackageKit-Aktionen für Nicht-Administratoren (KI-IMG-004). polkit-qt6 gibt es in Ubuntu 24.04
nicht, Agenten anderer Desktops (KDE, GNOME) sind als Basis ausgeschlossen.
**Entscheidung:** `nocta-polkit-agent` (apps/polkit-agent) – eine `PolkitAgentListener`-Unterklasse
direkt auf libpolkit-agent-1 (GObject, läuft über Qts glib-Ereignisschleife), Dialog in QML mit
Nocta.Design. Geprüft wird das Passwort ausschließlich vom setuid-Helfer polkit-agent-helper-1
(PAM); der Agent hält es nur bis zur Weitergabe. Für Tests ohne logind lässt er sich mit
`--process PID` für einen einzelnen Prozess anmelden (wie `pkttyagent --process`).
**Folgen:** Abhängigkeit libpolkit-agent-1 im Image; der Agent muss mit der Sitzung starten.

## D-023 · 2026-12-17 · angenommen · Eigenes Terminal auf alacritty_terminal
**Kontext:** SPEC verlangt ein eigenes Terminal; bisher läuft foot mit Nocta-Farben. Ein
VT-Parser mit allen Eigenheiten (Alt-Screen, Scroll-Regionen, Breitzeichen, 256/24-Bit-Farben,
Scrollback) ist viel Arbeit, ohne dass es Nocta sichtbar besser macht.
**Entscheidung:** `nocta-terminal` (crates/nocta-terminal): Fenster (sctk, xdg_toplevel mit
serverseitiger Dekoration = Compositor-Glas), Zeichnen (fontdue, JetBrains Mono, eigener
ARGB-Puffer), Tastatur-Kodierung und Palette sind eigen; PTY, Parser, Raster und Scrollback
kommen aus der Bibliothek `alacritty_terminal` 0.26 (Apache-2.0, mit GPL-3.0 verträglich).
Keine Desktop-Umgebung, nur eine Bibliothek (AGENTS: erlaubt).
**Folgen:** foot bleibt vorerst angeheftet, bis Auswahl/Kopieren/Einfügen, Tabs und
Einstellungen da sind (KI-TERM-001).

## D-024 · 2026-12-17 · angenommen · Btrfs-Layout, snapper und eigenes Zurücksetzen
**Kontext:** D-009 verlangt Btrfs mit Snapshots vor Updates und eine Systemwiederherstellung. Das
Image hatte bisher ext4. `snapper rollback` setzt das openSUSE-Layout (`@/.snapshots/1/snapshot`)
voraus.
**Entscheidung:** Root-Dateisystem Btrfs mit den Subvolumes `@` (System, Standard-Subvolume, kein
`subvol=` auf der Kernel-Befehlszeile), `@home` und `@snapshots` (eingehängt unter `/.snapshots`),
erzeugt ohne root mit `mkfs.btrfs --rootdir --subvol` aus dem gebauten Debian-Root. snapper
(Konfiguration `root`, keine Zeitleiste, Nummern-Bereinigung) legt Snapshots an; das Debian-Paket
macht vor/nach jedem APT-Vorgang automatisch ein Paar – damit auch vor Updates über PackageKit.
`nocta-snapshot list|create|restore` (crates/nocta-sysconf) ist das privilegierte Backend für die
Oberfläche: JSON-Ausgabe, polkit-Aktionen `org.nocta.snapshot` (Admins ohne Passwort) und
`org.nocta.snapshot.restore` (immer mit Passwort). Zurücksetzen ist eigener Code: Sicherungs-Snapshot,
oberste Ebene einhängen, beschreibbarer Snapshot wird neues `@`, altes `@` bleibt als `@alt-<Zeit>`,
`set-default`, wirksam nach Neustart. `/home` wird nie zurückgesetzt.
**Folgen:** Kernel/initrd auf der ESP gehören nicht zum Snapshot (KI-IMG-005). Alte `@alt-*`
werden noch nicht aufgeräumt. `NOCTA_ROOTFS=ext4` baut weiterhin ein ext4-Image (ohne Snapshots).

## D-025 · 2026-12-17 · angenommen · Ganzzahlige Bildschirmskalierung, Chrom in Gerätepixeln
**Kontext:** Auf HiDPI-Bildschirmen war alles winzig; eine Skalierung hätte das CPU-gerasterte
Glas-Chrom unscharf hochgerechnet. **Entscheidung:** Der Compositor kennt eine ganzzahlige
Skalierung (1–3) für alle Ausgänge (Quelle: `NOCTA_SCALE` für Tests, sonst
`~/.config/nocta/display`, zur Laufzeit IPC `set_scale`, in den Einstellungen über `nocta-ctl set
scale`). Titelleiste, Glaskörper, Lichtkante, Ecken, Schatten, Shell-Glas und Hintergrundbild
werden in Gerätepixeln gerastert (tiny-skia mit Skalierungstransformation, Puffer mit
`buffer_scale`). **Begründung:** Ganzzahlige Skalierung ist mit Smithay ohne neue Protokolle
sauber, alle Clients (Qt, sctk, GTK) unterstützen sie, und das Chrom bleibt pixelgenau.
**Folgen/Nachtrag:** Gebrochene Werte (125/150/175/250 %) kamen am selben Tag dazu:
wp_fractional_scale_v1 + wp_viewporter für Clients; das Chrom wird mit aufgerundetem Faktor
gerastert, Szenen-Ausschnitte werden mit dem Verhältnis echter/aufgerundeter Faktor gelesen
(glass::Scene::f). Nur Viertelschritte, damit Pixelkanten nicht verschwimmen (KI-COMP-006).

## D-026 · 2026-12-17 · angenommen · Eigener Installer statt Calamares
**Kontext:** M5 verlangt einen grafischen Installer. Calamares (D-011 nannte es als Option)
bringt ein eigenes Modulsystem und Qt-Widgets-Abhängigkeiten mit.
**Entscheidung:** Backend `nocta-install` (crates/nocta-install, Kern-Thread): `disks`, `check`,
`run`; Plan als JSON über stdin (Passwort nie in Datei/Befehlszeile), Fortschritt als JSON-Zeilen,
polkit-Aktion `org.nocta.install` (immer Passwort). Gleiches Btrfs-Layout wie das Image (D-024),
Kopie des laufenden Systems mit rsync, systemd-boot wie image/build.sh. Oberfläche `apps/installer`
(QML, Design-Thread). Die Platte des laufenden Systems wird verweigert.
**Folgen:** Nachweis nur in der VM (zweite leere Platte, installieren, davon booten). Keine
Verschlüsselung und kein Parallelbetrieb mit anderen Systemen in der ersten Fassung.

## D-027 · 2026-12-17 · angenommen · Live-Modus als Startmenü-Eintrag mit Overlay im Arbeitsspeicher
**Kontext:** Der Installer (D-026) braucht ein System, das vom Stick startet, ohne den Stick zu
verändern. Ein eigenes Live-ISO mit squashfs (live-boot) wäre ein zweites Image-Format neben dem
Rohabbild.
**Entscheidung:** Dasselbe Rohabbild bekommt einen zweiten systemd-boot-Eintrag „Nocta Live
(installieren)“ mit `ro nocta.live`. Ein initramfs-Skript (`scripts/local-bottom/nocta-live`)
hängt das Medium schreibgeschützt unter `/run/nocta-live` ein und legt ein Overlay mit tmpfs als
`/` darüber; /home und /.snapshots werden nicht vom Medium eingehängt. `nocta-live.service`
meldet den Benutzer `nocta` über greetd (`initial_session`) direkt in eine Sitzung mit offenem
Installer an und erlaubt nur dort `org.nocta.install` ohne Passwort. `nocta-install` kopiert im
Live-Modus aus `/run/nocta-live`, also das unveränderte System, nicht das Overlay.
**Folgen:** Kein zusätzliches Image-Format; der Stick ist gleichzeitig startbares System. Der
Live-Modus braucht Arbeitsspeicher für alle Änderungen. Der normale Eintrag bleibt Standard,
solange das Image ein Entwicklungsimage ist.

## D-028 · 2026-12-18 · angenommen · Registry als JSON-Dateien je Linux-Benutzer
**Kontext:** W7 verlangt eine Registry für Windows-Programme (Einstellungen, Installer, Uninstall-
Einträge). Windows speichert Hives binär; ein eigenes Binärformat brächte keinen Vorteil.
**Entscheidung:** `nocta-pe` (advapi32) legt HKEY_CURRENT_USER und HKEY_LOCAL_MACHINE als
`hkcu.json`/`hklm.json` unter `~/.local/share/nocta/registry` ab (`$NOCTA_PE_REGISTRY` für Tests).
Werte bleiben Bytes wie unter Windows (Zeichenketten UTF-16LE), Namen ohne Beachtung der
Schreibweise. HKLM ist pro Benutzer (wie die UAC-Virtualisierung), HKEY_CLASSES_ROOT zeigt auf
HKLM\Software\Classes. Jede Änderung ersetzt die Datei sofort; geänderte Dateien werden vor
dem nächsten Zugriff neu gelesen. HKEY_USERS/CURRENT_CONFIG gibt es nicht (klarer Fehler).
**Folgen:** Lesbar und von Hand reparierbar; mehrere Prozesse sehen Änderungen der anderen.
Gleichzeitiges Schreiben zweier Prozesse: der letzte gewinnt (KI-PE-010). Kein Änderungs-Abo
(RegNotifyChangeKeyValue fehlt), keine Sicherheitsbeschreibungen, keine 32/64-Bit-Ansichten.

## D-029 · 2026-12-18 · angenommen · Windows-Profil auf C: und „Neustart“ der Windows-Schicht
**Kontext:** Installer fragen nach Sonderordnern (Programme, AppData, Startmenü, Temp) und merken
Dateien zum Löschen „beim Neustart“ vor (MoveFileEx mit MOVEFILE_DELAY_UNTIL_REBOOT), etwa die
Temp-Kopie des NSIS-Deinstallationsprogramms.
**Entscheidung:** Das Windows-Profil liegt auf Laufwerk C: unter `C:\Users\<Linux-Benutzername>`
mit den üblichen Unterordnern (AppData\Roaming, AppData\Local, AppData\Local\Temp, Desktop,
Documents …); `C:\ProgramData` und `C:\Users\Public` für gemeinsame Ordner. Die
Windows-Umgebungsvariablen werden daraus vorbelegt. Vorgemerkte Operationen stehen in
`pending-file-ops` neben der Registry und werden ausgeführt, sobald das letzte Windows-Programm
derselben Instanz (gleiche Registry-Ablage) endet – das entspricht für Windows-Programme einem
Neustart. Unter Linux dürfen laufende Dateien ohnehin gelöscht werden.
**Folgen:** Installer räumen vollständig auf, ohne dass Nocta neu starten muss. Desktop/Dokumente
des Windows-Profils sind (noch) nicht die XDG-Ordner des Benutzers; eine Zuordnung folgt mit der
Verknüpfungs-Integration (KI-PE-013).

## D-030 · 2026-12-18 · angenommen · 32-Bit-Windows-Programme im Kompatibilitätsmodus der CPU
**Kontext:** Die meisten Windows-Installer (NSIS und Inno Setup in der Standardeinstellung) und
viele ältere Programme sind 32-Bit-EXEs (PE32, i386). nocta-pe lief bisher nur mit PE32+.
**Entscheidung:** nocta-run lädt PE32 in denselben 64-Bit-Prozess und führt den Code im
32-Bit-Kompatibilitätsmodus der CPU aus (Codesegment 0x23 unter Linux), ähnlich Windows' WoW64,
ohne Fremdcode: eigene Übergänge per Fernsprung (`jmp far 0x33:…` / `retfq`).
- Alles, was das Programm sieht, liegt unter 2 GiB (wie ein Windows-Programm ohne
  LARGE_ADDRESS_AWARE): Image, Stapel, TEB32/PEB32 und – über einen umschaltbaren globalen
  Allokator – jeder Speicher, den nocta-pe nach dem Umschalten anlegt. Daher dürfen alle
  32-Bit-Argumente vorzeichenerweitert werden (Handles wie INVALID_HANDLE_VALUE bleiben −1).
- Importe zeigen auf kleine 32-Bit-Sprungstellen; ein gemeinsamer Verteiler liest die Argumente
  vom 32-Bit-Stapel und ruft die vorhandenen win64-Funktionen auf. Die Aufrufkonvention
  (stdcall räumt auf, cdecl nicht) folgt der DLL (C-Laufzeit cdecl, sonst stdcall); die Zahl
  und Breite der Argumente erzeugt `build.rs` aus den Rust-Signaturen der win64-Funktionen
  (u64/i64/f64 = 8 Byte, alles andere 4 Byte). Fehlt eine Signatur, bricht der Aufruf mit
  klarer Meldung ab.
- TEB32 über FS (LDT-Eintrag per modify_ldt), FS-Basis von Rust (glibc-TLS) wird bei jedem
  Übergang gesichert und wiederhergestellt.
- Rückrufe (Fensterprozeduren, Threads, TLS-Callbacks …) laufen über `call32` auf dem
  32-Bit-Stapel des Threads; Strukturen mit Zeigern (MSG, WNDCLASS, CREATESTRUCT, NMHDR …)
  bekommen eigene 32-Bit-Varianten, wo sie sich unterscheiden.
**Folgen:** Kein zweiter Prozess, keine Emulation, volle Geschwindigkeit. Der Aufwand liegt in
den Strukturen mit Zeigern: jede API mit solchen Strukturen braucht eine 32-Bit-Anpassung und
wird schrittweise freigeschaltet (Stufen in ROADMAP W9, offene Punkte KI-PE-014). Voraussetzung
im Kernel: IA32_EMULATION und MODIFY_LDT_SYSCALL (Debian-Standard).

## D-031 · 2026-12-18 · angenommen · Kryptografie in nocta-pe über RustCrypto
**Kontext:** Windows-Programme nutzen CNG (bcrypt.dll), z. B. prüft Inno Setup seine
`.issig`-Signaturen mit ECDSA P-256. Eigene Kurvenarithmetik wäre fehleranfällig und
sicherheitskritisch.
**Entscheidung:** bcrypt.dll wird in Rust nach der Microsoft-Doku (Funktionen, Blob-Formate,
NTSTATUS-Werte) nachgebaut; die Mathematik kommt aus den geprüften RustCrypto-Bibliotheken
(`p256`, `ecdsa`). Kein Wine-Code. Zufall aus `/dev/urandom`. Neue Algorithmen nur mit Test.
**Folgen:** Zusätzliche Abhängigkeit (reines Rust, MIT/Apache-2.0). Signaturen sind
deterministisch nach RFC 6979 – für Prüfer nicht unterscheidbar von zufälligen Nonces.

## D-032 · 2026-12-19 · angenommen · WinGet-Index als Git-Klon ohne Inhalte, Installer per curl
**Kontext:** D-008 sah vor, WinGet-Manifeste zu lesen, sobald nocta-pe Installer ausführen kann –
das ist seit NSIS und Inno Setup der Fall. Der offizielle WinGet-Client nutzt eine vorgefertigte
Index-Datenbank (`source.msix`) vom Microsoft-CDN; deren Format ist nicht dokumentiert und der
Host in der Entwicklungsumgebung nicht erreichbar, also nicht testbar.
**Entscheidung:** `nocta-winget` (eigene Kiste) klont `microsoft/winget-pkgs` flach und ohne
Dateiinhalte (`git clone --bare --depth 1 --filter=blob:none`, wenige Sekunden). Die Dateiliste
liefert Kennungen und Versionen (die Datei `<Kennung>.yaml` im Versionsordner), Manifeste werden
einzeln nachgeladen (`git cat-file`). Installer lädt `curl` (nur https), die SHA256 aus dem
Manifest muss stimmen, sonst wird die Datei verworfen. Ausgeführt wird über `nocta-run` mit den
stillen Schaltern aus dem Manifest bzw. den Standardschaltern der Installer-Art.
**Folgen:** Abhängigkeiten `git` und `curl` im Image. Suche nur über Kennungen (Namen stehen in den
Manifestinhalten). Nur Installer-Arten, die nocta-pe kann (inno, nullsoft, exe mit Silent-Schalter);
MSI/MSIX/ZIP/Portable werden klar abgelehnt. Das Software-Center (Design-Thread) kann die
Bibliothek bzw. die Befehlszeile nutzen.


## D-033 · 2026-12-23 · angenommen · Zusätzlich eine Live-ISO mit squashfs
**Kontext:** D-027 hat bewusst nur ein Rohabbild vorgesehen. Gewünscht ist aber eine ISO, die
man in VMs als CD einhängen und mit üblichen Werkzeugen auf DVD oder Stick schreiben kann.
**Entscheidung:** `image/build.sh` baut mit `NOCTA_ISO=Pfad` aus demselben Root-Baum zusätzlich
`nocta/root.squashfs` und eine ISO (xorriso, Datenträgerbezeichnung `NOCTA_ISO`). Gestartet wird
nur per UEFI: systemd-boot, Kernel und initrd liegen in einem FAT-Abbild, das zugleich El-Torito-
Startdatei und angehängte GPT-Partition ist (CD und USB-Stick). Das initramfs-Startskript
`scripts/nocta-iso` (Kernelparameter `boot=nocta-iso`) sucht das Medium, hängt das squashfs unter
`/run/nocta-live` ein und legt wie D-027 ein tmpfs-Overlay darüber; mit `nocta.live` gelten
Live-Sitzung und Installer unverändert. losetup kommt per initramfs-Hook dazu.
**Folgen:** Kein eigenes Root-Format für den Installer nötig (er kopiert aus /run/nocta-live).
Kein BIOS-Start. Der Bau braucht squashfs-tools und xorriso; der CI-Lauf startet die ISO als CD
und als USB-Stick bis zur Anmeldung.

## D-034 · 2026-12-23 · angenommen · Dual Boot: eine Partition oder freien Platz neben Windows nutzen
**Kontext:** D-026 hat nur „ganze Platte“ vorgesehen. Nocta soll aber als Alltagssystem neben
Windows laufen (PC: deepin-Partition ersetzen; Laptop: Windows plus freier Platz). Die
Windows-ESP ist oft nur 100 MiB groß, zu klein für Kernel und initrd.
**Entscheidung:** Der Plan bekommt `"partition"`: einen Partitionspfad (wird ersetzt) oder
`free:START` (nicht zugeordneter Bereich). `nocta-install` legt dort zwei Partitionen an: eine
1-GiB-Boot-Partition (XBOOTLDR, FAT32; Kernel, initrd, Starteinträge, unter /boot/efi
eingehängt, damit esp-sync unverändert bleibt) und das Btrfs-Root. Andere Partitionen werden nie
angefasst: kein wipefs der Platte, kein neues Label, die ESP wird nicht formatiert. Auf die ESP
kommt nur `EFI/systemd/systemd-bootx64.efi` und `loader/loader.conf` (timeout 5), dazu ein
NVRAM-Eintrag „Nocta“ per efibootmgr; `EFI/BOOT/BOOTX64.EFI` wird nur angelegt, wenn es fehlt.
systemd-boot findet den Windows-Bootmanager selbst. Gesperrt sind ESP, MSR, Windows-
Wiederherstellung, fremde XBOOTLDR, NTFS/BitLocker/exFAT/FAT/ReFS, eingehängte Partitionen,
alles unter 17 GiB, Platten ohne GPT oder ohne ESP. Nach dem Anlegen prüft der Installer per
`sfdisk -d` und /sys Start und Größe der neuen Partitionen, bevor er formatiert.
**Folgen:** Platten ohne ESP (z. B. zweite Platte, deren Windows die ESP der ersten nutzt) gehen
noch nicht. Secure Boot muss aus sein (nichts signiert). Kein Verkleinern von Windows durch den
Installer. VM-Test in `image.yml`: zwei Platten wie neben Windows (make-dual-disk.sh), danach
Prüfsummen der Windows-Teile, Start nur über den NVRAM-Eintrag, Startmenü zeigt Windows.

## D-035 · 2026-12-23 · angenommen · Bildschirm-Konfiguration im Compositor, Probezeit dort
Kontext: Auflösung, Rate, Anordnung, Drehung und Hauptbildschirm sollen in den Einstellungen
einstellbar sein; ein falscher Modus kann den Bildschirm schwarz lassen.
Entscheidung: Der Compositor besitzt die Konfiguration (outputs.rs, IPC `apply_outputs`,
`confirm_outputs`, `revert_outputs`), die Einstellungen schicken nur Wünsche über nocta-ctl.
Jede Änderung aus der Oberfläche ist eine Probe; der Compositor stellt nach 15 s ohne
Bestätigung selbst den alten Zustand her, unabhängig davon, ob die App noch läuft. Gespeichert
wird erst bei Bestätigung, je Anschluss eine Zeile in `~/.config/nocta/display`. Hauptbildschirm
= erster Ausgang im Space. Bildschirme müssen sich berühren und dürfen sich nicht überlappen.
Verworfen: wlr-output-management (bräuchte einen eigenen Client und löst die Probezeit nicht);
Zurücksetzen durch die App (bliebe bei einem Absturz oder schwarzem Bild aus).

## D-036 · 2026-12-23 · angenommen · Nocta-Updates als Paket nocta-desktop aus eigener apt-Quelle
**Kontext:** Bisher kamen nur Debian-Pakete als Update; eigene Teile (Compositor, Shell, Apps,
Windows-Schicht) lagen unverpackt im Abbild. Für den Alltag braucht es Updates ohne
Neuinstallation, mit Wiederherstellungspunkt davor. Die Person hat entschieden: Repo bleibt
öffentlich, Updates einrichten. GitHub Pages und Secrets lassen sich aus der Agenten-Umgebung
nicht einschalten.
**Entscheidung:** `packaging/build-deb.sh` baut `nocta-desktop` (Version 0.JJJJMMTT.HHMMSS). Das
Abbild installiert es per dpkg, damit spätere Versionen als normales Upgrade erscheinen. Die CI
veröffentlicht nach allen Tests auf main ein flaches apt-Repository als Anhänge des Releases
`apt` (`packaging/publish-apt.sh`): Packages, Release, InRelease/Release.gpg, nur das neueste
Paket. Signiert mit eigenem Ed25519-Schlüssel (Secret `NOCTA_APT_SIGNING_KEY`), öffentlicher Teil
in `/usr/share/keyrings/nocta-archive-keyring.gpg`, Quelle `/etc/apt/sources.list.d/nocta.sources`
mit Signed-By. Unsignierte Quellen (trusted=yes) werden nicht verwendet. Den
Wiederherstellungspunkt vor dem Update legt snapper über seinen APT-Haken bzw. der Store an.
**Folgen:** Ohne das Secret veröffentlicht die CI nichts (Hinweis im Lauf). /etc-Dateien sind
nicht im Paket; Änderungen dort brauchen später Migrationen im postinst.

## D-037 · 2026-12-23 · angenommen · NVIDIA-Treiber (offene Module) aus NVIDIAs Debian-Quelle im Abbild
**Kontext:** Erstes Ziel ist ein PC mit RTX 5070 Ti. Debian 13 liefert nur Treiber 550 (auch sid,
Stand 2026-12-23); RTX 50 (Blackwell) braucht 570+ mit offenen Kernelmodulen. Ohne Treiber
bleibt nur der einfache Bildspeicher mit Software-Rendering.
**Entscheidung:** Das Abbild bindet NVIDIAs signierte Paketquelle für debian13 ein (Paket
cuda-keyring) und installiert `nvidia-open` mit DKMS samt Kernel-Headern; die CI prüft, dass
nvidia, nvidia-drm und nvidia-modeset für den Abbild-Kernel gebaut sind. Updates kommen über
apt, Kernel-Updates bauen das Modul per DKMS neu. nvidia-drm mit modeset=1 fbdev=1, Standby mit
gesichertem Grafikspeicher. Rückfall in jedem Startmenü (installiert und ISO): „sicherer
Grafikmodus“ mit `nomodeset module_blacklist=nvidia,… nocta.softgl`. Ältere Installationen
bekommen den Eintrag über esp-sync. `NOCTA_NVIDIA=0` baut ohne.
**Folgen:** Abbild etwa 2–3 GB größer (Standardgröße 7 GiB). Proprietärer Nutzerteil (libnvidia-*).
Secure Boot muss aus bleiben (unsignierte DKMS-Module). Ohne echte Karte ungeprüft: Laden auf
der Karte, GBM/EGL über NVIDIA, Modeset, Zeiger, Standby (KI-HW-002).

## D-038 · 2026-12-23 · angenommen · Glas auf der GPU (Dual-Kawase und Glas-Shader)
**Kontext:** Das Glas las die Szene hinter jedem Fenster voll aus und rechnete Blur und
Lichtbrechung auf der CPU (KI-COMP-005). Auf Laptops kostet das Akku, unter Videos ruckelt es.
**Entscheidung:** Mit GLES rendert der Compositor die Szene hinter einem Fenster bzw. einer
Shell-Fläche in eine Textur, zeichnet sie per Dual-Kawase weich (Stufen aus blur.radius-*,
abgeglichen mit dem CPU-Blur) und erzeugt die Scheibe in einem Shader (abgerundetes Rechteck,
Brechung an der Kante, Licht von oben links, Sättigung, Tönung, Körnung). Ecken-Flicken kommen
aus der scharfen Szenentextur. Der CPU-Teil (Titel, Knöpfe, Bauch, Glanz, Kanten) wird ohne
Hintergrund gerastert und nur bei Größen- oder Titelwechsel neu. Alles wird nur neu berechnet,
wenn sich die Szene darunter ändert. Pixman und `NOCTA_GLASS=cpu` behalten den CPU-Weg.
**Folgen:** Kein Auslesen der Szene mehr im DRM-Betrieb. Körnung ist ein anderes, gleich starkes
Rauschen als auf der CPU. Optik im Test bis auf weichere Kanten gleich.

## D-039 · 2026-12-23 · angenommen · GTK-Apps und Firefox mit Nocta-Titelleiste, dunkel, mit vollständigen Schriften
**Kontext:** Firefox zeigte zwei Schließen-Knöpfe (eigene Tabs-in-Titelleiste-Knöpfe plus
Nocta-Titelleiste), startete hell und Webseiten fielen auf DejaVu zurück. GTK 3 kennt das
xdg-decoration-Protokoll nicht und zeichnet ohne Absprache immer selbst (CSD).
**Entscheidung:** Der Compositor bietet zusätzlich KDEs `org_kde_kwin_server_decoration_manager`
(Standard und Antwort immer „Server“), damit GTK 3 auf CSD verzichtet, wo die App es erlaubt.
Firefox bekommt Voreinstellungen in `/etc/firefox-esr/nocta.js` (Systemtitelleiste, dunkles Thema,
`prefers-color-scheme: dark`), GTK 3/4 in `/etc/xdg/gtk-*/settings.ini` (dunkel, Inter,
`gtk-decoration-layout=menu:` blendet CSD-Knöpfe von Headerbar-Apps aus). Schriften: Noto (alle
Schriftsysteme, Emoji), Liberation (metrisch wie Arial/Times), Fontconfig-Standards und Umlenkungen
fremder Systemschriften (Segoe UI, San Francisco, Roboto → Inter) in `/etc/fonts/local.conf`.
**Alternativen:** Client-Side-Decorations zulassen und Noctas Titelleiste je Fenster abschalten
(verworfen vorerst: uneinheitliches Aussehen, großer Umbau aller Stellen, die mit der
Titelleistenhöhe rechnen); Firefox-Policies (`policies.json`) statt Prefs (zu starr, sperrt
Einstellungen).
**Folgen:** Headerbar-Apps (GTK mit eigener Kopfleiste) zeigen weiter ihre Kopfleiste unter der
Nocta-Titelleiste, aber ohne eigene Fensterknöpfe. Abbild wächst um die Noto-CJK-Schriften
(rund 100 MB). Nachweis mit echtem Firefox steht aus (im Container nicht installiert).

## D-040 · 2026-12-23 · angenommen · Xwayland für X11-Programme (Steam, ältere Linux-Spiele)
**Kontext:** Steam für Linux und viele Linux-Spiele sind X11-Programme. Ohne X-Server starten sie
unter Nocta gar nicht.
**Entscheidung:** Der Compositor startet Xwayland selbst (smithay `XWayland` + `X11Wm`, Modul
`xwayland.rs`) und setzt `DISPLAY` für alles, was er startet. X11-Fenster bekommen keine
Nocta-Titelleiste (sie zeichnen meist eigene oder keine), werden mittig auf dem aktiven Bildschirm
geöffnet und nehmen am normalen Fokus, Vollbild, Maximieren, Minimieren und Schließen teil.
Tastaturfokus läuft über die Wayland-Fläche plus `SetInputFocus` über eine eigene X-Verbindung.
Zwischenablage (Clipboard und Primary) wird in beide Richtungen vermittelt. Dazu bietet der
Compositor `wlr-data-control` an, damit Zwischenablage-Werkzeuge (wl-copy/wl-paste, Verläufe)
funktionieren. `NOCTA_XWAYLAND=0` schaltet Xwayland ab.
**Abgrenzung:** Xwayland ist der X-Server von X.Org (Linux-Grafikstapel), keine Windows-
Kompatibilitätsschicht. Die Regel „kein Wine/Proton“ betrifft Noctas eigene EXE-Unterstützung
(nocta-pe) und wird davon nicht berührt.
**Alternativen:** XWayland-Satellite als eigener Prozess (verworfen: zusätzlicher Dienst, gleicher
Funktionsumfang); X11 gar nicht unterstützen (verworfen: kein Steam).
**Folgen:** `wlr-data-control` erlaubt jeder Wayland-App, die Zwischenablage zu lesen (wie bei
sway/KDE üblich). Lücken siehe KI-X11-001.

## D-041 · 2026-12-23 · angenommen · 32-Bit-Grafik im Abbild, Steam auf Wunsch aus Debian
**Kontext:** Steam und viele Spiele brauchen 32-Bit-Bibliotheken für OpenGL und Vulkan, auf der
RTX 5070 Ti des Auftraggebers zusätzlich NVIDIAs 32-Bit-Treiberteile.
**Entscheidung:** Das Abbild aktiviert i386 als Fremdarchitektur und bringt Mesa (OpenGL, Vulkan)
in 64 und 32 Bit mit, mit NVIDIA zusätzlich `nvidia-driver-libs:i386` aus derselben NVIDIA-Quelle
(NVIDIA-Doku „Optional Components“, Debian 12/13). Steam selbst ist nicht im Abbild: der Eintrag
„Steam installieren“ (`nocta-steam-install`) installiert Debians `steam-installer` (contrib) in
einem Terminal, wo der Benutzer sein Passwort eingibt und Valves Lizenz selbst bestätigt. Danach
blendet er sich für diesen Benutzer aus. Der CI-Lauf kann Steam auf Wunsch (`steam=true`) in der
Wegwerf-VM installieren und starten und protokolliert, wie weit es kommt; nur dort wird die
Lizenz automatisch angenommen.
**Alternativen:** Steam vorinstallieren (verworfen: Lizenz würde ohne den Benutzer angenommen,
+500 MB); Flatpak-Steam (verworfen vorerst: zweite Paketwelt neben APT, NVIDIA-Treiber müssen
dort als Flatpak-Erweiterung passend zur Version vorliegen).
**Abgrenzung:** Steam Play/Proton (Windows-Spiele in Steam) ist eine Einstellung in Steam, keine
Nocta-Funktion; ob das zur Regel „kein Wine/Proton“ passt, entscheidet der Auftraggeber.
**Folgen:** Abbild wächst (Standardgröße 8704 MB mit NVIDIA, 5120 MB ohne).

## D-042 · 2026-12-23 · angenommen · Leerlauf im Compositor, Alltags-Protokolle für Apps
**Kontext:** Für den Alltag fehlten: Bildschirm aus nach Leerlauf (und nicht während Videos und
Spielen), Fenster nach vorne holen (Link aus Discord öffnet Firefox), Tastenkürzel an Spiele und
VMs abgeben. loginds `IdleAction` greift bei grafischen Sitzungen nur, wenn die Sitzung ihren
Leerlauf meldet, was Nocta nicht tut.
**Entscheidung:** Der Compositor zählt den Leerlauf selbst (`idle.rs`): nach `screen_off` Sekunden
(Standard 600) gehen die Bildschirme per DPMS aus (DRM `clear`), nach `lock` Sekunden (Standard 0 =
nie) startet die Sperre. Eingabe schaltet wieder ein. Apps verhindern das über idle-inhibit-v1;
ext-idle-notify-v1 für Leerlauf-Dienste. xdg-activation-v1 holt ein Fenster nur nach vorne, wenn
das Token höchstens 10 s alt ist und von einer Eingabe der gerade fokussierten App stammt (sonst
könnten sich Hintergrund-Apps vordrängen). keyboard-shortcuts-inhibit-v1 wird gewährt; Strg+Alt+Fn
bleibt beim System. Einstellungen in `~/.config/nocta/idle`, IPC `{"cmd":"idle"}`.
**Alternativen:** logind-Leerlauf über SetIdleHint (verworfen vorerst: DBus-Anbindung im
Compositor, und das Abschalten des Bildschirms muss trotzdem der Compositor machen); Sperre
standardmäßig an (verworfen vorerst: Auftraggeber nutzt einen Heim-PC, Sperre bleibt einstellbar).
**Folgen:** `power.idle_action` (Bereitschaft nach Leerlauf über logind) bleibt ohne Wirkung, bis
Nocta den Leerlauf an logind meldet (KI-IDLE-001).

## D-043 · 2026-12-23 · Freigabe ersetzt durch D-134 · Bildschirmfreigabe und Screenshots über wlr-screencopy und Portale
**Kontext:** Discord, OBS, Firefox und Teams teilen den Bildschirm unter Wayland über
xdg-desktop-portal (ScreenCast, PipeWire); Screenshots brauchen ein Aufnahme-Protokoll.
**Entscheidung:** Der Compositor bietet wlr-screencopy-unstable-v1 (v3, Shared-Memory-Puffer)
an (`screencopy.rs`). `copy_with_damage` wartet auf das nächste gezeichnete Bild, höchstens 1 s.
Portale: xdg-desktop-portal mit `nocta-portals.conf` (ScreenCast und Screenshot über
xdg-desktop-portal-wlr, sonst GTK). Bildschirmwahl: ein Monitor wird direkt geteilt, sonst per
Klick (slurp). Druck speichert ein Bildschirmfoto nach ~/Bilder/Bildschirmfotos und in die
Zwischenablage, Umschalt+Druck oder Super+Umschalt+S (wie Windows, Wunsch des Auftraggebers) einen
Bereich (`nocta-screenshot`, grim/slurp).
**Alternativen:** ext-image-copy-capture-v1 (neuer, aber Debians grim 1.4/portal-wlr 0.7 nutzen
noch wlr-screencopy); eigenes Portal (verworfen: portal-wlr ist erprobt).
**Folgen:** Jede Wayland-App darf den Bildschirm aufnehmen, ohne zu fragen (wie bei sway); nur
über das Portal gibt es eine Auswahl. Aufnahme über die CPU (Auslesen und Kopieren), ohne Zeiger
und ohne dmabuf: bei 4K und 60 fps spürbare Last (KI-CAST-001).

## D-044 · 2026-12-23 · angenommen · Flatpak mit Flathub neben APT
**Kontext:** Discord, Spotify und viele andere Alltags-Apps gibt es nicht in Debian. Der
Auftraggeber hat am 2026-12-23 entschieden: Flathub zusätzlich zu APT.
**Entscheidung:** Das Abbild bringt `flatpak` mit, Flathub ist systemweit eingetragen
(Quelldatei samt Flathubs Signaturschlüssel wird beim Bau geladen und liegt unter
`/usr/share/nocta/flathub.flatpakrepo`). nocta-session trägt Flathub zusätzlich für jeden
Benutzer ein; das Software-Center installiert über `nocta-flatpak` ins Benutzerkonto (`--user`,
kein Passwort) und zeigt Flathub als eigene Seite (gleiche Oberfläche wie Windows-Apps).
Updates: Benutzer-Timer `nocta-flatpak-update.timer` täglich. Das System selbst (Kernel, Treiber,
Nocta) bleibt bei APT.
**Alternativen:** Flatpak systemweit mit Passwortabfrage (verworfen: unnötige Rückfragen);
gnome-software (verworfen: eigene Oberfläche Nocta-Store).
**Folgen:** Flatpak-Apps laufen in einer Sandbox und brauchen für NVIDIA die passende
GL-Erweiterung von Flathub (holt flatpak selbst passend zur Treiberversion). Speicherbedarf der
Laufzeiten (einige hundert MB je Laufzeit).

## D-045 · 2026-12-23 · angenommen · Laufwerke im Dateimanager über udisks2
**Kontext:** USB-Sticks und die Windows-Partition (C:) sollen im Dateimanager auftauchen und sich
mit einem Klick öffnen lassen.
**Entscheidung:** udisks2 im Abbild (dazu exfatprogs, ntfs-3g). nocta-files listet Laufwerke aus
`lsblk -J` (nur bekannte Dateisysteme, ohne System-, EFI-, MSR-, Wiederherstellungs- und
Swap-Partitionen), hängt per `udisksctl mount` ein und wirft per `udisksctl unmount`/`power-off`
aus. Rechte regelt udisks2 über polkit: Wechseldatenträger ohne Passwort, interne Platten (z. B.
Windows) mit Passwortabfrage über den Nocta-polkit-Agenten.
**Alternativen:** GVfs (verworfen: GNOME-Stapel, unnötig); automatisches Einhängen beim
Einstecken (verworfen vorerst: erst beim Öffnen, wie bei Windows mit Laufwerksbuchstaben-Klick).
**Folgen:** Eine Windows-Partition mit aktivem „Schnellstart“ lässt Linux nur mit Fehler
einhängen; nocta-files sagt dann, was zu tun ist.

## D-046 · 2026-12-23 · angenommen · Bildschirme an- und abstecken im laufenden Betrieb
**Kontext:** Bisher wurden Bildschirme nur beim Start erkannt. Am Haupt-PC (Monitor wechseln,
Fernseher anstecken) muss das zur Laufzeit gehen.
**Entscheidung:** Der DRM-Betrieb hört auf udev-Änderungen der GPU und prüft dann die Anschlüsse
neu (auch nach einem VT-Wechsel). Neue Bildschirme kommen rechts dazu, danach gilt die
gespeicherte Anordnung (D-035). Beim Abstecken ziehen Fenster anteilig auf den Hauptbildschirm,
maximierte bleiben maximiert, Vollbild bleibt Vollbild, minimierte bekommen eine neue Position,
der Zeiger springt mit. Der letzte Bildschirm wird nie abgemeldet. Headless simuliert An- und
Abstecken per IPC `{"cmd":"hotplug"}` für Tests.
**Alternativen:** Fenster auf dem verschwundenen Bildschirm lassen und beim Wiederanstecken
zurückholen (verworfen vorerst: unsichtbare Fenster sind schlimmer als verschobene).
**Folgen:** Fenster kehren beim Wiederanstecken nicht automatisch zurück (KI-COMP-012).

## D-047 · 2026-12-23 · angenommen · Fensterwechsel mit Alt+Tab
**Kontext:** Jedes verbreitete System wechselt mit Alt+Tab zwischen Fenstern. Nocta hatte nur
Dock-Klicks und Super+M.
**Entscheidung:** Der Compositor zeigt beim Halten von Alt eine Liste aller Fenster (zuletzt
benutzte zuerst, minimierte am Ende und gedämpft), mittig auf dem Bildschirm mit dem Zeiger.
Tab und Umschalt+Tab wählen, das gewählte sichtbare Fenster kommt zur Vorschau nach vorn, Alt
loslassen fokussiert es und holt minimierte zurück, Escape bricht ab. Die Liste rastert der
Compositor selbst (gleiche Glaskachel wie „Bildschirme identifizieren“), damit sie ohne
Shell-Prozess sofort da ist. IPC `{"cmd":"switcher"}` meldet den Zustand für Tests.
**Alternativen:** Vorschaubilder der Fenster statt Titeln (später, Design-Thread); Liste als
Layer-Shell-Programm (verworfen: Startverzögerung bei jedem Alt+Tab).
**Folgen:** Wenn eine App Tastenkürzel abgegeben hat (VM, manche Spiele), geht Alt+Tab an die App.

## D-048 · 2026-12-23 · angenommen · Ton: Medientasten, Verstärkung bis 150 %, Mixer pro App
**Kontext:** Der Auftraggeber will Gesamt- und App-Lautstärke getrennt einstellen, beides auch
über 100 %. Medientasten auf Tastaturen taten bisher nichts.
**Entscheidung:** Backend in `nocta-shell::audio` über PipeWire-Werkzeuge (`pw-dump` lesen,
`wpctl` setzen), Obergrenze 150 %. `nocta-ctl audio` liefert Geräte, Standardgeräte und
App-Ströme; `nocta-ctl set node_volume|node_mute|default` setzt. Die App-Lautstärke merkt sich
WirePlumber selbst (restore-stream), Nocta speichert dafür nichts doppelt. Medientasten fängt
der Compositor immer ab (auch gesperrt) und startet `nocta-ctl media …`; das meldet das Ergebnis
per IPC `osd`, der Compositor zeigt unten mittig eine Glaskachel mit Balken (über 100 % in
Warnfarbe, Marke bei 100 %). Mit gehaltener Taste bleibt die Lautstärke bei 100 % stehen (Raste),
ein neuer Druck geht darüber.
**Alternativen:** libpipewire direkt (verworfen vorerst: mehr Code, die Werkzeuge sind ohnehin da),
pactl (verworfen: braucht pipewire-pulse und kennt keine Standardgeräte-Metadaten).
**Folgen:** Mixer-Oberfläche in Einstellungen und Kontrollzentrum folgt (KI-AUDIO-001).

## D-049 · 2026-12-23 · angenommen · Breitbild (21:9, 32:9): Startmodus und 16:9-Vollbild
**Kontext:** Der Auftraggeber braucht Breitbild-Unterstützung. Breitbild- und Gaming-Monitore
melden als „bevorzugten“ Modus oft 60 Hz, obwohl die native Auflösung mit 144 Hz und mehr geht.
16:9-Inhalte im Vollbild (Spiele, Videos) lagen bisher oben links statt mittig.
**Entscheidung:** Ohne gespeicherte Einstellung startet ein Bildschirm in seiner bevorzugten
Auflösung mit der höchsten dafür angebotenen Bildrate (nie Zeilensprung); die Wahl in
Einstellungen → Anzeige (D-035) hat Vorrang. Ein Vollbildfenster, das kleiner bleibt als der
Bildschirm, wird mittig gesetzt und bekommt schwarze Ränder (Letterbox), es wird nie
gestreckt. Einrasten in Hälften, Dritteln und Vierteln rechnet ohnehin anteilig.
**Folgen:** Echte Breitbildmonitore sind ungeprüft (KI-COMP-013).

## D-050 · 2026-12-23 · angenommen · Standardprogramme zum Öffnen von Dateien
**Kontext:** Ein Doppelklick auf ein Bild, Video, Lied, eine Textdatei oder ein Archiv tat
nichts, weil kein Programm dafür installiert war. Jedes verbreitete System bringt das mit.
**Entscheidung:** Kleine, schnelle Debian-Programme ohne Desktopumgebung im Schlepptau:
qimgv (Bilder), mpv (Videos und Musik), FeatherPad (Text), LXQt Archiver (Archive), galculator
(Rechner); Webseiten öffnet Firefox (PDF seit D-223 Umbra), Ordner der Nocta-Dateimanager. Die Zuordnung steht
systemweit in `/etc/xdg/mimeapps.list`, eigene Wahl in `~/.config/mimeapps.list` geht vor.
Der Boot-Test prüft für neun Dateiarten, dass das Standardprogramm installiert ist
(`openwith=ok`).
**Alternativen:** Eigene Nocta-Betrachter (später, wenn das Design es verlangt), GNOME-Apps
(verworfen: zieht GNOME-Bibliotheken und passt optisch nicht).
**Folgen:** Die Programme sehen nach Qt/GTK-Standard aus, nicht nach Nocta (KI-APPS-001).

## D-051 · 2026-12-23 · angenommen · WLAN auswählen und verbinden
**Kontext:** WLAN ließ sich nur an- und ausschalten; ein Netz auswählen ging nur im Terminal.
**Entscheidung:** `nocta-shell::network` über NetworkManager (`nmcli -t`): Netze in Reichweite
(Zugangspunkte gleicher SSID zusammengefasst, versteckte ausgeblendet), gespeicherte Profile,
Kabelgeräte. Verbinden mit `nmcli --ask dev wifi connect`, das Passwort geht über die
Standardeingabe, nie als Argument. Fehler werden in Sätze übersetzt („Das Passwort stimmt
nicht.“). Einstellungen → Netzwerk zeigt Kabel, WLAN-Schalter und die Netzliste mit Schloss,
Signalbalken, Verbinden/Trennen/Vergessen und aufklappendem Passwortfeld; die Qt-App ruft
`nocta-ctl wifi …` im Hintergrund auf, damit die Oberfläche beim Verbinden nicht hängt.
**Folgen:** Lücken in KI-NET-001.

## D-052 · 2026-12-23 · angenommen · Drucken
**Kontext:** Drucken gehört zu jedem Alltagssystem; Nocta hatte kein Drucksystem.
**Entscheidung:** CUPS mit treiberlosem Drucken (IPP Everywhere/AirPrint): cups-browsed und
avahi finden Netzwerkdrucker, ipp-usb macht USB-Drucker mit IPP-über-USB nutzbar, Gutenprint
deckt ältere Geräte ab. Verwalten über system-config-printer, erreichbar unter Einstellungen →
Eingabe & Geräte → Drucker. Der Benutzer ist in `lpadmin` (Image und Installer). Boot-Test
`print=ok`: Druckdienst läuft, Gruppe stimmt, Verwaltung installiert.
**Folgen:** Kein echter Drucker getestet; Scannen fehlt (KI-PRINT-001).

## D-053 · 2026-12-24 · angenommen · Super+V Zwischenablage-Verlauf, Super+. Emoji
**Kontext:** Windows-Nutzer erwarten den Verlauf (Win+V) und die Emoji-Auswahl (Win+.).
**Entscheidung:** Beide nutzen die Starter-Fläche (`nocta-launcher --zwischenablage` bzw.
`--emoji`, picker.rs). Den Verlauf sammelt `cliphist` (nocta-session startet
`wl-paste --watch cliphist store`, höchstens 200 Einträge, über wlr-data-control ohne Fokus);
die Auswahl kommt per `wl-copy` zurück in die Zwischenablage. Emoji: eingebaute Liste mit
deutschen Suchwörtern, gezeichnet mit Symbola als Ersatzschrift (einfarbig); Emoji ohne
zeichenbare Schrift fallen aus der Liste. Nach der Wahl sagt eine Mitteilung „Mit Strg+V
einfügen“: Nocta tippt (noch) nicht selbst in fremde Fenster.
**Folgen:** KI-SHELL-005.

## D-054 · 2026-12-24 · angenommen · Beliebte Apps aus den Quellen der Hersteller
**Kontext:** Gewünscht sind Claude, ChatGPT, Steam und der ArtCraft Launcher. Die Windows-Versionen
sind Ziel der Windows-Schicht; bis dahin gibt es offizielle Linux-Versionen.
**Entscheidung:** Software → Entdecken zeigt oben „Beliebt“ (popular.h) mit Steam, Claude, ChatGPT
und ArtCraft; ein Klick installiert in einem Terminalfenster (sudo-Passwort) oder öffnet die App,
wenn sie schon da ist. Dazu Starter-Einträge „… installieren“. `nocta-app-install` folgt genau den
Anleitungen der Hersteller: Claude aus Anthropics APT-Quelle (Schlüssel geladen, Fingerabdruck
31DDDE24…1A7ECACE geprüft, `signed-by`), dazu gnome-keyring, damit die Anmeldung bleibt;
ChatGPT als .deb von OpenAI (richtet selbst die signierte Quelle ein); ArtCraft als .deb der
neuesten GitHub-Veröffentlichung von storytold/craft-launcher (nur Adressen unter dessen
releases/download). Nichts davon liegt im Abbild, nichts wird ohne Klick geladen.
**Folgen:** KI-APPS-002. Prüfung im Boot-Test nur mit `steam=true` (Netz, Downloads).

## D-055 · 2026-12-24 · angenommen · Alt+Tab als Raster mit Live-Miniaturen (ersetzt die Liste aus D-047)
**Kontext:** Der Nutzer kennt von Windows Live-Vorschauen; mit zwei Firefox-Fenstern war die Liste
unübersichtlich.
**Entscheidung:** Raster (bis 6 Spalten, Zeilen nach Platz, Auswahl bleibt sichtbar) auf der
schwebenden Glaskachel. Jede Zelle zeigt die echten Oberflächen des Fensters, verkleinert
(RescaleRenderElement, Seitenverhältnis bleibt, nie vergrößert), darunter Icon und Titel. Weil es
die echten Puffer sind, laufen Videos mit; minimierte Fenster bekommen solange Frame-Callbacks und
erscheinen mit 45 % Deckkraft. Die Auswahlmarke gleitet (duration.fast, easeSpring), Zeigen hebt
nur hervor (state-hover), ein Klick übernimmt sofort, ein Klick daneben bricht ab. Das Raster
bleibt auf dem Bildschirm, auf dem es geöffnet wurde. Gestaltung nach Vorgabe des Design-Threads.
**Folgen:** KI-COMP-014.

## D-056 · 2026-12-24 · ersetzt durch D-198 · Bild-in-Bild beim Minimieren von Videos
**Kontext:** Wunsch: Läuft ein Video (z. B. YouTube) und man minimiert, soll es klein weiterlaufen.
**Entscheidung:** Der Compositor zählt je Fenster die Bilder der letzten Sekunde. Hat ein Fenster
beim Minimieren mindestens 15 geliefert, bleibt es als schwebendes Live-Bild unten rechts über
allem (dieselbe Technik wie die Alt+Tab-Miniaturen, Frame-Callbacks laufen weiter). Ziehen
verschiebt, Ecken ändern die Größe mit festem Seitenverhältnis, beim Zeigen: Zurück zum Fenster,
Schließen, Wiedergabe/Pause (MPRIS über `nocta-ctl media play-pause`). Holt man das Fenster anders
zurück oder schließt es, verschwindet das Bild. Abschaltbar unter Einstellungen → Eingabe & Geräte
→ Videos (`nocta-ctl set pip on|off`, Datei `~/.config/nocta/pip`). MPRIS allein reicht zur
Erkennung nicht: Es unterscheidet Musik nicht von Video und sagt nicht, welches Fenster spielt.
**Folgen:** KI-COMP-015.

## D-057 · 2026-12-24 · angenommen · Discord, Spotify, Obsidian von Flathub; WhatsApp als Web-App
**Kontext:** Gewünscht unter „Beliebt“: WhatsApp, Discord, Obsidian, Spotify.
**Entscheidung:** Discord, Spotify und Obsidian kommen wie in D-044 entschieden von Flathub
(`nocta-app-install discord|spotify|obsidian`, ins Benutzerkonto, flatpak zeigt die
Berechtigungen). WhatsApp hat keine offizielle Linux-App; statt eines inoffiziellen Programms
startet `nocta-webapp whatsapp` WhatsApp Web in Firefox mit eigenem Profil, ohne Leisten
(userChrome.css), mit eigener App-Kennung `nocta-whatsapp` (Dock, Alt+Tab).
**Nachtrag 2026-12-24 (Symbole):** Der Nutzer will die echten Symbole (WhatsApp, Discord,
Spotify, Claude, ChatGPT …). Damit keine fremden Logos im Repository liegen, lädt
`nocta-ctl icons fetch` (nocta-shell `brand.rs`) sie zur Laufzeit aus der offiziellen Quelle
und speichert sie in `~/.cache/nocta/brand-icons/`: Flathub-Katalog (Steam, Discord, Spotify,
Obsidian), Webseite des Herstellers über `apple-touch-icon` bzw. Web-App-Manifest (WhatsApp Web,
Claude, ChatGPT), GitHub-Profil des Herstellers (ArtCraft). Nocta-eigene Einträge
(`nocta-whatsapp`, „… installieren“) bekommen eine Benutzerkopie mit dem Bildpfad, damit Dock,
Starter und Alt+Tab das Symbol zeigen. Ohne Internet bleibt das eigene Symbol bzw. die
Buchstabenkachel. Die Sitzung lädt 20 s nach dem Start nach, das App-Center beim Öffnen. Mitteilungen kommen über Firefox, wenn man sie auf der Seite
erlaubt.
**Nachtrag 2026-12-29:** WhatsApp läuft in Umbra statt in Firefox (D-223).
**Folgen:** KI-APPS-003.

## D-058 · 2026-12-24 · angenommen · Schlüsselbund und KVM für Desktop-Apps
**Kontext:** Claude Desktop (und Discord, Spotify u. a.) speichern Anmeldungen im Schlüsselbund;
Claude Cowork braucht KVM, die Gruppe kvm und das Modul vhost_vsock (Herstellerdoku).
**Entscheidung:** gnome-keyring und libpam-gnome-keyring im Abbild; PAM entsperrt den Schlüsselbund
bei der Anmeldung über greetd (Debian trägt das Modul per pam-auth-update in common-* ein). Der
Benutzer ist in der Gruppe kvm (Abbild und Installer). `nocta-app-install claude` trägt zusätzlich
vhost_vsock in /etc/modules-load.d ein. Das GlobalShortcuts-Portal für Claudes Schnellzugriff hat
Nocta noch nicht (KI-APPS-002).

## D-059 · 2026-12-24 · angenommen · Logitech-Geräte über Solaar statt Logi Options+
**Kontext:** Logi Options+ gibt es nicht für Linux. Kandidaten: Solaar (Debian-Paket, HID++ für
Unifying/Bolt/Bluetooth, Akku, Geräteeinstellungen, Regel-Editor für Tasten und Apps, udev-Regeln
für den Benutzer) und logiops/logid (Debian-Paket, Root-Dienst mit Konfigurationsdatei, stark bei
MX-Gesten, kein Akkustand, keine Abfrage möglicher Werte).
**Entscheidung:** Solaar. Einstellungen → Eingabe & Geräte zeigt je Gerät Akku und alle Schalter-
und Auswahl-Einstellungen, die das Gerät meldet (DPI, feines Scrollen, Rasten/Freilauf, F-Tasten
…; häufige mit deutschem Namen), über `nocta-ctl logi` / `nocta-ctl logi set SERIE NAME WERT`
(logi.rs liest `solaar show` und `solaar config`). Tastenbelegung, Gesten und Regeln je App öffnen
Solaars eigenes Fenster.
**Folgen:** KI-INPUT-001.

## D-060 · 2026-12-24 · angenommen · Überlappte E/A und Speicherverwaltung in nocta-pe
**Kontext:** Node, Python (asyncio) und viele Dienste hängen an überlappter E/A mit Completion
Ports und benannten Pipes. V8 reserviert außerdem viele Gigabyte Adressraum, was die bisherige
Buchführung je Speicherseite sprengte.
**Entscheidung:** Nocta führt überlappte Aufträge selbst aus (`win/aio.rs`) und stellt die
Ergebnisse über Ereignis, APC oder Completion Port zu. Benannte Pipes sind lokale Unix-Sockets.
VirtualAlloc führt Bereiche statt einzelner Seiten und richtet Reservierungen wie Windows auf
64 KiB aus. Grundlage ist allein die öffentliche Microsoft-Dokumentation.
**Alternativen:** Überlappte Aufrufe synchron ausführen (verworfen: Programme, die auf ein
späteres Ereignis warten, blockieren sich selbst); io_uring (verworfen vorerst: in Containern und
gehärteten Systemen oft gesperrt).
**Folgen:** Handles lassen sich weiterhin nicht zwischen beliebigen Prozessen teilen (KI-PE-007).

## D-061 · 2026-12-24 · angenommen · Eigene Eingabeaufforderung in nocta-run
**Kontext:** npm, Ninja, CMake, viele Installer und `system()` rufen `cmd.exe` oder starten
Stapeldateien. Das Original darf Nocta nicht mitliefern.
**Entscheidung:** nocta-run enthält ein eigenes cmd (`src/cmd/`) samt kleinen Hilfsprogrammen wie
where und findstr. In `C:\Windows\System32` liegen dafür Platzhalter mit gültigem PE-Kopf und
einer Kennung; nocta-run erkennt sie und führt die eigene Umsetzung aus. So finden auch Programme
sie, die selbst nach der Datei suchen. Vorhandene Dateien werden nie überschrieben.
**Alternativen:** Befehle an eine Linux-Shell übergeben (verworfen: andere Sprache, andere Pfade);
cmd aus ReactOS (verworfen: GPL-Code und fremde Codebasis, D-007).
**Folgen:** Windows-Programme bekommen einen Windows-PATH; der Linux-PATH bleibt in
`NOCTA_HOST_PATH` für die eigenen Aufrufe (xdg-open, pw-play, Terminal).

## D-062 · 2026-12-24 · angenommen · Systemklänge
**Kontext:** Nocta war stumm. Gewünscht sind runde, tiefe Klänge für alle Aktionen, eigene Dateien in
vielen Formaten und eine Lautstärke je Aktion.
**Entscheidung:** 25 Klänge, berechnet von `design/sounds/generate.py` (keine fremden Aufnahmen; das
Skript prüft Höhen, Pegel und Hörbarkeit auf kleinen Boxen) in drei Tonlagen: tief (Vorgabe), noch
tiefer, hoch. `nocta-shell::sounds` kennt Aktionen, Einstellungen (`~/.config/nocta/sounds.json`) und
Abspielen über `pw-play`; alles andere ruft `nocta-ctl sound play AKTION`. Der Compositor merkt sich
je Bild nur die letzte Fensteraktion (sound.rs), damit Super+D einmal klingt. Eigene Dateien wandelt
ffmpeg beim Hinzufügen in WAV (alles, was ffmpeg liest; ohne Stille am Anfang, höchstens 15 s, auf
gleiche Lautheit). `nocta-sounds` läuft in der Sitzung und hört logind zu: Eine Verzögerungssperre
hält Herunterfahren, Neustart und Ruhemodus an, bis der Klang verklungen ist (mitgeliefert etwa 1 s,
höchstens 4,5 s), auch bei Ein/Aus-Taste, Deckel und `systemctl`. Anmelden und Fenster öffnen sind ab
Werk aus. Apps können Mitteilungen über `suppress-sound` still halten.
**Nachtrag 2026-12-24:** Dem Auftraggeber waren die ersten Klänge zu hell und zu spitz (Herunterfahren hatte
drei Anschläge). Jetzt gibt es zwei Stile (`sounds.json`: `style`): „Stadion“ (Vorgabe), auf seinen Wunsch an
den Menüs von Fußballspielen orientiert, aber vollständig selbst berechnet, und „Flach“, ein gleitender Ton
je Klang ohne alles über 300 Hz (Tief). `generate.py` prüft Höhen und Verlauf für alle 150 Dateien.
Dritter Stil „Selbst gemischt“ (`sounds/mix.rs`): Geschmack lässt sich nicht erraten, also stellt der Nutzer
Filter, Tonhöhe, Kick, Wusch, Töne, Einsatz und Länge selbst ein. Ausgeliefert werden Spuren je Klang; die
fertige Datei entsteht beim ersten Abspielen in `$XDG_RUNTIME_DIR/nocta/klangmix`.
**Alternativen:** Klang vor `systemctl` in `control::power` (verworfen: griffe nur im eigenen Menü);
Originaldateien direkt abspielen (verworfen: pw-play liest weder M4A noch MP4, Start verzögert).
**Folgen:** KI-AUDIO-002.

## D-063 · 2026-12-24 · angenommen · Eigener Windows Installer für MSI-Pakete
**Kontext:** Viele Programme gibt es nur als .msi (Node, die ArtCraft-Programme, vieles in WinGet).
Das Original msiexec darf Nocta nicht mitliefern.
**Entscheidung:** nocta-pe installiert MSI-Pakete selbst (`src/msi/`), nach der öffentlichen
Beschreibung der Tabellen und Standardaktionen. Jede Änderung an Dateien und Registry steht in einem
Protokoll und wird bei einem Fehler zurückgenommen. Aktionen aus DLLs des Pakets laufen in einem
eigenen Prozess, damit ihr Absturz die Installation nicht mitreißt. Was installiert ist, steht unter
`C:\Windows\Installer` und in den üblichen Registry-Schlüsseln, sodass Programme und msi.dll es
finden. Das Lesen der Datenbank übernimmt die Bibliothek `msi` (MIT), LZX die Bibliothek `lzxd`
(MIT/Apache).
**Alternativen:** Nur die Dateien aus dem Paket auspacken (verworfen: ohne Registry, Verknüpfungen
und Aktionen laufen viele Programme nicht, und Entfernen ginge nicht); msitools (verworfen: entpackt
nur, installiert nicht).
**Folgen:** KI-PE-039. nocta-winget nimmt jetzt auch MSI-Pakete und kann Programme entfernen.

## D-064 · 2026-12-24 · angenommen · „Als Administrator“ in nocta-pe
**Kontext:** Installer verlangen Administratorrechte über ihr Manifest oder das Verb „runas“ und
brechen sonst ab (Inno Setup, NSIS).
**Entscheidung:** Solche Programme und ihre Kinder sehen sich als Administrator (Token, Gruppen,
IsUserAnAdmin). Eine Rückfrage gibt es nicht, denn es kommen keine Rechte dazu: Laufwerk C: und
Registry gehören ohnehin ganz dem Benutzer, im Linux-System bleibt das Programm ein normaler
Prozess dieses Benutzers.
**Alternativen:** Alle Programme immer als Administrator (verworfen: manche verweigern dann den
Dienst oder warnen); echte Linux-Rechte über pkexec (verworfen: unnötig und gefährlich).
**Folgen:** Dienste und Treiber lassen sich weiterhin nicht installieren.

## D-065 · 2026-12-24 · angenommen · Vulkan für Windows-Programme über den Linux-Treiber
**Kontext:** Moderne Oberflächen (egui/wgpu wie in den ArtCraft-Programmen) und Spiele zeichnen mit
der Grafikkarte. Vulkan ist auf Windows und Linux dieselbe Schnittstelle.
**Entscheidung:** nocta-pe stellt vulkan-1.dll selbst bereit und reicht Aufrufe über kleine
Übergänge an libvulkan weiter (`win/vulkan.rs`). Das Bild liegt auf einer eigenen Wayland-
Unterfläche über der Clientfläche; so gehen auch Kindfenster und verborgene Fenster. Dafür nutzt
nocta-pe libwayland-client (zur Laufzeit geladen) statt der reinen Rust-Umsetzung, denn der Treiber
verlangt deren Zeiger.
**Alternativen:** Bilder aus dem Grafikspeicher zurücklesen und per Shared Memory zeigen (verworfen:
langsam); DXVK für Direct3D (offen: fremder Code, wird mit Direct3D eigens entschieden).
**Folgen:** Direct3D und OpenGL brauchen eigene Schritte. 32-Bit-Programme bekommen kein Vulkan.

## D-066 · 2026-12-24 · angenommen · Zertifikatsketten prüft rustls-webpki
**Kontext:** Programme mit eigener Verschlüsselung (rustls wie in den ArtCraft-Programmen, Python)
fragen Windows, ob ein Server-Zertifikat vertrauenswürdig ist. Ein Fehler hier wäre ein Sicherheitsloch.
**Entscheidung:** Das Urteil fällt die Bibliothek rustls-webpki (ISC) mit ring; nocta-pe baut nur die
Windows-Strukturen darum herum (`win/certchain.rs`). Vertraut wird den Wurzeln des Systems
(ca-certificates). Unbekannte Fehler machen die Kette ungültig, eine verlangte Sperrabfrage meldet
„unbekannt“.
**Alternativen:** Selbst prüfen (verworfen: zu riskant); OpenSSL einbinden (verworfen: große C-Bibliothek
im Prozess des Windows-Programms).
**Folgen:** KI-PE-037. Das Windows-eigene TLS (KI-PE-048) soll auf derselben Grundlage entstehen.

## D-067 · 2026-12-24 · angenommen · Eigene Ordner in Windows-Programmen
**Kontext:** Was ein Windows-Programm unter „Dokumente“ speicherte, landete im versteckten Laufwerk C:
und war im Dateimanager nicht zu finden.
**Entscheidung:** Dokumente, Bilder, Musik, Videos und Downloads des Windows-Profils sind Verweise auf die
Ordner des Benutzers laut `~/.config/user-dirs.dirs`. Ein Ordner mit Inhalt bleibt unangetastet.
Datei-Dialoge ohne Vorgabe beginnen bei den Dokumenten.
**Alternativen:** Auch den Desktop verweisen (verworfen: Installer legen dort .lnk-Dateien ab, um die sich
der Starter kümmert).
**Folgen:** Windows-Programme sehen diese Ordner; über Laufwerk Z: sahen sie sie schon vorher.

## D-068 · 2026-12-24 · angenommen · Ton für Windows-Programme über libpulse-simple
**Kontext:** nocta-pe kannte nur PlaySound. Musikprogramme, Spiele und Browser spielen über WASAPI oder
waveOut und nehmen über WASAPI auf.
**Entscheidung:** `win/audio.rs` lädt libpulse-simple zur Laufzeit und spricht so mit pipewire-pulse.
Darauf sitzen `win/mmdevapi.rs` (WASAPI) und `win/waveout.rs`. Es gibt je Richtung ein Gerät, die Vorgabe
von Nocta; Umrechnen und Mischen macht der Server. Programme stehen mit ihrem Namen im Lautstärkeregler je
App. Das Mikrofon ist nur offen, solange ein Programm wirklich aufnimmt.
**Alternativen:** libpipewire direkt (verworfen: viel größere Schnittstelle ohne Gewinn für den gemeinsamen
Modus); ALSA (verworfen: kein Name und keine Lautstärke je App).
**Folgen:** rund 50 ms Verzögerung. Exklusiver Modus, Geräteauswahl und MIDI fehlen (KI-PE-042, KI-PE-056).

## D-069 · 2026-12-24 · angenommen · Handles zwischen Windows-Prozessen über Unix-Sockets
**Kontext:** Chromium und Electron verteilen sich auf mehrere Prozesse und reichen Pipes und Speicherbereiche
als Handles weiter. Unter Windows verwaltet der Kern alle Handles; bei uns hat jeder Prozess seine eigenen.
**Entscheidung:** Beim Start erbt das Kind die Linux-Deskriptoren samt Beschreibung und behält die
Zahlenwerte der Handles. Für DuplicateHandle hat jeder Prozess einen Vermittler-Thread an einem abstrakten
Unix-Socket, der Deskriptoren per SCM_RIGHTS übergibt. Beide Seiten prüfen den Benutzer der Gegenseite,
der Aufrufer zusätzlich die Prozessnummer.
**Alternativen:** ein zentraler Dienst wie ein kleiner Kern (verworfen: ein weiterer Prozess, dessen Ausfall alle
Programme trifft); `pidfd_getfd` (verworfen: braucht ptrace-Rechte und kennt die Art des Handles nicht).
**Folgen:** Dateien, Pipes, Sockets und Abbildungen lassen sich teilen. Events, Mutexe und Semaphoren
kamen mit D-074 dazu.

## D-070 · 2026-12-24 · angenommen · Selbst gezeichnete Aufklappfenster als xdg_popup
**Kontext:** Browser und Oberflächen-Baukästen zeichnen Menüs, Auswahllisten und Quickinfos in eigene
rahmenlose Fenster an einer Bildschirmstelle. Bei uns wurden daraus eigene Nocta-Fenster mit Titelleiste.
**Entscheidung:** Rahmenlose Fenster mit den Stilen für kurzlebige Flächen (WS_EX_TOOLWINDOW, _NOACTIVATE,
_TRANSPARENT, mit Besitzer auch _TOPMOST) werden ein `xdg_popup` über dem Fenster darunter. Dessen
Client-Bereich gilt als Bildschirm, daraus folgt die Lage. Ein Eingabe-Grab gibt es nicht: Die Programme
merken Klicks daneben selbst. Deckkraft je Pixel gilt für UpdateLayeredWindow und, bei diesen Fenstern,
nach DwmExtendFrameIntoClientArea.
**Alternativen:** `wl_subsurface` (verworfen: der Compositor schiebt sie nicht vom Bildschirmrand herein); Grab
wie bei unseren eigenen Menüs (verworfen: Klicks daneben kämen beim Programm nicht mehr an).
**Folgen:** Menüs sitzen richtig und sind durchsichtig. Ohne ein angezeigtes Fenster darunter bleibt es ein
normales Fenster (Startbilder).

## D-071 · 2026-12-24 · angenommen · Eigene Titelleisten bedient der Compositor
**Kontext:** Programme mit eigener Titelleiste (Claude, PhotoCraft) sagen über WM_NCHITTEST, wo Titel, Kanten und
Knöpfe liegen. Unter Windows zieht DefWindowProc das Fenster dann selbst.
**Entscheidung:** WM_NCHITTEST geht bei jeder echten Mausnachricht an das Fenster, wenn das Programm sie abholt; daraus
werden die WM_NC-Nachrichten. SC_MOVE, SC_SIZE, SC_MAXIMIZE und SC_MINIMIZE werden zu Anfragen an `xdg_toplevel`,
Einrasten und Animationen kommen also von Nocta. Der Zustand (WS_MAXIMIZE) gilt sofort, wie ShowWindow es
verspricht, und wird mit dem nächsten configure abgeglichen. Neue Größen vom Compositor kommen als gesendetes
WM_WINDOWPOSCHANGED an, nicht mehr als eingereihtes WM_SIZE.
**Alternativen:** Fenster selbst per Mausbewegung verschieben (nicht möglich: Wayland verrät und ändert keine Lage).
**Folgen:** Auch Programme, die ihr Fenster über `SendMessage(WM_NCLBUTTONDOWN, HTCAPTION)` ziehen, gehen.
Zurückholen aus dem Dock heraus durch das Programm braucht ein neues Fenster (KI-PE-063).

## D-072 · 2026-12-24 · angenommen · Eigener Schutzzaun statt der Chromium-Sandbox
**Kontext:** Chromium sperrt seine Seitenprozesse unter Windows mit eingeschränkten Tokens, eigenen
Fensterstationen und Eingriffen in den Code des Kindes ein. Das setzt den Windows-Kern voraus; Electron-Programme
beendeten sich deshalb ohne `--no-sandbox`.
**Entscheidung:** nocta-run schaltet diese Sandbox bei Electron-Programmen ab (`ELECTRON_DISABLE_SANDBOX`) und
sperrt die Seitenprozesse, die eine Sandbox verlangen, selbst ein, bevor fremder Code läuft: Landlock (lesen nur
System, Programmordner, C:\Windows, Registry und Schriften; nichts schreiben; kein TCP) und seccomp (keine Programme
starten, keine fremden Prozesse untersuchen, nur Unix-Sockets).
**Alternativen:** `--no-sandbox` ohne Ersatz (verworfen: Webinhalte hätten den vollen Zugriff des Benutzers);
Chromiums Sandbox nachbilden (verworfen: sie überschreibt Systemaufrufe in ntdll).
**Ergänzung 2026-12-24:** Dasselbe gilt für Programme mit CEF (Steam): Der Hauptprozess bekommt `--no-sandbox`,
jeder Seitenprozess den Zaun.
**Folgen:** Grafik-, Netzwerk- und Hilfsprozesse laufen ohne Zaun (KI-PE-062). Fehlt Landlock im Kernel, meldet
nocta-run das auf stderr.

## D-073 · 2026-12-24 · angenommen · Squirrel-Installer richtet Nocta selbst ein
**Kontext:** Claude, Discord und viele andere Electron-Programme kommen als Squirrel-Setup. Dessen Einrichter ist ein
.NET-Programm, .NET gibt es in nocta-pe nicht.
**Entscheidung:** nocta-run erkennt das Paket in der Ressource DATA/131, prüft die SHA-1-Summe aus RELEASES und legt
Programmordner, Starter, Verknüpfungen und Deinstallationseintrag nach der Squirrel-Dokumentation selbst an. Das
Programm bekommt seine Installationsereignisse; `Update.exe` ist ein eingebautes Programm von Nocta.
**Alternativen:** .NET-Laufzeit im System32-Ersatz (verworfen: riesig, eigenes Vorhaben).
**Folgen:** Installieren braucht keine .NET-Laufzeit. Selbst aktualisieren melden wir als Fehler (KI-PE-064).

## D-074 · 2026-12-24 · angenommen · Gemeinsame Objekte liegen in geteiltem Speicher
**Kontext:** Programme erkennen über benannte Mutexe, ob sie schon laufen, und stimmen sich über Events,
Semaphoren und benannten Speicher ab (Steam, Installer, Chromium). Bei uns lebten diese Objekte in einem Prozess.
**Entscheidung:** Der Zustand eines gemeinsamen Objekts ist ein 64-Bit-Wort in einer geteilten Speicherseite,
geändert nur durch Vergleichen-und-Tauschen. Ein Thread je Prozess wartet mit `futex_waitv` auf alle diese Seiten und
weckt die eigenen Wartenden. Namenlose Objekte werden erst beim Vererben oder Verdoppeln dazu (memfd). Benannte
sind Dateien im Laufzeitordner; wer ein Handle hat, hält eine Lesesperre, die der Kern auch nach einem Absturz löst.
**Alternativen:** ein zentraler Dienst (verworfen wie in D-069); eine Tabelle für alle mit gemeinsamer Sperre
(verworfen: eingesperrte Seitenprozesse könnten damit alle anderen Programme stören).
**Folgen:** Objekte, die niemand teilt, kosten nichts extra. Reste beendeter Prozesse räumt der nächste Prozess
weg, der einen Namen benutzt. Grenzen: KI-PE-016, KI-PE-019.

## D-075 · 2026-12-24 · angenommen · Schannel über rustls, Sperrlisten über HTTP
**Kontext:** Viele Windows-Programme überlassen TLS dem System (SSPI mit Schannel), z. B. curl, .NET und
Installer. Bisher meldete secur32, es gebe kein Sicherheitspaket.
**Entscheidung:** Protokoll und Verschlüsselung macht rustls (Apache-2.0/ISC/MIT) mit ring, das über
rustls-webpki (D-066) schon im Projekt steckt. `win/schannel.rs` zerlegt den Strom in Datensätze,
`win/secur32.rs` kennt die Windows-Strukturen. Zertifikate beurteilt derselbe Code wie bei crypt32; nennt
das Programm keinen Servernamen und will nicht selbst prüfen, wird abgelehnt. Verlangt ein Programm die
Sperrprüfung, holt `win/crl.rs` die Sperrlisten der Kette (nur http, höchstens 32 MB und 10 Sekunden,
sechs Stunden im Zwischenspeicher `~/.cache/nocta-pe/crl`), aber erst, wenn die Kette sonst gültig ist.
webpki prüft Unterschrift, Zuständigkeit und Ablauf der Liste. `SSL_CERT_FILE` ersetzt wie bei OpenSSL die
Stammzertifikate des Systems.
**Alternativen:** aws-lc-rs statt ring (quantensicherer Schlüsselaustausch, aber eine zweite große
C-Bibliothek; wieder prüfen, wenn Server ihn verlangen); Sperrprüfung als „offline“ melden (verworfen: curl
bricht dann jede Verbindung ab).
**Folgen:** KI-PE-048 und KI-PE-037 schrumpfen. TLS 1.0 und 1.1 gibt es nicht.

## D-076 · 2026-12-24 · angenommen · Windows-Dienste als gewöhnliche Prozesse
**Kontext:** Steam, Updater und viele Installer richten einen Windows-Dienst ein und brechen ab, wenn das
nicht geht. Bisher meldete der Dienstmanager immer „Zugriff verweigert“.
**Entscheidung:** Die Dienste stehen wie unter Windows in der Registry (`HKLM\SYSTEM\CurrentControlSet\Services`).
StartService startet das Programm als gewöhnlichen Prozess des Benutzers; Steuerbefehle und Status laufen über
einen Unix-Socket im Laufzeitverzeichnis. Anlegen, Ändern und Löschen verlangt wie unter Windows ein als
Administrator gestartetes Programm.
**Alternativen:** systemd-Benutzereinheiten (verworfen: Das Dienstprotokoll mit Prüfpunkten und eigenen
Befehlen lässt sich darauf nicht abbilden, und fremde Installer würden Einheiten anlegen).
**Folgen:** Dienste haben genau die Rechte des Benutzers, nie mehr. Beim Anmelden startet keiner von selbst
(KI-PE-066).

## D-077 · 2026-12-24 · angenommen · Authenticode selbst prüfen
**Kontext:** WinVerifyTrust meldete immer, es gebe keinen Prüfer. Steam lädt deshalb seinen Dienst nicht.
**Entscheidung:** `win/authenticode.rs` prüft Prüfsumme, Unterschrift, Zertifikatskette (derselbe Code wie bei
crypt32) und Zeitstempel (RFC 3161 und PKCS #9). Die Rechenarbeit macht ring, das schon im Projekt steckt.
Als Wurzeln gelten die Stammzertifikate des Systems. Was das Modul nicht versteht, ist nie gültig; SHA-1
allein genügt nicht.
**Alternativen:** immer „gültig“ melden (verworfen: vorgetäuschte Sicherheit); die Wurzeln von Microsoft
mitliefern (offen; Programme mit Microsofts eigener Signatur gelten bis dahin als nicht vertraut).
**Folgen:** KI-PE-022 schrumpft. Kataloge, MSI, CAB und Skripte lassen sich noch nicht prüfen.

## D-078 · 2026-12-24 · angenommen · Microsofts Wurzel für signierte Programme, Vulkan als Vorgabe für wgpu
**Kontext:** Der ArtCraft Launcher installiert nur Pakete, deren Signatur bis zu einer vertrauten Wurzel reicht und
deren Zertifikate nicht gesperrt sind. Die Wurzel „Microsoft Identity Verification Root Certificate Authority
2020“ steht nicht in ca-certificates. Außerdem sucht er unter Windows nur Direct3D 12 und OpenGL.
**Entscheidung:** nocta-pe bringt diese eine Wurzel mit (`certs/microsoft-identity-2020.pem`); ein Test vergleicht den
Fingerabdruck mit dem, den Microsoft veröffentlicht. Sie gilt nur in WinVerifyTrust, nicht für HTTPS und nicht im
Speicher „ROOT“. `win/msisign.rs` rechnet die Prüfsummen signierter .msi-Dateien nach. Programme, die die
Variable `WGPU_BACKEND` kennen, bekommen darin „vulkan“, solange der Nutzer nichts anderes vorgibt.
**Alternativen:** Prüfung überspringen (verworfen: vorgetäuschte Sicherheit); alle Wurzeln von Microsoft (offen, bis
ein Programm sie braucht); nur für den ArtCraft Launcher umschalten (verworfen: Listen einzelner Programme veralten).
**Folgen:** Über Microsofts Signaturdienst unterschriebene Programme gelten als vertraut, sofern die Signatur stimmt.

## D-079 · 2026-12-24 · angenommen · Ganzer Chrome im Programm (ChatGPT)
**Kontext:** ChatGPT für Windows bringt statt Electron einen vollständigen Chrome 159 mit. Der bricht ab, wenn eine
nachgeladene Funktion fehlt, sucht Funktionen von ntdll in deren Datei-Kopf, legt Pipes auch aus Seitenprozessen an
und verwirft eine Schrift, in deren Namenstabelle der gesuchte Name nicht steht.
**Entscheidung:** (1) `chrome.dll` neben der EXE zählt wie CEF, die Seitenprozesse kommen in denselben Zaun (D-072).
Eigene Pipes dürfen sie nur in einem getrennten Ordner anlegen, die Pipes anderer Programme sehen sie nicht.
(2) `win/unsupported.rs` sammelt Funktionen, die es nur gibt, um ehrlich „nicht unterstützt“ zu melden. (3) Der Kopf von
ntdll bekommt eine echte Exportliste mit Sprungstellen. (4) Eine Schrift, die eine Windows-Schrift vertritt, führt
deren Namen in GetFamilyNames und in der Tabelle „name“ zusätzlich, unter einer privaten Sprachkennung.
**Alternativen:** fehlende Funktionen allgemein durch einen Platzhalter ersetzen (verworfen: verdeckt Lücken, falsche
Rückgabewerte); Schriftdateien umbenannt auf die Platte legen (verworfen: Kopien, Lizenzfragen).
**Folgen:** KI-PE-073 und KI-PE-074. Künftige Electron-Fassungen gehen denselben Weg zu den Schriften.

## D-120 · 2026-12-24 · angenommen · MSIX-Pakete selbst installieren, Microsofts Wurzeln von 2010 und 2011
(Nummern D-120 bis D-139 gehören dem Windows-Thread.)
**Kontext:** ChatGPT für Windows gibt es nur als MSIX-Paket. Der Microsoft Store unterschreibt solche Pakete mit
Zertifikaten, die drei Tage gelten, unter der Wurzel von 2011; die Zeitstempel führen zur Wurzel von 2010.
**Entscheidung:** `src/msix.rs` installiert nur gültig signierte Pakete. `win/msixsign.rs` rechnet die unterschriebenen
Prüfsummen nach, beim Entpacken muss jede Datei zur Liste im Paket passen, und der Herausgeber im Manifest muss der
Unterzeichner sein. Beide Wurzeln liegen bei, mit den Fingerabdrücken, die Microsoft veröffentlicht; sie gelten wie die
von 2020 (D-078) nur für Programme. Die Zertifikate tragen eine kritische Erweiterung (Anwendungsrichtlinien), die webpki
nicht kennt. Nur für solche Zertifikate prüft `win/appchain.rs` die Kette selbst und lehnt alles Unbekannte ab.
**Alternativen:** nur entpacken, ohne zu prüfen (verworfen: unsicher); die Erweiterung übergehen (verworfen: „kritisch“ heißt,
dass man sie auswerten muss); ein Installationsprogramm von Microsoft (nicht frei verfügbar).
**Folgen:** Von Microsoft selbst signierte Programme gelten jetzt als vertraut. Grenzen in KI-PE-074.

## D-121 · 2026-12-24 · angenommen · Threads per Signal anhalten, KUSER_SHARED_DATA als echte Seite
**Kontext:** Programme in Go liefen gar nicht. Ihre Laufzeit liest die Uhr aus der Seite bei 0x7FFE0000 und hält Threads
an, um Speicher aufzuräumen; ohne das hängt sie an jeder Endlosschleife.
**Entscheidung:** SuspendThread schickt dem Thread ein Echtzeitsignal, sein Handler wartet dort (`win/suspend.rs`). Er
hält nur im Code des Programms oder in einem wartenden Systemaufruf, sonst könnte er eine Sperre von nocta-pe oder glibc
mitnehmen, und der Anhaltende bliebe selbst hängen. Die Seite (`win/userdata.rs`) entsteht beim ersten Zugriff, ein Thread
stellt ihre Uhren 64-mal je Sekunde nach, nach timeBeginPeriod jede Millisekunde.
**Alternativen:** ptrace (verworfen: braucht einen zweiten Prozess und stört Debugger); immer sofort anhalten (verworfen:
Verklemmung); die Seite für jedes Programm anlegen (verworfen: kostet dauernd Strom).
**Folgen:** Threads, die lange in eingebauten Funktionen rechnen, lassen sich nicht anhalten (KI-PE-006).

## D-122 · 2026-12-25 · angenommen · Windows-Programme mit eigener Titelleiste bekommen keinen zweiten Rahmen
**Kontext:** ChatGPT, Claude und die ArtCraft-Apps zeigten auf dem PC des Nutzers zwei Reihen Fensterknöpfe. Für
Linux-Apps ist das seit D-094 gelöst, Windows-Programme melden es aber nirgends an.
**Entscheidung:** nocta-pe sieht am Verhalten des Fensters nach (erst alle 0,1 s, dann bis zu 2 s Abstand): Lässt es bei
WM_NCCALCSIZE keinen Platz für die Titelleiste und trägt deren Stil, ist ein winit-Fenster ohne Rahmen oder meldet oben
in seiner Fläche HTCAPTION oder HTCLOSE, bittet nocta-pe über xdg-decoration um „clientseitig“. Der Compositor lässt den
Rahmen weg, die Oberkante bleibt stehen, Schatten und runde Ecken kommen von Nocta (D-094), rund auch maximiert. Die
Ausnahme für Claude (D-105) gilt nur für die Linux-Fassung, erkannt am Prozess.
DefWindowProc holt nach dem Drücken eines Fensterknopfs die Mausnachrichten selbst ab, wie unter Windows. Vorher wirkte
der Klick bei Chromium zweimal, und Maximieren hob sich auf.
**Alternativen:** Die Knöpfe der Programme ausblenden (nicht möglich, sie zeichnen sie in ihren Inhalt); eine Namensliste
(verworfen: müsste für jedes Programm gepflegt werden).
**Folgen:** Anheften geht bei diesen Fenstern nicht über einen Knopf. Programme mit gewöhnlicher Titelleiste bleiben wie sie sind.

## D-080 · 2026-12-24 · angenommen · Drittel per Super+Pfeil auf Breitbild
Ist die nutzbare Fläche mindestens doppelt so breit wie hoch (21:9, 32:9), wechselt mehrfaches
Super+← bzw. Super+→ zwischen Hälfte, Drittel und zwei Dritteln, so wie bei Rechteck/FancyZones.
Aus einem äußeren Drittel führt der Pfeil zur Mitte ins mittlere Drittel. Auf 16:9 bleibt alles
wie bisher (Hälften, Viertel per ↑/↓), weil Drittel dort zu schmal sind. Drittel per Maus gab es
schon in der Layout-Auswahl am oberen Rand. Xwayland-Vollbild in kleinerer Größe sitzt mittig
mit schwarzen Rändern wie bei Wayland-Fenstern (D-049).

## D-081 · 2026-12-24 · angenommen · Standard-Apps und Autostart in den Einstellungen
Neue Seite „Apps“. Standard-Apps werden je Art (Browser, E-Mail, Videos, Musik, Bilder, PDF, Text,
Archive, Dateimanager) gesetzt, und zwar für alle zugehörigen MIME-Typen gemeinsam in
`~/.config/mimeapps.list`, so wie `xdg-mime` und Qt/GTK es lesen; die Vorgabe bleibt in
/etc/xdg/mimeapps.list (D-050). Zur Wahl stehen Apps, deren Desktop-Datei den ersten Typ der
Art nennt. Autostart folgt der freedesktop-Spezifikation statt eines eigenen Formats, damit
Apps, die sich selbst eintragen (Discord, Steam, Solaar), ohne Zutun funktionieren: Abschalten
schreibt eine Benutzerkopie mit `Hidden=true`, Systemeinträge lassen sich nicht löschen, nur
abschalten. nocta-session startet die aktiven Einträge (`nocta-ctl autostart run`), wobei
OnlyShowIn/NotShowIn mit dem Namen „Nocta“ und TryExec gelten.

## D-082 · 2026-12-24 · angenommen · Konto: Name und Passwort über chfn und passwd
Einstellungen → System → Konto ändert den angezeigten Namen und das Passwort mit den
setuid-Programmen `chfn` und `passwd` statt mit AccountsService oder eigenem Schreiben von
/etc/shadow. So gelten Debians PAM-Regeln (aktuelles Passwort, Qualitätsprüfung) unverändert,
die Einstellungen laufen ohne Root, und es kommt kein weiterer Dienst ins System. Die Passwörter
gehen über stdin an PAM, nie als Argument. Damit Benutzer ihren Namen ändern dürfen, setzt
das Image `CHFN_RESTRICT frwh` (Debian: `rwh`). Die Meldungen von PAM werden auf Deutsch
übersetzt; Unbekanntes erscheint mit dem Originaltext.

## D-083 · 2026-12-24 · angenommen · Willkommen-Rundgang beim ersten Anmelden
Wie bei Mint, Ubuntu und Fedora zeigt Nocta beim ersten Anmelden einen kurzen Rundgang (Bildschirm,
Apps, Updates, Tastenkürzel). Er ist ein zweites Fenster von nocta-settings (`--welcome`), damit
er dieselben echten Einstellungen und Hilfsfunktionen nutzt statt eine weitere App. Gestartet
wird er über einen normalen XDG-Autostart-Eintrag (D-081) und das Skript nocta-welcome, das
nichts tut, sobald ~/.config/nocta/welcome-done existiert („Los geht’s“). Im Starter heißt er
„Erste Schritte“ und lässt sich jederzeit wieder öffnen. Die Live-Sitzung startet keinen
Autostart, dort bleibt der Installer vorn.

## D-084 · 2026-12-24 · angenommen · Animationen: Tempo, alles aus, einzelne Bereiche
**Kontext:** Der Nutzer will Animationen schneller stellen, insgesamt abschalten und einzelne
abschalten können (DESIGN.md nennt „Bewegung reduzieren“).
**Entscheidung:** Eine Datei `~/.config/nocta/motion` (`speed=0.5…3`, `all=on|off`,
`off=bereich,…`) für alles. Rust liest sie über `nocta_design::motion::prefs()` (höchstens
einmal pro Sekunde neu, nach Änderungsdatum); `scaled(bereich, ms)` liefert die Dauer, null
heißt ohne Bewegung. Der Compositor nutzt die Bereiche open, close, minimize, maximize,
switcher und shell (Layer-Einblendung), Shell-Clients setzen per `set_area("shell")` ihren Bereich,
die Insel "island". Qt-Apps bekommen über apps/shared/motion.h ein globales `NoctaMotion`
(Dateiüberwachung) und Theme.qml rechnet alle `duration*` mit `motionFactor`. Bereiche der Apps:
files, appcenter, apps. Bedienung unter Einstellungen → Animationen, gespeichert über
`nocta-ctl set motion_speed|motion_all|motion_area`.
**Folgen:** OSD, Nachtlicht-Überblendung, Bildschirm-Probe und Zeiger-Effekte folgen nur
NOCTA_ANIM_SLOW, nicht der Einstellung (KI-DESIGN-002).
## D-085 · 2026-12-24 · angenommen · Eigene Tastenkürzel und umbelegbare Nocta-Kürzel
Einstellungen → Tastenkürzel schreibt ~/.config/nocta/shortcuts.json, der Compositor liest sie
bei Änderung neu (höchstens alle 500 ms geprüft). Ein Kürzel ist eine Folge von Schritten
(Modifikatoren plus Taste, xkb-Name ohne Umschalt-Ebene), damit auch „Strg halten und g h g d
tippen“ geht, auch mit doppelten Tasten; zwischen zwei Schritten höchstens 2 s. Nur die letzte
Taste eines erkannten Kürzels wird der App vorenthalten. Die Tasten davor gehen weiter an
die App, weil das Zurückhalten jede Eingabe blockieren würde, die mit derselben Taste beginnt;
die Einstellungen weisen darauf hin. Aktionen: App öffnen (Desktop-ID über `nocta-ctl launch`),
Befehl (`sh -c`), Bildschirmfoto, Einstellung (`nocta-ctl set`), Nocta-Funktion. Die
Nocta-Kürzel (Starter, Terminal, Dateien, Schließen, …) lassen sich umbelegen oder abschalten.
Überschneidungen mit üblichen Programm-Kürzeln (Strg+Y = Wiederholen …) und Doppelbelegungen
zeigen einen Hinweis, verboten wird nichts. Super+Pfeile, Alt+Tab und Medientasten bleiben fest.
Neu ist Super+Eingabe für das Terminal.


## D-086 · 2026-12-24 · angenommen · Dunkles Farbschema für fremde Apps über das Desktop-Portal

**Kontext:** Nocta ist dunkel, aber Electron-Apps (Claude, Discord), libadwaita und Flatpaks
fragen das Portal `org.freedesktop.appearance color-scheme`. xdg-desktop-portal-gtk liest dafür
GSettings `org.gnome.desktop.interface color-scheme`, dessen Vorgabe „default“ = keine Vorliebe
ist. Claude startete deshalb auf dem echten PC hell.
**Entscheidung:** `90_nocta.gschema.override` setzt `prefer-dark`; dconf-gsettings-backend
speichert Änderungen. Einstellungen → Anzeige → Erscheinungsbild (Dunkel, Hell, Wie die App
will) über `nocta-ctl set color_scheme`. Nocta-eigene Apps bleiben dunkel.
**Nachweis:** Electron 45 unter Wayland mit xdg-desktop-portal 1.18 und der Nocta-Portalwahl:
`nativeTheme.shouldUseDarkColors` ist bei „default“ false, bei `prefer-dark` true und folgt dem
Umschalten live.
**Alternativen:** eigenes Settings-Portal (unnötig, portal-gtk reicht); Startparameter je App
(`--force-dark-mode`, verworfen: wirkt nicht auf Flatpaks und muss pro App gepflegt werden).


## D-087 · 2026-12-24 · angenommen · App-Center zeigt Debian-Pakete mit AppStream-Namen und -Symbolen

**Kontext:** Unter „Empfohlen“ und in der Suche standen nackte Paketnamen („obs-studio“),
Anfangsbuchstaben statt Logos und Versionsnummern mit „debian-stable-main“.
**Entscheidung:** Das App-Center liest die DEP-11-Daten, die apt mit dem Paket appstream lädt
(/var/lib/swcatalog/yaml, Symbole unter …/icons, 64/128 px über
/etc/apt/apt.conf.d/51nocta-appstream-icons), eigener kleiner Leser in apps/store/appstream.h im
Hintergrund (~1 s). Name und Beschreibung deutsch, wo vorhanden. Version und Quelle stehen nur
noch auf der Updates-Seite. Was unter „Beliebt“ steht, taucht unter „Empfohlen“ nicht doppelt auf.
**Alternativen:** libappstream-qt (zusätzliche Bibliothek, für drei Felder unnötig);
`appstreamcli` je Paket aufrufen (zu langsam für Suchergebnisse).

## D-090 · 2026-12-24 · angenommen · Die Insel ist eine eigene Fläche über der Leiste
**Kontext:** Der Auftraggeber will oben Medien, Timer, Rechner, Wetter und Termine wie bei einer
„Dynamic Island“, mit aufwendigen Animationen und frei wählbar.
**Entscheidung:** Die Insel ist ein Baustein der Leiste (`island`), gezeichnet wird sie aber auf
einer eigenen Layer-Fläche (`nocta-island`) im selben Prozess. So ragt sie weit unter die Leiste,
ohne dass diese größer wird. Der Umriss ist ein Abstandsfeld mit weicher Vereinigung: Pillen
schnüren sich wie Tropfen ab und fließen wieder zusammen. Breite, Höhe und Deckkraft laufen über
Federn, Inhalte werden mit Unschärfe überblendet. Zugeklappt zeigt sie die Schnellansicht (ab Werk
Medien, Timer, Pomodoro), jede laufende Sache mit eigener Pille; ein Klick klappt die passende
Seite auf, alle anderen stehen als Reiter darunter. Was in der Schnellansicht liegt, welche Reiter
es gibt und ob sich der Kreis der Timer füllt oder leert, steht nur in den Einstellungen.
**Medien:** Steuerung und Cover über MPRIS, damit Spotify, Browser (YouTube) und jeder andere Player
ohne Sonderweg gehen. Lautstärke ist die der App in PipeWire, sonst die des Players. Die Balken
zeigen den echten Pegel (`pw-record` am Ausgang), nichts Erfundenes; sie laufen nur, solange etwas
spielt.
**Alternativen:** Leiste höher machen und den Rest durchsichtig lassen (verworfen: verdeckt Klicks,
unnötig große Bilder); Qt/QML (verworfen: D-015, zweiter Prozess in der Leiste).
**Folgen:** Bewegung folgt Einstellungen → Animationen (Bereich „island“). Bedienbar auch mit
`nocta-ctl island …`.

## D-091 · 2026-12-24 · angenommen · Desktop-Widgets als eigene Glasflächen
**Entscheidung:** `nocta-widgets` legt je Widget eine Layer-Fläche auf die Ebene „Bottom“: über dem
Hintergrund, unter allen Fenstern, mit dem Glas des Compositors. Ziehen rastet auf 8 px ein,
Rechtsklick entfernt oder fügt hinzu. Damit der Rechtsklick auf den leeren Schreibtisch ankommt,
liegt eine unsichtbare Fläche `nocta-desktop` ganz unten; der Compositor zeichnet sie nicht.
Widgets und Insel teilen sich Seiten und Zustand (Timer liegen in einer gemeinsamen Datei), deshalb
zeigt beides immer dasselbe. Anordnung: `~/.config/nocta/widgets`, Notizen als Textdateien unter
`~/.local/share/nocta/notes`.
**Alternativen:** Ein großes durchsichtiges Fenster (verworfen: Glas und Klicks für jede Lücke
einzeln ausschneiden, bei jeder Änderung den ganzen Bildschirm neu zeichnen).

## D-092 · 2026-12-24 · angenommen · Wetter über Open-Meteo, Google Kalender über iCal
**Wetter:** [Open-Meteo](https://open-meteo.com/en/docs) braucht weder Konto noch Schlüssel. Der Ort
wird eingetippt, Nocta ermittelt keinen Standort. Ohne Ort wird nichts abgefragt.
**Kalender:** Gelesen wird die „Geheime Adresse im iCal-Format“ aus den Google-Einstellungen. Das
geht ohne eigene Google-App und ohne Anmeldung in Nocta und mit jedem anderen Kalender, der iCal
anbietet. Wer die Adresse kennt, kann den Kalender lesen, deshalb liegt sie im Schlüsselbund
(`secret-tool`), kommt über stdin und steht in keinem Protokoll. Ein Klick auf den Lauftext öffnet
Google Kalender im Browser oder als eigenes Fenster (wählbar).
**Alternativen:** Google-Calendar-API mit OAuth (verworfen: verlangt eine von Google geprüfte App und
einen geheimen Schlüssel im offenen Quelltext).
**Folgen:** Nur lesen, Termine erscheinen nach dem nächsten Abruf (alle 10 Minuten); wie schnell
Google Änderungen in die iCal-Datei schreibt, bestimmt Google.

## D-220 · 2026-12-29 · angenommen · GPU-Auslastung in der Leiste, ohne die Karte zu wecken
**Kontext:** Neben CPU und RAM fehlte die Grafikkarte. Das Messen darf sie im Leerlauf nicht wach halten und nichts bremsen.
**Entscheidung:** `nocta-shell::gpu` misst alle 2 s in einem eigenen Faden, nur solange der Baustein belegt ist. NVIDIA über
[NVML](https://docs.nvidia.com/deploy/nvml-api/), zur Laufzeit geladen; AMD über `gpu_busy_percent`; Intel über die Rechenzeit
in [fdinfo](https://docs.kernel.org/gpu/drm-usage-stats.html). Schläft die Karte laut `power/runtime_status`, zählt sie als 0 %,
ohne angefasst zu werden. Darf eine NVIDIA-Karte schlafen und tut sie nichts, wird NVML geschlossen und 30 s nicht gefragt.
Bei mehreren Karten zählt die stärkste (NVIDIA, dann AMD nach Speicher, dann Intel).
**Alternativen:** `nvidia-smi` aufrufen (verworfen: jedes Mal ein neues Programm samt Treiberstart); bei Intel die Zähler des
Kernels über perf (verworfen: braucht Sonderrechte) oder die RC6-Zeit (verworfen: zeigt „wach“, nicht „ausgelastet“).

## D-215 · 2026-12-29 · angenommen · Leiste direkt bearbeiten, Bausteine beliebig oft
**Kontext:** Die Leiste ließ sich nur über Menüs und die Einstellungen belegen, jeder Baustein nur einmal. Gewünscht: direkt
greifen und ziehen, und auf Wunsch „die ganze Bar voller Datum“.
**Entscheidung:** Rechtsklick → „Leiste anpassen“ macht die Bausteine wie im Dock greifbar, je mit einem ×; darunter liegt der
Vorrat (`nocta-panel-edit`), der sich nach jedem Herausziehen wieder füllt. Bausteine haben keine Kennung mehr, sondern eine
Stelle (Bereich und Nummer); nur die Insel bleibt einmalig, weil sie auf einer eigenen Fläche lebt. Beim Bearbeiten zeigt auch
ein Baustein ohne Inhalt seinen Namen. Wird es eng, geben Fenstertitel und Lauftext nach; im Bearbeitungsmodus nimmt eine
volle Leiste nichts mehr an, außerhalb fallen die innersten Bausteine des vollsten Bereichs weg, statt sich zu überdecken.
**Alternativen:** Die Insel mehrfach (verworfen: zwei Flächen, eine Tastatur, ein Ton); Bausteine verkleinern, bis alles
passt (verworfen: unlesbar).

## D-216 · 2026-12-29 · angenommen · Akkus am Logi-Bolt-Empfänger selbst abfragen
**Kontext:** Eine MX Master 4 am Bolt-Empfänger fehlte bei den Akkus: Der Kerneltreiber `hid-logitech-dj` kennt den Empfänger
nicht, also weiß auch UPower nichts von ihr. Solaar zeigt den Stand, weil es selbst mit dem Empfänger spricht.
**Entscheidung:** `nocta-shell::bolt` fragt über `/dev/hidraw*` mit HID++ 2.0 (`UNIFIED_BATTERY`, sonst `BATTERY_STATUS`)
alle 2 Minuten, nur solange der Baustein belegt ist. Eigene Absenderkennung, damit sich Antworten nicht mit Solaar mischen;
es wird nur gelesen. Ein schlafendes Gerät behält den letzten Stand. Was UPower schon kennt, erscheint nicht doppelt.
Solaar bleibt für Tasten und Gesten nötig; sein Symbol lässt sich im Rechtsklick-Menü ausblenden, ohne es zu beenden.
**Alternativen:** Ausgabe von `solaar show` lesen (verworfen: langsam, stört das laufende Solaar); auf den Kernel warten
(verworfen: Zeitpunkt offen).

## D-093 · 2026-12-24 · angenommen · X11-Fenster: Nocta-Rahmen, wenn sie keinen eigenen haben
**Kontext:** Electron-Apps über Xwayland (Claude im VM-Lauf) wünschen Fensterdekoration vom
Fenstermanager, bekamen aber keine: kein Schließen-Knopf, keine Titelleiste, und neue Fenster
lagen bildschirmhoch unter Leiste und Dock.
**Entscheidung:** X11-Fenster ohne eigene Titelleiste (Motif-Hinweis, normale Fenster, Dialoge,
Werkzeugfenster) bekommen denselben Rahmen wie Wayland-Fenster (`decorations::has_frame`).
Programme mit eigener Titelleiste (GTK-CSD, Motif-Dekoration 0) bleiben ohne. Neue X11-Fenster
werden im nutzbaren Bereich unter Leiste, über Dock und mit Platz für die Titelleiste
platziert; Maximieren ebenso. Super + linke Maustaste verschiebt jedes Fenster.
**Folgen:** Der App-Test in der VM startet Apps jetzt wie die Sitzung mit Wayland und Xwayland
(vorher nur Xwayland, daher die X11-Bilder).

## D-094 · 2026-12-24 · angenommen · Apps mit eigener Titelleiste: kein zweiter Rahmen, aber Nocta-Form
**Kontext:** Bildprüfung des VM-Laufs: Obsidian und ArtCraft zeigten ihre eigenen Fensterknöpfe
und darüber Noctas Rahmen (doppelt); ChatGPT und Steam hatten keinen Rahmen, eckige Ecken und
klebten an Leiste, Dock und Rand.
**Entscheidung:** Wer seine Titelleiste selbst zeichnet (Wayland: xdg-decoration „clientseitig“,
X11: Motif-Dekoration 0), bekommt keinen Nocta-Rahmen, aber Nocta-Schatten, runde Ecken
(Ecken-Flicken mit der Szene dahinter, wie die unteren Ecken gerahmter Fenster) und beim
Platzieren denselben Abstand zu Leiste, Dock und Rand wie eingerastete Fenster. Alle anderen
Fenster behalten den Nocta-Rahmen (Qt, GTK, Firefox, Electron mit Systemrahmen).
**Folgen:** Kein doppelter Knopfsatz mehr; schließen und verschieben über die Knöpfe der App,
Super+Q und Super+Ziehen. Die Ecken-Flicken überdecken auch die schwarzen Ecken von
GTK4-Dialogen über X11 (KI-COMP-017).

## D-095 · 2026-12-24 · angenommen · /etc-Dateien von Nocta kommen über das Paket-Update
**Kontext:** Das Paket nocta-desktop lieferte nur /usr aus. Änderungen an Nocta-Dateien unter /etc
(Standard-Apps, Autostart, Paketquelle, polkit, Dienste) erreichten installierte Systeme nie.
Echte dpkg-conffiles gehen nicht: die Dateien liegen auf ISO-Systemen schon da, ohne dass dpkg sie
kennt, und der Installer ändert manche (greetd).
**Entscheidung:** Das Paket bringt die /etc-Dateien aus system/overlay unter /usr/share/nocta/etc mit,
dazu die Prüfsummen aller je ausgelieferten Fassungen aus der Git-Geschichte
(/usr/share/nocta/etc-known.sha256; die CI klont dafür vollständig). `/usr/lib/nocta/etc-sync` im
postinst ersetzt eine Datei nur, wenn sie einer früheren Nocta-Fassung gleicht. Selbst geänderte
Dateien bleiben, die neue Fassung liegt als `.nocta-neu` daneben. Fehlende Dateien werden angelegt,
außer sie wurden nach dem Anlegen gelöscht (/var/lib/nocta/etc-sync.list). Bei geänderten
initramfs-Teilen läuft update-initramfs.
**Folgen:** Nocta-Vorgaben unter /etc wandern mit jedem Update mit, ohne eigene Änderungen zu
überschreiben. Nicht abgedeckt: Änderungen, die image/customize.sh per Befehl macht (Dienste
aktivieren, Zeilen anhängen); die brauchen weiter einen Schritt im postinst. Neue systemd-Dienste
werden angelegt, aber nicht eingeschaltet.

## D-096 · 2026-12-24 · angenommen · Schlüsselbund auch bei automatischer Anmeldung und für Electron-Apps
**Kontext:** Auf dem PC des Nutzers meldete Claude Desktop „no system keyring“: Anmeldung und
Geheimnisse würden nicht gespeichert bzw. nicht verschlüsselt. gnome-keyring war installiert
(D-058). Zwei Ursachen: Chromium/Electron wählt den Passwortspeicher nach der Desktop-Umgebung und
nimmt bei unbekanntem XDG_CURRENT_DESKTOP („Nocta“) den Klartext-Speicher (base/nix/xdg_util.cc,
Rückfall über DESKTOP_SESSION und GNOME_DESKTOP_SESSION_ID). Und bei automatischer Anmeldung gibt
es kein Passwort für pam_gnome_keyring, der Schlüsselbund fehlt oder bleibt gesperrt (im Test kam
jedes Mal die Passwortabfrage von gcr-prompter).
**Entscheidung:** nocta-session setzt `GNOME_DESKTOP_SESSION_ID=this-is-deprecated` (nur Chromium
und xdg-utils lesen das noch; XDG_CURRENT_DESKTOP bleibt „Nocta“, Qt, GTK und Portale verhalten
sich nicht als GNOME). `/usr/lib/nocta/keyring-setup` legt bei automatischer Anmeldung den
Schlüsselbund „login“ mit leerem Passwort an, wenn es noch keinen gibt (gnome-keyring öffnet ihn
dann ohne Nachfrage, gespeichert unverschlüsselt im eigenen Benutzerordner, wie bei GNOME mit
automatischer Anmeldung), und startet den Secret Service. Bei Anmeldung mit Passwort macht das
weiter PAM, mit dem Anmeldepasswort.
**Folgen:** Claude, Obsidian, VS Code und die Kalender-Adresse der Insel (secret-tool) speichern im
Schlüsselbund. Kommt mit dem Paket-Update; die schon laufende Sitzung braucht eine Neuanmeldung.
Wer verschlüsselt speichern will: automatische Anmeldung aus und mit Passwort anmelden.
Nachtrag: `gnome-keyring-daemon --unlock` mit leerer Eingabe legt keinen Schlüsselbund an (im
VM-Lauf fehlte `keyringauto=ok`, lokal nachgestellt). keyring-setup schreibt deshalb selbst einen
leeren Schlüsselbund im Klartextformat (Rechte 600), wie GNOME es bei leerem Passwort tut; er
öffnet sich in jeder Sitzung ohne Nachfrage.

## D-097 · 2026-12-24 · angenommen · Suche in den Einstellungen und im Starter
**Kontext:** Der Nutzer konnte in den Einstellungen nicht suchen. Neue Seiten kommen laufend aus
mehreren Threads dazu; eine handgepflegte Liste aller Zeilen würde schnell veralten.
**Entscheidung:** Suchfeld oben in der Seitenleiste (Strg+F). Der Suchindex entsteht beim Tippen
aus dem Inhalt selbst: jede NRow (Titel, Untertitel) und jede NGroup-Überschrift unter einem
obersten Block mit `objectName` = Seitenname, dazu alle nocta-sysconf-Einstellungen (Gruppe →
Seite) und die Alltagswörter aus `/usr/share/nocta/settings-search.json` („blaulicht“ →
Nachtlicht, „kopfhörer“ → Bluetooth). Treffer öffnen die Seite, scrollen zur Zeile und lassen sie
kurz aufleuchten. Der Starter (Super) liest dieselbe Datei und zeigt ab zwei Buchstaben auch
Einstellungen; sie öffnen `nocta-settings --page SEITE --find TITEL`.
**Folgen:** Neue Seite auffindbar machen: `objectName: "Seitenname"` auf ihren obersten Block in
Main.qml; Alltagswörter optional in settings-search.json.

## D-098 · 2026-12-24 · angenommen · Einrasten erst nach Halten, größere Greifzonen, Alt+Tab ohne Umstapeln
**Kontext:** Rückmeldungen vom echten PC: Die Layout-Auswahl erschien schon 56 px unter der
Leiste, Fenster ließen sich kaum in der Größe ändern (7 px Greifrand), Alt+Tab holte jedes
durchblätterte Fenster nach vorn.
**Entscheidung:** Oben gegen den Bildschirmrand ziehen zeigt sofort Maximieren (bleibt die
Vorgabe beim Loslassen); erst nach `motion.hold` (400 ms) Halten kommt die Layout-Auswahl.
Seitenränder rasten wie bisher nur direkt am Rand ein. Greifrand außen 12 px, Ecken greifen
entlang der Kanten auf Radius + Rand und innen im runden Eckstück; mitten an den Kanten bleibt das
Fensterinnere frei (Bildlaufleisten). Super + rechte Maustaste ändert die Größe an der
nächstgelegenen Ecke. Alt+Tab ändert beim Blättern die Stapelreihenfolge nicht; nur die Auswahl
kommt beim Loslassen nach vorn. Strg+Umschalt+Esc öffnet die Aufgabenverwaltung (umbelegbar).
Nachtrag: Ein Klick auf die Titelleiste ändert Größe und Lage nicht mehr; maximierte und
eingerastete Fenster lösen sich erst, wenn der Zeiger `spacing.sm` weit gezogen wurde (vorher
stellte schon der Klick sie zurück, oft auf 0×0 – das wirkte wie Minimieren). Doppelklick auf die
Titelleiste maximiert bzw. stellt wieder her (`motion.double-click`). Ohne brauchbare alte Größe
kommt ein maximiertes Fenster auf zwei Drittel der Fläche zurück.

## D-110 · 2026-12-24 · angenommen · Eigener grafischer Boot-Manager vor systemd-boot
**Kontext:** Neben Windows zeigte Nocta beim Einschalten das Textmenü von systemd-boot. Der
Auftraggeber wünscht ein schönes, einstellbares Menü: Standard-System nach Ablauf, Länge des
Countdowns, wahlweise gar kein Timer.
**Entscheidung:** `nocta-boot` ist ein eigenes UEFI-Programm in Rust (crates/nocta-boot), das vor
systemd-boot läuft. Nocta startet es weiterhin über systemd-boot, Windows und andere Systeme direkt.
rEFInd oder GRUB mit Thema schieden aus: beide ersetzen den bewährten Startweg und sehen nicht wie
Nocta aus. systemd-boot, loader.conf und der alte UEFI-Eintrag bleiben unverändert dahinter.
- *Notausgänge:* Kommt das Programm nicht bis zum ersten Bild, stürzt es ab oder fehlt die
  Grafikausgabe, übernimmt systemd-boot. Taste M zeigt dessen Menü jederzeit.
- *Einstellungen* stehen in der EFI-Variablen `NoctaBootConfig`, weil das Menü keine
  Nocta-Partition lesen kann (Btrfs) und die ESP Windows gehören darf. Gesetzt über nocta-sysconf
  (`boot.*`), Seite „Boot-Manager“ in den Einstellungen.
- *BitLocker:* Ist die Windows-Partition verschlüsselt und ein TPM da, startet Windows über
  `BootNext` und einen Neustart. Ein direkter Start würde nach dem Wiederherstellungsschlüssel fragen.
- *Verteilung:* `/usr/lib/nocta/boot-menu` (postinst und nocta-boot-menu.service) kopiert das Programm
  auf die ESP, von der gestartet wurde, und trägt es direkt vor dem bisherigen Eintrag ins UEFI ein.
  Eine im BIOS geänderte Reihenfolge bleibt.
- *Andere Systeme (ergänzt 2026-12-24):* Bootloader gelöschter Systeme bleiben auf der ESP liegen. Sucht
  ein GRUB (grub.cfg daneben oder eingebaut in grubx64.efi) ein Dateisystem, das es nicht mehr gibt,
  erscheint er nicht. Gibt es LUKS, LVM oder RAID, wird im Zweifel angezeigt. Von Hand ausblenden:
  `boot.hidden`; Nocta und das Windows der eigenen Platte lassen sich nicht ausblenden. Gelöscht wird nichts.
**Folgen:** Braucht wie bisher ausgeschaltetes Secure Boot (nichts ist signiert). ISO und Live-Stick
behalten das Menü von systemd-boot.

## D-099 — Nur das oberste Fenster an einer Stelle zählt; Neu-Setzen der Lage ändert den Stapel nicht

**Kontext:** Ein Klick auf eine Stelle, hinter der die Titelleiste eines verdeckten Fensters lag,
holte dieses Fenster nach vorn (Titelleisten wurden von oben nach unten geprüft, ohne den Inhalt
der Fenster davor). Außerdem legt smithays `map_element` ein Fenster immer ganz nach oben, auch mit
`activate = false`; jede neue Größe oder Lage (X11-ConfigureNotify von Electron-Apps wie Claude,
Maximieren, Vollbild, Einrasten, Bildschirmwechsel) schob es so über alle anderen.
**Entscheidung:** `Nocta::window_at` liefert das oberste Fenster unter dem Zeiger, Inhalt und
Nocta-Titelleiste zusammen gerechnet. Klick, Zeigerfokus, Zeigerform, Greifränder,
Titelleistenknöpfe und Super+Ziehen gehen nur noch über diese Funktion. Lageänderungen bereits
abgebildeter Fenster laufen über `Nocta::relocate`, das die Stapelreihenfolge erhält; nur Öffnen,
Wiederherstellen und Fokussieren holen ein Fenster nach vorn.

## D-100 · 2026-12-24 · angenommen · Keine Bildarbeit in Fenstergröße auf dem Prozessor, Glas nur bei Änderung in Reichweite
**Kontext:** Auf dem echten PC (RTX 5070 Ti, 3440×1440) stand das Bild beim Öffnen jedes Fensters
und bei Super etwa eine halbe Sekunde; Überfahren der Einstellungen ruckelte. Gemessen: Der
Fensterschatten wurde bei jeder Größen- und Fokusänderung in voller Größe auf dem Prozessor
weichgezeichnet (3420×1360: 1047 ms). Jede Zeichnung eines Fensters ließ das Glas von Leiste und
Dock neu rechnen, und jede Sekunde wurde je Fenster der ganze Bildschirm von der GPU zurückgelesen.
**Entscheidung:** Schatten werden einmal klein gerechnet und gestreckt (Ecken fest, Kanten und
Mitte gedehnt; bildgleich bis auf eine Rundungsstufe), der Bauch ist nur noch ein Streifen am
unteren Rand. Glas nimmt nur die Elemente in Reichweite seines Weichzeichners auf und rechnet nur
neu, wenn sich dort etwas ändert. Standbilder für selbst schließende Apps bleiben auf der GPU und
werden erst beim Schließen gelesen. Zeigerbewegung fordert selbst ein Bild an. Angeheftete Fenster
liegen in einer eigenen Höhenstufe des `Space` statt nachträglich umsortiert zu werden.
**Folgen:** Neue Effekte am Fenster dürfen im Bildpfad weder in Fenstergröße auf dem Prozessor
rechnen noch die GPU auslesen. Aussetzer stehen als „RUCKLER …“ im Sitzungsprotokoll und in
`nocta-ctl report` (Einstellungen → System → Diagnose).
Nachtrag: Mit zwei Bildschirmen teilten sich beide den Glas-Zwischenspeicher je Fenster und
verdrängten ihn bei jedem Bild gegenseitig (jede Mausbewegung rechnete das Glas aller Fenster neu).
Der Speicher ist jetzt nach Bildschirm getrennt, und Fenster werden nur auf Bildschirmen gezeichnet,
die sie berühren. Frame-Callbacks kommen nur noch vom Bildschirm mit dem größten Fensteranteil.

## D-103 · 2026-12-24 · angenommen · Bildschirmfoto als Standbild vom Tastendruck
**Kontext:** Wunsch des Auftraggebers: Beim Bildschirmfoto soll alles auf dem Monitor stehen und
genau das zeigen, was beim Drücken des Kürzels zu sehen war. Bisher lief alles weiter, und grim nahm
erst nach der Auswahl auf.
**Entscheidung:** Der Compositor nimmt beim Tastendruck alle Bildschirme auf, bevor er
`nocta-screenshot` startet (`freeze.rs`), zeigt diese Aufnahme 1:1 und legt nur die Auswahl von slurp
und den Zeiger darüber. wlr-screencopy liefert so lange dieselben Pixel. Beim Bereich läuft der
Bildschirm nach der Auswahl weiter, beim ganzen Bildschirm nach 0,3 s; die Aufnahme bleibt, bis das
Skript fertig ist. Klicks und Kürzel erreichen in der Zeit nur die Auswahl (außer Medientasten,
Sperren, VT-Wechsel, Abmelden). Der helle Schleier von slurp entfällt, der Rahmen ist im Akzent.
**Alternativen:** wayfreeze/hyprpicker als eigenes Programm (verworfen: startet erst nach dem
Tastendruck, das Bild wäre schon weiter); Apps wirklich anhalten (verworfen: Ton, Anrufe und
Downloads würden stocken).
**Folgen:** Apps laufen hinter dem Standbild weiter, auch ihr Ton. Eine laufende Bildschirmfreigabe
zeigt in der Zeit ebenfalls das Standbild. Der Zeiger ist weiter nicht auf dem Foto.

## D-101 · 2026-12-24 · angenommen · Touch, Drehung, Stift und Bildschirmtastatur für Umklapp-Laptops
**Kontext:** Nocta soll auf dem Framework Laptop 12 des Auftraggebers laufen: Touchscreen, um 360° umklappbar,
Stift. Bisher kannte der Compositor nur Maus, Touchpad und Tastatur.
**Entscheidung:**
- Finger (`touch.rs`): Programme, die `wl_touch` anfordern, bekommen echte Berührungen. Fensterrahmen, Shell
  und alle anderen Programme bekommen Mausereignisse: Tippen = Klick, lange drücken = Rechtsklick,
  senkrecht wischen in Shell-Listen und Terminal = Bildlauf, sonst Ziehen. Der Zeiger ist dabei aus.
- `wl_touch`, `text-input-v3` und `tablet-v2` gibt es erst, wenn ein passendes Gerät da ist. Auf Rechnern
  ohne Touchscreen ändert sich für Programme nichts.
- Drehung (`tablet.rs`): nur umgeklappt (Schalter `SW_TABLET_MODE`), Lage aus iio-sensor-proxy. Gespeichert wird
  immer die eingestellte Drehung. Aufgeklappt kehren Bild und Fenster zurück.
- Tastatur (`osk.rs`): zeichnet der Compositor selbst und tippt über denselben Weg wie eine echte Tastatur.
  Sie erscheint beim Antippen eines Textfelds; für Apps, die Textfelder nicht melden, gibt es einen Knopf.
- Stift (`pen.rs`): Druck und Neigung über `tablet-v2`, sonst wie eine Maus. Ist der Stift nah, zählt kein Finger.
- Framework 12: Lagesensor nur per Abfrage (udev-Regel 81), Umklapp-Schalter lädt nach dem Chipsatz-Treiber.
**Alternativen:** wvkbd/squeekboard als Tastatur (verworfen: erscheint nicht auf Sperrbildschirm und Anmeldung,
eigenes Aussehen); Smithays text-input (verworfen: verwirft Anfragen ohne laufende Eingabemethode).
**Folgen:** Zoomen mit zwei Fingern macht jede App selbst. Am echten Gerät noch nicht geprüft (KI-INPUT-003).

## D-104 · 2026-12-24 · angenommen · Dock je Bildschirm, Randstreifen statt eigener Zone
**Kontext:** Das Dock war eine Fläche auf dem ersten Bildschirm und blieb dort, auch wenn ein anderer
zum Hauptbildschirm wurde. Gewünscht: ein Dock nur dort, gespiegelt oder je Bildschirm eigen, dazu
Größe, Rand, Verstecken und Fenster neben, unter oder über dem Dock.
**Entscheidung:** Ein Prozess `nocta-dock` zeichnet beliebig viele Docks. Jedes besteht aus der
sichtbaren Fläche `nocta-dock` (ohne exklusive Zone, Ränder selbst berechnet) und einem unsichtbaren
Streifen `nocta-dock-edge` über die ganze Kante. Der Streifen hält den reservierten Platz und merkt,
wenn der Zeiger den Rand berührt; so gleitet das Dock, ohne dass Fenster springen. Die Leiste macht es
mit `nocta-panel-edge` genauso. Der Compositor zeichnet unter `nocta-*-edge` kein Glas. Den
Hauptbildschirm nennt die IPC-Antwort `windows` (`primary`). Aussehen und Verteilung stehen in
`~/.config/nocta/dock.json`, der Inhalt weiter in `~/.config/nocta/dock` (Desktop-ID,
`widget:NAME` oder `---` je Zeile), damit alte Docks unverändert bleiben.
**Folgen:** Ändert sich der freie Platz, passt der Compositor maximierte und eingerastete Fenster neu
ein. `dock_icons` nennt jetzt den Bildschirm; Minimieren zielt auf das Dock beim Fenster. Kein Dock
oben, dort sitzt die Leiste.

## D-130 · 2026-12-24 · angenommen · Hintergrundbild einstellbar, geladen außerhalb der Hauptschleife
**Kontext:** Der Hintergrund war fest eingebaut. Der Auftraggeber will ihn anpassen; das Glas liest
ihn, und Hänger der Hauptschleife (D-100) darf es dabei nicht wieder geben.
**Entscheidung:** `~/.config/nocta/wallpaper` nennt einen Hintergrund für alle Bildschirme und
Ausnahmen je Anschluss. `nocta-ctl wallpaper` liest eigene Bilder (JPG, PNG, WebP, EXIF-Drehung) ein
und legt sie als PNG mit höchstens 5120 px Kante unter `~/.local/share/nocta/wallpapers` ab, dazu eine
kleine Fassung für Vorschau und Sperrbildschirm. Der Compositor liest nur diese PNGs, in einem eigenen
Thread; das alte Bild steht, bis das neue fertig ist, dann Überblendung (Bereich „shell“). Beim Start
liegt zuerst eine kleine, hochgezogene Fassung. Glasshaus bleibt Vorgabe, fünf weitere Motive sind
gerechnet (`[wallpapers.*]` in den Tokens), keine Fotos, also keine Lizenzfragen. Hinter Glas werden
Stellen über 48 % Helligkeit weich auf höchstens 53 % gedämpft, damit helle Schrift auch vor einem
weißen Foto lesbar bleibt; der Standard-Hintergrund liegt darunter.
**Alternativen:** Bilder direkt im Compositor dekodieren (verworfen: ein Fehler im Bildleser würde die
Sitzung beenden); Originalpfad merken (verworfen: verschobene Datei oder USB-Stick weg = kein Bild).
**Folgen:** Der Anmeldebildschirm läuft als anderer Benutzer und zeigt weiter Glasshaus. Die Dämpfung
gilt auch für Glas vor hellen Fenstern.

## D-111 · 2026-12-24 · angenommen · Eigene Auswahlleiste fürs Bildschirmfoto (`nocta-shot`)
**Kontext:** Wunsch des Auftraggebers: Beim Bildschirmfoto wie in Windows oben wählen können, ob der
ganze Bildschirm, ein Fenster oder ein Ausschnitt aufgenommen wird. slurp kann nur Rechtecke ziehen.
**Entscheidung:** Super+Umschalt+S öffnet `nocta-shot` (nocta-shell) über dem Standbild aus D-103:
oben eine Leiste mit Ausschnitt (Vorgabe, sofort ziehen), Fenster, Ganzer Bildschirm und Freie Form;
bei mehreren Bildschirmen stattdessen „Ein Bildschirm“ und „Alle Bildschirme“. Die Fenster kommen als
Liste vom Tastendruck aus dem Compositor (`freeze_windows`). Das Foto macht weiter grim aus dem
Standbild, die Leiste kann deshalb nicht darauf sein. Liegt der Bereich auf einem Bildschirm, wird er
in Gerätepixeln zugeschnitten: grim rechnet bei 125 % oder 150 % sonst zwischen den Pixeln um. Ein
offenes App-Menü schließt der Compositor beim Einfrieren, sonst hielte es Zeiger und Tastatur fest;
auf dem Standbild und dem Foto bleibt es zu sehen.
Alles außer der Auswahl ist abgedunkelt (`overlay`), nur in der Anzeige. Das machen vier gestreckte
1×1-Flächen (Unterflächen mit wp_viewporter): Beim Ziehen ändern sich nur Lage und Größe, statt je
Bewegung Millionen Pixel neu zu rechnen und hochzuladen.
**Alternativen:** slurp mit vorgegebenen Rechtecken (verworfen: keine Leiste, keine freie Form);
Leiste im Compositor zeichnen (verworfen: mehr Code im Kernprozess ohne Gewinn).
**Folgen:** Ein Fenster kommt so aufs Foto, wie es zu sehen war, samt dem, was es verdeckt, und mit
Hintergrund in den runden Ecken. Bereiche über mehrere Bildschirme mit verschiedener Skalierung rechnet
weiter grim um. slurp bleibt als Ersatz, falls `nocta-shot` nicht startet, und für die Fensterauswahl
des Portals. Druck nimmt wie bisher sofort den Bildschirm unter dem Zeiger auf.

## D-105 · 2026-12-24 · angenommen · Claude bekommt trotz eigener Titelleiste den Nocta-Rahmen
**Kontext:** Claude Desktop zeichnet unter Linux eine eigene Titelleiste, bietet dort aber nur ein
Schließen-Kreuz. Mit D-094 fehlten deshalb Minimieren, Maximieren und Anheften, die Ecken wirkten
auf dem echten PC eckig (Meldung des Nutzers, auch im VM-Bild sichtbar).
**Entscheidung:** Eine kurze Liste (`decorations::incomplete_own_controls`, derzeit Claude) bekommt
den Nocta-Rahmen, auch wenn die App „clientseitig“ wünscht (Wayland: Antwort „serverseitig“;
X11: Motif-Dekoration wird übergangen). Apps mit vollständigem eigenem Knopfsatz (Obsidian,
ArtCraft, ChatGPT) bleiben bei D-094.
**Folgen:** Claude hat Nocta-Kopfzeile mit allen Knöpfen und runde Ecken; sein eigenes Kreuz in der
App-Leiste bleibt zusätzlich sichtbar (zeichnet die App selbst).

## D-112 · 2026-12-24 · angenommen · Bildschirme umschalten mit Super+P
**Kontext:** Super+P tat nichts. Erwartet wird die Auswahl wie unter Windows: nur Hauptbildschirm,
duplizieren, erweitern, nur zweiter Bildschirm. Ein falscher Griff darf niemanden vor einem
schwarzen Bild sitzen lassen.
**Entscheidung:** `projection.rs` hält den Modus und gibt jedem Anschluss eine Rolle (an, dupliziert,
aus); beide Backends gleichen ihre Bildschirme damit ab. Aus heißt für Apps abgesteckt. Ein
duplizierter Bildschirm ist für Apps unsichtbar und zeigt die Szene des Hauptbildschirms eingepasst
(`mirror.rs`), jeder mit eigener Auflösung und eigenem Takt. Rückweg: Kommt beim zweiten Bildschirm
binnen 5 s kein Bild an, wird er abgezogen oder beantwortet beim ersten Mal niemand „Siehst du dieses
Bild?“ (15 s), geht es von selbst zurück. „Nur zweiter Bildschirm“ wird nie gespeichert, von dort ist
der nächste Schritt immer „Nur Hauptbildschirm“. Beim Zurück auf Erweitern liegen Anordnung und
Fenster wieder wie vorher.
**Alternativen:** Klonen über einen gemeinsamen CRTC (verworfen: verlangt gleiche Modi, Treiber
können es unterschiedlich); eigenes Shell-Programm für die Karte (verworfen: müsste gerade dann
laufen, wenn Bildschirme verschwinden).
**Folgen:** Zu einem zurückgezogenen `wl_output` darf nichts mehr gemeldet werden, sonst stürzt
Qt 6.4 ab: `leave` geht vorher raus, duplizierte Bildschirme bekommen einen neuen `Output`, und ein
Ausgang bleibt den Apps mindestens 1 s erhalten. Das galt ebenso beim Abstecken.

## D-106 · 2026-12-24 · ersetzt durch D-198 · Bild-in-Bild: Vorgabe je App, Musik-Player und Spiele aus
**Kontext:** Spotify bekam beim Minimieren ein Bild-in-Bild: Seine Animationen liefern mehr als
15 Bilder je Sekunde (D-056 zählt nur die Bildrate). Vorschlag, Videos am Herunterladen zu
erkennen: geht nicht, die Verbindungen sind verschlüsselt, und Spotify lädt auch kurze Videos.
Ton aus derselben App hilft ebenfalls nicht, Musik-Player spielen ja Ton.
**Entscheidung:** Zur Bildrate kommt eine Vorgabe je App: kein Bild-in-Bild für Musik-Player
(Liste bekannter Player sowie Desktop-Kategorie Audio oder Music ohne Video) und Spiele (Kategorie
Game). Browser und Videoplayer bleiben an. Jede App, die einmal eins bekommen hätte, landet mit
ihrer Vorgabe in `~/.config/nocta/pip-apps` und ist unter Einstellungen → Eingabe & Geräte →
Videos einzeln schaltbar (`nocta-ctl set pip_app ID on|off`).
**Folgen:** KI-COMP-015 (Animationen in anderen Apps) wird kleiner; einmal falsch erkannt, schaltet
man die App in den Einstellungen ab.

## D-119 · 2026-12-24 · angenommen · Dock direkt am Dock bearbeiten
**Kontext:** Reihenfolge, Widgets und Lage ließen sich nur in den Einstellungen ändern. Gewünscht: im
Dock ziehen, Platzhalter zwischen den Gruppen und ein Bearbeitungsmodus per Rechtsklick.
**Entscheidung:** `nocta-dock` macht alles selbst. Beim Ziehen rechnet es für jede mögliche Stelle das
fertige Dock aus und nimmt die, an der die Kachel dem Zeiger am nächsten liegt; so springt nichts hin
und her, auch bei verschieden breiten Kacheln. Platzhalter sind Zeilen im Dock-Inhalt: `gap` (halbe
Symbolbreite) und `gap:flex` (teilt sich den freien Platz des gestreckten Docks; bei genau zweien steht
die Mitte genau mittig). Laufende, nicht angeheftete Apps stehen vor dem Platzhalter hinter der letzten
App. Die Tafel (`nocta-dock-edit`) schreibt dieselben Dateien wie die Einstellungen, jede Änderung
gilt sofort.
**Alternativen:** Entwurf mit Übernehmen/Verwerfen (verworfen: man sieht das Ergebnis ohnehin am echten
Dock); Tafel in Qt (verworfen: Ziehen aus der Tafel ins Dock geht nur, wenn beide zum selben Programm
gehören).
**Folgen:** Die Tafel darf nicht `nocta-…-menu` heißen, sonst schließt sie der Compositor beim Klick ins
Dock. Ein dehnbarer Platzhalter schaltet „Strecken“ ein, weil er sonst nichts zu füllen hätte.

## D-131 · 2026-12-24 · angenommen · Startmenü auf Super, Ort einstellbar
**Kontext:** Super antippen öffnete nur ein Suchfeld. Erwartet wird ein Startmenü wie unter Windows, dessen Ort man
selbst wählt.
**Entscheidung:** `nocta-launcher` zeigt ohne Argument das Startmenü (`start.rs`, `menu.rs`) und löst die reine Suche ab;
Programmname und Layer-Name bleiben. Ort (`dock`, `left`, `right`, `center`) und angeheftete Apps stehen in
`~/.config/nocta/start.json`. Ohne Datei sind die Dock-Apps und gängige Programme angeheftet. Den Platz errechnet das
Menü beim Öffnen aus Bildschirm, Leiste und Dock; Vorgabe ist „am Dock“, also darüber oder bei seitlichem Dock daneben.
Das Programm startet bei jedem Öffnen neu (headless rund 50 ms). Damit sofort Lostippen klappt, hält der Compositor
Tasten zurück, bis das Menü die Tastatur hat (höchstens 1,5 s), und liefert sie dann in Reihenfolge nach.
**Alternativen:** Menü dauerhaft im Hintergrund (verworfen: belegt Speicher für nichts, der Start ist schnell genug);
im Compositor zeichnen (verworfen: Symbole und Suche gehören in die Shell).
**Folgen:** Super zählt nur allein angetippt; mit Strg, Alt, Umschalt, Mausklick oder Mausrad dazwischen passiert nichts.

## D-132 · 2026-12-24 · angenommen · Zoom je Bildschirm, auch unter 100 %
**Kontext:** Ein Skalierungswert galt für alle Bildschirme (D-025). Auf dem zweiten waren Dock und
Leiste zu groß; gewünscht ist ein Zoom je Bildschirm wie unter Windows.
**Entscheidung:** `scale` gehört zur `output`-Zeile in `~/.config/nocta/display`; die alte Zeile
`scale=N` bleibt Vorgabe für Bildschirme ohne eigenen Wert. Erlaubt sind 50 bis 300 %. Der Zoom gilt
sofort und ohne Probe, denn ein Wert, bei dem das Bild wegbleibt, ist nicht möglich. Weil sich dabei die
logische Größe ändert, legt der Compositor die Bildschirme neu aneinander (`outputs::rearrange`): Nachbarn
bleiben Nachbarn, bündig bleibt bündig. Dasselbe hilft, wenn eine gespeicherte Anordnung nicht mehr
passt. Fenster bekommen über wp_fractional_scale_v1 den Wert ihres Bildschirms, auch beim Umziehen.
**Alternativen:** Nur Dock und Leiste je Bildschirm verkleinern (verworfen: Fenster und Text blieben groß);
Zoom als Teil von „Übernehmen“ mit 15 s Probe (verworfen: man probiert mehrere Werte durch).
**Folgen:** Unter 100 % zeichnen Apps und Shell in 100 % und werden verkleinert. Die Shell bleibt bei
ganzzahligen Puffern.

## D-133 · 2026-12-24 · angenommen · Rechner rechnet ganze Zahlen genau (num-bigint)
**Kontext:** Der Auftraggeber will Hochzahlen wie 2¹²⁸. Gleitkommazahlen haben nur rund 16 richtige
Stellen, das Ergebnis hat 39.
**Entscheidung:** Solange beide Seiten ganz sind, rechnet `nocta-shell::calc` mit
[num-bigint](https://docs.rs/num-bigint) (MIT/Apache-2.0, reines Rust), auch bei Wurzeln aus
Quadratzahlen, glatten Divisionen und Fakultäten. Grenze sind 1023 Bit (gut 300 Stellen), damit eine
Eingabe wie 9^999999999 die Leiste nicht anhält. Passt ein Ergebnis nicht in die Anzeige, steht
dort „≈“ mit gerundetem Wert; kopiert werden alle Stellen.
**Alternativen:** eigene Langzahlen (verworfen: unnötiger Eigenbau); überall wissenschaftliche
Schreibweise (verworfen: Stellen gehen verloren).

## D-134 · 2026-12-24 · angenommen · Eigenes Portal für die Bildschirmfreigabe (nocta-portal)
**Kontext:** Beim Auftraggeber ließ sich in Discord nichts teilen. Nachgestellt: xdg-desktop-portal-wlr
0.7.1 verlangt vom Compositor ein dmabuf-Format, Nocta bietet nur Shared Memory, also brach jede
Freigabe beim Start ab. Einzelne Fenster kann es ohnehin nicht.
**Entscheidung:** `nocta-portal` (Rust, zbus, pipewire-rs) beantwortet ScreenCast selbst und zeigt ein
Auswahlfenster mit Vorschaubildern für Bildschirme und Fenster. Der Compositor bietet dafür
ext-image-copy-capture-v1, ext-image-capture-source-v1 und ext-foreign-toplevel-list-v1 an
(`capture.rs`); Fenster werden für sich gezeichnet, also auch verdeckt oder minimiert, bei gesperrtem
Bildschirm ruht die Aufnahme. Die Bildpuffer legt nocta-portal selbst als memfd an, weil Chromium
andere stillschweigend verwirft. Gefragt wird immer; nur solange die App läuft, darf sie ihre Wahl
wiederverwenden, denn Chromium öffnet für Vorschau und Übertragung zwei Sitzungen. Bildschirmfotos
über das Portal bleiben bei xdg-desktop-portal-wlr.
**Alternativen:** dmabuf in wlr-screencopy nachrüsten (verworfen: Fenster blieben unmöglich);
neueres xdg-desktop-portal-wlr (verworfen: nicht in Debian 13, eigene Auswahl fehlte trotzdem).
**Folgen:** Das Paket nocta-desktop hängt von pipewire, wireplumber und xdg-desktop-portal ab.
Grenzen in KI-CAST-001. Ersetzt D-043 für die Freigabe.

## D-135 · 2026-12-25 · angenommen · Öffnen- und Speichern-Dialoge anderer Apps über nocta-portal

**Kontext:** Claude (Electron), Firefox und Flatpaks fragen Dateien über das Desktop-Portal
(org.freedesktop.portal.FileChooser) an. Beantwortet hat das bisher xdg-desktop-portal-gtk mit
einem englischen GTK-Dialog ohne Nocta-Look.
**Entscheidung:** nocta-portal (D-134) bietet zusätzlich org.freedesktop.impl.portal.FileChooser
(OpenFile, SaveFile, SaveFiles; files.rs) und zeigt die Dateiauswahl von Dateien
(`nocta-files --pick JSON`, apps/files/pick.h und qml/Picker.qml): Orte, Pfad, Suche, Filter,
Mehrfachauswahl, Name beim Speichern, Rückfrage vor dem Ersetzen, deutsche Texte (englische
Standardtitel der Apps werden ersetzt). nocta-portals.conf leitet FileChooser an nocta.
**Nachweis:** Electron 45 unter Wayland mit xdg-desktop-portal 1.18: showOpenDialog öffnet den
Nocta-Dialog, zwei gewählte Bilder kommen als filePaths an; showSaveDialog liefert den Pfad.
**Grenzen:** Apps, die GTK direkt und ohne Portal nutzen (ältere GTK-3-Apps), zeigen weiterhin den
GTK-Dialog. Der Dialog ist ein eigenes Fenster, nicht an das App-Fenster gebunden (parent_window
wird noch nicht ausgewertet).

## D-136 · 2026-12-25 · angenommen · Eigener Zwischenablage-Verlauf mit Bildern (statt cliphist)
**Kontext:** Der Auftraggeber will Bilder im Verlauf ganz sehen; bisher stand dort nur „Bild oder Datei“.
Dazu verwirft cliphist in Debian 13 alles über 5 MB stillschweigend, also auch große Bildschirmfotos.
**Entscheidung:** `nocta-ctl clipboard watch` sammelt über `wl-paste --watch` selbst. Jeder Eintrag ist
eine Datei in ~/.cache/nocta/clipboard (nur für den Benutzer lesbar), Bilder unverändert, daneben eine
Vorschau für die Liste. Grenzen: 200 Einträge, 100 MB je Eintrag, 500 MB zusammen. Vorrang hat
text/uri-list vor Text vor Bild (Tabellen bieten Zellen auch als Bild an). Was ein Passwortmanager als
vertraulich markiert, wird nicht aufgehoben. Die Liste (clipview.rs) zeigt Bilder bis 144 × 64 (erst
572 × 240; der Auftraggeber will mehr Einträge auf einen Blick), Text bis zwei Zeilen, Dateien mit Namen; die Auswahl geht mit ihrem richtigen Typ an `wl-copy`. Die letzten
50 Einträge aus cliphist werden einmal übernommen. Läuft das Sammeln nicht, startet Super+V es.
**Alternativen:** cliphist behalten und nur dekodieren (verworfen: 5-MB-Grenze, jedes Öffnen packte
alle Bilder neu aus).
**Folgen:** Ersetzt D-053 für den Verlauf. Grenzen in KI-SHELL-005.

## D-137 · 2026-12-24 · angenommen · App-Bilder sofort zeichnen, Vollbild wie Wine/Proton es meldet
**Kontext:** The Last Caretaker (Proton) lief beim Auftraggeber mit rund 59 Bildern je Sekunde und
ruckelte, Leiste und Dock lagen über dem Spiel. Im Code gefunden: (1) Unter DRM löste ein neues App-Bild
kein Zeichnen aus, es wartete auf den 16-ms-Taktgeber oder einen laufenden VBlank. (2) smithay liest
`_NET_WM_STATE` nicht, wenn ein Programm es schon vor dem Abbilden setzt; so startet Wine Vollbild.
Nocta zwängte das Fenster dann in den Bereich zwischen Leiste und Dock, bei mehreren Bildschirmen auch
auf den falschen. (3) Eingaben, Frame-Callbacks und
freigegebene Puffer gingen nur alle 16 ms an die Apps. Jedes Spielbild ließ außerdem das Glas von Leiste und Dock neu rechnen.
**Entscheidung:** Ein Commit zeichnet den Bildschirm des Fensters gleich nach dem Bedienen der Clients
(`drm::kick_commit`), begrenzt durch den VBlank. Bilder ohne sichtbare Änderung bremst `pacing.rs`
(2 ms, Frame-Callbacks höchstens einmal je Bildwechsel). Nach jeder Runde der Ereignisschleife wird an
die Clients ausgeliefert. Die Lage normaler X11-Fenster bestimmt allein Nocta; verspätete
ConfigureNotify schoben ein frisches Vollbild kurz an den alten Platz zurück. Nocta liest `_NET_WM_STATE` beim Abbilden selbst
und behandelt randlose X11-Fenster in Bildschirmgröße als Vollbild, bis sie kleiner werden. Menüs,
Einblendungen, angeheftete Fenster und Fenster des Nachbarbildschirms beenden ein Vollbild nicht.
**Alternativen:** Taktgeber auf 4 ms verkürzen (verworfen: weckt die CPU dauernd und bleibt ungleichmäßig).
**Folgen:** KI-GAME-001.

## D-138 · 2026-12-25 · angenommen · Ziehen und Ablegen macht der Compositor selbst (dnd.rs, xdnd.rs)
**Kontext:** Beim Auftraggeber ließ sich keine Datei in die Claude-App ziehen, und Strg+C im Dateimanager
kam dort nicht an. Der Dateimanager konnte beides nicht; Smithay 0.7 bricht das Ziehen über X11-Fenstern
ab und zeichnet kein Zugbild.
**Entscheidung:** Nocta führt `wl_data_device.start_drag` selbst aus (`dnd.rs`) und spricht über eine eigene
X-Verbindung XDND in beide Richtungen (`xdnd.rs`); die Zwischenablage bleibt bei Smithay. Zieht ein
X-Programm, behält es seinen Zeiger, und ein unsichtbares X-Fenster nimmt seine Nachrichten über
Wayland-Flächen entgegen. Escape bricht jedes Ziehen einer Wayland-App ab, Umschalt/Strg wählt
Verschieben/Kopieren. Der Dateimanager bietet Dateien als text/uri-list an, dazu die Zusätze anderer
Dateimanager fürs Ausschneiden und das Dateiportal (`application/vnd.portal.filetransfer`), über das
Flatpak-Apps Dateien außerhalb ihrer Ordner lesen dürfen. Abgelegt wird auf demselben Laufwerk
verschoben, auf ein anderes kopiert, wie unter Windows.
**Alternativen:** Smithay aus git (verworfen: großer Umbau für eine Funktion); Smithay als gepatchte
Kopie im Repo (verworfen: Pflegeaufwand); Flatpak-Apps den ganzen persönlichen Ordner öffnen
(verworfen: unnötig weite Rechte).
**Folgen:** Grenzen in KI-DND-001.

## D-139 · 2026-12-25 · angenommen · Vollbild direkt auf den Bildschirm, Vorrang für den Compositor, billigeres Glas
**Kontext:** Der Auftraggeber fragte, was sich an der Leistung noch verbessern lässt. Sein Fehlerbericht
(RTX 5070 Ti, 3440×1440 mit 165 Hz) zeigte Glas-Berechnungen bis 357 ms und 71 verspätete
Mausbewegungen in 25 Minuten. Im Code gefunden: (1) App-Puffer trugen keinen Vermerk, von welcher Karte sie stammen;
Smithay gab deshalb nie ein Spiel direkt an den Bildschirm, jedes Bild wurde kopiert. (2) Unter einem
Vollbild entstanden Hintergrund, Widgets, alle Fenster und ihr Glas weiter, und die Apps dort zeichneten
im vollen Takt. (3) Der EGL-Kontext und der Hauptthread hatten normalen Rang, mussten also hinter dem
Spiel warten. (4) Jede Glas-Berechnung forderte rund elf Texturen neu an, und die Lichtkante war je
Fenster ein durchsichtiges Bild in voller Fenstergröße.
**Entscheidung:**
- Ein Vollbild, das den Bildschirm undurchsichtig füllt, ersetzt alles darunter (`render::covering`).
  Verdeckte Apps bekommen einmal je Sekunde einen Frame-Callback. Laufen darunter Animationen oder ein
  Schließen, wird ausnahmsweise alles gezeichnet.
- Dieses Vollbild darf die Hauptebene des Bildschirms übernehmen (Direct Scanout), in jedem Format, das
  sie lesen kann; das Spiel bekommt diese Formate empfohlen. Lehnt der Treiber ein Bild ab, ist es für
  die Sitzung aus. `NOCTA_SCANOUT=on|off` erzwingt es. Bei
  NVIDIA ist es vorerst aus: Auf RTX-50-Karten frieren Spiele sekundenlang ein, und mehrere Nutzer
  berichten von weniger Aussetzern ohne (open-gpu-kernel-modules #880, Ursache offen). Zusatzebenen (Overlay) bleiben ungenutzt; niri
  lässt sie ebenfalls aus, weil sie auf mancher Hardware Bilder kosten.
- EGL-Kontext mit hohem Rang, Hauptthread mit niedrigster Echtzeit-Stufe (`priority.rs`,
  `limits.d/60-nocta.conf`). Gestartete Programme erben beides nicht. Nicht bei virtueller Grafik.
- Glas-Texturen kommen aus einem Vorrat, die Lichtkante besteht aus vier Randstreifen.
- Mausbewegung mit ausgeblendetem Zeiger löst kein Bild mehr aus.
- System: `vm.max_map_count`, `vm.page-cluster`, `kernel.split_lock_mitigate`; NVIDIA-Shader-Cache 10 GB.
**Alternativen:** Tearing und GameMode (zurückgestellt), `cap_sys_nice` auf dem Programm (verworfen: Dann
ignorieren Treiber und Lader ihre Umgebungsvariablen), Shader-Cache ohne Obergrenze (verworfen: füllt
die Platte).
**Folgen:** `limits.d` erlaubt jedem lokalen Benutzer Echtzeit-Stufe 1. KI-PERF-001.

## D-234 · 2026-12-31 · angenommen · Bewegung hinter Glas kostet nur noch zehn Bilder je Sekunde
**Kontext:** Der Framework Laptop 12 wurde heiß und ruckelte, die Leiste zeigte 95 % GPU, vorn lag ein großes Fenster, dahinter
weitere Apps. Nachgestellt: Bewegt sich ein ganz verdecktes Fenster, entstand das Glas des großen Fensters davor bei jedem Bild
neu (60 von 60 Bildern), samt allem, was darunter liegt. D-139 bremst verdeckte Fenster nur unter einem Vollbild.
**Entscheidung:** Ändert sich hinter einer Scheibe nur Inhalt, bleibt ihr Glas unter Fenstern bis zu 100 ms und unter
Shell-Flächen bis zu 50 ms stehen; danach zeichnet der Taktgeber den letzten Stand nach (`gpu_glass::due`). Ändern sich Lage,
Größe, Anzahl oder Deckkraft, entsteht es sofort neu, damit Verschieben und Animationen flüssig bleiben. Fenster, die ganz unter dem Glas
eines anderen liegen, bekommen Frame-Callbacks nur in diesem Takt; ausgenommen sind geteilte Fenster und offene Vorschauen
(Umschalter, Karussell, Dock). Die Scheibe meldet sich als deckend, darunter wird nichts mehr doppelt gezeichnet.
**Alternativen:** Verdeckte Fenster ganz anhalten (verworfen: Durch Titelleiste und durchsichtige Apps scheinen sie noch
durch und würden sichtbar einfrieren) oder nur einmal je Sekunde wie unter Vollbild (verworfen: ruckelt sichtbar, und manche
App könnte dabei den Ton verschlucken).
**Folgen:** Video hinter Glas läuft dort mit zehn Bildern je Sekunde. Das CPU-Glas ohne Grafikkarte bleibt, wie es war. Auf echter Hardware
noch nicht gemessen.

## D-140 · 2026-12-25 · angenommen · Standard-Terminal ist das Nocta-Terminal, foot nur Rückfall
**Kontext:** Überall ging foot auf: Strg+Y bzw. Super+Eingabe, Dock, Starter (foot hieß dort
„Terminal“) und die Installer aus dem App-Center. Wunsch: das eigene Terminal.
**Entscheidung:** Tastenkürzel, Dock-Vorgabe, Starter-Vorschläge und Installer starten
`nocta-terminal` (neu: `--title T` vor `-e` für einen festen Titel). foot bleibt installiert,
ist aber in Starter und Dock versteckt (NoDisplay) und springt nur ein, wenn nocta-terminal fehlt.
Ein angeheftetes foot im Dock wird zum Nocta-Terminal. `NOCTA_TERMINAL` überschreibt weiterhin.

## D-141 · 2026-12-25 · angenommen · Lesbare Versionsnamen „Pre-Alpha 0.N“
**Kontext:** Updates hießen 0.JJJJMMTT.HHMMSS. Wunsch: Namen wie „Pre-Alpha 0.48“.
**Entscheidung:** build-deb.sh zählt die Commits der Hauptlinie (`git rev-list --count
--first-parent`, Start 0.48 am 2026-12-25) und nennt den Stand „Pre-Alpha 0.N“. Paketversion
`1:0.N.JJJJMMTTHHMMSS`: Die Epoche 1 liegt über allen alten Versionen, apt aktualisiert also
weiter; der Zeitstempel trennt mehrere Bauten desselben Stands. Der Name steht in der
Paketbeschreibung (`dpkg -s nocta-desktop`), in /usr/share/nocta/version und unter
Einstellungen → System („Nocta Pre-Alpha 0.N“). Die Stufe steht in packaging/release-stage und
wechselt nur auf Wunsch des Nutzers: Alpha, wenn er Nocta an Freunde weitergibt, 1.0, wenn der
Windows-Teil fertig ist. Die Zahl allein wechselt die Stufe nie (nach 0.99 kommt 0.100).

## D-142 · 2026-12-25 · angenommen · Menüs fremder Apps im Nocta-Look
**Kontext:** Rechtsklick-Menüs von Firefox, GTK- und Electron-Apps sahen nach Adwaita aus (grau,
eckig, eng), nicht nach den Menüs der Nocta-Apps.
**Entscheidung:** nocta-design erzeugt aus den Tokens zwei Stilvorlagen (menus.rs, CI prüft, ob
die Dateien im Overlay aktuell sind): GTK-3-Thema „Nocta“ (/usr/share/themes/Nocta, importiert
Adwaita dunkel und ändert nur Menüs, Popover und Auswahl), gesetzt über die gsettings-Vorgabe
`gtk-theme` und settings.ini. Electron/Chromium übernimmt daraus die Menüfarben. Firefox lädt
/usr/share/nocta/firefox/menus.css über Autoconfig (`nocta.cfg`) als Benutzer-Stilvorlage; sie
trifft nur XUL-Menüs, nie Webseiten. Menüs fremder Apps haben kein Glas dahinter, deshalb sind die
Overlays deckend vorgerechnet (surface-sunken als Grund wie AppMenu.qml).
**Alternativen:** userChrome.css je Profil (müsste in jedes Profil, Firefox schaltet es erst per
Einstellung frei); eigenes vollständiges GTK-Thema (viel Pflege, Adwaita reicht als Grund).
libadwaita-Apps (GTK 4) lassen sich nicht umfärben und bleiben bei Adwaita dunkel.

## D-143 · 2026-12-25 · angenommen · GPU-Wachhalter für RTX 50 während Proton-Spielen
**Kontext:** Auf RTX-50-Karten hält NVIDIAs Linux-Treiber gelegentlich das Signal „Arbeit fertig“ 1 bis
10 Sekunden zurück. Das Spiel friert ein, der Desktop läuft weiter, im Kernelprotokoll steht nichts
(NVIDIA/open-gpu-kernel-modules#880, gemeldet für Treiber 570 bis 615, auch mit RTX 5070 Ti; für 620 ist
keine Behebung bekannt). Das passt zu „Application Hang Detected“ ohne Xid bei The Last Caretaker, ist
dort aber nicht nachgewiesen.
**Entscheidung:** Eigenes Programm `nocta-gpu-wach` (Rust, ash). Es gibt der Karte alle 5 ms eine winzige
Aufgabe und schreibt Aussetzer über 20 ms ins Sitzungsprotokoll, der Fehlerbericht nimmt sie mit. Der
Compositor startet es mit dem ersten Fenster `steam_app_*` und beendet es 10 s nach dem letzten. Es
läuft nur auf GeForce RTX 50. `~/.config/nocta/gpu-wach`: `aus` schaltet ab, `an` erzwingt es.
Verfahren und Werte nach rtx50-keepalive (MIT), dessen Autor auf einer RTX 5090 in 48 Stunden
keinen Aussetzer mehr hatte, vorher drei in 3,6 Stunden (ein Rechner, ein Spiel).
**Alternativen:** rtx50-keepalive als Startoption je Spiel (verworfen: Handarbeit bei jedem Spiel);
dauerhaft laufen lassen (verworfen: laut Autor rund 15 W mehr im Leerlauf); älterer Treiber (verworfen:
Fehler steckt auch dort, und 615 hat keine Korrektur für CVE-2026-65152, 620.70.10 schon).
**Folgen:** KI-GAME-002.

## D-144 · 2026-12-25 · angenommen · Eingerastete Fenster nebeneinander sind eine Gruppe
**Kontext:** Wunsch: Drei nebeneinander stehende Fenster mit Alt+Tab zusammen aufrufen und zusammen
minimieren. Außerdem kam die Layout-Auswahl oben am Rand zu langsam (400 ms aus D-098).
**Entscheidung:** Beim Einrasten bildet Nocta aus dem Fenster und den unverdeckten eingerasteten
Fenstern daneben eine Gruppe (`group.rs`). Alt+Tab zeigt sie als eine Kachel mit ihrer Anordnung, die
Fenster einzeln stehen am Ende der Liste. Aufrufen (Alt+Tab, Dock) und Minimieren (Knopf, Super+M, Dock)
gelten für alle; Umschalt+Klick auf den Knopf minimiert nur eines. Herausziehen löst ein Fenster heraus.
Maximierte Fenster kehren an ihren eingerasteten Platz zurück. Die Layout-Auswahl kommt nach
`motion.snap-hold` (120 ms); `motion.hold` gilt nur noch für langes Drücken mit dem Finger. Felder der
Layout-Auswahl merken sich ihren echten Platz (vorher zog eine Änderung am Dock sie auf die ganze Fläche).
**Alternativen:** Nur die Gruppe ohne Einzelfenster zeigen (verworfen: Bei zwei Hälften käme man per
Tastatur nicht mehr zum Nachbarn).
**Folgen:** KI-COMP-024.

## D-145 · 2026-12-25 · angenommen · Umbra: Debians Chromium mit Glas vom Compositor
**Kontext:** Wunsch: eigener Browser im Nocta-Look mit Chrome-Erweiterungen, runden Glas-Tabs,
Tabgruppen, DuckDuckGo und Schalter für die Körnung. Name Umbra, Logo ein matter Neumond.
**Entscheidung:** Umbra ist Debians Chromium mit eigenem Namen, Symbol und Profil
(`/usr/bin/umbra`, `~/.config/umbra`). Sicherheitsupdates kommen von Debian, Erweiterungen aus dem
Chrome Web Store. Thema und Startseite sind zwei Erweiterungen aus design/chromium/generate.py, die
Chromium über /usr/lib/chromium/extensions/external_extensions.json selbst einrichtet (in
/usr/share/chromium/extensions erwartet Debians Startskript entpackte Ordner). Das Glas zeichnet der Compositor
(`gpu_glass`): Er rechnet die Rahmenfarbe des Themas aus dem Bild, dahinter liegt das echte
Fensterglas. Aus demselben Bild liest er ab, wo der aktive Tab und die Lesezeichen sitzen, und legt
Pillen darunter. Passt die Rahmenfarbe nicht (anderes Thema, Vollbild), bleibt alles deckend.
Regler: Einstellungen → Browser (`nocta-ctl set browser_*`). Standardbrowser wird Umbra nur auf Knopfdruck.
**Schlüssel im Repo:** design/chromium/*-id.pem legen nur die Kennungen der beiden Erweiterungen fest
und schützen nichts; Chromium nimmt sie nur aus dem Systemordner an, in den nur root schreibt.
**Alternativen:** Eigener Chromium-Bau (Stunden je Bau, jede Sicherheitslücke selbst nachziehen);
Qt WebEngine (kaum Erweiterungen); Glas über ein halbdurchsichtiges Thema (kann Chromium unter Linux nicht).

## D-146 · 2026-12-25 · angenommen · WLAN: wpa_supplicant fest im System, Test mit simuliertem Funk
**Kontext:** Auf dem Framework Laptop 12 stand WLAN auf „Eingeschaltet“, aber es kam kein Netz. Im Abbild
fehlt `wpasupplicant`: Debians `network-manager` empfiehlt es nur, und mmdebstrap installiert keine
Empfehlungen. Ohne das Programm kann NetworkManager weder suchen noch verbinden.
**Entscheidung:** `wpasupplicant` und `wireless-regdb` stehen in image/packages.txt und als Abhängigkeit in
`nocta-desktop`, damit auch bestehende Installationen sie per Update bekommen. Der Boot-Test prüft
WLAN mit zwei simulierten Karten (`mac80211_hwsim`): suchen, WPA2-Verbindung, Liste aus `nocta-ctl wifi`.
Die Einstellungen unterscheiden „keine Karte“, „Karte nicht bereit“ und „kein Netz in Reichweite“.
`nmcli` läuft mit englischen Meldungen, weil Nocta Zustände und Fehler auswertet.
**Alternativen:** iwd (verworfen: NetworkManager nutzt in Debian ab Werk wpa_supplicant);
Empfehlungen im Abbild allgemein einschalten (verworfen: zieht viel Ungewolltes mit).
**Folgen:** KI-NET-001. Rechner ohne Kabel brauchen für das Update einmalig USB-Tethering.

## D-147 · 2026-12-25 · angenommen · Bildschirmhelligkeit über logind statt brightnessctl
**Kontext:** Auf dem Framework Laptop 12 bewegte sich der Helligkeitsregler, der Bildschirm blieb gleich
hell. `/sys/class/backlight/*/brightness` darf nur root schreiben. Debians brightnessctl kann logind nicht
und braucht die udev-Regel aus `brightness-udev`; das ist nur empfohlen, und Nocta installiert ohne
empfohlene Pakete. Der Regler zeigte trotzdem den neuen Wert.
**Entscheidung:** `control::set_backlight` ruft `SetBrightness` der eigenen logind-Sitzung auf; das darf
die aktive Sitzung ohne Sonderrechte. Rückfall ist direktes Schreiben mit eigener udev-Regel
(`82-nocta-backlight.rules`, Gruppe video, ab dem nächsten Neustart). Scheitert beides, springt der
Regler auf den echten Wert zurück und der Grund steht im Protokoll. brightnessctl entfällt.
**Alternativen:** `brightness-udev` nachziehen (neue Paketabhängigkeit, je Schritt ein Prozessstart).

## D-148 · 2026-12-25 · angenommen · WLAN von Hand, Schulnetze, Anmeldeseiten und Bluetooth
**Kontext:** Wunsch: neu nach WLAN suchen, SSID eingeben, Netze mit Anmeldung wie in der Schule, vom
Kontrollzentrum in die WLAN-Einstellungen, Bluetooth im Kontrollzentrum.
**Entscheidung:** Versteckte Netze und WPA-Enterprise (PEAP mit MSCHAPv2, TTLS mit PAP) legt
`nocta-ctl wifi join` über die D-Bus-Schnittstelle von NetworkManager an, die Angaben samt Passwort kommen
über die Standardeingabe. Scheitert die Anmeldung, wird das Profil wieder gelöscht. Ist ein Anmeldeserver
angegeben, muss sein Zertifikat gültig sein und zum Namen passen; ohne prüft Nocta nichts und sagt das im
Formular. Anmeldeseiten im Browser erkennt die Verbindungsprüfung von NetworkManager
(`20-nocta-anmeldeseite.conf`, dieselbe Debian-Adresse wie in Debians Paket): Mitteilung aus
`nocta-panel`, Knopf in den Einstellungen, „Anmeldung nötig“ im Kontrollzentrum. Bluetooth spricht direkt mit
BlueZ (bluetooth.rs), Nocta ist beim Koppeln selbst der Agent (Code vergleichen oder eintippen). „Aus“ sperrt
zusätzlich den Funk über /dev/rfkill, damit es den Neustart übersteht. Die Kacheln im Kontrollzentrum haben ein
Zahnrad zur passenden Seite. `libspa-0.2-bluetooth` kommt dazu, sonst haben Bluetooth-Kopfhörer keinen Ton.
**Alternativen:** `nmcli dev wifi connect` (verworfen: kann kein 802.1X); `nmcli connection add` (verworfen:
Passwort stünde in der Prozessliste); `bluetoothctl` (verworfen: Ausgabe für Menschen, fragt interaktiv).
**Folgen:** KI-NET-001, KI-BT-001. Die Verbindungsprüfung ruft alle 5 Minuten eine Seite bei Debian ab.

## D-149 · 2026-12-25 · angenommen · Updates auf dem PC des Nutzers bauen, GitHub als Ersatz
**Kontext:** Ein Image-Lauf dauert bei GitHub rund 33 Minuten. Der Nutzer stellt seinen PC (Ryzen 7 9800X3D)
zum Bauen bereit. nocta-os ist öffentlich; ein dort angemeldeter Runner könnte über Pull Requests fremden
Code ausführen.
**Entscheidung:** Der Runner hängt am privaten Repo `nocta-bau`, in einer eigenen, abgeschotteten
WSL-Instanz. `image.yml` fragt bei Pushes auf `main` zuerst den PC (`packaging/pc-bau/warten.sh`) und baut
selbst, wenn er aus ist, den Auftrag nicht annimmt oder scheitert. Die Bauschritte stehen einmal in
`.github/actions/abbild-bauen`. Signiert wird nur bei GitHub; der PC bekommt weder Schlüssel noch Token.
Ohne Secret `NOCTA_BAU_TOKEN` ändert sich nichts.
**Alternativen:** nocta-os privat machen (Paketquelle ohne Anmeldung nicht mehr erreichbar, GitHub-Minuten
begrenzt); Runner direkt am öffentlichen Repo (GitHub rät davon ab).

## D-150 · 2026-12-25 · angenommen · Kurz nacheinander gelandete Änderungen in einem Update
**Kontext:** Zwei Übernahmen im Abstand von fünf Minuten ergaben zwei Bauten und zwei Updates. Der Nutzer
möchte, dass kurz gewartet und gebündelt wird.
**Entscheidung:** Der Job `sammeln` in `image.yml` (`packaging/sammeln.sh`) wartet, bis main acht Minuten
ruhig war, höchstens 20 Minuten. Gebaut wird dann der neueste Stand von main. Ein wartender Lauf, dessen
Stand schon im veröffentlichten Update steckt, endet ohne Bau; seine Jobs `pc` und `image` sind übersprungen.
**Folge:** Der Lauf zum eigenen Commit kann also leer sein. Ob ein Commit ausgeliefert ist, zeigt der Anhang
`source-commit` des Releases `apt`. Läufe von Hand warten nicht.
**Alternativen:** Fester Zeitplan (Fixes kämen immer verzögert an); Warten ohne Obergrenze (viele Änderungen
hintereinander würden ein Update beliebig aufschieben).

## D-199 · 2026-12-27 · angenommen · Update-Bau am PC nimmt das letzte getestete Abbild und spielt nur das Paket ein
**Kontext:** Dem Nutzer dauern Updates zu lange. Von rund 25 Minuten am PC gingen 13 ins Zusammensetzen des Abbilds und
9 in den Boot-Test, davor wartete `sammeln.sh` 8 bis 20 Minuten. Geräte bekommen aber nur das Paket `nocta-desktop`.
Sein Vorschlag: ein fertiges Nocta in der VM behalten, die neuen Teile einspielen, neu starten.
**Entscheidung:** Nach einem vollen, bestandenen Bau behält der PC das Abbild (`image/grundlage.sh`). Der nächste Bau
nimmt eine Kopie, installiert das neue Paket mit `dpkg` und fährt den Boot-Test ohne die vier Installationstests. Jeder
Lauf beginnt bei derselben Grundlage, nichts schleift sich mit. Voll gebaut wird, wenn sich etwas ändert, das nicht über
das Paket kommt (`image/`, `/etc`-Vorgaben, Abhängigkeiten) oder das Installer und Startmenü betrifft, wenn die Grundlage
sieben Tage alt ist, das Einspielen scheitert oder der kurze Test durchfällt. GitHub und ISO bauen immer voll.
**Außerdem:** `sammeln.sh` wartet drei statt acht ruhige Minuten, höchstens zehn (D-150); was während eines Baus landet,
kommt ohnehin gemeinsam ins nächste. Tests von `main` laufen bei GitHub, sonst belegen sie den PC vor dem Update-Bau.
**Alternativen:** Zwei Runner zugleich (verworfen: doppelte Last auf dem PC des Nutzers). Grundlage fortschreiben statt
kopieren (verworfen: ein schlechtes Paket verdirbt alle folgenden Tests).
**Grenzen:** Neue Debian-Pakete im Abbild prüft der kurze Weg erst mit der nächsten vollen Grundlage.

## D-218 · 2026-12-29 · angenommen · Zuschauerfenster für die Bau-VM
**Kontext:** Der Nutzer möchte der Bau-VM „wie im Zoo durchs Fenster“ zusehen. Sie hat keinen Bildschirm; ein Bild gibt es
nur beim Boot-Test, wenn darin das Test-Nocta läuft.
**Entscheidung:** Klick auf das Widget öffnet `nocta-build-view`. In der VM liest `zuschauen.py` während des Laufs das
Protokoll des Runners (`_diag/pages`, Geheimnisse dort schon ersetzt) und holt alle zwei Sekunden über den QEMU-Monitor ein
Bild des Test-Nocta. Beides geht wie die Meldungen aus D-162 über die serielle Konsole nach `konsole.log`. Der Weg führt
nur hinaus, Eingaben sind nicht möglich. Vorhandene VMs brauchen keine neue Einrichtung. Auch Tests von Zweigen melden
sich jetzt. Ausgabe höchstens 40 Zeilen je Sekunde, Bilder nur bei Änderung und höchstens ein Zehntel der Zeit. Über 64 MB
gibt das Widget den Anfang der Datei frei.
**Alternativen:** VNC mit Portweiterleitung (verworfen: Zugang in die VM, für jeden lokalen Prozess offen); Schritte
durch `tee` leiten (verworfen: greift in den Bau ein).

## D-203 · 2026-12-27 · angenommen · Beim Spielen fährt die Bau-VM herunter
**Kontext:** Der Bau läuft nur mit Leerlauf-Rechenzeit, nimmt einem Spiel aber trotzdem Cache, Arbeitsspeicher und
Platte weg. Dem Nutzer hat ein Spiel geruckelt, während der PC gebaut hat.
**Entscheidung:** Der Compositor erkennt ein offenes Steam-Spiel und ruft `/usr/lib/nocta/bau-pause an`. Das fährt die VM
herunter; GitHub merkt, dass der PC weg ist, und baut selbst. Zwei Minuten nach dem letzten Spiel startet sie wieder, aber
nur, wenn das Spiel sie angehalten hat. Die Pause von Hand und die per Chat bleiben unberührt. Abschalten lässt es sich
im Rechtsklick-Menü des Widgets „Nocta-Bau“ (`~/.config/nocta/bau-spielpause`).
**Alternativen:** VM einfrieren (verworfen: GitHub hielte den Auftrag für laufend und übernähme nicht). Weniger Kerne
(verworfen: Speicher und Platte bleiben belegt).

## D-217 · 2026-12-29 · angenommen · Nach einem Nocta-Update zum Neustart auffordern, Bau-VM leert ihren Cache
**Kontext:** Die Spielpause (D-203) griff am Haupt-PC nicht: Das Update war per `apt` während der laufenden Sitzung
installiert, Compositor und Dock liefen danach noch in der alten Fassung. Nocta sagte das nirgends. Außerdem belegte die
Bau-VM 13 GB, obwohl sie nichts tat.
**Entscheidung:** `nocta-update-check` erkennt, dass sein eigenes Programm ersetzt wurde (`/proc/self/exe` zeigt auf eine
gelöschte Datei), und meldet einmal, dass ein Neustart fehlt. Das gilt für jeden Weg, auf dem das Paket kommt. Nach jedem
Auftrag leert die VM ihren Dateicache; die freien Seiten gibt sie über `free-page-reporting` an den PC zurück.
**Alternativen:** Compositor im Betrieb austauschen (verworfen: alle Fenster gingen zu). VM zwischen Aufträgen
herunterfahren (verworfen: der Runner in ihr nimmt die Aufträge an).
**Grenzen:** Während eines Baus belegt die VM weiter bis zur Hälfte des Arbeitsspeichers.

## D-257 · 2027-01-01 · angenommen · Updates haben am PC Vorrang vor Tests
**Kontext:** Der PC macht nur einen Auftrag zugleich. Lief gerade ein Test (knapp 14 Minuten), gab ein Update nach 10
Minuten auf und wurde bei GitHub gebaut, obwohl der PC kurz danach frei war. Das kostete den Nutzer rund 40 Minuten.
**Entscheidung:** Wartet ein Update, bricht `warten.sh` wartende Tests und solche unter acht Minuten Laufzeit ab; die macht
GitHub dann selbst. Ältere Tests laufen zu Ende. Das Update wartet höchstens 25 Minuten auf den PC, geht der aus, übernimmt
GitHub sofort.
**Alternativen:** Zwei Aufträge zugleich (verworfen in D-199: doppelte Last auf dem PC). Nur länger warten (verworfen: das
Update käme bis zu 14 Minuten später).

## D-151 · 2026-12-25 · angenommen · Der Bau-Helfer läuft in einer VM unter Nocta
**Kontext:** Der PC des Nutzers startet Nocta neben Windows. Der Nutzer möchte den Bau-Helfer aus D-149
lieber unter Nocta und in einer VM.
**Entscheidung:** `packaging/pc-bau/einrichten.sh` legt eine Ubuntu-24.04-VM an (wie GitHubs Runner) und
startet sie als Benutzerdienst `nocta-bau`. Rechenzeit und Platte bekommt sie nur, wenn sonst niemand sie
braucht (`CPUSchedulingPolicy=idle`). Der Boot-Test läuft als VM in der VM. Der WSL-Weg entfällt, damit nur
ein Weg gepflegt wird. Läuft Windows, baut GitHub.
**Grenzen:** Die VM sieht keine Dateien des PCs, hat aber Netz, auch ins Heimnetz.
**Alternativen:** Runner direkt in Nocta (Bau mit root-Rechten auf dem Alltagssystem); Container (Boot-Test
und User-Namespaces bräuchten weitreichende Rechte).

## D-152 · 2026-12-25 · angenommen · Umbra: Adressleiste wie die Suche der Startseite
**Kontext:** Wunsch: Die Adressleiste soll aussehen wie die Suchleiste der Startseite.
**Entscheidung:** Der Compositor sucht das Adressfeld in Chromiums Bild (`FIELD` in gpu_glass.rs: von der
Fenstermitte nach außen bis zur Leistenfarbe), rechnet seine Farbe heraus und zeichnet Füllung, Lichtkante,
Bauch und Verlaufsrand wie `#search` in design/chromium/start/start.css. Hat das Feld den Fokus, wird der Rand
kräftig. Klappt Chromium die Vorschläge auf, bleibt die Liste deckend mit Verlauf an der Oberkante: Sie reicht
unter die Leiste, wo kein Glas ist. Schalter: Einstellungen → Browser → Tabs und Lesezeichen.
**Geändert (2026-12-25, Wunsch):** Das Feld ist kein Glas mehr, sondern deckend dunkel mit einem Verlauf von
Türkis nach Violett (Token `field-end`, zur Mitte hin die Grundfarbe; Rot wie am Tab gefiel nicht), in Ruhe wie
beim Tippen. Er ist fest und hängt nicht am Hintergrundbild, damit er immer da ist. Der Rand geht ganz um die
Vorschlagsliste, oben am kräftigsten: Chromium zeichnet sie in eine eigene Unterfläche; solange die offen ist,
reicht der gezeichnete Streifen bis an ihr Ende (`is_suggestions`, `FOOT`). Sonst bleibt er so niedrig wie die
Leisten, damit Scrollen und Videos nichts kosten.
Die Suche der Startseite hat denselben Rand (Türkis nach Violett, 2 Punkte breit).
**Grenzen:** Form und Farbe der Symbole kommen von Chromium. Maße hängen an Chromiums Leiste (KI-BROWSER-001).

## D-153 · 2026-12-25 · angenommen · Weiche, formtreue Schrift wie auf dem Mac
**Kontext:** Wunsch: Buchstaben so weich wie auf dem Mac. Leiste, Dock, Menüs und Titelleisten setzten Text mit
dem Layout von fontdue. Das rundet jeden Vorschub auf ganze Pixel auf: Wörter wirkten gesperrt, Abstände
ungleich, Unterschneidung fehlte (Inter hat sie nur in GPOS). Fremde Apps zogen Schrift senkrecht ins
Pixelraster (Debians `hintslight`).
**Entscheidung:** Neues Crate `nocta-text` für Shell, Compositor, Terminal und die GDI-Ausgabe von nocta-pe:
echter Vorschub mit Unterschneidung, Zeichen auf Drittelpixeln, Kanten etwas kräftiger gedeckt (Potenz 0,8),
Graustufen, kein Hinting. Im Terminal bleibt das Zellenraster. Fremde Apps bekommen dieselbe Glättung über
`/etc/fonts/conf.d/09-nocta-weich.conf`, das GSettings-Schema und die GTK-`settings.ini`. Die eigenen Qt-Apps
zeichneten schon so (Distanzfelder von Qt Quick).
**Alternativen:** Farbige Subpixel-Kanten (stören auf Glas, bei gedrehtem Bildschirm und krummem Zoom; macOS
hat sie abgeschafft); `stem-darkening` von FreeType für fremde Apps (verworfen: Chromium wertet die Variable
nicht aus, im Vergleich kein Unterschied).
**Folgen:** Texte in Leiste, Dock und Menüs sind schmaler als vorher.

## D-154 · 2026-12-25 · angenommen · Eigene Suche in Umbra: SearXNG nur auf diesem Rechner
**Kontext:** Wunsch: eigene Suchmaschine, die sich jederzeit wechseln lässt. Ein eigener Index des ganzen
Internets ist nicht machbar.
**Entscheidung:** SearXNG fragt mehrere Suchmaschinen und mischt die Treffer. `packaging/umbra-suche/bauen.sh`
stellt es beim Paketbau zusammen: fester Commit (`quelle`), Bibliotheken mit Prüfsummen (`requirements.lock`),
Nocta-Aussehen, nach /usr/lib/nocta/umbra-suche (rund 74 MB, 16 MB im Paket). Es läuft als Benutzerdienst: Der Socket
127.0.0.1:8377 weckt ihn, nach einer Stunde Ruhe endet er. Der Dienst sieht vom Benutzerordner nur seinen
Zwischenspeicher und seinen Schlüssel. server.py lässt nur Aufrufe aus dem Browser selbst durch, denn auch
fremde Webseiten erreichen 127.0.0.1. Wer in 2 Sekunden nicht antwortet, fehlt.
Vorgabe bleibt DuckDuckGo. Gewechselt wird unter Einstellungen → Browser (`nocta-ctl browser search`), die Wahl
steht nur in Umbras Profil. Chromium überschreibt es beim Beenden, deshalb startet Umbra dafür kurz neu.
In Umbras eigener Auswahl (Einstellungen → Suchmaschine) steht sie auch: Vor jedem Start trägt
`nocta-ctl browser search offer` sie einmal je Fassung in `Default/Web Data` ein, mit der Nummer 9001, weil
Chromium dort nur Einträge mit Nummer zeigt. Wer sie in Umbra entfernt, wird sie los.
**Name:** „Um, what?“, einzige Stelle ist packaging/umbra-suche/name. Kennungen im Code heißen neutral.
**Lizenz:** SearXNG ist AGPL-3.0; LICENSE liegt bei, die Fußzeile verlinkt Quelltext und Anpassungen.
**Alternativen:** Chromium-Richtlinie (sperrt die Wahl im Browser selbst); eigener Server im Netz (Kosten,
Wartung, alle Suchen gingen darüber); Debians Python-Pakete (passen nicht zur Fassung von SearXNG).

## D-155 · 2026-12-25 · angenommen · Umbra: Video als Bild-in-Bild
**Kontext:** Wunsch: Umbra soll einen eigenen Bild-in-Bild-Modus haben. D-056 zeigt beim Minimieren das ganze
Fenster, nicht nur das Video.
**Entscheidung:** Chromium kann ein Video selbst in ein eigenes Fenster legen. Umbras mitgelieferte Erweiterung
bekommt dafür einen Knopf in der Leiste und Alt+P (design/chromium/start/first.js, größtes laufendes Video der
Seite). Sie darf nur auf die Seite zugreifen, auf der man den Knopf drückt (`activeTab`), deshalb fragt Chromium
nach keinem neuen Recht. Wayland kennt keine eigene Fensterart dafür: Nocta erkennt das Fenster an Titel und
Kennung (`video_window::is_video_window`, auch Firefox), öffnet es unten rechts, heftet es oben an und gibt ihm den Fokus
nicht. Minimiert man Umbra, bleibt nur das Video; das Bild-in-Bild aus D-056 kommt nicht dazu.
**Alternativen:** Knopf direkt auf jedem Video wie in Firefox (bräuchte Zugriff auf alle Seiten, Chromium würde
die Erweiterung bis zur Zustimmung abschalten).
**Folgen:** KI-BROWSER-003.

## D-198 · 2026-12-27 · angenommen · Noctas Bild-in-Bild fällt weg, Umbras Videos springen selbst heraus
**Kontext:** Der Nutzer will das Bild-in-Bild beim Minimieren (D-056) komplett weg haben. Stattdessen soll ein laufendes
Video in Umbra von selbst als reines Video schweben, auch wenn man den Browser verlässt. Das × soll nicht pausieren,
dazu Weiter-Pfeil, Fortschrittsleiste und ein Zahnrad für die Qualität.
**Entscheidung:** D-056, D-106 und D-163 sind samt Einstellungen entfernt. Das Fenster zeichnet Chromium, es bringt
Leiste und Weiter-Pfeil mit. Beim Tabwechsel springt das Video durch Chromium selbst heraus
(`BrowserInitiatedAutomaticPictureInPicture`, Erlaubnis im Profil voreingestellt). Vom Verlassen des Browsers erfährt
Chromium unter Wayland nichts (`suspended` aus xdg-shell wertet es dafür nicht aus, ausprobiert). Deshalb drückt der
Compositor in Umbra eine Tastenfolge, sobald das Fenster minimiert oder mehr als halb verdeckt ist, und eine zweite, wenn
es wieder da ist; das Programm davor behält den Fokus. Die neue Erweiterung Umbra-Video holt darauf das größte
Video heraus, das mit Ton läuft. Sie lässt es nach dem × weiterlaufen und meldet bei YouTube die Qualitätsstufen über
`nocta-umbra-video` (Native Messaging) an den Compositor, der das Zahnrad zeichnet.
Weil sie auf alle Seiten darf, lädt `/usr/bin/umbra` sie über `--load-extension`: Über external_extensions.json
bliebe sie aus, bis man zustimmt.
**Alternativen:** Document Picture-in-Picture mit eigenen Knöpfen (verworfen: Chromium setzt eine Titelleiste darüber);
eigener Chromium-Bau (D-145).
**Folgen:** KI-BROWSER-003. KI-COMP-015 ist erledigt.

## D-199 · 2026-12-27 · angenommen · Netflix in Umbra: Widevine auf Knopfdruck direkt von Google
**Kontext:** Der Nutzer will Netflix in Umbra. Debians Chromium kann mit Googles Kopierschutz Widevine umgehen, liefert
ihn aber nicht mit. Weitergeben darf Nocta ihn auch nicht.
**Entscheidung:** Ein Knopf unter Einstellungen → Browser (`nocta-ctl browser widevine install`) lädt ihn bei Google. Welche
Fassung und welche SHA-512-Prüfsumme gelten, steht in Mozillas öffentlicher Liste für Firefox. Er landet in Umbras Profil,
ohne Administratorrechte; Chromium findet ihn über die Hinweisdatei, die sonst sein eigener Updater schreibt. Ist er
eingerichtet, sieht Umbra beim Start höchstens einmal je Woche nach einer neuen Fassung.
**Alternativen:** Google Chrome installieren und sein Widevine verlinken (verworfen: 400 MB und eine fremde Paketquelle).
**Folgen:** KI-BROWSER-003.

## D-200 · 2026-12-27 · angenommen · Umbra ohne Browser-Anmeldung bei Google
**Kontext:** Nach jedem Schließen war der Nutzer auf YouTube abgemeldet. Gewöhnliche Cookies überstehen Schließen und
Neustart (nachgestellt mit Schlüsselbund wie in D-096). Meldet man sich aber auf einer Google-Seite an, koppelt Chromium
die Sitzung an eine Browser-Anmeldung. Der fehlt ohne Googles eigene API-Schlüssel ein gültiges Token, und beim
nächsten Start räumt Chromium (`AccountReconcilor`) die Google-Cookies weg. Bekannt aus vielen Chromium-Paketen.
**Entscheidung:** `/usr/bin/umbra` startet mit `--allow-browser-signin=false`. Das gilt sofort auch für vorhandene Profile;
Webseiten bleiben angemeldet, die Aufforderung „In Chromium anmelden?“ verschwindet. Synchronisieren ging hier ohnehin nie.
**Alternativen:** `signin.allowed_on_next_startup` ins Profil schreiben (gilt erst ab dem übernächsten Start).
**Folgen:** Mit einem echten Google-Konto ungeprüft. Einmal neu anmelden ist nötig.

## D-211 · 2026-12-27 · angenommen · Zoom-Anzeige als Glas-Pillen des Compositors
- **Wunsch:** Beim Zoomen soll oben mittig eine schwebende Glas-Pille die Prozentzahl mit rollenden Ziffern zeigen, daneben eine
  zweite „Zurücksetzen“. Beide verschwinden nach einer Weile.
- **Entscheidung:** Der Compositor zeichnet beide im Fenster der App (`zoom_pill.rs`) nach dem IPC-Befehl
  `{"cmd": "zoom", "app": …, "percent": …}`. So ist es echtes Glas, und jede App mit Zoom kann denselben Befehl schicken.
  Umbra meldet über die Erweiterung Umbra-Video und `nocta-umbra-video`. „Zurücksetzen“ drückt Strg+0 in der App, das versteht
  auch eine Seite, auf die Erweiterungen nicht dürfen.
- **Chromiums eigene Zoom-Blase** blendet Nocta aus. Bleibt die Meldung der Erweiterung aus, erscheint sie nach 0,4 s doch.
- **Verworfen:** Pillen in der Seite zeichnen (Seiten könnten sie sehen und verdecken, auf internen Seiten geht es nicht).

## D-156 · 2026-12-25 · angenommen · Scrolltempo: Programme angleichen, dann ein Regler
**Kontext:** Wunsch: globale Scrollgeschwindigkeit; Noctas Oberfläche scrollt zu langsam, Claude viel zu schnell. Wie
weit eine Seite je libinput-Einheit wandert, legt jedes Toolkit selbst fest. 200 Einheiten mit zwei Fingern ergaben im
Test: Qt 170, Chromium 500, GTK 3 1422, unter Xwayland GTK 3 1351, Chromium 2280, Qt 2722 Punkte.
**Entscheidung:** Der Compositor (`scroll.rs`) gleicht Fingerscrollen je Programm auf 2,5 Punkte je Einheit an, den Wert
von Chromium und GTK 4. Das Toolkit erkennt er an Programmdatei, Nachbardateien und geladenen Bibliotheken, Xwayland am
Client. Danach dieselben Tests: 281 bis 500. Darauf wirkt ein Regler (25 bis 300 %) für alle Programme, ein zweiter fürs
Mausrad (dort keine Angleichung, Rasten zählt jedes Programm gleich).
**Alternativen:** Nur ein Faktor (verworfen: ändert den Abstand von 1:16 zwischen den Programmen nicht); Regler je App
(verworfen: Handarbeit, der Nutzer will einen globalen).
**Folgen:** KI-INPUT-005.

## D-157 · 2026-12-25 · angenommen · Touchpad-Gesten, ab Werk aus
**Kontext:** Gesten mit mehreren Fingern kamen bisher nirgends an. Der Nutzer mag sie selbst nicht, will sie aber für
andere anbieten.
**Entscheidung:** Ein Schalter für alles (`gestures=` in `~/.config/nocta/touchpad`, Vorgabe aus). An gilt
(`gestures.rs`): drei Finger zur Seite wechseln das Fenster wie Alt+Tab (Abheben übernimmt), drei Finger hoch öffnen
dasselbe Raster als bleibende Übersicht, runter schließt sie. Alles andere, vor allem Zoomen mit zwei Fingern, bekommt die
App über `zwp_pointer_gestures_v1`. Programme, die Kürzel für sich beanspruchen (Spiele, VMs), bekommen auch das Wischen.
**Alternativen:** Eigene Übersichtsseite (verworfen: das Alt+Tab-Raster zeigt schon alle Fenster live); Zoomen immer
weitergeben (verworfen: wer Gesten aus hat, will auch nicht versehentlich zoomen).
**Folgen:** KI-INPUT-006.

## D-186 · 2026-12-26 · angenommen · Tippen zum Klicken ab Werk an
**Kontext:** libinput lässt Tippen zum Klicken aus, wenn niemand es einschaltet. Der Nutzer will es haben.
**Entscheidung:** Der Compositor schaltet es für jedes Touchpad ein, mit der Tastenbelegung von libinput (ein Finger links,
zwei rechts, drei Mitte). Ein Schalter in den Einstellungen nimmt es zurück.
**Folgen:** Gilt auch am Anmeldebildschirm. Versehentliches Tippen beim Schreiben fängt libinput selbst ab.

## D-191 · 2026-12-26 · angenommen · Ein Scrolltempo für Touchpad und Mausrad
**Kontext:** D-156 hatte zwei Regler. Der Nutzer wollte einen globalen und meldet, dass „Mausrad“ auch das Touchpad trifft.
Im Code ließ sich das nicht nachstellen: Fingerscrollen nahm immer den Touchpad-Wert.
**Entscheidung:** Ein Wert `speed` für jede Scrollquelle, ein Regler im eigenen Abschnitt „Scrollen“. War früher nur
`wheel_speed` verstellt, gilt dieser Wert weiter.
**Alternativen:** Zwei Regler besser beschriften (verworfen: nicht der gewünschte globale).
**Folgen:** Touchpad und Mausrad lassen sich nicht mehr getrennt einstellen.

## D-158 · 2026-12-25 · angenommen · Kreis unter jedem Finger auf dem Touchscreen
**Kontext:** Wunsch: beim Antippen des Touchscreens sehen, dass und wo man getroffen hat.
**Entscheidung:** Der Compositor zeichnet je Finger eine Glasscheibe (touch_fx.rs, Maße in `[touch]` der
Design-Tokens): Sie wächst beim Berühren, folgt dem Finger, läuft beim Loslassen auseinander und verblasst. Sie liegt
über allen Fenstern und über Vollbild, gilt also auch in Apps, die davon nichts wissen. Ein ruhender Finger löst kein
neues Bild aus. Ohne Kreis bleiben die Bildschirmtastatur (hebt ihre Tasten selbst hervor), der Stift und der
Handballen neben ihm. Abschaltbar: Einstellungen → Eingabe & Geräte → „Berührungen anzeigen“
(`nocta-ctl set touch_dots on|off`). Mit „Bewegung reduzieren“ verblasst der Kreis nur.
**Alternativen:** Den Strg-Tropfen (`pointer_fx.rs`) wiederverwenden (1,5 s lang und liest für die Brechung den
Bildschirm aus, zu teuer bei jedem Tippen).
**Folgen:** Während der Berührung geht ein Vollbild nicht direkt auf den Bildschirm.

## D-159 · 2026-12-25 · angenommen · Deckel zu: Bildschirm sofort aus, unabhängig von der Bereitschaft
**Kontext:** Am Framework Laptop 12 blieb beim Zuklappen der Bildschirm an, obwohl unter Einstellungen → Energie
„Bereitschaft“ steht. Nocta überließ den Deckel ganz logind. Kommt die Bereitschaft nicht zustande (Sperrfrist nach
Start oder Aufwachen, „Nichts tun“, Abbruch durch einen Treiber), leuchtete das Display weiter.
**Entscheidung:** Der Compositor wertet den Deckelschalter selbst aus (`lid.rs`). Ohne anderen Bildschirm geht alles aus,
bis der Deckel aufgeht; mit einem anderen geht nur der eingebaute aus und seine Fenster ziehen um. Ob der Rechner
schläft, entscheidet weiter logind nach den Einstellungen. Eine Taste schaltet das Bild ein, falls der Schalter hängt.
Umgeklappt (Tablet-Modus) zählt der Deckel nicht. Der Fehlerbericht nennt Deckel, logind-Werte, Sperren anderer Programme
und den letzten Fehlschlag der Bereitschaft.
**Alternativen:** Bereitschaft selbst auslösen (verworfen: zwei Stellen entscheiden, „Nichts tun“ würde übergangen).
**Folgen:** KI-POWER-001.

## D-163 · 2026-12-25 · ersetzt durch D-198 · Bild-in-Bild beim Minimieren zeigt nur das Video
**Kontext:** Rückmeldung mit Foto: Minimiert man YouTube, schwebt das ganze Browserfenster samt Leiste und Vorschlägen
(D-056), das Video darin ist winzig.
**Entscheidung:** Programme melden mit jedem Bild, welche Fläche sich geändert hat (Wayland-Damage). Läuft ein Video, ist
das meist genau seine Fläche. `video_area.rs` zählt je Fenster mit, die häufigste Fläche gilt als Video und füllt das
schwebende Bild. Fast ganzes Fenster geändert (Scrollen, neue Seite): Zählung beginnt neu. Wandert das Video in der
Seite, zieht der Ausschnitt nach. Ohne eindeutige Fläche bleibt es beim ganzen Fenster (z. B. mpv, dort ist das
richtig). Die Ecken sind jetzt auch im Bild rund (GPU).
**Alternativen:** Umbra beim Minimieren selbst auf Chromiums Bild-in-Bild umschalten (verworfen: Chromium verlangt dafür
einen Klick oder ein Kürzel des Nutzers, Videos aus eingebetteten Seiten blieben außen vor, Firefox auch).
**Folgen:** KI-COMP-015.

## D-160 · 2026-12-25 · angenommen · Nocta auf Deutsch und Englisch
**Kontext:** Der Nutzer will das ganze System auf Englisch. Die Spracheinstellung setzte nur `LANG` für fremde Programme,
Noctas eigene Texte standen fest auf Deutsch im Quelltext.
**Entscheidung:** Der Quelltext bleibt deutsch, das Englische steht in `i18n/apps.json` (Qt) und `i18n/shell.json` (Rust),
beide werden eingebaut. QML nimmt `qsTr()`, C++ `nocta::tr()`, Rust `tr()` und für Text mit Werten `tf!("de", "en")` (Crate
`nocta-i18n`), Skripte `t "de" "en"` (`/usr/lib/nocta/i18n.sh`), Desktop-Dateien `Name=` englisch und `Name[de]=`. Deutsch
gilt bei `de…`, sonst Englisch; ohne Umgebung (Anmeldung, root-Dienste) zählt `/etc/default/locale`. Der Boot-Manager liest
`lang=` aus seiner EFI-Variable, nocta-sysconf hält es gleich mit der Systemsprache. Der Installer wechselt mit der Auswahl.
Namen von Einstellungsseiten bleiben als Kennung deutsch (`--page`) und werden erst beim Anzeigen übersetzt.
**Alternativen:** Qt Linguist und gettext (verworfen: zwei Formate und Werkzeuge für dieselben Texte); Englisch als
Quellsprache (verworfen: alle Texte und Tests umschreiben, ohne dass man etwas davon sieht).
**Folgen:** KI-I18N-001. Der Test `nocta-i18n::sources` schlägt an, wenn ein Text keine englische Fassung hat.

## D-161 · 2026-12-25 · angenommen · WinRT-Klassen aus dem Manifest, Domainnamen über idna
**Kontext:** Programme mit Microsofts neuer Oberfläche (WinUI 3, Windows App SDK) bringen ihre WinRT-Klassen als DLLs
mit und melden sie nur im Manifest an. C++/WinRT baut HSTRINGs außerdem selbst, ohne combase.dll zu fragen.
**Entscheidung:** RoGetActivationFactory liest das Manifest der EXE oder das daneben und lädt die genannte DLL. HSTRINGs
haben den Aufbau aus Microsofts öffentlichem Header (cppwinrt, `base_string.h`). IdnToAscii und NormalizeString nutzen die
Crates `idna` und `icu_normalizer` (beide MIT/Apache mit Unicode-Daten, `idna` setzt auf `icu_normalizer` auf).
**Alternativen:** WinRT weiter ganz verneinen (verworfen: dann startet kein WinUI-Programm); Punycode und Normalformen
selbst schreiben (verworfen: große Unicode-Tabellen, die gepflegt werden müssen).
**Folgen:** Die Klassen von Windows selbst fehlen weiter (KI-PE-053).

## D-171 · 2026-12-25 · angenommen · Eigene Zweige vor dem Einbauen auf dem PC testen
**Kontext:** Der PC baute nur Updates von `main` (D-149). Die Tests davor warteten weiter auf GitHubs Maschinen; der
Nutzer will den Zeitgewinn auch dort.
**Entscheidung:** Der Job `pc` in `ci.yml` schickt jeden Push an den PC. Dort führt `pc-test.yml` den Commit mit `main`
zusammen und testet ihn mit denselben Schritten wie GitHub (`.github/actions/testen`). Der Lauf zum Pull Request liest
beim selben Commit nur mit. Ist der PC aus oder beschäftigt oder scheitert dort etwas, testet GitHub, und dessen
Ergebnis zählt. Es laufen nur Commits, die auf einem Zweig von nocta-os selbst liegen, nie welche aus Forks: `ci.yml`
schickt sie nicht, und `pc-test.yml` prüft es vor dem ersten Schritt aus dem Stand noch einmal. Der Signierschlüssel
bleibt bei GitHub, seine Prüfung ist ein eigener Job.
**Alternativen:** Runner direkt an nocta-os (verworfen: öffentlich, Forks könnten Code auf dem PC ausführen).
**Folgen:** Wer auf Zweige von nocta-os pushen darf, führt Code in der VM aus. Es gibt einen Runner, Aufträge laufen
nacheinander; Tests stellen sich nicht an, sondern weichen auf GitHub aus.

## D-162 · 2026-12-26 · angenommen · Widget „Nocta-Bau“ liest den Stand der Bau-VM ohne GitHub
**Kontext:** Der Nutzer möchte sehen, woran die Bau-VM (D-151) gerade arbeitet, und sie dort pausieren. Das Repo
`nocta-bau` ist privat, Zugangsdaten sollen nicht auf den PC.
**Entscheidung:** Der Bau meldet sich selbst: `packaging/pc-bau/melden.sh` schreibt bei jedem Schritt eine Zeile
`NOCTA-LAUF: {JSON}` auf die serielle Konsole der VM, QEMU legt sie in `konsole.log` ab, das Widget liest das Ende der
Datei. Jede Zeile enthält alles (Änderung, Schritt, Beginn, Lauf), eine zerrissene zählt nicht. Ob die VM läuft, sagt
`systemctl --user`. Vorhandene VMs brauchen keine neue Einrichtung, die Meldungen kommen mit dem gebauten Stand. Im Menü
steht das Widget nur, wo `nocta-bau.service` eingerichtet ist.
**Grenzen:** Gezeigt wird der Schritt, kein Prozentwert. Mit jedem Start der VM beginnt das Protokoll neu. Ob der Runner
bei GitHub angemeldet ist, weiß das Widget nicht.
**Alternativen:** GitHub-API mit Token auf dem PC (verworfen: Zugangsdaten); Gast-Agent oder geteilter Ordner
(verworfen: VM neu einrichten, weniger abgeschottet).

## D-168 · 2026-12-25 · angenommen · Mehrere Dateien auswählen: Rahmen, Strg, Umschalt
**Kontext:** Im Dateimanager ließ sich immer nur eine Datei auswählen. Einen Auswahlrahmen und Umschalt+Klick gab es
nicht, und Strg+Klick fiel gleich wieder auf eine Datei zurück: Das Setzen der aktuellen Kachel wählte sie allein aus.
**Entscheidung:** `SelectionBand.qml` liegt im Inhalt des Rasters hinter den Kacheln und gilt für Dateien und die
Dateiauswahl (dort nur, wenn die App mehrere Dateien annimmt). Losziehen geht im Leeren und in den Fugen zwischen den
Kacheln, auf einer Kachel heißt Ziehen weiter „Datei ziehen“. Strg kehrt getroffene Kacheln um, Umschalt nimmt sie dazu,
Escape stellt die alte Auswahl wieder her, am Rand läuft die Ansicht mit. Umschalt+Klick und in Dateien auch
Umschalt+Pfeil wählen den Bereich ab der zuletzt angeklickten Datei. Der Finger blättert weiter.
**Alternativen:** Rahmen auch auf dem Symbol beginnen (verworfen: dort zieht man Dateien, D-138).
**Folgen:** KI-FILES-005.

## D-164 · 2026-12-26 · angenommen · Ordner an die Seitenleiste anheften, gespeichert als GTK-Lesezeichen
**Kontext:** Die Seitenleiste von Dateien zeigte nur feste Orte und Laufwerke; eigene Ordner ließen sich nicht dazulegen.
**Entscheidung:** Eigener Abschnitt „Angeheftet“ zwischen Orten und Laufwerken. Anheften per Ziehen in die Seitenleiste
(solange ein Ordner gezogen wird, steht dort „Hier anheften“) oder im Rechtsklickmenü, auch für den offenen Ordner.
Ablegen auf einer vorhandenen Zeile verschiebt weiter dorthin (D-138). Zeilen lassen sich mit der Maus umsortieren, neben
der Leiste losgelassen oder per Rechtsklick werden sie gelöst; der Ordner selbst bleibt immer unberührt. Gespeichert wird
in `~/.config/gtk-3.0/bookmarks`; Zeilen, die nicht auf lokale Ordner zeigen, bleiben stehen. In Dateien umbenannte und
verschobene Ordner bleiben angeheftet, nicht vorhandene (abgezogener Stick) sind ausgeblendet und kommen von selbst wieder.
**Alternativen:** Eigene Nocta-Datei (verworfen: die Dateidialoge von GTK-Programmen wüssten nichts davon).
**Folgen:** Die Dateiauswahl für andere Apps zeigt die Ordner auch. KI-FILES-007.

## D-165 · 2026-12-25 · angenommen · X11-Fokus nur setzen, wenn er fehlt; Fensterlage zweimal melden
**Kontext:** In Java-Programmen (PokeRandoZX) klappten Auswahllisten auf, der angeklickte Eintrag wurde aber nicht
übernommen. Zwei Ursachen, beide mit einem Swing-Programm nachgestellt: (1) Jeder Klick setzte den X-Eingabefokus neu, auch
auf die Liste selbst. Java hält ihn in einem unsichtbaren Kindfenster, verlor ihn dadurch kurz und schloss die Liste. (2) Kam
die erste Lagemeldung (ConfigureNotify) zusammen mit dem Umhängen in den Rahmen an, verwarf Java sie, hielt das Fenster für
oben links und wertete Klicks in die Liste als Klicks daneben.
**Entscheidung:** Der X-Fokus wird nur gesetzt, wenn er nicht schon im Fenster oder einem Kind davon liegt. Ein Klick auf ein
Fenster mit override-redirect (Menü, Liste) lässt den Fokus beim Programm, ebenso das Schließen von Menüs und Tipps. Die Lage
wird 150 ms und 1 s nach dem Abbilden noch einmal gemeldet.
**Alternativen:** Als anderer Fenstermanager ausgeben, damit Java einen Sonderweg nimmt (verworfen: die Namen lösen in anderen
Programmen eigene Sonderwege aus).
**Folgen:** Vor dem Setzen des Fokus fragt der Compositor den X-Server ab und wartet kurz auf die Antwort.

## D-170 · 2026-12-25 · angenommen · Dateien wartet nie im Fenster; Passwortabfrage immer ganz oben
**Kontext:** Ein Klick auf das Windows-Laufwerk rief `udisksctl` auf und wartete bis zu 2 min im Oberflächen-Thread auf
die Passwortfrage. Der Dateimanager stand, und ein Klick auf ihn schob das Passwortfenster dahinter: Es sah nach einem
Absturz aus. Kopieren blockierte das Fenster genauso.
**Entscheidung:** lsblk, Einhängen und Auswerfen laufen asynchron (`Fs`, Antwort als Signal). Kopieren und Verschieben
macht ein Arbeits-Thread (`copy.cpp`): Balken, Abbrechen, Aufträge nacheinander. Halbe Dateien werden weggeräumt, das
Original geht erst nach fertiger Kopie weg, Btrfs teilt die Daten (FICLONE), auf Laufwerken unter /media gilt erst nach
`syncfs` als fertig. Der Compositor legt `nocta-polkit-agent` angeheftet in eine eigene Höhenstufe über allem, und nur
dieses Fenster darf sich ohne Eingabe nach vorn holen. Den Anlass formuliert der Agent für udisks2 und pkexec selbst.
**Alternativen:** Abfrage als Dialog des fragenden Fensters (verworfen: polkit nennt das Fenster nicht zuverlässig);
Passwort für interne Platten abschaffen (nicht Teil davon, Entscheidung des Nutzers).
**Folgen:** KI-FILES-010.

## D-174 · 2026-12-26 · angenommen · Penumbra: Schreib-App mit eigener Tinte
**Kontext:** Der Nutzer will auf dem Framework Laptop 12 mit Stift schreiben wie in Goodnotes, im Nocta-Look und mit lokalen
Dateien. Am wichtigsten ist der Handballen-Schutz.
**Entscheidung:** Eigene App `nocta-notes` (Qt/QML, `apps/notes`), angezeigter Name „Penumbra“.
- **Ablage:** Ein Notizbuch ist ein Ordner `*.nocta-notiz` unter Dokumente/Notizen mit einer CBOR-Datei je Seite und den eingefügten
  Bildern und PDFs. Ordner in der App sind Ordner auf der Platte. Geschrieben wird erst daneben, dann umbenannt.
- **Tinte:** Striche sind Punkte mit Druck in Millimetern, der Umriss entsteht beim Zeichnen je nach Stift. Fertige Seiten
  liegen als Kacheln bereit und werden in Nebenfäden gerechnet, nur der laufende Strich kommt je Bild neu.
- **Handballen:** Solange der Stift in der Nähe ist und kurz danach zählt kein Finger. Kam die Hand vor dem Stift, wird ihr
  Schubser zurückgenommen. Drei Berührungen auf einmal sind eine Hand, keine Geste. Ein Finger kurz nach dem Schreiben zählt
  doch, wenn er in den ersten 0,4 s einen Zentimeter weit wischt (oder zwei auseinandergehen); kommt der Stift gleich danach,
  wird auch das zurückgenommen. Eine liegende Hand sperrt die andere nicht.
- **Hintereinander:** Dritte Anordnung neben „neben-“ und „untereinander“ (Wunsch vom 1.1.2027, hochkant sind zwei halbe Blätter zu
  schmal). Beide sind gleich groß, das hintere schaut oben und rechts hervor. Sein Reiter oben holt es nach vorn: antippen
  oder wischen. Der Teiler, ganz über eine Seite gezogen, führt auch dorthin. Nur der Reiter wechselt, nicht der
  Rand rechts: Dort liegt die Hand.
- **Mehrere Notizbücher:** Bis zu sechs in einem Fenster (Wunsch vom 1.1.2027: mindestens vier). Offen nebeneinander teilen sie sich
  zwei Hälften, bei dreien ist das erste groß. Hintereinander hat ab dreien jedes einen Reiter an festem Platz. Dasselbe Notizbuch
  geht in einem Fenster mehrmals, in einem zweiten Penumbra nicht: Jedes schriebe die Seiten des anderen über. Eine Sperrdatei im
  Laufzeitordner verhindert das und gibt auch nach einem Absturz frei.
- **Zoomen:** Solange sich der Maßstab ändert, werden keine Kacheln gerechnet. Darunter liegt jede sichtbare Seite einmal ganz und
  grob. Das Glas der Leiste folgt dem Blatt höchstens 20-mal je Sekunde, und alles über seinem Grund wird nur einmal je Größe gemalt.
- **Über den Rand:** Bilder, Zettel, Würfel und Textfelder dürfen über das Blatt hinausragen und liegen dort auch über der Nachbarseite.
  Tinte zeigt sich außerhalb nur, wo so etwas unter ihr liegt. Zu welcher Seite etwas gehört, entscheidet seine Mitte. Beim
  Ausgeben als PDF oder PNG wird eine solche Seite größer, statt etwas abzuschneiden.
- **Scrollleiste:** Steht links, per Griff oder Einstellung auch rechts: Dort liegt bei Rechtshändern die Hand. Finger und Stift
  fassen nur den Griff an, daneben gehört die Berührung dem Blatt.
- **Stift:** Die untere Taste 0,18 s über dem Blatt halten schaltet auf Radieren, bis der Stift nach dem Radieren abhebt (Wunsch
  des Nutzers: Halten beim Radieren strengt an, bloßes Antippen soll nichts auslösen). Nochmal halten nimmt es zurück, nach 5 s
  ohne Stift verfällt es. Mit gedrückter Taste aufsetzen radiert sofort. Die obere (BTN_STYLUS) öffnet das Waffenrad.
- **Radierer:** Größe und Art gelten für Werkzeug und Stifttaste: nur unter dem Kreis, Teilstrich bis zur nächsten Kreuzung oder
  ganzer Strich.
- **Text:** Zeilenabstand und Grundlinie kommen vom Papier; unter dem Eingabefeld liegt dieselbe Satzberechnung wie im Blatt.
- **Glas:** Leiste, Waffenrad und kleine Menüs schweben über dem Blatt. Das Glas des Compositors gilt nur für ganze Fenster,
  deshalb rechnet `GlassItem` den Grund verkleinert auf dem Prozessor weich. Das geht auch ohne Grafikchip.
- **Stift im Compositor:** Unter dem schwebenden Stift liegt überall ein Glasring statt des Pfeils. Programme mit `tablet-v2`
  können ihn ausblenden; Penumbra zeichnet auf dem Blatt einen eigenen mit Farbe und Dicke des Stifts.
- **Vokabelkarten:** Getrennt wird zwischen den Zeilen dort, wo am wenigsten Tinte liegt, nicht stur an der Linie. Die Karte
  zeigt den Ausschnitt um das Wort.
- **Formen:** Gehaltene geschlossene Striche werden in bestpassende gerade Stücke zerlegt oder als Ellipse gelesen; die Zahl der
  Ecken entscheidet der Restfehler. Das fertige Ergebnis ist wieder ein gewöhnlicher Strich, Radierer und Lasso wirken wie sonst.
- **Zwei nebeneinander:** Jedes offene Notizbuch gibt es im Speicher genau einmal. Zeigen es zwei Flächen, teilen sie Inhalt und
  Verlauf; Ansicht, Seite und Kacheln hat jede für sich. Auch der laufende Strich erscheint sofort auf beiden. Die Werkzeugleiste
  schwebt nur über der Seite, in der gerade gearbeitet wird.
- **Pipette:** liest den gezeichneten Bildpunkt, also Tinte, Papier, Bilder und PDF gleichermaßen.
**Alternativen:** Xournal++ oder Rnote anpassen (verworfen: andere Oberfläche, Waffenrad, Vokabelkarten und Text auf Linien
hätten den Kern umgebaut); PDF als Speicherformat (verworfen: Striche ließen sich danach schlecht ändern).
**Folgen:** Neue Abhängigkeit `libpoppler-qt6-3t64`. KI-NOTES-001.

## D-231 · 2026-12-29 · angenommen · Offene Apps als Dia-Karussell für den Finger
**Kontext:** Der Nutzer will im Touch-Modus von unten hochwischen und halten und dann alle offenen Anwendungen wie in einem
Dia-Magazin sehen: im Kreis drehen, das mittlere hebt sich heraus und dreht sich um, die anderen bleiben am Rücken erkennbar.
Antippen öffnet, Hochschieben schließt.
**Entscheidung:** Der Compositor zeichnet ein Rundmagazin aus den laufenden Fensterinhalten.
- **Geste:** Beginnt der Finger höchstens 20 px über dem unteren Rand und kommt nach dem Hochwischen zur Ruhe (170 ms), öffnet
  sich das Karussell. Kurzes Hochwischen holt weiter ein verstecktes Dock. Jede andere Berührung am Rand geht nachträglich an die App.
- **Plätze:** Mindestens 24, freie Plätze füllen leere Dias. Das zuletzt benutzte Fenster steht vorn, die weiteren abwechselnd
  rechts und links daneben, damit die wichtigsten ohne Drehen zu sehen sind.
- **Schließen fragt die App:** Will sie vorher etwas wissen (ungespeichert), kommt das Dia nach 1,5 s zurück.
- **Zeichnen:** Jede Fläche ist ein eigenes Viereck, ein Shader rechnet vom Bildpunkt auf die Fläche zurück. Ohne Grafikkarte
  zeichnet dieselbe Rechnung auf dem Prozessor, mit begrenzter Auflösung.
**Alternativen:** Flache Kartenreihe wie bei Android (verworfen: nicht das gewünschte Bild); eigene Qt-Oberfläche (verworfen:
kommt nicht an laufende Fensterinhalte und nicht nahtlos aus der Geste heraus).
**Folgen:** Alt+Tab behält seine Karte. KI-INPUT-010.

**Nachtrag 2027-01-01:** Am Framework Laptop 12 ging es nicht auf: Halten verlangte Stillstand auf 9 px, dort 1,2 mm, und
Loslassen davor brach ab. Jetzt öffnet auch das Loslassen, sobald der Finger weit genug oben ist (11 % der Höhe, höchstens
18 mm). Ruhen darf 3 mm wandern, der Streifen unten ist 6 mm hoch. Maße in Millimetern, weil ein Finger überall gleich groß
ist. Über der Bildschirmtastatur bleibt es bei 20 px. Ist das Dock versteckt, holt ein schneller Wisch weiter das Dock.

## D-228 · 2026-12-29 · angenommen · Penumbra auch für Android, aus demselben Quelltext
**Kontext:** Der Nutzer will Penumbra als APK auf dem Galaxy Tab S10 Ultra und dem S26 Ultra.
**Entscheidung:** Qt für Android baut `apps/notes` unverändert mit; eigen sind nur die Ränder zum System.
- **Stift:** `PenumbraActivity` nimmt den Stift vor Qt entgegen. Qt meldet unter Android weder Nähe noch Schweben als
  Stift und lässt Zwischenpunkte weg; davon leben Handballen-Schutz und runde Bögen.
- **Eine Taste statt zwei:** Der S Pen hat nur eine. Angetippt ist sie die obere vom Laptop (Waffenrad), ab 0,18 s gehalten
  oder mit ihr aufgesetzt die untere (Radierer bis zum Abheben).
- **Ablage:** in den Daten der App, ohne jede Berechtigung. Beim Deinstallieren fragt Android, ob sie bleiben sollen.
- **Dateien:** rein und raus über den Auswahldialog von Android; „Öffnen mit“ und „Teilen“ legen ein Notizbuch an.
- **PDF und Ton:** Androids eigener PDF-Leser und AAudio statt Poppler und PipeWire.
- **Signatur:** Der Schlüssel liegt nicht im Repo, weil es öffentlich ist. Der Ablauf baut unsigniert.
**Alternativen:** Neu in Kotlin (verworfen: zwei Apps, die auseinanderlaufen); gemeinsamer Dokumente-Ordner (verworfen: bräuchte
Zugriff auf alle Dateien des Geräts).
**Folgen:** Neue Oberfläche in `apps/notes/qml` muss auch bei 412 Punkten Breite passen. KI-NOTES-003.

## D-179 · 2026-12-26 · angenommen · Große Registry als Datei mit Änderungsprotokoll
**Kontext:** Jede Änderung schrieb die ganze JSON-Datei neu (D-028). OneNotes Installer trägt tausende Werte ein, das dauerte
Minuten. Schrieben zwei Prozesse gleichzeitig, gewann der letzte, und die Änderung des anderen war weg.
**Entscheidung:** Ab 32 KB kommt jede Änderung als Zeile in ein Protokoll neben der Datei (`hklm.log`). Wird es lang, wandert
sein Inhalt in die JSON-Datei. Andere Prozesse lesen nur den neuen Teil. Eine Dateisperre lässt immer nur einen Prozess lesen
und ändern. Kleine Bestände stehen weiter ganz in der lesbaren JSON-Datei. Die Sperre gilt vom ersten Zugriff an und legt
dafür das Verzeichnis an (Nachtrag 2026-12-26: Vorher begannen mehrere Programme auf einer leeren Registry ohne Sperre).
**Alternativen:** SQLite (verworfen: große Abhängigkeit für eine einfache Ablage); ein eigener Registry-Dienst (verworfen:
noch ein Prozess, der laufen muss); erst beim Ende des Programms schreiben (verworfen: nach einem Absturz fehlt alles).
**Folgen:** Stirbt ein Prozess mitten beim Schreiben, bleibt höchstens die letzte Zeile unlesbar; sie wird übergangen. Ältere
Fassungen von Nocta kennen das Protokoll nicht.

## D-177 · 2026-12-26 · angenommen · Entfernte Aufrufe (RPC) auf eigenem Weg, mit Microsofts Beschreibung der Parameter
**Kontext:** Dienste von Windows-Programmen sprechen mit ihren Oberflächen über RPC, bei OneNote ist das der ganze
Installationsdienst. Die Programme bringen Beschreibungen ihrer Parameter mit (Formatketten von MIDL); das Verpacken und der
Weg zum anderen Prozess sind Sache des Systems.
**Entscheidung:**
- **Parameter:** Eine eigene Umsetzung liest die Formatketten so, wie Microsoft sie dokumentiert, und geht jeden Typ in drei
  Schritten durch: Höchstzahlen, Inhalt, dann alles hinter seinen Zeigern. Dieselbe Umsetzung packt, packt aus und gibt frei.
  Beim Auspacken wird immer kopiert, jede Länge vorher geprüft und mit den übrigen Parametern verglichen.
- **Weg:** Unix-Socket im Laufzeitordner des Benutzers, eigener Rahmen aus Schnittstelle, Prozedurnummer und Daten. Der Kernel
  nennt beiden Seiten den Benutzer der Gegenseite, andere Benutzer weist der Dienst ab. Damit gilt für jede Verbindung die
  höchste Schutzstufe, wie unter Windows bei ncalrpc. Netzprotokolle lehnt Nocta ab.
- **Stellvertretung:** RpcImpersonateClient gibt dem Thread ein eigenes Token desselben Benutzers. Mehr Benutzer gibt es nicht.
- **Fehler** kommen beim Aufrufer als Ausnahme an, wie dokumentiert.
**Alternativen:** Das Netzformat von Windows (DCE/RPC-Pakete) nachbauen (verworfen: Nocta redet nur mit sich selbst); Umsetzung
von Wine übernehmen (ausgeschlossen, siehe AGENTS.md); nur die Schnittstelle von Click-to-Run bedienen (verworfen: hilft sonst
keinem Programm).
**Folgen:** Neue Datentypen lassen sich einzeln ergänzen; ein unbekannter meldet sich mit Namen statt falsch übertragen zu
werden (KI-PE-085).

## D-176 · 2026-12-26 · angenommen · Unterschriebene Kabinette prüft Nocta nach eigener Rechnung
**Kontext:** Installer von Microsoft laden Kabinette (.cab) nach und nehmen sie nur mit gültiger Unterschrift. Das Format der
Kabinette ist beschrieben, wo darin eine Unterschrift steht und was sie abdeckt, nicht.
**Entscheidung:** Die Lage ist aus vier unterschriebenen Kabinetten von Microsoft abgeleitet und nachgerechnet: Das reservierte
Feld im Kopf ist 20 Bytes lang, bei Byte 44 steht der Anfang, bei 48 die Länge der Unterschrift. Die Prüfsumme deckt alles ab
außer der Prüfsumme des Kopfes (Bytes 4 bis 7), der Stelle, wo Lage und Länge der Unterschrift stehen (34 bis 55), und der
Unterschrift selbst. Sie muss am Ende der Datei stehen, dahinter darf nichts folgen. Alles andere gilt als nicht unterschrieben.
**Alternativen:** Kabinette ungeprüft durchlassen (ausgeschlossen: Prüfungen werden nie vorgetäuscht); fremden Code
übernehmen (ausgeschlossen, siehe AGENTS.md).
**Folgen:** Ein Irrtum über die Lage lässt eine echte Unterschrift durchfallen, aber keine falsche bestehen: Ohne passende
Prüfsumme und Kette zu einer vertrauten Wurzel ist nichts gültig. KI-PE-037, KI-PE-075.

## D-175 · 2026-12-26 · angenommen · Penumbra rechnet und würfelt aus der Handschrift
**Kontext:** Der Nutzer will im D&D-Heft Lebenspunkte und Würfe direkt hinschreiben: „291×1=“, „<198-8=>“, „102+x=9“,
„2d6+3+1d8+1d4+15=“.
**Entscheidung:**
- **Lesen auf dem Gerät:** Ein kleines eigenes Netz (`symbols.net`, 60 KB, `training/train.py`) benennt Zeichen, eine Suche
  entscheidet, welche Striche zusammengehören. Gelernt aus MNIST, freien Handschrift-Fonts und eigenen Vorlagen für deutsche
  Schreibweisen (1 mit Aufstrich, 7 mit Querstrich). Gerechnet wird nur, wenn die ganze Zeile Sinn ergibt; mitten in einer
  Zahl fängt keine Rechnung an.
- **Ausfüllen:** 0,65 s nach dem „=“ steht das Ergebnis in der Tinte der Rechnung daneben. `<…=>` wird ganz ersetzt, auch
  wenn rechts daneben etwas steht; ohne Klammern bleibt das Ergebnis dort aus. Ein Schild sagt kurz, was gelesen wurde, und lässt es ändern. Jeder Schritt ist ein Rückgängig.
- **Gleichungen:** bis x², x darf im Nenner stehen. Steht etwa eine Sekunde nach dem letzten Strich eine lösbare Gleichung da,
  zeigt das Schild die Lösung; hingeschrieben wird sie erst auf Antippen, denn es könnte noch eine Ziffer folgen. Halten auf dem
  „=“ öffnet weiter die Karte.
- **Kommas** erkennt die Lage, nicht das Netz: Ein langes, schräges Komma sieht für sich aus wie 1 oder /. Es beginnt um die
  Mitte der Ziffer daneben und reicht unter die Zeile. Das Ergebnis steht mit Komma oder Punkt da wie in der Rechnung, sonst
  wie zuletzt geschrieben; die Systemsprache zählt nur, solange noch nichts davon bekannt ist.
- **Brüche, Wurzeln, Hochzahlen** (`formula.cpp`): Bruchstrich und Wurzel erkennt die Form des Strichs, nicht das Netz. Was
  darüber, darunter oder hochgestellt steht, wird für sich gelesen und kommt als ein Zeichen in die Zeile zurück. sin, cos,
  tan, ln und log lernt das Netz als ganze Wörter, einzelne Buchstaben gäben Verwechslungen (s und 5, l und 1). Winkel in
  Grad (Nutzer, 2026-12-26). Eine ganze Zahl direkt vor einem echten Bruch ist eine gemischte Zahl, 2¾ also 2 + 3/4.
- **Würfel:** Zufall aus `getrandom`, Werte über dem letzten vollen Vielfachen werden verworfen, sonst kämen kleine Zahlen
  öfter. Der Wurf ist ein Element auf der Seite mit Summe und jedem Würfel; Antippen wirft neu.
**Alternativen:** Tesseract oder fertige Mathe-Erkenner (verworfen: groß, lesen Bilder statt Striche); Dienst im Netz (verworfen:
Notizen bleiben auf dem Gerät).
**Folgen:** KI-NOTES-002.

## D-166 · 2026-12-26 · angenommen · „Öffnen mit“ und „Ausführen“ im Dateimanager
**Kontext:** Dateien öffnete nur die Standard-App; ein anderes Programm ließ sich nicht wählen, und Skripte oder
Java-Programme waren gar nicht zu starten.
**Entscheidung:** Rechtsklick → „Öffnen mit …“ zeigt passende Programme zuerst, dann alle anderen, die Dateien annehmen
(auch über nocta-run installierte Windows-Programme; sie bekommen einen Pfad auf Laufwerk Z:). „Immer damit öffnen“
schreibt in `~/.config/mimeapps.list`. Der Doppelklick nutzt dieselbe Zuordnung statt xdg-open und fragt, wenn keine App
passt. „Ausführen“ gibt es für Skripte, .jar, .bat/.cmd und Linux-Programme, nur im Menü: im Terminal, im Ordner der Datei
(`/usr/lib/nocta/run-file`); fehlt Java, bietet es die Installation an. Einträge mit NoDisplay (Python, Java) stehen zur
Wahl, werden aber nie von allein Standard, sonst liefe die Datei beim Doppelklick los.
**Alternativen:** Beim Doppelklick fragen, ob ausgeführt werden soll (verworfen: ein Klick zu viel daneben, und fremder Code
läuft); Java fest mitliefern (verworfen: groß, die meisten brauchen es nie).
**Folgen:** KI-FILES-006.

## D-169 · 2026-12-26 · angenommen · Dateien auf dem Desktop
**Kontext:** Der Desktop zeigte nur Widgets. Der Nutzer will die Dateien aus dem Ordner „Schreibtisch“ dort sehen, mit
Auswahlrahmen, Strg, Umschalt, Ziehen und Rechtsklick wie unter Windows.
**Entscheidung:** `nocta-widgets` zeichnet sie (files.rs, Logik in `nocta_shell::deskfiles`), weil es schon den Rechtsklick
auf den freien Desktop bedient. Eine Fläche `nocta-files` (Ebene „Background“, ohne Glas) liegt über dem Hauptbildschirm,
aber nur, wenn es Dateien gibt; neu gezeichnet wird nur der geänderte Ausschnitt. Plätze stehen in
`~/.config/nocta/desktop-icons`, neue Dateien füllen freie Zellen spaltenweise, unter Widgets liegt nichts. Ziehen auf dem
Desktop ändert den Platz, auf einen Ordner verschiebt es, sonst gelten die Regeln aus D-138. Kopieren überschreibt nie,
Löschen geht nur in den Papierkorb. Starter laufen nur mit Ausführrecht, sonst könnte ein Download sich als App tarnen.
Beim Umbenennen hält die Fläche die Tastatur, das erlaubt der Compositor unter Fenstern nur ihr. Das Menü des freien
Desktops beginnt mit den Dateien, die Widgets stehen eine Ebene tiefer. Geöffnet wird über `nocta-files --open`, also mit
derselben Zuordnung wie im Dateimanager (D-166).
**Nachtrag 2026-12-27:** Den Rahmen gibt es auch ohne Dateien und auf jedem Bildschirm. Dort fängt `nocta-desktop` die Maus;
eine Fläche `nocta-files` ohne Eingaben zeichnet ihn und besteht nur, solange gezogen wird.
**Alternativen:** Fenster von `nocta-files` (Qt) als Desktop (verworfen: LayerShellQt gibt es für das Qt der Bauumgebung
nicht); eine Fläche je Symbol (verworfen: kein Auswahlrahmen darüber).
**Folgen:** KI-FILES-009.

## D-167 · 2026-12-26 · angenommen · Ton mit Echtzeit-Vorrang über rtkit, Startwerte für Azahar
**Kontext:** Am Haupt-PC (RTX 5070 Ti) brach der 3DS-Emulator Azahar mit „OpenGL shared contexts are not supported“ ab,
danach knackte sein Ton leicht. Zur Meldung: Qt gibt unter Wayland mit NVIDIA-Treiber kein OpenGL in mehreren Threads frei
(QTBUG-95817), Azahar verlangt es (azahar-emu/azahar#1462). Zum Ton: PipeWire bekam in Nocta keinen Echtzeit-Vorrang. Die
Grenze `rtprio 1` (D-139) liegt unter PipeWires Minimum 11, und rtkit fehlte, weil es nur eine Empfehlung von pipewire-bin ist.
**Entscheidung:** rtkit gehört ins Abbild und ins Paket nocta-desktop. `/usr/lib/nocta/app-defaults` legt nach der
Installation von Azahar über das App-Center eine Einstellungsdatei mit Vulkan an, nur mit NVIDIA-Treiber und nur, wenn es
noch keine gibt.
**Alternativen:** `rtprio` für alle erhöhen (verworfen: jedes Programm könnte das System blockieren); Azahar über Xwayland
(verworfen: Umweg auch für Vulkan); `QT_OPENGL_NO_SANITY_CHECK=1` (verworfen: schaltet Qts Schutz vor Hängern auf NVIDIA ab).
**Folgen:** KI-AUDIO-003.

## D-172 · 2026-12-26 · angenommen · Direct2D und Direct3D 10 malt zuerst der Prozessor
**Kontext:** OneNote und andere Office-Programme malen ihre Oberfläche mit Direct2D auf einem Direct3D-10.1-Gerät. Finden
sie keine Grafikkarte, verlangen sie von selbst das Software-Gerät von Windows (WARP).
**Entscheidung:** Nocta-pe meldet ehrlich keine Grafikkarte und stellt genau dieses Software-Gerät selbst: eigener
Shader-Ausführer, eigener Dreiecksmaler, eigenes Direct2D mit Kantenglättung nach Flächendeckung. Striche rechnet
`tiny-skia-path`, JPEG und GIF lesen `zune-jpeg` und `gif`. Grundlage sind Microsofts Dokumentation und Metadaten.
**Alternativen:** Gleich über Vulkan malen (später: braucht dieselbe Schnittstelle, ist ohne Grafikkarte nicht prüfbar);
Direct2D auf GDI+ aufsetzen (verworfen: keine Ebenen, keine Verläufe, falsche Kanten); Wine oder DXVK (ausgeschlossen).
**Folgen:** Reicht für Oberflächen, nicht für Spiele. KI-PE-077, KI-PE-078.

## D-173 · 2026-12-26 · angenommen · Textsatz von DirectWrite mit rustybuzz und eigenem Umbruch
**Kontext:** Oberflächen auf Direct2D überlassen DirectWrite den ganzen Satz: Umbruch, Ausrichtung, Kürzung, Treffer.
**Entscheidung:** Zeichen formt `rustybuzz` (steckt schon in Noctas eigener Textausgabe), Schreibrichtung und
Umbruchstellen kommen aus `unicode-bidi` und `unicode-linebreak`, Zeilenbau, Ausrichtung, Kürzung und Trefferprüfung sind
eigener Code nach Microsofts Dokumentation. Direct2D malt über denselben Weg wie ein Programm: einen IDWriteTextRenderer.
**Alternativen:** `cosmic-text` (verworfen: kennt weder eingebettete Objekte noch die Einheiten und Maße, die
DirectWrite herausgibt); GDI-Textausgabe (verworfen: ganze Bildpunkte, kein Formen).
**Folgen:** KI-PE-054.

## D-177 · 2026-12-26 · angenommen · Bildschirmfoto-Knopf im umgeklappten Laptop
**Kontext:** Umgeklappt gibt es keine Tasten für Super+Umschalt+S. Der Nutzer will dann oben ein Symbol und die Aufnahme
mit Finger oder Stift machen.
**Entscheidung:** Neuer Baustein „Bildschirmfoto“ in der Leiste, zu sehen nur im Tablet-Modus. Bestehende Belegungen
bekommen ihn einmal ganz links im rechten Bereich dazu (`v=3`), danach lässt er sich wie jeder andere verschieben oder
entfernen. Er öffnet dieselbe Auswahl wie das Kürzel. `nocta-shot` nimmt echte Berührungen an: Die Übersetzung in
Mausereignisse hätte einen ruhenden Finger als Rechtsklick gewertet und damit abgebrochen. Während des Fotos wartet das
automatische Drehen, und der Knopf der Bildschirmtastatur verschwindet, auch vom Bild.
**Alternativen:** Knopf immer zeigen (verworfen: mit Tastatur unnötig); schwebender Knopf (verdeckt Inhalt).
**Folgen:** Hängt am Umklapp-Schalter des Geräts (KI-INPUT-003).

## D-178 · 2026-12-26 · angenommen · Tastaturknopf verschiebbar, Handballen löst ihn nicht aus
**Kontext:** Beim Schreiben mit dem Stift liegt die Hand auf dem Knopf der Bildschirmtastatur und öffnet sie ständig.
**Entscheidung:** Der Knopf lässt sich mit Finger oder Stift an jede Stelle ziehen; gemerkt wird der Platz als Anteil des
Bildschirms (`button=` in `~/.config/nocta/touch`), er gilt also auch nach dem Drehen. Geöffnet wird erst beim Loslassen.
Finger zählen auf dem Knopf nicht, solange der Stift da ist und vier Sekunden danach (der Knopf ist dann blasser), ebenso
wenig, wenn sie liegen bleiben oder ein zweiter Finger dazukommt. Der Stift selbst darf ihn immer antippen.
**Alternativen:** Größe der Auflagefläche auswerten (libinput gibt sie nicht weiter); Knopf beim Schreiben ganz
ausblenden (verworfen: Text mitten in einer Notiz tippen ginge nicht mehr).
**Folgen:** Liegt die Hand kurz auf, bevor je ein Stift in der Nähe war, zählt sie weiter als Finger.

## D-180 · 2026-12-26 · angenommen · Eigener Planer für Windows-Aufgaben
**Kontext:** Installer legen Aufgaben mit `schtasks` an und brechen ohne es ab, zum Beispiel der von Office. Eine
angelegte Aufgabe muss auch wirklich laufen, sonst wäre die Erfolgsmeldung gelogen.
**Entscheidung:** Aufgaben liegen wie unter Windows als XML in `C:\Windows\System32\Tasks`. `nocta-run --tasks` startet sie:
ein kleiner Prozess der Sitzung, der jede Minute nachsieht und endet, sobald es keine Aufgabe mehr gibt. Die Sitzung
startet ihn beim Anmelden, `schtasks` beim Anlegen. Jeder Lauf ist eine eigene Prozessgruppe, damit `/end` ihn beenden kann.
Letzter Lauf und Ergebnis stehen in `tasks.json` neben der Registry.
**Alternativen:** Ein systemd-Timer je Aufgabe (verworfen: Wiederholungen, „jede zweite Woche“ und Enddaten lassen sich
dort nicht ausdrücken, und die Einträge überleben das Löschen von Laufwerk C:); nur ablegen, ohne zu starten (gelogen).
**Folgen:** KI-PE-088.

## D-181 · 2026-12-26 · angenommen · Paketordner VFS liegt über den Systemordnern
**Kontext:** Office und MSIX-Pakete legen Dateien im eigenen Ordner `VFS` ab und suchen sie danach unter
`C:\Program Files\Common Files` oder `C:\Windows\System32`. Unter Windows leitet ein Filter die Dateizugriffe um; bei Office
biegt eine mitgelieferte DLL dafür Funktionen von ntdll um. Bei Nocta gehen Dateizugriffe nicht durch ntdll.
**Entscheidung:** Nocta macht es beim Übersetzen der Pfade selbst, nach Microsofts Tabelle „Packaged VFS locations“. Es gilt nur
für Programme, deren EXE in einem Paket liegt. Dateien des Pakets gehen vor, Ordner zeigen beides, Neues landet im echten Ordner.
**Alternativen:** Alle Dateifunktionen durch die eigenen Nt-Funktionen leiten, damit die DLL von Office sie umbiegen kann
(verworfen: großer Umbau, hilft MSIX nicht); Dateien beim Einrichten kopieren (verworfen: Updates träfen die Kopien nicht).
**Nachtrag 2026-12-27:** Der Windows Installer sieht immer die echten Systemordner, auch wenn ihn ein Programm aus einem Paket
aufruft (`paths::to_unix_real`). Unter Windows ist er ein eigener Dienst außerhalb des Pakets.

## D-190 · 2026-12-26 · angenommen · Windows-Zeigerpakete einlesen, Hände einzeln tauschbar
**Kontext:** Der Nutzer will die Handschuh-Hände vom Mac aus einem Windows-Zeigerpaket, sein Nocta-Pfeil soll bleiben. Die README
des Pakets nennt zugleich MIT und Apples Nutzungsvertrag, die Bilder gehören deshalb nicht in dieses öffentliche Repo.
**Entscheidung:** Nocta liefert keine fremden Bilder mit, sondern liest `.cur`-Pakete (ZIP oder ausgepackt) auf dem Gerät ein und
legt sie als XCursor-Theme des Benutzers ab. `hands=` in `~/.config/nocta/pointer` nimmt nur Link-, offene und greifende Hand
daraus; dieselben Bilder kommen in das Theme „nocta-zeiger“ des Benutzers, damit Apps mit eigenen Zeigerbildern sie auch zeigen.
Eingelesen wird in einem eigenen Prozess, nicht im Compositor. Liegt der Klickpunkt eines Pakets in einer leeren Ecke, rückt er
auf die Fingerspitze.
**Alternativen:** Die Hände im Mac-Stil selbst zeichnen (verworfen: der Nutzer will genau diese Bilder); das Paket beilegen
(verworfen: Lizenz unklar).
**Folgen:** Animierte Zeiger (`.ani`) werden nicht übernommen, dort zeichnet Nocta weiter selbst.

## D-230 · 2026-12-29 · angenommen · Jeder Zeiger einzeln wählbar, mit jeder Datei
**Kontext:** Im Paket des Nutzers stecken mehrere Hände in zwölf Fassungen. Er will genau die Datei aussuchen, die er haben will,
und zwar für jeden Zeiger, auch quer (eine Hand als Textzeiger).
**Entscheidung:** Statt `hands=` steht je Rolle eine Zeile `role.NAME=QUELLE` in `~/.config/nocta/pointer`; die Quelle ist ein
Nocta-Zeiger, einer aus einem installierten Theme oder eine Datei aus einem eingefügten Paket. Beim Einfügen bleiben alle Dateien
aller Fassungen erhalten (`icons/PAKET/nocta/`), auch animierte (`.ani`), jeweils nur das größte Bild. Daraus rechnet Nocta für
Zoom und Zeigergröße genau die nötige Pixelgröße, kleinere Bilder aus dem Paket kommen nicht vor. `hands=` aus D-190 wird übernommen.
Die Auswahl zeigt Bilder (`nocta-ctl cursor-list`, Vorschauen im Cache), ein Klick gilt sofort.
**Alternativen:** Nur ganze Themes je Rolle (verworfen: die Datei lässt sich dann nicht wählen).
**Folgen:** Vor dieser Fassung eingefügte Pakete enthalten nur eine Fassung; für alle Dateien das ZIP noch einmal einfügen. Apps, die
ihre Zeigerbilder selbst laden, sehen Änderungen nach ihrem nächsten Start.

## D-197 · 2026-12-27 · angenommen · Terminal-Einstellungen, Strg+C nach Auswahl, Aliase ab Werk
Wunsch des Nutzers: Tab-Leiste ab Werk ausgeklappt, darin ein Zahnrad, eigene Tasten im Terminal
(Strg+C statt Strg+Umschalt+C) und die Alias-Datei samt fertigen Aliasen.
- Die Seite liegt in der Einstellungen-App, das Zahnrad öffnet sie dort. Ein zweites
  Einstellungsfenster im Terminal hätte Bedienelemente doppelt gebraucht.
- Strg+C kopiert nur mit Auswahl und hebt sie dabei auf; ohne Auswahl bekommt das Programm die Taste.
  So bleibt Abbrechen erhalten. Strg+V fügt immer ein. Die Fassungen mit Umschalt gelten weiter.
- Selbst belegte Tasten gewinnen gegen Vorgaben anderer Aktionen. Zeichen ohne Strg, Alt oder Super
  werden abgelehnt, weil man sie zum Tippen braucht.
- Aliase stehen in einer eigenen Datei (`conf.d/aliases.fish`, `~/.bash_aliases`), die die Shell von
  selbst liest. Aliase aus `config.fish` und `.bashrc` erscheinen mit und werden dort geändert.
- Ab Werk: `..` bis zu 17 Punkten (1 bis 16 Ordner hoch, je ein einziges `cd`, damit `cd -`
  zurückführt), `ll`, `la`. Sie kommen beim ersten Start einmalig in die Datei des Benutzers, nie über
  etwas Eigenes. Der Merker `aliases=added` sorgt dafür, dass Gelöschtes gelöscht bleibt. Eine
  systemweite Datei wäre einfacher, ließe sich aber weder ansehen noch löschen.
- Nachtrag 2026-12-28 (Wunsch): Der Speicherort der Alias-Datei steht mit vollem Pfad da. Klick öffnet sie, der Pfad lässt sich
  markieren oder per Knopf kopieren. „Im Terminal öffnen“ zeigt sie in einem neuen Fenster mit nano, das in jedem Abbild liegt.

## D-192 · 2026-12-27 · angenommen · Nachfrage, wenn ein Programm nicht mehr reagiert
**Kontext:** Hängt ein Spiel im Vollbild, soll eine Meldung zur Wahl stellen: warten, neu starten oder schließen.
**Entscheidung:** Der Compositor fragt das Fenster mit dem Fokus alle 3 Sekunden an (`xdg_wm_base.ping`, `_NET_WM_PING`; Wine
und Proton antworten darauf, solange das Spiel seine Nachrichten abholt). Weil Spiele beim Laden oft lange nicht antworten,
zählen auch neue Bilder, Rechenzeit und gelesene Daten: Steht alles still, kommt die Frage nach 12 Sekunden, rechnet oder lädt
das Programm, erst nach 60. Kommen noch Bilder, kommt sie nicht. Nach „Warten“ ist zwei Minuten Ruhe. Die Karte zeichnet der
Compositor, damit sie über dem Vollbild liegt; meldet sich das Programm, geht sie weg. Bei Steam-Spielen endet der ganze Zweig
unter Steams `reaper`, neu gestartet wird über `steam://rungameid/`. Sonst endet nur der Prozess des Fensters und startet mit
denselben Argumenten. Den Prozess nennt bei X11 der X-Server (X-Resource), weil `_NET_WM_PID` in Containern falsch ist.
**Alternativen:** Nur die fehlende Antwort werten (verworfen: Fehlalarm bei jedem Ladebildschirm); ein eigenes Programm für
die Meldung (verworfen: läge unter dem Vollbild und bräuchte Tastatur und Zeiger, die das Spiel festhält).
**Folgen:** KI-GAME-003.

## D-182 · 2026-12-26 · angenommen · Anzeigen lösen keine WLAN-Suche aus
**Kontext:** Am Framework 12 kam das WLAN oft lange nicht zustande, die Einstellungen meldeten zeitweise „nmcli nicht gefunden“
und „nocta-ctl nicht erreichbar“. `nmcli dev wifi` sucht ohne weitere Angabe neu, sobald die letzte Suche 30 Sekunden her ist,
und wartet auf das Ergebnis. Die Leiste rief das alle 2 Sekunden auf: Die Karte suchte also ständig, und `nocta-ctl state` stand
so lange, während die Einstellungen nach 3 Sekunden aufgeben.
**Entscheidung:** Leiste, Kontrollzentrum und `nocta-ctl state` lesen nur, was NetworkManager schon weiß (`--rescan no`). Gesucht
wird auf der offenen Netzwerkseite und auf Knopfdruck. Die Seite zeigt zuerst den bekannten Stand und sucht danach. Der
Fehlerbericht enthält das WLAN (Karte, Zustand, Protokoll) ohne Netznamen, Adressen und Passwörter.
**Folgen:** Den Namen des verbundenen Netzes kennt NetworkManager ohne Suche. Ob damit am Gerät jeder Aussetzer weg ist, ist offen
(KI-NET-002).

## D-183 · 2026-12-26 · angenommen · Nocta hält das WLAN verbunden, „bestes“ über Vorränge
**Kontext:** Der Nutzer will, dass sich das WLAN von selbst wieder verbindet, wahlweise mit dem zuletzt benutzten oder dem besten
Netz, je Netz abschaltbar. NetworkManager gibt nach vier Fehlversuchen für Minuten auf, nach einer abgelehnten Anmeldung ganz.
**Entscheidung:** Die Leiste sieht alle 5 Sekunden nach. Steht die Karte 20 Sekunden ohne Verbindung da, verbindet sie neu, mit
wachsenden Abständen bis 5 Minuten; nach „Trennen“ nicht. „Zuletzt benutzt“ ist das Verhalten von NetworkManager. Für „bestes“
schreibt Nocta den Vorrang (1 bis 11) nach Signalstärke in die Profile, nur bei deutlichem Unterschied. Von Hand gesetzte
Vorränge bleiben. Eine stehende Verbindung wird nie gewechselt. Passwort und QR-Code gibt es erst auf Knopfdruck. Den NAT-Typ
erfährt man nur über Server im Internet, deshalb fragt Nocta sie erst auf Knopfdruck und nennt sie vorher (STUN, zwei Betreiber).
**Alternativen:** `autoconnect-retries=0` (verworfen: versucht es ohne Pause und hilft nach einer abgelehnten Anmeldung nicht);
bei stärkerem Netz umschalten (verworfen: jede Umschaltung unterbricht Anrufe und Downloads).
**Folgen:** Neue Abhängigkeit `qrcodegen` (MIT, ohne weitere Abhängigkeiten).

## D-195 · 2026-12-27 · angenommen · Eigenschaften, ganze Dateinamen, wählbare Speicherorte
**Kontext:** In Dateien endeten lange Namen mit „…“ und ließen sich nirgends ganz lesen, auch das Datum eines
Fehlerberichts nicht. „Eigenschaften“ fehlte, und Bildschirmfotos und Berichte lagen fest in Bilder und Dokumente.
**Entscheidung:** Der Name klappt aus, wenn die Datei allein ausgewählt ist oder der Zeiger kurz darauf ruht; auf dem
Desktop beim Auswählen. Die Kachel liegt dann über den Nachbarn, das Raster bleibt stehen. „Eigenschaften“ (Alt+Eingabe)
ist eine Karte im Fenster; Ordner zählt ein eigener Thread, der Verknüpfungen nicht folgt und auf dem Laufwerk bleibt.
Speicherorte stehen in `~/.config/nocta/save-folders`, gelesen nur über `nocta-ctl folders`. Fehlt der gewählte Ordner
gerade (Stick abgezogen), wird in den üblichen gespeichert statt gar nicht.
**Alternativen:** Höhere Zeilen für alle (verschwendet Platz bei kurzen Namen); XDG-Ordner umbiegen (träfe jede App).
**Folgen:** Neue Dinge, die Nocta selbst speichert, bekommen einen Schlüssel in `savedirs.rs`.

## D-210 · 2026-12-27 · angenommen · Bildschirmfoto als PNG, JPEG oder GIF, letzte Aufnahmeart bleibt gewählt
**Kontext:** Der Nutzer will rechts in der Aufnahmeleiste zwischen PNG, JPEG und GIF wählen, beim GIF auch die Dauer, und die
Vorauswahl in den Einstellungen festlegen. Außerdem soll die zuletzt benutzte Aufnahmeart beim nächsten Foto gewählt sein.
**Entscheidung:** Format und Dauer gelten für dieses eine Foto, jedes neue beginnt mit der Vorgabe aus „System →
Bildschirmfotos“ (`~/.config/nocta/screenshot`, ab Werk PNG und 5 Sekunden). Die Aufnahmeart merkt sich nocta-shot selbst
(`~/.local/state/nocta/screenshot-mode`), aber nur nach einem gemachten Foto. „Ganzer Bildschirm“ und „Alle“ lösen beim
Anklicken des Knopfs sofort aus, vorausgewählt erst mit Klick oder Enter.
Beim GIF endet das Standbild (D-103) nach der Auswahl. nocta-shot holt etwa zwölf Bilder je Sekunde über grim und schreibt nur
geänderte Pixel, je Bild mit eigener Palette. Rahmen, Restzeit und Stopp liegen im Namensraum `recorder`, den der Compositor bei
Aufnahmen weglässt. Dasselbe Kürzel beendet die Aufnahme ebenfalls. Grenzen: 30 Sekunden, Fläche wie 1920×1080 (Größeres wird
verkleinert). In die Zwischenablage kommt beim JPEG das PNG, weil Programme meist nur das einfügen, beim GIF die Datei. Die
Druck-Taste folgt der Vorgabe, macht bei GIF aber ein PNG: Ein Tastendruck soll keine Aufnahme starten.
**Alternativen:** wf-recorder und ffmpeg (verworfen: große Pakete, zwei Schritte bis zum GIF); Format wie die Aufnahmeart merken
(verworfen: dafür wünscht sich der Nutzer die Einstellung).
**Folgen:** KI-SHOT-001.

## D-202 · 2026-12-27 · angenommen · Aufnahmen auch als WebP
**Kontext:** GIF kann nur 255 Farben je Bild. Der Nutzer will daneben ein besseres Format; MP4 wurde angeboten, gewählt hat er WebP.
**Entscheidung:** WebP steht als viertes Format in Leiste und Einstellungen und verhält sich wie GIF (Dauer, Endlosschleife,
Stopp, Zwischenablage; ergänzt D-210). Von jedem Bild kommt nur das geänderte Rechteck in die Datei, ohne Verlust, solange das
höchstens ein Byte je Punkt braucht, sonst mit Güte 90. Gepackt wird mit libwebp (Paket `webp`, wird mitgebaut) auf mehreren
Kernen, die Hülle für die Animation schreibt Nocta selbst.
**Alternativen:** Animationsteil von libwebp (verworfen: ein Kern, gemessen rund 300 ms je bewegtem 1920×1080-Bild, zu langsam
für zwölf Bilder je Sekunde); immer ohne Verlust (verworfen: Videos rund siebenmal so groß).
**Folgen:** Nicht jedes fremde Programm spielt WebP ab, GIF bleibt deshalb.

## D-226 · 2026-12-29 · angenommen · Dateien: Tabs waagerecht, ein Raster für alle
**Kontext:** Mehrere Ordner in einem Fenster, wie im Browser. Der Nutzer will keine senkrechten Tabs.
**Entscheidung:** Leiste über der Werkzeugleiste, erst ab dem zweiten Tab. Neu mit Strg+T, Mittelklick oder „In neuem Tab
öffnen“, weiter mit Strg+Tab, zu mit Strg+W oder ×. Ein Tab im Hintergrund ist nur ein gemerkter Stand (Ordner, Verlauf,
Auswahl, Filter, Rollstand); Raster, Modell und Kopieraufträge gibt es einmal je Fenster. Dateien auf einen Tab ziehen legt
in seinen Ordner ab, kurz darüber stehen bleiben wechselt hin.
**Alternativen:** Ein Raster je Tab (Speicher und Ordnerüberwachung mal Anzahl); Leiste immer zeigen (kostet Höhe, auch
wenn niemand Tabs nutzt).
**Folgen:** Was sich ein Tab merken soll, gehört in `keepTab()` und `loadTab()`. Tabs überleben das Schließen nicht (KI-FILES-014).

## D-225 · 2026-12-29 · angenommen · Dateien: ZIP, Vorschaubilder, Liste, zuletzt geöffnet
**Kontext:** Archive ließen sich nur über lxqt-archiver öffnen, Fotos sahen alle gleich aus, es gab nur Kacheln.
**Entscheidung:** Packen und Entpacken macht libarchive im Programm selbst, in der Warteschlange von Kopieren mit demselben
Balken und Abbrechen. Alles entsteht versteckt daneben und bekommt erst fertig seinen Namen, nie über Vorhandenem. Einträge,
die aus dem Zielordner hinausführen, werden nicht geschrieben. Ein einzelnes Ding landet direkt im Ordner, mehrere in einem
neuen mit dem Namen des Archivs. Vorschaubilder liest Qt, Videos und unbekannte Bildarten `ffmpeg`; sie liegen im
gemeinsamen Zwischenspeicher `~/.cache/thumbnails`. Die Liste ist dasselbe Raster mit einer Spalte, damit Auswahl, Ziehen und
Umbenennen überall gleich sind; die Wahl gilt für alle Ordner. „Geöffnet“ führt Dateien selbst Buch
(`~/.local/share/nocta/files-opened`) und liest dazu die Liste der GTK-Programme; nie Geöffnetes steht immer hinten.
**Alternativen:** `unzip`/`7z`/`bsdtar` aufrufen (kein verlässlicher Fortschritt, Fehlertexte raten); Zugriffszeit für
„Geöffnet“ (Linux schreibt sie höchstens täglich, Vorschaubilder ändern sie); eigene ListView (zweite Auswahl- und Ziehlogik).
**Folgen:** Neue Abhängigkeit libarchive13t64, zum Bauen libarchive-dev. Grenzen: KI-FILES-013.

## D-201 · 2026-12-27 · angenommen · Dateien: Neuestes oben, Sortieren und Filtern
**Kontext:** Dateien ordnete fest nach Namen. Neue Dateien landeten irgendwo, der neueste Fehlerbericht war nicht zu finden.
**Entscheidung:** Ab Werk steht oben, was zuletzt in den Ordner kam, Ordner und Dateien gemischt. Maßgeblich ist die
Statuszeit (ctime): Kopieren, Herunterladen, Verschieben, Umbenennen und Schreiben setzen sie, auch wenn eine Kopie ihr altes
Änderungsdatum behält. Dazu Sortieren nach Geändert, Name, Größe und Dateityp, je Ordner gemerkt in
`~/.config/nocta/files-sort`; „Ordner zuerst“ gilt für alle Ordner und nur nach Datum, sonst stehen Ordner immer vorn. Filter
nach Name, Art, Endung und Alter zeigt eine Leiste mit „Alles zeigen“; sie werden nie gespeichert, und was sie verbergen, ist
nie ausgewählt. Die Dateiauswahl anderer Apps nutzt dasselbe Modell (`apps/files/fileview.cpp`).
**Alternativen:** Änderungsdatum (kopierte alte Dateien landen unten); Erstellzeit (bleibt beim Verschieben alt); eigene
Liste der Ankunftszeiten (kennt nur, was bei offenem Fenster geschieht).
**Folgen:** Auch wer eine alte Datei umbenennt oder ihre Rechte ändert, holt sie nach oben (KI-FILES-012).

## D-188 · 2026-12-26 · angenommen · Fenstervorschau am Dock: Rahmen vom Dock, Bilder vom Compositor
**Kontext:** Steht der Zeiger auf einer laufenden App, sollen ihre Fenster zu sehen sein. Das Dock ist ein eigener Prozess
und kennt keine Fensterinhalte.
**Entscheidung:** Das Dock zeichnet Kachel, Titel und × in eine eigene Fläche und behandelt den Zeiger. Per IPC
`dock_preview` meldet es, welches Fenster in welches Feld gehört; der Compositor legt die Live-Bilder darüber. Fenster haben
dafür eine Kennung (`id` in `windows`), `activate_window` und `close_window` nehmen sie an.
**Alternativen:** Bilder über ext-image-copy-capture ins Dock holen (verworfen: jedes Bild würde kopiert, und das Dock sähe
alle Fensterinhalte); alles im Compositor zeichnen wie Alt+Tab (verworfen: Lage und Verstecken des Docks kennt nur das Dock).
**Nachtrag 2026-12-27:** Keine Kachel mehr. Das Dock zeichnet nur Schrift und feine Kanten, der Compositor legt Bild, Schatten
und je Fenster eine Glas-Pille (`pill` in `dock_preview`) unter die Fläche statt darüber. Nur so kann die Pille auch halb auf
dem Bild sitzen. Schwebend oder auf der Kante wählt man unter „Dock bearbeiten“ (`look.pill`).
**Folgen:** Runde Ecken haben die kleinen Bilder nur mit GPU. Bei Fingerbedienung gibt es keine Vorschau, ein Tipp öffnet die App.

## D-184 · 2026-12-26 · angenommen · Eingebettete Webseiten in Windows-Programmen zeichnet das Chromium des Systems
**Kontext:** OneNote zeigt seine Anmeldung in der Browser-Komponente von Windows (WebBrowser, früher Internet Explorer). Viele
ältere Programme zeigen so ihre Hilfe oder ihren Anmeldedialog. Ein eigener Browser-Kern kommt für Nocta nicht in Frage.
**Entscheidung:** Die Schnittstelle der Komponente ist ein eigener Bau in nocta-pe. Die Seite lädt und zeichnet das Chromium, das
für Umbra schon im System steckt. Es läuft ohne eigenes Fenster und spricht mit nocta-pe über eine Leitung zwischen den beiden
Prozessen (DevTools Protocol über `--remote-debugging-pipe`), nicht über einen Netzwerkanschluss. Sicherheitsupdates kommen
damit von Debian, die Sandbox von Chromium bleibt an. `window.external`, über das eine Seite ihr Programm ruft, läuft über
`prompt`, weil JavaScript nur dort auf eine Antwort wartet; ein Zufallswert je Sitzung verhindert, dass eine Seite das fälscht.
Jedes Programm bekommt ein leeres Profil, das mit ihm verschwindet: Cookies und Anmeldungen aus Umbra sieht es nicht, und seine
eigenen bleiben nicht liegen.
**Alternativen:** WebKitGTK oder Qt WebEngine einbetten (weiterer Browser im System, GTK oder Qt im selben Prozess wie das
Windows-Programm); die Seite in Umbra öffnen (das Programm bekäme die Antwort der Anmeldung nie).
**Folgen:** Ohne Chromium meldet die Komponente einen Ladefehler. Seiten, die den alten Internet Explorer brauchen (ActiveX,
VBScript, eigene Kompatibilitätsmodi), laufen nicht. Grenzen: KI-PE-091.

## D-185 · 2026-12-26 · angenommen · Deckel: der wirkliche Stand laut ACPI zählt, nicht die Meldung
**Kontext:** Nach D-159 blieb der Bildschirm am Framework Laptop 12 bei „zu, ein Stück auf, wieder zu“ an. Im Code
gefunden: Das VBlank-Ereignis eines kurz vor dem Ausschalten übergebenen Bildes zeichnete ein weiteres und schaltete den
Bildschirm damit wieder ein. Dazu kann der Kernel bei schnellem Wechsel Meldungen auslassen, libinput erklärt den Deckel
beim ersten Tastendruck für offen, und ein hängender Tablet-Schalter hob das Ausschalten auf.
**Entscheidung:** Nach dem Ausschalten zeichnet auch VBlank nichts mehr; lehnt der Treiber das Ausschalten ab, wird es
wiederholt. Ein eigener Faden liest zweimal je Sekunde `/proc/acpi/button/lid/*/state`; widerspricht das der letzten
Meldung länger als 0,7 s, gilt ACPI. Einschalten gegen ACPI geht nur mit drei Tasten in 2 s oder, umgeklappt, mit einer
Berührung. Der Tablet-Modus hebt den Deckel sonst nicht mehr auf.
**Alternativen:** Nur den VBlank-Fehler beheben (verworfen: verlorene Meldungen blieben).
**Folgen:** KI-POWER-001.

## D-187 · 2026-12-26 · angenommen · Schloss für die Bildschirmtastatur
**Kontext:** Der Nutzer will neben dem Tastaturknopf einen Schalter, der das Aufklappen verhindert, dann ausgegraut ist
und ein Schloss zeigt. Entsperrt wird durch Halten, ein Kreis füllt sich dabei.
**Entscheidung:** Runder Schalter neben dem Knopf, auf der Seite mit mehr Platz. Antippen sperrt sofort: Weder Textfeld
noch Knopf klappen die Tastatur auf, beide werden blass. Eine Sekunde halten entsperrt; der Ring liegt außen um den
Finger herum. Der Zustand bleibt über Neustarts (`lock=` in `~/.config/nocta/touch`). Gezogen wandern beide zusammen.
Auf dem Sperrbildschirm gilt das Schloss nicht, sonst ließe sich umgeklappt kein Passwort eingeben.
**Alternativen:** Nur in den Einstellungen abschalten (gab es schon, zu weit weg); zweimal antippen zum Entsperren
(verworfen, der Nutzer will Halten).
**Folgen:** Handballenregeln aus D-178 gelten auch fürs Schloss.

## D-189 · 2026-12-27 · angenommen · Geprüfte Windows-Programme als eigene Liste im App-Center
**Kontext:** Der Nutzer will im App-Center Windows-Programme, die nachweislich funktionieren, ohne WinGet. Der WinGet-Katalog
nennt über 17 000 Pakete, sagt aber nichts darüber, ob ein Programm in Nocta läuft.
**Entscheidung:** Die Seite „Windows-Apps“ zeigt zuerst „Geprüft in Nocta“: eine von Hand gepflegte Liste
(`crates/nocta-winget/verified.yaml`), fest im Programm. Auf die Liste kommt nur, was wirklich installiert, benutzt, neu
gestartet und entfernt wurde. Jeder Eintrag nennt Version, Tag, was geprüft wurde und was fehlt. Der Installer kommt direkt vom
Hersteller, in genau der geprüften Version und mit fester Prüfsumme. Der WinGet-Katalog bleibt als zweite Ansicht. Beide
benutzen dieselben Kennungen, ein Programm gilt also in beiden als installiert.
**Alternativen:** WinGet-Katalog mit Häkchen versehen (verworfen: braucht weiter den Index, und WinGet liefert andere Versionen
als die geprüfte); immer die neueste Version laden (verworfen: die hat niemand geprüft); Liste aus dem Netz nachladen
(verworfen: weiterer Dienst, und ein Fehler dort träfe alle sofort).
**Folgen:** Neue Versionen kommen erst nach erneuter Prüfung mit einem Nocta-Update. Bringt ein Programm eine eigene
Aktualisierung mit, ist die nicht geprüft.

## D-196 · 2026-12-27 · angenommen · Umgehungen für Spiele setzt Nocta selbst, nicht der Nutzer in Steam
**Kontext:** VKD3D-Proton 3.2 (DirectX 12) nutzt Descriptor Heaps von Haus aus. Auf RTX-50-Karten lassen sie
die Karte hängen, ein Fehler im NVIDIA-Treiber; DXVK 3.2.1 schaltet sie dort deshalb ab
(https://www.phoronix.com/news/DXVK-3.2.1). Der Auftraggeber will nicht bei jedem Spiel Startoptionen eintragen.
**Entscheidung:** `game-env` erkennt RTX 50 an der PCI-Kennung, nocta-session setzt dann
`VKD3D_CONFIG=no_descriptor_heap` für alle Programme der Sitzung. Eigene Werte (Umgebung, Startoptionen) gehen vor.
**Alternativen:** DLSS für alle Spiele abschalten (verworfen: kostet überall Leistung; höchstens für einzelne
Spiele, die nachweislich daran hängen). Mesh-Shader und raw_access_chains für alle abschalten (verworfen: bisher
kein Nachweis, dass es hier hilft).
**Folgen:** Wieder entfernen, sobald NVIDIA den Fehler behebt. Ob The Last Caretaker damit läuft, ist offen (KI-GAME-001).

## D-195 · 2026-12-27 · angenommen · Tonpuffer mindestens 21 ms
**Kontext:** Am Haupt-PC knackten Spiel und Video zugleich, trotz Echtzeit-Vorrang (D-167). PipeWire richtet den Puffer für
alle nach dem Programm mit dem knappsten Wunsch. Azahar fordert wie Firefox über cubeb 25 ms, daraus werden 256 Werte (5,3 ms)
für alles, was gerade spielt. Rechnet der PC nebenbei viel, verpassen die Programme ihren Einsatz, denn sie selbst haben
keinen Vorrang.
**Messung** (Container, PipeWire 1.0.5, 4 Kerne ausgelastet, Spiel- und Video-Strom nachgestellt, etwa 15 s): Puffer 256 mit
13 und 12 Aussetzern, mit der neuen Untergrenze 1024 mit 0 und 1. Das gilt ohne Echtzeit-Vorrang; bekommt PipeWire ihn von
Hand, blieb auch der Puffer 256 im Test ohne neue Aussetzer. Ob der Vorrang am Haupt-PC ankommt, ist nicht bekannt.
**Entscheidung:** `/usr/share/pipewire/pipewire-pulse.conf.d/50-nocta.conf` setzt `pulse.min.req` und `pulse.min.quantum` auf
1024/48000, PipeWires eigene Vorgabe für virtuelle Maschinen. Für Programme, die PipeWire direkt nutzen, gilt mindestens 512.
Der Fehlerbericht nennt Vorrang, Puffer und Aussetzer je Programm.
**Alternativen:** Vorrang für alle Programme (verworfen: eine Endlosschleife legt das System lahm); nur die Bau-VM bremsen
(verworfen: hilft nicht bei anderer Last, sie läuft schon mit niedrigstem Vorrang).
**Folgen:** Ton kommt in Spielen etwa 15 ms später. Wer Musik einspielt, stellt es in `~/.config/pipewire` zurück. KI-AUDIO-003.

## D-212 · 2026-12-28 · angenommen · Kabel vor WLAN, umkehrbar mit einem Schalter
**Kontext:** Sind Kabel und WLAN zugleich verbunden, soll das Kabel Vorrang haben, bis der Nutzer „WLAN bevorzugen“ einschaltet.
**Entscheidung:** NetworkManager entscheidet nach der Routenmetrik, Kabel 100, WLAN 600; das Kabel hat also schon Vorrang.
„WLAN bevorzugen“ setzt die Metrik der WLAN-Profile auf 50 und lässt die Karte sie mit `device reapply` übernehmen, ohne zu
trennen. Neue Netze bekommen sie beim ersten Verbinden von der Leiste. Fällt ein Weg aus oder hat er laut Verbindungsprüfung
(D-148) kein Internet, nimmt NetworkManager den anderen. Laufende Übertragungen können beim Umschalten abbrechen.
**Alternativen:** Das andere Netz trennen (verworfen: dann fehlt der Ersatz); Vorgabe in `/etc/NetworkManager` (verworfen: braucht
das Passwort).

## D-214 · 2026-12-29 · angenommen · Mixer: Name und Symbol aus dem Programm statt aus seiner Selbstauskunft
**Kontext:** Im Mixer standen Buchstabenkacheln. Nocta suchte nur das Symbol, das ein Programm PipeWire meldet. Spotify nennt
`spotify-client`, als Flatpak heißt es `com.spotify.Client`; Spiele unter Proton melden bloß `wine64-preloader` und oft einen
internen Namen.
**Entscheidung:** `stream_app.rs` bestimmt die App in dieser Reihenfolge: Flatpak-Kennung vom PipeWire-Client, Programmdatei
gegen die Starterdateien, Steam-AppID aus der Umgebung des Prozesses oder seiner Eltern (Name aus dem Manifest, Symbol aus
Steams Bildspeicher), zuletzt der gemeldete Symbolname. Das gilt für Kontrollzentrum und Einstellungen. Die Insel ordnet
Ströme weiter über die rohen Angaben ihrem Player zu und zeigt kein App-Symbol.
**Alternativen:** Feste Liste „spotify-client heißt com.spotify.Client“ (verworfen: hilft nur einer App); Steam-Symbole aus dem
Netz laden (verworfen: Steam hat sie schon auf der Platte).
**Folgen:** Steam selbst hinzugefügte Spiele haben kein Manifest und behalten Namen und Kachel. Mit echtem Spotify und Proton
am Haupt-PC noch nicht gesehen.

## D-213 · 2026-12-28 · angenommen · Super klappt das Dock mit dem Startmenü aus
**Kontext:** War das Dock versteckt oder ein Spiel im Vollbild, brachte Super nur das Startmenü. Gewünscht ist beides.
**Entscheidung:** `nocta-launcher` öffnet beim Start eine Verbindung zum Socket des Docks, nennt seinen Bildschirm und hält
sie bis zum Programmende. So lange bleibt das Dock ausgeklappt; im Vollbild wechselt es dafür auf die Ebene `Overlay`
und gleitet vom Rand herein. Hat der Bildschirm kein Dock, klappt das auf den anderen aus. Das Menü rechnet den Platz
des ausgeklappten Docks von vornherein ein. Solange das Menü offen ist, hält kein Spiel den Mauszeiger fest.
**Alternativen:** Compositor zeichnet im Vollbild das Dock mit (verworfen: brächte die Leiste und das Verstecken nicht
unter einen Hut); Dock fragt per IPC ab (verworfen: bis zu 0,4 s zu spät).
**Folgen:** Stürzt das Menü ab, fällt die Verbindung weg und das Dock geht von selbst.

## D-219 · 2026-12-29 · angenommen · Begrenzer vor dem Ausgabegerät
**Kontext:** Am Haupt-PC knackte Spotify neben einem Spiel weiter (alles auf 100 %, Gesamt 40 %, Klinke am Mainboard); allein
war es sauber, unter Windows und an der PS5 auch zusammen. PipeWire addiert die Programme ohne Begrenzer. Was über Vollausschlag
geht, wird beim Umwandeln für die Karte abgeschnitten, und die Gesamtlautstärke regelt die Karte erst danach.
**Messung** (VM mit nachgebauter HDA-Karte, PipeWire 1.4.7, WirePlumber 0.5.10, laute Musik und Spielton je 100 %, 12 s): Musik
allein 0 abgeschnittene Stellen, beide zusammen 722 (Gesamt 40 %) und 613 (100 %), mit Begrenzer 8 und 7 Berührungen der
Obergrenze. Musik allein klingt mit Begrenzer gleich laut wie ohne.
**Entscheidung:** `pipewire.conf.d/60-nocta-begrenzer.conf` lädt den Fast Lookahead Limiter aus `swh-plugins` (Grenze -0,3 dB)
als smarten Filter; WirePlumber hängt ihn vor das jeweilige Standardgerät. Fehlt das Plugin, startet PipeWire ohne ihn. In
Mixer und Geräteliste taucht er nicht auf. Er hat zwei Kanäle. Hat das Standardgerät mehr, schaltet `nocta-begrenzer.lua` (WirePlumber) ihn ab, sonst wieder an; geprüft
mit einem nachgebauten 5.1-Gerät beim laufenden Umschalten.
**Alternativen:** Derselbe Begrenzer als `audioconvert.filter-graph` im Gerät (verworfen: PipeWire 1.4 verliert dabei die
Software-Lautstärke, der Ton wird doppelt leiser, und Mono-Geräte lassen PipeWire abstürzen); Programme pauschal leiser mischen
(verworfen: alles würde leiser).
**Folgen:** Surround-Geräte bleiben ohne Begrenzer. Ob das Knacken am Haupt-PC daher kam, ist offen. KI-AUDIO-003.

## D-215 · 2026-12-29 · angenommen · Bildschirme nach echter Größe, Zoom nur noch ab 100 %
**Kontext:** Zwei Bildschirme sind gleich hoch, haben aber 1440 und 1080 Zeilen. In der Anordnung wirkte der eine höher, und
die Maus blieb an der Kante hängen oder kam auf falscher Höhe an. Zoom unter 100 % half nicht: Apps zeichnen dort in 100 %
(Qt begrenzt den Wert nach unten auf 1, Chromium verrutscht) und wurden verkleinert, also unscharf.
**Windows:** Es ordnet ebenfalls nach Pixeln an, bietet Zoom erst ab 100 % und lässt die Maus mit „Cursorbewegung erleichtern“
an nicht angrenzenden Kantenstücken vorbei. Leiste und Text zeichnet es in der Zielgröße.
**Entscheidung:** Die Anordnung bleibt in Pixeln, damit Fenster ihre Größe behalten. Der Übergang der Maus rechnet nach der Größe
aus der EDID (`crossing.rs`): Dieselbe Höhe auf dem Tisch ist dieselbe Höhe im Bild, bis 10 % Unterschied gelten als gleich.
Umstellbar auf „immer gleich hoch“ und „nach Pixeln“. Zoom gibt es von 100 bis 300 %. Leiste und Dock haben je Bildschirm eine
eigene Größe und zeichnen über wp_viewporter in echten Pixeln. Ein gespeicherter Zoom unter 100 % wird beim Start dazu.
**Alternativen:** Fenster je Bildschirm umrechnen, sodass sie überall gleich groß sind (verworfen: wieder verkleinert und
unscharf); Zoom unter 100 % behalten und Apps zwingen (verworfen: liegt in Qt und Chromium).
**Folgen:** Apps lassen sich nicht mehr unter 100 % stellen. Übrige Grenzen: KI-COMP-006.

## D-222 · 2026-12-29 · angenommen · Festplatte bei der Installation verschlüsseln
**Kontext:** Der Installer (D-026) konnte nicht verschlüsseln. Wer die SSD ausbaut, liest alles, trotz Anmeldepasswort. Wichtig
vor allem für den Laptop.
**Entscheidung:** Schalter auf der Kontoseite des Installers, ab Werk aus. Das Btrfs liegt dann in einem LUKS2-Behälter
(Vorgaben von cryptsetup: AES-XTS, Argon2id). Debians `cryptsetup-initramfs` öffnet ihn beim Start.
- *Unverschlüsselt bleiben* ESP und Boot-Partition mit Kernel und initrd. Boot-Manager, systemd-boot, `esp-sync`, Startmenü und
  Windows merken deshalb nichts davon, Starteinträge und fstab sind dieselben.
- *Passwortfrage:* `/usr/lib/nocta/unlock-prompt` als keyscript auf der Textkonsole, in den Farben von Nocta. Es zeigt die
  Tastaturbelegung an und fragt beliebig oft. Der Hook `nocta-unlock` bringt Sprache und Belegung ins initramfs.
- *Nur Zeichen, die jede Konsole kann* (ASCII), mindestens 8. Belegungen ohne lateinische Buchstaben lehnt der Installer ab.
- *Tastatur im Installer:* Im Live-System gilt die gewählte Belegung jetzt sofort. Vorher blieb es bei der deutschen, und ein
  dort getipptes Passwort hätte mit einer anderen Belegung nie gepasst.
- *Prüfung:* Der Installer sieht im fertigen initramfs nach, ob alles zum Öffnen drin ist, und bricht sonst ab.
- *Alte Daten:* Die Partition wird vorher per `blkdiscard` geleert, damit Unverschlüsseltes von früher nicht liegen bleibt.
**Alternativen:** Entsperren über das TPM wie bei BitLocker (verworfen: Debians initramfs-tools kann es nicht, und ohne Secure
Boot schützt es kaum); Plymouth für eine grafische Frage (verworfen: greift in den Start aller Systeme ein); nur /home
verschlüsseln (verworfen: WLAN-Passwörter, Protokolle und Zwischenstände lägen weiter offen).
**Folgen:** Kernel und initrd sind nicht gegen Austausch geschützt, dafür bräuchte es Secure Boot. Installierte Systeme bekommen
nichts Neues, der Weg für sie steht in KI-INST-002.

## D-221 · 2026-12-29 · angenommen · Nala neben apt
**Kontext:** Der Nutzer wünscht sich Nala als Paketmanager.
**Entscheidung:** Debians Paket `nala` kommt ins Abbild und als Empfehlung (`Recommends`) in nocta-desktop, damit es auch
installierte Systeme mit dem nächsten Update erreicht. Nala ist eine Oberfläche über apt: gleiche Quellen, gleiche Paketdatenbank,
gleiche Haken, also auch dieselben Wiederherstellungspunkte von snapper. `apt` bleibt unverändert, App-Center und automatische
Updates laufen weiter über PackageKit und apt.
**Alternativen:** `Depends` (verworfen: wer Nala entfernt, verlöre nocta-desktop); `apt` per Alias auf Nala umbiegen (verworfen:
Anleitungen und Skripte erwarten apts Verhalten); apt ersetzen (nicht möglich, Nala baut darauf auf).
**Folgen:** Nalas Verlauf (`nala history`) kennt nur, was über Nala lief.

## D-232 · 2026-12-29 · angenommen · Einstellungen: eigene Seite „Aussehen“ mit Reitern
**Kontext:** Der Nutzer wünscht sich einen eigenen Tab fürs Aussehen. Die Schalter lagen verstreut: Mauszeiger unter „Eingabe &
Geräte“, Körnung und Farbschema unter „Anzeige“, Hintergrund und Animationen als eigene Seiten weit unten.
**Entscheidung:** Seite „Aussehen“ weit oben mit den Reitern Hintergrund, Farben & Glas, Mauszeiger, Animationen. Alles ist umgezogen,
nichts steht doppelt. Bei „Eingabe & Geräte“ bleibt ein Knopf, der zum Mauszeiger führt.
- *Reiter heißen wie Seiten:* Sie sind überall mit ihrem Namen ansprechbar (`--page Hintergrund`, `objectName`, settings-search.json).
  Bisherige Aufrufe aus Starter und Desktop-Menü gelten weiter. Ein Name darf deshalb nur einmal vorkommen.
- *Neuer Reiter:* Namen in `tabs` der Seite eintragen, Block mit `visible: win.here === "Name"` und `objectName` anlegen.
**Alternativen:** Alles auf einer langen Seite (verworfen: Die Bildauswahl allein füllt das Fenster); Leiste, Dock, Widgets und
Systemklänge mit hineinnehmen (verworfen: große eigene Seiten, die man direkt sucht).
**Folgen:** Umbras Glas und die Schrift im Terminal bleiben bei „Browser“ und „Terminal“.

## D-223 · 2026-12-29 · angenommen · Web-Apps laufen in Umbra statt in Firefox
**Kontext:** In WhatsApp flackerte Firefox' Frage nach dauerhaftem Speicher ohne Ende. Firefox hängt solche Fragen an die
Adressleiste. `nocta-webapp` hatte sie per userChrome.css ausgeblendet, deshalb schloss Firefox die Frage und öffnete sie sofort
neu. Nachgestellt mit Firefox 140 ESR in Nocta (über 700 Mal in 14 s) und genauso unter X11 ohne Nocta; mit sichtbarer Leiste
bleibt die Frage stehen. Der Compositor ist also nicht beteiligt, normale Firefox-Fenster sind nicht betroffen. Firefox
stammte aus der Zeit vor Umbra (D-057 vor D-145).
**Entscheidung:** `nocta-webapp` startet `umbra --app=<Adresse>` für WhatsApp und Google Kalender. Chromium hat dafür einen
eigenen Fenstermodus ohne Leisten. Profil ist das von Umbra: Anmeldungen und Erweiterungen gelten mit, Links öffnen in Umbra.
Die App-Kennung bildet Chromium selbst (`chrome-web.whatsapp.com__-Default`), sie steht als StartupWMClass im Desktop-Eintrag.
**PDFs, Links, Zurück:** Firefox öffnete ein PDF aus WhatsApp in einem neuen Tab, den ohne Tableiste niemand sieht; WhatsApp
wirkte ersetzt. Die Erweiterung Umbra-Video (`apps.js`) übernimmt, was dem Fenster ohne Leisten fehlt: geladene PDFs gehen als
Tab in Umbra auf, andere Dateien meldet eine Mitteilung, und auf fremden Seiten steht oben links „Zurück zu WhatsApp“. Chromiums
eigene Download-Anzeige säße ohne Leiste halb neben dem Fenster, sie bleibt aus, solange eine App vorn ist. PDFs öffnet ab Werk
Umbra statt Firefox (mimeapps.list); der Standardbrowser bleibt, wie er ist.
**Alternativen:** Speicherfrage in Firefox per Einstellung erlauben (verworfen: jede andere Frage, z. B. nach Mitteilungen,
flackert weiter); eigenes Chromium-Profil je Web-App (verworfen: neue Anmeldung bei Google, Links landen im falschen Profil).
**Folgen:** Wer in den alten Firefox-Fenstern angemeldet war, meldet sich einmal neu an. Die alten Profile bleiben unter
`~/.local/share/nocta/webapps` liegen. KI-APPS-003.

## D-229 · 2026-12-29 · angenommen · Minimieren und Zurückholen dem Programm melden
**Kontext:** Discord ließ sich beim Nutzer nicht minimieren. Nachgestellt mit Electron 45 unter Wayland mit eigener Titelleiste:
Das erste Minimieren geht, nach dem Zurückholen reagiert das Fenster auf keinen Klick mehr. Wayland kennt kein „minimiert“;
Chromium hält sich dafür, bis ein `configure` mit „aktiv“ kommt. Nocta nahm das Fenster aus dem Space, bevor es die
Aktivierung abmeldete. Es blieb also „aktiv“, und beim Zurückholen gab es nichts Neues zu melden.
**Entscheidung:** `minimize_window` meldet „inaktiv“, `unminimize` meldet „aktiv“, auch für eingerastete Nachbarn, die ohne Fokus
zurückkommen (sie werden gleich danach wieder inaktiv). Gilt für alle Wayland-Programme, nicht nur für Discord.
**Folgen:** Die eigene Titelleiste der Programme bleibt unverändert. X11-Programme (Xwayland) waren nicht betroffen.

## D-233 · 2026-12-30 · angenommen · Zoom unter 100 %: doppelt so fein zeichnen, genau halbieren
**Kontext:** D-215 strich den Zoom unter 100 %. Am zweiten Bildschirm (1920×1080 neben 3440×1440, gleich hoch) war dem Nutzer
danach alles zu groß, auch Fenster und Browser-Tabs.
**Ursache der Unschärfe:** Qt zeichnet nie unter 100 %, sein Bild wurde im krummen Verhältnis 4:3 verkleinert. Chromium zeichnet
zwar in 75 %, trifft bei den meisten Fenstergrößen aber die Pixel nicht genau und wird dann um einen Bruchteil gestreckt.
**Entscheidung:** Unter 100 % bekommen Programme den doppelten Wert (75 % → 150 %). Der Compositor verkleinert auf die Hälfte, je
vier Bildpunkte werden einer. Das ist bei jeder Fenstergröße gleichmäßig. Leiste, Insel und Dock bekommen den echten Wert und
zeichnen genau. Die Einstellungen markieren den Zoom, bei dem Text in echt so groß ist wie auf dem Hauptbildschirm. Wer unter
D-215 Leiste und Dock unter 100 % hatte, bekommt daraus einmalig den Zoom des Bildschirms (Merker `zoom=ab50`).
**Vergleich** (Chromium, 75 %, ungerade Fensterbreite): Kanten im Text quer über das Fenster vorher zwischen 125 und 154, jetzt
zwischen 145 und 151 (mehr ist schärfer).
**Alternativen:** Chromium seinen echten Wert geben (verworfen: nur bei passenden Fenstergrößen scharf); eigener Filter in der
Grafikkarte für alle Bilder (verworfen: großer Eingriff in den Zeichenweg für wenig Gewinn).
**Folgen:** Auf so einem Bildschirm rechnet die Grafikkarte etwa das Vierfache an Bildpunkten für Fenster. Grenzen: KI-COMP-006.

## D-235 · 2026-12-31 · angenommen · Strom sparen: Energiemodus und Bereitschaft im Akkubetrieb
**Kontext:** Der Nutzer meldet, dass der Akku nicht lange hält. Gefunden: (1) Kein Dienst für Energiemodi, der Prozessor lief im
Akkubetrieb wie am Netzteil. (2) Unbenutzt ging nach 10 Minuten nur der Bildschirm aus, der Rechner blieb wach, bis der Akku leer
war; „Bei Inaktivität“ in den Einstellungen wirkte nie (D-042). (3) Verpasst logind das Zuklappen (KI-POWER-001), läuft der
Laptop zugeklappt weiter. Nicht schuld ist die Oberfläche im Leerlauf: Compositor, Leiste, Dock und Widgets brauchen zusammen
rund 1 % eines Kerns und zeichneten in 20 s ein Bild (Release-Bau, headless-gles, ohne echte Hardware).
**Entscheidung:**
- `power-profiles-daemon` gehört zum System. „Ausgeglichen“ taktet ab Version 0.21 im Akkubetrieb von selbst sparsamer (EPP
  `balance_power`). Unter 20 % hält nocta-sounds, das Akku und Netzteil ohnehin verfolgt, „Sparsam“ fest; einstellbar bis „immer im
  Akkubetrieb“. Wählt der Nutzer selbst einen Modus, gilt der.
- Im Akkubetrieb geht der Bildschirm nach 5 Minuten aus, nach 15 Minuten kommt die Bereitschaft; am Netzteil bleibt sie aus.
  „Nie“ und kürzere Zeiten aus der alten Datei gelten weiter. Läuft Ton oder Video, oder sperrt ein Programm, bleibt der Rechner wach.
- Ist der Deckel eine Minute zu und der Rechner wach, löst der Compositor die Bereitschaft selbst aus, aber nur, wenn sie in
  logind eingestellt ist, höchstens fünfmal. D-159 hatte das verworfen, weil zwei Stellen entscheiden; hier entscheidet weiter
  die Einstellung.
- `power.idle_action` und `power.idle_minutes` entfallen, sie hatten nie eine Wirkung.
**Alternativen:** TLP (verworfen: beißt sich mit power-profiles-daemon, greift tief in Geräte ein); „Sparsam“ immer im Akkubetrieb
(verworfen als Vorgabe: Das Gerät ruckelte gerade erst, bleibt aber wählbar); Ruhezustand nach der Bereitschaft (offen: braucht
Auslagerung auf die Platte, Nocta nutzt nur zram).
**Folgen:** KI-POWER-002.

## D-239 · 2027-01-01 · angenommen · Apps öffnen so, wie ihr Fenster zuletzt war
**Kontext:** Der Nutzer maximiert Penumbra, schließt es, und beim nächsten Öffnen ist es wieder klein in der Mitte. Wayland-Programme
kennen ihre Lage nicht und können sie sich deshalb nicht selbst merken.
**Entscheidung:** Der Compositor merkt sich je App Größe, Platz, maximiert und eingerastet (`winmem.rs`,
`~/.config/nocta/windows.json`). Gilt für alle Programme, auch X11.
- Es zählt das Hauptfenster: das erste offene der App. Weitere Fenster, Dialoge, Fenster fester Größe, schwebende Videos und
  Passwortabfragen öffnen wie bisher.
- Die Größe steht schon in der ersten Mitteilung an die App, sie zeichnet also nicht erst klein und springt dann.
- Gemerkt wird erst, wenn sich nach dem Öffnen etwas ändert. Was nie angefasst wurde, öffnet weiter mittig.
- Neue Fenster öffnen weiter auf dem Bildschirm mit dem Mauszeiger. Ist es ein anderer als beim letzten Mal, liegt das Fenster
  dort mittig, mit derselben Größe.
- Echtes Vollbild ohne Titelleiste wird nicht gemerkt, sondern der Stand davor: Viele Programme (z. B. ein Video in Discord) kämen
  nach dem Neustart nicht mehr heraus.
**Alternativen:** Jede Nocta-App merkt es sich selbst (verworfen: hilft fremden Programmen nicht, die Lage kennt sie nicht).
**Folgen:** KI-COMP-027.

## D-242 · 2027-01-01 · angenommen · „nala upgrade“ nimmt Updates mit neuen Paketen mit
**Kontext:** Bekommt nocta-desktop eine neue Abhängigkeit, zeigt das App-Center das Update, `nala upgrade` aber meldet „All packages
are up to date“. Ab Werk verhält es sich wie `apt-get upgrade`, installiert also nichts Neues, und verschweigt das Zurückgehaltene.
**Entscheidung:** `/usr/lib/nocta/nala-config` stellt im postinst einmalig `full_upgrade = true` in `/etc/nala/nala.conf`. Danach
bleibt die Datei unberührt.
**Alternativen:** Neue Abhängigkeiten nur noch empfehlen (verworfen: was Nocta braucht, muss sicher ankommen); eigene Fassung von
nala (verworfen: Pflegeaufwand); nur auf `nala full-upgrade` hinweisen (verworfen: niemand ahnt, dass etwas fehlt).
**Folgen:** `nala upgrade` darf wie `apt full-upgrade` auch Pakete entfernen, zeigt sie vorher an und fragt. Bringt Debian eine neue
Fassung der nala.conf, fragt dpkg im Terminal nach, welche gelten soll.

## D-236 · 2027-01-01 · angenommen · Battlemap für D&D als eigene native App
**Kontext:** Der Nutzer leitet D&D mit einem Fernseher am Laptop und will Maps, Tokens und Nebel zeigen, ohne dass die Party sieht, was
verborgen ist. Seine bisherigen Maps liegen als GIMP-Dateien mit rund 60 Tokens vor.
**Entscheidung:** `apps/battlemap` (Qt/QML, kein HTML). Ein Programm, zwei Fenster über demselben Zustand: das DM-Fenster und das
Party-Fenster, das von selbst auf den zweiten Bildschirm geht.
- Was die Party nicht sehen darf, kommt gar nicht erst in ihr Modell (`MapScene` mit `party`): versteckte Tokens, Notizen, Zahlen und
  Namen der Gegner. Nebel ist für sie deckend schwarz, für den DM halb durchsichtig.
- Nebel ist je Ebene eine Graustufen-Maske (höchstens 2048 Punkte). Ein Raum ist eine Nebelebene mit Umriss aus Wänden; „Adaptive
  FOW“ nimmt daraus weg, was Tokens mit Licht an Wänden und geschlossenen Türen vorbei sehen. Gesehenes bleibt offen.
- HP, Status und Tempo gehören zum Token im Inventar und gelten auf allen Maps.
- `.battlemap` ist ein Zip mit `battlemap.json` und allen Bildern. Der laufende Stand sichert sich zusätzlich von selbst.
- GIMP-Dateien liest ein eigener Leser (`xcf.cpp`, v0 bis 3.x, RLE und zlib, Gruppen, Masken). Liegen mehrere Tokens auf einer Ebene, werden sie an
  den durchsichtigen Stellen getrennt.
**Alternativen:** HTML im Chromium-Fenster (vom Nutzer abgelehnt); GIMP oder ImageMagick zum Einlesen aufrufen (verworfen: groß,
ImageMagick kann neuere Dateien nicht); Wegsuche um Wände beim Ziehen (verworfen: der DM entscheidet, wo es langgeht).
**Folgen:** `qt6-image-formats-plugins` gehört zum System (WebP). Grenzen: KI-BATTLE-001.

## D-237 · 2027-01-01 · angenommen · Einstellungen: keine Endlosschleife, ein Fenster, sparsame Abfrage
**Kontext:** Meldung vom Framework Laptop 12: 100 % Last, Laptop heiß, Einstellungen gehen nicht auf oder bleiben leer; 14 Fenster
waren offen. Gemessen am Gerät: Ein einzelnes `nocta-settings` braucht in 15 s 14,8 s Rechenzeit. Nachgestellt mit Qt 6.8.2 (die
Fassung in Debian trixie); mit Qt 6.4 tritt es nicht auf. Ursache: Das Zeiger-Raster (D-230) stand als `Grid` mit
`Layout.fillWidth` im Layout und rechnete aus seiner Breite die Breite der Kacheln, die wieder seine Wunschbreite ergibt. Raster und
Layout gaben sich endlos neue Werte, auch wenn die Seite nicht offen war. Jeder weitere Klick startete noch so einen Prozess.
**Entscheidung:**
- Ein Raster, dessen Spalten sich nach dem Platz richten, steht nie selbst im Layout, sondern in einem `Item`, das die Breite
  vorgibt. Gilt für die Zeiger und die Hintergrundbilder. Die Zeigerbilder laden erst, wenn die Seite offen ist.
- `nocta-settings` läuft nur einmal je Sitzung (`apps/shared/single.h`): Ein zweiter Start gibt `--page`/`--find` weiter, holt das
  Fenster über den Compositor nach vorn und endet, auch wenn das erste gerade hängt.
- Der Zustand kommt im Hintergrund, auch beim Start. `nocta-ctl state settings` lässt Ton, WLAN und Bluetooth weg, die das Fenster
  dort nie brauchte; statt mehrerer Hilfsprogramme läuft noch eines. Abgefragt wird alle 2 s, im Hintergrund alle 15 s.
- Der Boot-Test lässt eine App nur durch, wenn ihr Hauptfaden nach dem Öffnen zur Ruhe kommt. Vorher reichte ein Fenster.
- Der Fehlerbericht nennt Takt, Temperaturen, Drosselgründe und die zwölf fleißigsten Programme.
**Alternativen:** D-Bus-Aktivierung für das eine Fenster (verworfen: braucht Dienstdatei und QtDBus für denselben Zweck).
**Folgen:** Seiten mit eigener Abfrage (Ton, Bildschirme) warten weiter kurz auf `nocta-ctl`.

## D-238 · 2027-01-01 · angenommen · Bildschirmtastatur in der Größe ziehbar
**Kontext:** Der Nutzer findet die feste Größe am Framework Laptop 12 (hochkant, mit Touch) grausam und will sie ändern können.
**Entscheidung:**
- Über den Tasten liegt eine Griffleiste. Die oberen Ecken ziehen Breite und Höhe, der Griff in der Mitte zieht die Höhe oder schiebt
  die Tastatur zur Seite (die erste Richtung entscheidet, in der Mitte rastet sie ein). Doppelt antippen stellt die Vorgabe her.
  Geht mit Finger, Stift und Maus.
- Der untere Rand bleibt stehen. Höchstens 60 % der Bildschirmhöhe, mindestens 340 Punkte breit. Schrift und Symbole wachsen mit.
- Quer und hochkant haben je eine eigene Größe, gespeichert als Anteile in `~/.config/nocta/touch` (`osk_wide`, `osk_tall`).
- Fenster passen sich erst beim Loslassen an, sonst müssten Apps bei jedem Bild neu zeichnen. Solange gezogen wird, streckt der
  Compositor das fertige Bild; ruht der Finger 120 ms, zeichnet er scharf nach.
- Der Schatten schwebender Kacheln entsteht wie bei Fenstern aus einem kleinen gestreckten Bild (Tastatur: 65 ms auf 31 ms).
**Alternativen:** Regler in den Einstellungen (verworfen: man sieht die Tastatur dabei nicht); frei schwebend mitten im Bild
(verworfen: Fenster machen nur unten Platz).
**Folgen:** Die Tastatur ist in der Vorgabe 18 Punkte höher. KI-INPUT-003.

## D-246 · 2027-01-01 · angenommen · WLAN-Passwörter gehen direkt an NetworkManager, nicht über nmcli --ask

Gemeldet: Nach einem Tippfehler stand im WLAN-Passwort altes und neues zusammen („zügichZügich“), „Vergessen“ tat
nichts Sichtbares, alles dauerte lange. Ursachen: `nmcli --ask dev wifi connect` lässt bei falschem Passwort das Profil
stehen. Beim nächsten Versuch nimmt es dieses Profil, fragt nach einem neuen Passwort und füllt die Eingabe mit dem alten
vor (`nmc_rl_set_deftext` in nmcli/common.c); was Nocta schickt, landet dahinter. Die Oberfläche bot für ein
gespeichertes Netz außerdem kein Passwortfeld an und wartete nach jeder Änderung auf eine ganze Suche.

Jetzt legt `nocta-ctl wifi connect` das Netz über D-Bus an wie `wifi join` (D-148), nennt NetworkManager den
Zugangspunkt (der ergänzt WEP, WPA2 oder WPA3) und löscht das Profil, wenn es nicht klappt. Zu kurze Passwörter lehnt Nocta
ohne Versuch ab. Scheitert ein gespeichertes Netz am Passwort, klappt das Feld auf; nach einem Fehlschlag ist der
Inhalt markiert, Tippen ersetzt ihn. Profile gehören zu einem Netz nach SSID, nicht nach Name: „Vergessen“ löscht
auch „Heim 1“. Ein eigener Hotspot gleichen Namens bleibt. Nach Änderungen zeigt die Seite sofort den Zustand.

Mit WPA3, auch gemischt mit WPA2, erkennt NetworkManager ein falsches Passwort nicht: Es wartet 25 s und meldet „Netz nicht
gefunden“ (im Boot-Test gemessen). Bei gutem Empfang (ab 40 %) bricht Nocta deshalb nach 15 s ohne Anmeldung ab und
sagt, dass das Passwort wahrscheinlich nicht stimmt; bei schwachem nennt es auch den Empfang. Für ein schon gespeichertes
Netz bleibt es bei der Wartezeit von NetworkManager.

## D-252 · 2027-01-01 · angenommen · Nocta holt eine verlorene IPv4-Adresse selbst zurück

Gemeldet: Am Laptop waren github.com und developer.download.nvidia.com nicht aufzulösen („No address associated with
hostname“), andere Server im selben Lauf schon. Das passt zu einer Verbindung nur mit IPv6: github.com hat keine
IPv6-Adresse. Am Gerät nicht bestätigt, nachgestellt mit echtem NetworkManager 1.46 und dnsmasq: Schweigt der Router auf
eine Adressanfrage, nimmt NetworkManager nach rund 15 s die IPv4-Adresse weg, bleibt „verbunden“ und fragt in
wachsenden Abständen (bis 64 s). Zu sehen war davon nichts.

Die Leiste achtet jetzt alle 5 s auf stehende Verbindungen ohne IPv4 (`/proc/net/route`). Nach 15 und 30 s fragt sie die
Adresse neu an, nach 60 s verbindet sie einmal neu, danach noch viermal eine Anfrage bis Minute 10. Die Anfrage ist
`nmcli device modify … ipv4.dhcp-timeout` mit wechselndem Wert: Ein `reapply` ohne Änderung startet DHCP nicht neu (gemessen
und im Quelltext). Die Verbindung bleibt dabei stehen, das Profil unberührt. Nocta greift nur bei Netzen ein, die schon einmal
IPv4 vergeben haben (UUIDs in `~/.config/nocta/ipv4-networks`); reine IPv6-Netze bleiben in Ruhe.
Einstellungen → Netzwerk zeigt „Keine IPv4-Adresse“ mit „Neu anfragen“, der Fehlerbericht zählt Adressen und DNS-Server.

Verworfen: `ipv4.may-fail=no` oder `ipv4.required-timeout` für alle Netze. Beides hilft nur beim Verbinden, nicht beim
Verlust danach, und ersteres sperrt reine IPv6-Netze aus.

## D-254 · 2027-01-01 · angenommen · CPU-Temperatur als eigener Baustein der Leiste
**Kontext:** Wunsch: eine CPU-Temperatur in der oberen Leiste.
**Entscheidung:** Eigener Baustein `cputemp` („CPU 52 °C“), gelb ab 85 °C, rot ab 95 °C, Klick öffnet den Task-Manager. Wer CPU und RAM
zeigt, bekommt ihn einmalig direkt daneben (`v=5` in `~/.config/nocta/panel`). Gelesen wird alle 2 s aus sysfs, nur solange der
Baustein liegt: `k10temp`/`zenpower` (AMD), `coretemp` (Intel), sonst die Zone `x86_pkg_temp`. Fehlen alle, bleibt der Baustein leer.
**Alternativen:** In „CPU und RAM“ einbauen (verworfen: einzeln nicht abschaltbar); irgendeine Temperaturzone anzeigen (verworfen:
`acpitz` ist oft das Mainboard, das wäre eine falsche Zahl).

## D-253 · 2027-01-01 · angenommen · Akku gelb ab 25 %, rot ab 10 %, je eine Warnung
**Kontext:** Wunsch: Ab 25 % gelb, ab 10 % rot, dazu jeweils eine Meldung, beide einzeln abschaltbar. Die Farben galten bisher erst
unter 25 und unter 10 %, gewarnt wurde einmal bei 15 %, die Einstellungen färbten ab 15 % rot.
**Entscheidung:** Leiste, Kontrollzentrum, Einstellungen und Warnung teilen die Grenzen 25 und 10 (`power.rs`), jeweils einschließlich.
Jede Schwelle meldet sich einmal, bis das Netzteil steckt oder der Akku mehr als 3 Punkte darüber liegt. Die Warnung bei 10 % ist
dringend und kommt auch bei „Nicht stören“. Schalter unter Einstellungen → Energie (`warn_low`, `warn_critical`).
**Alternativen:** Frei wählbare Prozentwerte (verworfen: nicht gewünscht, und Farbe und Meldung könnten auseinanderlaufen).

## D-256 · 2027-01-02 · angenommen · Geht IPv4 mitten in der Verbindung verloren, verbindet Nocta sofort neu

Ergänzt D-252. Protokoll vom Framework Laptop 12 an einem Netz „…_EXT“ (wohl ein Repeater): Dreimal startet
NetworkManager DHCP bei stehender Verbindung neu (45 s Frist, also nicht durch Nocta). Im Quelltext passiert das beim Wechsel der
Funkstelle; der Wechsel selbst steht nur im Debug-Protokoll und ist daher nicht belegt. Danach blieb jede Anfrage bis zu zehn
Minuten unbeantwortet, nach vollem Neuverbinden kam dieselbe Adresse meist in einer Sekunde. Nachfragen allein hilft also nicht.

Fehlt einer Verbindung die Adresse, die sie schon hatte, verbindet Nocta beim nächsten Blick (höchstens 5 s) neu. Kommt IPv4
nach einem frischen Verbinden nur später als IPv6, wartet Nocta 30 s, fragt nach und verbindet nach 60, 180 und 600 s neu.
Der Knopf unter Netzwerk verbindet ebenfalls neu.

Nicht gemacht: eine feste Funkstelle je Netz (verhindert den Wechsel auch, wenn er nötig ist) und das DHCP-Broadcast-Flag für alle
WLAN-Karten (könnte dem Repeater helfen, aber ungeprüft und für andere Netze riskant).

## D-260 · 2027-01-02 · angenommen · Penumbra hat ein eigenes Paket und eigene Updates
**Kontext:** Wunsch: Penumbra als App-Update statt als Update des ganzen Systems. Bisher steckte es in `nocta-desktop`, jede Änderung
brauchte also Abbild, Boot-Test und danach einen Neustart-Hinweis.
**Entscheidung:** Penumbra kommt als Paket `nocta-notes` (`packaging/notes-deb.sh`) aus derselben Paketquelle. Eine Änderung nur daran löst
`penumbra.yml` aus: bauen, testen, auf Debian 13 starten, veröffentlichen. Das Abbild baut dann nicht. Die Nummer `0.N.ZEIT` hängt nur
vom Stand ab, derselbe Stand aus dem Abbild-Lauf ist also keine neue Fassung.
- Design und Texte (`i18n/notes.json`) stecken im Programm, es passt damit zu jeder Nocta-Version.
- `nocta-desktop` empfiehlt das Paket. apt, nala und das App-Center holen es beim Umstieg von selbst dazu, und Entfernen nimmt Nocta nicht
  mit. `Replaces` hat keine Versionsgrenze, damit auch ein älteres `nocta-desktop` Penumbra nicht überschreibt.
- Zwei Läufe dürfen die Quelle füllen. Der Anhang `sperre` lässt immer nur einen an die Liste, der andere Eintrag bleibt dabei stehen.
- Im App-Center lassen sich Apps jetzt einzeln aktualisieren, Bibliotheken weiter nur zusammen.
**Alternativen:** `Depends` statt `Recommends` (verworfen: Penumbra entfernen hieße Nocta entfernen); gemeinsame Concurrency-Gruppe statt
Sperre (verworfen: GitHub wirft dort wartende Läufe weg); alle Apps einzeln (später möglich, hier nicht gewünscht).
