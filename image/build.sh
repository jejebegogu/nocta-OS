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
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT_DIR/build/nocta.img}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/nocta-image.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
SUITE="${NOCTA_SUITE:-trixie}"
SIZE_MB="${NOCTA_SIZE_MB:-4096}"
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
if [[ -n "${NOCTA_BIN_DIR:-}" ]]; then
    for b in nocta-compositor nocta-run nocta-panel nocta-dock nocta-launcher nocta-control nocta-notifyd nocta-notifications nocta-lock nocta-greeter nocta-ctl nocta-sysconf nocta-snapshot nocta-terminal nocta-update-check nocta-install nocta-winget; do
        if [[ -x "$NOCTA_BIN_DIR/$b" ]]; then cp "$NOCTA_BIN_DIR/$b" "$STAGE/bin/"; fi
    done
fi
# Optional: NOCTA_EXTRA_ROOT=Verzeichnisbaum, der so ins Root-Dateisystem kommt (z. B. per
# „cmake --install“ mit DESTDIR gebaute Qt-Apps wie nocta-settings samt QML-Modul).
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
unshare --map-root-user --map-auto bash "$STAGE/image/mkroot.sh" "$WORK" "$ROOTFS_TAR" "$ROOTFS" "$ROOT_MB"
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
