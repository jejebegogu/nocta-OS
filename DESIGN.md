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
Gesetzt wird immer über `nocta-text`: echter Vorschub, Unterschneidung, Drittelpixel, kein Hinting (D-153).

## Icons
Eigenes Icon-Set „Nocta Glyphs“: 1,5-px-Strich, 16/20/24-px-Raster, runde Linienenden.
App-Icons: abgerundetes Quadrat (Radius 22 % der Kantenlänge) mit dezentem Verlauf.
Erstes eigenes App-Icon: `nocta-terminal` (Theme `Nocta`, erbt von hicolor; foot heißt in Dock und
Launcher „Terminal“). Bis das eigene Set existiert, dient ein frei lizenziertes Set als Übergang – dokumentiert in
KNOWN_ISSUES, nicht als „fertig“ markiert.

## Bewegung
Alles bewegt sich mit denselben Tokens (`[motion]`, QML `Theme.duration*`/`Theme.ease*`,
Rust `nocta_design::motion`):
- **Hover, Auswahl, Füllungen:** `hover` 160 ms, Kurve `ease-out` (0.16, 1, 0.3, 1) – nach einem
  Viertel der Zeit sind schon über 60 % erreicht, der Rest läuft weich aus. Nie linear.
- **Drücken:** `press` 90 ms.
- **Öffnen** (Fenster, Panels, Menüs, Dialoge): `open` 280 ms, Kurve `ease-spring`
  (0.34, 1.32, 0.64, 1) – schießt ~4 % über und federt zurück. Skalierung ab 0,92–0,96 plus
  Deckkraft (Deckkraft schneller, mit `hover`).
- **Schließen/Minimieren:** `close` 190 ms, `ease-accelerate` – kürzer als Öffnen, damit nichts
  im Weg steht.
- **Wertänderungen** (Regler, Balken, Seitenwechsel): `ease-out`, Seiten gleiten 8–10 px hoch.
- Animationen sind unterbrechbar (neues Ziel ab dem aktuellen Wert, kein Sprung).

### Bewegungsprinzipien (verbindlich für jedes Element, auch neue)
Nocta wirkt **verspielt und flüssig**. Diese Regeln gelten ohne Rückfrage für alles, was neu
dazukommt; ein neues Element bekommt eine eigene Animation, die diesen Regeln folgt. Nichts
springt: kein Zustand wechselt ohne Bewegung (außer bei „Bewegung reduzieren“ unter Einstellungen → Animationen, D-084).
1. **Schnell rein, sanft abbremsen.** Reaktionen auf Hover und Klick starten sofort und steil
   (`ease-out`) und laufen weich aus. Kurz halten (`hover`/`normal`), nie träge.
2. **Schweben statt Aufhellen.** Hover hebt ein Element an: ein paar Pixel nach oben und leicht
   zur Seite (Richtung Leserichtung, also nach rechts), mit etwas stärkerem Schatten. Bloßes
   Aufhellen des Hintergrunds reicht nie allein.
   **Schatten mit Gefühl:** Größere schwebende Flächen (Einträge der Seitenleiste, Kacheln,
   Karten) und ausgewählte, angehobene Elemente werfen einen weichen Schatten (mehrere Lagen
   oder Weichzeichner, leicht nach unten versetzt, mit der Höhe größer und weicher). Kleine,
   fest verankerte Bedienelemente (Fensterknöpfe, Symbole in Leisten) bekommen **keinen**
   Schatten – sie würden sonst losgelöst wirken; dort zoomen sie und füllen sich stattdessen.
3. **Füllungen haben eine Richtung.** Farbe erscheint nicht schlagartig, sondern fließt ein:
   von einer Ecke (z. B. links unten), vom Rand oder als wachsender Kreis/Halbkreis. Füllungen
   dürfen langsamer sein als die Bewegung (`slow`), Einfliegen von außen darf beschleunigen
   (`ease-accelerate`).
4. **Dehnen (Stretch).** Was sich von A nach B bewegt (Schalterknopf, Regler, Indikatoren),
   bewegt zuerst die führende Kante und zieht die hintere nach – das Element wird dabei
   kurz länger. Wie stark, hängt vom Tempo ab (schneller gezogen = länger).
5. **Zoomen.** Kleine Bedienelemente (Fensterknöpfe, Symbole) wachsen beim Hover dynamisch
   (schnell, dann langsam), ihre Füllung läuft hinterher ein.
6. **Rollende Zahlen.** Ändert sich eine Zahl, rollen die Ziffern wie bei einem Zahlenschloss:
   die alte Ziffer wandert hinaus, wird dabei gestaucht und dunkler, die neue rollt nach.
7. **Echtes Licht.** Effekte, die mit Wasser oder Glas spielen (Tropfen, Wellen, Glas),
   brechen den echten Hintergrund (Verzerrung, Brechung, Glanz) statt nur eine Fläche
   darüberzulegen.
8. **Federn beim Ankommen.** Was öffnet oder einrastet, darf leicht überschießen (`ease-spring`).
9. **Alles unterbrechbar**, Werte nur aus `[motion]`; Zeitlupe zum Prüfen mit `NOCTA_ANIM_SLOW`.

## Komponenten (Zustände: normal, hover, pressed, focus, disabled, selected)
- **Button primär:** `accent` Grund, `text-on-accent`, Pille (Radius `full`), Höhe 34, Padding x `lg`.
  Gilt für alle Knöpfe mit Text in allen Apps (Einstellungen, Dateien, App-Center, Installer, Aufgaben).
- **Button sekundär:** `state-hover`-Grund auf `surface`, Text `text-primary`.
- **Eingabefeld:** `surface-sunken`, 1 px `border`, Fokus: 2-px-`focus-ring` außen.
- **Schalter:** Spur 36×20, Knopf 16; an = `accent`.
- **Menü:** `surface-raised`, Radius `md`+2, Einträge 28 px hoch, Hover = `state-hover`.
- **Dialog:** max. 480 px breit, Titel `size-title`, Aktionen rechts unten, primäre Aktion außen rechts.
- **Fenster:** eine durchgehende Glasscheibe (Radius `lg`) aus Titelleiste und Körper – gleiche
  Tönung; die Kopfzeile ist nur eine Spur heller (`sheen` 30 %) und endet in einer hauchfeinen, zu den Seiten auslaufenden Kante – Unterschied ja, Deckel nein.
  Titel **linksbündig**, aktives Fenster mit leuchtendem Lagunen-Punkt (`accent`) davor.
  Rechts drei **freistehende Glyphen** Minimieren · Maximieren · Schließen (1,5 px, runde Enden,
  Raster `window.control-width` × `window.control-height`), ohne Kapsel. Unter dem Zeiger hebt
  sich eine kleine Glaspille mit Lichtkante ab; Schließen-Hover ist `danger` (Koralle) mit `text-on-danger`.
- **Glaskante:** Die äußeren `window.bevel` px sind gewölbt: Der Hintergrund wird dort bis
  `window.refraction` px nach außen versetzt gelesen (Lichtbrechung wie bei dickem Glas), zur
  Lichtquelle oben links gewandte Kanten werden heller, abgewandte dunkler (glass.rs `refract`).
- **Mattglas-Körnung** `window.grain` liegt über jeder Glasfläche, damit Glas auch über glattem
  Grund als Material erkennbar ist.
- Apps legen keinen eigenen Schleier über das Glas (foot: `alpha=0`), sonst entsteht ein Band
  zwischen Titelleiste und Inhalt.
- **Tab-Anzeige im Nocta-Terminal** (`tabs.rs`): zugeklappt nur ein Griff (74×18 px, `state-hover`,
  „3 Tabs“ mit Pfeil) rechts im oberen Innenabstand. Ausgeklappt eine 40-px-Leiste, die das Terminal
  nach unten schiebt (`open`/`ease-spring`, zu mit `close`): Karten 28 px hoch, höchstens 200 px
  breit, dahinter ein Plus, links vom Griff ein Zahnrad (dreht sich unter dem Zeiger, öffnet
  Einstellungen → Terminal). Neue Fenster öffnen ausgeklappt, auch mit einem Tab (D-197). Der Griff bleibt beim Klappen unter dem Zeiger. Die Auswahl
  (`state-selected` mit Akzentstrich) dehnt sich beim Wechsel, das × füllt sich rund mit `danger`
  und fehlt beim einzigen Tab. Schrift Inter `size-caption`, unabhängig von Strg+Plus.
- **Systemleiste** (`nocta-panel`): schwebende Glaspille oben, Abstand `spacing.sm` zu Rand und
  Seiten, Höhe `panel.height`. Links Lagunen-Punkt + Titel des aktiven Fensters (ohne Fenster:
  Wortmarke „Nocta“ in `text-secondary`), Mitte Uhrzeit (semibold), rechts Datum (`text-secondary`,
  deutsch: „Do. 17. Dez.“). Keine Symbole ohne echtes Backend. Glas, Rim und Schatten zeichnet
  der Compositor (D-015), die Leiste selbst ist transparent.
  Weitere Bausteine: Trennstrich (1 px, oben und unten auslaufend, Lagunenschimmer), Akkus
  verbundener Geräte (Symbol der Geräteart + gefüllte Batterie + Prozent; unter 25 % `warning`,
  unter 10 % `danger`, lädt `success`), Kalender-Lauftext (230 px, Ränder ausgeblendet, hält unter
  dem Zeiger an). Wird es rechts eng, weicht die Mitte nach links aus.
  „Automatisch verstecken“: Leiste und Insel gleiten zusammen nach oben weg und kommen, wenn der
  Zeiger den oberen Rand berührt; Fenster bekommen den Platz.
  „Leiste anpassen“ (D-215, wie „Dock bearbeiten“): Jeder Baustein sitzt in einer blassen Kapsel mit × (Radius 6, unter
  dem Zeiger `danger`), der gezogene hat einen Rand in `accent`, die anderen gleiten zur Seite (`normal`, `ease-out`).
  Darunter eine Glastafel (712 px, `nocta-panel-edit`) mit dem Vorrat; Nachschub ploppt mit `ease-spring` auf.
- **Insel** (`nocta-island`, D-090): fast schwarze Pille in der Leiste, dahinter ein Schein in den
  Farben des Covers. Laufende Dinge bekommen je eine eigene Pille, die sich wie ein Tropfen
  abschnürt: Timer und Pomodoro mit Kreis (beginnt oben, im Uhrzeigersinn) und Restzeit
  („34 min“, unter einer Minute Sekunden). Klick: Karte 396 px, Breite federt vor der Höhe, Inhalte
  blenden mit Unschärfe über, Reiter unten. Esc oder Klick daneben schließt.
  Der Rechner klappt mit „Mathe ⌄“ zwei Reihen auf (x², xʸ, √, ∛, 1/x, n!, sin, cos, tan, ln, log, π;
  Grad oder Bogenmaß); Insel und Widget wachsen mit und merken sich das getrennt. Hochzahlen
  stehen hoch (2¹²⁸), lange ganze Zahlen in Dreiergruppen auf bis zu drei Zeilen.
- **Desktop-Widgets** (`nocta-widget`, D-091): Glasflächen mit Radius `lg` auf 8-px-Raster, dieselben
  Seiten wie in der Insel. Mit Tastaturfokus eine Lagunen-Kante. Rechtsklick öffnet das Menü.
  „Nocta-Bau“ (D-162): Hammer in einer Scheibe in der Farbe des Zustands, fünf Schritte als Balken; der Hammer schlägt
  nur, solange der Zeiger darauf liegt.
- **Dock** (`nocta-dock`): Glaspille, Vorgabe unten mittig, Abstand `dock.margin`, Kacheln `dock.icon-size`,
  Innenabstand `dock.padding`, Lücke `spacing.sm`. Angeheftete Apps (`~/.config/nocta/dock`, eine
  Desktop-ID je Zeile) zuerst, laufende nicht angeheftete hinter einem Trenner. Laufend = Punkt
  `text-secondary` unter dem Icon, aktiv = Lagunen-Punkt. Hover: Glaskachel `state-hover` hinter
  dem Icon, Icon hebt sich 2 px; gedrückt: Icon sinkt und schrumpft auf 94 %. Klick: App ohne
  Fenster starten; aktives Fenster minimieren; sonst nach vorn holen bzw. zurückholen.
  Einstellbar (Einstellungen → Dock, D-104): Größe 28–96 px (alle Maße wachsen mit), Rand unten,
  links oder rechts, Ausrichtung, über die ganze Kante gestreckt, Verstecken (gleitet
  aus dem Bild, klappt am Rand aus). Widgets sind so hoch wie ein Symbol; an der Seite
  stehen sie schmal. Rechtsklick öffnet das Menü auf demselben Bildschirm.
  Steht der Zeiger 250 ms auf einer Kachel, erscheint ihr Name als Glasschild daneben (30 px hoch,
  `size-body`); zum Nachbarn wandert es sofort mit. Beim Ziehen und im Menü ist es weg.
  Laufende Apps zeigen stattdessen nach 400 ms ihre Fenster (`nocta-dock-preview`, D-188): ein Live-Bild im
  Seitenverhältnis des Fensters (Radius `lg`, Kante `border`, Schatten), darüber eine Glas-Pille (30 px) mit Symbol,
  Titel und ×. Hinter dem Bild liegt `surface-sunken` mit 90 %, damit durchsichtige Fenster lesbar bleiben. Unten nebeneinander, höchstens 380×160, am seitlichen Dock untereinander, höchstens 280×180 (viele
  Fenster: kleiner). Pille mit Abstand `spacing.sm` oder halb auf der Oberkante („Dock bearbeiten“ → Vorschau), dort und
  unter Einstellungen → Dock abschaltbar, dann erscheint nur der Name. Hover: Kante `accent`, Pille `state-hover`, ×
  auf `danger`. Minimierte in `text-secondary`.
  Die Vorschau bleibt 300 ms stehen, damit der Zeiger hinüberkommt.
  Mit dem Startmenü (Super) klappt es aus, auch über einem Vollbild, und geht mit ihm wieder (D-213).
  Verschieben (D-119): Ab 8 px Zug hängt die Kachel angehoben am Zeiger, die anderen gleiten mit
  `motion.normal` beiseite. Platzhalter sind unsichtbar; beim Ziehen und Bearbeiten zeigen sie einen
  Umriss in `accent` auf `accent-subtle`, der dehnbare mit Doppelpfeil. „Dock bearbeiten“ öffnet
  daneben eine Glastafel (568 px, `nocta-dock-edit`) mit Angebot und Reglern; jede Kachel trägt dann
  einen ×-Knopf (Radius 8, unter dem Zeiger `danger`). Alles gilt sofort, „Fertig“ schließt nur.
  Apps ohne Icon bekommen ein Ersatz-Icon: abgerundetes Quadrat (22 %) im Palettenverlauf mit Initial.
- **Bildschirme umschalten** (Super+P, vom Compositor gezeichnet): Karte wie bei Alt+Tab mit vier Feldern. Jedes zeigt
  zwei Monitore: `accent` = an, blass = aus, heller Balken = Arbeitsfläche. Darunter der Name, beim geltenden Modus
  „Aktiv“. Nachfrage und Hinweise als kleine Karte in der Mitte.
- **Dia-Karussell** (von unten hochwischen und halten, vom Compositor gezeichnet; D-231): Rundmagazin über dem abgedunkelten
  Hintergrundbild. Rücken im dunklen Ton der App mit Symbol und Name, das vordere Dia steht angehoben im Rahmen darüber,
  sein Titel als Pille oben. Leere Dias grau und ohne Aufschrift, der Tellerrand in `accent`.
- **Startmenü** (`nocta-launcher`, Super antippen; D-131): Glasfläche 640×524 px auf der Overlay-Ebene mit
  exklusiver Tastatur, 10 px Abstand zu Dock und Rand. Steigt beim Öffnen kurz auf, die Kacheln kommen gestaffelt nach.
  Oben das Suchfeld als eingelassenes Glas (`surface-sunken` 45 %, Radius `lg`) mit Lupe und Lagunen-Cursor. Darunter
  „Angeheftet“ (sechs Spalten, Symbol mit Name auf höchstens zwei Zeilen) oder per Pille „Alle Apps“ (Liste mit
  Buchstaben in `accent`); der Wechsel schiebt seitlich. Tippen zeigt sofort Treffer: Auswahl = `state-selected` mit
  Lagunen-Haarlinie und Hinweis „Enter“. Unten Name, Einstellungen, Sperren und Ein/Aus; Ein/Aus klappt in derselben
  Zeile zu „Standby“, „Neu starten“, „Ausschalten“ (`danger`) auf. Rechtsklick auf eine App: anheften, lösen, ins Dock.
  Esc, Klick daneben oder erneut Super schließen. Zwischenablage (Super+V; flache Zeilen mit kleiner Bildvorschau, D-136) und Emoji (Super+.) bleiben eigene Listen.
- **Kontrollzentrum** (`nocta-control`, Klick auf das rechte Drittel der Leiste): Glasfläche
  360 px, oben rechts unter der Leiste. Nur Regler mit echtem Backend – WLAN-Kachel (nmcli; an =
  `accent-subtle` mit Lagunen-Glyphe, Untertitel Netzname), Lautstärke (wpctl, Lautsprecher-Glyphe
  schaltet stumm), Helligkeit (Backlight), Akku (nur Anzeige, ≤ 15 % ohne Laden in `danger`).
  Regler: Spur 6 px `surface-sunken`, Füllung `accent`, Knopf als weiße Glasperle 18 px mit Schatten.
  Fehlen alle Backends, steht dort ehrlich „Keine Regler verfügbar“.
- **Mitteilungen:** `nocta-notifyd` ist der Notification-Daemon (org.freedesktop.Notifications).
  Toast oben rechts unter der Leiste (360 px, Glas vom Compositor): Icon 32 px, „App · jetzt“
  in `text-tertiary`, Titel semibold (kritisch in `danger`), Text bis drei Zeilen; mehrere neue
  Mitteilungen → nur die neueste plus „+N weitere“ in `accent`. Klick schließt (Aktion „default“).
  Mitteilungszentrum (`nocta-notifications`, Klick auf die Uhr): oben mittig, Kopf „Mitteilungen“,
  Schalter „Nicht stören“ (Spur 36×20, Knopf mit Mond), Pille „Alle löschen“, Verlauf (max. 50).
  „Nicht stören“ unterdrückt Toasts außer kritischen; der Verlauf läuft weiter.
- **Sperrbildschirm** (`nocta-lock`, Super+L): deckend, weil der Compositor gesperrt nichts
  anderes zeigt – Nocta-Hintergrund in 1/8 Auflösung weich hochskaliert (wirkt wie starker Blur),
  28 % abgedunkelt. Uhr 112 px Inter Light mittig im oberen Drittel, Datum darunter in
  `text-secondary`. Glaskarte 340×236 (`surface`, Glanz oben, Lichtkante, Körnung `window.grain`,
  dreistufiger weicher Schatten): Avatar 60 px (Verlauf `accent` → `glow-lagoon`, Initiale),
  Benutzername semibold, eingelassenes Passwortfeld als Pille (Punkte statt Zeichen, Cursor in
  `accent`, Rand `focus-ring`), darunter „Enter zum Entsperren“ / „Wird geprüft …“ /
  „Falsches Passwort“ (Rand und Text in `danger`). Esc leert das Feld.
- **Anmeldung** (`nocta-greeter` unter greetd): derselbe Aufbau wie der Sperrbildschirm, damit
  Anmelden und Entsperren gleich aussehen. Bei mehreren Benutzern Chevrons links/rechts vom Namen,
  Wechsel mit ←/→ oder Tab; Hinweis „Enter zum Anmelden · ← → Benutzer“. Ohne anmeldbare
  Benutzer wird erst der Name eingetippt, dann das Passwort.
- **System-Apps (Qt/QML):** Fenstergrund transparent, das Glas zeichnet der Compositor. Bausteine
  in `shell/Nocta/Design`: `NGroup` (eingelassene Platte, 16 % Schwarz, Radius `lg`, weiche
  Lichtkante; Titel in Versalien `caption`, daneben ein Trennstrich `border-strong` bis zum Rand), `NRow` (Titel/Untertitel links, Steuerelement rechts,
  Trennlinie `border` ab dem Textanfang), `NSwitch`, `NSlider` (wie Kontrollzentrum), `NGlyph`
  (Linien-Glyphen 1,5 px). Seitenleiste 224 px, 14 % Schwarz, Einträge 36 px mit Glyph auf
  24-px-Plättchen (gewählt: Plättchen `accent`, Zeile `state-selected`).
- **Einstellungen** (`nocta-settings`): WLAN, Ton, Anzeige, Mitteilungen, Energie, Über dieses
  System (Kopfkarte mit Lagune→Koralle-Verlauf). Fehlt ein Backend, ist der Regler deaktiviert und
  der Untertitel sagt warum. „Aussehen“ (D-232) bündelt Hintergrund, Farben & Glas, Mauszeiger und Animationen als Reiter
  unter dem Seitentitel (`PageTabs.qml`): Glasleiste, eine Pille gleitet zum gewählten Reiter, der Titel bleibt stehen.
- **Dateien** (`nocta-files`): Seitenleiste „Orte“ (Persönlicher Ordner, XDG-Ordner, Papierkorb,
  Dateisystem, eingehängte Laufwerke unter /media), Werkzeugleiste 52 px mit Zurück/Vor/Hoch,
  Pfad als Brotkrumen-Pillen (aktueller Ordner auf 8 % Weiß), Suchpille 200 px. Raster 112 px:
  Ordner als Glasmappe in Lagune, Dateien als Blatt mit Eselsohr, Farbband je Art (Bild Koralle,
  Audio Sonne, Code `info`, PDF `danger`, Archiv `warning` …) und Endung als Etikett. Auswahl:
  `state-selected` mit Lagunen-Rand. Umbenennen direkt im Raster, Kontextmenü als Glasplatte.
- **Aufgabenverwaltung** (`nocta-tasks`): zwei Lastkarten (Prozessor in Lagune, Speicher in
  Koralle) mit Verlaufsgrafik der letzten 60 s (Fläche mit Verlauf, Linie 1,5 px). Darunter Suche,
  Schalter „Alle Benutzer“, Knopf „Beenden“ (Koralle, getönt). Tabelle auf eingelassener Platte,
  Zeilen 34 px, Initial-Plättchen (eigene Prozesse Lagune), CPU-Balken 60 px (über 50 % `warning`),
  Spaltenkopf zum Sortieren. Bestätigung als Glasdialog über abgedunkeltem Fenster; reagiert das
  Programm nach 3 s nicht, wird „Sofort beenden“ angeboten.
- **Penumbra** (`nocta-notes`): Kopfzeile auf Fensterglas, darunter das Blatt. Darüber schwebt die Werkzeugplatte (Radius
  `xl`, 10 px Abstand): eine Reihe Werkzeuge, darunter Farben und Dicken des gewählten Stifts, Strichproben auf Papier.
  Am Griff gezogen legt sie sich an einen der vier Ränder, seitlich als zwei Spalten; ein Lagunen-Rahmen zeigt die
  künftige Lage. Oben und unten liegt sie auf dem Blatt, seitlich beginnt das Blatt daneben. Waffenrad: ein Glasring mit
  geschliffenen Fugen, die Markierung ist ein leuchtender Keil in Lagune, der auf dem kürzesten Weg gleitet, in der Mitte
  eine Glasperle mit ×, die unter dem Stift korallenrot wird. Glas über dem Blatt: `Glass.qml` (weichgezeichnetes Blatt,
  gebrochene Kante, Tönung, Lagune oben links, Koralle unten rechts, Lichtkante, Körnung).
- **Würfel auf dem Blatt:** Summe in der Tinte der Rechnung, daneben je Würfel seine Form (W4 Dreieck, W6 Quadrat, W8 Raute, W10
  Drachen, W12 Fünfeck, W20 Sechseck). Höchster Wurf in Lagune, Eins in Koralle, abgezogene Würfel gestrichelt.
- **Stift:** Unter dem schwebenden Stift ein kleiner Glasring, beim Aufsetzen 20 % kleiner. Auf dem Papier von Penumbra sitzt
  in der Mitte ein Punkt in Farbe und Dicke des Stifts, beim Radierer ist der Ring so groß wie der Radierer. Die Pipette ist
  eine runde Lupe mit Hex-Wert darunter.
- **Charakterbögen** (`nocta-sheet`, D-233): lose Glaskarten (Radius 18, 22 px Weichzeichnung, Lichtkante oben links) schweben über dem
  Nocta-Hintergrund oder einem eigenen Bild je Kampagne. Rechts das Inhaltsverzeichnis, oben rechts die Konzentration als Pille in Lagune,
  bei Schaden wackelt sie und leuchtet rot. Verlinkte Einträge tragen dieselbe Zahl im Kreis.
- **Fokus:** immer sichtbar für Tastaturnutzer (`focus-ring`), nie nur Farbe.

## Klang (D-062)
Drei Stile, umschaltbar: „Stadion“ (Vorgabe) ist kurz, satt und trocken wie das Menü eines Fußballspiels:
weicher Kick, dunkler Wusch, warmer Synthton. „Flach“ ist ein einziger gleitender Ton ohne Anschläge.
„Selbst gemischt“ gibt
dem Nutzer die Regler dafür. Für die mitgelieferten gilt: ein Ereignis je Klang, keine schrillen Höhen, D-Dur-Pentatonik, Gegenteile laufen
gegenläufig (maximieren steigt, verkleinern fällt), Häufiges (Fenster, Lautstärke) ist leiser als
Meldungen. Neue Klänge nur über `design/sounds/generate.py`, nie als fremde Aufnahme.

## Barrierefreiheit
Kontraste wie oben, Tastatur vollständig bedienbar, Screenreader über AT-SPI (Qt),
skalierbare Schrift (Einstellung multipliziert die Größen-Skala).
