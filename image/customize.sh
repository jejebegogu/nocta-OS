#!/usr/bin/env bash
# mmdebstrap-Customize-Hook: konfiguriert das Root-Dateisystem ($1) für Nocta.
set -euo pipefail
R="$1"
SRC="$2"

# Systemdateien aus dem Repo
cp -rT --no-preserve=ownership "$SRC/system/overlay" "$R"

# Zusätzlicher Baum (Qt-Apps, QML-Module), falls beim Build bereitgestellt
[[ -d "$SRC/extra" ]] && cp -rT --no-preserve=ownership "$SRC/extra" "$R"

# Nocta-Binärdateien (falls beim Build bereitgestellt)
for b in "$SRC"/bin/*; do
    [[ -f "$b" ]] && install -m 0755 "$b" "$R/usr/bin/$(basename "$b")"
done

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
# Tastaturbelegung für Compositor und Anmeldung (änderbar in den Einstellungen, nocta-sysconf)
printf 'XKBMODEL="pc105"\nXKBLAYOUT="de"\nXKBVARIANT=""\nXKBOPTIONS=""\n' > "$R/etc/default/keyboard"

# Entwicklungsbenutzer: nocta / Passwort nocta (nur Entwicklungsimage, KNOWN_ISSUES KI-IMG-001)
chroot "$R" useradd -m -s /usr/bin/fish -G sudo,video,input,render nocta
echo 'nocta:nocta' | chroot "$R" chpasswd
chroot "$R" passwd -l root >/dev/null

# Dienste
chroot "$R" systemctl enable NetworkManager seatd nocta-boot-check.service >/dev/null 2>&1 || true

# Anmeldung: greetd startet nocta-greeter (Benutzer _greetd aus dem Debian-Paket) – D-019
if chroot "$R" getent passwd _greetd >/dev/null; then
    chroot "$R" usermod -a -G video,render,input _greetd
    chroot "$R" systemctl enable greetd >/dev/null 2>&1 || true
    chroot "$R" systemctl set-default graphical.target >/dev/null 2>&1 || true
fi
