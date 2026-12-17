#!/usr/bin/env bash
# Startet ein Nocta-Image in QEMU (UEFI). Ändert das Image nicht (Snapshot-Modus).
#   image/run-qemu.sh [nocta.img] [--test]
# --test: ohne Grafik; wartet auf NOCTA-BOOT-OK auf der seriellen Konsole (Exit 0) oder Timeout (Exit 1).
set -euo pipefail
IMG="${1:-build/nocta.img}"
MODE="${2:-}"
OVMF_CODE="${OVMF_CODE:-/usr/share/OVMF/OVMF_CODE_4M.fd}"
OVMF_VARS_TMPL="${OVMF_VARS:-/usr/share/OVMF/OVMF_VARS_4M.fd}"
VARS="$(mktemp)"; trap 'rm -f "$VARS" "${LOG:-}"' EXIT
cp "$OVMF_VARS_TMPL" "$VARS"
ACCEL=(-accel tcg)
[[ -w /dev/kvm ]] && ACCEL=(-accel kvm -cpu host)
COMMON=("${ACCEL[@]}" -m 2048 -smp 2 -snapshot
    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE"
    -drive if=pflash,format=raw,file="$VARS"
    -drive file="$IMG",format=raw,if=virtio)
if [[ "$MODE" == "--test" ]]; then
    LOG="$(mktemp)"
    timeout "${NOCTA_BOOT_TIMEOUT:-900}" qemu-system-x86_64 "${COMMON[@]}" -nographic -serial file:"$LOG" -monitor none &
    PID=$!
    while kill -0 "$PID" 2>/dev/null; do
        if grep -q 'NOCTA-BOOT-OK' "$LOG"; then
            line="$(grep 'NOCTA-BOOT-OK' "$LOG" | tail -n1)"
            echo "$line"
            kill "$PID"
            # Alle Systemprüfungen müssen bestanden sein, nicht nur der Boot selbst.
            for need in fish=ok fishtheme=ok limp=ok compositor=ok; do
                [[ " $line " == *" $need"* ]] || { echo "Boot-Test: Prüfung fehlt: $need" >&2; exit 1; }
            done
            exit 0
        fi
        sleep 2
    done
    echo "Boot-Test fehlgeschlagen. Letzte Konsolenzeilen:" >&2
    tail -50 "$LOG" >&2
    exit 1
fi
exec qemu-system-x86_64 "${COMMON[@]}" -device virtio-vga-gl -display gtk,gl=on -device virtio-keyboard -device virtio-tablet
