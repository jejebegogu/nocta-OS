#!/usr/bin/env bash
# Baut das Debian-Paket nocta-desktop aus den fertigen Nocta-Teilen (Update-Weg, KI-HW-001):
# Rust-Programme, Qt-Apps samt QML-Modul und die Systemdateien unter /usr aus system/overlay.
# /etc bleibt draußen (Konfiguration gehört dem System; Änderungen dort kommen über Migrationen).
#   packaging/build-deb.sh BIN_DIR EXTRA_ROOT AUSGABE_VERZ [VERSION]
# Ohne VERSION: 0.JJJJMMTT.HHMMSS (steigt mit jedem Bau; ohne „+“, das GitHub in Dateinamen von
# Release-Anhängen ersetzt). Braucht dpkg-deb, kein root (--root-owner-group).
set -euo pipefail
BIN=$1 EXTRA=$2 OUT=$3
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VERSION=${4:-0.$(date -u +%Y%m%d.%H%M%S)}
P="$(mktemp -d)"; trap 'rm -rf "$P"' EXIT
D="$P/nocta-desktop"
mkdir -p "$D/DEBIAN" "$D/usr/bin" "$OUT"
# Dieselbe Liste wie image/build.sh
for b in nocta-compositor nocta-run nocta-panel nocta-widgets nocta-dock nocta-launcher nocta-control nocta-notifyd nocta-sounds nocta-notifications nocta-lock nocta-greeter nocta-ctl nocta-sysconf nocta-snapshot nocta-terminal nocta-update-check nocta-install nocta-winget nocta-flatpak; do
    [[ -x "$BIN/$b" ]] && install -m 0755 "$BIN/$b" "$D/usr/bin/$b" && { strip --strip-unneeded "$D/usr/bin/$b" 2>/dev/null || true; }
done
# Systemdateien unter /usr (Skripte, Startdienste, Symbole …)
[[ -d "$ROOT_DIR/system/overlay/usr" ]] && cp -rT --no-preserve=ownership "$ROOT_DIR/system/overlay/usr" "$D/usr"
for d in "$ROOT_DIR"/crates/*/*.desktop; do
    n=$(basename "$d" .desktop)
    [[ -x "$D/usr/bin/$n" ]] && install -Dm 0644 "$d" "$D/usr/share/applications/$n.desktop"
done
# Qt-Apps und QML-Modul (cmake --install mit DESTDIR), nur der /usr-Teil
[[ -n "$EXTRA" && -d "$EXTRA/usr" ]] && cp -rT --no-preserve=ownership "$EXTRA/usr" "$D/usr"
chmod -R u+rwX,go+rX,go-w "$D/usr"
SIZE=$(du -sk "$D/usr" | cut -f1)
cat > "$D/DEBIAN/control" <<C
Package: nocta-desktop
Version: $VERSION
Architecture: amd64
Maintainer: Nocta <nocta@localhost>
Installed-Size: $SIZE
Depends: greetd, fish, foot, seatd, qt6-svg-plugins, upower, libsecret-tools
Recommends: ffmpeg
Section: x11
Priority: optional
Description: Nocta-Oberfläche: Compositor, Shell, Apps und Windows-Schicht
 Eigene Teile von Nocta OS (Debian 13). Wird über die Nocta-Paketquelle aktualisiert.
C
cat > "$D/DEBIAN/postinst" <<'S'
#!/bin/sh
set -e
# Kernel-Abbild auf der ESP/Boot-Partition aktuell halten und Dienste neu einlesen
[ -x /usr/lib/nocta/esp-sync ] && /usr/lib/nocta/esp-sync >/dev/null 2>&1 || true
command -v systemctl >/dev/null && systemctl daemon-reload >/dev/null 2>&1 || true
exit 0
S
chmod 0755 "$D/DEBIAN/postinst"
dpkg-deb --root-owner-group -Zxz --build "$D" "$OUT/nocta-desktop_${VERSION}_amd64.deb" >/dev/null
echo "$OUT/nocta-desktop_${VERSION}_amd64.deb"
