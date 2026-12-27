#!/bin/bash
# Umbra (D-145) mit Debians echtem Chromium: Startet es unter dem Namen umbra, richtet es Thema und
# Startseite selbst ein, sucht es mit DuckDuckGo und lassen sich Erweiterungen aus dem Chrome Web
# Store einrichten? Läuft in einem Debian-13-Container, weil Ubuntus Chromium nur ein Snap ist.
#   docker run --rm --shm-size=1g -v "$PWD:/repo:ro" debian:trixie /repo/tests/system/test_umbra.sh
set -euo pipefail
R="$(cd "$(dirname "$0")/../.." && pwd)"
if [ "$(id -u)" = 0 ]; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends chromium chromium-l10n xvfb xauth x11-utils procps dbus python3-websocket xdotool ca-certificates >/dev/null
    cp -r "$R/system/overlay/usr/share/nocta" /usr/share/
    cp -r "$R/system/overlay/usr/lib/chromium/extensions" /usr/lib/chromium/
    # Eine Erweiterung aus dem Web Store, wie sie der Nutzer dort anklickt: uBlock Origin Lite
    python3 -c 'import json, sys
entries = json.load(open(sys.argv[1]))
entries["ddkjiahejlhfcafbddmgiahcphecmpfh"] = {"external_update_url": "https://clients2.google.com/service/update2/crx"}
json.dump(entries, open(sys.argv[1], "w"))' /usr/lib/chromium/extensions/external_extensions.json
    useradd -m probe
    exec runuser -u probe -- env LANG=C.UTF-8 xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- "$0"
fi

T="$(mktemp -d)"
export HOME="$T"
fail() {
    echo "FEHLER: $*" >&2
    { tail -n 30 "$T/log"; xwininfo -root -tree; ps -eo pid,args | grep '[c]hromium' | cut -c1-600 | head -5
      cat /usr/bin/chromium /etc/chromium.d/*; } >&2 || true
    exit 1
}
# Was ausgeliefert wird, sind die gepackten Erweiterungen: Sie müssen zum Stand in design/chromium passen
python3 -I - "$R" <<'P' || fail "Startseite geändert, aber nicht neu gepackt: python3 design/chromium/generate.py"
import io, json, pathlib, sys, zipfile
root = pathlib.Path(sys.argv[1])
crx = (root / "system/overlay/usr/share/nocta/chromium/umbra-start.crx").read_bytes()
packed = zipfile.ZipFile(io.BytesIO(crx[12 + int.from_bytes(crx[8:12], "little"):]))
start = root / "design/chromium/start"
source = {p.relative_to(start).as_posix(): p.read_bytes() for p in start.rglob("*") if p.is_file()}
old = [n for n, data in source.items() if n not in packed.namelist() or packed.read(n) != data]
listed = json.loads((root / "system/overlay/usr/lib/chromium/extensions/external_extensions.json").read_text())
version = json.loads(packed.read("manifest.json"))["version"]
if listed["jammbcohlmdoggbnmbolehjkleoeelcp"]["external_version"] != version:
    old.append("external_version")
sys.exit(f"veraltet: {', '.join(old)}" if old else 0)
P
# Im Container gibt es keine Namensräume für die Sandbox; auf Nocta bleibt sie an
printf '#!/bin/sh\nexec chromium --no-sandbox --autoplay-policy=no-user-gesture-required --remote-debugging-port=9333 "--remote-allow-origins=*" "$@"\n' >"$T/chromium"
chmod +x "$T/chromium"
chromium --version
printf '<title>Film</title><video id=v src="file://%s/tests/system/umbra-video.webm" width=640 autoplay loop></video>' "$R" >"$T/film.html"
# Googles Kopierschutz (D-199) wie über den Knopf in den Einstellungen, echt geladen
python3 -I "$R/crates/nocta-shell/src/widevine.py" "$T/.config/umbra" install || fail "Widevine ließ sich nicht laden"
mkdir "$T/web" && echo Anmeldung >"$T/web/index.html"
python3 -m http.server 8095 --bind 127.0.0.1 --directory "$T/web" >/dev/null 2>&1 &
start() { UMBRA_CHROMIUM="$T/chromium" "$R/system/overlay/usr/bin/umbra" "$@" >>"$T/log" 2>&1 & }
start
python3 - "$T/.config/umbra/Default" "$T/film.html" <<'P' || fail "siehe oben"
import json, subprocess, sys, time, urllib.request
from pathlib import Path
from websocket import create_connection

profile = Path(sys.argv[1])
THEME, START, STORE = "bihjajffcnggodkeapnippicfnlnmdpd", "jammbcohlmdoggbnmbolehjkleoeelcp", "ddkjiahejlhfcafbddmgiahcphecmpfh"


def wait(what, check, seconds=60):
    end = time.time() + seconds
    while time.time() < end:
        try:
            if found := check():
                print("ok:", what)
                return found
        except (OSError, ValueError, LookupError):  # LookupError: Seite lädt noch, Antwort ohne result
            pass
        time.sleep(0.5)
    try:
        print("offen:", [(p["title"], p["url"]) for p in pages()])
    except OSError as e:
        print("offen: unbekannt,", e)
    print("Erweiterungen:", [str(p.relative_to(profile)) for p in (profile / "Extensions").glob("*/*")])
    sys.exit(f"FEHLER: {what}")


def pages():
    return [t for t in json.load(urllib.request.urlopen("http://127.0.0.1:9333/json")) if t["type"] == "page"]


def tab(url):
    return json.load(urllib.request.urlopen(urllib.request.Request(f"http://127.0.0.1:9333/json/new?{url}", method="PUT")))


def run(page, code):
    ws = create_connection(page["webSocketDebuggerUrl"])
    ws.send(json.dumps({"id": 1, "method": "Runtime.evaluate", "params": {"expression": code, "returnByValue": True}}))
    answer = json.loads(ws.recv())
    ws.close()
    return answer["result"]["result"].get("value")


page = wait("Startseite steht im ersten Tab", lambda: [p for p in pages() if run(p, "!!document.getElementById('moon')?.naturalWidth")])[0]
wait("Thema eingerichtet", lambda: any((profile / "Extensions" / THEME).glob("*/manifest.json")))
wait("Erweiterung aus dem Web Store eingerichtet", lambda: any((profile / "Extensions" / STORE).glob("*/manifest.json")), 90)
run(page, "document.getElementById('q').value = 'nocta mond'; document.getElementById('search').requestSubmit()")
wait("Suche geht an DuckDuckGo", lambda: [p for p in pages() if p["url"].startswith("https://duckduckgo.com/?q=nocta")])


# Kopierschutz gibt es nur auf sicheren Seiten, und erst, wenn die Seite wirklich da ist
secure = tab("http://127.0.0.1:8095/")
wait("Seite für den Kopierschutz geladen", lambda: run(secure, "document.body?.innerText.includes('Anmeldung')"))
run(secure, """navigator.requestMediaKeySystemAccess('com.widevine.alpha', [{initDataTypes: ['cenc'], videoCapabilities:
    [{contentType: 'video/mp4; codecs="avc1.640028"', robustness: 'SW_SECURE_DECODE'}]}])
    .then((a) => a.createMediaKeys()).then(() => { window.drm = 'ja' }, (e) => { window.drm = String(e) }); 0""")
wait("Kopierschutz antwortet", lambda: run(secure, "window.drm"), 20)
if (drm := run(secure, "window.drm")) != "ja":
    cdm = profile.parent / "WidevineCdm"
    print("Widevine:", [(str(p.relative_to(cdm)), oct(p.stat().st_mode)) for p in cdm.rglob("*")])
    print("Hinweisdatei:", (cdm / "latest-component-updated-widevine-cdm").read_text())
    sys.exit(f"FEHLER: Kopierschutz für Netflix geht nicht: {drm}")
print("ok: Kopierschutz für Netflix geht")


# Schwebende Videos (D-198): beim Tabwechsel macht es Chromium selbst, beim Verlassen von Umbra die
# Erweiterung Umbra-Video auf Tastendruck von Nocta
def floating(film):
    return run(film, "!!document.pictureInPictureElement")


film = tab(f"file://{sys.argv[2]}")
wait("Video läuft mit Ton", lambda: run(film, "!v.paused && v.webkitAudioDecodedByteCount > 0"))
time.sleep(3)
other = tab("about:blank")
wait("Video springt beim Tabwechsel heraus", lambda: floating(film), 15)
urllib.request.urlopen(f"http://127.0.0.1:9333/json/activate/{film['id']}")
wait("Video ist zurück in der Seite", lambda: not floating(film), 15)
subprocess.run(["xdotool", "search", "--name", "^Film", "windowfocus", "--sync"], check=True)
subprocess.run(["xdotool", "key", "alt+shift+Insert"], check=True)
wait("Video springt beim Verlassen heraus", lambda: floating(film), 15)
subprocess.run(["xdotool", "search", "--name", "^Film", "windowfocus", "--sync", "key", "alt+shift+Delete"], check=True)
wait("Video geht beim Zurückkommen in die Seite", lambda: not floating(film), 15)
# Das × hält das Video an, sobald das Fenster zu ist
run(film, "v.dispatchEvent(new Event('leavepictureinpicture', {bubbles: true})); v.pause()")
time.sleep(1)
wait("Nach dem × läuft das Video weiter", lambda: run(film, "!v.paused"), 5)
P
# Unter diesem Namen findet Nocta Symbol und Dock-Eintrag
xwininfo -root -tree | grep -F '"umbra")' || { xwininfo -root -tree; fail "Fenster heißt nicht umbra"; }
# Angemeldet bleiben (D-200): Cookie setzen, Umbra beenden, neu starten
cookie() {
    python3 - "$1" <<'P'
import json, sys, time, urllib.request
from websocket import create_connection

def ask(ws, method, **params):
    ws.send(json.dumps({"id": 1, "method": method, "params": params}))
    while (m := json.loads(ws.recv())).get("id") != 1:
        pass
    return m["result"]

for _ in range(60):
    try:
        new = urllib.request.Request("http://127.0.0.1:9333/json/new?http://127.0.0.1:8095/", method="PUT")
        ws = create_connection(json.load(urllib.request.urlopen(new))["webSocketDebuggerUrl"])
        break
    except OSError:
        time.sleep(0.5)
time.sleep(2)
value = ask(ws, "Runtime.evaluate", expression=sys.argv[1], returnByValue=True)["result"].get("value")
print(value)
if sys.argv[1] != "document.cookie":
    ask(ws, "Browser.close")
P
}
cookie "document.cookie = 'angemeldet=ja; max-age=999999'"
for _ in $(seq 60); do pgrep -u "$(id -u)" -f -- "--user-data-dir=$T/.config/umbra" >/dev/null || break; sleep 0.5; done
start about:blank
[ "$(cookie document.cookie)" = "angemeldet=ja" ] || fail "Cookie ist nach dem Neustart weg"
echo "ok: Cookie übersteht den Neustart"
python3 -c 'import json, sys; sys.exit(json.load(open(sys.argv[1])).get("signin", {}).get("allowed", True))' \
    "$T/.config/umbra/Default/Preferences" || fail "Browser-Anmeldung ist noch an"
echo "Umbra: alles da"
