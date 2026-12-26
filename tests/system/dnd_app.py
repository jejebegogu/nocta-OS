#!/usr/bin/env python3
"""Testprogramm für test_dnd.py: GTK-3-Fenster, das Dateien (oder viele Bytes) ziehen lässt, annimmt
und einfügt. Schreibt jedes Ergebnis als JSON-Zeile. Läuft je nach GDK_BACKEND nativ oder über X11."""
import hashlib
import json
import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk  # noqa: E402

title, offer = sys.argv[1], sys.argv[2:]
BIG = bytes(range(256)) * 8192  # 2 MiB: über X11 nur stückweise (INCR)


def say(**kw):
    print(json.dumps(kw), flush=True)


win = Gtk.Window(title=title)
win.set_default_size(300, 240)
box = Gtk.EventBox()
box.add(Gtk.Label(label=title))
win.add(box)

uri = [Gtk.TargetEntry.new("text/uri-list", 0, 1)]
big = [Gtk.TargetEntry.new("application/x-nocta-gross", 0, 2)]
if offer:
    kinds = big if offer == ["--gross"] else uri
    box.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, kinds, Gdk.DragAction.COPY | Gdk.DragAction.MOVE)

    def on_get(_w, _ctx, sel, info, _t):
        if info == 2:
            sel.set(sel.get_target(), 8, BIG)
        else:
            sel.set_uris(offer)

    box.connect("drag-data-get", on_get)
    box.connect("drag-end", lambda _w, _ctx: say(event="end"))
    box.connect("drag-failed", lambda _w, _ctx, r: say(event="failed", reason=int(r)) or False)
else:
    box.drag_dest_set(Gtk.DestDefaults.ALL, uri + big, Gdk.DragAction.COPY)

    def on_data(_w, _ctx, _x, _y, sel, info, _t):
        if info == 2:
            data = sel.get_data()
            say(event="drop", size=len(data), sha=hashlib.sha256(data).hexdigest())
        else:
            say(event="drop", uris=sel.get_uris())

    box.connect("drag-data-received", on_data)

    # Einmal melden, sobald etwas über dem Fenster schwebt
    over = False

    def on_motion(*_):
        global over
        if not over:
            over = True
            say(event="over")
        return False

    def on_leave(*_):
        global over
        over = False
        say(event="out")

    box.connect("drag-motion", on_motion)
    box.connect("drag-leave", on_leave)


def on_key(_w, ev):
    if ev.keyval == Gdk.KEY_v and ev.state & Gdk.ModifierType.CONTROL_MASK:
        clip = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
        clip.request_uris(lambda _c, uris: say(event="paste", uris=uris or []))
    return False


win.connect("key-press-event", on_key)
win.connect("destroy", Gtk.main_quit)
win.show_all()
say(event="ready", backend=type(Gdk.Display.get_default()).__name__)
Gtk.main()
