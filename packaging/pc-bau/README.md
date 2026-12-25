# Nocta auf dem eigenen PC bauen (D-149)

Der Windows-PC baut und testet neue Stände von `main`. Ist er aus oder klappt dort etwas nicht, baut
GitHub wie bisher. Signiert und veröffentlicht wird immer bei GitHub.

## Ablauf
1. Push auf `main` → `image.yml`, Job `pc`: `warten.sh` fragt, ob der PC an ist, und schickt den Auftrag an
   das private Repo `nocta-bau`.
2. Der Runner auf dem PC führt `pc-bau.yml` aus: dieselben Schritte wie bei GitHub
   (`.github/actions/abbild-bauen`), samt Boot-Test.
3. `warten.sh` holt das Paket ab, Job `veroeffentlichen` signiert es und legt es in die Paketquelle.

Von Hand gestartete Läufe (ISO, Steam-Test, Zweige) laufen weiter nur bei GitHub. Läufe auf dem PC laden
kein `nocta-image` hoch; für `update-test.yml` einen Lauf von Hand starten.

## Einrichten
Voraussetzung: Windows 11, SVM im BIOS an, 100 GB frei auf dem Laufwerk mit dem Benutzerordner.
1. Token anlegen: <https://github.com/settings/personal-access-tokens/new?name=Nocta-Bau&expires_in=366&actions=write&administration=read>
   Bei „Repository access“ **Only select repositories** und nur `nocta-bau` wählen.
2. Das Token als Secret `NOCTA_BAU_TOKEN` in nocta-os ablegen:
   <https://github.com/jejebegogu/nocta-os/settings/secrets/actions/new>
3. Auf dem PC in PowerShell (falls WSL fehlt: danach neu starten und nochmal ausführen):

       irm https://raw.githubusercontent.com/jejebegogu/nocta-os/main/packaging/pc-bau/einrichten.ps1 | iex

Im Startmenü liegen danach „Nocta-Bau pausieren“ und „Nocta-Bau weitermachen“. Der PC baut, sobald jemand
angemeldet ist.

## Sicherheit
- Der Runner ist nur im privaten `nocta-bau` angemeldet, nie in diesem öffentlichen Repo.
- `pc-bau.yml` baut nur Commits, die auf `main` liegen.
- Signierschlüssel und Token bleiben bei GitHub und kommen nie auf den PC.
- Die WSL-Instanz `NoctaBau` sieht keine Windows-Laufwerke und startet keine Windows-Programme.

## Wieder loswerden
Secret `NOCTA_BAU_TOKEN` löschen (dann baut sofort wieder nur GitHub), in PowerShell
`wsl --unregister NoctaBau`, dazu die Verknüpfungen „Nocta-Bau“ im Startmenü und im Autostart.

## Ohne PC testen
`bauen.yml` in `nocta-bau` von Hand starten, mit `runner` = `["ubuntu-24.04"]` (kostet Gratis-Minuten).
