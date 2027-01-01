# KNOWN_ISSUES – Bekannte Fehler und Einschränkungen

Format: ID · Komponente · Beschreibung · Workaround/Plan.

## nocta-pe
- **KI-PE-048** · SSPI nur mit Schannel als Client (seit 2026-12-24, D-075): TLS 1.2 und 1.3 gehen, TLS 1.3
  wie unter Windows nur mit SCH_CREDENTIALS. Es fehlen TLS als Server, Client-Zertifikate, TLS 1.0/1.1,
  das Abschalten einzelner Verfahren, Kanalbindung und Wiederaufnahme von Sitzungen; Negotiate, NTLM und
  Kerberos melden SEC_E_SECPKG_NOT_FOUND. Eine Liste erlaubter Verfahren in SCHANNEL_CRED wird übergangen.
- **KI-PE-049** · Job-Objekte (seit 2026-12-24): gelten nur im Prozess, der sie anlegt.
  Grenzen für Speicher, Rechenzeit oder Prozesszahl werden mit ERROR_NOT_SUPPORTED abgelehnt.
- **KI-PE-022** · Signaturen und Neustart (seit 2026-12-19): WinVerifyTrust prüft seit 2026-12-24
  Programmdateien (D-077) und Installationspakete (D-078). Es fehlen Kataloge, CAB und Skripte (TRUST_E_SUBJECT_FORM_UNKNOWN)
  sowie Microsofts ältere Wurzeln (2010, 2011), mit denen es eigene Programme unterschreibt. SHA-1 allein gilt nicht. WTHelper* nennt nur den
  Unterzeichner, keine Gegenzeichner. Eigene Prüfmodule (CryptSIPAddProvider, WintrustAddActionID) werden
  eingetragen, aber nicht aufgerufen. RegisterApplicationRestart meldet E_NOTIMPL, AssocQueryString
  HRESULT_FROM_WIN32(ERROR_NO_ASSOCIATION).
- **KI-PE-023** · Ziehen und Ablegen (seit 2026-12-19): RegisterDragDrop/RevokeDragDrop
  registrieren Ziele echt (mit Referenzzählung), aber Ablegen aus anderen Wayland-Programmen wird
  noch nicht an sie zugestellt; DoDragDrop (Ziehen aus dem Programm) fehlt. DragAcceptFiles merkt sich den
  Wunsch, WM_DROPFILES kommt aus demselben Grund nicht an.
- **KI-PE-024** · Fenster-Kleinigkeiten (seit 2026-12-19): LockWindowUpdate unterdrückt das
  Zeichnen nicht; FlashWindow(Ex) blinkt nicht; ShowCursor zählt nur, blendet den Zeiger nicht
  aus; NotifyWinEvent hat keine Empfänger (keine MSAA/UI-Automation). Z-Reihenfolge gibt es
  nur unter Kindfenstern (Top-Level-Fenster ordnet der Compositor). CreateBitmap kann 4/8 Bit nicht (keine
  Gerätepalette). Menü-Häkchen-Bitmaps (SetMenuItemBitmaps, MIIM_CHECKMARKS) und hbmpItem
  werden gespeichert, gezeichnet wird das eingebaute Häkchen bzw. nur der Text.
  Registerkarten (SysTabControl32): mehrzeilig ohne Umsortieren der Zeilen, TCS_VERTICAL wird
  waagerecht gezeichnet, keine Zusatzbytes über LPARAM-Größe.
- **KI-PE-047** · Infobereich (seit 2026-12-19): Nocta hat noch keinen Infobereich (Tray) in der
  Leiste. Shell_NotifyIconA/W schlagen deshalb fehl (FALSE, ERROR_NOT_SUPPORTED); Programme
  laufen weiter, zeigen aber kein Tray-Symbol und keine Sprechblasen. Lösung: Brücke zu
  StatusNotifierItem bzw. eigener Infobereich in nocta-shell.
- **KI-PE-046** · Ordner- und Geräteüberwachung (seit 2026-12-19): FindFirstChangeNotification nutzt
  inotify (Unterordner bis 4096); FILE_NOTIFY_CHANGE_SECURITY wird auf Attributänderungen
  abgebildet. ReadDirectoryChangesW gibt es seit 2026-12-24. RegisterDeviceNotification nimmt Anmeldungen an,
  es kommen aber nie WM_DEVICECHANGE-Meldungen (kein Gerätedienst angebunden).
- **KI-PE-045** · Dateiänderungs-Meldungen (seit 2026-12-19): SHChangeNotifyRegister beobachtet
  angemeldete Ordner mit inotify (rekursiv bis 4096 Unterordner) und meldet CREATE/DELETE/MKDIR/
  RMDIR/RENAMEITEM/RENAMEFOLDER/UPDATEITEM. Meldungen anderer Quellen (Laufwerke, Netzwerk,
  Dateizuordnungen, SHChangeNotify anderer Programme) gibt es nicht. Die Zustellung per
  Fensternachricht ist bisher nur gebaut, nicht mit einem Programm nachgewiesen.
- **KI-PE-044** · System-Bildliste (seit 2026-12-19): Ordner, Laufwerke und Dateien bekommen
  gezeichnete Symbole in den Farben der eingebauten Steuerelemente, EXE/DLL/ICO ihr eigenes
  erstes Symbol. Dateitypen haben noch keine eigenen Symbole (keine Zuordnung über
  Desktop-Dateien/MIME), keine Überlagerungen (Verknüpfungspfeil). SHGetImageList liefert das
  HIMAGELIST-Handle; die COM-Methoden von IImageList gibt es nicht.
- **KI-PE-043** · ImageList_Read/Write (seit 2026-12-19): Das Stream-Format ist aus
  Formulardaten echter Programme abgeleitet (Kopf „IL“, Bild- und Masken-BMP, 4 Spalten).
  Gelesen werden unkomprimierte DIBs (1–32 Bit); geschrieben wird immer 32 Bit + 1-Bit-Maske.
  ImageList_ReadEx/WriteEx fehlen.
- **KI-PE-042** · Klänge (seit 2026-12-19): PlaySound/sndPlaySound spielen WAV-Dateien und
  WAV-Daten im Speicher über `pw-play` (ersatzweise `paplay`, `aplay`). Systemklänge per Alias
  (SND_ALIAS, SND_ALIAS_ID) und Ressourcen (SND_RESOURCE) liefern FALSE. waveOut spielt seit
  2026-12-24 (D-068); waveIn, MIDI, Mixer und AUX melden null Geräte, MCI fehlt.
- **KI-PE-041** · Shell-Namensraum (seit 2026-12-19): IShellFolder/IEnumIDList nur für das
  Dateisystem. Der Desktop enthält direkt die Laufwerke (kein „Dieser PC“, kein Papierkorb, keine
  Bibliotheken), Kinder des Desktops sind absolute PIDLs. CreateViewObject und BindToStorage
  liefern E_NOTIMPL, GetUIObjectOf (Kontextmenü, Symbol, Datenobjekt, Ablageziel)
  E_NOINTERFACE, IShellFolder2 gibt es nicht. Versteckt = Name beginnt mit Punkt. Fremde PIDLs
  (nicht von nocta-pe erzeugt) werden nicht verstanden.
- **KI-PE-040** · Prozesslisten (seit 2026-12-19): CreateToolhelp32Snapshot/psapi lesen /proc.
  Module gibt es nur für den eigenen Prozess (fremde: ERROR_ACCESS_DENIED), keine Heap-Listen;
  GetMappedFileName und EnumDeviceDrivers melden ERROR_NOT_SUPPORTED (Gerätepfade und Treiber
  gibt es nicht). GetProcessMemoryInfo: Arbeitsmenge = VmRSS, Spitze = VmHWM, privat ≈
  VmData + VmStk; Auslagerungsfelder 0.
- **KI-PE-039** · Windows Installer (D-063, seit 2026-12-24): MSI-Pakete lassen sich installieren,
  reparieren, aktualisieren und entfernen. Es fehlen die Dialoge des Pakets und eine
  Fortschrittsanzeige (ohne /qn fragt Nocta einmal nach und meldet das Ergebnis), Skript-Aktionen
  (VBScript, JScript), verschachtelte Installationen, Patches (.msp), Transformationen (.mst),
  administrative Installationen, Dienste, ODBC, Typbibliotheken, .NET-Assemblys, MoveFiles,
  Mehrfachdateien über mehrere Cabinets und das Quantum-Verfahren. Datenbanken öffnet msi.dll nur
  lesend und versteht nur SELECT. Dateien ohne Versionsangabe werden immer überschrieben. Die
  Ordinalzahlen von msi.dll veröffentlicht Microsoft nicht; sie sind aus der alphabetischen
  Reihenfolge erschlossen und an DLLs aus echten Paketen geprüft. Das gleichzeitige Schreiben in
  die Registry bleibt eine Lücke (KI-PE-010), Internet-Verknüpfungen (.url über
  IUniformResourceLocator) werden übergangen.
- **KI-PE-038** · Winsock (seit 2026-12-19): ws2_32/wsock32 auf Linux-Sockets (IPv4, IPv6,
  AF_UNIX; TCP/UDP). Überlappte E/A, Completion Ports, AcceptEx, ConnectEx und TransmitFile gibt es
  seit 2026-12-24 (D-060). WSADuplicateSocket seit 2026-12-25. Nicht umgesetzt: QoS, Namensraum-Anbieter
  (WSALookupService*). NotifyAddrChange meldet nur Änderungen an IPv4-Adressen. WSAAsyncSelect/
  WSAEventSelect laufen über einen Überwachungsthread (poll, 1 s Ruhetakt).
- **KI-PE-037** · Kryptografie und Installationshilfen (seit 2026-12-19): crypt32 kann nur
  Base64/Hex umwandeln (CryptStringToBinary/CryptBinaryToString; HEXASCII/HEXADDR fehlen) und
  CryptProtectMemory (nur SAME_PROCESS; SHA-256-Schlüsselstrom mit Prozessschlüssel, gleiche
  Daten → gleicher Geheimtext). CryptoAPI-Kontexte (CryptAcquireContext/CryptGenRandom) ohne
  Container; Hashes gibt es seit 2026-12-24, AES-Schlüssel seit 2026-12-26, aber kein RSA, RC4 oder DES. Speicher des Systems sind nur lesbar.
  Zertifikatsketten werden geprüft (D-066), Sperrungen auf Wunsch über Sperrlisten (D-075), nicht über
  OCSP: Ohne erreichbare Liste lautet das Ergebnis „unbekannt“. Es gibt nur die Richtlinien BASE, SSL und MICROSOFT_ROOT. Private Schlüssel zu Zertifikaten,
  PFX-Dateien und BCrypt-Verschlüsselung fehlen. Signierte Nachrichten (CryptMsg*, CryptQueryObject) lassen sich seit
  2026-12-26 lesen, aber nicht prüfen, erzeugen oder entschlüsseln; CryptDecodeObject kennt nur Unterzeichner, Merkmale,
  Programmangaben, Zeiten, Zahlen und Bytefolgen, CryptQueryObject weder Sperr- noch Vertrauenslisten. Das eingebaute regsvr32 kennt /s
  und /u, nicht /i und /n.
- **KI-PE-036** · Gerätekontexte (seit 2026-12-19): CreateDC/CreateIC gibt es nur für den
  Bildschirm („DISPLAY“, „\\.\DISPLAYn“) als Speicher-DC wie GetDC(0); Drucker-DCs gibt es
  nicht (Meldung, Rückgabe 0). Doppelklicks (WM_xBUTTONDBLCLK) entstehen wie unter Windows nur
  für Klassen mit CS_DBLCLKS; von den eingebauten Klassen haben das bisher nur Listenansicht,
  Baumansicht und Kopfzeile (Knöpfe, Listenfelder u. a. bekommen zwei Einzelklicks).
  WM_CONTEXTMENU kommt nach WM_RBUTTONUP über DefWindowProc (Kindfenster reichen es an das
  Elternfenster weiter); Umschalt+F10 und die Menütaste lösen es noch nicht aus.
- **KI-PE-035** · Eigenschaftssystem propsys (seit 2026-12-19): feste Tabelle mit 27 häufigen
  Systemeigenschaften (Name, Schlüssel, Typ, englischer Anzeigename); unbekannte Namen →
  TYPE_E_ELEMENTNOTFOUND. Keine Eigenschafts-Schemata (.propdesc), keine Übersetzung, relative
  Beschreibungen, Sortierbeschriftungen und Aufzählungslisten melden E_NOTIMPL. Datumswerte
  werden als „JJJJ-MM-TT hh:mm“ (UTC) formatiert, Größen wie im Explorer als aufgerundete KB.
  Eigenschaftswerte von Dateien (SHGetPropertyStoreFromParsingName/IPropertyStore) gibt es
  noch nicht.
- **KI-PE-034** · Kleinkram für WinMerge (seit 2026-12-19): GetThreadTimes liefert für bereits
  beendete Threads 0 (kein /proc-Eintrag mehr); GetProcessTimes kennt beendete Prozesse nur, wenn sie
  eigene Kinder waren. SHCreateMemStream: LockRegion/UnlockRegion
  melden STG_E_INVALIDFUNCTION, Clone kopiert den Inhalt statt ihn zu teilen.
  GetCompressedFileSize meldet belegte Blöcke (wie bei dünn besetzten Dateien), Kompression gibt
  es nicht. SetWindowsHookEx(WH_MSGFILTER) wird nur gewarnt. SHAddToRecentDocs nimmt nur Pfade
  (SHARD_PATHA/W) und trägt sie mit MIME-Typ application/octet-stream in
  `recently-used.xbel` ein; andere Elemente der Datei außer `<bookmark>` gehen beim Schreiben
  verloren. StrCmp/StrCmpN vergleichen nach Codeeinheiten statt sprachabhängig;
  StrCmpLogicalW vergleicht Ziffernfolgen als Zahlen und den Rest ohne Groß-/Kleinschreibung,
  aber nicht sprachabhängig.
- **KI-PE-032** · MDI (seit 2026-12-19): Kinder sind immer bildschirmfüllend im Client
  („maximiert“); WM_MDITILE/-CASCADE/-ICONARRANGE/-MAXIMIZE/-RESTORE ändern nichts, eigene
  Titelleisten der Kinder werden nicht gezeichnet, das Fenstermenü bekommt keine Einträge
  für die Kinder, Kennungen werden nach dem Schließen nicht neu nummeriert. Ein maximiertes Kind
  liegt bei 0,0 (unter Windows bei -Rand,-Titel), weil Rahmen von Kindfenstern nicht gezeichnet
  werden; die Clientfläche ist dieselbe.
  TranslateMDISysAccel kennt Strg+F4/Strg+F6 noch nicht.
- **KI-PE-031** · Typbibliotheken und Aktivierungskontexte (seit 2026-12-19): LoadTypeLib,
  LoadTypeLibEx und LoadRegTypeLib melden immer TYPE_E_CANTLOADLIBRARY (WinMerge-Plugins mit
  Skripten laufen dadurch nicht). Aktivierungskontexte werden verwaltet (anlegen, aktivieren,
  Stapel je Thread, Modul-Kontexte über QUERY_ACTCTX_FLAG_ACTCTX_IS_HMODULE/-IS_ADDRESS), aber
  aus Manifesten zählen nur WinRT-Klassen (KI-PE-053): FindActCtxSectionString findet nichts (ERROR_SXS_KEY_NOT_FOUND),
  QueryActCtxW kann nur die Klassen 1 (Grunddaten), 2 und 3 (Datei und eine einzige Baugruppe, ohne ihre Kennung) und 5
  (Ausführungsebene „asInvoker“).
- **KI-PE-030** · GDI+ (seit 2026-12-19): eigene Umsetzung der Flachschnittstelle. Bilddateien: PNG und BMP laden und
  speichern, JPEG und GIF nur laden (von GIF das erste Bild), kein TIFF/ICO, keine Metadateien. Kein Text, keine Verläufe entlang von Pfaden, keine eigenen
  Linienenden, von den Schraffuren nur die sechs einfachen und die Prozentmuster. Linienenden flach, eckig, rund und
  dreieckig, die Enden einzelner Striche eines Musters immer flach; Stifte „innerhalb der Form“ zeichnen mittig, und bei
  ungleich gestreckten Achsen ist der Strich überall gleich breit. ImageAttributes ohne eigene Matrix für Grautöne.
  Kantenglättung mit 4-facher Unterabtastung.
- **KI-PE-029** · Inno Setup 5 / WinMerge (seit 2026-12-19): Einbyte-Codepages nur 1252 und
  28591 (dazu UTF-8 und US-ASCII); andere (z. B. 1250, 1251, 437, 850) melden
  ERROR_INVALID_PARAMETER. AddDllDirectory-Ordner werden bei jedem Laden durchsucht, nicht nur
  mit LOAD_LIBRARY_SEARCH_USER_DIRS. Die AppUserModelID wird nur gespeichert. WinMerge-Setup
  kann die Explorer-Erweiterung nicht registrieren (kein regsvr32, kein Explorer), der Rest
  installiert. Die System-Bitmap OBM_CHECKBOXES fehlt (Warnung, kein Abbruch). WinMerge startet
  mit Menüleiste und Symbolleiste und vergleicht zwei Textdateien (Unterschiede markiert);
  Unterschiede auswählen, übernehmen und speichern geht (Tastatur); Ordnervergleich, Plugins
  mit Skripten (Typbibliotheken) und Bilder-/Webvergleich sind nicht durchprobiert.
  WM_NCCALCSIZE wird nicht gesendet: eigene Nicht-Client-Bereiche (z. B. Griffleisten von
  Andockfenstern) gibt es nicht.
- **KI-PE-028** · Schieberegler und Kombinationsfeld (seit 2026-12-19): `msctls_trackbar32`
  zeigt beim Ziehen keine Quickinfo (TBS_TOOLTIPS speichert nur das Fenster, KI-PE-025), sendet
  kein NM_CUSTOMDRAW und kein TRBN_THUMBPOSCHANGING (TBS_NOTIFYBEFOREMOVE). GetComboBoxInfo
  liefert hwndList = 0, weil die aufgeklappte Liste kein eigenes Fenster ist (xdg_popup).
  Im Suchen-Dialog von Notepad++ haben manche Beschriftungen eine graue statt weiße Fläche.
- **KI-PE-027** · Datei-Dialoge über COM (seit 2026-12-19): Zusatz-Steuerelemente aus
  IFileDialogCustomize werden gespeichert, aber nicht angezeigt. Ereignisse OnSelectionChange,
  OnShareViolation und OnOverwrite kommen nicht. AddPlace, SetFilter und SetClientGuid wirken
  nicht; keine Eigenschaftsspeicher (SetProperties/SetCollectedProperties). Mehrfachauswahl
  liefert eine Datei. IShellItem kennt nur Dateisystempfade (keine virtuellen Ordner).
- **KI-PE-026** · Werkzeugleiste, Rebar, WM_PRINT (seit 2026-12-19): Werkzeugleiste ohne
  Anpassen-Dialog (TB_CUSTOMIZE), ohne Ziehen von Schaltflächen und ohne Quickinfos (KI-PE-025);
  TBSTYLE_WRAPABLE bricht nicht in mehrere Zeilen um. Rebar: Bänder lassen sich nicht mit der
  Maus verschieben, Chevron (RBBS_USECHEVRON) wird nicht gezeigt, Bandtexte/-bilder werden nur
  gespeichert. WM_PRINT zeichnet weder Nicht-Client-Bereich (PRF_NONCLIENT) noch Kindfenster
  (PRF_CHILDREN). (Der einmal beobachtete Fehlschlag von `file_dialog_headless` lag am Test:
  zwei Tests bauten gleichzeitig dieselbe EXE; seit 2026-12-19 getrennte Namen.)
- **KI-PE-025** · Quickinfos (seit 2026-12-19): `tooltips_class32` verwaltet Werkzeuge, Texte,
  Zeiten und Farben echt, blendet die Quickinfo aber nicht ein (unter Wayland fehlt noch ein
  Popup ohne Eingabe-Grab). TTM_TRACKACTIVATE, TTM_POPUP, Statusleisten-Quickinfos: ohne Anzeige.
- **KI-PE-021** · Zwischenablage und Ordnerdialog (seit 2026-12-19): Nur Text geht über die
  Wayland-Auswahl zu anderen Programmen; andere Formate (Bilder, Dateilisten, eigene Formate)
  bleiben im Prozess. Wayland erlaubt Setzen und Lesen nur mit Tastaturfokus: ohne Fokus
  gesetzter Text wird beim nächsten Fokus angeboten, Lesen wartet bis zu 1 s auf den Fokus.
  AddClipboardFormatListener meldet nur Änderungen über diese Zwischenablage, nicht Änderungen
  der Wayland-Auswahl durch andere Programme; SetClipboardViewer fehlt; keine
  WM_RENDERALLFORMATS beim Beenden. SHBrowseForFolder zeigt statt eines Baums den aktuellen
  Ordner mit Unterordnern; BIF_BROWSEINCLUDEFILES (Dateien wählen) und eine Statuszeile fehlen.
- **KI-PE-019** · Dateiabbildungen (seit 2026-12-19): Benannter Speicher
  gilt seit 2026-12-24 für alle Programme des Benutzers (D-074), sein Name aber auch noch, solange nur eine
  Ansicht offen ist; SEC_IMAGE/SEC_LARGE_PAGES
  werden nicht ausgewertet; UnmapViewOfFile nimmt nur die Basisadresse einer Ansicht.
  GlobalMemoryStatusEx meldet freien Adressraum ohne Abzug des belegten.
- **KI-PE-020** · Dateien (seit 2026-12-19): MoveFileWithProgress ruft den Fortschritts-Rückruf
  nie auf; benannte NTFS-Datenströme gibt es nicht (FindFirstStreamW → ERROR_HANDLE_EOF wie auf
  FAT); SetProcessAffinityMask setzt die Maske nur für zu diesem Zeitpunkt laufende Threads
  (spätere erben sie). Get/SetFileSecurity bilden nur Besitzer/Gruppe/Jeder auf rwx ab: fremde
  SIDs bekommen keine Rechte, verweigernde Einträge und Besitzerwechsel werden abgelehnt, SACL
  braucht ein Recht, das das Token nicht hat (ERROR_PRIVILEGE_NOT_HELD). DeviceIoControl kennt nur
  FSCTL_SET_SPARSE und IOCTL_DISK_GET_LENGTH_INFO.
- **KI-PE-001** · SEH (W5) funktioniert seit 2026-12-17 (`tests/pe/seh.c`, `cxx_exceptions.cpp`,
  `unhandled.c`). Offen: (a) `longjmp` springt ohne Abwickeln (kein `__finally`/Destruktor zwischen
  setjmp und longjmp); (b) Stapelüberlauf (STATUS_STACK_OVERFLOW) und Guard-Pages werden nicht
  gemeldet – ein Überlauf beendet den Prozess per SIGSEGV; (c) MSVC-C++-Ausnahmen laufen über
  `__CxxFrameHandler3` und seit 2026-12-24 `__CxxFrameHandler4`; mit echtem MSVC gebaute Programme
  (Cppcheck, Python) laufen damit; es fehlen Ausnahmespezifikationen;
  (d) Exitcode eines Absturzes ist unter Linux nur das unterste Byte des Ausnahmecodes (0xC0000005 → 5);
  (e) Thread-Prioritäten werden gespeichert, ändern aber die Linux-Planung nicht;
  (f) `GetProcAddress` kennt nur eingebaute DLLs, `LoadLibrary` fremder DLLs fehlt (→ KI-PE-003-Umfeld).
- ~~**KI-PE-002**~~ · behoben 2026-12-17: echte Threads (`CreateThread`, `_beginthreadex`) mit eigenem TEB,
  eigenem statischen TLS und DLL_THREAD_ATTACH/DETACH; getestet mit `tests/pe/threads.c`.
- **KI-PE-003** · Codepages: ANSI-Codepage ist fest UTF-8 (65001). Programme, die z. B. CP1252-Bytes
  ausgeben, zeigen Umlaute falsch. Plan: Codepage-Tabellen (W4).
- **KI-PE-004** · stdout/stderr sind ungepuffert (jeder printf ein `write`). Korrekt, aber langsamer
  als msvcrt. Datei-Ströme (fopen) sind seit 2026-12-17 gepuffert. Plan: stdout bei Umleitung in
  Datei/Pipe voll puffern.
- **KI-PE-005** · `GetModuleHandle` liefert für eingebaute DLLs 0, da sie kein PE-Image im Speicher
  besitzen. Programme, die per `GetProcAddress(GetModuleHandle("kernel32"))` suchen, scheitern. Plan:
  synthetische Modul-Images mit Exporttabelle (W3).
- **KI-PE-006** · Threads, Grenzen: `TerminateThread` und Fasern in 32 Bit fehlen (Import bricht klar
  ab); `SuspendThread` geht seit 2026-12-24 (D-121) nur bei Threads des eigenen Prozesses. Rechnet ein Thread
  länger als etwa 80 ms in einer eingebauten Funktion, scheitert der Aufruf. Seine Register lassen sich dort lesen,
  aber nicht setzen; TLS-Blöcke beendeter Threads werden nicht freigegeben; `ExitThread` im Hauptthread beendet den
  ganzen Prozess (Windows: erst mit dem letzten Thread); ein zweites `Create*` mit gleichem Namen
  liefert dasselbe Handle statt eines neuen; alle wartbaren Objekte teilen eine Sperre (einfach und
  korrekt, bei sehr vielen Threads langsamer). Plan: nach Bedarf.
- **KI-PE-007** · Prozesse, Grenzen: Startinfo-Felder für Fenster werden ignoriert. Exitcodes sind wie
  unter Linux nur 8 Bit breit (KI-PE-001 d). Handles auf Dateien, Pipes, Sockets, Dateiabbildungen und
  Prozesse, Events, Mutexe und Semaphoren lassen sich seit 2026-12-24 vererben und zwischen Prozessen
  verdoppeln (D-069, D-074), Threads und Zeitgeber nicht (KI-PE-016).
- **KI-PE-096** · OneNote auf dem PC des Nutzers (seit 2026-12-28): Es öffnet sein Hauptfenster und stürzt etwa eine Sekunde später in
  Mso20win32client.dll ab (Lesen aus nicht belegtem Speicher). In der Testumgebung, ohne Anmeldung, kommt das nicht vor. Den Hinweis
  liefert der nächste Absturzbericht (`~/.local/state/nocta/windows/`). Bei 32-Bit-Programmen fehlt darin die Aufrufkette.
- **KI-PE-094** · mlang (seit 2026-12-27): nur UTF-8, UTF-16, US-ASCII, Windows-1252 und ISO 8859-1. Das Raten der Codepage
  kennt nur diese und liest keine Angabe im HTML. Schriftsysteme (EnumScripts) und IMLangFontLink fehlen.
- **KI-PE-093** · Text mit Verweisen (SysLink, seit 2026-12-27): `LWS_USEVISUALSTYLE`, `LWS_USECUSTOMTEXT` und `LIS_HOTTRACK` ändern
  das Aussehen nicht.
- **KI-PE-095** · Angaben für Bedienungshilfen (IAccPropServices, seit 2026-12-27): werden geprüft, aber nicht aufbewahrt. Nocta hat
  keine Bedienungshilfe, die in Windows-Fenster hineinsieht.
- **KI-PE-092** · Auswahlliste mit Symbolen (ComboBoxEx32, seit 2026-12-27): Im Eingabefeld selbst steht kein Symbol, Überlagerungsbilder
  und erweiterte Stile (CBES_EX_*) fehlen, ebenso CBEN_GETDISPINFO und CBEN_DRAGBEGIN. 32-Bit-Programme bekommen kein
  CBEN_ENDEDIT. ImageList_GetIcon und ImageList_ReplaceIcon können Systemsymbole weiter nicht (KI-PE-015).
- **KI-PE-091** · Eingebettete Browser-Komponente (WebBrowser, seit 2026-12-26, D-184): Vom Dokument (IHTMLDocument2) gibt es nur
  Titel, Adresse, Zustand und Hineinschreiben; Elemente, Skriptobjekt, Fensterobjekt und Rahmen fehlen, ebenso Drucken, Downloads,
  `res:`-Adressen und `mk:`. Der Mauszeiger ändert sich über Links nicht, Rechtsklick zeigt kein Menü, eine
  Eingabeaufforderung der Seite (`prompt`) kommt leer zurück. Ereignisse meldet Nocta nur für die ganze Seite, nicht für Rahmen
  darin. Cookies, die ein Programm über wininet setzt, sieht die Seite nicht. `alert` hält die Seite an, bis jemand antwortet.
- **KI-PE-090** · SOAP-Dienste (webservices.dll, seit 2026-12-26): nur als Aufrufer über HTTP und HTTPS. Eigene Dienste
  anbieten, TCP, Named Pipes, binäres XML, Kerberos/NTLM, Client-Zertifikate, WS-Security in der Nachricht und das Laden
  einer WSDL (WsReadMetadata) fehlen und melden WS_E_NOT_SUPPORTED, soweit es die Funktion gibt. Anmeldung am Server geht mit
  Name und Passwort („Basic“). Fehlertexte sind englisch, unabhängig von der Sprache.
- **KI-PE-089** · Netzlaufwerke (mpr.dll, seit 2026-12-26): Nocta verbindet keine Freigaben mit einem Laufwerksbuchstaben und
  kennt keine Netzwerkumgebung. Aufzählungen sind leer, Verbinden meldet, dass kein Netz den Pfad kennt. Freigaben, die
  Linux eingehängt hat, erreichen Programme über Laufwerk Z:.
- **KI-PE-088** · Aufgabenplanung (schtasks, seit 2026-12-26, D-180): Alle Aufgaben laufen als angemeldeter Benutzer, auch
  wenn sie SYSTEM verlangen, und nur während der Sitzung. „Beim Start“ heißt deshalb „beim Anmelden“. Auslöser für
  Leerlauf, Ereignisse und Sperren starten nichts, `schtasks` warnt beim Anlegen; dasselbe gilt für Aktionen, die kein
  Programm sind (ComHandler). `/change` kennt nur Einschalten, Ausschalten, Befehl und Konto. Die Schnittstelle für
  Programme (ITaskService) und das alte `at` fehlen. Termine stimmen auf die Minute.
- **KI-PE-087** · Verzeichnis der bekannten Ordner (KnownFolderManager, seit 2026-12-26): kennt 45 feste Ordner. Eigene
  Ordner anmelden (RegisterFolder) und Ordner verlegen (Redirect, SetPath) melden E_NOTIMPL, virtuelle Ordner fehlen.
- **KI-PE-086** · Verknüpfungen (seit 2026-12-26): GetFileAttributes, GetFileAttributesEx und FindFirstFile melden eine
  Verknüpfung nur dann als solche (FILE_ATTRIBUTE_REPARSE_POINT), wenn sie auf Laufwerk C: liegt und dort hinführt. Bei
  Verknüpfungen von Linux und den Ordnern des Benutzers sehen Programme gleich das Ziel, weil viele beim Durchsuchen
  Verknüpfungen auslassen; auch FILE_FLAG_OPEN_REPARSE_POINT öffnet dort das Ziel. FSCTL_SET_REPARSE_POINT fehlt.
- **KI-PE-085** · Entfernte Aufrufe (RPC, seit 2026-12-26): nur zwischen Windows-Programmen in Nocta, über ncalrpc und ncacn_np
  auf dem eigenen Rechner. Netzprotokolle, dynamische Endpunkte (Endpoint Mapper), asynchrone Aufrufe, Pipes,
  Kontext-Handles, Schnittstellen als Parameter (COM über Prozessgrenzen), eigene Typen (wire_marshal) und das 64-Bit-Format
  NDR64 fehlen und melden einen Fehler. Laufende Aufrufe lassen sich nicht abbrechen. [ptr]-Zeiger, die auf dasselbe Ziel
  zeigen, kommen als zwei Kopien an. Wirft eine Prozedur des Dienstes eine Ausnahme, beendet das den Dienst; unter Windows
  bekäme der Aufrufer sie als Fehlernummer. Geprüft gegen Stubs von widl und Microsofts Click-to-Run, nicht gegen Windows selbst.
- **KI-PE-084** · XML-Dokumente (msxml6, seit 2026-12-26): Von Microsofts eigenen XPath-Funktionen (`ms:`) gibt es node-set und
  string-compare. SAX, Entitäten aus einem Dokumenttyp, Adressen im Netz, Ereignisse
  (onreadystatechange) und Aufrufe über Namen (Skripte) fehlen und melden einen Fehler. `async` lädt trotzdem sofort. Getypte
  Werte gibt es nur für Text, Zahlen, Wahrheitswerte, Base64 und Hex. Leerraum zwischen Elementen fällt ohne
  preserveWhiteSpace weg und steht dann auch beim Speichern nicht mehr da. Umwandlungen (XSLT 1.0): ohne xsl:import, xsl:include,
  xsl:number, Attributgruppen, Zahlenmuster, Ausgabe als HTML und Skripte; eine Vorlage damit wird abgelehnt, ebenso Knoten als
  Parameter und addObject. Schemas (XSD 1.0): ohne xs:include, xs:redefine und Grenzen für Zeitangaben, Vorgabewerte trägt
  die Prüfung nicht ins Dokument ein, das Regelwerk selbst (getSchema) lässt sich nicht ansehen. An Windows' eigenem MSXML
  ist die Ausgabe nicht verglichen, nur an seiner Dokumentation. Es gibt nur die Klassen der Fassung 6.0.
- **KI-PE-083** · Mitgebrachte WinRT-Klassen (seit 2026-12-26): Windows.Foundation.PropertyValue verpackt einzelne Werte,
  Felder (CreateInt32Array usw.) melden E_NOTIMPL. Windows.System.DispatcherQueue kennt nur GetForCurrentThread und
  antwortet immer mit NULL, weil in Nocta niemand solche Warteschlangen anlegen kann. ApiInformation nennt nur die Klassen,
  die Nocta selbst hat; nach Methoden, Eigenschaften, Ereignissen und Verträgen gefragt sagt es immer nein. Windows.Foundation.Uri (seit
  2026-12-27) kennt Domain und QueryParsed nicht, beide melden E_NOTIMPL; Pfade wie `C:\…` nimmt sie nicht an.
- **KI-PE-082** · Lizenzdienst von Windows (slc, sppc, seit 2026-12-26): meldet absichtlich nie eine gültige Lizenz
  und nimmt keine Produktschlüssel an. Lizenzdokumente (.xrm-ms) legt er nur ab und gibt sie wieder heraus, ihre
  Unterschrift prüft er nicht; Rechte leitet er daraus nie ab, auch Produkte führt er deshalb keine auf. Programme, die nur über ihn freigeschaltet werden (Volumenlizenzen), bleiben gesperrt.
  Zehn Funktionen ohne veröffentlichte Beschreibung gibt es nur in 64 Bit, sie melden „nicht unterstützt“.
- **KI-PE-081** · Tinte (InkDisp, seit 2026-12-26): Zwischenablage, Bézierkurven und Schrifterkennung fehlen
  und melden E_NOTIMPL. Speichern und Laden geht als ISF und Base64, nicht als GIF. Tinte mit eigenen Angaben oder benannten
  Sammlungen speichert Nocta nicht (E_NOTIMPL), beim Laden fallen eigene Angaben und Druck mit einer Meldung weg. Punkte ohne
  Huffman-Verfahren, Drehungen und Striche ohne x oder y liest Nocta nicht. Gegen eine echte Datei geprüft sind Striche,
  Stiftbreite und Verformung; Farbe, Durchsichtigkeit und Rasterverfahren nur mit Noctas eigenen Dateien. InkCollector, InkOverlay, InkPicture und InkRenderer fehlen ganz, Programme können
  also noch nicht über diese Klassen schreiben oder malen lassen. Striche haben nur x und y, keinen Druck. „Ecken“
  (PolylineCusps) sind Knicke über 60 Grad, Windows rechnet anders. Fremde Objekte meldet Nocta mit E_INVALIDARG
  statt E_INK_MISMATCHED_INK_OBJECT. Aufrufe über Namen (Skripte) fehlen (KI-PE-031).
- **KI-PE-080** · Fragefenster (TaskDialog, seit 2026-12-26): Rechts-nach-links-Anordnung fehlt, Links lassen sich nur mit
  der Maus auslösen und zeigen keinen Handzeiger, Knöpfe tragen kein Schild für Administratorrechte.
  TDM_UPDATE_ELEMENT_TEXT vergrößert das Fenster bei längerem Text, obwohl Windows die Größe behält.
- **KI-PE-079** · Netzliste und Objekttabelle (seit 2026-12-26): NetworkListManager kennt genau ein Netz, meldet es immer als
  öffentlich und ohne Domäne und hält jede Verbindung für unbegrenzt, auch Mobilfunk. „Online“ heißt, dass es einen Weg ins
  Internet gibt, nicht dass Server erreichbar sind. GetRunningObjectTable gilt nur im eigenen Prozess, Programme finden
  Objekte anderer Programme darin nicht. Von den Monikern gibt es nur einfache Item Moniker (CreateItemMoniker), ohne
  Zusammensetzen, Binden und Speichern.
- **KI-PE-078** · Bilder über WIC (windowscodecs, seit 2026-12-26): liest PNG, JPEG, GIF und BMP, speichert aber nichts
  (kein Encoder). Umrechnen und Skalieren geschehen sofort statt erst beim Abholen. Bilder mit Farbtabelle kommen schon
  aufgelöst an, Farbprofile und Metadaten (EXIF, auch die Drehung) werden übergangen.
- **KI-PE-077** · Direct2D und Direct3D 10 (seit 2026-12-26): Alles malt der Prozessor (D-172), eine Grafikkarte wird nicht
  gemeldet. Von den eingebauten Effekten gibt es zwölf (Liste in COMPATIBILITY.md). Eigene Effekte von Programmen haben nur
  Pixelshader, keine Vertex- und Compute-Shader und keine eigenen Texturen. In Direct2D fehlen außerdem Befehlslisten,
  Farbprofile, Metadateien, Druck und das Verknüpfen und Vergleichen von
  Geometrien. Schrift nur grau geglättet, nicht mit
  Farbkanten. SVG-Bilder (seit 2026-12-27) gehen, Strichmuster, Punktlisten und Pfaddaten daraus aber nur als Text, nicht als
  eigene Objekte. ID2D1DeviceContext2 bis 5 sind da, doch Tinte, Verlaufsnetze, Bildquellen, Bilderstapel und farbige Zeichen
  daraus melden einen Fehler. Direct3D 11 und 12 fehlen ganz.
- **KI-PE-076** · XML-Leser und -Schreiber (xmllite, seit 2026-12-25): Der Leser zerlegt den ganzen Strom auf einmal, kennt keine
  Entitäten aus einem Dokumenttyp und keinen eigenen Auflöser (IXmlResolver). Beide kennen fünf Kodierungen. Der Schreiber
  übernimmt Knoten nur vom eingebauten Leser, und die Marke am Anfang (BOM) schreibt er nur bei UTF-16.
- **KI-PE-075** · OneNote (Microsoft 365) ist noch nicht alltagstauglich (seit 2026-12-25): Der Installer
  `OneNoteSetup.exe` läuft bis zum Ende. OneNote startet danach, öffnet ein vorhandenes Notizbuch, legt Seiten an, nimmt
  Text an und zeigt ihn nach einem Neustart wieder. Es meldet sich als nicht lizenziert und sperrt deshalb unter anderem
  neue Notizbücher und die Optionen. „Sign in“ öffnet Microsofts
  Anmeldeseite (KI-PE-091); was nach der E-Mail-Adresse kommt, ist ungeprüft, der Abgleich ebenso. „Sticky Notes“ öffnet sich (seit
  2026-12-27), und Notizen verlangen eine Anmeldung. MsiProvideQualifiedComponent installiert Fehlendes nicht nach,
  eine eigene Installationsoberfläche (MsiSetExternalUI) wird gemerkt, aber nie aufgerufen.
- **KI-PE-074** · ChatGPT und MSIX-Pakete (seit 2026-12-24): Die Windows-Fassung von ChatGPT lässt sich installieren und
  startet bis zur Anmeldung. Die Rückleitung aus dem Browser und das Abholen der Zugangsdaten sind seit 2026-12-25
  gegen einen nachgestellten Anmeldeserver geprüft; Anmelden bei OpenAI selbst und Chatten sind ungeprüft. Gezeichnet wird in Software, weil Direct3D und EGL fehlen.
  Programme aus MSIX-Paketen laufen ohne Paketidentität; Dienste, Dateizuordnungen, Befehlsnamen und Autostart aus dem
  Manifest fallen weg, gemeinsame Pakete (Windows App Runtime) fehlen, und Pakete aktualisieren sich nicht von allein.
  UWP-Apps und unsignierte Pakete lehnt Nocta ab. Sperrlisten fragt die Installation nicht ab.
- **KI-PE-073** · Nur dem Namen nach vorhanden (seit 2026-12-24): Rund 220 Funktionen melden „nicht unterstützt“, damit
  Chromium nicht abbricht, wenn es sie nachlädt (Liste in COMPATIBILITY.md): Media Foundation, Proxy-Skripte, ESE-Datenbank,
  Windows-Firewall, HID- und USB-Geräte, TPM, eingeschränkte Token. Eigene COM-Klassen gelten nur im selben Prozess,
  Ziehen und Ablegen bricht sofort ab, FoldStringW wandelt nur Ziffern, WSASendMsg ignoriert ECN und Absenderadresse,
  SetMenuInfo ändert die Darstellung nicht.
- **KI-PE-072** · Craft-Apps (seit 2026-12-24): Die Farbauswahl von Windows (ChooseColor) fehlt und meldet
  CDERR_DIALOGFAILURE. Der ArtCraft Launcher zeigt kein Tray-Symbol (KI-PE-047); ob er sich selbst aktualisieren kann,
  ist ungeprüft. Auf Rechnern ohne Vulkan-Treiber starten er und seine Apps nicht.
- **KI-PE-071** · Steam (seit 2026-12-24): Das Anmeldefenster steht und lässt sich bedienen, Anmelden und alles
  danach ist ungeprüft (Steams Server sind aus der Testumgebung nicht erreichbar). Spiele brauchen meist
  Direct3D, das fehlt. In den alten Meldungsfenstern von Steam (VGUI) fehlt der Text.
- **KI-PE-070** · Kein Schlüsselspeicher (seit 2026-12-24): ncrypt.dll kann nichts dauerhaft speichern, weder im
  TPM noch auf der Platte. NCryptOpenStorageProvider meldet das, gerätegebundene Anmeldungen fallen weg.
- **KI-PE-069** · Media Foundation fehlt (seit 2026-12-24): MFStartup meldet E_NOTIMPL. Chromium spielt dann nur,
  was es selbst dekodiert.
- **KI-PE-068** · Threadvorrat (seit 2026-12-24): Eigene Vorräte (CreateThreadpool) begrenzen die Zahl der Threads
  nicht, alle Aufträge laufen im gemeinsamen Vorrat; Vorrang und Kulanzfenster der Zeitgeber werden übergangen.
- **KI-PE-067** · Drucken fehlt (seit 2026-12-24): EnumPrinters liefert eine leere Liste, OpenPrinter
  ERROR_INVALID_PRINTER_NAME.
- **KI-PE-066** · Windows-Dienste (seit 2026-12-24, D-076): Sie laufen mit den Rechten des Benutzers und starten nicht
  von selbst, auch nicht bei Starttyp „automatisch“; Regeln für den Neustart nach einem Absturz
  werden abgelehnt.
- **KI-PE-065** · Mitgebrachte Schriften (seit 2026-12-24): AddFontResource wirkt nur im eigenen Programm, auch ohne
  FR_PRIVATE.
- **KI-PE-064** · Squirrel-Programme (seit 2026-12-24): Sie aktualisieren sich nicht selbst (`Update.exe --update`
  meldet einen Fehler); eine neue Version kommt über ihren Installer. Desktop- und Startmenü-Verknüpfung ergeben zwei
  Einträge im Starter. Ein zweiter Start gibt an das laufende Programm ab, das Fenster kommt aber nicht
  nach vorne, wenn es verdeckt ist: SetForegroundWindow bräuchte ein Aktivierungs-Token des Starters.
- **KI-PE-063** · Fensterzustand (seit 2026-12-24): Minimiert der Nutzer über den Rahmen von Nocta, erfährt das
  Programm nichts davon (Wayland meldet es nicht). Holt das Programm ein minimiertes Fenster selbst zurück,
  bekommt es ein neues Nocta-Fenster und dadurch eine neue Lage. WM_ENTERSIZEMOVE, WM_SIZING und WM_MOVING fehlen,
  Rechtsklick auf eine eigene Titelleiste öffnet kein Systemmenü.
- **KI-PE-062** · Electron und CEF (seit 2026-12-24): Seiten werden in Software gezeichnet, weil Direct3D und OpenGL
  fehlen; der Grafikprozess gibt deshalb beim Start zweimal auf, bevor Chromium umschaltet. Statt
  der Chromium-Sandbox sperrt Nocta die Seitenprozesse ein (D-072); Grafik-, Netzwerk- und Hilfsprozesse sind
  nicht eingesperrt. Absturzberichte entstehen nicht (NtSuspendProcess meldet STATUS_NOT_SUPPORTED). Ungeprüft:
  Videos, Ton und Ziehen mit der Maus.
- **KI-PE-061** · OpenGL über WGL fehlt (seit 2026-12-24): ChoosePixelFormat und Verwandte melden, dass es kein
  Pixelformat gibt. Programme weichen auf Vulkan oder eigenes Zeichnen aus oder starten nicht.
- **KI-PE-060** · Weltkoordinaten (seit 2026-12-24): SetWorldTransform kann nur verschieben; Drehen, Scheren und
  Skalieren meldet ERROR_NOT_SUPPORTED.
- **KI-PE-059** · WinHTTP und WinINet (seit 2026-12-24, Abrufe seit 2026-12-26): HTTP/1.1 mit TLS, Proxy aus den
  Umgebungsvariablen, Cookies, Basic-Anmeldung und WebSocket (WinHTTP) geht. Es fehlen HTTP/2 und HTTP/3, Proxy-Skripte (PAC,
  WPAD), NTLM, Kerberos, Digest, Passport 1.4 (lässt sich einschalten, bleibt aber ohne Wirkung), Client-Zertifikate, FTP und Gopher, der Zwischenspeicher auf der Platte und alle Dialoge.
  Cookies von WinINet gelten nur, bis das Programm endet. An echten Servern im Internet ungeprüft, die Tests laufen gegen
  einen eigenen Server auf demselben Rechner.
- **KI-PE-058** · DPAPI (seit 2026-12-24): Der Schlüssel ist eine Datei, die nur der Benutzer lesen darf. Er hängt
  nicht am Anmeldepasswort; wer die unverschlüsselte Platte in die Hand bekommt, kann geschützte Daten
  lesen. Unter Windows geschützte Daten lassen sich nicht öffnen.
- **KI-PE-057** · Dienste, die Nocta Windows-Programmen nicht gibt (seit 2026-12-24): globale Tastenkürzel,
  künstliche Eingaben, weitere Desktops, Ereignis-Hooks, Bildschirm wach halten, Schutzrichtlinien und
  Prozessvorgaben, Gerätelisten (USB, HID, Bluetooth), Netzwerkerkennung (NLA), Taskleisten-Eigenschaften.
  Die Aufrufe melden einen Fehler oder leere Listen. RmShutdown beendet keine Programme, die Dateien offen halten.
- **KI-PE-056** · WASAPI (seit 2026-12-24): ein Gerät je Richtung, nämlich die Vorgabe von Nocta. Nur
  gemeinsamer Modus (exklusiv: AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED), Periode 10 ms, etwa 50 ms Verzögerung.
  Benachrichtigungen über neue Geräte kommen nie. IAudioEndpointVolume, IAudioSessionManager und
  IAudioMeterInformation fehlen (E_NOINTERFACE), DirectSound und XAudio2 auch. avrt vergibt keinen
  höheren Vorrang für Audio-Threads.
- **KI-PE-055** · Eigene Titelleisten (seit 2026-12-24): Zeichnet ein Windows-Programm Titel und Knöpfe selbst, lässt
  Nocta seinen Rahmen seit 2026-12-25 weg (D-122), geprüft mit ChatGPT, Claude und DesignCraft. Der Knopf zum Anheften
  fehlt dort. Beim Öffnen kann Noctas Titelleiste kurz aufblitzen, weil sich das erst am laufenden Fenster zeigt.
- **KI-PE-054** · DirectWrite (seit 2026-12-24, Textsatz seit 2026-12-26): Schriften suchen, lesen, messen, Zeichen
  rastern und Text setzen geht, auch mit eigenen Schriftladern. Es fehlen senkrechter Satz (samt GSUB „vert“), Ziffernersatz,
  Hinting, eigene Ersatzschriften (IDWriteFontFallback wird gemerkt, nicht befragt), Blocksatz über Glyphen im
  IDWriteTextAnalyzer und die Schriftsätze von IDWriteFactory3 (IDWriteFontSet); was fehlt, meldet E_NOTIMPL. Die
  Umbruchwünsche eingebetteter Objekte (GetBreakConditions) werden übergangen.
- **KI-PE-053** · Ehrlich abwesende Teile (seit 2026-12-24): Grafikkarten für Direct3D (nur das Software-Gerät für
  Direct3D 10 ist da, KI-PE-077), die WinRT-Klassen von Windows
  selbst (eigene Klassen aus dem Manifest eines Programms gehen seit 2026-12-25; PropertyValue, DispatcherQueue
  und PackageManager sind seit 2026-12-26 da, KI-PE-083; PackageManager findet nie ein Paket und richtet keins ein),
  UI Automation und MSAA (Vorleseprogramme), der Hintergrunddienst für Downloads (BITS) sowie Leistungszähler (pdh) melden Programmen, dass es sie
  nicht gibt; Farbprofile sind nie
  zugeordnet. PhotoCraft im CPU-Modus („Keep Using CPU“) verlangt unter Windows Direct3D 12 und startet
  danach nicht mehr, bis der Modus zurückgesetzt ist. Mit Vulkan-Grafikkarte sollte die Frage nicht
  kommen; das ist noch nicht auf echter Hardware geprüft.
- **KI-PE-052** · Maus (seit 2026-12-24): rohe Mausdaten (WM_INPUT) und das Einsperren des Zeigers
  (ClipCursor mit Rechteck) fehlen und melden einen Fehler. Betrifft vor allem Spiele.
- **KI-PE-051** · Vulkan (seit 2026-12-24): nur für 64-Bit-Programme, 32-Bit-Programme finden
  vulkan-1.dll nicht (andere Strukturen). Nicht angeboten werden Debug-Rückrufe, Vollbild-
  Erweiterungen und Speicher, der mit Direct3D geteilt wird. Ändert sich die Fenstergröße, meldet
  der Treiber kein VK_ERROR_OUT_OF_DATE_KHR; Programme müssen auf WM_SIZE reagieren. Geprüft nur
  mit dem Software-Treiber von Mesa, nicht mit einer echten Grafikkarte. OpenGL und Direct3D fehlen.
- **KI-PE-050** · Eingabeaufforderung (seit 2026-12-24): assoc, ftype, das Stellen von Datum und
  Uhrzeit sowie weitere System32-Programme (robocopy, reg, sc, ping, tasklist, PowerShell) fehlen.
  Die Eingabe hat keinen Verlauf und keine Ergänzung mit Tab. copy fragt vor dem Überschreiben
  nicht nach.
- **KI-PE-008** · UCRT-Lücken: wscanf-Varianten und andere Gebietsschemas als „C“ fehlen – Programme brechen
  beim Aufruf mit `DLL!Name` ab.
- **KI-PE-015** · Delphi/Inno-Setup-Grundlagen (2026-12-18): Gebietsschemadaten nur für Deutsch
  und Englisch (andere Sprachen erhalten Englisch); Text↔Zahl in VariantChangeType ohne
  Gebietsschema; HeapDestroy gibt die Blöcke eines privaten Heaps nicht gesammelt frei;
  Zugriffsrechte (ACLs) werden nicht durchgesetzt; SDDL wird
  gelesen und geschrieben, außer Einträgen mit Bedingungen oder Ressourcenattributen (XA, XD, XU, ZA, RA) und Kurznamen von
  Domänenkonten; „Als Administrator“ heißt nur, dass ein Programm sich so sieht (D-064);
  Tasten folgen der Belegung der Sitzung, ToUnicodeEx merkt sich aber keine Tottasten;
  GetKeyboardState kennt nur Umschalt/Strg/Alt; Paletten werden verwaltet, aber nicht auf Farben angewendet; GetObject
  meldet für Schriften den Ersatznamen (Segoe UI/Consolas). Keine eigene Z-Reihenfolge:
  GetWindow/EnumWindows ordnen nach Erzeugung; SetCursorPos ist unter Wayland abgelehnt; WaitForInputIdle
  wartet nicht; IsWindowUnicode folgt der Registrierung der Klasse (nicht späterem Unterklassen);
  DIB-Sections in anderen Formaten als 32 Bit werden bei jedem Zeichnen über einen Schattenpuffer
  abgeglichen (langsamer, Farbtabellen-Formate mit nächstliegender Farbe). Der echte
  Inno-Setup-Installer (6.4.3) startet seinen Assistenten; der bricht noch an fehlenden
  gdi32-Funktionen ab (Ursprung/Clipping/Regionen, indirekte Pinsel/Stifte, weitere
  Zeichenfunktionen) – Liste in PROGRESS.
- **KI-PE-018** · Mitgelieferte DLLs (seit 2026-12-19), Grenzen: `FreeLibrary` ruft
  DLL_PROCESS_DETACH, gibt den Speicher aber nicht frei; zyklische DLL-Abhängigkeiten werden
  abgelehnt; beim Prozessende bekommen DLLs DLL_PROCESS_DETACH (seit 2026-12-19), bei abort()
  wie unter Windows nicht;
  DONT_RESOLVE_DLL_REFERENCES lädt vollständig; Datendatei-Handles haben keine markierten
  unteren Bits. Fremde Prozesse (OpenProcess): Exitcode ist 0, weil Linux ihn nur dem
  Elternprozess meldet. Fensternachrichten zwischen Prozessen (seit 2026-12-19): Zeiger in
  wParam/lParam werden außer bei WM_COPYDATA nicht übertragen (z. B. WM_SETTEXT/WM_GETTEXT an
  fremde Fenster), EnumWindows sieht nur eigene Fenster, Atome als Klassenname wirken nur im
  eigenen Prozess, HWND_BROADCAST erreicht nur eigene Fenster. Zustand abfragen und malen geht seit
  2026-12-24 auch bei Fenstern anderer Prozesse, ihren Inhalt lesen nicht. Ohne Compositor
  zeigt MessageBox nichts, schreibt Titel und Text auf stderr und gibt 0 zurück
  (ERROR_REQUIRES_INTERACTIVE_WINDOWSTATION); Programme, die eine Antwort brauchen, sehen das
  als Fehler. shlwapi: nur die in COMPATIBILITY.md genannten Pfad- und Textfunktionen,
  SHAutoComplete gibt E_NOTIMPL, OBM_CHECKBOXES, OBM_BTNCORNERS und die OBM_OLD_* fehlen. DrawEdge ohne BF_DIAGONAL (meldet Fehler), DrawFrameControl-Symbole sind
  eigene Pixelmuster, nicht die Windows-Glyphen; GetDIBits nach 1/4/8 Bit schreibt eine
  Graustufen-Farbtabelle, DIB_PAL_COLORS fehlt. Datei-Dialoge: keine Mehrfachauswahl (eine Datei, gemeldet), Hook-Prozeduren und
  eigene Vorlagen (OFN_ENABLEHOOK/OFN_ENABLETEMPLATE) werden nicht aufgerufen (gemeldet), kein
  Laufwerkswechsel über die Liste (Pfad mit Laufwerk eintippen geht), keine Vorschau oder
  Explorer-Seitenleiste; der aktuelle Ordner bleibt immer unverändert. SHGetImageList (System-Bildliste) fehlt, SHGetStockIconInfo kennt nur sechs Symbole;
  EndUpdateResource braucht Platz für einen weiteren Abschnittseintrag, wenn .rsrc nicht der letzte
  Abschnitt ist. Hooks wirken nur im eigenen Prozess (dwThreadId = 0
  heißt: alle Threads dieses Programms); Low-Level-, Journal-, Shell- und Nachrichtenfilter-Hooks
  fehlen, WH_CBT meldet nur HCBT_CREATEWND/HCBT_DESTROYWND. Die Einfügemarke blinkt nicht (GetCaretBlinkTime
  liefert nur den gespeicherten Wert). Pfadfunktionen kennen keine „\\\\?\\“-Langpfade. Konsole: Cursorposition unbekannt, keine Konsolenpuffer
  (CreateConsoleScreenBuffer, WriteConsoleOutput), AllocConsole ohne Terminal fehlt.
- **KI-WG-001** · nocta-winget (D-032): Suche über Kennung und Paketnamen (Name aus der
  en-US-Sprachdatei der neuesten Version, sonst irgendeiner), nicht über Stichwörter oder
  Beschreibungen; keine Updates. Entfernen lassen sich nur Pakete, die nocta-winget seit dem
  2026-12-24 selbst installiert hat, und nur, wenn ihr Installer einen Eintrag unter „Programme
  und Features“ anlegt. Installer-Arten msi, wix, msix, appx, inno, nullsoft und exe mit Silent-Schalter (ZIP,
  Portable, Burn werden mit Meldung abgelehnt);
  Abhängigkeiten aus Manifesten werden nicht aufgelöst; der Fortschritt der Installation selbst
  ist nicht messbar (nur Beginn und Ende). `--json` liefert das mit der Seite „Windows-Apps“
  vereinbarte Format (apps/store/tests/fake-nocta-winget); gegen das echte Backend geprüft
  sind dort Suche, Details und „Nicht installierbar“ samt Grund; die Installation aus der
  Oberfläche nur gegen das Fake-Backend (das Backend selbst installiert echt). Programme werden bei `install` ohne Rückfrage ausgeführt – wie
  `winget install`.
- **KI-PE-017** · Inno-Setup-Teil 3 (2026-12-18), Grenzen: RichEdit zeigt nur Text (RTF wird
  beim Einlesen auf Text reduziert; Schriften, Farben, Absatzformate, Hintergrundfarbe und
  URL-Erkennung fehlen, EM_SETCHARFORMAT/EM_SETPARAFORMAT melden 0); GDI kennt keine Schraffur-
  und Musterpinsel (CreateHatchBrush meldet einen Fehler), nur MM_TEXT, MaskBlt nur ohne Maske,
  keine Pfade/Transformationen, LB_FINDSTRING in Listen ohne
  Zeichenketten vergleicht nur die Elementdaten (ohne WM_COMPAREITEM); bcrypt kann nur ECDSA P-256
  und Zufallszahlen (andere Algorithmen: STATUS_NOT_FOUND mit Meldung), Signaturen sind
  deterministisch (RFC 6979). Der Rechnername ist der Linux-Hostname (NetBIOS: groß, 15 Zeichen).
- **KI-PE-016** · Objekte zwischen Prozessen: Events, Mutexe und Semaphoren gelten seit 2026-12-24 über
  Prozessgrenzen (D-074). Wartbare Zeitgeber und Threads nicht: Ihre Namen gelten nur im eigenen Prozess, ihre
  Handles werden weder vererbt noch verdoppelt. Eingesperrte Electron-Seitenprozesse (D-072) können keine Namen
  anlegen, die andere sehen. PulseEvent fehlt. Stirbt der Besitzer eines gemeinsamen Mutex, merken Wartende das nach
  bis zu 100 ms.
- **KI-PE-014** · 32-Bit-Programme (W9, D-030): Stufe 1 (Konsole) und Stufe 2 (Fenster, Dialoge,
  Menüs, Standardsteuerelemente) laufen; die Testsuite läuft in der CI auch als 32-Bit-EXEs.
  Threads, COM (IShellLink) und Listen-/Baumansicht laufen; echte x86-NSIS-Installer laufen in
  den Tests. x86-SEH (FS:[0]-Kette, RaiseException, RtlUnwind), MSVC-`__try` über _except_handler3 und _except_handler4_common und C++-Ausnahmen nach MSVC-x86-ABI (__CxxFrameHandler3, _CxxThrowException) laufen. Der Gleitkomma-/SSE-Zustand steht bei
  Hardwareausnahmen im CONTEXT (FloatSave, ExtendedRegisters) und wird beim Fortsetzen geladen; bei
  RaiseException fehlt er noch. Noch nicht: RtlUnwind mit eigenem Zielbefehl (kehrt
  zum Aufrufer zurück), Prüfung des /GS-Sicherheitscookies in _except_handler4 (wird übergangen), catch(...) für
  SEH-Ausnahmen (/EHa) und C++-Ausnahmespezifikationen in x86, weitere COM-Klassen, Datenexporte außer denen der
  C-Laufzeit. Funktionen, deren Signatur nicht eindeutig
  aus den Quellen hervorgeht, brechen beim Aufruf mit „Signatur unbekannt/mehrdeutig“ ab. Ausgabewerte
  mit Zeigergröße sind in den bisher geprüften Funktionen umgestellt, andere können noch 8 statt 4 Byte
  schreiben. Braucht im Kernel IA32_EMULATION und MODIFY_LDT_SYSCALL (Debian-Standardkernel: beides an).
- **KI-PE-013** · Installer (W7): Stille NSIS-Installation/-Deinstallation und die klassische
  grafische NSIS-Oberfläche (Ordner-Seite, Installationsseite mit Fortschrittsbalken und
  Detail-Liste) laufen (Tests `nsis_installer_silent_install_and_uninstall`,
  `nsis_installer_gui_click_through`), ebenso die Komponentenseite (`nsis_installer_components_page`).
  comctl32 hat bisher `msctls_progress32`, `SysListView32` (seit 2026-12-19 mit echter
  Kopfzeile `SysHeader32`, virtuellen Listen, Rückfragen, Bildlisten, Sortieren, Kästchen; es
  fehlen Gruppen, Kacheln, Bearbeiten von Beschriftungen, Hintergrundbilder, NM_CUSTOMDRAW,
  Ziehen von Elementen (LVN_BEGINDRAG), Quickinfos; Symbol-/Listen-/Kachelansicht werden
  einspaltig mit Symbol gezeichnet; LVM_SETCALLBACKMASK wird gespeichert und fragt Zustände
  nur beim Zeichnen ab; LVN_ODFINDITEM nur für Tastatursuche und LVM_FINDITEM),
  `SysHeader32` (ohne Umsortieren per Ziehen, Filterleiste, HDF_OWNERDRAW – wird normal
  gezeichnet –, Text per LPSTR_TEXTCALLBACK, Mauszeiger-Wechsel am Trenner), `SysTreeView32` (ohne Beschriftung bearbeiten, Ziehen und Ablegen,
  Sortieren, I_CHILDRENCALLBACK/I_IMAGECALLBACK, Tooltips; TVIS_BOLD nur angenähert durch
  versetztes Doppelzeichnen; Dialog-Steuerelemente senden W-Benachrichtigungen, auch in
  A-Dialogen) und Bildlisten (ohne HICON – ImageList_AddIcon/ReplaceIcon melden einen Fehler –,
  ohne Überlagerungen und ILD_SELECTED/BLEND-Hervorhebung). Es fehlen: Registerkarten, Trackbar,
  Modern UI (MUI2: Kopfbild über
  LoadImage geht, ungetestet); COM-Klassen (CoCreateInstance → REGDB_E_CLASSNOTREG, z. B.
  IShellLink: `CreateShortcut` scheitert); Symbole aus EXE/ICO (SHGetFileInfo mit SHGFI_ICON → 0,
  LoadImage für Symbole liefert Pseudo-Handles); SHBrowseForFolder („Browse…“ bricht ab).
  Inno Setup ist noch nicht untersucht. Plan: Inno Setup, Fenstersymbole, SHBrowseForFolder.
- **KI-PE-012** · Dateiattribute/-zeiten: Linux speichert nur „schreibgeschützt“; Versteckt/System/
  Archiv aus SetFileAttributes werden ignoriert, die Erstellungszeit (SetFileTime) ebenso;
  GetFileTime liefert als Erstellungszeit die Statusänderungszeit. MOVEFILE_DELAY_UNTIL_REBOOT
  wird nicht beim Systemstart, sondern beim Ende des letzten Windows-Programms ausgeführt (D-029).
- **KI-PE-011** · Windows-Programme starten (W7): `./programm.exe` über binfmt_misc
  (`/usr/lib/binfmt.d/nocta-pe.conf`, braucht Ausführungsrecht) und Doppelklick über
  `nocta-run.desktop` (MIME-Typen für .exe; Konsolenprogramme bekommen ein Fenster von
  nocta-terminal, das sich wie unter Windows beim Programmende schließt). Der Dateimanager muss
  die Zuordnung noch nutzen; keine Symbole aus der EXE; 32-Bit-EXEs: nur Konsolenprogramme (KI-PE-014).
  In der VM nachgewiesen (Lauf zu 6a7c487, `exe=ok`): `./hallo.exe eins` startet über binfmt,
  Ausgabe und Exitcode 42 stimmen. Doppelklick (Konsolenfenster) noch nicht in der VM geprüft.
- **KI-PE-010** · Registry (W7, D-028): eine Ablage pro Linux-Benutzer, HKLM nicht systemweit. RegNotifyChangeKeyValue,
  RegSaveKey, RegLoadKey und RegConnectRegistry zu anderen Rechnern melden einen Fehler. Es fehlen Sicherheit (RegGetKeySecurity), WOW64-Ansichten
  (KEY_WOW64_32KEY wird ignoriert), flüchtige Schlüssel (REG_OPTION_VOLATILE wird gespeichert),
  Klassen-Namen und Zeitstempel der letzten Änderung (immer 0). HKEY_CLASSES_ROOT überlagert
  HKCU\Software\Classes nicht. Nachgewiesen mit `tests/pe/registry.c` über drei Prozesse.
- **KI-PE-009** · Windows-GUI (W6), Grenzen: (a) BUTTON/EDIT/STATIC und MessageBox gibt es (W6b);
  Bildlaufleisten gibt es seit W6f (ohne Wiederholung beim Gedrückthalten; die aufgeklappte
  Kombinationsliste hat nur die schmale Anzeige); es fehlt CBS_SIMPLE (Owner-Draw-Listenfelder gibt es seit 2026-12-18, Owner-Draw-Kombinationsfelder seit 2026-12-19; deren aufgeklappte Liste ist kein eigenes Fenster, WM_DRAWITEM nennt dort das Kombinationsfeld als hwndItem), die meisten Common Controls (comctl32, siehe KI-PE-013), Menüs in Dialogvorlagen,
  Alt allein bzw. F10 klappt gleich das erste Menü auf (Windows markiert nur die Leiste), Owner-Draw- und Bitmap-Menüeinträge, Bitmaps/Symbole
  aus den Ressourcen (Dialoge und LoadString gibt es seit W6c),
  Zwischenablage, Symbole in der MessageBox, blinkende Einfügemarke, Maus-Hover-Effekte – fehlende
  Aufrufe brechen mit `DLL!Name` ab, fehlende Klassen melden „Fensterklasse … nicht registriert“.
  (b) `SendMessage` an ein Fenster eines anderen Threads wartet seit W7 wie unter Windows auf das
  Ergebnis; zugestellt wird nur, während der Zielthread Nachrichten abholt oder selbst sendet
  (InSendMessage/ReplyMessage fehlen noch). (c) Position eines Hauptfensters bestimmt der
  Compositor (Wayland), `MoveWindow`/`SetWindowPos` ändern nur die Größe wirklich. (d) GDI ohne
  Pfade, Transformationen, Kantenglättung bei Linien/Ellipsen, Kursiv/Unterstrich.
  (e) Cursor-Formen werden nicht an den Compositor weitergegeben. (f) Das Systemmenü
  (GetSystemMenu) wird nicht angezeigt (die Titelleiste zeichnet der Compositor); ein gesperrtes
  „Schließen“ wirkt aber. Plan: weitere comctl32-Steuerelemente, Rest nach Bedarf echter Programme.

## nocta-compositor
- noch keine Einträge

## System-Image
- **KI-IMG-001** · Das Entwicklungsimage hat den Benutzer `nocta` mit Passwort `nocta` (sudo). Nur für
  VM-Tests! Der Installationsassistent (M5) legt echte Benutzer an.
- **KI-IMG-002** · Images können in der Entwicklungsumgebung des Agenten nicht gebaut werden
  (deb.debian.org gesperrt). Gebaut und in QEMU gebootet wird in GitHub Actions (`.github/workflows/image.yml`).
- **KI-IMG-003** · Anmeldebildschirm (greetd + nocta-greeter) erscheint im VM-Test seit 34f667d. Noch
  nicht automatisch geprüft: eine echte Anmeldung über den Greeter bis in nocta-session (der Test
  bräuchte Texteingabe in den Greeter) und der Start über eine logind-Sitzung; die übrigen Prüfungen
  starten den Compositor über seatd.
- ~~**KI-IMG-004**~~ · *Behoben (2026-12-17):* `nocta-polkit-agent` (D-022) startet mit der Sitzung,
  der VM-Boot-Test prüft das (`polkitagent=ok`, Image-Lauf zu ff47760). Noch nicht automatisch
  durchgespielt: die Passwortabfrage für Nicht-Administratoren in der VM (bisher nur lokal).

- **KI-IMG-006** · Boot-Manager (seit 2026-12-24, D-110): nur per Tastatur bedienbar, keine Maus. Auf echter
  Hardware erscheint das Menü (ein PC, 2026-12-24), der Start der Systeme daraus ist dort noch unbestätigt; Notausgang ist das Menü von systemd-boot. Mit eingeschaltetem Secure Boot startet
  er nicht (nichts von Nocta ist signiert). Andere Systeme erkennt er nur auf EFI-Partitionen, nicht reine BIOS-Installationen. ISO und Live-Stick zeigen weiter das Textmenü.

- **KI-IMG-005** · Snapshots und Kernel (D-024): `/usr/lib/nocta/esp-sync` kopiert den neuesten
  Kernel aus /boot samt initrd auf die ESP (Hooks `/etc/kernel/postinst.d` und
  `/etc/initramfs/post-update.d`), behält den bisherigen als Eintrag „Nocta (vorheriger Kernel)“
  und läuft auch nach dem Zurücksetzen mit dem Kernel des zurückgesetzten Stands. Alte
  System-Subvolumes `@alt-*` löscht `nocta-snapshot-cleanup.service` beim nächsten Start. Geprüft:
  esp-sync lokal mit Test-ESP (`NOCTA_ESP`); in der VM laufen `espsync` und `cleanup` im
  Rollback-Test mit und sind nachgewiesen (Lauf zu c5460df: `espsync=ok cleanup=ok`, restore meldet
  „esp-sync: aktuell“, `@alt-…` ist nach dem Neustart gelöscht). Ein echtes Kernel-Update mit
  neuem Kernel wurde noch nicht durchgespielt.

## nocta-compositor (Fortsetzung)
- ~~**KI-COMP-001**~~ · *Behoben (2026-12-17):* Untere Ecken werden gerundet, indem Ecken-Flicken mit der Szene dahinter über den Client gelegt werden (`chrome::corner_patch`). Popups/Unterflächen, die über die Fensterecke hinausragen, werden davon nicht erfasst.
- ~~**KI-COMP-002**~~ · *Behoben (2026-12-17):* Minimieren per Knopf, Super+M oder xdg-Anfrage; Zurückholen bis zum Dock über Super+Umschalt+M oder IPC `restore` (getestet).
- **KI-COMP-003** · Echtes Glas läuft in Pixman- und GLES-Pfad, aber der Blur selbst passiert auf der CPU: Die Szene wird offscreen gezeichnet, per glReadPixels gelesen, weichgezeichnet und als Textur zurückgeladen. Funktioniert (Test mit Mesa-Software-EGL), ist aber teuer; Ziel bleibt ein Blur als GLES-Shader ohne Auslesen.
- **KI-COMP-005** · Leistung Glas: Mit GLES (echte Hardware, DRM) läuft das Glas seit 2026-12-23 auf der GPU (D-038, gpu_glass.rs): Szene als Textur ohne Auslesen, Dual-Kawase-Blur, Lichtbrechung, Sättigung, Tönung und Körnung im Shader; Titelleiste, Bauch und Panel-Glanz bleiben CPU-Raster, aber ohne Hintergrund und nur bei Größen-/Titelwechsel neu. Szene, Blur und Scheibe werden nur neu berechnet, wenn sich darunter etwas ändert (Schlüssel aus Id, Commit-Zähler, Lage, Quelle, Deckkraft). Nachgewiesen mit llvmpipe: Tests `pane_keeps_orientation`, `pane_matches_cpu_glass` (mittlere Abweichung 11,9 von 255), `gles_gpu_glass_shows_window_behind` (GPU und CPU, Ruhe ohne Neuzeichnen), Bildschirmfoto docs/screenshots/2026-12-23-glas-cpu-links-gpu-rechts.png (Abweichung im Mittel 1,0). Offen: auf echter GPU nicht gemessen; der Blur ist etwas weniger weich als der CPU-Blur an harten Kanten; Pixman (headless) bleibt beim CPU-Glas; `NOCTA_GLASS=cpu` erzwingt den CPU-Weg.
- **KI-COMP-004** · winit-Backend nur kompiliert, nicht interaktiv getestet.
- **KI-COMP-008** · Sperrbildschirm (ext-session-lock-v1, getestet headless): Die Bestätigung `locked` geht raus, sobald jeder Ausgang ein gesperrtes Bild *gezeichnet* hat; im DRM-Pfad ist das „in die Warteschlange gestellt“, nicht „per VBlank angezeigt“ (≤ 1 Bild Versatz). Der eigene Mauszeiger wird auch gesperrt gezeichnet. Kommen Ausgänge während der Sperre hinzu, zeigen sie bis zur Lock-Surface Schwarz.

## DRM-Backend
- **KI-DRM-001** · Nur eine GPU; Bildschirme werden beim Start erkannt, Anstecken/Abziehen zur Laufzeit (Hotplug) wird noch nicht verarbeitet.
- **KI-COMP-011** · Mehrere Bildschirme: liegen nebeneinander (links → rechts, oben bündig), neue Fenster sowie Starter, Kontrollzentrum und Mitteilungen öffnen auf dem Bildschirm mit dem Mauszeiger, Maximieren gilt für den eigenen Bildschirm, Super+Umschalt+←/→ schiebt ein Fenster hinüber, jede Leiste hat eine eigene Systemleiste. Headless mit `--size 1280x800,1024x768` geprüft (Test `two_outputs_window_opens_under_pointer_and_moves_over`, Bildschirmfoto). Anordnung, Auflösung, Bildwiederholrate, Drehung und Hauptbildschirm sind seit 2026-12-23 einstellbar (KI-COMP-014). Offen: eine Skalierung für alle, Dock nur auf dem ersten Bildschirm, die Leiste zeigt überall den Titel des fokussierten Fensters, Hotplug (KI-DRM-001), unter DRM mit zwei echten Bildschirmen noch nicht getestet.
- **KI-COMP-012** · Zeiger finden: Schütteln vergrößert den Zeiger (bis `pointer.shake-scale`), kurzes Tippen auf Strg lässt an der Zeigerstelle einen Tropfen fallen (Linse mit echter Brechung des Bildschirms), dessen Wellen den Hintergrund verzerren (solange ein Tropfen läuft, wird die Szene je Bild einmal offscreen gelesen); beides abschaltbar (Einstellungen → Aussehen → Mauszeiger, `~/.config/nocta/pointer`, IPC `pointer_fx`, `nocta-ctl set shake_to_find|ctrl_ripple on|off`). Nachgewiesen headless: Unit-Tests (Schüttel-Erkennung, Strg-Tippen vs. Kombination, Wellenbild), Ende-zu-Ende-Test `pointer_fx_ctrl_tap_drops_ripple_and_settings_persist`, Schalter per Klick in den Einstellungen geprüft, GIF-Aufnahme. Offen: unter DRM/auf Hardware noch nicht gesehen; Schwellen für Schütteln (4 Richtungswechsel, 700 px in 0,7 s) nicht an echten Mäusen abgestimmt; der Pfeil ist noch der alte, unsymmetrische (eigener symmetrischer Zeiger, austauschbare Zeiger-Themes und Hand für Links folgen, KI-DRM-003). Headless zeichnet den Zeiger nur mit `NOCTA_HEADLESS_CURSOR=1`.
- **KI-COMP-014** · Bildschirmeinstellungen (D-035, outputs.rs, Einstellungen → Anzeige): Anordnung per Ziehen (rastet an Kanten ein, keine Überlappung oder Lücke), Auflösung und Bildwiederholrate aus der Modusliste des Anschlusses, Drehung 0/90/180/270°, Hauptbildschirm; Änderungen laufen als Probe und gehen nach 15 s ohne „Beibehalten“ vom Compositor aus zurück; „Bildschirme identifizieren“ zeigt die Nummer auf jedem Bildschirm, bis man es ausschaltet, die Seite wechselt oder die Einstellungen schließt. Nachgewiesen headless mit zwei Bildschirmen: Test `outputs_arrange_rotate_change_mode_and_revert_unconfirmed`, Klickdurchlauf in den Einstellungen (Ziehen, Hochformat, Übernehmen, Countdown, Beibehalten speichert, Identifizieren endet beim Seitenwechsel). Offen: Moduswechsel unter DRM (`DrmCompositor::use_mode`) und Drehung auf echter Hardware noch nicht gesehen; Duplizieren und Abschalten nur über Super+P (KI-COMP-023), nicht für einzelne Bildschirme frei wählbar; Bildschirme werden nach Anschlussname (z. B. HDMI-A-1) wiedererkannt, nicht nach EDID-Seriennummer; Dock nur auf dem ersten angelegten Bildschirm (nicht dem Hauptbildschirm); headless bietet zum Testen feste Modi (Startgröße bei 60/120 Hz und kleinere Standardgrößen).
- **KI-COMP-015** · Nachtlicht und VRR (night.rs, Einstellungen → Anzeige): Nachtlicht setzt die Gamma-Rampe der Grafikkarte (1900–6500 K, weiche Überblendung, Zeitplan von–bis auch über Mitternacht, gespeichert in `~/.config/nocta/display`), VRR je Bildschirm über `DrmCompositor::use_vrr` als Teil der Bildschirm-Probe. Nachgewiesen: Unit-Tests (Farbtemperatur, Rampe, Zeitplan), Test `night_light_settings_persist_and_report_support`, Oberfläche headless. Offen: Gamma und VRR auf echter Hardware noch nicht gesehen; ohne Gamma-Tabelle (headless, manche VMs) ist der Schalter gesperrt und erklärt warum; kein automatischer Zeitplan nach Sonnenuntergang (bräuchte den Standort); VRR wird nicht nur für Vollbild-Spiele, sondern dauerhaft eingeschaltet.
- **KI-SHOT-001** · Aufnahme als GIF oder WebP (D-210, D-202): der Mauszeiger ist nicht im Bild. Flächen über 1920×1080 werden verkleinert, sehr bunte GIFs verlieren Farben (255 je Bild). Kommt das Gerät nicht nach, werden es weniger Bilder, die Dauer stimmt trotzdem. Nachgewiesen nur headless ohne Grafikkarte; Tempo auf echter GPU und Einfügen in fremde Programme sind offen.
- **KI-COMP-016** · Fenster einrasten (snap.rs): Ziehen an den linken/rechten Rand → Hälfte, oberes/unteres Viertel der Kante → Viertel, ganz nach oben → maximieren; nahe am oberen Rand schwebt eine Layout-Auswahl herein (Hälften, 2/3+1/3, Drittel, Viertel, Hälfte+Viertel, Vollbild), das Feld unter dem Zeiger bestimmt die Fläche; Vorschau gleitet federnd hinter dem Fenster; Herausziehen gibt die alte Größe zurück; Super+←/→/↑/↓. Abstand `spacing.sm` zu Rand und Nachbarn. Nachgewiesen headless: Unit-Tests (Zonen, Treffer in der Auswahl), Test `window_snaps_to_edges_layout_chooser_and_super_arrows`, Bildschirmfotos. Offen: kein gemeinsames Verkleinern benachbarter eingerasteter Fenster, kein Vorschlag „anderes Fenster für die freie Hälfte wählen“, Ränder zwischen zwei Bildschirmen rasten bewusst nicht ein, das Dock überdeckt den unteren Rand wie beim Maximieren.
- **KI-COMP-017** · Fenster anheften (Pin, erster Knopf der Titelleiste): angeheftete Fenster bleiben über allen anderen, auch wenn ein anderes den Fokus hat; das Symbol steht dann aufrecht in Akzentfarbe. IPC `windows` meldet `pinned`. Nachgewiesen headless per Klick (Einstellungen angeheftet bleiben über dem fokussierten Dateimanager). Offen: kein Tastenkürzel, Zustand wird nicht über einen Neustart der App gespeichert, Popups fremder Fenster können ein angeheftetes Fenster verdecken.
- **KI-DRM-002** · Bisher nur in QEMU (virtio-gpu, Mesa-Software-Rendering) nachgewiesen, nicht auf echter Hardware.
- **KI-DRM-003** · Kein Hardware-Cursor-Plane (Zeiger wird mit der Szene gezeichnet). Eine Bewegung fordert deshalb selbst ein Bild an (D-100); steht die Hauptschleife, steht auch der Zeiger. Auf echter NVIDIA-Hardware ist D-100 noch nicht nachgemessen.
- **KI-COMP-013** · Zeiger: eigene Vektorformen (symmetrischer Pfeil, Hand, Text, Größenpfeile, Verschieben, Verbot, Warten mit drehendem Bogen, Fadenkreuz), scharf bei jeder Skalierung; Cursor-Formen der Apps über wp_cursor_shape_v1, eigene Cursor-Bilder der Apps (wl_pointer.set_cursor) werden gezeichnet, an Fensterkanten zeigt der Compositor Größenpfeile. Für Apps mit eigenen Bildern erzeugt die Sitzung dieselben Formen als XCursor-Theme `nocta-zeiger` (`nocta-compositor cursor-theme DIR`, 24–128 px). Anderes Theme wählbar (Einstellungen → Aussehen → Mauszeiger → Zeiger-Stil, XCursor-Ordner in ~/.local/share/icons, ~/.icons, /usr/share/icons). Nachgewiesen headless: Unit-Tests (Klickpunkte, Symmetrie, XCursor-Datei), Bildschirmfotos (Desktop, Qt-Fenster, Kante, Ecke, Adwaita). Offen: Apps mit eigenen Bildern übernehmen ein Theme-Wechsel erst nach neuer Anmeldung; Qt < 6.7 kennt wp_cursor_shape nicht und lädt Bilder; beim Schütteln wird statt eines App-Bilds der Nocta-Pfeil vergrößert; unter DRM noch nicht gesehen.
- **KI-DRM-004** · Ohne Änderung (keine Schäden) zeichnet der Compositor nicht; das ist gewollt, aber Animationen brauchen später einen eigenen Takt.
- **KI-COMP-006** · Zoom je Bildschirm: 50 bis 300 % (Einstellungen → Anzeige, gespeichert in `~/.config/nocta/display`, D-132, D-215, D-233). Unter 100 % zeichnen Programme doppelt so fein und werden genau halbiert. Leiste und Dock haben je Bildschirm eine eigene Größe (50 bis 150 %) und werden dafür passend gezeichnet. Grenzen:
  - Bei 125, 150, 175 und 250 % rastert der Compositor Fensterrahmen und Einblendungen mit dem nächsten ganzen Faktor und verkleinert sie; dasselbe gilt für die übrigen Shell-Flächen (Starter, Kontrollzentrum, Mitteilungen, Anmeldung, Sperrbildschirm) und für Programme ohne wp_fractional_scale_v1 (z. B. nocta-terminal, ältere Qt, X11). Text ist dort etwas weicher. Bei 100, 200 und 300 % ist alles scharf.
  - Unter 100 %: X11-Programme und das Kontrollzentrum zeichnen in 100 % und werden verkleinert, ihr Text ist weicher. Programme ohne wp_fractional_scale_v1 und Fensterrahmen haben bei 75 bis 90 % etwas ungleichmäßige feine Linien. Ein Spiel im Vollbild rechnet auf so einem Bildschirm mehr Bildpunkte, als er hat; auf dem Hauptbildschirm mit 100 % ändert sich nichts.
  - Eingerastete Fenster behalten beim Umstellen ihre Größe, statt sich neu einzupassen. Fenster, die nicht mehr passen, werden verkleinert (Test `scale_up_with_large_window_does_not_panic`).
  - Die echte Größe kommt aus der EDID. Meldet ein Bildschirm keine, zählen für die Maus die Pixel, und die Einstellungen zeichnen ihn danach.
  - Ein Fenster, das über zwei verschieden feine Bildschirme ragt, ist wie unter Windows auf dem einen größer als auf dem anderen.
  - Auf echter Hardware (DRM) ungesehen, ebenso der eingebaute Mauszeiger (wird nur dort gezeichnet).
- **KI-COMP-027** · Gemerkte Fenstergrößen (D-239): Steam und seine Spiele sind ausgenommen, sie richten sich selbst ein. Zeigt ein Programm vor dem Hauptfenster ein Ladebild mit veränderbarer Größe unter demselben Namen, bekommt das Ladebild den gemerkten Stand. X11-Programme merken sich Größe, Platz und maximiert, aber kein Einrasten. Windows-Programme (nocta-run) bekommen den Stand erst nach dem ersten Bild, mit ihnen noch ungetestet.
- **KI-COMP-007** · Das Glanzlicht folgt noch nicht dem Zeiger (Glasshaus: `--mx/--my`), es sitzt fest oben links. Hover-Anheben von Fenstern um eine Ebene fehlt ebenfalls (braucht Animationen, M2).

## KI-SHELL-001 · Dock ohne Namens-Tooltip
Hover zeigt nur die Glaskachel, nicht den App-Namen (der steht im Rechtsklick-Menü als Titel).
Das Kontextmenü (Im Dock behalten/entfernen, Neues Fenster, Beenden) ist eine eigene Layer-Fläche
`nocta-dock-menu`; der Compositor schließt `nocta-*-menu`-Flächen bei einem Klick daneben. Es ist
nicht per Tastatur bedienbar.

## KI-SHELL-008 · Dock und Leiste: Grenzen der neuen Einstellungen (D-104, 2026-12-24)
Headless mit zwei Bildschirmen geprüft (Umzug, Spiegeln, eigenes Dock, Ränder, Strecken, Größen,
Verstecken, neben/unter/über, Einstellungsseite), auf echter Hardware noch nicht gesehen. Grenzen:
- Oben gibt es kein Dock, dort sitzt die Leiste. Die Leiste versteckt sich auf allen Bildschirmen
  oder auf keinem.
- Eigene Docks hängen am Anschlussnamen (`DP-1`). Umgesteckt gilt ein anderer Eintrag.
- Zwischen zwei Bildschirmen (innere Kante) hält nichts den Zeiger auf: Ein verstecktes Dock klappt
  dort nur aus, wenn er kurz (120 ms) im 2-px-Streifen stehen bleibt.
- Kacheln lassen sich nur innerhalb eines Docks ziehen, nicht von einem Bildschirm zum anderen (D-119).
  Mit dem Finger ist das Ziehen ungetestet. Die Tafel „Dock bearbeiten“ hat keine Suche und kein Rückgängig.
- Wetter braucht einen Ort (Einstellungen → Widgets), Medien einen MPRIS-Spieler.

## KI-SHELL-002 · Shell-Flächen pollen den Compositor
Leiste und Dock fragen alle 0,4–0,5 s `windows` per IPC ab. Funktioniert und ist billig, besser
wäre ein Ereignis-Abo (IPC `subscribe`) oder ext-foreign-toplevel-list.

## KI-SHELL-003 · Zwischenablage, Emoji und Sperrbildschirm ohne Tastenwiederholung
Gedrückt gehaltene Tasten (z. B. Rücktaste) wiederholen sich in diesen Flächen nicht (im Startmenü schon); dafür fehlt
die Wiederholungslogik von sctk (`get_keyboard_with_repeat`) in der Ereignisschleife.

## KI-SHELL-009 · Startmenü: Grenzen (D-131, 2026-12-24)
Keine Ordner und keine zuletzt benutzten Dateien. Verschieben per Ziehen nur innerhalb der angehefteten Apps. Auf
echter Hardware noch nicht gesehen.

## KI-SHELL-004 · Sperrbildschirm: kein Ausweichen bei fehlendem PAM-Dienst
Fehlt `/etc/pam.d/nocta-lock`, fällt PAM auf `other` zurück (unter Debian meist Verweigerung); der
Sperrbildschirm zeigt dann „Falsches Passwort“ bzw. „Anmeldedienst nicht verfügbar“ und bleibt
gesperrt. Die Datei liegt im Overlay (`system/overlay/etc/pam.d/nocta-lock`). Kein Wechsel zu einem
anderen Benutzer, keine Anzeige von Feststelltaste/Tastaturbelegung, kein Mehrschirm-Test (je
Ausgang eine Fläche, alle zeigen dieselbe Karte).

## KI-SHELL-005 · Anmeldeoberfläche: Grundfunktion
`nocta-greeter` merkt sich den zuletzt angemeldeten Benutzer nicht (immer der erste aus
/etc/passwd), bietet keine Sitzungsauswahl, keine Knöpfe für Neustart/Ausschalten und keine
Tastaturbelegungsanzeige. Verlangt PAM nach dem Passwort eine zweite geheime Eingabe (z. B.
abgelaufenes Passwort ändern), bricht er mit „Anmeldung nicht möglich“ ab statt sie abzufragen.


## KI-SHELL-007 · Firefox und GTK-Apps: Titelleiste, Thema, Schriften (D-039)
KDE-server-decoration ist im Compositor (Test `offers_xdg_and_kde_server_decorations`), die
Firefox-, GTK- und Fontconfig-Voreinstellungen liegen im Overlay; Fontconfig-Zuordnung mit
`fc-match` geprüft (sans-serif/Segoe UI/system-ui → Inter, monospace → JetBrains Mono, Arial →
Liberation Sans). Nicht geprüft: echter Firefox im Abbild (zwei Knöpfe weg? dunkel beim ersten
Start?). Wer in Firefox „Titelleiste“ wieder ausschaltet (Tabs in der Titelleiste), sieht dessen
eigene Knöpfe nur, wenn GTK sie trotz `gtk-decoration-layout=menu:` zeichnet. Bestehende Profile
behalten ihre Werte (Voreinstellungen gelten nur, wo nichts gesetzt ist).

## KI-SHELL-006 · Obere Leiste: Bausteine
Belegbar mit Aktives Fenster, Uhrzeit, Datum, Statussymbolen, WLAN, Lautstärke, Akku, CPU und RAM,
Medien und Ein/Aus in drei Bereichen (`~/.config/nocta/panel`, Rechtsklick-Menü, Einstellungen →
Leiste). Statussymbole: Nocta ist StatusNotifierWatcher; Klick → `Activate`, Rechtsklick → DBusMenu
der App in Noctas Menü (Untermenüs eingerückt, keine Häkchen/Optionsfelder, keine Symbole im Menü),
ohne Menü → `ContextMenu`. Neue Symbole erscheinen mit bis zu 2 s Verzögerung (kein Signal-Abo).
Alte XEmbed-Trays (X11) gibt es nicht. Offen: alle Bildschirme teilen eine Belegung;
WLAN, Lautstärke und Akku hängen an `nmcli`, `wpctl` und `/sys/class/power_supply` (ohne sie bleibt
der Baustein unsichtbar) und sind im Container nur als Render-Test geprüft, nicht auf Hardware;
Medien braucht einen MPRIS-Player auf dem Sitzungsbus. Werte kommen alle 2 s (Polling).
## KI-APPS-001 · Einstellungen: erster Umfang
WLAN kann nur ein- und ausgeschaltet werden (keine Netzliste, kein Verbinden mit Passwort). Keine
Seiten für Bildschirmauflösung, Tastatur, Benutzer, Hintergrund. Technische Systemwerte
(Energie, Hostname, Zeitzone, NTP, Swappiness, Journal, automatische Sicherheitsupdates, SSH, zram)
kommen aus nocta-sysconf. In der VM nachgewiesen (Lauf zu c5460df): SSH an (Schlüssel erzeugt,
Port 22 offen) und aus, automatische Updates (APT sieht den Wert); zram-Größe 50 % → 25 %
wirksam (Lauf zu 9459a2b, `sysconf3=ok`; der Fehlschlag davor lag an der Messung im Test). Im Lauf zu 289125b blieb die alte Größe trotz richtiger Einstellung: `systemctl restart zramswap` startete, bevor das alte Gerät zurückgesetzt war; nocta-sysconf hält den Dienst jetzt an, setzt zram-Geräte zurück und startet dann (Nachweis im nächsten Image-Lauf ausstehend). SSH ist bei eingeschalteter Firewall nicht erreichbar (keine Ausnahme für
Port 22); die Gruppe „Updates“ hat noch keine eigene Seite und erscheint unter „Leistung“. Jede Änderung
fragt über pkexec nach dem Administrator-Passwort (Administratoren in aktiver Sitzung nicht, D-020);
die Abfrage zeigt `nocta-polkit-agent` (D-022), der mit der Sitzung startet (D-022). Zustand wird alle
2 s (15 s, solange ein anderes Fenster vorn ist) über `nocta-ctl state settings` gelesen (Polling, vgl. KI-SHELL-002). Steuerelemente haben noch keine
eigenen `Accessible.name`-Texte (Bildschirmleser lesen nur die Qt-Standardrollen).

## KI-APPS-002 · Dateien: erster Umfang
Nur Rasteransicht (keine Liste/Spalten), keine Vorschaubilder, keine Auswahl per Rahmen, keine
Fortschrittsanzeige bei großen Kopien (Kopieren läuft im UI-Thread und blockiert das Fenster),
kein Papierkorb-Leeren/Wiederherstellen in der App, keine Netzwerkorte, keine Tabs.

## KI-DND-001 · Ziehen und Ablegen: Grenzen (D-138)
Auf echter Hardware und mit den echten Apps Claude und Discord nicht geprüft (nur Chromium, GTK 3 und Qt). Mit dem
Finger lassen sich im Dateimanager keine Dateien ziehen (Wischen blättert). Zwischen zwei Dateifenstern gilt
Strg/Umschalt nicht, weil Qt im Zielfenster die Tasten nicht sieht. Aus dem Browser gezogene Bilder ohne Datei nimmt
der Dateimanager nicht an. Ältere Flatpak-Apps ohne Dateiportal sehen nur Dateien aus ihren freigegebenen Ordnern.
Windows-Programme nehmen noch nichts an (KI-PE-023). X11-Fenster, die Ablegen nur in Unterfenstern melden
(sehr alte Toolkits), werden nicht erkannt.

## KI-FILES-005 · Mehrere Dateien auswählen: Grenzen (D-168)
Auf echter Hardware nicht geprüft. Mit dem Finger gibt es keinen Rahmen (Wischen blättert).

## KI-FILES-009 · Dateien auf dem Desktop: erster Umfang (D-169)
Die Symbole liegen nur auf dem Hauptbildschirm; auf den anderen lassen sich Dateien ablegen. Ein Rahmen, der dort
beginnt, endet am Rand dieses Bildschirms und wählt nichts aus. Keine Vorschaubilder und keine Sortierung per Menü. Die Art einer Datei folgt der
Endung, nicht dem Inhalt. In den Papierkorb geht nur, was auf dem Laufwerk des persönlichen Ordners liegt. Beim
Kopieren großer Dateien fehlt eine Fortschrittsanzeige. Starter (`.desktop`) ohne Ausführrecht starten nicht.

## KI-FILES-011 · Eigenschaften: erster Umfang (D-195)
Auf echter Hardware nicht geprüft. Nur ansehen: Rechte, Besitzer und Standard-App lassen sich dort nicht ändern. Mit dem
Finger klappt ein Name nur durch Antippen aus. Vom Desktop aus geht für die Karte ein Fenster von Dateien auf.

## KI-FILES-012 · Sortieren und Filtern: Grenzen (D-201)
Auf echter Hardware nicht geprüft. „Neu im Ordner“ steigt auch durch Umbenennen und geänderte Rechte; nach dem Zurückspielen
einer Sicherung sind alle Dateien gleich neu. Umbenannte Ordner vergessen ihre Sortierung. Gefiltert wird nur der offene
Ordner, nicht seine Unterordner. Der Desktop behält seine festen Plätze.

## KI-FILES-013 · ZIP, Vorschaubilder, Liste, „Geöffnet“: Grenzen (D-225)
Auf echter Hardware nicht geprüft. Archive mit Passwort öffnet nur das Archivprogramm (Doppelklick), gepackt wird nur als ZIP
ohne Passwort. „Geöffnet“ kennt nur, was seit diesem Stand über Dateien, die Dateiauswahl oder GTK-Programme aufging; umbenannte Dateien
fangen neu an. Vorschaubilder laufen ohne eigene Sandbox mit den Rechten des Nutzers, und PDFs haben keine.

## KI-FILES-014 · Tabs in Dateien: Grenzen (D-226)
Auf echter Hardware nicht geprüft. Beim Schließen des Fensters sind die Tabs weg. Ein Tab lässt sich nicht in ein eigenes
Fenster ziehen. Die Dateiauswahl anderer Apps hat keine Tabs.

## KI-FILES-007 · Angeheftete Ordner: Grenzen (D-164)
Auf echter Hardware nicht geprüft. Außerhalb von Dateien umbenannte oder verschobene Ordner verschwinden aus der
Seitenleiste. Mit dem Finger geht Anheften und Lösen nur übers Menü (lange drücken), Umsortieren nur mit der Maus.
Feste Orte lassen sich weder ausblenden noch umsortieren.

## KI-APPS-003 · Aufgabenverwaltung: erster Umfang
Prozesse werden nicht nach Apps gruppiert und haben keine App-Icons; keine Datenträger-, Netz- oder
GPU-Last; keine Prozessdetails (Befehlszeile, offene Dateien), kein Ändern der Priorität. Prozesse
anderer Benutzer kann sie nicht beenden (keine Rechteerhöhung über polkit).

## KI-COMP-010 · Fenster-Animationen: Lücken
Schließen über Nocta (Schließen-Knopf, Super+Q) blendet das exakte letzte Bild aus. Beendet sich
eine App selbst (Strg+Q in der App, Programmende), blendet ein vorgehaltenes Bild aus, das
höchstens 1 s alt ist (je sichtbarem Fenster wird dafür einmal pro Sekunde ein Standbild
aufgenommen, nur wenn ohnehin gezeichnet wird). Hat sich der Inhalt in dieser Sekunde geändert,
zeigt das Ausblenden kurz den älteren Stand. Der Genie-Effekt braucht einen Renderer mit Offscreen-Ziel (GLES, Pixman); sonst fällt
er auf einfaches Schrumpfen zurück. Bei mehreren Ausgängen entsteht das Standbild nur auf dem
ersten, der das Fenster zeichnet.

## KI-TERM-001 · nocta-terminal: Umfang und Lücken
Kann: Shell/Programm im PTY, Farben (16/256/24 Bit, Palette aus den Tokens), fett/unterstrichen/
durchgestrichen/invers, Breitzeichen, Schreibmarke (Strich, Block, Unterstrich, hohl ohne Fokus),
Größenänderung, Verlauf (10 000 Zeilen, Mausrad, Umschalt+Bild↑/↓), Mausrad im Vollbildmodus
als Pfeiltasten, Tastenwiederholung, Fenstertitel vom Programm, Textauswahl mit der Maus
(Ziehen, Doppelklick Wort, Dreifachklick Zeile), Kopieren und Einfügen über wl_data_device (Strg+C
nur mit Auswahl, sonst geht die Taste ans Programm; Strg+V; beide auch mit Umschalt),
Auswahl-Puffer (Primary Selection) mit mittlerer Maustaste bzw. Umschalt+Einfg, Bracketed Paste,
Maus-Weitergabe an Programme (Modi 1000/1002/1003, SGR 1006 und alte X10-Kodierung, Mausrad als
Taste 64/65; Umschalt hält die eigene Auswahl), Schriftgröße mit Strg+Plus/Minus/0, ganzzahlige
HiDPI-Skalierung (Puffer in voller Auflösung, geprüft mit NOCTA_SCALE=2 im Headless-Compositor),
Tabs (Strg+Umschalt+T/W, Strg+Bild↑/↓; endet das Programm eines Tabs, schließt der Tab) mit
ausklappbarer Anzeige: Griff „Tabs“ oben rechts, darin Klick wählt, × oder Mittelklick schließt,
Plus öffnet, Zahnrad führt zu Einstellungen → Terminal. Neue Fenster öffnen ausgeklappt oder
eingeklappt, wie dort eingestellt. Tasten, Schriftgröße und Leiste stehen in ~/.config/nocta/terminal;
offene Fenster übernehmen neue Tasten, sobald sie wieder den Fokus bekommen (D-197).
Alias-Verwaltung nur für fish und bash; Aliase, die ein offener Tab schon geladen hat, ändern sich dort nicht.
Fehlt noch: gebrochene Skalierung (der Compositor bietet wp_fractional_scale inzwischen an, das Terminal nutzt es noch nicht und rundet auf),
Maus-Kodierung 1005/1015, Auswahl mitziehen beim Rand-Ziehen (kein Auto-Bildlauf), Tabs
verschieben, neuer Tab startet im Persönlichen Ordner statt im Ordner des aktuellen Tabs,
kursiv (wird normal gezeichnet), Links anklicken, Kontextmenü. foot bleibt als Rückfall in der
Paketliste (D-140).

## KI-UPD-001 · Nocta-Paketquelle: eingerichtet, erstes Update noch nicht vorgeführt (2026-12-24)
Öffentlicher Schlüssel „Nocta-Paketquelle“ (Fingerabdruck 05371E22B5AC852DABD6C84328499952EE3418F7)
liegt unter /usr/share/keyrings/nocta-archive-keyring.gpg, die Quelle unter
/etc/apt/sources.list.d/nocta.sources (Signed-By). Die CI prüft bei jedem Push, dass das Secret
NOCTA_APT_SIGNING_KEY existiert, sich importieren lässt und zum öffentlichen Schlüssel passt,
und veröffentlicht nach grünen Image-Tests auf main. Noch nicht vorgeführt: ein echtes Upgrade
von nocta-desktop auf einem installierten System (der Boot-Test meldet `aptnocta=ok`, sobald
apt die Quelle sieht). Vorher installierte Systeme brauchen Schlüssel und Quelle einmal von Hand.

## KI-HW-002 · NVIDIA-Treiber auf echter Karte ungeprüft (2026-12-23)
nvidia-open kommt aus NVIDIAs Paketquelle ins Abbild, die CI prüft nur, dass die Module für den
Abbild-Kernel gebaut sind (D-037). Nicht geprüft, weil keine Karte da ist: Laden auf RTX 50,
Rendern über NVIDIA-GBM/EGL, Modeset und Bildwiederholrate, Hardware-Zeiger, Standby/Aufwachen.
Seit 2026-12-23 bietet der Compositor im DRM-Betrieb linux-dmabuf v4 (mit Feedback; vorher
renderten GL-Apps wie Firefox mangels GPU-Puffer in Software) und linux-drm-syncobj-v1 an
(nur wenn der Treiber syncobj_eventfd kann); App-Puffer werden erst nach ihrer Fence bzw. dem
Acquire-Punkt übernommen. Nur gebaut und im QEMU-Test protokolliert, mit echten GPU-Apps
ungeprüft. Fällt der Treiber aus: Starteintrag „sicherer
Grafikmodus“. Windows erscheint im Nocta-Startmenü nur, wenn seine EFI-Partition auf derselben
Platte liegt; sonst über das Bootmenü des Mainboards.

## KI-X11-001 · Xwayland: erster Umfang (2026-12-23)
Geprüft im Test `x11_window_focus_fullscreen_and_clipboard` (headless, echtes Xwayland mit xterm,
xclip, wl-clipboard): Fenster erscheinen, bekommen Fokus, Vollbild deckt die Ausgabe,
Zwischenablage in beide Richtungen. Maximieren/Wiederherstellen per `_NET_WM_STATE` von Hand
geprüft. Offen: Größe ändern per Maus über `_NET_WM_MOVERESIZE` (Anfrage wird ignoriert; Verschieben
auf Anfrage des Programms ist eingebaut, aber ungetestet), X11-Fenster haben keine Nocta-Titelleiste und kein Glas, bei Skalierung >1 werden X11-Fenster
hochgerechnet und sind daher unscharf, Ziehen und
Ablegen zwischen X11 und Wayland fehlt, Zwischenablage bietet X-Programmen nur `UTF8_STRING`
(nicht das alte `STRING`). Mit Steam, echten Spielen und auf echter Hardware ungeprüft.

## KI-COMP-011 · Spiele-Zeiger: Festhalten und Einsperren (2026-12-23)
pointer-constraints-v1 und relative-pointer-v1 sind da und mit einem echten Wayland-Client
getestet (`tests/pointer_lock.rs`: festgehaltener Zeiger bleibt stehen, das Spiel bekommt jede
rohe Bewegung; eingesperrter Zeiger verlässt das Fenster nicht). Xwayland nutzt dieselben
Protokolle für X11-Spiele, das ist aber nur über den Protokollweg abgedeckt, nicht mit einem echten
X11-Spiel geprüft. Nur das Fenster mit dem
Tastaturfokus hält den Zeiger (2026-12-28), Alt+Tab, Startmenü und Fokuswechsel geben ihn frei. Offen: Einsperr-Regionen werden
nur an der Zielposition geprüft (kein Gleiten entlang des Rands wie bei KWin), in der VM mit
Tablet-Zeiger (absolute Position) gibt es keine relative Bewegung.

## KI-STEAM-001 · Steam: Installationsweg da, Lauf nur in der VM geprüft (2026-12-23)
„Steam installieren“ ruft `nocta-steam-install` (apt, Lizenz bestätigt der Benutzer). Die
32-Bit-Treiber kommen mit dem Abbild. Ob Steam startet, prüft nur der optionale CI-Lauf mit
`steam=true` in QEMU (virtio-gpu, Software-Rendering, 2 GB RAM) bis zum Anmeldefenster. Auf der
RTX 5070 Ti ungeprüft. Spiele selbst sind nirgends geprüft.

## KI-IDLE-001 · Leerlauf: erster Umfang (2026-12-23)
Bildschirm aus, Sperre nach Leerlauf, idle-inhibit, xdg-activation und keyboard-shortcuts-inhibit
sind in `tests/everyday.rs` mit echtem Wayland-Client geprüft (die Tests schlagen ohne die
jeweilige Funktion fehl); DPMS-aus und wieder an auf virtio-gpu prüft der VM-Test (`idle=ok`).
Bereitschaft nach Leerlauf gibt es seit D-235. Offen: X11-Spiele
halten den Bildschirm nicht an (Xwayland kennt idle-inhibit nicht; nur Wayland-Apps und Apps mit
Portal), presentation-time fehlt noch. Auf echten Monitoren ungeprüft.

## KI-CAST-001 · Bildschirmfreigabe: Grenzen (2026-12-24)
Bildschirme und einzelne Fenster teilen geht über `nocta-portal` (D-134), geprüft mit
`tests/system/test_screencast.sh` (Portal, PipeWire, Pixelvergleich) und von Hand mit Chromium.
Offen: mit dem echten Discord, auf der echten NVIDIA-Karte und mit den Paketen aus Debian 13 nicht
geprüft (Test und CI laufen mit Ubuntu 24.04). Kein dmabuf: Jedes Bild geht über die CPU, bei
hoher Auflösung und 60 fps spürbare Last. Der Ton der geteilten App wird nicht mitgegeben (das
Portal kennt keinen Ton). Jede Wayland-App darf weiterhin über die Aufnahme-Protokolle ohne
Rückfrage aufnehmen; nur über das Portal wird gefragt.

## KI-FLAT-001 · Flathub: erster Umfang (2026-12-23)
`nocta-flatpak` ist mit einem Ersatz-flatpak getestet (`crates/nocta-flatpak/tests`), die Store-Seite
im Headless-Compositor mit denselben Testdaten durchgeklickt (Suche, Details; Bildschirmfoto
docs/screenshots/2026-12-23-store-flathub-testdaten.png, Daten sind Testdaten). Gegen das echte
Flathub ungetestet, weil die Entwicklungsumgebung Flathub nicht erreicht; der VM-Test protokolliert,
ob Flathub erreichbar ist. Offen: keine App-Symbole (Anfangsbuchstabe statt Icon), Entfernen von
Flatpak-Apps nur per `flatpak uninstall`, Updates nur über den täglichen Timer (nicht auf der
Seite „Updates“), Fortschritt beim Installieren ist eine Schätzung (flatpak meldet ohne Terminal
keine Prozente).

## KI-FILES-006 · „Öffnen mit“ und „Ausführen“: erster Umfang (2026-12-26)
Installierte Windows-Programme bekommen die Datei als `Z:\…` angehängt; ob ein Programm das annimmt, hängt von ihm ab.
„Immer“ gilt je Dateiart, nicht je Endung, und fehlt bei Dateien, deren Art niemand erkennt. Ob eine .bat das Java
von Linux findet, ist ungeprüft (sonst die .sh oder .jar nehmen).

## KI-FILES-004 · Laufwerke: erster Umfang (2026-12-23)
Erkennung aus lsblk mit Testdaten wie auf dem PC des Auftraggebers geprüft (`fs-test`
`drivesFromLsblk`), Einhängen/Lesen/Aushängen eines USB-Sticks per udisks im VM-Test (`usb=ok`).
Das Anklicken in nocta-files selbst ist nicht automatisiert geprüft. Offen: kein automatisches
Öffnen beim Einstecken, keine Benachrichtigung, Laufwerksliste wird alle 3 s neu gelesen statt
auf udisks-Signale zu hören, verschlüsselte Laufwerke (LUKS, BitLocker) werden nicht angezeigt.

## KI-COMP-012 · Bildschirm-Hotplug: erster Umfang (2026-12-23)
Fensterumzug beim Abstecken und Anordnung beim Anstecken sind headless getestet
(`unplugging_output_moves_windows_to_primary`). Der udev-Weg im DRM-Betrieb ist gebaut, aber in
QEMU nicht prüfbar (virtio-gpu steckt keine Bildschirme ab) und auf echter Hardware ungeprüft.
Offen: Fenster kehren beim Wiederanstecken nicht auf ihren Bildschirm zurück, X11-Vollbildfenster
werden nur verschoben, nicht neu auf Vollbild gesetzt, das Dock folgt
neuen und entfernten Bildschirmen selbst (D-104).

## KI-AUDIO-001 · Ton: erster Umfang (2026-12-23)
Backend und Medientasten sind gegen echtes PipeWire (Null-Senken, App-Strom) geprüft, die
Einblendung headless, die Seite Einstellungen → Ton headless mit echtem PipeWire durchgeklickt
(App auf 49 %, Raste rastet bei 100 % ein, Stumm). Das Kontrollzentrum zeigt Gesamt- und bis zu vier App-Regler bis 150 % (headless mit echtem
PipeWire geklickt). Noch offen: keine App-Symbole (Einstellungen
zeigen nur den Namen), Helligkeitstasten nur für eingebaute Bildschirme (Backlight; externe Monitore
über DDC/CI fehlen; das Setzen über logind, D-147, ist nur gegen ein nachgestelltes logind getestet,
nicht auf dem Framework), echte Tastaturen auf echter Hardware ungeprüft.

## KI-AUDIO-002 · Systemklänge: erster Umfang (2026-12-24)
Mit echtem PipeWire (Null-Senke) aufgenommen und gemessen, Seite Einstellungen → Systemklänge
headless durchgeklickt, Herunterfahren/Ruhemodus gegen ein nachgestelltes logind getestet. Noch nicht
in der VM oder auf echter Hardware geprüft: Anstecken von USB-Geräten und Netzteil, Akkuwarnung,
Aufwachen, Herunterfahren mit echtem logind. Windows-Programme (`MessageBeep`) bleiben stumm. Der
Klang beim Schließen folgt nicht der Länge der Schließanimation. Fenster ohne vorgehaltenes Standbild
(schließen sich sofort nach dem Öffnen) schließen still.

## KI-COMP-013 · Breitbild: erster Umfang (2026-12-23)
16:9-Vollbild auf 3440×1440 ist headless getestet (mittig, schwarze Ränder,
`widescreen_fullscreen_16_9_is_centered_with_black_bars`). Die Wahl der höchsten Bildrate beim
Start (`drm::best_mode`) ist gebaut, aber nur mit der QEMU-GPU gelaufen, nicht mit einem echten
Breitbildmonitor. Xwayland-Spiele im Vollbild, die eine kleinere Größe setzen, sitzen seit
2026-12-24 ebenfalls mittig mit schwarzen Rändern (Test im X11-Test mit xdotool, von Hand mit
xterm auf 3440×1440). Spiele, die die Auflösung über XRandR umschalten, nutzt Xwaylands eigene
Emulation (Skalierung über wp_viewporter); wie das auf Nocta aussieht, ist ungetestet. Fehlt: Vollbild-Skalierung mit
Seitenverhältnis (z. B. 1080p-Spiel auf 1440p hochskaliert statt Rand).

## KI-APPS-001 · Standardprogramme: fremde Optik, keine Einstellungsseite (2026-12-23)
qimgv, mpv, FeatherPad, LXQt Archiver und galculator folgen nicht dem Nocta-Design. Seit
2026-12-24 gibt es Einstellungen → Apps (D-081) für Browser, E-Mail, Videos, Musik, Bilder, PDF,
Text, Archive und Dateimanager. Ob Firefox die Wahl eines anderen Browsers übernimmt oder selbst
fragt, ist ungeprüft.

## KI-NET-001 · WLAN-Auswahl: erster Umfang (2026-12-23)
Liste, Passwortfeld, Fehlermeldung und Verbinden sind headless mit einem Ersatz-nmcli
durchgeklickt (falsches Passwort → Meldung, richtiges → verbunden). Seit
2026-12-25 prüft der Boot-Test Suchen und WPA2 mit echtem NetworkManager und simuliertem Funk (D-146);
auf echter Hardware noch unbestätigt. Abbilder bis Pre-Alpha 0.60 haben kein `wpasupplicant` und finden
kein WLAN: einmalig per Kabel oder USB-Tethering aktualisieren. 
Seit D-148 auch versteckte Netze, WPA-Enterprise mit Benutzername und Passwort und Anmeldeseiten. Der Boot-Test
verbindet sich mit einem versteckten Netz. WPA-Enterprise ist nur gegen ein nachgestelltes NetworkManager
geprüft (das echte nimmt die Profile an), noch an keinem echten Schulnetz. Fehlt: Anmeldung mit eigenem Zertifikat
(EAP-TLS), Hotspot, VPN, Netzliste im Kontrollzentrum.

## KI-NET-002 · WLAN am Framework 12 verbindet sich unzuverlässig (2026-12-26)
Gemeldet vom Nutzer. Die ständige Suche durch die Leiste ist behoben (D-182), ob sie die einzige Ursache war, zeigt erst das Gerät.
Der Fehlerbericht (Einstellungen → System) enthält dafür den Abschnitt „WLAN“.

## KI-NET-003 · GitHub im WLAN zeitweise nicht auffindbar (2027-01-01)
Gemeldet vom Nutzer. Am Gerät belegt: Die IPv4-Adresse geht mitten in der Verbindung verloren, und der Repeater antwortet erst nach
Neuverbinden wieder. Nocta verbindet dann selbst neu (D-256), die Lücke dauert rund 20 s. Ob das am Gerät reicht, ist offen;
auch, ob wirklich der Wechsel der Funkstelle der Auslöser ist.

## KI-BT-001 · Bluetooth: erster Umfang (2026-12-25)
Suchen, Koppeln, Verbinden und Entfernen sind gegen ein nachgestelltes BlueZ geprüft, mit echtem Funk und echten
Geräten noch nicht. Fehlt: Koppeln, das vom anderen Gerät ausgeht, Dateien senden, mehrere Adapter (es gilt der erste).

## KI-PRINT-001 · Drucken: erster Umfang (2026-12-23)
Nur geprüft, dass der Druckdienst in der VM läuft und die Verwaltung startet; mit einem echten
Drucker ungeprüft. Die Verwaltung (system-config-printer) sieht nicht nach Nocta aus. Scannen
(sane-airscan) fehlt noch.

## KI-SHELL-005 · Zwischenablage-Verlauf und Emoji: erster Umfang (2026-12-24)
Headless mit echtem cliphist/wl-clipboard geprüft (drei Texte kopiert, zweiten gewählt, liegt
danach in der Zwischenablage; Emoji „he“ → 😍 kopiert). Einfügen passiert nicht automatisch
(Strg+V nötig). Emoji sind einfarbig (Symbola), neuere Emoji (z. B. 🥰, 🥲) fehlen mangels
Schrift. Seit D-136 zeigt der Verlauf Bilder; GIF, BMP, TIFF und SVG bleiben ohne Vorschau. Er liegt
unverschlüsselt in ~/.cache/nocta/clipboard, auch kopierte Passwörter, sofern der Passwortmanager sie
nicht als vertraulich markiert. Der alte Verlauf in ~/.cache/cliphist bleibt nach der Übernahme liegen.
Ausgeschnittene Dateien kommen aus dem Verlauf als Kopie zurück.

## KI-DESIGN-001 · App-Icons in Qt-Apps: erster Umfang (2026-12-24)
- Einstellungen → Ton zeigt App-Icons über den Bildlieferanten `image://appicon/` (apps/settings/
  iconprovider.h, QIcon-Theme Nocta → hicolor → /usr/share/pixmaps), ohne Treffer eine
  Monogramm-Kachel. Headless mit nachgestellten Audiodaten geprüft; mit echtem PipeWire und im
  Image (qt6-svg-plugins) noch nicht. Andere Qt-Apps (Software, Aufgabenverwaltung) nutzen den
  Lieferanten noch nicht.

## KI-APPS-002 · Claude, ChatGPT, ArtCraft: noch nicht in der VM bestätigt (2026-12-24)
Die Karten in Software und der Aufruf von `nocta-app-install` sind headless durchgeklickt (Ersatz-
`foot`, Ersatz-`chatgpt` → Knopf wechselt zu „Öffnen“). Herunterladen und Starten selbst konnte
lokal nicht laufen (Netz der Entwicklungsumgebung sperrt die Herstellerseiten); das prüft der
Boot-Test mit `steam=true` (`claudeinst/claudewin`, `chatgptinst/chatgptwin`,
`artcraftinst/artcraftwin`). Bekannte Grenzen: Claudes Schnellzugriff per globalem Tastenkürzel
braucht unter Wayland das GlobalShortcuts-Portal, das Nocta noch nicht hat; Claude Cowork braucht
KVM und die Gruppe kvm. Der Programmname des ArtCraft-Pakets ist nicht dokumentiert und wird aus
dem Paket gelesen. Was der ArtCraft Launcher danach selbst installiert, ist ungetestet.

## KI-COMP-014 · Alt+Tab-Miniaturen: Grenzen (2026-12-24)
Headless geprüft (Farbfenster im Test, Klick übernimmt; mpv-Video läuft in der Miniatur weiter,
auch minimiert). Die Miniaturen haben noch eckige statt runder Ecken (radius.md), weil die
Live-Oberflächen nicht maskiert werden. Popups und Unteroberflächen außerhalb der Fenstergeometrie
können über den Rand der Vorschaufläche ragen. Auf echter GPU (GLES) und mit Xwayland-Fenstern
noch nicht angesehen.

## KI-COMP-015 · Bild-in-Bild beim Minimieren (erledigt 2026-12-27)
Die Funktion ist entfernt (D-198), schwebende Videos gibt es nur noch vom Browser: KI-BROWSER-003.

## KI-APPS-003 · Discord, Spotify, Obsidian, WhatsApp: erster Umfang (2026-12-24)
Karten in Software headless angesehen. Installation und Start prüft der Boot-Test mit
`steam=true` nur für Obsidian (Flathub) und WhatsApp (Web-App); Discord und Spotify laufen über
denselben Weg, sind aber nicht einzeln in der VM gestartet (Downloads je rund 1 GB). Die
Flathub-Pakete werden von der Community gepflegt und enthalten das offizielle Programm. WhatsApp
läuft als Fenster von Umbra ohne Leisten (D-223); Zurück/Neu laden gehen über Alt+←/F5. Mit echter WhatsApp-Anmeldung ungeprüft.

## KI-INPUT-001 · Logitech über Solaar: erster Umfang (2026-12-24)
Durchgeklickt mit nachgestelltem `solaar` (Ausgabeformat aus Solaars Quelltext): Geräte, Akku,
Schalter (F-Tasten) und Auswahl (DPI 3200) kommen bei `solaar config` an. Mit echter Hardware noch
nicht geprüft. Einstellungen ohne Wertliste (Bereiche, Tastenlisten) zeigt Nocta nicht; dafür und
für Tasten, Gesten und Regeln je App öffnet sich Solaar (GTK-Fenster). Solaars Regeln mit
App-Bedingung brauchen unter Wayland Zusatzwege, die mit Nocta ungetestet sind.

## KI-STORE-001 · Windows-Apps im App-Center: Grenzen (D-189)
Alle geprüften Programme liefen in der Testumgebung, auf dem echten PC noch nicht. Neue Versionen gibt es erst mit einem
Nocta-Update. Symbole kommen von den Webseiten der Hersteller; ohne Netz steht ein Buchstabe da. Einen Knopf „Aktualisieren“
gibt es für Windows-Apps nicht (KI-WG-001). VSCodium lässt nach dem Entfernen einen kleinen Zwischenspeicher von Node liegen.
Geprüft und nicht aufgenommen, weil etwas fehlt oder abbricht: Joplin 3.7.27 (über 160 Funktionen aus msvcp140), Inno Setup
6.7.3 (Fenster wächst beim Kompilieren), KeePassXC 2.8.0, Audacity 4.0.2, DB Browser for SQLite 3.13.1, WinDirStat 2.9.3,
MPC-HC 2.7.2, gVim, PeaZip 11.4.0, HeidiSQL 12.23.

## KI-APPS-004 · Autostart: erster Umfang (2026-12-24)
nocta-session startet aktive XDG-Autostart-Einträge (`nocta-ctl autostart run`). Geprüft mit
Ersatzverzeichnissen (an/aus, hinzufügen, entfernen, OnlyShowIn=KDE wird ausgelassen, Start
beider Einträge) und durchgeklickt in den Einstellungen. Im Image ungeprüft: welche Einträge
Debian-Pakete in /etc/xdg/autostart mitbringen (z. B. Solaar startet dann versteckt im
Hintergrund) und ob einer davon doppelt zu Nocta-eigenen Diensten läuft. Kein Start mit
Verzögerung, kein `X-GNOME-Autostart-Phase`.

## KI-COMP-016 · Qt-Apps maximiert: Rahmen bleibt alt, nur mit Qt 6.4 (2026-12-24)
Mit Qt 6.4 (Entwicklungscontainer) und dem threaded Renderloop zeichnen Nocta-Einstellungen nach
Super+↑ den großen Inhalt, schicken aber kein neues `set_window_geometry`; der Compositor hält
das Fenster deshalb für 880×580. Mit Qt 6.8.2 (wie im Image, Debian 13), getestet über PySide6
mit derselben Main.qml, kommt die neue Größe sofort (1384 breit). Für Nocta also nur ein
Problem des Entwicklungscontainers; headless-Tests mit Qt-Apps dort mit `QSG_RENDER_LOOP=basic`.

## KI-APPS-005 · Konto: erster Umfang (2026-12-24)
Name und Passwort ändern ist mit Ersatzprogrammen durchgeklickt (falsches Passwort, zu kurz,
Erfolg). Mit dem echten passwd/chfn prüft es erst der Boot-Test im Image (`account=ok`). Fehlt:
Benutzerbild, weitere Benutzer anlegen/entfernen, automatische Anmeldung je Benutzer (die
gibt es systemweit unter Sitzung).

## KI-APPS-006 · Willkommen-Rundgang: erster Umfang (2026-12-24)
Headless durchgeklickt (alle fünf Schritte, „Los geht’s“ legt welcome-done an, danach startet
nocta-welcome nicht mehr). Im Image ungeprüft, dass er beim ersten echten Anmelden erscheint (der
Boot-Test startet den Compositor ohne nocta-session). Fehlt: Treiber-Hinweis für Geräte ohne
Treiber, Sprache/Tastatur im Rundgang (macht heute der Installer).

## KI-SHELL-006 · Insel, Widgets und Leisten-Bausteine: erster Umfang (2026-12-24)
- Geprüft mit mpv, erfundenen Terminen, Wetterdaten aus einer Datei und einem Ersatz für UPower.
  Nicht geprüft: Spotify, YouTube im Browser, ein echter Google-Kalender, die Abfrage bei
  Open-Meteo über das Netz, Akkus echter Geräte, mehrere Bildschirme, echte Hardware.
- Zufall und Wiederholen (MPRIS `Shuffle`, `LoopStatus`) sind mit einem nachgebauten Player geprüft, nicht mit
  dem echten Spotify. Lehnt ein Player das Umschalten ab, springt die Taste nach 1,5 s zurück; meldet er die
  Eigenschaft gar nicht (die meisten Browser), fehlt sie.
- GPU-Auslastung (D-220) ist mit nachgestellter NVML-Bibliothek und nachgestellten sysfs/proc-Dateien geprüft, nicht mit
  echten Karten. Bei Intel zählen nur Programme des angemeldeten Nutzers, deren fdinfo lesbar ist.
- CPU-Temperatur (D-254) ist mit nachgestellten sysfs-Dateien geprüft, nicht mit echten Fühlern. In VMs fehlt sie meist.
- Akkustände verbundener Geräte kommen von UPower, am Logi-Bolt-Empfänger von Nocta selbst (D-216). Letzteres ist nur mit
  nachgestellten Antworten geprüft. Schläft die Maus beim Anmelden, erscheint sie nach der ersten Bewegung, spätestens
  15 s danach. Geräte, die nirgends etwas melden, fehlen.
- Leiste anpassen (D-215): kein Rückgängig, mit dem Finger ungetestet, die Insel gibt es nur einmal.
- Google Kalender nur lesend, Abruf alle 10 Minuten. Wiederholungen werden im üblichen Umfang
  verstanden (täglich, wöchentlich, monatlich, jährlich); exotische Regeln fehlen.
- Der Lauftext zeichnet die Leiste laufend neu und kostet dadurch etwas Strom. Er steht still,
  wenn der Zeiger darauf liegt, ein Vollbild ihn verdeckt oder die Animationen der Leiste aus sind.
- Aufgeklappt mit Musik braucht nocta-panel mit Software-Zeichnen rund 10 % eines Kerns.
- Widgets lassen sich verschieben, aber nicht in der Größe ändern. Alte Leisten-Einstellungen
  bekommen Insel und Geräte-Akkus einmalig dazu.

## KI-DESIGN-002 · Animations-Einstellung: noch nicht überall
Lautstärke-Einblendung (osd.rs), Nachtlicht-Überblendung, Bildschirm-Probe und Zeiger finden
(pointer_fx) richten sich noch nicht nach Einstellungen → Animationen. Die Insel muss den Bereich
„island“ selbst übernehmen (angefragt beim Widgets-Thread). Klänge sind davon unabhängig.
## KI-INPUT-002 · Eigene Tastenkürzel: erster Umfang (2026-12-24)
Headless getestet (Folge Strg+G H G D, Strg+Y fürs Terminal, abgeschaltete Vorgabe) und in den
Einstellungen durchgeklickt (Aufnahme, Speichern, App öffnen per Folge). Grenzen: Die Aufnahme
in Qt kennt Buchstaben, Ziffern, F-Tasten und gängige Sondertasten; Umschalt mit Ziffern oder
Satzzeichen kann je nach Belegung anders heißen als im Compositor. Super-Kürzel, die Nocta
selbst belegt, lassen sich nicht aufnehmen, solange die Vorgabe aktiv ist (erst „Aus“). Super+Pfeile,
Alt+Tab und Medientasten sind nicht umbelegbar.

## KI-COMP-017 · GTK4-Programme über X11: schwarze Ecken möglich (2026-12-24)
Zwingt man ein GTK4-Programm auf X11 (`GDK_BACKEND=x11`), liefert Xwayland mit dem GL-Renderer
von GTK manchmal Puffer ohne Alphakanal (XRGB), obwohl das Fenster 32 Bit tief ist. Die runden
Ecken erscheinen dann schwarz. Nachgestellt mit zenity 4 und `GSK_RENDERER=gl`. In der
Sitzung nutzen GTK4-Programme Wayland (dort sauber, mit Nocta-Rahmen); das VM-Bild vom
„Steam installer“ mit schwarzen Ecken kam vom Testaufbau, der Apps nur mit Xwayland startete.
Seit D-094 überdecken Noctas runde Ecken-Flicken die schwarzen Ecken (Radius `lg`); ist die
Rundung der App größer, bleibt ein schmaler dunkler Rest möglich.

## KI-COMP-018 · Electron-Apps mit eigener Titelleiste: doppelte Knöpfe (2026-12-24)
VM-Lauf auf da8bc58: Obsidian und der ArtCraft Launcher laufen unter Wayland und zeichnen ihre
eigenen Knöpfe (Minimieren, Maximieren, Schließen). Nocta setzt trotzdem seinen Rahmen darum
(xdg-decoration wird immer serverseitig beantwortet), so erscheinen die Knöpfe doppelt. Alles
lässt sich schließen und verschieben. Seit D-094 respektiert: kein Nocta-Rahmen mehr bei
„clientseitig“, dafür Schatten und runde Ecken (lokal mit foot `csd.preferred=client` geprüft;
Bestätigung mit den echten Apps im VM-Lauf steht aus). ChatGPT läuft
ohne Nocta-Rahmen mit eigenen Knöpfen. Zu große Fenster beim Öffnen werden seit diesem Stand auf
den freien Bereich verkleinert (vorher ragten Claude und ArtCraft über den Bildschirmrand).

## KI-INPUT-003 · Touch, Drehung, Stift, Bildschirmtastatur: am Gerät ungeprüft (2026-12-24)
Alles aus D-101 ist nur headless mit nachgestellten Fingern, Stift, Schalter und Sensor geprüft, nicht auf einem
Framework Laptop 12. Offen dort: ob der Lagesensor mit der udev-Regel zuverlässig meldet und die Achsen stimmen
(Nutzerberichte zum Gerät sind gemischt), ob Tastatur und Touchpad nach dem Zurückklappen wiederkommen (hilft
sonst: kurz Standby), ob der Stift erkannt wird.
Grenzen: Bei Chromium/Electron und X11-Programmen erscheint die Tastatur nicht von selbst (Knopf unten rechts);
im Starter ebenso. Wischen vom Bildschirmrand holt nur verstecktes Dock und Leiste. Mehrere Touchscreens gehen alle auf das eingebaute Display.

## KI-INPUT-010 · Dia-Karussell: am Gerät ungeprüft (2026-12-29)
D-231 ist nur headless mit nachgestellten Fingern und mit Software-Grafik geprüft. Am Framework Laptop 12 kommt das Hochwischen an, es ging dort
aber beim Loslassen wieder zu (Nutzer, 2027-01-01; behoben, am Gerät noch unbestätigt). Offen: ob die Drehung flüssig läuft.
Grenzen: Gruppen nebeneinander eingerasteter Fenster (D-144) erscheinen als einzelne Dias.
Das erste Öffnen nach dem Start braucht für Schrift und Symbole einmalig rund 100 bis 150 ms (gemessen in der Testumgebung). Ohne
Grafikkarte ruckelt die Drehung (dort rund 90 ms je Bild).

## KI-INPUT-004 · Scrollrichtung und Tippen am Touchpad: am Gerät ungeprüft (2026-12-25)
Speichern und Bedienung sind headless geprüft. Ob libinput das Touchpad erkennt (Merkmal: Tippen zum Klicken) und die
Richtung umdreht und ob Tippen klickt, muss ein echtes Gerät zeigen.

## KI-INPUT-009 · Lämpchen der Tastatur: am Gerät ungeprüft (2026-12-26)
Der Compositor merkt sich den Zustand und gibt ihn an libinput weiter (leds.rs). Dass die Feststelltaste am Framework
Laptop 12 wirklich leuchtet, muss das Gerät zeigen.

## KI-INPUT-005 · Scrolltempo: Annahmen ohne Messung (2026-12-25)
Gemessen sind Chromium, Qt und GTK 3 mit nachgestelltem Scrollen. Nicht gemessen: Claude selbst (gleicher Unterbau wie
Chromium), Firefox und GTK 4 (Werte aus deren Vorgaben) und Windows-Programme (Umrechnung in Rasten). Unter Xwayland gilt
ein gemeinsamer Wert, GTK 3 scrollt dort etwa halb so weit wie der Rest. Das Mausrad ist nur im Unit-Test geprüft.

## KI-INPUT-006 · Touchpad-Gesten nur nachgestellt geprüft (2026-12-25)
Wischen und Zoomen sind headless mit nachgestellten Werten geprüft, Zoomen zusätzlich in Chromium. Ob die Wege (40
Einheiten bis zur Richtung, 100 je Fenster) sich auf einem echten Touchpad gut anfühlen, ist offen.

## KI-SYS-010 · Schlüsselbund bei automatischer Anmeldung unverschlüsselt (2026-12-24)
Ohne Anmeldepasswort gibt es nichts, womit der Schlüsselbund verschlüsselt werden könnte. Nocta
legt ihn deshalb wie GNOME im Klartextformat an (`~/.local/share/keyrings/login.keyring`, Rechte
600, D-096). Wer das nicht will, schaltet die automatische Anmeldung ab und setzt ein Passwort.
Der Weg mit Passwortanmeldung (pam_gnome_keyring) ist in der VM nur über die PAM-Konfiguration
geprüft, nicht mit einer echten App in der angemeldeten Sitzung.

## KI-SYS-011 · Paketquelle: gleichzeitige Veröffentlichung (2026-12-24)
Zwei Abbild-Läufe, die innerhalb weniger Sekunden veröffentlichen, können sich noch überholen:
die Prüfung auf einen neueren Stand (`source-commit`, publish-apt.sh) läuft vor dem Hochladen.
Der nächste Lauf auf main stellt den richtigen Stand wieder her.

## KI-COMP-023 · Super+P: nur headless nachgewiesen (2026-12-24)
Alle vier Modi, der automatische Rückweg und das Kürzel sind headless getestet (acht Tests in
`tests/headless.rs`, Dauertest mit offenen Einstellungen). Unter DRM mit echten Monitoren und auf der
NVIDIA-Karte noch nicht gesehen; „Nur zweiter Bildschirm“ kam laut Bild vom 28.12. beim Nutzer an.
Grenzen: „Nur zweiter Bildschirm“ gilt bis zum Abmelden oder Abziehen des zweiten. Ein Klick irgendwohin
bestätigt die Nachfrage, auch ein blinder; zurück geht es dann mit Super+P. Bei drei und mehr Bildschirmen heißt es „ohne Hauptbildschirm“, einzelne lassen sich nicht
auswählen. Duplizieren rechnet das Bild für den zweiten Bildschirm auf dessen Größe um, bei
verschiedenen Seitenverhältnissen mit schwarzen Balken.

## KI-GAME-001 · Proton-Spiele: Takt und Vollbild nur ohne echte Karte geprüft (2026-12-24)
Sofortiges Zeichnen (D-137) ist im Unit-Test simuliert (100 Bilder/s auf 165 Hz: vorher höchstens 80
angezeigt, jetzt alle) und läuft im QEMU-Boot-Test mit; die Wirkung auf NVIDIA ist nicht gemessen.
Das Vollbild prüft `tests/x11_games.rs` mit nachgestellten Wine-Fenstern, nicht mit Proton selbst.
The Last Caretaker meldet außerdem „Application Hang Detected“; Ursache offen. Der
Fehlerbericht vom Haupt-PC (Treiber 620.70.10) enthält keine Xid-Meldung, die Karte ist also nicht
gemeldet abgestürzt. Auch ohne Frame Generation und ohne Mesh-Shader hängt es. Der Bericht sammelt jetzt auch die Protokolle der Proton-Spiele.
Bericht vom 27.12.: schwarzer Bildschirm, nach 120 s meldet die Engine „GameThread timed out waiting for
RenderThread“. Der GPU-Wachhalter maß keinen Aussetzer (längste Antwort 9,1 ms), kein Xid; ein Thread steckte aus
nvngx_dlss heraus in d3d12core. Verdacht: DLSS, unbewiesen; ohne DLSS (`PROTON_DISABLE_NVAPI=1`)
startet das Spiel. Am 29.12. hing es einmal erneut (RAM bei 77 %), Minuten später kam das Hauptmenü; mit welchem
Proton, ist nicht bekannt. Verdacht: der neue Shader-Übersetzer in Proton 11.

## KI-PERF-001 · Direkte Ausgabe bei NVIDIA aus, Vorrang nur ohne echte Karte geprüft (2026-12-25)
Bei NVIDIA kopiert Nocta Spielbilder weiter, statt sie direkt auszugeben (D-139): Auf RTX-50-Karten gibt
es einen offenen Treiberfehler mit sekundenlangen Aussetzern, der ohne direkte Ausgabe laut mehreren
Nutzern seltener auftritt (https://github.com/NVIDIA/open-gpu-kernel-modules/issues/880). Zum Ausprobieren
`NOCTA_SCANOUT=on` für nocta-compositor setzen; im Protokoll steht dann „Vollbild direkt auf den Bildschirm …
direct=true“. Auf anderen Karten ist es an und auf Hardware noch nicht gesehen; `off` schaltet es ab.
Ob der Treiber den hohen Rang gewährt, zeigen „EGL context created priority=…“ und „Hauptthread läuft mit
Vorrang“. Spiele, die kleiner sind als der Bildschirm (schwarze Balken), werden immer kopiert.

## KI-BROWSER-001 · Umbra: Grenzen von Chromium und vom Glas (2026-12-25)
- Glas und Pillen gibt es nur mit Grafikkarten-Rendering; ohne (pixman, `NOCTA_GLASS=cpu`) bleibt die
  Leiste deckend. Auf NVIDIA und dem Framework noch nicht gesehen.
- Die Pillen rechnen mit Chromiums Zeilenhöhen (Tabs bis 40, Adressleiste bis 86, Lesezeichen bis 120).
  Ändert Chromium sie, sitzen Pillen falsch, bis `BROWSER_BARS` und die Shader in gpu_glass.rs angepasst
  sind. Bis dahin hilft Einstellungen → Browser → Glas ganz nach links. Senkrechte Tabs bleiben ohne Pillen.
- Menüs und Sprechblasen sind dunkel und rund, aber deckend: Chromium zeichnet sie selbst.
- Chromiums eigene Menüs und Dialoge nennen sich weiter „Chromium“ (z. B. „Über Chromium“). Klassisches uBlock Origin (Manifest V2) läuft in Chromium nicht
  mehr, uBlock Origin Lite schon. Mit einem Google-Konto abgleichen geht in Debians Chromium voraussichtlich nicht.
- Wer das Dock schon angepasst hat, bekommt Umbra dort nicht von selbst; im Startmenü anheften.

## KI-BROWSER-003 · Umbra: Grenzen von Bild-in-Bild (2026-12-25)
- Videos, die eine Seite aus einer anderen einbettet (z. B. YouTube in einem Blog), erreicht der Knopf nicht. Dort
  hilft Rechtsklick auf das Video → „Bild im Bild“, bei YouTube zweimal rechtsklicken.
- Mit dem echten YouTube und mit Firefox noch nicht ausprobiert, nur mit einem Testvideo und einem nachgestellten
  YouTube-Player. Die Qualität schaltet eine Funktion von YouTube um, die nicht dokumentiert ist.
- Netflix, Disney+ und andere mit Kopierschutz spielen erst, wenn man unter Einstellungen → Browser Widevine einrichtet
  (D-199, nur x86-64). Mit einem Netflix-Konto ungeprüft. Netflix nennt für Linux höchstens Full HD, und das nur für Chrome,
  Firefox und Opera; in Umbra kann es weniger sein.
- Das Zahnrad gibt es nur bei YouTube. Andere Seiten bieten Erweiterungen keinen Weg, die Qualität zu wählen.
- Von selbst springen nur Videos mit Ton heraus. Aus eingebetteten Seiten klappt es beim Tabwechsel nicht.
- Chromium zeigt Umbra-Video unter den Erweiterungen; wer sie dort abschaltet, verliert Zahnrad und Herausspringen.
- Das Fenster erkennt Nocta am deutschen oder englischen Titel. In anderen Sprachen öffnet es normal in der Mitte.
- Es öffnet immer unten rechts; Lage vom letzten Mal merkt Nocta sich nicht.

## KI-BROWSER-002 · Eigene Suche: Grenzen (2026-12-25)
- Suchmaschinen sperren solche Abfragen manchmal kurz aus oder ändern ihre Seiten. Dann fehlt eine Quelle, bis
  die Sperre abläuft oder `packaging/umbra-suche/bauen.sh --aktualisieren` eine neue Fassung holt. Das geschieht
  nicht von selbst.
- Die IP-Adresse sehen die gefragten Suchmaschinen weiterhin.
- Port 8377 ist fest: Sind zwei Benutzer gleichzeitig angemeldet, bekommt ihn nur der erste.
- Wechseln geht nur mit kurzem Neustart von Umbra (oder ohne ihn in Umbras eigenen Einstellungen).
- In Umbras eigener Auswahl steht sie auf einem neuen Konto erst ab dem zweiten Start von Umbra: Vorher gibt es
  Chromiums Liste noch nicht. Ändert Chromium das Format der Liste, fehlt sie dort (test_umbra_suche.sh merkt es).

## KI-GAME-002 · Einfrieren durch den NVIDIA-Treiber (2026-12-25)
- Der GPU-Wachhalter (D-143) ist auf llvmpipe und mit nachgestelltem Spielfenster getestet, nicht auf
  einer RTX 50. Im Fehlerbericht nach `nocta-gpu-wach` suchen: „läuft auf“, „AUSSETZER“, „beendet nach“.
  Native Linux-Spiele und Spiele außerhalb von Steam starten ihn nicht. Kein Anti-Cheat-Anbieter hat
  das Verfahren geprüft; es fasst das Spiel nicht an.
- Offen, nicht von Nocta behebbar: In den offenen Modulen 620.70 bis 620.85 kann ein fehlgeschlagener
  Speichereintrag den ganzen Desktop einfrieren (NVIDIA/open-gpu-kernel-modules#1540, Vorschlag #1542).
  Kennzeichen im Kernelprotokoll: `intermapRegisterDmaMapping: Failed to insert new mapping node`. Der
  Fehler liegt im Teil, den NVIDIAs DKMS-Paket fertig übersetzt mitbringt (`nv-kernel.o_binary`), ein
  DKMS-Patch erreicht ihn nicht. Bis NVIDIA ihn behebt, hilft laut Berichten, den Grafikspeicher nicht
  ganz zu füllen (Texturen eine Stufe niedriger). Am Haupt-PC bisher nicht aufgetreten.
- ntsync fehlt im Kernel 6.12 von Debian 13; Proton nimmt dann fsync.

## KI-GAME-003 · Nachfrage bei hängenden Programmen: Grenzen (2026-12-27)
- Geprüft mit nachgestellten Programmen (Wayland und X11 im Vollbild) und einem nachgestellten Steam-Prozessbaum, nicht mit
  einem echten Proton-Spiel. Ob Steam den Neustart 3 Sekunden nach dem Ende annimmt, ist ungeprüft.
- X11-Programme, die `_NET_WM_PING` nicht anbieten, werden nicht erkannt. Ebenso ein Spiel, das weiter Bilder liefert, aber
  keine Eingaben mehr annimmt.
- „Neu starten“ fehlt bei Windows-Programmen, die über Wine außerhalb von Steam laufen, und bei Steam selbst.
- Friert der Grafiktreiber oder ganz Nocta ein, kann auch die Karte nicht erscheinen.
- Stürzt ein Spiel ganz ab, sodass sein Fenster verschwindet, kommt keine Meldung.

## KI-COMP-024 · Fenstergruppen: Grenzen (2026-12-25)
Headless geprüft (`snapped_windows_switch_and_minimize_as_a_group`), auf echter Hardware noch nicht.
X11-Fenster rasten nicht ein und gehören deshalb zu keiner Gruppe. Gruppen gelten je Bildschirm und
überleben das Abmelden nicht.

## KI-I18N-001 · Noch deutsch bei englischer Sprache (2026-12-25)
- Titel im einfachen Textmenü von systemd-boot („sicherer Grafikmodus“).
- Protokolle, Startfehler auf der Konsole und Hilfetexte der Befehle; das ist Absicht.
- Ordner im Persönlichen Ordner (Bilder, Dokumente) behalten den Namen, mit dem sie angelegt wurden.

## KI-POWER-001 · Zuklappen: Bereitschaft am Framework Laptop 12 ungeklärt (2026-12-25)
Den Bildschirm schaltet Nocta beim Zuklappen selbst aus (D-159, D-185), geprüft headless mit nachgestelltem Schalter und
ACPI-Stand; dass ein spätes VBlank nicht wieder einschaltet, zeigt nur ein echtes Gerät. Warum der
Rechner am Gerät nicht in Bereitschaft geht, obwohl logind so eingestellt ist, ist offen. Der Abschnitt „Deckel und
Bereitschaft“ im Fehlerbericht (Einstellungen → System) soll es zeigen. Beim Aufwachen wird nicht gesperrt.
Seit D-235 holt Nocta die Bereitschaft nach einer Minute nach, falls logind das Zuklappen verpasst hat. Bricht der Kernel sie ab, hilft das nicht.

## KI-POWER-002 · Akkulaufzeit am Framework Laptop 12 ungemessen (2026-12-31)
Energiemodus und Bereitschaft (D-235) sind mit dem echten power-profiles-daemon (0.21, ohne Prozessortreiber) und nachgestelltem
Akku geprüft, der Gewinn am Gerät nicht gemessen. Einstellungen → Energie zeigt jetzt Watt, Restzeit und Akkuzustand, der
Fehlerbericht den Abschnitt „Stromverbrauch“.
Laut einem Bericht im Framework-Forum verliert das Gerät auch in der Bereitschaft 3 bis 5 % je Stunde, weil die Firmware (BIOS 03.07 bis 03.09)
die SSD nicht schlafen lässt: https://community.frame.work/t/85433. Die Abhilfe dort ist ein eigenes Kernelmodul auf eigene
Gefahr; Nocta baut es nicht ein.

## KI-AUDIO-003 · Knackender Ton unter Last: Wirkung am Haupt-PC offen (2026-12-27)
Es knackte auch noch mit dem Update, das rtkit bringt (D-167). Dazu kommt ein größerer Tonpuffer (D-195). Im Container sind die
Aussetzer damit fast weg, auch ohne Vorrang; mit echter Soundkarte und Spiel ist es ungeprüft, die Ursache nicht bewiesen. Knackt es weiter, zeigt der Abschnitt „Ton“ im Fehlerbericht,
wer aussetzt (während es knackt erstellen). Am 28.12. knackte es mit dem größeren Puffer weiter, nach Eindruck des Nutzers nur bei
Spotify. Weiterer Verdacht: Übersteuern, denn über 100 % verstärkt Nocta ohne Begrenzer (150 % sind +10,6 dB); der Bericht nennt
deshalb jetzt die Lautstärken. Laut Bildschirmfoto stand nichts über 100 %, aber Spiel und Spotify zusammen übersteuern
auch so; dagegen hilft der Begrenzer (D-219), Wirkung am Haupt-PC offen. Vor Surround-Geräten bleibt er weg. Beim Vorspulen knackt Azahar weiter. Wer in Azahar selbst OpenGL wählt, bekommt
auf NVIDIA weiter die Meldung; das gilt auch für Azahar als AppImage (dort Vulkan wählen).

## KI-NOTES-001 · Penumbra: erster Umfang (2026-12-26)
- Geprüft mit nachgestelltem Stift, Fingern und Maus, headless und ohne Grafikchip. Am Framework Laptop 12 noch nicht:
  Schreibgefühl, Handballen, Stifttasten, Zeigerbild und Schreibgeräusch müssen sich dort zeigen.
- Ein Finger, der aufsetzt, während der Stift noch knapp über dem Blatt schwebt, zählt bis zum Abheben nicht (der Compositor
  lässt ihn weg).
- Umblättern biegt die Seite nur mit OpenGL, sonst schiebt es sie weg.
- Eingefügte PDF-Seiten stehen im exportierten PDF als Bild (220 dpi), ihr Text ist dort nicht mehr auswählbar. Die
  Papierstruktur kommt nicht mit ins PDF.
- Mehrere Notizbücher nebeneinander: Rückgängig gilt bei demselben Notizbuch für alle Flächen gemeinsam. Beim Verschieben einer Auswahl
  sehen die anderen erst das Ergebnis. Nach dem Schließen merkt sich die App nicht, was nebeneinander offen war.
- Getippter Text läuft nicht auf die nächste Seite weiter. Kein Export für Goodnotes, kein Abgleich zwischen Geräten.

## KI-NOTES-002 · Penumbra: Rechnen aus der Handschrift (2026-12-26)
- Geprüft mit nachgestellter Schrift und Strichen, die aus einem Bildschirmfoto vom Framework 12 nachgezogen sind. Verlesen
  kommt vor; das Schild am Ergebnis zeigt, was gelesen wurde.
- Bei `<…=>` zählt nach dem = jeder Strich mit Spitze nach rechts als >, auch eine 7 ohne Querstrich. Wer dort das Ergebnis
  selbst hinschreiben will und mit so einer 7 anfängt, bekommt es ersetzt (Rückgängig holt es zurück).
- Zusammengeschriebene Ziffern (ein Strich für „10“) werden nicht getrennt.
- Brüche, Wurzeln, Hochzahlen, sin, cos, tan, ln und log gehen, Winkel nur in Grad. Nicht: x unter einer Wurzel oder in
  sin(…), π, Logarithmus mit anderer Basis, das Ergebnis als Bruch.
- Von 300 nachgestellten Gleichungen mit x wurden 295 richtig gelesen. Meist verlesen: ein steiler Schrägstrich als 1.
- Von 1000 nachgestellten Rechnungen mit Kommazahlen wurden 961 richtig gelesen. Meist verlesen: ein Komma, das in der
  nächsten Ziffer steckt.

## KI-NOTES-003 · Penumbra für Android: Grenzen der ersten Fassung (2026-12-29)
- Mit echtem S Pen ungeprüft; der Emulator ahmt Schweben, Druck und Taste nur nach.
- Notizbücher wandern nicht von selbst zwischen Laptop, Tablet und Handy. Hinaus geht es als PDF oder PNG.
- Bilder aus der Zwischenablage anderer Apps kommen nicht an, eigene Tinte schon.
- Updates kommen als neue APK von Hand.

## KI-FILES-010 · Kopieren und Laufwerke im Hintergrund: Grenzen (2026-12-25)
- Geprüft mit nachgestelltem `udisksctl` und headless, nicht mit echtem Stick, echter Windows-Platte oder polkitd.
- Solange kopiert wird, lässt sich das Fenster nicht schließen (erst abbrechen). Abmelden mitten im Kopieren kann eine
  halbe Datei am Ziel zurücklassen.
- Der Papierkorb arbeitet weiter direkt im Fenster.

## KI-INST-002 · Festplatten-Verschlüsselung: Grenzen (D-222, 2026-12-29)
- Einschalten geht nur beim Installieren. Installierte Systeme ließen sich vom Live-Stick aus umwandeln: Btrfs um 32 MiB
  verkleinern, `cryptsetup reencrypt --encrypt --reduce-device-size 32M`, dann crypttab und initramfs. Mit einem Test-Btrfs in der
  VM geprüft, auch mit hartem Abbruch mittendrin (Daten danach gleich, vor dem Fortsetzen ist eine Reparatur nötig). Einen
  fertigen Ablauf dafür gibt es nicht, und ohne Sicherung sollte es niemand tun.
- Beim Start gibt es keine Bildschirmtastatur. Laptops zum Umklappen müssen zum Eintippen aufgeklappt sein.
- Wer die Tastaturbelegung in den Einstellungen ändert, bekommt sie bei der Passwortfrage erst nach dem nächsten Kernel-Update
  oder `sudo update-initramfs -u`. Die Frage zeigt an, welche gilt.
- Passwort ändern geht nur im Terminal: `sudo cryptsetup luksChangeKey <Partition>`. Einen Wiederherstellungsschlüssel gibt es nicht.
- Auf echter Hardware noch nicht geprüft.

## KI-BATTLE-001 · Battlemap: Grenzen der ersten Fassung (2027-01-01)
- Mit echtem Fernseher, echtem Framework Laptop 12 und der GIMP-Datei des Nutzers ungeprüft. Der zweite Bildschirm ist nur nachgestellt.
- GIMP: geprüft mit Dateien aus GIMP 2.10. Ebenenmodi (z. B. Multiplizieren) und Ebeneneffekte aus GIMP 3 werden nicht nachgerechnet,
  Textebenen kommen als Bild.
- Licht ist hell oder nicht: kein Dämmerlicht, keine Darkvision, keine Lichtquellen ohne Token.
- Zustandseffekte laufen am Ende des Zugs ihres Trägers ab, nicht am Ende des Zugs dessen, der sie gewirkt hat.
- Ein Status an einem kleinen Token steht als Farbring ohne Schrift da; die Namen stehen dann unten links am Fernseher.
- Videos als Map gehen nicht, nur GIF und animiertes WebP.
