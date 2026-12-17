#!/bin/sh
# Test für das Easteregg `limp bizzkit`.
set -eu
LIMP="$(dirname "$0")/../../system/overlay/usr/bin/limp"
[ "$("$LIMP" bizzkit)" = "Grrrrr" ] || { echo "FEHLER: falsche Ausgabe"; exit 1; }
if "$LIMP" bizkit 2>/dev/null; then echo "FEHLER: falsches Argument akzeptiert"; exit 1; fi
if "$LIMP" 2>/dev/null; then echo "FEHLER: ohne Argument akzeptiert"; exit 1; fi
echo "limp: ok"
