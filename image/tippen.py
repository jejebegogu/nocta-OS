#!/usr/bin/env python3
"""Tippt im Boot-Test das Festplatten-Passwort (D-222) in eine QEMU-VM, wie auf einer deutschen Tastatur.

image/tippen.py MONITOR-SOCKET PASSWORT [BILD.png]    BILD: vorher ein Foto des Bildschirms
Eine falsche Belegung beim Start fällt so auf: Die VM bekommt Tasten, keine Zeichen.
"""
import socket
import sys
import time

# QEMU nennt Tasten nach der amerikanischen Belegung, hier steht, wo die Zeichen auf der deutschen liegen
TASTEN = {"y": "z", "z": "y", " ": "spc", "-": "slash", "?": "shift-minus", ".": "dot", ",": "comma", "!": "shift-1"}


def taste(c):
    if c.lower() in "abcdefghijklmnopqrstuvwxyz":
        t = TASTEN.get(c.lower(), c.lower())
        return t if c.islower() else "shift-" + t
    return c if c.isdigit() else TASTEN[c]


def main():
    pfad, passwort, *bild = sys.argv[1:]
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(5)
    s.connect(pfad)
    befehle = [f"screendump {b} -f png" for b in bild] + [f"sendkey {taste(c)}" for c in passwort] + ["sendkey ret"]
    for b in befehle:
        s.sendall((b + "\n").encode())
        time.sleep(0.15)
    time.sleep(0.5)


main()
