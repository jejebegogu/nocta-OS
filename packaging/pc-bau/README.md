# Nocta auf dem eigenen PC bauen (D-149, D-151, D-171)

Der PC baut neue Stände von `main` und testet eigene Zweige vor dem Einbauen, beides in einer eigenen VM unter Nocta. Ist er aus, läuft gerade Windows oder klappt dort etwas nicht, baut
GitHub wie bisher. Signiert und veröffentlicht wird immer bei GitHub.

## Ablauf
1. Push auf `main` → `image.yml`, Job `pc`: `warten.sh` fragt, ob der PC an ist, und schickt den Auftrag an
   das private Repo `nocta-bau`.
2. Der Runner auf dem PC führt `pc-bau.yml` aus: dieselben Schritte wie bei GitHub
   (`.github/actions/abbild-bauen`), samt Boot-Test.
3. `warten.sh` holt das Paket ab, Job `veroeffentlichen` signiert es und legt es in die Paketquelle.

Debians Pakete fürs Image behält die VM zwischen den Bauten (apt-cacher-ng, höchstens 15 GB); das Laden war zu Hause
der langsamste Teil.

Das letzte voll getestete Abbild bleibt in `~/nocta-grundlage` liegen (rund 9 GB). Solange sich am Aufbau nichts ändert,
kommt bei einem Update nur das neue Paket hinein, danach läuft der Boot-Test (`image/grundlage.sh`, D-199).

Tests vor dem Einbauen: Jeder Push auf einen Zweig startet `ci.yml` (Pushes auf `main` testet GitHub). Dessen Job `pc` schickt den Commit an den
PC, der ihn mit `main` zusammenführt und testet (`pc-test.yml`, dieselben Schritte wie bei GitHub:
`.github/actions/testen`). Ist er aus oder beschäftigt oder scheitert ein Test, laufen die Tests bei GitHub, und
deren Ergebnis zählt. Das Ende des Protokolls vom PC steht dann im Job `pc`.

Von Hand gestartete Läufe (ISO, Steam-Test, Zweige) laufen weiter nur bei GitHub. Läufe auf dem PC laden
kein `nocta-image` hoch; für `update-test.yml` einen Lauf von Hand starten.

## Einrichten
Voraussetzung: Nocta, SVM im BIOS an, 16 GB Arbeitsspeicher, 100 GB frei.
1. Token anlegen: <https://github.com/settings/personal-access-tokens/new?name=Nocta-Bau&expires_in=366&actions=write&administration=read>
   Bei „Repository access“ **Only select repositories** und nur `nocta-bau` wählen.
2. Das Token als Secret `NOCTA_BAU_TOKEN` in nocta-os ablegen:
   <https://github.com/jejebegogu/nocta-os/settings/secrets/actions/new>
3. Auf dem PC in Nocta im Terminal, ohne sudo:

       curl -fsSL https://raw.githubusercontent.com/jejebegogu/nocta-os/main/packaging/pc-bau/einrichten.sh | bash

Danach startet die VM mit jeder Anmeldung. In der App-Übersicht liegen „Nocta-Bau pausieren“ und „Nocta-Bau
weitermachen“; Pause gilt bis zur nächsten Anmeldung. Der Bau nimmt nur Rechenzeit, die sonst niemand
braucht. Woran sie arbeitet, zeigt das Desktop-Widget „Nocta-Bau“ (Rechtsklick auf den Schreibtisch, D-162), dort
kann man sie auch pausieren. Stand im Terminal: `systemctl --user status nocta-bau`, Konsole der VM: `~/.local/share/nocta-bau/konsole.log`.

Ist ein Steam-Spiel offen, fährt die VM herunter und kommt zwei Minuten nach dem Beenden wieder; GitHub baut solange
(D-203). Abschalten: Rechtsklick auf das Widget, „Beim Spielen weiterbauen“.

Ein Klick auf das Widget öffnet das Zuschauerfenster: laufende Ausgabe, beim Boot-Test das Bild des Test-Nocta (D-213,
`zuschauen.py`). Es liest nur `konsole.log`, in die VM führt davon kein Weg.

## Sicherheit
- Der Runner ist nur im privaten `nocta-bau` angemeldet, nie in diesem öffentlichen Repo.
- `pc-bau.yml` baut nur Commits, die auf `main` liegen. `pc-test.yml` testet nur Commits, die auf einem Zweig von
  nocta-os selbst liegen. Pull Requests aus Forks testet immer GitHub.
- Wer auf Zweige von nocta-os pushen darf, kann damit Code in der VM ausführen. Schreibrechte also nur an Leute
  geben, denen man das zutraut.
- Signierschlüssel und Token bleiben bei GitHub und kommen nie auf den PC.
- Die VM sieht keine Dateien des PCs und hat keinen Zugang von außen (kein SSH). Ins Netz darf sie, auch ins
  Heimnetz.

## Wieder loswerden
Secret `NOCTA_BAU_TOKEN` löschen (dann baut sofort wieder nur GitHub) und denselben Befehl mit
`| bash -s entfernen` statt `| bash` ausführen.

## Ohne PC testen
`bauen.yml` in `nocta-bau` von Hand starten, mit `runner` = `["ubuntu-24.04"]` (kostet Gratis-Minuten).
Für `bau` reicht die Zeit dort nicht: Der Boot-Test läuft auf den kleinen Rechnern privater Repos in seine Frist.
Die Einrichtung der VM prüft `pc-bau-test.yml` bei jeder Änderung in diesem Ordner.
