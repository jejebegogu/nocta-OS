#!/usr/bin/env python3
"""Erzeugt alle Systemklänge von Nocta aus Rechenvorschriften (D-062). Keine fremden Aufnahmen.

    python3 design/sounds/generate.py [AUSGABE_VERZ]   (Vorgabe: system/overlay/usr/share/nocta/sounds)

Zwei Stile, umschaltbar in den Einstellungen: „stadion“ (Vorgabe: Kick, Wusch und warmer Synthton wie in
Fußballspiel-Menüs) und „flach“ (ein gleitender Ton, ein einziger flacher Bogen).

Für den dritten Stil „Selbst gemischt“ entstehen nur Spuren (Kick, Wusch, warmer und glatter Ton); mischen
tut sie nocta-shell (sounds/mix.rs) nach den Reglern in den Einstellungen.

Jeder Klang entsteht in drei Tonlagen, umschaltbar in den Einstellungen: „hoch“ wie unten notiert,
„tief“ (Vorgabe) eine Oktave darunter, „tiefer“ eine Oktave und eine Quarte darunter.

Klangregeln, die am Ende jedes Laufs geprüft werden (Abbruch bei Verstoß):
- ein Ereignis: Jeder Klang ist genau ein Lautstärkehügel, bei „flach“ streng gemessen. Melodien gleiten dort von Ton zu Ton, statt jede Note neu
  anzuschlagen; mehrere Anschläge hintereinander empfand der Auftraggeber als störende Spitzen
- ohne Höhen: Über DECKEL Hz ist alles herausgeschnitten; „stadion“ hat über 1 kHz nur einen Hauch
- hörbar auf kleinen Lautsprechern: genug sanfte Obertöne über 200 Hz, auch wenn der Grundton fehlt
- gleich laut: jeder Klang wird auf eine Ziellautheit gebracht (halbe A-Bewertung, 50-ms-Fenster);
  häufige Klänge (Fenster, Lautstärke) liegen bewusst einige dB leiser als Meldungen
- Gegenteile sind Spiegelbilder: maximieren/verkleinern, minimieren/zurückholen,
  anstecken/abziehen, sperren/entsperren, Ruhemodus/aufwachen
- alles in D-Dur-Pentatonik, damit auch überlagerte Klänge zusammenpassen
"""
import json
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


# ---- Stil „flach“ ------------------------------------------------------------------------------
# Oberhalb dieser Frequenz (Hz) enthält kein Klang irgendetwas
DECKEL = {
    "flach": {"hoch": 600, "tief": 300, "tiefer": 260},
    "stadion": {"hoch": 1900, "tief": 1300, "tiefer": 1000},
}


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


# Name: (Funktion, Lautheit relativ zu Meldungen in dB, Anschwellen in s, Anteil gehaltener Ton)
FLACH = {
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
    "window-close": (lambda: line((D4, 0.1), (A3, 0.08), (D3, 0.2), slide=0.09), -6, 0.03, 0.35),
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
    "screenshot": (lambda: line((A4, 0.07), (D4, 0.16), slide=0.05), -5, 0.02, 0.3),
}


# ---- Stil „stadion“ --------------------------------------------------------------------------
# Vorbild ist der Charakter moderner Fußballspiel-Menüs: kurz, satt, trocken. Ein weicher Kick gibt den
# Druck, ein dunkler Wusch die Richtung, ein warmer Synthton die Tonhöhe. Keine Aufnahme, nichts kopiert.


def shape(t, rise, decay):
    """Anschlag mit weicher Kante, danach exponentiell ausklingend."""
    return smooth(t / rise) * np.exp(-np.maximum(t - rise, 0) / decay)


def kick(f=62.0, decay=0.075, amp=1.0, drop=1.9):
    """Satter, weicher Kick: Tonhöhe fällt schnell auf den Grundton."""
    t = t_(decay * 6)
    f = f * (LAGEN[LAGE] / 0.5) ** 0.3
    ph = 2 * np.pi * np.cumsum(f * (1 + drop * np.exp(-t / 0.022))) / SR
    x = np.tanh(1.6 * np.sin(ph) * shape(t, 0.004, decay))  # leichte Sättigung: auch auf kleinen Boxen da
    return amp * x * smooth((t[-1] - t) / 0.03)


def tap(f=420.0, decay=0.012, amp=0.5):
    """Trockener Fingertipp auf Holz oder Leder, kein Klicken."""
    f = f * LAGEN[LAGE] ** 0.3
    t = t_(decay * 8)
    body = np.sin(2 * np.pi * f * t) + 0.5 * np.sin(2 * np.pi * f * 1.52 * t)
    skin = band(RNG.standard_normal(len(t)), 250, f * 2)
    return amp * (body + 0.8 * skin / np.abs(skin).max()) * shape(t, 0.002, decay)


def swish(dur, f0, f1, amp=0.4, at=0.6):
    """Dunkler Wusch: Rauschband wandert von f0 nach f1, am lautesten bei `at` (Anteil der Länge)."""
    k = LAGEN[LAGE] ** 0.3
    n, t = int(dur * SR), t_(dur)
    noise, out = RNG.standard_normal(n), np.zeros(n)
    steps = 12
    for i in range(steps):  # überblendete feste Bänder ergeben ein wanderndes
        c = k * f0 * (f1 / f0) ** (i / (steps - 1))
        x = band(noise, c / 1.5, c * 1.25, 3)
        out += x / x.std() * np.clip(1 - np.abs(t / dur * (steps - 1) - i), 0, 1)
    e = np.where(t < at * dur, smooth(t / (at * dur)) ** 1.5, smooth((dur - t) / ((1 - at) * dur)) ** 1.5)
    return amp * out * e / 3


def tone(notes, dur, decay=0.16, rise=0.006, bright=1.0, amp=0.6, slide=0.0, to=None):
    """Warmer Synthton (Einzelton oder Akkord); das Filter schließt sich schnell. `to`: gleitet dorthin."""
    t = t_(dur)
    out = np.zeros_like(t)
    for j, note in enumerate(notes):
        f = np.full_like(t, max(70.0, note * LAGEN[LAGE]))
        if to:
            f *= (max(70.0, to[j] * LAGEN[LAGE]) / f[0]) ** smooth(t / slide)
        for det in (0.9994, 1.0006):
            ph = 2 * np.pi * np.cumsum(f * det) / SR
            for h in range(1, 7):
                out += np.sin(h * ph + j) / h**1.4 * np.exp(-t * (h - 1) / (0.06 * bright))
    return amp * out / (2 * len(notes) ** 0.7) * shape(t, rise, decay) * smooth((dur - t) / 0.06)


def mix(*parts):
    """(Beginn in s, Signal) übereinanderlegen."""
    out = np.zeros(max(int(at * SR) + len(x) for at, x in parts))
    for at, x in parts:
        i = int(at * SR)
        out[i : i + len(x)] += x
    return out


def room(x, wet, rt=0.35):
    """Kurzer, dunkler Raum, links und rechts leicht verschieden."""
    n = int(rt * SR)
    t, size, gen, out = np.arange(n) / SR, len(x) + n, np.random.default_rng(7), []
    for _ in range(2):
        ir = band(gen.standard_normal(n), 120, 700) * np.exp(-6.9 * t / rt) * smooth(t / 0.01)
        ir /= np.sqrt((ir**2).sum())
        out.append(np.pad(x, (0, n)) + wet * np.fft.irfft(np.fft.rfft(x, size) * np.fft.rfft(ir, size), size))
    return np.stack(out, 1)


# Name: (Funktion, Lautheit relativ zu Meldungen in dB, Raum)
STADION = {
    # Sitzung
    "shutdown": (lambda: mix((0, kick(52, 0.12)), (0, tone((D4, A4, FS4), 1.15, 0.34, 0.01, 1.6, 0.8, 0.45, (D3, A3, D4))), (0, swish(0.7, 900, 220, 0.25, 0.15))), 0, 0.3),
    "reboot": (lambda: mix((0, kick(52, 0.12)), (0, tone((D3, A3, D4), 1.05, 0.40, 0.01, 1.6, 0.8, 0.45, (D4, A4, FS4))), (0, swish(0.6, 260, 900, 0.22, 0.5))), 0, 0.3),
    "suspend": (lambda: mix((0, tone((FS4, A4), 1.1, 0.34, 0.09, 3.0, 0.7, 0.6, (D3, A3))), (0, swish(0.7, 500, 200, 0.15, 0.2))), -2, 0.35),
    "wake": (lambda: mix((0, tone((D3, A3), 1.1, 0.40, 0.09, 3.0, 0.7, 0.45, (FS4, A4))), (0, swish(0.5, 200, 600, 0.15, 0.6))), -2, 0.35),
    "login": (lambda: mix((0, swish(0.42, 200, 1000, 0.32, 0.92)), (0.36, kick(55, 0.13)), (0.36, tone((D4, FS4, A4), 1.2, 0.38, 0.01, 2.0, 0.8))), 0, 0.35),
    "lock": (lambda: mix((0, tap(380, 0.014, 0.6)), (0.012, kick(66, 0.06)), (0.012, tone((A4,), 0.35, 0.08, amp=0.45, slide=0.07, to=(D4,)))), -4, 0.12),
    "unlock": (lambda: mix((0, tap(460, 0.014, 0.6)), (0.012, kick(76, 0.05, 0.8)), (0.012, tone((D4,), 0.4, 0.10, amp=0.5, slide=0.07, to=(A4,)))), -4, 0.12),
    # Fenster
    "window-open": (lambda: mix((0, swish(0.12, 300, 900, 0.3, 0.8)), (0.07, tone((A4,), 0.3, 0.07, amp=0.5)), (0.07, tap(480, 0.012, 0.35))), -7, 0.12),
    "window-close": (lambda: mix((0, swish(0.17, 1000, 260, 0.42, 0.45)), (0.075, kick(64, 0.055, 0.95)), (0.075, tap(330, 0.014, 0.4))), -5, 0.10),
    "minimize": (lambda: mix((0, tone((A4,), 0.3, 0.09, 0.012, amp=0.5, slide=0.14, to=(D4,))), (0, swish(0.2, 850, 240, 0.32, 0.35)), (0.05, kick(58, 0.05, 0.5))), -6, 0.10),
    "restore": (lambda: mix((0, tone((D4,), 0.3, 0.11, 0.012, amp=0.5, slide=0.14, to=(A4,))), (0, swish(0.2, 240, 850, 0.32, 0.5)), (0, kick(58, 0.05, 0.5))), -6, 0.10),
    "maximize": (lambda: mix((0, swish(0.2, 240, 1050, 0.40, 0.75)), (0.02, tone((A3, D4), 0.42, 0.12, 0.05, amp=0.6, slide=0.12, to=(D4, A4))), (0.1, kick(70, 0.07, 0.8))), -5, 0.14),
    "unmaximize": (lambda: mix((0, kick(70, 0.07, 0.8)), (0, tone((D4, A4), 0.42, 0.12, 0.008, amp=0.6, slide=0.14, to=(A3, D4))), (0, swish(0.24, 1050, 240, 0.40, 0.25))), -5, 0.14),
    "snap": (lambda: mix((0, tap(430, 0.012, 0.6)), (0.004, kick(80, 0.04, 0.9))), -6, 0.08),
    # Meldungen
    "notification": (lambda: mix((0, kick(66, 0.06, 0.6)), (0, tone((D4,), 0.4, 0.13, 0.008, 1.6, 0.55)), (0.085, tone((FS4, A4), 0.8, 0.22, 0.012, 1.8, 0.7))), 0, 0.25),
    "warning": (lambda: mix((0, kick(60, 0.09, 0.9)), (0, tone((E4, A4), 0.8, 0.24, 0.008, 2.2, 0.75))), 0, 0.2),
    "error": (lambda: mix((0, kick(50, 0.12, 1.0)), (0, tone((D4, A3 * 1.0595), 0.7, 0.20, 0.008, 1.4, 0.7, 0.16, (A3, D3 * 1.0595)))), 0, 0.18),
    "success": (lambda: mix((0, swish(0.16, 300, 900, 0.22, 0.8)), (0.02, tone((D4,), 0.4, 0.13, 0.01, 1.6, 0.45)), (0.1, tone((A4, FS4, D4), 1.0, 0.30, 0.014, 2.2, 0.8)), (0.1, kick(62, 0.08, 0.7))), 0, 0.3),
    # Geräte und Bedienung
    "device-in": (lambda: mix((0, tap(400, 0.012, 0.5)), (0, kick(70, 0.05, 0.6)), (0.01, tone((D4,), 0.45, 0.13, amp=0.6, slide=0.08, to=(A4,)))), -3, 0.15),
    "device-out": (lambda: mix((0, tap(400, 0.012, 0.5)), (0, kick(60, 0.05, 0.6)), (0.01, tone((A4,), 0.45, 0.12, amp=0.6, slide=0.08, to=(D4,)))), -3, 0.15),
    "power-in": (lambda: mix((0, swish(0.3, 220, 850, 0.28, 0.75)), (0, tone((D3, A3), 0.75, 0.24, 0.06, 1.8, 0.7, 0.24, (D4, A4))), (0.16, kick(64, 0.08, 0.6))), -3, 0.2),
    "power-out": (lambda: mix((0, kick(64, 0.08, 0.7)), (0, tone((D4, A4), 0.7, 0.20, 0.01, 1.8, 0.7, 0.18, (D3, A3))), (0, swish(0.35, 850, 220, 0.25, 0.2))), -3, 0.2),
    "battery-low": (lambda: mix((0, kick(52, 0.10, 0.8)), (0, tone((FS4,), 0.9, 0.28, 0.01, 1.8, 0.75, 0.4, (D4 * 0.8409,)))), 0, 0.2),
    "volume": (lambda: mix((0, tap(400, 0.010, 0.5)), (0, tone((A4,), 0.12, 0.025, 0.004, 0.6, 0.35))), -8, 0.0),
    "screenshot": (lambda: mix((0, tap(620, 0.009, 0.75)), (0.004, swish(0.07, 1100, 700, 0.3, 0.3)), (0.05, tap(430, 0.014, 0.95)), (0.05, kick(84, 0.035, 0.7))), -4, 0.10),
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


def finish_flach(x, offset, rise, hold):
    top = DECKEL["flach"][LAGE]
    x = np.pad(x, int(0.05 * SR), mode="reflect")  # Filterränder liegen außerhalb des Klangs
    y = hill(cut(band(x, 45, SR / 2, 3), top)[int(0.05 * SR) : -int(0.05 * SR)], rise, hold)
    y = np.pad(y, int(0.02 * SR))
    y = cut(y, top)  # auch, was das Glätten an Seitenbändern erzeugt
    edge = smooth(np.arange(len(y)) / (0.01 * SR))
    y *= edge * edge[::-1]
    y *= 10 ** ((TARGET + offset - loudness(y)) / 20)
    return np.stack([y, y], 1)


def fill(y):
    """Löcher im Verlauf füllen (Schwebungen beim Gleiten): bis zur Spitze nur lauter, danach nur leiser."""
    e = level(y.mean(1), 0.04)
    top = e.argmax()
    want = np.concatenate([np.maximum.accumulate(e[:top]), np.maximum.accumulate(e[top:][::-1])[::-1]])
    return y * np.minimum(want / e, 4.0)[:, None]


def finish_stadion(x, offset, wet):
    y = room(x, wet)
    top = DECKEL["stadion"][LAGE]
    # ab dem halben Deckel sanft abfallen, darüber abschneiden
    y = np.stack([cut(band(y[:, c], 40, top * 0.55, 2), top) for c in (0, 1)], 1)
    for _ in range(3):
        y = fill(y)
    y *= 10 ** ((TARGET + offset - loudness(y)) / 20)
    y *= min(1.0, 0.48 / np.abs(y).max())
    loud = np.nonzero(np.abs(y).max(1) > np.abs(y).max() * 0.003)[0]
    y = y[: min(len(y), loud[-1] + int(0.02 * SR))]
    fade = min(len(y) // 3, int(0.12 * SR))
    y[-fade:] *= smooth(np.linspace(1, 0, fade))[:, None]
    y[:96] *= np.linspace(0, 1, 96)[:, None]
    return y


# Der erste ist die Vorgabe; Kennungen und Reihenfolge wie STYLES in crates/nocta-shell/src/sounds.rs
STILE = {"stadion": (STADION, finish_stadion), "flach": (FLACH, finish_flach)}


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


def check(style, name, y):
    m = y.mean(1)
    spec = np.abs(np.fft.rfft(m)) ** 2
    f = np.fft.rfftfreq(len(m), 1 / SR)
    top = DECKEL[style][LAGE]
    high = 10 * np.log10(spec[f > 1.25 * top].sum() / spec.sum() + 1e-12)
    peak = 20 * np.log10(np.abs(y).max())
    centroid = (spec * f).sum() / spec.sum()
    # „flach“: strenger; „stadion“ darf Druck haben, soll aber ein Ereignis bleiben und nicht klingeln
    humps = bumps(m) if style == "flach" else bumps(m, 0.04, 2.0)
    bright = 10 * np.log10((spec * a_weight(f) ** 2)[f > 1000].sum() / (spec * a_weight(f) ** 2).sum() + 1e-12)
    small = loudness(band(m, 200, 20000, 3)) - loudness(y)
    bad = []
    if high > (-60 if style == "flach" else -45):
        bad.append("Höhen")
    if humps != 1:
        bad.append("mehr als ein Lautstärkehügel")
    if bright > -12:
        bad.append("zu hell")
    if small < -14:
        bad.append("auf kleinen Lautsprechern unhörbar")
    if peak > -6:
        bad.append("Spitze zu hoch")
    print(f"{name:14} {len(y) / SR:5.2f} s  Spitze {peak:6.1f} dB  über {1.25 * top:.0f} Hz {high:6.1f} dB  Schwerpunkt {centroid:4.0f} Hz  Hügel {humps}  über 1 kHz {bright:6.1f} dB  kleine Box {small:5.1f} dB  {', '.join(bad)}")
    return not bad


def write(path, y, channels):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(channels)
        w.setsampwidth(2)
        # Über 2 kHz ist nichts drin: 16 kHz reichen und dritteln die Dateien
        w.setframerate(SR // 3)
        w.writeframes((np.clip(y[::3], -1, 1) * 32767).round().astype("<i2").tobytes())


def stems(out):
    """Spuren für „Selbst gemischt“: die Zutaten von „stadion“ einzeln, dazu der Ton von „flach“."""
    global RNG, mix, LAGE
    LAGE = "tief"
    out.mkdir(parents=True, exist_ok=True)
    kinds = {"kick": "kick", "tap": "kick", "swish": "wusch", "tone": "ton"}
    made, whole = {}, mix
    parts_of = {}

    def tagged(name, fn):
        def run(*a, **kw):
            x = fn(*a, **kw)
            made[id(x)] = (kinds[name], x)
            return x

        return run

    def split(*parts):
        for at, x in parts:
            parts_of.setdefault(made[id(x)][0], []).append((at, x))
        return whole(*parts)

    originals = {n: globals()[n] for n in kinds}
    globals().update({n: tagged(n, fn) for n, fn in originals.items()})
    mix = split
    for name, (make, *_) in STADION.items():
        RNG = np.random.default_rng(20261224)
        made.clear()
        parts_of.clear()
        make()
        flat, _, rise, hold = FLACH[name]
        tracks = {k: 0.6 * whole(*p) for k, p in parts_of.items()}
        tracks["glatt"] = 1.5 * finish_flach(flat(), 0, rise, hold)[:, 0]
        for k, x in tracks.items():
            write(out / f"{name}.{k}.wav", cut(x, 3000), 1)
    globals().update(originals)
    mix = whole
    (out / "pegel.json").write_text(json.dumps({n: s[1] for n, s in STADION.items()}, indent=1) + "\n")


def main():
    root = Path(__file__).resolve().parents[2]
    global LAGE, RNG
    base = Path(sys.argv[1]) if len(sys.argv) > 1 else root / "system/overlay/usr/share/nocta/sounds"
    ok = True
    for style, (sounds, finish) in STILE.items():
        for LAGE in LAGEN:
            print(f"--- {style} · {LAGE}")
            out = base / style / LAGE
            out.mkdir(parents=True, exist_ok=True)
            for name, (make, *how) in sounds.items():
                RNG = np.random.default_rng(20261224)  # jeder Klang unabhängig von den anderen
                y = finish(make(), *how)
                ok &= check(style, name, y)
                write(out / f"{name}.wav", y, 2)
    stems(base / "mix")
    sys.exit(0 if ok else "Klangregeln verletzt")


if __name__ == "__main__":
    main()
