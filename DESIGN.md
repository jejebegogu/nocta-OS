# DESIGN – Nocta Design-System

Werte stehen verbindlich in `design/tokens.toml`. Diese Datei erklärt **Regeln und Absicht**.
Wer eine Oberfläche baut, nutzt ausschließlich Tokens – keine frei erfundenen Farben,
Radien oder Zeiten.

## Leitidee
*Ruhig, dunkel, präzise.* Inhalte stehen im Vordergrund, Chrome tritt zurück. Tiefe entsteht
durch Licht (Schatten, Blur, feine 1-px-Kanten in 8 % Weiß), nicht durch Linien und Rahmen.
Inspiration: die Material-Ruhe von macOS und die Glas-Optik von Deepin – aber mit eigener
Geometrie (rechts angeordnete Fenster-Knöpfe, eigene Dock-Form, eigenes Indigo-Akzentschema).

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
- **Fensterdekoration:** Titel zentriert `text-secondary` (aktiv: `text-primary`),
  Knöpfe rechts: Minimieren, Maximieren, Schließen als 13-px-Kreise, Symbol erscheint bei Hover.
- **Fokus:** immer sichtbar für Tastaturnutzer (`focus-ring`), nie nur Farbe.

## Barrierefreiheit
Kontraste wie oben, Tastatur vollständig bedienbar, Screenreader über AT-SPI (Qt),
skalierbare Schrift (Einstellung multipliziert die Größen-Skala).
