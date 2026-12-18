; Grafischer NSIS-Installer mit Komponentenseite: SysTreeView32 mit Zustandsbildern aus einer
; Bildliste (ImageList_AddMasked), Klick- und Tastaturbedienung über TVM_HITTEST/GetMessagePos.
Unicode true
Target amd64-unicode
Name "Nocta Komponenten"
OutFile "nocta-comp-installer.exe"
InstallDir "$PROGRAMFILES64\NoctaComp"
RequestExecutionLevel user
Page components
Page directory
Page instfiles

Section "Programm" SecProg
  SectionIn RO
  SetOutPath $INSTDIR
  File daten.txt
SectionEnd

Section "Beispiele" SecEx
  SetOutPath $INSTDIR\Beispiele
  File daten.txt
SectionEnd

Section /o "Extras" SecExtra
  SetOutPath $INSTDIR\Extras
  File daten.txt
SectionEnd
