#!/usr/bin/env bash
# Veröffentlicht die Nocta-Paketquelle (D-036) als Anhänge des Releases „apt“ im eigenen Repo:
# flaches apt-Repository (Packages, Packages.gz, Release, InRelease, Release.gpg und nocta-desktop_*.deb;
# die Listen nennen nur das neueste, frühere bleiben eine Weile liegen). Release wird mit dem Schlüssel aus NOCTA_APT_SIGNING_KEY (CI-Secret,
# ASCII-armored, ohne Passphrase) signiert; der öffentliche Teil liegt im System unter
# /usr/share/keyrings/nocta-archive-keyring.gpg. Ohne Schlüssel wird nichts veröffentlicht.
#   packaging/publish-apt.sh DEB_VERZ
set -euo pipefail
DIR=$1
TAG=apt
KEYRING="$(git rev-parse --show-toplevel)/system/overlay/usr/share/keyrings/nocta-archive-keyring.gpg"
if [[ ! -f "$KEYRING" ]]; then
    echo "::notice::Nocta-Paketquelle nicht veröffentlicht: öffentlicher Schlüssel fehlt im Abbild (KI-UPD-001)"
    exit 0
fi
if [[ -z "${NOCTA_APT_SIGNING_KEY:-}" ]]; then
    echo "::notice::Nocta-Paketquelle nicht veröffentlicht: Secret NOCTA_APT_SIGNING_KEY fehlt (KI-UPD-001)"
    exit 0
fi
cd "$DIR"
deb=$(ls nocta-desktop_*_amd64.deb | sort -V | tail -n1)
[[ -n "$deb" ]] || { echo "kein Paket in $DIR" >&2; exit 1; }
# Nie ein älteres Paket über ein neueres legen: Laufen zwei Abbild-Läufe gleichzeitig (Push und
# Handstart), kann der Lauf für den älteren Commit als zweiter fertig werden. Die Quelle merkt sich
# den Commit ihres Pakets (Anhang source-commit); ist unser Commit ein Vorfahr davon, bleibt sie.
self=$(git rev-parse HEAD)
published=$(gh release download "$TAG" -p source-commit -O - 2>/dev/null | tr -d '[:space:]' || true)
if [[ -n "$published" && "$published" != "$self" ]]; then
    git fetch -q origin "$published" 2>/dev/null || git fetch -q origin main 2>/dev/null || true
    if git merge-base --is-ancestor "$self" "$published" 2>/dev/null; then
        echo "::notice::Paketquelle bleibt: dort liegt schon ein neuerer Stand (${published:0:7}) als ${self:0:7}"
        exit 0
    fi
fi
if [[ -z "$published" ]]; then
    have=$(gh release view "$TAG" --json assets --jq '.assets[].name' 2>/dev/null | grep '^nocta-desktop_.*\.deb$' | sort -V | tail -n1 || true)
    if [[ -n "$have" && "$(printf '%s\n%s\n' "$have" "$deb" | sort -V | tail -n1)" != "$deb" ]]; then
        echo "::notice::Paketquelle bleibt: $have ist neuer als $deb"
        exit 0
    fi
fi
echo "$self" > source-commit
GNUPGHOME="$(mktemp -d)"; export GNUPGHOME; trap 'rm -rf "$GNUPGHOME"' EXIT
printf '%s\n' "$NOCTA_APT_SIGNING_KEY" | gpg --batch --quiet --import
apt-ftparchive packages "$deb" > Packages
gzip -9kf Packages
apt-ftparchive -o APT::FTPArchive::Release::Origin=Nocta -o APT::FTPArchive::Release::Label=Nocta \
    -o APT::FTPArchive::Release::Suite=trixie -o APT::FTPArchive::Release::Codename=trixie \
    -o APT::FTPArchive::Release::Architectures=amd64 release . > Release
gpg --batch --yes --clearsign -o InRelease Release
gpg --batch --yes --armor --detach-sign -o Release.gpg Release
# Gegenprobe mit dem öffentlichen Schlüssel aus dem Abbild
gpgv --keyring "$KEYRING" InRelease
if ! gh release view "$TAG" >/dev/null 2>&1; then
    gh release create "$TAG" --prerelease --title "Nocta-Paketquelle" \
        --notes "Automatisch gepflegt (packaging/publish-apt.sh, D-036). Nicht von Hand ändern." >/dev/null
fi
# Erst das Paket, dann die Indizes (der Index zeigt nie auf ein fehlendes Paket)
gh release upload "$TAG" "$deb" --clobber
# Die Indizes gehören zusammen: Holt apt gerade die Liste, passen sonst Prüfsummen nicht oder eine Datei fehlt.
# Deshalb alle unter anderem Namen hochladen und dann auf einen Schlag umbenennen.
INDEX=(Packages Packages.gz Release InRelease Release.gpg source-commit)
REPO="${GITHUB_REPOSITORY:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}"
anhaenge() { gh api "repos/$REPO/releases/tags/$TAG" --jq '.assets[] | "\(.id) \(.name) \(.created_at)"'; }
neuer_name() { gh api -X PATCH "repos/$REPO/releases/assets/$1" -f name="$2" >/dev/null; }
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
    awk '$2 ~ /^nocta-desktop_.*[.]deb$/ {print $2, $1, $3}' <<< "$liste" | sort -rV | awk -v g="$grenze" 'NR > 3 && $3 < g {print $2}'
} | while read -r id; do
    gh api -X DELETE "repos/$REPO/releases/assets/$id" >/dev/null || echo "::notice::Anhang $id blieb liegen"
done
echo "Paketquelle: $deb veröffentlicht"
