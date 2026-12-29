#!/usr/bin/env bash
# Läuft beim ersten Start in der Bau-VM als root (cloud-init, gestartet von einrichten.sh, D-151):
# richtet Pakete, Benutzer und den GitHub-Runner für nocta-bau ein. Meldungen mit „NOCTA-BAU:“ auf der
# seriellen Konsole liest einrichten.sh mit.
#   in-der-vm.sh TOKEN
set -Eeuo pipefail
REPO_URL="https://github.com/jejebegogu/nocta-bau"
BENUTZER=bau
ORDNER=/home/$BENUTZER/runner
TOKEN=${1:?Token fehlt}
melde() { echo "NOCTA-BAU: $*" > /dev/ttyS0; }
fehler() { trap - ERR; melde "FEHLER $*"; exit 1; }
trap 'fehler "in Zeile $LINENO: ${BASH_COMMAND//$TOKEN/***}"' ERR
export DEBIAN_FRONTEND=noninteractive

# Der Boot-Test startet selbst eine VM. Ohne Virtualisierung in der VM bräuchte er Stunden.
[[ -e /dev/kvm || "${NOCTA_BAU_PROBE:-0}" == 1 ]] || fehler "In der VM fehlt /dev/kvm (verschachtelte Virtualisierung)"

melde "Pakete installieren"
# Automatische Sicherheitsupdates laufen weiter: Der Bau wartet auf die Paketsperre, und needrestart
# darf den Runner nicht mitten im Bau neu starten
echo 'DPkg::Lock::Timeout "600";' > /etc/apt/apt.conf.d/90nocta-bau
apt-get purge -y -q needrestart >/dev/null 2>&1 || true
apt-get update -q
# Was GitHubs eigene Runner schon mitbringen; den Rest holt der Bau selbst
apt-get install -y -q sudo ca-certificates curl git jq unzip zstd build-essential python3 python3-pil xz-utils file rsync
if [[ ! -e /swapfile ]]; then
    fallocate -l 8G /swapfile
    chmod 600 /swapfile
    mkswap /swapfile >/dev/null
    swapon /swapfile
    echo '/swapfile none swap sw 0 0' >> /etc/fstab
fi
systemctl enable --now fstrim.timer   # gibt gelöschte Baureste an den PC zurück

id "$BENUTZER" >/dev/null 2>&1 || useradd -m -s /bin/bash "$BENUTZER"
getent group kvm >/dev/null || groupadd -r kvm
usermod -aG kvm "$BENUTZER"
# Der Bau installiert Pakete und braucht dafür root, aber nur in dieser VM
echo "$BENUTZER ALL=(ALL) NOPASSWD:ALL" > /etc/sudoers.d/nocta-bau
chmod 0440 /etc/sudoers.d/nocta-bau

melde "GitHub-Runner laden"
# Ohne Anmeldung erlaubt GitHub 60 Abfragen je Stunde und Anschluss; der Test bringt deshalb ein Token mit
info=$(curl -fsSL --retry 4 ${NOCTA_BAU_API_TOKEN:+-H "Authorization: Bearer $NOCTA_BAU_API_TOKEN"} \
    https://api.github.com/repos/actions/runner/releases/latest) \
    || fehler "GitHub beantwortet gerade keine Abfragen (Limit je Stunde), später nochmal versuchen"
read -r url summe < <(jq -r '.assets[] | select(.name | test("^actions-runner-linux-x64-[0-9.]+\\.tar\\.gz$")) | "\(.browser_download_url) \(.digest)"' <<<"$info")
[[ "$summe" == sha256:* ]] || fehler "GitHub nennt keine Prüfsumme für den Runner"
curl -fsSL --retry 4 -o /tmp/runner.tar.gz "$url"
echo "${summe#sha256:}  /tmp/runner.tar.gz" | sha256sum -c --quiet - || fehler "Prüfsumme des Runners stimmt nicht"
install -d -o "$BENUTZER" -g "$BENUTZER" "$ORDNER"
sudo -u "$BENUTZER" tar -xzf /tmp/runner.tar.gz -C "$ORDNER"
"$ORDNER/bin/installdependencies.sh" >/dev/null

melde "Bei GitHub anmelden"
cd "$ORDNER"
if [[ "${NOCTA_BAU_PROBE:-0}" == 1 ]]; then   # pc-bau-test.yml: ohne echtes Token muss GitHub ablehnen
    ! sudo -u "$BENUTZER" ./config.sh --unattended --url "$REPO_URL" --token "$TOKEN" || fehler "Probe-Token angenommen"
    # Netz nach dem Neustart, wenn cloud-init nicht mehr läuft
    echo '@reboot root curl -fsS --retry 20 --retry-all-errors -o /dev/null https://github.com && echo NETZ-OK > /dev/ttyS0' > /etc/cron.d/probe
    # Dateicache füllen und leeren wie nach einem Bau; der Test misst am PC, ob der Speicher zurückkommt
    cat > /etc/cron.d/probe-speicher <<'C'
@reboot root sleep 30; head -c 3G /dev/urandom > /var/tmp/voll; sync; echo CACHE-VOLL > /dev/ttyS0; sleep 20; echo 3 > /proc/sys/vm/drop_caches; echo 1 > /proc/sys/vm/compact_memory; sleep 20; echo CACHE-LEER > /dev/ttyS0
C
    touch /etc/cloud/cloud-init.disabled
    sync
    melde "FERTIG (Probe)"
    exit 0
fi
sudo -u "$BENUTZER" ./config.sh --unattended --replace --url "$REPO_URL" --token "$TOKEN" \
    --name nocta-pc --labels nocta-pc || fehler "GitHub hat das Token nicht angenommen (es gilt nur eine Stunde)"
./svc.sh install "$BENUTZER"
./svc.sh start
sleep 5
systemctl is-active --quiet "$(cat .service)" || fehler "Der Runner-Dienst ist nicht gestartet"
touch /etc/cloud/cloud-init.disabled   # die Ersteinrichtung ist erledigt
sync
melde "FERTIG"
