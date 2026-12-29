#!/usr/bin/env python3
"""Dateien ziehen, ablegen, kopieren und einfügen (D-138): der echte Dateimanager gegen GTK-Programme,
nativ und über Xwayland, im headless-Compositor. Dazu mehrere Dateien auswählen (D-168) und Ordner anheften (D-164). Zeiger und Tasten kommen über IPC wie von echten Geräten.

  tests/system/test_dnd.py [--bin target/debug] [--files build/files/nocta-files] [--shots DIR] [NAME …]

Braucht: python3-gi gir1.2-gtk-3.0 xwayland qt6-wayland und die QML-Module aus der CI."""
import argparse
import hashlib
import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import zipfile
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import unquote

ROOT = pathlib.Path(__file__).resolve().parents[2]
ap = argparse.ArgumentParser()
ap.add_argument("--bin", default=ROOT / "target/debug", type=pathlib.Path)
ap.add_argument("--files", default=ROOT / "build/files/nocta-files", type=pathlib.Path)
ap.add_argument("--shots", type=pathlib.Path)
ap.add_argument("only", nargs="*")
opts = ap.parse_args()

# gi gibt es nur für das Python der Distribution
PYTHON = next((p for p in ["/usr/bin/python3", *map(str, sorted(pathlib.Path("/usr/bin").glob("python3.??")))]
               if subprocess.run([p, "-c", "import gi"], capture_output=True).returncode == 0), None)
if not PYTHON:
    sys.exit("python3-gi fehlt")
KEY = {"esc": 1, "w": 17, "e": 18, "i": 23, "enter": 28, "right": 106, "down": 108, "f2": 60, "del": 111, "a": 30, "ctrl": 29, "shift": 42, "x": 45, "c": 46, "v": 47, "t": 20, "tab": 15}


class App:
    """Programm, dessen JSON-Zeilen mitgelesen werden"""

    def __init__(self, args, env):
        self.p = subprocess.Popen(args, env=env, stdout=subprocess.PIPE, text=True)
        self.events = []
        self.over = False  # schwebt gerade etwas über dem Fenster?
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.p.stdout:
            if line.startswith("{"):
                e = json.loads(line)
                if e["event"] in ("over", "out"):
                    self.over = e["event"] == "over"
                else:
                    self.events.append(e)

    def wait(self, event, timeout=10):
        end = time.time() + timeout
        while time.time() < end:
            for e in self.events:
                if e["event"] == event:
                    self.events.remove(e)
                    return e
            time.sleep(0.02)
        raise AssertionError(f"kein „{event}“ (gesehen: {self.events})")


class Session:
    def __init__(self, size="1920x1080"):
        self.size = size

    def __enter__(self):
        self.t = pathlib.Path(tempfile.mkdtemp(prefix="nocta-dnd-"))
        self.home = self.t / "home"
        (self.home / "Ziel").mkdir(parents=True)
        (self.home / "a ä.txt").write_text("A")
        (self.home / "b.txt").write_text("B")
        (self.t / "run").mkdir(mode=0o700)
        self.env = os.environ | {
            "XDG_RUNTIME_DIR": str(self.t / "run"), "HOME": str(self.home), "XDG_CONFIG_HOME": str(self.t / "conf"),
            "XDG_DATA_HOME": str(self.t / "data"), "LC_ALL": "C.UTF-8", "NOCTA_XWAYLAND": "1", "NOCTA_HEADLESS_CURSOR": "1",
            "QT_QUICK_BACKEND": "software", "QT_QPA_PLATFORM": "wayland", "DBUS_SESSION_BUS_ADDRESS": "disabled:", "NO_AT_BRIDGE": "1",
        }
        self.procs = []
        self.ipc_path = str(self.t / "ipc")
        self.comp = subprocess.Popen(
            [opts.bin / "nocta-compositor", "--backend", "headless", "--size", self.size, "--socket", "wl", "--ipc", self.ipc_path],
            env=self.env | {"RUST_LOG": os.environ.get("RUST_LOG", "warn")}, stdout=subprocess.DEVNULL)
        self.env["WAYLAND_DISPLAY"] = "wl"
        try:
            v = self.until(lambda: self.ipc(cmd="version"), lambda v: v.get("xwm"), "Xwayland")
        except AssertionError:
            self.__exit__()
            raise
        self.env["DISPLAY"] = f":{v['xdisplay']}"
        return self

    def __exit__(self, *_):
        for p in [*self.procs, self.comp]:
            p.kill()
            p.wait()
        shutil.rmtree(self.t, ignore_errors=True)

    def ipc(self, **req):
        with socket.socket(socket.AF_UNIX) as s:
            try:
                s.connect(self.ipc_path)
            except OSError:
                return {}
            s.sendall((json.dumps(req) + "\n").encode())
            return json.loads(s.makefile().readline())

    def until(self, get, ok, what, timeout=15):
        end = time.time() + timeout
        while time.time() < end:
            v = get()
            if ok(v):
                return v
            time.sleep(0.03)
        raise AssertionError(f"{what}: nicht erreicht, zuletzt {v}")

    def window(self, title):
        find = lambda: next((w for w in self.ipc(cmd="windows")["windows"] if title in w["title"]), None)
        return self.until(find, bool, f"Fenster {title}")

    def move(self, x, y, **kw):
        self.ipc(cmd="pointer", x=x, y=y, **kw)

    def key(self, name, state=None):
        self.ipc(cmd="key", code=KEY[name], **({"state": state} if state else {}))

    def combo(self, *names):
        for n in names[:-1]:
            self.key(n, "press")
        self.key(names[-1])
        for n in reversed(names[:-1]):
            self.key(n, "release")

    def grab(self, frm, to):
        """Ziehen wie von Hand: drücken, in Schritten hin, kurz stehen bleiben"""
        self.move(*frm)
        time.sleep(0.15)
        self.move(*frm, button="press")
        time.sleep(0.1)
        for i in range(1, 21):
            self.move(frm[0] + (to[0] - frm[0]) * i / 20, frm[1] + (to[1] - frm[1]) * i / 20)
            time.sleep(0.03)
        time.sleep(0.25)
        self.move(to[0] + 1, to[1])
        time.sleep(0.25)

    def drag(self, frm, to, shot=None):
        """to: Stelle oder Programm. Auf ausgelasteten Rechnern braucht ein Programm länger als die Pausen in
        grab(), bis es das Ziehen bemerkt; losgelassen wird deshalb erst, wenn es sich meldet"""
        app, to = (to, to.mid) if isinstance(to, App) else (None, to)
        self.grab(frm, to)
        if app:
            self.until(lambda: app.over, bool, "Ziehen kommt beim Programm an")
            time.sleep(0.25)  # seine Zusage muss noch zurück
        if shot:
            self.shot(shot)
        self.move(to[0] + 1, to[1], button="release")

    def shot(self, name):
        if opts.shots:
            opts.shots.mkdir(parents=True, exist_ok=True)
            self.ipc(cmd="screenshot", path=str(opts.shots.resolve() / f"{name}.png"))

    def pixel(self, *at):
        """Farben an den Punkten `at` auf dem Bildschirm"""
        png = self.t / "punkt.png"
        self.ipc(cmd="screenshot", path=str(png))
        code = ("import gi, sys, json; gi.require_version('GdkPixbuf', '2.0'); from gi.repository import GdkPixbuf; "
                "p = GdkPixbuf.Pixbuf.new_from_file(sys.argv[1]); d, r, n = p.get_pixels(), p.get_rowstride(), p.get_n_channels(); "
                "print(json.dumps([list(d[y * r + x * n:][:3]) for x, y in json.loads(sys.argv[2])]))")
        return json.loads(subprocess.run([PYTHON, "-c", code, png, json.dumps(at)], capture_output=True, check=True, text=True).stdout)

    def place(self, title, x, y):
        """Fenster an der Titelleiste an eine Stelle ziehen"""
        w = self.window(title)
        time.sleep(0.4)
        w = self.window(title)
        gx, gy = w["x"] + w["width"] // 2, w["y"] - 15
        self.move(gx, gy, button="press")
        self.move(gx + 20, gy + 20)
        self.move(gx + x - w["x"], gy + y - w["y"])
        self.move(gx + x - w["x"], gy + y - w["y"], button="release")
        return self.until(lambda: self.window(title), lambda w: abs(w["x"] - x) < 3 and abs(w["y"] - y) < 3, f"{title} verschoben")

    def by_name(self, folder):
        """Sortierung vorgeben: Ab Werk steht das Neueste oben, die Tests brauchen feste Plätze"""
        store = self.t / "conf/nocta/files-sort"
        store.parent.mkdir(parents=True, exist_ok=True)
        known = json.loads(store.read_text()) if store.exists() else {}
        store.write_text(json.dumps(known | {str(folder): "name asc"}))

    def files(self, folder=None, x=40, y=120, title="Persönlicher Ordner", by_name=True):
        if by_name:
            self.by_name(folder or self.home)
        self.procs.append(subprocess.Popen([opts.files, folder or self.home], env=self.env))
        w = self.place(title, x, y)
        time.sleep(0.5)
        # Kachel i in der ersten Reihe (Ordner zuerst, dann nach Namen)
        w["tile"] = lambda i: (w["x"] + 212 + 8 + 112 * i + 56, w["y"] + 52 + 8 + 40)
        w["empty"] = (w["x"] + 600, w["y"] + 450)
        return w

    def gtk(self, title, backend, *offer, x=1200, y=300):
        app = App([PYTHON, ROOT / "tests/system/dnd_app.py", title, *offer], self.env | {"GDK_BACKEND": backend})
        self.procs.append(app.p)
        kind = app.wait("ready")["backend"]
        assert ("X11" if backend == "x11" else "Wayland") in kind, kind
        w = self.place(title, x, y)
        app.mid = (w["x"] + 150, w["y"] + 120)
        return app


tests = {}


def test(f):
    tests[f.__name__] = f
    return f


def names(d):
    return sorted(p.name for p in d.iterdir() if not p.name.startswith("."))


@test
def datei_in_ordner(s):
    w = s.files()
    s.drag(w["tile"](1), w["tile"](0))
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["a ä.txt"], "Datei im Ordner")
    assert names(s.home) == ["Ziel", "b.txt"]
    # Mit Strg kopieren
    time.sleep(0.6)
    s.grab(w["tile"](1), w["empty"])
    s.key("ctrl", "press")
    s.move(*w["tile"](0))
    time.sleep(0.2)
    s.move(*w["tile"](0), button="release")
    s.key("ctrl", "release")
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["a ä.txt", "b.txt"], "Kopie im Ordner")
    assert names(s.home) == ["Ziel", "b.txt"]


@test
def ordner_oeffnet_sich_beim_halten(s):
    w = s.files()
    s.grab(w["tile"](1), w["tile"](0))
    s.window("Ziel –")
    s.move(*w["empty"])
    time.sleep(0.3)
    s.move(*w["empty"], button="release")
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["a ä.txt"], "Datei im geöffneten Ordner")


@test
def escape_bricht_ab(s):
    w = s.files()
    s.grab(w["tile"](1), w["tile"](0))
    s.key("esc")
    time.sleep(0.2)
    s.move(*w["tile"](0), button="release")
    time.sleep(0.5)
    assert names(s.home / "Ziel") == [] and names(s.home) == ["Ziel", "a ä.txt", "b.txt"]
    # Danach geht es wieder
    s.drag(w["tile"](1), w["tile"](0))
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["a ä.txt"], "zweiter Versuch")


@test
def zwischen_zwei_fenstern(s):
    w = s.files()
    z = s.files(s.home / "Ziel", x=900, y=380, title="Ziel –")
    s.drag(w["tile"](2), z["empty"], "zwei-fenster")
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["b.txt"], "Datei im anderen Fenster")


@test
def datei_in_wayland_app(s):
    w, app = s.files(), s.gtk("Empfang", "wayland")
    s.drag(w["tile"](1), app, "wayland-app")
    assert app.wait("drop")["uris"] == [(s.home / "a ä.txt").as_uri()]
    assert "a ä.txt" in names(s.home)


@test
def datei_in_x11_app(s):
    w, app = s.files(), s.gtk("Empfang", "x11")
    s.drag(w["tile"](1), app, "x11-app")
    assert app.wait("drop")["uris"] == [(s.home / "a ä.txt").as_uri()]
    # Ein zweites Mal, und einmal nur hindurch (nichts kommt an)
    s.drag(w["tile"](2), app)
    assert app.wait("drop")["uris"] == [(s.home / "b.txt").as_uri()]
    s.grab(w["tile"](2), app.mid)
    s.move(1700, 900)
    time.sleep(0.2)
    s.move(1700, 900, button="release")
    time.sleep(0.4)
    assert not app.events, app.events


def drop_into_files(s, backend):
    src = s.t / "fremd.txt"
    src.write_text("F")
    w, app = s.files(s.home / "Ziel", title="Ziel –"), s.gtk("Quelle", backend, src.as_uri())
    s.drag(app.mid, w["empty"], f"aus-{backend}")
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["fremd.txt"], "Datei aus der App")
    assert app.wait("end")
    assert not [e for e in app.events if e["event"] == "failed"], app.events
    # Neben dem Fenster loslassen: gescheitert, und das Programm erfährt es
    s.drag(app.mid, (1700, 900))
    app.wait("failed")
    app.wait("end")


@test
def aus_wayland_app(s):
    drop_into_files(s, "wayland")


@test
def aus_x11_app(s):
    drop_into_files(s, "x11")


def big(s, source, target):
    a, b = s.gtk("Quelle", source, "--gross", x=200), s.gtk("Empfang", target)
    s.drag(a.mid, b)
    got = b.wait("drop", 20)
    data = bytes(range(256)) * 8192
    assert (got["size"], got["sha"]) == (len(data), hashlib.sha256(data).hexdigest()), got


@test
def gross_wayland_x11(s):
    big(s, "wayland", "x11")


@test
def gross_x11_wayland(s):
    big(s, "x11", "wayland")


@test
def gross_x11_x11(s):
    big(s, "x11", "x11")


@test
def kopieren_im_selben_fenster(s):
    w = s.files()
    s.move(*w["tile"](1), button="press")
    s.move(*w["tile"](1), button="release")
    s.combo("ctrl", "c")
    time.sleep(0.2)
    s.move(*w["tile"](0), button="press")
    s.move(*w["tile"](0), button="release")
    s.move(*w["tile"](0), button="press")
    s.move(*w["tile"](0), button="release")
    s.window("Ziel –")
    time.sleep(0.3)
    s.combo("ctrl", "v")
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["a ä.txt"], "eingefügt", 4)
    assert "a ä.txt" in names(s.home)


@test
def kopieren_und_einfuegen(s):
    apps = [s.gtk("Nativ", "wayland"), s.gtk("Alt", "x11", y=650)]
    w = s.files()
    for app in apps:
        app.events.clear()
        s.move(*w["tile"](1), button="press")
        s.move(*w["tile"](1), button="release")
        s.combo("ctrl", "c")
        time.sleep(0.3)
        s.move(*app.mid, button="press")
        s.move(*app.mid, button="release")
        time.sleep(0.3)
        s.combo("ctrl", "v")
        assert app.wait("paste")["uris"] == [(s.home / "a ä.txt").as_uri()]
    # Ausschneiden hier, einfügen in einem zweiten Dateifenster
    s.move(*w["tile"](1), button="press")
    s.move(*w["tile"](1), button="release")
    s.combo("ctrl", "x")
    time.sleep(0.3)
    z = s.files(s.home / "Ziel", x=900, y=400, title="Ziel –")
    s.move(*z["empty"], button="press")
    s.move(*z["empty"], button="release")
    s.combo("ctrl", "v")
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["a ä.txt"], "eingefügt")
    assert names(s.home) == ["Ziel", "b.txt"]


def click(s, at, *mods):
    for m in mods:
        s.key(m, "press")
    s.move(*at)
    s.move(*at, button="press")
    s.move(*at, button="release")
    for m in mods:
        s.key(m, "release")
    time.sleep(0.15)


def many(s):
    """Kacheln: Ziel, a ä, b, c, d, e | f, g (sechs je Reihe)"""
    for n in "cdefg":
        (s.home / f"{n}.txt").write_text(n)
    return s.files()


def moved(s, w, grip, want):
    """Was ausgewählt ist, wandert beim Ziehen gemeinsam in den Ordner"""
    s.drag(w["tile"](grip), w["tile"](0))
    s.until(lambda: names(s.home / "Ziel"), bool, "Dateien im Ordner")
    time.sleep(0.5)
    got = names(s.home / "Ziel")
    assert got == [f"{n}.txt" for n in want], got


@test
def strg_klick(s):
    w = many(s)
    click(s, w["tile"](1))
    for i in (3, 4, 5, 4):  # die 4 dazu und wieder weg
        click(s, w["tile"](i), "ctrl")
        time.sleep(0.4)
    moved(s, w, 3, ["a ä", "c", "e"])


@test
def umschalt_klick(s):
    w = many(s)
    click(s, w["tile"](4))
    click(s, w["tile"](5), "shift")
    click(s, w["tile"](2), "shift")  # der Anfang bleibt bei der ersten
    moved(s, w, 3, ["b", "c", "d"])


@test
def umschalt_pfeil(s):
    w = many(s)
    click(s, w["tile"](2))
    s.combo("shift", "right")
    s.combo("shift", "right")
    time.sleep(0.2)
    moved(s, w, 3, ["b", "c", "d"])


@test
def auswahlrahmen(s):
    w = many(s)
    x, y = w["tile"](3)
    # Von unten rechts im Leeren über beide Reihen: c, d, e; darunter liegt nichts
    s.drag((x + 330, y + 330), (x, y + 20), "auswahlrahmen")
    time.sleep(0.3)
    s.shot("auswahlrahmen-fertig")
    moved(s, w, 4, ["c", "d", "e"])


@test
def auswahlrahmen_mit_strg_und_escape(s):
    w = many(s)
    x, y = w["tile"](1)
    gap = y - 40 + 112 + 1  # Fuge zwischen erster und zweiter Reihe
    click(s, w["tile"](1))
    click(s, w["tile"](4), "ctrl")
    s.key("ctrl", "press")
    s.drag((x - 56, gap - 2), (x + 112, y + 20))  # a aus, b an
    s.key("ctrl", "release")
    # Zweiter Rahmen, mit Escape verworfen: es bleibt bei b und d
    s.grab((x + 300, y + 330), (x + 224, y))
    s.key("esc")
    time.sleep(0.2)
    s.move(x + 224, y, button="release")
    time.sleep(0.2)
    moved(s, w, 2, ["b", "d"])


@test
def auswahlrahmen_laeuft_mit(s):
    for i in range(80):
        (s.home / f"n{i:02}.txt").write_text("n")
    w = s.files()
    x, y = w["tile"](0)
    # Oben links neben der ersten Datei los und unter dem Fensterrand stehen bleiben
    s.grab((x + 56, y - 39), (x + 700, y + 700))
    time.sleep(2.5)
    s.shot("auswahlrahmen-mitgelaufen")
    s.move(x + 700, y + 700, button="release")
    s.combo("ctrl", "x")
    time.sleep(0.3)
    z = s.files(s.home / "Ziel", x=900, y=400, title="Ziel –")
    click(s, z["empty"])
    s.combo("ctrl", "v")
    # Alle Spalten außer der ersten, bis zur letzten Reihe
    every = ["Ziel", "a ä.txt", "b.txt"] + [f"n{i:02}.txt" for i in range(80)]
    want = sorted(n for i, n in enumerate(every) if i % 6)
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == want, "alle Reihen")


def pins(s):
    f = s.t / "conf/gtk-3.0/bookmarks"
    return [unquote(l.removeprefix(s.home.as_uri() + "/")) for l in f.read_text().split()] if f.exists() else []


def side(w, i):
    """Zeile i im Abschnitt „Angeheftet“; nur ~ und / sind im Testkonto Orte"""
    return (w["x"] + 90, w["y"] + 152 + 34 * i)


def with_pins(s, *folders):
    for n in ["Größe 1", "Musik mix", "Schule"]:
        (s.home / n).mkdir()
    if folders:
        (s.t / "conf/gtk-3.0").mkdir(parents=True)
        (s.t / "conf/gtk-3.0/bookmarks").write_text("".join((s.home / n).as_uri() + "\n" for n in folders))
    return s.files()


@test
def ordner_anheften_durch_ziehen(s):
    w = with_pins(s, "Schule")
    # Kacheln: Größe 1, Musik mix, Schule, Ziel, a ä, b. Unten in die leere Seitenleiste
    s.grab(w["tile"](0), (w["x"] + 100, w["y"] + 480))
    s.shot("anheften-ziehen")
    s.move(w["x"] + 100, w["y"] + 480, button="release")
    s.until(lambda: pins(s), lambda p: p == ["Schule", "Größe 1"], "angeheftet")
    assert (s.home / "Größe 1").is_dir()
    # Noch einmal genau auf „Hier anheften“ (unter den zwei vorhandenen)
    time.sleep(0.5)
    s.drag(w["tile"](1), side(w, 2))
    s.until(lambda: pins(s), lambda p: p == ["Schule", "Größe 1", "Musik mix"], "auf die Zeile")
    time.sleep(0.5)
    s.shot("angeheftet")
    # Eine Datei lässt sich nicht anheften, und sie bleibt liegen
    s.drag(w["tile"](4), (w["x"] + 100, w["y"] + 480))
    time.sleep(0.5)
    assert len(pins(s)) == 3 and (s.home / "a ä.txt").exists()
    # Auf einem angehefteten Ordner abgelegt wandert sie hinein
    s.drag(w["tile"](4), side(w, 0))
    s.until(lambda: names(s.home / "Schule"), lambda n: n == ["a ä.txt"], "Datei im angehefteten Ordner")
    # Klick öffnet
    time.sleep(0.5)
    click(s, side(w, 1))
    s.window("Größe 1 –")


@test
def angeheftete_sortieren_und_loesen(s):
    w = with_pins(s, "Größe 1", "Musik mix", "Schule")
    s.grab(side(w, 0), (side(w, 2)[0], side(w, 2)[1] + 4))
    s.shot("anheften-sortieren")
    s.move(*side(w, 2), button="release")
    s.until(lambda: pins(s), lambda p: p == ["Musik mix", "Schule", "Größe 1"], "ans Ende")
    time.sleep(0.5)
    s.drag(side(w, 2), side(w, 1))
    s.until(lambda: pins(s), lambda p: p == ["Musik mix", "Größe 1", "Schule"], "in die Mitte")
    time.sleep(0.5)
    assert s.window("Persönlicher Ordner")  # Ziehen öffnet nichts
    s.drag(side(w, 1), w["empty"], "anheften-herausziehen")
    s.until(lambda: pins(s), lambda p: p == ["Musik mix", "Schule"], "herausgezogen")
    assert (s.home / "Größe 1").is_dir()


@test
def anheften_im_menue(s):
    w = with_pins(s)

    def menu(at, row, shot=None):
        s.move(*at, button="press", which="right")
        s.move(*at, button="release", which="right")
        time.sleep(0.6)
        if shot:
            s.shot(shot)
        click(s, (at[0] + 60, at[1] + 6 + 32 * row + 16))
        time.sleep(0.5)
    menu(w["tile"](0), 2, "anheften-menue")
    assert pins(s) == ["Größe 1"], pins(s)
    menu(w["tile"](0), 2)
    assert pins(s) == [], pins(s)
    menu(w["tile"](1), 2)
    menu(side(w, 0), 2, "loesen-menue")
    assert pins(s) == [], pins(s)


def picker(s, multiple):
    for n in "cdefg":
        (s.home / f"{n}.txt").write_text(n)
    s.by_name(s.home)
    p = subprocess.Popen([opts.files, "--pick", json.dumps({"mode": "open", "multiple": multiple, "title": "Auswahl", "folder": str(s.home)})],
                         env=s.env, stdout=subprocess.PIPE, text=True)
    s.procs.append(p)
    w = s.place("Auswahl", 40, 120)
    time.sleep(0.5)
    tile = lambda i: (w["x"] + 200 + 8 + 104 * i + 52, w["y"] + 52 + 8 + 40)

    def result():
        s.key("enter")
        return [pathlib.Path(f).stem for f in sorted(json.loads(p.communicate(timeout=10)[0])["paths"])]
    return tile, result


@test
def speichern_in_neuen_ordner(s):
    """Neuer Ordner im Speichern-Fenster per Knopf und Rechtsklick: Name eingeben, danach ist er das Ziel"""
    p = subprocess.Popen([opts.files, "--pick", json.dumps({"mode": "save", "title": "Sichern", "folder": str(s.home), "name": "blatt.pdf"})],
                         env=s.env, stdout=subprocess.PIPE, text=True)
    s.procs.append(p)
    w = s.place("Sichern", 40, 120)
    time.sleep(0.5)
    click(s, (w["x"] + w["width"] - 50, w["y"] + 26))
    time.sleep(0.4)
    s.shot("neuer-ordner-karte")
    for k in "ac":
        s.key(k)
    s.key("enter")
    s.until(lambda: (s.home / "ac").is_dir(), bool, "Ordner per Knopf")
    time.sleep(0.5)
    at = (w["x"] + 600, w["y"] + 350)
    s.move(*at, button="press", which="right")
    s.move(*at, button="release", which="right")
    time.sleep(0.4)
    s.shot("neuer-ordner-menue")
    click(s, (at[0] + 60, at[1] + 22))
    time.sleep(0.4)
    s.key("v")
    s.key("enter")
    s.until(lambda: (s.home / "ac/v").is_dir(), bool, "Ordner per Rechtsklick, im eben angelegten")
    time.sleep(0.5)
    s.shot("neuer-ordner-offen")
    s.key("enter")  # der Dateiname hat wieder den Fokus
    got = json.loads(p.communicate(timeout=10)[0])["paths"]
    assert got == [str(s.home / "ac/v/blatt.pdf")], got


@test
def dateiauswahl_strg_und_umschalt(s):
    tile, result = picker(s, True)
    click(s, tile(1))
    click(s, tile(3), "ctrl")
    click(s, tile(5), "ctrl", "shift")
    assert (got := result()) == ["a ä", "c", "d", "e"], got


@test
def dateiauswahl_rahmen(s):
    tile, result = picker(s, True)
    x, y = tile(2)
    s.drag((x + 100, y + 250), (x, y + 20), "auswahlrahmen-dateiauswahl")
    assert (got := result()) == ["b", "c"], got


@test
def dateiauswahl_einzeln(s):
    tile, result = picker(s, False)
    x, y = tile(2)
    click(s, tile(1))
    s.drag((x + 100, y + 250), (x, y + 20))
    click(s, tile(3), "shift")
    assert (got := result()) == ["c"], got


class Desk:
    """Dateien auf dem Desktop (D-169): Raster ab (12, Leiste) in Zellen von 104 × 112"""

    def __init__(self, s, *files, folders=("Ordner",)):
        self.s, self.dir = s, s.home / "Schreibtisch"
        self.dir.mkdir()
        for n in folders:
            (self.dir / n).mkdir(parents=True)
        for n in files:
            (self.dir / n).write_text(n)
        s.procs.append(subprocess.Popen([opts.bin / "nocta-widgets"], env=s.env | {"NOCTA_IPC": s.ipc_path, "NOCTA_LANG": "de"}))
        s.until(self.cells, lambda c: len(c) == len(files) + len(folders), "Symbole")
        s.until(lambda: [l for l in s.ipc(cmd="layers")["layers"] if l["namespace"] == "nocta-desktop"], bool, "Desktop")
        time.sleep(0.6)
        o = s.ipc(cmd="outputs")["outputs"][0]
        self.top = o["usable"]["y"] + 8

    def cells(self):
        p = self.s.t / "conf/nocta/desktop-icons"
        return json.loads(p.read_text())["cells"] if p.exists() else {}

    def pos(self, name):
        c, r = self.cells()[name]
        return 12 + c * 104 + 52, self.top + r * 112 + 40


@test
def sortieren_und_filtern(s):
    """D-201: Neues steht sofort oben, auch mit altem Datum; was der Filter verbirgt, löscht Entf nicht"""
    d = s.home / "Sicht"
    d.mkdir()
    (d / "Ordner").mkdir()
    # Genug für mehrere Bildschirme: Neues muss auch dann ohne Scrollen zu sehen sein
    for i in range(80):
        (d / f"a{i:02}.txt").write_text("x")
    w = s.files(d, title="Sicht", by_name=False)
    store = s.t / "conf/nocta/files-sort"

    def first_is(name):
        click(s, w["tile"](0))
        s.key("del")
        s.until(lambda: (d / name).exists(), lambda there: not there, f"{name} liegt ganz vorn")
        time.sleep(0.4)

    # Kopie mit altem Datum, danach etwas von nebenan Verschobenes: beides landet ganz vorn
    old = s.home / "z-alt.txt"
    old.write_text("alt")
    os.utime(old, (time.time() - 900 * 86400,) * 2)
    shutil.copy2(old, d / "z-kopie.txt")
    time.sleep(1)
    s.shot("kopie_oben")
    first_is("z-kopie.txt")
    old.rename(d / "z-alt.txt")
    time.sleep(1)
    s.shot("verschoben_oben")
    first_is("z-alt.txt")

    # Nach Namen sortieren: gemerkt
    button = (w["x"] + w["width"] - 75, w["y"] + 26)
    click(s, button)
    time.sleep(0.5)
    s.shot("platte")
    left = w["x"] + w["width"] - 46 - 388 + 14  # linke Kante der Platte
    click(s, (left + 312, w["y"] + 52 + 50))
    s.until(lambda: json.loads(store.read_text()).get(str(d)) if store.exists() else None, lambda v: v == "name asc", "Sortierung gemerkt")
    s.key("esc")
    time.sleep(0.3)

    # Alles auswählen, dann „c“ eintippen: Entf trifft nur, was danach angeklickt wurde
    (d / "c.txt").write_text("c")
    time.sleep(0.5)
    before = names(d)
    s.combo("ctrl", "a")
    click(s, (w["x"] + w["width"] - 300, w["y"] + 26))
    s.key("c")
    time.sleep(0.5)
    s.shot("gefiltert")
    s.key("down")
    s.key("del")
    time.sleep(0.5)
    assert names(d) == before, names(d)
    x, y = w["tile"](0)
    click(s, (x, y + 38))
    s.key("del")
    s.until(lambda: names(d), lambda n: n == [f for f in before if f != "c.txt"], "nur die sichtbare Datei im Papierkorb")


@test
def liste_vorschau_und_zip(s):
    """D-225: Vorschaubild, Liste mit Auswahlrahmen neben den Namen, Packen und Entpacken im Rechtsklick-Menü"""
    d = s.home / "Alles"
    d.mkdir()
    for n in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]:
        (d / n).write_text(n)
    code = ("import gi, sys; gi.require_version('GdkPixbuf', '2.0'); from gi.repository import GdkPixbuf as G; "
            "p = G.Pixbuf.new(G.Colorspace.RGB, False, 8, 800, 600); p.fill(0xe01020ff); p.savev(sys.argv[1], 'png', [], [])")
    subprocess.run([PYTHON, "-c", code, str(d / "rot.png")], check=True)
    with zipfile.ZipFile(d / "z.zip", "w") as z:
        z.writestr("eins.txt", "1")
        z.writestr("ordner/zwei.txt", "2")
    w = s.files(d, title="Alles")
    x, y = w["tile"](5)
    red = lambda c: c[0] > 180 and c[1] < 70 and c[2] < 80
    s.until(lambda: s.pixel((x - 30, y))[0], red, "Vorschaubild ist da")

    click(s, (w["x"] + w["width"] - 182, w["y"] + 26))
    store = s.t / "conf/nocta/files-sort"
    s.until(lambda: json.loads(store.read_text()), lambda v: v.get("list-view"), "Liste gemerkt")
    time.sleep(0.4)
    row = lambda i, at=60: (w["x"] + 212 + 8 + at, w["y"] + 52 + 30 + 8 + 34 * i + 17)
    side = 380  # in der Datumsspalte, neben dem Namen
    s.shot("liste")
    # Rahmen über b und c, daneben begonnen; danach ein Klick neben den Namen von d
    s.drag(row(1, side), row(2, side + 80), "liste-rahmen")
    s.key("del")
    s.until(lambda: names(d), lambda n: n == ["a.txt", "d.txt", "e.txt", "rot.png", "z.zip"], "b und c im Papierkorb")
    time.sleep(0.5)
    click(s, row(1, side))
    s.key("del")
    s.until(lambda: names(d), lambda n: n == ["a.txt", "e.txt", "rot.png", "z.zip"], "d im Papierkorb")
    time.sleep(0.5)

    def menu(i, entry):
        at = row(i)
        s.move(*at)
        s.move(*at, button="press", which="right")
        s.move(*at, button="release", which="right")
        time.sleep(0.5)
        s.shot(f"menue-{entry}")
        click(s, (at[0] + 40, at[1] + 6 + 32 * entry + 16))

    menu(3, 2)  # z.zip: Hier entpacken
    s.until(lambda: sorted(str(p.relative_to(d / "z")) for p in (d / "z").rglob("*")), lambda n: n == ["eins.txt", "ordner", "ordner/zwei.txt"], "in den Ordner z entpackt")
    time.sleep(0.6)
    menu(0, 4)  # Ordner z, steht nach Namen vorn: Als ZIP packen
    s.until(lambda: names(d), lambda n: "z 2.zip" in n, "gepackt")
    with zipfile.ZipFile(d / "z 2.zip") as z:
        assert "z/ordner/zwei.txt" in z.namelist() and z.testzip() is None, z.namelist()
    s.shot("gepackt")


@test
def tabs_im_fenster(s):
    """D-226: Mittelklick öffnet im Hintergrund, jeder Tab behält Ordner und Auswahl, Ablegen auf einem Tab, Schließen"""
    for d, n in (("Eins", "a.txt"), ("Eins", "b.txt"), ("Zwei", "c.txt")):
        (s.home / d).mkdir(exist_ok=True)
        (s.home / d / n).write_text(n)
    s.by_name(s.home / "Eins")
    w = s.files()
    now = lambda t: s.until(lambda: [v["title"] for v in s.ipc(cmd="windows")["windows"]], lambda v: any(t in x for x in v), f"Fenster zeigt {t}")
    order = sorted((p.name for p in s.home.iterdir() if not p.name.startswith(".") and p.is_dir()), key=str.lower)
    for d in ("Eins", "Zwei"):
        s.move(*w["tile"](order.index(d)))
        s.move(*w["tile"](order.index(d)), button="press", which="middle")
        s.move(*w["tile"](order.index(d)), button="release", which="middle")
        time.sleep(0.6)
        w["tile"] = lambda i: (w["x"] + 212 + 8 + 112 * i + 56, w["y"] + 92 + 8 + 40)  # die Leiste ist jetzt da
    now("Persönlicher Ordner")
    tab = lambda i: (w["x"] + 212 + 12 + 204 * i + 60, w["y"] + 20)
    click(s, tab(1))
    now("Eins –")
    time.sleep(0.5)
    click(s, w["tile"](1))  # b.txt auswählen …
    s.combo("ctrl", "tab")
    now("Zwei –")
    s.shot("tabs")
    s.combo("ctrl", "shift", "tab")
    now("Eins –")
    time.sleep(0.5)
    s.key("del")  # … und nach dem Hin und Her ist sie es noch
    s.until(lambda: names(s.home / "Eins"), lambda n: n == ["a.txt"], "b.txt im Papierkorb")
    time.sleep(0.5)
    s.drag(w["tile"](0), tab(2), "tabs-ablegen")
    s.until(lambda: names(s.home / "Zwei"), lambda n: n == ["a.txt", "c.txt"], "auf dem Tab abgelegt")
    s.combo("ctrl", "t")
    time.sleep(0.5)
    for _ in range(3):
        s.combo("ctrl", "w")
        time.sleep(0.5)
    assert len(s.ipc(cmd="windows")["windows"]) == 1
    s.shot("tabs-einer")
    s.combo("ctrl", "w")
    s.until(lambda: s.ipc(cmd="windows")["windows"], lambda v: not v, "der letzte Tab schließt das Fenster")


@test
def desktop_auswaehlen_und_verschieben(s):
    d = Desk(s, "a.txt", "b.pdf", "c.png", "d.zip", "e.mp3")
    # Rahmen von rechts unten über a, b, c
    x, y = d.pos("c.png")
    s.drag((x + 400, y + 50), (x, d.pos("a.txt")[1]), "desktop-rahmen")
    time.sleep(0.2)
    s.drag(d.pos("b.pdf"), d.pos("Ordner"), "desktop-ziehen")
    s.until(lambda: names(d.dir / "Ordner"), lambda n: n == ["a.txt", "b.pdf", "c.png"], "drei im Ordner")
    s.until(d.cells, lambda c: sorted(c) == ["Ordner", "d.zip", "e.mp3"], "Plätze aufgeräumt")


def band_shows(s, frm, to):
    """Beim Ziehen im Leeren ist der Rahmen zu sehen, danach wieder weg"""
    mid = ((frm[0] + to[0]) // 2, (frm[1] + to[1]) // 2)
    out = (max(frm[0], to[0]) + 60, mid[1])
    before = s.pixel(mid, out)
    s.grab(frm, to)
    held = s.pixel(mid, out)
    assert max(abs(a - b) for a, b in zip(before[0], held[0])) > 8, f"kein Rahmen: {before} {held}"
    assert before[1] == held[1], f"außerhalb verändert: {before} {held}"
    s.move(*to, button="release")
    s.until(lambda: s.pixel(mid, out), lambda p: p == before, "Rahmen wieder weg")


@test
def desktop_rahmen_ohne_dateien(s):
    """Auch ein leerer Schreibtisch hat den Rahmen, ebenso einer mit ausgeblendeten Dateien"""
    Desk(s, folders=())
    band_shows(s, (1400, 800), (900, 400))
    band_shows(s, (500, 300), (1000, 700))


@test
def desktop_rahmen_auf_allen_bildschirmen(s):
    d = Desk(s, "a.txt", "b.txt")
    outs = s.ipc(cmd="outputs")["outputs"]
    assert len(outs) == 2, outs
    for o in outs:
        band_shows(s, (o["x"] + 900, o["y"] + 600), (o["x"] + 500, o["y"] + 300))
    # Ein Klick im Leeren des zweiten Bildschirms hebt die Auswahl auf dem ersten auf
    click(s, d.pos("a.txt"))
    click(s, (outs[1]["x"] + 600, 500))
    click(s, d.pos("b.txt"), "ctrl")
    time.sleep(0.4)
    s.key("del")
    s.until(lambda: names(d.dir), lambda n: n == ["Ordner", "a.txt"], "nur b im Papierkorb")


desktop_rahmen_auf_allen_bildschirmen.size = "1600x1000,1280x800"


@test
def desktop_strg_umschalt_papierkorb(s):
    d = Desk(s, "a.txt", "b.txt", "c.txt", "d.txt", "e.txt")
    click(s, d.pos("a.txt"))
    click(s, d.pos("c.txt"), "shift")
    click(s, d.pos("b.txt"), "ctrl")
    time.sleep(0.5)
    s.key("del")
    s.until(lambda: names(d.dir), lambda n: n == ["Ordner", "b.txt", "d.txt", "e.txt"], "a und c im Papierkorb")
    assert names(s.t / "data/Trash/files") == ["a.txt", "c.txt"]


@test
def desktop_symbol_umsetzen(s):
    d = Desk(s, "a.txt", "b.txt")
    before = d.cells()
    x, y = d.pos("a.txt")
    s.drag((x, y), (x + 5 * 104, y + 2 * 112))
    s.until(d.cells, lambda c: c["a.txt"] == [before["a.txt"][0] + 5, before["a.txt"][1] + 2], "neuer Platz")
    assert d.cells()["b.txt"] == before["b.txt"] and names(d.dir) == ["Ordner", "a.txt", "b.txt"]


@test
def desktop_umbenennen(s):
    d = Desk(s, "a.txt")
    click(s, d.pos("a.txt"))
    s.key("f2")
    time.sleep(0.4)
    for k in "xcv":
        s.key(k)
    time.sleep(0.2)
    s.shot("desktop-umbenennen")
    s.key("enter")
    s.until(lambda: names(d.dir), lambda n: n == ["Ordner", "xcv.txt"], "neuer Name")


@test
def desktop_menue(s):
    d = Desk(s, "a.txt")
    s.move(*d.pos("a.txt"), button="press", which="right")
    s.move(*d.pos("a.txt"), button="release", which="right")
    time.sleep(0.5)
    s.shot("desktop-menue-datei")
    # Zeilen: Titel, Öffnen, Öffnen mit, Kopieren, Ausschneiden, Umbenennen, dann mit der Tastatur tippen
    x, y = d.pos("a.txt")
    click(s, (x + 60, y + 6 + 39 + 34 * 4 + 17))
    time.sleep(0.4)
    s.key("x")
    s.key("enter")
    s.until(lambda: names(d.dir), lambda n: n == ["Ordner", "x.txt"], "über das Menü umbenannt")
    s.until(d.cells, lambda c: "x.txt" in c, "Platz zieht mit um")
    # Kopieren über das Menü, einfügen in einem Fenster
    app = s.gtk("Nativ", "wayland")
    x, y = d.pos("x.txt")
    s.move(x, y, button="press", which="right")
    s.move(x, y, button="release", which="right")
    time.sleep(0.5)
    click(s, (x + 60, y + 6 + 39 + 34 * 2 + 17))
    time.sleep(0.3)
    click(s, app.mid)
    time.sleep(0.3)
    s.combo("ctrl", "v")
    assert app.wait("paste")["uris"] == [(d.dir / "x.txt").as_uri()]
    # Freier Desktop: neuer Ordner, gleich mit Namensfeld
    at = (700, 700)
    s.move(*at, button="press", which="right")
    s.move(*at, button="release", which="right")
    time.sleep(0.5)
    s.shot("desktop-menue-frei")
    click(s, (at[0] + 60, at[1] + 6 + 39 + 17))
    s.until(lambda: names(d.dir), lambda n: "Neuer Ordner" in n, "neuer Ordner")
    time.sleep(0.4)
    s.key("c")
    s.key("enter")
    s.until(lambda: names(d.dir), lambda n: n == ["Ordner", "c", "x.txt"], "Ordner benannt")


@test
def desktop_und_dateimanager(s):
    d = Desk(s, "a.txt", "b.txt")
    w = s.files(s.home / "Ziel", x=800, y=300, title="Ziel –")
    s.drag(d.pos("a.txt"), w["empty"])
    s.until(lambda: names(s.home / "Ziel"), lambda n: n == ["a.txt"], "vom Desktop ins Fenster")
    s.until(lambda: "a.txt" in d.cells(), lambda v: not v, "Symbol weg")
    time.sleep(0.8)
    # Zurück, an eine bestimmte Stelle
    s.drag(w["tile"](0), (12 + 3 * 104 + 50, d.top + 2 * 112 + 50))
    s.until(d.cells, lambda c: c.get("a.txt") == [3, 2], "Symbol an der Ablagestelle")
    assert names(s.home / "Ziel") == [] and "a.txt" in names(d.dir)


@test
def desktop_kopieren_und_einfuegen(s):
    d = Desk(s, "a.txt", "b.txt")
    app = s.gtk("Nativ", "wayland")
    click(s, d.pos("Ordner"))
    click(s, d.pos("a.txt"))
    s.key("down")
    s.combo("ctrl", "c")
    time.sleep(0.3)
    click(s, app.mid)
    time.sleep(0.3)
    s.combo("ctrl", "v")
    assert app.wait("paste")["uris"] == [(d.dir / "b.txt").as_uri()]
    w = s.files(x=800, y=300)
    click(s, w["tile"](2))
    s.combo("ctrl", "c")
    time.sleep(0.3)
    click(s, (600, 200))
    s.combo("ctrl", "v")
    s.until(lambda: names(d.dir), lambda n: len(n) == 4, "eingefügt")


@test
def desktop_oeffnen(s):
    """Doppelklick nimmt die Standard-App aus „Öffnen mit“ (D-166); ohne Standard-App fragt der Dateimanager"""
    apps, bin_, log = s.t / "data/applications", s.t / "bin", s.t / "log"
    apps.mkdir(parents=True)
    bin_.mkdir()
    (bin_ / "nocta-files").symlink_to(opts.files.resolve())
    (apps / "E.desktop").write_text(f"[Desktop Entry]\nType=Application\nName=E\nExec=sh -c \"echo $1 >> '{log}'\" x %f\nMimeType=text/plain;\n")
    (s.t / "conf").mkdir()
    (s.t / "conf/mimeapps.list").write_text("[Default Applications]\ntext/plain=E.desktop\n")
    s.env |= {"PATH": f"{bin_}:{os.environ['PATH']}"}
    d = Desk(s, "a.txt", "b.unbekannt")
    click(s, d.pos("a.txt"))
    click(s, d.pos("a.txt"))
    s.until(lambda: log.exists() and log.read_text().strip(), lambda v: v == str(d.dir / "a.txt"), "Standard-App")
    (d.dir / "b.unbekannt").write_bytes(bytes(range(256)))
    click(s, d.pos("b.unbekannt"))
    click(s, d.pos("b.unbekannt"))
    s.window("Schreibtisch –")
    time.sleep(0.8)
    s.shot("desktop-oeffnen-fragt")


@test
def desktop_app_legt_ab(s):
    d = Desk(s)
    src = s.t / "fremd.txt"
    src.write_text("F")
    app = s.gtk("Quelle", "wayland", src.as_uri())
    s.drag(app.mid, d.pos("Ordner"))
    s.until(lambda: names(d.dir / "Ordner"), lambda n: n == ["fremd.txt"], "Datei aus der App im Ordner")


@test
def dateiauswahl_zeigt_angeheftete(s):
    (s.home / "Ziel/drin.txt").write_text("d")
    (s.t / "conf/gtk-3.0").mkdir(parents=True)
    (s.t / "conf/gtk-3.0/bookmarks").write_text((s.home / "Ziel").as_uri() + "\n")
    tile, result = picker(s, False)
    x, y = tile(0)
    click(s, (x - 180, y + 20))  # dritte Zeile, unter ~ und /
    time.sleep(0.6)
    s.shot("anheften-dateiauswahl")
    click(s, tile(0))
    assert (got := result()) == ["drin"], got


@test
def oeffnen_mit_und_ausfuehren(s):
    """Rechtsklick auf ein Skript (D-166): Programm wählen, merken, danach per Doppelklick; Ausführen nur auf Klick"""
    apps = s.t / "data/applications"
    apps.mkdir(parents=True)
    log = s.t / "log"
    for i in ("Editor", "Zweiter"):
        mime = "MimeType=text/plain;\n" if i == "Editor" else ""
        (apps / f"{i}.desktop").write_text(f"[Desktop Entry]\nType=Application\nName=AA {i}\nExec=sh -c \"echo {i} $1 >> '{log}'\" x %f\n{mime}")
    (s.t / "conf").mkdir()
    (s.t / "conf/mimeapps.list").write_text("[Default Applications]\ntext/plain=Editor.desktop\n")
    (s.home / "a ä.txt").unlink()
    (s.home / "a.sh").write_text("#!/bin/sh\necho lief > gelaufen\n")
    # Statt des Terminals: Befehl nach -e gleich ausführen
    bin_ = s.t / "bin"
    bin_.mkdir()
    (bin_ / "nocta-terminal").write_text('#!/bin/sh\nshift 3\nexec "$@" </dev/null\n')
    (bin_ / "nocta-terminal").chmod(0o755)
    s.env |= {"PATH": f"{bin_}:{os.environ['PATH']}", "NOCTA_RUN_FILE": str(ROOT / "system/overlay/usr/lib/nocta/run-file")}
    w = s.files()
    x, y = w["tile"](1)
    lines = lambda: log.read_text().split() if log.exists() else []

    def click(at, button="left", n=1):
        for _ in range(n):
            s.move(*at, button="press", which=button)
            s.move(*at, button="release", which=button)
        time.sleep(0.5)

    def menu(entry):
        s.move(x, y)
        time.sleep(0.1)
        click((x, y), "right")
        s.shot("rechtsklick")
        click((x + 40, y + 6 + 32 * entry + 16))

    menu(2)
    time.sleep(0.3)
    s.shot("oeffnen-mit")
    for k in "wei":
        s.key(k)
    time.sleep(0.3)
    s.shot("oeffnen-mit-gesucht")
    # Schalter „Immer damit öffnen“ unten links in der Karte (420 × 480, mittig)
    cx, cy = w["x"] + w["width"] // 2, w["y"] + w["height"] // 2
    click((cx - 210 + 16 + 18, cy + 240 - 16 - 78 + 16))
    s.shot("oeffnen-mit-immer")
    s.key("enter")
    s.until(lines, lambda l: l == ["Zweiter", str(s.home / "a.sh")], "gewähltes Programm")
    s.until(lambda: (s.t / "conf/mimeapps.list").read_text(), lambda t: "application/x-shellscript=Zweiter.desktop" in t, "gemerkt")
    time.sleep(0.4)
    click((x, y), n=2)
    s.until(lines, lambda l: l[2:] == ["Zweiter", str(s.home / "a.sh")], "Doppelklick")
    assert not (s.home / "gelaufen").exists()
    menu(1)
    s.until(lambda: (s.home / "gelaufen").exists(), bool, "Skript gelaufen")


def run(name):
    try:
        with Session(getattr(tests[name], "size", "1920x1080")) as s:
            try:
                tests[name](s)
            except Exception:
                s.shot(f"FEHLER-{name}")
                raise
        print(f"ok      {name}", flush=True)
        return True
    except Exception as e:
        print(f"FEHLER  {name}: {type(e).__name__}: {e}", flush=True)
        return False


pathlib.Path("/tmp/.X11-unix").mkdir(mode=0o1777, exist_ok=True)
with ThreadPoolExecutor(3) as pool:
    ok = list(pool.map(run, opts.only or tests))
sys.exit(0 if all(ok) else 1)
