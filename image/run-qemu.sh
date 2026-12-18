#!/usr/bin/env bash
# Startet ein Nocta-Image in QEMU (UEFI). Ändert das Image nicht (Snapshot-Modus).
#   image/run-qemu.sh [nocta.img] [--test]
# --test: ohne Fenster (virtio-gpu für den DRM-Test); wartet auf NOCTA-BOOT-OK auf der seriellen Konsole (Exit 0) oder Timeout (Exit 1).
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
    # Transferplatte für das Bildschirmfoto (nicht im Snapshot, damit der Inhalt bleibt)
    XFER="$(mktemp)"
    # Leere Zielplatte für den Installationstest (dünn belegt, Seriennummer noctatarget)
    TARGET="$(mktemp)"; trap 'rm -f "$VARS" "${LOG:-}" "$XFER" "$TARGET" "${LOG2:-}" "${VARS2:-}"' EXIT
    # Platz 0–7 Bildschirmfotos, 8 Ergebnis des Live-Starts (Text), 9 Bildschirmfoto der Live-Sitzung
    truncate -s 160M "$XFER"
    truncate -s 20G "$TARGET"
    # Ohne Fenster, aber mit virtueller GPU (virtio-gpu), damit der DRM-Pfad des Compositors geprüft wird
    timeout "${NOCTA_BOOT_TIMEOUT:-1800}" qemu-system-x86_64 "${COMMON[@]}" -display none -vga none -device virtio-gpu-pci \
        -drive file="$XFER",format=raw,if=none,id=xfer,snapshot=off -device virtio-blk-pci,drive=xfer,serial=noctaxfer \
        -drive file="$TARGET",format=raw,if=none,id=tgt,snapshot=off -device virtio-blk-pci,drive=tgt,serial=noctatarget \
        -serial file:"$LOG" -monitor none &
    PID=$!
    while kill -0 "$PID" 2>/dev/null; do
        if grep -q 'NOCTA-BOOT-OK' "$LOG"; then
            grep 'NOCTA-DRM-LOG' "$LOG" || true
            line="$(grep 'NOCTA-BOOT-OK' "$LOG" | tail -n1)"
            kill "$PID"; wait "$PID" 2>/dev/null || true
            # Bildschirmfotos von der Transferplatte holen (Platz n bei n*16 MiB), Prüfsummen vergleichen
            SHOT_DIR="${NOCTA_SHOT_DIR:-build}"
            slot=0
            for spec in drm-screenshot:drmshot greeter-screenshot:greetershot lock-screenshot:lockshot settings-screenshot:settingsshot session-screenshot:sessionshot files-screenshot:filesshot tasks-screenshot:tasksshot store-screenshot:storeshot live-result:- live-screenshot:liveshot; do
                name=${spec%%:*} flag=${spec##*:}
                magic="" size="" sum=""
                read -r magic size sum < <(dd if="$XFER" bs=1M skip=$((slot * 16)) count=1 status=none | head -c 512 | tr -d '\0' | head -n1) || true
                if [[ "${magic:-}" == NOCTAPNG ]]; then
                    SHOT="$SHOT_DIR/$name.png"
                    # dd statt tail|head: unter pipefail bricht tail sonst mit SIGPIPE das Skript ab
                    dd if="$XFER" of="$SHOT" bs=1M iflag=skip_bytes,count_bytes skip=$((slot * 16 * 1048576 + 512)) count="$size" status=none
                    if [[ "$(sha256sum "$SHOT" | cut -d' ' -f1)" == "$sum" ]]; then
                        echo "Bildschirmfoto: $SHOT ($size Bytes, Prüfsumme stimmt)"
                    else
                        echo "Bildschirmfoto $name: Prüfsumme falsch" >&2; line="${line/$flag=ok/$flag=kaputt}"
                    fi
                fi
                slot=$((slot + 1))
            done
            # Installationstest, zweiter Teil: nur von der Zielplatte starten (frische UEFI-Variablen),
            # das installierte System muss bis zur Anmeldung auf der seriellen Konsole kommen.
            if [[ " $line " == *" install=ok"* ]]; then
                LOG2="$(mktemp)"; VARS2="$(mktemp)"; cp "$OVMF_VARS_TMPL" "$VARS2"
                timeout "${NOCTA_INSTALL_BOOT_TIMEOUT:-600}" qemu-system-x86_64 "${ACCEL[@]}" -m 2048 -smp 2 -snapshot \
                    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE" -drive if=pflash,format=raw,file="$VARS2" \
                    -drive file="$TARGET",format=raw,if=virtio -display none -vga none -serial file:"$LOG2" -monitor none &
                P2=$!
                ok2=""
                while kill -0 "$P2" 2>/dev/null; do
                    if grep -q 'nocta-inst login:' "$LOG2"; then ok2=1; break; fi
                    sleep 2
                done
                kill "$P2" 2>/dev/null; wait "$P2" 2>/dev/null || true
                if [[ -n "$ok2" ]]; then
                    line="$line installboot=ok"
                else
                    echo "Installiertes System kam nicht bis zur Anmeldung. Letzte Zeilen:" >&2
                    tail -40 "$LOG2" >&2
                fi
            fi
            echo "$line"
            # Alle Systemprüfungen müssen bestanden sein, nicht nur der Boot selbst.
            for need in fish=ok fishtheme=ok limp=ok compositor=ok btrfs=ok rollback=ok install=ok installboot=ok live=ok livedisks=ok liveinstaller=ok liveshot=ok espsync=ok cleanup=ok sysconf3=ok exe=ok scale=ok terminal=ok lock=ok drm=ok drmwin=ok panel=ok dock=ok launcher=ok control=ok notify=ok drmshot=ok; do
                [[ " $line " == *" $need"* ]] || { echo "Boot-Test: Prüfung fehlt: $need" >&2; exit 1; }
            done
            exit 0
        fi
        sleep 2
    done
    echo "Boot-Test fehlgeschlagen. Letzte Konsolenzeilen:" >&2
    tail -80 "$LOG" >&2
    exit 1
fi
exec qemu-system-x86_64 "${COMMON[@]}" -device virtio-vga-gl -display gtk,gl=on -device virtio-keyboard -device virtio-tablet
