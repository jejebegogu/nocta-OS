#!/usr/bin/env bash
# Startet die Nocta-ISO in QEMU (UEFI) als CD/DVD bzw. als USB-Stick. Ändert die ISO nicht.
#   image/run-qemu-iso.sh [nocta.iso] [--test] [--usb] [--vbox]
# --test: ohne Fenster; wartet, bis das Live-System auf der seriellen Konsole bis zur Anmeldung
# kommt (Exit 0) oder bis zum Timeout (Exit 1). --usb: als USB-Stick statt als CD einbinden.
# --vbox: Rechner wie VirtualBox' Standard (Q35 mit SATA/AHCI-CD, VMware-SVGA-Grafik); im Test
# entsteht danach ein Bildschirmfoto (build/iso-vbox-screenshot.png), schwarzer Bildschirm wird gemeldet.
set -euo pipefail
ISO="${1:-build/nocta.iso}"
shift || true
TEST="" USB="" VBOX=""
for a in "$@"; do
    case "$a" in --test) TEST=1 ;; --usb) USB=1 ;; --vbox) VBOX=1 ;; esac
done
OVMF_CODE="${OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}"
OVMF_VARS_TMPL="${OVMF_VARS:-/usr/share/OVMF/OVMF_VARS_4M.fd}"
VARS="$(mktemp)"; LOG="$(mktemp)"; MON="$(mktemp -u)"; trap 'rm -f "$VARS" "$LOG" "$MON" "${PPM:-}"' EXIT
cp "$OVMF_VARS_TMPL" "$VARS"
ACCEL=(-accel tcg)
[[ -w /dev/kvm ]] && ACCEL=(-accel kvm -cpu host)
if [[ -n "$USB" ]]; then
    MEDIUM=(-device qemu-xhci -drive file="$ISO",format=raw,if=none,id=stick,readonly=on -device usb-storage,drive=stick)
else
    MEDIUM=(-drive file="$ISO",media=cdrom,readonly=on,if=none,id=cd -device ide-cd,drive=cd)
fi
GPU=(-vga none -device virtio-gpu-pci)
MACHINE=()
if [[ -n "$VBOX" ]]; then
    MACHINE=(-machine q35)
    GPU=(-vga none -device vmware-svga)
fi
COMMON=("${ACCEL[@]}" "${MACHINE[@]}" -m 3072 -smp 2
    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE"
    -drive if=pflash,format=raw,file="$VARS"
    "${MEDIUM[@]}")
if [[ -z "$TEST" ]]; then
    exec qemu-system-x86_64 "${COMMON[@]}" "${GPU[@]}" -serial stdio
fi
timeout "${NOCTA_BOOT_TIMEOUT:-900}" qemu-system-x86_64 "${COMMON[@]}" -display none "${GPU[@]}" \
    -serial file:"$LOG" -monitor unix:"$MON",server,nowait &
PID=$!
ok=""
while kill -0 "$PID" 2>/dev/null; do
    if grep -q ' login:' "$LOG"; then ok=1; break; fi
    sleep 2
done
if [[ -n "$ok" && -n "$VBOX" ]]; then
    # Oberfläche Zeit geben (Software-Rendering in TCG ist langsam), dann Bildschirmfoto
    sleep "${NOCTA_SHOT_WAIT:-90}"
    PPM="$(mktemp --suffix=.ppm)"
    printf 'screendump %s\n' "$PPM" | python3 -c 'import socket,sys,time
s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); time.sleep(0.5); s.recv(4096)
s.sendall(sys.stdin.buffer.read()); time.sleep(3); s.close()' "$MON" || true
    mkdir -p build
    python3 - "$PPM" build/iso-vbox-screenshot.png <<'PY' || true
import sys, zlib, struct
d = open(sys.argv[1], "rb").read()
parts = d.split(maxsplit=4)
w, h = int(parts[1]), int(parts[2]); px = parts[4][: w * h * 3]
lit = sum(1 for i in range(0, len(px), 3 * 97) if px[i] + px[i + 1] + px[i + 2] > 90)
total = len(px) // (3 * 97)
rows = b"".join(b"\0" + px[y * w * 3:(y + 1) * w * 3] for y in range(h))
chunk = lambda t, b: struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b))
open(sys.argv[2], "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
share = 100 * lit / max(1, total)
print(f"Bildschirm (VirtualBox-ähnlich): {w}x{h}, {share:.1f} % helle Punkte" + ("" if share > 1 else " – SCHWARZ"))
PY
fi
kill "$PID" 2>/dev/null; wait "$PID" 2>/dev/null || true
grep -a 'Nocta-ISO\|compositor-start' "$LOG" | tail -5 || true
if [[ -n "$ok" ]]; then
    echo "ISO-Start ($([[ -n "$USB" ]] && echo USB || echo CD)$([[ -n "$VBOX" ]] && echo ", wie VirtualBox")): $(grep -a ' login:' "$LOG" | tail -n1 | tr -d '\r')"
    exit 0
fi
echo "ISO kam nicht bis zur Anmeldung. Letzte Zeilen:" >&2
tail -60 "$LOG" >&2
exit 1
