"""Hintergrund der Umbra-Startseite: Bergketten im Dunst kurz nach Sonnenuntergang, selbst gerechnet."""
import numpy as np
from PIL import Image, ImageFilter

W, H = 3440, 1440


def noise(n, cells, rng):
    """Glatte Zufallskurve mit `cells` Stützstellen."""
    v = rng.uniform(-1, 1, cells + 3)
    t = np.linspace(0, cells, n, endpoint=False)
    i = t.astype(int)
    f = t - i
    f = f * f * (3 - 2 * f)
    return v[i] * (1 - f) + v[i + 1] * f


def ridge(rng, cells, rough):
    """Kammlinie: große Gipfel mit scharfem Grat, darauf immer feinere Zacken."""
    line, amp, c = np.zeros(W), 1.0, cells
    for _ in range(9):
        line += amp * (1 - 2 * np.abs(noise(W, c, rng)))
        amp *= rough
        c = int(c * 2.03) + 1
    line -= line.min()
    return line / line.max()


def paint(coral, lagoon):
    rng = np.random.default_rng(2)
    y = np.linspace(0, 1, H)[:, None]
    x = np.linspace(0, 1, W)[None, :]
    stops = [(0.0, (7, 11, 22)), (0.28, (15, 26, 46)), (0.48, (38, 56, 84)), (0.62, (98, 98, 122)), (0.70, (150, 116, 118)), (1.0, (120, 98, 110))]
    sky = np.stack([np.interp(y[:, 0], [s for s, _ in stops], [c[k] for _, c in stops]) for k in range(3)], -1)[:, None, :]
    img = np.repeat(sky, W, 1)
    # Abendrot rechts, kühler Schein links: die Leuchtflecken von Nocta
    for color, cx, cy, sx, sy, a in ((coral, 0.68, 0.62, 0.36, 0.15, 0.46), (lagoon, 0.16, 0.50, 0.30, 0.26, 0.32)):
        k = a * np.exp(-(((x - cx) / sx) ** 2) - ((y - cy) / sy) ** 2)[..., None]
        img = img * (1 - k) + np.array(color, float) * k

    # Sterne, zum Horizont hin weniger
    stars = np.zeros((H, W))
    n = 2600
    sy = (rng.beta(1.0, 2.3, n) * H * 0.62).astype(int)
    sx = rng.integers(1, W - 1, n)
    bright = rng.power(0.32, n) * (1 - sy / (H * 0.62)) ** 0.7
    np.maximum.at(stars, (sy, sx), bright)
    glow = np.asarray(Image.fromarray((stars * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(1.1)), float) / 255
    img += np.clip(stars * 0.55 + glow * 2.6, 0, 1)[..., None] * np.array([205, 220, 245])

    # Ketten von hinten nach vorn: hinten hell und dunstig, vorn fast schwarz
    rows = np.arange(H)[:, None]
    chains = 7
    for i in range(chains):
        t = i / (chains - 1)
        top = ridge(rng, int(4 + 4 * t), 0.47)
        base, height = 0.70 + 0.27 * t, 0.25 - 0.07 * t
        if i == 1:
            # Ein Hauptgipfel links der Mitte gibt dem Bild Halt
            top = np.clip(top * 0.72 + 0.55 * np.exp(-(((x[0] - 0.335) / 0.075) ** 2)), 0, 1.15)
        edge = (base - height * top) * H
        cover = np.clip(rows - edge[None, :] + 0.5, 0, 1)
        far, near = np.array([84, 100, 130], float), np.array([7, 14, 22], float)
        color = far * (1 - t) ** 1.25 + near * (1 - (1 - t) ** 1.25)
        # Dunst folgt dem geglätteten Kamm, sonst zieht jede Zacke einen senkrechten Streifen
        soft = np.convolve(np.pad(edge, 90, "edge"), np.hanning(183)[1:-1] / np.hanning(183).sum(), "valid")
        depth = np.clip((rows - soft[None, :]) / (H * 0.17), 0, 1)[..., None]
        mist = np.array([112, 118, 142], float) * (1 - t) + np.array([20, 34, 46], float) * t
        body = color + (mist - color) * depth**1.4 * 0.62
        img = img * (1 - cover[..., None]) + body * cover[..., None]

    # Unten und außen dunkler, dann feines Rauschen gegen Farbstufen
    img *= (1 - 0.30 * np.clip((y - 0.78) / 0.22, 0, 1))[..., None]
    img *= (1 - 0.34 * np.clip(np.abs(x - 0.5) * 2 - 0.35, 0, 1) ** 1.6)[..., None]
    img += rng.normal(0, 1.3, (H, W, 1))
    return Image.fromarray(np.clip(img, 0, 255).astype(np.uint8))
