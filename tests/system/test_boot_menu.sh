#!/bin/sh
# Prüft system/overlay/usr/lib/nocta/boot-menu mit einer ESP als Verzeichnis und einem
# nachgebauten efibootmgr. Verändert nichts am Rechner.
set -eu
HERE=$(cd "$(dirname "$0")/../.." && pwd)
W=$(mktemp -d)
trap 'rm -rf "${W:?}"' EXIT
U=5ca1ab1e-0000-4000-8000-0000000000aa
VAR="$W/vars/LoaderDevicePartUUID-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"
mkdir -p "$W/bin" "$W/vars" "$W/esp/EFI/systemd" "$W/esp/EFI/Microsoft/Boot"
echo "#### LoaderInfo: systemd-boot 257 ####" > "$W/esp/EFI/systemd/systemd-bootx64.efi"
echo windows > "$W/esp/EFI/Microsoft/Boot/bootmgfw.efi"
echo neu > "$W/nocta-boot.efi"
{ printf '\006\000\000\000'; printf '%s\0' "$U" | tr 'a-f' 'A-F' | iconv -f UTF-8 -t UTF-16LE; } > "$VAR"
# Zustand des Nachbaus: order, cur, entries
cat > "$W/bin/efibootmgr" <<'S'
#!/bin/sh
case "$*" in
-v) echo "BootCurrent: $(cat "$STATE/cur")"; echo "Timeout: 1 seconds"; echo "BootOrder: $(cat "$STATE/order")"; cat "$STATE/entries" ;;
*--create-only*) printf '%s\n' 'Boot0007* Nocta Boot Manager	HD(1,GPT,5ca1ab1e-0000-4000-8000-0000000000aa,0x800,0x32000)/\EFI\nocta\nocta-boot.efi' >> "$STATE/entries" ;;
*--bootorder*) for a; do :; done; echo "$a" > "$STATE/order" ;;
esac
S
chmod +x "$W/bin/efibootmgr"
export STATE="$W" PATH="$W/bin:$PATH" NOCTA_ESP="$W/esp" NOCTA_EFIVARS="$W/vars" NOCTA_BOOT_EFI="$W/nocta-boot.efi"
echo 0003 > "$W/cur"
echo "0001,0003,0002" > "$W/order"
{
    printf '%s\n' "Boot0001* Windows Boot Manager	HD(1,GPT,$U,0x800,0x32000)/\\EFI\\Microsoft\\Boot\\bootmgfw.efi"
    printf '%s\n' "Boot0003* Nocta	HD(1,GPT,$U,0x800,0x32000)/\\EFI\\systemd\\systemd-bootx64.efi"
} > "$W/entries"
run() { "$HERE/system/overlay/usr/lib/nocta/boot-menu"; }
fail() { echo "FEHLER: $*" >&2; exit 1; }

out=$(run)
[ "$out" = "boot-menu: aktualisiert (Programm und UEFI-Eintrag 0007)" ] || fail "erster Lauf: $out"
cmp "$W/nocta-boot.efi" "$W/esp/EFI/nocta/nocta-boot.efi" || fail "Programm fehlt auf der ESP"
[ "$(cat "$W/order")" = "0001,0007,0003,0002" ] || fail "Reihenfolge $(cat "$W/order"): Windows muss vorn bleiben, das alte Menü dahinter"
[ "$(cat "$W/esp/EFI/Microsoft/Boot/bootmgfw.efi")" = windows ] || fail "Windows verändert"
out=$(run)
[ "$out" = "boot-menu: aktuell" ] || fail "zweiter Lauf: $out"
# Eine im BIOS geänderte Reihenfolge bleibt beim Update stehen
echo "0003,0007,0001" > "$W/order"
echo neuer > "$W/nocta-boot.efi"
out=$(run)
[ "$out" = "boot-menu: aktualisiert (Programm)" ] || fail "Update: $out"
[ "$(cat "$W/order")" = "0003,0007,0001" ] || fail "Reihenfolge nach Update verändert"
# Ohne systemd-boot auf der ESP: nichts tun
echo fremd > "$W/esp/EFI/systemd/systemd-bootx64.efi"
echo dritter > "$W/nocta-boot.efi"
case "$(run)" in *"kein systemd-boot"*) ;; *) fail "ohne systemd-boot" ;; esac
[ "$(cat "$W/esp/EFI/nocta/nocta-boot.efi")" = neuer ] || fail "ESP trotzdem verändert"
mv "$VAR" "$W/weg"
case "$(run)" in *"nicht mit systemd-boot"*) ;; *) fail "ohne Loader-Variable" ;; esac
echo "boot-menu: alle Prüfungen bestanden"
