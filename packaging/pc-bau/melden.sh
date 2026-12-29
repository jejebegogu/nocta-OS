#!/usr/bin/env bash
# Meldet dem Widget „Nocta-Bau“, woran die Bau-VM gerade arbeitet (D-162). Läuft im Bau auf dem PC des
# Nutzers und schreibt eine Zeile auf die serielle Konsole der VM; der PC liest sie aus konsole.log.
#   melden.sh 1…5          Schritt beginnt (Namen in crates/nocta-shell/src/build_vm.rs)
#   melden.sh test         Test eines Zweigs beginnt (hat keine Schritte)
#   melden.sh ende STATUS  Lauf zu Ende: success, failure oder cancelled
# Bis zum Ende läuft zuschauen.py mit (Ausgabe und Bild fürs Zuschauerfenster, D-218).
# Bei GitHub passiert nichts, und eine Meldung lässt den Bau nie scheitern.
set -u
KONSOLE="${NOCTA_BAU_KONSOLE:-/dev/ttyS0}"
[[ "${RUNNER_ENVIRONMENT:-}" == self-hosted || -n "${NOCTA_BAU_KONSOLE:-}" ]] && [[ -e "$KONSOLE" ]] || exit 0
merker="${RUNNER_TEMP:-/tmp}/nocta-lauf"
jetzt=$(date +%s)
schritt=$1 ende="" art=bau
zuschauer_weg() {
    local pid
    pid=$(cat "$merker.pid" 2>/dev/null) || return 0
    rm -f "$merker.pid"
    kill "$pid" 2>/dev/null || return 0
    for _ in {1..20}; do kill -0 "$pid" 2>/dev/null || return 0; sleep 0.1; done
    kill -9 "$pid" 2>/dev/null
}
case "$1" in
    1 | test)
        zuschauer_weg
        rm -f "$merker" "$merker.zeile"
        [[ "$1" == test ]] && art=test schritt=1
        ;;
    ende)
        # Erst weg mit dem Zuschauer, er wiederholt sonst den alten Stand
        zuschauer_weg
        ende=${2:-failure}
        schritt=$(sed -n 2p "$merker" 2>/dev/null)
        ;;
esac
start=$(sed -n 1p "$merker" 2>/dev/null)
if [[ -n "$start" ]]; then
    art=$(sed -n 3p "$merker") sha=$(sed -n 4p "$merker") titel=$(sed -n 5p "$merker")
else
    start=$jetzt
    sha=$(git rev-parse --short HEAD 2>/dev/null)
    # Übernommene Pull Requests heißen „Merge pull request …“, der Titel steht in der Zeile darunter
    titel=$(git log -1 --format=%s 2>/dev/null)
    if [[ "$titel" == "Merge pull request "* ]]; then
        zeile=$(git log -1 --format=%b | sed -n '/./{p;q}')
        titel=${zeile:-$titel}
    fi
fi
printf '%s\n' "$start" "${schritt:=1}" "$art" "$sha" "$titel" > "$merker"
# Vorn eine Leerzeile, weil auf der Konsole meist „login:“ ohne Zeilenende steht
zeile=$(jq -acn --arg titel "${titel:0:200}" --arg sha "$sha" --arg ende "$ende" --arg art "$art" \
    --argjson schritt "$schritt" --argjson start "$start" --argjson zeit "$jetzt" --argjson lauf "${GITHUB_RUN_ID:-0}" \
    '{titel: $titel, sha: $sha, art: $art, schritt: $schritt, start: $start, zeit: $zeit, lauf: $lauf, ende: (if $ende == "" then null else $ende end)}') || exit 0
printf '%s\n' "$zeile" > "$merker.neu" && mv "$merker.neu" "$merker.zeile"
printf '\nNOCTA-LAUF: %s\n' "$zeile" | timeout 10 sudo tee -a "$KONSOLE" >/dev/null
if [[ "$1" == 1 || "$1" == test ]]; then
    # Die Konsole gehört root; in dieser VM gibt es außer dem Bau niemanden
    sudo chmod o+w "$KONSOLE"
    # Schon hier anlegen: run-qemu.sh darf nicht schneller sein als Python
    mkdir -p "${RUNNER_TEMP:-/tmp}/nocta-besuch"
    setsid python3 "$(dirname "$0")/zuschauen.py" </dev/null >"$merker.log" 2>&1 &
    echo $! > "$merker.pid"
fi
exit 0
