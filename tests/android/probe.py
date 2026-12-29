#!/usr/bin/env python3
"""Probiert Penumbra im Emulator: probe.py APK BILDORDNER

Der Stift ist ein über uinput angemeldeter Digitizer mit Druck, Schweben und Taste, geht also durch
denselben Weg wie ein S Pen. Geprüft wird an den gespeicherten Seiten und an der Lage des Blatts."""
import json, math, os, re, subprocess, sys, time

APK, OUT = sys.argv[1], sys.argv[2]
PKG = "os.nocta.penumbra"
os.makedirs(OUT, exist_ok=True)
failed = []


def adb(*a, check=True, binary=False):
    r = subprocess.run(["adb", *a], capture_output=True, timeout=120)
    if check and r.returncode:
        raise SystemExit(f"adb {' '.join(a)[:200]}: {r.stderr.decode()}")
    return r.stdout if binary else r.stdout.decode(errors="replace")


def sh(cmd, **k):
    return adb("shell", cmd, **k)


def shot(name):
    data = adb("exec-out", "screencap", "-p", binary=True)
    open(f"{OUT}/{name}.png", "wb").write(data)
    return data


def expect(ok, what):
    print(("ok      " if ok else "FEHLER  ") + what, flush=True)
    if not ok:
        failed.append(what)


class Screen:
    """Rechnet dp in Pixel um. W, H in px, d in dpi."""

    def __init__(self, w, h, d):
        self.w, self.h, self.k = w, h, d / 160
        sh(f"wm size {w}x{h}; wm density {d}")
        time.sleep(4)
        # Der Digitizer deckt den ganzen Bildschirm ab, auch die Ränder neben einer kleineren Ansicht
        pw, ph = map(int, re.search(r"Physical size: (\d+)x(\d+)", sh("wm size")).groups())
        f = min(pw / w, ph / h)
        self.raw = lambda x, y: (int((pw - w * f) / 2 + x * self.k * f), int((ph - h * f) / 2 + y * self.k * f))
        self.pw, self.ph = pw, ph

    # Knopf über seinen Namen für Bedienhilfen antippen, sonst an der Stelle x, y (dp)
    def press(self, name, x, y, wait=2):
        sh("rm -f /data/local/tmp/ui.xml; uiautomator dump /data/local/tmp/ui.xml", check=False)
        ui = sh("cat /data/local/tmp/ui.xml", check=False)
        hits = [m for m in re.findall(r'<node[^>]*?(?:text|content-desc)="' + re.escape(name) + r'"[^>]*?bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', ui)]
        print(f"        {name}: {hits or 'nicht gefunden, tippe blind'}")
        if hits:
            a, b, c, d = map(int, hits[-1])
            x, y = (a + c) / 2 / self.k, (b + d) / 2 / self.k
        self.tap(x, y, wait)

    def tap(self, x, y, wait=1.2):
        sh(f"input tap {int(x * self.k)} {int(y * self.k)}")
        time.sleep(wait)

    def swipe(self, x1, y1, x2, y2, ms=300):
        sh("input swipe " + " ".join(str(int(v * self.k)) for v in (x1, y1, x2, y2)) + f" {ms}")

    # Schritte: ("move"|"hover", x, y, Druck 0…1), ("button", 0|1), ("lift",), ("away",), ("wait", ms)
    def pen(self, steps, then=""):
        ax = lambda c, m: {"code": c, "info": {"value": 0, "minimum": 0, "maximum": m, "fuzz": 0, "flat": 0, "resolution": 0}}
        out = [{"id": 1, "command": "register", "name": "Probe-Stift", "vid": 0x56A, "pid": 0x5E0, "bus": "usb",
                "configuration": [{"type": 100, "data": [1, 3]}, {"type": 101, "data": [320, 330, 331]}, {"type": 103, "data": [0, 1, 24, 25]}, {"type": 110, "data": [1]}],
                "abs_info": [ax(0, self.pw - 1), ax(1, self.ph - 1), ax(24, 4095), ax(25, 100)]},
               {"id": 1, "command": "delay", "duration": 1500}]
        down = False
        inject = lambda *e: out.append({"id": 1, "command": "inject", "events": [*e, 0, 0, 0]})
        for s in steps:
            if s[0] in ("move", "hover"):
                x, y = self.raw(s[1], s[2])
                e = [3, 0, x, 3, 1, y, 1, 320, 1]
                if s[0] == "move":
                    e += [3, 25, 0, 3, 24, int(s[3] * 4095), 1, 330, 1]
                else:
                    e += [3, 25, 20, 3, 24, 0, 1, 330, 0]
                inject(*e)
                out.append({"id": 1, "command": "delay", "duration": 6})
            elif s[0] == "button":
                inject(1, 331, s[1])
            elif s[0] == "lift":
                inject(3, 24, 0, 1, 330, 0, 3, 25, 20)
            elif s[0] == "away":
                inject(1, 330, 0, 1, 320, 0)
            elif s[0] == "wait":
                out.append({"id": 1, "command": "delay", "duration": s[1]})
        out.append({"id": 1, "command": "delay", "duration": 700})
        with open("/tmp/stift.json", "w") as f:
            f.write("\n".join(json.dumps(o) for o in out))
        adb("push", "/tmp/stift.json", "/data/local/tmp/stift.json")
        print(sh("uinput /data/local/tmp/stift.json" + then, check=False).strip()[:400])
        time.sleep(1.2)


def wave(x, y, w, n=60, a=22):
    p = [("hover", x, y - 8, 0)] * 3
    p += [("move", x + w * i / n, y + a * math.sin(i * 0.35), 0.25 + 0.6 * abs(math.sin(i * 0.12))) for i in range(n + 1)]
    return p + [("lift",), ("away",)]


def line(x1, y1, x2, y2, n=30):
    return [("hover", x1, y1, 0)] * 2 + [("move", x1 + (x2 - x1) * i / n, y1 + (y2 - y1) * i / n, 0.5) for i in range(n + 1)] + [("lift",), ("away",)]


ROOT = f"/data/data/{PKG}"


def page_bytes():
    time.sleep(4)  # von selbst gespeichert wird kurz nach dem Schreiben
    r = sh(f"find {ROOT} -path '*nocta-notiz*' -type f -name '*.cbor' -exec stat -c %s {{}} +", check=False)
    return sum(int(x) for x in r.split() if x.isdigit())


def running():
    return bool(sh(f"pidof {PKG}", check=False).strip())


def start():
    sh(f"am force-stop {PKG}; am start -W -n {PKG}/.PenumbraActivity")
    time.sleep(7)


adb("root")
time.sleep(3)
adb("wait-for-device")
sh("settings put system accelerometer_rotation 0; settings put secure immersive_mode_confirmations confirmed; settings put secure stylus_handwriting_enabled 0", check=False)
adb("install", "-r", APK)
adb("logcat", "-c")

try:
    # ---- Tablet quer
    s = Screen(1480, 924, 160)
    start()
    shot("tablet-1-ablage")
    expect(running(), "App läuft")
    print(sh(f"dumpsys activity top | grep -E 'PenumbraActivity|mCurrentConfig' | head -3", check=False))
    s.press("Create notebook", 740, 548)
    shot("tablet-2-neu")
    s.press("Create", 997, 779)
    shot("tablet-3-leer")
    print(sh(f"find {ROOT} -type f | grep -v -e lib -e qmlc | head -40", check=False))
    base = page_bytes()
    s.pen(wave(560, 420, 300))
    a = page_bytes()
    shot("tablet-4-geschrieben")
    expect(a > base, f"Strich gespeichert ({base} → {a} Bytes)")
    # Hand landet gleich nach dem Schreiben
    before = shot("tablet-5a")
    s.pen(line(560, 520, 700, 520), "; input swipe 800 700 800 560 250")
    shot("tablet-5-handballen")
    b = page_bytes()
    expect(b > a, "zweiter Strich gespeichert")
    # Taste gehalten: Radierer bis zum Abheben
    erase = [("hover", 540, 420, 0)] * 3 + [("button", 1), ("wait", 260), ("hover", 541, 420, 0), ("button", 0), ("hover", 542, 420, 0)]
    s.pen(erase + [x for x in line(545, 440, 880, 400)][2:])
    shot("tablet-6-radiert")
    c = page_bytes()
    expect(c != b, f"Radierer hat etwas geändert ({b} → {c} Bytes)")
    # Taste angetippt: Waffenrad
    s.pen([("hover", 740, 480, 0)] * 3 + [("button", 1), ("wait", 60), ("button", 0), ("hover", 741, 480, 0), ("wait", 900)], " & sleep 3.2; screencap -p /data/local/tmp/rad.png; wait")
    adb("pull", "/data/local/tmp/rad.png", f"{OUT}/tablet-7-waffenrad.png")
    sh("input keyevent BACK")
    time.sleep(1)
    s.swipe(740, 700, 740, 400)
    time.sleep(1.5)
    shot("tablet-8-geschoben")
    sh("input keyevent BACK")
    time.sleep(2)
    shot("tablet-9-ablage")
    expect(running(), "App läuft nach Zurück")

    # ---- Handy hochkant
    s = Screen(824, 1784, 320)
    start()
    shot("handy-1-ablage")
    s.tap(110, 230)
    time.sleep(1.5)
    shot("handy-2-notizbuch")
    s.pen(wave(100, 420, 200))
    shot("handy-3-geschrieben")
    s.press("More", 387, 47)
    shot("handy-4-mehr")
finally:
    log = adb("logcat", "-d", check=False)
    open(f"{OUT}/logcat.txt", "w").write(log)
    for l in [l for l in log.splitlines() if PKG in l or "penumbra" in l.lower() or "FATAL" in l or "AndroidRuntime" in l or " Qt" in l][-60:]:
        print(l)
sys.exit(1 if failed else 0)
