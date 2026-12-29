#!/usr/bin/env python3
"""Zuschauerfenster (D-218): schickt die laufende Ausgabe des Baus und beim Probestart das Bild des
Test-Nocta auf die serielle Konsole der Bau-VM. Der PC liest sie aus konsole.log; hinein führt kein Weg.

melden.sh startet das Skript mit dem ersten Schritt und beendet es mit dem Lauf. Es liest nur mit:
- die Protokolle des GitHub-Runners (_diag/pages; Geheimnisse hat der Runner dort schon ersetzt)
- was image/run-qemu.sh unter $RUNNER_TEMP/nocta-besuch ablegt: Konsole und Monitor des Test-Nocta
Geht dabei etwas schief, fehlt höchstens die Ansicht, der Bau merkt nichts davon.
"""
import base64
import glob
import io
import json
import os
import re
import socket
import sys
import time

KONSOLE = os.environ.get("NOCTA_BAU_KONSOLE", "/dev/ttyS0")
TEMP = os.environ.get("RUNNER_TEMP", "/tmp")
SEITEN = os.environ.get("NOCTA_BAU_SEITEN") or os.path.join(TEMP, "../../_diag/pages")
BESUCH = os.path.join(TEMP, "nocta-besuch")
LAUF = os.path.join(TEMP, "nocta-lauf.zeile")
ZEILEN = 40  # höchstens so viele je Sekunde, die neuesten zählen
BILD_ALLE = 2.0  # Sekunden
BILD_MAX = 45_000  # Bytes; mit der Meldung des Laufs davor findet das Widget diese immer in seinem Leseende
STEUER = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b.|[\x00-\x08\x0b-\x1f\x7f]")
ZEIT = re.compile(r"^\ufeff?\d{4}-\d\d-\d\dT[\d:.]+Z ")


def sauber(zeile):
    zeile = STEUER.sub("", ZEIT.sub("", zeile.rsplit("\r", 1)[-1] if not zeile.endswith("\r") else zeile[:-1]))
    if zeile.startswith("##[endgroup]"):
        return ""
    return re.sub(r"^##\[[a-z]+\]", "", zeile).expandtabs(4).rstrip()[:200]


class Datei:
    """Liest eine wachsende Datei zeilenweise weiter"""

    def __init__(self, pfad, ab):
        self.pfad, self.stelle, self.rest = pfad, ab, b""

    def neu(self):
        try:
            with open(self.pfad, "rb") as f:
                f.seek(self.stelle)
                daten = f.read(1 << 20)
        except OSError:
            return []
        self.stelle += len(daten)
        teile = (self.rest + daten).split(b"\n")
        self.rest = teile.pop()[-4096:]
        return [z for z in (sauber(t.decode("utf-8", "replace")) for t in teile) if z.strip()]


class Ausgabe:
    def __init__(self):
        self.dateien = {}
        for p in glob.glob(os.path.join(SEITEN, "*.log")):  # Altes überspringen
            self.dateien[p] = Datei(p, os.path.getsize(p))

    def neu(self):
        pfade = glob.glob(os.path.join(SEITEN, "*.log"))
        gast = os.path.join(BESUCH, "konsole")
        if os.path.exists(gast):  # Verweis auf die Konsole des Test-Nocta, bei jedem Start eine neue
            pfade.append(os.path.realpath(gast))
        self.dateien = {p: d for p, d in self.dateien.items() if p in pfade}
        zeilen = []
        for p in sorted(pfade, key=lambda p: os.path.getmtime(p) if os.path.exists(p) else 0):
            zeilen += self.dateien.setdefault(p, Datei(p, 0)).neu()
        return zeilen


def bild():
    """Bildschirm des Test-Nocta als JPEG; None, wenn gerade keins läuft"""
    pfad = os.path.join(BESUCH, "bild.ppm")
    try:
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(5)
            s.connect(os.path.join(BESUCH, "monitor"))

            def bis_prompt():
                antwort = b""
                while not antwort.endswith(b"(qemu) "):
                    teil = s.recv(4096)
                    if not teil:
                        raise OSError("Monitor zu")
                    antwort += teil

            bis_prompt()
            s.sendall(f"screendump {pfad}\n".encode())
            bis_prompt()
        from PIL import Image

        with Image.open(pfad) as roh:
            klein = roh.convert("RGB")
        os.unlink(pfad)
    except (ImportError, OSError, ValueError, SyntaxError):
        return None
    klein.thumbnail((960, 600))
    for guete in (70, 50, 30, 15):
        puffer = io.BytesIO()
        klein.save(puffer, "JPEG", quality=guete)
        if puffer.tell() <= BILD_MAX:
            return puffer.getvalue()
    return None


def main():
    os.nice(10)
    os.makedirs(BESUCH, exist_ok=True)
    konsole = os.open(KONSOLE, os.O_WRONLY | os.O_APPEND | os.O_NOCTTY)

    def sende(text):
        # Ein einziges write: So schiebt sich keine Zeile von melden.sh dazwischen
        daten = ("\n" + text + "\n").encode()
        while daten:
            daten = daten[os.write(konsole, daten) :]

    ausgabe, letztes, naechstes = Ausgabe(), None, 0.0
    while True:
        zeilen = ausgabe.neu()
        if len(zeilen) > ZEILEN:
            zeilen = [f"… {len(zeilen) - ZEILEN + 1} …"] + zeilen[1 - ZEILEN :]
        if zeilen:
            sende("NOCTA-AUSGABE: " + json.dumps(zeilen))
        if time.monotonic() >= naechstes:
            anfang = time.monotonic()
            jpeg = bild()
            if jpeg and jpeg != letztes:
                letztes = jpeg
                try:
                    with open(LAUF, encoding="utf-8") as f:
                        lauf = "NOCTA-LAUF: " + f.read().strip() + "\n"
                except OSError:
                    lauf = ""
                sende(lauf + "NOCTA-BILD: " + base64.b64encode(jpeg).decode())
            # Dauert es länger, seltener schicken: höchstens ein Zehntel der Zeit
            dauer = time.monotonic() - anfang
            naechstes = time.monotonic() + max(BILD_ALLE, 9 * dauer)
        time.sleep(1)


if __name__ == "__main__":
    try:
        main()
    except (KeyboardInterrupt, OSError) as e:
        sys.exit(f"zuschauen: {e}")
