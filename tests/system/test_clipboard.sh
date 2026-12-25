#!/bin/bash
# Zwischenablage-Verlauf (D-136) gegen den headless-Compositor: echtes wl-clipboard, echtes Super+V.
# Ein Bild über 5 MB muss Byte für Byte zurückkommen, Dateien als text/uri-list.
#   tests/system/test_clipboard.sh [VERZEICHNIS_MIT_PROGRAMMEN]
# Braucht: wl-clipboard python3
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="$(cd "${1:-$ROOT/target/debug}" && pwd)"
T="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; rm -rf "$T"' EXIT
mkdir -m 700 "$T/run"
export PATH="$BIN:$PATH" HOME="$T" XDG_RUNTIME_DIR="$T/run" WAYLAND_DISPLAY=wl NOCTA_IPC="$T/run/ipc.sock" NOCTA_XWAYLAND=0
unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_STATE_HOME XDG_DATA_HOME DISPLAY
V="$T/.cache/nocta/clipboard"
fail() { echo "FEHLER: $*" >&2; ls -la "$V" >&2 || true; tail -n 20 "$T"/*.log >&2; exit 1; }
wait_for() { local what="$1"; shift; for _ in $(seq 100); do "$@" && return 0; sleep .1; done; fail "$what"; }
ipc() { nocta-compositor ipc "$NOCTA_IPC" "$1"; }
key() { ipc "{\"cmd\":\"key\",\"code\":$1${2:+,\"state\":\"$2\"}}" >/dev/null; }
newest() { ls "$V" 2>/dev/null | grep -E "\.$1\$" | tail -1 | grep -q .; }
open() { ipc '{"cmd":"layers"}' | grep -q nocta-launcher; }
closed() { ! open; }
super_v() { key 125 press; key 47; key 125 release; wait_for "Liste geht auf" open; sleep .7; }

nocta-compositor --backend headless --size 1280x900 --socket wl --ipc "$NOCTA_IPC" >"$T/compositor.log" 2>&1 &
wait_for "Compositor" test -S "$NOCTA_IPC"
nocta-ctl clipboard watch 2>"$T/watch.log" &
wait_for "Sammeln" test -e "$V/.lock"
sleep .5

# Rauschen lässt sich nicht packen: gut 5,7 MB
python3 - "$T/gross.png" <<'P'
import os, struct, sys, zlib
w, h = 1600, 1200
raw = b"".join(b"\0" + os.urandom(w * 3) for _ in range(h))
part = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
png = b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(raw, 1)) + part(b"IEND", b"")
open(sys.argv[1], "wb").write(png)
P
[ "$(stat -c %s "$T/gross.png")" -gt 5000000 ] || fail "Testbild zu klein"
wl-copy --type image/png <"$T/gross.png"
wait_for "Bild im Verlauf" newest png
printf 'file://%s\r\n' "$T/gross.png" | wl-copy --type text/uri-list
wait_for "Datei im Verlauf" newest uris
wl-copy "nur Text"
wait_for "Text im Verlauf" newest txt

super_v
key 108; key 108; key 28   # zweimal runter, Enter: das Bild
wait_for "Liste geht zu" closed
wl-paste --list-types | grep -qx image/png || fail "Bild kommt nicht als image/png zurück"
wl-paste --type image/png | cmp - "$T/gross.png" || fail "Bild ist nicht vollständig"
# Das Bild rückt nach vorn und steht nur einmal da
front() { [[ "$(ls "$V" | grep -vE 'preview$' | tail -1)" == *.png ]]; }
wait_for "Bild steht vorn" front
[ "$(ls "$V" | grep -c '\.png$')" = 1 ] || fail "Bild doppelt"

super_v
key 108; key 108; key 28   # jetzt Bild, Text, Datei
wait_for "Liste geht zu" closed
[ "$(wl-paste --type text/uri-list | tr -d '\r\n')" = "file://$T/gross.png" ] || fail "Datei kommt nicht als uri-list zurück"
echo "Zwischenablage-Verlauf: ok"
