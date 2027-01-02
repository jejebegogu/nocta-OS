#!/usr/bin/env bash
# Grundlage für schnelle Update-Bauten auf dem PC des Nutzers (D-199): ein fertiges Abbild, das den
# vollen Boot-Test bestanden hat. Solange sich an seinem Aufbau nichts ändert, kommen nur die neuen
# Pakete (nocta-desktop, nocta-notes) hinein, so wie es auch die Geräte per Update bekommen.
#   image/grundlage.sh nehmen DEB_VERZ AUSGABE.img    Kopie mit neuen Paketen; Exit 1: bitte voll bauen
#   image/grundlage.sh merken ABBILD.img              getestetes Abbild als Grundlage behalten (verschiebt es)
#   image/grundlage.sh vergessen                      Grundlage löschen
# Braucht sudo (loop-Mount). NOCTA_GRUNDLAGE: Ordner, NOCTA_GRUNDLAGE_TAGE: danach wieder voll bauen.
set -euo pipefail
cd "$(dirname "$0")/.."
ORDNER="${NOCTA_GRUNDLAGE:-$HOME/nocta-grundlage}"
TAGE="${NOCTA_GRUNDLAGE_TAGE:-7}"
# Alles, was ins Abbild kommt, aber nicht über das Paket, dazu Installer und Startmenü: Deren
# Installationstests laufen nur beim vollen Bau.
TEILE=(image system/overlay/etc packaging/build-deb.sh packaging/notes-deb.sh tests/pe/crt_hello.c
    crates/nocta-install crates/nocta-boot apps/installer
    system/overlay/usr/lib/nocta/esp-sync system/overlay/usr/lib/nocta/boot-menu)

schluessel() { git ls-tree -r HEAD -- "${TEILE[@]}" | sha256sum | cut -d' ' -f1; }
voll() { echo "Voller Bau: $1"; exit 1; }

nehmen() {
    local deb=$1 out=$2 alter
    [[ -f "$ORDNER/nocta.img" && -f "$ORDNER/schluessel" ]] || voll "noch keine Grundlage"
    if [[ "$(cat "$ORDNER/schluessel")" != "$(schluessel)" ]]; then vergessen; voll "Aufbau des Abbilds geändert"; fi
    alter=$(( ($(date +%s) - $(stat -c %Y "$ORDNER/schluessel")) / 86400 ))
    if [[ $alter -ge $TAGE ]]; then vergessen; voll "Grundlage ist $alter Tage alt"; fi

    mkdir -p "$(dirname "$out")"
    cp --reflink=auto --sparse=always "$ORDNER/nocta.img" "$out" || { rm -f "$out"; voll "Kopie gescheitert"; }
    if ! image/grundlage.sh einspielen "$deb" "$out"; then rm -f "$out"; voll "Paket ließ sich nicht einspielen"; fi
}

# Als eigener Prozess: In einer if-Bedingung wäre „set -e“ abgeschaltet
einspielen() {
    local deb=$1 start esp soll ist kver boot
    m=$(mktemp -d)
    trap 'sudo umount -R "$m" 2>/dev/null || true; rmdir "$m" 2>/dev/null || true' EXIT
    start=$(sfdisk --json "$2" | jq -r '.partitiontable.partitions[] | select(.name == "nocta-root") | .start')
    esp=$(sfdisk --json "$2" | jq -r '.partitiontable.partitions[] | select(.name == "ESP") | .start')
    [[ "$start" =~ ^[0-9]+$ && "$esp" =~ ^[0-9]+$ ]]
    sudo mount -o "loop,offset=$((start * 512)),subvol=@" "$2" "$m"
    sudo mount -t proc proc "$m/proc"
    sudo mount --bind /dev "$m/dev"
    sudo mkdir "$m/tmp/neu" && sudo cp "$deb"/nocta-*.deb "$m/tmp/neu/"
    # Ohne /sys: Die Skripte des Pakets sollen kein UEFI und keine Platten des Bau-Rechners sehen
    sudo chroot "$m" env DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8 sh -c 'dpkg -i /tmp/neu/*.deb'
    sudo rm -rf "$m/tmp/neu"
    soll=$(dpkg-deb -f "$deb"/nocta-desktop_*.deb Version)
    ist=$(sudo chroot "$m" dpkg-query -W -f='${Status} ${Version}' nocta-desktop)
    [[ "$ist" == "install ok installed $soll" ]]
    # Das Paket baut das initramfs neu. Auf den Geräten bringt esp-sync es auf die ESP, im chroot nicht
    boot=$(mktemp -d)
    kver=$(find "$m/boot" -name 'vmlinuz-*' -printf '%f\n' | sed 's/^vmlinuz-//' | sort -V | tail -n1)
    sudo cp "$m/boot/vmlinuz-$kver" "$boot/vmlinuz"
    sudo cp "$m/boot/initrd.img-$kver" "$boot/initrd.img"
    sudo chmod a+r "$boot"/*
    sudo umount -R "$m"
    MTOOLS_SKIP_CHECK=1 mcopy -o -i "$2@@$((esp * 512))" "$boot/vmlinuz" "$boot/initrd.img" ::/nocta/
    rm -rf "${boot:?}"
    echo "Eingespielt: nocta-desktop $soll"
}

merken() {
    vergessen
    mkdir -p "$ORDNER"
    mv "$1" "$ORDNER/nocta.img"
    schluessel > "$ORDNER/schluessel"   # zuletzt: erst damit gilt die Grundlage
    echo "Grundlage gemerkt ($(du -sh "$ORDNER" | cut -f1))"
}

vergessen() { rm -rf "${ORDNER:?}"; }

case "${1:-}" in
    nehmen) nehmen "$2" "$3" ;;
    einspielen) einspielen "$2" "$3" ;;
    merken) merken "$2" ;;
    vergessen) vergessen ;;
    *) sed -n '5,7p' "$0" >&2; exit 2 ;;
esac
