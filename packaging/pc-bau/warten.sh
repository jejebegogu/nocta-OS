#!/usr/bin/env bash
# Lässt einen Stand von main auf dem PC des Nutzers bauen und holt das fertige Paket ab (D-149).
#   packaging/pc-bau/warten.sh SHA ZIEL_VERZ
# Schreibt gebaut=true nach $GITHUB_OUTPUT, wenn das geprüfte Paket in ZIEL_VERZ liegt. Klappt etwas
# nicht (PC aus, kein Token, Bau gescheitert), endet das Skript trotzdem mit 0 und ohne gebaut=true;
# dann baut GitHub selbst. GH_TOKEN: Token nur für nocta-bau (Actions schreiben, Administration lesen).
set -uo pipefail
SHA=$1 ZIEL=$2
REPO="${NOCTA_BAU_REPO:-jejebegogu/nocta-bau}"
TAKT="${NOCTA_BAU_TAKT:-15}"              # Sekunden zwischen zwei Abfragen
START_FRIST="${NOCTA_BAU_START_FRIST:-180}"   # so lange darf der PC den Auftrag liegen lassen
BAU_FRIST="${NOCTA_BAU_FRIST:-3600}"
RUN=""

github_baut() {
    echo "::notice::GitHub baut selbst: $1"
    if [[ -n "$RUN" ]]; then gh api -X POST "repos/$REPO/actions/runs/$RUN/cancel" >/dev/null 2>&1; fi
    exit 0
}
pc_an() {
    [[ "${NOCTA_BAU_OHNE_RUNNER_PRUEFUNG:-0}" == 1 ]] && return 0
    [[ "$(gh api "repos/$REPO/actions/runners?per_page=100" \
        --jq '[.runners[] | select(.status == "online" and any(.labels[]; .name == "nocta-pc"))] | length' 2>/dev/null)" =~ ^[1-9] ]]
}

[[ -n "${GH_TOKEN:-}" ]] || github_baut "PC-Bau ist nicht eingerichtet (Secret NOCTA_BAU_TOKEN fehlt)"
pc_an || github_baut "der PC ist aus oder das Token abgelaufen"

KENNUNG="${GITHUB_RUN_ID:-lokal}-${GITHUB_RUN_ATTEMPT:-1}-$RANDOM"
gh api -X POST "repos/$REPO/actions/workflows/bauen.yml/dispatches" -f ref=main \
    -f "inputs[sha]=$SHA" -f "inputs[kennung]=$KENNUNG" ${NOCTA_BAU_RUNNER:+-f "inputs[runner]=$NOCTA_BAU_RUNNER"} >/dev/null \
    || github_baut "der Auftrag ließ sich nicht abschicken"

anfang=$SECONDS aus=0 status=""
while :; do
    sleep "$TAKT"
    if [[ -z "$RUN" ]]; then
        RUN=$(gh api "repos/$REPO/actions/runs?event=workflow_dispatch&per_page=30" \
            --jq "[.workflow_runs[] | select(.display_title | contains(\"$KENNUNG\"))][0].id // empty" 2>/dev/null) || RUN=""
    fi
    if [[ -n "$RUN" ]]; then
        # Eine einzelne gescheiterte Abfrage ändert nichts am letzten bekannten Stand
        neu=$(gh api "repos/$REPO/actions/runs/$RUN" --jq '.status + " " + (.conclusion // "")' 2>/dev/null) && status=$neu
    fi
    case "$status" in
        "completed success") break ;;
        completed*) RUN=""; github_baut "der Bau auf dem PC ist gescheitert (${status#completed })" ;;
        in_progress*)
            if pc_an; then aus=0; else aus=$((aus + 1)); fi
            [[ $aus -lt 4 ]] || github_baut "der PC ist mitten im Bau ausgegangen" ;;
        *) [[ $((SECONDS - anfang)) -lt $START_FRIST ]] || github_baut "der PC hat den Auftrag nicht angenommen" ;;
    esac
    [[ $((SECONDS - anfang)) -lt $BAU_FRIST ]] || github_baut "der PC braucht zu lange"
done
echo "Auf dem PC gebaut in $((SECONDS - anfang)) s (Lauf $RUN)"

fertig=$RUN; RUN=""   # ab hier gibt es nichts mehr abzubrechen
artefakt=$(gh api "repos/$REPO/actions/runs/$fertig/artifacts" --jq '[.artifacts[] | select(.name == "nocta-deb")][0].id // empty' 2>/dev/null)
[[ -n "$artefakt" ]] || github_baut "das Paket vom PC fehlt"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
gh api "repos/$REPO/actions/artifacts/$artefakt/zip" > "$tmp/deb.zip" && unzip -q "$tmp/deb.zip" -d "$tmp/deb" \
    || github_baut "das Paket ließ sich nicht herunterladen"
pakete=("$tmp"/deb/nocta-desktop_*_amd64.deb)
[[ ${#pakete[@]} -eq 1 && "$(dpkg-deb -f "${pakete[0]}" Package 2>/dev/null)" == nocta-desktop ]] \
    || github_baut "vom PC kam kein gültiges Paket"
mkdir -p "$ZIEL" && cp "${pakete[0]}" "$ZIEL/" || github_baut "das Paket ließ sich nicht ablegen"
# Privater Artefakt-Speicher ist knapp (500 MB), das Paket liegt jetzt hier
gh api -X DELETE "repos/$REPO/actions/artifacts/$artefakt" >/dev/null 2>&1
echo "gebaut=true" >> "${GITHUB_OUTPUT:-/dev/stdout}"
