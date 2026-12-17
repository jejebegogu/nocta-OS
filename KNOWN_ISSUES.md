# KNOWN_ISSUES – Bekannte Fehler und Einschränkungen

Format: ID · Komponente · Beschreibung · Workaround/Plan.

## nocta-pe
- **KI-PE-001** · SEH: Hardware-Ausnahmen (Zugriffsverletzung, Division durch 0) und
  `RaiseException` werden nicht an Windows-Programme zugestellt; `SetUnhandledExceptionFilter`
  speichert nur. `__C_specific_handler` bricht mit Meldung ab. Plan: W5 (Signalhandler → Unwinding
  über `.pdata`/`.xdata`).
- **KI-PE-002** · Nur ein Thread: `CreateThread` fehlt; TEB wird nur für den Hauptthread angelegt. Plan: W4.
- **KI-PE-003** · Codepages: ANSI-Codepage ist fest UTF-8 (65001). Programme, die z. B. CP1252-Bytes
  ausgeben, zeigen Umlaute falsch. Plan: Codepage-Tabellen (W4).
- **KI-PE-004** · Standardströme sind ungepuffert (jeder printf ein `write`). Korrekt, aber langsamer
  als msvcrt. Plan: Pufferung mit `fflush`/`setvbuf` bei Datei-I/O (W4).
- **KI-PE-005** · `GetModuleHandle` liefert für eingebaute DLLs 0, da sie kein PE-Image im Speicher
  besitzen. Programme, die per `GetProcAddress(GetModuleHandle("kernel32"))` suchen, scheitern. Plan:
  synthetische Modul-Images mit Exporttabelle (W3).

## nocta-compositor
- noch keine Einträge

## System-Image
- **KI-IMG-001** · Das Entwicklungsimage hat den Benutzer `nocta` mit Passwort `nocta` (sudo). Nur für
  VM-Tests! Der Installationsassistent (M5) legt echte Benutzer an.
- **KI-IMG-002** · Images können in der Entwicklungsumgebung des Agenten nicht gebaut werden
  (deb.debian.org gesperrt). Gebaut und in QEMU gebootet wird in GitHub Actions (`.github/workflows/image.yml`).
- **KI-IMG-003** · Noch keine grafische Sitzung: Das Image bootet in eine Textkonsole. Der
  Compositor braucht dafür das udev/DRM-Backend (M1).

## nocta-compositor (Fortsetzung)
- **KI-COMP-001** · Untere Fensterecken sind eckig: Der Client-Inhalt wird noch nicht abgerundet
  beschnitten (braucht Shader-Clipping im GLES-Renderer). Titelleiste, Schatten und Kontur sind rund.
- **KI-COMP-002** · Kein Minimieren-Knopf: Minimieren ist erst sinnvoll, wenn das Dock (M3) Fenster
  wiederherstellen kann. Bewusst weggelassen statt Attrappe.
- **KI-COMP-003** · Kein echter Blur hinter Fenstern/Panels: das Glas der Titelleisten zeigt derzeit nur das weichgezeichnete *Hintergrundbild*, nicht darunterliegende Fenster. Echter Blur braucht den GLES-Renderpfad (M2). Terminal (foot) deshalb vorerst deckend.
- **KI-COMP-005** · Glas-Titelleiste wird beim Verschieben pro Position neu weichgezeichnet (CPU). Bei großen Fenstern auf schwacher Hardware spürbar; verschwindet mit GPU-Blur (M2).
- **KI-COMP-004** · winit-Backend nur kompiliert, nicht interaktiv getestet.
