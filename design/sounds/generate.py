#!/usr/bin/env python3
"""Erzeugt alle Systemklänge von Nocta aus Rechenvorschriften (D-062). Keine fremden Aufnahmen.

    python3 design/sounds/generate.py [AUSGABE_VERZ]   (Vorgabe: system/overlay/usr/share/nocta/sounds)

Jeder Klang entsteht in drei Tonlagen, umschaltbar in den Einstellungen: „hoch“ wie unten notiert,
„tief“ (Vorgabe) eine Oktave darunter, „tiefer“ eine Oktave und eine Quarte darunter.

Klangregeln, die am Ende jedes Laufs geprüft werden (Abbruch bei Verstoß):
- rund: weiche Anschläge (keine Knackser), Schwerpunkt unter 400 Hz („hoch“: 700), praktisch nichts über 2 kHz
- dunkel: Obertöne fallen ab DUNKEL Hz steil ab; Mitteilungen lagen mit ihrer Oktave (500 Hz) auf guten
  Kopfhörern noch zu hell. Nur Papier und Auslöser dürfen etwas heller rascheln (HELLER)
- flach: Meldungen setzen in mindestens 15 ms ein und halten ihre Lautstärke, statt anzuschlagen und zu verklingen
- hörbar auf kleinen Lautsprechern: genug sanfte Obertöne über 200 Hz, auch wenn der Grundton fehlt
- gleich laut: jeder Klang wird auf eine Ziellautheit gebracht (halbe A-Bewertung, 50-ms-Fenster);
  häufige Klänge (Fenster, Lautstärke) liegen bewusst einige dB leiser als Meldungen
- Gegenteile sind Spiegelbilder: maximieren/verkleinern, minimieren/zurückholen,
  anstecken/abziehen, sperren/entsperren, Ruhemodus/aufwachen
- alles in D-Dur-Pentatonik, damit auch überlagerte Klänge zusammenpassen
"""
import sys
import wave
from pathlib import Path

import numpy as np

SR = 48000
RNG = np.random.default_rng(20261224)
D3, A3, D4, E4, FS4, A4, B4, D5, E5, FS5, A5 = 146.83, 220.0, 293.66, 329.63, 369.99, 440.0, 493.88, 587.33, 659.26, 739.99, 880.0
LAGEN = {"hoch": 1.0, "tief": 0.5, "tiefer": 0.375}
LAGE = "tief"


def low(f):
    """Note in die gewählte Lage bringen; unter 70 Hz hört man auf normalen Boxen nichts mehr."""
    f = f * LAGEN[LAGE]
    return f * 2 if f < 70 else f


def t_(dur):
    return np.arange(int(dur * SR)) / SR


def smooth(x):
    x = np.clip(x, 0, 1)
    return x * x * (3 - 2 * x)


def env(dur, attack, decay):
    """Weicher Anschlag, exponentielles Ausklingen (decay = Zeit bis 1/e), Ende auf null."""
    t = t_(dur)
    return smooth(t / attack) * np.exp(-np.maximum(t - attack, 0) / decay) * smooth((dur - t) / min(0.06, dur * 0.3))


def bell(f, dur=0.8, attack=0.007, decay=0.22, bright=1.0, amp=1.0):
    """Runder Schlagton wie eine tiefe Marimba mit weichem Schlägel: Obertöne klingen schnell ab."""
    f = low(f)
    t = t_(dur)
    out = np.zeros_like(t)
    # Je tiefer der Ton, desto mehr trägt die Oktave: Kleine Boxen geben den Grundton kaum wieder,
    # das Ohr ergänzt ihn aus den Obertönen
    bright = max(bright, 0.6) * (1 + 1.4 * np.clip((180 - f) / 90, 0, 1))
    for ratio, a, d in ((1.0, 1.0, 1.0), (1.003, 0.35, 0.9), (2.0, 0.34, 0.6), (3.0, 0.12, 0.4), (4.0, 0.04, 0.25)):
        a = a * bright if ratio >= 2 else a
        out += a * np.sin(2 * np.pi * f * ratio * t) * env(dur, attack, decay * d)
    return amp * out


def pad(f, dur, attack=0.15, decay=0.5, amp=1.0):
    """Warme Fläche: leicht verstimmte Sinustöne, dazu leise die Oktave."""
    f = low(f)
    t = t_(dur)
    out = sum(np.sin(2 * np.pi * f * r * t + p) for r, p in ((0.997, 0.0), (1.0, 1.1), (1.0035, 2.3)))
    out = out + (0.5 + 1.2 * np.clip((180 - f) / 90, 0, 1)) * np.sin(4 * np.pi * f * t)
    return amp * out / 3 * env(dur, attack, decay)


def glide(f0, f1, dur, attack=0.012, decay=0.12, amp=1.0, reach=0.6, hold=0.0):
    """Blase: Ton gleitet (in Halbtönen gleichmäßig weich) von f0 nach f1."""
    f0, f1 = (max(70.0, f * LAGEN[LAGE]) for f in (f0, f1))
    t = t_(dur)
    f = f0 * (f1 / f0) ** smooth(t / (dur * reach))
    ph = 2 * np.pi * np.cumsum(f) / SR
    tone = np.sin(ph) + 0.32 * np.sin(2 * ph) + 0.12 * np.sin(3 * ph)
    e = smooth(t / attack) * np.exp(-np.maximum(t - attack - hold, 0) / decay) * smooth((dur - t) / 0.05)
    return amp * tone * e


def band(x, lo, hi, order=2):
    """Weicher Bandpass im Frequenzbereich (Butterworth-Betrag, ohne Phasendrehung)."""
    n = len(x) + SR // 4
    f = np.fft.rfftfreq(n, 1 / SR)
    g = 1 / np.sqrt(1 + (f / hi) ** (2 * order))
    if lo:
        g = g * (1 - 1 / np.sqrt(1 + (f / lo) ** (2 * order)))
    return np.fft.irfft(np.fft.rfft(x, n) * g, n)[: len(x)]


def air(dur, lo, hi, attack, decay, amp=1.0):
    """Hauch: gefiltertes Rauschen, folgt der Lage etwas gedämpft."""
    lo, hi = (x * LAGEN[LAGE] ** 0.7 for x in (lo, hi))
    x = band(RNG.standard_normal(int(dur * SR)), lo, hi)
    return amp * x / np.abs(x).max() * env(dur, attack, decay)


def mix(*parts):
    """(Beginn in s, Signal) übereinanderlegen."""
    n = max(int(at * SR) + len(s) for at, s in parts)
    out = np.zeros(n)
    for at, s in parts:
        i = int(at * SR)
        out[i : i + len(s)] += s
    return out


def paper(dur, amp=1.0):
    """Papier zerknüllen: viele kurze, weiche Falten, die dichter werden und in der Mitte enden."""
    out = np.zeros(int((dur + 0.08) * SR))
    count = 70
    # Falten häufen sich zur Mitte des Klangs und werden zum Ende hin dumpfer
    for at in np.sort(RNG.beta(1.7, 1.9, count)):
        d = RNG.uniform(0.008, 0.03)
        top = 2900 - 1500 * at + RNG.uniform(-300, 300)
        fold = air(d + 0.02, 350, top, 0.0025, d * 0.45)
        i = int(at * dur * SR)
        j = min(len(out), i + len(fold))
        out[i:j] += fold[: j - i] * RNG.uniform(0.25, 1.0) * (0.45 + np.sin(np.pi * min(1, at * 1.1)) * 0.75)
    body = air(dur + 0.05, 250, 1300, dur * 0.45, dur * 0.3, 0.35)
    out[: len(body)] += body
    return amp * band(out, 0, 1250 * LAGEN[LAGE] ** 0.5, 3)  # Rascheln ja, Zischen nein


# ---- die Klänge ------------------------------------------------------------------------------
# Ab hier (Hz) fallen Obertöne mit 24 dB je Oktave ab
DUNKEL = {"hoch": 640, "tief": 380, "tiefer": 380}
# Geräusche statt Töne: ganz ohne Mitten wären sie nur ein Rumpeln
HELLER = {"window-close": 1.8, "screenshot": 1.8}
# Meldungen mit gleichmäßigem Lautstärkeverlauf (even)
FLACH = {"notification", "warning", "error", "success", "battery-low", "device-in", "device-out", "power-in", "power-out"}
# Name: (Funktion, Hall 0..1, Lautheit relativ zu Meldungen in dB)
def pair_max(up):
    a, b = (A3, A4) if up else (A4, A3)
    first, second = (D4, A4) if up else (A4, D4)
    return mix((0, glide(a, b, 0.30, decay=0.11, hold=0.06)), (0.0, bell(first, 0.3, decay=0.07, amp=0.35)), (0.11, bell(second, 0.45, decay=0.12, amp=0.55)))


def pair_min(down):
    a, b = (FS4, D3) if down else (D3, FS4)
    hauch = air(0.26, 200, 900, 0.13 if down else 0.05, 0.08, 0.16)
    return mix((0, glide(a, b, 0.28, decay=0.10, hold=0.05)), (0, hauch))


def notes(seq, step, **kw):
    return mix(*[(i * step, bell(f, **kw)) for i, f in enumerate(seq)])


SOUNDS = {
    # Sitzung: Herunterfahren sinkt und endet tief; Neustart beginnt gleich, dreht aber wieder nach oben
    "shutdown": (lambda: mix((0, bell(A4, 0.7)), (0.15, bell(FS4, 0.7)), (0.30, bell(D4, 0.8, decay=0.26)), (0.30, pad(D3, 0.85, 0.08, 0.35, 0.8))), 0.30, 0),
    "reboot": (lambda: mix((0, bell(A4, 0.6)), (0.15, bell(D4, 0.6)), (0.33, bell(FS4, 0.6)), (0.48, bell(A4, 0.65, decay=0.26)), (0.33, pad(D4, 0.8, 0.10, 0.3, 0.4))), 0.30, 0),
    "suspend": (lambda: mix((0, bell(FS4, 0.8, 0.03, 0.26, 0.4)), (0.24, bell(D4, 0.85, 0.04, 0.30, 0.8)), (0, pad(D3, 1.05, 0.25, 0.35, 0.6))), 0.38, -2),
    "wake": (lambda: mix((0, bell(D4, 0.8, 0.03, 0.26, 0.4)), (0.20, bell(FS4, 0.9, 0.03, 0.30, 0.5)), (0, pad(D4, 1.05, 0.25, 0.35, 0.35))), 0.38, -2),
    "login": (lambda: mix(*[(i * 0.11, bell(f, 1.2, 0.012, 0.36, 0.7)) for i, f in enumerate((D4, A4, D5, FS5))], (0, pad(D3, 1.5, 0.3, 0.5, 0.8)), (0.1, pad(A3, 1.4, 0.3, 0.5, 0.5))), 0.42, 0),
    "lock": (lambda: mix((0, bell(A4, 0.4, 0.005, 0.07, 0.6)), (0.09, bell(D4, 0.5, 0.005, 0.12, 0.6)), (0.09, bell(D3, 0.4, 0.006, 0.08, 0.3, 0.7))), 0.18, -3),
    "unlock": (lambda: mix((0, bell(D4, 0.4, 0.005, 0.07, 0.6)), (0, bell(D3, 0.4, 0.006, 0.08, 0.3, 0.7)), (0.09, bell(A4, 0.5, 0.005, 0.14, 0.6))), 0.18, -3),
    # Fenster
    "window-open": (lambda: mix((0, glide(D4, A4, 0.2, 0.012, 0.07, 0.9)), (0.05, bell(A4, 0.35, 0.01, 0.08, 0.5, 0.4))), 0.16, -7),
    "window-close": (lambda: mix((0, paper(0.42)), (0.36, glide(D4 * 0.75, D3 * 0.75, 0.2, 0.012, 0.06, 0.75))), 0.10, -5),
    "minimize": (lambda: pair_min(True), 0.14, -6),
    "restore": (lambda: pair_min(False), 0.14, -6),
    "maximize": (lambda: pair_max(True), 0.16, -5),
    "unmaximize": (lambda: pair_max(False), 0.16, -5),
    "snap": (lambda: mix((0, bell(D4, 0.25, 0.004, 0.045, 0.5)), (0.045, bell(FS4, 0.3, 0.004, 0.06, 0.5, 0.8)), (0, air(0.05, 300, 1500, 0.004, 0.012, 0.25))), 0.12, -6),
    # Meldungen
    "notification": (lambda: mix((0, bell(D4, 0.6, 0.045, 0.13, 0.6)), (0.17, bell(FS4, 0.95, 0.05, 0.30, 0.6))), 0.30, 0),
    "warning": (lambda: mix((0, bell(A4, 0.5, 0.045, 0.11, 0.6)), (0.20, bell(A4, 0.5, 0.045, 0.11, 0.6)), (0.20, bell(E4, 0.7, 0.045, 0.2, 0.5, 0.8))), 0.22, 1),
    "error": (lambda: mix((0, bell(D4, 0.45, 0.045, 0.11, 0.6)), (0.17, bell(A3 * 1.0595, 0.75, 0.045, 0.22, 0.6)), (0.17, pad(D3 * 0.7937, 0.6, 0.03, 0.16, 0.5))), 0.20, 0),
    "success": (lambda: mix(*[(i * 0.1, bell(f, 0.6 + 0.15 * i, 0.045, 0.11 + 0.05 * i, 0.6)) for i, f in enumerate((A3, D4, FS4, A4))]), 0.30, -1),
    # Geräte und Bedienung
    "device-in": (lambda: notes((D4, A4), 0.10, dur=0.5, attack=0.045, decay=0.12), 0.18, -3),
    "device-out": (lambda: notes((A4, D4), 0.10, dur=0.5, attack=0.045, decay=0.12), 0.18, -3),
    "power-in": (lambda: mix((0, glide(D3, D4, 0.34, 0.05, 0.12, 0.8, hold=0.08)), (0.16, bell(FS4, 0.6, 0.045, 0.18))), 0.24, -3),
    "power-out": (lambda: mix((0, bell(FS4, 0.5, 0.045, 0.12)), (0.10, glide(D4, D3, 0.4, 0.03, 0.12, 0.8, hold=0.08))), 0.24, -3),
    "battery-low": (lambda: mix((0, bell(FS4, 0.5, 0.045, 0.12, 0.6)), (0.19, bell(E4, 0.5, 0.045, 0.12, 0.6)), (0.38, bell(D4 * 0.8409, 0.8, 0.045, 0.26, 0.6))), 0.22, 1),
    "volume": (lambda: glide(FS4, A4, 0.10, 0.006, 0.03, 1.0), 0.05, -8),
    "screenshot": (lambda: mix((0, air(0.06, 250, 1300, 0.004, 0.014, 0.8)), (0.075, air(0.08, 200, 1000, 0.005, 0.02, 0.9)), (0.075, bell(D5, 0.4, 0.008, 0.10, 0.5, 0.4))), 0.16, -4),
}


def reverb(x, wet, rt=0.42):
    """Kleiner, dunkler Raum, links und rechts leicht verschieden (macht Töne breit, nicht laut)."""
    n = int(rt * SR)
    t = np.arange(n) / SR
    size = len(x) + n
    out = []
    room = np.random.default_rng(7)
    for _ in range(2):
        ir = band(room.standard_normal(n), 90, 900) * np.exp(-6.9 * t / rt) * smooth(t / 0.012)
        ir /= np.sqrt((ir**2).sum())
        w = np.fft.irfft(np.fft.rfft(x, size) * np.fft.rfft(ir, size), size)
        out.append(np.pad(x, (0, n)) * (1 - 0.35 * wet) + w * wet)
    return np.stack(out, 1)


def a_weight(f):
    f2 = f**2
    r = 12194**2 * f2**2 / ((f2 + 20.6**2) * np.sqrt((f2 + 107.7**2) * (f2 + 737.9**2)) * (f2 + 12194**2) + 1e-20)
    return np.sqrt(r * 1.2589)


def loudness(x):
    """Lauteste 50 ms, A-bewertet, in dB."""
    m = x.mean(1)
    n = len(m) + SR // 10
    y = np.fft.irfft(np.fft.rfft(m, n) * a_weight(np.fft.rfftfreq(n, 1 / SR)), n)
    w = int(0.05 * SR)
    p = np.convolve(y**2, np.ones(w) / w, "valid")
    return 10 * np.log10(p.max() + 1e-20)


def level(m, width=0.03):
    """Lautstärkeverlauf: Effektivwert, über `width` Sekunden beidseitig weich gemittelt."""
    w = np.hanning(int(2 * width * SR) | 1)
    return np.sqrt(np.convolve(m**2, w / w.sum(), "same") + 1e-12)


def even(y, amount=0.8, reach=0.12):
    """Verlauf glätten: Leiseres anheben (bis `reach` des lautesten Moments), Übergänge bleiben weich."""
    e = level(y.mean(1), 0.05)
    e = np.maximum(e / e.max(), reach)
    start = np.argmax(e > 0.7)
    e[:start] = e[start]  # den Einsatz nicht anheben, sonst wird er wieder härter
    return y * (e**-amount)[:, None]


TARGET = -23.5


def finish(name, x, wet, offset):
    y = reverb(x, wet)
    top = DUNKEL[LAGE] * HELLER.get(name, 1.0)
    y = np.stack([band(y[:, c], 45, top, 4) for c in (0, 1)], 1)
    if name in FLACH:
        y = even(y)
    y *= 10 ** ((TARGET + offset - loudness(y)) / 20)
    # leises Ende abschneiden und weich ausblenden
    loud = np.nonzero(np.abs(y).max(1) > 10 ** (-62 / 20))[0]
    y = y[: min(len(y), loud[-1] + int(0.02 * SR))]
    fade = min(len(y) // 3, int(0.12 * SR))
    y[-fade:] *= smooth(np.linspace(1, 0, fade))[:, None]
    y[:48] *= np.linspace(0, 1, 48)[:, None]
    return y


def check(name, y):
    m = y.mean(1)
    spec = np.abs(np.fft.rfft(m)) ** 2
    f = np.fft.rfftfreq(len(m), 1 / SR)
    high = 10 * np.log10(spec[f > 4000].sum() / spec.sum() + 1e-12)
    harsh = 10 * np.log10(spec[(f > 2000) & (f < 6000)].sum() / spec.sum() + 1e-12)
    peak = 20 * np.log10(np.abs(y).max())
    centroid = (spec * f).sum() / spec.sum()
    split = {"hoch": 1200, "tief": 600, "tiefer": 600}[LAGE]
    bright = 10 * np.log10(spec[f > split].sum() / spec.sum() + 1e-12)
    e = level(m, 0.01)
    on = np.argmax(e > 0.5 * e.max()) - np.argmax(e > 0.05 * e.max())
    e = level(m, 0.04)  # so träge wie das Ohr Lautstärke zusammenfasst
    crest = 20 * np.log10(e.max() / np.sqrt((e[e > 0.25 * e.max()] ** 2).mean()))
    bad = []
    small = loudness(np.stack([band(m, 200, 20000, 3)] * 2, 1)) - loudness(y)
    if high > -45:
        bad.append("zu viel über 4 kHz")
    if harsh > -20:
        bad.append("scharfe Mitten")
    if centroid > (700 if LAGE == "hoch" else 400):
        bad.append("zu hoch")
    if small < -14:
        bad.append("auf kleinen Lautsprechern unhörbar")
    if bright > (-9 if name in HELLER else -35):
        bad.append("zu helle Obertöne")
    if name in FLACH and (crest > 3.5 or on < 0.015 * SR):
        bad.append("Verlauf nicht flach")
    if peak > -6:
        bad.append("Spitze zu hoch")
    print(f"{name:14} {len(y) / SR:5.2f} s  Spitze {peak:6.1f} dB  laut {loudness(y):6.1f} dB  2-6 kHz {harsh:6.1f} dB  >4 kHz {high:6.1f} dB  Schwerpunkt {centroid:4.0f} Hz  >{split} Hz {bright:6.1f} dB  Verlauf {crest:3.1f} dB  Einsatz {on / SR * 1000:3.0f} ms  kleine Box {small:5.1f} dB  {', '.join(bad)}")
    return not bad


def main():
    root = Path(__file__).resolve().parents[2]
    global LAGE
    base = Path(sys.argv[1]) if len(sys.argv) > 1 else root / "system/overlay/usr/share/nocta/sounds"
    ok = True
    for LAGE in LAGEN:
        print(f"--- {LAGE}")
        out = base / LAGE
        out.mkdir(parents=True, exist_ok=True)
        for name, (make, wet, offset) in SOUNDS.items():
            y = finish(name, make(), wet, offset)
            ok &= check(name, y)
            with wave.open(str(out / f"{name}.wav"), "wb") as w:
                w.setnchannels(2)
                w.setsampwidth(2)
                # Über 4 kHz ist nichts drin: 16 kHz reichen und dritteln die Dateien
                w.setframerate(SR // 3)
                w.writeframes((np.clip(y[::3], -1, 1) * 32767).round().astype("<i2").tobytes())
    sys.exit(0 if ok else "Klangregeln verletzt")


if __name__ == "__main__":
    main()
