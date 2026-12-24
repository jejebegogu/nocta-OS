#!/bin/bash
# Bildschirm und Fenster teilen, so wie Discord, OBS und Browser es tun (D-134): echter
# xdg-desktop-portal, nocta-portal mit Auswahl, PipeWire, Empfang mit GStreamer, Pixelprüfung.
# Läuft headless in einer eigenen D-Bus-Sitzung und eigenen Verzeichnissen.
#   tests/system/test_screencast.sh [VERZEICHNIS_MIT_PROGRAMMEN]
#   NOCTA_BACKEND=headless-gles …: derselbe Zeichenweg wie auf echter Grafikkarte (ein Bildschirm)
# Braucht: pipewire wireplumber xdg-desktop-portal foot gstreamer1.0-{tools,pipewire,plugins-good}
#          python3-{dbus,gi,pil} dbus-daemon
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="$(cd "${1:-$ROOT/target/debug}" && pwd)"
T="$(mktemp -d)"
# Der Dokumente-Dienst des Portals hängt run/doc per FUSE ein und beendet sich erst kurz nach dem Bus
cleanup() {
    for _ in $(seq 20); do
        mountpoint -q "$T/run/doc" && { fusermount3 -uz "$T/run/doc" 2>/dev/null || true; }
        rm -rf --one-file-system "$T" 2>/dev/null && return 0
        sleep .25
    done
    echo "Hinweis: $T ließ sich nicht aufräumen" >&2
}
trap cleanup EXIT
mkdir -p "$T/run" "$T/home" "$T/data/dbus-1/services" "$T/portals"
chmod 700 "$T/run"
cp "$ROOT"/system/overlay/usr/share/xdg-desktop-portal/portals/nocta.portal "$ROOT"/system/overlay/usr/share/xdg-desktop-portal/nocta-portals.conf "$T/portals/"
sed "s#/usr/bin/#$BIN/#" "$ROOT"/system/overlay/usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.nocta.service \
    > "$T/data/dbus-1/services/org.freedesktop.impl.portal.desktop.nocta.service"
# WirePlumber beendet sich ohne logind, wenn es Bluetooth überwachen soll: hier ohne
cp -r /usr/share/wireplumber "$T/wireplumber"
rm -rf "$T"/wireplumber/bluetooth.*
sed -i '/bluetooth/d' "$T/wireplumber/wireplumber.conf"
export WIREPLUMBER_CONFIG_DIR="$T/wireplumber" WIREPLUMBER_DATA_DIR="$T/wireplumber"
export XDG_RUNTIME_DIR="$T/run" HOME="$T/home" XDG_CURRENT_DESKTOP=Nocta XDG_SESSION_TYPE=wayland LC_ALL=C.UTF-8
export XDG_DATA_DIRS="$T/data:/usr/local/share:/usr/share" XDG_DESKTOP_PORTAL_DIR="$T/portals"
export NOCTA_IPC="$T/run/ipc.sock" NOCTA_XWAYLAND=0 WAYLAND_DISPLAY=wayland-1
unset XDG_CONFIG_HOME XDG_CACHE_HOME XDG_STATE_HOME XDG_DATA_HOME DISPLAY
export NOCTA_BACKEND="${NOCTA_BACKEND:-headless}"
# Eine Ecke oben links ist weiß: so fallen gespiegelte oder gestürzte Bilder auf
ECKE='printf "\\033[?25l\\033[107m          \\n          \\033[0m"; exec sleep 240'
export BIN T ROOT ECKE
timeout 240 dbus-run-session -- bash -c '
    export DBUS_SYSTEM_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS
    trap "kill \$(jobs -p) 2>/dev/null; wait" EXIT
    pipewire >"$T/pipewire.log" 2>&1 &
    for _ in $(seq 50); do [ -S "$T/run/pipewire-0" ] && break; sleep .1; done
    wireplumber >"$T/wireplumber.log" 2>&1 &
    # Rotes Fenster, darüber ein grünes. Zwei Bildschirme, der zweite im Breitformat.
    "$BIN/nocta-compositor" --backend "$NOCTA_BACKEND" --size 1000x700,1720x720 --socket wayland-1 --ipc "$NOCTA_IPC" >"$T/compositor.log" 2>&1 &
    for _ in $(seq 50); do [ -S "$NOCTA_IPC" ] && break; sleep .1; done
    foot -T Rot -o colors.background=ff0000 -o csd.preferred=none sh -c "$ECKE" 2>/dev/null &
    sleep 1
    foot -T Gruen -o colors.background=00ff00 -o csd.preferred=none sh -c "$ECKE" 2>/dev/null &
    sleep 1
    "${PYTHON:-/usr/bin/python3}" "$ROOT/tests/system/screencast.py" "$BIN" "$T"
' 2>"$T/fehler.log" || { grep -v "^$" "$T/fehler.log" | tail -30; tail -n 5 "$T"/*.log; exit 1; }
