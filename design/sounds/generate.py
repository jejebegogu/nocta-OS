#!/usr/bin/env python3
"""Erzeugt alle Systemklänge von Nocta aus Rechenvorschriften (D-062). Keine fremden Aufnahmen.

    python3 design/sounds/generate.py [AUSGABE_VERZ]   (Vorgabe: system/overlay/usr/share/nocta/sounds)

Jeder Klang entsteht in drei Tonlagen, umschaltbar in den Einstellungen: „hoch“ wie unten notiert,
„tief“ (Vorgabe) eine Oktave darunter, „tiefer“ eine Oktave und eine Quarte darunter.

Klangregeln, die am Ende jedes Laufs geprüft werden (Abbruch bei Verstoß):
- flach: Jeder Klang ist genau ein Lautstärkehügel. Melodien gleiten von Ton zu Ton, statt jede Note neu
  anzuschlagen; mehrere Anschläge hintereinander empfand der Auftraggeber als störende Spitzen
- ohne Höhen: Über DECKEL Hz ist alles herausgeschnitten, ohne Ausnahme für Rascheln und Auslöser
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
D3, A3, D4, E4, FS4, A4 = 146.83, 220.0, 293.66, 329.63, 369.99, 440.0
LAGEN = {"hoch": 1.0, "tief": 0.5, "tiefer": 0.375}
LAGE = "tief"


def t_(dur):
    return np.arange(int(dur * SR)) / SR


def smooth(x):
    x = np.clip(x, 0, 1)
    return x * x * (3 - 2 * x)


def band(x, lo, hi, order=2):
    """Weicher Bandpass im Frequenzbereich (Butterworth-Betrag, ohne Phasendrehung)."""
    n = len(x) + SR // 4
    f = np.fft.rfftfreq(n, 1 / SR)
    g = 1 / np.sqrt(1 + (f / hi) ** (2 * order))
    if lo:
        g = g * (1 - 1 / np.sqrt(1 + (f / lo) ** (2 * order)))
    return np.fft.irfft(np.fft.rfft(x, n) * g, n)[: len(x)]


def cut(x, top):
    """Alles über `top` Hz entfernen: bis `top` unverändert, 15 % darüber restlos weg."""
    n = len(x) + SR // 4
    f = np.fft.rfftfreq(n, 1 / SR)
    return np.fft.irfft(np.fft.rfft(x, n) * smooth((1.15 * top - f) / (0.15 * top)), n)[: len(x)]


# ---- die Klänge ------------------------------------------------------------------------------
# Oberhalb dieser Frequenz (Hz) enthält kein Klang irgendetwas
DECKEL = {"hoch": 600, "tief": 300, "tiefer": 260}


def line(*notes, slide=0.07):
    """Fließende Melodie aus (Note, Dauer): Der Ton gleitet von Note zu Note, ohne neu anzuschlagen."""
    fs = [max(70.0, f * LAGEN[LAGE]) for f, _ in notes]
    t = t_(sum(d for _, d in notes))
    f, at = np.full_like(t, fs[0]), 0.0
    for (_, dur), prev, nxt in zip(notes, fs, fs[1:]):
        at += dur
        f *= (nxt / prev) ** smooth((t - at + slide / 2) / slide)
    ph = 2 * np.pi * np.cumsum(f) / SR
    octave = 0.3 * (1 + 1.4 * np.clip((180 - f) / 90, 0, 1))
    return np.sin(ph) + octave * np.sin(2 * ph) + 0.06 * np.sin(3 * ph)


def rustle(dur, top):
    """Weiches Rauschen für Papier und Auslöser: gleichmäßig, ohne einzelne Knackser."""
    return band(RNG.standard_normal(int(dur * SR)), 90, top)


# Name: (Funktion, Lautheit relativ zu Meldungen in dB, Anschwellen in s, Anteil gehaltener Ton)
SOUNDS = {
    # Sitzung: Herunterfahren sinkt und endet tief; Neustart beginnt gleich, dreht aber wieder nach oben
    "shutdown": (lambda: line((A4, 0.2), (FS4, 0.2), (D4, 0.75)), 0, 0.09, 0.4),
    "reboot": (lambda: line((A4, 0.2), (D4, 0.28), (A4, 0.6)), 0, 0.09, 0.5),
    "suspend": (lambda: line((FS4, 0.4), (D4, 0.75), slide=0.3), -2, 0.25, 0.3),
    "wake": (lambda: line((D4, 0.4), (FS4, 0.75), slide=0.3), -2, 0.25, 0.3),
    "login": (lambda: line((D4, 0.35), (FS4, 0.3), (A4, 0.85), slide=0.2), -1, 0.3, 0.4),
    "lock": (lambda: line((A4, 0.12), (D4, 0.33)), -3, 0.04, 0.35),
    "unlock": (lambda: line((D4, 0.12), (A4, 0.33)), -3, 0.04, 0.35),
    # Fenster
    "window-open": (lambda: line((D4, 0.08), (A4, 0.24), slide=0.12), -7, 0.04, 0.3),
    "window-close": (lambda: rustle(0.55, 900), -6, 0.16, 0.35),
    "minimize": (lambda: line((FS4, 0.12), (D3, 0.22), slide=0.2), -6, 0.04, 0.4),
    "restore": (lambda: line((D3, 0.12), (FS4, 0.22), slide=0.2), -6, 0.04, 0.4),
    "maximize": (lambda: line((A3, 0.16), (A4, 0.28), slide=0.24), -5, 0.04, 0.45),
    "unmaximize": (lambda: line((A4, 0.16), (A3, 0.28), slide=0.24), -5, 0.04, 0.45),
    "snap": (lambda: line((D4, 0.2)), -6, 0.02, 0.1),
    # Meldungen
    "notification": (lambda: line((D4, 0.2), (FS4, 0.65)), 0, 0.07, 0.35),
    "warning": (lambda: line((A4, 0.2), (E4, 0.2), (A4, 0.2), (E4, 0.35)), 0, 0.06, 0.6),
    "error": (lambda: line((D4, 0.2), (A3 * 1.0595, 0.6)), 0, 0.06, 0.35),
    "success": (lambda: line((A3, 0.13), (D4, 0.13), (FS4, 0.13), (A4, 0.6)), -1, 0.06, 0.45),
    # Geräte und Bedienung
    "device-in": (lambda: line((D4, 0.14), (A4, 0.4)), -3, 0.05, 0.35),
    "device-out": (lambda: line((A4, 0.14), (D4, 0.4)), -3, 0.05, 0.35),
    "power-in": (lambda: line((D3, 0.2), (FS4, 0.55), slide=0.3), -3, 0.12, 0.4),
    "power-out": (lambda: line((FS4, 0.2), (D3, 0.55), slide=0.3), -3, 0.06, 0.4),
    "battery-low": (lambda: line((FS4, 0.24), (E4, 0.24), (D4 * 0.8409, 0.7)), 0, 0.08, 0.45),
    "volume": (lambda: line((D4, 0.13)), -8, 0.02, 0.2),
    "screenshot": (lambda: rustle(0.24, 900), -5, 0.03, 0.15),
}


def a_weight(f):
    f2 = f**2
    r = 12194**2 * f2**2 / ((f2 + 20.6**2) * np.sqrt((f2 + 107.7**2) * (f2 + 737.9**2)) * (f2 + 12194**2) + 1e-20)
    return np.sqrt(r * 1.2589)


def loudness(x):
    """Lauteste 50 ms, A-bewertet, in dB."""
    m = x if x.ndim == 1 else x.mean(1)
    n = len(m) + SR // 10
    y = np.fft.irfft(np.fft.rfft(m, n) * a_weight(np.fft.rfftfreq(n, 1 / SR)), n)
    w = int(0.05 * SR)
    p = np.convolve(y**2, np.ones(w) / w, "valid")
    return 10 * np.log10(p.max() + 1e-20)


def level(m, width=0.03):
    """Lautstärkeverlauf: Effektivwert, über `width` Sekunden beidseitig weich gemittelt."""
    w = np.hanning(int(2 * width * SR) | 1)
    return np.sqrt(np.convolve(m**2, w / w.sum(), "same") + 1e-12)


def hill(y, rise, hold):
    """Lautstärke auf genau einen Hügel bringen: anschwellen, halten, weich ausklingen."""
    for _ in range(4):  # Schwankungen (Notenwechsel, Rauschen) herausteilen
        e = level(y, 0.02)
        y = y / np.maximum(e, 0.05 * e.max())
    t, end = np.arange(len(y)) / SR, len(y) / SR
    fall = smooth((end - t) / ((end - rise) * (1 - hold)))
    return y * smooth(t / rise) * fall**1.5


TARGET = -23.5


def finish(x, offset, rise, hold):
    top = DECKEL[LAGE]
    x = np.pad(x, int(0.05 * SR), mode="reflect")  # Filterränder liegen außerhalb des Klangs
    y = hill(cut(band(x, 45, SR / 2, 3), top)[int(0.05 * SR) : -int(0.05 * SR)], rise, hold)
    y = np.pad(y, int(0.02 * SR))
    y = cut(y, top)  # auch, was das Glätten an Seitenbändern erzeugt
    edge = smooth(np.arange(len(y)) / (0.01 * SR))
    y *= edge * edge[::-1]
    y *= 10 ** ((TARGET + offset - loudness(y)) / 20)
    return np.stack([y, y], 1)


def bumps(m, width=0.02, drop=1.0):
    """Zahl der Lautstärkehügel: Ein neuer zählt, wenn es dazwischen mehr als `drop` dB leiser war."""
    e = 20 * np.log10(level(m, width))
    e = e[e > e.max() - 25]
    count, top, low_, falling = 1, e[0], e[0], False
    for v in e[:: SR // 1000]:
        if falling:
            low_ = min(low_, v)
            if v > low_ + drop:
                count, falling, top = count + 1, False, v
        else:
            top = max(top, v)
            if v < top - drop:
                falling, low_ = True, v
    return count


def check(name, y):
    m = y.mean(1)
    spec = np.abs(np.fft.rfft(m)) ** 2
    f = np.fft.rfftfreq(len(m), 1 / SR)
    top = DECKEL[LAGE]
    high = 10 * np.log10(spec[f > 1.25 * top].sum() / spec.sum() + 1e-12)
    peak = 20 * np.log10(np.abs(y).max())
    centroid = (spec * f).sum() / spec.sum()
    humps = bumps(m)
    small = loudness(band(m, 200, 20000, 3)) - loudness(y)
    bad = []
    if high > -60:
        bad.append("Höhen")
    if humps != 1:
        bad.append("mehr als ein Lautstärkehügel")
    if small < -14:
        bad.append("auf kleinen Lautsprechern unhörbar")
    if peak > -6:
        bad.append("Spitze zu hoch")
    print(f"{name:14} {len(y) / SR:5.2f} s  Spitze {peak:6.1f} dB  über {1.25 * top:.0f} Hz {high:6.1f} dB  Schwerpunkt {centroid:4.0f} Hz  Hügel {humps}  kleine Box {small:5.1f} dB  {', '.join(bad)}")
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
        for name, (make, offset, rise, hold) in SOUNDS.items():
            y = finish(make(), offset, rise, hold)
            ok &= check(name, y)
            with wave.open(str(out / f"{name}.wav"), "wb") as w:
                w.setnchannels(2)
                w.setsampwidth(2)
                # Über 1 kHz ist nichts drin: 16 kHz reichen und dritteln die Dateien
                w.setframerate(SR // 3)
                w.writeframes((np.clip(y[::3], -1, 1) * 32767).round().astype("<i2").tobytes())
    sys.exit(0 if ok else "Klangregeln verletzt")


if __name__ == "__main__":
    main()
