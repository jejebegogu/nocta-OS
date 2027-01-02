#!/usr/bin/env bash
# Veröffentlicht die Nocta-Paketquelle (D-036) als Anhänge des Releases „apt“ im eigenen Repo: flaches apt-Repository
# (Packages, Packages.gz, Release, InRelease, Release.gpg) mit den Paketen nocta-desktop und nocta-notes (Penumbra, D-260).
# Die Listen nennen von jedem nur das neueste, frühere bleiben eine Weile liegen. DEB_VERZ darf auch nur eines enthalten,
# das andere bleibt dann, wie es ist. Release wird mit dem Schlüssel aus NOCTA_APT_SIGNING_KEY (CI-Secret,
# ASCII-armored, ohne Passphrase) signiert; der öffentliche Teil liegt im System unter
# /usr/share/keyrings/nocta-archive-keyring.gpg. Ohne Schlüssel wird nichts veröffentlicht.
#   packaging/publish-apt.sh DEB_VERZ
set -euo pipefail
DIR=$1
TAG=apt
PAKETE=(nocta-desktop nocta-notes)
KEYRING="${NOCTA_APT_KEYRING:-$(git rev-parse --show-toplevel)/system/overlay/usr/share/keyrings/nocta-archive-keyring.gpg}"
if [[ ! -f "$KEYRING" ]]; then
    echo "::notice::Nocta-Paketquelle nicht veröffentlicht: öffentlicher Schlüssel fehlt im Abbild (KI-UPD-001)"
    exit 0
fi
if [[ -z "${NOCTA_APT_SIGNING_KEY:-}" ]]; then
    echo "::notice::Nocta-Paketquelle nicht veröffentlicht: Secret NOCTA_APT_SIGNING_KEY fehlt (KI-UPD-001)"
    exit 0
fi
self=$(git rev-parse HEAD)
REPO="${GITHUB_REPOSITORY:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}"
cd "$DIR"
GNUPGHOME="$(mktemp -d)"; export GNUPGHOME
GESPERRT=0
ende() { [[ $GESPERRT == 0 ]] || gh release delete-asset "$TAG" sperre --yes >/dev/null 2>&1 || true; rm -rf "$GNUPGHOME"; }
trap ende EXIT
anhaenge() { gh api --paginate "repos/$REPO/releases/tags/$TAG" --jq '.assets[] | "\(.id) \(.name) \(.created_at)"'; }
neuer_name() { gh api -X PATCH "repos/$REPO/releases/assets/$1" -f name="$2" >/dev/null; }

if ! gh release view "$TAG" >/dev/null 2>&1; then
    gh release create "$TAG" --prerelease --title "Nocta-Paketquelle" \
        --notes "Automatisch gepflegt (packaging/publish-apt.sh, D-036). Nicht von Hand ändern." >/dev/null
fi
# Nocta und Penumbra veröffentlichen unabhängig voneinander. Damit keiner die Liste des anderen überschreibt, hängt
# solange „sperre“ am Release: Ein Name geht dort nur einmal. Bleibt sie nach einem Abbruch liegen, gilt sie nach 10 Minuten nicht mehr.
echo "$self" > sperre
for _ in $(seq "${NOCTA_APT_VERSUCHE:-90}"); do
    if gh release upload "$TAG" sperre >/dev/null 2>&1; then GESPERRT=1; break; fi
    alt=$(anhaenge | awk -v g="$(date -u -d '10 minutes ago' +%Y-%m-%dT%H:%M:%SZ)" '$2 == "sperre" && $3 < g {print $1}') || alt=""
    if [[ -n "$alt" ]]; then gh api -X DELETE "repos/$REPO/releases/assets/$alt" >/dev/null 2>&1 || true; else sleep "${NOCTA_APT_TAKT:-10}"; fi
done
[[ $GESPERRT == 1 ]] || { echo "::error::Paketquelle ist gesperrt, ein anderer Lauf wird nicht fertig" >&2; exit 1; }

liegt=$(anhaenge)
neuestes() { { awk '{print $2}' | grep "^$1_.*_amd64[.]deb$" || true; } | sort -V | tail -n1; }   # Paket; Namen auf stdin
# Bricht das Laden ab, obwohl es eine Liste gibt, fiele sonst das andere Paket aus der Quelle
: > alte-liste
if grep -q ' Packages ' <<< "$liegt"; then gh release download "$TAG" -p Packages -O - > alte-liste; fi
neu=()
deb=$(ls | sed 's/^/x /' | neuestes nocta-desktop)
if [[ -n "$deb" ]]; then
    # Nie ein älteres Paket über ein neueres legen: Laufen zwei Abbild-Läufe gleichzeitig (Push und
    # Handstart), kann der Lauf für den älteren Commit als zweiter fertig werden. Die Quelle merkt sich
    # den Commit ihres Pakets (Anhang source-commit); ist unser Commit ein Vorfahr davon, bleibt sie.
    published=$(gh release download "$TAG" -p source-commit -O - 2>/dev/null | tr -d '[:space:]' || true)
    have=$(neuestes nocta-desktop <<< "$liegt")
    if [[ -n "$published" && "$published" != "$self" ]] && { git fetch -q origin "$published" 2>/dev/null || git fetch -q origin main 2>/dev/null || true
            git merge-base --is-ancestor "$self" "$published" 2>/dev/null; }; then
        echo "::notice::nocta-desktop bleibt: dort liegt schon ein neuerer Stand (${published:0:7}) als ${self:0:7}"
    elif [[ -z "$published" && -n "$have" && "$(printf '%s\n%s\n' "$have" "$deb" | sort -V | tail -n1)" != "$deb" ]]; then
        echo "::notice::nocta-desktop bleibt: $have ist neuer als $deb"
    else
        neu+=("$deb")
        echo "$self" > source-commit
    fi
fi
# Penumbra hat je Stand eine feste Nummer. Dieselbe nochmal gebaut ist keine neue Fassung
deb=$(ls | sed 's/^/x /' | neuestes nocta-notes)
have=$(awk -v RS= '/(^|\n)Package: nocta-notes(\n|$)/' alte-liste | sed -n 's/^Filename: \(.*\/\)\?/x /p' | neuestes nocta-notes)
if [[ -n "$deb" ]]; then
    if [[ -n "$have" && "$(printf '%s\n%s\n' "$have" "$deb" | sort -V | tail -n1)" == "$have" ]]; then
        echo "nocta-notes bleibt: $have"
    else
        neu+=("$deb")
    fi
fi
[[ ${#neu[@]} -gt 0 ]] || { echo "::notice::Nichts Neues für die Paketquelle"; exit 0; }

printf '%s\n' "$NOCTA_APT_SIGNING_KEY" | gpg --batch --quiet --import
# Was diesmal nicht neu ist, behält seinen Eintrag aus der veröffentlichten Liste
: > Packages
for p in "${PAKETE[@]}"; do
    deb=$(printf 'x %s\n' "${neu[@]}" | neuestes "$p")
    if [[ -n "$deb" ]]; then
        apt-ftparchive packages "$deb" >> Packages
    else
        awk -v RS= -v ORS='\n\n' -v p="$p" '$0 ~ "(^|\n)Package: " p "(\n|$)"' alte-liste >> Packages
    fi
done
gzip -9kf Packages
rm -rf index && mkdir index && cp Packages Packages.gz index/
apt-ftparchive -o APT::FTPArchive::Release::Origin=Nocta -o APT::FTPArchive::Release::Label=Nocta \
    -o APT::FTPArchive::Release::Suite=trixie -o APT::FTPArchive::Release::Codename=trixie \
    -o APT::FTPArchive::Release::Architectures=amd64 release index > Release
gpg --batch --yes --clearsign -o InRelease Release
gpg --batch --yes --armor --detach-sign -o Release.gpg Release
# Gegenprobe mit dem öffentlichen Schlüssel aus dem Abbild
gpgv --keyring "$KEYRING" InRelease
# Erst die Pakete, dann die Indizes (der Index zeigt nie auf ein fehlendes Paket)
gh release upload "$TAG" "${neu[@]}" --clobber
# Die Indizes gehören zusammen: Holt apt gerade die Liste, passen sonst Prüfsummen nicht oder eine Datei fehlt.
# Deshalb alle unter anderem Namen hochladen und dann auf einen Schlag umbenennen.
INDEX=(Packages Packages.gz Release InRelease Release.gpg)
[[ ! -f source-commit ]] || INDEX+=(source-commit)
tauschen() {
    local f liste alt neu pids=() p rc=0
    mkdir -p neu
    for f in "${INDEX[@]}"; do cp "$f" "neu/neu-$f"; done
    gh release upload "$TAG" neu/neu-* --clobber || return 1
    liste=$(anhaenge) || return 1
    for f in "${INDEX[@]}"; do
        alt=$(awk -v n="$f" '$2 == n {print $1}' <<< "$liste")
        neu=$(awk -v n="neu-$f" '$2 == n {print $1}' <<< "$liste")
        [[ -n "$neu" ]] || return 1
        { { [[ -z "$alt" ]] || neuer_name "$alt" "alt-$$-$f"; } && neuer_name "$neu" "$f"; } &
        pids+=($!)
    done
    for p in "${pids[@]}"; do wait "$p" || rc=1; done
    return $rc
}
if ! tauschen; then
    echo "::warning::Tausch der Indizes gescheitert, lade sie direkt hoch"
    gh release upload "$TAG" "${INDEX[@]}" --clobber
fi
# Wer die Liste vor dem Update geladen hat, will noch das Paket von vorhin: Die letzten drei und alles unter
# 24 Stunden bleiben liegen. Aufräumen darf scheitern, das nächste Update holt es nach.
grenze=$(date -u -d '24 hours ago' +%Y-%m-%dT%H:%M:%SZ)
liste=$(anhaenge) || liste=""
{
    awk '$2 ~ /^(alt|neu)-/ {print $1}' <<< "$liste"
    for p in "${PAKETE[@]}"; do
        awk -v p="^${p}_.*[.]deb$" '$2 ~ p {print $2, $1, $3}' <<< "$liste" | sort -rV | awk -v g="$grenze" 'NR > 3 && $3 < g {print $2}'
    done
} | while read -r id; do
    gh api -X DELETE "repos/$REPO/releases/assets/$id" >/dev/null || echo "::notice::Anhang $id blieb liegen"
done
echo "Paketquelle: ${neu[*]} veröffentlicht"
