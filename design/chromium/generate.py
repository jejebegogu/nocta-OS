#!/usr/bin/env python3
"""Baut Thema und Startseite von Umbra (D-145) als Chromium-Erweiterungen.

    python3 design/chromium/generate.py [ZIEL]     (Vorgabe: system/overlay)

Ergebnis: ZIEL/usr/share/nocta/chromium/*.crx und die Liste LIST, über die Chromium beide selbst
einrichtet. Nicht unter /usr/share/chromium/extensions: Dort erwartet Debians Startskript entpackte
Ordner und Chromium bleibt mit einer Fehlermeldung stehen. Die Farben kommen
aus design/tokens.toml, Landschaft und Mond aus mountains.py und logo.py. Nach einer Änderung die
Version erhöhen (VERSION, start/manifest.json), sonst holt Chromium die neue Fassung nicht.

Die *-id.pem legen nur die Kennungen fest. Sie müssen gleich bleiben, sonst hält Chromium eine neue
Fassung für etwas anderes und überschreibt die Wahl des Nutzers. Geheim sind sie nicht: Chromium
nimmt die Dateien nur aus dem Systemordner an, und dort schreibt nur root.

Braucht Pillow, numpy und openssl.
"""
import hashlib
import io
import json
import subprocess
import sys
import tomllib
import zipfile
from pathlib import Path

from PIL import Image, ImageDraw

import logo
import mountains

VERSION = "1.0"
HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
LIST = "usr/lib/chromium/extensions/external_extensions.json"
COLOR = tomllib.loads((ROOT / "design/tokens.toml").read_text())["color"]


def rgba(name):
    h = COLOR[name].lstrip("#")
    return [int(h[i : i + 2], 16) for i in range(0, 6, 2)], (int(h[6:8], 16) / 255 if len(h) == 8 else 1.0)


def over(name, base):
    """Durchsichtige Farbe auf deckendem Grund, denn Chromium kennt hier kein Glas."""
    c, a = rgba(name)
    return [round(x * a + y * (1 - a)) for x, y in zip(c, base)]


def theme():
    ground = rgba("background")[0]
    bar = over("surface-raised", ground)
    text, soft, dim = (rgba(n)[0] for n in ("text-primary", "text-secondary", "text-tertiary"))
    return {
        "manifest_version": 3,
        "name": "Nocta",
        "version": VERSION,
        "description": "Farben von Nocta OS",
        "theme": {
            "colors": {
                # Unscharf dieselbe Farbe: An ihr erkennt der Compositor, was Glas werden soll
                "frame": ground,
                "frame_inactive": ground,
                "background_tab": ground,
                "background_tab_inactive": ground,
                "toolbar": bar,
                "tab_text": text,
                "tab_background_text": soft,
                "tab_background_text_inactive": dim,
                "bookmark_text": text,
                "toolbar_text": text,
                "toolbar_button_icon": soft,
                "omnibox_background": rgba("surface-sunken")[0],
                "omnibox_text": text,
                "ntp_background": ground,
                "ntp_text": text,
                "ntp_link": rgba("accent")[0],
                "ntp_header": bar,
            },
            "properties": {"ntp_logo_alternate": 1},
        },
    }


def openssl(*args, data=None):
    return subprocess.run(["openssl", *args], input=data, check=True, capture_output=True).stdout


def field(number, data):
    """Protobuf-Feld mit Länge (Drahttyp 2)."""

    def varint(n):
        out = b""
        while n > 127:
            out += bytes([n & 127 | 128])
            n >>= 7
        return out + bytes([n])

    return varint(number << 3 | 2) + varint(len(data)) + data


def start_page():
    """Startseite: die Dateien aus start/, dazu Landschaft und Mond."""
    start = HERE / "start"
    files = {p.relative_to(start).as_posix(): p.read_bytes() for p in sorted(start.rglob("*")) if p.is_file()}
    coral, lagoon = (rgba(n)[0] for n in ("glow-coral", "glow-lagoon"))
    out = io.BytesIO()
    mountains.paint(coral, lagoon).save(out, "JPEG", quality=88, optimize=True, progressive=True)
    files["berge.jpg"] = out.getvalue()
    moon = logo.draw(tile=False).convert("RGBa")
    for name, size in (("mond", 512), ("mond16", 16), ("mond32", 32), ("mond128", 128)):
        out = io.BytesIO()
        moon.resize((size, size), Image.LANCZOS).convert("RGBA").save(out, "PNG", optimize=True)
        files[f"{name}.png"] = out.getvalue()
    big = pip_icon()
    for size in (16, 32):
        out = io.BytesIO()
        big.resize((size, size), Image.LANCZOS).save(out, "PNG", optimize=True)
        files[f"pip{size}.png"] = out.getvalue()
    return files


def pip_icon():
    """Knopf „Video als Bild-in-Bild“: Bildschirm mit kleinem Bild unten rechts, im 16er-Raster."""
    ink, k = rgba("text-secondary")[0], 32
    img = Image.new("RGBA", (16 * k, 16 * k), (*ink, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle((k, 2 * k, 15 * k, 14 * k), 2.5 * k, outline=(*ink, 255), width=int(1.5 * k))
    d.rounded_rectangle((8 * k, 8 * k, 13 * k, 12 * k), k, fill=(*ink, 255))
    return img


def pack(dest, key, crx, version, files):
    """CRX3 bauen: Kopf mit Schlüssel und Signatur, dahinter das ZIP. Gibt den Eintrag für LIST zurück."""
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in files.items():
            z.writestr(zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0)), data, zipfile.ZIP_DEFLATED)
    archive = buf.getvalue()
    public = openssl("rsa", "-in", str(key), "-pubout", "-outform", "DER")
    raw_id = hashlib.sha256(public).digest()[:16]
    ident = "".join(chr(ord("a") + int(c, 16)) for c in raw_id.hex())
    signed = field(1, raw_id)
    message = b"CRX3 SignedData\0" + len(signed).to_bytes(4, "little") + signed + archive
    signature = openssl("dgst", "-sha256", "-sign", str(key), data=message)
    header = field(2, field(1, public) + field(2, signature)) + field(10000, signed)

    path = f"/usr/share/nocta/chromium/{crx}"
    target = dest / path.lstrip("/")
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(b"Cr24" + (3).to_bytes(4, "little") + len(header).to_bytes(4, "little") + header + archive)
    print(f"{crx} {ident}: {target.stat().st_size // 1024} KB")
    return {ident: {"external_crx": path, "external_version": version}}


def main():
    dest = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "system/overlay"
    m = theme()
    entries = pack(dest, HERE / "theme-id.pem", "nocta-theme.crx", m["version"], {"manifest.json": json.dumps(m, ensure_ascii=False, indent=1).encode()})
    files = start_page()
    entries |= pack(dest, HERE / "start-id.pem", "umbra-start.crx", json.loads(files["manifest.json"])["version"], files)
    target = dest / LIST
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(entries, indent=2) + "\n")


if __name__ == "__main__":
    main()
