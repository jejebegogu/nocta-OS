; Test-Installer für nocta-pe (W7): stille Installation und Deinstallation.
; Gebaut im Test mit makensis (Paket nsis), Ziel amd64-unicode.
Unicode true
Target amd64-unicode
Name "Nocta Test"
OutFile "nocta-test-installer.exe"
InstallDir "$PROGRAMFILES64\NoctaTest"
RequestExecutionLevel user
SilentInstall silent
SilentUnInstall silent

Section
  SetOutPath $INSTDIR
  File daten.txt
  WriteRegStr HKCU "Software\NoctaTest" "Pfad" "$INSTDIR"
  WriteINIStr "$INSTDIR\einstellungen.ini" "Allgemein" "Sprache" "Deutsch"
  CreateDirectory "$INSTDIR\Unterordner"
  CopyFiles /SILENT "$INSTDIR\daten.txt" "$INSTDIR\Unterordner"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateDirectory "$SMPROGRAMS\Nocta Test"
  CreateShortcut "$SMPROGRAMS\Nocta Test\Nocta Test entfernen.lnk" "$INSTDIR\uninstall.exe" "/S" "" 0 SW_SHOWNORMAL "" "Entfernt Nocta Test"
SectionEnd

Section "Uninstall"
  Delete $INSTDIR\daten.txt
  Delete $INSTDIR\einstellungen.ini
  RMDir /r $INSTDIR\Unterordner
  Delete "$SMPROGRAMS\Nocta Test\Nocta Test entfernen.lnk"
  RMDir "$SMPROGRAMS\Nocta Test"
  Delete $INSTDIR\uninstall.exe
  RMDir $INSTDIR
  DeleteRegKey HKCU "Software\NoctaTest"
SectionEnd
