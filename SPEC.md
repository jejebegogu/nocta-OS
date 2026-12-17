# SPEC – Projektanforderungen (verbindlich)

Diese Datei fasst die verbindlichen Anforderungen des Auftraggebers zusammen. Sie ist die
Referenz für jeden Soll-/Ist-Vergleich. Änderungen nur auf ausdrücklichen Wunsch des
Auftraggebers.

## 1. Ziel
Modernes, leistungsfähiges, langfristig alltagstaugliches Betriebssystem mit **eigener
Desktop-Umgebung**, hochwertigem Design und breiter Softwarekompatibilität.
Eine bestehende Linux-Distribution ist als Basis erlaubt, ein eigener Kernel ist nicht
erforderlich. Funktionierende Komponenten werden nicht unnötig neu entwickelt.

## 2. Technik
- Linux-Basis, langfristige Unterstützung physischer Hardware.
- Stabilität, Performance, Sicherheit, Wartbarkeit.
- Kompatibel mit bestehenden Linux-Anwendungen.
- **Paketmanagement:** volle Unterstützung von APT, DPKG, DEB; bestehende Paketquellen;
  WinGet-Integration *untersuchen*; grafische und terminalbasierte Verwaltung; kein eigener
  Paketmanager nötig.
- **Windows-Kompatibilität:** EXE-Dateien möglichst nativ und nahtlos ausführen.
  **Kein Wine, kein Proton, nichts darauf Basierendes.** Eigene Lösung: PE-Format, DLLs,
  Windows-APIs, Systembibliotheken. Schrittweise Entwicklung erlaubt, volle Kompatibilität
  ist Langfristziel. Windows-Apps sollen sich wie Linux-Apps bedienen lassen.

## 3. Eigene Desktop-Umgebung
- Muss eigenständig entwickelt werden.
- **Verboten als Basis der Oberfläche:** KDE Plasma, GNOME, Deepin DDE, COSMIC, Budgie,
  Pantheon, XFCE, Cinnamon.
- **Erlaubt:** Bibliotheken, UI-Frameworks, Grafiktechnologien, Display-Protokolle, Backends.
- Eigene visuelle Identität, Fensterverwaltung, Bedienkonzept.

## 4. Design und UX
- Design ist zentrale Anforderung. Modern, hochwertig, minimalistisch, konsistent.
  Inspiration macOS und Deepin, **ohne Kopie**.
- Dark Mode (kein Light Mode nötig), abgerundete Fenster/Elemente, Transparenz und Blur,
  dezente Schatten, flüssige Animationen, konsistente Typografie und Icons, harmonische
  Farben, einheitliche Abstände, visuelles Feedback.
- Soll wie ein zusammenhängendes Produkt wirken, nicht wie eine umgestaltete Distribution.
- **Desktop-Funktionen:** Dock/Taskleiste, Systemleiste, Application Launcher, globale Suche,
  Kontrollzentrum, Benachrichtigungszentrum, intuitive Fensterverwaltung, Multi-Monitor,
  Anpassbarkeit. **Keine virtuellen Desktops.**
- **Design-System** für alle eigenen Oberflächen: Farben, Typografie, Abstände, Icons,
  Animationen, Transparenz, Schatten, Buttons, Eingabefelder, Menüs, Dialoge,
  Fensterdekorationen, Interaktionszustände.

## 5. Systemanwendungen (langfristig, eigene Oberflächen)
Dateimanager, Systemeinstellungen, Terminal, Software-Center, Task-Manager, Update-Manager,
Application Launcher, Kontrollzentrum, Benachrichtigungszentrum, Sperrbildschirm,
Anmeldeoberfläche, Installationsassistent, Systemwiederherstellung.
Bestehende Backends erlaubt, sichtbare Oberfläche folgt eigener Designsprache.

**Terminal (Ergänzung 2026-12-17, Auftraggeber):** Bedienung im Stil von *fish*:
Syntaxhervorhebung während der Eingabe, Autovorschläge, übersichtliche farbige Ausgabe.
Umsetzung: `fish` als Standard-Shell (Debian-Paket) im eigenen Nocta-Terminal mit Farbschema
aus den Design-Tokens (siehe D-013).

## 6. Benutzerfreundlichkeit und Performance
Bedienbar ohne Linux-/Terminalkenntnisse; einfache App-Installation; verständliche
Einstellungen und Fehlermeldungen; grafische Verwaltung; wenig manuelle Konfiguration;
einfache Hardwareeinrichtung; hardwarebeschleunigte Grafik; effiziente Animationen und
Speichernutzung; geringe Hintergrundlast; kurze Start- und Reaktionszeiten; zuverlässige
Fehlerbehandlung und Wiederherstellung. Optik darf Performance nicht unverhältnismäßig senken.

## 7. Entwicklungsgrundsätze
Qualität vor Geschwindigkeit · echte Implementierungen statt Demos · keine vorgetäuschten
Funktionen · keine unnötigen Platzhalter · modularer Code · automatisierte Tests ·
regelmäßige Commits · reproduzierbare Builds · Tests in VMs · nichts Destruktives am Host ·
Funktionierendes nicht grundlos ersetzen · Entscheidungen dokumentieren · Fehler beheben
statt umgehen · schwierige Anforderungen nicht eigenmächtig streichen.
Kein Fertigstellungstermin.

## 8. Pflichtdokumentation
README, AGENTS, SPEC, ARCHITECTURE, ROADMAP, PROGRESS, DECISIONS, DESIGN, COMPATIBILITY,
KNOWN_ISSUES. Neue Agenten-Sitzungen müssen ohne großen Kontextverlust weitermachen können.

## 9. Offene, frei entscheidbare Punkte
Distribution, Sprachen/UI-Framework, Grafikarchitektur/Compositor, Umsetzung der
Windows-Kompatibilität, WinGet, Prozessorarchitekturen, Dateisystem, Lizenz,
Hardwareanforderungen, Name, konkrete Optik. Entscheidungen stehen in `DECISIONS.md`.
