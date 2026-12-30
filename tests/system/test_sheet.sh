#!/bin/bash
# Charakterbögen (D-233): Starter, .dnd-Dateien, Einzeldatei und ihr Aufräumen. Chromium ist eine Attrappe.
set -euo pipefail
R="$(cd "$(dirname "$0")/../.." && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
fail() { echo "FEHLER: $*" >&2; exit 1; }
export HOME="$T/home" UMBRA_CHROMIUM="$T/chromium"
unset XDG_DATA_HOME XDG_CACHE_HOME
mkdir -p "$HOME"
printf '#!/bin/sh\nprintf "%%s\\n" "$@" >"%s/args"\n' "$T" >"$T/chromium"; chmod +x "$T/chromium"
"$R/packaging/sheet-datei.sh" "$T/app.run"
NOCTA_SHEET_NO_START=1 sh "$T/app.run" >/dev/null
app="$HOME/.local/bin/nocta-sheet"
grep -q "^Exec=\"$app\" %f" "$HOME/.local/share/applications/nocta-sheet.desktop" || fail "Exec im Startmenü"
echo '{"format":"nocta-sheets","campaign":{"name":"\u2028</script>"}}' >"$T/a.dnd"
"$app" "$T/a.dnd"
js=$(sed -n 's/^--app=.*#file:\/\///p' "$T/args")
grep -q '^openDnd({"format": "nocta-sheets"' "$js" || fail "Kampagne nicht übergeben"
[ "$(stat -c %a "$js")" = 600 ] || fail "Kampagne für andere lesbar"
echo 'alert(1)' >"$T/b.dnd"
"$app" "$T/b.dnd" 2>/dev/null && fail "Unsinn angenommen"
id=$(python3 -c 'import base64,hashlib,json,sys; k=base64.b64decode(json.load(open(sys.argv[1]))["key"]); print("".join(chr(97+int(c,16)) for c in hashlib.sha256(k).hexdigest()[:32]))' "$R/system/overlay/usr/share/nocta/sheet/links/manifest.json")
grep -q "chrome-extension://$id/" "$HOME/.local/share/nocta/charakterboegen/NativeMessagingHosts/de.nocta.sheet.json" || fail "Erweiterung darf keine Links öffnen"
echo "nocta-sheet: ok"
