#!/usr/bin/env bash
# Baut das eigenständige Paket nocta-sheets (native Charakterbogen-App, D-235). Es läuft neben der HTML-Fassung und fasst
# weder deren Programm noch deren Daten an.   packaging/sheets-deb.sh AUSGABE_VERZ [VERSION]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT=$1 VERSION=${2:-0.1.$(date -u +%Y%m%d%H%M%S)}
P="$(mktemp -d)"; trap 'rm -rf "$P"' EXIT
D="$P/d"
cmake -S "$ROOT/apps/sheets" -B "$P/b" -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr >/dev/null
cmake --build "$P/b" -j"$(nproc)" >/dev/null
DESTDIR="$D" cmake --install "$P/b" >/dev/null
strip --strip-unneeded "$D/usr/bin/nocta-sheets"
install -Dm 0644 "$ROOT/system/overlay/usr/share/icons/Nocta/scalable/apps/nocta-sheet.svg" "$D/usr/share/icons/hicolor/scalable/apps/nocta-sheets.svg"
install -d "$D/usr/share/mime/packages" "$D/DEBIAN" "$OUT"
sed 's/name="nocta-sheet"/name="nocta-sheets"/' "$ROOT/system/overlay/usr/share/mime/packages/nocta-dnd.xml" >"$D/usr/share/mime/packages/nocta-sheets.xml"
chmod 0644 "$D/usr/share/mime/packages/nocta-sheets.xml"
cat >"$D/DEBIAN/control" <<C
Package: nocta-sheets
Version: $VERSION
Architecture: amd64
Maintainer: Nocta <nocta@localhost>
Installed-Size: $(du -sk "$D/usr" | cut -f1)
Depends: libc6 (>= 2.38), libstdc++6, libqt6core6t64 (>= 6.4), libqt6gui6 | libqt6gui6t64, libqt6network6 | libqt6network6t64, libqt6qml6, libqt6quick6, qml6-module-qtquick, qml6-module-qtquick-window, qml6-module-qtqml-models, qml6-module-qtqml-workerscript, qt6-wayland, qt6-image-formats-plugins, qt6-svg-plugins, fonts-inter
Recommends: nocta-desktop, fonts-jetbrains-mono, shared-mime-info, desktop-file-utils
Section: games
Priority: optional
Description: Character Sheets: D&D character sheets, campaigns and notes
 Native Qt app in the look of Nocta. Reads and writes .dnd campaign files,
 exports the sheet as PDF, stores everything on this computer.
C
F="$OUT/nocta-sheets_${VERSION}_amd64.deb"
dpkg-deb --root-owner-group -Zxz --build "$D" "$F" >/dev/null
echo "$F"
