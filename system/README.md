# system/

`overlay/` wird beim Image-Build (siehe `image/`) 1:1 ins Root-Dateisystem kopiert.
Nur kleine Systemdateien gehören hierher (Skripte, Konfiguration); Programme werden als .deb gebaut.
