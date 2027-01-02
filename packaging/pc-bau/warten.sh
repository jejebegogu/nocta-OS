#!/usr/bin/env bash
# Lässt einen Stand auf dem PC des Nutzers bauen oder testen und wartet auf das Ergebnis (D-149, D-171).
#   packaging/pc-bau/warten.sh bau SHA ZIEL_VERZ   Update bauen und testen, Paket nach ZIEL_VERZ holen
#   packaging/pc-bau/warten.sh test SHA            Tests eines eigenen Zweigs
#   packaging/pc-bau/warten.sh mitlesen SHA        dasselbe, aber nur auf einen schon geschickten Test warten
# Schreibt gebaut=true nach $GITHUB_OUTPUT, wenn alles geklappt hat. Klappt etwas nicht (PC aus oder
# beschäftigt, kein Token, Lauf gescheitert), endet das Skript trotzdem mit 0 und ohne gebaut=true;
# dann macht GitHub es selbst. GH_TOKEN: Token nur für nocta-bau (Actions schreiben, Administration lesen).
set -uo pipefail
ART=$1 SHA=$2 ZIEL=${3:-}
REPO="${NOCTA_BAU_REPO:-jejebegogu/nocta-bau}"
TAKT="${NOCTA_BAU_TAKT:-10}"   # Sekunden zwischen zwei Abfragen
case "$ART" in
    # So lange darf ein Auftrag liegen bleiben, bevor GitHub übernimmt, und so lange darf er laufen
    bau) START_FRIST="${NOCTA_BAU_START_FRIST:-1500}" FRIST="${NOCTA_BAU_FRIST:-3600}" NAME=Bau ;;
    test | mitlesen) START_FRIST="${NOCTA_BAU_START_FRIST:-240}" FRIST="${NOCTA_BAU_FRIST:-2400}" NAME=Test ;;
    *) echo "Aufruf: warten.sh bau SHA ZIEL | test SHA | mitlesen SHA" >&2; exit 2 ;;
esac
RUN="" weg=" "
TEST_FAST_FERTIG="${NOCTA_BAU_TEST_FAST_FERTIG:-480}"   # Sekunden; ein Test dauert knapp 14 Minuten

github_macht() {
    echo "::notice::GitHub macht es selbst: $1"
    # Wer nur mitliest, bricht den fremden Lauf nicht ab
    if [[ -n "$RUN" && "$ART" != mitlesen ]]; then gh api -X POST "repos/$REPO/actions/runs/$RUN/cancel" >/dev/null 2>&1; fi
    exit 0
}
pc_an() {
    [[ "${NOCTA_BAU_OHNE_RUNNER_PRUEFUNG:-0}" == 1 ]] && return 0
    [[ "$(gh api "repos/$REPO/actions/runners?per_page=100" \
        --jq '[.runners[] | select(.status == "online" and any(.labels[]; .name == "nocta-pc"))] | length' 2>/dev/null)" =~ ^[1-9] ]]
}
finde() {   # neuester Lauf, dessen Titel $1 enthält
    gh api "repos/$REPO/actions/runs?event=workflow_dispatch&per_page=50" \
        --jq "[.workflow_runs[] | select(.display_title | contains(\"$1\"))][0].id // empty" 2>/dev/null
}

vorrang() {   # Updates gehen vor: Tests abbrechen, die GitHub dann selbst macht. Was fast fertig ist, darf zu Ende laufen
    local id
    for id in $(gh api "repos/$REPO/actions/runs?per_page=30" --jq ".workflow_runs[] | select((.display_title | startswith(\"Test \"))
        and (.status == \"queued\" or .status == \"pending\" or (.status == \"in_progress\" and now - (.run_started_at | fromdateiso8601) < $TEST_FAST_FERTIG))) | .id" 2>/dev/null); do
        [[ "$id" =~ ^[0-9]+$ && "$weg" != *" $id "* ]] || continue
        gh api -X POST "repos/$REPO/actions/runs/$id/cancel" >/dev/null 2>&1 && weg+="$id " && echo "Test $id macht Platz, GitHub übernimmt ihn"
    done
}

[[ -n "${GH_TOKEN:-}" ]] || github_macht "der PC ist nicht eingerichtet (Secret NOCTA_BAU_TOKEN fehlt)"
pc_an || github_macht "der PC ist aus oder das Token abgelaufen"

if [[ "$ART" == mitlesen ]]; then
    SUCHE="Test $SHA "
else
    if [[ "$ART" == test ]]; then
        # Tests stellen sich nicht lange an: baut der PC gerade ein Update oder wartet schon ein Auftrag, geht es bei GitHub schneller
        belegt=$(gh api "repos/$REPO/actions/runs?per_page=30" --jq '[.workflow_runs[] | select(.status == "queued" or .status == "pending" or (.status == "in_progress" and (.display_title | startswith("Bau "))))] | length' 2>/dev/null)
        [[ "${belegt:-0}" == 0 ]] || github_macht "der PC ist gerade beschäftigt"
    fi
    KENNUNG="${GITHUB_RUN_ID:-lokal}-${GITHUB_RUN_ATTEMPT:-1}-$RANDOM"
    SUCHE="$NAME $SHA ($KENNUNG)"
    gh api -X POST "repos/$REPO/actions/workflows/bauen.yml/dispatches" -f ref="${NOCTA_BAU_REF:-main}" -f "inputs[art]=$ART" \
        -f "inputs[sha]=$SHA" -f "inputs[kennung]=$KENNUNG" ${NOCTA_BAU_RUNNER:+-f "inputs[runner]=$NOCTA_BAU_RUNNER"} >/dev/null \
        || github_macht "der Auftrag ließ sich nicht abschicken"
fi

anfang=$SECONDS aus=0 status=""
while :; do
    sleep "$TAKT"
    [[ -n "$RUN" ]] || RUN=$(finde "$SUCHE") || RUN=""
    if [[ -n "$RUN" ]]; then
        # Eine einzelne gescheiterte Abfrage ändert nichts am letzten bekannten Stand
        neu=$(gh api "repos/$REPO/actions/runs/$RUN" --jq '.status + " " + (.conclusion // "")' 2>/dev/null) && status=$neu
    elif [[ "$ART" == mitlesen && $((SECONDS - anfang)) -ge "${NOCTA_BAU_SUCH_FRIST:-90}" ]]; then
        github_macht "zu diesem Commit läuft kein Test auf dem PC"
    fi
    case "$status" in
        "completed success") break ;;
        "completed failure")
            # Das Protokoll liegt im privaten Repo; das Ende davon hierher, damit man die Ursache sieht
            job=$(gh api "repos/$REPO/actions/runs/$RUN/jobs" --jq '[.jobs[] | select(.conclusion == "failure")][0].id // empty' 2>/dev/null)
            if [[ -n "$job" ]]; then
                echo "::group::Protokoll vom PC (Ende)"
                gh api "repos/$REPO/actions/jobs/$job/logs" 2>/dev/null | tail -n 200
                echo "::endgroup::"
            fi
            RUN=""; github_macht "auf dem PC gescheitert, zur Sicherheit nochmal bei GitHub" ;;
        completed*) RUN=""; github_macht "der Lauf auf dem PC wurde abgebrochen (${status#completed })" ;;
        in_progress*)
            if pc_an; then aus=0; else aus=$((aus + 1)); fi
            [[ $aus -lt 4 ]] || github_macht "der PC ist mittendrin ausgegangen" ;;
        *)
            if pc_an; then aus=0; else aus=$((aus + 1)); fi
            [[ $aus -lt 4 ]] || github_macht "der PC ist ausgegangen, bevor er anfing"
            [[ "$ART" != bau || -z "$RUN" ]] || vorrang
            [[ $((SECONDS - anfang)) -lt $START_FRIST ]] || github_macht "der PC hat den Auftrag nicht angenommen" ;;
    esac
    [[ $((SECONDS - anfang)) -lt $FRIST ]] || github_macht "der PC braucht zu lange"
done
echo "Auf dem PC erledigt, gewartet: $((SECONDS - anfang)) s (Lauf $RUN)"

if [[ "$ART" == bau ]]; then
    fertig=$RUN; RUN=""   # ab hier gibt es nichts mehr abzubrechen
    artefakt=$(gh api "repos/$REPO/actions/runs/$fertig/artifacts" --jq '[.artifacts[] | select(.name == "nocta-deb")][0].id // empty' 2>/dev/null)
    [[ -n "$artefakt" ]] || github_macht "das Paket vom PC fehlt"
    tmp=$(mktemp -d); trap 'rm -rf "${tmp:?}"' EXIT
    { gh api "repos/$REPO/actions/artifacts/$artefakt/zip" > "$tmp/deb.zip" && unzip -q "$tmp/deb.zip" -d "$tmp/deb"; } \
        || github_macht "das Paket ließ sich nicht herunterladen"
    pakete=("$tmp"/deb/nocta-desktop_*_amd64.deb)
    [[ ${#pakete[@]} -eq 1 && "$(dpkg-deb -f "${pakete[0]}" Package 2>/dev/null)" == nocta-desktop ]] \
        || github_macht "vom PC kam kein gültiges Paket"
    for p in "$tmp"/deb/nocta-notes_*_amd64.deb; do   # Penumbra (D-260); ältere Stände haben es noch nicht
        [[ ! -f "$p" || "$(dpkg-deb -f "$p" Package 2>/dev/null)" == nocta-notes ]] || github_macht "vom PC kam kein gültiges Paket für Penumbra"
        [[ ! -f "$p" ]] || pakete+=("$p")
    done
    { mkdir -p "$ZIEL" && cp "${pakete[@]}" "$ZIEL/"; } || github_macht "das Paket ließ sich nicht ablegen"
    # Privater Artefakt-Speicher ist knapp (500 MB), das Paket liegt jetzt hier
    gh api -X DELETE "repos/$REPO/actions/artifacts/$artefakt" >/dev/null 2>&1
fi
echo "gebaut=true" >> "${GITHUB_OUTPUT:-/dev/stdout}"
