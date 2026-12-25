#!/usr/bin/env bash
# Meldet dem Widget „Nocta-Bau“, woran die Bau-VM gerade arbeitet (D-162). Läuft im Bau auf dem PC des
# Nutzers und schreibt eine Zeile auf die serielle Konsole der VM; der PC liest sie aus konsole.log.
#   melden.sh 1…5          Schritt beginnt (Namen in crates/nocta-shell/src/build_vm.rs)
#   melden.sh ende STATUS  Lauf zu Ende: success, failure oder cancelled
# Bei GitHub passiert nichts, und eine Meldung lässt den Bau nie scheitern.
set -u
KONSOLE="${NOCTA_BAU_KONSOLE:-/dev/ttyS0}"
[[ "${RUNNER_ENVIRONMENT:-}" == self-hosted && -e "$KONSOLE" ]] || exit 0
merker="${RUNNER_TEMP:-/tmp}/nocta-lauf"
jetzt=$(date +%s)
schritt=$1 ende=""
if [[ "$1" == ende ]]; then
    ende=${2:-failure}
    schritt=$(sed -n 2p "$merker" 2>/dev/null)
fi
[[ "$1" == 1 ]] && rm -f "$merker"
start=$(sed -n 1p "$merker" 2>/dev/null)
printf '%s\n%s\n' "${start:=$jetzt}" "${schritt:=1}" > "$merker"
# Übernommene Pull Requests heißen „Merge pull request …“, der Titel steht in der Zeile darunter
titel=$(git log -1 --format=%s 2>/dev/null)
if [[ "$titel" == "Merge pull request "* ]]; then
    zeile=$(git log -1 --format=%b | sed -n '/./{p;q}')
    titel=${zeile:-$titel}
fi
# Vorn eine Leerzeile, weil auf der Konsole meist „login:“ ohne Zeilenende steht
zeile=$(jq -acn --arg titel "${titel:0:200}" --arg sha "$(git rev-parse --short HEAD 2>/dev/null)" --arg ende "$ende" \
    --argjson schritt "$schritt" --argjson start "$start" --argjson zeit "$jetzt" --argjson lauf "${GITHUB_RUN_ID:-0}" \
    '{titel: $titel, sha: $sha, schritt: $schritt, start: $start, zeit: $zeit, lauf: $lauf, ende: (if $ende == "" then null else $ende end)}') \
    && printf '\nNOCTA-LAUF: %s\n' "$zeile" | timeout 10 sudo tee -a "$KONSOLE" >/dev/null
exit 0
