#!/usr/bin/env bash
# Testplatte für den Dual-Boot-Installer (D-034), aufgebaut wie ein PC mit Windows und deepin:
#   1 ESP 100 MiB (FAT, EFI/Microsoft/Boot/bootmgfw.efi und Windows' EFI/Boot/bootx64.efi)
#   2 Microsoft reserviert 16 MiB   3 „Windows“ NTFS 1 GiB (Zufallsdaten)
#   4 „deepin“ ext4 18 GiB          5 Windows-Wiederherstellung NTFS 500 MiB
#   image/make-dual-disk.sh DATEI ARBEITSVERZ           Platte anlegen, Prüfsummen merken
#   image/make-dual-disk.sh --verify DATEI ARBEITSVERZ  nach der Installation: Partitionen 1–3 und 5
#       unverändert in Tabelle und Inhalt, Windows-Dateien der ESP unverändert, systemd-boot dazu
# Mit --free bleibt Platz 4 nicht zugeordnet (Laptop: Windows + freier Platz).
# Mit --two-esp hat die Platte zwei ESPs: 1 ist die von deepin (EFI/deepin, EFI/BOOT), die von
# Windows liegt auf 5 (statt der Wiederherstellung). Der Installer muss die Windows-ESP nehmen
# und 1 bitgenau unverändert lassen.
# sfdisk nennt Partitionen DATEIpN statt DATEIN, wenn der Name auf eine Ziffer endet (mktemp).
# Braucht sfdisk, mkfs.vfat, mtools, mkntfs (ntfs-3g), mkfs.ext4; kein root.
set -Eeuo pipefail
trap 'echo "make-dual-disk.sh: Abbruch in Zeile $LINENO: $BASH_COMMAND" >&2' ERR
VERIFY="" FREE="" TWO=""
while [[ "${1:-}" == --* ]]; do
    case "$1" in --verify) VERIFY=1 ;; --free) FREE=1 ;; --two-esp) TWO=1 ;; esac
    shift
done
DISK=$1 W=$2
# Lage in MiB: Name Start Größe
LAYOUT=("esp 1 100" "msr 101 16" "win 117 1024" "deepin 1141 18432" "rec 19573 500")
# Partition mit Windows' ESP (Nummer, Start in MiB), die andere wird ganz geprüft
if [[ -n "$TWO" ]]; then WESP=5 WOFF=19573 KEEP=("esp 1 100" "msr 101 16" "win 117 1024"); else WESP=1 WOFF=1 KEEP=("msr 101 16" "win 117 1024" "rec 19573 500"); fi
region() { dd if="$DISK" bs=1M skip="$1" count="$2" status=none | sha256sum | cut -d' ' -f1; }
fattype() { mtype -i "$DISK@@${WOFF}M" "$1" 2>/dev/null | sha256sum | cut -d' ' -f1; }

if [[ -n "$VERIFY" ]]; then
    fail=0
    for e in "${KEEP[@]}"; do
        set -- $e
        [[ "$(region "$2" "$3")" == "$(cat "$W/$1.sum")" ]] || { echo "Dual-Boot: Partition $1 wurde verändert!" >&2; fail=1; }
    done
    for f in ::/EFI/Microsoft/Boot/bootmgfw.efi ::/EFI/Boot/bootx64.efi; do
        [[ "$(fattype "$f")" == "$(grep -F "$f" "$W/esp.files" | cut -d' ' -f2)" ]] || { echo "Dual-Boot: $f auf der ESP verändert!" >&2; fail=1; }
    done
    mdir -i "$DISK@@${WOFF}M" ::/EFI/systemd/systemd-bootx64.efi >/dev/null 2>&1 || { echo "Dual-Boot: systemd-boot fehlt auf der ESP" >&2; fail=1; }
    # Partitionstabelle: 1–3 und 5 mit gleicher Lage und Art (auch die ESPs)
    sfdisk -d "$DISK" | grep -E "^${DISK}p?[0-9]" > "$W/table.after"
    for n in 1 2 3 5; do
        before=$(grep -E "^${DISK}p?$n " "$W/table.before" | sed 's/^[^:]*://')
        after=$(grep -E "^${DISK}p?$n " "$W/table.after" | sed 's/^[^:]*://')
        [[ -n "$before" && "$before" == "$after" ]] || { echo "Dual-Boot: Tabelleneintrag $n verändert: $before → $after" >&2; fail=1; }
    done
    echo "Dual-Boot-Platte nach der Installation:"; sed 's/^/  /' "$W/table.after"
    exit $fail
fi

rm -f "$DISK"; truncate -s 20G "$DISK"
sfdisk -q "$DISK" <<T
label: gpt
start=2048, size=204800, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="EFI system partition"
start=206848, size=32768, type=E3C9E316-0B5C-4DB8-817D-F92DF00215AE, name="Microsoft reserved partition"
start=239616, size=2097152, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name="Basic data partition"
$([[ -n "$FREE" ]] || echo 'start=2336768, size=37748736, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, name="Roota"')
$([[ -n "$FREE" ]] && echo '5 : ')start=40085504, size=1024000, type=$([[ -n "$TWO" ]] && echo C12A7328-F81F-11D2-BA4B-00A0C93EC93B || echo DE94BBA4-06D1-4D40-A16A-BFD50179D6AC), name="Recovery"
T
# Windows-ESP (bei --two-esp in Platz 5, sonst 1)
WIMG="$W/esp"; [[ -n "$TWO" ]] && WIMG="$W/rec"
mkfs.vfat -C -n SYSTEM "$WIMG" $(( (TWO ? 500 : 100) * 1024 )) >/dev/null
mmd -i "$WIMG" ::/EFI ::/EFI/Microsoft ::/EFI/Microsoft/Boot ::/EFI/Boot
head -c 1500000 /dev/urandom > "$W/bootmgfw.efi"
head -c 1500000 /dev/urandom > "$W/bootx64.efi"
mcopy -i "$WIMG" "$W/bootmgfw.efi" ::/EFI/Microsoft/Boot/bootmgfw.efi
mcopy -i "$WIMG" "$W/bootx64.efi" ::/EFI/Boot/bootx64.efi
if [[ -n "$TWO" ]]; then
    # ESP von deepin: GRUB und eigener Rückfallpfad
    mkfs.vfat -C -n DEEPIN "$W/esp" $((100 * 1024)) >/dev/null
    mmd -i "$W/esp" ::/EFI ::/EFI/deepin ::/EFI/BOOT
    head -c 900000 /dev/urandom > "$W/grubx64.efi"
    mcopy -i "$W/esp" "$W/grubx64.efi" ::/EFI/deepin/grubx64.efi
    mcopy -i "$W/esp" "$W/grubx64.efi" ::/EFI/BOOT/BOOTX64.EFI
fi
truncate -s 16M "$W/msr"; head -c 4M /dev/urandom | dd of="$W/msr" conv=notrunc status=none
truncate -s 1024M "$W/win"; mkntfs -q -F -Q -L Windows "$W/win" >/dev/null 2>&1
head -c 64M /dev/urandom | dd of="$W/win" bs=1M seek=512 conv=notrunc status=none
truncate -s 18432M "$W/deepin"; mkfs.ext4 -q -F -L deepin "$W/deepin"
[[ -n "$TWO" ]] || { truncate -s 500M "$W/rec"; mkntfs -q -F -Q "$W/rec" >/dev/null 2>&1; }
for e in "${LAYOUT[@]}"; do
    set -- $e
    [[ -n "$FREE" && $1 == deepin ]] && { rm -f "$W/deepin"; continue; }
    dd if="$W/$1" of="$DISK" bs=1M seek="$2" conv=notrunc,sparse status=none
    rm -f "$W/$1"
    region "$2" "$3" > "$W/$1.sum"
done
: > "$W/esp.files"
for f in ::/EFI/Microsoft/Boot/bootmgfw.efi ::/EFI/Boot/bootx64.efi; do echo "$f $(fattype "$f")" >> "$W/esp.files"; done
sfdisk -d "$DISK" > "$W/table.dump" || { echo "Dual-Boot-Platte: sfdisk -d fehlgeschlagen" >&2; df -h "$(dirname "$DISK")" "$W" >&2; exit 1; }
grep -E "^${DISK}p?[0-9]" "$W/table.dump" > "$W/table.before" || { echo "Dual-Boot-Platte ohne Partitionen:" >&2; cat "$W/table.dump" >&2; df -h "$(dirname "$DISK")" "$W" >&2; exit 1; }
