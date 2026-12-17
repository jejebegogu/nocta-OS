# DESIGN – Nocta Design-System

Werte stehen verbindlich in `design/tokens.toml`. Diese Datei erklärt **Regeln und Absicht**.
Wer eine Oberfläche baut, nutzt ausschließlich Tokens – keine frei erfundenen Farben,
Radien oder Zeiten.

## Leitidee
*Licht durch Glas.* Nocta orientiert sich an der Design-Vorlage **Glasshaus** (Liquid Glass,
dunkles Theme): hell und lebendig trotz dunklem Grund, wenige Farben, viel Licht. Eigene
Geometrie und Formensprache; Nocta soll auf den ersten Blick **nicht** wie GNOME aussehen
(keine flachen Flächen, kein zentrierter Titel, keine runden Einzelknöpfe).
Schrift bleibt **Inter** (ausdrücklicher Wunsch, statt Figtree aus der Vorlage).

## Grundprinzip: Tiefe statt Fläche – echtes Glas
Glas ist ein Körper, kein Aufkleber. Jede Glasfläche besteht aus diesen Teilen:

1. **Echtes Durchscheinen:** Der Compositor zeichnet die Szene *hinter* dem Fenster (Hintergrund
   und andere Fenster), zeichnet sie weich (`blur.radius-window`) und sättigt sie
   (`blur.saturation`, 180 %) – wie `backdrop-filter: blur() saturate()`. Das gilt für das
   **ganze Fenster**, nicht nur die Titelleiste. Apps (z. B. das Terminal) zeichnen ihren Grund
   nur noch als leichten Schleier.
2. **Füllung** `surface` (glass, 45 %), aktive Titelleiste dichter `surface-raised` (glass-strong).
3. **Haarlinie** `border` (glass-line) rundum.
4. **Lichtkante (Rim):** Verlauf `edge-light` hell oben-links und unten-rechts, in der Mitte frei.
5. **Glanzlicht** `sheen` radial oben links (später dem Zeiger folgend, KI-COMP-007).
6. **Glaskörper:** helle Oberkante, linke Innenkante `edge-light-soft`, dunkler **Bauch**
   (`belly`) unten im Glas.
7. **Tiefenebene als Schatten:** Kontakt + nah + fern (`shadow.window-*`); inaktive Fenster liegen
   eine Ebene tiefer.
8. **Licht dahinter:** Der Hintergrund trägt Leuchtflecken (`glow-lagoon`, `glow-coral`,
   `glow-sun`) – Glas braucht Farbe, die es brechen kann. Glows sind nur Licht, nie Text oder Fläche.

Höchstens zwei Glasebenen übereinander. Tests sichern das ab (u. a. „Glas zeigt das Fenster
dahinter weichgezeichnet und getönt“ in `crates/nocta-compositor/tests/headless.rs`).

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
- **Fenster:** eine durchgehende Glasscheibe (Radius `lg`) aus Titelleiste und Körper.
  Titel **linksbündig**, aktives Fenster mit leuchtendem Lagunen-Punkt (`accent`) davor.
  Rechts eine **Pill-Steuerkapsel** (Segmente `window.control-width` × `window.control-height`)
  aus dichterem Glas mit Rim; Symbole (1,75 px, runde Enden) immer sichtbar.
  Hover: Schließen `danger` (Koralle) mit `text-on-danger`, Maximieren `accent` mit `text-on-accent`.
  Minimieren folgt mit Dock/Taskleiste (KI-COMP-002).
- **Fokus:** immer sichtbar für Tastaturnutzer (`focus-ring`), nie nur Farbe.

## Barrierefreiheit
Kontraste wie oben, Tastatur vollständig bedienbar, Screenreader über AT-SPI (Qt),
skalierbare Schrift (Einstellung multipliziert die Größen-Skala).
