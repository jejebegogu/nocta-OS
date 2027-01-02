#!/usr/bin/env bash
# Baut Penumbra als eigenes Paket nocta-notes (D-260), damit es unabhängig von nocta-desktop aktualisiert werden kann.
#   packaging/notes-deb.sh AUSGABE_VERZ [VERSION]
# Ohne VERSION: 0.N.ZEIT. N zählt die Änderungen an Penumbra auf main, ZEIT ist die der letzten davon. So gibt
# derselbe Stand immer dieselbe Nummer. Braucht die ganze Git-Geschichte und die Bauabhängigkeiten aus abbild-bauen.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT=$1
TEILE=(apps/notes shell/Nocta/Design apps/shared i18n/notes.json packaging/notes-deb.sh system/overlay/usr/share/icons/Nocta/scalable/apps/nocta-notes.svg)
VERSION=${2:-}
if [[ -z "$VERSION" ]]; then
    [[ "$(git -C "$ROOT" rev-parse --is-shallow-repository)" == false ]] || { echo "Für die Versionsnummer fehlt die Git-Geschichte" >&2; exit 1; }
    n=$(git -C "$ROOT" rev-list --count --first-parent HEAD -- "${TEILE[@]}")
    zeit=$(TZ=UTC git -C "$ROOT" log -1 --first-parent --format=%cd --date=format-local:%Y%m%d%H%M%S -- "${TEILE[@]}")
    VERSION=0.$n.$zeit
fi
P="$(mktemp -d)"; trap 'rm -rf "$P"' EXIT
D="$P/d" B="${NOCTA_NOTES_BUILD:-$P/b}"
cmake -S "$ROOT/apps/notes" -B "$B" -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr >/dev/null
cmake --build "$B" -j"$(nproc)" --target nocta-notes >/dev/null
install -Dm 0755 "$B/nocta-notes" "$D/usr/bin/nocta-notes"
strip --strip-unneeded "$D/usr/bin/nocta-notes"
install -Dm 0644 "$ROOT/apps/notes/nocta-notes.desktop" "$D/usr/share/applications/nocta-notes.desktop"
# Dasselbe Symbol liegt im Nocta-Thema von nocta-desktop; dieses hier gilt überall sonst
install -Dm 0644 "$ROOT/system/overlay/usr/share/icons/Nocta/scalable/apps/nocta-notes.svg" "$D/usr/share/icons/hicolor/scalable/apps/nocta-notes.svg"
mkdir -p "$D/DEBIAN" "$OUT"
# Replaces ohne Versionsgrenze: Auch ältere Fassungen von nocta-desktop, die Penumbra noch selbst enthalten,
# überschreiben dieses Paket dann nicht
cat > "$D/DEBIAN/control" <<C
Package: nocta-notes
Version: $VERSION
Architecture: amd64
Maintainer: Nocta <nocta@localhost>
Installed-Size: $(du -sk "$D/usr" | cut -f1)
Replaces: nocta-desktop
Depends: libc6 (>= 2.38), libstdc++6, libqt6core6t64, libqt6gui6 | libqt6gui6t64, libqt6qml6, libqt6quick6, libpoppler-qt6-3t64, libpipewire-0.3-0t64, qml6-module-qtquick, qml6-module-qtquick-window, qml6-module-qtquick-layouts, qml6-module-qtquick-templates, qt6-wayland, qt6-svg-plugins, qt6-image-formats-plugins
Section: utils
Priority: optional
Description: Notizbücher für Stift und Finger
 Penumbra, die Schreib-App von Nocta: Tinte, Zettel, PDFs, Vokabelkarten und Rechnen mit der Hand.
C
F="$OUT/nocta-notes_${VERSION}_amd64.deb"
dpkg-deb --root-owner-group -Zxz --build "$D" "$F" >/dev/null
echo "$F"
