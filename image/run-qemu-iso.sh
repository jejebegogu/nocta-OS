#!/usr/bin/env bash
# Startet die Nocta-ISO in QEMU (UEFI) als CD/DVD bzw. als USB-Stick. Ändert die ISO nicht.
#   image/run-qemu-iso.sh [nocta.iso] [--test] [--usb]
# --test: ohne Fenster; wartet, bis das Live-System auf der seriellen Konsole bis zur Anmeldung
# kommt (Exit 0) oder bis zum Timeout (Exit 1). --usb: als USB-Stick statt als CD einbinden.
set -euo pipefail
ISO="${1:-build/nocta.iso}"
shift || true
TEST="" USB=""
for a in "$@"; do
    case "$a" in --test) TEST=1 ;; --usb) USB=1 ;; esac
done
OVMF_CODE="${OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}"
OVMF_VARS_TMPL="${OVMF_VARS:-/usr/share/OVMF/OVMF_VARS_4M.fd}"
VARS="$(mktemp)"; LOG="$(mktemp)"; trap 'rm -f "$VARS" "$LOG"' EXIT
cp "$OVMF_VARS_TMPL" "$VARS"
ACCEL=(-accel tcg)
[[ -w /dev/kvm ]] && ACCEL=(-accel kvm -cpu host)
if [[ -n "$USB" ]]; then
    MEDIUM=(-device qemu-xhci -drive file="$ISO",format=raw,if=none,id=stick,readonly=on -device usb-storage,drive=stick)
else
    MEDIUM=(-drive file="$ISO",media=cdrom,readonly=on,if=none,id=cd -device ide-cd,drive=cd)
fi
COMMON=("${ACCEL[@]}" -m 3072 -smp 2
    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE"
    -drive if=pflash,format=raw,file="$VARS"
    "${MEDIUM[@]}")
if [[ -z "$TEST" ]]; then
    exec qemu-system-x86_64 "${COMMON[@]}" -vga none -device virtio-gpu-pci -serial stdio
fi
timeout "${NOCTA_BOOT_TIMEOUT:-900}" qemu-system-x86_64 "${COMMON[@]}" -display none -vga none -device virtio-gpu-pci \
    -serial file:"$LOG" -monitor none &
PID=$!
ok=""
while kill -0 "$PID" 2>/dev/null; do
    if grep -q ' login:' "$LOG"; then ok=1; break; fi
    sleep 2
done
kill "$PID" 2>/dev/null; wait "$PID" 2>/dev/null || true
grep -a 'Nocta-ISO' "$LOG" | tail -5 || true
if [[ -n "$ok" ]]; then
    echo "ISO-Start ($([[ -n "$USB" ]] && echo USB || echo CD)): $(grep -a ' login:' "$LOG" | tail -n1 | tr -d '\r')"
    exit 0
fi
echo "ISO kam nicht bis zur Anmeldung. Letzte Zeilen:" >&2
tail -60 "$LOG" >&2
exit 1
