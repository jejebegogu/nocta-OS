#!/usr/bin/env bash
# Startet ein Nocta-Image in QEMU (UEFI). Ändert das Image nicht (Snapshot-Modus).
#   image/run-qemu.sh [nocta.img] [--test]
# NOCTA_KURZ=1 (mit --test): ohne die Installationstests, für Update-Bauten auf einer schon voll getesteten Grundlage (D-199)
# --test: ohne Fenster (virtio-gpu für den DRM-Test); wartet auf NOCTA-BOOT-OK auf der seriellen Konsole (Exit 0) oder Timeout (Exit 1).
set -euo pipefail
# Bricht ein Befehl unter set -e ab, sonst ohne Meldung: Zeile und Befehl nennen
set -E
trap 'echo "run-qemu.sh: Abbruch in Zeile $LINENO: $BASH_COMMAND" >&2' ERR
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
    -drive if=pflash,format=raw,file="$VARS",snapshot=off
    -drive file="$IMG",format=raw,if=virtio)
if [[ "$MODE" == "--test" ]]; then
    LOG="$(mktemp)"
    # Zuschauerfenster am PC des Nutzers (D-218): packaging/pc-bau/zuschauen.py holt dort Bild und Konsole ab.
    # Bei GitHub gibt es den Ordner nicht, dann bleibt der Monitor aus.
    BESUCH="${RUNNER_TEMP:-/nirgends}/nocta-besuch" MONITOR=(-monitor none)
    zeigen() { if [[ -d "$BESUCH" ]]; then ln -sfn "$1" "$BESUCH/konsole"; fi; }
    if [[ -d "$BESUCH" ]]; then MONITOR=(-monitor "unix:$BESUCH/monitor,server=on,wait=off"); fi
    # Transferplatte für das Bildschirmfoto (nicht im Snapshot, damit der Inhalt bleibt)
    XFER="$(mktemp)"
    # Leere Zielplatte für den Installationstest (dünn belegt, Seriennummer noctatarget)
    TARGET="$(mktemp)"
    # Dual-Boot-Platte (D-034): wie ein PC mit Windows und deepin; nur deepin darf ersetzt werden
    # (dual: deepin-Partition ersetzen, free: freier Platz wie beim Laptop)
    DUAL="$(mktemp)"; DPARTS="$(mktemp -d)"; FREE="$(mktemp)"; FPARTS="$(mktemp -d)"
    # esp2: zwei ESPs (deepin auf 1, Windows auf 5) wie möglicherweise beim PC
    ESP2="$(mktemp)"; EPARTS="$(mktemp -d)"
    # USB-Stick (D-045): FAT mit Bezeichnung NOCTASTICK und einer Datei, als USB-Massenspeicher
    # (gleiches Muster wie make-dual-disk.sh: mkfs.vfat -C legt die Datei selbst an)
    STICK="$(mktemp -u)"; mkfs.vfat -C -n NOCTASTICK "$STICK" $((64 * 1024))
    echo "Hallo vom Stick" > "$EPARTS.stick.txt"; MTOOLS_SKIP_CHECK=1 mcopy -i "$STICK" "$EPARTS.stick.txt" ::/hallo.txt; rm -f "$EPARTS.stick.txt"
    trap 'rm -f "$VARS" "${LOG:-}" "$XFER" "$TARGET" "${LOG2:-}" "${VARS2:-}" "$DUAL" "$FREE" "$ESP2" "$STICK" "${LOG3:-}" "${BIG:-}"; rm -rf "$DPARTS" "$FPARTS" "$EPARTS"' EXIT
    # Ohne Zielplatten lässt boot-check die Installationen von selbst aus
    PLATTEN=()
    if [[ "${NOCTA_KURZ:-0}" != 1 ]]; then
        image/make-dual-disk.sh "$DUAL" "$DPARTS"
        image/make-dual-disk.sh --free "$FREE" "$FPARTS"
        image/make-dual-disk.sh --two-esp "$ESP2" "$EPARTS"
        PLATTEN=(-drive file="$TARGET",format=raw,if=none,id=tgt,snapshot=off -device virtio-blk-pci,drive=tgt,serial=noctatarget
            -drive file="$DUAL",format=raw,if=none,id=dual,snapshot=off -device virtio-blk-pci,drive=dual,serial=noctadual
            -drive file="$FREE",format=raw,if=none,id=free,snapshot=off -device virtio-blk-pci,drive=free,serial=noctafree
            -drive file="$ESP2",format=raw,if=none,id=esp2,snapshot=off -device virtio-blk-pci,drive=esp2,serial=noctaesp2)
    fi
    # Platz 0–7 Bildschirmfotos, 8 Ergebnis des Live-Starts (Text), 9 Bildschirmfoto der Live-Sitzung,
    # 10 Steam, 11 Claude, 12 Steam-Nachfrage, 13 ChatGPT, 14 Obsidian, 15 ArtCraft (nur mit NOCTA_STEAM_TEST=1), 16 Penumbra
    truncate -s 272M "$XFER"
    truncate -s 20G "$TARGET"
    # Ohne Fenster, aber mit virtueller GPU (virtio-gpu), damit der DRM-Pfad des Compositors geprüft wird
    # Steam-Probe (D-041) nur auf Wunsch: Netz, Download von Valve, Lizenz in der Wegwerf-VM
    STEAM=()
    [[ "${NOCTA_STEAM_TEST:-0}" == 1 ]] && { STEAM=(-fw_cfg name=opt/nocta/steam,string=1); : "${NOCTA_BOOT_TIMEOUT:=3600}"; }
    # Mit App-Installationen (Steam, Flatpak-Runtimes, Electron-Apps) reicht das Abbild nicht:
    # größere Platte als qcow2-Überlagerung, die VM vergrößert Partition und btrfs (grow_root)
    if [[ "${NOCTA_STEAM_TEST:-0}" == 1 ]]; then
        BIG="$(mktemp --suffix=.qcow2)"
        qemu-img create -q -f qcow2 -F raw -b "$(realpath "$IMG")" "$BIG" 24G
        COMMON=("${COMMON[@]/file=$IMG,format=raw,if=virtio/file=$BIG,format=qcow2,if=virtio}")
    fi
    timeout "${NOCTA_BOOT_TIMEOUT:-1800}" qemu-system-x86_64 "${COMMON[@]}" "${STEAM[@]}" -display none -vga none -device virtio-gpu-pci \
        -drive file="$XFER",format=raw,if=none,id=xfer,snapshot=off -device virtio-blk-pci,drive=xfer,serial=noctaxfer \
        -device qemu-xhci,id=xhci -drive file="$STICK",format=raw,if=none,id=stick -device usb-storage,bus=xhci.0,drive=stick,removable=on \
        "${PLATTEN[@]}" \
        -serial file:"$LOG" "${MONITOR[@]}" &
    PID=$!
    zeigen "$LOG"
    while kill -0 "$PID" 2>/dev/null; do
        if grep -q 'NOCTA-BOOT-OK' "$LOG"; then
            grep 'NOCTA-DRM-LOG' "$LOG" || true
            line="$(grep 'NOCTA-BOOT-OK' "$LOG" | tail -n1)"
            kill "$PID"; wait "$PID" 2>/dev/null || true
            # Boot-Manager auf einem schon installierten System (D-110): Das Abbild startet zuerst nur
            # über systemd-boot. Meldet sich nach einem der Neustarts nocta-boot, hat boot-menu das
            # Programm auf die ESP gelegt und den UEFI-Eintrag davor gesetzt, wie nach einem Update.
            menu="$(tr -cd '[:print:]\n' < "$LOG" | grep 'nocta-boot: ' || true)"
            grep -v 'Eintrag' <<< "$menu" | sed 's/^/update: /' || true
            if grep -q 'starte nocta.conf' <<< "$menu"; then line="$line bootmenu=ok"; fi
            # Bildschirmfotos von der Transferplatte holen (Platz n bei n*16 MiB), Prüfsummen vergleichen
            SHOT_DIR="${NOCTA_SHOT_DIR:-build}"
            slot=0
            for spec in drm-screenshot:drmshot greeter-screenshot:greetershot lock-screenshot:lockshot settings-screenshot:settingsshot session-screenshot:sessionshot files-screenshot:filesshot tasks-screenshot:tasksshot store-screenshot:storeshot live-result:- live-screenshot:liveshot steam-screenshot:steamshot apps-screenshot:appsshot steaminst-screenshot:- chatgpt-screenshot:chatgptshot obsidian-screenshot:obsidianshot artcraft-screenshot:artcraftshot notes-screenshot:notesshot; do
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
                    -drive file="$TARGET",format=raw,if=virtio -display none -vga none -serial file:"$LOG2" "${MONITOR[@]}" &
                P2=$!
                zeigen "$LOG2"
                ok2=""
                while kill -0 "$P2" 2>/dev/null; do
                    if grep -q 'nocta-inst login:' "$LOG2"; then ok2=1; break; fi
                    sleep 2
                done
                kill "$P2" 2>/dev/null || true; wait "$P2" 2>/dev/null || true
                if [[ -n "$ok2" ]]; then
                    line="$line installboot=ok"
                else
                    echo "Installiertes System kam nicht bis zur Anmeldung. Letzte Zeilen:" >&2
                    tail -40 "$LOG2" >&2
                fi
            fi
            # Dual Boot, zweiter Teil: Windows-Teile unverändert? Dann mit den UEFI-Variablen des
            # ersten Laufs (dort steht der neue Eintrag „Nocta“) von der Platte starten; das
            # Startmenü muss Windows anbieten, Nocta muss bis zur Anmeldung kommen.
            # Beide Platten haben ihren NVRAM-Eintrag „Nocta“ in denselben Variablen; jeder Start
            # bekommt nur seine Platte, die Firmware überspringt den Eintrag der fehlenden.
            for spec in "dual:$DUAL:$DPARTS:" "free:$FREE:$FPARTS:--free" "esp2:$ESP2:$EPARTS:--two-esp"; do
                IFS=: read -r name disk parts opt <<< "$spec"
                [[ " $line " == *" $name=ok"* ]] || continue
                # shellcheck disable=SC2086
                if image/make-dual-disk.sh --verify $opt "$disk" "$parts"; then line="$line ${name}keep=ok"; fi
                # free ist verschlüsselt (D-222): Partition trägt den LUKS-Kopf, und beim Start tippt der Test das
                # Passwort ein, sobald der Boot-Manager Nocta gestartet hat (so lange, bis die Anmeldung da ist)
                TIPP=() tast="$parts/tastatur"
                if [[ "$name" == free ]]; then
                    TIPP=(-chardev "socket,id=tast,path=$tast,server=on,wait=off" -mon chardev=tast,mode=readline)
                    start=$(sfdisk --json "$disk" | jq -r '.partitiontable.partitions[] | select(.name == "nocta-root") | .start')
                    if [[ "$(dd if="$disk" bs=512 skip="$start" count=1 status=none | head -c 4)" == LUKS ]]; then line="$line freeluks=ok"; fi
                fi
                LOG3="$(mktemp)"
                timeout "${NOCTA_INSTALL_BOOT_TIMEOUT:-600}" qemu-system-x86_64 "${ACCEL[@]}" -m 2048 -smp 2 -snapshot \
                    -drive if=pflash,format=raw,readonly=on,file="$OVMF_CODE" -drive if=pflash,format=raw,file="$VARS" \
                    -drive file="$disk",format=raw,if=virtio -display none -vga none -device virtio-gpu-pci -serial file:"$LOG3" "${MONITOR[@]}" "${TIPP[@]}" &
                P3=$! versuche=0
                zeigen "$LOG3"
                ok3=""
                while kill -0 "$P3" 2>/dev/null; do
                    if grep -q "nocta-$name login:" "$LOG3"; then ok3=1; break; fi
                    sleep 2
                    if [[ "$name" == free ]] && tr -cd '[:print:]\n' < "$LOG3" | grep -q 'starte nocta.conf'; then
                        sleep 10
                        versuche=$((versuche + 1))
                        image/tippen.py "$tast" 'Zypern-8 yz?' "$PWD/build/unlock$versuche-screenshot.png" || true
                    fi
                done
                kill "$P3" 2>/dev/null || true; wait "$P3" 2>/dev/null || true
                # Unser Boot-Manager (D-110) meldet seine Einträge auf der Konsole; er muss Windows
                # gefunden haben und selbst Nocta gestartet haben. Steuerzeichen herausfiltern.
                menu="$(tr -cd '[:print:]\n' < "$LOG3" | grep 'nocta-boot: ' || true)"
                sed "s/^/$name: /" <<< "$menu"
                if grep -q 'Eintrag auto-windows ' <<< "$menu"; then line="$line ${name}win=ok"; fi
                if grep -q 'starte nocta.conf' <<< "$menu"; then line="$line ${name}menu=ok"; fi
                if [[ "$name" == free ]]; then echo "free: Festplatten-Passwort $versuche-mal getippt"; fi
                if [[ -n "$ok3" ]]; then
                    line="$line ${name}boot=ok"
                else
                    echo "Dual-Boot-System ($name) kam nicht bis zur Anmeldung. Letzte Zeilen:" >&2
                    tr -cd "[:print:]\n" < "$LOG3" | tail -60 >&2
                fi
                rm -f "$LOG3"
            done
            echo "$line"
            # Alle Systemprüfungen müssen bestanden sein, nicht nur der Boot selbst.
            needs=()
            [[ "${NOCTA_KURZ:-0}" == 1 ]] || needs=(install=ok installboot=ok {dual,free,esp2}{,keep,win,menu,boot}=ok freeluks=ok)
            for need in "${needs[@]}" fish=ok fishtheme=ok nala=ok limp=ok compositor=ok btrfs=ok rollback=ok bootmenu=ok live=ok livedisks=ok liveinstaller=ok liveshot=ok espsync=ok cleanup=ok sysconf3=ok bootset=ok exe=ok scale=ok terminal=ok lock=ok drm=ok drmwin=ok panel=ok dock=ok launcher=ok control=ok notify=ok drmshot=ok x11=ok multiarch=ok idle=ok screencopy=ok flatpak=ok usb=ok openwith=ok print=ok suche=ok wlan=ok wlanjoin=ok wlanpasswort=ok keyring=ok autostart=ok account=ok; do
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
