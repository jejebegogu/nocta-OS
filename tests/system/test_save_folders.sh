#!/bin/bash
# Speicherorte (D-195): nocta-screenshot und nocta-ctl landen im gewählten Ordner, und im üblichen,
# wenn der gewählte fehlt. grim und Zwischenablage sind Attrappen, es geht nur um den Ort.
#   tests/system/test_save_folders.sh [VERZEICHNIS_MIT_PROGRAMMEN]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="$(cd "${1:-$ROOT/target/debug}" && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
fail() { echo "FEHLER: $*" >&2; exit 1; }
mkdir -p "$T/bin" "$T/home/Fotos" "$T/ziel mit Leerzeichen"
# shellcheck disable=SC2016 # HOME gehört der Attrappe
printf '#!/bin/sh\ncat >"$HOME/ablage"\n' >"$T/bin/wl-copy"
for p in notify-send nocta-compositor; do printf '#!/bin/sh\nexit 0\n' >"$T/bin/$p"; done
# shellcheck disable=SC2016 # Die Variablen gehören den Attrappen
{
printf '#!/bin/sh\nfor f; do :; done\necho bild >"$f"\n' >"$T/bin/grim"
printf '#!/bin/sh\ncase $1 in PICTURES) echo "$HOME/Fotos" ;; *) echo "$HOME" ;; esac\n' >"$T/bin/xdg-user-dir"
}
ln -s "$BIN/nocta-ctl" "$T/bin/nocta-ctl"
chmod +x "$T/bin"/*
export PATH="$T/bin:$PATH" HOME="$T/home" NOCTA_LANG=de NOCTA_FROZEN=1 NOCTA_SHOT_OUTPUT=X NOCTA_IPC="$T/keine"
unset XDG_CONFIG_HOME XDG_RUNTIME_DIR XDG_STATE_HOME
shots() { find "$1" -maxdepth 1 -name 'Bildschirmfoto *.png' 2>/dev/null | wc -l; }
shot() { "$ROOT/system/overlay/usr/bin/nocta-screenshot" || fail "Bildschirmfoto scheitert"; }
usual="$HOME/Fotos/Bildschirmfotos"

shot; [ "$(shots "$usual")" = 1 ] || fail "nicht im üblichen Ordner"
nocta-ctl folders set screenshots "$T/ziel mit Leerzeichen" >/dev/null || fail "Setzen scheitert"
shot; [ "$(shots "$T/ziel mit Leerzeichen")" = 1 ] || fail "nicht im gewählten Ordner"
nocta-ctl folders set reports "$T/ziel mit Leerzeichen" >/dev/null
[ "$(nocta-ctl folders path screenshots)" = "$T/ziel mit Leerzeichen" ] || fail "Zweiter Eintrag verdrängt den ersten"
[ "$(nocta-ctl folders path reports)" = "$T/ziel mit Leerzeichen" ] || fail "Ordner für Berichte falsch"
nocta-ctl folders set reports "$T/fehlt" >/dev/null && fail "Fehlender Ordner angenommen"
# Laufwerk abgezogen: üblicher Ordner, die Wahl bleibt gemerkt
rm -r "$T/ziel mit Leerzeichen"
rm "$usual"/*
shot; [ "$(shots "$usual")" = 1 ] || fail "kein Ausweichen, wenn der Ordner fehlt"
nocta-ctl folders | grep -q '"missing":true' || fail "Fehlen wird nicht gemeldet"
nocta-ctl folders reset screenshots >/dev/null
[ "$(nocta-ctl folders path screenshots)" = "$usual" ] || fail "Zurücksetzen wirkt nicht"

# Format (D-210): Vorgabe merken, Unsinn ablehnen, JPEG und GIF landen richtig benannt
rm "$usual"/*
[ "$(nocta-ctl screenshot default)" = "png 5" ] || fail "Vorgabe ist nicht PNG und 5 Sekunden"
nocta-ctl screenshot set format bmp >/dev/null && fail "Unbekanntes Format angenommen"
nocta-ctl screenshot set seconds 7 >/dev/null && fail "Unbekannte Dauer angenommen"
nocta-ctl screenshot set format gif >/dev/null
nocta-ctl screenshot set seconds 10 >/dev/null
[ "$(nocta-ctl screenshot default)" = "gif 10" ] || fail "Vorgabe nicht gemerkt"
shot; [ "$(shots "$usual")" = 1 ] || fail "Druck macht bei Vorgabe GIF kein PNG"
nocta-ctl screenshot set format jpeg >/dev/null
rm "$usual"/*
# shellcheck disable=SC2016 # Die Variablen gehören der Attrappe
printf '#!/bin/sh\ncase "${1:-}" in\n--jpeg) cp "$2" "$3" ;;\n--record) echo "$@" >"$2" ;;\n*) echo "$WAHL" ;;\nesac\n' >"$T/bin/nocta-shot"
chmod +x "$T/bin/nocta-shot"
shot
[ "$(find "$usual" -name '*.jpg' | wc -l)" = 1 ] || fail "kein JPEG"
[ "$(shots "$usual")" = 0 ] || fail "PNG bleibt neben dem JPEG liegen"
WAHL="gif 3 bereich 1,2 30x40" "$ROOT/system/overlay/usr/bin/nocta-screenshot" --bereich
grep -q ' 3 bereich 1,2 30x40$' "$usual"/*.gif || fail "GIF bekommt die Wahl nicht"
sleep 0.3
grep -q '^file:///.*Bildschirmfotos/Bildschirmfoto%20.*gif' "$HOME/ablage" || fail "GIF liegt nicht als Datei in der Zwischenablage"
rm "$usual"/*
WAHL="webp 8 alles" "$ROOT/system/overlay/usr/bin/nocta-screenshot" --bereich
grep -q ' 8 alles$' "$usual"/*.webp || fail "WebP bekommt die Wahl nicht"
WAHL="png 5 bildschirm X" "$ROOT/system/overlay/usr/bin/nocta-screenshot" --bereich
[ "$(shots "$usual")" = 1 ] || fail "PNG aus der Leiste fehlt"
rm "$usual"/*
WAHL="" "$ROOT/system/overlay/usr/bin/nocta-screenshot" --bereich
[ -z "$(ls "$usual")" ] || fail "Abgebrochen und trotzdem gespeichert"
echo "Speicherorte und Formate: in Ordnung"
