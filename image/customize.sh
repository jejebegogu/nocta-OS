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

# Paket nocta-desktop registrieren (D-036): dieselben Dateien wie oben, aber dpkg kennt sie jetzt,
# und neuere Versionen aus der Nocta-Paketquelle kommen als normales Update
if compgen -G "$SRC/deb/*.deb" >/dev/null; then
    cp "$SRC"/deb/*.deb "$R/tmp/"
    chroot "$R" sh -c 'dpkg -i /tmp/nocta-desktop_*.deb' >/dev/null
    rm -f "$R"/tmp/nocta-desktop_*.deb
fi

# Desktop-Dateien eigener Rust-Programme (z. B. nocta-terminal), nur wenn das Programm da ist
for d in "$SRC"/desktop/*.desktop; do
    [[ -f "$d" ]] || continue
    n=$(basename "$d" .desktop)
    [[ -x "$R/usr/bin/$n" ]] && install -Dm 0644 "$d" "$R/usr/share/applications/$n.desktop"
done

# snapper für / (D-009, D-024): /.snapshots ist das Subvolume @snapshots (fstab aus mkroot.sh).
# Keine stündlichen Snapshots; nummerierte (APT vorher/nachher, manuell) höchstens 10 + 10 wichtige.
if [[ -f "$R/usr/share/snapper/config-templates/default" ]]; then
    mkdir -p "$R/etc/snapper/configs"
    sed -e 's/^SUBVOLUME=.*/SUBVOLUME="\/"/' -e 's/^FSTYPE=.*/FSTYPE="btrfs"/' \
        -e 's/^TIMELINE_CREATE=.*/TIMELINE_CREATE="no"/' -e 's/^NUMBER_LIMIT=.*/NUMBER_LIMIT="10"/' \
        -e 's/^NUMBER_LIMIT_IMPORTANT=.*/NUMBER_LIMIT_IMPORTANT="10"/' \
        "$R/usr/share/snapper/config-templates/default" > "$R/etc/snapper/configs/root"
    chmod 640 "$R/etc/snapper/configs/root"
    conf="$R/etc/default/snapper"
    if [[ -f "$conf" ]] && grep -q '^SNAPPER_CONFIGS=' "$conf"; then
        sed -i 's/^SNAPPER_CONFIGS=.*/SNAPPER_CONFIGS="root"/' "$conf"
    else
        echo 'SNAPPER_CONFIGS="root"' >> "$conf"
    fi
fi

# Btrfs-Root (D-024): Treiber fest ins initramfs, sonst scheitert das Einhängen im initramfs
# („mount: No such device“, VM-Test zu 8f9e3bb). Danach initramfs neu erzeugen.
if ! grep -qx btrfs "$R/etc/initramfs-tools/modules"; then
    echo btrfs >> "$R/etc/initramfs-tools/modules"
fi
# Live-Modus (D-027): Overlay-Treiber und Skript scripts/local-bottom/nocta-live (aus dem Overlay)
grep -qx overlay "$R/etc/initramfs-tools/modules" || echo overlay >> "$R/etc/initramfs-tools/modules"
# ISO-Start (D-033): CD-Dateisystem, squashfs und Loop-Geräte im initramfs
for m in isofs squashfs loop; do
    grep -qx "$m" "$R/etc/initramfs-tools/modules" || echo "$m" >> "$R/etc/initramfs-tools/modules"
done
chmod 0755 "$R/etc/initramfs-tools/scripts/local-bottom/nocta-live" "$R/etc/initramfs-tools/hooks/nocta-iso" "$R"/usr/lib/nocta/*
chroot "$R" update-initramfs -u -k all >/dev/null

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
# Zeitzone des Abbilds und der Live-Sitzung (der Installer setzt danach die gewählte)
ln -sf /usr/share/zoneinfo/Europe/Berlin "$R/etc/localtime"
echo Europe/Berlin > "$R/etc/timezone"
# Tastaturbelegung für Compositor und Anmeldung (änderbar in den Einstellungen, nocta-sysconf)
printf 'XKBMODEL="pc105"\nXKBLAYOUT="de"\nXKBVARIANT=""\nXKBOPTIONS=""\n' > "$R/etc/default/keyboard"

# Entwicklungsbenutzer: nocta / Passwort nocta (nur Entwicklungsimage, KNOWN_ISSUES KI-IMG-001)
chroot "$R" useradd -m -s /usr/bin/fish -G sudo,video,input,render nocta
echo 'nocta:nocta' | chroot "$R" chpasswd
chroot "$R" passwd -l root >/dev/null

# SSH (Einstellung network.ssh): standardmäßig aus; Host-Schlüssel nicht im Image ausliefern,
# sonst hätten alle Installationen dieselben. ssh.service erzeugt sie beim ersten Start (Drop-in).
rm -f "$R"/etc/ssh/ssh_host_*
chroot "$R" systemctl disable ssh.service ssh.socket >/dev/null 2>&1 || true
# zram (Einstellung memory.zram/memory.zram_percent): zstd, höchstens 50 % des Arbeitsspeichers
if [[ -f "$R/etc/default/zramswap" ]]; then
    sed -i -e 's/^#* *ALGO=.*/ALGO=zstd/' -e 's/^#* *PERCENT=.*/PERCENT=50/' "$R/etc/default/zramswap"
    grep -q '^PERCENT=' "$R/etc/default/zramswap" || echo 'PERCENT=50' >> "$R/etc/default/zramswap"
fi
# Automatische Sicherheitsupdates (Einstellung updates.automatic): an
printf '// Verwaltet von Nocta-Einstellungen (nocta-sysconf)\nAPT::Periodic::Update-Package-Lists "1";\nAPT::Periodic::Unattended-Upgrade "1";\n' > "$R/etc/apt/apt.conf.d/20auto-upgrades"

# Mauszeiger (Design-Thread, 23e3278): Theme systemweit erzeugen, damit Anmeldung und alle
# Benutzer es haben; nocta-session erzeugt es nur, falls es hier fehlt
if chroot "$R" nocta-compositor cursor-theme /usr/share/icons/nocta-zeiger >/dev/null 2>&1; then
    echo "Mauszeiger-Theme: $(ls "$R/usr/share/icons/nocta-zeiger/cursors" | wc -l) Zeiger"
else
    echo "Warnung: Mauszeiger-Theme nicht erzeugt (nocta-compositor cursor-theme)" >&2
fi

# Dienste
chroot "$R" systemctl enable NetworkManager seatd nocta-boot-check.service nocta-live.service nocta-snapshot-cleanup.service >/dev/null 2>&1 || true

# Anmeldung: greetd startet nocta-greeter (Benutzer _greetd aus dem Debian-Paket) – D-019
if chroot "$R" getent passwd _greetd >/dev/null; then
    chroot "$R" usermod -a -G video,render,input _greetd
    chroot "$R" systemctl enable greetd >/dev/null 2>&1 || true
    chroot "$R" systemctl set-default graphical.target >/dev/null 2>&1 || true
fi
