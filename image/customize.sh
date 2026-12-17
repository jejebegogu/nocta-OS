#!/usr/bin/env bash
# mmdebstrap-Customize-Hook: konfiguriert das Root-Dateisystem ($1) für Nocta.
set -euo pipefail
R="$1"
SRC="$2"

# Systemdateien aus dem Repo
cp -rT --no-preserve=ownership "$SRC/system/overlay" "$R"

# Nocta-Binärdateien (falls gebaut)
if [[ -n "${NOCTA_BIN_DIR:-}" ]]; then
    for b in nocta-compositor nocta-run; do
        [[ -x "$NOCTA_BIN_DIR/$b" ]] && install -m 0755 "$NOCTA_BIN_DIR/$b" "$R/usr/bin/$b"
    done
fi

echo nocta > "$R/etc/hostname"
printf '127.0.0.1 localhost\n127.0.1.1 nocta\n' > "$R/etc/hosts"
cat > "$R/etc/os-release" <<OSR
PRETTY_NAME="Nocta (Entwicklung)"
NAME="Nocta"
ID=nocta
ID_LIKE=debian
VERSION_CODENAME=trixie
HOME_URL="https://github.com/jejebegogu/nocta-OS"
OSR

# Locale
sed -i 's/^# *de_DE.UTF-8/de_DE.UTF-8/; s/^# *en_US.UTF-8/en_US.UTF-8/' "$R/etc/locale.gen"
chroot "$R" locale-gen >/dev/null
echo 'LANG=de_DE.UTF-8' > "$R/etc/default/locale"

# Entwicklungsbenutzer: nocta / Passwort nocta (nur Entwicklungsimage, KNOWN_ISSUES KI-IMG-001)
chroot "$R" useradd -m -s /usr/bin/fish -G sudo,video,input,render nocta
echo 'nocta:nocta' | chroot "$R" chpasswd
chroot "$R" passwd -l root >/dev/null

# Dienste
chroot "$R" systemctl enable NetworkManager seatd nocta-boot-check.service >/dev/null 2>&1 || true
