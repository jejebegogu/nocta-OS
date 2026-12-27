#!/usr/bin/env python3
"""Startmenü (crates/nocta-boot) in QEMU mit echter UEFI-Firmware prüfen.

  tests/boot/run.py [--shots VERZ] [--only NAME[,NAME]]

Baut je Fall eine Platte wie nach der Installation neben Windows: ESP mit „Windows“, systemd-boot
und nocta-boot, dazu die Nocta-Boot-Partition (XBOOTLDR) mit den Starteinträgen. Statt echter
Systeme startet ein kleines EFI-Programm (examples/fake-os.rs), das seinen Pfad meldet und
ausschaltet. Braucht qemu-system-x86_64, ovmf, mtools, dosfstools, sfdisk, systemd-boot-efi, swtpm (für BitLocker);
kein root. Läuft parallel, ohne KVM in etwa einer Minute.
"""
import concurrent.futures, os, pathlib, re, shutil, socket, struct, subprocess, sys, tempfile, time, uuid

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "x86_64-unknown-uefi/release"
OVMF = pathlib.Path(os.environ.get("OVMF_DIR", "/usr/share/OVMF"))
SDBOOT = pathlib.Path(os.environ.get("SDBOOT", "/usr/lib/systemd/boot/efi/systemd-bootx64.efi"))
VENDOR = uuid.UUID("6e6f6374-612d-4f53-8b6f-6f746d656e75")
LOADER = uuid.UUID("4a67b082-0a4c-41cf-b6c7-440b29bb8c4f")
GLOBAL = uuid.UUID("8be4df61-93ca-11d2-aa0d-00e098032b8c")
NOCTA_SYS, WIN_SYS = r"nocta\\+vmlinuz", r"bootmgfw\.efi"
MIB = 1 << 20
ESP_UUID = uuid.UUID("5ca1ab1e-0000-4000-8000-000000000001")


def sh(*a, **k):
    return subprocess.run([str(x) for x in a], check=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, **k).stdout.decode(errors="replace")


# ---- UEFI-Variablen in die Vorlage schreiben (authentifizierter Variablenspeicher von OVMF) --------

def add_vars(path, variables):
    d = bytearray(path.read_bytes())
    hdr = struct.unpack_from("<H", d, 48)[0]
    pos = hdr + 28  # Kopf des Variablenspeichers
    while struct.unpack_from("<H", d, pos)[0] == 0x55AA:
        ns, ds = struct.unpack_from("<II", d, pos + 36)
        pos = (pos + 60 + ns + ds + 3) & ~3
    for vendor, name, attr, data in variables:
        n = (name + "\0").encode("utf-16-le")
        rec = struct.pack("<HBBIQ16sIII", 0x55AA, 0x3F, 0, attr, 0, b"\0" * 16, 0, len(n), len(data)) + vendor.bytes_le + n + data
        assert set(d[pos:pos + len(rec)]) == {0xFF}, "Variablenspeicher voll"
        d[pos:pos + len(rec)] = rec
        pos = (pos + len(rec) + 3) & ~3
    path.write_bytes(d)


def config(**k):
    c = dict(mode="timer", timeout=3, default="nocta.conf", animations=1, graphical=1)
    c.update(k)
    return (VENDOR, "NoctaBootConfig", 7, "".join(f"{a}={b}\n" for a, b in c.items()).encode())


# ---- Platte ----------------------------------------------------------------------------------------

def fat(path, mib, files):
    sh("mkfs.vfat", "-F", "32", "-C", path, mib * 1024)
    made = set()
    for name, src in files.items():
        parts = name.split("/")[:-1]
        for i in range(len(parts)):
            p = "/".join(parts[: i + 1])
            if p.lower() not in made:
                made.add(p.lower())
                sh("mmd", "-i", path, "::/" + p)
        if isinstance(src, (str, bytes)):
            f = path.with_suffix(".tmp"); f.write_bytes(src.encode() if isinstance(src, str) else src); src = f
        sh("mcopy", "-o", "-i", path, src, "::/" + name)


def make_disk(w, case):
    boot, fake = OUT / "nocta-boot.efi", OUT / "examples/fake-os.efi"
    esp = {
        "EFI/Microsoft/Boot/bootmgfw.efi": fake,
        "EFI/systemd/systemd-bootx64.efi": SDBOOT,
        # Die Firmware startet ohne NVRAM-Eintrag den Rückfallpfad: hier das neue Menü
        "EFI/BOOT/BOOTX64.EFI": boot,
        "loader/loader.conf": "default nocta.conf\ntimeout 2\nconsole-mode keep\n",
    }
    esp.update(case.get("esp", {}))
    # („GRUB“, Text): Programm mit eingebautem Text, wie grub-install es ohne grub.cfg daneben anlegt
    esp = {k: (fake if v == "FAKE" else fake.read_bytes() + v[1].encode() if isinstance(v, tuple) else v) for k, v in esp.items() if v is not None}
    entry = "title   Nocta{}\nsort-key {}\nlinux   /nocta/{}\noptions quiet\n"
    xboot = {
        "nocta/vmlinuz": fake, "nocta/safe": fake,
        "loader/entries/nocta.conf": entry.format("", "a", "vmlinuz"),
        "loader/entries/nocta-safe.conf": entry.format(" (sicherer Grafikmodus)", "b", "safe"),
    }
    fat(w / "esp", 64, esp)
    fat(w / "xboot", 64, xboot)
    disk = w / "disk.img"
    with open(disk, "wb") as f:
        f.truncate(200 * MIB)
    sh("sfdisk", "-q", disk, input=(
        f"label: gpt\nstart=2048, size=131072, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid={ESP_UUID}\n"
        "start=133120, size=131072, type=BC13C2FF-59E6-4262-A352-B275FD6F7172\n"
        "start=264192, size=65536, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n").encode())
    with open(disk, "r+b") as f:
        for at, part in ((1, w / "esp"), (65, w / "xboot")):
            f.seek(at * MIB); f.write(part.read_bytes())
        for at, data in case.get("raw", []):
            f.seek(129 * MIB + at); f.write(data)
    return disk


# ---- Ein Lauf --------------------------------------------------------------------------------------

class Vm:
    def __init__(self, w, disk, size, tpm=False):
        extra, self.tpm = [], None
        if tpm:
            (w / "tpm").mkdir()
            self.tpm = subprocess.Popen(["swtpm", "socket", "--tpm2", "--tpmstate", f"dir={w / 'tpm'}", "--ctrl", f"type=unixio,path={w / 'tpm.sock'}"])
            while not (w / "tpm.sock").exists():
                time.sleep(0.05)
            extra = ["-chardev", f"socket,id=tpm,path={w / 'tpm.sock'}", "-tpmdev", "emulator,id=t,chardev=tpm", "-device", "tpm-crb,tpmdev=t"]
        self.log, self.mon = w / "serial.log", w / "mon"
        self.log.write_text("")
        accel = ["-accel", "kvm", "-cpu", "host"] if os.access("/dev/kvm", os.W_OK) else ["-accel", "tcg"]
        self.p = subprocess.Popen(
            ["qemu-system-x86_64", *accel, "-m", "512", "-machine", "q35", "-display", "none", "-vga", "none",
             "-device", f"VGA,edid=on,xres={size[0]},yres={size[1]},vgamem_mb=64", "-net", "none", *([] if tpm else ["-no-reboot"]), *extra,
             "-drive", f"if=pflash,format=raw,readonly=on,file={OVMF / 'OVMF_CODE_4M.fd'}",
             "-drive", f"if=pflash,format=raw,file={w / 'vars.fd'}",
             "-drive", f"file={disk},format=raw,if=virtio",
             "-serial", f"file:{self.log}", "-monitor", f"unix:{self.mon},server,nowait"],
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        self.s = None

    def text(self):
        return self.log.read_text(errors="replace")

    def wait(self, pattern, secs=45):
        end = time.time() + secs
        while time.time() < end:
            if re.search(pattern, self.text()):
                return time.time()
            if self.p.poll() is not None:
                break
            time.sleep(0.05)
        if re.search(pattern, self.text()):
            return time.time()
        raise AssertionError(f"„{pattern}“ kam nicht")

    def cmd(self, c):
        if not self.s:
            # QEMU legt die Datei an (bind), bevor es Verbindungen annimmt (listen): bis dahin nochmal versuchen
            s = socket.socket(socket.AF_UNIX)
            while True:
                try:
                    s.connect(str(self.mon))
                    break
                except (FileNotFoundError, ConnectionRefusedError):
                    if self.p.poll() is not None:
                        raise
                    time.sleep(0.02)
            self.s = s
        self.s.sendall((c + "\n").encode()); time.sleep(0.15)

    def key(self, *keys):
        for k in keys:
            self.cmd(f"sendkey {k} 40"); time.sleep(0.25)

    def shot(self, png):
        ppm = png.with_suffix(".ppm")
        self.cmd(f"screendump {ppm}"); time.sleep(1.0)
        try:
            from PIL import Image
            Image.open(ppm).save(png); ppm.unlink()
        except ImportError:
            pass

    def stop(self):
        if self.p.poll() is None:
            self.p.kill()
        self.p.wait()
        if self.tpm:
            self.tpm.kill(); self.tpm.wait()


def started(vm, which):
    vm.wait(r"ERSATZ-SYSTEM .*" + which)


def reached_menu(vm):
    return vm.wait("Menü steht")


def t_timer(vm, shots):
    t = reached_menu(vm)
    if shots:
        time.sleep(1.5); vm.shot(shots / "vm-menue.png")
    started(vm, NOCTA_SYS)
    # 3 s Countdown + Ein- und Ausblenden; nach oben Luft für Software-Emulation
    assert 3 <= time.time() - t < 20, f"Start nach {time.time() - t:.1f} s"


def t_default_windows(vm, _):
    reached_menu(vm); started(vm, WIN_SYS)


def t_wait(vm, shots):
    reached_menu(vm); time.sleep(8)
    assert "nocta-boot: starte " not in vm.text(), "ohne Timer darf nichts von selbst starten"
    vm.key("right")
    if shots:
        time.sleep(1); vm.shot(shots / "vm-ohne-timer.png")
    vm.key("ret"); started(vm, WIN_SYS)


def t_key_stops(vm, _):
    reached_menu(vm); vm.key("right", "left"); time.sleep(7)
    assert "nocta-boot: starte " not in vm.text(), "Taste muss den Countdown anhalten"
    vm.key("ret"); started(vm, NOCTA_SYS)


def t_variant(vm, _):
    reached_menu(vm); vm.key("down", "home", "ret"); started(vm, r"nocta\\+safe")


def t_direct(vm, _):
    started(vm, WIN_SYS); assert "Menü steht" not in vm.text()


def t_direct_key(vm, _):
    # Taste während des Einschaltens gedrückt: Menü ohne Countdown
    end = time.time() + 60
    while "Menü steht" not in vm.text() and time.time() < end and vm.p.poll() is None:
        vm.cmd("sendkey spc 40")
    reached_menu(vm); time.sleep(5); assert "ERSATZ" not in vm.text()


def t_oneshot(vm, _):
    started(vm, WIN_SYS); assert "Menü steht" not in vm.text()


def t_oneshot_nocta(vm, _):
    started(vm, r"nocta\\+safe"); assert "Menü steht" not in vm.text()


def t_classic_key(vm, shots):
    reached_menu(vm); vm.key("m"); vm.wait("Windows Boot Manager")
    if shots:
        time.sleep(1); vm.shot(shots / "vm-einfaches-menue.png")
    vm.key("ret"); started(vm, NOCTA_SYS)


def t_plain(vm, _):
    vm.wait("Windows Boot Manager"); started(vm, WIN_SYS); assert "Menü steht" not in vm.text()


def t_crashed(vm, _):
    vm.wait("letzter Start gescheitert"); vm.wait("Windows Boot Manager"); started(vm, NOCTA_SYS)


def t_garbage(vm, _):
    reached_menu(vm); started(vm, NOCTA_SYS)


def t_foreign(vm, shots):
    reached_menu(vm)
    assert "Eintrag efi-fedora" in vm.text() and "Eintrag efi-deepin" not in vm.text(), "Überbleibsel müssen verschwinden"
    if shots:
        time.sleep(1.5); vm.shot(shots / "vm-drei-systeme.png")
    vm.key("end", "ret"); started(vm, r"fedora\\+shimx64")


def t_leftovers(vm, _):
    # Garuda ist gelöscht, sein GRUB liegt noch da; openSUSE ist in den Einstellungen ausgeblendet
    reached_menu(vm); t = vm.text()
    assert "Eintrag efi-garuda" not in t and "übergangen: Garuda" in t, "gelöschtes System muss verschwinden"
    assert "Eintrag efi-manjaro" in t and "Eintrag efi-opensuse" in t
    vm.key("right", "right", "right", "ret"); started(vm, r"Manjaro\\+grubx64")


def t_encrypted(vm, _):
    # Mit LUKS ist das gesuchte Dateisystem nicht zu sehen: im Zweifel anzeigen
    reached_menu(vm); assert "Eintrag efi-garuda" in vm.text()


def t_broken_windows(vm, _):
    # Kaputter Windows-Bootloader: Menü kommt zurück, Nocta bleibt startbar
    reached_menu(vm); vm.key("right", "ret"); vm.wait("zurück im Menü"); time.sleep(1)
    vm.key("left", "ret"); started(vm, NOCTA_SYS)


def t_last(vm, _):
    reached_menu(vm); started(vm, WIN_SYS)


def t_no_sdboot(vm, _):
    # systemd-boot fehlt: Windows muss trotzdem starten
    reached_menu(vm); vm.key("ret"); vm.wait("zurück im Menü"); time.sleep(1)
    vm.key("right", "ret"); started(vm, WIN_SYS)


def t_bitlocker(vm, _):
    # Mit BitLocker + TPM startet Windows über die Firmware (BootNext), nicht über das Menü
    reached_menu(vm); vm.key("right", "ret"); vm.wait(r"BitLocker\), Boot00A0"); started(vm, WIN_SYS)
    assert vm.text().count("Menü steht") == 1 and "Boot00A0" in vm.text().split("BitLocker)")[1][8:], "Start muss von der Firmware kommen"


def boot_option(label, path):
    f = u16(path)
    hd = struct.pack("<BBHIQQ16sBB", 4, 1, 42, 1, 2048, 131072, ESP_UUID.bytes_le, 2, 2)
    dp = hd + struct.pack("<BBH", 4, 4, 4 + len(f)) + f + b"\x7f\xff\x04\x00"
    return struct.pack("<IH", 1, len(dp)) + u16(label) + dp


def build_id():
    """Kennung des Programms (BUILD_MARK in efi.rs)"""
    return re.search(rb"NOCTA_BOOT_BUILD=([0-9a-f]{16})", (OUT / "nocta-boot.efi").read_bytes()).group(1)


def u16(s):
    return (s + "\0").encode("utf-16-le")


DEAD = "search.fs_uuid 0a1b2c3d-0000-1111-2222-333344445555 root\n"
LIVE_UUID = uuid.UUID("11223344-5566-7788-99aa-bbccddeeff00")
CASES = {
    "timer": dict(run=t_timer, vars=[config()]),
    "standard-windows": dict(run=t_default_windows, vars=[config(default="auto-windows")]),
    "ohne-timer": dict(run=t_wait, vars=[config(mode="wait")], size=(3440, 1440)),
    "taste-haelt-an": dict(run=t_key_stops, vars=[config(timeout=8)]),
    "sicherer-modus": dict(run=t_variant, vars=[config(timeout=60)]),
    "menue-ueberspringen": dict(run=t_direct, vars=[config(mode="direct", default="auto-windows")]),
    "ueberspringen-mit-taste": dict(run=t_direct_key, vars=[config(mode="direct")]),
    "einmal-windows": dict(run=t_oneshot, vars=[config(), (LOADER, "LoaderEntryOneShot", 7, u16("auto-windows"))]),
    "einmal-sicher": dict(run=t_oneshot_nocta, vars=[config(), (LOADER, "LoaderEntryOneShot", 7, u16("nocta-safe.conf"))]),
    "einfaches-menue-taste": dict(run=t_classic_key, vars=[config(timeout=60)]),
    "einfaches-menue": dict(run=t_plain, vars=[config(graphical=0, default="auto-windows")]),
    "nach-absturz": dict(run=t_crashed, vars=lambda: [config(), (VENDOR, "NoctaBootTry", 7, build_id())]),
    "kaputte-einstellung": dict(run=t_garbage, vars=[(VENDOR, "NoctaBootConfig", 7, b"\xff\xfe=\0mode=\ntimeout=2\n")]),
    "zuletzt-gestartet": dict(run=t_last, vars=[config(default="@last"), (VENDOR, "NoctaBootLast", 7, b"auto-windows")]),
    "drittes-system": dict(
        run=t_foreign, vars=[config(timeout=60)],
        esp={"EFI/deepin/grubx64.efi": "FAKE", "EFI/deepin/grub.cfg": DEAD, "EFI/fedora/shimx64.efi": "FAKE",
             "EFI/fedora/grub.cfg": f"search --no-floppy --fs-uuid --set=dev {LIVE_UUID}\n"},
        raw=[(0x438, b"\x53\xef"), (0x468, LIVE_UUID.bytes)]),
    "geloeschtes-system": dict(
        run=t_leftovers, vars=[config(timeout=60, hide="efi-opensuse,auto-windows")],
        esp={"EFI/Garuda/grubx64.efi": ("GRUB", DEAD), "EFI/Manjaro/grubx64.efi": ("GRUB", f"search.fs_uuid {LIVE_UUID} root\n"),
             "EFI/opensuse/grubx64.efi": "FAKE"},
        raw=[(0x438, b"\x53\xef"), (0x468, LIVE_UUID.bytes)]),
    "verschluesseltes-system": dict(
        run=t_encrypted, vars=[config(timeout=60)], esp={"EFI/Garuda/grubx64.efi": ("GRUB", DEAD)}, raw=[(0, b"LUKS\xba\xbe")]),
    "windows-kaputt": dict(run=t_broken_windows, vars=[config(timeout=60)], esp={"EFI/Microsoft/Boot/bootmgfw.efi": "kein Programm"}),
    "bitlocker": dict(
        run=t_bitlocker, tpm=True, raw=[(3, b"-FVE-FS-")],
        vars=[config(timeout=60), (GLOBAL, "BootOrder", 7, struct.pack("<HH", 0xB0, 0xA0)),
              (GLOBAL, "Boot00B0", 7, boot_option("Nocta", "\\EFI\\BOOT\\BOOTX64.EFI")),
              (GLOBAL, "Boot00A0", 7, boot_option("Windows Boot Manager", "\\EFI\\Microsoft\\Boot\\bootmgfw.efi"))]),
    "ohne-systemd-boot": dict(run=t_no_sdboot, vars=[config(timeout=60)], esp={"EFI/systemd/systemd-bootx64.efi": None}),
}


def run_case(name, shots):
    case = CASES[name]
    w = pathlib.Path(tempfile.mkdtemp(prefix=f"nocta-boot-{name}-"))
    vm = None
    t = time.time()
    try:
        disk = make_disk(w, case)
        shutil.copy(OVMF / "OVMF_VARS_4M.fd", w / "vars.fd")
        v = case["vars"]
        add_vars(w / "vars.fd", v() if callable(v) else v)
        vm = Vm(w, disk, case.get("size", (1920, 1080)), case.get("tpm", False))
        case["run"](vm, shots)
        return name, None, time.time() - t, re.findall(r"(Aufbau \d+ ms|\d+ Bilder in \d+ ms)", vm.text())
    except Exception as e:
        log = re.sub(r"\x1b\[[0-9;=]*[A-Za-z]", "", vm.text())[-1800:] if vm else ""
        return name, f"{type(e).__name__}: {e}\n{log}", time.time() - t, []
    finally:
        if vm:
            vm.stop()
        shutil.rmtree(w, ignore_errors=True)


def main():
    a = sys.argv[1:]
    shots = pathlib.Path(a[a.index("--shots") + 1]).resolve() if "--shots" in a else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    names = a[a.index("--only") + 1].split(",") if "--only" in a else list(CASES)
    if "bitlocker" in names and not shutil.which("swtpm"):
        names.remove("bitlocker"); print("übergangen: bitlocker (swtpm fehlt)")
    sh("cargo", "build", "--release", "-p", "nocta-boot", "--bin", "nocta-boot", "--example", "fake-os", "--target", "x86_64-unknown-uefi", cwd=ROOT)
    bad = 0
    with concurrent.futures.ThreadPoolExecutor(max(2, (os.cpu_count() or 2))) as ex:
        for f in concurrent.futures.as_completed([ex.submit(run_case, n, shots) for n in names]):
            name, err, secs, info = f.result()
            print(f"{'ok    ' if not err else 'FEHLER'} {name} ({secs:.0f} s) {' · '.join(info)}", flush=True)
            if err:
                bad += 1
                print("    " + err.replace("\n", "\n    "), flush=True)
    print(f"{len(names) - bad} von {len(names)} Fällen bestanden")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
