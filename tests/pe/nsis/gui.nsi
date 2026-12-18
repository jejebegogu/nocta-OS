; Grafischer NSIS-Installer (klassische Oberfläche): Ordner-Seite und Installationsseite mit
; Fortschrittsbalken und Detail-Liste. Der Installer-Thread spricht die Fenster per SendMessage an.
Unicode true
Target amd64-unicode
Name "Nocta GUI Test"
OutFile "nocta-gui-installer.exe"
InstallDir "$PROGRAMFILES64\NoctaGui"
RequestExecutionLevel user
Page directory
Page instfiles

Section
  SetOutPath $INSTDIR
  File daten.txt
  DetailPrint "Nocta: Datei kopiert"
SectionEnd
