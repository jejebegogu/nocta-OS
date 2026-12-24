#!/usr/bin/env bash
# Veröffentlicht die Nocta-Paketquelle (D-036) als Anhänge des Releases „apt“ im eigenen Repo:
# flaches apt-Repository (Packages, Packages.gz, Release, InRelease, Release.gpg und das neueste
# nocta-desktop_*.deb). Release wird mit dem Schlüssel aus NOCTA_APT_SIGNING_KEY (CI-Secret,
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
# Läufe können sich überholen (Start von Hand neben einem Push): nie ein neueres Paket durch ein
# älteres ersetzen. Die Version ist der Bauzeitpunkt.
live=$(gh release view "$TAG" --json assets --jq '.assets[].name' 2>/dev/null | grep '^nocta-desktop_.*_amd64\.deb$' | sort -V | tail -n1 || true)
if [[ -n "$live" && "$live" != "$deb" && "$(printf '%s\n' "$live" "$deb" | sort -V | tail -n1)" == "$live" ]]; then
    echo "::notice::Paketquelle hat schon das neuere $live, $deb wird nicht veröffentlicht"
    exit 0
fi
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
gh release upload "$TAG" Packages Packages.gz Release InRelease Release.gpg --clobber
for old in $(gh release view "$TAG" --json assets --jq '.assets[].name' | grep '^nocta-desktop_.*\.deb$' | grep -vx "$deb"); do
    gh release delete-asset "$TAG" "$old" -y
done
echo "Paketquelle: $deb veröffentlicht"
