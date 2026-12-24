"""App-Seite von test_screencast.sh: teilt über das Portal und prüft, was ankommt."""
import json
import os
import subprocess
import sys
import time

import dbus
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib
from PIL import Image

BIN, TMP = sys.argv[1:3]
SCREEN, WINDOW = 1, 2
# headless-gles hat nur einen Bildschirm
SIZES = [(1000, 700)] if os.environ["NOCTA_BACKEND"] == "headless-gles" else [(1000, 700), (1720, 720)]
ESC, TAB, ENTER, RIGHT = 1, 15, 28, 106

DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
portal = bus.get_object("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop")
cast = dbus.Interface(portal, "org.freedesktop.portal.ScreenCast")
loop = GLib.MainLoop()
count = 0


def ipc(**req):
    out = subprocess.run([f"{BIN}/nocta-compositor", "ipc", os.environ["NOCTA_IPC"], json.dumps(req)], capture_output=True, text=True)
    return json.loads(out.stdout)


def press(keys):
    """Warten, bis die Auswahl offen ist, dann Tasten drücken"""
    for _ in range(100):
        if any(l["namespace"] == "nocta-share" for l in ipc(cmd="layers")["layers"]):
            break
        time.sleep(0.1)
    else:
        raise SystemExit("FEHLER: keine Auswahl")
    time.sleep(1.5)
    for k in keys:
        ipc(cmd="key", code=k)
        time.sleep(0.2)


def request(method, *args, keys=None, **options):
    global count
    count += 1
    answer = []
    path = f"/org/freedesktop/portal/desktop/request/{bus.get_unique_name()[1:].replace('.', '_')}/t{count}"
    match = bus.add_signal_receiver(
        lambda code, results: (answer.append((int(code), results)), loop.quit()), "Response", "org.freedesktop.portal.Request", path=path
    )
    method(*args, dbus.Dictionary({**options, "handle_token": f"t{count}"}, signature="sv"))
    if keys is not None:
        press(keys)
    timer = GLib.timeout_add_seconds(15, loop.quit)
    if not answer:
        loop.run()
    GLib.source_remove(timer) if answer else None
    match.remove()
    assert answer, f"FEHLER: keine Antwort auf {method}"
    return answer[0]


def share(types, keys, token=None):
    """Freigabe starten: (Antwortcode, Ergebnis, Sitzung)"""
    _, r = request(cast.CreateSession, session_handle_token=f"s{count}")
    session = r["session_handle"]
    extra = {"restore_token": token} if token else {}
    code, _ = request(cast.SelectSources, session, types=dbus.UInt32(types), cursor_mode=dbus.UInt32(2), persist_mode=dbus.UInt32(1), **extra)
    assert code == 0, "FEHLER: SelectSources"
    code, r = request(cast.Start, session, "", keys=keys)
    return code, r, session


def picture(result, session):
    node = int(result["streams"][0][0])
    fd = cast.OpenPipeWireRemote(session, dbus.Dictionary({}, signature="sv")).take()
    out = f"{TMP}/bild.png"
    pipe = ["pipewiresrc", f"fd={fd}", f"path={node}", "num-buffers=3", "!", "videoconvert", "!", "pngenc", "!", "multifilesink", f"location={out}"]
    subprocess.run(["timeout", "15", "gst-launch-1.0", "-q", *pipe], pass_fds=[fd], check=True)
    os.close(fd)
    return Image.open(out).convert("RGB")


def close(session):
    dbus.Interface(bus.get_object("org.freedesktop.portal.Desktop", session), "org.freedesktop.portal.Session").Close()


def check(ok, what):
    print(("ok: " if ok else "FEHLER: ") + what, flush=True)
    if not ok:
        raise SystemExit(1)


props = dbus.Interface(portal, "org.freedesktop.DBus.Properties")
check(props.Get("org.freedesktop.portal.ScreenCast", "AvailableSourceTypes") == SCREEN | WINDOW, "Bildschirme und Fenster werden angeboten")

code, _, _ = share(SCREEN | WINDOW, [ESC])
check(code == 1, "Esc bricht ab")

code, r, s = share(SCREEN, [RIGHT] * len(SIZES) + [ENTER])
check(code == 0 and picture(r, s).size == SIZES[-1], f"Bildschirm {len(SIZES)} kommt in voller Größe an {SIZES[-1]}")
close(s)

order = [w["title"] for w in ipc(cmd="windows")["windows"]]
check(order == ["Rot", "Gruen"], f"rotes Fenster liegt unter dem grünen ({order})")
seen, token = {}, None
for n in (1, 2):
    code, r, s = share(SCREEN | WINDOW, [TAB] + [RIGHT] * n + [ENTER])
    check(code == 0, f"Fenster {n} geteilt")
    im = picture(r, s)
    corners = [im.getpixel((x, y)) == (255, 255, 255) for x, y in ((12, 12), (im.width - 12, 12), (12, im.height - 12))]
    check(corners == [True, False, False], f"Fenster {n} steht richtig herum")
    seen[im.getpixel((im.width // 2, im.height // 2))] = token = str(r["restore_token"])
    close(s)
check(set(seen) == {(255, 0, 0), (0, 255, 0)}, f"jedes Fenster zeigt nur sich, auch verdeckt ({list(seen)})")

# Vorschau und Übertragung in Chromium und Discord sind zwei Sitzungen: Die zweite fragt nicht noch einmal
code, r, s = share(WINDOW, None, token)
im = picture(r, s)
check(code == 0 and seen.get(im.getpixel((im.width // 2, im.height // 2))) == token, "zweite Sitzung übernimmt die Wahl ohne Nachfrage")

closed = []
bus.add_signal_receiver(lambda *a: (closed.append(1), loop.quit()), "Closed", "org.freedesktop.portal.Session", path=s)
ipc(cmd="close_app", app_id="foot")
GLib.timeout_add_seconds(10, loop.quit)
loop.run()
check(bool(closed), "Fenster zu: Freigabe endet und die App erfährt es")
