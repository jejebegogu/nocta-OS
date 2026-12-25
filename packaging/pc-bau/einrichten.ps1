# Richtet den Windows-PC als Bau-Rechner fuer Nocta ein (D-149). Start in PowerShell:
#   irm https://raw.githubusercontent.com/jejebegogu/nocta-os/main/packaging/pc-bau/einrichten.ps1 | iex
# Legt eine eigene Linux-Instanz "NoctaBau" (WSL) an, getrennt von allem anderen, und meldet dort den
# GitHub-Runner an. Nochmal ausfuehren ist erlaubt. Texte ohne Umlaute, weil Windows PowerShell 5.1
# sie je nach Einstellung falsch anzeigt.
$ErrorActionPreference = 'Stop'
$env:WSL_UTF8 = '1'

function Install-NoctaBau {
    $name = 'NoctaBau'
    $ordner = Join-Path $env:LOCALAPPDATA 'NoctaBau'
    $skript = 'https://raw.githubusercontent.com/jejebegogu/nocta-os/main/packaging/pc-bau/einrichten.sh'
    $basis = 'https://cloud-images.ubuntu.com/wsl/releases/24.04/current/'
    $abbild = 'ubuntu-noble-wsl-amd64-wsl.rootfs.tar.gz'

    # Fuehrt einen Teil von einrichten.sh als root in der Instanz aus
    function Invoke-Teil([string]$teil) {
        $teile = $teil.Split(' ')
        wsl.exe -d $name -u root --cd / --exec bash /root/einrichten.sh @teile
        if ($LASTEXITCODE -ne 0) { throw "Schritt '$($teile[0])' ist gescheitert, siehe Meldung oben." }
    }

    Write-Host '1/5  WSL pruefen'
    $ErrorActionPreference = 'Continue'  # sonst bricht 5.1 schon bei einer Zeile auf stderr ab
    wsl.exe --status *> $null
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) {
        Write-Host '     WSL fehlt noch, Windows fragt gleich nach Erlaubnis.'
        $p = Start-Process wsl.exe -ArgumentList '--install', '--no-distribution' -Verb RunAs -Wait -PassThru
        if ($p.ExitCode -ne 0) { throw 'WSL liess sich nicht installieren.' }
        Write-Host 'Jetzt den PC neu starten und danach denselben Befehl nochmal ausfuehren.' -ForegroundColor Yellow
        return
    }

    Write-Host '2/5  Eigene Linux-Instanz anlegen'
    $vorhanden = @(wsl.exe --list --quiet) | ForEach-Object { "$_".Trim() }
    if ($vorhanden -notcontains $name) {
        $laufwerk = (Get-Item $env:LOCALAPPDATA).PSDrive
        if ($laufwerk.Free -lt 100GB) { throw "Auf Laufwerk $($laufwerk.Name): sind keine 100 GB frei." }
        New-Item -ItemType Directory -Force $ordner | Out-Null
        $datei = Join-Path $ordner $abbild
        $alt = $ProgressPreference; $ProgressPreference = 'SilentlyContinue'  # sonst laedt 5.1 im Schneckentempo
        $summen = (Invoke-WebRequest -UseBasicParsing "${basis}SHA256SUMS").Content
        if ($summen -is [byte[]]) { $summen = [Text.Encoding]::ASCII.GetString($summen) }
        Invoke-WebRequest -UseBasicParsing "$basis$abbild" -OutFile $datei
        $ProgressPreference = $alt
        $soll = ($summen -split "`n" | Where-Object { $_ -match "\s\*?$([regex]::Escape($abbild))\s*$" }) -replace '\s.*$', ''
        $ist = (Get-FileHash -Algorithm SHA256 $datei).Hash
        if (-not $soll -or $ist -ne $soll) { Remove-Item $datei; throw 'Pruefsumme des Ubuntu-Abbilds stimmt nicht.' }
        wsl.exe --import $name (Join-Path $ordner 'platte') $datei --version 2
        if ($LASTEXITCODE -ne 0) { throw 'Die Linux-Instanz liess sich nicht anlegen.' }
        Remove-Item $datei
    }

    Write-Host '3/5  Voraussetzungen pruefen und Pakete installieren (ein paar Minuten)'
    # Ohne Pipe und ohne Windows-Datei, damit Zeilenenden und Kodierung heil bleiben
    wsl.exe -d $name -u root --cd / --exec sh -c "command -v curl >/dev/null || (apt-get update -q && apt-get install -y -q curl ca-certificates)"
    wsl.exe -d $name -u root --cd / --exec curl -fsSL -o /root/einrichten.sh $skript
    if ($LASTEXITCODE -ne 0) { throw 'Das Linux-Skript liess sich nicht laden.' }
    Invoke-Teil 'pruefen'
    Invoke-Teil 'grundlage'
    wsl.exe --terminate $name | Out-Null  # uebernimmt systemd und die Abschottung

    Write-Host '4/5  Bei GitHub anmelden'
    Write-Host '     Im Browser oeffnet sich gleich GitHub. Dort steht unter "Configure" eine Zeile mit'
    Write-Host '     --token und dahinter eine lange Zeichenkette. Nur diese Zeichenkette kopieren.'
    Start-Process 'https://github.com/jejebegogu/nocta-bau/settings/actions/runners/new?arch=x64&os=linux'
    $token = (Read-Host '     Token hier einfuegen').Trim()
    if ($token -notmatch '^[A-Za-z0-9]{20,}$') { throw 'Das sieht nicht nach dem Token aus. Befehl einfach nochmal starten.' }
    Invoke-Teil "runner $token"

    Write-Host '5/5  Autostart einrichten'
    # Eine WSL-Instanz schlaeft ein, sobald kein Windows-Programm sie offen haelt. Deshalb haelt ein
    # unsichtbares Fenster sie ab der Anmeldung wach. Pausieren (z. B. zum Zocken) gilt bis zur
    # naechsten Anmeldung oder bis "weitermachen"; einen laufenden Bau uebernimmt dann GitHub.
    $shell = New-Object -ComObject WScript.Shell
    function New-Verknuepfung([string]$pfad, [string]$befehl) {
        New-Item -ItemType Directory -Force (Split-Path $pfad) | Out-Null
        $v = $shell.CreateShortcut($pfad)
        $v.TargetPath = 'powershell.exe'
        $v.Arguments = "-NoProfile -WindowStyle Hidden -Command `"$befehl`""
        $v.WindowStyle = 7
        $v.Save()
    }
    $an = "wsl.exe -d $name -u root --cd / --exec sleep infinity"
    $menue = Join-Path ([Environment]::GetFolderPath('Programs')) 'Nocta-Bau'
    New-Verknuepfung (Join-Path ([Environment]::GetFolderPath('Startup')) 'Nocta-Bau.lnk') $an
    New-Verknuepfung (Join-Path $menue 'Nocta-Bau weitermachen.lnk') $an
    New-Verknuepfung (Join-Path $menue 'Nocta-Bau pausieren.lnk') "wsl.exe --terminate $name"
    Start-Process (Join-Path $menue 'Nocta-Bau weitermachen.lnk')
    Write-Host 'Fertig! Dein PC baut ab jetzt mit, sobald er an ist und du angemeldet bist.' -ForegroundColor Green
}

try { Install-NoctaBau } catch { Write-Host "FEHLER: $($_.Exception.Message)" -ForegroundColor Red }
