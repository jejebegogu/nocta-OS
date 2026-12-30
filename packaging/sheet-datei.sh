#!/bin/sh
# Charakterbögen als eine einzelne Datei, für Rechner ohne das passende Nocta-Update (D-233).
#   packaging/sheet-datei.sh AUSGABE
# Die Datei installiert sich nach ~/.local (kein root) und startet die App. Kommt die App später mit Nocta, räumt
# nocta-sheet die Fassung in ~/.local beim nächsten Start selbst weg; die Kampagnen bleiben.
set -eu
O="$(cd "$(dirname "$0")/.." && pwd)/system/overlay/usr"
{
    cat <<'S'
#!/bin/sh
set -eu
L="$HOME/.local"
mkdir -p "$L/bin" "$L/share/icons/hicolor/scalable/apps" "$L/share/applications" "$L/share/mime/packages"
sed '1,/^__DATEN__$/d' "$0" | base64 -d | tar -xzf - -C "$L"
mv "$L/share/icons/Nocta/scalable/apps/nocta-sheet.svg" "$L/share/icons/hicolor/scalable/apps/"
rmdir -p "$L/share/icons/Nocta/scalable/apps" 2>/dev/null || true
class="chrome-_$(printf %s "$L/share/nocta/sheet/index.html" | tr / _)-Default"
sed -i "s|^Exec=.*|Exec=\"$L/bin/nocta-sheet\" %f|; s|^StartupWMClass=.*|StartupWMClass=$class|" "$L/share/applications/nocta-sheet.desktop"
update-mime-database "$L/share/mime" 2>/dev/null || true
update-desktop-database "$L/share/applications" 2>/dev/null || true
echo "Character Sheets is installed. You find it in the start menu."
if [ -z "${NOCTA_SHEET_NO_START:-}" ]; then "$L/bin/nocta-sheet" >/dev/null 2>&1 & fi
exit 0
__DATEN__
S
    tar -czf - --owner=0 --group=0 -C "$O" bin/nocta-sheet share/nocta/sheet share/icons/Nocta/scalable/apps/nocta-sheet.svg \
        share/applications/nocta-sheet.desktop share/mime/packages/nocta-dnd.xml | base64
} >"$1"
chmod +x "$1"
