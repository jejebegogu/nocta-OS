#!/usr/bin/env bash
# Richtet auf einem PC mit Nocta eine eigene VM ein, die neue Nocta-Stände baut (D-151). Aufruf:
#   curl -fsSL https://raw.githubusercontent.com/jejebegogu/nocta-os/main/packaging/pc-bau/einrichten.sh | bash
#   … | bash -s entfernen
# Nochmal ausführen legt die VM neu an. Alles liegt in ~/.local/share/nocta-bau; am System ändert sich
# nur, dass QEMU installiert wird. Die VM sieht keine Dateien des PCs.
set -euo pipefail
ORDNER="${HOME:?}/.local/share/nocta-bau"
DIENST="${HOME:?}/.config/systemd/user/nocta-bau.service"
APPS="${HOME:?}/.local/share/applications"
QUELLE="${NOCTA_BAU_QUELLE:-https://raw.githubusercontent.com/jejebegogu/nocta-os/main/packaging/pc-bau}"
ABBILD_URL="https://cloud-images.ubuntu.com/releases/24.04/release"
ABBILD="ubuntu-24.04-server-cloudimg-amd64.img"
PLATTE_GB=120
fehler() { printf '\e[31mFEHLER: %s\e[0m\n' "$*" >&2; exit 1; }

aufraeumen() {
    systemctl --user disable --now nocta-bau.service 2>/dev/null || true
    rm -f "${ORDNER:?}"/{platte.qcow2,seed.iso,start,konsole.log,monitor.sock} "${ORDNER:?}/${ABBILD:?}" \
        "${DIENST:?}" "${APPS:?}"/nocta-bau-{pausieren,weitermachen}.desktop
    systemctl --user daemon-reload
    systemctl --user reset-failed nocta-bau.service 2>/dev/null || true
}

haupt() {
    [[ $EUID -ne 0 ]] || fehler "bitte ohne sudo starten, nach dem Passwort wird gefragt"
    if [[ "${1:-}" == entfernen ]]; then
        aufraeumen
        rmdir "${ORDNER:?}" 2>/dev/null || true
        echo "Die Bau-VM ist weg. GitHub baut wieder allein."
        return
    fi

    echo "1/4  PC prüfen"
    [[ -e /dev/kvm ]] || fehler "Virtualisierung ist aus. Im BIOS „SVM Mode“ einschalten."
    [[ -w /dev/kvm ]] || fehler "Kein Zugriff auf /dev/kvm. Einmal „sudo usermod -aG kvm $USER“, dann ab- und wieder anmelden."
    local verschachtelt ram_gb frei_gb
    verschachtelt=$(cat /sys/module/kvm_{amd,intel}/parameters/nested 2>/dev/null || true)
    [[ "$verschachtelt" == [1Y]* || "${NOCTA_BAU_PROBE:-0}" == 1 ]] || fehler "Verschachtelte Virtualisierung ist in KVM ausgeschaltet"
    ram_gb=$(awk '/^MemTotal/ {print int($2 / 1048576)}' /proc/meminfo)
    [[ $ram_gb -ge 14 ]] || fehler "Nur $ram_gb GB Arbeitsspeicher, gebraucht werden 16"
    mkdir -p "$ORDNER" "$APPS" "$(dirname "$DIENST")"
    frei_gb=$(df --output=avail -BG "$ORDNER" | tail -n1 | tr -dc 0-9)
    [[ $frei_gb -ge 100 || "${NOCTA_BAU_PROBE:-0}" == 1 ]] || fehler "Nur $frei_gb GB frei, gebraucht werden 100"

    echo "2/4  QEMU installieren und Ubuntu laden (rund 600 MB)"
    sudo apt-get update -q >/dev/null
    sudo apt-get install -y -q --no-install-recommends qemu-system-x86 qemu-utils seabios ipxe-qemu xorriso socat curl >/dev/null
    aufraeumen
    chattr +C "$ORDNER" 2>/dev/null || true   # VM-Platte auf Btrfs ohne Copy-on-Write
    local soll
    soll=$(curl -fsSL --retry 4 "$ABBILD_URL/SHA256SUMS" | awk -v n="$ABBILD" '$2 == n || $2 == "*" n {print $1}')
    [[ -n "$soll" ]] || fehler "Ubuntu nennt keine Prüfsumme für $ABBILD"
    curl -fL --retry 4 --progress-bar -o "$ORDNER/$ABBILD" "$ABBILD_URL/$ABBILD"
    echo "$soll  $ORDNER/$ABBILD" | sha256sum -c --quiet - || fehler "Prüfsumme des Ubuntu-Abbilds stimmt nicht"
    mv "$ORDNER/$ABBILD" "$ORDNER/platte.qcow2"
    qemu-img resize -q "$ORDNER/platte.qcow2" "${PLATTE_GB}G"

    echo "3/4  Bei GitHub anmelden"
    local token="${NOCTA_BAU_RUNNER_TOKEN:-}" seite="https://github.com/jejebegogu/nocta-bau/settings/actions/runners/new?arch=x64&os=linux"
    if [[ -z "$token" ]]; then
        echo "     Im Browser öffnet sich GitHub. Unter „Configure“ steht eine Zeile mit --token und dahinter"
        echo "     eine lange Zeichenkette. Nur die kopieren. Falls nichts aufgeht: $seite"
        xdg-open "$seite" >/dev/null 2>&1 || true
        read -r -p "     Token hier einfügen: " token </dev/tty
    fi
    token=${token//[[:space:]]/}
    [[ "$token" =~ ^[A-Za-z0-9]{20,}$ ]] || fehler "Das sieht nicht nach dem Token aus. Einfach nochmal starten."

    # Halber Arbeitsspeicher, höchstens 24 GB; ungenutzten gibt die VM zurück (free-page-reporting)
    local mem=$((ram_gb / 2)); [[ $mem -le 24 ]] || mem=24
    cat > "$ORDNER/start" <<S
#!/bin/bash
# Von einrichten.sh erzeugt (Nocta D-151)
cd "$ORDNER" || exit 1
seed=()
[[ -e seed.iso ]] && seed=(-drive file=seed.iso,format=raw,if=virtio,readonly=on)
exec qemu-system-x86_64 -name nocta-bau -machine q35,accel=kvm -cpu host -smp $(nproc) -m ${mem}G \\
    -display none -vga none -serial file:konsole.log -monitor unix:monitor.sock,server=on,wait=off \\
    -drive file=platte.qcow2,format=qcow2,if=virtio,discard=unmap,detect-zeroes=unmap "\${seed[@]}" \\
    -nic user,model=virtio-net-pci -device virtio-rng-pci -device virtio-balloon-pci,free-page-reporting=on \\
    -sandbox on,obsolete=deny,elevateprivileges=deny,spawn=deny
S
    chmod +x "$ORDNER/start"
    cat > "$DIENST" <<S
[Unit]
Description=Nocta-Bau-VM (D-151)

[Service]
ExecStart="$ORDNER/start"
ExecStop=-/bin/sh -c 'echo system_powerdown | socat - "UNIX-CONNECT:$ORDNER/monitor.sock"; while kill -0 \$MAINPID 2>/dev/null; do sleep 0.5; done'
TimeoutStopSec=20
Restart=on-failure
RestartSec=30
# Nur Rechenzeit, die sonst keiner will: Spiele und Programme gehen vor
CPUSchedulingPolicy=idle
IOSchedulingClass=idle
Nice=19

[Install]
WantedBy=default.target
S
    local tmp
    tmp=$(mktemp -d)
    printf 'instance-id: nocta-bau-%s\nlocal-hostname: nocta-bau\n' "$(date +%s)" > "$tmp/meta-data"
    cat > "$tmp/user-data" <<S
#cloud-config
ssh_pwauth: false
disable_root: true
runcmd:
  - [bash, -c, "curl -fsSL --retry 5 -o /root/in-der-vm.sh '$QUELLE/in-der-vm.sh' && NOCTA_BAU_PROBE=${NOCTA_BAU_PROBE:-0} NOCTA_BAU_API_TOKEN=${NOCTA_BAU_API_TOKEN:-} bash /root/in-der-vm.sh $token || echo 'NOCTA-BAU: FEHLER Einrichtung in der VM abgebrochen' > /dev/ttyS0"]
S
    (umask 077; xorriso -as mkisofs -quiet -V cidata -J -r -o "$ORDNER/seed.iso" "$tmp/user-data" "$tmp/meta-data" 2>/dev/null)
    rm -f "${tmp:?}/user-data" "${tmp:?}/meta-data"

    echo "4/4  VM starten und einrichten (ein paar Minuten)"
    systemctl --user daemon-reload
    systemctl --user enable --now nocta-bau.service 2>/dev/null
    local gezeigt=0 zeilen meldung ende=$((SECONDS + 1500)) ergebnis=""
    while [[ -z "$ergebnis" && $SECONDS -lt $ende ]]; do
        sleep 2
        systemctl --user is-active --quiet nocta-bau.service || { ergebnis="FEHLER Die VM läuft nicht (journalctl --user -u nocta-bau)"; break; }
        mapfile -t zeilen < <(grep -a -o 'NOCTA-BAU: .*' "$ORDNER/konsole.log" 2>/dev/null | tr -d '\r')
        for ((; gezeigt < ${#zeilen[@]}; gezeigt++)); do
            meldung=${zeilen[gezeigt]#NOCTA-BAU: }
            case "$meldung" in
                FERTIG* | FEHLER*) ergebnis=$meldung; break ;;
                *) echo "     $meldung" ;;
            esac
        done
    done
    rm -f "${ORDNER:?}/seed.iso"   # enthält das Einmal-Token
    if [[ "$ergebnis" != FERTIG* ]]; then
        systemctl --user disable --now nocta-bau.service 2>/dev/null || true
        [[ -n "$ergebnis" ]] || ergebnis="Die VM hat sich 25 Minuten nicht gemeldet"
        fehler "${ergebnis#FEHLER }. Protokoll: $ORDNER/konsole.log"
    fi

    verknuepfung() {
        printf '[Desktop Entry]\nType=Application\nName=%s\nName[de]=%s\nComment=%s\nComment[de]=%s\nIcon=%s\nExec=sh -c "systemctl --user %s nocta-bau.service && notify-send -a Nocta-Bau \\"%s\\""\nCategories=System;\n' \
            "$2" "$3" "$4" "$5" "$6" "$7" "$8" > "$APPS/nocta-bau-$1.desktop"
    }
    verknuepfung pausieren "Nocta-Bau: pause" "Nocta-Bau pausieren" "Stop the build VM until the next sign-in" "Bau-VM bis zur nächsten Anmeldung anhalten" media-playback-pause stop "Bau-VM ist aus"
    verknuepfung weitermachen "Nocta-Bau: resume" "Nocta-Bau weitermachen" "Start the build VM again" "Bau-VM wieder starten" media-playback-start start "Bau-VM läuft"
    printf '\e[32mFertig! Dieser PC baut ab jetzt mit, solange Nocta läuft und du angemeldet bist.\e[0m\n'
}
# Erst ganz laden, dann ausführen (curl | bash)
haupt "$@"
