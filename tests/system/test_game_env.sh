#!/bin/sh
# Umgehung für RTX-50-Karten (D-196) mit nachgestellten PCI-Geräten: nur dort, eigene Werte gehen vor.
set -eu
cd "$(dirname "$0")/../.."
prog=system/overlay/usr/lib/nocta/game-env
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
card() { rm -rf "$t/pci"; mkdir -p "$t/pci/a" "$t/pci/b"
    echo 0x1022 >"$t/pci/a/vendor"; echo 0x030000 >"$t/pci/a/class"; echo 0x2c05 >"$t/pci/a/device"
    echo "$1" >"$t/pci/b/vendor"; echo "$2" >"$t/pci/b/class"; echo "$3" >"$t/pci/b/device"; }
is() { got=$(NOCTA_PCI="$t/pci" "$prog"); [ "$got" = "$1" ] || { echo "FEHLER: „$got“ statt „$1“" >&2; exit 1; }; }
unset VKD3D_CONFIG
card 0x10de 0x030000 0x2c05; is "export VKD3D_CONFIG=no_descriptor_heap"   # RTX 5070 Ti
card 0x10de 0x030000 0x2f04; is "export VKD3D_CONFIG=no_descriptor_heap"   # RTX 5070
card 0x10de 0x030000 0x2684; is ""   # RTX 4090
card 0x10de 0x040300 0x2f80; is ""   # Tonteil einer Karte
rm -rf "$t/pci"; is ""               # gar keine Karte
card 0x10de 0x030000 0x2c05
VKD3D_CONFIG=dxr; export VKD3D_CONFIG; is ""
echo "game-env: ok"
