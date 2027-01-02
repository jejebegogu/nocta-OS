#!/usr/bin/env bash
# Baut ein bootfähiges Nocta-Entwicklungsimage (UEFI, GPT, systemd-boot) als Rohdatei.
#
#   image/build.sh [AUSGABE.img]
#
# Läuft ohne root (mmdebstrap --mode=unshare, mkfs.btrfs --rootdir, mtools) und verändert das
# Host-System nicht. Benötigt: mmdebstrap, dosfstools, mtools, fdisk (sfdisk), uidmap; für
# NOCTA_ROOTFS=ext4 zusätzlich e2fsprogs. mkfs.btrfs kommt aus dem gebauten Debian-Root selbst
# (btrfs-progs ≥ 6.11 für --subvol; der Host hat oft eine ältere Version).
# Root-Dateisystem: Btrfs mit Subvolumes @ (Standard), @home, @snapshots (D-009, D-024).
# Optional: NOCTA_BIN_DIR=Verzeichnis mit fertig gebauten Nocta-Binärdateien (z. B. target/release).
# Reproduzierbarkeit: SOURCE_DATE_EPOCH und NOCTA_SNAPSHOT (snapshot.debian.org-Zeitstempel) setzen.
# Optional: NOCTA_ISO=Pfad – zusätzlich eine startfähige ISO (UEFI, CD/DVD und USB-Stick, Live-
# System mit Installer, D-033). Benötigt dann squashfs-tools und xorriso.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT_DIR/build/nocta.img}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/nocta-image.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
SUITE="${NOCTA_SUITE:-trixie}"
# NVIDIA-Treiber (D-037): Standard an; NOCTA_NVIDIA=0 baut ohne (kleiner, schneller, offline)
NVIDIA="${NOCTA_NVIDIA:-1}"
if [[ "$NVIDIA" == 1 ]]; then SIZE_MB="${NOCTA_SIZE_MB:-11264}"; else SIZE_MB="${NOCTA_SIZE_MB:-7680}"; fi
ESP_MB=256
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$ROOT_DIR" log -1 --format=%ct 2>/dev/null || date +%s)}"

if [[ -n "${NOCTA_SNAPSHOT:-}" ]]; then
    MIRROR="http://snapshot.debian.org/archive/debian/${NOCTA_SNAPSHOT}"
else
    MIRROR="http://deb.debian.org/debian"
fi

# Im User-Namespace von mmdebstrap ist $HOME des Aufrufers oft nicht lesbar (z. B. CI: 0750).
# Deshalb alles, was der Hook braucht, in ein lesbares Staging-Verzeichnis kopieren.
STAGE="$WORK/stage"
mkdir -p "$STAGE/image" "$STAGE/system" "$STAGE/bin" "$STAGE/desktop"
cp "$ROOT_DIR"/crates/*/*.desktop "$STAGE/desktop/" 2>/dev/null || true
cp "$ROOT_DIR/image/customize.sh" "$ROOT_DIR/image/mkroot.sh" "$STAGE/image/"
cp -r "$ROOT_DIR/system/overlay" "$STAGE/system/"
[[ "$NVIDIA" == 1 ]] && touch "$STAGE/nvidia"
if [[ -n "${NOCTA_BIN_DIR:-}" ]]; then
    for b in nocta-compositor nocta-run nocta-panel nocta-widgets nocta-dock nocta-launcher nocta-control nocta-notifyd nocta-sounds nocta-notifications nocta-lock nocta-shot nocta-greeter nocta-ctl nocta-sysconf nocta-snapshot nocta-terminal nocta-update-check nocta-install nocta-winget nocta-flatpak nocta-portal nocta-gpu-wach nocta-umbra-video; do
        if [[ -x "$NOCTA_BIN_DIR/$b" ]]; then cp "$NOCTA_BIN_DIR/$b" "$STAGE/bin/"; fi
    done
fi
# Optional: NOCTA_EXTRA_ROOT=Verzeichnisbaum, der so ins Root-Dateisystem kommt (z. B. per
# „cmake --install“ mit DESTDIR gebaute Qt-Apps wie nocta-settings samt QML-Modul).
# Optional: NOCTA_DEB_DIR=Verzeichnis mit nocta-desktop_*.deb und nocta-notes_*.deb (packaging/). Das
# wird im Abbild per dpkg registriert, damit spätere Versionen als Update kommen (D-036).
if [[ -n "${NOCTA_DEB_DIR:-}" && -d "$NOCTA_DEB_DIR" ]]; then
    mkdir -p "$STAGE/deb" && cp "$NOCTA_DEB_DIR"/*.deb "$STAGE/deb/"
fi
if [[ -n "${NOCTA_EXTRA_ROOT:-}" && -d "$NOCTA_EXTRA_ROOT" ]]; then
    cp -r "$NOCTA_EXTRA_ROOT" "$STAGE/extra"
fi
chmod 755 "$WORK"
chmod -R a+rX "$STAGE"

PACKAGES="$(grep -v '^\s*#' "$ROOT_DIR/image/packages.txt" | grep -v '^\s*$' | paste -sd, -)"
mkdir -p "$(dirname "$OUT")"
ROOTFS_TAR="$WORK/rootfs.tar"

echo "==> Root-Dateisystem ($SUITE) mit mmdebstrap"
mmdebstrap --mode="${NOCTA_MMDEBSTRAP_MODE:-unshare}" --variant=important \
    --components="main,contrib,non-free-firmware" \
    --include="$PACKAGES" \
    --customize-hook="$STAGE/image/customize.sh \"\$1\" \"$STAGE\"" \
    "$SUITE" "$ROOTFS_TAR" "$MIRROR"

ROOTFS="${NOCTA_ROOTFS:-btrfs}"
echo "==> $ROOTFS-Dateisystem erzeugen"
ROOT_MB=$((SIZE_MB - ESP_MB - 2))
SQUASH=""
[[ -n "${NOCTA_ISO:-}" ]] && SQUASH="$WORK/root.squashfs"
NOCTA_SQUASHFS="$SQUASH" unshare --map-root-user --map-auto bash "$STAGE/image/mkroot.sh" "$WORK" "$ROOTFS_TAR" "$ROOTFS" "$ROOT_MB"
rm -f "$ROOTFS_TAR"

echo "==> EFI-Systempartition (systemd-boot)"
KVER="$(ls "$WORK/boot" | sed -n 's/^vmlinuz-//p' | sort -V | tail -1)"
[[ -n "$KVER" ]] || { echo "Kein Kernel im Image gefunden" >&2; exit 1; }
mkfs.fat -F 32 -n NOCTA-ESP -C "$WORK/esp.fat" $((ESP_MB * 1024)) >/dev/null
export MTOOLS_SKIP_CHECK=1
mmd -i "$WORK/esp.fat" ::/EFI ::/EFI/BOOT ::/loader ::/loader/entries ::/nocta
mcopy -i "$WORK/esp.fat" "$WORK/boot/systemd-bootx64.efi" ::/EFI/BOOT/BOOTX64.EFI
mcopy -i "$WORK/esp.fat" "$WORK/boot/vmlinuz-$KVER" ::/nocta/vmlinuz
mcopy -i "$WORK/esp.fat" "$WORK/boot/initrd.img-$KVER" ::/nocta/initrd.img
printf 'default nocta.conf\ntimeout 3\nconsole-mode keep\n' > "$WORK/loader.conf"
printf 'title   Nocta (Entwicklung)\nlinux   /nocta/vmlinuz\ninitrd  /nocta/initrd.img\noptions root=LABEL=nocta-root rootfstype=%s rw quiet console=tty0 console=ttyS0,115200\n' "$ROOTFS" > "$WORK/nocta.conf"
mcopy -i "$WORK/esp.fat" "$WORK/loader.conf" ::/loader/loader.conf
mcopy -i "$WORK/esp.fat" "$WORK/nocta.conf" ::/loader/entries/nocta.conf
# Live-Modus (D-027): Medium bleibt unverändert, Installer startet sofort
printf 'title   Nocta Live (installieren)\nlinux   /nocta/vmlinuz\ninitrd  /nocta/initrd.img\noptions root=LABEL=nocta-root rootfstype=%s ro nocta.live quiet console=tty0 console=ttyS0,115200\n' "$ROOTFS" > "$WORK/nocta-live.conf"
mcopy -i "$WORK/esp.fat" "$WORK/nocta-live.conf" ::/loader/entries/nocta-live.conf

echo "==> Disk-Image zusammensetzen"
truncate -s "${SIZE_MB}M" "$OUT"
sfdisk -q "$OUT" <<SFDISK
label: gpt
start=2048, size=$((ESP_MB * 2048)), type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="ESP"
start=$((2048 + ESP_MB * 2048)), type=4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709, name="nocta-root"
SFDISK
dd if="$WORK/esp.fat" of="$OUT" bs=1M seek=1 conv=notrunc status=none
dd if="$WORK/root.img" of="$OUT" bs=1M seek=$((1 + ESP_MB)) conv=notrunc status=none
echo "==> Fertig: $OUT (Kernel $KVER)"

if [[ -n "${NOCTA_ISO:-}" ]]; then
    echo "==> ISO (D-033)"
    # UEFI-Startdatei (El Torito, zugleich GPT-Partition für USB-Sticks): systemd-boot, Kernel, initrd
    K=$(stat -c %s "$WORK/boot/vmlinuz-$KVER") I=$(stat -c %s "$WORK/boot/initrd.img-$KVER")
    EFI_KB=$(( (K + I) / 1024 + 8192 ))
    mkfs.fat -F 32 -n NOCTA-EFI -C "$WORK/efiboot.img" "$EFI_KB" >/dev/null
    mmd -i "$WORK/efiboot.img" ::/EFI ::/EFI/BOOT ::/loader ::/loader/entries ::/nocta
    mcopy -i "$WORK/efiboot.img" "$WORK/boot/systemd-bootx64.efi" ::/EFI/BOOT/BOOTX64.EFI
    mcopy -i "$WORK/efiboot.img" "$WORK/boot/vmlinuz-$KVER" ::/nocta/vmlinuz
    mcopy -i "$WORK/efiboot.img" "$WORK/boot/initrd.img-$KVER" ::/nocta/initrd.img
    printf 'default nocta-iso.conf\ntimeout 5\nconsole-mode keep\n' > "$WORK/iso-loader.conf"
    # Bildschirm (tty0) als letzte, also Hauptkonsole: Startmeldungen, Fehler und eine Notfall-
    # Shell erscheinen sichtbar, nicht nur auf der seriellen Schnittstelle. Ohne quiet, damit man
    # beim Ausprobieren auf fremder Hardware sieht, wo es hängt.
    ISO_OPTS="boot=nocta-iso nocta.live console=ttyS0,115200 console=tty0"
    entry() { printf 'title   %s\nsort-key %s\nlinux   /nocta/vmlinuz\ninitrd  /nocta/initrd.img\noptions %s\n' "$1" "$2" "$3" > "$WORK/$4"; mcopy -i "$WORK/efiboot.img" "$WORK/$4" "::/loader/entries/$4"; }
    entry "Nocta Live (ausprobieren und installieren)" a "$ISO_OPTS" nocta-iso.conf
    # Rückfall bei Grafikproblemen: nur Firmware-Framebuffer (simpledrm), Software-Rendering
    entry "Nocta Live (sicherer Grafikmodus)" b "$ISO_OPTS nomodeset module_blacklist=nvidia,nvidia_drm,nvidia_modeset,nvidia_uvm nocta.softgl" nocta-iso-safe.conf
    # Ohne Oberfläche, Anmeldung auf der Textkonsole (Fehlersuche)
    entry "Nocta Live (nur Textkonsole)" c "$ISO_OPTS systemd.unit=multi-user.target" nocta-iso-text.conf
    mcopy -i "$WORK/efiboot.img" "$WORK/iso-loader.conf" ::/loader/loader.conf
    mkdir -p "$WORK/iso/nocta"
    mv "$SQUASH" "$WORK/iso/nocta/root.squashfs"
    printf 'Nocta %s (Kernel %s)\n' "$(git -C "$ROOT_DIR" rev-parse --short HEAD 2>/dev/null || echo ?)" "$KVER" > "$WORK/iso/nocta/version.txt"
    mkdir -p "$(dirname "$NOCTA_ISO")"
    xorriso -as mkisofs -quiet -iso-level 3 -V NOCTA_ISO -R -J -o "$NOCTA_ISO" \
        -partition_offset 16 -append_partition 2 0xef "$WORK/efiboot.img" -appended_part_as_gpt \
        -e --interval:appended_partition_2:all:: -no-emul-boot \
        "$WORK/iso"
    echo "==> Fertig: $NOCTA_ISO"
fi
