#!/usr/bin/env bash
# Baut das Debian-Paket nocta-desktop aus den fertigen Nocta-Teilen (Update-Weg, KI-HW-001):
# Rust-Programme, Qt-Apps samt QML-Modul und die Systemdateien unter /usr aus system/overlay.
# /etc-Dateien kommen nach /usr/share/nocta/etc; /usr/lib/nocta/etc-sync übernimmt sie im postinst
# nur, wo niemand sie selbst geändert hat (D-095). Penumbra hat ein eigenes Paket (notes-deb.sh, D-260); empfohlen statt
# verlangt, weil sonst mit Penumbra auch nocta-desktop entfernt würde.
#   packaging/build-deb.sh BIN_DIR EXTRA_ROOT AUSGABE_VERZ [VERSION]
# Ohne VERSION: 1:0.N.JJJJMMTTHHMMSS (siehe unten; ohne „+“, das GitHub in Dateinamen von
# Release-Anhängen ersetzt). Braucht dpkg-deb, kein root (--root-owner-group).
set -euo pipefail
BIN=$1 EXTRA=$2 OUT=$3
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
# Lesbarer Name (D-141): „Pre-Alpha 0.N“, N zählt mit jedem Stand auf main hoch (Commits der
# Hauptlinie, Start bei 0.48 am 2026-12-25). Paketversion 1:0.N.ZEIT – die Epoche 1 liegt über
# allen früheren 0.JJJJMMTT…-Versionen, damit apt weiter aktualisiert.
COUNT=$(git -C "$(dirname "$0")" rev-list --count --first-parent HEAD 2>/dev/null || echo 0)
N=$((COUNT > 323 ? COUNT - 323 : 0))
# Stufe legt der Nutzer selbst fest (packaging/release-stage): Pre-Alpha, Alpha erst bei Weitergabe
# an Freunde, 1.0 erst mit fertigem Windows-Teil. Die Zahl wechselt die Stufe nie (0.99 → 0.100).
STAGE=$(head -n1 "$ROOT_DIR/packaging/release-stage" 2>/dev/null || echo Pre-Alpha)
NAME="$STAGE 0.$N"
STAMP=$(date -u +%Y%m%d%H%M%S)
VERSION=${4:-1:0.$N.$STAMP}
FILEVER=${VERSION#*:}
P="$(mktemp -d)"; trap 'rm -rf "$P"' EXIT
D="$P/nocta-desktop"
mkdir -p "$D/DEBIAN" "$D/usr/bin" "$OUT"
# Dieselbe Liste wie image/build.sh
for b in nocta-compositor nocta-run nocta-panel nocta-widgets nocta-dock nocta-launcher nocta-control nocta-notifyd nocta-sounds nocta-notifications nocta-lock nocta-shot nocta-greeter nocta-ctl nocta-sysconf nocta-snapshot nocta-terminal nocta-update-check nocta-install nocta-winget nocta-flatpak nocta-portal nocta-gpu-wach nocta-umbra-video; do
    [[ -x "$BIN/$b" ]] && install -m 0755 "$BIN/$b" "$D/usr/bin/$b" && { strip --strip-unneeded "$D/usr/bin/$b" 2>/dev/null || true; }
done
# Systemdateien unter /usr (Skripte, Startdienste, Symbole …)
[[ -d "$ROOT_DIR/system/overlay/usr" ]] && cp -rT --no-preserve=ownership "$ROOT_DIR/system/overlay/usr" "$D/usr"
# /etc-Vorgaben samt Prüfsummen aller je ausgelieferten Fassungen (aus der Git-Geschichte;
# in einem flachen Klon nur die aktuelle Fassung). Daran erkennt etc-sync unveränderte Dateien.
if [[ -d "$ROOT_DIR/system/overlay/etc" ]]; then
    mkdir -p "$D/usr/share/nocta"
    cp -rT --no-preserve=ownership "$ROOT_DIR/system/overlay/etc" "$D/usr/share/nocta/etc"
    (
        cd "$ROOT_DIR"
        find system/overlay/etc -type f | sort | while IFS= read -r f; do
            rel=${f#system/overlay/etc/}
            echo "$(sha256sum "$f" | cut -d' ' -f1)  $rel"
            git log --format=%H -- "$f" 2>/dev/null | while read -r c; do
                git cat-file -e "$c:$f" 2>/dev/null || continue
                echo "$(git show "$c:$f" | sha256sum | cut -d' ' -f1)  $rel"
            done
        done | sort -u
    ) > "$D/usr/share/nocta/etc-known.sha256"
fi
for d in "$ROOT_DIR"/crates/*/*.desktop; do
    n=$(basename "$d" .desktop)
    [[ -x "$D/usr/bin/$n" ]] && install -Dm 0644 "$d" "$D/usr/share/applications/$n.desktop"
done
# Qt-Apps und QML-Modul (cmake --install mit DESTDIR), nur der /usr-Teil
[[ -n "$EXTRA" && -d "$EXTRA/usr" ]] && cp -rT --no-preserve=ownership "$EXTRA/usr" "$D/usr"
chmod -R u+rwX,go+rX,go-w "$D/usr"
install -d "$D/usr/share/nocta"
printf '%s\n%s\n' "$NAME" "$VERSION" > "$D/usr/share/nocta/version"
SIZE=$(du -sk "$D/usr" | cut -f1)
cat > "$D/DEBIAN/control" <<C
Package: nocta-desktop
Version: $VERSION
Architecture: amd64
Maintainer: Nocta <nocta@localhost>
Installed-Size: $SIZE
Depends: network-manager, wpasupplicant, wireless-regdb, bluez, libspa-0.2-bluetooth, power-profiles-daemon, greetd, fish, foot, seatd, qt6-svg-plugins, qt6-image-formats-plugins, upower, libsecret-tools, dconf-gsettings-backend, appstream, xdg-desktop-portal, pipewire, wireplumber, rtkit, swh-plugins, libpipewire-0.3-0t64, libpoppler-qt6-3t64, libarchive13t64, python3
Recommends: nocta-notes, nala, ffmpeg, chromium, chromium-l10n, chromium-sandbox
Section: x11
Priority: optional
Description: Nocta $NAME: Compositor, Shell, Apps und Windows-Schicht
 Eigene Teile von Nocta OS (Debian 13), Stand $NAME (Bau $STAMP).
 Wird über die Nocta-Paketquelle aktualisiert.
C
cat > "$D/DEBIAN/postinst" <<'S'
#!/bin/sh
set -e
# Nocta-Dateien unter /etc nachziehen (D-095), vor esp-sync wegen initramfs-Teilen
[ -x /usr/lib/nocta/etc-sync ] && /usr/lib/nocta/etc-sync || true
# nala soll auch Updates zeigen, die neue Pakete mitbringen (D-242)
[ -x /usr/lib/nocta/nala-config ] && /usr/lib/nocta/nala-config || true
# Kernel-Abbild auf der ESP/Boot-Partition aktuell halten und Dienste neu einlesen
[ -x /usr/lib/nocta/esp-sync ] && /usr/lib/nocta/esp-sync >/dev/null 2>&1 || true
# Grafisches Startmenü (D-110) auf der EFI-Partition aktualisieren und beim UEFI anmelden
[ -x /usr/lib/nocta/boot-menu ] && /usr/lib/nocta/boot-menu || true
# Kernel-Einstellungen für Spiele (D-139) sofort, nicht erst nach dem Neustart
[ -d /run/systemd/system ] && /usr/lib/systemd/systemd-sysctl 60-nocta-spiele.conf >/dev/null 2>&1 || true
command -v systemctl >/dev/null && systemctl daemon-reload >/dev/null 2>&1 || true
exit 0
S
chmod 0755 "$D/DEBIAN/postinst"
dpkg-deb --root-owner-group -Zxz --build "$D" "$OUT/nocta-desktop_${FILEVER}_amd64.deb" >/dev/null
echo "$OUT/nocta-desktop_${FILEVER}_amd64.deb"
