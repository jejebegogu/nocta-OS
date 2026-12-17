# DESIGN – Nocta Design-System

Werte stehen verbindlich in `design/tokens.toml`. Diese Datei erklärt **Regeln und Absicht**.
Wer eine Oberfläche baut, nutzt ausschließlich Tokens – keine frei erfundenen Farben,
Radien oder Zeiten.

## Leitidee
*Ruhig, dunkel, präzise – und mit echter Tiefe.* Inhalte stehen im Vordergrund, Chrome tritt
zurück, aber nichts wirkt wie flach auf den Bildschirm geklebt. Eigene Geometrie und eigene
Formensprache; Nocta soll auf den ersten Blick **nicht** wie GNOME (flache Flächen, zentrierter
Titel, runde Einzelknöpfe) aussehen.

## Grundprinzip: Tiefe statt Fläche („Nocta Glass“)
Jede erhabene Fläche wird so gezeichnet, als läge sie physisch über der darunter, mit
Licht von oben. Abgerundete Ecken allein reichen nicht. Pflichtbestandteile:

1. **Lichtverlauf statt Flachfarbe:** Flächen sind oben heller als unten (gewölbte Platte).
2. **Lichtkante oben** (`edge-light`, darunter weich `edge-light-soft`), die nach unten ausblendet.
3. **Dunkle Außenkante** (`edge-dark`) als Bevel – trennt die Fläche vom Grund.
4. **Zwei Schattenebenen:** kurzer, dichter Kontaktschatten (`shadow.window-contact`) plus
   weiter, weicher Raumschatten (`shadow.window-active`/`-inactive`). Inaktive Fenster
   „sinken“ (kleinerer Schatten, mehr Tönung).
5. **Glas:** Titelleisten zeigen den weichgezeichneten Hintergrund, getönt mit
   `window.glass-tint`. Aktuell ist die Quelle das Hintergrundbild; echter Blur über
   Fensterinhalte folgt mit dem GPU-Pfad (KI-COMP-003).
6. **Räumlicher Hintergrund:** Standard-Wallpaper „Nocta Aurora“ (`[wallpaper]`): Lichtfelder
   auf dunklem Grund plus Vignette, damit die Bildmitte nach vorn tritt.
7. **Glanz** (`sheen`) im oberen Drittel kleiner, erhabener Bedienelemente.

Tests sichern das ab (z. B. „oben heller als unten“, „Hintergrund scheint durch“,
„Schatten nimmt weich ab“ in `crates/nocta-compositor/src/chrome.rs`).

## Farben
- Dunkle, leicht blau-kühle Grundtöne (`background`, `surface*`). Kein reines Schwarz
  (zu hart), kein Grau ohne Farbstich (wirkt billig).
- Text in vier Stufen (`primary` → `disabled`). Kontrast `text-primary` auf `surface` ≥ 12:1,
  `text-secondary` ≥ 7:1 (WCAG AAA für Fließtext).
- **Ein** Akzent (`accent`), vom Nutzer wählbar. Akzent nur für: primäre Aktion, Auswahl,
  Fokus, Fortschritt, aktive Schalter. Nie für große Flächen.
- Statusfarben nur mit Icon/Text kombinieren (Farbsehschwäche).

## Tiefe und Material
| Ebene | Token | Blur | Schatten |
|---|---|---|---|
| Desktop | `background` + Wallpaper | – | – |
| Fenster | `surface` | `blur.radius-window` | `shadow.window-*` |
| Panel/Dock | `surface` | `blur.radius-panel` | – |
| Menü/Popover | `surface-raised` | `blur.radius-window` | `shadow.popover` |
| Dialog | `surface-raised` + `overlay` dahinter | ja | `shadow.window-active` |

Blur ist Aufgabe des Compositors. Apps markieren nur Flächen als „durchscheinend“.
Bei schwacher Hardware oder Energiesparmodus: Blur aus, Flächen werden deckend (Alpha → 1).

## Geometrie
- 4-px-Raster (`spacing.*`). Innenabstand von Karten `lg`, von Fenstern `xl`.
- Radien: Steuerelemente `md`, Fenster/Karten `lg`, große Shell-Flächen `xl`.
  Verschachtelte Radien: innen = außen − Abstand (nie größer als außen).
- Fenster: Titelleiste `window.titlebar-height`, 1-px-Kante `border`, Server-Side-Decoration.

## Typografie
Inter (UI) und JetBrains Mono (Terminal/Code), beide frei lizenziert und in Debian
(`fonts-inter`, `fonts-jetbrains-mono`). Größen-Skala im Token-File. Titel `semibold`,
Fließtext `regular`, Buttons `medium`. Keine Versalien-Überschriften.

## Icons
Eigenes Icon-Set „Nocta Glyphs“: 1,5-px-Strich, 16/20/24-px-Raster, runde Linienenden.
App-Icons: abgerundetes Quadrat (Radius 22 % der Kantenlänge) mit dezentem Verlauf.
Bis das eigene Set existiert, dient ein frei lizenziertes Set als Übergang – dokumentiert in
KNOWN_ISSUES, nicht als „fertig“ markiert.

## Bewegung
- Dauer: `instant` (Hover), `fast` (Schalter, Menüs), `normal` (Popover, Panels),
  `slow` (Fenster öffnen/schließen, Launcher).
- Kurven: Einblenden `ease-decelerate`, Ausblenden `ease-accelerate`, Positionswechsel
  `ease-standard`. Fensteröffnen/Minimieren mit Feder (`spring-*`).
- Animiert werden nur `opacity`, `transform` und Blur-Stärke (GPU-günstig), nie Layout.
- Systemeinstellung „Bewegung reduzieren“ ersetzt Bewegungen durch kurze Überblendungen.

## Komponenten (Zustände: normal, hover, pressed, focus, disabled, selected)
- **Button primär:** `accent` Grund, `text-on-accent`, Radius `md`, Höhe 32, Padding x `lg`.
- **Button sekundär:** `state-hover`-Grund auf `surface`, Text `text-primary`.
- **Eingabefeld:** `surface-sunken`, 1 px `border`, Fokus: 2-px-`focus-ring` außen.
- **Schalter:** Spur 36×20, Knopf 16; an = `accent`.
- **Menü:** `surface-raised`, Radius `md`+2, Einträge 28 px hoch, Hover = `state-hover`.
- **Dialog:** max. 480 px breit, Titel `size-title`, Aktionen rechts unten, primäre Aktion außen rechts.
- **Fensterdekoration:** Glas-Titelleiste (`window.titlebar-height`) nach den Tiefe-Regeln.
  Titel **linksbündig**, aktives Fenster mit leuchtendem `accent`-Punkt davor.
  Rechts eine **erhabene Steuerkapsel** (Segmente `window.control-width` × `window.control-height`,
  voll gerundet, mit Kontaktschatten, Glanz und Rille zwischen den Segmenten); Symbole sind
  immer sichtbar. Hover: Schließen glänzend `danger` mit weißem ×, Maximieren `accent`.
  Minimieren folgt mit Dock/Taskleiste (KI-COMP-002).
- **Fokus:** immer sichtbar für Tastaturnutzer (`focus-ring`), nie nur Farbe.

## Barrierefreiheit
Kontraste wie oben, Tastatur vollständig bedienbar, Screenreader über AT-SPI (Qt),
skalierbare Schrift (Einstellung multipliziert die Größen-Skala).
