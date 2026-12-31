//! Glas auf der GPU (GLES): Szene hinter einem Fenster oder einer Shell-Fläche als Textur,
//! Weichzeichnen per Dual-Kawase (halbe Auflösung je Stufe), dann ein Durchgang für die Scheibe:
//! Lichtbrechung an der gewölbten Kante, Sättigung, Licht von oben links, Tönung und Körnung,
//! ausgeschnitten als abgerundetes Rechteck. Dasselbe Ergebnis wie glass.rs + chrome.rs auf der
//! CPU (dort: `frost`, `refract`, `fill_backdrop`, `glass_fill`, `grain`), aber ohne die Szene
//! auszulesen (KI-COMP-005). Nur der GLES-Renderer nutzt das; Pixman bleibt beim CPU-Weg.

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType};
use smithay::backend::renderer::{Bind, Frame, Offscreen, Renderer};
use smithay::utils::{Buffer as BufferCoord, Rectangle, Size, Transform};
use std::time::{Duration, Instant};

/// Gemeinsamer Kopf: smithay ersetzt `//_DEFINES_` und erwartet `tex`, `alpha`, `v_coords`.
pub(crate) const HEAD: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
"#;

/// Dual-Kawase abwärts: Mitte ×4 plus vier Diagonalen, /8. `hp`: halbe Quelltexel (UV).
const DOWN: &str = r#"
uniform vec2 hp;
void main() {
    vec2 uv = v_coords;
    vec4 s = texture2D(tex, uv) * 4.0;
    s += texture2D(tex, uv - hp);
    s += texture2D(tex, uv + hp);
    s += texture2D(tex, uv + vec2(hp.x, -hp.y));
    s += texture2D(tex, uv - vec2(hp.x, -hp.y));
    gl_FragColor = s / 8.0 * alpha;
}
"#;

/// Dual-Kawase aufwärts: acht Abgriffe, /12.
const UP: &str = r#"
uniform vec2 hp;
void main() {
    vec2 uv = v_coords;
    vec4 s = texture2D(tex, uv + vec2(-hp.x * 2.0, 0.0));
    s += texture2D(tex, uv + vec2(-hp.x, hp.y)) * 2.0;
    s += texture2D(tex, uv + vec2(0.0, hp.y * 2.0));
    s += texture2D(tex, uv + vec2(hp.x, hp.y)) * 2.0;
    s += texture2D(tex, uv + vec2(hp.x * 2.0, 0.0));
    s += texture2D(tex, uv + vec2(hp.x, -hp.y)) * 2.0;
    s += texture2D(tex, uv + vec2(0.0, -hp.y * 2.0));
    s += texture2D(tex, uv + vec2(-hp.x, -hp.y)) * 2.0;
    gl_FragColor = s / 12.0 * alpha;
}
"#;

/// Scheibe bzw. Ecken-Flicken. `uv0`/`uvd`: UV-Ursprung und -Ausdehnung des Rechtecks in der
/// Quelltextur, `size`: Rechteck in Pixeln (Szene), `radii`: oben links, oben rechts, unten
/// rechts, unten links. `mode` 0 = Scheibe (innen deckend), 1 = Ecken-Flicken (außen deckend,
/// Szene scharf, ohne Tönung). `glass`: Kantenbreite, Brechung (px), Licht (8-Bit-Stufen),
/// Sättigung. `tintc`: Tönung (RGB, Deckkraft). `grain`: Körnung (8-Bit-Stufen), Pixelmaß.
const GLASS: &str = r#"
uniform vec2 uv0;
uniform vec2 uvd;
uniform vec2 size;
uniform vec4 radii;
uniform vec4 glass;
uniform vec4 tintc;
uniform vec2 grain;
uniform float mode;

// Abstand zur Kante (innen positiv) und Normale nach außen, wie glass::rounded_edge
vec3 edge(vec2 p) {
    vec2 c = size * 0.5;
    vec2 d = p - c;
    float r = d.x < 0.0 ? (d.y < 0.0 ? radii.x : radii.w) : (d.y < 0.0 ? radii.y : radii.z);
    vec2 q = abs(d) - (c - vec2(r));
    vec2 sg = vec2(d.x < 0.0 ? -1.0 : 1.0, d.y < 0.0 ? -1.0 : 1.0);
    if (q.x > 0.0 && q.y > 0.0) {
        float l = max(length(q), 1e-4);
        return vec3(r - l, q.x / l * sg.x, q.y / l * sg.y);
    } else if (q.x > q.y) {
        return vec3(r - q.x, sg.x, 0.0);
    }
    return vec3(r - q.y, 0.0, sg.y);
}

float hash(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

void main() {
    vec2 p = (v_coords - uv0) / uvd * size;
    vec3 e = edge(p);
    float inside = clamp(e.x + 0.5, 0.0, 1.0);
    if (mode > 0.5) {
        float a = 1.0 - inside;
        gl_FragColor = vec4(texture2D(tex, v_coords).rgb, 1.0) * a * alpha;
        return;
    }
    float bevel = glass.x;
    float t = 0.0;
    if (bevel > 0.0 && e.x < bevel) {
        t = clamp(1.0 - max(e.x, 0.0) / bevel, 0.0, 1.0);
    }
    float disp = glass.y * t * t;
    vec2 uv = uv0 + (p + e.yz * disp) / size * uvd;
    vec3 col = texture2D(tex, uv).rgb;
    float l = dot(col, vec3(0.2126, 0.7152, 0.0722));
    col = vec3(l) + (col - vec3(l)) * glass.w;
    // Helles dahinter dämpfen, damit die helle Schrift lesbar bleibt (Werte wie glass::calm)
    if (l > 0.48) {
        col *= (0.48 + 0.05 * (1.0 - exp((0.48 - l) / 0.05))) / l;
    }
    float facing = dot(e.yz, vec2(-0.70710678, -0.70710678));
    float shade = glass.z * pow(t, 1.5) * (facing > 0.0 ? facing : facing * 0.6);
    col = clamp(col + shade / 255.0, 0.0, 1.0);
    col = mix(col, tintc.rgb, tintc.a);
    vec2 px = floor(p * grain.y);
    col = clamp(col + (hash(px) - 0.5) * 2.0 * grain.x / 255.0, 0.0, 1.0);
    gl_FragColor = vec4(col, 1.0) * inside * alpha;
}
"#;

/// Wo liegt der aktive Tab? Chromium gibt ihm die Leistenfarbe. Gesucht wird in einer Zeile über der
/// Schrift, der linke Bildpunkt schreibt den linken Rand, der rechte den rechten (Rot · 256 + Grün,
/// Blau = gefunden). `scan`: Zeile, Einzug durch die Rundung (Pixel).
const SCAN: &str = r#"
uniform vec2 size;
uniform vec3 bar;
uniform vec2 scan;

void main() {
    bool right = v_coords.x * size.x > 1.0;
    float hit = -1.0;
    for (int i = 0; i < 8192; i++) {
        if (float(i) >= size.x) break;
        float x = right ? size.x - 1.0 - float(i) : float(i);
        vec3 d = abs(texture2D(tex, vec2(x + 0.5, scan.x) / size).rgb - bar);
        if (max(d.r, max(d.g, d.b)) < 3.0 / 255.0) {
            hit = right ? min(x + 1.0 + scan.y, size.x) : max(x - scan.y, 0.0);
            break;
        }
    }
    float x = max(hit, 0.0);
    gl_FragColor = vec4(floor(x / 256.0) / 255.0, floor(mod(x, 256.0)) / 255.0, hit < 0.0 ? 0.0 : 1.0, 1.0);
}
"#;

/// Wo liegt das Adressfeld? Es ist das einzige Stück der Leiste, das bis in die Fenstermitte reicht:
/// von dort nach außen, bis die Leistenfarbe kommt. Ausgabe wie `SCAN`; Schrift trifft die
/// Leistenfarbe höchstens in einzelnen Punkten. `scan`: Zeile, so viele Punkte Leiste am Stück.
const FIELD: &str = r#"
uniform vec2 size;
uniform vec3 bar;
uniform vec2 scan;

void main() {
    float dir = v_coords.x * size.x > 1.0 ? 1.0 : -1.0;
    float start = floor(size.x * 0.45);
    float run = 0.0;
    float hit = -1.0;
    for (int i = 0; i < 8192; i++) {
        float x = start + dir * float(i);
        if (x < 0.0 || x >= size.x) break;
        vec3 d = abs(texture2D(tex, vec2(x + 0.5, scan.x) / size).rgb - bar);
        run = max(d.r, max(d.g, d.b)) < 3.0 / 255.0 ? run + 1.0 : 0.0;
        if (run >= scan.y) {
            hit = x - dir * (run - 1.0) + (dir < 0.0 ? 1.0 : 0.0);
            break;
        }
    }
    float x = max(hit, 0.0);
    gl_FragColor = vec4(floor(x / 256.0) / 255.0, floor(mod(x, 256.0)) / 255.0, hit < 0.0 ? 0.0 : 1.0, 1.0);
}
"#;

/// Wo endet die Vorschlagsliste? In einer Spalte rechts neben den Zeilen steht nur ihre Grundfarbe:
/// abwärts, bis etwas anderes kommt. Ausgabe wie `SCAN`. `scan`: Spalte, Pixel je Punkt.
const FOOT: &str = r#"
uniform vec2 size;
uniform vec2 scan;

void main() {
    float start = floor(76.0 * scan.y) + 0.5;
    vec3 ground = texture2D(tex, vec2(scan.x, start) / size).rgb;
    float hit = -1.0;
    for (int i = 1; i < 8192; i++) {
        float y = start + float(i);
        if (y > size.y) break;
        vec3 d = abs(texture2D(tex, vec2(scan.x, y) / size).rgb - ground);
        if (max(d.r, max(d.g, d.b)) > 4.0 / 255.0) {
            // Die Spalte liegt schon in der Rundung, dort endet die Liste etwas früher
            hit = floor(y + 0.5 * scan.y);
            break;
        }
    }
    float y = max(hit, 0.0);
    gl_FragColor = vec4(floor(y / 256.0) / 255.0, floor(mod(y, 256.0)) / 255.0, hit < 0.0 ? 0.0 : 1.0, 1.0);
}
"#;

/// Lesezeichenleiste, erster Schritt: je Spalte, ob dort etwas steht (Rot), und ob es so hoch reicht
/// wie die Kästchen gespeicherter Tabgruppen (Grün). `line`: Mitte der Zeile, Pixel je Punkt.
const COLUMNS: &str = r#"
uniform vec2 size;
uniform vec3 bar;
uniform vec2 line;

float mark(float x, float y) {
    vec3 d = abs(texture2D(tex, vec2(x, y) / size).rgb - bar);
    // Den blassen Grund unter dem Zeiger nicht mitzählen
    return max(d.r, max(d.g, d.b)) > 0.13 ? 1.0 : 0.0;
}

void main() {
    float x = v_coords.x * size.x;
    float any = 0.0;
    for (int i = -8; i <= 8; i++) any = max(any, mark(x, line.x + float(i) * line.y));
    gl_FragColor = vec4(any, mark(x, line.x - 8.5 * line.y), 0.0, 1.0);
}
"#;

/// Zweiter Schritt: Welches Lesezeichen gehört zu dieser Spalte? Spalten mit kleinen Lücken (Symbol,
/// Wörter) zählen zusammen. Ergebnis: Abstand zum linken und rechten Rand, je 16 Bit mit Versatz 64;
/// null = keins. `line`: Breite, Pixel je Punkt.
const RUNS: &str = r#"
uniform vec2 line;

vec2 pack(float v) {
    return vec2(floor(v / 256.0), mod(v, 256.0)) / 255.0;
}

void main() {
    float x = floor(v_coords.x * line.x) + 0.5;
    float gap = 11.0 * line.y;
    vec2 first = vec2(-1.0);
    vec2 last = vec2(-1.0);
    vec2 box = vec2(0.0);
    for (int side = 0; side < 2; side++) {
        float dir = side == 0 ? -1.0 : 1.0;
        float seen = 0.0;
        float f = -1.0;
        float l = -1.0;
        for (int i = 0; i < 1200; i++) {
            float at = x + dir * float(i);
            if (float(i) - seen > gap || at < 0.0 || at > line.x) break;
            vec4 c = texture2D(tex, vec2(at / line.x, 0.5));
            if (c.r > 0.5) {
                if (f < 0.0) f = float(i);
                l = float(i);
                seen = float(i);
                if (side == 0) box.x = max(box.x, c.g); else box.y = max(box.y, c.g);
            }
        }
        if (side == 0) { first.x = f; last.x = l; } else { first.y = f; last.y = l; }
    }
    // Zwischen zwei Lesezeichen: Die Spalte gehört zum näheren
    if (first.x > 0.0 && first.y > 0.0 && first.x + first.y > gap) {
        if (first.x < first.y) { last.y = -1.0; box.y = 0.0; } else { last.x = -1.0; box.x = 0.0; }
    }
    float left = last.x >= 0.0 ? last.x : -first.y;
    float right = last.y >= 0.0 ? last.y : -first.x;
    // Trennstriche sind zu schmal, gespeicherte Tabgruppen haben schon ein eigenes Kästchen
    if ((last.x < 0.0 && last.y < 0.0) || left + right < 6.0 * line.y || box.x + box.y > 0.5) {
        gl_FragColor = vec4(0.0);
        return;
    }
    gl_FragColor = vec4(pack(left + 64.0), pack(right + 64.0));
}
"#;

/// Oberer Streifen eines Browserfensters als Glas (D-145). Chromium zeichnet deckend; hier wird die
/// Rahmenfarbe des Nocta-Themas wieder herausgerechnet (Farbe zu Deckkraft): Was genau so
/// aussieht, wird durchsichtig, hellere Leisten werden ein heller Schleier, Schrift bleibt deckend.
/// Der aktive Tab wird aus der Leiste gelöst und schwebt als Pille mit Farbverlauf am Rand. Das
/// Adressfeld ist deckend dunkel mit einem Farbverlauf, in Ruhe wie mit Vorschlägen.
/// `key`/`bar`: Rahmen- und Leistenfarbe des Themas, `heights`: Unterkante von Adressleiste und
/// Lesezeichenleiste (Pixel), `opts`: Pixel je logischem Punkt, Klarheit (0 = deckend), schwebende
/// Tabs an, `ring_a`…`ring_c`: Verlauf
/// für Tab und Adressfeld. Die vorletzte Zeile der Textur trägt das Ergebnis von `SCAN` und `FIELD`,
/// die letzte das von `RUNS`: Lesezeichen bekommen eine kleinere, ruhigere Pille.
/// Trägt das Fenster das Thema nicht (Ecke oben links hat eine andere Farbe), bleibt alles deckend.
const STRIP: &str = r#"
uniform vec2 size;
uniform vec3 key;
uniform vec3 bar;
uniform vec2 heights;
uniform vec3 opts;
uniform vec3 ring_a;
uniform vec3 ring_b;
uniform vec3 ring_c;

vec3 at(vec2 px) {
    return texture2D(tex, px / size).rgb;
}

float far(vec3 a, vec3 b) {
    vec3 d = abs(a - b);
    return max(d.r, max(d.g, d.b));
}

bool same(vec2 px, vec3 want) {
    return far(at(px), want) < 3.0 / 255.0;
}

float edge_of(float px) {
    vec2 v = texture2D(tex, vec2(px, size.y - 1.5) / size).rg * 255.0;
    return floor(v.x + 0.5) * 256.0 + floor(v.y + 0.5);
}

// Farbe zu Deckkraft: Was wie `ground` aussieht, wird durchsichtig (vormultipliziert)
vec4 lift(vec3 c, vec3 ground) {
    vec3 m = max((c - ground) / (1.0 - ground), (ground - c) / max(ground, 0.004));
    float a = clamp(max(m.r, max(m.g, m.b)), 0.0, 1.0);
    float rest = (1.0 - a) * (1.0 - opts.y);
    return vec4(clamp(c - (1.0 - a) * ground + rest * ground, 0.0, 1.0), a + rest);
}

void main() {
    vec2 p = v_coords * size;
    vec3 c = texture2D(tex, v_coords).rgb;
    float s = opts.x;
    float end = heights.x;
    // Lesezeichenleiste: Leistenfarbe an beiden Rändern und keine Trennlinie zur Adressleiste. Folgt
    // auf die Adressleiste ein Hinweis oder die Seite, liegt dort eine Linie.
    float y = heights.x + 8.0 * s;
    if (same(vec2(1.5 * s, y), bar) && same(vec2(size.x - 1.5 * s, y), bar)) {
        bool line = false;
        for (int i = -3; i <= 3; i++) {
            line = line || !same(vec2(1.5 * s, heights.x + float(i) * 0.5 * s), bar);
        }
        end = line ? end : heights.y;
    }
    // Unterkante der Vorschlagsliste, falls eine offen ist
    float foot = texture2D(tex, vec2(4.5, size.y - 1.5) / size).b > 0.5 ? edge_of(4.5) : 0.0;
    bool page = p.y > end;
    if (!same(vec2(2.5 * s, 2.5 * s), key) || (page && foot == 0.0)) {
        gl_FragColor = vec4(c, 1.0) * alpha;
        return;
    }

    float ring = 0.0;
    float shadow = 0.0;
    float shine = 0.0;
    vec3 ringc = ring_a;
    if (opts.z > 0.5 && p.y < 40.0 * s && texture2D(tex, vec2(0.5, size.y - 1.5) / size).b > 0.5) {
        float l = edge_of(0.5);
        float r = edge_of(1.5);
        if (r - l > 24.0 * s && p.x > l - 14.0 * s && p.x < r + 14.0 * s) {
            // Tab in einer Gruppe: Chromium umrandet ihn oben in der Gruppenfarbe
            float mid = (l + r) * 0.5;
            vec3 g1 = at(vec2(mid, 6.5 * s));
            vec3 g2 = at(vec2(mid, 7.2 * s));
            vec3 g = far(g1, bar) > far(g2, bar) ? g1 : g2;
            bool grouped = far(g, bar) > 0.22;
            vec2 q = abs(p - vec2(mid, 20.0 * s)) - vec2((r - l) * 0.5 - 11.0 * s, 0.0);
            float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - 15.0 * s;
            float cover = clamp(0.5 - d, 0.0, 1.0);
            // Chromiums eigene Umrandung liegt nur am Rand, wo keine Schrift steht
            bool edge = p.y < 10.0 * s || p.y > 31.0 * s || p.x < l + 4.0 * s || p.x > r - 4.0 * s;
            // Weg kommt nur der Tab selbst samt seinen Füßen unten (Viertelkreise mit Radius 12). Daneben
            // liegen schon die Knöpfe mit ihrem Grund unter dem Zeiger.
            float out_x = max(l - p.x, p.x - r) / s;
            vec2 foot_at = vec2(out_x, p.y / s) - vec2(12.0, 28.0);
            bool shape = out_x < 0.5 || (foot_at.x < 1.0 && foot_at.y > -1.0 && length(foot_at) > 11.0);
            c = mix(shape ? key : c, edge ? bar : c, cover);
            if (grouped && p.y >= 38.0 * s) c = g;
            shadow = (1.0 - cover) * 0.34 * exp(-max(d, 0.0) / (3.0 * s)) * smoothstep(8.0, 34.0, p.y / s);
            shine = cover * 0.10 * (1.0 - smoothstep(5.0, 24.0, p.y / s));
            ring = clamp(0.5 - d, 0.0, 1.0) * clamp(0.5 + d + 1.5 * s, 0.0, 1.0);
            float t = clamp((p.x - l + 4.0 * s) / (r - l + 8.0 * s) * 0.85 + p.y / (40.0 * s) * 0.15, 0.0, 1.0);
            vec3 first = grouped ? g : ring_a;
            ringc = t < 0.5 ? mix(first, ring_b, t * 2.0) : mix(ring_b, ring_c, t * 2.0 - 1.0);
        }
    }

    // Tabsuche ganz links: Chromium legt ihr ein Kästchen (6 bis 34) unter den Zeiger, alle anderen Knöpfe
    // haben einen Kreis. Ein Tab an dieser Stelle wäre breiter.
    if (opts.z > 0.5 && p.x < 35.0 * s && p.y > 4.0 * s && p.y < 36.0 * s
        && !same(vec2(7.5, 20.0) * s, key) && same(vec2(35.5, 20.0) * s, key)) {
        c = mix(c, key, clamp(length(p - vec2(20.0 * s)) - 14.0 * s + 0.5, 0.0, 1.0));
    }

    float field = 0.0;
    vec4 inner = vec4(0.0);
    vec2 panel = vec2(0.0);
    if (opts.z > 0.5 && p.y > 40.0 * s && texture2D(tex, vec2(2.5, size.y - 1.5) / size).b > 0.5
        && texture2D(tex, vec2(3.5, size.y - 1.5) / size).b > 0.5) {
        float l = edge_of(2.5);
        float r = edge_of(3.5);
        float mid = (l + r) * 0.5;
        // Mit Vorschlägen wächst das Feld nach oben und wird zur Liste, die unter die Leiste reicht
        bool open = at(vec2(mid, 43.5 * s)).g < bar.g - 0.06;
        // Gesucht wurde knapp unter der Oberkante, dort fehlt noch ein Stück Rundung
        vec3 ground = at(vec2(l + 10.0 * s, 50.0 * s));
        // Beim Tippen umrandet Chromium das Feld; das übernimmt hier der Verlauf. Dieser Rand steht
        // einen Punkt über, gefunden wurde also er und nicht das Feld.
        float focus = far(at(vec2(mid, 47.0 * s)), ground) > 0.12 ? 1.0 : 0.0;
        float add = (open ? 1.9 : focus > 0.5 ? 5.1 : 6.7) * s;
        // Auf ganze Bildpunkte, sonst wirkt der Rand an den geraden Stellen dicker als in der Rundung
        l = floor(l - add + 0.5);
        r = floor(r + add + 0.5);
        mid = (l + r) * 0.5;
        float width = floor(1.5 * s + 0.5);
        float g = clamp((p.x - l) / (r - l), 0.0, 1.0);
        vec3 rim = g < 0.5 ? mix(ring_a, ring_b, g * 2.0) : mix(ring_b, ring_c, g * 2.0 - 1.0);
        // Dunkler Verlauf im Feld, zur Mitte hin die Grundfarbe
        float side = smoothstep(0.0, 1.0, abs(g * 2.0 - 1.0));
        vec3 tint = (rim * rim * mix(0.34, 0.27, g) - ground * 0.35) * side;
        vec3 f = c;
        if (open) {
            panel = vec2(l, r);
            float corner = 16.0 * s;
            float below = foot > 0.0 ? p.y - foot : -99.0 * s;
            vec2 q = vec2(abs(p.x - mid) - (r - l) * 0.5, max(floor(41.0 * s + 0.5) - p.y, below)) + corner;
            float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - corner;
            field = clamp(0.5 - d, 0.0, 1.0);
            if (d > -s && (p.y < heights.x || foot > 0.0)) f = ground;
            // Nach unten läuft der Verlauf aus
            tint *= 1.0 - smoothstep(66.0 * s, foot > 0.0 ? min(foot, 240.0 * s) : end, p.y);
            inner = vec4(clamp(f + tint * (1.0 - far(f, ground)), 0.0, 1.0), 1.0);
            if (d < s && !page) c = bar;
            // Der Rand geht ganz herum, oben am kräftigsten. Ohne gefundenes Ende läuft er vorher aus
            ring = field * clamp(0.5 + d + width, 0.0, 1.0)
                * (foot > 0.0 ? mix(1.0, 0.45, smoothstep(46.0 * s, foot, p.y)) : 1.0 - smoothstep(50.0, 84.0, p.y / s));
            ringc = rim;
        } else if (r - l > 60.0 * s && p.y < heights.x) {
            float upper = floor(46.0 * s + 0.5);
            float bow = (floor(80.0 * s + 0.5) - upper) * 0.5;
            vec2 q = abs(p - vec2(mid, upper + bow)) - vec2((r - l) * 0.5 - bow, 0.0);
            float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - bow;
            field = clamp(0.5 - d, 0.0, 1.0);
            if (d > -3.0 * s) f = ground;
            inner = vec4(clamp(f + tint * (1.0 - far(f, ground)), 0.0, 1.0), 1.0);
            if (d < 3.0 * s) c = bar;
            shadow = (1.0 - field) * 0.30 * exp(-max(d, 0.0) / (3.0 * s)) * smoothstep(48.0, 78.0, p.y / s);
            ring = mix(0.5, 1.0, focus) * field * clamp(0.5 + d + width, 0.0, 1.0);
            ringc = rim;
        }
    }

    if (opts.z > 0.5 && field == 0.0 && !page && p.y > heights.x + s && end > heights.x + s) {
        vec4 v = floor(texture2D(tex, vec2(p.x, size.y - 0.5) / size) * 255.0 + 0.5);
        if (dot(v, vec4(1.0)) > 0.0) {
            float l = p.x - (v.r * 256.0 + v.g - 64.0) - 7.0 * s;
            float r = p.x + (v.b * 256.0 + v.a - 64.0) + 7.0 * s;
            vec2 q = abs(p - vec2((l + r) * 0.5, 100.0 * s)) - vec2(max((r - l) * 0.5 - 12.5 * s, 0.0), 0.0);
            float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - 12.5 * s;
            // Halb unter der Vorschlagsliste: Der Rand gehörte zur Liste, nicht zum Lesezeichen
            if (l < panel.y && r > panel.x) d = 99.0 * s;
            float cover = clamp(0.5 - d, 0.0, 1.0);
            shadow = (1.0 - cover) * 0.20 * exp(-max(d, 0.0) / (2.5 * s));
            shine = cover * (0.045 + 0.06 * (1.0 - smoothstep(88.0, 104.0, p.y / s)));
            ring = 0.55 * cover * clamp(0.5 + d + s, 0.0, 1.0);
            ringc = mix(ring_a, ring_b, clamp((p.x - l) / (r - l), 0.0, 1.0));
        }
    }

    vec4 o = mix(page ? vec4(c, 1.0) : lift(c, key), inner, field);
    // Vormultipliziert übereinander: Schatten, Glanz oben, Rand
    o = vec4(0.0, 0.0, 0.0, shadow) * (1.0 - o.a) + o;
    o = vec4(shine) + o * (1.0 - shine);
    o = vec4(ringc, 1.0) * ring + o * (1.0 - ring);
    gl_FragColor = o * alpha;
}
"#;

#[derive(Clone)]
pub struct Programs {
    down: GlesTexProgram,
    up: GlesTexProgram,
    glass: GlesTexProgram,
    scan: GlesTexProgram,
    field: GlesTexProgram,
    foot: GlesTexProgram,
    columns: GlesTexProgram,
    runs: GlesTexProgram,
    strip: GlesTexProgram,
}

impl Programs {
    pub fn new(r: &mut GlesRenderer) -> Result<Self, String> {
        let hp = [UniformName::new("hp", UniformType::_2f)];
        let down = r.compile_custom_texture_shader(format!("{HEAD}{DOWN}"), &hp).map_err(|e| format!("Blur-Shader (ab): {e}"))?;
        let up = r.compile_custom_texture_shader(format!("{HEAD}{UP}"), &hp).map_err(|e| format!("Blur-Shader (auf): {e}"))?;
        let glass = r
            .compile_custom_texture_shader(
                format!("{HEAD}{GLASS}"),
                &[
                    UniformName::new("uv0", UniformType::_2f),
                    UniformName::new("uvd", UniformType::_2f),
                    UniformName::new("size", UniformType::_2f),
                    UniformName::new("radii", UniformType::_4f),
                    UniformName::new("glass", UniformType::_4f),
                    UniformName::new("tintc", UniformType::_4f),
                    UniformName::new("grain", UniformType::_2f),
                    UniformName::new("mode", UniformType::_1f),
                ],
            )
            .map_err(|e| format!("Glas-Shader: {e}"))?;
        let scan = r
            .compile_custom_texture_shader(
                format!("{HEAD}{SCAN}"),
                &[
                    UniformName::new("size", UniformType::_2f),
                    UniformName::new("bar", UniformType::_3f),
                    UniformName::new("scan", UniformType::_2f),
                ],
            )
            .map_err(|e| format!("Browser-Shader (Tabs): {e}"))?;
        let field = r
            .compile_custom_texture_shader(
                format!("{HEAD}{FIELD}"),
                &[
                    UniformName::new("size", UniformType::_2f),
                    UniformName::new("bar", UniformType::_3f),
                    UniformName::new("scan", UniformType::_2f),
                ],
            )
            .map_err(|e| format!("Browser-Shader (Adressfeld): {e}"))?;
        let foot = r
            .compile_custom_texture_shader(
                format!("{HEAD}{FOOT}"),
                &[UniformName::new("size", UniformType::_2f), UniformName::new("scan", UniformType::_2f)],
            )
            .map_err(|e| format!("Browser-Shader (Vorschläge): {e}"))?;
        let columns = r
            .compile_custom_texture_shader(
                format!("{HEAD}{COLUMNS}"),
                &[
                    UniformName::new("size", UniformType::_2f),
                    UniformName::new("bar", UniformType::_3f),
                    UniformName::new("line", UniformType::_2f),
                ],
            )
            .map_err(|e| format!("Browser-Shader (Spalten): {e}"))?;
        let runs = r
            .compile_custom_texture_shader(format!("{HEAD}{RUNS}"), &[UniformName::new("line", UniformType::_2f)])
            .map_err(|e| format!("Browser-Shader (Lesezeichen): {e}"))?;
        let strip = r
            .compile_custom_texture_shader(
                format!("{HEAD}{STRIP}"),
                &[
                    UniformName::new("size", UniformType::_2f),
                    UniformName::new("key", UniformType::_3f),
                    UniformName::new("bar", UniformType::_3f),
                    UniformName::new("heights", UniformType::_2f),
                    UniformName::new("opts", UniformType::_3f),
                    UniformName::new("ring_a", UniformType::_3f),
                    UniformName::new("ring_b", UniformType::_3f),
                    UniformName::new("ring_c", UniformType::_3f),
                ],
            )
            .map_err(|e| format!("Browser-Shader: {e}"))?;
        Ok(Self { down, up, glass, scan, field, foot, columns, runs, strip })
    }
}

thread_local! {
    /// Übersetzte Shader je Renderer (Kontext); ein GLES-Renderer je Thread
    static PROGRAMS: std::cell::RefCell<Option<(smithay::backend::renderer::ContextId<GlesTexture>, Programs)>> =
        const { std::cell::RefCell::new(None) };
}

/// Shader des Renderers (beim ersten Mal übersetzen). None, wenn sie nicht übersetzbar sind –
/// dann bleibt es beim CPU-Glas.
pub fn programs(r: &mut GlesRenderer) -> Option<Programs> {
    let ctx = r.context_id();
    if let Some(p) = PROGRAMS.with(|c| c.borrow().as_ref().filter(|(k, _)| *k == ctx).map(|(_, p)| p.clone())) {
        return Some(p);
    }
    match Programs::new(r) {
        Ok(p) => {
            PROGRAMS.with(|c| *c.borrow_mut() = Some((ctx, p.clone())));
            Some(p)
        }
        Err(e) => {
            tracing::warn!("GPU-Glas nicht verfügbar, CPU-Glas: {e}");
            None
        }
    }
}

/// Glas unter einem Fenster: so grob weichgezeichnet, dass zehn Bilder je Sekunde reichen
pub const HOLD_WINDOW: Duration = Duration::from_millis(100);
/// Leiste, Dock, Menüs: weniger weich und klein, daher öfter
pub const HOLD_SHELL: Duration = Duration::from_millis(50);

thread_local! {
    /// Dann wartet ein zurückgehaltenes Glas auf seinen neuesten Stand
    static DUE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Muss gezeichnet werden, weil zurückgehaltenes Glas jetzt dran ist? (Taktgeber der Backends)
pub fn due() -> bool {
    DUE.with(|d| {
        let now = d.get().is_some_and(|t| Instant::now() >= t);
        if now {
            d.set(None);
        }
        now
    })
}

/// Was ein Glas-Element von der GPU braucht
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Request {
    pub pane: Pane,
    /// Blur-Stufen (`levels_for`)
    pub levels: u32,
    /// Kantenlänge der Ecken-Flicken unten (Szenenpixel), 0 = keine
    pub corner: i32,
    /// Bewegt sich dahinter nur Inhalt (ein Video, eine Animation), so lange bleibt das Glas stehen
    pub hold: Duration,
}

/// Fertige Texturen samt stabiler Element-Ids (neu nur, wenn sich der Inhalt ändert)
#[derive(Clone)]
pub struct Output<T> {
    pub pane: (T, smithay::backend::renderer::element::Id),
    pub corners: Option<((T, smithay::backend::renderer::element::Id), (T, smithay::backend::renderer::element::Id))>,
}

type CornerTex<T> = Option<((T, smithay::backend::renderer::element::Id), (T, smithay::backend::renderer::element::Id))>;

/// Zwischenspeicher getrennt nach Bildschirm (Hash des Namens): Ein Fenster über zwei
/// Bildschirmen hat auf jedem ein anderes Glas.
pub struct PerOutput<C>(std::cell::RefCell<Vec<(u64, std::rc::Rc<std::cell::RefCell<C>>)>>);

impl<C> Default for PerOutput<C> {
    fn default() -> Self {
        Self(std::cell::RefCell::new(Vec::new()))
    }
}

impl<C: Default> PerOutput<C> {
    pub fn of(&self, output: u64) -> std::rc::Rc<std::cell::RefCell<C>> {
        let mut v = self.0.borrow_mut();
        if let Some((_, c)) = v.iter().find(|(o, _)| *o == output) {
            return c.clone();
        }
        let c = std::rc::Rc::new(std::cell::RefCell::new(C::default()));
        v.push((output, c.clone()));
        c
    }

    pub fn forget(&self, output: u64) {
        self.0.borrow_mut().retain(|(o, _)| *o != output);
    }
}

/// Zwischenspeicher je Fenster bzw. Shell-Fläche (in deren user_data)
pub struct Cache<T> {
    scene: Option<(u64, T)>,
    /// Lage der Elemente dahinter (`render::layout_key`) und Zeitpunkt der letzten Aufnahme
    taken: Option<(u64, Instant)>,
    blurred: Option<((u64, u32), T, (i32, i32))>,
    out: Option<((u64, Request), (T, smithay::backend::renderer::element::Id), CornerTex<T>)>,
}

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self { scene: None, taken: None, blurred: None, out: None }
    }
}

/// GPU-Glas für eine Szene (Schlüssel `key`, aus render::scene_key) erzeugen bzw. aus dem Cache.
/// `draw_scene` zeichnet die Szene in eine Textur, falls sie neu ist. Hat sich bei gleicher Lage
/// (`layout`) nur Inhalt geändert, höchstens einmal je `req.hold`; den letzten Stand holt `due` nach.
pub fn run(
    r: &mut GlesRenderer,
    cache: &std::cell::RefCell<Cache<GlesTexture>>,
    (mut key, layout): (u64, u64),
    size: (i32, i32),
    req: &Request,
    draw_scene: impl FnOnce(&mut GlesRenderer) -> Option<GlesTexture>,
) -> Option<Output<GlesTexture>> {
    use smithay::backend::renderer::element::Id;
    let progs = programs(r)?;
    let mut c = cache.borrow_mut();
    if let (Some((k, _)), Some((l, at))) = (&c.scene, c.taken) {
        let next = at + req.hold;
        if *k != key && l == layout && Instant::now() < next {
            key = *k;
            DUE.with(|d| d.set(Some(d.get().map_or(next, |t| t.min(next)))));
        }
    }
    if c.scene.as_ref().is_none_or(|(k, _)| *k != key) {
        let t = draw_scene(r)?;
        c.scene = Some((key, t));
        c.taken = Some((layout, Instant::now()));
        c.blurred = None;
    }
    let scene = c.scene.as_ref()?.1.clone();
    if c.blurred.as_ref().is_none_or(|(k, _, _)| *k != (key, req.levels)) {
        let (b, bs) = blur(r, &progs, &scene, size, req.levels)?;
        c.blurred = Some(((key, req.levels), b, bs));
    }
    let (_, b, bs) = c.blurred.clone()?;
    if c.out.as_ref().is_none_or(|(k, _, _)| *k != (key, *req)) {
        let g = pane(r, &progs, &b, bs, size, &req.pane)?;
        let corners = if req.corner > 0 {
            let l = corner(r, &progs, &scene, size, &req.pane, req.corner, false, false)?;
            let rr = corner(r, &progs, &scene, size, &req.pane, req.corner, true, false)?;
            Some(((l, Id::new()), (rr, Id::new())))
        } else {
            None
        };
        c.out = Some(((key, *req), (g, Id::new()), corners));
    }
    let (_, pane, corners) = c.out.clone()?;
    Some(Output { pane, corners })
}

/// Streifen oben im Browserfenster (Pixel des Bildschirms), siehe `STRIP`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    /// Lage auf dem Bildschirm
    pub area: Rectangle<i32, smithay::utils::Physical>,
    /// Abstand zur Oberkante der Scheibe (Höhe der Titelleiste)
    pub top: i32,
    /// Vorschlagsliste offen: Spalte, in der ihr unteres Ende gesucht wird
    pub list: Option<f32>,
    pub key: [f32; 3],
    pub bar: [f32; 3],
    pub heights: (f32, f32),
    pub scale: f32,
    pub clear: f32,
    /// Aktiver Tab als schwebende Pille, Farben des Verlaufs am Rand
    pub floating: bool,
    pub ring: [[f32; 3]; 3],
}

/// Zwischenspeicher des Streifens je Fenster: neu, wenn Inhalt oder Scheibe sich ändern
pub struct StripCache<T>(Option<StripEntry<T>>);
type StripEntry<T> = ((u64, Strip, smithay::backend::renderer::element::Id), (T, smithay::backend::renderer::element::Id));

impl<T> Default for StripCache<T> {
    fn default() -> Self {
        Self(None)
    }
}

/// Streifen zeichnen: unten die Scheibe des Fensters, darüber der Browser ohne seine Rahmenfarbe.
/// Das Ergebnis ist deckend und liegt über dem Fensterinhalt.
pub fn run_strip(
    r: &mut GlesRenderer,
    cache: &std::cell::RefCell<StripCache<GlesTexture>>,
    key: u64,
    strip: &Strip,
    pane: &(GlesTexture, smithay::backend::renderer::element::Id),
    draw_content: impl FnOnce(&mut GlesRenderer) -> Option<GlesTexture>,
) -> Option<(GlesTexture, smithay::backend::renderer::element::Id)> {
    let mut c = cache.borrow_mut();
    let want = (key, *strip, pane.1.clone());
    if let Some((_, out)) = c.0.as_ref().filter(|(k, _)| *k == want) {
        return Some(out.clone());
    }
    let progs = programs(r)?;
    let content = draw_content(r)?;
    let (w, h) = (strip.area.size.w, strip.area.size.h);
    let whole = Rectangle::<f64, BufferCoord>::from_size((w as f64, h as f64).into());
    let full = Rectangle::from_size(Size::from((w, h)));
    let size = Uniform::new("size", (w as f32, h as f32 + 2.0));
    let rgb = |name: &'static str, c: [f32; 3]| Uniform::new(name, (c[0], c[1], c[2]));
    // Spalten der Lesezeichenleiste (nur, wenn der Streifen so weit reicht)
    let row = Rectangle::<f64, BufferCoord>::from_size((w as f64, 1.0).into());
    let mut columns = texture(r, (w, 1))?;
    let marks = strip.floating && h as f32 >= strip.heights.1 - 1.0;
    if marks {
        let uniforms =
            [Uniform::new("size", (w as f32, h as f32)), rgb("bar", strip.bar), Uniform::new("line", (100.0 * strip.scale, strip.scale))];
        pass(r, &content, row, &mut columns, (w, 1), &progs.columns, &uniforms)?;
    }
    // Inhalt mit zwei Zeilen mehr: Dort steht, wo der aktive Tab und die Lesezeichen beginnen und
    // enden. So braucht der letzte Durchgang nur eine Textur und niemand muss Pixel zurücklesen.
    let mut marked = texture(r, (w, h + 2))?;
    {
        let mut fb = r.bind(&mut marked).ok()?;
        let mut frame = r.render(&mut fb, Size::from((w, h + 2)), Transform::Normal).ok()?;
        frame.clear([0.0; 4].into(), &[Rectangle::from_size(Size::from((w, h + 2)))]).ok()?;
        frame.render_texture_from_to(&content, whole, full, &[full], &[full], Transform::Normal, 1.0, None, &[]).ok()?;
        if strip.floating && w >= 4 {
            // Je zwei Punkte: aktiver Tab, Adressfeld. Gerechnet wird mit der Höhe des Inhalts, nicht
            // der markierten Textur.
            let two = Size::from((2, 1));
            let (src, all) = (Rectangle::from_size((2.0, 1.0).into()), [Rectangle::from_size(two)]);
            for (x, prog, scan) in [(0, &progs.scan, (10.0, 2.0)), (2, &progs.field, (49.5, 3.0))] {
                let uniforms = [
                    Uniform::new("size", (w as f32, h as f32)),
                    rgb("bar", strip.bar),
                    Uniform::new("scan", (scan.0 * strip.scale, scan.1 * strip.scale)),
                ];
                let dst = Rectangle::new((x, h).into(), two);
                frame.render_texture_from_to(&content, src, dst, &all, &[], Transform::Normal, 1.0, Some(prog), &uniforms).ok()?;
            }
        }
        if let Some(x) = strip.list.filter(|_| strip.floating && w >= 5) {
            let one = Size::from((1, 1));
            let uniforms = [Uniform::new("size", (w as f32, h as f32)), Uniform::new("scan", (x, strip.scale))];
            let (src, dst) = (Rectangle::from_size((1.0, 1.0).into()), Rectangle::new((4, h).into(), one));
            let all = [Rectangle::from_size(one)];
            frame.render_texture_from_to(&content, src, dst, &all, &[], Transform::Normal, 1.0, Some(&progs.foot), &uniforms).ok()?;
        }
        if marks {
            let dst = Rectangle::new((0, h + 1).into(), Size::from((w, 1)));
            let all = [Rectangle::from_size(Size::from((w, 1)))];
            let uniforms = [Uniform::new("line", (w as f32, strip.scale))];
            frame.render_texture_from_to(&columns, row, dst, &all, &[], Transform::Normal, 1.0, Some(&progs.runs), &uniforms).ok()?;
        }
        let _ = frame.finish().ok()?;
    }
    let mut dst = texture(r, (w, h))?;
    {
        let mut fb = r.bind(&mut dst).ok()?;
        let mut frame = r.render(&mut fb, Size::from((w, h)), Transform::Normal).ok()?;
        frame.clear([0.0; 4].into(), &[full]).ok()?;
        let below = Rectangle::new((0.0, strip.top as f64).into(), whole.size);
        frame.render_texture_from_to(&pane.0, below, full, &[full], &[], Transform::Normal, 1.0, None, &[]).ok()?;
        let uniforms = [
            size,
            rgb("key", strip.key),
            rgb("bar", strip.bar),
            Uniform::new("heights", strip.heights),
            Uniform::new("opts", (strip.scale, strip.clear, if strip.floating { 1.0 } else { 0.0 })),
            rgb("ring_a", strip.ring[0]),
            rgb("ring_b", strip.ring[1]),
            rgb("ring_c", strip.ring[2]),
        ];
        frame.render_texture_from_to(&marked, whole, full, &[full], &[], Transform::Normal, 1.0, Some(&progs.strip), &uniforms).ok()?;
        let _ = frame.finish().ok()?;
    }
    let out = (dst, smithay::backend::renderer::element::Id::new());
    c.0 = Some((want, out.clone()));
    Some(out)
}

/// Vier Ecken-Flicken: oben links, oben rechts, unten links, unten rechts
pub type Corners<T> = [(T, smithay::backend::renderer::element::Id); 4];

/// Zwischenspeicher der Ecken je Fenster ohne Nocta-Rahmen
pub struct CornerCache<T> {
    scene: Option<(u64, T)>,
    out: Option<((u64, Pane, i32), Corners<T>)>,
}

impl<T> Default for CornerCache<T> {
    fn default() -> Self {
        Self { scene: None, out: None }
    }
}

/// Runde Ecken für Fenster ohne Nocta-Rahmen: Flicken aus der scharfen Szene dahinter, ohne Blur
/// und ohne die Szene auszulesen.
pub fn run_corners(
    r: &mut GlesRenderer,
    cache: &std::cell::RefCell<CornerCache<GlesTexture>>,
    key: u64,
    size: (i32, i32),
    pane: &Pane,
    rp: i32,
    draw_scene: impl FnOnce(&mut GlesRenderer) -> Option<GlesTexture>,
) -> Option<Corners<GlesTexture>> {
    use smithay::backend::renderer::element::Id;
    let progs = programs(r)?;
    let mut c = cache.borrow_mut();
    if c.scene.as_ref().is_none_or(|(k, _)| *k != key) {
        c.scene = Some((key, draw_scene(r)?));
    }
    let scene = c.scene.as_ref()?.1.clone();
    if c.out.as_ref().is_none_or(|(k, _)| *k != (key, *pane, rp)) {
        let mut mk = |right, top| Some((corner(r, &progs, &scene, size, pane, rp, right, top)?, Id::new()));
        let four = [mk(false, true)?, mk(true, true)?, mk(false, false)?, mk(true, false)?];
        c.out = Some(((key, *pane, rp), four));
    }
    c.out.as_ref().map(|(_, o)| o.clone())
}

/// Eine Textur im Vorrat; frei, sobald sie niemand sonst mehr hält
struct Pooled {
    context: smithay::backend::renderer::ContextId<GlesTexture>,
    size: (i32, i32),
    texture: GlesTexture,
    used: std::time::Instant,
}

/// So lange bleibt eine freie Textur im Vorrat
const POOL_KEEP: std::time::Duration = std::time::Duration::from_secs(3);

thread_local! {
    static POOL: std::cell::RefCell<Vec<Pooled>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Textur zum Hineinzeichnen, wenn möglich eine schon benutzte (Inhalt beliebig). Glas braucht je
/// Durchgang rund elf davon; Grafikspeicher dafür jedes Mal neu anzufordern dauert, wenn ein Spiel
/// ihn füllt.
pub fn texture(r: &mut GlesRenderer, size: (i32, i32)) -> Option<GlesTexture> {
    let context = r.context_id();
    let now = std::time::Instant::now();
    let free = POOL.with(|p| {
        let mut p = p.borrow_mut();
        let t =
            p.iter_mut().filter(|t| t.size == size && t.context == context).find_map(|t| t.texture.is_unique_reference().then_some(t))?;
        t.used = now;
        Some(t.texture.clone())
    });
    if free.is_some() {
        return free;
    }
    let texture: GlesTexture = r.create_buffer(Fourcc::Abgr8888, Size::from(size)).ok()?;
    POOL.with(|p| p.borrow_mut().push(Pooled { context, size, texture: texture.clone(), used: now }));
    Some(texture)
}

/// Länger nicht gebrauchte Texturen freigeben (einmal je Sekunde aus main.rs)
pub fn trim_pool() {
    POOL.with(|p| p.borrow_mut().retain_mut(|t| t.used.elapsed() < POOL_KEEP || !t.texture.is_unique_reference()));
}

/// Ein Durchgang: `src` (ganz) nach `dst` (ganz), mit Programm und Uniforms.
fn pass(
    r: &mut GlesRenderer,
    src: &GlesTexture,
    src_rect: Rectangle<f64, BufferCoord>,
    dst: &mut GlesTexture,
    dst_size: (i32, i32),
    prog: &GlesTexProgram,
    uniforms: &[Uniform<'_>],
) -> Option<()> {
    let mut fb = r.bind(dst).ok()?;
    let size = Size::from(dst_size);
    let mut frame = r.render(&mut fb, size, Transform::Normal).ok()?;
    let full = Rectangle::from_size(size);
    frame.clear([0.0; 4].into(), &[full]).ok()?;
    frame.render_texture_from_to(src, src_rect, full, &[full], &[], Transform::Normal, 1.0, Some(prog), uniforms).ok()?;
    let _ = frame.finish().ok()?;
    Some(())
}

/// Weichgezeichnete Szene: `levels` Stufen abwärts (je halbe Größe), dann bis Stufe 1 aufwärts.
/// Liefert Textur und Größe (halbe Szenengröße).
pub fn blur(r: &mut GlesRenderer, p: &Programs, scene: &GlesTexture, size: (i32, i32), levels: u32) -> Option<(GlesTexture, (i32, i32))> {
    let levels = levels.clamp(1, 6);
    let mut sizes = vec![size];
    for i in 1..=levels {
        let (w, h) = sizes[i as usize - 1];
        sizes.push(((w / 2).max(1), (h / 2).max(1)));
    }
    let mut texs: Vec<GlesTexture> = Vec::new();
    // abwärts
    let mut src = scene.clone();
    for i in 1..=levels as usize {
        let (sw, sh) = sizes[i - 1];
        let mut dst = texture(r, sizes[i])?;
        let hp = Uniform::new("hp", (0.5 / sw as f32, 0.5 / sh as f32));
        pass(r, &src, Rectangle::from_size((sw as f64, sh as f64).into()), &mut dst, sizes[i], &p.down, &[hp])?;
        texs.push(dst.clone());
        src = dst;
    }
    // aufwärts bis Stufe 1
    for i in (1..levels as usize).rev() {
        let (sw, sh) = sizes[i + 1];
        let mut dst = texture(r, sizes[i])?;
        let hp = Uniform::new("hp", (0.5 / sw as f32, 0.5 / sh as f32));
        pass(r, &src, Rectangle::from_size((sw as f64, sh as f64).into()), &mut dst, sizes[i], &p.up, &[hp])?;
        src = dst;
    }
    Some((src, sizes[1]))
}

/// Stufenzahl für einen Blur-Radius (Szenenpixel, wie glass::frost). frost wirkt mit drei
/// Boxdurchgängen auf Viertelgröße etwa wie ein Gauß mit σ ≈ radius; Dual-Kawase mit n Stufen
/// grob wie σ ≈ 1,2 · 2^n. Abgeglichen im Test `pane_matches_cpu_glass` (radius 40 → 5 Stufen).
pub fn levels_for(radius: f32) -> u32 {
    (radius.max(1.0) / 1.2).log2().round().clamp(1.0, 6.0) as u32
}

/// Bildschirmausschnitt, den eine Scheibe braucht: sie selbst plus Reichweite von Blur und
/// Brechung. Auf dem Raster der gröbsten Blur-Stufe, damit das Ergebnis dem ganzen Bildschirm
/// gleicht; nur am Bildschirmrand krumm.
pub fn region(pane: &Pane, levels: u32, size: (i32, i32)) -> Rectangle<i32, smithay::utils::Physical> {
    let grid = 1 << levels;
    let m = if levels == 0 { 0 } else { 4 * grid + pane.refraction.ceil() as i32 + 1 };
    let axis = |at: i32, len: i32, full: i32| {
        let a = ((at - m).max(0) / grid * grid).min(full - 1);
        let b = ((at + len + m + grid - 1).div_euclid(grid) * grid).clamp(a + 1, full);
        (a, b - a)
    };
    let (x, w) = axis(pane.x, pane.w, size.0);
    let (y, h) = axis(pane.y, pane.h, size.1);
    Rectangle::new((x, y).into(), (w, h).into())
}

/// Parameter einer Scheibe (Szenenpixel)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pane {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// oben links, oben rechts, unten rechts, unten links
    pub radii: [f32; 4],
    pub bevel: f32,
    pub refraction: f32,
    pub light: f32,
    pub saturation: f32,
    /// Tönung: RGB (0..1) und Deckkraft
    pub tint: [f32; 4],
    pub grain: f32,
    /// Rasterpixel je Szenenpixel (für die Körnung)
    pub grain_scale: f32,
}

fn uniforms(pane: &Pane, uv0: (f32, f32), uvd: (f32, f32), mode: f32) -> Vec<Uniform<'static>> {
    vec![
        Uniform::new("uv0", uv0),
        Uniform::new("uvd", uvd),
        Uniform::new("size", (pane.w as f32, pane.h as f32)),
        Uniform::new("radii", (pane.radii[0], pane.radii[1], pane.radii[2], pane.radii[3])),
        Uniform::new("glass", (pane.bevel, pane.refraction, pane.light, pane.saturation)),
        Uniform::new("tintc", (pane.tint[0], pane.tint[1], pane.tint[2], pane.tint[3])),
        Uniform::new("grain", (pane.grain, pane.grain_scale)),
        Uniform::new("mode", mode),
    ]
}

/// Scheibe rendern: liefert eine Textur der Größe w×h (vormultipliziert, außerhalb der
/// Rundung durchsichtig). `blurred`: aus `blur`, `bsize` dessen Größe, `scene_size` Szenengröße.
pub fn pane(
    r: &mut GlesRenderer,
    p: &Programs,
    blurred: &GlesTexture,
    bsize: (i32, i32),
    scene_size: (i32, i32),
    pane: &Pane,
) -> Option<GlesTexture> {
    let (w, h) = (pane.w.max(1), pane.h.max(1));
    // Rechteck der Scheibe in Koordinaten der weichgezeichneten Textur
    let (fx, fy) = (bsize.0 as f64 / scene_size.0 as f64, bsize.1 as f64 / scene_size.1 as f64);
    let src = Rectangle::new((pane.x as f64 * fx, pane.y as f64 * fy).into(), (w as f64 * fx, h as f64 * fy).into());
    let uv0 = ((src.loc.x / bsize.0 as f64) as f32, (src.loc.y / bsize.1 as f64) as f32);
    let uvd = ((src.size.w / bsize.0 as f64) as f32, (src.size.h / bsize.1 as f64) as f32);
    let mut dst = texture(r, (w, h))?;
    pass(r, blurred, src, &mut dst, (w, h), &p.glass, &uniforms(pane, uv0, uvd, 0.0))?;
    Some(dst)
}

/// Ecken-Flicken (rp×rp) aus der scharfen Szene: außerhalb der Rundung deckend, innen
/// durchsichtig – wie chrome::corner_patch. `pane`: ganze Scheibe (für die Form), `right`: rechte
/// Ecke, sonst linke; `top`: obere statt untere.
#[allow(clippy::too_many_arguments)]
pub fn corner(
    r: &mut GlesRenderer,
    p: &Programs,
    scene: &GlesTexture,
    scene_size: (i32, i32),
    pane: &Pane,
    rp: i32,
    right: bool,
    top: bool,
) -> Option<GlesTexture> {
    let rp = rp.max(1);
    let x = if right { pane.x + pane.w - rp } else { pane.x };
    let y = if top { pane.y } else { pane.y + pane.h - rp };
    let src = Rectangle::new((x as f64, y as f64).into(), (rp as f64, rp as f64).into());
    // UV so wählen, dass p (in Scheibenpixeln) zur ganzen Scheibe passt
    let (sw, sh) = (scene_size.0 as f32, scene_size.1 as f32);
    let uvd = (pane.w as f32 / sw, pane.h as f32 / sh);
    let uv0 = (pane.x as f32 / sw, pane.y as f32 / sh);
    let mut dst = texture(r, (rp, rp))?;
    pass(r, scene, src, &mut dst, (rp, rp), &p.glass, &uniforms(pane, uv0, uvd, 1.0))?;
    Some(dst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{gles_read, gles_scene_texture, NoctaElement};
    use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
    use smithay::backend::renderer::element::memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement};
    use smithay::backend::renderer::element::Kind;

    fn renderer() -> Option<GlesRenderer> {
        let dev = EGLDevice::enumerate().ok().and_then(|mut it| it.find(|d| d.is_software()))?;
        // SAFETY: Display, Kontext und Renderer leben nur im jeweiligen Test und Thread.
        let display = unsafe { EGLDisplay::new(dev) }.ok()?;
        let ctx = EGLContext::new(&display).ok()?;
        // SAFETY: siehe oben
        unsafe { GlesRenderer::new(ctx) }.ok()
    }

    /// Szene (ARGB8888) als Textur
    fn scene(r: &mut GlesRenderer, px: &[u8], size: (i32, i32)) -> GlesTexture {
        let buf = MemoryRenderBuffer::from_slice(px, Fourcc::Argb8888, size, 1, Transform::Normal, None);
        let e = MemoryRenderBufferRenderElement::from_buffer(r, (0.0, 0.0), &buf, None, None, None, Kind::Unspecified).unwrap();
        gles_scene_texture(r, &[NoctaElement::Memory(e)], size, 1.0, [0.0, 0.0, 0.0, 1.0]).expect("Szene")
    }

    fn plain(x: i32, y: i32, w: i32, h: i32) -> Pane {
        Pane {
            x,
            y,
            w,
            h,
            radii: [0.0; 4],
            bevel: 0.0,
            refraction: 0.0,
            light: 0.0,
            saturation: 1.0,
            tint: [0.0; 4],
            grain: 0.0,
            grain_scale: 1.0,
        }
    }

    /// Skalierung über 100 %: Das Element zeigt die ganze Textur, nicht nur ihre obere linke Ecke
    #[test]
    fn texture_element_uses_whole_texture_when_scaled() {
        use smithay::backend::renderer::element::{Element, Id};
        let Some(mut r) = renderer() else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        let tex = (scene(&mut r, &[255; 150 * 90 * 4], (150, 90)), Id::new());
        let e = crate::decorations::texture_element(&r, &tex, (10, 20).into(), (100, 60).into(), 1.5);
        assert_eq!(e.src(), Rectangle::from_size((150.0, 90.0).into()));
        assert_eq!(e.geometry(1.5.into()), Rectangle::new((15, 30).into(), (150, 90).into()));
    }

    /// Auf der GPU gestreckter Schatten = auf der CPU gestreckter, auch bei doppeltem Raster
    /// (Skalierung über 100 %)
    #[test]
    fn composed_shadow_matches_cpu() {
        use crate::render::SceneCapture;
        let Some(mut r) = renderer() else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        for scale in [1, 2] {
            for active in [true, false] {
                let key = crate::chrome::FrameKey { width: 700, height: 532, active, maximized: false, scale };
                let st = crate::chrome::frame_stretch(&key).unwrap();
                let mut tex = r.compose(&st).expect("Schatten");
                let gpu = gles_read(&mut r, &mut tex, st.size, true).unwrap();
                let cpu = st.expand();
                let (at, worst) = gpu.iter().zip(&cpu).map(|(a, b)| a.abs_diff(*b)).enumerate().max_by_key(|(_, d)| *d).unwrap();
                let px = at as i32 / 4;
                assert!(
                    worst <= 2,
                    "Skalierung {scale}: Abweichung {worst} bei {},{} von {:?}, Schnitt {:?}",
                    px % st.size.0,
                    px / st.size.0,
                    st.size,
                    st.cut
                );
            }
        }
    }

    /// Lage und Farbe bleiben erhalten: oben rot, unten blau, links grün in der Szene muss in der
    /// Scheibe genauso liegen (kein Spiegeln über Offscreen-Texturen hinweg)
    #[test]
    fn pane_keeps_orientation() {
        let Some(mut r) = renderer() else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        let (w, h) = (128, 128);
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                if x < 32 {
                    [0u8, 160, 0, 255] // dunkel genug, dass `glass::calm` nichts dämpft
                } else if y < 64 {
                    [0u8, 0, 255, 255]
                } else {
                    [255u8, 0, 0, 255]
                }
            })
            .collect();
        let t = scene(&mut r, &px, (w, h));
        let p = Programs::new(&mut r).expect("Shader");
        let (b, bs) = blur(&mut r, &p, &t, (w, h), 1).expect("Blur");
        let pn = plain(16, 0, 96, 128);
        let mut g = pane(&mut r, &p, &b, bs, (w, h), &pn).expect("Scheibe");
        let out = gles_read(&mut r, &mut g, (96, 128), true).unwrap();
        let at = |x: i32, y: i32| -> [u8; 4] { out[((y * 96 + x) * 4) as usize..((y * 96 + x) * 4 + 4) as usize].try_into().unwrap() };
        let top = at(60, 10);
        let bottom = at(60, 118);
        let left = at(2, 60);
        assert!(top[2] > 200 && top[0] < 40, "oben rot erwartet: {top:?}");
        assert!(bottom[0] > 200 && bottom[2] < 40, "unten blau erwartet: {bottom:?}");
        assert!(left[1] > 130 && left[0].max(left[2]) < 40, "links grün erwartet: {left:?}");
    }

    /// Ergebnis ähnelt dem CPU-Weg (glass::frost + glass::refract) auf einer weichen Szene
    #[test]
    fn pane_matches_cpu_glass() {
        let Some(mut r) = renderer() else {
            eprintln!("ÜBERSPRUNGEN: kein Software-EGL-Gerät");
            return;
        };
        let (w, h) = (320, 240);
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let b = (128.0 + 100.0 * (x / 23.0).sin()) as u8;
                let g = (128.0 + 100.0 * (y / 17.0).cos()) as u8;
                let rr = if (x as i32 / 40 + y as i32 / 40) % 2 == 0 { 230 } else { 30 };
                [b, g, rr, 255]
            })
            .collect();
        let radius = 40.0;
        let (sat, bevel, refr, light) = (1.4, 14.0, 9.0, 40.0);
        let (x, y, pw, ph) = (60, 40, 200, 150);
        // CPU wie decorations::glass_elements
        let sc = crate::glass::Scene { width: w, height: h, pixels: &px, f: 1.0, id: 0 };
        let m = refr as i32 + 1;
        let padded = crate::glass::frost(&sc, x - m, y - m, pw + 2 * m, ph + 2 * m, radius as i32, sat);
        let lens = crate::glass::Lens { radius: 16.0, bevel, refraction: refr, light };
        let cpu = crate::glass::refract(&padded, m, pw, ph, &lens);
        // GPU
        let t = scene(&mut r, &px, (w, h));
        let p = Programs::new(&mut r).expect("Shader");
        let (b, bs) = blur(&mut r, &p, &t, (w, h), levels_for(radius)).expect("Blur");
        let pn = Pane { radii: [16.0; 4], bevel, refraction: refr, light, saturation: sat, ..plain(x, y, pw, ph) };
        let mut g = pane(&mut r, &p, &b, bs, (w, h), &pn).expect("Scheibe");
        let gpu = gles_read(&mut r, &mut g, (pw, ph), true).unwrap();
        // Vergleich innerhalb der Rundung (Ecken ausgenommen)
        let (mut sum, mut n) = (0f64, 0f64);
        for yy in 20..ph - 20 {
            for xx in 20..pw - 20 {
                let i = ((yy * pw + xx) * 4) as usize;
                for k in 0..3 {
                    sum += (cpu[i + k] as f64 - gpu[i + k] as f64).abs();
                    n += 1.0;
                }
            }
        }
        let mean = sum / n;
        eprintln!("mittlere Abweichung CPU/GPU: {mean:.1} (Stufen {})", levels_for(radius));
        assert!(mean < 14.0, "GPU-Glas weicht zu stark vom CPU-Glas ab: {mean:.1}");
    }
}
