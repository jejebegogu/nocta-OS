#!/usr/bin/env python3
"""Zeichnet das Umbra-Logo (D-143): ein matter Neumond auf einer durchscheinenden Glaskachel.

    python3 design/chromium/logo.py [ZIEL]     (Vorgabe: system/overlay)

Die Kachel ist wirklich durchsichtig: Dock und Hintergrund scheinen durch. Sie besteht aus demselben
Glas wie Fenster und Widgets, Farben aus design/tokens.toml. Braucht Pillow und numpy.
"""
import sys
import tomllib
from pathlib import Path

import numpy as np
from PIL import Image

SIZES = (512, 256, 128, 64, 48, 32)
FULL = 1536
COLOR = tomllib.loads((Path(__file__).resolve().parents[1] / "tokens.toml").read_text())["color"]
# Krater wie auf dem Mondsymbol: Mitte, Radius (Mond = 1), Tiefe
CRATERS = (
    (-0.36, 0.40, 0.25, 1.0),
    (0.30, 0.55, 0.13, 0.8),
    (0.36, 0.02, 0.29, 1.0),
    (-0.52, -0.14, 0.15, 0.9),
    (-0.10, -0.48, 0.22, 1.0),
    (0.46, -0.52, 0.12, 0.8),
    (-0.02, 0.12, 0.09, 0.7),
    (-0.48, -0.56, 0.08, 0.7),
    (0.70, 0.36, 0.08, 0.7),
)


def smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def over(dst, color, alpha):
    """Farbe mit Deckkraft über das (vormultiplizierte) Bild legen."""
    a = np.asarray(alpha, float)[..., None]
    dst[..., :3] = dst[..., :3] * (1 - a) + np.asarray(color, float) * a
    dst[..., 3:] = dst[..., 3:] * (1 - a) + a


def token(name):
    """Farbe (0…1) und Deckkraft aus design/tokens.toml."""
    v = [int(COLOR[name][i : i + 2], 16) / 255 for i in range(1, len(COLOR[name]), 2)]
    return v[:3], v[3] if len(v) > 3 else 1.0


def draw_tile(img, x, y, px, radius):
    """Kachel aus demselben Glas wie Fenster und Widgets (DESIGN.md „echtes Glas“): Füllung, Licht
    dahinter, Glanzlicht, Bauch, Haarlinie, Lichtkante, Körnung. Der Mond (Radius `radius`) wirft
    einen weichen Schatten hinein."""
    # Abgerundetes Quadrat, Abstand zur Kante innen negativ
    half, corner = 0.94, 0.44
    qx, qy = np.abs(x) - (half - corner), np.abs(y) - (half - corner)
    dist = np.hypot(np.maximum(qx, 0), np.maximum(qy, 0)) + np.minimum(np.maximum(qx, qy), 0) - corner
    inside = np.clip(0.5 - dist / px, 0, 1)

    # Milchglas wie eine aktive Titelleiste, dichter als das Dock darunter
    fill, a = token("surface-raised")
    over(img, fill, inside * a)
    # Leuchtflecken, wie sie durch jedes Nocta-Glas scheinen
    for name, cx, cy, r, k in (("glow-lagoon", -0.75, 0.80, 1.45, 0.62), ("glow-coral", 0.95, -0.80, 1.15, 0.46)):
        d = np.clip(1 - np.hypot(x - cx, y - cy) / r, 0, 1)
        over(img, token(name)[0], inside * k * d * d * (3 - 2 * d))
    # Dunkler Bauch unten, Glanzlicht oben links
    over(img, (0, 0, 0), inside * token("belly")[1] * smooth(0.15, -0.95, y))
    sheen, a = token("sheen")
    over(img, sheen, inside * a * 1.5 * np.exp(-((x + 0.55) ** 2 + (y - 0.80) ** 2) / 0.38))

    # Weicher Schatten des Mondes
    d = np.hypot(x - 0.02, y + 0.06) / radius
    over(img, (0.02, 0.04, 0.07), inside * 0.50 * (1 - smooth(0.80, 1.38, d)))

    # Gewölbte Kante: oben links und unten rechts hell, dazwischen frei; darüber die Haarlinie
    corner_light = np.clip(np.abs(y - x) / 1.7, 0, 1) ** 1.6
    bevel = 1 - smooth(0.0, 0.15, -dist)
    over(img, (1, 1, 1), inside * bevel * 0.13 * corner_light)
    line = inside * (1 - smooth(0.008, 0.022, -dist))
    over(img, (1, 1, 1), line * (0.16 + 0.42 * corner_light))
    # Mattglas-Körnung
    grain = np.random.default_rng(5).normal(0, 0.016, (FULL // 3, FULL // 3)).repeat(3, 0).repeat(3, 1)
    img[..., :3] = np.clip(img[..., :3] + (grain * inside)[..., None] * img[..., 3:], 0, img[..., 3:])


def draw(tile=True):
    """Logo; ohne Kachel nur der Mond, formatfüllend (Startseite)."""
    s = (np.arange(FULL) + 0.5) / FULL * 2 - 1
    x, y = np.meshgrid(s, -s)
    px = 2 / FULL
    img = np.zeros((FULL, FULL, 4))
    radius = 0.655 if tile else 0.99
    if tile:
        draw_tile(img, x, y, px, radius)

    # Mond: Oberfläche als Höhe, daraus Licht von oben links
    u, v = x / radius, y / radius
    rr = u * u + v * v
    z = np.sqrt(np.clip(1 - rr, 0, 1))
    floor = np.zeros_like(u)
    gx, gy = np.zeros_like(u), np.zeros_like(u)
    for cx, cy, r, deep in CRATERS:
        # Zum Mondrand hin gestaucht, wie auf einer Kugel
        k = np.hypot(cx, cy)
        ax = np.array([cx, cy]) / max(k, 1e-6)
        along = ((u - cx) * ax[0] + (v - cy) * ax[1]) / max(np.sqrt(1 - k * k), 0.35)
        across = -(u - cx) * ax[1] + (v - cy) * ax[0]
        e = np.hypot(along, across) / r
        floor = np.maximum(floor, deep * (1 - smooth(0.55, 1.08, e)))
        wall = np.exp(-(((e - 0.93) / 0.17) ** 2)) * deep
        gx += wall * (u - cx) / r
        gy += wall * (v - cy) / r
    light = np.array([-0.50, 0.62, 0.60])
    diffuse = np.clip(u * light[0] + v * light[1] + z * light[2], 0, 1)
    # Innenwand: die dem Licht abgewandte Seite oben links dunkel, unten rechts hell
    relief = -(gx * light[0] + gy * light[1])
    shade = 0.115 + 0.235 * diffuse
    shade = shade * (1 - 0.34 * floor) + 0.050 * relief
    col = np.clip(shade, 0, 1)[..., None] * np.array([0.90, 0.98, 1.10])
    # Ein wenig Reflexion: breiter matter Schimmer und ein dünner Lichtsaum
    sheen = np.exp(-((u + 0.38) ** 2 + (v - 0.48) ** 2) / 0.16)
    col += (0.10 * sheen)[..., None] * np.array([0.9, 0.93, 1.0])
    rim = smooth(0.90, 1.0, np.sqrt(rr)) * (0.10 + 0.34 * smooth(-0.2, 1.1, (v - u) / 1.4142))
    col += rim[..., None] * np.array([0.80, 0.95, 1.0])
    # Unten rechts streift ihn das warme Licht aus dem Glas
    warm = smooth(0.80, 1.0, np.sqrt(rr)) * smooth(0.45, 1.0, (u - v) / 1.4142)
    col += (0.20 * warm)[..., None] * np.array(token("glow-coral")[0])
    over_a = np.clip((1 - np.sqrt(rr)) * radius / px + 0.5, 0, 1)[..., None]
    img[..., :3] = img[..., :3] * (1 - over_a) + np.clip(col, 0, 1) * over_a
    img[..., 3:] = img[..., 3:] * (1 - over_a) + over_a

    a = img[..., 3:]
    img[..., :3] = np.where(a > 0, img[..., :3] / np.maximum(a, 1e-6), 0)
    return Image.fromarray((np.clip(img, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA")


def main():
    dest = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[2] / "system/overlay"
    img = draw()
    for size in SIZES:
        p = dest / f"usr/share/icons/hicolor/{size}x{size}/apps/umbra.png"
        p.parent.mkdir(parents=True, exist_ok=True)
        # Vormultipliziert verkleinern, sonst bekommt der Rand einen dunklen Saum
        img.convert("RGBa").resize((size, size), Image.LANCZOS).convert("RGBA").save(p, optimize=True)


if __name__ == "__main__":
    main()
