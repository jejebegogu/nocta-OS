"""Lernt die Zeichenerkennung für das Rechnen in Penumbra und schreibt ../symbols.net.

Quellen: MNIST (Ziffern), Handschrift-Fonts (OFL, npm @fontsource/*) und eigene Strichvorlagen für
deutsche Schreibweisen (1 mit Aufstrich, 7 mit Querstrich, …). Alles wird auf Mittellinien verkürzt,
verzerrt und gezeichnet wie in ../recognize.cpp (raster). Dort und hier muss dieselbe Formel stehen.

Aufruf: python train.py MNIST.npz ORDNER_MIT_FONTS ZIEL.net   (braucht numpy, scikit-image, pillow, fonttools, jax, optax)
"""
import glob, math, sys
from multiprocessing import Pool
import numpy as np

CLASSES = "0123456789+-x*:÷/()=<>dw,?SKTNL"  # x auch für ×, ? = kein Zeichen, danach ganze Wörter
WORDS = {"S": "sin", "K": "cos", "T": "tan", "N": "ln", "L": "log"}
C = {c: i for i, c in enumerate(CLASSES)}
N, BOX, INK = 28, 20.0, 1.6


def arc(cx, cy, rx, ry, a, b, n=14):
    t = np.radians(np.linspace(a, b, n))
    return [(cx + rx * math.cos(v), cy + ry * math.sin(v)) for v in t]


# Einheitskasten, y nach unten
T = {
    "0": [[arc(.5, .5, .32, .5, -90, 275)], [arc(.5, .5, .36, .5, -60, 310)], [arc(.5, .5, .32, .5, -90, 270), [(.75, .1), (.25, .9)]]],
    "1": [[[(.2, .42), (.6, 0), (.6, 1)]], [[(.3, .25), (.6, 0), (.6, 1)]], [[(.5, 0), (.5, 1)]], [[(.25, .55), (.65, 0), (.55, 1)]],
          [[(.3, .3), (.6, 0), (.6, 1)], [(.35, 1), (.85, 1)]]],
    "2": [[arc(.5, .28, .33, .28, 190, 380) + [(.15, 1), (.85, 1)]], [arc(.5, .28, .33, .28, 180, 400) + [(.2, .95), (.3, .85), (.6, 1), (.9, .92)]]],
    "3": [[arc(.45, .26, .33, .26, 200, 440) + arc(.45, .75, .37, .26, -80, 150)], [[(.15, 0), (.8, 0), (.42, .4)] + arc(.45, .7, .35, .3, -80, 150)]],
    "4": [[[(.6, 0), (.1, .65), (.9, .65)], [(.62, .35), (.62, 1)]], [[(.2, 0), (.15, .55), (.85, .55)], [(.7, 0), (.7, 1)]],
          [[(.7, 1), (.7, 0), (.1, .7), (.95, .7)]], [[(.45, 0), (.1, .7), (.9, .7)], [(.6, .4), (.55, 1)]]],
    "5": [[[(.8, 0), (.25, 0), (.2, .42)] + arc(.45, .68, .35, .31, -115, 140)], [[(.25, 0), (.2, .42)] + arc(.45, .68, .35, .31, -115, 140), [(.25, 0), (.85, 0)]]],
    "6": [[[(.7, 0), (.35, .3)] + arc(.48, .72, .32, .28, 190, -170)], [[(.6, 0), (.2, .55)] + arc(.5, .74, .3, .26, 180, -190)],
          [[(.85, .1), (.65, 0)] + arc(.72, .5, .5, .5, -110, -250) + arc(.55, .83, .25, .16, 120, -200)]],
    "7": [[[(.15, 0), (.85, 0), (.35, 1)]], [[(.15, 0), (.85, 0), (.35, 1)], [(.3, .5), (.8, .5)]], [[(.12, .2), (.15, .02), (.85, 0), (.4, 1)], [(.3, .52), (.85, .45)]],
          [[(.1, .15), (.3, 0), (.5, .1), (.85, 0), (.4, 1)], [(.35, .5), (.8, .5)]],
          [arc(.4, .3, .35, .3, 180, 330) + [(.7, .25), (.5, 1)], [(.35, .6), (.85, .6)]]],
    "8": [[arc(.5, .25, .27, .25, -30, -270) + arc(.5, .75, .33, .25, -90, 270) + arc(.5, .25, .27, .25, 90, -40)],
          [arc(.5, .25, .27, .25, 90, 450), arc(.5, .75, .33, .25, -90, 270)]],
    "9": [[arc(.48, .28, .32, .28, -20, -350) + [(.8, .3), (.75, .7), (.6, 1)]], [arc(.48, .28, .32, .28, -20, -360) + [(.8, .3), (.8, .75)] + arc(.5, .75, .3, .25, 0, 150)],
          [arc(.4, .2, .28, .2, -60, -330) + [(.72, .22), (.85, .6)] + arc(.5, .72, .36, .28, 0, 170)],
          [[(.45, .14)] + arc(.33, .17, .28, .17, -70, -290) + [(.72, .2), (.88, .6)] + arc(.5, .72, .38, .28, 0, 170)],
          [arc(.42, .17, .13, .17, 30, -330) + [(.56, .3), (.7, .52)] + arc(.38, .72, .35, .28, -20, 160)],
          [arc(.42, .17, .13, .17, 60, -290) + [(.58, .35), (.72, .6)] + arc(.36, .74, .36, .25, 0, 165)],
          [[(.24, .14)] + arc(.22, .17, .17, .17, -70, -290) + [(.41, .19), (.55, .5)] + arc(.29, .68, .28, .32, -10, 175)]],
    "+": [[[(0, .5), (1, .5)], [(.5, 0), (.5, 1)]], [[(0, .5), (1, .5)], [(.5, 0), (.5, 1)]],
          [[(.45, 0), (.45, .95), (.3, .9), (.05, .66), (.3, .6), (1, .55)]], [[(0, .5), (1, .5), (.6, .1), (.5, .3), (.5, 1)]]],  # auch in einem Zug
    "-": [[[(0, .5), (1, .5)]], [[(0, .52), (.5, .48), (1, .5)]]],
    "x": [[[(.1, 0), (.9, 1)], [(.9, 0), (.1, 1)]], [arc(.1, .5, .38, .5, -90, 90), arc(.9, .5, .38, .5, 270, 90)], [[(0, .1), (.3, 0), (.7, 1), (1, .9)], [(.95, 0), (.05, 1)]]],
    "*": [[[(.5, 0), (.5, 1)], [(.07, .25), (.93, .75)], [(.93, .25), (.07, .75)]], [[(0, .5), (1, .5)], [(.2, .1), (.8, .9)], [(.8, .1), (.2, .9)]]],
    ":": [[[(.5, 0), (.5, .03)], [(.5, 1), (.5, .97)]], [[(.5, 0), (.53, .1)], [(.5, .9), (.53, 1)]]],
    "÷": [[[(0, .5), (1, .5)], [(.5, 0), (.5, .04)], [(.5, 1), (.5, .96)]]],
    "/": [[[(.75, 0), (.25, 1)]], [[(.95, 0), (.05, 1)]]],
    "(": [[arc(.9, .5, .45, .55, 245, 115)], [arc(1.2, .5, .6, .7, 225, 135)]],
    ")": [[arc(.1, .5, .45, .55, -65, 65)], [arc(-.2, .5, .6, .7, -45, 45)]],
    "=": [[[(0, .3), (1, .3)], [(0, .7), (1, .7)]], [[(0, .2), (1, .2)], [(0, .7), (1, .7)]], [[(0, .4), (1, .35)], [(.05, .65), (1, .62)]]],
    "<": [[[(.85, .05), (.1, .5), (.85, .95)]], [[(.75, 0), (.2, .5), (.75, 1)]],
          [[(.75, 0), (.4, .15), (.1, .45), (.3, .65), (1, .95)]], [[(.6, 0), (0, .6), (1, .85)]]],
    ">": [[[(.15, .05), (.9, .5), (.15, .95)]], [[(.25, 0), (.8, .5), (.25, 1)]],
          [[(.05, .2), (1, .35), (.2, 1)]]],
    "d": [[arc(.42, .7, .3, .28, -30, -340) + [(.75, .6), (.75, 0), (.75, 1)]], [arc(.42, .7, .3, .28, -20, -350), [(.75, 0), (.75, 1)]],
          [arc(.42, .7, .3, .28, -30, -340) + [(.78, .5), (.8, 0), (.75, .9), (.95, .98)]]],
    "w": [[[(0, 0), (.25, 1), (.5, .3), (.75, 1), (1, 0)]], [arc(.25, .5, .25, .5, 180, 0) + arc(.75, .5, .25, .5, 180, 0)], [[(0, 0), (.25, 1), (.5, 0), (.75, 1), (1, 0)]]],
    ",": [[[(.6, 0), (.55, .5), (.3, 1)]], [[(.7, 0), (.2, 1)]]],
}

# Buchstaben für die Wörter: Grundlinie bei y = 1, Oberkante der kleinen bei 0,45. Dazu die Breite
LETTERS = {
    "s": (.4, [[arc(.2, .58, .17, .13, -30, -270) + arc(.2, .86, .18, .14, -90, 150)], [[(.36, .47), (.12, .5), (.08, .66), (.32, .78), (.33, .94), (.04, 1)]]]),
    "i": (.14, [[[(.07, .45), (.07, 1)], [(.07, .18), (.08, .21)]], [[(.09, .45), (.05, 1)], [(.08, .2), (.12, .16)]]]),
    "n": (.42, [[[(.04, .45), (.05, 1), (.06, .65)] + arc(.22, .62, .16, .17, 200, 360) + [(.38, 1)]], [[(.04, .5), (.05, 1)], [(.05, .7)] + arc(.22, .62, .16, .17, 200, 360) + [(.38, 1)]]]),
    "c": (.4, [[arc(.24, .72, .2, .28, -45, -310)]]),
    "o": (.42, [[arc(.21, .72, .2, .28, -90, 275)], [arc(.21, .72, .2, .28, -40, 320)]]),
    "t": (.34, [[[(.16, .1), (.16, .85), (.2, 1), (.32, .96)], [(0, .45), (.32, .43)]], [[(.16, .15), (.15, 1)], [(.02, .42), (.3, .42)]]]),
    "a": (.44, [[arc(.2, .73, .18, .27, -40, -350) + [(.38, .48), (.39, .9), (.44, 1)]], [arc(.2, .73, .18, .27, -40, -350), [(.39, .46), (.4, 1)]]]),
    "l": (.14, [[[(.07, 0), (.07, 1)]], [[(.05, 0), (.05, .85), (.13, 1)]]]),
    "g": (.42, [[arc(.2, .7, .18, .25, -40, -350) + [(.38, .48), (.38, 1.15)] + arc(.2, 1.2, .18, .22, 0, 150)]]),
}


def from_letters(rng, word):
    """Druckschrift Buchstabe für Buchstabe, manchmal ohne i-Punkt oder nur ein Teil des Worts."""
    x, out, apart = 0.0, [], rng.uniform(.04, .22)
    for ch in word:
        w, forms = LETTERS[ch]
        k = math.exp(rng.normal(0, .1))
        for j, s in enumerate(forms[rng.integers(len(forms))]):
            if ch == "i" and j and rng.random() < .15: continue
            s = np.asarray(s, float) + rng.normal(0, .02, 2)
            if len(s) < 8: s = s + rng.normal(0, .025, s.shape)
            p = smooth(dense(s, .015), int(rng.integers(0, 6)))
            out.append(np.stack([x + p[:, 0] * k, 1 + (p[:, 1] - 1) * k], 1))
        x += w * k + max(.02, rng.normal(apart, .04))
    return np.concatenate(out)


# Erster Strich einer offenen 4: allein kein Zeichen
HALF4 = [np.array([(.35, 0), (.05, .75), (.6, .8)]), np.array([(.3, 0), (.08, .85), (.75, .9)])]


def dense(line, step):
    line = np.asarray(line, float)
    out = [line[:1]]
    for a, b in zip(line[:-1], line[1:]):
        n = max(1, int(np.hypot(*(b - a)) / step))
        out.append(a + (b - a) * (np.arange(1, n + 1) / n)[:, None])
    return np.concatenate(out)


def smooth(p, k):
    if k < 2 or len(p) < 3 * k: return p
    q = np.concatenate([np.repeat(p[:1], k, 0), p, np.repeat(p[-1:], k, 0)])
    w = np.ones(2 * k + 1) / (2 * k + 1)
    return np.stack([np.convolve(q[:, i], w, "valid") for i in (0, 1)], 1)


def from_template(rng, c):
    t = T[c][rng.integers(len(T[c]))]
    out = []
    for s in t:
        s = np.asarray(s, float)
        if len(s) < 8: s = s + rng.normal(0, .045, s.shape)
        s = s + rng.normal(0, .025, 2)  # Striche sitzen nicht exakt zueinander
        p = smooth(dense(s, .02), int(rng.integers(0, 6)))
        if rng.random() < .15: p = p[: max(2, int(len(p) * rng.uniform(.9, 1)))]
        out.append(p)
    return np.concatenate(out)


def distort(rng, p, strong=1.0):
    lo, hi = p.min(0), p.max(0)
    p = (p - (lo + hi) / 2) / max(1e-6, (hi - lo).max())
    for _ in range(2):  # weiche Verbiegung
        f, a = rng.uniform(2, 7, 2), rng.normal(0, .022 * strong, 2)
        ph = rng.uniform(0, 6.28, 2)
        p = p + np.stack([a[0] * np.sin(f[0] * p[:, 1] + ph[0]), a[1] * np.sin(f[1] * p[:, 0] + ph[1])], 1)
    r, sh = rng.normal(0, .09 * strong), rng.normal(-.05, .16 * strong)
    m = np.array([[math.cos(r), -math.sin(r)], [math.sin(r), math.cos(r)]]) @ np.array([[1, sh], [0, 1]]) @ np.diag([math.exp(rng.normal(0, .18 * strong)), 1])
    return p @ m.T


def raster(p):
    lo, hi = p.min(0), p.max(0)
    q = (p - (lo + hi) / 2) * (BOX / max(1e-6, (hi - lo).max())) + N / 2
    if len(q) > 220: q = q[np.linspace(0, len(q) - 1, 220).astype(int)]
    g = np.arange(N) + .5
    d = np.sqrt((g[None, :, None] - q[:, 0]) ** 2 + (g[:, None, None] - q[:, 1]) ** 2).min(2)
    return (np.clip(INK - d, 0, 1) * 255).astype(np.uint8)


def skeleton(img):
    from skimage.morphology import skeletonize
    ys, xs = np.nonzero(skeletonize(img))
    return np.stack([xs, ys], 1).astype(np.float32)


def mnist_points(a):
    from PIL import Image
    return skeleton(np.asarray(Image.fromarray(a).resize((84, 84), Image.BICUBIC)) > 110)


OTHER = "aefghijkmnpruvyABEFGHJKLMNPQRUVY&%$#"


def font_points(path):
    from io import BytesIO
    from fontTools.ttLib import TTFont
    from PIL import Image, ImageDraw, ImageFont
    out = []
    try:
        f = TTFont(path); f.flavor = None
        b = BytesIO(); f.save(b); cmap = f.getBestCmap()
        font = ImageFont.truetype(BytesIO(b.getvalue()), 90)
    except Exception:
        return out
    for ch in "0123456789+-−x×*:÷/()=<>dw," + OTHER:
        if ord(ch) not in cmap: continue
        im = Image.new("L", (220, 220))
        ImageDraw.Draw(im).text((60, 40), ch, 255, font)
        p = skeleton(np.asarray(im) > 128)
        if len(p) < 3: continue
        label = {"−": "-", "×": "x"}.get(ch, ch)
        out.append((label if label in C and label not in WORDS else "?", p))
    for c, word in WORDS.items():
        for text, label in [(word, c), (word.upper() if c in "LN" else word.capitalize(), c), (word[:2] if c != "N" else "l(", "?"), (word[1:] if c != "N" else "n(", "?")]:
            if any(ord(ch) not in cmap for ch in text): continue
            im = Image.new("L", (520, 220))
            ImageDraw.Draw(im).text((60, 40), text, 255, font)
            p = skeleton(np.asarray(im) > 128)
            if len(p) > 9: out.append((label, p))
    return out


G = {}


def sample(rng, c):
    pool = G["font"].get(c, [])
    if c in WORDS: return pool[rng.integers(len(pool))].astype(float) if pool and rng.random() < .45 else from_letters(rng, WORDS[c])
    u = rng.random()
    if c.isdigit() and u < .4: return G["mnist"][c][rng.integers(len(G["mnist"][c]))].astype(float)
    if pool and u < (.62 if c.isdigit() else .4): return pool[rng.integers(len(pool))].astype(float)
    return from_template(rng, c)


def unit(p):
    lo, hi = p.min(0), p.max(0)
    return (p - lo) / max(1e-6, (hi - lo).max())


def make(args):
    seed, n = args
    rng = np.random.default_rng(seed)
    X, y = np.zeros((n, N, N), np.uint8), np.zeros(n, np.int32)
    solid = CLASSES[:CLASSES.index("?")]
    for i in range(n):
        c = CLASSES[rng.integers(len(CLASSES))] if rng.random() < .55 else str(rng.integers(10)) if rng.random() < .8 else "?"
        if c != "?": p = distort(rng, sample(rng, c), 1.0)
        elif rng.random() < .18: p = distort(rng, smooth(dense(HALF4[rng.integers(2)] + rng.normal(0, .04, (3, 2)), .02), int(rng.integers(0, 6))))
        elif rng.random() < .15:  # angefangene Wörter
            w = list(WORDS.values())[rng.integers(5)]
            p = distort(rng, from_letters(rng, w[:-1] if rng.random() < .6 else w[1:]))
        elif rng.random() < .35: p = distort(rng, G["font"]["?"][rng.integers(len(G["font"]["?"]))].astype(float))
        else:  # zwei Zeichen nebeneinander: falsch getrennt
            parts, x = [], 0.0
            for _ in range(2 if rng.random() < .85 else 3):
                s = solid[rng.integers(10 if rng.random() < .7 else len(solid) - 1)]
                q = unit(distort(rng, sample(rng, s)))
                k = rng.uniform(.3, .6) if s in "-+x*:=÷<>" else rng.uniform(.8, 1.1)
                q = q * k; q[:, 1] += (1 - k) * .5; q[:, 0] += x
                x = q[:, 0].max() + rng.uniform(.03, .35); parts.append(q)
            p = np.concatenate(parts)
        X[i], y[i] = raster(p), C[c]
    return X, y


def init(g): G.update(g)


def main():
    mn, fonts, target = sys.argv[1:4]
    m = np.load(mn)
    with Pool() as pool:
        tr = pool.map(mnist_points, list(m["x_train"][:40000]), 500)
        te = pool.map(mnist_points, list(m["x_test"][:4000]), 500)
        font = {}
        for got in pool.map(font_points, sorted(glob.glob(fonts + "/**/*latin-400-normal.woff2", recursive=True))):
            for c, p in got: font.setdefault(c, []).append(p)
    g = {"mnist": {str(d): [p for p, l in zip(tr, m["y_train"]) if l == d and len(p) > 5] for d in range(10)}, "font": font}
    print({c: len(v) for c, v in font.items()}, flush=True)
    with Pool(initializer=init, initargs=(g,)) as pool:
        got = pool.map(make, [(s, 4000) for s in range(110)], 1)
    X = np.concatenate([a for a, _ in got]); Y = np.concatenate([b for _, b in got])
    TX = np.stack([raster(p.astype(float)) for p in te if len(p) > 5]); TY = np.array([l for p, l in zip(te, m["y_test"]) if len(p) > 5])
    np.savez(target + ".npz", X=X, Y=Y, TX=TX, TY=TY)
    print(X.shape, flush=True)
    fit(X, Y, TX, TY, target)


def fit(X, Y, TX, TY, target):
    import jax, jax.numpy as jnp, optax
    k = jax.random.PRNGKey(1)
    shapes = [(5, 5, 1, 16), (3, 3, 16, 32), (3, 3, 32, 48), (3 * 3 * 48, 96), (96, len(CLASSES))]
    P = []
    for s in shapes:
        k, a = jax.random.split(k)
        P.append([jax.random.normal(a, s) * math.sqrt(2 / np.prod(s[:-1])), jnp.zeros(s[-1])])

    def net(P, x, key=None):
        x = x[..., None].astype(jnp.float32) / 255
        for w, b in P[:3]:
            x = jax.nn.relu(jax.lax.conv_general_dilated(x, w, (1, 1), "SAME", dimension_numbers=("NHWC", "HWIO", "NHWC")) + b)
            x = jax.lax.reduce_window(x, -jnp.inf, jax.lax.max, (1, 2, 2, 1), (1, 2, 2, 1), "VALID")
        x = x.reshape(len(x), -1)
        if key is not None: x = x * jax.random.bernoulli(key, .8, x.shape) / .8
        x = jax.nn.relu(x @ P[3][0] + P[3][1])
        return x @ P[4][0] + P[4][1]

    n, B, epochs = len(X) - 20000, 256, 9
    steps = n // B * epochs
    opt = optax.adamw(optax.cosine_onecycle_schedule(steps, 3e-3), weight_decay=1e-3)
    S = opt.init(P)

    @jax.jit
    def step(P, S, x, y, key):
        def loss(P):
            t = optax.smooth_labels(jax.nn.one_hot(y, len(CLASSES)), .03)
            return optax.softmax_cross_entropy(net(P, x, key), t).mean()
        l, g = jax.value_and_grad(loss)(P)
        u, S = opt.update(g, S, P)
        return optax.apply_updates(P, u), S, l

    f = jax.jit(net)
    acc = lambda x, y: float(np.mean(np.concatenate([np.asarray(f(P, x[i:i + 1000])).argmax(1) for i in range(0, len(x), 1000)]) == y))
    rng = np.random.default_rng(0)
    for e in range(epochs):
        o = rng.permutation(n)
        for i in range(0, n - B, B):
            k, a = jax.random.split(k)
            P, S, l = step(P, S, X[o[i:i + B]], Y[o[i:i + B]], a)
        print(e, float(l), "gestellt", acc(X[n:], Y[n:]), "MNIST-Test", acc(TX, TY), flush=True)
    write(P, target)
    P = read(target, shapes)
    print("nach dem Runden: MNIST-Test", acc(TX, TY))


def write(P, target):
    """Je Schicht: Faktor (float32), Gewichte (int8), Versatz (float32)."""
    with open(target, "wb") as f:
        for w, b in P:
            w = np.asarray(w); s = np.abs(w).max() / 127
            f.write(np.float32(s).tobytes() + np.round(w / s).astype(np.int8).tobytes() + np.asarray(b, np.float32).tobytes())


def read(target, shapes):
    d, o, P = open(target, "rb").read(), 0, []
    for s in shapes:
        n = int(np.prod(s)); k = np.frombuffer(d, np.float32, 1, o)[0]; o += 4
        w = np.frombuffer(d, np.int8, n, o).reshape(s) * k; o += n
        P.append([w, np.frombuffer(d, np.float32, s[-1], o)]); o += 4 * s[-1]
    return P


if __name__ == "__main__": main()
