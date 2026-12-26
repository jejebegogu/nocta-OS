#!/bin/bash
# Eigene Suche von Umbra (D-154) mit Debians Python und Chromium: Läuft der Dienst mit den mitgelieferten
# Bibliotheken, weist er fremde Webseiten ab, landet die Suche des Browsers bei ihm, und behält Umbra beim
# Umstellen seine Tabs? Welche Suchmaschinen antworten, hängt vom Netz ab und steht nur im Log.
#   packaging/umbra-suche/bauen.sh build/suche && cargo build -p nocta-shell --bin nocta-ctl
#   docker run --rm --shm-size=1g -v "$PWD:/repo:ro" debian:trixie /repo/tests/system/test_umbra_suche.sh
set -euo pipefail
R="$(cd "$(dirname "$0")/../.." && pwd)"
if [ "$(id -u)" = 0 ]; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends chromium xvfb xauth dbus procps curl python3 python3-websocket ca-certificates >/dev/null
    cp -r "$R/system/overlay/usr/share/nocta" /usr/share/
    cp -r "$R/system/overlay/usr/lib/chromium/extensions" /usr/lib/chromium/
    mkdir -p /usr/lib/nocta
    cp -r "$R/build/suche/usr/lib/nocta/umbra-suche" /usr/lib/nocta/
    install -m 0755 "$R/system/overlay/usr/bin/umbra" "$R/target/debug/nocta-ctl" /usr/bin/
    install -m 0644 "$R/system/overlay/usr/lib/nocta/i18n.sh" /usr/lib/nocta/
    useradd -m probe
    exec runuser -u probe -- env LANG=C.UTF-8 xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- "$0"
fi

export HOME="$(mktemp -d)"
S=http://127.0.0.1:8377
fail() { echo "FEHLER: $*" >&2; tail -n 30 "$HOME"/*.log >&2 || true; exit 1; }
code() { curl -s -m 20 -o /dev/null -w '%{http_code}' "$@"; }

python3 /usr/lib/nocta/umbra-suche/server.py --port 8377 >"$HOME/suche.log" 2>&1 &
for _ in $(seq 150); do [ "$(code $S/healthz)" = 200 ] && break; sleep 0.2; done
for p in / /preferences /stats /opensearch.xml /static/themes/simple/nocta.css /static/themes/simple/berge.jpg /favicon.ico; do
    [ "$(code "$S$p")" = 200 ] || fail "$p antwortet mit $(code "$S$p")"
done
[ "$(code -H 'Sec-Fetch-Site: cross-site' "$S/search?q=x")" = 403 ] || fail "fremde Webseite kommt durch"
[ "$(code -H 'Sec-Fetch-Site: same-site' "$S/search?q=x")" = 403 ] || fail "anderer Dienst auf diesem Rechner kommt durch"
[ "$(code -H 'Host: boese.example:8377' "$S/search?q=x")" = 403 ] || fail "umgebogener Name kommt durch"
[ "$(stat -c %a "$HOME/.local/state/umbra-suche/schluessel")" = 600 ] || fail "Schlüssel ist für andere lesbar"
echo "ok: Dienst läuft, Fremde bleiben draußen"

for q in "debian linux" "wetter berlin" "mondfinsternis"; do
    t=$(curl -s -G -m 20 -o "$HOME/r.html" -w '%{time_total}' --data-urlencode "q=$q" "$S/search")
    echo "„$q“: $(grep -c '<article' "$HOME/r.html") Treffer in $t s"
    python3 -I - "$HOME/r.html" <<'P'
import re, sys
page = open(sys.argv[1]).read()
for name, rest in re.findall(r'<td class="engine-name">\s*<a[^>]*>\s*([^<]*?)\s*</a>\s*</td>\s*<td class="response-(?:error|time)">\s*(.*?)</td>', page, re.S):
    print("   ", name, "·", re.sub(r"<[^>]*>|\s+", " ", rest).strip())
P
done
# Google verpackt Links auf zwei Arten; ohne echtes Ziel darf kein Treffer übrig bleiben
(cd "$HOME" && SEARXNG_SETTINGS_PATH=/usr/lib/nocta/umbra-suche/settings.yml SEARXNG_SECRET=test python3 -I - <<'P'
import sys
sys.path[:0] = ["/usr/lib/nocta/umbra-suche", "/usr/lib/nocta/umbra-suche/libs"]
from searx.engines.google import unwrap_google_url as u
ziel = "https://example.org/a?b=1"
assert u("/url?q=https://example.org/a%3Fb%3D1&sa=U") == ziel
assert u("/url?esrc=s&q=&rct=j&sa=U&url=https://example.org/a%3Fb%3D1&ved=x") == ziel
assert u(ziel) == ziel and u("/url?q=&sa=U") == u("/search?q=nocta") == ""
P
) || fail "Google-Links werden falsch ausgepackt"
! grep "engine setup was not successful" "$HOME/suche.log" || fail "Quelle lässt sich nicht laden"
echo "Meldungen des Dienstes:"; cut -c1-400 "$HOME/suche.log" | tail -n 60

printf '#!/bin/sh\nexec chromium --no-sandbox --remote-debugging-port=9333 "--remote-allow-origins=*" "$@"\n' >"$HOME/chromium"
chmod +x "$HOME/chromium"
export UMBRA_CHROMIUM="$HOME/chromium"
nocta-ctl browser search set own || fail "Umstellen vor dem ersten Start"
umbra >"$HOME/umbra.log" 2>&1 &
python3 - <<'P' || fail "siehe oben"
import json, subprocess, sys, time, urllib.request
from websocket import create_connection


def pages():
    return [t for t in json.load(urllib.request.urlopen("http://127.0.0.1:9333/json")) if t["type"] == "page"]


def run(page, code, **options):
    ws = create_connection(page["webSocketDebuggerUrl"])
    ws.send(json.dumps({"id": 1, "method": "Runtime.evaluate", "params": {"expression": code, "returnByValue": True, **options}}))
    answer = json.loads(ws.recv())
    ws.close()
    return answer["result"]["result"].get("value")


def wait(what, check, seconds=60):
    end = time.time() + seconds
    while time.time() < end:
        try:
            if found := check():
                print("ok:", what)
                return found
        except (OSError, ValueError, LookupError):
            pass
        time.sleep(0.5)
    print("offen:", [p["url"] for p in pages()])
    sys.exit(f"FEHLER: {what}")


def ctl(*args):
    return json.loads(subprocess.run(["nocta-ctl", "browser", "search", *args], capture_output=True, text=True).stdout)


def search(text):
    # Alles in einem Schritt: first.js lädt die Startseite beim ersten Start mittendrin neu
    # Erst wenn alles geladen ist: Vor start.js (defer) schickt das Formular sich selbst ab (start.html?)
    code = f"""(() => {{ const q = document.getElementById('q');
        // Vor „complete“ lief start.js vielleicht noch nicht, dann schickt sich das Formular selbst ab
        if (document.readyState !== 'complete' || !document.getElementById('moon')?.naturalWidth || !globalThis.chrome?.search) return false;
        q.value = '{text}'; document.getElementById('search').requestSubmit(); return true; }})()"""
    # Manchmal ist die Seite schon weg, bevor ihre Antwort ankommt: Dann zählt, dass die Suche offen ist
    query = "q=" + text.replace(" ", "+")
    wait(f"Startseite sucht „{text}“", lambda: any(query in p["url"] for p in pages()) or any(run(p, code) for p in pages()))


OWN = "http://127.0.0.1:8377/search?q=nocta"
search("nocta mond")
page = wait("Suche landet bei der eigenen Suchseite", lambda: [p for p in pages() if p["url"].startswith(OWN)])[0]
wait("Seite im Nocta-Aussehen", lambda: run(page, "getComputedStyle(document.querySelector('.search_box')).borderRadius") == "27px")
answer = ctl("set", "duckduckgo")
assert answer.get("needs_restart") and ctl()["current"] == "own", answer
answer = ctl("set", "duckduckgo", "restart")
assert answer["ok"], answer
wait("Tab ist nach dem Neustart wieder da", lambda: [p for p in pages() if p["url"].startswith(OWN)])
assert ctl()["current"] == "duckduckgo", ctl()
# Umbras eigene Einstellungen → Suchmaschine → Ändern: Dort steht, was die Seite unter „defaults“ bekommt
urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:9333/json/new?chrome://settings/search", method="PUT"))
LIST = """import('chrome://resources/js/cr.js').then(m => m.sendWithPromise('getSearchEnginesList'))
    .then(l => l.defaults.filter(e => e.url.startsWith('http://127.0.0.1:8377/') && e.canBeDefault).length)"""
wait("Eigene Suche steht einmal in Umbras Auswahl",
     lambda: any(run(p, LIST, awaitPromise=True) == 1 for p in pages() if p["url"].startswith("chrome://settings")))
subprocess.run(["umbra", "chrome://newtab/"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=20)
search("nocta stern")
wait("Suche geht jetzt an DuckDuckGo", lambda: [p for p in pages() if p["url"].startswith("https://duckduckgo.com/?q=nocta")])
P
echo "Eigene Suche: alles da"
