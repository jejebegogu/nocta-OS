#!/usr/bin/env bash
# Stellt die eigene Suchseite von Umbra zusammen (D-154): SearXNG in der Fassung aus `quelle`,
# seine Python-Teile aus requirements.lock (mit Prüfsummen, fertige Räder für Debians Python 3.13) und
# das Nocta-Aussehen. Der sichtbare Name steht nur in der Datei `name`.
#   packaging/umbra-suche/bauen.sh ZIELWURZEL       → ZIELWURZEL/usr/lib/nocta/umbra-suche
#   packaging/umbra-suche/bauen.sh --aktualisieren  → quelle und requirements.lock auf den neuesten Stand
# Braucht git, python3 mit pip, strip (binutils) und Netz zu github.com und pypi.org.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
REPO=https://github.com/searxng/searxng
# Debian 13: Python 3.13, glibc 2.41
PIP=(python3 -m pip --disable-pip-version-check --no-input)
ZIELPYTHON=(--python-version 3.13 --implementation cp --abi cp313 --abi abi3 --abi none
    --platform manylinux_2_34_x86_64 --platform manylinux_2_28_x86_64 --platform manylinux_2_17_x86_64
    --platform manylinux2014_x86_64 --platform any --only-binary ':all:')
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

holen() { # COMMIT
    git -C "$TMP" init -q src
    git -C "$TMP/src" fetch -q --depth 1 "$REPO" "$1"
    git -C "$TMP/src" checkout -q --detach FETCH_HEAD
}

if [[ "${1:-}" == --aktualisieren ]]; then
    holen refs/heads/master
    echo "commit=$(git -C "$TMP/src" rev-parse HEAD)" > "$HERE/quelle"
    { grep -v '^#' "$TMP/src/requirements.txt"; echo waitress; } > "$TMP/in.txt"
    "${PIP[@]}" install -q --dry-run --ignore-installed --target "$TMP/x" "${ZIELPYTHON[@]}" \
        --report "$TMP/report.json" -r "$TMP/in.txt"
    python3 -I - "$TMP/report.json" > "$HERE/requirements.lock" <<'P'
import json, sys
print("# Erzeugt von bauen.sh --aktualisieren, nicht von Hand ändern")
for i in sorted(json.load(open(sys.argv[1]))["install"], key=lambda i: i["metadata"]["name"].lower()):
    digest = i["download_info"]["archive_info"]["hashes"]["sha256"]
    print(f'{i["metadata"]["name"]}=={i["metadata"]["version"]} --hash=sha256:{digest}')
P
    cat "$HERE/quelle"
    exit
fi

OUT="${1:?Zielwurzel fehlt}/usr/lib/nocta/umbra-suche"
commit=$(sed -n 's/^commit=//p' "$HERE/quelle")
[[ "$commit" =~ ^[0-9a-f]{40}$ ]] || { echo "umbra-suche: quelle nennt keinen Commit" >&2; exit 1; }
rm -rf "$OUT"
mkdir -p "$OUT"
holen "$commit"
cp -r "$TMP/src/searx" "$OUT/searx"
cp "$TMP/src/LICENSE" "$OUT/LICENSE"
"${PIP[@]}" install -q --no-deps --require-hashes --no-compile --target "$OUT/libs" "${ZIELPYTHON[@]}" -r "$HERE/requirements.lock" \
    2> >(grep -v "running pip as\|Running pip as" >&2)

# Fassung für die Fußzeile (SearXNG ist AGPL: der Link zum genauen Quelltext gehört dazu)
stand=$(git -C "$TMP/src" log -1 --format=%cd --date=format:%Y.%-m.%-d)
cat > "$OUT/searx/version_frozen.py" <<P
VERSION_STRING = "$stand+${commit:0:9}"
VERSION_TAG = VERSION_STRING
DOCKER_TAG = "$stand-${commit:0:9}"
GIT_URL = "$REPO/tree/$commit"
GIT_BRANCH = "master"
P

# Was auf einem deutsch/englischen Einzelplatz nie gebraucht wird, macht über die Hälfte der Größe aus
python3 -I - "$OUT" <<'P'
import shutil, sys
from pathlib import Path
out = Path(sys.argv[1])
for d in list(out.rglob("__pycache__")) + [out / "libs/bin"]:
    shutil.rmtree(d, ignore_errors=True)
for pattern in ("*.map", "*.br", "*.gz"):
    for f in (out / "searx/static").rglob(pattern):
        f.unlink()
# babel liest eine Sprache erst, wenn sie gebraucht wird; root und die Grundsprachen reichen
keep = {"root", "de", "en", "fr", "es", "it", "nl", "pl", "pt", "tr", "ru", "uk", "ar", "ja", "zh"}
for f in (out / "libs/babel/locale-data").glob("*.dat"):
    if f.stem.split("_")[0] not in keep:
        f.unlink()
P

# Die Räder bringen Fehlersuch-Symbole mit (curl_cffi: 39 statt 7 MB)
find "$OUT/libs" -name '*.so' -exec strip --strip-unneeded {} +

# Nocta-Aussehen. Landschaft und Mond kommen aus der Startseite von Umbra, damit beide gleich aussehen.
python3 -I - "$OUT" "$HERE" "$ROOT/system/overlay/usr/share/nocta/chromium/umbra-start.crx" <<'P'
import base64, sys, zipfile
from pathlib import Path
out, here, crx = map(Path, sys.argv[1:])
static, templates = out / "searx/static/themes/simple", out / "searx/templates/simple"
start = zipfile.ZipFile(crx)
(static / "nocta.css").write_text((here / "nocta.css").read_text())
(static / "berge.jpg").write_bytes(start.read("berge.jpg"))
(static / "mond.png").write_bytes(start.read("mond.png"))
moon = start.read("mond128.png")
(static / "img/favicon.png").write_bytes(moon)
(static / "img/searxng.png").write_bytes(start.read("mond.png"))
image = base64.b64encode(moon).decode()
svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 128"><image width="128" height="128" href="data:image/png;base64,{image}"/></svg>'
(static / "img/favicon.svg").write_text(svg)
(templates / "searxng-wordmark.min.svg").write_text(svg)


def patch(name, *pairs, base=templates):
    path = base / name
    text = path.read_text()
    for old, new in pairs:
        if text.count(old) != 1:
            sys.exit(f"umbra-suche: {name} hat sich geändert, Stelle nicht eindeutig: {old}")
        text = text.replace(old, new)
    path.write_text(text)


patch(
    "base.html",
    ("</head>", "  <link rel=\"stylesheet\" href=\"{{ url_for('static', filename='nocta.css') }}\" type=\"text/css\">\n</head>"),
)
patch("base.html", ("{% if get_setting('general.contact_url') %}", "{% if false %}"))
# Google verpackt manche Treffer als /url?q=&url=ZIEL statt /url?q=ZIEL. SearXNG kennt nur q, der Link führte
# dann ins Leere. Ohne Ziel fliegt der Treffer raus.
engines = out / "searx/engines"
patch(
    "google.py",
    (
        """    target = parse_qs(urlparse(raw_url).query).get("q", [""])[0]
    return target if target.startswith("http") else raw_url
""",
        """    args = parse_qs(urlparse(raw_url).query)
    for target in [*args.get("q", []), *args.get("url", []), raw_url]:
        if target.startswith(("http://", "https://")):
            return target
    return ""
""",
    ),
    ("        if not title:\n", "        if not title or not url:\n"),
    base=engines,
)
patch("google_videos.py", ("        if not title:\n", "        if not title or not url:\n"), base=engines)
patch("google_news.py", ("if not title or url in seen:", "if not title or not url or url in seen:"), base=engines)
patch("index.html", ("<h1>SearXNG</h1>", "<h1>{{ instance_name }}</h1>"))
patch(
    "messages/no_results.html",
    (
        """<li>{{ _("Switch to another instance:") }} <a href="https://searx.space">https://searx.space</a></li>""",
        """<li><a href="https://duckduckgo.com/?q={{ q|urlencode }}">Bei DuckDuckGo suchen</a></li>""",
    ),
)
P
cp "$OUT/searx/favicons/favicons.toml" "$OUT/favicons.toml"
install -m 0755 "$HERE/server.py" "$OUT/server.py"
name=$(head -n1 "$HERE/name")
sed "s|@NAME@|$name|" "$HERE/settings.yml" > "$OUT/settings.yml"
chmod -R u+rwX,go+rX,go-w "$OUT"
echo "Umbra-Suche $stand+${commit:0:9}: $(du -sm "$OUT" | cut -f1) MB"
