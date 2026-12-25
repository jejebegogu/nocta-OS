#!/usr/bin/env bash
# Fasst Änderungen, die kurz nacheinander auf main landen, zu einem Update zusammen (D-150).
#   packaging/sammeln.sh
# Wartet, bis main RUHE Sekunden lang nichts Neues bekam, höchstens aber MAX Sekunden, damit ein Fix nie
# endlos aufgeschoben wird. Schreibt nach $GITHUB_OUTPUT:
#   sha=…             Stand, der gebaut werden soll (der neueste auf main)
#   schon_drin=true   dieser Stand steckt schon in der Paketquelle, es gibt nichts zu bauen
# Pushes während eines Laufs warten in der Concurrency-Gruppe; hat der Lauf sie schon mitgenommen,
# endet der nächste hier sofort.
set -uo pipefail
REPO="${GITHUB_REPOSITORY:-jejebegogu/nocta-os}"
RUHE="${NOCTA_SAMMEL_RUHE:-480}"
MAX="${NOCTA_SAMMEL_MAX:-1200}"
TAKT="${NOCTA_SAMMEL_TAKT:-30}"
sha=$GITHUB_SHA seit=0

while :; do
    # Bei einer gescheiterten Abfrage gilt der letzte bekannte Stand weiter
    if antwort=$(gh api "repos/$REPO/commits/main" --jq '.sha + " " + .commit.committer.date' 2>/dev/null); then
        [[ "${antwort%% *}" == "$sha" ]] || echo "Neuer Stand auf main: ${antwort%% *}"
        sha=${antwort%% *}
        seit=$(date -d "${antwort##* }" +%s)
    fi
    ruhig=$(( $(date +%s) - seit ))
    [[ $ruhig -lt $RUHE && $SECONDS -lt $MAX ]] || break
    sleep "$TAKT"
done

echo "Neuester Stand ist ${sha:0:7} (gewartet: ${SECONDS} s)"
drin=$(gh release download apt -R "$REPO" -p source-commit -O - 2>/dev/null | tr -d '[:space:]')
if [[ -n "$drin" ]]; then
    lage=$(gh api "repos/$REPO/compare/$sha...$drin" --jq .status 2>/dev/null)
    if [[ "$lage" == identical || "$lage" == ahead ]]; then
        echo "::notice::${sha:0:7} steckt schon im veröffentlichten Update (${drin:0:7}), kein neuer Bau"
        echo "schon_drin=true" >> "$GITHUB_OUTPUT"
    fi
fi
echo "sha=$sha" >> "$GITHUB_OUTPUT"
