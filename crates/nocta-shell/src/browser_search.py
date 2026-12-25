"""Trägt eine Suchmaschine in die Auswahl von Umbra ein (D-154). Aufruf: DATENBANK JSON, siehe browser_search.rs.

Chromium hat dafür keinen offiziellen Weg: Erweiterungen dürfen das nur unter Windows und macOS, und eine
Richtlinie gälte für alle Browser auf Chromium-Basis („Von deiner Organisation verwaltet“).
"""
import json
import sqlite3
import sys

engine = json.loads(sys.argv[2])
row = {
    "short_name": engine["short_name"],
    "keyword": engine["keyword"],
    "favicon_url": engine["favicon_url"],
    "url": engine["url"],
    "safe_for_autoreplace": 0,
    "originating_url": "",
    "input_encodings": ";".join(engine["input_encodings"]),
    "suggest_url": engine["suggestions_url"],
    "prepopulate_id": engine["prepopulate_id"],
    "sync_guid": engine["synced_guid"],
    "alternate_urls": "[]",
    "is_active": 1,
    # Prüfsumme über die Adresse; ohne sie rechnet Chromium neu
    "url_hash": None,
}
db = sqlite3.connect(f"file:{sys.argv[1]}?mode=rw", uri=True, timeout=1)
known = {c[1] for c in db.execute("PRAGMA table_info(keywords)")}
if not {"sync_guid", "prepopulate_id", "url"} <= known:
    sys.exit("Umbras Liste der Suchmaschinen hat ein unbekanntes Format")
row = {k: v for k, v in row.items() if k in known}
with db:
    changed = db.execute(
        f"UPDATE keywords SET {', '.join(f'{k} = :{k}' for k in row)} WHERE sync_guid = :sync_guid", row
    ).rowcount
    if not changed:
        db.execute(f"INSERT INTO keywords ({', '.join(row)}) VALUES ({', '.join(':' + k for k in row)})", row)
db.close()
