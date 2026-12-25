#!/usr/bin/env bash
# Richtet in der eigenen WSL-Instanz „NoctaBau“ den GitHub-Runner für nocta-bau ein (D-149).
# Wird von einrichten.ps1 als root gestartet; nochmal ausführen ist erlaubt.
#   einrichten.sh pruefen          nur Voraussetzungen prüfen (0 = geht)
#   einrichten.sh grundlage        Pakete, Benutzer, Abschottung von Windows
#   einrichten.sh runner TOKEN     Runner laden, anmelden, als Dienst starten
set -euo pipefail
REPO_URL="https://github.com/jejebegogu/nocta-bau"
BENUTZER=bau
ORDNER=/home/$BENUTZER/runner
fehler() { echo "FEHLER: $*" >&2; exit 1; }
[[ $EUID -eq 0 ]] || fehler "bitte als root starten"

case "${1:-}" in
pruefen)
    [[ -e /dev/kvm ]] || fehler "/dev/kvm fehlt. Der Testlauf bräuchte dann Stunden. Im BIOS SVM einschalten und Windows 11 aktuell halten."
    frei=$(df --output=avail -BG / | tail -n1 | tr -dc 0-9)
    [[ $frei -ge 80 ]] || fehler "nur $frei GB frei, gebraucht werden 80 GB"
    echo "Virtualisierung und Platz passen."
    ;;
grundlage)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q
    # Was GitHubs eigene Runner schon mitbringen; den Rest holt der Bau selbst
    apt-get install -y -q sudo ca-certificates curl git jq unzip zstd build-essential python3 python3-pil xz-utils file rsync
    id "$BENUTZER" >/dev/null 2>&1 || useradd -m -s /bin/bash "$BENUTZER"
    getent group kvm >/dev/null || groupadd -r kvm
    usermod -aG kvm "$BENUTZER"
    # Der Bau installiert Pakete und braucht dafür root, aber nur in dieser Instanz
    echo "$BENUTZER ALL=(ALL) NOPASSWD:ALL" > /etc/sudoers.d/nocta-bau
    chmod 0440 /etc/sudoers.d/nocta-bau
    # Abschottung: keine Windows-Laufwerke, keine Windows-Programme aus dieser Instanz heraus
    cat > /etc/wsl.conf <<'W'
[boot]
systemd=true
[automount]
enabled=false
mountFsTab=false
[interop]
enabled=false
appendWindowsPath=false
[user]
default=bau
W
    ;;
runner)
    TOKEN=${2:?Token fehlt}
    [[ -d /run/systemd/system ]] || fehler "systemd läuft nicht"
    if [[ ! -x $ORDNER/config.sh ]]; then
        info=$(curl -fsSL https://api.github.com/repos/actions/runner/releases/latest)
        read -r url summe < <(jq -r '.assets[] | select(.name | test("^actions-runner-linux-x64-[0-9.]+\\.tar\\.gz$")) | "\(.browser_download_url) \(.digest)"' <<<"$info")
        [[ "$summe" == sha256:* ]] || fehler "GitHub nennt keine Prüfsumme für den Runner"
        paket=$(mktemp)
        curl -fL --progress-bar -o "$paket" "$url"
        echo "${summe#sha256:}  $paket" | sha256sum -c --quiet - || fehler "Prüfsumme des Runners stimmt nicht"
        install -d -o "$BENUTZER" -g "$BENUTZER" "$ORDNER"
        chmod 0644 "$paket"
        sudo -u "$BENUTZER" tar -xzf "$paket" -C "$ORDNER"
        rm -f "$paket"
        "$ORDNER/bin/installdependencies.sh"
    fi
    cd "$ORDNER"
    # Erneut einrichten: alten Dienst und alte Anmeldung weg, --replace ersetzt den Eintrag bei GitHub
    if [[ -f .service ]]; then ./svc.sh stop || true; ./svc.sh uninstall || true; fi
    rm -f .runner .credentials .credentials_rsaparams
    sudo -u "$BENUTZER" ./config.sh --unattended --replace --url "$REPO_URL" --token "$TOKEN" \
        --name nocta-pc --labels nocta-pc
    ./svc.sh install "$BENUTZER"
    ./svc.sh start
    sleep 3
    systemctl is-active --quiet "$(cat .service)" || fehler "der Dienst ist nicht gestartet"
    echo "Runner läuft."
    ;;
*) fehler "Aufruf: einrichten.sh pruefen|grundlage|runner TOKEN" ;;
esac
