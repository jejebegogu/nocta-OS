# AGENTS – Arbeitsanweisungen für Coding-Agenten

## Sitzungsstart (Pflicht)
1. `SPEC.md` (verbindliche Anforderungen), `PROGRESS.md` (Ist-Stand), `ROADMAP.md`,
   `KNOWN_ISSUES.md` lesen. Bei Architekturfragen `ARCHITECTURE.md` und `DECISIONS.md`.
2. `cargo test --workspace` ausführen – grüner Ausgangszustand ist Pflicht, sonst zuerst reparieren.
3. Soll/Ist vergleichen, nächste sinnvolle Aufgabe wählen (Reihenfolge der ROADMAP, Blocker zuerst).

## Harte Regeln (aus SPEC)
- **Kein Wine/Proton** oder davon abgeleiteter Code in `nocta-pe`. Quelle: öffentliche
  Microsoft-Doku und PE/COFF-Spezifikation. Kein Kopieren aus Wine-Quellen.
- Keine Desktop-Umgebung (KDE, GNOME, DDE, COSMIC, Budgie, Pantheon, XFCE, Cinnamon) als Basis.
  Bibliotheken (Qt, Smithay, LayerShellQt, libvterm …) sind erlaubt.
- **Keine vorgetäuschten Funktionen**: Nicht Implementiertes meldet einen klaren Fehler.
  Keine UI-Attrappen ohne Funktion.
- Nie behaupten, etwas sei fertig, ohne Test/VM-Nachweis. PROGRESS.md ehrlich halten.
- Nichts Destruktives am Host; Images/VMs nur in `build/` bzw. temporären Verzeichnissen.
- Schwierige Anforderungen nicht streichen – zerlegen, dokumentieren, weitermachen.

## Konventionen
- Sprache in Doku, Kommentaren, Fehlermeldungen und Commits: **Deutsch**. Bezeichner im Code: Englisch
  (Ausnahme: Windows-API-Namen wie `WriteFile`).
- Jeder Text der Oberfläche hat Deutsch **und** Englisch (D-160): im Code deutsch in `qsTr()`, `nocta::tr()`, `tr()`,
  Englisch in `i18n/apps.json` bzw. `i18n/shell.json` (Penumbra: `i18n/notes.json`); mit Werten `tf!("de {x}", "en {x}")`, in Skripten `t "de" "en"`.
  Desktop-Dateien: `Name=` englisch, `Name[de]=` deutsch. `cargo test -p nocta-i18n` findet Fehlendes.
- Rust: `cargo fmt`, keine Warnungen, `unsafe` nur mit Begründung im Kommentar.
- Farben/Radien/Zeiten nur aus `design/tokens.toml` (Rust: `nocta_design::tokens()`,
  QML: `Nocta.Design.Theme`). Nach Token-Änderung QML neu erzeugen:
  `cargo run -p nocta-design --bin nocta-design-gen -- qml > shell/Nocta/Design/Theme.qml`.
- Jede neue Windows-API-Funktion: in `COMPATIBILITY.md` eintragen, wenn möglich Test-EXE in `tests/pe/`.
- Jede technische Grundsatzentscheidung: neuer Eintrag in `DECISIONS.md` (D-0xx).
- Commits klein und regelmäßig, Nachricht beschreibt *was* und *warum*.

## Nützliche Befehle
| Zweck | Befehl |
|---|---|
| Alle Tests | `cargo test --workspace && tests/system/test_limp.sh` |
| Compositor headless + IPC | `cargo run -p nocta-compositor -- --backend headless --ipc /tmp/n.sock` |
| Boot-Manager in QEMU (Bilder mit `--shots DIR`) | `tests/boot/run.py` |
| EXE mit Bericht starten | `cargo run -p nocta-pe --bin nocta-run -- --report x.exe` |
| Fehlende Importe einer EXE | `x86_64-w64-mingw32-objdump -p x.exe \| grep -A200 'Import Tables'` |
| nocta-pe-Diagnose | `NOCTA_PE_TRACE=1` (fehlende DLLs/Funktionen, unbekannte Klassen), `NOCTA_PE_SEHDEBUG=1` (Ausnahmen, Delphi-Klasse und -Text), `NOCTA_PE_HEAPCHECK=1` (Schutzbytes, Rückverfolgung bei ungültigem Free), `NOCTA_PE_CHROMIUM=<Pfad>` (Chromium für eingebettete Webseiten, auch in den Tests, D-184), `NOCTA_PE_CALLTRACE=1` (jeder API-Aufruf; 32 Bit mit Argumenten und Rückgabe, 64 Bit mit Rücksprungadresse und 6 Argumenten, ohne CRT-DLLs; `NOCTA_PE_CALLTRACE=/pfad` schreibt je Prozess eine Datei `/pfad.<pid>`; `NOCTA_PE_CALLTRACE=ring`: 64 Bit, letzte 600 Aufrufe je Thread erst bei einem Abbruch, Ausnahmen mit Aufrufkette), `NOCTA_PE_WINDUMP=<s>` (Fensterbaum nach s Sekunden Nachrichtenschleife; wird erst bei der nächsten Nachricht ausgegeben) |

## Am Sitzungsende
PROGRESS.md (Datum, was erledigt, was nachgewiesen), ROADMAP-Häkchen, KNOWN_ISSUES aktualisieren,
committen, pushen.
