#!/usr/bin/env bash
# Läuft in einem User-Namespace (unshare --map-root-user --map-auto, aufgerufen von build.sh):
# entpackt das Root-Archiv und erzeugt daraus das Root-Dateisystem.
#   mkroot.sh WORK ROOTFS_TAR btrfs|ext4 GRÖSSE_MB
# Ergebnis: WORK/root.img, Kernel/initrd/systemd-boot in WORK/boot.
set -euo pipefail
WORK="$1" TAR="$2" FS="$3" MB="$4"
TOP="$WORK/top"
R="$TOP/@"
mkdir -p "$R" "$WORK/boot"
# /dev auslassen: Gerätedateien sind im Namespace nicht anlegbar (zur Laufzeit: devtmpfs)
tar -C "$R" -xpf "$TAR" --numeric-owner --exclude='./dev/*'
cp "$R"/boot/vmlinuz-* "$R"/boot/initrd.img-* "$WORK/boot/"
cp "$R/usr/lib/systemd/boot/efi/systemd-bootx64.efi" "$WORK/boot/"

if [[ "$FS" == btrfs ]]; then
    # Subvolumes (D-009, D-024): @ = System (Standard-Subvolume, wird beim Zurücksetzen ersetzt),
    # @home und @snapshots bleiben dabei unberührt.
    mkdir -p "$TOP/@home" "$TOP/@snapshots" "$R/.snapshots"
    chmod 750 "$TOP/@snapshots"
    if [[ -n "$(ls -A "$R/home")" ]]; then mv "$R"/home/* "$TOP/@home/"; fi
    printf 'LABEL=nocta-root /home btrfs subvol=@home 0 0\nLABEL=nocta-root /.snapshots btrfs subvol=@snapshots 0 0\n' >> "$R/etc/fstab"
    MKFS=""
    for m in "$R/usr/sbin/mkfs.btrfs" "$R/usr/bin/mkfs.btrfs"; do [[ -x "$m" ]] && MKFS="$m"; done
    [[ -n "$MKFS" ]] || { echo "mkfs.btrfs fehlt im Root (Paket btrfs-progs)" >&2; exit 1; }
    truncate -s "${MB}M" "$WORK/root.img"
    # Debian-Binärdatei (btrfs-progs ≥ 6.11 für --subvol) mit Lader und Bibliotheken des
    # gebauten Roots ausführen – der Build-Host hat oft eine ältere Version.
    LIB="$R/usr/lib/x86_64-linux-gnu"
    "$LIB/ld-linux-x86-64.so.2" --library-path "$LIB" "$MKFS" -q -L nocta-root --rootdir "$TOP" \
        --subvol default:@ --subvol rw:@home --subvol rw:@snapshots "$WORK/root.img"
    # mkfs.btrfs vergrößert die Datei still, wenn der Inhalt nicht passt; dann startet das Abbild
    # nicht (Btrfs größer als die Partition). Lieber hier abbrechen.
    got=$(stat -c %s "$WORK/root.img")
    if (( got > MB * 1024 * 1024 )); then
        echo "Root-Dateisystem passt nicht: $((got >> 20)) MiB > ${MB} MiB (NOCTA_SIZE_MB erhöhen)" >&2
        exit 1
    fi
else
    mkfs.ext4 -q -L nocta-root -E root_owner=0:0 -d "$R" "$WORK/root.img" "${MB}M"
fi
# ISO (D-033): dasselbe System zusätzlich als squashfs (ohne /home-Inhalt, der Live-Benutzer
# bekommt ein frisches Zuhause)
if [[ -n "${NOCTA_SQUASHFS:-}" ]]; then
    mksquashfs "$R" "$NOCTA_SQUASHFS" -comp zstd -noappend -quiet -no-progress
fi
rm -rf "$TOP"
