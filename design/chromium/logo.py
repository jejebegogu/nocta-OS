#!/usr/bin/env python3
"""Zeichnet das Umbra-Logo (D-143): ein matter Neumond auf einer durchscheinenden Glaskachel.

    python3 design/chromium/logo.py [ZIEL]     (Vorgabe: system/overlay)

Die Kachel ist wirklich durchsichtig: Dock und Hintergrund scheinen durch. Heller Rand, Tönung und
Glanz oben heben sie vom Dock ab. Braucht Pillow und numpy.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image

SIZES = (512, 256, 128, 64, 48, 32)
FULL = 1536
# Kachelfarbe oben und unten, Deckkraft; Rand
TILE = ((0.62, 0.66, 0.86), (0.30, 0.32, 0.52), 0.34, 0.20)
EDGE = 0.85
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


def draw_tile(img, x, y, px, radius):
    """Glaskachel samt Schatten des Mondes (Radius `radius`)."""
    # Kachel: abgerundetes Quadrat, Abstand zur Kante innen negativ
    half, corner = 0.94, 0.42
    qx, qy = np.abs(x) - (half - corner), np.abs(y) - (half - corner)
    dist = np.hypot(np.maximum(qx, 0), np.maximum(qy, 0)) + np.minimum(np.maximum(qx, qy), 0) - corner
    inside = np.clip(0.5 - dist / px, 0, 1)
    top, bottom, a_top, a_bottom = TILE
    t = smooth(-1, 1, y)
    over(img, np.array(bottom) * (1 - t[..., None]) + np.array(top) * t[..., None], inside * (a_bottom + (a_top - a_bottom) * t))
    line = inside * (1 - smooth(0.0, 0.035, -dist))
    over(img, (0.90, 0.93, 1.0), line * (EDGE * (0.45 + 0.55 * smooth(-1.2, 1.2, y - x))))

    # Spiegelungen auf dem Glas: zwei schräge Lichtstreifen, heller Bogen oben, Gegenlicht unten rechts
    slope = (x * 0.62 + y) / 1.177
    fade = 0.35 + 0.65 * smooth(-0.9, 0.9, y)
    band = smooth(0.36, 0.385, slope) * (1 - smooth(0.735, 0.76, slope)) + 0.7 * smooth(0.235, 0.255, slope) * (1 - smooth(0.30, 0.32, slope))
    over(img, (1.0, 1.0, 1.0), inside * band * 0.30 * fade)
    arc = smooth(0.0, 0.10, -dist) * (1 - smooth(0.10, 0.34, -dist)) * smooth(0.1, 1.0, y)
    over(img, (1.0, 1.0, 1.0), inside * arc * 0.20)
    glow = np.exp(-((x - 0.80) ** 2 + (y + 0.84) ** 2) / 0.10)
    over(img, (0.80, 0.86, 1.0), inside * glow * 0.34)

    # Weicher Schatten des Mondes auf der Kachel
    d = np.hypot(x, y + 0.045)
    over(img, (0.02, 0.02, 0.06), inside * 0.42 * (1 - smooth(radius * 0.86, radius * 1.22, d)))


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
        floor = np.maximum(floor, deep * (1 - smooth(0.78, 1.02, e)))
        wall = np.exp(-(((e - 0.93) / 0.11) ** 2)) * deep
        gx += wall * (u - cx) / r
        gy += wall * (v - cy) / r
    light = np.array([-0.50, 0.62, 0.60])
    diffuse = np.clip(u * light[0] + v * light[1] + z * light[2], 0, 1)
    # Innenwand: die dem Licht abgewandte Seite oben links dunkel, unten rechts hell
    relief = -(gx * light[0] + gy * light[1])
    shade = 0.115 + 0.235 * diffuse
    shade = shade * (1 - 0.34 * floor) + 0.085 * relief
    col = np.clip(shade, 0, 1)[..., None] * np.array([0.93, 0.95, 1.16])
    # Ein wenig Reflexion: breiter matter Schimmer und ein dünner Lichtsaum
    sheen = np.exp(-((u + 0.38) ** 2 + (v - 0.48) ** 2) / 0.16)
    col += (0.10 * sheen)[..., None] * np.array([0.9, 0.93, 1.0])
    rim = smooth(0.90, 1.0, np.sqrt(rr)) * (0.10 + 0.34 * smooth(-0.2, 1.1, (v - u) / 1.4142))
    col += rim[..., None] * np.array([0.85, 0.90, 1.0])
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
