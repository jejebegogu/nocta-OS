#!/usr/bin/python3 -I
"""Startet die eigene Suchseite von Umbra (D-154): SearXNG hinter einem kleinen Türsteher.

    server.py [--port N]

Ohne --port kommt der Socket von systemd (umbra-suche.socket), gebunden nur an 127.0.0.1. Der Dienst
beendet sich von selbst, wenn ihn eine Weile niemand braucht; die nächste Suche weckt ihn wieder.
Umgebung: UMBRA_SUCHE_SETTINGS (andere Vorgaben, für Tests), UMBRA_SUCHE_IDLE (Sekunden bis zum Ende).
"""
import logging
import os
import secrets
import socket
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE / "libs")]


def secret():
    """Schlüssel für die Adressen des Bildvermittlers, je Benutzer einmal gewürfelt."""
    state = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state") / "umbra-suche"
    path = state / "schluessel"
    try:
        if text := path.read_text().strip():
            return text
    except OSError:
        pass
    text = secrets.token_hex(32)
    try:
        state.mkdir(parents=True, exist_ok=True)
        with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:
            f.write(text)
    except OSError as e:  # geht auch ohne: Dann gilt der Schlüssel bis zum nächsten Start
        print(f"umbra-suche: Schlüssel nicht gespeichert: {e}", file=sys.stderr)
    return text


CSP = "; ".join(
    [
        "default-src 'none'",
        "script-src 'self'",
        "style-src 'self' 'unsafe-inline'",
        "img-src 'self' data: https://*.tile.openstreetmap.org",
        "font-src 'self'",
        "connect-src 'self'",
        "manifest-src 'self'",
        "media-src https:",
        "frame-src https:",
        "form-action 'self'",
        "base-uri 'self'",
        "frame-ancestors 'none'",
    ]
)


class Guard:
    """Fremde Webseiten laufen im selben Browser und erreichen 127.0.0.1 auch. Durch kommen nur Aufrufe
    aus der Adressleiste, von der Startseite und von der Suchseite selbst."""

    def __init__(self, app, port):
        self.app = app
        self.hosts = {f"127.0.0.1:{port}", f"localhost:{port}"}
        self.last = time.monotonic()

    def __call__(self, environ, start_response):
        # Fremder Host-Name = eine Webseite hat ihren Namen auf 127.0.0.1 umgebogen (DNS-Rebinding).
        # Sec-Fetch-Site setzt der Browser, eine Seite kann es nicht fälschen.
        site = environ.get("HTTP_SEC_FETCH_SITE", "none")
        if environ.get("HTTP_HOST") not in self.hosts or site not in ("none", "same-origin"):
            start_response("403 Forbidden", [("Content-Type", "text/plain; charset=utf-8")])
            return ["Diese Suche antwortet nur aus deinem Browser.\n".encode()]
        self.last = time.monotonic()

        def start(status, headers, exc_info=None):
            headers = [h for h in headers if h[0].lower() != "server-timing"]
            headers += [("Content-Security-Policy", CSP), ("Cross-Origin-Resource-Policy", "same-origin")]
            return start_response(status, headers, exc_info)

        return self.app(environ, start)


def watch(guard, idle):
    """Beendet den Dienst, wenn er lange nichts zu tun hatte. Der Socket bleibt bei systemd."""
    while True:
        time.sleep(min(idle, 60))
        if time.monotonic() - guard.last > idle:
            os._exit(0)


def main():
    if "--port" in sys.argv:
        sock = socket.create_server(("127.0.0.1", int(sys.argv[sys.argv.index("--port") + 1])))
    elif os.environ.get("LISTEN_FDS") == "1" and os.environ.get("LISTEN_PID") == str(os.getpid()):
        sock = socket.socket(fileno=3)
    else:
        sys.exit("umbra-suche: kein Socket (systemctl --user start umbra-suche.socket oder --port N)")

    os.environ["SEARXNG_SETTINGS_PATH"] = os.environ.get("UMBRA_SUCHE_SETTINGS") or str(HERE / "settings.yml")
    os.environ["SEARXNG_SECRET"] = secret()
    # Eine Zeile je Sprache, die bauen.sh weggelassen hat, sagt nichts
    logging.getLogger("searx.locales").setLevel(logging.ERROR)
    import waitress
    from searx.webapp import app

    guard = Guard(app, sock.getsockname()[1])
    idle = int(os.environ.get("UMBRA_SUCHE_IDLE", "3600"))
    threading.Thread(target=watch, args=(guard, idle), daemon=True).start()
    waitress.serve(guard, sockets=[sock], threads=12, ident=None)


if __name__ == "__main__":
    main()
