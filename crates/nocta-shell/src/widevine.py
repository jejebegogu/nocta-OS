"""Widevine für Umbra holen (D-199), aufgerufen von widevine.rs: PROFIL install|update

Googles Kopierschutz darf Nocta nicht mitliefern. Geladen wird er deshalb direkt bei Google, und zwar die Fassung, die
Mozilla für Firefox geprüft hat: Die Liste nennt Adresse, Größe und SHA-512. Gibt {"version": …} aus.
"""
import hashlib
import io
import json
import os
import shutil
import sys
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

LIST = "https://raw.githubusercontent.com/mozilla-firefox/firefox/refs/heads/main/toolkit/content/gmp-sources/widevinecdm.json"
LIMIT = 100 << 20
LIBRARY = "_platform_specific/linux_x64/libwidevinecdm.so"


def load(url, limit):
    # GitHub und Google antworten gelegentlich mit „überlastet“, einen Moment später geht es
    for pause in (2, 6, 0):
        try:
            with urllib.request.urlopen(url, timeout=60) as r:
                data = r.read(limit + 1)
            break
        except OSError as e:
            if not pause or getattr(e, "code", 500) < 500:
                raise
            time.sleep(pause)
    if len(data) > limit:
        raise ValueError("Datei ist zu groß")
    return data


def main(profile, action):
    root = Path(profile) / "WidevineCdm"
    hint = root / "latest-component-updated-widevine-cdm"
    current = Path(json.loads(hint.read_text())["Path"]) if hint.exists() else None
    if action == "update" and current is None:
        return None
    source = json.loads(load(os.environ.get("NOCTA_WIDEVINE_LIST", LIST), 1 << 20))
    entry = source["vendors"]["gmp-widevinecdm"]["platforms"]["Linux_x86_64-gcc3"]
    if source["hashFunction"] != "sha512":
        raise ValueError("unbekannte Prüfsumme")
    if current and (current / LIBRARY).exists() and (current / "sha512").read_text() == entry["hashValue"]:
        return current.name
    error = None
    for url in [entry["fileUrl"], *entry.get("mirrorUrls", [])]:
        try:
            data = load(url, LIMIT)
            break
        except OSError as e:
            error = e
    else:
        raise error
    if hashlib.sha512(data).hexdigest() != entry["hashValue"]:
        raise ValueError("Prüfsumme stimmt nicht")
    # Ein CRX ist ein ZIP mit Vorspann, den zipfile überspringt
    archive = zipfile.ZipFile(io.BytesIO(data))
    version = json.loads(archive.read("manifest.json"))["version"]
    if not version.replace(".", "").isdigit():
        raise ValueError("unbekannte Fassung")
    root.mkdir(parents=True, exist_ok=True)
    fresh = Path(tempfile.mkdtemp(prefix="neu-", dir=root))
    try:
        for name in ("manifest.json", LIBRARY, LIBRARY + ".sig", "LICENSE", "LICENSE.txt"):
            if name in archive.namelist():
                (fresh / name).parent.mkdir(parents=True, exist_ok=True)
                (fresh / name).write_bytes(archive.read(name))
        (fresh / LIBRARY).chmod(0o755)
        (fresh / "sha512").write_text(entry["hashValue"])
        target = root / version
        if target.exists():
            shutil.rmtree(target)
        fresh.rename(target)
    finally:
        shutil.rmtree(fresh, ignore_errors=True)
    temp = hint.with_suffix(".neu")
    temp.write_text(json.dumps({"Path": str(target)}))
    temp.replace(hint)
    # Die vorige Fassung kann ein offenes Umbra noch geladen haben, alles davor ist überflüssig
    for old in root.iterdir():
        if old.is_dir() and old not in (target, current):
            shutil.rmtree(old, ignore_errors=True)
    return version


try:
    print(json.dumps({"version": main(*sys.argv[1:])}))
except (OSError, ValueError, KeyError, zipfile.BadZipFile) as e:
    sys.exit(str(e))
